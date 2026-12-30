use super::*;

fn stamp(callback: u64, playback: u64) -> OutputStreamTimestamp {
    OutputStreamTimestamp {
        callback: StreamInstant::from_millis(callback),
        playback: StreamInstant::from_millis(playback),
    }
}

fn running() -> (EndpointClock, Buffers) {
    let mut clock = EndpointClock::default();
    clock.observe(stamp(0, 5), 1_323);
    clock.observe(stamp(30, 65), 441);
    let b = Buffers {
        frames: 4_410,
        pending: [Some(StreamInstant::from_millis(75)), None],
        ..Default::default()
    };
    (clock, b)
}

#[test]
fn retry_is_bounded_by_source_frames_still_in_the_endpoint() {
    let (clock, mut b) = running();
    let at = |ms| clock.retry(&b, Duration::from_millis(ms));
    assert_eq!(at(0), Some(3_087));
    assert_eq!(at(10), Some(3_528));
    assert_eq!(at(30), None);
    assert_eq!(at(200), None);
    // A partial block ends six milliseconds before its trailing zeros.
    b.pending[0] = Some(StreamInstant::from_millis(69));
    assert_eq!(clock.retry(&b, Duration::ZERO), Some(3_352));
    // A fresh track attached to a running device owns only its own frames.
    b.frames = 80;
    assert_eq!(clock.retry(&b, Duration::ZERO), Some(0));
    // The clock can indicate less unplayed audio than the buffer size.
    let mut short = EndpointClock::default();
    short.observe(stamp(0, 5), 1_323);
    short.observe(stamp(30, 45), 441);
    b.frames = 4_410;
    b.pending[0] = Some(StreamInstant::from_millis(55));
    assert_eq!(short.retry(&b, Duration::ZERO), Some(3_528));
}

#[test]
fn a_missing_stalled_reversed_or_unreasonable_clock_cannot_rewind_audio() {
    let (_, mut b) = running();
    let mut clock = EndpointClock::default();
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    clock.observe(stamp(60, 65), 1_323);
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    for (time, frames) in [
        (stamp(30, 75), 441),
        (stamp(20, 75), 441),
        (stamp(40, 64), 441),
        (stamp(80, 75), 441),
        (stamp(40, 75), 1_324),
        (stamp(40, 400), 441),
    ] {
        let (mut clock, mut b) = running();
        clock.observe(time, frames);
        b.pending[0] = Some(time.playback + Duration::from_millis(10));
        assert_eq!(clock.retry(&b, Duration::ZERO), None);
    }
    let (clock, _) = running();
    for end in [None, Some(60), Some(65), Some(90)] {
        b.pending[0] = end.map(StreamInstant::from_millis);
        assert_eq!(clock.retry(&b, Duration::ZERO), None);
    }
}

#[test]
fn stream_pause_and_gap_paths_keep_their_own_position() {
    let (clock, mut b) = running();
    b.stream_required = true;
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    b.stream_required = false;
    b.broadcast_stream = true;
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    b.broadcast_stream = false;
    b.parked = true;
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    b.parked = false;
    b.planned_exit = Some((1., 2., 3.));
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
    b.planned_exit = None;
    b.underrun.events = 1;
    assert_eq!(clock.retry(&b, Duration::ZERO), None);

    let p = Playback::new();
    p.feed_stereo(4_410);
    p.callback(441, false);
    assert!(p.begin_pause());
    let mut b = p.buffers.lock();
    b.pending[0] = Some(StreamInstant::from_millis(75));
    assert_eq!(clock.retry(&b, Duration::ZERO), None);
}
