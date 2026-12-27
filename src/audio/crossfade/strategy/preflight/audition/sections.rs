//! Compare complete musical entries with the original playback plan.
use super::{
    Filter, HOP, Levels, Plan, RATE, Render, Sweep, Trial, bass_dip, bass_overlap, center, masking,
    smooth,
};
mod musical;
use musical::Musical;

// Reduce a handoff step on the time scale where it was measured. Work
// on 50 ms powers, then verify the winning ramp on actual stereo PCM.
// The two sources keep the same relative balance and bass handoff.
fn level_section(render: &Render, plan: &mut Plan) -> bool {
    let (begin, n) = (render.start, render.count);
    if begin < 10 || n < 50 || render.blocks.len() < begin + n + 10 {
        return false;
    }
    let mut gain = vec![0f32; n + 1];
    let mut best = gain.clone();
    let mut loss = f32::INFINITY;
    // Keep headroom for the loudest sample on either side of this knot.
    let cap: Vec<_> = (0..=n)
        .map(|i| {
            let at = begin + i;
            let peak = render.blocks[at - 2..at + 2]
                .iter()
                .map(|w| w.peak)
                .fold(1., f32::max);
            (20. * (29500. / peak).log10()).clamp(0., 3.)
        })
        .collect();
    for _ in 0..12 {
        let power: Vec<_> = render
            .blocks
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let k = i.saturating_sub(begin).min(n);
                w.weighted * 10f32.powf((gain[k] + gain[(k + 1).min(n)]) / 20.)
            })
            .collect();
        let mut worst = (0., 0., 0., 0.);
        let mut risk = 0.;
        for (span, target) in [(8, 2.4), (20, 1.8)] {
            let mut max = 0f32;
            for at in begin.max(span)..=(begin + n).min(power.len() - span) {
                let left = power[at - span..at].iter().sum::<f32>();
                let right = power[at..at + span].iter().sum::<f32>();
                if left.min(right) < 0.00005 * (span * HOP) as f32 {
                    continue;
                }
                let step = 10. * (right / left).log10();
                max = max.max(step.abs());
                let excess = step.abs() - target;
                if excess > worst.0 {
                    worst = (excess, (at - begin) as f32, span as f32, step.signum());
                }
            }
            risk += max;
        }
        let (excess, at, width, sign) = worst;
        if risk < loss {
            best.copy_from_slice(&gain);
            loss = risk;
        }
        if excess < 0.15 {
            break;
        }
        // Tilt the two windows gradually towards each other. Limit
        // changes to 0.6 dB per 50 ms even for a short percussive fill.
        for (i, v) in gain.iter_mut().enumerate() {
            let x = (i as f32 - at) / width;
            if x.abs() < 1.25 {
                let change = sign * (x * std::f32::consts::PI / 1.25).sin() * excess.min(1.);
                let taper = smooth(i.min(n - i) as f32 / 8.);
                *v = (*v - change).clamp(-3. * taper, cap[i].min(3. * taper));
            }
        }
        for i in 1..n {
            gain[i] = gain[i]
                .clamp(gain[i - 1] - 0.6, gain[i - 1] + 0.6)
                .min(cap[i]);
        }
        for i in (1..n).rev() {
            gain[i] = gain[i]
                .clamp(gain[i + 1] - 0.6, gain[i + 1] + 0.6)
                .min(cap[i]);
        }
    }
    let peak = best.iter().map(|x| x.abs()).fold(0., f32::max);
    if peak < 0.35 {
        return false;
    }
    let count = plan.curve.len() - 1;
    for (i, row) in plan.curve.iter_mut().enumerate().take(count).skip(1) {
        let t = i as f32 * n as f32 / count as f32;
        let k = (t as usize).min(n - 1);
        let amount = best[k] + (best[k + 1] - best[k]) * (t - k as f32);
        let scale = 10f32.powf(amount / 20.);
        for v in row {
            *v *= scale;
        }
    }
    plan.info["section_db"] = peak.into();
    true
}

fn anchored_bass(plan: &mut Plan, hit: f32) {
    let seconds = plan.frames as f32 / RATE as f32;
    let beat = plan.center_beat.map(|v| v.1 * seconds);
    let lead = beat.map_or(0.10, |b| (0.25 * b).clamp(0.07, 0.16)) / seconds;
    let width = beat.map_or(0.28, |b| (0.60 * b).clamp(0.14, 0.36)) / seconds;
    let pivot = hit - lead - width / 2.;
    let n = plan.curve.len() - 1;
    for (i, [a, b, x, y]) in plan.curve.iter_mut().enumerate().take(n).skip(1) {
        let t = i as f32 / n as f32;
        let k = smooth(0.5 + (t - pivot) / width);
        let (input, output) = (k * std::f32::consts::FRAC_PI_2).sin_cos();
        // Keep A's actual main controls and some of its original support.
        *x += 0.70 * (*a * (1. - output.max(0.)) - *x);
        *y += 0.70 * (*b * (1. - input) - *y);
    }
}

// One additional audition at a real source landmark, with no change to
// either source window, main faders, filter sweeps or playback clocks.
pub(in crate::audio::crossfade) fn phrase_bass(
    plan: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
    cue: f64,
) {
    if plan.frames < 2 * RATE
        || plan.info["bass"] != true
        || plan.info.get("vocal_after").is_some()
        || plan.info.get("loop_beats").is_some()
        || plan.processing.effect.is_some()
        || plan.info.get("mix_reference").is_some()
        || levels.0.is_some()
        || levels.1.is_some()
    {
        return;
    }
    let hit = ((cue - plan.offset()) * RATE as f64 / plan.frames as f64) as f32;
    if !(0.25..=0.75).contains(&hit) {
        return;
    }
    let mut baseline = plan.clone();
    baseline.info["bass_cue_at"] = cue.into();
    let mut other = baseline.clone();
    anchored_bass(&mut other, hit);
    let (old, render) = Trial::measure_with_render(&baseline, tail, head, levels);
    let old_music = Musical::measure(&baseline, tail, head, levels, &old, &render);
    let (new, render) = Trial::measure_with_render(&other, tail, head, levels);
    let new_music = Musical::measure(&other, tail, head, levels, &new, &render);
    let value = |t: &Trial, m: &Musical| {
        t.score - t.cost - 3. * t.jump
            + m.cost
            + 3. * m.jump
            + 0.9 * bass_overlap(&t.stems)
            + 0.22 * bass_dip(&t.stems, hit)
    };
    let before = value(&old, &old_music);
    let after = value(&new, &new_music);
    let safe = new_music.drop_db.is_some()
        && new.stems.peak <= old.stems.peak.max(31000.)
        && new_music
            .steps
            .iter()
            .zip(old_music.steps)
            .all(|(&x, y)| x <= y + 0.25)
        && new_music.jump <= old_music.jump + 0.06
        && new.collision <= old.collision + 0.01
        && bass_overlap(&new.stems) <= bass_overlap(&old.stems) + 0.04
        && bass_dip(&new.stems, hit) <= bass_dip(&old.stems, hit) + 0.35;
    #[cfg(test)]
    if std::env::var_os("LUMA_CUE_TRACE").is_some() {
        eprintln!(
            "  source bass cue {:.2}: score {:.3}->{:.3}, natural {:?}, safe {}",
            cue, before, after, new_music.drop_db, safe
        );
    }
    if safe && after + 0.12 < before {
        other.info["bass_relay"] = "musical_cue".into();
        other.info["natural_drop_db"] = new_music.drop_db.unwrap().into();
        other.record_envelope();
        *plan = other;
    }
}

#[test]
fn anchored_bass_preserves_the_main_faders_and_source_range() {
    let mut plan = Plan::plain(6 * RATE).unwrap();
    let old = plan.clone();
    anchored_bass(&mut plan, 0.6);
    assert_eq!(old.leading, plan.leading);
    assert_eq!(old.target(), plan.target());
    assert_eq!(old.curve.first(), plan.curve.first());
    assert_eq!(old.curve.last(), plan.curve.last());
    assert_ne!(old.curve, plan.curve);
    for (a, b) in old.curve.iter().zip(&plan.curve) {
        assert_eq!(&a[..2], &b[..2]);
        assert!((0. ..=b[0]).contains(&b[2]) && (0. ..=b[1]).contains(&b[3]));
    }
}

// Only move a repeated pickup when the new downbeat also works in
// the rendered mix. Include gain recovery, foreground overlap and peaks.
pub(in crate::audio::crossfade) fn best_pickup(
    local: &Plan,
    candidates: impl Iterator<Item = Plan>,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) -> Option<Plan> {
    let (old, render) = Trial::measure_with_render(local, tail, head, levels);
    let old_musical = Musical::measure(local, tail, head, levels, &old, &render);
    let matched = local.info["matched"] == true;
    candidates
        .filter_map(|mut plan| {
            let score = rate((&old, &old_musical), matched, &mut plan, tail, head, levels)?;
            Some((score, plan))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, plan)| plan)
}

fn rate(
    (old, old_musical): (&Trial, &Musical),
    matched: bool,
    later: &mut Plan,
    tail: &[u8],
    head: &[u8],
    levels: &Levels,
) -> Option<f32> {
    if later.info.get("cue_at").is_some() {
        if matched && later.info["matched"] != true {
            return None;
        }
        // These candidates already have their final DSP, including protected
        // lead/low-band handoff. Require a real improvement, not a longer cut.
        let (new, render) = Trial::measure_with_render(later, tail, head, levels);
        let music = Musical::measure(later, tail, head, levels, &new, &render);
        let lock = !matched && later.info["matched"] == true;
        let saved = (masking(&old.stems) - masking(&new.stems)).clamp(0., 2.);
        let score = new.score - new.cost + music.cost - 3. * new.jump + 3. * music.jump
            - 0.5 * saved
            + 0.55 * new.continuity
            + music.context_delta(old_musical);
        let incumbent = old.score - old.cost + old_musical.cost - 3. * old.jump
            + 3. * old_musical.jump
            + 0.55 * old.continuity;
        if let Some(drop) = music.drop_db {
            later.info["natural_drop_db"] = drop.into();
        }
        // A small additional mid-band coexistence can be worthwhile when
        // a real section eliminates a large sag and both local steps fall.
        // Never allow a substantial vocal collision to buy a louder mix.
        let stable_body = new.continuity + 1.5 < old.continuity
            && music.steps.iter().all(|&step| step <= 3.)
            && new.collision < 0.1
            && music.jump <= old_musical.jump + 0.04;
        let collision_margin = if stable_body
            || (new.continuity + 1.5 < old.continuity
                && music
                    .steps
                    .iter()
                    .zip(old_musical.steps)
                    .all(|(&x, y)| x < y)
                && new.collision < 0.12)
        {
            0.035
        } else {
            0.02
        };
        #[cfg(test)]
        if std::env::var_os("LUMA_CUE_TRACE").is_some() {
            eprintln!(
                "cue {:.2} -> {}; continuity {:.2}->{:.2}, score {:.3}->{:.3}, adjusted {:.3}; peak {:.0}->{:.0}; collision {:.3}->{:.3}; steps {:?}->{:?}; jump {:.3}->{:.3}; lock {}",
                later.offset(),
                later.info["cue_at"],
                old.continuity,
                new.continuity,
                old.score,
                new.score,
                score,
                old.stems.peak,
                new.stems.peak,
                old.collision,
                new.collision,
                old.steps,
                new.steps,
                old.jump,
                new.jump,
                lock
            );
            eprintln!(
                "  musical steps {:?}->{:?}, natural drop {:?}, foreground {:.3}->{:.3}, phrase context {:?}->{:?}",
                old_musical.steps,
                music.steps,
                music.drop_db,
                new.jump,
                music.jump,
                old_musical.context,
                music.context
            );
        }
        return (new.stems.peak <= old.stems.peak.max(31000.)
            && new.collision <= old.collision + collision_margin
            && music.steps[0] <= old_musical.steps[0] + if stable_body { 0.95 } else { 0.75 }
            && music.steps[1] <= old_musical.steps[1] + if stable_body { 0.95 } else { 0.65 }
            && music.jump <= old_musical.jump + 0.12
            && new.jump <= old.jump + 0.40
            && new.continuity <= old.continuity + 0.35
            && (later.info["cue_quiet_entry"] != true || new.continuity + 1.5 < old.continuity)
            && (if later.info["rhythmic_exit"] == true {
                // Skipping even a weak runout needs a clear audible benefit.
                score + 0.25 < incumbent
            } else {
                score + 0.12 < incumbent
                    || lock && score <= incumbent + 0.10 && music.jump <= old_musical.jump + 0.08
            }))
        .then_some(score);
    }
    let original = (later.info["entry_section"] != "rise").then(|| later.clone());
    Render::new(later, tail, head, levels).contour(later);
    let mut new = Trial::measure(later, tail, head, levels);
    // When the pickup gives way to a louder section, test keeping
    // the bass out until the incoming backing can support it.
    if (new.jump > old.jump + 0.12 || new.cost > old.cost + 0.35)
        && later.processing.treble.is_none()
        && later.processing.effect.is_none()
    {
        let mut trial = later.clone();
        let k = trial.curve.len() - 1;
        trial.sweep = Some(Sweep::new(Filter::HighBoth, 0.5, k + 1));
        trial.info["filter_mode"] = Filter::HighBoth.name().into();
        new.balance(&mut trial, false);
        Render::new(&trial, tail, head, levels).contour_above(&mut trial, 1.4);
        let check = Trial::measure(&trial, tail, head, levels);
        if check.score < new.score {
            new = check;
            *later = trial;
        }
    }
    if let Some(original) = &original {
        for filter in [None, Some(Filter::LowInHighOut)] {
            let mut other = original.clone();
            other.sweep = filter.map(|f| Sweep::new(f, 0.5, other.curve.len()));
            if let Some(f) = filter {
                other.info["filter_mode"] = f.name().into();
            } else {
                other.info.as_object_mut().unwrap().remove("filter_mode");
            }
            Render::new(&other, tail, head, levels).contour_above(&mut other, 1.3);
            if later.info["entry_section"] == "hook" {
                level_section(&Render::new(&other, tail, head, levels), &mut other);
            }
            let trial = Trial::measure(&other, tail, head, levels);
            if trial.score < new.score {
                new = trial;
                *later = other;
            }
        }
    }
    if later.info["entry_section"] != "rise"
        && new.steps[0] > 3.
        && later.info.get("section_db").is_none()
    {
        let mut other = later.clone();
        let render = Render::new(later, tail, head, levels);
        if level_section(&render, &mut other) {
            let trial = Trial::measure(&other, tail, head, levels);
            if trial.score < new.score && trial.stems.peak <= new.stems.peak.max(31000.) {
                new = trial;
                *later = other;
            }
        }
    }
    if later.info["entry_section"] == "hook"
        && let Some(original) = original
        && let Some((hit, period)) = original.center_beat
        && original.processing.effect.is_none()
    {
        let mut other = original;
        center::shape(&mut other, hit, period, false);
        level_section(&Render::new(&other, tail, head, levels), &mut other);
        let test = Trial::measure(&other, tail, head, levels);
        if test.score < new.score && test.stems.peak <= new.stems.peak.max(31000.) {
            new = test;
            *later = other;
        }
    }
    let lock = !matched
        && later.info["matched"] == true
        && (new.jump < 0.43
            || new.jump < old.jump + 0.18
                && new.steps[0] < old.steps[0]
                && new.steps[1] < old.steps[1])
        && new.steps[1] < old.steps[1] + 0.12;
    let short_margin = if lock { 1. } else { 0.65 };
    let margin = if lock {
        1.0
    } else if matched {
        0.35
    } else {
        0.65
    };
    // A musical change can have a sharper drum transient even when
    // the sustained step is lower. Only trade it for less masking.
    let saved = (masking(&old.stems) - masking(&new.stems)).clamp(0., 2.);
    (new.stems.peak <= old.stems.peak.max(31000.)
        && new.collision <= old.collision + 0.02
        && new.steps[0] <= old.steps[0] + short_margin + 0.45 * saved
        && new.steps[1] <= old.steps[1] + 0.65
        && new.score <= old.score + margin + 0.75 * saved)
        .then_some(new.score - 0.75 * saved)
}

#[test]
fn the_section_ramp_keeps_the_dry_edges_and_tames_a_sustained_level_step() {
    use crate::audio::{FRAME, RATE};
    let pcm: Vec<_> = (0..8 * RATE)
        .flat_map(|i| {
            let amplitude = if i < 4 * RATE { 2800. } else { 6500. };
            let sample =
                (amplitude * (i as f64 * std::f64::consts::TAU * 330. / RATE as f64).sin()) as i16;
            sample.to_le_bytes().repeat(FRAME / 2)
        })
        .collect();
    let mut plan = Plan::plain(6 * RATE).unwrap();
    plan.leading = RATE;
    plan.trailing = RATE;
    let original = plan.curve.clone();
    let render = |p: &Plan| Render::new(p, &pcm, &pcm, &(None, None));
    let before = render(&plan);
    assert!(level_section(&before, &mut plan));
    assert!(render(&plan).cost() + 0.5 < before.cost());
    assert_eq!(original.first(), plan.curve.first());
    assert_eq!(original.last(), plan.curve.last());
    assert!(plan.info["section_db"].as_f64().unwrap() <= 3.);
    for (a, b) in original.iter().zip(&plan.curve) {
        assert!((a[0] * b[1] - a[1] * b[0]).abs() < 0.0001);
    }
}
