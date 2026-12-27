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
