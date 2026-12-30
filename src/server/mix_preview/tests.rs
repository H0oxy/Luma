use super::*;
mod panel;
use crate::{App, server::command};
use axum::extract::State;

fn setup(dir: &std::path::Path, host: &str) -> (Server, Value) {
    let (app, _) = App::new(dir);
    let req = {
        let mut e = app.inner.lock();
        e.s["music_sites"] = json!(["127.0.0.1"]);
        let pid = e.lib.active.clone();
        let rows: Vec<_> = (0..3)
            .map(|i| {
                json!({
                    "title":format!("Song {i}"), "url":format!("http://{host}/{i}.wav"),
                    "duration":16, "mix_outro":0, "mix_intro":0,
                })
            })
            .collect();
        let req = json!({
            "cmd":"mix_preview","pid":pid,"instance":e.instance,
            "from":rows[0]["url"],"to":rows[1]["url"],"index":0,"auto":true
        });
        e.lib.add(&pid, rows.clone());
        e.lib.apply_mix(&pid, rows, vec![0, 1, 2], None, false);
        req
    };
    (Server::new(app), req)
}

#[test]
fn a_warmed_preview_follows_the_current_verified_interval() {
    let pair = Pair {
        rows: [json!({"url":"a"}), json!({"url":"b"})],
        settings: json!({"normalize":true}),
        intro: 0.,
        outro: 0.,
    };
    let mut reversed = pair.clone();
    reversed.rows.reverse();
    for play in [false, true] {
        for (saved, current) in [(None, Some(4)), (Some(4), Some(5)), (Some(4), None)] {
            assert_eq!(reuse(&pair, &pair, saved, current, play), Reuse::Expired);
        }
        for revision in [None, Some(4)] {
            assert_eq!(
                reuse(&pair, &pair, revision, revision, play),
                if play { Reuse::Play } else { Reuse::Display }
            );
        }
        assert_eq!(
            reuse(&pair, &reversed, Some(4), None, play),
            Reuse::OtherPair
        );
    }
}

#[tokio::test]
async fn profile_edges_refresh_the_graph_and_click_key_without_editing_the_playlist() {
    let dir = tempfile::tempdir().unwrap();
    let (server, request) = setup(dir.path(), "127.0.0.1");
    let e = server.app.inner.lock();
    let old = Pair::select(&e, &request).unwrap();
    let rev = e.lib.rev;
    assert_eq!((old.hints().outro, old.hints().intro), (0., 0.));
    e.seed_test_profile(&json!({
        "url":request["from"], "duration":16, "mix_outro":0.7, "mix_intro":2.4,
    }));
    e.seed_test_profile(&json!({
        "url":request["to"], "duration":60, "mix_intro":1.2,
    }));
    let first = Pair::select(&e, &request).unwrap();
    assert_eq!((first.hints().outro, first.hints().intro), (0.7, 0.));
    e.seed_test_profile(&json!({
        "url":request["to"], "duration":16, "mix_intro":1.2, "mix_outro":3.1,
    }));
    let current = Pair::select(&e, &request).unwrap();
    assert_eq!((current.hints().outro, current.hints().intro), (0.7, 1.2));
    assert_eq!(current.rows, old.rows);
    assert_eq!(e.lib.rev, rev);
    for play in [false, true] {
        for (before, after) in [(&old, &first), (&first, &current)] {
            assert_eq!(reuse(before, after, None, None, play), Reuse::OtherPair);
        }
    }
    let mut row = current.rows[1].clone();
    row["mix_intro"] = json!(2.5);
    assert_eq!(e.playlist_edge_hint(&row, true), 2.5);
    row["mix_intro"] = json!(25.);
    assert_eq!(e.playlist_edge_hint(&row, true), 1.2);
}

#[tokio::test]
async fn only_current_adjacent_smart_mix_rows_are_eligible() {
    let dir = tempfile::tempdir().unwrap();
    let (server, request) = setup(dir.path(), "127.0.0.1");
    let reply = command(State(server.clone()), Json(request.clone()))
        .await
        .unwrap()
        .0;
    assert_eq!(reply, json!({"ok":false,"pending":true}));
    let mut wrap = request.clone();
    wrap["index"] = json!(2);
    wrap["from"] = json!("http://127.0.0.1/2.wav");
    wrap["to"] = request["from"].clone();
    assert_eq!(show(&server, &wrap).await.0, reply);
    for (field, invalid) in [
        ("index", json!(u64::MAX)),
        ("index", json!(-1)),
        ("instance", Value::Null),
        ("pid", json!("missing")),
        ("from", json!("http://127.0.0.1/forged.wav")),
        ("to", wrap["from"].clone()),
    ] {
        let mut stale = request.clone();
        stale[field] = invalid;
        let denied = show(&server, &stale).await.0;
        assert_eq!(denied["ok"], false);
        assert!(denied["error"].is_string());
    }
    let mut manual = request.clone();
    manual["auto"] = false.into();
    let _occupied = server.preview_slot.acquire().await.unwrap();
    assert_eq!(show(&server, &manual).await.0["busy"], true);
    server.app.inner.lock().s["blacklist"] = json!([request["to"]]);
    assert!(show(&server, &request).await.0["error"].is_string());
    {
        let mut e = server.app.inner.lock();
        e.s["blacklist"] = json!([]);
        e.harmonic_off(text(&request["pid"]));
    }
    assert!(show(&server, &request).await.0["error"].is_string());
}

fn tone(hz: f32) -> Vec<u8> {
    recording(hz, 16)
}

fn recording(hz: f32, seconds: u32) -> Vec<u8> {
    let frames = 8000u32 * seconds;
    let mut v = b"RIFF".to_vec();
    v.extend((36 + 2 * frames).to_le_bytes());
    v.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    v.extend(8000u32.to_le_bytes());
    v.extend(16000u32.to_le_bytes());
    v.extend(b"\x02\0\x10\0data");
    v.extend((frames * 2).to_le_bytes());
    for i in 0..frames {
        let phase = std::f32::consts::TAU * hz * (i % 8000) as f32 / 8000.;
        v.extend(((phase.sin() * 6000.) as i16).to_le_bytes());
    }
    v
}

#[tokio::test]
#[ignore = "Uses bundled FFmpeg and two synthetic recordings on loopback."]
async fn graphs_are_read_only_and_an_explicit_click_consumes_the_warmed_pair() {
    use axum::{Router, routing::get};
    let files = Router::new()
        .route("/0.wav", get(async || tone(440.)))
        .route("/1.wav", get(async || tone(660.)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (server, mut req) = setup(dir.path(), &listener.local_addr().unwrap().to_string());
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let (cache, rev) = {
        let e = server.app.inner.lock();
        (e.cache.clone(), e.lib.rev)
    };
    req["auto"] = false.into();
    let manual = show(&server, &req).await.0;
    assert_eq!(manual["ok"], true, "{}", manual["error"]);
    assert!(manual.get("audio").is_none());
    assert_eq!(
        manual["preview"]["waveform"][0].as_array().unwrap().len(),
        640
    );
    server.previews.last.lock().take();
    assert!(manual["preview"]["seconds"].as_f64().unwrap() > 0.);
    for field in ["from", "to"] {
        let url = text(&req[field]);
        let key = store::url_key(url);
        let track = music::direct::probe(url, "").await.unwrap();
        cache.fetch(key.clone(), Arc::new(track), 16., false);
        tokio::time::timeout(Duration::from_secs(8), cache.wait_for_file(&key))
            .await
            .unwrap();
    }
    serving.abort();
    req["auto"] = true.into();
    let now = std::time::Instant::now();
    let auto = show(&server, &req).await.0;
    eprintln!("cold graph {:?}", now.elapsed());
    assert_eq!(auto["ok"], true, "{}", auto["error"]);
    assert_eq!(auto["preview"]["seconds"], manual["preview"]["seconds"]);
    {
        let e = server.app.inner.lock();
        assert_eq!(e.lib.rev, rev);
        assert_eq!(e.lib.get(text(&req["pid"])).unwrap().pos, 0);
        assert!(e.queued_keys().is_empty());
    }
    req["cmd"] = "play_transition".into();
    let now = std::time::Instant::now();
    let played = command(State(server.clone()), Json(req.clone()))
        .await
        .unwrap()
        .0;
    eprintln!("warm click {:?}", now.elapsed());
    assert_eq!(played["ok"], true, "{}", played["error"]);
    assert_eq!(played["preview"], auto["preview"]);
    {
        let mut e = server.app.inner.lock();
        assert_eq!(
            e.current_track(played["eid"].as_u64().unwrap()).unwrap()["url"],
            req["from"]
        );
        assert_eq!(e.lib.get(text(&req["pid"])).unwrap().pos, 1);
        assert!(server.previews.last.lock().is_none());
        e.s["orders_first"] = true.into();
        e.s["widget_theme"] = json!("deck");
        let thumb = "https://example.test/manual.jpg";
        let manual = json!({"title":"M","url":text(&req["from"]).replace("0.wav","manual.wav"),"duration":120,"thumbnail":thumb});
        assert!(e.enqueue_manual(manual)["error"].is_null());
        let pair = json!([{"request":false,"thumbnail":""},{"request":false,"thumbnail":thumb}]);
        assert_eq!(e.active_transition(true)["title_in"], "Song 1");
        assert_eq!(e.widget_snapshot()["poster_cards"], pair);
        e.command(&json!({"cmd":"pause"}));
        let prior = e.active_transition(true);
        assert_eq!(prior["title_in"], "Song 1");
        let url = text(&req["from"]).replace("0.wav", "request.wav");
        let request = json!({"title":"R","url":url,"duration":120});
        e.received("r", "Viewer", &url);
        e.commit_order("r".into(), url, Ok((request, None)));
        assert_eq!(e.order_count(), 1);
        let after = e.active_transition(true);
        assert_eq!(e.snapshot()["paused"], true);
        assert_eq!(after["title_in"], "R");
        assert_ne!(after["key"], prior["key"]);
        assert!(after.get("preview").is_none());
        assert_eq!(e.widget_snapshot()["poster_cards"][0]["request"], true);
        assert_eq!(e.widget_snapshot()["poster_cards"][1]["thumbnail"], thumb);
        assert!(e.pending_answers().is_empty());
        e.external_status("r", false);
        assert_eq!(e.active_transition(true)["title_in"], "Song 1");
        assert_eq!(e.widget_snapshot()["poster_cards"], pair);
        assert_eq!(e.snapshot()["personal_queue"][0]["title"], "M");
        assert_eq!(e.lib.get(text(&req["pid"])).unwrap().pos, 1);
    }
    // This click opens the two local files again. M predates the click,
    // L is added by the user during it and must follow the selected pair.
    let hold = server.previews.manual.acquire().await.unwrap();
    let pending = show(&server, &req);
    tokio::pin!(pending);
    assert!(futures_util::poll!(&mut pending).is_pending());
    let added =
        json!({"title":"L","url":text(&req["from"]).replace("0.wav","later.wav"),"duration":120});
    assert!(server.app.inner.lock().enqueue_manual(added)["error"].is_null());
    drop(hold);
    let result = pending.await.0;
    assert_eq!(result["ok"], true, "{result}");
    {
        let mut e = server.app.inner.lock();
        assert_eq!(e.active_transition(true)["title_in"], "Song 1");
        let queue = &e.snapshot()["personal_queue"];
        assert_eq!(queue[0]["title"], "L");
        assert_ne!(queue[0]["deferred"], true);
        assert_eq!(queue[1]["title"], "M");
        assert_eq!(queue[1]["deferred"], true);
        let next = json!({"cmd":"skip","instance":e.instance,"eid":result["eid"]});
        assert_eq!(e.command(&next), Some(json!({})));
        assert_eq!(e.snapshot()["now"]["url"], req["to"]);
        assert_eq!(e.active_transition(true)["title_in"], "L");
    }
    let final_click = show(&server, &req).await.0;
    assert_eq!(final_click["ok"], true, "{final_click}");
    server.app.inner.lock().check_auto_resume_at_eof();
}

#[tokio::test]
#[ignore = "Muted main output, bundled FFmpeg and loopback recordings"]
async fn auto_on_main_output_hands_off_and_continues_beyond_the_graph() {
    use axum::{Router, routing::get};
    let files = Router::new()
        .route("/0.wav", get(async || tone(440.)))
        .route("/1.wav", get(async || recording(660., 46)))
        .route("/2.wav", get(async || tone(880.)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (server, mut req) = setup(dir.path(), &listener.local_addr().unwrap().to_string());
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    req["cmd"] = "play_transition".into();
    req["auto"] = false.into();
    let inner = server.app.inner.clone();
    {
        let mut e = inner.lock();
        e.s["volume_self"] = json!(0.);
        e.s["volume_stream"] = json!(0.);
        e.s["crossfade_seconds"] = json!(0);
        e.s["switch_fade_ms"] = json!(0);
        let pid = text(&req["pid"]);
        let mut rows = e.lib.get(pid).unwrap().tracks.to_vec();
        rows[1]["duration"] = json!(46);
        e.lib.apply_mix(pid, rows, vec![0, 1, 2], None, false);
        e.command(&json!({"cmd":"pl_play","id":pid,"index":2}));
    }
    let worker = tokio::spawn(crate::engine::run(inner.clone()));
    tokio::time::timeout(Duration::from_secs(8), async {
        while inner.lock().snapshot()["now"]["playing"] != true {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    let now = std::time::Instant::now();
    let result = show(&server, &req).await.0;
    assert_eq!(result["ok"], true, "{}", result["error"]);
    let mut heard_a = false;
    let mut heard_b = false;
    let mut after = false;
    let mut heard_c = false;
    while now.elapsed() < Duration::from_secs(65) {
        let state = inner.lock().snapshot();
        let track = &state["now"];
        let elapsed = track["elapsed"].as_f64().unwrap_or_default();
        if track["playing"] == true {
            if track["url"] == req["from"] && !heard_a {
                heard_a = true;
                eprintln!("cold click to A {:?}, source {elapsed:.3}s", now.elapsed());
                assert!(elapsed > 5.);
                tokio::time::sleep(Duration::from_millis(300)).await;
                let before = inner.lock().snapshot()["now"]["elapsed"].as_f64().unwrap();
                inner.lock().command(&json!({"cmd":"pause"}));
                assert_eq!(inner.lock().snapshot()["paused"], true);
                tokio::time::timeout(Duration::from_secs(2), async {
                    while inner.lock().meter().pausing() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .unwrap();
                let at = inner.lock().snapshot()["now"]["elapsed"].clone();
                assert!((at.as_f64().unwrap() - before - 0.1).abs() < 0.04);
                tokio::time::sleep(Duration::from_millis(180)).await;
                assert_eq!(inner.lock().snapshot()["now"]["elapsed"], at);
                inner.lock().command(&json!({"cmd":"pause"}));
            }
            if track["url"] == req["to"] {
                if !heard_b {
                    eprintln!("A -> B {:?}, source {elapsed:.3}s", now.elapsed());
                    assert_eq!(state["transition_rev"], 1);
                    heard_b = true;
                }
                after |= elapsed > 42.;
            }
            if text(&track["url"]).ends_with("/2.wav") {
                eprintln!("B -> C {:?}", now.elapsed());
                heard_c = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    worker.abort();
    serving.abort();
    assert!(
        heard_a && heard_b && after && heard_c,
        "A={heard_a} B={heard_b} after={after} C={heard_c}"
    );
}

#[tokio::test]
async fn superseded_click_cannot_replace_a_newer_selection() {
    for cause in ["play", "route", "remove", "background"] {
        let dir = tempfile::tempdir().unwrap();
        let (server, mut req) = setup(dir.path(), "127.0.0.1");
        req["cmd"] = "play_transition".into();
        let hold = server.previews.manual.acquire().await.unwrap();
        let inner = server.app.inner.clone();
        let pending = show(&server, &req);
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        if cause == "background" {
            let other = inner.lock().lib.create("Other", false, "");
            let cmd = json!({"cmd":"pl_select","instance":req["instance"],"id":other});
            let reply = command(State(server.clone()), Json(cmd)).await.unwrap().0;
            assert_eq!(reply["ok"], true);
        } else {
            let mut e = inner.lock();
            assert_eq!(e.snapshot()["paused"], true);
            match cause {
                "play" => {
                    e.command(&json!({"cmd":"pl_play","index":2}));
                }
                "route" => {
                    e.s["music_proxy"] = json!("http://127.0.0.1:8080");
                    e.refresh_route();
                }
                _ => {
                    e.lib
                        .remove_row(text(&req["pid"]), text(&req["to"]), &req["to_row"]);
                    e.wake();
                }
            }
        }
        // No synthetic click notification or release of the manual slot.
        let reply = tokio::time::timeout(Duration::from_secs(1), pending)
            .await
            .unwrap()
            .0;
        assert_eq!(reply["cancelled"], true, "{cause}: {reply}");
        drop(hold);
        if cause == "play" {
            assert!(text(&inner.lock().snapshot()["now"]["url"]).ends_with("/2.wav"));
        }
    }
}

#[tokio::test]
async fn a_repeat_has_no_audition_and_does_not_pause_playback() {
    let dir = tempfile::tempdir().unwrap();
    let (server, mut req) = setup(dir.path(), "127.0.0.1");
    let before = {
        let mut e = server.app.inner.lock();
        let p = e.lib.import_list(text(&req["pid"])).unwrap();
        let rows = Arc::make_mut(&mut p.tracks);
        req["from_row"] = json!("left");
        req["to_row"] = json!("right");
        req["to"] = req["from"].clone();
        rows[0]["row_id"] = req["from_row"].clone();
        rows[1]["row_id"] = req["to_row"].clone();
        rows[1]["url"] = req["to"].clone();
        e.snapshot()["paused"].clone()
    };
    for cmd in ["mix_preview", "play_transition"] {
        req["cmd"] = json!(cmd);
        let reply = show(&server, &req).await.0;
        assert!(
            reply["error"].is_string() && reply["preview"].is_null(),
            "{reply}"
        );
        assert_eq!(server.app.inner.lock().snapshot()["paused"], before);
    }
}

#[tokio::test]
async fn preview_and_click_reject_stale_occurrences_on_either_side() {
    let dir = tempfile::tempdir().unwrap();
    let (server, mut req) = setup(dir.path(), "127.0.0.1");
    {
        let mut e = server.app.inner.lock();
        let p = e.lib.import_list(req["pid"].as_str().unwrap()).unwrap();
        let rows = Arc::make_mut(&mut p.tracks);
        rows[0]["row_id"] = json!("left");
        rows[1]["row_id"] = json!("right");
    }
    req["from_row"] = json!("left");
    req["to_row"] = json!("right");
    assert_eq!(
        command(State(server.clone()), Json(req.clone()))
            .await
            .unwrap()
            .0["pending"],
        true
    );
    for cmd in ["mix_preview", "play_transition"] {
        for field in ["from_row", "to_row"] {
            let mut stale = req.clone();
            stale["cmd"] = json!(cmd);
            stale[field] = json!("removed");
            let reply = command(State(server.clone()), Json(stale)).await.unwrap().0;
            assert!(reply["error"].is_string(), "{reply}");
        }
    }
}
