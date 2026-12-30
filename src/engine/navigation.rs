use super::*;

fn play_four(e: &mut Engine) {
    let pid = e.lib.active.clone();
    e.lib.add(&pid, (1..=5).map(track).collect());
    e.paused = false;
    e.take_next();
    for _ in 1..4 {
        e.finish(true);
        e.take_next();
    }
}

fn press(e: &mut Engine, cmd: &str) {
    let id = e.current.as_ref().unwrap().id;
    let command = json!({"cmd":cmd,"instance":e.instance,"eid":id});
    assert_eq!(e.command(&command), Some(json!({})));
}

fn start_pending(e: &mut Engine) {
    let choice = e.selection.take().unwrap();
    assert!(e.valid_choice(&choice));
    e.activate(choice, false);
}

#[test]
fn repeated_back_then_next_preserves_both_directions_and_playlist_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    for n in [3, 2, 1] {
        press(&mut e, "back");
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
        assert_eq!(e.lookahead()[0].meta, track(n + 1));
    }
    for n in [2, 3, 4, 5] {
        press(&mut e, "skip");
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
    }
    for n in [4, 3, 2, 1] {
        press(&mut e, "back");
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
    }
}

#[test]
fn returning_to_the_playlist_precedes_manual_additions_but_a_new_selection_resets_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.enqueue_manual(track(6));
    for _ in 0..2 {
        press(&mut e, "back");
    }
    let state = e.snapshot();
    assert_eq!(state["personal_queue"][0]["kind"], "replay");
    assert_eq!(state["personal_queue"][1]["kind"], "replay");
    assert_eq!(state["personal_queue"][2]["kind"], "manual");
    assert_eq!(e.order_count(), 0);
    for n in [3, 4, 6, 5] {
        press(&mut e, "skip");
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
    }
    e.enqueue_manual(track(7));
    press(&mut e, "back");
    press(&mut e, "back");
    let pid = e.lib.active.clone();
    e.play_at(&pid, 0);
    assert_eq!(e.orders.len(), 1);
    assert_eq!(e.orders[0].meta, track(7));
}

#[test]
fn a_second_click_before_the_panel_refresh_can_only_follow_the_acknowledged_destination() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    let initial = e.current.as_ref().unwrap().id;
    e.playback.airtime_block(false);
    press(&mut e, "back");
    let dest = e.navigation_target().unwrap();
    start_pending(&mut e);
    let mut d = json!({"instance":e.instance,"cmd":"ban","eid":initial,"after_eid":dest});
    assert!(e.command(&d).unwrap()["error"].is_string());
    d["cmd"] = json!("back");
    assert_eq!(e.command(&d), Some(json!({})));
    assert_eq!(e.current.as_ref().unwrap().meta, track(2));
    assert!(e.command(&d).unwrap()["error"].is_string());
    assert_eq!(e.current.as_ref().unwrap().meta, track(2));
}

#[test]
fn rapid_back_moves_pending_cursor_and_next_undoes_uncommitted_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.playback.airtime_block(false);
    for (cmd, n) in [
        ("back", 3),
        ("back", 2),
        ("back", 1),
        ("back", 1),
        ("skip", 2),
        ("skip", 3),
    ] {
        press(&mut e, cmd);
        assert_eq!(e.selection.as_ref().unwrap().item.meta, track(n));
        assert_eq!(e.previous.len(), 3);
        assert_eq!(e.current.as_ref().unwrap().meta, track(4));
        assert!(e.orders.is_empty());
    }
    press(&mut e, "skip");
    assert!(e.selection.is_none());
    e.playback.airtime_block(false);
    press(&mut e, "back");
    press(&mut e, "back");
    start_pending(&mut e);
    assert_eq!(e.current.as_ref().unwrap().meta, track(2));
    e.playback.airtime_block(false);
    press(&mut e, "skip");
    assert_eq!(e.selection.as_ref().unwrap().item.meta, track(3));
    press(&mut e, "skip");
    assert_eq!(e.selection.as_ref().unwrap().item.meta, track(4));
    start_pending(&mut e);
    assert_eq!(e.lookahead()[0].meta, track(5));
    press(&mut e, "back");
    assert_eq!(e.current.as_ref().unwrap().meta, track(3));
}

#[test]
fn pending_restart_then_back_can_fail_without_losing_history() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.position = 18.;
    e.playback.airtime_block(false);
    press(&mut e, "back");
    assert!(e.selection.as_ref().unwrap().mode == Mode::Restart);
    press(&mut e, "back");
    press(&mut e, "back");
    assert_eq!(e.selection.as_ref().unwrap().item.meta, track(2));
    e.fail_choice("offline");
    assert_eq!(e.current.as_ref().unwrap().meta, track(4));
    assert_eq!(e.previous.len(), 3);
    assert_eq!(e.lookahead()[0].meta, track(5));
}

#[test]
fn previous_across_finished_request_never_charges_twice() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["orders_first"] = json!(false);
    for n in 1..=4 {
        enqueue(&mut e, n);
    }
    e.take_next();
    for n in 1..=2 {
        e.current.as_mut().unwrap().heard = 35.;
        e.finish(true);
        assert_eq!(replies.try_recv().unwrap(), (n.to_string(), true));
        e.take_next();
    }
    e.current.as_mut().unwrap().heard = 35.;
    e.playback.airtime_block(false);
    press(&mut e, "back");
    press(&mut e, "back");
    e.finish(true);
    assert_eq!(replies.try_recv().unwrap(), ("3".into(), true));
    assert_eq!(e.current.as_ref().unwrap().meta, track(1));
    assert_eq!(e.personal_start(), 1);
    assert_eq!(e.orders.front().unwrap().meta, track(4));
    for n in [4, 2, 3] {
        e.finish(true);
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
        if n == 4 {
            e.current.as_mut().unwrap().heard = 35.;
        }
    }
    e.finish(true);
    assert_eq!(replies.try_recv().unwrap(), ("4".into(), true));
    assert!(replies.try_recv().is_err());
    assert_eq!(e.log.len(), 4);
}

#[test]
fn album_selection_holds_old_manual_entries_and_preserves_viewers_and_new_additions() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.s["orders_first"] = json!(false);
    e.enqueue_manual(track(7));
    let old = e.orders[0].id;
    let pid = e.lib.create("Album", false, "");
    e.lib.add(&pid, (10..=13).map(track).collect());
    e.play_at(&pid, 1);
    let status = e.snapshot();
    assert_eq!(status["personal_queue"][0]["deferred"], true);
    assert_eq!(status["active_transition"]["title_in"], "Song 12");
    assert_eq!(status["active_transition"]["playlist_in"], pid);
    assert_eq!(e.lookahead()[0].meta, track(12));
    e.enqueue_manual(track(8));
    let viewer = enqueue(&mut e, 9);
    assert_eq!(e.lookahead()[0].id, viewer);
    assert_eq!(e.lookahead()[1].meta, track(8));
    assert_eq!(e.lookahead()[2].meta, track(12));
    for n in [9, 8, 12, 13, 10] {
        e.finish(true);
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().meta, track(n));
    }
    assert!(e.play_now(old));
    assert_eq!(e.current.as_ref().unwrap().meta, track(7));
    assert!(e.deferred.is_empty());
}

#[test]
fn pending_album_next_keeps_its_context_and_a_failed_switch_preserves_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    let original = e.lib.active.clone();
    let pid = e.lib.create("B", false, "");
    e.lib.add(&pid, (10..=13).map(track).collect());
    e.enqueue_manual(track(7));
    e.playback.airtime_block(false);
    e.play_at(&pid, 0);
    assert!(e.skip_live());
    assert_eq!(e.selection.as_ref().unwrap().item.meta, track(11));
    e.fail_choice("offline");
    assert_eq!(e.lib.active, original);
    assert_eq!(e.lookahead()[0].meta, track(7));
    e.play_at(&pid, 3);
    assert!(e.skip_live());
    assert!(e.skip_live());
    start_pending(&mut e);
    assert_eq!(e.lib.active, pid);
    assert_eq!(e.current.as_ref().unwrap().meta, track(11));
    assert_eq!(e.lookahead()[0].meta, track(12));
    e.lib.select(&original);
    e.discard_stale_resume();
    assert_eq!(e.lookahead()[0].meta, track(7));
}

#[test]
fn an_album_invalidates_a_late_jam_and_next_can_resume_the_held_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    let pid = e.lib.active.clone();
    let before = e.mix_epoch();
    e.enqueue_manual(track(7));
    e.enqueue_manual(track(8));
    let first = e.orders[0].id;
    let second = e.orders[1].id;
    let instance = e.instance;
    let cmd = json!({"cmd":"pl_play","id":pid,"url":track(1)["url"],"instance":instance});
    assert_eq!(e.command(&cmd), Some(json!({})));
    assert_ne!(before, e.mix_epoch());
    e.enqueue_manual(track(9));
    let added = e.orders[0].id;
    let crossed = json!({"cmd":"q_move","eid":first,"target":added,"instance":instance});
    assert!(e.command(&crossed).unwrap()["error"].is_string());
    e.playback.airtime_block(false);
    let resume = json!({"cmd":"play_now","instance":instance,"eid":first});
    assert_eq!(e.command(&resume), Some(json!({})));
    e.fail_choice("offline");
    assert_eq!(e.lookahead()[0].id, added);
    assert_eq!(e.orders[1].id, first);
    assert!(e.deferred.contains(&first));
    assert_eq!(e.command(&resume), Some(json!({})));
    assert!(e.skip_live());
    assert_eq!(e.selection.as_ref().unwrap().item.id, second);
    start_pending(&mut e);
    assert_eq!(e.current.as_ref().unwrap().id, second);
    assert!(e.deferred.is_empty());
    assert_eq!(e.lookahead()[0].id, added);
}

#[test]
fn failed_held_opening_survives_removal_of_the_album() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.enqueue_manual(track(7));
    let held = e.orders[0].id;
    let original = e.orders[0].ready.clone();
    let pid = e.lib.create("Album", false, "");
    e.lib.add(&pid, vec![track(10), track(11)]);
    e.play_at(&pid, 0);
    e.playback.airtime_block(false);
    let play = json!({"cmd":"play_now","instance":e.instance,"eid":held});
    assert_eq!(e.command(&play), Some(json!({})));
    assert!(e.deferred.contains(&held));
    e.lib.delete(&pid);
    e.discard_stale_resume();
    assert!(e.deferred.is_empty());
    e.fail_choice("device offline");
    assert_eq!(e.lookahead()[0].id, held);
    assert!(!Arc::ptr_eq(&original, &e.orders[0].ready));
    assert_eq!(e.command(&play), Some(json!({})));
    start_pending(&mut e);
    assert_eq!(e.current.as_ref().unwrap().id, held);
    assert!(e.orders.is_empty());
}

#[tokio::test]
async fn album_limits_cold_youtube_lookahead_to_the_immediate_neighbor() {
    // Drop the tasks before yielding. This test exercises admission only.
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = std::iter::once(track(1))
        .chain((1..=8).map(|i| {
            json!({
                "url":format!("https://www.youtube.com/watch?v={i:011}"),"duration":120
            })
        }))
        .collect();
    e.lib.add(&pid, rows);
    e.play_at(&pid, 0);
    e.prefetch_next();
    assert_eq!(e.upcoming.len(), 1);
    let id = e.upcoming[0].task.id();
    e.prefetch_next();
    assert_eq!(e.upcoming[0].task.id(), id);
    for job in e.upcoming.drain(..) {
        job.task.abort();
    }
}

#[tokio::test]
async fn repeated_album_click_keeps_the_cold_opening() {
    check_repeated_album_click(false).await;
}

#[tokio::test]
async fn repeated_album_click_keeps_the_live_handoff() {
    check_repeated_album_click(true).await;
}

async fn check_repeated_album_click(live: bool) {
    use crate::server::{json_response, post_request};
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let router = crate::server::router(app.clone());
    let (mut cmd, old) = {
        let mut e = app.inner.lock();
        play_four(&mut e);
        let mut copy = track(10);
        copy["row_id"] = json!("copy");
        e.lib
            .save_broadcast("p", "Album", vec![track(10), track(11), copy, track(12)]);
        e.enqueue_manual(track(7));
        if live {
            e.playback.airtime_block(false);
        }
        (
            json!({"cmd":"pl_play","id":"p","instance":e.instance,"url":track(10)["url"],"row_id":null}),
            e.orders[0].id,
        )
    };
    let click = |cmd: &Value| json_response(&router, post_request("/api/cmd", cmd.clone()));
    assert_eq!(click(&cmd).await["ok"], true);
    let (id, ready, generation, token) = {
        let mut e = app.inner.lock();
        e.enqueue_manual(track(8));
        let item = if live {
            &e.selection.as_ref().unwrap().item
        } else {
            e.current.as_ref().unwrap()
        };
        (
            item.id,
            item.ready.clone(),
            e.generation,
            e.selection.as_ref().map(|s| s.token),
        )
    };
    let held = ready.get_or_init(std::future::pending);
    tokio::pin!(held);
    assert!(futures_util::poll!(&mut held).is_pending());
    assert_eq!(click(&cmd).await["ok"], true);
    {
        let mut e = app.inner.lock();
        assert_eq!(e.navigation_target(), Some(id));
        assert_eq!(e.generation, generation);
        assert_eq!(e.selection.as_ref().map(|s| s.token), token);
        if live {
            start_pending(&mut e);
        }
        assert!(Arc::ptr_eq(&e.current.as_ref().unwrap().ready, &ready));
        assert_eq!(e.deferred, HashSet::from([old]));
        let next = e.lookahead();
        assert_eq!(next[0].meta, track(8));
        assert_eq!(next[1].meta, track(11));
    }
    // A distinct occurrence still starts a new path. Once it is playing,
    // a deliberate replay also gets its own entry.
    cmd["row_id"] = json!("copy");
    assert_eq!(click(&cmd).await["ok"], true);
    let copy = {
        let mut e = app.inner.lock();
        let copy = e.current.as_ref().unwrap().id;
        assert_ne!(copy, id);
        assert_eq!(e.lookahead()[0].meta, track(12));
        e.playback.airtime_block(false);
        copy
    };
    assert_eq!(click(&cmd).await["ok"], true);
    let e = app.inner.lock();
    assert_ne!(e.selection.as_ref().unwrap().item.id, copy);
}

#[test]
fn another_album_opening_is_allowed_after_pause_seek_background_change_or_advance() {
    for case in ["pause", "seek", "background", "advance", "recover"] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let mut e = app.inner.lock();
        play_four(&mut e);
        let pid = e.lib.active.clone();
        e.play_at(&pid, 0);
        match case {
            "pause" => press(&mut e, "pause"),
            "seek" => {
                let cmd = json!({"cmd":"seek","eid":e.current.as_ref().unwrap().id,"instance":e.instance,"t":8});
                assert_eq!(e.command(&cmd), Some(json!({})));
            }
            "background" => {
                let other = e.lib.create("Other", false, "");
                e.select_background(&other);
            }
            "advance" => {
                e.finish(true);
                e.take_next();
            }
            _ => e.reconnecting = true,
        }
        let current = e.current.as_ref().unwrap().id;
        e.play_at(&pid, usize::from(case == "advance"));
        assert_ne!(e.current.as_ref().unwrap().id, current, "{case}");
        assert_eq!(e.lib.active, pid);
        assert_eq!(e.position, 0.);
        assert!(!e.paused);
    }
}

#[tokio::test]
async fn queueing_a_prepared_album_row_reuses_only_its_fresh_public_stream() {
    check_prepared_album_row("q_add").await;
}

#[tokio::test]
async fn selecting_another_album_reuses_only_its_fresh_public_stream() {
    check_prepared_album_row("pl_play").await;
}

async fn check_prepared_album_row(cmd: &str) {
    use crate::server::{json_response, post_request};
    let url = "https://www.youtube.com/watch?v=abcdef12345";
    let row = json!({"title":"Saved row","url":url,"duration":120});
    for case in [
        "expired",
        "route",
        "round-trip",
        "private",
        "different",
        "fresh",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = crate::server::router(app.clone());
        let (body, album_id, original, resolved) = {
            let mut e = app.inner.lock();
            let pid = e.lib.active.clone();
            e.lib.add(&pid, vec![track(1), row.clone()]);
            e.play_at(&pid, 0);
            e.prefetch_next();
            // The test runtime is single-threaded. Cancel before yielding and
            // substitute the completed lookup, without a ready local file.
            assert_eq!(e.upcoming.len(), 1);
            let album = &e.upcoming[0];
            album.task.abort();
            let checked =
                Instant::now() - Duration::from_secs(if case == "expired" { 61 } else { 1 });
            let stream = Arc::new(Track {
                initial: None,
                secondary: None,
                checked,
                meta: json!({"url":if case=="different" {"https://youtu.be/other123456"} else {"https://youtu.be/abcdef12345"},
                    "title":"Resolved title","repeatable":case!="private","duration":120}),
                site: "youtube.com".into(),
                audio: Stream {
                    url: "https://cdn.invalid/test".into(),
                    headers: String::new(),
                },
                video: None,
                proxy: if case == "route" {
                    "previous".into()
                } else {
                    String::new()
                },
            });
            assert!(album.item.ready.set(Ok(stream.clone())).is_ok());
            let id = album.item.id;
            let original = album.item.ready.clone();
            let pid = if cmd == "pl_play" {
                e.lib
                    .save_broadcast("other", "Other", vec![row.clone(), track(13)]);
                "other".to_string()
            } else {
                pid
            };
            if case == "round-trip" {
                e.proxy_changed_at = Some(Instant::now());
            }
            (
                json!({"cmd":cmd,"instance":e.instance,"id":pid,"url":url,"row_id":null}),
                id,
                original,
                stream,
            )
        };
        let response = json_response(&router, post_request("/api/cmd", body)).await;
        assert_eq!(response["ok"], true, "{response}");
        let mut e = app.inner.lock();
        if cmd == "pl_play" {
            let item = e.current.as_ref().unwrap();
            assert_eq!(item.playlist_id(), Some("other"));
            assert_ne!(item.id, album_id);
            assert_eq!(item.meta, row);
            assert_eq!(item.resume_at, 0.);
            assert!(!Arc::ptr_eq(&item.ready, &original));
            assert_eq!(
                item.track().is_some_and(|t| Arc::ptr_eq(t, &resolved)),
                case == "fresh",
                "{case}"
            );
            assert_eq!(e.lookahead()[0].meta, track(13));
            continue;
        }
        assert_eq!(e.orders.len(), 1);
        let queued = &e.orders[0];
        assert_eq!(queued.kind(), "manual");
        assert_ne!(queued.id, album_id);
        assert_eq!(queued.meta, row);
        assert!(!Arc::ptr_eq(&queued.ready, &original));
        let queue_id = queued.id;
        let copy = queued.track().cloned();
        e.prefetch_next();
        for job in &e.upcoming {
            job.task.abort();
        }
        assert_eq!(e.upcoming[0].item.id, queue_id);
        if case == "fresh" {
            assert!(
                copy.as_ref().is_some_and(|t| Arc::ptr_eq(t, &resolved)),
                "{case}"
            );
            assert!(
                e.upcoming[0]
                    .item
                    .track()
                    .is_some_and(|t| Arc::ptr_eq(t, &resolved))
            );
        } else {
            assert!(copy.is_none(), "{case}");
        }
    }
}

#[test]
fn adding_a_manual_song_during_an_album_switch_targets_the_new_context() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    e.s["orders_first"] = json!(false);
    e.enqueue_manual(track(7));
    let pid = e.lib.active.clone();
    e.playback.airtime_block(false);
    e.play_at(&pid, 0);
    e.enqueue_manual(track(8));
    assert!(e.skip_live());
    let viewer = enqueue(&mut e, 9);
    start_pending(&mut e);
    let next = e.lookahead();
    assert_eq!(next[0].id, viewer);
    assert_eq!(next[1].meta, track(8));
    assert_eq!(next[2].meta, track(3));
    assert!(e.deferred.contains(&e.orders.back().unwrap().id));
}

#[test]
fn late_manual_lookup_respects_the_committed_selection_through_rapid_next() {
    for succeeds in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let earlier = ManualAdd::new(&app.inner);
        {
            let mut e = app.inner.lock();
            play_four(&mut e);
            let pid = e.lib.active.clone();
            e.playback.airtime_block(false);
            e.play_at(&pid, 0);
        }
        let later = ManualAdd::new(&app.inner);
        let mut e = app.inner.lock();
        assert!(e.skip_live());
        assert_eq!(earlier.enqueue(&mut e, track(7)), json!({}));
        if succeeds {
            start_pending(&mut e);
        } else {
            e.fail_choice("offline");
        }
        assert_eq!(later.enqueue(&mut e, track(8)), json!({}));
        assert_eq!(e.lookahead()[0].meta, track(if succeeds { 8 } else { 7 }));
        assert_eq!(e.lookahead()[1].meta, track(if succeeds { 3 } else { 8 }));
        assert_eq!(e.deferred.contains(&earlier.0), succeeds);
        assert!(!e.deferred.contains(&later.0));
    }
}

#[test]
fn failed_album_start_before_a_viewer_stays_on_the_playlist_cursor() {
    for deleted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = App::new(dir.path());
        let mut e = app.inner.lock();
        play_four(&mut e);
        let pid = e.lib.create("B", false, "");
        e.lib.add(&pid, (10..=13).map(track).collect());
        e.s["orders_first"] = false.into();
        e.play_at(&pid, 1);
        let viewer = enqueue(&mut e, 9);
        assert!(!e.retry(1, &music::Issue::StartTimeout.into()));
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().id, viewer);
        if deleted {
            e.lib.delete(&pid);
            e.discard_stale_resume();
        }
        let expected = if deleted { 5 } else { 11 };
        assert_eq!(e.lookahead()[0].meta, track(expected));
        e.playback.airtime_block(false);
        assert!(e.skip_live());
        start_pending(&mut e);
        assert_eq!(e.current.as_ref().unwrap().meta, track(expected));
        assert_eq!(replies.try_recv().unwrap(), ("9".into(), false));
        e.finish(true);
        e.take_next();
        assert_eq!(
            e.current.as_ref().unwrap().meta,
            track(if deleted { 1 } else { 12 })
        );
        assert!(replies.try_recv().is_err());
    }
}

#[test]
fn viewer_interrupting_previous_returns_to_the_replay_before_the_album() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let mut e = app.inner.lock();
    play_four(&mut e);
    press(&mut e, "back");
    e.position = 28.;
    e.s["orders_first"] = true.into();
    let viewer = enqueue(&mut e, 9);
    assert!(e.play_now(viewer));
    e.current.as_mut().unwrap().heard = 35.;
    e.finish(true);
    assert_eq!(replies.try_recv().unwrap(), ("9".into(), true));
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().meta, track(3));
    assert_eq!(e.position, 28.);
    e.finish(true);
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().meta, track(4));
    assert!(replies.try_recv().is_err());
}

#[test]
fn selecting_another_background_cancels_the_old_album_but_keeps_live_audio() {
    for prompt in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let mut e = app.inner.lock();
        play_four(&mut e);
        let b = e.lib.create("B", false, "");
        e.lib.add(
            &b,
            vec![json!({"url":"https://youtu.be/abcdef12345","title":"B"})],
        );
        let c = e.lib.create("C", false, "");
        e.lib.add(&c, vec![track(7)]);
        e.playback.airtime_block(false);
        e.play_at(&b, 0);
        assert!(e.selection.is_some());
        if prompt {
            assert!(e.challenge_selection(&music::YoutubeVerification.into()));
        }
        e.select_background(&c);
        e.discard_stale_resume();
        assert!(e.selection.is_none() && e.youtube_prompt.is_none());
        assert_eq!(e.current.as_ref().unwrap().meta, track(4));
        assert_eq!(e.lookahead()[0].meta, track(7));
    }
}

#[tokio::test]
async fn dock_next_and_signin_skip_follow_the_same_held_album_after_output_stalls() {
    use crate::server::{json_response, post_request};
    for dialog in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = crate::server::router(app.clone());
        let (request, old, pid, manual) = {
            let mut e = app.inner.lock();
            play_four(&mut e);
            e.enqueue_manual(track(7));
            let pid = e.lib.create("Other", false, "");
            e.lib.add(
                &pid,
                vec![
                    json!({"url":"https://youtu.be/abcdef12345"}),
                    track(12),
                    track(13),
                ],
            );
            // A previously live choice stays in the dialog while the old
            // device runs out of PCM. No verification or tools are started.
            let chosen = e.playlist_entry(&pid, 0).unwrap();
            let selected_at = e.next_id;
            e.arm(Mode::Playlist { selected_at }, chosen);
            assert!(e.challenge_selection(&music::YoutubeVerification.into()));
            assert!(!e.playback.live());
            let old = e.current.as_ref().unwrap().id;
            let challenge = e.snapshot()["youtube_prompt"].clone();
            let request = if dialog {
                post_request(
                    "/api/youtube",
                    json!({"instance":e.instance,"action":"skip","prompt":challenge["id"],"eid":challenge["eid"]}),
                )
            } else {
                post_request(
                    "/api/cmd",
                    json!({"instance":e.instance,"cmd":"skip","eid":old}),
                )
            };
            (request, old, pid, e.orders[0].id)
        };
        let response = json_response(&router, request).await;
        assert_eq!(response["ok"], true);
        let mut e = app.inner.lock();
        assert_eq!(e.snapshot()["now"]["eid"], old);
        assert!(e.youtube_prompt.is_none());
        assert_eq!(e.snapshot()["pending"]["url"], track(12)["url"]);
        start_pending(&mut e);
        assert_eq!(e.lib.active, pid);
        assert_eq!(e.current.as_ref().unwrap().meta, track(12));
        assert_eq!(e.lookahead()[0].meta, track(13));
        assert!(e.deferred.contains(&manual));
    }
}
