//! Compare the same physical phrase cells on the two recordings. An
//! overlap being shorter is never by itself evidence that anything improved.
use super::{
    HOP,
    bands::{FULL, HIGH, LOW, MID, Power, Profile, accent, mean},
    markers::Marks,
};
use std::ops::Range;

fn clear(p: Power, s: usize) -> bool {
    p.gain(s) >= -3. && p.other(s) <= 3. && p.level(2) >= p.level(s) - 3.
}

fn improves(a: Power, b: Power, s: usize) -> bool {
    if !clear(b, s) || clear(a, s) {
        return false;
    }
    if a.gain(s) < -3. {
        b.gain(s) - a.gain(s) >= 1.
    } else if a.other(s) > 3. {
        a.other(s) - b.other(s) >= 1.
    } else {
        b.level(2) - b.level(s) - (a.level(2) - a.level(s)) >= 1.
    }
}

fn span(p: &Profile, side: usize, range: Range<usize>, max: f64) -> Option<()> {
    let v = p.source(side, range)?;
    if v.is_empty() {
        return None;
    }
    let level = mean(v, MID);
    if level.level(3 + side) < -60. || level.gain(side) < -0.75 || level.other(side) > max {
        return None;
    }
    let at = if side == 1 {
        0
    } else {
        v.len().checked_sub(10)?
    };
    accent(v.get(at..at + 4)?, side).then_some(())
}

fn inspect(base: &Profile, p: &Profile, s: usize, ranges: [Range<usize>; 2]) -> Option<usize> {
    let lo = ranges[0].start.min(ranges[1].start);
    let hi = ranges[0].end.max(ranges[1].end);
    // Decline any region needing partial-cell reconstruction at a cut.
    if s == 0 && hi * HOP >= (base.join + base.frames).min(p.join + p.frames) {
        return None;
    }
    let mut run = 0;
    let mut longest = 0;
    let mut loss = 0;
    let mut seen = [false; 2];
    let mut weak = 0;
    for start in (lo / 4 * 4..hi).step_by(4) {
        let dry = p.source(s, start..start + 4)?;
        let prior = base.source(s, start..start + 4)?;
        let band = if mean(dry, MID).0[s + 3] >= mean(dry, HIGH).0[s + 3] {
            MID
        } else {
            HIGH
        };
        for (i, (a, b)) in prior.iter().zip(dry).enumerate() {
            let time = start + i;
            let belongs = ranges.each_ref().map(|r| r.contains(&time));
            if !belongs.contains(&true) {
                run = 0;
                weak = 0;
                continue;
            }
            if b[FULL].level(3 + s) > -42. && b[FULL].gain(s) < -3. {
                weak += 1;
                if weak >= 6 {
                    return None;
                }
            } else {
                weak = 0;
            }
            let (left, right) = (a[band], b[band]);
            if right.level(3 + s) < -42. {
                run = 0;
                continue;
            }
            if (left.level(3 + s) - right.level(3 + s)).abs() > 0.05 {
                return None;
            }
            for (hit, active) in seen.iter_mut().zip(belongs) {
                *hit |= active;
            }
            if improves(left, right, s) {
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
            if improves(right, left, s) {
                loss += 1;
            }
        }
    }
    (seen == [true, true] && longest >= 12 && loss < 2).then_some(longest * 10)
}

// Decline a later, newly active accent or returning old bass instead of
// pretending the last measured body was the end of the phrase.
fn no_return(p: &Profile, last: usize, first: usize) -> Option<()> {
    let end = (p.join + p.frames) / HOP;
    let onset = p.join / HOP + first;
    let old = p.source(0, last.saturating_sub(10)..end)?;
    for v in old.windows(20) {
        for band in [FULL, MID, HIGH] {
            let before = mean(&v[..10], band).level(3);
            let after = mean(&v[10..], band).level(3);
            if after > -48. && after - before >= 5. {
                return None;
            }
        }
    }
    let initial = mean(p.source(0, onset..onset + 10)?, LOW);
    if initial.level(1) > -33. {
        for v in p.source(0, onset + 10..end)?.windows(4) {
            let bass = mean(v, LOW);
            if bass.level(0) > -32. && bass.level(0) > initial.level(0) + 5. {
                return None;
            }
        }
    }
    Some(())
}

pub(super) fn compare(base: &Profile, p: &Profile, m: &Marks, first: usize) -> Option<[usize; 2]> {
    let out = m.body.checked_sub(110)?..m.body;
    let tail = m.release.checked_sub(110)?..m.release;
    let entry = m.entry..m.entry + 15;
    let front = m.entry..m.entry + 115;
    // Keep an unambiguous original opening. Do not waive the protection
    // of an earlier pickup for a stronger, later sustained entry.
    if first.abs_diff(m.entry) > 10 || m.body.abs_diff(m.release) > 110 {
        return None;
    }
    let before = p.source(1, 0..first)?;
    if before
        .iter()
        .any(|v| [LOW, MID, HIGH].iter().any(|&b| v[b].level(4) > -42.))
    {
        return None;
    }
    span(p, 0, out.clone(), 3.)?;
    span(p, 0, tail.clone(), 3.)?;
    span(p, 1, entry.clone(), 6.)?;
    span(p, 1, front.clone(), -3.)?;
    // The deployed subset has no new skips. Require a real loss of
    // both foreground parts in the incumbent on their original clocks.
    if mean(base.source(0, out.clone())?, MID).gain(0) > -4.5
        || mean(base.source(1, entry.clone())?, MID).gain(1) > -9.
    {
        return None;
    }
    no_return(p, m.body.max(m.release), first)?;
    let opening = first.min(m.entry)..m.entry + 115;
    Some([
        inspect(base, p, 0, [out, tail])?,
        inspect(base, p, 1, [entry, opening])?,
    ])
}
