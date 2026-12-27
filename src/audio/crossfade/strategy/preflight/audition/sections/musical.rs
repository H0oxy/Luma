//! Distinguish an intentional source drop from an artifact of mixing.
use super::super::{Bands, Energy, FRAME, HOP, Levels, Plan, RATE, Render, Stems, Trial, power};
use crate::audio::normalize::Meter;
use std::borrow::Cow;

#[derive(Clone, Copy, Default)]
struct Dry {
    weighted: f32,
    raw: f32,
    low: f32,
    body: f32,
}

fn profile(pcm: &[u8]) -> Vec<Dry> {
    let mut bands = Bands::default();
    let mut meters = [Meter::default(), Meter::default()];
    pcm.as_chunks::<FRAME>()
        .0
        .as_chunks::<HOP>()
        .0
        .iter()
        .map(|part| {
            let mut e = Energy::default();
            let mut w = Dry::default();
            for &[a, b, c, d] in part {
                let frame = [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])];
                bands.accumulate(frame.map(f32::from), &mut e);
                for (s, m) in frame.into_iter().zip(&mut meters) {
                    w.raw += f32::from(s).powi(2);
                    w.weighted += m.energy(s) as f32;
                }
            }
            let energy = e.mean(HOP);
            w.low = energy.low;
            w.body = power(energy);
            w
        })
        .collect()
}

fn average(values: &[Dry], get: fn(&Dry) -> f32) -> f32 {
    values.iter().map(get).sum::<f32>() / values.len().max(1) as f32
}

fn db(before: f32, after: f32) -> f32 {
    10. * (after.max(1e-8) / before.max(1e-8)).log10()
}

fn source_drop(input: &[Dry], at: usize) -> Option<f32> {
    if at < 8 || at + 24 > input.len() {
        return None;
    }
    let before = average(&input[at - 8..at], |w| w.low);
    let after = average(&input[at..at + 8], |w| w.low);
    let body = average(&input[at + 8..at + 24], |w| w.low);
    // More than one isolated kick: the new bass has a sustained body.
    (after > 180. * 180.
        && after > 2. * before.max(80. * 80.)
        && body >= 0.65 * after
        && body > 1.6 * before.max(80. * 80.))
    .then(|| db(before, after))
}

fn supports_mix(
    input: &[Dry],
    output: &[Dry],
    stems: &Stems,
    render: &Render,
    first: usize,
    at: usize,
) -> bool {
    let i = first + at;
    let post = at + 8..at + 24;
    let real_post = i + 8..i + 24;
    let natural = average(&input[post.clone()], |w| w.low);
    let native_in = stems.blocks[real_post.clone()]
        .iter()
        .map(|p| p[1].low)
        .sum::<f32>()
        / 16.;
    let native_out = stems.blocks[real_post.clone()]
        .iter()
        .map(|p| p[0].low)
        .sum::<f32>()
        / 16.;
    let mixed = stems.mixed_low[real_post].iter().sum::<f32>() / 16.;
    // Incoming bass is audible, the old bass does not reclaim it and
    // the actual sum is neither a missing bass nor a two-bass overload.
    if native_in < 0.30 * natural
        || native_out > 0.8 * native_in
        || mixed < 0.30 * natural
        || mixed > 1.9 * natural
    {
        return false;
    }
    // Do not excuse a preceding artificial hole, even if the source
    // itself has an impressive drop. Compare the strongest original part.
    for offset in [0, 4] {
        let range = at - 8 + offset..at - 4 + offset;
        let reference = average(&input[range.clone()], |w| w.weighted)
            .max(average(&output[range.clone()], |w| w.weighted));
        let j = render.start + first + range.start;
        let actual = render.blocks[j..j + 4]
            .iter()
            .map(|w| w.weighted)
            .sum::<f32>()
            / 4.;
        if reference > 1e-6 && actual < 0.28 * reference {
            return false;
        }
    }
    true
}

fn credited(mixed: f32, natural: f32) -> f32 {
    // Only a simultaneous positive rise can be natural. Retain a residual
    // penalty and never give credit to a much larger artificial jump.
    if mixed > 0. && natural > 0.75 && mixed <= natural + 3. {
        mixed - 0.8 * natural.min(mixed).min(5.)
    } else {
        mixed.abs()
    }
}

// Infer the channel gains immediately before the event; keep them fixed
// and ask how the dry change alone would transfer the foreground.
fn credited_share(
    before: [f32; 2],
    after: [f32; 2],
    dry_before: [f32; 2],
    dry_after: [f32; 2],
) -> f32 {
    let fraction = |p: [f32; 2]| p[1] / (p[0] + p[1]).max(1.);
    let observed = fraction(after) - fraction(before);
    if observed <= 0. || dry_before.iter().any(|&v| v < 100. * 100.) {
        return observed.abs();
    }
    let gain = std::array::from_fn::<_, 2, _>(|i| (before[i] / dry_before[i]).clamp(0., 1.5));
    let estimated = fraction([gain[0] * dry_after[0], gain[1] * dry_after[1]]) - fraction(before);
    if estimated > 0.08 && observed <= estimated + 0.15 {
        observed - 0.7 * estimated.min(observed).min(0.45)
    } else {
        observed.abs()
    }
}

fn musical_jump(stems: &Stems, input: &[Dry], output: &[Dry], first: usize, event: usize) -> f32 {
    let mut powers: Vec<[f32; 2]> = Vec::with_capacity(stems.blocks.len());
    let mut shares: Vec<f32> = Vec::with_capacity(stems.blocks.len());
    let mut largest = 0f32;
    for i in 0..stems.blocks.len() {
        let p = stems.local(i).map(power);
        let sum = p[0] + p[1];
        let fraction = if sum > 100. * 100. {
            p[1] / sum
        } else {
            shares.last().copied().unwrap_or(0.)
        };
        powers.push(p);
        shares.push(fraction);
        if i < 8 {
            continue;
        }
        let delta = (fraction - shares[i - 8]).abs();
        // Only a 400 ms movement that straddles the evidenced source hit.
        if (i - 4).abs_diff(event) > 4
            || i < first + 12
            || i + 4 >= first + input.len()
            || sum <= 100. * 100.
            || powers[i - 8].iter().sum::<f32>() <= 100. * 100.
        {
            largest = largest.max(delta);
            continue;
        }
        let dry = |at: usize| {
            let at = at - first;
            [
                average(&output[at - 4..at + 5], |w| w.body),
                average(&input[at - 4..at + 5], |w| w.body),
            ]
        };
        largest = largest.max(credited_share(powers[i - 8], p, dry(i - 8), dry(i)));
    }
    largest
}

pub(super) struct Musical {
    pub cost: f32,
    pub steps: [f32; 2],
    pub jump: f32,
    pub drop_db: Option<f32>,
    pub context: Option<f32>,
}

impl Musical {
    pub fn measure(
        plan: &Plan,
        tail: &[u8],
        head: &[u8],
        levels: &Levels,
        trial: &Trial,
        render: &Render,
    ) -> Self {
        let mut answer = Self {
            cost: trial.cost,
            steps: trial.steps,
            jump: trial.jump,
            drop_db: None,
            context: crate::audio::crossfade::analysis::dj::phrase_context(plan, tail, head),
        };
        if levels.0.is_some()
            || levels.1.is_some()
            || plan.info.get("vocal_after").is_some()
            || plan.info.get("loop_beats").is_some()
            || plan.processing.effect.is_some()
        {
            return answer;
        }
        let cue = plan.info["bass_cue_at"]
            .as_f64()
            .or_else(|| plan.info["cue_at"].as_f64())
            .map(|v| (v - plan.offset()) * RATE as f64)
            .or_else(|| {
                plan.center_beat
                    .map(|v| f64::from(v.0) * plan.frames as f64)
            })
            .or_else(|| plan.info["pivot"].as_f64().map(|v| v * plan.frames as f64));
        let Some(cue) = cue.filter(|v| *v >= 0. && *v < plan.frames as f64) else {
            return answer;
        };
        let anchor = (cue / HOP as f64).round() as usize;
        let n = trial.stems.blocks.len().min(plan.frames / HOP);
        if anchor < 8 || anchor + 24 > n {
            return answer;
        }
        let first = anchor.saturating_sub(28);
        let last = (anchor + 32).min(n);
        let start = plan.leading + first * HOP;
        let Some(pcm) = head.get(start * FRAME..(plan.leading + last * HOP) * FRAME) else {
            return answer;
        };
        let input = profile(pcm);
        let center = anchor - first;
        let Some((at, rise)) = (center.saturating_sub(3)..=center + 3)
            .filter_map(|at| source_drop(&input, at).map(|r| (at, r)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            return answer;
        };
        let output: Cow<'_, [u8]> = if let Some((_, pcm)) = &plan.retimed {
            Cow::Owned(
                pcm.iter()
                    .skip(first * HOP * FRAME)
                    .take((last - first) * HOP * FRAME)
                    .copied()
                    .collect(),
            )
        } else {
            let Some(begin) = (tail.len() / FRAME).checked_sub(plan.target()) else {
                return answer;
            };
            let Some(part) = tail.get((begin + first * HOP) * FRAME..(begin + last * HOP) * FRAME)
            else {
                return answer;
            };
            Cow::Borrowed(part)
        };
        let dry_old = profile(&output);
        if dry_old.len() != input.len()
            || !supports_mix(&input, &dry_old, &trial.stems, render, first, at)
        {
            return answer;
        }
        let absolute = first + at;
        (answer.cost, answer.steps) = render.changes_with(|i, span, w, r| {
            if i.abs_diff(absolute) > 4 || i < first + span || i + span > first + input.len() {
                return [w.abs(), r.abs()];
            }
            let j = i - first;
            let source = |get| {
                db(
                    average(&input[j - span..j], get),
                    average(&input[j..j + span], get),
                )
            };
            [
                credited(w, source(|d: &Dry| d.weighted)),
                credited(r, source(|d: &Dry| d.raw)),
            ]
        });
        answer.jump = musical_jump(&trial.stems, &input, &dry_old, first, absolute);
        answer.drop_db = Some(rise);
        answer
    }

    pub fn context_delta(&self, before: &Self) -> f32 {
        before
            .context
            .zip(self.context)
            .map_or(0., |(a, b)| (b - a).clamp(-0.18, 0.18))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::Window;
    use super::*;

    fn windows(low: f32, power: f32) -> Dry {
        Dry {
            low,
            weighted: power,
            raw: power,
            body: power,
        }
    }
    #[test]
    fn natural_step_is_not_the_same_as_a_spike_or_drop_in_the_mix() {
        let mut source = vec![windows(25000., 1.); 64];
        source[24..].fill(windows(200000., 5.));
        assert!(source_drop(&source, 24).is_some());
        assert!(credited(6., 6.) < 3.);
        assert_eq!(credited(-6., 6.), 6.);
        assert_eq!(credited(12., 6.), 12.);
        source[32..].fill(windows(25000., 1.));
        assert!(source_drop(&source, 24).is_none());
    }

    #[test]
    fn missing_pre_drop_support_or_double_bass_never_earns_credit() {
        let mut source = vec![windows(25000., 1.); 64];
        source[24..].fill(windows(200000., 5.));
        let output = vec![windows(90000., 1.); 64];
        let mut stems = Stems::default();
        for i in 0..64 {
            let (mut a, mut b) = (Energy::default(), Energy::default());
            a.low = if i < 24 { 90000. } else { 20000. };
            b.low = if i < 24 { 10000. } else { 150000. };
            stems.blocks.push([a, b]);
            stems.mixed_low.push(a.low + b.low);
        }
        let mut render = Render {
            blocks: vec![
                Window {
                    weighted: 1.,
                    raw: 1.,
                    peak: 0.
                };
                64
            ],
            start: 0,
            count: 64,
        };
        assert!(supports_mix(&source, &output, &stems, &render, 0, 24));
        render.blocks[16..20]
            .iter_mut()
            .for_each(|v| v.weighted = 0.01);
        assert!(!supports_mix(&source, &output, &stems, &render, 0, 24));
        render.blocks[16..20]
            .iter_mut()
            .for_each(|v| v.weighted = 1.);
        stems.mixed_low[32..48].fill(600000.);
        assert!(!supports_mix(&source, &output, &stems, &render, 0, 24));
    }
    #[test]
    fn source_foreground_rise_is_not_a_fader_swap() {
        let before = [40000., 10000.];
        let after = [40000., 40000.];
        let dry_before = [40000., 10000.];
        assert!((credited_share(before, after, dry_before, [40000., 40000.]) - 0.09).abs() < 0.01);
        assert!((credited_share(before, after, dry_before, dry_before) - 0.30).abs() < 0.01);
        assert!((credited_share(after, before, [40000., 40000.], dry_before) - 0.30).abs() < 0.01);
    }

    #[test]
    fn dry_bass_drop_is_detected_on_the_actual_callback() {
        use std::f64::consts::TAU;
        let tone = |incoming: bool| {
            (0..10 * RATE)
                .flat_map(|i| {
                    let t = i as f64 / RATE as f64;
                    let bass = if incoming && i >= 3 * RATE {
                        4500.
                    } else {
                        550.
                    };
                    let sample =
                        (bass * (TAU * 85. * t).sin() + 1200. * (TAU * 450. * t).sin()) as i16;
                    [sample.to_le_bytes(), sample.to_le_bytes()].concat()
                })
                .collect::<Vec<_>>()
        };
        let tail = tone(false);
        let head = tone(true);
        let mut plan = Plan::plain(6 * RATE).unwrap();
        plan.info["cue_at"] = 3.0.into();
        let levels = (None, None);
        let (trial, render) = Trial::measure_with_render(&plan, &tail, &head, &levels);
        let measured = Musical::measure(&plan, &tail, &head, &levels, &trial, &render);
        assert!(
            measured.drop_db.is_some_and(|db| db > 6.),
            "{:?}",
            measured.drop_db
        );
        assert!(measured.cost <= trial.cost + 1e-5 && measured.jump <= trial.jump + 1e-5);
    }
}
