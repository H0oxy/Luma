//! A bounded second look at fully cached, fixed-gain automatic pairs.
//! Keep all work on the existing lookahead worker. Never change a live
//! decision or use user feedback, recording IDs, an external model or disk.
use super::{Buffers, CueHints, CueIndex, FRAME, Plan, RATE, render_preview_with_cues};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

mod bands;
mod dynamics;
mod exposure;
mod markers;
pub(super) mod placement;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transfer_tests;

const HOP: usize = RATE / 100;
const START: usize = 2 * RATE;
const DEADLINE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Default)]
struct Sample {
    dry: [[f32; 2]; 2],
    wet: [[f32; 2]; 2],
    mix: [f32; 2],
}

// Use the same entry point for the queue worker and the offline regression
// harness. The lightweight live planner still reuses only a validated pair.
pub(crate) fn render_cached_pair(
    tail: &[u8],
    head: &[u8],
    duration: f64,
    hints: CueHints,
    cues: Option<&CueIndex>,
    alive: impl Fn() -> bool,
) -> Option<Plan> {
    let a = render_preview_with_cues(tail, head, duration, hints, [None, None], cues)?;
    if !alive() {
        return None;
    }
    if !hints.deep_entry
        || hints.preserve_edges
        || hints.reference.is_some()
        || hints.incoming_seconds < 45.
        || duration < 36.
    {
        return Some(a);
    }
    let started = Instant::now();
    let limit = (duration.min(hints.incoming_seconds) / 3. * RATE as f64) as usize;
    let valid = || alive() && started.elapsed() < DEADLINE;
    let candidate = choose(&a, tail, head, limit, valid)
        .and_then(|p| p.complete_preview(tail, head, duration))
        .filter(|_| valid());
    alive().then_some(candidate.unwrap_or(a))
}

fn choose(
    base: &Plan,
    tail: &[u8],
    head: &[u8],
    limit: usize,
    valid: impl Fn() -> bool,
) -> Option<Plan> {
    let len = tail.len() / FRAME;
    // The deployed comparison requires both recordings to be present in
    // both plans on their original clocks, with a fully resolved ending.
    if !valid()
        || base.leading != 0
        || base.recovery != 0
        || base.retimed.is_some()
        || base.info["matched"] == true
        || base.info["preserve_edges"] == true
        || base.frames < 2 * RATE
        || base.target().checked_add(START)? > len
        || base.frames + START > head.len() / FRAME
        || [
            "cue_at",
            "vocal_after",
            "loop_beats",
            "effect",
            "mix_reference",
            "dj_strategy",
        ]
        .iter()
        .any(|k| base.info.get(k).is_some())
    {
        return None;
    }
    let [mut center, earlier, later] = placement::candidates(base, tail, head)?;
    let first = center.info["first_attack_frame"].as_u64()? as usize;
    let marks = markers::locate(tail, head, base.trailing)?;
    if !valid()
        || center.trailing > base.trailing
        || center.frames >= base.frames
        || earlier.frames != center.frames + HOP
        || later.frames + HOP != center.frames
        || first + 10 * HOP > later.frames
        || !first.is_multiple_of(HOP)
    {
        return None;
    }
    let reference = inspect(base, tail, head, false)?.0;
    let mut measurements = Vec::with_capacity(3);
    for p in [&center, &earlier, &later] {
        if !valid()
            || p.leading != 0
            || p.trailing != center.trailing
            || p.retimed.is_some()
            || p.recovery != 0
            || p.frames > limit.min(12 * RATE)
            || p.frames > len.checked_sub(p.trailing)? / 3
            || p.info["first_attack_frame"] != center.info["first_attack_frame"]
            || p.info["release_frame"] != center.info["release_frame"]
            || p.info["matched"] != false
            || p.info["bass"] != false
            || p.curve.len() > 4096
        {
            return None;
        }
        let (actual, steps) = inspect(p, tail, head, true)?;
        if !actual.safe(&reference, first) {
            return None;
        }
        let gained = exposure::compare(&reference, &actual, &marks, first / HOP)?;
        measurements.push(serde_json::json!({"steps_db":steps, "gained_ms":gained}));
    }
    if !valid() {
        return None;
    }
    center.info["interval_verified"] = true.into();
    center.info["interval_checks"] = measurements.into();
    // Every knot is part of the actual gain interpolation. At a 5 ms
    // opening, the usual 101-point preview could miss the entire attack.
    center.info["envelope"] = serde_json::json!(
        center
            .curve
            .iter()
            .map(|&[a, b, x, y]| [a, b, a - x, b - y, 0., 0.])
            .collect::<Vec<_>>()
    );
    Some(center)
}

fn decode([a, b, c, d]: [u8; FRAME]) -> [i16; 2] {
    [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]
}

fn scale(stereo: [i16; 2]) -> [f32; 2] {
    stereo.map(|s| f32::from(s) / 32768.)
}

fn inspect(
    plan: &Plan,
    tail: &[u8],
    head: &[u8],
    trial: bool,
) -> Option<(bands::Profile, [f32; 3])> {
    let join = (tail.len() / FRAME).checked_sub(plan.target())?;
    let origin = join.checked_sub(START)?;
    let length = plan.frames;
    let input = head.get(..(length + START) * FRAME)?;
    let mut old = Buffers {
        pcm: tail.get(join * FRAME..)?.to_vec().into(),
        ..Default::default()
    };
    let mut next = Buffers::default();
    plan.clone()
        .transfer(&mut old, &mut next, input.to_vec().into())?;
    let fade = next.fade.as_mut()?;
    if fade.advance != 0 || fade.frames != length || next.pcm.len() != input.len() {
        return None;
    }
    let stems = Cell::new([[0.; 2]; 2]);
    let mut frame = fade.observed(|x, y| stems.set([x, y]));
    let source = tail[origin * FRAME..].as_chunks::<FRAME>().0;
    let mut result = Vec::with_capacity(2 * START + length);
    for &raw in source.get(..START)? {
        let a = scale(decode(raw));
        result.push(Sample {
            dry: [a, [0.; 2]],
            wet: [a, [0.; 2]],
            mix: a,
        });
    }
    for (i, &raw) in input.as_chunks::<FRAME>().0.iter().enumerate() {
        let a = source
            .get(START + i)
            .copied()
            .map_or([0.; 2], |x| scale(decode(x)));
        let input = decode(raw);
        let b = scale(input);
        let mix = scale(frame(input));
        let wet = if i + 1 < length {
            let pair = stems.get();
            if (0..2).any(|ch| (pair[0][ch] + pair[1][ch]).abs() > 32767.) {
                return None;
            }
            pair.map(|v| v.map(|x| x / 32768.))
        } else {
            [[0.; 2], b]
        };
        result.push(Sample {
            dry: [a, b],
            wet,
            mix,
        });
    }
    let steps = if trial {
        dynamics::check(&result, START, length)?
    } else {
        [0.; 3]
    };
    Some((bands::Profile::measure(&result, join, length), steps))
}
