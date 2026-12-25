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
    audition, best_dj, best_pickup, focus_bass, foreground_release, prefer_entry, prefer_exit,
    prefer_reference, refine, spectral_mix,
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
    let pivot = hit - width / 2.;
    let n = plan.curve.len() - 1;
    let start = plan.curve[0][0];
    let end = plan.curve[n][1];
    let edge = (0.15 / seconds).min(0.10);
    for (i, row) in plan.curve.iter_mut().enumerate().take(n).skip(1) {
        let t = i as f32 / n as f32;
        let old = smooth((1. - t) / edge);
        let new = smooth(t / edge);
        let room = (1. + 0.6 * (old * new).powi(2)).sqrt().recip();
        let (a, b) = (start * old * room, end * new * room);
        let transfer = smooth(0.5 + (t - pivot) / width);
        let (low_in, low_out) = (transfer * std::f32::consts::FRAC_PI_2).sin_cos();
        *row = [a, b, a * (1. - low_out.max(0.)), b * (1. - low_in)];
    }
    plan.processing.bass = Some(equalizer::BassSplit::default());
    let upper_width = if plan.info["matched"] == true {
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
