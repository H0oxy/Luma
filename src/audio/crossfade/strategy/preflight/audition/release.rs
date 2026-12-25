//! A separate presence-band release after timing and bass selection.
//! A centred midrange is a proxy for a lead, not a vocal stem.
use super::{
    Filter, HOP, Levels, Plan, RATE, Stems, Sweep, Trial, bass_dip, bass_overlap, masking, smooth,
};
use crate::audio::crossfade::FRAME;

const BLOCK_SECONDS: f32 = HOP as f32 / RATE as f32;

fn cue(plan: &Plan) -> f32 {
    let seconds = plan.frames as f64 / RATE as f64;
    plan.info["cue_at"]
        .as_f64()
        .map(|at| ((at - plan.offset()) / seconds) as f32)
        .filter(|&t| (0.25..=0.75).contains(&t))
        .or(plan.center_beat.map(|b| b.0))
        .or(plan.info["pivot"].as_f64().map(|v| v as f32))
        .unwrap_or(0.5)
        .clamp(0.25, 0.75)
}

// Rate the old presence only when the new track supplies real energy.
// Keep the weights fixed when comparing candidates so ducking the
// old song cannot manufacture more evidence of an incoming lead.
fn weights(stems: &Stems, hit: f32) -> Vec<f32> {
    let n = stems.blocks.len();
    let reference = stems.local(0)[0].power().max(250. * 250.);
    (0..n)
        .map(|i| {
            let [a, b] = stems.local(i);
            if a.mid < 200. * 200. || b.power() < 200. * 200. {
                return 0.;
            }
            let position = (i as f32 - hit * n as f32) * BLOCK_SECONDS;
            let after = smooth((position + 0.3) / 0.65);
            let lead = smooth((a.centre_fraction() - 0.48) / 0.34)
                * smooth((a.mid / a.power().max(1.) - 0.14) / 0.22);
            let incoming = smooth((b.power() / reference - 0.12) / 0.40)
                * smooth((b.power() / (a.power() + b.power()) - 0.18) / 0.40);
            after * lead * incoming
        })
        .collect()
}

fn lingering(stems: &Stems, weights: &[f32]) -> f32 {
    weights
        .iter()
        .enumerate()
        .map(|(i, &w)| {
            let [a, b] = stems.local(i);
            w * a.mid / (a.mid + b.mid + 0.20 * b.power()).max(1.)
        })
        .sum::<f32>()
        * BLOCK_SECONDS
}

fn envelope(plan: &Plan, weights: &[f32], hit: f32) -> Vec<f32> {
    let n = plan.curve.len() - 1;
    let blocks = weights.len();
    let seconds = plan.frames as f32 / RATE as f32;
    // A held control, rather than a compressor that pumps with syllables.
    // Wait until the new music can carry the fade; ramp over ~0.9 seconds.
    let at = weights.iter().position(|&w| w >= 0.12);
    let Some(at) = at else { return vec![0.; n + 1] };
    let start = (at as f32 / blocks as f32 - 0.55 / seconds)
        .max(hit - 0.75 / seconds)
        .max(0.08);
    let width = (0.90 / seconds).min((1. - start).max(0.01));
    (0..=n)
        .map(|i| smooth((i as f32 / n as f32 - start) / width))
        .collect()
}

pub(in crate::audio::crossfade) fn foreground_release(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) {
    if plan.frames < 2 * RATE
        || plan.info["simple"] == true
        || plan.info["foreground_release"] == true
        || plan.info.get("vocal_after").is_some()
        || plan.info.get("loop_beats").is_some()
        || plan.info.get("mix_reference").is_some()
        || plan.info["volume_mode"] == "carry"
        || plan.processing.effect.is_some()
        || plan.target() + RATE > tail.len() / FRAME
        || plan.leading + plan.frames + RATE > head.len() / FRAME
    {
        return;
    }
    #[cfg(test)]
    let started = std::time::Instant::now();
    let hit = cue(plan);
    let base = Trial::measure(plan, tail, head, levels);
    let weights = weights(&base.stems, hit);
    let old = lingering(&base.stems, &weights);
    #[cfg(test)]
    if std::env::var_os("LUMA_RELEASE_TRACE").is_some() {
        println!(
            "release base: at {hit:.2}, lingering {old:.3}, cost {:.2}, steps {:?}, mask {:.2}, bass {:.2}, jump {:.2}",
            base.cost,
            base.steps,
            masking(&base.stems),
            bass_overlap(&base.stems),
            base.jump
        );
    }
    if old < 0.085 || !weights.iter().any(|&w| w >= 0.12) {
        #[cfg(test)]
        if std::env::var_os("LUMA_RELEASE_TRACE").is_some() {
            println!("release unchanged in {:?}", started.elapsed());
        }
        return;
    }
    let envelope = envelope(plan, &weights, hit);
    let base_mask = masking(&base.stems);
    let base_bass = bass_overlap(&base.stems);
    let base_dip = bass_dip(&base.stems, hit);
    let mut best = old;
    let mut picked = None;
    for (middle, high, filtered) in [(0.55, 0.20, false), (0.80, 0.35, false), (0.45, 0.12, true)] {
        if filtered && plan.sweep.is_some() {
            continue;
        }
        let mut candidate = plan.clone();
        candidate
            .processing
            .treble
            .get_or_insert_with(Default::default)
            .soften_exit(&envelope, middle, high);
        if filtered {
            candidate.sweep = Some(Sweep::with_strength(
                Filter::HighOut,
                hit,
                envelope.len(),
                0.85,
            ));
            candidate.info["filter_mode"] = Filter::HighOut.name().into();
        }
        let check = Trial::measure(&candidate, tail, head, levels);
        let risk = lingering(&check.stems, &weights);
        let valid = check.cost <= base.cost + 0.45
            && check
                .steps
                .iter()
                .zip(base.steps)
                .all(|(&x, y)| x <= y + 0.60)
            // The new recording is supposed to take the foreground, but
            // a particularly fast transfer needs strong measured relief.
            && check.jump <= (base.jump + if risk < old * 0.55
                && check.cost <= base.cost + 0.25 { 0.20 } else { 0.12 }).max(0.35)
                .min(base.jump.max(0.65))
            && check.collision <= base.collision + 0.018
            && masking(&check.stems) <= base_mask + 0.10
            && bass_overlap(&check.stems) <= base_bass + 0.06
            && bass_dip(&check.stems, hit) <= base_dip + 0.6
            && check.stems.peak <= base.stems.peak.max(31000.);
        #[cfg(test)]
        if std::env::var_os("LUMA_RELEASE_TRACE").is_some() {
            println!(
                "release {middle:.2} HP={filtered}: lingering {risk:.3}, cost {:.2}, steps {:?}, mask {:.2}, bass {:.2}, dip {:.2}->{:.2}, jump {:.2}, collision {:.3}->{:.3}, peak {:.0}->{:.0}, valid {valid}",
                check.cost,
                check.steps,
                masking(&check.stems),
                bass_overlap(&check.stems),
                base_dip,
                bass_dip(&check.stems, hit),
                check.jump,
                base.collision,
                check.collision,
                base.stems.peak,
                check.stems.peak
            );
        }
        // Prefer gentler processing if a stronger cut buys only a tiny
        // reduction in the residual presence.
        let score = risk + 0.08 * (check.cost - base.cost).max(0.) + 0.02 * middle;
        if valid && risk <= old * 0.80 && score + 0.020 < best {
            candidate.info["foreground_release"] = true.into();
            picked = Some(candidate);
            best = score;
        }
    }
    if let Some(mut selected) = picked {
        selected.record_envelope();
        *plan = selected;
    }
    #[cfg(test)]
    if std::env::var_os("LUMA_RELEASE_TRACE").is_some() {
        println!("release completed in {:?}", started.elapsed());
    }
}

#[cfg(test)]
mod tests;
