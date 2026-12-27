//! Filter-led and independent-band exchanges use the same musical cue,
//! source frames, recovery and existing device mixer as the reference.
use super::{
    Filter, Levels, Plan, RATE, Stems, Sweep, Trial, bass_dip, bass_overlap, masking, power, smooth,
};
use crate::audio::crossfade::{
    FRAME,
    strategy::equalizer::{BassSplit, Treble},
};

#[derive(Clone, Copy)]
enum Shape {
    Filter(Filter),
    Balanced,
    Bands,
    BassOnly,
    CueBass,
}

fn shape(plan: &mut Plan, hit: f32, period: f32, rhythmic: bool, mode: Shape) {
    plan.processing.bass = Some(BassSplit::default());
    let n = plan.curve.len() - 1;
    let seconds = plan.frames as f32 / RATE as f32;
    let width = if rhythmic {
        (0.36 * period * seconds).clamp(0.075, 0.22)
    } else {
        0.38
    } / seconds;
    let pivot = if rhythmic { hit - width * 0.5 } else { hit };
    let edge = (0.25 / seconds).min(0.10);
    let [start, _, ..] = plan.curve[0];
    let [_, end, ..] = plan.curve[n];
    for (i, row) in plan.curve.iter_mut().enumerate().take(n).skip(1) {
        let t = i as f32 / n as f32;
        // Only de-click the edges; the frequency split owns the handoff.
        let old = match mode {
            Shape::Filter(Filter::HighIn | Filter::LowIn) => smooth((1. - t) / (1. - hit)),
            _ => smooth((1. - t) / edge),
        };
        let new = match mode {
            Shape::Filter(Filter::HighOut | Filter::LowOut) => smooth(t / hit),
            _ => smooth(t / edge),
        };
        let room = if matches!(mode, Shape::Filter(_) | Shape::Balanced) {
            (1. + 0.6 * (old * new).powi(2)).sqrt().recip()
        } else {
            1.
        };
        let (a, b) = match mode {
            Shape::BassOnly | Shape::CueBass => (row[0], row[1]),
            // Let the filters carry the extra musical overlap without
            // forcing both faders to full gain on dense recordings.
            Shape::Balanced => (
                0.65 * row[0] + 0.35 * start * old * room,
                0.65 * row[1] + 0.35 * end * new * room,
            ),
            _ => (start * old * room, end * new * room),
        };

        let transfer = smooth(0.5 + (t - pivot) / width);
        let (low_in, low_out) = (transfer * std::f32::consts::FRAC_PI_2).sin_cos();
        *row = [a, b, a * (1. - low_out.max(0.)), b * (1. - low_in)];
    }
    plan.info["bass"] = true.into();
    plan.info["bass_focus"] = true.into();
    plan.info["pivot"] = pivot.into();
    plan.info["bass_width"] = width.into();
    if matches!(mode, Shape::BassOnly | Shape::CueBass) {
        // Keep the existing main and upper-band controls; sharpen only
        // low-band authority and compare the resulting stereo waveform.
        plan.info["spectral_mix"] = "bass".into();
        return;
    }
    // A selected sweep is dry at the low-band handoff. Its high-pass
    // side is restricted to the track that does not own the bass.
    plan.processing.treble = None;
    plan.sweep = None;
    for key in [
        "filter_mode",
        "filter_curve",
        "tone_match",
        "center_swap",
        "contour_db",
        "balance_db",
        "separation_db",
    ] {
        plan.info.as_object_mut().unwrap().remove(key);
    }
    match mode {
        Shape::Filter(_) | Shape::Balanced => {
            let filter = match mode {
                Shape::Filter(f) => f,
                _ => Filter::HighBoth,
            };
            plan.sweep = Some(if matches!(mode, Shape::Balanced) {
                Sweep::with_strength(filter, hit, n + 1, 0.55)
            } else {
                Sweep::new(filter, hit, n + 1)
            });
            plan.info["filter_mode"] = filter.name().into();
            plan.info["eq_mode"] = "middle".into();
            plan.info["spectral_mix"] = "filter".into();
        }
        Shape::Bands => {
            plan.processing.treble = Some(Treble::spectral(n, hit, period, 1.));
            plan.info["eq_mode"] = "three_band".into();
            plan.info["spectral_mix"] = "bands".into();
        }
        Shape::BassOnly | Shape::CueBass => unreachable!(),
    }
    plan.info["volume_mode"] = "spectral".into();
}

// Treat the deliberately short bass relay independently from the audible
// movement of voices and instruments in the upper bands.
fn foreground(stems: &Stems) -> (f32, f32) {
    let mut shares = Vec::with_capacity(stems.blocks.len());
    let mut jump = 0f32;
    let mut reverse = 0.;
    for i in 0..stems.blocks.len() {
        let [a, b] = stems.local(i).map(|e| e.mid + 1.6 * e.high);
        let last = shares.last().copied().unwrap_or(0.);
        let share = if a + b > 100. * 100. {
            b / (a + b)
        } else {
            last
        };
        if i >= 8 {
            jump = jump.max((share - shares[i - 8]).abs());
        }
        reverse += (last - share).max(0.);
        shares.push(share);
    }
    (jump, reverse)
}

// Match the reference's local listening-band power, not a fictional flat
// line. Both faders share the correction, leaving the band handoff intact.
fn match_level(plan: &mut Plan, base: &Trial, trial: &Trial) -> bool {
    let n = trial.stems.blocks.len();
    let boost = if trial.stems.peak < 26000. { 2. } else { 0. };
    let offsets = (0..=n)
        .map(|i| {
            if i == 0 || i == n {
                return [0.; 2];
            }
            let target = base.stems.local(i).into_iter().map(power).sum::<f32>();
            let current = trial.stems.local(i).into_iter().map(power).sum::<f32>();
            if target.min(current) < 120. * 120. {
                return [0.; 2];
            }
            let db = (8. * (target / current).log10()).clamp(-4., boost);
            [db; 2]
        })
        .collect();
    let peak = trial.apply_balance(plan, offsets, false);
    if peak >= 0.45 {
        plan.info["contour_db"] = peak.into();
        true
    } else {
        false
    }
}

pub(in crate::audio::crossfade) fn spectral_mix(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) {
    let rhythmic = plan.info["matched"] == true;
    let Some((hit, period)) = (if rhythmic {
        plan.center_beat
    } else {
        // With no confirmed grid keep the existing low-band cue; only
        // compare the gentler three-band path, never invent a beat.
        plan.info["pivot"].as_f64().map(|p| (p as f32, 0.18))
    }) else {
        return;
    };
    if plan.info["simple"] == true
        || plan.frames < 5 * RATE / 2
        || plan.info["bass"] != true
        || plan.target() + RATE > tail.len() / FRAME
        || plan.leading + plan.frames + RATE > head.len() / FRAME
        || plan.processing.effect.is_some()
        || plan.info.get("vocal_after").is_some()
        || plan.info.get("loop_beats").is_some()
        || plan.info.get("mix_reference").is_some()
        || plan.info["volume_mode"] == "carry"
        || !(0.25..=0.75).contains(&hit)
        || !(0.015..=0.21).contains(&period)
        || plan.info["pivot"]
            .as_f64()
            .is_some_and(|p| (p - f64::from(hit)).abs() > 0.14)
    {
        return;
    }
    let cue = plan.info["cue_at"]
        .as_f64()
        .map(|at| ((at - plan.offset()) / (plan.frames as f64 / RATE as f64)) as f32)
        .filter(|&t| (0.25..=0.75).contains(&t));
    // Keep the measured incoming landmark separate from both clocks'
    // synchronization. A low-band relay may follow that attack without
    // declaring the two tracks beat-matched.
    let measure_at = cue.unwrap_or(hit);
    let base = Trial::measure(plan, tail, head, levels);
    let score = |t: &Trial| {
        let (jump, reverse) = foreground(&t.stems);
        t.cost
            + 2.5 * jump
            + 1.5 * reverse
            + 4. * t.collision
            + 0.90 * masking(&t.stems)
            + 0.80 * bass_overlap(&t.stems)
            + 0.15 * bass_dip(&t.stems, measure_at)
    };
    let base_foreground = foreground(&base.stems).0;
    let base_mask = masking(&base.stems);
    let base_bass = bass_overlap(&base.stems);
    let base_dip = bass_dip(&base.stems, measure_at);
    let valid = |check: &Trial| {
        check.cost <= base.cost + 0.40
            && check
                .steps
                .iter()
                .zip(base.steps)
                .all(|(&x, y)| x <= y + 0.45)
            && foreground(&check.stems).0
                <= (base_foreground
                    + if rhythmic
                        && check.cost <= base.cost + 0.20
                        && masking(&check.stems) + 0.20 < base_mask
                    {
                        0.20
                    } else {
                        0.12
                    })
                .min(base_foreground.max(0.35))
            && check.collision <= base.collision + 0.018
            && masking(&check.stems) <= base_mask + 0.10
            && bass_overlap(&check.stems) <= base_bass + 0.05
            && bass_dip(&check.stems, measure_at) <= base_dip + 0.6
            && check.stems.peak <= base.stems.peak.max(31000.)
    };
    let mut best = score(&base);
    let mut picked = None;
    let mut correction_available = true;
    let filter = match plan.info["filter_mode"].as_str() {
        Some("high_both") => Filter::HighBoth,
        Some("high_in") => Filter::HighIn,
        Some("high_out") => Filter::HighOut,
        Some("low_in") => Filter::LowIn,
        Some("low_out") => Filter::LowOut,
        Some("low_in_high_out") => Filter::LowInHighOut,
        Some("high_in_low_out") => Filter::HighInLowOut,
        _ => Filter::LowBoth,
    };
    for mode in [
        Shape::Balanced,
        Shape::Filter(filter),
        Shape::Bands,
        Shape::BassOnly,
        Shape::CueBass,
    ] {
        // If a full spectral attempt was rejected, try its cleaner bass
        // split with the existing gain and filter arrangement untouched.
        if matches!(mode, Shape::BassOnly) && (picked.is_some() || base_bass < 0.08) {
            continue;
        }
        if !rhythmic
            && (matches!(mode, Shape::Filter(_))
                || matches!(mode, Shape::Balanced) && cue.is_none())
        {
            continue;
        }
        let (position, anchored) = if matches!(mode, Shape::Balanced) && !rhythmic {
            // A measured musical entrance can support a modest high-pass
            // relay even without a verified two-source rhythm lock.
            (cue.unwrap(), true)
        } else if matches!(mode, Shape::CueBass) {
            let Some(t) = cue.filter(|&t| (hit - t).abs() > 0.07) else {
                continue;
            };
            (t, true)
        } else {
            (hit, rhythmic)
        };
        let mut candidate = plan.clone();
        shape(&mut candidate, position, period, anchored, mode);
        let mut check = Trial::measure(&candidate, tail, head, levels);
        let mut value = score(&check);
        // Try one shared correction, and only if there is already a useful
        // reduction in masking or bass overlap. Always audition it again.
        if correction_available
            && !valid(&check)
            && (masking(&check.stems) + 0.18 < base_mask
                || bass_overlap(&check.stems) + 0.12 < base_bass)
            && check.cost <= base.cost + 3.2
            && masking(&check.stems) <= base_mask + 0.15
            && bass_overlap(&check.stems) <= base_bass + 0.06
            && check.collision <= base.collision + 0.018
        {
            correction_available = false;
            let mut adjusted = candidate.clone();
            if match_level(&mut adjusted, &base, &check) {
                let measured = Trial::measure(&adjusted, tail, head, levels);
                let next = score(&measured);
                #[cfg(test)]
                if std::env::var_os("LUMA_SPECTRAL_TRACE").is_some() {
                    println!(
                        "  corrected {} cost {:.2}, steps {:?}, foreground {:.2}, score {:.2}, valid {}",
                        adjusted.info["spectral_mix"],
                        measured.cost,
                        measured.steps,
                        foreground(&measured.stems).0,
                        next,
                        valid(&measured)
                    );
                }
                if valid(&measured) && next < value {
                    candidate = adjusted;
                    check = measured;
                    value = next;
                }
            }
        }
        #[cfg(test)]
        if std::env::var_os("LUMA_SPECTRAL_TRACE").is_some() {
            println!(
                "  {}{} score {:.2}->{:.2}, cost {:.2}->{:.2}, steps {:?}->{:?}, jump {:.2}->{:.2}, foreground {:.2}->{:.2}, collision {:.3}->{:.3}, mid {:.2}->{:.2}, bass {:.2}->{:.2}, dip {:.2}->{:.2}, peak {:.0}->{:.0}",
                candidate.info["spectral_mix"],
                if matches!(mode, Shape::Balanced) {
                    " (balanced)"
                } else {
                    ""
                },
                score(&base),
                value,
                base.cost,
                check.cost,
                base.steps,
                check.steps,
                base.jump,
                check.jump,
                base_foreground,
                foreground(&check.stems).0,
                base.collision,
                check.collision,
                masking(&base.stems),
                masking(&check.stems),
                bass_overlap(&base.stems),
                bass_overlap(&check.stems),
                bass_dip(&base.stems, measure_at),
                bass_dip(&check.stems, measure_at),
                base.stems.peak,
                check.stems.peak
            );
        }
        // Judge the combined EQ/volume/filters in stereo, not merely
        // their intended shapes. A quiet intro is not a reason to boost it.
        let bass_improved = bass_overlap(&check.stems) + 0.05 < base_bass
            || bass_dip(&check.stems, measure_at) + 0.5 < base_dip;
        if value + 0.10 < best
            && valid(&check)
            && (!matches!(mode, Shape::BassOnly | Shape::CueBass) || bass_improved)
        {
            best = value;
            picked = Some(candidate);
        }
    }
    // The existing spectral winner determines which filter, if any, fits.
    // Compare one stronger cutoff sweep without moving either source,
    // changing the faders or forcing a filter onto an unmetered passage.
    let reference = picked.as_ref().unwrap_or(plan);
    if rhythmic && let Some(sweep) = reference.sweep.as_ref().and_then(Sweep::progressive) {
        let mut candidate = reference.clone();
        candidate.sweep = Some(sweep);
        let check = Trial::measure(&candidate, tail, head, levels);
        if valid(&check) && score(&check) + 0.12 < best {
            candidate.info["filter_curve"] = "cutoff".into();
            picked = Some(candidate);
        }
    }
    if let Some(candidate) = picked {
        *plan = candidate;
    }
}

#[cfg(test)]
mod tests;

// Offline only: audition the sharp and mirrored forms on the actual
// pair. Never prefer a large level hole merely to make the swap obvious.
#[cfg(test)]
pub(in crate::audio::crossfade) fn experimental_relay(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    hybrid: bool,
) {
    let levels = (None, None);
    let base = Trial::measure(plan, tail, head, &levels);
    let hit = plan
        .center_beat
        .map_or_else(
            || plan.info["pivot"].as_f64().unwrap_or(0.5) as f32,
            |v| v.0,
        )
        .clamp(0.3, 0.7);
    let score = |trial: &Trial| {
        let (jump, reverse) = foreground(&trial.stems);
        trial.cost
            + 1.5 * jump
            + 1.5 * reverse
            + 4. * trial.collision
            + 0.9 * masking(&trial.stems)
            + 1.2 * bass_overlap(&trial.stems)
            + 0.15 * bass_dip(&trial.stems, hit)
    };
    let mut best = score(&base);
    let mut winner = None;
    let modes: &[&str] = if hybrid {
        &["hybrid_bass", "hybrid_mirror"]
    } else {
        &["mirrored_early", "mirrored_sharp", "mirrored_balanced"]
    };
    for &mode in modes {
        let mut candidate = plan.clone();
        if !crate::audio::crossfade::strategy::experiment_band_relay(&mut candidate, mode) {
            break;
        }
        let trial = Trial::measure(&candidate, tail, head, &levels);
        let value = score(&trial);
        let safe = trial.cost <= base.cost + 0.55
            && trial
                .steps
                .iter()
                .zip(base.steps)
                .all(|(&x, y)| x <= y + 0.75)
            && foreground(&trial.stems).0 <= (foreground(&base.stems).0 + 0.16).max(0.35)
            && trial.collision <= base.collision + 0.018
            && masking(&trial.stems) <= masking(&base.stems) + 0.10
            && bass_overlap(&trial.stems) <= bass_overlap(&base.stems) + 0.05
            && bass_dip(&trial.stems, hit) <= bass_dip(&base.stems, hit) + 0.6
            && trial.stems.peak <= base.stems.peak.max(31000.);
        if safe && value + 0.15 < best {
            best = value;
            winner = Some((candidate, mode));
        }
    }
    if let Some((candidate, mode)) = winner {
        *plan = candidate;
        plan.info["relay_selected"] = mode.into();
    } else {
        plan.info["relay_selected"] = "original".into();
    }
}
