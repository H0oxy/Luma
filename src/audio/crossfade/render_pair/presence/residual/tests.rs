use super::*;
use crate::audio::crossfade::RATE;

fn energies(a: f64, b: f64) -> detect::Energy {
    let v = [a, b].map(|x| x * x * HOP as f64);
    detect::Energy {
        stereo: v,
        center: v,
    }
}

#[test]
fn require_an_actual_shared_middle_after_a_protected_exit() {
    let both = energies(0.05, 0.07);
    let incoming = energies(0., 0.07);
    let mut samples = vec![both; 140];
    assert_eq!(region(&samples, 30, 70), Some(30));
    assert_eq!(region(&samples, 30, 53), None);
    assert_eq!(region(&samples, 30, 150), None);
    samples[30..].fill(incoming);
    samples[40..48].fill(both);
    assert_eq!(region(&samples, 30, 70), None);
    samples.fill(both);
    samples[85..97].fill(energies(0.08, 0.025));
    assert_eq!(region(&samples, 30, 70), None);
    samples[78..85].fill(incoming);
    samples[85..97].fill(energies(0.05, 0.12));
    assert_eq!(region(&samples, 30, 70), None);
    samples.fill(incoming);
    samples[87..95].fill(energies(0.014, 0.07));
    assert!(accent(&samples, 30, -39.));
    assert!(!accent(&samples, 30, -35.));
    samples.fill(both);
    for v in &mut samples {
        v.center[0] = 0.;
    }
    assert_eq!(region(&samples, 30, 70), None);
}

fn fixture() -> Relief {
    let mut p = Plan::plain(2 * RATE).unwrap();
    p.curve = (0..=500)
        .map(|i| [1. - i as f32 / 500., i as f32 / 500., 0., 0.])
        .collect();
    p.info["matched"] = false.into();
    p.info["plan_revision"] = 9.into();
    p.trailing = 3 * HOP;
    Relief {
        reference: p,
        start: 40 * HOP,
        stop: 80 * HOP,
    }
}

#[test]
fn only_old_mids_can_change_after_the_last_marked_accent() {
    let r = fixture();
    let command = r.trial(true).unwrap();
    assert_eq!(command.curve, r.reference.curve);
    let band = command.processing.treble.as_ref().unwrap();
    let mut prev = 1.;
    for i in 0..command.curve.len() {
        let [mid, new, top, b] = band.band_gains(i, [1.; 2]).unwrap();
        assert_eq!([new, top, b], [1.; 3]);
        assert!((0.75..=prev).contains(&mid));
        if i * (command.frames - 1) <= (command.curve.len() - 1) * r.start {
            assert_eq!(mid, 1.);
        }
        prev = mid;
    }
    assert_eq!(prev, 0.75);
}

fn output(mut plan: Plan, late: usize) -> Vec<i16> {
    let mut old = Buffers {
        pcm: VecDeque::new(),
        frames: RATE as u64,
        volume: [1.; 2],
        ..Default::default()
    };
    for i in late..plan.target() {
        let value = if (i / 20) % 2 == 0 { 4000_i16 } else { -4000 };
        old.pcm.extend(value.to_le_bytes());
        old.pcm.extend((-value / 2).to_le_bytes());
    }
    let mut new = Buffers {
        volume: [1.; 2],
        ..Default::default()
    };
    let mut head = vec![0; (plan.frames + RATE) * FRAME];
    for block in head.as_chunks_mut::<FRAME>().0 {
        block[..2].copy_from_slice(&1500_i16.to_le_bytes());
        block[2..].copy_from_slice(&(-500_i16).to_le_bytes());
    }
    let frames = plan.frames - late;
    let probe = plan.info.get("residual").is_some();
    transfer(&mut plan, &mut old, &mut new, head.into()).unwrap();
    assert_eq!(plan.info.get("residual").is_some(), probe && late == 0);
    let mut out = vec![0; 2 * frames];
    assert_eq!(new.render(&mut out), frames);
    out
}

#[test]
fn no_additional_processing_on_a_late_transfer() {
    let r = fixture();
    for late in [0, 1, HOP, RATE / 25, RATE / 25 + 1] {
        let control = output(r.reference.clone(), late);
        for active in [false, true] {
            let prepared = r.trial(active).unwrap();
            let audio = output(prepared, late);
            assert_eq!(audio == control, !active || late != 0);
            assert_eq!(&audio[..2 * r.start], &control[..2 * r.start]);
        }
    }
}
#[test]
fn measure_centered_audio_and_decline_absent_or_protected_stems() {
    let mut p = fixture().reference;
    p.info["decline_tick"] = 80.into();
    p.info["hold_frames"] = (100 * HOP).into();
    p.info["event_in"] = json!({"tick":10});
    p.info["event_out"] = json!({"tick":90});
    let mut stems = Vec::with_capacity((p.frames - 1) * 16);
    for frame in 0..p.frames - 1 {
        let v = if (frame / 25) % 2 == 0 {
            1800_f32
        } else {
            -1800.
        };
        let b = if (frame / 36) % 2 == 0 {
            2300_f32
        } else {
            -2300.
        };
        for value in [v, v, b, b] {
            stems.extend(value.to_le_bytes());
        }
    }
    let relief = Relief::measure(p.clone(), &stems).unwrap();
    assert_eq!(relief.start, 35 * HOP);
    assert!(relief.trial(true).is_some());
    let mut locked = p.clone();
    locked.info["preserve_edges"] = true.into();
    assert_eq!(Relief::measure(locked, &stems).err(), Some("unsupported"));
    stems.fill(0);
    assert_eq!(
        Relief::measure(p, &stems).err(),
        Some("no_persistent_center")
    );
}
