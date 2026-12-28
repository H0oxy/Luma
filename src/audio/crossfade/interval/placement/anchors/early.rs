//! An incoming bass note can coincide with the very first sound. Test
//! only the bass subtraction on an existing, separately rendered opening.
use super::super::{average, energy};
use super::{FRAME, HOP, Plan, RATE, attack, db, eligible, json};
use crate::audio::crossfade::render_pair::tone;
use serde_json::Value;

#[cfg(test)]
mod tests;

pub(in crate::audio::crossfade) fn reference(name: &str) -> &'static str {
    match name {
        "early_base" => "face_front",
        "early_first" => "face_first_front",
        "early_next" => "face_next_front",
        _ => panic!("Unknown early bass comparison"),
    }
}

// Locate the first physical low-band rise independently of the
// broadband attack. No later event can replace a failed first note.
fn entrance(low: &[f64], first: usize, last: usize) -> Option<usize> {
    let stop = last.min(low.len().checked_sub(40)?);
    (first..=stop).find(|&i| db(low[i]) >= -40. && db(low[i + 1]) >= -40.)
}

fn check(
    new: &[f64],
    full: &[f64],
    old: &[f64],
    at: usize,
    report: &mut Value,
) -> Result<(), &'static str> {
    let end = at + 40;
    if at < 2 || new.len() < end || full.len() < end || old.len() < end {
        return Err("unsupported_attack_window");
    }
    let before = db(average(&new[at.saturating_sub(6)..at]));
    let front = db(average(&new[at..at + 2]));
    let hit = db(average(&new[at..at + 4]));
    // Do not count the first kick three times. The independent evidence
    // can confirm an event, never move its original timestamp.
    let windows = [(0, 10), (10, 25), (25, 40)].map(|(i, j)| {
        let v = &new[at + i..at + j];
        let bass = db(average(v));
        let body = db(average(&full[at + i..at + j]));
        let active = v.iter().filter(|&&e| db(e) >= -40.).count();
        (bass, body, active)
    });
    let loudest = old.windows(4).map(average).fold(0., f64::max);
    let transient = db(old.iter().copied().fold(0., f64::max));
    *report = json!({
        "attack_frame":at * HOP, "low_before":before, "low_40":hit,
        "windows":windows,"old_max_40":db(loudest),"low_20":front,"old_max_10":transient,
    });
    if front < -40. || front < before + 3. || hit < -34. || hit < before + 6. || windows[0].0 < -35.
    {
        return Err("no_early_bass");
    }
    if windows
        .iter()
        .any(|&(bass, body, active)| bass < -39. || bass < body - 18. || active < 5)
    {
        return Err("no_continuation");
    }
    // A later stronger note cannot rescue a separated, weaker one.
    if new[at..end]
        .windows(5)
        .any(|w| db(average(w)) < (hit - 22.).max(-40.))
    {
        return Err("interrupted_note");
    }
    // The full remainder of the old source may contain a returning bass,
    // even if the first 400 ms are empty.
    if db(loudest) > (-34.0_f64).min(hit - 10.) || transient > (-30.0_f64).min(hit - 6.) {
        return Err("old_bass_present");
    }
    Ok(())
}

fn open(plan: &mut Plan, frame: usize, data: &mut Value) -> Result<(), &'static str> {
    let n = plan.curve.len().saturating_sub(1);
    if n < 2 || plan.frames < 2 || !(2 * HOP..plan.frames).contains(&frame) {
        return Err("short_grid");
    }
    let step = (plan.frames - 1) as f64 / n as f64;
    let left = (frame.saturating_sub(16 * HOP) as f64 / step).ceil() as usize;
    let right = ((frame - (2 * HOP).min(frame / 2)) as f64 / step).floor() as usize;
    if step > 2. * HOP as f64 || left >= right || right >= n {
        return Err("coarse_grid");
    }
    let mut previous = 1.0_f32;
    let mut changed = false;
    for (i, &[_a, b, _x, y]) in plan.curve.iter().enumerate().skip(left) {
        if !(b >= 0. && y >= 0. && y <= b + 1e-6) {
            return Err("unsupported_gain");
        }
        if b >= 0.1 {
            let removed = y / b;
            if removed > previous + 0.1 {
                return Err("protected_dip");
            }
            previous = previous.min(removed);
        }
        if i >= right && i as f64 * step <= (frame + 10 * HOP) as f64 && y >= 0.1 {
            changed = true;
        }
    }
    if !changed || plan.curve[n][3] != 0. {
        return Err("no_safe_change");
    }
    // Ramp only the new subtraction. A shortened lead naturally uses
    // fewer knots, without a step at the first frame or a new dip.
    let mut bass = plan.curve[left][1] - plan.curve[left][3];
    let sustain = ((frame + 40 * HOP) as f64 / step).ceil() as usize;
    for (i, row) in plan.curve.iter_mut().enumerate().skip(left + 1) {
        let weight = right.saturating_sub(i) as f32 / (right - left) as f32;
        row[3] *= weight;
        let level = row[1] - row[3];
        if i <= sustain && level + 1e-6 < bass {
            return Err("nonmonotone_opening");
        }
        bass = level;
    }
    data["ramp_knots"] = json!([left, right]);
    // The deadline need not be the first knot with permanent zero
    // subtraction, nor does it mean the volume fader has reached unity.
    let first = plan
        .curve
        .iter()
        .rposition(|p| p[3] != 0.)
        .map_or(0, |i| i + 1);
    data["deadline_frame"] = (right as f64 * step).ceil().into();
    data["zero_knot"] = first.into();
    Ok(())
}

pub(in crate::audio::crossfade) fn trial(
    reference: Option<Plan>,
    tail: &[u8],
    head: &[u8],
    report: &mut Value,
) -> Result<Plan, &'static str> {
    let mut plan = reference.ok_or("no_front_control")?;
    if !eligible(&plan)
        || plan.retimed.is_some()
        || plan.leading != 0
        || plan.info["shoulders"]["action"] != "front"
        || plan.info["bass"] != true
        || plan.info["matched"] == true
    {
        return Err("protected_control");
    }
    let first = plan.info["first_attack_frame"]
        .as_u64()
        .ok_or("no_marker")? as usize;
    if !first.is_multiple_of(HOP) || first > RATE || first + 40 * HOP > plan.frames {
        return Err("outside_opening");
    }
    let prefix = 40 * HOP;
    let start = (tail.len() / FRAME)
        .checked_sub(plan.target() + prefix)
        .ok_or("no_history")?;
    let old = tail
        .get(start * FRAME..(start + prefix + plan.frames) * FRAME)
        .ok_or("old_length")?;
    let last = RATE.min(plan.frames - 40 * HOP).min(first + 16 * HOP);
    let input = head.get(..(last + 40 * HOP) * FRAME).ok_or("new_length")?;
    let low = attack::low(input);
    let at = entrance(&low, first / HOP, last / HOP);
    let frame = at.unwrap_or(first / HOP) * HOP;
    // Warm up the causal filter with actual old audio. Include the
    // final partial tick by zero padding only beyond the retained end.
    let mut old = old.to_vec();
    old.resize(old.len().next_multiple_of(HOP * FRAME), 0);
    let confirmed = check(
        &low,
        &energy(input),
        &attack::low(&old)[40..],
        frame / HOP,
        report,
    );
    report["first_frame"] = first.into();
    report["located_frame"] = json!(at.map(|t| t * HOP));
    if at.is_none() {
        return Err("no_bass_onset");
    }
    confirmed?;
    open(&mut plan, frame, report)?;
    plan.info.as_object_mut().unwrap().remove("pivot");
    plan.info.as_object_mut().unwrap().remove("bass_width");
    tone::record_crossing(&mut plan);
    plan.info["early_bass"] = report.clone();
    Ok(plan)
}
