use super::*;

fn candidate() -> Focus {
    let e = Event {
        tick: 105,
        old_db: -22.,
        new_db: -24.,
        rise_db: 7.,
        score: 2.,
    };
    Focus {
        middle: Some(e),
        high: Some(Event { tick: 115, ..e }),
        pivot: 100,
    }
}

#[test]
fn shift_without_adding_depth_or_reopening_the_incoming_part() {
    let mut p = Plan::plain(2 * RATE).unwrap();
    let amounts: Vec<_> = (0..=200)
        .map(|i| ((i as f32 - 85.) / 65.).clamp(0., 1.))
        .collect();
    p.processing
        .treble
        .get_or_insert_with(Default::default)
        .soften_exit(&amounts, 0.5, 0.2);
    let probe = candidate().apply(&p, "part_shift").unwrap();
    let mut previous = [1.; 4];
    let gains = |p: &Plan, i| {
        p.processing
            .treble
            .as_ref()
            .unwrap()
            .band_gains(i, [1.; 2])
            .unwrap()
    };
    for i in 0..=200 {
        let a = gains(&p, i);
        let b = gains(&probe, i);
        assert!(b[0] >= 0.5 - 1e-5 && b[2] >= 0.8 - 1e-5);
        for col in [0, 2] {
            assert!(b[col] <= a[col] + 1e-5 && b[col] <= previous[col] + 1e-5);
        }
        assert_eq!([a[1], a[3]], [b[1], b[3]]);
        if !(64..=157).contains(&i) {
            assert_eq!(a, b);
        }
        previous = b;
    }
    assert!(gains(&probe, 105)[0] < gains(&p, 105)[0] - 0.1);
}

#[test]
fn change_only_the_independently_selected_outgoing_bands() {
    let p = Plan::plain(2 * RATE).unwrap();
    let focus = candidate();
    let m = focus.apply(&p, "part_mid").unwrap();
    let h = focus.apply(&p, "part_high").unwrap();
    let both = focus.apply(&p, "part_both").unwrap();
    assert!(focus.apply(&both, "part_mid").is_none());
    assert_eq!(p.curve, both.curve);
    assert!(focus.apply(&p, "part_shift").is_none());
    for i in 0..=200 {
        let gain = |p: &Plan| {
            p.processing
                .treble
                .as_ref()
                .unwrap()
                .band_gains(i, [1.; 2])
                .unwrap()
        };
        let a = gain(&m);
        let b = gain(&h);
        assert_eq!([a[2], b[0]], [1.; 2]);
        assert_eq!(gain(&both), [a[0], 1., b[2], 1.]);
        if !(95..=134).contains(&i) {
            assert_eq!(gain(&both), [1.; 4]);
        }
    }
    let one = Focus {
        high: None,
        ..focus
    };
    assert!(one.apply(&p, "part_high").is_none());
    assert!(one.apply(&p, "part_both").is_none());
}

#[test]
fn no_new_bands_on_locked_or_previously_untimed_automatic_transitions() {
    let mut p = Plan::plain(2 * RATE).unwrap();
    p.info["bass"] = true.into();
    p.info["pivot"] = 0.5.into();
    assert!(Focus::measure(&p, &[]).is_none());
    p.info["balance_db"] = 1.into();
    for flag in [
        "preserve_edges",
        "loop_beats",
        "vocal_after",
        "effect",
        "mix_reference",
    ] {
        let mut protected = p.clone();
        protected.info[flag] = true.into();
        assert!(Focus::measure(&protected, &[]).is_none());
    }
    let x = Focus::measure(&p, &vec![0; (p.frames - 1) * 16]).unwrap();
    assert!(x.middle.is_none() && x.high.is_none());
}
