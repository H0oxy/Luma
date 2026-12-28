//! An offline probe for a lingering, centered outgoing part. Examine the
//! real unmodified stems after the last accent, never the main volume curve.
use super::super::{Buffers, FRAME};
use super::{HOP, Plan, detect, release};
use serde_json::json;
use std::collections::VecDeque;

pub(in super::super) struct Relief {
    reference: Plan,
    start: usize,
    stop: usize,
}

fn pair(block: &[detect::Energy]) -> (bool, bool) {
    let count = (block.len() * HOP) as f64;
    let full: [f64; 2] =
        std::array::from_fn(|s| block.iter().map(|x| x.stereo[s]).sum::<f64>() / count);
    let center: [f64; 2] =
        std::array::from_fn(|s| block.iter().map(|x| x.center[s]).sum::<f64>() / count);
    let [a, b] = full.map(|p| 10. * p.max(1e-10).log10());
    let both = (0..2).all(|s| center[s] > 0.5 * full[s]);
    let conflict = both && a > -35. && b > -33. && (-10.0..=3.).contains(&(a - b));
    (conflict, a > -32. && a > b + 4.)
}

fn accent(data: &[detect::Energy], start: usize, floor: f64) -> bool {
    let old_level = |s: &[detect::Energy]| {
        let energy = s.iter().map(|x| x.stereo[0]).sum::<f64>() / (s.len() * HOP) as f64;
        10. * energy.max(1e-10).log10()
    };
    data[start.saturating_sub(6)..].windows(10).any(|w| {
        let future = old_level(&w[6..]);
        future > floor && future > old_level(&w[..6]) + 6.
    })
}

fn region(data: &[detect::Energy], first: usize, last: usize) -> Option<usize> {
    // Require independent blocks of middle energy after the protected tail.
    // Avoid cutting through a subsequent foreground phrase in the old part.
    let extent = data.get(first..last)?;
    let blocks = extent
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| pair(w))
        .collect::<Vec<_>>();
    let at = blocks
        .windows(6)
        .position(|w| w[0].0 && w.iter().filter(|v| v.0).count() >= 4)?;
    let start = first + 4 * at;
    // A reappearing old accent matters even underneath a louder entrance.
    (!accent(data, start, -35.) && !data[start..].chunks(4).any(|w| pair(w).1)).then_some(start)
}

impl Relief {
    pub(in super::super) fn measure(reference: Plan, stems: &[u8]) -> Result<Self, &'static str> {
        if !release::eligible(&reference)
            || reference.info["matched"] == true
            || reference.retimed.is_some()
            || reference.leading != 0
            || reference.frames < 35 * HOP
            || reference.sweep.is_some()
            || reference.processing.active()
            || reference.recovery != 0
            || reference.info["bass"] == true
            || reference.curve.iter().any(|k| k[2] != 0. || k[3] != 0.)
            || stems.len() != (reference.frames - 1) * 16
        {
            return Err("unsupported");
        }
        let read = |s: &str| {
            reference.info[s]
                .as_u64()
                .map(|x| x as usize)
                .ok_or("missing_clock")
        };
        let exit = read("decline_tick")?;
        let tick = |s: &str| {
            reference.info[s]["tick"]
                .as_u64()
                .map(|x| x as usize)
                .ok_or("missing_event")
        };
        let entry = tick("event_in")?;
        let join = tick("event_out")?.checked_sub(entry).ok_or("join")?;
        let first = (exit + 35).saturating_sub(join).max(entry + 10);
        let last = read("hold_frames")? / HOP;
        if last < first + 24 || last > reference.frames / HOP {
            return Err("protected_tail");
        }
        let [mid, high] = detect::bands(stems);
        let start = region(&mid, first, last).ok_or("no_persistent_center")?;
        if accent(&high, start, -39.) {
            return Err("returning_high");
        }
        Ok(Self {
            reference,
            start: start * HOP,
            stop: last * HOP,
        })
    }

    pub(in super::super) fn trial(&self, active: bool) -> Option<Plan> {
        let mut p = self.reference.clone();
        let n = p.curve.len().checked_sub(1)?;
        if n < 2 || p.frames < 2 {
            return None;
        }
        let step = (p.frames - 1) as f64 / n as f64;
        if step > HOP as f64 {
            return None;
        }
        let from = (self.start as f64 / step).ceil() as usize;
        let width = (10. * HOP as f64 / step).ceil() as usize;
        if from + width > n || (from + width) as f64 * step > self.stop as f64 {
            return None;
        }
        let amount = if active { 0.25_f32 } else { 0. };
        let shape = (0..=n)
            .map(|i| (i.saturating_sub(from) as f32 / width as f32).min(1.))
            .collect::<Vec<_>>();
        let band = p.processing.treble.get_or_insert_with(Default::default);
        band.soften_exit(&shape, amount, 0.);
        p.info["residual"] = json!({"first_frame":self.start,"hold_frame":self.stop,
            "begin_knot":from,"ramp_intervals":width,"cut":amount});
        Some(p)
    }
}

// Even a zero-depth Treble changes the timed flag in transfer_checked.
// Make the choice on the actual buffered frames before the transfer.
// Only these two offline probes ever set residual on an otherwise dry plan.
pub(in super::super) fn transfer(
    plan: &mut Plan,
    old: &mut Buffers,
    next: &mut Buffers,
    head: VecDeque<u8>,
) -> Option<(usize, f64)> {
    if plan.info.get("residual").is_some() && old.pcm.len() != plan.target() * FRAME {
        plan.processing.treble = None;
        let info = plan.info.as_object_mut().unwrap();
        info.remove("residual");
        info.remove("waveform");
        plan.record_envelope();
    }
    plan.transfer(old, next, head)
}

#[cfg(test)]
mod tests;
