//! Candidate-only counterpart of the offline K, mono and intersample checks.
//! Times are stereo frames at 44.1 kHz. Neither the source clocks nor the
//! rendered signal are shifted to line up a better-looking attack.
use super::Sample;
use std::sync::LazyLock;

const HOP: usize = 441;
const MIX: usize = 0;
const UNITY: usize = 1;
const DRY: usize = 2;
const WET: usize = 4;

fn db(power: f64) -> f64 {
    10. * power.max(1e-10).log10()
}

// Same two K sections as normalize::Meter, but retain the signed output
// for mono folding and accept unquantized stems and the dry stereo sum.
#[derive(Clone, Copy, Default)]
struct Filter([f64; 4]);

impl Filter {
    fn apply(&mut self, x: f32) -> f64 {
        let x = f64::from(x);
        let s = &mut self.0;
        let y = s[0] + 1.530841230050348 * x;
        s[0] = s[1] - 2.65097999515473 * x + 1.66365511325602 * y;
        s[1] = 1.169079079921587 * x - 0.712595428073225 * y;
        let z = y + s[2];
        s[2] = s[3] - 2. * y + 1.989169673629796 * z;
        s[3] = y - 0.989199035787039 * z;
        z
    }
}

#[derive(Clone, Copy, Default)]
struct Energy {
    k: f64,
    mono: f64,
    // Unweighted stereo power. On a wet channel this is the error vs dry.
    raw: f64,
}

type Block = [Energy; 6];

fn power([l, r]: [f32; 2]) -> f64 {
    0.5 * (f64::from(l).powi(2) + f64::from(r).powi(2))
}

fn profile(frames: &[Sample], start: usize, length: usize) -> Option<Vec<Block>> {
    let mut filters = [[Filter::default(); 2]; 6];
    let mut sums = Vec::with_capacity(frames.len() / HOP + 1);
    let mut total = Block::default();
    sums.push(total);
    let mut quiet = 0;
    for (tick, chunk) in frames.as_chunks::<HOP>().0.iter().enumerate() {
        let previous = total[MIX].raw;
        for (i, sample) in chunk.iter().enumerate() {
            let frame = tick * HOP + i;
            let [a, b] = sample.dry;
            let [x, y] = sample.wet;
            let unity = if frame < start {
                a
            } else if frame >= start + length {
                b
            } else {
                [a[0] + b[0], a[1] + b[1]]
            };
            for (j, stereo) in [sample.mix, unity, a, b, x, y].into_iter().enumerate() {
                let l = filters[j][0].apply(stereo[0]);
                let r = filters[j][1].apply(stereo[1]);
                total[j].k += 0.5 * (l * l + r * r);
                total[j].mono += 0.25 * (l + r).powi(2);
            }
            total[MIX].raw += power(sample.mix);
            total[DRY].raw += power(a);
            total[DRY + 1].raw += power(b);
            total[WET].raw += power([x[0] - a[0], x[1] - a[1]]);
            total[WET + 1].raw += power([y[0] - b[0], y[1] - b[1]]);
        }
        if tick + 40 >= start / HOP && tick < start / HOP + (length + HOP / 2) / HOP + 100 {
            if db((total[MIX].raw - previous) / HOP as f64) < -48. {
                quiet += 1;
                if quiet >= 40 {
                    return None;
                }
            } else {
                quiet = 0;
            }
        }
        sums.push(total);
    }
    total.iter().all(|v| v.k.is_finite()).then_some(sums)
}

fn window(sums: &[Block], start: usize, width: usize) -> Block {
    let n = (width * HOP) as f64;
    std::array::from_fn(|i| {
        let a = sums[start][i];
        let b = sums[start + width][i];
        Energy {
            k: (b.k - a.k) / n,
            mono: (b.mono - a.mono) / n,
            raw: (b.raw - a.raw) / n,
        }
    })
}

// A change of foreground is never excused just because the dry sum jumps.
// The same retained source must explain both shoulders, including its PCM.
fn supported(block: &Block, side: usize) -> bool {
    let dry = block[DRY + side];
    let wet = block[WET + side];
    let other = db(block[WET + 1 - side].k);
    let (a, b, mix) = (db(dry.k), db(wet.k), db(block[MIX].k));
    a.max(b).max(other).max(mix) <= -85.
        || (b >= other + 10.
            && (b - a).abs() <= 0.75
            && (mix - a).abs() <= 0.75
            && db(wet.raw) <= db(dry.raw) - 24.)
}

fn worst(sums: &[Block], start: usize, length: usize, width: usize, limit: f64) -> Option<f32> {
    let mut largest: f64 = 0.;
    let mut active = false;
    let extra_limit = if width == 10 { 2. } else { 0.85 };
    let at = start / HOP;
    let end = at + length / HOP;
    // The full-motion checks use the nearest tick. boundary.scan only
    // admits centers through the exact final frame plus 100 ms.
    let last = at + (length + HOP / 2) / HOP + 10;
    for tick in at - 10..=last {
        let left = window(sums, tick - width, width);
        let right = window(sums, tick, width);
        let (before, after) = (db(left[MIX].k), db(right[MIX].k));
        if before.max(after) <= -42. {
            continue;
        }
        let jump = after - before;
        let natural = db(right[UNITY].k) - db(left[UNITY].k);
        let extra = jump.abs() - (jump.signum() * natural).max(0.);
        // The baseline is unavailable here. Use the stricter standalone
        // downward limit and retain the absolute long-window rise limits.
        if extra > extra_limit
            || (width != 10 && jump < -4.)
            || (width == 40 && jump > 8.)
            || (width == 100 && jump > 7.)
        {
            return None;
        }
        if tick > end + 10 {
            continue;
        }
        active = true;
        let recorded = [tick + width <= end, tick >= at + width]
            .into_iter()
            .enumerate()
            .any(|(side, retained)| {
                let step = db(right[DRY + side].k) - db(left[DRY + side].k);
                retained
                    && (jump - step).abs() <= 0.5
                    && (jump.abs() <= limit || step.abs() > limit)
                    && supported(&left, side)
                    && supported(&right, side)
            });
        if !recorded && jump.abs() > largest.abs() {
            if jump.abs() > limit {
                return None;
            }
            largest = jump;
        }
    }
    active.then_some(largest as f32)
}

fn mono_ok(sums: &[Block], at: usize, span: usize) -> bool {
    let mut excess = 0;
    let mut interference = 0;
    for tick in at..at + span.saturating_sub(9) {
        let block = window(sums, tick, 10);
        let mut expected = 0.;
        let mut separate = 0.;
        for side in 0..2 {
            let dry = block[DRY + side];
            let wet = block[WET + side];
            expected += wet.k * dry.mono / dry.k.max(1e-10);
            separate += wet.mono;
        }
        let actual = db(block[MIX].mono);
        if db(expected) > -36. && actual < db(expected) - 2.5 {
            excess += 1;
        }
        if db(separate) > -36. && actual < db(separate) - 2.5 {
            interference += 1;
        }
        if excess > 5 || interference > 5 {
            return false;
        }
    }
    true
}

// 4x interpolation as in scipy.signal.resample_poly: 81-tap sinc with a
// Kaiser window (beta 5). Split into phases and keep the real shoulders.
static PHASES: LazyLock<[[f64; 21]; 4]> = LazyLock::new(|| {
    let mut taps = [0.; 41];
    for (i, tap) in taps.iter_mut().enumerate() {
        let x = i as f64 * std::f64::consts::FRAC_PI_4;
        let t = 6.25 * (1. - (i as f64 / 40.).powi(2));
        let (mut value, mut term) = (1., 1.);
        for k in 1..=16 {
            term *= t / f64::from(k * k);
            value += term;
        }
        *tap = if i == 0 { value } else { value * x.sin() / x };
    }
    let gain = 4. / (2. * taps.iter().sum::<f64>() - taps[0]);
    std::array::from_fn(|phase| {
        std::array::from_fn(|i| {
            let delta = (4 * i).abs_diff(40 + phase);
            gain * taps.get(delta).copied().unwrap_or(0.)
        })
    })
});

fn peaks_ok(samples: &[Sample]) -> bool {
    let limit = 10_f64.powf(-0.1 / 20.);
    let bound = PHASES
        .iter()
        .map(|p| p.iter().map(|x| x.abs()).sum::<f64>())
        .fold(0., f64::max);
    for i in (0..samples.len() - 20).step_by(128) {
        let chunk = &samples[i..(i + 148).min(samples.len())];
        // An upper bound avoids evaluating FIR taps in quiet blocks.
        if chunk
            .iter()
            .all(|s| f64::from(s.mix[0].abs().max(s.mix[1].abs())) * bound <= limit)
        {
            continue;
        }
        for window in chunk.windows(21) {
            for taps in PHASES.iter() {
                let (mut left, mut right) = (0., 0.);
                for (s, &h) in window.iter().zip(taps) {
                    left += h * f64::from(s.mix[0]);
                    right += h * f64::from(s.mix[1]);
                }
                if left.abs().max(right.abs()) > limit {
                    return false;
                }
            }
        }
    }
    true
}

pub(super) fn check(frames: &[Sample], start: usize, length: usize) -> Option<[f32; 3]> {
    if !start.is_multiple_of(HOP)
        || start < 110 * HOP
        || length < 10 * HOP
        || start.checked_add(length)? > frames.len()
    {
        return None;
    }
    let span = (length + HOP / 2) / HOP;
    let stop = start + (span + 110) * HOP;
    let sums = profile(frames.get(..stop)?, start, length)?;
    let jumps = [
        worst(&sums, start, length, 10, 6.)?,
        worst(&sums, start, length, 40, 5.)?,
        worst(&sums, start, length, 100, 5.)?,
    ];
    let begin = start - 50 * HOP;
    let end = start + (span + 50) * HOP;
    (mono_ok(&sums, start / HOP, span) && peaks_ok(&frames[begin - 10..end + 10])).then_some(jumps)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Power steps exactly on a tick, independent of the filter transient.
    fn step(level: f64, switch: bool, residual: f64) -> Vec<Block> {
        let mut sum = Block::default();
        let mut sums = vec![sum];
        for i in 0..400 {
            let side = usize::from(switch && i >= 200);
            let energy = HOP as f64 * if i < 200 { 0.01 } else { level };
            for index in [MIX, UNITY, DRY + side, WET + side] {
                sum[index].k += energy;
                sum[index].mono += energy;
            }
            sum[DRY + side].raw += energy;
            sum[WET + side].raw += residual * energy;
            sums.push(sum);
        }
        sums
    }

    #[test]
    fn same_source_requires_matching_waveform_on_both_shoulders() {
        let scan = |data: &[Block]| worst(data, 120 * HOP, 160 * HOP, 10, 6.);
        assert!(scan(&step(0.05, false, 0.)).unwrap().abs() < 0.001);
        assert_eq!(scan(&step(0.05, false, 0.1)), None);
        assert_eq!(scan(&step(0.05, true, 0.)), None);
        let dip = scan(&step(0.005, true, 0.)).unwrap();
        assert!((dip + 3.0103).abs() < 0.001);
    }

    #[test]
    fn extra_motion_and_long_drops_are_independent_vetoes() {
        let mut data = step(0.02, true, 0.);
        for (i, row) in data.iter_mut().enumerate() {
            row[UNITY].k = (i * HOP) as f64 * 0.01;
        }
        assert_eq!(worst(&data, 120 * HOP, 160 * HOP, 10, 6.), None);
        let drop = step(0.0035, true, 0.);
        assert_eq!(worst(&drop, 120 * HOP, 160 * HOP, 40, 5.), None);
    }

    #[test]
    fn original_stereo_width_is_not_new_mono_cancellation() {
        let mut sums = step(0.01, true, 0.);
        for block in &mut sums {
            for energy in block {
                energy.mono *= 0.1;
            }
        }
        assert!(mono_ok(&sums, 120, 160));
        for block in &mut sums {
            block[MIX].mono = 0.;
        }
        assert!(!mono_ok(&sums, 120, 160));
    }

    #[test]
    fn catches_intersample_peak_below_sample_ceiling() {
        let mut frames = vec![Sample::default(); 320];
        for (i, s) in frames.iter_mut().enumerate() {
            s.mix[0] = if i % 4 < 2 { 0.8 } else { -0.8 };
        }
        assert!(!peaks_ok(&frames));
        for s in &mut frames {
            s.mix[0] *= 0.75;
        }
        assert!(peaks_ok(&frames));
    }

    #[test]
    fn signed_k_weighting_matches_the_live_meter() {
        let mut reference = crate::audio::normalize::Meter::default();
        let mut filter = Filter::default();
        for sample in [0, 32767, -32768, 0, 1, -24, 0, 0] {
            let value = filter.apply(f32::from(sample) / 32768.);
            assert!((value * value - reference.energy(sample)).abs() < 1e-12);
        }
    }

    #[test]
    fn continuous_stereo_handoff_keeps_filter_history_and_checks_both_edges() {
        let start = 120 * HOP;
        let length = 60 * HOP;
        let mut frames = vec![Sample::default(); 2 * start + length];
        for (i, frame) in frames.iter_mut().enumerate() {
            let tone = if i % 42 < 21 { 0.125 } else { -0.125 };
            let side = usize::from(i >= start + length / 2);
            frame.mix = [tone; 2];
            frame.dry[side] = frame.mix;
            frame.wet[side] = frame.mix;
        }
        let result = check(&frames, start, length).unwrap();
        assert!(result.iter().all(|jump| jump.abs() < 0.001));
        assert!(check(&frames, start + 1, length).is_none());
        assert!(check(&frames[..start + length], start, length).is_none());
        frames[start..start + 40 * HOP].fill(Sample::default());
        assert!(profile(&frames, start, length).is_none());
    }
}
