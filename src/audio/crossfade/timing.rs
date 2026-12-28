use super::*;

const HOP: usize = RATE / 100;

fn drum_loop(phase: usize, channel: usize, floor: i16, width: usize) -> Vec<u8> {
    let mut pcm = floor.to_le_bytes().repeat(6 * RATE * 2);
    for beat in (phase..6 * RATE).step_by(RATE / 2) {
        for i in beat..beat + width {
            let at = i * FRAME + channel * 2;
            pcm[at..at + 2].copy_from_slice(&(-20000i16).to_le_bytes());
        }
    }
    pcm
}

#[test]
fn sub_hop_hits_align_in_both_directions_with_partial_and_trimmed_edges() {
    for (x, y) in [(21, 321), (321, 21)] {
        let mut tail = vec![0; 97 * FRAME];
        tail.extend(drum_loop(12 * HOP + x, 0, 350, 80));
        tail.extend(vec![0; 50 * HOP * FRAME]);
        let mut head = vec![0; 25 * HOP * FRAME];
        head.extend(drum_loop(31 * HOP + y, 1, 350, 80));
        head.extend([0; 3]);
        let plan = Plan::new(&tail, &head, 4 * RATE).unwrap();
        assert_eq!(plan.info["matched"], true);
        assert_eq!((plan.leading, plan.trailing), (21 * HOP, 46 * HOP));
        // Check the actual signed PCM attacks, ignoring the silent channel.
        let start = tail.len() / FRAME - plan.target();
        let hits = |bytes: &[u8], from: usize, channel: usize| {
            bytes.as_chunks::<FRAME>().0[from..from + plan.frames]
                .iter()
                .enumerate()
                .filter_map(|(i, f)| (f[channel * 2 + 1] > 127).then_some(i))
                .collect::<Vec<_>>()
        };
        let outgoing = hits(&tail, start, 0);
        assert!(outgoing.len() >= 7 * 80);
        assert_eq!(outgoing, hits(&head, plan.leading, 1));
    }
}

#[test]
fn fine_alignment_never_exceeds_the_limit_or_chases_a_click_or_busy_bed() {
    let old = drum_loop(12 * HOP + 20, 0, 350, 80);
    let coarse = 369 * HOP;
    for (floor, width, max) in [(350, 80, coarse), (350, 1, 4 * RATE), (8200, 260, 4 * RATE)] {
        let new = drum_loop(31 * HOP + 160, 1, floor, width);
        let plan = Plan::new(&old, &new, max).unwrap();
        assert_eq!(plan.info["matched"], true);
        assert_eq!(plan.frames, coarse);
    }
}

#[test]
fn callback_lag_keeps_beats_on_the_same_frame_across_pause() {
    let frames = RATE / 2;
    let (leading, trailing, late) = (1000, 245, 573);
    let mut plan = Plan::plain(frames).unwrap();
    plan.info["matched"] = true.into();
    plan.leading = leading;
    plan.trailing = trailing;

    // Isolate the two attacks in opposite channels. The device consumed
    // 573 outgoing frames after the target, including a partial 10 ms hop.
    let mut old = Buffers::default();
    old.pcm.resize((frames + trailing - late) * FRAME, 0);
    let attack = frames / 2 - late;
    old.pcm[attack * FRAME + 1] = 50;
    let mut head = vec![0; (frames + leading) * FRAME + 3];
    head[(leading + frames / 2) * FRAME + 3] = 50;
    let next = Playback::new();
    let (written, seconds) = plan
        .transfer(&mut old, &mut next.buffers.lock(), head.clone().into())
        .unwrap();
    assert_eq!(written, (frames - late) * FRAME + 3);
    assert_eq!(seconds, (frames - late) as f64 / RATE as f64);
    assert_eq!(plan.leading, leading + late);
    assert_eq!(plan.info["matched"], true);
    assert_eq!(plan.info["intro"], plan.offset());

    let pause = attack - 10;
    let mut before = vec![0; 2 * pause];
    assert_eq!(next.buffers.lock().render(&mut before), pause);
    assert!(before.iter().all(|&s| s == 0));
    let (elapsed, fade) = next.park();
    let resume = ((plan.offset() + elapsed) * RATE as f64).round() as usize;
    assert_eq!(resume, leading + late + pause);
    let resumed = next.successor();
    resumed.resume_fade(fade);
    let mut b = resumed.buffers.lock();
    b.pcm.extend(&head[resume * FRAME..]);
    let mut after = [0; 40];
    assert_eq!(b.render(&mut after), 20);
    for (i, pair) in after.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!([pair[0] > 0, pair[1] > 0], [i == 10; 2]);
    }
}

#[test]
fn unmatched_or_stalled_transition_keeps_the_planned_entrance() {
    for (matched, late, shaped) in [
        (false, 441, false),
        (false, 441, true),
        (false, RATE / 25 + 1, false),
        (true, RATE / 25 + 1, false),
    ] {
        let mut plan = Plan::plain(RATE).unwrap();
        plan.info["matched"] = matched.into();
        plan.info["outgoing"] = serde_json::json!([0.3, 0.4]);
        plan.info["incoming"] = serde_json::json!([0.5, 0.6]);
        if shaped {
            plan.info["contour_db"] = 1.5.into();
        }
        let mut old = Buffers::default();
        old.pcm.resize((RATE - late) * FRAME, 0);
        let mut new = Buffers::default();
        let mut head = vec![0; RATE * FRAME];
        head[0] = 123;
        let (written, _) = plan.transfer(&mut old, &mut new, head.into()).unwrap();
        assert_eq!(written, RATE * FRAME);
        assert_eq!(new.pcm[0], 123);
        assert_eq!(plan.offset(), 0.);
        assert_eq!(plan.info["matched"], false);
        let original_window = late <= RATE / 25;
        assert_eq!(plan.info["outgoing"].is_array(), original_window);
        assert_eq!(plan.info["incoming"].is_array(), original_window);
    }
}

#[test]
fn incomplete_overlap_leaves_the_playing_buffer_intact() {
    for (tail, head) in [(RATE / 5, RATE), (RATE, RATE - 1)] {
        let mut plan = Plan::plain(RATE).unwrap();
        plan.leading = 45;
        plan.trailing = 29;
        plan.info["matched"] = true.into();
        let mut old = Buffers::default();
        let mut new = Buffers::default();
        old.pcm.resize((tail + plan.trailing) * FRAME, 0);
        let bytes = vec![0; (head + plan.leading) * FRAME];
        assert!(plan.transfer(&mut old, &mut new, bytes.into()).is_none());
        assert_eq!(old.pcm.len(), (tail + plan.trailing) * FRAME);
        assert_eq!(plan.leading, 45);
        assert!(new.pcm.is_empty() && new.fade.is_none());
    }
}

#[test]
fn late_musical_entry_does_not_consume_the_incoming_intro() {
    let mut plan = Plan::plain(2 * RATE).unwrap();
    plan.leading = 8 * RATE;
    plan.info["cue_at"] = 8.0.into();
    let mut old = Buffers::default();
    let mut new = Buffers::default();
    old.pcm.resize((2 * RATE - RATE / 25 - 1) * FRAME, 0);
    let mut head = VecDeque::from(vec![1; 12 * RATE * FRAME]);
    let before = old.pcm.len();
    let incoming = head.len();
    assert!(
        plan.transfer_checked(&mut old, &mut new, &mut head, false)
            .is_none()
    );
    assert_eq!(old.pcm.len(), before);
    assert_eq!(head.len(), incoming);
    assert!(new.pcm.is_empty());
    assert_eq!(plan.leading, 8 * RATE);
}

#[test]
fn a_missed_local_pickup_cannot_spend_its_cut_on_a_shorter_mix() {
    // Both channels carry the same repeated figure in opposite polarity.
    // Its first five seconds are music, well above the silence gate.
    fn figure(seconds: usize, incoming: bool) -> Vec<u8> {
        let mut pcm = Vec::with_capacity(seconds * RATE * FRAME);
        for i in 0..seconds * RATE {
            let t = i as f64 / RATE as f64;
            let (hz, gain) = if incoming {
                let beat = if i % (RATE / 2) < 6 * HOP { 2. } else { 0.65 };
                (1200., beat * if i < 5 * RATE { 0.34 } else { 1. })
            } else {
                (600., 1.)
            };
            let x = (6400. * gain * (std::f64::consts::TAU * hz * t).sin()).round() as i16;
            pcm.extend(x.to_le_bytes());
            pcm.extend((-x).to_le_bytes());
        }
        pcm
    }

    let tail = figure(15, false);
    let head = figure(41, true);
    let hints = CueHints {
        intro: 5.,
        incoming_seconds: 180.,
        ..Default::default()
    };
    assert_eq!(hints.fallback_bytes(&head, true), 0);
    let plan = render_cached_pair(&tail, &head, 15., hints, None, || true).unwrap();
    assert_eq!(plan.info["musical_entry"], true);
    assert!(plan.info.get("cue_at").is_none());
    assert_eq!(plan.leading, 5 * RATE - 4 * HOP);
    for late in [0, RATE / 25, RATE / 25 + 1, 2 * RATE] {
        let mut p = plan.clone();
        let source = &tail[tail.len() - (p.target() - late) * FRAME..];
        let mut old = Buffers {
            pcm: source.to_vec().into(),
            ..Default::default()
        };
        let mut next = Buffers::default();
        let mut pending = VecDeque::from(head.clone());
        let result = p.transfer_checked(&mut old, &mut next, &mut pending, false);
        if late <= RATE / 25 {
            let (remaining, _) = result.expect("the reviewed entrance is still on time");
            assert_eq!(remaining, head.len() - plan.leading * FRAME);
            assert!(next.pcm.make_contiguous() == &head[plan.leading * FRAME..]);
        } else {
            assert!(result.is_none(), "late by {late} frames");
            assert!(pending.make_contiguous() == head && old.pcm.make_contiguous() == source);
            assert!(next.pcm.is_empty() && next.fade.is_none());
            assert_eq!(p.info, plan.info);
        }
    }

    // The local pickup also needs the ordinary EOF check if A ends in
    // silence. Keep the release reserve when restoring the uncut B head.
    let mut padded = tail;
    padded.resize(17 * RATE * FRAME, 0);
    let deep = CueHints {
        deep_entry: true,
        ..hints
    };
    let p = render_cached_pair(&padded, &head, 17., deep, None, || true).unwrap();
    assert_eq!(p.info["musical_entry"], true);
    assert_eq!(p.leading, plan.leading);
    assert_eq!(p.missed_padding, Some(2 * RATE - 4 * HOP));
}

#[test]
fn a_missed_relative_trim_returns_a_real_intro_instead_of_a_plain_fade() {
    // The mono index misses this quiet stereo lead-in. Only the relative
    // comparison with the much louder body can remove its first seconds.
    let mut head = Vec::new();
    for i in 0..21 * RATE {
        let v = if i < 6 * RATE { 300 + i / 180 } else { 8200 };
        let x = if i % 36 < 18 { v as i16 } else { -(v as i16) };
        head.extend(x.to_le_bytes());
        head.extend((-x).to_le_bytes());
    }
    let mut tail = 900i16.to_le_bytes().repeat(2 * 15 * RATE);
    tail.resize(19 * RATE * FRAME, 0);
    let hints = CueHints {
        deep_entry: true,
        incoming_seconds: 180.,
        ..Default::default()
    };
    assert_eq!(hints.fallback_bytes(&head, true), 0);
    let plan = render_cached_pair(&tail, &head, 180., hints, None, || true).unwrap();
    assert!(plan.leading >= 2 * RATE, "{}", plan.leading);
    assert!(plan.info.get("cue_at").is_none() && plan.info.get("musical_entry").is_none());
    for late in [0, RATE / 25, RATE / 25 + 1, 2 * RATE] {
        let mut p = plan.clone();
        let source = &tail[tail.len() - (p.target() - late) * FRAME..];
        let mut old = Buffers {
            pcm: source.to_vec().into(),
            ..Default::default()
        };
        let mut next = Buffers::default();
        let mut pending = VecDeque::from(head.clone());
        let res = p.transfer_checked(&mut old, &mut next, &mut pending, false);
        if late <= RATE / 25 {
            assert!(res.is_some());
            assert_eq!(p.leading, plan.leading);
        } else {
            assert!(
                res.is_none(),
                "late {late}, style {}, discarded {} frames",
                p.info["style"],
                p.leading
            );
            assert!(pending.make_contiguous() == head && old.pcm.make_contiguous() == source);
            assert!(next.pcm.is_empty() && next.fade.is_none());
            let play = Playback::new();
            *play.buffers.lock() = old;
            let padding = play.trim_missed_padding(&p);
            assert_eq!(padding, 3.96);
            let mut b = play.buffers.lock();
            assert_eq!(b.frames, 0);
            assert!(
                b.pcm.make_contiguous() == &source[..source.len() - (4 * RATE - 4 * HOP) * FRAME]
            );
        }
    }
}

#[test]
fn a_padding_receipt_never_shortens_an_active_or_protected_output() {
    let play = Playback::new();
    let mut plan = Plan::plain(2 * RATE).unwrap();
    plan.trailing = RATE;
    plan.missed_padding = Some(RATE);
    let at = plan.target() - RATE / 25;
    {
        let mut b = play.buffers.lock();
        b.pcm.resize(at * FRAME, 0);
        b.mirror = Some(VecDeque::from([[1, -1]; 16]));
    }
    assert_eq!(play.trim_missed_padding(&plan), 0.);
    {
        let mut b = play.buffers.lock();
        b.pcm.truncate((at - 1) * FRAME);
        b.stream_required = true;
    }
    assert_eq!(play.trim_missed_padding(&plan), 0.);
    play.buffers.lock().stream_required = false;
    assert_eq!(play.trim_missed_padding(&plan), 1.);
    let b = play.buffers.lock();
    assert_eq!(b.pcm.len(), (at - 1 - RATE) * FRAME);
    assert_eq!(b.mirror.as_ref().unwrap().len(), 16);
    assert_eq!((b.frames, b.audible_frames, b.stream_frames), (0, 0, 0));
}

#[test]
fn a_late_dj_plan_drops_its_strategy_and_keeps_the_entrance() {
    let mut plan = Plan::plain(RATE).unwrap();
    plan.info["dj_strategy"] = "phrase".into();
    plan.info["dj_beats"] = 4.into();
    plan.info["dj_sync_error_ms"] = 10.into();
    plan.info["dj_improvement"] = 1.2.into();
    plan.info["bass_cue_at"] = 0.6.into();
    plan.info["bass_relay"] = "musical_cue".into();
    plan.info["natural_drop_db"] = 12.5.into();
    plan.info["style"] = "phrase".into();
    plan.info["curve"] = "long".into();
    plan.info["outgoing"] = serde_json::json!([0.3, 0.4]);
    plan.info["incoming"] = serde_json::json!([0.5, 0.6]);
    plan.info["waveform"] = serde_json::json!([[0.3, 0.4], [0.5, 0.6]]);
    plan.info["matched"] = true.into();
    let mut old = Buffers::default();
    old.pcm.resize((RATE - RATE / 25 - 1) * FRAME, 0);
    let mut new = Buffers::default();
    let mut head = vec![0; RATE * FRAME];
    head[0] = 123;
    plan.transfer(&mut old, &mut new, head.into()).unwrap();
    assert_eq!(new.pcm[0], 123);
    assert_eq!(plan.info["matched"], false);
    assert_eq!(plan.info["style"], "plain");
    assert_eq!(plan.info["curve"], "auto");
    assert_eq!(plan.info["simple"], true);
    assert!(plan.info["envelope"].is_array());
    for key in [
        "dj_strategy",
        "dj_beats",
        "dj_sync_error_ms",
        "dj_improvement",
        "bass_cue_at",
        "bass_relay",
        "natural_drop_db",
        "outgoing",
        "incoming",
        "waveform",
    ] {
        assert!(plan.info.get(key).is_none(), "{key}");
    }
}
