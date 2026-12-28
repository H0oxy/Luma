//! A single point between two distinct estimates of the same handover.
//! The flanking probes test local sensitivity. Neither is selectable.
use super::{HOP, Pairing, Value, coverage::Coverage, fine, json};

#[cfg(test)]
pub(super) const NAMES: [&str; 3] = ["anchor_interval", "anchor_earlier", "anchor_later"];

fn bracket(early: Pairing, late: Pairing) -> Option<usize> {
    let a = early.exit.tick;
    let b = late.exit.tick;
    let distance = b.checked_sub(a)?;
    if !(4..=25).contains(&distance)
        || early.exit.kind != "sustained_decline" && early.exit.kind != "decline_edge"
        || late.exit.kind != "phrase_end"
        || late.entry.kind != "first"
        || early.entry.kind != "first"
        || early.entry.tick != late.entry.tick
        || early.edge.lead != 0
        || late.edge.lead != 0
        || early.edge.end != late.edge.end
        || early.edge.finish != late.edge.finish
        || early.edge.join + distance * HOP != late.edge.join
    {
        return None;
    }
    Some(a + distance.div_ceil(2))
}

pub(super) fn study(
    data: &Coverage<'_>,
    near: Option<Pairing>,
    coarse: Option<Pairing>,
    detail: Option<Pairing>,
    log: &mut Value,
) -> [Option<Pairing>; 3] {
    let missing = [None; 3];
    let Some(late) = near else {
        if cfg!(test) {
            *log = json!({"reason":"no_primary"});
        }
        return missing;
    };
    let ctx = data.context;
    if !fine::supported(ctx.new, late.entry.tick) {
        if cfg!(test) {
            *log = json!({"reason":"isolated_or_quiet_front"});
        }
        return missing;
    }
    let Some((early, mid)) = [coarse, detail]
        .into_iter()
        .flatten()
        .find_map(|p| bracket(p, late).map(|t| (p, t)))
    else {
        if cfg!(test) {
            *log = json!({"reason":"no_bracket"});
        }
        return missing;
    };
    if cfg!(test) {
        *log = json!({"left":early.exit.tick,"right":late.exit.tick,"center":mid,"unit_ms":10});
    }
    let mut result = missing;
    for (i, tick) in [mid, mid - 1, mid + 1].into_iter().enumerate() {
        let exit = super::Event {
            tick,
            kind: "release_interval",
            pulses: 0,
            period: None,
        };
        let mut row = if cfg!(test) {
            json!({"x":tick,"y":late.entry.tick})
        } else {
            Value::Null
        };
        match ctx.place(exit, late.entry) {
            Ok(p) if fine::covered(ctx, p) => result[i] = fine::check(data, p, &mut row),
            Ok(_) => {
                if cfg!(test) {
                    row["reason"] = "gap".into();
                }
            }
            Err(reason) => {
                if cfg!(test) {
                    row["reason"] = reason.into();
                }
            }
        }
        #[cfg(test)]
        {
            log[NAMES[i]] = row;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::{Event, Landing, Plan, Search};
    use super::*;

    fn pair(tick: usize, kind: &'static str) -> Pairing {
        let entry = Event {
            tick: 25,
            kind: "first",
            pulses: 0,
            period: None,
        };
        let edge = Landing {
            first: 25 * HOP,
            lead: 0,
            join: (tick - 25) * HOP,
            finish: 4500 * HOP,
            end: 4400 * HOP,
            pickup: 0,
            pulse: None,
            lift: None,
        };
        Pairing {
            edge,
            entry,
            exit: Event {
                tick,
                kind,
                ..entry
            },
            cost: 0.,
        }
    }

    #[test]
    fn refine_only_a_shared_entry_between_two_physical_boundaries() {
        let a = pair(4200, "decline_edge");
        let b = pair(4205, "phrase_end");
        assert_eq!(bracket(a, b), Some(4203));
        assert_eq!(bracket(a, pair(4204, "phrase_end")), Some(4202));
        assert_eq!(bracket(a, pair(4203, "phrase_end")), None);
        assert_eq!(bracket(a, pair(4226, "phrase_end")), None);
        assert_eq!(bracket(b, a), None);
        assert_eq!(bracket(a, pair(4210, "missing_pulse")), None);
        let mut moved = b;
        moved.entry.tick += 1;
        assert_eq!(bracket(a, moved), None);
        let mut shifted = b;
        shifted.edge.finish -= 1;
        assert_eq!(bracket(a, shifted), None);
    }

    #[test]
    fn require_both_neighbors_and_keep_the_audition_clocks_and_envelopes() {
        let len = 4600 * HOP;
        let mut base = Plan::plain(500 * HOP).unwrap();
        base.leading = 100 * HOP;
        base.trailing = 100 * HOP;
        base.info["bpm_in"] = 120.into();
        let mut search = Search {
            interval: [4203, 4202, 4204].map(|x| Some(pair(x, "release_interval"))),
            ..Search::default()
        };
        let plans = search.trio(&base, len).unwrap();
        for ((plan, name), tick) in plans.iter().zip(NAMES).zip([4203, 4202, 4204]) {
            let reference = search.variant(&base, len, name).unwrap();
            let join = (tick - 25) * HOP;
            assert_eq!(plan.info, reference.info);
            assert_eq!(plan.curve, reference.curve);
            assert_eq!(plan.leading, 0);
            assert_eq!(plan.trailing, 100 * HOP);
            assert_eq!(plan.recovery, 0);
            assert_eq!(len - plan.target(), join);
            assert_eq!(plan.info["release_frame"], 4400 * HOP);
            assert_eq!(plan.info["hold_frames"], 4400 * HOP - join);
            assert_eq!(plan.info["first_attack_frame"], 25 * HOP);
            assert_eq!(plan.info["aligned_entry_frame"], 25 * HOP);
            assert!(plan.info.get("bpm_in").is_none());
            assert_eq!(plan.curve[0], [1., 0., 0., 0.]);
            assert_eq!(plan.curve.last(), Some(&[0., 1., 0., 0.]));
        }
        for i in 0..3 {
            let saved = search.interval[i].take();
            assert!(search.trio(&base, len).is_none());
            search.interval[i] = saved;
        }
    }
}
