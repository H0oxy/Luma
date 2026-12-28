//! Offline factorial controls. Reuse A's normalized automation on two
//! approved placements. Change each side independently on those same clocks.
use super::super::{average, db, eligible, energy};
use super::{FRAME, HOP, Pairing, Plan, RATE, Search, dj, events, json, opening};
use serde::Serialize;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Serialize, Debug)]
struct Shoulder {
    tick: usize,
    ramp_knots: usize,
    ramp_frames: f64,
    target: f32,
    level: f64,
    other: f64,
}

// A rough ceiling on the early sum when the other source is still at
// unity. Correlation, the crossover and the limiter need real PCM checks.
fn target(signal: f64, other: f64) -> f32 {
    ((1.32 * signal.max(other) - other) / signal).sqrt().min(1.) as f32
}

// On a coarse grid, the first knot can lie after the nominal 5 ms
// opening. Reject a transient anywhere in the added interval, even
// if the opposite stereo channel stays quiet.
fn rising_safe(source: &[u8], ramp: f64) -> bool {
    let frames = source[..4 * HOP * FRAME].as_chunks::<FRAME>().0;
    [0, 2].into_iter().all(|side| {
        let mut dry = 0.;
        let mut wet = 0.;
        let mut early = 0_f64;
        let mut late = 0_f64;
        for (i, frame) in frames.iter().enumerate() {
            let x = f64::from(i16::from_le_bytes([frame[side], frame[side + 1]]));
            let gain = (i as f64 / ramp).min(1.);
            dry += x * x;
            wet += (x * gain).powi(2);
            if gain < 1. {
                early = early.max(x.abs());
            } else {
                late = late.max(x.abs());
            }
        }
        early < late && wet >= 0.87 * dry
    })
}

fn estimate(p: &Plan, tail: &[u8], head: &[u8], incoming: bool) -> Option<Shoulder> {
    let finish = tail.len().checked_sub(p.trailing * FRAME)?;
    let start = finish.checked_sub(p.frames * FRAME)?;
    let head = head.get(p.leading * FRAME..)?;
    // Limit the onset search, not the subsequent check for competing
    // material. A long overlap can reach its plateau after eight seconds.
    let count = p.frames.max(8 * RATE) * FRAME;
    let mut reversed = Vec::new();
    let source = if incoming {
        head.get(..count)?
    } else {
        // Mirror time, preserving stereo frames and the exact physical end.
        let slice = tail.get(finish.checked_sub(count)?..finish)?;
        reversed.reserve(count);
        for f in slice.as_chunks::<FRAME>().0.iter().rev() {
            reversed.extend_from_slice(f);
        }
        &reversed
    };
    let full = energy(source);
    let tick = events::first_sound(&full[..800])?;
    if tick * HOP + 20 * HOP > p.frames || !opening::safe(source, tick) {
        return None;
    }
    let at = tick * HOP;
    let side = full.get(tick..tick + 20)?;
    let against = |i: usize, n: usize| {
        let bytes = n * HOP * FRAME;
        let left = if incoming {
            start + i * HOP * FRAME
        } else {
            (p.frames - (i + n) * HOP) * FRAME
        };
        let data = if incoming { tail } else { head };
        Some(average(&energy(data.get(left..left + bytes)?)))
    };
    let own = average(side);
    let other = against(tick, 20)?;
    if db(own) < -40.
        || side
            .as_chunks::<10>()
            .0
            .iter()
            .any(|w| w.iter().filter(|&&e| db(e) > -42.).count() < 3)
    {
        return None;
    }
    let n = p.curve.len().checked_sub(1)?;
    let step = (p.frames - 1) as f64 / n as f64;
    if n < 2 || step > 2. * HOP as f64 {
        return None;
    }
    let bound = if tick < 2 {
        RATE / 200
    } else {
        (at * 78 / 100).min(12 * HOP)
    };
    let ramp_knots = ((bound as f64 / step).floor() as usize).max(1);
    let ramp_frames = ramp_knots as f64 * step;
    if (tick < 2 && (ramp_frames > 1.2 * HOP as f64 || !rising_safe(source, ramp_frames)))
        || (tick >= 2 && ramp_frames > bound as f64 + 0.01)
    {
        return None;
    }
    let mut ceiling = target(own, other);
    // A soft pickup may be followed by two dense bodies. Bound the
    // plateau using disjoint 200 ms blocks up to the natural catch-up.
    let mut j = 0;
    let count = (p.frames / HOP).min(full.len());
    for i in (tick + 20..count).step_by(20) {
        while j < n && j as f64 * step <= (i * HOP) as f64 {
            let gain = if incoming {
                p.curve[j][1]
            } else {
                p.curve[n - j][0]
            };
            if gain >= ceiling {
                break;
            }
            j += 1;
        }
        if j == n || j as f64 * step <= (i * HOP) as f64 {
            break;
        }
        let width = (count - i).min(20);
        let later = average(&full[i..i + width]);
        if db(later) > -36. {
            ceiling = ceiling.min(target(later, against(i, width)?));
        }
    }
    Some(Shoulder {
        tick,
        ramp_knots,
        ramp_frames,
        target: ceiling,
        level: db(own),
        other: db(other),
    })
}

fn expose(p: &mut Plan, side: usize, event: Shoulder) -> Option<()> {
    let n = p.curve.len().checked_sub(1)?;
    if n < 2
        || event.ramp_knots == 0
        || event.ramp_knots >= n
        || (p.frames - 1) as f64 > n as f64 * 2. * HOP as f64
    {
        return None;
    }
    let at = |i| if side == 1 { i } else { n - i };
    let end = p.curve[at(n)][side];
    let mut lift = 0_f32;
    // Stop at the first natural convergence. Never reopen a later dip.
    // Avoid a new level jump at the untouched far endpoint.
    for i in 1..n {
        let row = &mut p.curve[at(i)];
        let old = row[side];
        let desired = event.target * (i as f32 / event.ramp_knots as f32).min(1.);
        if old >= event.target {
            break;
        }
        let delta = (desired - old).max(0.);
        // Gain is applied as b * sample - y * low. Raising both by the
        // same amount keeps b-y constant. Treble and sweep still apply.
        row[side] += delta;
        row[side + 2] += delta;
        lift = lift.max(delta);
        if i == n - 1 && delta > 1e-5 && end < event.target {
            return None;
        }
    }
    (lift > 0.02).then_some(())
}

fn geometry(base: &Plan, pick: Pairing, tail: &[u8], head: &[u8]) -> Option<Plan> {
    let mut p = pick.edge.variant(base, tail.len() / FRAME, "placement")?;
    if dj::cue_harmony(&p, tail, head)
        .zip(dj::cue_harmony(base, tail, head))
        .is_some_and(|(x, a)| x > a + 0.06)
    {
        return None;
    }
    if base.leading > 0 {
        p.info.as_object_mut()?.remove("bpm_in");
    }
    p.info["event_in"] = json!(pick.entry);
    p.info["event_out"] = json!(pick.exit);
    p.info["aligned_entry_frame"] = (pick.entry.tick * HOP).into();
    Some(p)
}

impl Search {
    pub(in crate::audio::crossfade) fn shoulders(
        &self,
        base: &Plan,
        tail: &[u8],
        head: &[u8],
        name: &str,
    ) -> Option<Plan> {
        if !eligible(base)
            || base.retimed.is_some()
            || base.frames < RATE * 2
            || base.target() > tail.len() / FRAME
            || base.info["bass"] != true
        {
            return None;
        }
        let request = name.strip_prefix("face_")?;
        let (group, action) = match request.split_once('_') {
            Some(parts) => parts,
            None if matches!(request, "first" | "next" | "return") => (request, "reference"),
            None => ("base", request),
        };
        if group != "base" && base.info["matched"] == true {
            return None;
        }
        let mut p = match group {
            "base" => {
                // A fixed-clock edit cannot restore a cropped entrance.
                if base.leading != 0 {
                    return None;
                }
                base.clone()
            }
            "first" => geometry(base, self.primary?, tail, head)?,
            "next" => geometry(base, *self.alternatives.first()?, tail, head)?,
            "return" => {
                // Counterfactual only. Isolate giving B its prefix back
                // without changing where A ends or any gain coefficient.
                if base.leading == 0 || (self.primary.is_none() && self.alternatives.is_empty()) {
                    return None;
                }
                let mut p = base.clone();
                p.leading = 0;
                for k in [
                    "cue_at",
                    "bpm_in",
                    "musical_entry",
                    "entry_section",
                    "cue_quiet_entry",
                ] {
                    p.info.as_object_mut()?.remove(k);
                }
                p.info["intro"] = 0.into();
                p
            }
            _ => panic!("unknown placement {group}"),
        };
        let mut trial = json!({"geometry":group,"action":action});
        let (front, tail_end) = match action {
            "reference" => (false, false),
            "front" => (true, false),
            "tail" => (false, true),
            "both" => (true, true),
            _ => panic!("unknown sides {action}"),
        };
        for (used, side, key) in [(front, 1, "front"), (tail_end, 0, "tail")] {
            if used {
                let mark = estimate(&p, tail, head, side == 1)?;
                expose(&mut p, side, mark)?;
                if side == 1 {
                    p.info["first_attack_frame"] = (mark.tick * HOP).into();
                }
                trial[key] = json!(mark);
            }
        }
        assert_eq!(p.curve.len(), base.curve.len());
        for (a, b) in base.curve.iter().zip(&p.curve) {
            for j in 0..2 {
                assert!(((a[j] - a[j + 2]) - (b[j] - b[j + 2])).abs() < 1e-6);
            }
        }
        p.info["shoulders"] = trial;
        Some(p)
    }
}
