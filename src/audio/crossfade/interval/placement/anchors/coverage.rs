//! Bound extra work separately from the original shortlist. No event can
//! change the start of the incoming recording or buy a new cut.
use super::super::average;
use super::{Context, Event, HOP, Pairing, Value, db, dj, json};

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) const NAMES: [&str; 3] = ["anchor_repeat", "anchor_late", "anchor_balance"];

pub(super) struct Coverage<'a> {
    pub context: &'a Context<'a>,
    pub tail: &'a [u8],
    pub head: &'a [u8],
    pub harmony: Option<f32>,
}

pub(super) fn distinct(used: &[Pairing], pick: Pairing, distance: usize) -> bool {
    used.iter()
        .all(|a| a.edge.join.abs_diff(pick.edge.join) >= distance * HOP)
}

// A second exit for the same late entrance, or a later entrance that
// the two original slots could not cover. Never relabel a near duplicate.
fn additional(rows: &[Pairing], used: &[Pairing], first: usize, repeat: bool) -> Vec<Pairing> {
    let Some(last) = used
        .iter()
        .map(|p| p.entry.tick)
        .filter(|&t| t > first)
        .max()
    else {
        return vec![];
    };
    rows.iter()
        .copied()
        .filter(|&p| {
            let t = p.entry.tick;
            let wanted = if repeat {
                t > first
                    && used
                        .iter()
                        .any(|a| a.entry.tick == t && a.exit.tick != p.exit.tick)
            } else {
                t >= last + 25
            };
            wanted && distinct(used, p, 15)
        })
        .collect()
}

// Require a drop on both time scales in the source itself. A drum break,
// a lone accent or a returning bass part is not a lasting handover.
pub(super) fn decline(old: &[f64], low: &[f64], t: usize) -> bool {
    if t < 100 || t + 45 > old.len().min(low.len()) {
        return false;
    }
    let previous = db(average(&old[t - 40..t]));
    let sustained = old[t - 40..t]
        .as_chunks::<10>()
        .0
        .iter()
        .filter(|&w| db(average(w)) > -36.)
        .count()
        >= 3;
    if !sustained
        || previous < -32.
        || db(average(&old[t..t + 10])) > db(average(&old[t - 10..t])) - 3.
        || db(average(&old[t..t + 40])) > previous - 3.
        || old[t + 20..]
            .windows(15)
            .any(|w| db(average(w)) > previous - 4.)
    {
        return false;
    }
    let bass = db(average(&low[t - 40..t]));
    // An early return can fall entirely inside the initial decay window.
    // Distinguish an upswing from a still audible, decreasing bass note.
    if low[t..t + 24].windows(8).any(|w| {
        let next = db(average(&w[4..]));
        next > (bass - 6.).max(-34.) && next > db(average(&w[..4])) + 4.
    }) {
        return false;
    }
    !low[t + 20..]
        .windows(8)
        .any(|w| db(average(w)) > (bass - 4.).max(-34.))
}

// This is an ordering estimate on undecorated powers only. The K-weighted
// test observes the actual output, including phase, filters and limiter.
fn mismatch(ctx: &Context<'_>, t: usize) -> f64 {
    let start = ctx.first;
    [10, 40, 100]
        .into_iter()
        .map(|n| {
            let old = &ctx.old[t..(t + n).min(ctx.old.len()).min(ctx.finish / HOP)];
            let before = db(average(&ctx.old[t - n..t]));
            let after =
                db(old.iter().sum::<f64>() / n as f64 + average(&ctx.new[start..start + n]));
            (before - after).abs()
        })
        .fold(0., f64::max)
}

fn balanced(
    ctx: &Context<'_>,
    release: usize,
    first: Event,
    used: &[Pairing],
    log: &mut Value,
) -> Vec<Pairing> {
    let mut ranked = vec![];
    let mut checked = 0;
    let mut refused = 0;
    if first.tick != ctx.first || ctx.new.len() < first.tick + 100 {
        return vec![];
    }
    for tick in release.saturating_sub(60)..=release + 10 {
        if !decline(ctx.old, ctx.low_a, tick) {
            continue;
        }
        checked += 1;
        // A level change alone is not evidence for a beat.
        let exit = Event {
            tick,
            kind: "sustained_decline",
            pulses: 0,
            period: None,
        };
        let Ok(pair) = ctx.place(exit, first) else {
            refused += 1;
            continue;
        };
        if !distinct(used, pair, 10) {
            continue;
        }
        let score = mismatch(ctx, tick) + pair.cost;
        ranked.push((score, pair));
    }
    ranked.sort_by(|(a, x), (b, y)| a.total_cmp(b).then(x.exit.tick.cmp(&y.exit.tick)));
    if cfg!(test) {
        log["decline"] = json!({"durable":checked,"outside_guards":refused,
            "distinct":ranked.len(),"best":ranked.first().map(|(score,x)|json!({"x":x.exit.tick,"estimate":score}))});
    }
    ranked.into_iter().map(|(_, x)| x).collect()
}

impl Coverage<'_> {
    pub(super) fn find(
        &self,
        rows: &[Pairing],
        original: &[Pairing],
        release: usize,
        first: Event,
    ) -> ([Option<Pairing>; 3], Value) {
        let mut picks = [None; 3];
        let mut used = original.to_vec();
        let mut log = Value::Null;
        for (i, slot) in picks.iter_mut().enumerate() {
            let candidates = if i == 2 {
                balanced(self.context, release, first, &used, &mut log)
            } else {
                additional(rows, &used, first.tick, i == 0)
            };
            #[cfg(test)]
            let mut tried = Vec::new();
            for choice in candidates.iter().take(2) {
                let Some(plan) = choice.edge.release(self.context.base, self.context.len) else {
                    continue;
                };
                let pitch = dj::cue_harmony(&plan, self.tail, self.head);
                let veto = pitch.zip(self.harmony).is_some_and(|(x, a)| x > a + 0.06);
                #[cfg(test)]
                tried.push(
                    json!({"x":choice.exit.tick,"y":choice.entry.tick,"pitch":pitch,"veto":veto}),
                );
                if !veto {
                    *slot = Some(*choice);
                    used.push(*choice);
                    break;
                }
            }
            #[cfg(test)]
            {
                log[NAMES[i]] = json!({"available":candidates.len(),"checked":tried});
            }
        }
        (picks, log)
    }
}
