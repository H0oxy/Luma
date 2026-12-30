//! A zero-lag audition cannot attest to the clocks of a late callback.
//! Exercise the real transfer and render instead of extrapolating its graph.
use super::{Buffers, FRAME, Plan, RATE};
use crate::audio::crossfade::blend::{Filter, Sweep};
use std::collections::VecDeque;

const HOP: usize = RATE / 100;
const HIT: usize = 80 * HOP;

fn trial(matched: bool, retimed: bool, early: bool) -> Plan {
    let mut p = Plan::plain(2 * RATE).unwrap();
    p.leading = 6 * HOP;
    p.trailing = 2 * HOP;
    p.info["join"] = 30.0.into();
    p.info["matched"] = matched.into();
    p.info["plan_revision"] = 9.into();
    if retimed {
        p.retimed = Some((p.frames + HOP, vec![0; p.frames * FRAME].into()));
    }
    let mut hp = Sweep::new(Filter::HighBoth, 0.6, p.curve.len());
    if early {
        hp.open_incoming(p.frames, HIT).unwrap();
    }
    p.sweep = Some(hp);
    p
}

fn input(p: &Plan, late: usize) -> (Buffers, Buffers, VecDeque<u8>) {
    let old = Buffers {
        pcm: vec![0; (p.target() - late) * FRAME].into(),
        frames: (30 * RATE + late) as u64,
        ..Default::default()
    };
    let next = Buffers {
        volume: [1.; 2],
        ..Default::default()
    };
    let mut head = vec![0; (p.leading + p.frames + RATE) * FRAME];
    let i = (p.leading + HIT) * FRAME;
    head[i..i + 2].copy_from_slice(&12000_i16.to_le_bytes());
    head[i + 2..i + 4].copy_from_slice(&(-7000_i16).to_le_bytes());
    (old, next, head.into())
}

#[test]
fn keep_the_same_attack_clock_as_the_reference_on_late_transfers() {
    for (matched, retimed) in [(false, false), (true, false), (false, true)] {
        for late in [0, HOP, RATE / 25, RATE / 25 + 1] {
            let stalled = late > RATE / 25;
            for probe in [false, true] {
                let mut p = trial(matched, retimed, probe);
                let (mut old, mut next, mut head) = input(&p, late);
                let lead = p.leading;
                let planned = p.frames;
                let (_, duration) = p
                    .transfer_checked(&mut old, &mut next, &mut head, false)
                    .unwrap();
                let fade = next.fade.as_ref().unwrap();
                let skip = if !stalled && (matched || retimed) {
                    late
                } else {
                    0
                };
                assert_eq!(p.leading, lead + skip);
                let frames = if stalled && retimed {
                    planned + HOP - late
                } else {
                    planned - late
                };
                assert_eq!(fade.frames, frames);
                assert_eq!(fade.advance, if stalled { 0 } else { late });
                assert_eq!(fade.sweep.is_none(), stalled);
                assert_eq!(duration, frames as f64 / RATE as f64);
                assert_eq!(
                    p.info["join"].as_f64(),
                    Some(30. + late as f64 / RATE as f64)
                );
                if late > 0 {
                    assert!(p.info.get("plan_revision").is_none());
                }
                let mut out = vec![0; 2 * (HIT + 1)];
                assert_eq!(next.render(&mut out), HIT + 1);
                let at = out
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .position(|f| *f != [0, 0])
                    .unwrap();
                assert_eq!(at, HIT - skip);
                assert!(out[2 * at] > 0 && out[2 * at + 1] < 0);
            }
        }
    }
}

#[test]
fn a_missed_musical_entry_leaves_both_sources_untouched() {
    let late = RATE / 25 + 1;
    for indexed in [true, false] {
        let mut p = trial(true, true, true);
        if indexed {
            p.info["cue_at"] = 0.86.into();
        } else {
            p.info["musical_entry"] = true.into();
        }
        let (mut old, mut next, mut head) = input(&p, late);
        let initial = (old.pcm.clone(), head.clone());
        let result = p.transfer_checked(&mut old, &mut next, &mut head, false);
        assert!(
            result.is_none(),
            "indexed={indexed}, style={}, discarded={} frames",
            p.info["style"],
            result.map_or(0, |(left, _)| (initial.1.len() - left) / FRAME)
        );
        assert!((old.pcm, head) == initial);
        assert_eq!(p.info["join"], 30.0);
        assert!(p.retimed.is_some() && next.fade.is_none() && next.pcm.is_empty());
    }
}

#[test]
fn a_short_head_cannot_pay_for_catching_up_by_skipping_music() {
    let mut p = trial(true, false, true);
    let (mut old, mut next, mut head) = input(&p, HOP);
    let lead = p.leading;
    head.truncate((lead + p.frames - HOP) * FRAME);
    p.transfer_checked(&mut old, &mut next, &mut head, false)
        .unwrap();
    assert_eq!(p.leading, lead);
    assert_eq!(p.info["matched"], false);
    assert_eq!(next.pcm.len(), (p.frames - HOP) * FRAME);
}

#[test]
fn the_stretch_buffer_is_used_only_through_the_lag_limit() {
    for late in [RATE / 25, RATE / 25 + 1] {
        let mut p = trial(true, true, true);
        let (mut old, mut next, mut head) = input(&p, late);
        old.pcm[0] = 11;
        let original = old.pcm.clone();
        let data = &mut p.retimed.as_mut().unwrap().1;
        data[late * FRAME] = 29;
        let stretched: VecDeque<_> = data.iter().skip(late * FRAME).copied().collect();
        p.transfer_checked(&mut old, &mut next, &mut head, false)
            .unwrap();
        let fade = next.fade.unwrap();
        if late == RATE / 25 {
            assert_eq!(fade.pcm, stretched);
            assert!(fade.sweep.is_some());
        } else {
            assert_eq!(fade.pcm, original);
            assert_eq!(fade.advance, 0);
            assert_eq!(p.info["matched"], false);
            assert!(fade.sweep.is_none());
        }
    }
}

#[test]
fn the_filter_really_changes_the_pickup_but_never_the_plain_fallback() {
    for late in [0, HOP, RATE / 25, RATE / 25 + 1] {
        let render = |probe| {
            let mut p = trial(true, false, probe);
            let (mut old, mut next, mut head) = input(&p, late);
            let origin = (p.leading + HIT - 20 * HOP) * FRAME;
            for i in 0..15 * HOP {
                let v = ((i / 90) % 2) as u8;
                head[origin + i * FRAME + 1] = v * 20;
            }
            p.transfer_checked(&mut old, &mut next, &mut head, false)
                .unwrap();
            let mut out = vec![0; 2 * (HIT + 1)];
            next.render(&mut out);
            out
        };
        let a = render(false);
        let b = render(true);
        assert_eq!(a == b, late > RATE / 25);
    }
}
