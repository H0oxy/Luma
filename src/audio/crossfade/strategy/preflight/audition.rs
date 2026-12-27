//! Compare the actual contribution of each song after EQ and effects.
//! A level meter on the sum cannot see two equally loud parts trade
//! places abruptly. Keep timing fixed throughout these trials.
use super::super::{Energy, measure::Bands, volume::power};
use super::{FRAME, HOP, Levels, Plan, RATE, Render, smooth};
use crate::audio::crossfade::blend::{Filter, Sweep};

mod center;
mod release;
mod sections;
pub(in crate::audio::crossfade) use release::foreground_release;
mod spectral;
pub(in crate::audio::crossfade) use sections::{best_pickup, phrase_bass};
pub(in crate::audio::crossfade) use spectral::spectral_mix;
#[cfg(test)]
mod tests;
mod tone;

#[derive(Default)]
struct Stems {
    bands: [Bands; 2],
    energy: [Energy; 2],
    blocks: Vec<[Energy; 2]>,
    mixed_low: Vec<f32>,
    low_sum: f32,
    frames: usize,
    peak: f32,
}

impl Stems {
    fn push(&mut self, a: [f32; 2], b: [f32; 2]) {
        self.bands[0].accumulate(a, &mut self.energy[0]);
        self.bands[1].accumulate(b, &mut self.energy[1]);
        for ch in 0..2 {
            self.low_sum += (self.bands[0].low[ch] + self.bands[1].low[ch]).powi(2);
            self.peak = self.peak.max((a[ch] + b[ch]).abs());
        }
        self.frames += 1;
        if self.frames == HOP {
            self.blocks
                .push(std::mem::take(&mut self.energy).map(|v| v.mean(HOP)));
            self.mixed_low
                .push(std::mem::take(&mut self.low_sum) / (2 * HOP) as f32);
            self.frames = 0;
        }
    }

    fn local(&self, i: usize) -> [Energy; 2] {
        let w = &self.blocks[i.saturating_sub(4)..(i + 5).min(self.blocks.len())];
        [0, 1].map(|side| Energy::mean_blocks(w.iter().map(|p| p[side])))
    }
}

pub(super) struct Trial {
    stems: Stems,
    cost: f32,
    continuity: f32,
    steps: [f32; 2],
    jump: f32,
    collision: f32,
    score: f32,
}

impl Trial {
    fn measure(plan: &Plan, tail: &[u8], head: &[u8], levels: &Levels) -> Self {
        Self::measure_with_render(plan, tail, head, levels).0
    }

    fn measure_with_render(
        plan: &Plan,
        tail: &[u8],
        head: &[u8],
        levels: &Levels,
    ) -> (Self, Render) {
        let mut stems = Stems::default();
        let mix = Render::inspect(plan, tail, head, levels, plan.frames, |a, b| {
            stems.push(a, b)
        });
        let (cost, steps) = mix.changes();
        let n = stems.blocks.len();
        let mut share = Vec::with_capacity(n);
        let mut collision = 0.;
        let mut reversal = 0.;
        let mut jump = 0f32;
        for i in 0..n {
            let [a, b] = stems.local(i);
            let sum = power(a) + power(b);
            let previous = share.last().copied().unwrap_or(0.);
            // Ignore rests. Ducking both parts should never improve a score.
            let fraction = if sum > 100. * 100. {
                power(b) / sum
            } else {
                previous
            };
            share.push(fraction);
            if i >= 8 {
                jump = jump.max((fraction - share[i - 8]).abs());
            }
            reversal += (previous - fraction).max(0.);
            if a.foreground() && b.foreground() {
                collision += a.mid.min(b.mid) / (a.mid + b.mid);
            }
        }
        collision /= n as f32;
        let score = cost + 3. * jump + 1.5 * reversal + 4. * collision;
        (
            Self {
                stems,
                cost,
                continuity: mix.continuity(),
                steps,
                jump,
                collision,
                score,
            },
            mix,
        )
    }

    fn preserves_levels(&self, base: &Self) -> bool {
        self.cost <= base.cost + 0.1
            && self
                .steps
                .iter()
                .zip(base.steps)
                .all(|(&x, y)| x <= y + 0.1)
            && self.jump <= base.jump + 0.035
            && self.collision <= base.collision + 0.012
            && self.stems.peak <= base.stems.peak.max(31000.)
    }

    fn improves(&self, base: &Self) -> bool {
        self.preserves_levels(base) && self.score + 0.18 < base.score
    }

    // Aim for a gradual transfer of listening-band energy. Preserve the
    // local power sum when possible, without chasing individual notes.
    fn balance(&self, plan: &mut Plan, conserve: bool) -> bool {
        let n = self.stems.blocks.len();
        let mut db = vec![[0f32; 2]; n + 1];
        for (i, row) in db.iter_mut().enumerate().take(n).skip(1) {
            let [a, b] = self.stems.local(i).map(power);
            if a.min(b) < 70. * 70. {
                continue;
            }
            let t = i as f32 / n as f32;
            let share = smooth(t);
            let weight = smooth(i.min(n - i) as f32 / 12.);
            let boost = if self.stems.peak < 26000. { 2. } else { 0. };
            for (v, ratio) in row
                .iter_mut()
                .zip([(1. - share) * (a + b) / a, share * (a + b) / b])
            {
                // Correct 70% of the power mismatch in decibels.
                *v = weight * (7. * ratio.log10()).clamp(-5., boost);
            }
        }
        let peak = self.apply_balance(plan, db, conserve);
        plan.info["balance_db"] = peak.into();
        peak >= 0.6
    }

    fn apply_balance(&self, plan: &mut Plan, mut db: Vec<[f32; 2]>, conserve: bool) -> f32 {
        let n = self.stems.blocks.len();
        // Limit both slopes to 4 dB/s, then smooth the corners.
        let limit = |last: [f32; 2], pair: &mut [f32; 2]| {
            for (v, p) in pair.iter_mut().zip(last) {
                *v = v.clamp(p - 0.2, p + 0.2);
            }
            *pair
        };
        db[1..n].iter_mut().fold([0.; 2], limit);
        db[1..n].iter_mut().rev().fold([0.; 2], limit);
        let count = plan.curve.len() - 1;
        let mut peak = 0f32;
        for (i, row) in plan.curve.iter_mut().enumerate().take(count).skip(1) {
            let pos = i as f32 * n as f32 / count as f32;
            let k = (pos as usize).min(n - 1);
            let mut offsets = [0.; 2];
            for (s, value) in offsets.iter_mut().enumerate() {
                let mean = |at: usize| {
                    let range = &db[at.saturating_sub(4)..(at + 5).min(n + 1)];
                    range.iter().map(|v| v[s]).sum::<f32>() / range.len() as f32
                        * smooth(at.min(n - at) as f32 / 8.)
                };
                *value = mean(k) + (mean(k + 1) - mean(k)) * pos.fract();
            }
            if conserve {
                // Recheck local power after limiting the individual ramps.
                // With a flat sum, even a small new dip can spoil the swap.
                let left = self.stems.local(k).map(power);
                let right = self.stems.local((k + 1).min(n - 1)).map(power);
                let [a, b] = [0, 1].map(|s| left[s] + (right[s] - left[s]) * pos.fract());
                offsets = redistribute(a, b, offsets);
            }
            for (s, delta) in offsets.into_iter().enumerate() {
                peak = peak.max(delta.abs());
                let gain = 10f32.powf(delta / 20.);
                row[s] *= gain;
                row[s + 2] *= gain;
            }
        }
        peak
    }
}

fn redistribute(a: f32, b: f32, offsets: [f32; 2]) -> [f32; 2] {
    if a.min(b) <= 1. {
        return [0.; 2];
    }
    let [x, y] = offsets.map(|v| 10f32.powf(v / 10.));
    let norm = (a + b) / (a * x + b * y);
    // Transfer the same amount of power in opposite directions.
    // Both gains must remain inside the original -5 to +2 dB limits.
    let cut = 1. - 10f32.powf(-5. / 10.);
    let boost = 10f32.powf(2. / 10.) - 1.;
    let shift = (a * (norm * x - 1.)).clamp(-(cut * a).min(boost * b), (boost * a).min(cut * b));
    [
        10. * (1. + shift / a).log10(),
        10. * (1. - shift / b).log10(),
    ]
}

// Timing alternatives share a single reference. The musical score is a
// soft preference; the actual stereo render must pass independent guards.
pub(in crate::audio::crossfade) fn best_dj(
    base: &Plan,
    base_music: f32,
    candidates: impl Iterator<Item = (f32, Plan)>,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) -> Option<Plan> {
    let original = Trial::measure(base, tail, head, levels);
    let score = |t: &Trial, music: f32| t.score + music + 0.45 * masking(&t.stems);
    let valid = |t: &Trial| {
        t.cost <= original.cost + 0.20
            && t.steps
                .iter()
                .zip(original.steps)
                .all(|(&a, b)| a <= b + 0.30)
            && t.jump <= original.jump + 0.08
            && t.collision <= original.collision + 0.02
            && t.stems.peak <= original.stems.peak.max(31000.)
    };
    let baseline = score(&original, base_music);
    let context = crate::audio::crossfade::analysis::dj::phrase_context(base, tail, head);
    let mut best = baseline;
    let mut selected = None;
    let mut balance_trial_available = true;
    for (mut music, mut plan) in candidates {
        if let Some(before) = context
            && let Some(after) =
                crate::audio::crossfade::analysis::dj::phrase_context(&plan, tail, head)
        {
            music += (after - before).clamp(-0.18, 0.18);
        }
        let mut trial = Trial::measure(&plan, tail, head, levels);
        let mut value = score(&trial, music);
        // A promising musical match may have a slightly abrupt transfer
        // of the foreground even with a smooth total. Try the existing
        // independent, power-preserving ramp once across the shortlist.
        if balance_trial_available
            && value + 0.18 < best
            && !valid(&trial)
            && trial.jump > original.jump + 0.05
            && trial.cost <= original.cost + 0.20
        {
            balance_trial_available = false;
            let mut smoother = plan.clone();
            if trial.balance(&mut smoother, true) {
                let t = Trial::measure(&smoother, tail, head, levels);
                let candidate = score(&t, music);
                if candidate < value && valid(&t) {
                    plan = smoother;
                    trial = t;
                    value = candidate;
                }
            }
        }
        if value + 0.18 < best && valid(&trial) {
            best = value;
            selected = Some((plan, music, trial));
        }
    }
    let (mut plan, music, trial) = selected?;
    // Only the winner can try an additional foreground adjustment.
    // Recheck the new curve against the original reference as well.
    if masking(&trial.stems) > 0.8 {
        let mut separated = plan.clone();
        separate(&mut separated, &trial, tail, head, levels);
        if separated.info["separation_db"] != plan.info["separation_db"] {
            let t = Trial::measure(&separated, tail, head, levels);
            let value = score(&t, music);
            if value < best && valid(&t) {
                plan = separated;
                best = value;
            }
        }
    }
    plan.info["dj_improvement"] = (baseline - best).into();
    Some(plan)
}

// Measure actual filtered low-band energy, not just the two displayed
// gain curves. Fifty-millisecond blocks keep the handoff itself visible.
fn bass_overlap(stems: &Stems) -> f32 {
    stems
        .blocks
        .iter()
        .map(|[a, b]| {
            let lo = a.low.min(b.low);
            let hi = a.low.max(b.low);
            if lo < 180. * 180. || lo < 0.06 * a.power().min(b.power()) {
                0.
            } else {
                lo / hi.max(1.)
            }
        })
        .sum::<f32>()
        * HOP as f32
        / RATE as f32
}

fn bass_dip(stems: &Stems, pivot: f32) -> f32 {
    let n = stems.blocks.len();
    let at = (n as f32 * pivot).round() as usize;
    if at < 12 || at + 12 > n {
        return 0.;
    }
    let energy = |range: std::ops::Range<usize>| {
        let len = range.len() as f32;
        stems.mixed_low[range].iter().copied().sum::<f32>() / len
    };
    let before = energy(at - 12..at - 6);
    let after = energy(at + 6..at + 12);
    let floor = (at - 5..at + 2)
        .map(|i| energy(i..i + 4))
        .fold(f32::INFINITY, f32::min);
    let reference = before.min(after);
    if reference < 180. * 180. {
        return 0.;
    }
    (10. * (reference / floor.max(1.)).log10()).max(0.)
}

// A more definite low-end transfer follows the already selected cue.
// Never retime, change the source ranges, boost bass or alter main faders.
pub(in crate::audio::crossfade) fn focus_bass(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) {
    if plan.frames < 2 * RATE
        || plan.info["bass"] != true
        || plan.info.get("vocal_after").is_some()
        || plan.info.get("loop_beats").is_some()
        || plan.info.get("mix_reference").is_some()
        || plan.info["volume_mode"] == "carry"
        || plan.target() + RATE > tail.len() / FRAME
    {
        return;
    }
    let Some(pivot) = plan.info["pivot"].as_f64().filter(|v| v.is_finite()) else {
        return;
    };
    let Some(old_width) = plan.info["bass_width"]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.)
    else {
        return;
    };
    let seconds = plan.frames as f32 / RATE as f32;
    let rhythmic = plan.info["matched"] == true || plan.info["dj_strategy"] == "relay";
    let width_seconds = if rhythmic {
        plan.info["bpm_in"]
            .as_f64()
            .filter(|v| *v > 0.)
            .map_or(0.20, |bpm| (0.36 * 60. / bpm).clamp(0.075, 0.22)) as f32
    } else {
        0.38
    };
    let width = (width_seconds / seconds).clamp(0.015, 0.22);
    let anchor = if rhythmic {
        // The existing rhythmic exchange finishes on the incoming attack.
        let end = (pivot + old_width * 0.5) as f32;
        plan.center_beat
            .filter(|(t, _)| (*t - end).abs() < 0.09)
            .map_or(end, |p| p.0)
    } else {
        pivot as f32
    };
    if !(0.18..=0.82).contains(&anchor) {
        return;
    }
    let new_pivot = if rhythmic {
        anchor - width * 0.5
    } else {
        anchor
    };
    // Avoid even a private render when already only one bass is audible.
    let overlap = plan
        .curve
        .iter()
        .map(|[a, b, x, y]| {
            let lo = (a - x).min(b - y).max(0.);
            lo * lo
        })
        .sum::<f32>()
        / plan.curve.len() as f32
        * seconds;
    if overlap < 0.045 {
        return;
    }
    let old = Trial::measure(plan, tail, head, levels);
    let clash = bass_overlap(&old.stems);
    if clash < 0.08 {
        return;
    }
    let mut candidate = plan.clone();
    let n = candidate.curve.len() - 1;
    for (i, [a, b, x, y]) in candidate.curve.iter_mut().enumerate() {
        let t = i as f32 / n as f32;
        let k = smooth(0.5 + (t - new_pivot) / width);
        let (input, output) = (k * std::f32::consts::FRAC_PI_2).sin_cos();
        *x = *a * (1. - output);
        *y = *b * (1. - input);
    }
    candidate.info["pivot"] = new_pivot.into();
    candidate.info["bass_width"] = width.into();
    if candidate.info["eq_mode"] != "three_band" {
        candidate.info["eq_mode"] = (if new_pivot < 0.38 {
            "early"
        } else if new_pivot > 0.62 {
            "late"
        } else {
            "middle"
        })
        .into();
    }
    let check = Trial::measure(&candidate, tail, head, levels);
    let remaining = bass_overlap(&check.stems);
    if remaining + 0.04 < clash
        && remaining < 0.85 * clash
        && bass_dip(&check.stems, new_pivot) <= bass_dip(&old.stems, new_pivot) + 0.6
        && check.cost <= old.cost + 0.25
        && check
            .steps
            .iter()
            .zip(old.steps)
            .all(|(&x, y)| x <= y + 0.40)
        && check.jump <= old.jump + 0.08
        && check.collision <= old.collision + 0.02
        && check.stems.peak <= old.stems.peak.max(31000.)
    {
        candidate.info["bass_focus"] = true.into();
        *plan = candidate;
    }
}

pub(in crate::audio::crossfade) fn audition(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) {
    if plan.frames < 5 * RATE / 2
        || plan.target() + 2 * RATE > tail.len() / FRAME
        || plan.info["simple"] == true
        || plan.info.get("vocal_after").is_some()
        || matches!(plan.info["volume_mode"].as_str(), Some("lead" | "carry"))
        || plan.info.get("loop_beats").is_some()
    {
        return;
    }
    let locked = matches!(plan.info["volume_mode"].as_str(), Some("drums" | "phrase"));
    if locked && plan.frames < 4 * RATE && plan.center_beat.is_none() {
        return;
    }
    let measure = |p: &Plan| Trial::measure(p, tail, head, levels);
    let base = measure(plan);
    if locked || (base.jump < 0.3 && base.collision < 0.04 && base.cost < 2.5) {
        if !center::select(plan, &base, tail, head, levels) {
            tone::match_edges(plan, &base, tail, head, levels);
        }
        return;
    }
    let mut best = base.score;
    let mut winner = None;
    let mut consider = |p: Plan| {
        let trial = measure(&p);
        if trial.improves(&base) && trial.score < best {
            best = trial.score;
            winner = Some((p, trial));
        }
    };
    let mut balanced = plan.clone();
    let changed = base.balance(&mut balanced, false);
    if changed {
        consider(balanced.clone());
        if base.stems.peak < 26000. {
            let mut steady = plan.clone();
            if base.balance(&mut steady, true) {
                consider(steady);
            }
        }
    }
    if plan.processing.effect.is_some() || plan.sweep.is_some() {
        let mut dry = plan.clone();
        dry.processing.effect = None;
        dry.sweep = None;
        for key in ["effect", "filter_mode"] {
            dry.info.as_object_mut().unwrap().remove(key);
        }
        consider(dry);
    }
    if plan.processing.treble.is_none() {
        let middle = base.stems.blocks.len() / 2;
        let [a, b] = base.stems.local(middle);
        let filter = match (a.brightness() > 0.08, b.brightness() > 0.08) {
            (true, true) => Filter::LowBoth,
            (true, false) => Filter::HighInLowOut,
            (false, true) => Filter::LowInHighOut,
            _ => Filter::HighBoth,
        };
        for filter in [filter, Filter::LowInHighOut] {
            if plan.info["filter_mode"] == filter.name() {
                continue;
            }
            let mut filtered = if changed {
                balanced.clone()
            } else {
                plan.clone()
            };
            filtered.info["filter_mode"] = filter.name().into();
            filtered.sweep = Some(Sweep::new(filter, 0.5, filtered.curve.len()));
            consider(filtered);
            if filter == Filter::LowInHighOut {
                break;
            }
        }
    }
    let current = if let Some((selected, trial)) = winner {
        *plan = selected;
        trial
    } else {
        base
    };
    if !center::select(plan, &current, tail, head, levels) {
        tone::match_edges(plan, &current, tail, head, levels);
    }
    if plan.frames >= 4 * RATE && current.jump < 0.43 && masking(&current.stems) > 0.6 {
        let final_mix = measure(plan);
        separate(plan, &final_mix, tail, head, levels);
    }
}

// A wide pad or doubled voice can occupy the same band as the lead
// without sitting in the stereo centre. Count seconds of competing
// midrange at comparable levels, separately from the joint loudness.
fn masking(stems: &Stems) -> f32 {
    let mut total = 0.;
    for i in 0..stems.blocks.len() {
        let [a, b] = stems.local(i);
        if a.mid.min(b.mid) < 250. * 250.
            || a.mid < 0.18 * a.power()
            || b.mid < 0.18 * b.power()
            || !(a.foreground()
                || b.foreground()
                || (a.mid > 0.42 * a.power() && b.mid > 0.42 * b.power()))
        {
            continue;
        }
        total += a.mid.min(b.mid) / a.mid.max(b.mid);
    }
    total * HOP as f32 / RATE as f32
}

fn separate(plan: &mut Plan, base: &Trial, tail: &[u8], head: &[u8], levels: &Levels) {
    let risk = masking(&base.stems);
    // A brief shared note is harmless. Avoid undoing a gain ramp
    // which already rescued an abrupt handoff.
    if risk < 0.8 || plan.frames < 4 * RATE || plan.processing.effect.is_some() {
        return;
    }
    let mut other = plan.clone();
    let blocks = base.stems.blocks.len();
    let hit = plan.center_beat.map_or(0.5, |p| p.0);
    // Keep both rhythms, but bring only one part to the foreground
    // on either side of the swap. Preserve the observed power sum.
    let db = (0..=blocks)
        .map(|i| {
            let t = i as f32 / blocks as f32;
            let delta =
                4. * (2. * smooth(0.5 + (t - hit) / 0.38) - 1.) * smooth(t.min(1. - t) / 0.24);
            [-delta, delta]
        })
        .collect();
    let peak = base.apply_balance(&mut other, db, true);
    let trial = Trial::measure(&other, tail, head, levels);
    let next = masking(&trial.stems);
    if next < risk * 0.8
        && trial.cost <= base.cost + 0.22
        && trial
            .steps
            .iter()
            .zip(base.steps)
            .all(|(&x, y)| x <= y + 0.45)
        && trial.jump <= (base.jump + 0.18).min(0.43)
        && trial.stems.peak <= base.stems.peak.max(31000.)
    {
        other.info["separation_db"] = peak.into();
        *plan = other;
    }
}

// For incompatible clocks the reference sample clusters around 2.5 and
// 5 seconds. Compare both locally instead of stretching either recording.
pub(super) fn unaligned(
    local: &Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
    mut candidate: impl FnMut(usize) -> Option<Plan>,
) -> Option<Plan> {
    if local.frames < 4 * RATE
        || local.info["matched"] == true
        || local.info.get("loop_beats").is_some()
        || local.info["volume_mode"] == "carry"
        || local.target() + RATE * 2 > tail.len() / FRAME
    {
        return None;
    }
    let x = local.info["bpm_out"].as_f64()?;
    let y = local.info["bpm_in"].as_f64()?;
    let ratio = x.max(y) / x.min(y);
    if ratio <= 1.08 || (ratio - 2.).abs() < 0.12 {
        return None;
    }
    let trial = Trial::measure(local, tail, head, levels);
    let crowd = |trial: &Trial| {
        let mut clash = 0.;
        for i in 0..trial.stems.blocks.len() {
            let [a, b] = trial.stems.local(i);
            let low = a.power().min(b.power());
            if low > 250. * 250. {
                clash += low / a.power().max(b.power());
            }
        }
        masking(&trial.stems) + 0.6 * clash * HOP as f32 / RATE as f32
    };
    let old = crowd(&trial);
    if old < 0.45 {
        return None;
    }
    let best = trial.score + old;
    for limit in [5 * RATE, 5 * RATE / 2] {
        // Preserve the longer exchange when it already clears the
        // clash. A two-and-a-half-second exit needs strong competition.
        if limit + RATE / 3 > local.frames
            || (limit < 3 * RATE && (old < 1.2 || trial.collision < 0.02))
        {
            continue;
        }
        let Some(mut other) = candidate(limit) else {
            continue;
        };
        if other.frames != limit
            || other.leading != local.leading
            || other.trailing != local.trailing
            || other.info.get("loop_beats").is_some()
        {
            continue;
        }
        Render::new(&other, tail, head, levels).contour_above(&mut other, 1.5);
        let test = Trial::measure(&other, tail, head, levels);
        let overlap = crowd(&test);
        let score = test.score + overlap;
        if score + 0.12 < best
            && overlap + 0.18 < old
            && test.jump <= trial.jump + 0.14
            && test.stems.peak <= trial.stems.peak.max(31000.)
            && test
                .steps
                .iter()
                .zip(trial.steps)
                .all(|(&x, y)| x <= y + 0.45)
        {
            return Some(other);
        }
    }
    None
}

pub(super) fn crowded(plan: &Plan, tail: &[u8], head: &[u8], levels: &Levels) -> Option<Trial> {
    let trial = Trial::measure(plan, tail, head, levels);
    (masking(&trial.stems) > 0.8).then_some(trial)
}

impl Trial {
    pub(super) fn prefers_shorter(
        &self,
        other: &mut Plan,
        tail: &[u8],
        head: &[u8],
        levels: &Levels,
    ) -> bool {
        Render::new(other, tail, head, levels).contour_above(other, 1.5);
        let next = Trial::measure(other, tail, head, levels);
        let saved = masking(&self.stems) - masking(&next.stems);
        saved > 0.38
            && next.score < self.score + saved.min(1.) * 0.65
            && next.stems.peak <= self.stems.peak.max(31000.)
            && next
                .steps
                .iter()
                .zip(self.steps)
                .all(|(&x, y)| x <= y + 0.45)
            && next.jump <= self.jump + 0.15
    }
}

#[cfg(test)]
pub(in crate::audio::crossfade) use spectral::experimental_relay;
