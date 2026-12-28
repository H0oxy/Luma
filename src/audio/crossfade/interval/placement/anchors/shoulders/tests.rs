use super::*;

fn plan() -> Plan {
    let mut p = Plan::plain(3 * RATE).unwrap();
    p.info["bass"] = true.into();
    p.curve = (0..=300)
        .map(|i| {
            let t = i as f32 / 300.;
            [1. - t, t, (1. - t) * 0.25, t * 0.8]
        })
        .collect();
    p
}

fn event() -> Shoulder {
    Shoulder {
        tick: 20,
        ramp_knots: 12,
        ramp_frames: (12 * HOP) as f64,
        target: 0.6,
        level: -20.,
        other: -20.,
    }
}

#[test]
fn keep_the_effective_low_commands_and_the_other_side_at_every_knot() {
    let a = plan();
    for side in 0..2 {
        let mut b = a.clone();
        expose(&mut b, side, event()).unwrap();
        for (i, (x, y)) in a.curve.iter().zip(&b.curve).enumerate() {
            let time = if side == 0 { 300 - i } else { i };
            assert_eq!(x[1 - side], y[1 - side]);
            assert_eq!(x[3 - side], y[3 - side]);
            assert!((x[side] - x[side + 2] - (y[side] - y[side + 2])).abs() < 1e-6);
            assert!(y[side] >= x[side]);
            if (12..=170).contains(&time) {
                assert!((y[side] - 0.6).abs() < 1e-6);
            } else if time == 0 || time > 181 {
                assert_eq!(x, y);
            }
        }
    }
}

#[test]
fn strong_competition_limits_exposure_without_reopening_a_later_dip() {
    assert!((target(0.01, 0.01) - 0.32_f32.sqrt()).abs() < 1e-5);
    assert_eq!(target(0.01, 0.1), 1.);
    assert_eq!(target(0.01, 0.), 1.);
    for side in 0..2 {
        let mut p = plan();
        let e = Shoulder {
            target: 1.,
            ..event()
        };
        expose(&mut p, side, e).unwrap();
        assert_eq!(p.curve[150][side], 1.);
    }
    let mut p = plan();
    p.curve[200] = [0.2, 0.1, 0., 0.];
    expose(&mut p, 1, event()).unwrap();
    assert_eq!(p.curve[200], [0.2, 0.1, 0., 0.]);
    p.curve.truncate(12);
    assert!(expose(&mut p, 1, event()).is_none());
}

#[test]
fn check_competing_notes_after_eight_seconds_without_shifting_the_first_attack() {
    let mut p = plan();
    p.frames = 12 * RATE;
    p.curve = (0..=1200)
        .map(|i| {
            let t = i as f32 / 1200.;
            [1. - t, t, 0., 0.]
        })
        .collect();
    let dense = |p: &Plan, later: bool, mirror: bool| {
        let mut own = vec![0; p.frames * FRAME];
        let mut other = own.clone();
        for i in 20..1200 {
            let tick = if mirror { 1199 - i } else { i };
            let span = tick * HOP * FRAME..(tick + 1) * HOP * FRAME;
            own[span.clone()].fill(8);
            if later && (840..880).contains(&i) {
                other[span].fill(8);
            }
        }
        if mirror {
            estimate(p, &own, &other, false).unwrap()
        } else {
            estimate(p, &other, &own, true).unwrap()
        }
    };
    for mirror in [false, true] {
        let quiet = dense(&p, false, mirror);
        let later = dense(&p, true, mirror);
        assert_eq!(quiet.tick, 20);
        assert_eq!(later.tick, quiet.tick);
        assert_eq!(quiet.target, 1.);
        assert!((later.target - 0.32_f32.sqrt()).abs() < 1e-6);
        let mut shorter = p.clone();
        shorter.curve[600] = [1., 1., 0., 0.];
        assert_eq!(dense(&shorter, true, mirror).target, 1.);
    }
}

#[test]
fn require_a_real_entrance_and_a_quiet_end_in_both_channels() {
    let p = plan();
    let mut head = vec![0u8; 8 * RATE * FRAME];
    let mut tail = head.clone();
    assert!(estimate(&p, &tail, &head, true).is_none());
    for x in head[25 * HOP * FRAME..].as_chunks_mut::<2>().0 {
        x.copy_from_slice(&2200i16.to_le_bytes());
    }
    let finish = tail.len() - 34 * HOP * FRAME;
    for x in tail[..finish].as_chunks_mut::<2>().0 {
        x.copy_from_slice(&2200i16.to_le_bytes());
    }
    assert_eq!(estimate(&p, &tail, &head, true).unwrap().tick, 25);
    assert_eq!(estimate(&p, &tail, &head, false).unwrap().tick, 34);
    let mut isolated = head.clone();
    isolated[32 * HOP * FRAME..62 * HOP * FRAME].fill(0);
    assert!(estimate(&p, &tail, &isolated, true).is_none());
    let mut early = head.clone();
    let i = HOP * 8 / 10 * FRAME;
    early[i..i + 2].copy_from_slice(&22000i16.to_le_bytes());
    assert!(!rising_safe(&early, HOP as f64));
    let at = tail.len() - 2;
    tail[at..].copy_from_slice(&21000i16.to_le_bytes());
    assert!(estimate(&p, &tail, &head, false).is_none());
    head[2..4].copy_from_slice(&21000i16.to_le_bytes());
    assert!(estimate(&p, &tail, &head, true).is_none());
}

#[test]
fn neither_skips_nor_unavailable_positions_are_implicitly_authorized() {
    let search = Search::rejected("guard");
    let mut audio = vec![0; 9 * RATE * FRAME];
    let end = audio.len() - 34 * HOP * FRAME;
    for frame in audio[25 * HOP * FRAME..end].as_chunks_mut::<2>().0 {
        frame.copy_from_slice(&2200i16.to_le_bytes());
    }
    let mut p = plan();
    p.leading = RATE;
    for name in [
        "face_front",
        "face_tail",
        "face_return",
        "face_first",
        "face_next",
        "face_next_both",
    ] {
        assert!(search.shoulders(&p, &audio, &audio, name).is_none());
    }
    p.leading = 0;
    let both = search.shoulders(&p, &audio, &audio, "face_both").unwrap();
    assert_eq!(both.leading, 0);
    assert_eq!(both.target(), p.target());
    assert_ne!(both.curve, p.curve);
    let mut retimed = p.clone();
    retimed.retimed = Some((p.frames, vec![0; p.frames * FRAME].into()));
    assert!(
        search
            .shoulders(&retimed, &audio, &audio, "face_front")
            .is_none()
    );
    for flag in [
        "preserve_edges",
        "loop_beats",
        "vocal_after",
        "effect",
        "mix_reference",
    ] {
        let mut protected = p.clone();
        protected.info[flag] = true.into();
        assert!(
            search
                .shoulders(&protected, &audio, &audio, "face_both")
                .is_none()
        );
    }
}

#[test]
fn restoration_changes_only_the_incoming_source_offset_and_cannot_retime_a_match() {
    let music = vec![0; 9 * RATE * FRAME];
    let mut p = plan();
    p.leading = RATE;
    p.info["cue_at"] = 1.4.into();
    let point = events::Event {
        tick: 12,
        kind: "first",
        pulses: 0,
        period: None,
    };
    let mut search = Search::rejected("guard");
    search.primary = Some(Pairing {
        edge: super::super::Landing {
            end: 8 * RATE,
            first: 12 * HOP,
            lead: 0,
            finish: 9 * RATE,
            join: 7 * RATE,
            pickup: 0,
            pulse: None,
            lift: None,
        },
        exit: events::Event { tick: 712, ..point },
        entry: point,
        cost: 0.,
    });
    let restored = search.shoulders(&p, &music, &music, "face_return").unwrap();
    assert_eq!(restored.leading, 0);
    assert_eq!(restored.target(), p.target());
    assert_eq!(restored.curve, p.curve);
    assert!(restored.info.get("cue_at").is_none());
    let moved = search.shoulders(&p, &music, &music, "face_first").unwrap();
    assert_eq!(moved.curve, p.curve);
    assert_eq!(moved.target(), 2 * RATE);
    p.info["matched"] = true.into();
    assert!(search.shoulders(&p, &music, &music, "face_first").is_none());
    assert!(
        search
            .shoulders(&p, &music, &music, "face_return")
            .is_none()
    );
}
