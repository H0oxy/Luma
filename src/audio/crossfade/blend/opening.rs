//! Offline high-pass ablation. Limit wet strength after interpolating
//! the original filter and advancing both channels' state as usual.
use super::{RATE, Sweep, smooth};
use serde_json::{Value, json};

#[derive(Clone)]
pub(super) struct Opening {
    start: f32,
    end: f32,
    initial: f32,
    meter: Option<Meter>,
}

#[derive(Clone, Default)]
struct Meter {
    frames: usize,
    last: [f32; 2],
    first_change: Option<usize>,
    last_wet: Option<usize>,
    last_original: Option<usize>,
    changed: usize,
    delta: f64,
    points: Vec<(usize, f32, f32)>,
}

impl Opening {
    fn cap(&self, pos: f32, raw: f32) -> f32 {
        if pos <= self.start {
            return raw;
        }
        let gain = ((self.end - pos) / (self.end - self.start)).max(0.);
        raw.min(self.initial * gain)
    }

    pub(super) fn limit(&mut self, pos: f32, ch: usize, side: usize, wet: f32, remove: f32) -> f32 {
        let used = if side == 1 { self.cap(pos, wet) } else { wet };
        if let Some(m) = &mut self.meter {
            let measures = if side == 1 { [wet, used] } else { [0.; 2] };
            if ch == 0 {
                let frame = m.frames;
                if frame > 0 {
                    assert!(measures[1] <= m.last[1] + 1e-5);
                }
                m.last = measures;
                if frame.is_multiple_of(RATE / 200) {
                    m.points.push((frame, measures[0], measures[1]));
                }
                if used < wet {
                    m.first_change.get_or_insert(frame);
                    m.changed += 1;
                }
                if measures[1] > 0. {
                    m.last_wet = Some(frame);
                }
                if measures[0] > 0. {
                    m.last_original = Some(frame);
                }
                m.frames += 1;
            } else {
                assert_eq!(m.last, measures);
            }
            m.delta += f64::from((wet - used) * remove).powi(2);
        }
        used
    }
}

impl Sweep {
    // All coordinates use the callback's existing fractional knot index.
    // A positive command belongs to the old song and must stay untouched.
    fn remaining(&self, pos: f32) -> f32 {
        let i = (pos as usize).min(self.points.len() - 2);
        let f = pos - i as f32;
        let amount = self.points[i][1] * (1. - f) + self.points[i + 1][1] * f;
        let raw = (-amount).max(0.);
        self.direct_cutoff
            .map_or(raw, |s| s * smooth(raw / (0.18 * s)))
    }

    pub(in crate::audio::crossfade) fn open_incoming(
        &mut self,
        frames: usize,
        attack: usize,
    ) -> Option<()> {
        if !self.highpass[1] || self.opening.is_some() || attack >= frames || self.points.len() < 2
        {
            return None;
        }
        let step = (self.points.len() - 1) as f32 / (frames - 1) as f32;
        let start = attack.checked_sub(RATE * 3 / 10)? as f32 * step;
        let end = (attack - RATE / 10) as f32 * step;
        let gate = Opening {
            start,
            end,
            initial: self.remaining(start),
            meter: None,
        };
        // A nominal HP may have already finished naturally.
        if !(1..=20).any(|i| {
            let q = start + (end - start) * (i as f32 / 20.);
            let wet = self.remaining(q);
            wet - gate.cap(q, wet) > 0.01
        }) {
            return None;
        }
        self.opening = Some(Box::new(gate));
        Some(())
    }

    pub(in crate::audio::crossfade) fn meter_opening(&mut self) {
        if let Some(gate) = &mut self.opening {
            gate.meter = Some(Meter::default());
        }
    }

    pub(in crate::audio::crossfade) fn opening_report(&self, frames: usize) -> Option<Value> {
        let m = self.opening.as_ref()?.meter.as_ref()?;
        assert_eq!(m.frames, frames - 1);
        assert!(m.changed > 0 && m.delta.is_finite());
        Some(json!({
            "frames": m.frames,
            "first_change": m.first_change,
            "changed_frames": m.changed,
            "dry_from": m.last_wet.map_or(0, |f| f+1),
            "original_dry_from": m.last_original.map_or(0, |f| f+1),
            "difference_energy": m.delta,
            "incoming_frame_raw_used": m.points,
        }))
    }
}

#[cfg(test)]
mod tests;
