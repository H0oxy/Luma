//! Joint placement on the original source clocks. Keep the entire pickup and
//! the last outgoing accent. The caller must audit all three rendered plans.
use crate::audio::crossfade::{FRAME, Plan, RATE};
use serde_json::json;

pub(in crate::audio::crossfade) mod anchors;
pub(in crate::audio::crossfade) mod attack;
mod bridge;
pub(in crate::audio::crossfade) mod decay;
mod grid;
#[cfg(test)]
pub(in crate::audio::crossfade) mod intro;
mod preroll;
#[cfg(test)]
mod rehearsal;
#[cfg(test)]
pub(in crate::audio::crossfade) use rehearsal::locate;

/// The middle position is the only selectable one. Its earlier and later
/// neighbors are mandatory sensitivity checks on the same pair of recordings.
pub(super) fn candidates(base: &Plan, tail: &[u8], head: &[u8]) -> Option<[Plan; 3]> {
    if !tail.len().is_multiple_of(FRAME) || !head.len().is_multiple_of(FRAME) {
        return None;
    }
    anchors::candidates(base, tail, head)
}

const HOP: usize = RATE / 100;

fn energy(pcm: &[u8]) -> Vec<f64> {
    pcm.as_chunks::<{ HOP * FRAME }>()
        .0
        .iter()
        .map(|w| {
            w.as_chunks::<2>()
                .0
                .iter()
                .map(|&s| {
                    let x = f64::from(i16::from_le_bytes(s)) / 32768.;
                    x * x
                })
                .sum::<f64>()
                / (2 * HOP) as f64
        })
        .collect()
}

fn db(x: f64) -> f64 {
    10. * x.max(1e-10).log10()
}
fn average(w: &[f64]) -> f64 {
    w.iter().sum::<f64>() / w.len() as f64
}
fn percentile(data: &[f64], p: f64) -> Option<f64> {
    let mut list = data.to_vec();
    let i = (p * list.len().checked_sub(1)? as f64).round() as usize;
    Some(*list.select_nth_unstable_by(i, f64::total_cmp).1)
}

// The last sustained event is more reliable than the first local dip.
// Check the entire remaining tail, including any previously trimmed audio.
fn ending(old: &[f64], end: usize) -> Option<(usize, f64)> {
    let meter: Vec<_> = old.windows(8).map(|w| db(average(w))).collect();
    let body = percentile(
        meter.get(end.saturating_sub(600)..end.checked_sub(65)?)?,
        0.65,
    )?;
    let cut = (body - 7.5).max(-41.);
    let at = meter.iter().rposition(|&x| x > cut)? + 4;
    if body < -32.
        || at + 55 > old.len()
        || at + 420 < end
        || db(average(&old[at + 30..(at + 65).min(old.len())])) > body - 8.
        || old[at + 30..]
            .windows(15)
            .any(|w| db(average(w)) > body - 7.5)
    {
        return None;
    }
    Some((at, body))
}

#[derive(Clone, Copy, Debug)]
pub(in crate::audio::crossfade) struct Landing {
    end: usize,
    first: usize,
    lead: usize,
    finish: usize,
    join: usize,
    #[cfg(test)]
    pickup: usize,
    pulse: Option<f64>,
    #[cfg(test)]
    lift: Option<f32>,
}

pub(in crate::audio::crossfade) fn eligible(p: &Plan) -> bool {
    p.processing.effect.is_none()
        && p.info["preserve_edges"] != true
        && ["mix_reference", "loop_beats", "vocal_after", "effect"]
            .iter()
            .all(|&key| p.info.get(key).is_none())
}

fn ramp(t: f64) -> f32 {
    let t = t.clamp(0., 1.) as f32;
    t * t * (3. - 2. * t)
}

impl Landing {
    fn release(&self, base: &Plan, len: usize) -> Option<Plan> {
        let mut p = Plan::plain(self.finish.checked_sub(self.join)?)?;
        self.fill(&mut p, 1.);
        self.describe(&mut p, base, len, "release");
        Some(p)
    }

    fn fill(&self, p: &mut Plan, gain: f32) {
        let frames = p.frames;
        let open =
            ((self.first - self.lead) as f64 * 0.78).clamp(0.006 * RATE as f64, 0.12 * RATE as f64);
        let n = p.curve.len() - 1;
        let hold = self.end.saturating_sub(self.join);
        for (i, row) in p.curve.iter_mut().enumerate() {
            let at = i as f64 * frames as f64 / n as f64;
            let out = 1. - ramp((at - hold as f64) / (frames - hold) as f64);
            let input = gain * ramp(at / open);
            *row = [out, input, 0., 0.];
        }
    }

    fn describe(&self, p: &mut Plan, base: &Plan, len: usize, name: &str) {
        p.leading = self.lead;
        p.trailing = len - self.finish;
        let rate = RATE as f64;
        p.info = json!({
            "style":"release","curve":"auto","intro":p.offset(),
            "outro":p.trailing as f64/rate,"bass":false,
            "bpm_in":base.info["bpm_in"],"bpm_out":base.info["bpm_out"],
            "matched":false,"was_matched":base.info["matched"]==true,
            "release_frame":self.end,"first_attack_frame":self.first,
            "landing_pulse_bpm":self.pulse,
            "volume_mode":name,"analysis_ms":base.info["analysis_ms"]
        });
    }
}
