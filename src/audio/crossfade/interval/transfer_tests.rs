//! Device-free checks of the verified interval on the real callback clock.
use crate::audio::crossfade::{Buffers, FRAME, Plan, PreparedPair, RATE};
use std::collections::VecDeque;

const HOP: usize = RATE / 100;
const LAST: usize = 2 * RATE;
const TRAILING: usize = 75 * HOP;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn interval() -> Plan {
    let mut p = Plan::plain(LAST + 1).unwrap();
    p.trailing = TRAILING;
    // Fully open B at 100 ms. Hold A for one second, then release it.
    p.curve = (0..=1000)
        .map(|i| {
            let t = i as f32 / 1000.;
            [1. - smooth(2. * t - 1.), smooth(20. * t), 0., 0.]
        })
        .collect();
    p.info["interval_verified"] = true.into();
    p.info["style"] = "release".into();
    p.info["volume_mode"] = "source_release".into();
    p.info["plan_revision"] = "pair:17".into();
    p.record_envelope();
    p
}

fn mark(bytes: &mut [u8], at: usize, stereo: [i16; 2]) {
    let row = &mut bytes[at * FRAME..(at + 1) * FRAME];
    row[..2].copy_from_slice(&stereo[0].to_le_bytes());
    row[2..].copy_from_slice(&stereo[1].to_le_bytes());
}

fn sources() -> (Vec<u8>, Vec<u8>) {
    let mut a = vec![0; (LAST + 1 + TRAILING) * FRAME];
    let mut b = vec![0; (LAST + 1 + RATE) * FRAME];
    mark(&mut a, 50 * HOP, [9000, -6000]);
    mark(&mut a, 150 * HOP, [-16000, 11000]);
    mark(&mut a, LAST + HOP, [24000, 23000]);
    mark(&mut b, 5 * HOP, [-500, 600]);
    mark(&mut b, 20 * HOP, [-8000, 13000]);
    mark(&mut b, LAST + 2 * HOP, [4000, -7000]);
    (a, b)
}

fn buffers(late: usize) -> (Buffers, Buffers, VecDeque<u8>) {
    let (a, b) = sources();
    let old = Buffers {
        frames: (60 * RATE + late) as u64,
        pcm: a[late * FRAME..].to_vec().into(),
        ..Default::default()
    };
    let next = Buffers {
        volume: [1.; 2],
        ..Default::default()
    };
    (old, next, b.into())
}

#[test]
fn verified_interval_keeps_b_at_zero_and_shortens_only_the_overlap() {
    for late in [0, 1, HOP, RATE / 25] {
        let mut p = interval();
        let (mut old, mut next, mut head) = buffers(late);
        let original = head.clone();
        let frames = LAST + 1 - late;
        let (written, seconds) = p
            .transfer_checked(&mut old, &mut next, &mut head, false)
            .unwrap();
        assert_eq!(written, original.len());
        assert_eq!(next.pcm, original);
        assert_eq!(seconds, frames as f64 / RATE as f64);
        assert_eq!((p.leading, p.trailing), (0, TRAILING));
        assert_eq!(p.info.get("plan_revision").is_some(), late == 0);
        let fade = next.fade.as_ref().unwrap();
        assert_eq!((fade.frames, fade.advance), (frames, 0));
        assert_eq!(fade.pcm.len(), (frames + TRAILING) * FRAME);

        let mut samples = vec![0; 2 * (LAST + 1 + RATE)];
        // Split the callback while the opening ramp is active.
        for block in samples.chunks_mut(2 * 257) {
            assert_eq!(next.render(block), block.len() / 2);
        }
        let out = samples.as_chunks::<2>().0;
        assert_eq!(out[20 * HOP], [-8000, 13000]);
        assert_eq!(out[50 * HOP - late], [9000, -6000]);
        assert_eq!(out[LAST + 2 * HOP], [4000, -7000]);
        assert_eq!(out.iter().filter(|&&s| s != [0, 0]).count(), 5);
        // Compare both ramps with the analytic gain, independent of the knots.
        let open = 5 * HOP;
        let release = 150 * HOP - late;
        let t = |i: usize| i as f32 / (frames - 1) as f32;
        for (i, dry, gain) in [
            (open, [-500., 600.], smooth(20. * t(open))),
            (
                release,
                [-16000., 11000.],
                1. - smooth(2. * t(release) - 1.),
            ),
        ] {
            for (sample, reference) in out[i].into_iter().zip(dry) {
                assert!((f32::from(sample) - reference * gain).abs() <= 1.);
            }
        }
    }
}

#[test]
fn one_frame_over_the_limit_rejects_before_any_handoff() {
    let late = RATE / 25 + 1;
    let mut p = interval();
    let (mut old, mut next, mut head) = buffers(late);
    old.mirror = Some(VecDeque::from([[11, -7]]));
    let before = (old.pcm.clone(), head.clone(), old.mirror.clone());
    let saved = p.clone();
    assert!(
        p.transfer_checked(&mut old, &mut next, &mut head, false)
            .is_none()
    );
    assert_eq!((old.pcm, head, old.mirror), before);
    assert!(next.pcm.is_empty() && next.fade.is_none() && next.mirror.is_none());
    assert_eq!(p.info, saved.info);
    assert_eq!(p.curve, saved.curve);
    assert_eq!((p.leading, p.trailing), (0, TRAILING));
}

#[test]
fn the_interval_deadline_does_not_change_ordinary_fades() {
    let late = RATE / 25 + 1;
    let mut unverified = interval();
    unverified.info["interval_verified"] = false.into();
    for mut p in [Plan::plain(LAST + 1).unwrap(), unverified] {
        p.trailing = TRAILING;
        let (mut old, mut next, mut head) = buffers(late);
        p.transfer_checked(&mut old, &mut next, &mut head, false)
            .unwrap();
        assert_eq!(next.fade.unwrap().frames, LAST + 1 - late);
        assert_eq!(p.leading, 0);
    }
}

#[test]
fn a_seek_keeps_the_verified_curve_only_with_its_source_window() {
    let mut p = interval();
    let (a, mut b) = sources();
    let mut tail = vec![0; RATE * FRAME];
    tail.extend(a);
    let duration = 60. + p.target() as f64 / RATE as f64;
    p.info["join"] = 60.0.into();
    let ready = PreparedPair::new(p.clone(), &tail, &b).unwrap();
    let seek = &tail[RATE / 2 * FRAME..];
    let reuse = |old: &[u8], new: &[u8]| ready.reuse_after_seek(old, new, duration, 90., None);
    let verified = reuse(seek, &b).unwrap();
    assert_eq!(verified.info, p.info);
    assert_eq!(verified.curve, p.curve);
    assert_eq!(verified.exit_window(), p.exit_window());
    assert!(reuse(&seek[FRAME..], &b).is_none());
    let mut changed = seek.to_vec();
    *changed.last_mut().unwrap() ^= 1;
    assert!(reuse(&changed, &b).is_none());
    b[20 * HOP * FRAME + 2] ^= 1;
    assert!(reuse(seek, &b).is_none());
}
