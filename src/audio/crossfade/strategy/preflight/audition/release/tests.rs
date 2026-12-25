use super::*;

fn track(old: bool, accompaniment: bool) -> Vec<u8> {
    (0..10 * RATE)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            let w = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
            let mid = 3800. * (0.75 + 0.25 * w(3.)) * w(if old { 460. } else { 620. });
            let music = 6000. * w(if old { 80. } else { 95. });
            let level = if accompaniment { 1. } else { 0.01 };
            let stereo = if old {
                [mid + music, mid + music]
            } else {
                [level * (mid + music), level * (mid - music)]
            };
            stereo.into_iter().flat_map(|v| (v as i16).to_le_bytes())
        })
        .collect()
}

#[test]
fn foreground_release_is_one_sided_and_does_not_change_timing() {
    let a = track(true, true);
    let b = track(false, true);
    let mut p = Plan::plain(6 * RATE).unwrap();
    p.info["simple"] = false.into();
    p.info["pivot"] = 0.5.into();
    let before = p.clone();
    let base = Trial::measure(&p, &a, &b, &(None, None));
    let weights = weights(&base.stems, 0.5);
    assert!(lingering(&base.stems, &weights) > 0.085);
    foreground_release(&mut p, &a, &b, &(None, None));
    assert_eq!(p.info["foreground_release"], true);
    assert_eq!(p.curve, before.curve);
    assert_eq!(p.target(), before.target());
    assert_eq!(p.offset(), before.offset());
    p.record_envelope();
    let points = p.info["envelope"].as_array().unwrap();
    assert_eq!(points[0][6], points[0][0]);
    assert!(points[70][6].as_f64().unwrap() < points[70][0].as_f64().unwrap());
    assert_eq!(points[70][7], points[70][1]);
    let after = Trial::measure(&p, &a, &b, &(None, None));
    assert!(lingering(&after.stems, &weights) < 0.8 * lingering(&base.stems, &weights));
}

#[test]
fn a_quiet_incoming_track_does_not_take_away_the_outgoing_lead() {
    let a = track(true, true);
    let b = track(false, false);
    let mut p = Plan::plain(6 * RATE).unwrap();
    p.info["simple"] = false.into();
    foreground_release(&mut p, &a, &b, &(None, None));
    assert!(p.info.get("foreground_release").is_none());
    assert!(p.processing.treble.is_none());
}

#[test]
fn explicit_vocal_cues_and_short_overlaps_are_not_modified() {
    let a = track(true, true);
    let b = track(false, true);
    let mut p = Plan::plain(6 * RATE).unwrap();
    p.info["simple"] = false.into();
    p.info["vocal_after"] = 4.into();
    foreground_release(&mut p, &a, &b, &(None, None));
    assert!(p.processing.treble.is_none());
    let mut p = Plan::plain(RATE).unwrap();
    p.info["simple"] = false.into();
    foreground_release(&mut p, &a, &b, &(None, None));
    assert!(p.processing.treble.is_none());
}

#[test]
fn the_same_eq_can_protect_request_edges_without_skipping_any_source_frames() {
    let a = track(true, true);
    let b = track(false, true);
    let mut p = Plan::plain(6 * RATE).unwrap();
    p.info["simple"] = false.into();
    p.info["preserve_edges"] = true.into();
    let before = p.clone();
    foreground_release(&mut p, &a, &b, &(None, None));
    assert_eq!(p.info["foreground_release"], true);
    assert_eq!(p.leading, 0);
    assert_eq!(p.trailing, 0);
    assert_eq!(p.frames, before.frames);
    assert_eq!(p.curve, before.curve);
    // The full output path must recover the exact dry incoming recording.
    let mut old = crate::audio::Buffers {
        pcm: a[a.len() - p.target() * FRAME..].to_vec().into(),
        ..Default::default()
    };
    let mut next = crate::audio::Buffers {
        volume: [1., 1.],
        ..Default::default()
    };
    let frames = p.frames;
    p.transfer(&mut old, &mut next, b.clone().into()).unwrap();
    let mut mix = vec![0i16; 2 * (frames + 250)];
    for block in mix.chunks_mut(882) {
        assert_eq!(next.render(block), block.len() / 2);
    }
    assert!(
        mix[2 * frames..]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .eq(b[frames * FRAME..].iter().copied().take(250 * FRAME))
    );
}

#[test]
fn stereo_side_energy_is_not_treated_as_a_centred_lead() {
    let mut a = track(true, true);
    for frame in a.as_chunks_mut::<FRAME>().0 {
        let v = -i16::from_le_bytes([frame[0], frame[1]]);
        frame[2..].copy_from_slice(&v.to_le_bytes());
    }
    let b = track(false, true);
    let mut p = Plan::plain(6 * RATE).unwrap();
    p.info["simple"] = false.into();
    foreground_release(&mut p, &a, &b, &(None, None));
    assert!(p.info.get("foreground_release").is_none());
}
