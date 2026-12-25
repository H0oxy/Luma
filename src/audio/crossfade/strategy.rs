//! Choose processing once, outside the audio callbacks. The waveform
//! analyzer owns timing. No decision here changes the source clocks.
use super::{FRAME, Plan, RATE, effects};
use measure::{Energy, Passage, STEP, ratio};

mod ambience;
mod equalizer;
mod measure;
mod preflight;
mod repeat;
#[cfg(test)]
mod tests;
mod volume;
pub(super) use preflight::{
    audition, best_dj, best_pickup, focus_bass, foreground_release, phrase_bass, prefer_entry,
    prefer_exit, prefer_reference, refine, spectral_mix,
};

#[derive(Clone, Default)]
pub(super) struct Processing {
    pub treble: Option<equalizer::Treble>,
    pub bass: Option<equalizer::BassSplit>,
    pub effect: Option<Box<effects::Processor>>,
}

impl Processing {
    pub(super) fn active(&self) -> bool {
        self.treble.is_some() || self.bass.is_some() || self.effect.is_some()
    }
}

fn smooth(t: f32) -> f32 {
    let x = t.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Only the offline audition can force either relay. Live playback
// continues to use the normal measured comparison and cannot select it.
#[cfg(test)]
pub(super) fn experiment_band_relay(plan: &mut Plan, mode: &str) -> bool {
    if plan.frames < 2 * RATE
        || plan.info.get("vocal_after").is_some()
        || plan.info.get("loop_beats").is_some()
        || plan.processing.effect.is_some()
        || plan.info.get("mix_reference").is_some()
    {
        return false;
    }
    let seconds = plan.frames as f32 / RATE as f32;
    let (hit, period) = plan.center_beat.unwrap_or_else(|| {
        let cue = plan.info["cue_at"]
            .as_f64()
            .map(|at| ((at - plan.offset()) / f64::from(seconds)) as f32);
        (
            cue.unwrap_or_else(|| plan.info["pivot"].as_f64().unwrap_or(0.5) as f32),
            0.18 / seconds,
        )
    });
    let hit = hit.clamp(0.30, 0.70);
    let width = if plan.info["matched"] == true {
        (0.36 * period * seconds).clamp(0.075, 0.22)
    } else {
        0.18
    } / seconds;
    if matches!(mode, "hybrid_bass" | "hybrid_mirror") {
        return experimental_hybrid(plan, hit, period, seconds, mode);
    }
    let sharp = matches!(mode, "mirrored_sharp" | "mirrored_balanced");
    let (pivot, width) = relay_bass_timing(
        mode,
        hit,
        width,
        seconds,
        (plan.info["matched"] == true).then_some(period * seconds),
    );
    let n = plan.curve.len() - 1;
    let start = plan.curve[0][0];
    let end = plan.curve[n][1];
    let edge = (0.15 / seconds).min(0.10);
    for (i, row) in plan.curve.iter_mut().enumerate().take(n).skip(1) {
        let t = i as f32 / n as f32;
        let old = smooth((1. - t) / edge);
        let new = smooth(t / edge);
        let room = (1. + 0.6 * (old * new).powi(2)).sqrt().recip();
        let (mut a, mut b) = (start * old * room, end * new * room);
        if mode == "mirrored_balanced" {
            a = 0.55 * row[0] + 0.45 * a;
            b = 0.55 * row[1] + 0.45 * b;
        }
        let transfer = smooth(0.5 + (t - pivot) / width);
        let (low_in, low_out) = (transfer * std::f32::consts::FRAC_PI_2).sin_cos();
        *row = [a, b, a * (1. - low_out.max(0.)), b * (1. - low_in)];
    }
    plan.processing.bass = Some(equalizer::BassSplit::default());
    let upper_width = if sharp {
        if plan.info["matched"] == true {
            (0.65 * period * seconds).clamp(0.22, 0.40)
        } else {
            0.32
        }
    } else if plan.info["matched"] == true {
        (1.25 * period * seconds).clamp(0.40, 0.80)
    } else {
        0.65
    } / seconds;
    plan.processing.treble = Some(equalizer::Treble::relay(n, hit, upper_width, mode));
    plan.sweep = None;
    for key in [
        "filter_mode",
        "filter_curve",
        "tone_match",
        "foreground_release",
        "center_swap",
        "balance_db",
        "separation_db",
        "contour_db",
    ] {
        plan.info.as_object_mut().unwrap().remove(key);
    }
    plan.info["bass"] = true.into();
    plan.info["bass_focus"] = true.into();
    plan.info["pivot"] = pivot.into();
    plan.info["bass_width"] = width.into();
    plan.info["volume_mode"] = "spectral".into();
    plan.info["eq_mode"] = "three_band".into();
    plan.info["spectral_mix"] = mode.into();
    plan.record_envelope();
    true
}

#[cfg(test)]
fn experimental_hybrid(plan: &mut Plan, hit: f32, period: f32, seconds: f32, mode: &str) -> bool {
    let Some(base_pivot) = plan.info["pivot"].as_f64().map(|x| x as f32) else {
        return false;
    };
    if plan.info["bass"] != true {
        return false;
    }
    // Preserve the actual A faders, filter, bass splitter and source clocks.
    // The unmetered exchange inherits A's chosen cue instead of inventing a beat.
    let matched = plan.info["matched"] == true;
    let hit = if matched {
        hit
    } else {
        base_pivot.clamp(0.15, 0.85)
    };
    let (pivot, width) = relay_bass_timing(
        "mirrored_early",
        hit,
        0.18 / seconds,
        seconds,
        matched.then_some(period * seconds),
    );
    let n = plan.curve.len() - 1;
    let strength = 0.70;
    for (i, row) in plan.curve.iter_mut().enumerate().take(n).skip(1) {
        let t = i as f32 / n as f32;
        let transfer = smooth(0.5 + (t - pivot) / width);
        let (low_in, low_out) = (transfer * std::f32::consts::FRAC_PI_2).sin_cos();
        // Both existing and desired cuts use the original main gains.
        // Mixing the two envelopes keeps some of A's gradual support.
        row[2] += strength * (row[0] * (1. - low_out.max(0.)) - row[2]);
        row[3] += strength * (row[1] * (1. - low_in) - row[3]);
    }
    if mode == "hybrid_mirror" {
        let upper = if matched {
            (1.25 * period * seconds).clamp(0.40, 0.80)
        } else {
            0.65
        };
        plan.processing.treble = Some(equalizer::Treble::hybrid(
            plan.processing.treble.as_ref(),
            n,
            hit,
            upper / seconds,
            (2. * upper) / seconds,
        ));
    }
    plan.info["relay_selected"] = mode.into();
    plan.info["relay_hit"] = hit.into();
    plan.info["relay_pivot"] = pivot.into();
    plan.info["relay_width"] = width.into();
    plan.info["relay_strength"] = strength.into();
    plan.record_envelope();
    true
}

#[test]
fn mirrored_hybrid_keeps_main_faders_and_bounded_bass_cuts() {
    let mut plan = Plan::plain(6 * RATE).unwrap();
    plan.info["bass"] = true.into();
    plan.info["pivot"] = 0.5.into();
    let original = plan.curve.clone();
    assert!(experimental_hybrid(&mut plan, 0.5, 0.08, 6., "hybrid_bass"));
    for (row, old) in plan.curve.iter().zip(&original) {
        assert_eq!(&row[..2], &old[..2]);
        assert!((0. ..=row[0]).contains(&row[2]));
        assert!((0. ..=row[1]).contains(&row[3]));
    }
    assert_eq!(plan.curve[0], original[0]);
    assert_eq!(plan.curve.last(), original.last());
    assert_ne!(plan.curve, original);
}

#[cfg(test)]
fn relay_bass_timing(
    mode: &str,
    hit: f32,
    width: f32,
    seconds: f32,
    beat: Option<f32>,
) -> (f32, f32) {
    if !matches!(
        mode,
        "mirrored_early" | "mirrored_sharp" | "mirrored_balanced"
    ) {
        return (hit - width / 2., width);
    }
    // Complete the complementary exchange just before the musical hit.
    // Time the lead and ramp in fractions of a beat, bounded in seconds.
    let lead = beat.map_or(0.10, |b| (0.25 * b).clamp(0.07, 0.16)) / seconds;
    let ramp = beat.map_or(0.27, |b| (0.60 * b).clamp(0.14, 0.36)) / seconds;
    (hit - lead - ramp / 2., ramp)
}

#[test]
fn mirrored_early_bass_is_open_before_the_hit() {
    for (seconds, beat) in [(2., Some(0.8)), (6., Some(0.5)), (12., None)] {
        let (pivot, ramp) = relay_bass_timing("mirrored_early", 0.3, 0.02, seconds, beat);
        let end = pivot + ramp / 2.;
        assert!(pivot - ramp / 2. > 0.);
        assert!(
            ((0.3 - end) * seconds - beat.map_or(0.10, |b| (0.25 * b).clamp(0.07, 0.16))).abs()
                < 1e-5
        );
        assert!(smooth(0.5 + (0.3 - pivot) / ramp) == 1.);
    }
    assert_eq!(
        relay_bass_timing("mirrored", 0.5, 0.125, 6., None),
        (0.4375, 0.125)
    );
}

pub(super) fn arrange(plan: &mut Plan, tail: &[u8], head: &[u8]) {
    if plan.info["style"] == "lead" {
        // The lead curve already has a measured attack, low-end
        // handoff and release. Keep all delayed audio out of the voice.
        plan.info["volume_mode"] = "lead".into();
        plan.info["eq_mode"] = "lead".into();
        return;
    }
    if plan.frames < RATE {
        return;
    }
    let start = tail.len() - plan.target() * FRAME;
    let end = tail.len() - plan.trailing * FRAME;
    let pcm = match &mut plan.retimed {
        Some((_, bytes)) => bytes.make_contiguous(),
        None => &tail[start..end],
    };
    let a = Passage::new(pcm);
    let b = Passage::new(&head[plan.leading * FRAME..][..plan.frames * FRAME]);
    if matches!(plan.info["style"].as_str(), Some("drums" | "phrase")) {
        // The crossover and both halves are locked to the beat pattern.
        plan.info["volume_mode"] = plan.info["style"].clone();
        equalizer::choose(plan, &a, &b);
        return;
    }
    if a.first.power().min(b.last.power()) < 80. * 80. {
        return;
    }
    let a = if repeat::fill(plan, tail, &a, &b).is_some() {
        Passage::new(plan.retimed.as_mut().unwrap().1.make_contiguous())
    } else {
        ambience::apply(plan, &a, &b);
        a
    };
    volume::choose(plan, &a, &b);
    equalizer::choose(plan, &a, &b);
}

#[cfg(test)]
pub(super) use preflight::experimental_relay;
