use super::*;
use crate::audio::crossfade::render_pair::Pair;

#[test]
fn a_growing_sound_at_zero_has_a_finite_short_linear_ramp() {
    let mut plan = Plan::plain(3 * RATE).unwrap();
    let edge = Landing {
        first: 0,
        join: 0,
        finish: plan.frames,
        end: RATE,
        lead: 0,
        pulse: None,
        pickup: 0,
        lift: None,
    };
    opening::apply(&mut plan, edge);
    assert_eq!(plan.curve[0][1], 0.);
    assert!(plan.curve.iter().flatten().all(|v| v.is_finite()));
    assert!(plan.curve[2][1] > 0.3 && plan.curve[2][1] < 0.5);
    assert!(plan.curve.iter().skip(6).all(|row| row[1] == 1.));
}

#[test]
fn callback_preserves_a_twenty_millisecond_pickup_on_a_long_transition() {
    let len = 12 * RATE;
    let src = vec![0; len * FRAME];
    let mut dst = vec![0; len * FRAME];
    let at = 2 * HOP;
    dst[at * FRAME..at * FRAME + 2].copy_from_slice(&12345_i16.to_le_bytes());
    let pair = Pair {
        first: &src,
        head: &dst,
        second: &dst,
        track_frames: len,
    };
    let edge = Landing {
        first: at,
        lead: 0,
        join: 5 * RATE,
        finish: len,
        end: len - RATE / 2,
        pickup: 0,
        pulse: None,
        lift: None,
    };
    let pick = Pairing {
        edge,
        exit: event(1100),
        entry: event(600),
        cost: 0.,
    };
    let s = Search {
        primary: None,
        other_exit: None,
        alternatives: vec![pick],
        extra: [None; 3],
        fine: [None; 2],
        interval: [None; 3],
        report: Value::Null,
    };
    let mut p = s
        .variant(&Plan::plain(7 * RATE).unwrap(), len, "anchor_next")
        .unwrap();
    let (mut next, _) = pair.transfer(&mut p);
    let mut buffer = vec![0; 2 * (at + 1)];
    assert_eq!(next.render(&mut buffer), at + 1);
    assert_eq!(buffer[at * 2], 12345);
}

fn event(tick: usize) -> Event {
    Event {
        tick,
        kind: "event",
        pulses: 0,
        period: None,
    }
}

#[test]
fn different_drops_keep_the_same_first_sound_and_original_ending() {
    let mut plan = Plan::plain(5 * RATE).unwrap();
    plan.leading = 17 * RATE;
    plan.trailing = RATE;
    let mut old = vec![0.01; 4600];
    old[4400..].fill(0.00001);
    let mut new = vec![0.00001; 2400];
    new[20..].fill(0.0005);
    let low = vec![0.00001; 4600];
    let len = old.len() * HOP;
    let ctx = Context {
        base: &plan,
        len,
        finish: 4500 * HOP,
        last: 4430,
        first: 20,
        old: &old,
        new: &new,
        low_a: &low,
        low_b: &low,
    };
    let mut alternatives = vec![];
    for t in [240, 600] {
        let choice = ctx.place(event(4400), event(t)).unwrap();
        assert_eq!(choice.edge.join, (4400 - t) * HOP);
        alternatives.push(choice);
    }
    assert!(ctx.place(event(4400), event(1718)).is_err());
    let s = Search {
        primary: None,
        other_exit: None,
        alternatives,
        extra: [None; 3],
        fine: [None; 2],
        interval: [None; 3],
        report: Value::Null,
    };
    for (name, t) in [("anchor_next", 240), ("anchor_other", 600)] {
        let p = s.variant(&plan, len, name).unwrap();
        assert_eq!(p.leading, 0);
        assert!(p.trailing <= plan.trailing);
        assert_eq!(p.info["first_attack_frame"], 20 * HOP);
        assert_eq!(p.info["aligned_entry_frame"], t * HOP);
        assert_eq!(len - p.target() + t * HOP, 4400 * HOP);
        assert!(p.info.get("bpm_in").is_none());
    }
    assert_eq!(plan.leading, 17 * RATE);
}

#[test]
fn never_extend_a_competing_bass_phrase_or_a_protected_transition() {
    let plan = Plan::plain(4 * RATE).unwrap();
    let data = vec![0.01; 4600];
    let ctx = Context {
        base: &plan,
        len: data.len() * HOP,
        finish: 4600 * HOP,
        last: 4500,
        first: 5,
        old: &data,
        new: &data,
        low_a: &data,
        low_b: &data,
    };
    assert!(matches!(
        ctx.place(event(4500), event(200)),
        Err("simultaneous_bodies")
    ));
    let buf = vec![0; 36 * RATE * FRAME];
    assert!(super::super::candidates(&plan, &buf, &buf[..buf.len() - FRAME]).is_none());
    for key in [
        "matched",
        "preserve_edges",
        "loop_beats",
        "mix_reference",
        "effect",
        "vocal_after",
    ] {
        let mut locked = plan.clone();
        locked.info[key] = true.into();
        assert!(super::super::candidates(&locked, &buf, &buf).is_none());
        let s = search(
            &locked,
            &buf,
            &buf,
            "anchor_edge,anchor_beat,anchor_interval,anchor_residual",
        );
        assert_eq!(s.report["reason"], "protected_or_short");
        assert!(s.interval.iter().all(Option::is_none));
        assert!(
            s.variant(&locked, buf.len() / FRAME, "anchor_residual")
                .is_none()
        );
        assert!(s.extra.iter().all(Option::is_none));
        assert!(s.fine.iter().all(Option::is_none));
        assert!(s.primary.is_none() && s.alternatives.is_empty());
    }
}
