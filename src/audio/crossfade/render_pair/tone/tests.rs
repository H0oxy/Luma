use super::*;

fn plan() -> Plan {
    let mut p = Plan::plain(5 * RATE).unwrap();
    p.info["bass"] = true.into();
    p.info["pivot"] = 0.5.into();
    p.beat_frames = Some(RATE / 2);
    for (i, [a, b, x, y]) in p.curve.iter_mut().enumerate() {
        let t = i as f32 / 200.;
        *x = *a * smooth((t - 0.4) / 0.2);
        *y = *b * (1. - smooth((t - 0.4) / 0.2));
    }
    p
}

#[test]
fn filters_and_bands_leave_the_faders_and_clocks_identical() {
    let base = plan();
    let study = Study {
        near: true,
        attack: Some(0.5),
    };
    let swap = study.apply(&base, "eq_swap").unwrap();
    for mode in [
        "eq_swap",
        "eq_hp",
        "eq_lp",
        "eq_mirror",
        "eq_three",
        "eq_at",
        "eq_early",
        "eq_early_hp",
        "eq_early_lp",
        "eq_shift",
        "eq_focus",
        "eq_carry",
        "eq_tight",
        "eq_steep",
    ] {
        let mut p = study.apply(&base, mode).unwrap();
        assert_eq!(
            (p.target(), p.leading, p.frames, p.recovery),
            (base.target(), base.leading, base.frames, base.recovery)
        );
        for (u, v) in p.curve.iter().zip(&base.curve) {
            assert_eq!(u[..2], v[..2]);
            assert!(u.iter().all(|x| x.is_finite() && *x >= 0.));
        }
        if matches!(mode, "eq_hp" | "eq_lp" | "eq_three" | "eq_mirror") {
            assert_eq!(p.curve, swap.curve);
        }
        p.record_envelope();
        if mode == "eq_three" {
            let rows = p.info["envelope"].as_array().unwrap();
            assert!(rows.iter().any(|r| r[6] != r[8]));
        }
    }
}

#[test]
fn shift_is_local_monotonic_and_needs_a_verified_attack() {
    let base = plan();
    let missing = Study {
        near: false,
        attack: None,
    };
    for mode in [
        "eq_early",
        "eq_shift",
        "eq_at",
        "eq_focus",
        "eq_carry",
        "eq_tight",
        "eq_steep",
        "flat_late",
        "flat_lp",
        "flat_hp",
    ] {
        assert!(missing.apply(&base, mode).is_none());
    }
    let p = shift(&base, 0.5, 0.02, 5., false).unwrap();
    assert_eq!(p.curve[..76], base.curve[..76]);
    assert_eq!(p.curve[124..], base.curve[124..]);
    let mut prev = [0., 1.];
    for [a, b, x, y] in &p.curve[1..200] {
        let rel = [x / a, y / b];
        assert!(rel[0] >= prev[0] - 1e-5 && rel[1] <= prev[1] + 1e-5);
        prev = rel;
    }
    let [a, b, x, y] = p.curve[96];
    assert!((x / a - 0.5).abs() < 1e-5 && (y / b - 0.5).abs() < 1e-5);
    assert!(shift(&base, 0.65, 0.02, 5., false).is_none());
}

#[test]
fn retain_existing_pickups_and_measured_upper_band_curves() {
    let mut base = plan();
    base.sweep = Some(Sweep::new(Filter::HighBoth, 0.5, base.curve.len()));
    base.processing
        .audition_three_bands(base.curve.len() - 1, 0.5, 0.1);
    base.record_envelope();
    let study = Study {
        near: false,
        attack: Some(0.45),
    };
    for mode in ["eq_carry", "eq_tight", "eq_steep", "eq_shift"] {
        let mut p = study.apply(&base, mode).unwrap();
        p.record_envelope();
        for (u, v) in p.curve.iter().zip(&base.curve) {
            assert!(u[2] + 1e-5 >= v[2] && u[3] <= v[3] + 1e-5);
        }
        for i in 0..=100 {
            let row = |p: &Plan| p.info["envelope"][i].as_array().unwrap()[4..].to_vec();
            assert_eq!(row(&p), row(&base));
        }
    }
}

#[test]
fn tight_exchange_preserves_the_preceding_note_then_finishes_before_the_hit() {
    let base = plan();
    let study = Study {
        near: false,
        attack: Some(0.45),
    };
    let early = study.apply(&base, "eq_carry").unwrap();
    let tight = study.apply(&base, "eq_tight").unwrap();
    let mut previous = [0., 1.];
    let n = tight.curve.len() - 1;
    for (i, &[a, b, x, y]) in tight.curve.iter().enumerate().take(n).skip(1) {
        let before = 2250. - i as f64 * 5000. / n as f64;
        if before > 70. {
            assert_eq!(tight.curve[i], base.curve[i]);
        }
        if before < 10. {
            assert_eq!(tight.curve[i], early.curve[i]);
        }
        let rel = [x / a, y / b];
        assert!(rel[0] >= previous[0] - 1e-5 && rel[1] <= previous[1] + 1e-5);
        assert!(x <= early.curve[i][2] + 1e-5 && y + 1e-5 >= early.curve[i][3]);
        previous = rel;
    }
    let advance = tight.info["advance_ms"].as_f64().unwrap();
    assert!((10.0..70.).contains(&advance));
    assert_eq!(
        tight.info["gate_before_attack_ms"],
        serde_json::json!([70, 10])
    );
}

#[test]
fn different_overlap_profiles_still_begin_and_end_dry() {
    let base = plan();
    let study = Study {
        near: true,
        attack: None,
    };
    let flat = study.apply(&base, "flat_swap").unwrap();
    for name in [
        "flat_lp",
        "flat_hp",
        "flat_three",
        "flat_mirror",
        "flat_late",
        "split_hp",
        "side_in",
        "side_out",
        "s_curve",
    ] {
        let p = study.apply(&base, name).unwrap();
        assert_eq!(p.curve[0], base.curve[0]);
        assert_eq!(*p.curve.last().unwrap(), [0., 1., 0., 0.]);
        for (x, y) in p.curve.iter().zip(&flat.curve) {
            if name.starts_with("flat_") {
                assert_eq!(x[..2], y[..2]);
            }
        }
    }
}
