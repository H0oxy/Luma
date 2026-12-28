use super::*;

fn plan(tick: usize) -> Plan {
    let mut p = Plan::plain(2 * RATE).unwrap();
    p.info["bass"] = true.into();
    p.info["first_attack_frame"] = (tick * HOP).into();
    p.info["shoulders"] = json!({"geometry":"first", "action":"front"});
    p.curve = (0..=200)
        .map(|i| {
            let t = i as f32 / 200.;
            let level = (i as f32 / 2.).min(1.);
            [1. - t, level, t * (1. - t), level * (1. - t)]
        })
        .collect();
    p
}

#[test]
fn locate_the_first_low_rise_independently_of_the_opening_sound() {
    let mut power = [0.; 75];
    power[9..].fill(0.005);
    assert_eq!(entrance(&power, 3, 19), Some(9));
    assert_eq!(entrance(&power, 3, 8), None);
    assert_eq!(entrance(&power[..48], 3, 19), None);
    power[3..5].fill(0.0002);
    assert_eq!(entrance(&power, 3, 19), Some(3));
    assert_eq!(
        check(&power, &power, &[0.; 75], 3, &mut json!({})),
        Err("no_early_bass")
    );
}

#[test]
fn the_attack_stays_on_its_first_tick_after_confirmation() {
    let mut power = [0.; 43];
    power[3..].fill(0.005);
    let mut data = json!({});
    check(&power, &power, &[0.; 47], 3, &mut data).unwrap();
    assert_eq!(data["attack_frame"], 3 * HOP);
    assert_eq!(data["windows"][1][2], 15);
    let mut old = [0.; 200];
    old[198] = 0.008;
    assert_eq!(
        check(&power, &power, &old, 3, &mut data),
        Err("old_bass_present")
    );
}

#[test]
fn no_credit_for_the_same_hit_in_nested_windows() {
    let mut power = [0.; 50];
    let full = [0.01; 50];
    let old = [0.; 50];
    let mut data = json!({});
    power[10..20].fill(0.005);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("no_continuation")
    );
    power[35..].fill(0.005);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("no_continuation")
    );
    power[20..30].fill(0.005);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("interrupted_note")
    );
    power.fill(0.005);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("no_early_bass")
    );
    power.fill(0.);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("no_early_bass")
    );
}

#[test]
fn the_first_opening_changes_only_y_and_precedes_the_attack() {
    for tick in [2, 3, 10, 30, 60, 100] {
        let mut p = plan(tick);
        let reference = p.curve.clone();
        let mut report = json!({});
        open(&mut p, tick * HOP, &mut report).unwrap();
        let end = report["ramp_knots"][1].as_u64().unwrap() as usize;
        assert!(end < tick);
        assert!(report["deadline_frame"].as_f64().unwrap() < (tick * HOP) as f64);
        if tick == 3 {
            assert_eq!(report["zero_knot"], 0);
        }
        for (i, (a, b)) in reference.iter().zip(&p.curve).enumerate() {
            assert_eq!(a[..3], b[..3]);
            assert!(b[3] <= a[3] && b[3] >= 0.);
            if i >= end {
                assert_eq!(b[3], 0.)
            }
            if i <= tick.saturating_sub(16) {
                assert_eq!(a, b)
            }
        }
        assert_eq!(p.curve.last(), reference.last());
    }
}

#[test]
fn reject_a_late_note_a_real_gap_and_a_brief_old_return() {
    let mut power = [0.; 50];
    let full = [0.01; 50];
    let mut old = [0.; 50];
    let mut data = json!({});
    power[13..].fill(0.0025);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("no_early_bass")
    );
    power[10..].fill(0.0025);
    power[20..30].fill(0.000025);
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("interrupted_note")
    );
    power[20..30].fill(0.0025);
    old[23] = 0.00125;
    assert_eq!(
        check(&power, &full, &old, 10, &mut data),
        Err("old_bass_present")
    );
}

#[test]
fn do_not_open_a_deliberate_return_or_an_unsafe_short_ramp() {
    let mut p = plan(3);
    p.curve[20][1] = 0.5;
    p.curve[20][3] *= 0.5;
    assert_eq!(
        open(&mut p, 3 * HOP, &mut json!({})),
        Err("nonmonotone_opening")
    );
    let mut p = plan(3);
    p.curve[180][3] = 0.9;
    assert_eq!(open(&mut p, 3 * HOP, &mut json!({})), Err("protected_dip"));
    let mut p = plan(3);
    assert_eq!(open(&mut p, HOP, &mut json!({})), Err("short_grid"));
    p.curve.truncate(20);
    assert_eq!(open(&mut p, 3 * HOP, &mut json!({})), Err("coarse_grid"));
}

#[test]
fn a_protected_or_truncated_plan_is_never_an_early_control() {
    for key in [
        "preserve_edges",
        "matched",
        "vocal_after",
        "loop_beats",
        "mix_reference",
    ] {
        let mut p = plan(3);
        p.info[key] = true.into();
        assert_eq!(
            trial(Some(p), &[], &[], &mut json!({})).err(),
            Some("protected_control")
        );
    }
    let mut p = plan(3);
    p.leading = 1;
    assert_eq!(
        trial(Some(p), &[], &[], &mut json!({})).err(),
        Some("protected_control")
    );
    assert_eq!(
        trial(None, &[], &[], &mut json!({})).err(),
        Some("no_front_control")
    );
    assert_eq!(
        trial(Some(plan(3)), &[], &[], &mut json!({})).err(),
        Some("no_history")
    );
}

#[test]
fn detect_a_return_at_the_end_of_a_fractional_tick() {
    let mut p = plan(3);
    p.frames += HOP - 1;
    let mut a = vec![0; (p.frames + RATE) * FRAME];
    let mut b = vec![0; RATE * FRAME];
    let tone = |x: &mut [u8]| {
        for (i, frame) in x.as_chunks_mut::<FRAME>().0.iter_mut().enumerate() {
            let v = (12000. * (std::f64::consts::TAU * 80. * i as f64 / RATE as f64).sin()) as i16;
            frame[..2].copy_from_slice(&v.to_le_bytes());
            frame[2..].copy_from_slice(&v.to_le_bytes());
        }
    };
    tone(&mut b[3 * HOP * FRAME..]);
    let changed = trial(Some(p.clone()), &a, &b, &mut json!({})).unwrap();
    assert_eq!(changed.info["first_attack_frame"], 3 * HOP);
    let mut delayed = b.clone();
    delayed[..6 * HOP * FRAME].fill(0);
    let with_pickup = trial(Some(p.clone()), &a, &delayed, &mut json!({})).unwrap();
    assert_eq!(with_pickup.info["first_attack_frame"], 3 * HOP);
    let hit = with_pickup.info["early_bass"]["located_frame"]
        .as_u64()
        .unwrap() as usize;
    assert!((6 * HOP..=7 * HOP).contains(&hit));
    let last = a.len() - (HOP - 1) * FRAME;
    tone(&mut a[last..]);
    assert_eq!(
        trial(Some(p), &a, &b, &mut json!({})).err(),
        Some("old_bass_present")
    );
}
