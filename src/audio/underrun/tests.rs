use super::super::{MAX_LAG, Playback, RATE, VecDeque};
use super::RAMP;

#[test]
fn missing_frames_are_smoothed_locally_and_counted_only_on_recovery() {
    for gap in [1, 44, RAMP - 1, RAMP, RAMP + 1, 221, 882, 4410] {
        let p = Playback::new();
        p.volume(1., 1.);
        p.require_stream();
        {
            let mut b = p.buffers.lock();
            b.mirror = Some(VecDeque::with_capacity(MAX_LAG));
            b.broadcast_stream = true;
        }
        assert_eq!(p.callback(441, false), [0; 882]);
        p.feed_stereo(441);
        let mut out = p.callback(442, false);
        assert!(out[882] > 0);
        out.extend(p.callback(gap - 1, false));
        assert_eq!(p.played(), 0.01);
        assert_eq!(p.audible_seconds(), 0.);
        assert_eq!(p.underruns(), (0, 0));
        let next = [(-12000i16).to_le_bytes(), 6000i16.to_le_bytes()].concat();
        p.buffers.lock().pcm.extend(next.repeat(441));
        out.extend(p.callback(17, false));
        out.extend(p.callback(424, false));
        assert_eq!(p.underruns(), (1, gap as u64));
        assert_eq!(p.played(), 0.02);
        assert_eq!(p.resume_position(), 0.);
        assert_eq!(p.heard(), 0.);
        let first = 441 + gap;
        let stereo = out.as_chunks::<2>().0;
        assert_eq!(stereo[440], [12000, -6000]);
        if gap >= RAMP {
            assert!(stereo[440 + RAMP..first].iter().all(|v| *v == [0; 2]));
        }
        assert!(
            stereo[first + RAMP - 1..]
                .iter()
                .all(|v| *v == [-12000, 6000])
        );
        for pair in stereo.windows(2) {
            assert!(pair[0][0].abs_diff(pair[1][0]) <= 274);
            assert!(pair[0][1].abs_diff(pair[1][1]) <= 138);
        }
        let mirror = p.callback(882, true);
        let copy = mirror.as_chunks::<2>().0;
        assert!(copy[..441].iter().all(|v| *v == [12000, -6000]));
        assert!(copy[441..].iter().all(|v| *v == [-12000, 6000]));
        assert_eq!(p.resume_position(), 0.02);
        assert_eq!(p.heard(), 0.02);
        assert_eq!(p.audible_seconds(), 0.02);
    }
}

#[test]
fn pausing_as_data_returns_keeps_the_recovery_and_the_original_pause_deadline() {
    let p = Playback::new();
    p.volume(1., 1.);
    p.feed_stereo(441);
    assert_eq!(p.callback(882, false)[1763], 0);
    p.feed_stereo(RATE / 10 + 1);
    assert!(p.begin_pause());
    let samples = p.callback(RATE / 10, false);
    assert!(samples[0].abs() < 5, "jump from silence to {}", samples[0]);
    assert!(samples[RAMP * 2] > 11000);
    let clean = Playback::new();
    clean.volume(1., 1.);
    clean.feed_stereo(441 + RATE / 10 + 1);
    clean.callback(441, false);
    assert!(clean.begin_pause());
    let reference = clean.callback(RATE / 10, false);
    assert_eq!(samples[RAMP * 2..], reference[RAMP * 2..]);
    assert_eq!(&samples[samples.len() - 2..], &[0, 0]);
    assert!(p.pause_ready());
    assert_eq!(p.played(), 0.11);
    assert_eq!(p.underruns(), (1, 441));
}

#[test]
fn short_pause_and_eof_end_on_the_real_last_frame_even_mid_recovery() {
    for pause in [true, false] {
        let p = Playback::new();
        p.volume(1., 1.);
        p.feed_stereo(12);
        assert!(p.callback(13, false)[24] > 11000);
        let next = [(-12000i16).to_le_bytes(), 6000i16.to_le_bytes()].concat();
        p.buffers.lock().pcm.extend(next.repeat(25));
        if pause {
            assert!(p.begin_pause());
        } else {
            p.buffers.lock().underrun.ended = true;
        }
        let head = p.callback(7, false);
        let tail = p.callback(441, false);
        assert!(head[0] > 11000);
        let last = if pause { [0, 0] } else { [-12000, 6000] };
        assert_eq!(tail[34..36], last);
        assert!(tail[36..].iter().all(|v| *v == 0));
        assert_eq!(p.underruns(), (1, 1));
        assert_eq!(p.played(), 37. / RATE as f64);
    }
}

#[test]
fn mute_clears_a_held_sample_and_a_parked_output_stays_silent() {
    let p = Playback::new();
    p.volume(1., 1.);
    p.feed_stereo(20);
    assert!(p.callback(21, false)[40] > 0);
    p.volume(0., 1.);
    assert_eq!(p.callback(2, false), [0; 4]);
    p.feed_stereo(41);
    assert_eq!(p.callback(45, false), [0; 90]);
    p.feed_stereo(23);
    assert_eq!(p.callback(23, false), [0; 46]);
    assert_eq!(p.underruns(), (2, 7));
    assert_eq!(p.audible_seconds(), 20. / RATE as f64);
    p.volume(1., 1.);
    p.feed_stereo(441);
    assert!(p.callback(442, false)[882] > 0);
    p.park();
    assert_eq!(p.callback(23, false), [0; 46]);
    assert_eq!(p.underruns(), (2, 7));
    assert_eq!(p.successor().underruns(), (0, 0));
}
