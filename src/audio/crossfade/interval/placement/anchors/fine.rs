//! Resolve one transition within the falling edge of a phrase and one
//! projected beat. Neither can replace missing support with a new cut.
use super::super::average;
use super::{Context, Event, FRAME, HOP, Pairing, Value, coverage, db, dj, json};

mod level;
#[cfg(test)]
mod tests;

use level::Profile;

pub(super) fn supported(new: &[f64], first: usize) -> bool {
    let Some(opening) = new.get(first..first + 120) else {
        return false;
    };
    if db(average(&opening[..10])) < -36. {
        return false;
    }
    // A long pickup can stay quiet. This particular placement would make
    // its first sound replace the entire previous foreground.
    opening[10..70]
        .as_chunks::<10>()
        .0
        .iter()
        .filter(|&w| db(average(w)) > -39.)
        .count()
        >= 3
        && opening[70..120]
            .as_chunks::<10>()
            .0
            .iter()
            .filter(|&w| db(average(w)) > -39.)
            .count()
            >= 2
}

pub(super) fn covered(ctx: &Context<'_>, point: Pairing) -> bool {
    let join = point.edge.join / HOP;
    let end = ctx.finish / HOP;
    let stop = end - join + 100;
    if stop > ctx.new.len() || end > ctx.old.len() {
        return false;
    }
    // A 400 ms hole is material even if a single earlier hit was loud.
    // The short internal rests of a recording retain their own dynamics.
    let mut missing = 0;
    for tick in join.saturating_sub(40)..join + stop {
        let old = if tick < end { ctx.old[tick] } else { 0. };
        let new = tick.checked_sub(join).map_or(0., |i| ctx.new[i]);
        if db(old + new) < -48. {
            missing += 1;
            if missing >= 40 && tick >= join {
                return false;
            }
        } else {
            missing = 0;
        }
    }
    true
}

// A projected second beat needs the existing localized pulse hypothesis,
// a preceding low attack on that grid, an audible tail and a real new low.
// It is not evidence that the tempo of the two recordings is the same.
#[cfg(test)]
fn neighbor(ctx: &Context<'_>, points: &[Event]) -> Option<Event> {
    let phase = points.iter().find(|p| p.kind == "pulse")?.tick;
    let bpm = ctx.base.info["bpm_out"]
        .as_f64()
        .filter(|b| (55.0..=220.).contains(b))?;
    let period = (6000. / bpm).round() as usize;
    // The projected pulse must also agree with independently located low
    // attacks. Ambiguous half-time and double-time estimates stay unresolved.
    let mut support = false;
    for p in points
        .iter()
        .filter(|p| p.pulses >= 3 && p.tick.abs_diff(phase) <= period)
    {
        let local = p.period?;
        if (local * bpm / 6000. - 1.).abs() > 0.03 {
            return None;
        }
        support = true;
    }
    if !support {
        return None;
    }
    let prior = phase.checked_sub(period)?;
    let predicted = phase + period;
    if predicted > ctx.last + 15
        || predicted + 10 > ctx.old.len()
        || db(average(ctx.low_b.get(ctx.first..ctx.first + 8)?)) < -32.
        || db(average(&ctx.old[phase..predicted])) < -36.
    {
        return None;
    }
    let low = ctx.low_a;
    let hit = (prior.saturating_sub(6).max(8)..=prior + 6).any(|t| {
        let Some(after) = low.get(t..t + 8) else {
            return false;
        };
        let level = db(average(after));
        level >= -33. && level >= db(average(&low[t - 8..t])) + 5.
    });
    if !hit
        || low
            .get(phase..predicted + 8)?
            .windows(8)
            .any(|w| db(average(w)) > -32.)
    {
        return None;
    }
    Some(Event {
        tick: predicted,
        kind: "adjacent_pulse",
        pulses: 0,
        period: None,
    })
}

fn probe(ctx: &Context<'_>, exit: Event, first: Event, used: &[Pairing]) -> Option<Pairing> {
    let pick = ctx.place(exit, first).ok()?;
    (coverage::distinct(used, pick, 2) && covered(ctx, pick)).then_some(pick)
}

pub(super) fn check(
    data: &coverage::Coverage<'_>,
    pick: Pairing,
    report: &mut Value,
) -> Option<Pairing> {
    let p = pick.edge.release(data.context.base, data.context.len)?;
    let pitch = dj::cue_harmony(&p, data.tail, data.head);
    let veto = pitch.zip(data.harmony).is_some_and(|(x, a)| x > a + 0.06);
    if cfg!(test) {
        report["pitch"] = pitch.into();
        report["veto"] = veto.into();
    }
    (!veto).then_some(pick)
}

pub(super) fn refine(
    data: &coverage::Coverage<'_>,
    #[cfg(test)] points: &[Event],
    used: &[Pairing],
    release: usize,
    first: Event,
    log: &mut Value,
) -> [Option<Pairing>; 2] {
    let ctx = data.context;
    if cfg!(test) {
        *log = json!({});
    }
    if first.tick != ctx.first || !supported(ctx.new, ctx.first) {
        if cfg!(test) {
            log["reason"] = "isolated_or_quiet_front".into();
        }
        return [None; 2];
    }
    // Preserve the entry, final old note, release automation and protected
    // source ranges. A level estimate cannot create a new musical anchor.
    let viable: Vec<_> = (release.saturating_sub(60)..=release + 10)
        .filter(|&tick| coverage::decline(ctx.old, ctx.low_a, tick))
        .filter_map(|tick| {
            let exit = Event {
                tick,
                kind: "decline_edge",
                pulses: 0,
                period: None,
            };
            probe(ctx, exit, first, used)
        })
        .collect();
    if cfg!(test) {
        log["eligible_ticks"] = viable.len().into();
    }
    let mut finer = None;
    if !viable.is_empty() {
        let old = Profile::measure(data.tail, release.saturating_sub(230), ctx.finish / HOP);
        let new = Profile::measure(data.head, 0, first.tick + 150);
        let mut ranked = Vec::new();
        for p in viable {
            let x = p.exit.tick;
            let estimates = [x - 1, x, x + 1].map(|t| level::estimate(&old, &new, t, first.tick));
            let worst = estimates.iter().map(|m| m.cost()).fold(0., f64::max);
            ranked.push((worst, p, estimates));
        }
        ranked.sort_by(|(a, p, _), (b, q, _)| a.total_cmp(b).then(p.exit.tick.cmp(&q.exit.tick)));
        let (cost, p, estimates) = ranked[0];
        let mut row = Value::Null;
        if cfg!(test) {
            row = json!({"x":p.exit.tick,"y":first.tick,"cost":cost,"estimates":estimates});
        }
        finer = check(data, p, &mut row);
        if cfg!(test) {
            log["edge"] = row;
        }
    }
    #[cfg(not(test))]
    let beat = None;
    #[cfg(test)]
    let beat = neighbor(ctx, points)
        .and_then(|x| probe(ctx, x, first, used))
        .filter(|p| finer.is_none_or(|a| a.edge.join.abs_diff(p.edge.join) >= 2 * HOP))
        .and_then(|p| {
            log["beat"] = json!({"x":p.exit.tick,"y":first.tick});
            check(data, p, &mut log["beat"])
        });
    [finer, beat]
}
