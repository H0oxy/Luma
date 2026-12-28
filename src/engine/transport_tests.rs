use super::*;

#[path = "transport_tests/loopback.rs"]
mod loopback;

fn playing(e: &mut Engine, origin: Origin) -> Playback {
    let item = e.entry(origin, track(1), "viewer".into());
    e.paused = false;
    e.select_entry(item, 10.);
    let p = e.playback.clone();
    p.feed_stereo(44100);
    p.callback(441, false);
    p
}

#[tokio::test]
async fn pause_returns_immediately_then_parks_the_actual_device_cursor_once() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let (p, generation, id) = {
        let mut e = app.inner.lock();
        let p = playing(&mut e, Origin::Order("viewer".into()));
        let id = e.current.as_ref().unwrap().id;
        enqueue(&mut e, 2);
        let generation = e.generation;
        e.command(&json!({"cmd":"pause","eid":id}));
        assert!(e.paused);
        assert_eq!(e.snapshot()["now"]["playing"], false);
        assert_eq!(e.generation, generation);
        assert_eq!(e.current.as_ref().unwrap().heard, 0.);
        (p, generation, id)
    };
    // No decoder is needed while the callbacks still have queued sound.
    let worker = tokio::spawn(run_playback(app.inner.clone()));
    tokio::task::yield_now().await;
    for _ in 0..10 {
        p.callback(441, false);
        tokio::task::yield_now().await;
    }
    timeout(Duration::from_secs(1), async {
        while app.inner.lock().generation == generation {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    worker.abort();
    let mut e = app.inner.lock();
    assert!(e.paused);
    assert_eq!(e.generation, generation + 1);
    assert_eq!(e.elapsed(), 10.11);
    assert_eq!(e.current.as_ref().unwrap().heard, 0.11);
    assert_eq!(e.orders.len(), 1);
    assert!(replies.try_recv().is_err());
    assert_eq!(p.callback(512, false), vec![0; 1024]);
    e.command(&json!({"cmd":"pause","eid":id}));
    assert!(!e.paused);
    assert!(e.playback.starting());
    assert_eq!(e.current.as_ref().unwrap().heard, 0.11);
    assert_eq!(e.elapsed(), 10.11);
}

#[test]
fn repeated_clicks_preserve_the_running_decoder_and_seek_supersedes_release() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    let p = playing(&mut e, Origin::Manual);
    let generation = e.generation;
    let id = e.current.as_ref().unwrap().id;
    for i in 0..8 {
        e.command(&json!({"cmd":"pause","eid":id}));
        assert_eq!(e.paused, i % 2 == 0);
        assert_eq!(e.playback.pausing(), e.paused);
        p.callback(441, false);
        assert_eq!(e.generation, generation);
        assert_eq!(e.elapsed(), 10. + p.played());
    }
    e.command(&json!({"cmd":"pause","eid":id}));
    p.callback(441, false);
    e.command(&json!({"cmd":"seek","eid":id,"t":47.25}));
    assert_eq!(e.generation, generation + 1);
    assert!(e.paused);
    assert!(!e.playback.pausing());
    assert_eq!(e.elapsed(), 47.25);
    assert_eq!(e.current.as_ref().unwrap().heard, 0.1);
    assert!(p.callback(441, false).iter().all(|&s| s == 0));
    e.command(&json!({"cmd":"pause","eid":id}));
    assert!(!e.paused);
    assert!(e.playback.starting());
    assert_eq!(e.elapsed(), 47.25);
}

#[test]
fn queued_selection_during_release_cannot_be_parked_by_the_old_click() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let mut e = app.inner.lock();
    let p = playing(&mut e, Origin::Manual);
    let old = e.current.as_ref().unwrap().id;
    let requested = enqueue(&mut e, 2);
    e.command(&json!({"cmd":"pause","eid":old}));
    p.callback(441, false);
    e.command(&json!({"cmd":"play_now","eid":requested}));
    assert_eq!(e.current.as_ref().unwrap().id, requested);
    assert!(!e.paused);
    assert!(!e.playback.pausing());
    assert_eq!(e.elapsed(), 0.);
    assert!(e.command(&json!({"cmd":"pause","eid":old})).unwrap()["error"].is_string());
    assert!(!e.paused);
    assert_eq!(e.orders.len(), 1);
    assert_eq!(e.orders[0].id, old);
    assert!(p.callback(441, false).iter().all(|&s| s == 0));
    assert!(replies.try_recv().is_err());
}

#[test]
fn a_pause_tail_that_reaches_verified_eof_stops_before_the_next_request() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    let p = playing(&mut e, Origin::Manual);
    e.position = 179.;
    e.draining = true;
    let next = enqueue(&mut e, 2);
    p.callback(441 * 96, false);
    e.command(&json!({"cmd":"pause"}));
    p.callback(4410, false);
    assert!(p.pause_ready());
    e.park_playback();
    assert!(e.paused);
    assert!(e.current.is_none());
    assert_eq!(e.previous.len(), 1);
    assert_eq!(e.orders[0].id, next);
    assert_eq!(p.played(), 1.);
}

#[test]
fn a_command_after_the_last_pause_block_settles_only_verified_requests() {
    for command in ["skip", "play_now"] {
        for complete in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (app, mut replies) = App::new(dir.path());
            let mut e = app.inner.lock();
            let p = playing(&mut e, Origin::Order("first".into()));
            e.position = 0.;
            e.draining = complete;
            let next = enqueue(&mut e, 2);
            p.callback(441 * 96, false);
            e.command(&json!({"cmd":"pause"}));
            p.callback(4410, false);
            assert!(p.pause_ready());
            // Command arrives before the worker can park the paused source.
            let eid = if command == "skip" {
                e.current.as_ref().unwrap().id
            } else {
                next
            };
            e.command(&json!({"cmd":command, "eid":eid}));
            if command == "play_now" && !complete {
                assert_eq!(e.orders[0].resume_at, 1.);
            } else {
                assert_eq!(
                    replies.try_recv().ok(),
                    Some(("first".into(), complete)),
                    "{command}"
                );
                assert!(e.orders.iter().all(|o| o.id == next));
            }
            assert!(replies.try_recv().is_err());
        }
    }
}

#[test]
fn split_request_credit_and_short_track_gaps_use_delivered_frames() {
    for offset in [-1, 0, 1] {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = App::new(dir.path());
        let mut e = app.inner.lock();
        let item = e.entry(Origin::Order("first".into()), track(1), "viewer".into());
        e.select_entry(item, 0.);
        for frames in [180810, 538020, 604170 + offset] {
            e.playback.feed_stereo(frames as usize);
            e.playback.callback(frames as usize, false);
            let at = e.elapsed();
            e.interrupt(at);
        }
        e.command(&json!({"cmd":"skip"}));
        assert_eq!(replies.try_recv().unwrap().1, offset >= 0, "{offset}");
    }
    for offset in [-1, 0, 1] {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = App::new(dir.path());
        let mut e = app.inner.lock();
        let item = e.entry(Origin::Order("short".into()), track(1), "viewer".into());
        e.select_entry(item, 0.);
        e.playback.feed_stereo(6615);
        e.playback.callback(6615, false);
        e.interrupt((8820 + offset) as f64 / 44100.);
        e.playback.feed_stereo((123480 - offset) as usize);
        e.playback.callback((123480 - offset) as usize, false);
        e.finish(true);
        assert_eq!(replies.try_recv().unwrap().1, offset <= 0, "{offset}");
    }
}
