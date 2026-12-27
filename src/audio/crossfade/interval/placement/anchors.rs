//! Joint placement. Keep the whole pickup. An attractive later event never
//! grants permission to trim either recording.
use super::{FRAME, HOP, Landing, Plan, RATE, attack, db, eligible, energy};
use crate::audio::crossfade::{TAIL_SECONDS, analysis::dj};
use events::{Event, Exit};
use serde_json::{Value, json};

mod coverage;
#[cfg(test)]
pub(in crate::audio::crossfade) mod early;
mod events;
mod fine;
mod interval;
mod opening;
mod pulse;
#[cfg(test)]
mod shoulders;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Pairing {
    edge: Landing,
    exit: Event,
    entry: Event,
    cost: f64,
}

impl Pairing {
    fn plan(self, base: &Plan, len: usize) -> Option<Plan> {
        let mut p = self.edge.release(base, len)?;
        opening::apply(&mut p, self.edge);
        if base.leading != 0 {
            p.info.as_object_mut()?.remove("bpm_in");
        }
        p.info["event_in"] = json!(self.entry);
        p.info["event_out"] = json!(self.exit);
        p.info["aligned_entry_frame"] = (self.entry.tick * HOP).into();
        p.info["event_cost"] = self.cost.into();
        Some(p)
    }
}

#[derive(Default)]
pub(in crate::audio::crossfade) struct Search {
    interval: [Option<Pairing>; 3],
    #[cfg(test)]
    primary: Option<Pairing>,
    #[cfg(test)]
    other_exit: Option<Pairing>,
    #[cfg(test)]
    alternatives: Vec<Pairing>,
    #[cfg(test)]
    extra: [Option<Pairing>; 3],
    #[cfg(test)]
    fine: [Option<Pairing>; 2],
    #[cfg(test)]
    pub(in crate::audio::crossfade) report: Value,
}

impl Search {
    fn rejected(why: &str) -> Self {
        #[cfg(test)]
        {
            Self {
                report: json!({"reason":why}),
                ..Self::default()
            }
        }
        #[cfg(not(test))]
        {
            let _ = why;
            Self::default()
        }
    }

    fn trio(&self, base: &Plan, len: usize) -> Option<[Plan; 3]> {
        let [Some(center), Some(earlier), Some(later)] = self.interval else {
            return None;
        };
        Some([
            center.plan(base, len)?,
            earlier.plan(base, len)?,
            later.plan(base, len)?,
        ])
    }

    #[cfg(test)]
    pub(in crate::audio::crossfade) fn variant(
        &self,
        base: &Plan,
        len: usize,
        name: &str,
    ) -> Option<Plan> {
        let pick = match name {
            "anchor_first" => self.primary?,
            "anchor_residual" => self.extra[2].or(self.primary)?,
            "anchor_exit" => self.other_exit?,
            "anchor_next" => *self.alternatives.first()?,
            "anchor_other" => *self.alternatives.get(1)?,
            "anchor_edge" => self.fine[0]?,
            "anchor_beat" => self.fine[1]?,
            _ if interval::NAMES.contains(&name) => {
                self.interval[interval::NAMES.iter().position(|&n| n == name)?]?
            }
            _ => {
                self.extra[coverage::NAMES
                    .iter()
                    .position(|&n| n == name)
                    .expect("unknown anchor probe")]?
            }
        };
        let mut p = pick.plan(base, len)?;
        if name == "anchor_residual" {
            p.info["decline_tick"] = self.report["release"].as_u64()?.into();
            p.info["residual_anchor"] = if self.extra[2].is_some() {
                "anchor_balance"
            } else {
                "anchor_first"
            }
            .into();
        }
        Some(p)
    }
}

struct Context<'a> {
    base: &'a Plan,
    len: usize,
    finish: usize,
    last: usize,
    first: usize,
    old: &'a [f64],
    new: &'a [f64],
    low_a: &'a [f64],
    low_b: &'a [f64],
}

impl Context<'_> {
    fn place(&self, exit: Event, entry: Event) -> Result<Pairing, &'static str> {
        let join = exit.tick.checked_sub(entry.tick).ok_or("short_outgoing")?;
        let span = self.finish.checked_sub(join * HOP).ok_or("outside_tail")?;
        let available = (12 * RATE).min(self.len / 3);
        if span < 35 * HOP
            || span > available
            || exit.tick * HOP + 8 * HOP > self.finish
            || self.finish < self.len - self.base.trailing
            || self.finish > self.len
            || span + RATE > self.new.len() * HOP
            || self.finish <= self.last * HOP + HOP
            || self.len - join * HOP + RATE / 2 > (TAIL_SECONDS * RATE as f64) as usize
        {
            return Err("outside_budget");
        }
        // Estimate concurrent activity at the actual start of the pickup,
        // not just at the chosen bass return. Keep rejected clocks in the log.
        let overlap = |a: &[f64], b: &[f64], threshold: f64| {
            a[join..]
                .iter()
                .zip(b)
                .take(span / HOP)
                .filter(|&(&x, &y)| {
                    let (x, y) = (db(x), db(y));
                    x.min(y) > threshold && (x - y).abs() < 9.
                })
                .count()
        };
        let shared = overlap(self.old, self.new, -34.);
        let lows = overlap(self.low_a, self.low_b, -32.);
        if shared > 160 || lows > 65 {
            return Err("simultaneous_bodies");
        }
        // A quiet recorded entrance and a mixer-created hole are different
        // risks. Rank on the unprocessed energy here, inspect both in PCM.
        let near = exit.tick;
        if near < 40 || entry.tick + 40 > self.new.len() || near >= self.old.len() {
            return Err("short_context");
        }
        let pressure = |start: usize| {
            let old = self.old[start..(start + 40).min(self.old.len())]
                .iter()
                .sum::<f64>()
                / 40.;
            let i = start.saturating_sub(join);
            let j = (start + 40).saturating_sub(join);
            let new = self.new[i..j].iter().sum::<f64>() / 40.;
            db(old + new)
        };
        let step = (pressure(near) - pressure(near - 40)).abs();
        let grid = pulse::aligned(exit, entry);
        let cost = shared as f64 * 0.02 + lows as f64 * 0.045 + (step - 2.).max(0.) * 0.45
            - if grid { 0.5 } else { 0. };
        let edge = Landing {
            first: self.first * HOP,
            lead: 0,
            join: join * HOP,
            finish: self.finish,
            end: self.last * HOP,
            #[cfg(test)]
            pickup: 0,
            pulse: None,
            #[cfg(test)]
            lift: None,
        };
        Ok(Pairing {
            edge,
            exit,
            entry,
            cost,
        })
    }
}

struct Stages {
    extend: bool,
    refine: bool,
    interval: bool,
}

impl Stages {
    const INTERVAL: Self = Self {
        extend: true,
        refine: true,
        interval: true,
    };
}

pub(super) fn candidates(base: &Plan, tail: &[u8], head: &[u8]) -> Option<[Plan; 3]> {
    run(base, tail, head, Stages::INTERVAL).trio(base, tail.len() / FRAME)
}

#[cfg(test)]
pub(in crate::audio::crossfade) fn search(
    p: &Plan,
    tail: &[u8],
    head: &[u8],
    variants: &str,
) -> Search {
    if variants.split(',').any(|s| interval::NAMES.contains(&s)) {
        return run(p, tail, head, Stages::INTERVAL);
    }
    let refine = variants
        .split(',')
        .any(|name| matches!(name, "anchor_edge" | "anchor_beat"));
    let extend = refine
        || variants
            .split(',')
            .any(|name| name == "anchor_residual" || coverage::NAMES.contains(&name));
    run(
        p,
        tail,
        head,
        Stages {
            extend,
            refine,
            interval: false,
        },
    )
}

fn run(p: &Plan, tail: &[u8], head: &[u8], stages: Stages) -> Search {
    let len = tail.len() / FRAME;
    if !eligible(p)
        || p.info["matched"] == true
        || p.retimed.is_some()
        || p.frames < 2 * RATE
        || p.target() > len
        || head.len() / FRAME < 36 * RATE
    {
        return Search::rejected("protected_or_short");
    }
    let old = energy(tail);
    let new = energy(&head[..head.len().min(30 * RATE * FRAME)]);
    let Some(first) = events::first_sound(&new) else {
        return Search::rejected("no_safe_pickup");
    };
    if !opening::safe(head, first) {
        return Search::rejected("early_transient");
    }
    let low_a = attack::low(tail);
    let end = len - p.trailing;
    let Some(Exit {
        points,
        release,
        last,
    }) = events::exits(&old, &low_a, tail, end / HOP, p.info["bpm_out"].as_f64())
    else {
        return Search::rejected("unresolved_exit");
    };
    if release * HOP > end + RATE && p.info["rhythmic_exit"] != true {
        return Search::rejected("return_after_exit");
    }
    let low_b = attack::low(&head[..new.len() * HOP * FRAME]);
    let tempo = p.info["bpm_in"].as_f64().filter(|_| p.leading == 0);
    let entries = events::entrances(&new, &low_b, first, tempo);
    let tail_end = old[last..]
        .windows(10)
        .take(100)
        .take_while(|w| db(w.iter().sum::<f64>() / 10.) > -50.)
        .enumerate()
        .filter(|(_, w)| db(w.iter().sum::<f64>() / 10.) > -42.)
        .map(|(i, _)| last + i + 10)
        .last()
        .unwrap_or(last);
    let finish = end
        .max((tail_end + 45) * HOP)
        .max((release + 80) * HOP)
        .min(len);
    let context = Context {
        base: p,
        len,
        finish,
        last,
        first,
        old: &old,
        new: &new,
        low_a: &low_a,
        low_b: &low_b,
    };
    #[cfg(test)]
    let mut report = json!({"unit_ms":10,"last":last,"release":release,"finish_frame":finish,
        "exits":points,"entries":entries,"attempts":[]});
    let mut rows = Vec::new();
    for &entry in &entries {
        for &exit in &points {
            let placed = context.place(exit, entry);
            #[cfg(test)]
            {
                let mut item = json!({"x":exit.tick,"y":entry.tick});
                match placed {
                    Ok(pair) => item["cost"] = pair.cost.into(),
                    Err(why) => item["rejected"] = why.into(),
                }
                report["attempts"].as_array_mut().unwrap().push(item);
            }
            if let Ok(pair) = placed {
                rows.push(pair);
            }
        }
    }
    // Compute chroma only for a bounded shortlist. Missing pitch is neutral.
    rows.sort_by(|a, b| {
        (a.entry.tick != first)
            .cmp(&(b.entry.tick != first))
            .then_with(|| a.cost.total_cmp(&b.cost))
    });
    let mut starts = Vec::<Pairing>::new();
    let mut alternatives = Vec::<Pairing>::new();
    let mut checks = 0;
    #[cfg(test)]
    let mut checked = vec![];
    let harmony = dj::cue_harmony(p, tail, head);
    for &pick in &rows {
        let initial = pick.entry.tick == first;
        if initial && starts.len() >= 2
            || starts
                .iter()
                .any(|a| a.edge.join.abs_diff(pick.edge.join) < 10 * HOP)
            || !initial
                && (alternatives.len() >= 2
                    || alternatives.iter().any(|a| {
                        a.entry.tick == pick.entry.tick
                            || a.edge.join.abs_diff(pick.edge.join) < 15 * HOP
                    }))
        {
            continue;
        }
        if checks >= 6 {
            break;
        }
        let Some(plan) = pick.edge.release(p, len) else {
            continue;
        };
        let pitch = dj::cue_harmony(&plan, tail, head);
        let veto = pitch.zip(harmony).is_some_and(|(x, a)| x > a + 0.06);
        checks += 1;
        #[cfg(test)]
        checked.push(json!({"x":pick.exit.tick,"y":pick.entry.tick,"pitch":pitch,"veto":veto}));
        if veto {
            continue;
        }
        if initial {
            starts.push(pick);
        } else {
            alternatives.push(pick);
        }
    }
    #[cfg(test)]
    {
        report["pitch_base"] = harmony.into();
        report["checked"] = checked.into();
    }
    let mut result = Search::default();
    if stages.extend
        && let Some(&onset) = entries.iter().find(|p| p.tick == first)
    {
        // Earlier positions reserve clocks in the shortlist. They determine
        // which later placements are distinct, even when never rendered.
        let mut used = starts
            .iter()
            .chain(&alternatives)
            .copied()
            .collect::<Vec<_>>();
        let coverage = coverage::Coverage {
            context: &context,
            tail,
            head,
            harmony,
        };
        let (picks, details) = coverage.find(&rows, &used, release, onset);
        #[cfg(test)]
        {
            result.extra = picks;
            report["coverage"] = details;
        }
        #[cfg(not(test))]
        let _ = details;
        if stages.refine {
            used.extend(picks.iter().flatten().copied());
            let mut log = Value::Null;
            let fine = fine::refine(
                &coverage,
                #[cfg(test)]
                &points,
                &used,
                release,
                onset,
                &mut log,
            );
            #[cfg(test)]
            {
                result.fine = fine;
                report["fine"] = log;
            }
            if stages.interval {
                let mut log = Value::Null;
                result.interval = interval::study(
                    &coverage,
                    starts.first().copied(),
                    picks[2],
                    fine[0],
                    &mut log,
                );
                #[cfg(test)]
                {
                    report["interval"] = log;
                }
            }
        }
    }
    #[cfg(test)]
    {
        result.primary = starts.first().copied();
        result.other_exit = starts.get(1).copied();
        result.alternatives = alternatives;
        result.report = report;
    }
    result
}
