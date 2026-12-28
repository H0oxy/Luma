use super::super::{Filter, Sweep};
use super::*;

fn plan() -> Plan {
    let mut p = Plan::plain(5 * RATE).unwrap();
    p.info["bass"] = true.into();
    p.info["pivot"] = 0.5.into();
    p.curve = (0..=500)
        .map(|i| {
            let t = i as f32 / 500.;
            let cut = ((t - 0.3) / 0.4).clamp(0., 1.);
            [(1. - t), t, (1. - t) * cut, t * (1. - cut)]
        })
        .collect();
    p.sweep = Some(Sweep::new(Filter::HighBoth, 0.56, p.curve.len()));
    p
}

#[test]
fn the_two_independent_experiments_commute_and_do_not_move_a_fader() {
    let base = plan();
    let frame = 195 * HOP;
    let x = Exchange {
        frame,
        previous: frame,
    };
    let filtered = x.apply(&base, "eq_wet").unwrap();
    assert_eq!(filtered.curve, base.curve);
    for pick in ["eq_stagger", "eq_snap"] {
        let mut a = x.apply(&base, pick).unwrap();
        let mut b = x.apply(&base, &format!("{pick}_wet")).unwrap();
        assert_eq!(a.curve, b.curve);
        assert!(
            a.sweep
                .as_mut()
                .unwrap()
                .open_incoming(a.frames, frame)
                .is_some()
        );
        assert!(
            b.sweep
                .as_mut()
                .unwrap()
                .open_incoming(b.frames, frame)
                .is_none()
        );
        assert_eq!(a.curve[..180], base.curve[..180]);
        let mut previous = [0., 1.];
        for (i, (&[old, new, cut, muted], raw)) in a.curve.iter().zip(&base.curve).enumerate() {
            assert_eq!(raw[..2], [old, new]);
            assert!(cut >= raw[2] && muted <= raw[3] && cut <= old && muted >= 0.);
            if i >= 193 {
                assert_eq!(muted, 0.);
            }
            if i >= 194 {
                assert_eq!(cut, old);
            }
            if pick == "eq_snap" && i <= 193 {
                assert_eq!(cut, raw[2]);
            }
            if old * new > 1e-6 {
                assert!(cut / old + 1e-5 >= previous[0] && muted / new <= previous[1] + 1e-5);
                previous = [cut / old, muted / new];
            }
        }
        assert_eq!(a.info["exchange_frame"], frame);
        assert!(a.info["advance_ms"].as_f64().unwrap() >= 10.);
        assert_eq!(
            (a.target(), a.leading, a.frames, a.recovery),
            (base.target(), base.leading, base.frames, base.recovery)
        );
    }
}

#[test]
fn no_release_without_a_stable_attack_or_on_a_coarse_grid() {
    let mut base = plan();
    let frame = 200 * HOP;
    let probe = Exchange {
        frame,
        previous: frame,
    };
    base.sweep = None;
    assert!(probe.apply(&base, "eq_stagger_wet").is_none());
    assert!(probe.apply(&base, "eq_wet").is_none());
    base.curve.truncate(201);
    assert!(probe.apply(&base, "eq_stagger").is_none());
    let mut x = vec![0.000001; 400];
    x[100..106].fill(0.001);
    x[120..].fill(0.03);
    assert!(confirm(&x, 100, 12, 100).is_none());
    assert!(confirm(&x, 120, 12, 120).unwrap().abs_diff(120) <= 1);
    assert!(confirm(&x, 120, 12, 100).is_none());
    x[135..].fill(0.000001);
    assert!(confirm(&x, 120, 12, 120).is_none());
    assert!(confirm(&x[..150], 120, 12, 120).is_none());
}

#[test]
fn a_neighboring_note_cannot_switch_the_anchor_after_a_ten_ms_shift() {
    let mut x = vec![0.000001; 350];
    x[150..162].fill(0.02);
    x[174..].fill(0.02);
    let at = attack::find(&x, 162, 12).unwrap();
    assert!(attack::find(&x, 161, 12).unwrap() < 155);
    assert!(attack::find(&x, 163, 12).unwrap() > 165);
    assert!(confirm(&x, 162, 12, at).is_none());
}

#[test]
fn a_soft_isolated_hit_cannot_borrow_the_next_beat_at_150_bpm() {
    let mut x = vec![0.000001; 400];
    x[100..106].fill(0.001);
    x[140..].fill(0.03);
    assert!(attack::find(&x, 100, 12).unwrap().abs_diff(100) <= 1);
    assert!(confirm(&x, 100, 12, 100).is_none());
    x[106..140].fill(0.001);
    assert!(confirm(&x, 100, 12, 100).is_some());
}

#[test]
fn do_not_cancel_a_deliberate_return_on_either_side() {
    for side in [0, 1] {
        let mut p = plan();
        let before = p.curve[390][side];
        p.curve[390][side + 2] = if side == 0 { 0. } else { before };
        let original = p.curve.clone();
        assert!(adjust(&mut p, 195 * HOP, true).is_none());
        assert_eq!(original, p.curve);
    }
}
