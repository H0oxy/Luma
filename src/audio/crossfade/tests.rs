use super::*;

#[test]
fn tail_snapshot_keeps_wrapped_bytes_and_gain_while_both_devices_run() {
    let p = Playback::new();
    p.normalize_live(LiveGain::default());
    p.require_stream();
    let pcm: Vec<_> = (0..CAPACITY).map(|i| (i / 7) as u8).collect();
    {
        let mut b = p.buffers.lock();
        b.mirror = Some(VecDeque::with_capacity(MAX_LAG));
        b.pcm.extend(&pcm);
        // The middle copy crosses the split, the last lies wholly in back.
        b.pcm.drain(..CAPACITY / 2);
        b.pcm.extend(&pcm[..CAPACITY / 2]);
        assert!(!b.pcm.as_slices().1.is_empty());
    }
    let expected: Vec<_> = p.buffers.lock().pcm.iter().copied().collect();
    let (tail, length, level) = p
        .snapshot_tail(|| {
            p.callback(441, false);
            p.callback(441, true);
        })
        .unwrap();
    assert_eq!(length, CAPACITY / FRAME);
    assert_eq!(tail, expected);
    assert!(p.played() > 0.);
    assert_eq!(p.played(), p.heard());
    let consumed = pcm_bytes(p.played());
    assert!(p.buffers.lock().pcm.iter().eq(expected[consumed..].iter()));
    assert_eq!(level.unwrap().apply([1000, -1000]), [1000, -1000]);
}

#[test]
fn tail_snapshot_rejects_lost_frames_and_changes_to_the_decoded_end() {
    for change in ["park", "trim", "growth", "overtake"] {
        let p = Playback::new();
        p.feed_stereo(CAPACITY / FRAME);
        let tail = p.snapshot_tail(|| match change {
            "park" => p.stop_output(),
            "trim" => p.buffers.lock().pcm.truncate(CAPACITY - FRAME),
            "growth" => p.feed_stereo(1),
            _ => {
                let mut b = p.buffers.lock();
                b.pcm.clear();
                b.frames = (CAPACITY / FRAME) as u64;
            }
        });
        assert!(tail.is_none(), "{change}");
    }
    let p = Playback::new();
    p.buffers.lock().pcm.extend([1, 2, 3]);
    assert!(p.snapshot_tail(|| unreachable!()).is_none());
}

#[test]
fn handing_off_during_play_keeps_the_gain_of_the_last_output_frame() {
    for mode in ["manual", "priority", "automatic"] {
        let p = Playback::new();
        p.volume(1., 1.);
        p.fade_in();
        p.feed_stereo(RATE + RATE / 20);
        // The automatic path can allocate its successor ahead of the
        // atomic device swap. Its initial snapshot may already be stale.
        let standby = p.successor();
        let last = p.callback(RATE / 20, false)[RATE / 10 - 2];
        assert_eq!(last, 6000);
        let next = if mode == "automatic" {
            Plan::plain(RATE)
                .unwrap()
                .transfer(
                    &mut p.buffers.lock(),
                    &mut standby.buffers.lock(),
                    vec![0; RATE * FRAME].into(),
                )
                .unwrap();
            standby
        } else {
            let kind = if mode == "manual" {
                Switch::Manual { allow_stream: true }
            } else {
                Switch::Priority
            };
            let fade = p.switch_fade(800, 30., None, kind, None).unwrap();
            let next = p.successor();
            next.start_priority(Some(fade));
            next.feed_stereo(RATE);
            next
        };
        next.volume(1., 1.);
        let first = next.callback(1, false)[0];
        assert!(last.abs_diff(first) <= 5, "{mode}: {last} to {first}");
    }
}

#[test]
fn pause_and_priority_keep_the_current_envelope() {
    for attack in [true, false] {
        let p = Playback::new();
        p.volume(1., 1.);
        p.buffers
            .lock()
            .pcm
            .extend(12000i16.to_le_bytes().repeat(RATE * 20));
        if attack {
            p.soften_start(5000, 10.);
        } else {
            p.soften_end(5000);
        }
        let n = RATE * if attack { 1 } else { 9 };
        let mut before = vec![0; n * 2];
        p.buffers.lock().render(&mut before);
        let last = before[n * 2 - 1];
        assert!(last > 4000 && last < 4300);
        let (elapsed, fade) = p.park();
        let next = p.successor();
        next.volume(1., 1.);
        next.resume_fade(fade);
        assert_eq!(elapsed, n as f64 / RATE as f64);
        next.buffers
            .lock()
            .pcm
            .extend(12000i16.to_le_bytes().repeat((RATE * 10 - n) * 2));
        next.soften_end(5000);
        let mut first = [0; 2];
        next.buffers.lock().render(&mut first);
        assert!(last.abs_diff(first[0]) <= 1, "{last} to {first:?}");
        let mut priority = next.priority_fade(5000, 30., None).unwrap();
        assert!(first[0].abs_diff(priority.block()([0; 2])[0]) <= 1);
    }
}

#[test]
fn rapid_manual_switches_keep_only_the_immediate_predecessor() {
    // Priority is the old manual path. Its short mixed tail is the control.
    let control = switch_chain(false);
    let manual = switch_chain(true);
    eprintln!("Discarded-channel peak after 10 ms: {control} -> {manual}");
    assert!(control > 1000);
    assert_eq!(manual, 0);
}

fn switch_chain(manual: bool) -> u16 {
    let mut p = Playback::new();
    let mut last = [0; 2];
    // A and B have only a left channel. C and D have only a right one.
    for (i, [l, r]) in [[16000_i16, 0_i16], [-9000, 0], [0, 25000], [0, 26000]]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            let mode = if manual {
                Switch::Manual { allow_stream: true }
            } else {
                Switch::Priority
            };
            let fade = p.switch_fade(800, 30., None, mode, None).unwrap();
            if manual {
                assert!(p.buffers.lock().fade.is_none());
            }
            p = p.successor();
            p.start_priority(Some(fade));
        }
        p.volume(1., 1.);
        let frame = [l.to_le_bytes(), r.to_le_bytes()].concat();
        p.buffers.lock().pcm.extend(frame.repeat(RATE));
        let n = if i == 3 { RATE } else { RATE / 25 };
        let mut out = vec![0; n * 2];
        assert_eq!(p.buffers.lock().render(&mut out), n);
        let pairs = out.as_chunks::<2>().0;
        if manual && i > 0 {
            assert!(pairs[0][0].abs_diff(last[0]) <= 1);
            assert!(pairs[0][1].abs_diff(last[1]) <= 1);
        }
        if i == 3 {
            let after = &pairs[RATE / 100..];
            let peak = after.iter().map(|x| x[0].unsigned_abs()).max().unwrap();
            if !manual {
                return peak;
            }
            assert!(after[0][1] > 24000);
            assert_eq!(p.entry_fade_seconds(), 0.8);
            assert_eq!(pairs.last(), Some(&[0, 26000]));
            assert!(pairs.windows(2).all(|w| w[0][1].abs_diff(w[1][1]) < 500));
            return peak;
        }
        last = *pairs.last().unwrap();
    }
    unreachable!()
}

#[test]
fn an_interrupted_underrun_joins_from_the_actual_silence() {
    let p = Playback::new();
    p.volume(1., 1.);
    let mut old = Buffers::default();
    old.pcm.extend(12000i16.to_le_bytes().repeat(RATE * 2));
    Plan::plain(RATE)
        .unwrap()
        .transfer(
            &mut old,
            &mut p.buffers.lock(),
            5000i16.to_le_bytes().repeat(RATE * 4).into(),
        )
        .unwrap();
    let mut before = [0; 4];
    {
        let mut b = p.buffers.lock();
        b.pcm.truncate(FRAME);
        assert_eq!(b.render(&mut before), 1);
        assert_eq!(before, [12000, 12000, 0, 0]);
        b.pcm.extend(5000i16.to_le_bytes().repeat(2 * RATE));
    }
    let mut fade = p
        .switch_fade(500, 30., None, Switch::Manual { allow_stream: true }, None)
        .unwrap();
    assert_eq!(fade.block()([8000; 2]), [0; 2]);
}

#[test]
fn priority_during_an_overlap_continues_the_mixed_signal() {
    let p = Playback::new();
    p.volume(1., 1.);
    let mut old = Buffers::default();
    old.pcm.extend(12000i16.to_le_bytes().repeat(RATE * 10));
    Plan::plain(5 * RATE)
        .unwrap()
        .transfer(
            &mut old,
            &mut p.buffers.lock(),
            8000i16.to_le_bytes().repeat(RATE * 20).into(),
        )
        .unwrap();
    let mut first = vec![0; RATE * 2];
    p.buffers.lock().render(&mut first);
    let mut priority = p.priority_fade(5000, 30., None).unwrap();
    let frames = priority.frames;
    let mut mix = priority.block();
    assert!(first.last().unwrap().abs_diff(mix([5000; 2])[0]) <= 1);
    for _ in 1..frames - 1 {
        mix([5000; 2]);
    }
    assert_eq!(mix([5000; 2]), [5000; 2]);
}

#[tokio::test]
async fn plain_transition_keeps_an_unmeasurable_window_without_measuring_tempo() {
    let p = Playback::new();
    p.buffers.lock().frames = (RATE * 10) as u64;
    p.buffers.lock().pcm.extend(vec![0; 5 * RATE * FRAME]);
    let head = vec![0; 5 * RATE * FRAME];
    let (plan, _) = p
        .plan_fade(
            &head,
            5.,
            false,
            None,
            CueHints::default(),
            FadeContext {
                source_duration: 0.,
                max_target_seconds: f64::INFINITY,
                inputs: None,
                prepared: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(plan.frames, 5 * RATE);
    assert_eq!((plan.leading, plan.trailing), (0, 0));
    assert!(plan.info.get("bpm_in").is_none());
    assert_eq!(plan.info["simple"], true);
    // At 5 seconds both sources should already have useful gain 625 ms
    // inside either edge. A slow start used to squander over a second.
    let n = plan.curve.len() - 1;
    assert!(plan.curve[n / 8][1] > 0.25 && plan.curve[7 * n / 8][0] > 0.25);
    assert!(plan.curve[1][1] < 0.02 && plan.curve[n - 1][0] < 0.02);
    for [outgoing, incoming, x, y] in plan.curve {
        assert!((outgoing * outgoing + incoming * incoming - 1.).abs() < 0.00001);
        assert_eq!((x, y), (0., 0.));
    }
}

#[test]
fn protected_plain_fallback_records_the_actual_envelope() {
    let pcm = vec![0; 5 * RATE * FRAME];
    let hints = CueHints {
        preserve_edges: true,
        ..Default::default()
    };
    assert!(Plan::entry(&pcm, &pcm, 2 * RATE, 15 * RATE, true, hints, (None, None)).is_none());
    let mut plan =
        Plan::prepare(&pcm, &pcm, 2 * RATE, 15 * RATE, true, hints, (None, None)).unwrap();
    assert_eq!(plan.info["preserve_edges"], true);
    assert_eq!(plan.info["simple"], true);
    assert_eq!(plan.info["style"], "plain");
    let expected = plan.graph_report()["envelope"].clone();
    assert_eq!(plan.info["envelope"], expected);
    let mut old = Buffers::default();
    old.pcm.resize(plan.frames * FRAME, 0);
    let mut next = Buffers::default();
    plan.transfer(&mut old, &mut next, pcm.into()).unwrap();
    assert_eq!(plan.info["envelope"], expected);
}

#[test]
fn standby_decoder_must_be_ready_before_the_release_starts() {
    let p = Playback::new();
    p.buffers
        .lock()
        .pcm
        .extend(12000i16.to_le_bytes().repeat(RATE * 2 * 4));
    p.soften_end(5000);
    assert!(p.can_overlap());
    assert!(!p.has_release());
    p.soften_end(5000);
    let mut before = vec![0; RATE * 2 * 3];
    p.buffers.lock().render(&mut before);
    assert!(!p.can_overlap());
    // Repeated fallback attempts must not restart at full volume.
    p.soften_end(5000);
    let mut end = vec![0; RATE * 2];
    p.buffers.lock().render(&mut end);
    assert!(before.last().unwrap().abs_diff(end[0]) <= 1);
    assert!(end[0] > 0 && end[0] < before[0]);
    assert_eq!(end.last(), Some(&0));
}

#[test]
fn automatic_request_ramps_keep_every_frame_on_both_devices() {
    let p = Playback::new();
    p.require_stream();
    p.volume(1., 1.);
    {
        let mut b = p.buffers.lock();
        b.mirror = Some(VecDeque::new());
        b.pcm.extend(12000i16.to_le_bytes().repeat(RATE * 2));
    }
    p.soften_start(5000, 1.);
    p.soften_end(5000);
    let mut samples = Vec::new();
    for _ in 0..100 {
        let mut b = p.buffers.lock();
        let mut own = [0; 882];
        let mut mirror = [0; 882];
        assert_eq!(b.render(&mut own), 441);
        assert_eq!(b.render_mirror(&mut mirror), 441);
        assert_eq!(own, mirror);
        samples.extend(own);
    }
    assert_eq!(samples[0], 0);
    assert_eq!(samples[RATE], 12000);
    assert_eq!(samples.last(), Some(&0));
    assert!(samples[..RATE].windows(2).all(|s| s[0] <= s[1]));
    assert!(samples[RATE..].windows(2).all(|s| s[0] >= s[1]));
    assert_eq!(p.heard(), 1.);
    assert_eq!(p.played(), 1.);
    assert_eq!(
        p.successor().buffers.lock().edges.apply([1000; 2], 0),
        [1000; 2]
    );
}

#[test]
fn priority_handoff_uses_buffered_pcm_only_and_honors_the_off_switch() {
    let p = Playback::new();
    p.airtime_block(false);
    p.buffers
        .lock()
        .pcm
        .extend(10000i16.to_le_bytes().repeat(RATE * 2));
    assert!(p.priority_fade(0, 30., None).is_none());
    let mut fade = p.priority_fade(5000, 30., None).unwrap();
    assert_eq!(fade.frames, RATE);
    let mut mix = fade.block();
    assert_eq!(mix([0; 2]), [10000; 2]);
    for _ in 1..RATE - 1 {
        mix([0; 2]);
    }
    assert_eq!(mix([1234; 2]), [1234; 2]);
}

fn pulse(seconds: usize, every: usize, phase: usize) -> Vec<u8> {
    let mut pcm = Vec::new();
    for i in 0..seconds * 100 {
        let level = if i % every == phase { 20000i16 } else { 350 };
        pcm.extend(level.to_le_bytes().repeat(RATE / 100 * 2));
    }
    pcm
}

#[test]
fn incompatible_drums_use_a_smooth_five_second_handoff() {
    let a = pulse(11, 50, 12);
    let b = pulse(11, 75, 31);
    let plan = Plan::new(&a, &b, RATE * 10).unwrap();
    assert_eq!(plan.info["matched"], false);
    assert_eq!(plan.frames, RATE * 5);
    assert!((plan.info["bass_width"].as_f64().unwrap() * 5. - 0.65).abs() < 0.001);
}

#[test]
fn strong_downbeats_land_together_even_if_the_nearest_beat_is_weak() {
    let accented = |offset: usize| {
        let mut bytes = vec![];
        for i in 0..800 {
            let level = if i % 50 != 10 {
                350i16
            } else if (i / 50 + offset).is_multiple_of(4) {
                20000
            } else {
                9200
            };
            bytes.extend(level.to_le_bytes().repeat(RATE / 100 * 2));
        }
        bytes
    };
    let plan = Plan::new(&accented(0), &accented(1), 6 * RATE).unwrap();
    assert_eq!(plan.info["matched"], true);
    // Starting at beat 4 would land a downbeat against a weak beat.
    assert_eq!((8 * RATE - plan.frames) % (RATE * 2), RATE / 2);
    let pivot = plan.info["pivot"].as_f64().unwrap() * plan.frames as f64 / RATE as f64;
    assert!(((pivot - 0.1).rem_euclid(0.5) - 0.25).abs() < 0.001);
}

#[test]
fn soft_background_is_trimmed_on_both_sides_only_with_a_rhythmic_body() {
    let mut dance = Vec::new();
    for i in 0..700 {
        let sample = if i % 50 < 8 { 20000i16 } else { 9700 };
        dance.extend(sample.to_le_bytes().repeat(RATE / 100 * 2));
    }
    let hiss = 310i16.to_le_bytes().repeat(RATE * 2);
    let a = [dance.clone(), hiss.clone()].concat();
    let b = [hiss.clone(), dance].concat();
    let plan = Plan::new(&a, &b, 5 * RATE).unwrap();
    assert_eq!(plan.info["matched"], true);
    assert_eq!(plan.info["outro"], 0.84);
    assert_eq!(plan.info["intro"], 0.92);
    assert!((4 * RATE..=5 * RATE).contains(&plan.frames));
    let sustained = [hiss, 12000i16.to_le_bytes().repeat(RATE * 2 * 7)].concat();
    assert_eq!(Plan::new(&a, &sustained, 5 * RATE).unwrap().leading, 0);
}

#[test]
fn confident_beats_align_and_drifting_beats_keep_a_smooth_overlap() {
    let outgoing = pulse(6, 50, 12);
    let incoming = pulse(6, 50, 31);
    let drifting = pulse(6, 75, 31);
    let plan = Plan::new(&outgoing, &incoming, 4 * RATE).unwrap();
    assert_eq!(plan.info["matched"], true);
    assert_eq!(plan.info["bpm_out"], 120);
    assert_eq!(plan.info["bpm_in"], 120);
    // At 120 BPM the initial 190 ms disagreement becomes zero.
    let start = 6 * RATE - plan.frames;
    assert_eq!((start / (RATE / 100) + 31) % 50, 12);
    assert_eq!(plan.frames, 369 * RATE / 100);
    let drift = Plan::new(&outgoing, &drifting, 4 * RATE).unwrap();
    assert_eq!(drift.info["matched"], false);
    assert_eq!(drift.info["bpm_in"], 80);
    assert_eq!(drift.frames, 4 * RATE);
    assert_eq!(drift.info["incoming"].as_array().unwrap().len(), 64);
}

#[test]
fn mix_levels_ignore_audio_on_both_sides_of_the_overlap() {
    let constant = |sample: i16, frames| sample.to_le_bytes().repeat(frames * 2);
    let quiet = constant(400, RATE);
    let loud = constant(4000, RATE);
    let reference = Plan::new(&quiet.repeat(4), &loud.repeat(2), RATE).unwrap();
    // The device cursor doesn't necessarily leave an exact number of 10 ms blocks.
    let tail = [constant(20000, 3 * RATE + 251), quiet].concat();
    let head = [loud, constant(15000, RATE)].concat();
    let actual = Plan::new(&tail, &head, RATE).unwrap();
    for field in ["bias", "pivot", "outgoing", "incoming"] {
        assert_eq!(actual.info[field], reference.info[field], "{field}");
    }
}

#[test]
fn beats_outside_the_mix_do_not_change_its_length_or_claim_a_match() {
    let held_note = 350i16.to_le_bytes().repeat(RATE * 2);
    let tail = [pulse(3, 50, 5), held_note.clone()].concat();
    let head = [held_note, pulse(3, 50, 6)].concat();
    for period in [50, 75] {
        let drums = pulse(4, period, 6);
        for (old, new) in [(&tail, &drums), (&drums, &head)] {
            let plan = Plan::new(old, new, RATE).unwrap();
            assert_eq!(plan.info["matched"], false);
            assert_eq!(plan.frames, RATE);
        }
    }
}

#[test]
fn half_and_double_time_align_actual_attacks_in_both_directions() {
    const HOP: usize = RATE / 100;
    for seconds in [5, 6, 10] {
        for slow in [100, 80, 60] {
            for (a, b) in [(slow, slow / 2), (slow / 2, slow)] {
                let tail = pulse(seconds + 1, a, 17);
                let head = pulse(seconds + 1, b, 6);
                let plan = Plan::new(&tail, &head, seconds * RATE).unwrap();
                assert_eq!(plan.info["matched"], true, "{a} -> {b} ({seconds} s)");
                assert_eq!(plan.info["bpm_out"], 6000 / a);
                assert_eq!(plan.info["bpm_in"], 6000 / b);
                assert!(plan.frames > seconds * RATE - slow / 2 * HOP);
                let start = ((seconds + 1) * RATE - plan.frames) / HOP;
                // Every slower beat coincides with every other faster beat.
                let coincidences = (0..plan.frames / HOP)
                    .filter(|t| (start + t) % a == 17 && t % b == 6)
                    .count();
                assert!(coincidences >= (plan.frames / HOP) / slow);
            }
        }
    }
}

#[test]
fn realistic_fractional_tempos_keep_their_beat_over_ten_seconds() {
    for tempo in [85, 110, 120, 126, 128, 134, 157, 175] {
        let mut onset = vec![0.; 1000];
        for i in 0..tempo {
            let at = 8 + (i as f64 * 6000. / tempo as f64).round() as usize;
            if at >= onset.len() {
                break;
            }
            onset[at] = 9000.;
        }
        assert!(
            bpm(&onset).is_some_and(|measured| measured.abs_diff(tempo) <= 1),
            "expected {tempo}, got {:?}",
            bpm(&onset)
        );
    }
}

#[test]
fn trim_sustained_silence_leave_quiet_notes_and_account_for_the_offset() {
    let silence = vec![0; RATE * FRAME / 2];
    let content = 40i16.to_le_bytes().repeat(RATE * 2);
    let intro = [silence.clone(), content.clone()].concat();
    let end = [content.clone(), silence.clone()].concat();
    let plan = Plan::new(&end, &intro, RATE / 2).unwrap();
    assert!((plan.offset() - 0.46).abs() < 0.00001);
    assert_eq!(plan.trailing, 46 * RATE / 100);
    assert_eq!(plan.frames, RATE / 2);
    assert_eq!(plan.info["bpm_in"], serde_json::Value::Null);
    assert!(Plan::new(&end, &silence, RATE).is_none());
    assert!(Plan::new(&content, &intro, 100).is_none());
}

fn mixed(from: [i16; 2], to: [i16; 2], smart: bool) -> Vec<[i16; 2]> {
    let bytes = |frame: [i16; 2]| {
        [frame[0].to_le_bytes(), frame[1].to_le_bytes()]
            .concat()
            .repeat(RATE)
    };
    let old = bytes(from);
    let plan = if smart {
        Plan::new(&old, &bytes(to), RATE / 2)
    } else {
        Plan::plain(RATE / 2)
    }
    .unwrap();
    let mut fade = Fade {
        pcm: old.into(),
        gain: None,
        edges: Edges::default(),
        index: 0,
        advance: 0,
        frames: plan.frames,
        recovery: plan.recovery,
        curve: plan.curve,
        sweep: plan.sweep,
        processing: plan.processing,
        low: [[0.; 2]; 2],
        limit: 1.,
    };
    let mut block = fade.block();
    (0..=plan.frames).map(|_| block(to)).collect()
}

#[test]
fn real_pcm_overlap_has_exact_edges_and_no_wrap_at_full_amplitude() {
    let old = [10000, 0];
    let new = [0, 10000];
    let mix = mixed(old, new, false);
    assert_eq!(mix[0], old);
    assert_eq!(mix[mix.len() - 2], new);
    assert_eq!(mix[mix.len() - 1], new);
    assert!(mix[RATE / 4].iter().all(|v| (7069..=7073).contains(v)));
    let full = mixed([32767, -32767], [32767, -32767], false);
    assert!(full.iter().all(|v| v[0] >= 32765 && v[1] <= -32765));
}

#[test]
fn bass_crosses_in_the_middle_and_loud_intros_get_a_gentler_entrance() {
    let mix = mixed([10000, 0], [0, 10000], true);
    assert!(mix[RATE / 8][1] < 5);
    assert!(mix[RATE / 4].iter().all(|v| (4995..=5005).contains(v)));
    assert!(mix[3 * RATE / 8][0] < 5);
    let loud = mixed([1000, 0], [0, 10000], true);
    assert!(loud[RATE / 4][1] < 6000);
    assert_eq!(loud[RATE / 2], [0, 10000]);
}

#[test]
fn crossfade_mirror_keeps_queued_audio_without_advancing_the_new_clock() {
    let mut buf = Buffers {
        mirror: Some(VecDeque::from([[100; 2], [200; 2]])),
        volume: [1.; 2],
        ..Default::default()
    };
    buf.pcm.extend(300i16.to_le_bytes().repeat(2));
    let mut frame = [0i16; 2];
    assert_eq!(buf.render(&mut frame), 1);
    for sample in [100, 200, 300] {
        assert_eq!(buf.render_mirror(&mut frame), 1);
        assert_eq!(frame, [sample; 2]);
        assert_eq!(buf.stream_frames, u64::from(sample == 300));
        assert_eq!(buf.stream_position, buf.stream_frames);
    }
}

#[test]
fn stream_overlap_requires_verified_permission_and_a_live_route() {
    fn buffers() -> (Buffers, Buffers) {
        let mut old = Buffers {
            stream_required: true,
            broadcast_stream: true,
            mirror: Some(VecDeque::new()),
            ..Default::default()
        };
        old.pcm.extend(7000i16.to_le_bytes().repeat(RATE * 4));
        let new = Buffers {
            stream_required: true,
            ..Default::default()
        };
        (old, new)
    }
    let head: VecDeque<_> = 4000i16.to_le_bytes().repeat(RATE * 6).into();
    let (mut old, mut new) = buffers();
    assert!(
        Plan::plain(2 * RATE)
            .unwrap()
            .transfer_checked(&mut old, &mut new, &mut head.clone(), false)
            .is_none()
    );
    assert!(
        Plan::plain(2 * RATE)
            .unwrap()
            .transfer_checked(&mut old, &mut new, &mut head.clone(), true)
            .is_some()
    );
    assert!(new.stream_required && new.mirror.is_some());
    let (mut old, mut new) = buffers();
    old.mirror = None;
    assert!(
        Plan::plain(2 * RATE)
            .unwrap()
            .transfer_checked(&mut old, &mut new, &mut head.clone(), true)
            .is_none()
    );
}

#[test]
fn consecutive_transitions_respect_the_first_join_and_its_recovery() {
    let p = Playback::new();
    let (seek, end) = (12., 20.);
    assert!(p.free_tail(end - seek).is_infinite());
    p.mock_mix_clock(1., 4., 0.);
    p.buffers.lock().frames = RATE as u64;
    let fits = |join| end - join <= p.free_tail(end - seek);
    assert!(!fits(14.));
    assert!(fits(16.) && fits(19.));
    p.buffers.lock().fade.as_mut().unwrap().recovery = RATE;
    assert!(!fits(16.) && fits(19.));
    // Pausing resumes on a fresh output clock.
    p.buffers.lock().frames = 0;
    assert_eq!(p.free_tail(end - 13.), 3.);
}

#[test]
fn automatic_release_never_stacks_with_a_prepared_crossfade() {
    let old = Playback::new();
    let next = Playback::new();
    old.buffers
        .lock()
        .pcm
        .extend(12000i16.to_le_bytes().repeat(RATE * 2 * 5));
    old.soften_end(5000);
    assert!(old.has_release());
    let mut plan = Plan::plain(5 * RATE).unwrap();
    // Transfer while the fallback is merely armed, not audible.
    plan.transfer(
        &mut old.buffers.lock(),
        &mut next.buffers.lock(),
        8000i16.to_le_bytes().repeat(RATE * 2 * 5).into(),
    )
    .unwrap();
    assert!(!old.has_release());
    assert_eq!(next.entry_fade_seconds(), 5.);
    next.soften_end(5000);
    assert!(!next.has_release());
    assert!(next.transition_status().1);

    let late = Playback::new();
    late.buffers
        .lock()
        .pcm
        .extend(12000i16.to_le_bytes().repeat(RATE * 2 * 5));
    late.soften_end(5000);
    late.buffers.lock().render(&mut vec![0; RATE * 2 * 4]);
    assert!(
        Plan::plain(RATE)
            .unwrap()
            .transfer(
                &mut late.buffers.lock(),
                &mut Buffers::default(),
                8000i16.to_le_bytes().repeat(RATE * 2).into()
            )
            .is_none()
    );
}

#[tokio::test]
async fn planned_exit_marker_is_cleared_when_wait_is_cancelled() {
    let playback = Playback::new();
    playback
        .buffers
        .lock()
        .pcm
        .extend(vec![0; 10 * RATE * FRAME]);
    let worker = tokio::spawn({
        let playback = playback.clone();
        async move { playback.wait_fade((2 * RATE, RATE / 2)).await }
    });
    tokio::time::timeout(Duration::from_secs(1), async {
        while playback.transition_status().0.is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(playback.transition_status().0, Some((8., 10., 0.5)));
    worker.abort();
    let _ = worker.await;
    assert!(playback.transition_status().0.is_none());
}

#[test]
fn disabling_or_shortening_an_unheard_release_updates_the_envelope() {
    let p = Playback::new();
    p.buffers
        .lock()
        .pcm
        .extend(12000i16.to_le_bytes().repeat(RATE * 2 * 12));
    p.soften_end(5000);
    assert_eq!(p.transition_status().0, Some((9.5, 12., 0.)));
    p.soften_end(1000);
    assert_eq!(p.transition_status().0, Some((11.5, 12., 0.)));
    p.soften_end(0);
    assert!(!p.has_release());
    p.soften_end(5000);
    p.buffers.lock().render(&mut vec![0; RATE * 2 * 10]);
    p.soften_end(0);
    assert!(
        p.has_release(),
        "an audible release must finish without a jump"
    );
}

#[tokio::test]
async fn cancelled_live_planner_keeps_its_slot_across_playback_generations() {
    let old = Playback::new();
    let next = old.successor();
    let slot = old.planning_slot().await;
    let (started, listening) = tokio::sync::oneshot::channel();
    let (release, hold) = std::sync::mpsc::channel();
    let worker = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let _ = started.send(());
        let _ = hold.recv();
    });
    listening.await.unwrap();
    // Tokio cannot stop an already running blocking task.
    worker.abort();
    let waited = tokio::time::timeout(Duration::from_millis(20), next.planning_slot())
        .await
        .is_err();
    release.send(()).unwrap();
    worker.await.unwrap();
    assert!(waited, "a seek opened a competing live planner");
    assert!(
        tokio::time::timeout(Duration::from_secs(1), next.planning_slot())
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn live_graph_is_read_only_and_clears_with_the_cancelled_exit() {
    let playback = Playback::new();
    playback
        .buffers
        .lock()
        .pcm
        .extend(vec![0; 10 * RATE * FRAME]);
    let plan = Plan::plain(2 * RATE).unwrap();
    let graph = plan.transition_graph();
    let revision = graph.revision;
    let worker = tokio::spawn({
        let playback = playback.clone();
        async move {
            playback
                .wait_fade_graph((2 * RATE, 0), Some(graph), None)
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(1), async {
        while playback.planned_graph().is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let before = playback.planned_graph().unwrap();
    assert_eq!(before.revision, revision);
    assert_eq!(before.report["seconds"], 2.);
    assert!(before.report["envelope"].is_array());
    assert!(Arc::ptr_eq(
        &before.report,
        &playback.planned_graph().unwrap().report
    ));
    worker.abort();
    let _ = worker.await;
    assert!(playback.planned_graph().is_none());
}

#[tokio::test]
async fn paid_target_cap_rejects_long_cached_mix_and_keeps_plain_overlap() {
    let source_duration = 35.;
    let mut plan = Plan::plain(3 * RATE).unwrap();
    plan.trailing = 2 * RATE;
    plan.info["join"] = 30.0.into();
    let tail = vec![0; 6 * RATE * FRAME];
    let head = vec![0; 8 * RATE * FRAME];
    let ready = Arc::new(PreparedPair::new(plan, &tail, &head).unwrap());
    let playback = Playback::new();
    {
        let mut b = playback.buffers.lock();
        b.frames = (29 * RATE) as u64;
        b.pcm = tail.into();
    }
    let worker = {
        let p = playback.clone();
        tokio::spawn(async move {
            p.plan_fade(
                &head,
                12.,
                true,
                None,
                CueHints {
                    incoming_seconds: 90.,
                    ..Default::default()
                },
                FadeContext {
                    source_duration,
                    max_target_seconds: 2.,
                    inputs: None,
                    prepared: Some(ready),
                },
            )
            .await
        })
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(graph) = playback.planned_graph() {
                assert_eq!(playback.transition_status().0, Some((33., 35., 0.)));
                assert_eq!(graph.report["seconds"], 2.);
                assert_eq!(graph.report["preserve_edges"], true);
                assert_eq!(graph.report["style"], "plain");
                assert!(playback.planned_pair().is_none());
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    worker.abort();
    let _ = worker.await;
}

#[tokio::test]
async fn live_planner_reuses_the_saved_bass_curve_after_a_seek() {
    let source_duration = 198.;
    let mut plan = Plan::plain((5.3 * RATE as f64).round() as usize).unwrap();
    plan.trailing = (14.9 * RATE as f64).round() as usize;
    plan.info["join"] = (source_duration - plan.target() as f64 / RATE as f64).into();
    plan.info["bass"] = true.into();
    plan.info["bass_focus"] = true.into();
    let n = plan.curve.len() - 1;
    for (i, [a, b, x, y]) in plan.curve.iter_mut().enumerate() {
        let t = i as f32 / n as f32;
        *x = *a * t;
        *y = *b * (1. - t);
    }
    plan.record_envelope();
    let tail = vec![1; 29 * RATE * FRAME];
    let head = vec![2; 12 * RATE * FRAME];
    let ready = Arc::new(PreparedPair::new(plan, &tail, &head).unwrap());
    let playback = Playback::new();
    playback.buffers.lock().pcm = tail[4 * RATE * FRAME..].to_vec().into();
    let worker = {
        let p = playback.clone();
        let ready = ready.clone();
        tokio::spawn(async move {
            p.plan_fade(
                &head,
                25. / 3.,
                true,
                None,
                CueHints {
                    incoming_seconds: 180.,
                    ..Default::default()
                },
                FadeContext {
                    source_duration,
                    max_target_seconds: f64::INFINITY,
                    inputs: None,
                    prepared: Some(ready),
                },
            )
            .await
        })
    };
    let (saved, _) = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(pair) = playback.planned_pair() {
                return pair;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        Arc::ptr_eq(&saved, &ready),
        "the planner did not reuse the original exact plan"
    );
    let graph = playback.planned_graph().unwrap();
    assert_eq!(graph.revision, ready.revision);
    assert_eq!(*graph.report, ready.plan.graph_report());
    worker.abort();
    let _ = worker.await;
}
