//! Offline, independent low-band and filter changes on one verified attack.
//! Leave the main faders, upper bands and the original crossover circuit intact.
use super::{FRAME, Plan, RATE, Study, attack, record_crossing};
use serde_json::json;

const HOP: usize = RATE / 100;

pub(in super::super) fn requested(name: &str) -> bool {
    matches!(
        name,
        "eq_stagger" | "eq_snap" | "eq_wet" | "eq_stagger_wet" | "eq_snap_wet"
    )
}

pub(in super::super) struct Exchange {
    frame: usize,
    previous: usize,
}

// Reject moving targets. A small change to the original estimate must not
// switch between two different drum notes. A quiet grace note followed by
// a much stronger attack is ambiguous for an early bass exchange.
fn confirm(low: &[f64], center: usize, radius: usize, at: usize) -> Option<usize> {
    let shifts = [center.checked_sub(1)?, center, center + 1];
    let mut verified = [0; 3];
    for (tick, t) in verified.iter_mut().zip(shifts) {
        *tick = attack::find(low, t, radius)?;
        if tick.abs_diff(at) > 1 {
            return None;
        }
    }
    let tick = verified[1];
    if tick.abs_diff(center) > radius || tick < 40 || tick + 100 > low.len() {
        return None;
    }
    let mean = |i, n| low[i..i + n].iter().sum::<f64>() / n as f64;
    let first = mean(tick, 6);
    let next = mean(tick, 40);
    let after = mean(tick + 40, 60);
    // A soft isolated hit can borrow the sustained power of the next
    // beat. Reject it when a quiet gap separates the two sounds.
    let another_beat = (28..=65).any(|i| {
        mean(tick + i, 6) > 8. * first && (6..=i - 8).any(|j| mean(tick + j, 8) < 0.1 * first)
    });
    if first < 0.00004
        || first < 1.5 * mean(tick - 6, 6)
        || after < 0.35 * next
        || another_beat
        || (8..=27).any(|i| {
            let passed = mean(tick + i, 6);
            passed > 8. * first && passed > 4. * mean(tick + i - 7, 6)
        })
    {
        return None;
    }
    Some(tick)
}

impl Exchange {
    pub(in super::super) fn measure(study: &Study, base: &Plan, head: &[u8]) -> Option<Self> {
        let span = base.frames as f64 / HOP as f64;
        let at = (f64::from(study.attack?) * span).round() as usize;
        let center = (base.info["pivot"].as_f64()? * span).round() as usize;
        let radius = if base.info["matched"] == true { 12 } else { 65 };
        let end = (base.leading + (center + radius + 102) * HOP) * FRAME;
        let low = attack::low(head.get(base.leading * FRAME..end.min(head.len()))?);
        let tick = confirm(&low, center, radius, at)?;
        let frame = tick * HOP;
        let previous = at * HOP;
        (frame >= RATE * 2 / 5 && frame + RATE * 2 / 5 <= base.frames)
            .then_some(Self { frame, previous })
    }

    pub(in super::super) fn apply(&self, base: &Plan, name: &str) -> Option<Plan> {
        let mut p = base.clone();
        let change_bass = name != "eq_wet";
        let fraction = self.frame as f64 / p.frames as f64;
        if change_bass {
            let snap = name.starts_with("eq_snap");
            let knots = adjust(&mut p, self.frame, snap)?;
            p.info["bass_probe"] = name.into();
            p.info["exchange_knots"] = knots;
            p.info.as_object_mut()?.remove("pivot");
            record_crossing(&mut p);
            p.info["advance_ms"] =
                ((fraction - p.info["pivot"].as_f64()?) * p.frames as f64 * 1000. / RATE as f64)
                    .into();
        }
        if name.ends_with("_wet") {
            p.sweep.as_mut()?.open_incoming(p.frames, self.frame)?;
            p.info["incoming_hp_limit_ms"] = json!([300, 100]);
        }
        p.info["attack_fraction"] = fraction.into();
        p.info["exchange_frame"] = self.frame.into();
        p.info["initial_attack_frame"] = self.previous.into();
        p.info["control_points"] = p.curve.len().into();
        Some(p)
    }
}

// Use the native 10 ms control grid, with all times rounded to real
// knots. The incoming low end gets a head start. In the shorter variant
// the old note stays at its original gain for one or two more knots.
fn adjust(p: &mut Plan, hit: usize, snap: bool) -> Option<serde_json::Value> {
    let n = p.curve.len().checked_sub(1)?;
    if n < 2 || hit < RATE / 3 || hit >= p.frames {
        return None;
    }
    let step = (p.frames - 1) as f64 / n as f64;
    if !(0.008..=0.012).contains(&(step / RATE as f64)) {
        return None;
    }
    let index = |ms: f64| (hit as f64 - ms * RATE as f64 / 1000.) / step;
    let left = index(160.).ceil() as usize;
    let middle = index(70.).round() as usize;
    let open = index(20.).floor() as usize;
    let end = index(if snap { 4. } else { 10. }).floor() as usize;
    let start = if snap {
        end - 1
    } else {
        index(40.).ceil() as usize
    };
    if !(left < middle && middle < open && start < end && open <= end && end < n) {
        return None;
    }
    // Do not permanently cut a deliberate return of the outgoing bass,
    // or reopen a low end later suppressed to protect another event.
    let (mut strongest, mut weakest) = (0.0_f32, 1.0_f32);
    for &[a, b, x, y] in &p.curve[left..] {
        if a >= 0.1 {
            strongest = strongest.max(x / a);
            if x / a < strongest - 0.1 {
                return None;
            }
        }
        if b >= 0.1 {
            weakest = weakest.min(y / b);
            if y / b > weakest + 0.1 {
                return None;
            }
        }
    }
    let lerp = |i: usize, a: usize, b: usize| (i.saturating_sub(a) as f32 / (b - a) as f32).min(1.);
    let mut changed = false;
    for (i, [a, _, x, y]) in p.curve.iter_mut().enumerate().skip(left) {
        let orig = [*x, *y];
        if i >= start {
            *x = x.max(*a * lerp(i, start, end));
        }
        let release = 0.25 * lerp(i, left, middle) + 0.75 * lerp(i, middle, open);
        *y *= 1. - release;
        changed |= (orig[0] - *x).abs().max((orig[1] - *y).abs()) > 1e-4;
    }
    let to_frame = |i: usize| (i as f64 * step).round() as usize;
    changed.then(|| {
        json!({
            "incoming": [to_frame(left), to_frame(middle), to_frame(open)],
            "outgoing": [to_frame(start), to_frame(end)],
        })
    })
}

#[cfg(test)]
mod tests;
