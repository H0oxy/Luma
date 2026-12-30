use super::*;

#[test]
fn an_interrupted_order_never_returns_a_partial_permutation() {
    let rows: Vec<_> = (0..48)
        .map(|i| {
            json!({
                "url":format!("https://example.invalid/{i}"),
                "mix_bpm":90+(i*29)%72, "mix_key":"8A", "mix_intro":0.0
            })
        })
        .collect();
    let data: Vec<_> = rows
        .iter()
        .map(|row| Profile::stored(row).unwrap())
        .collect();
    let keys = store::track_keys(&rows);
    // Stop during the first pass, then during local refinement.
    for at in [12, 87] {
        let calls = std::cell::Cell::new(0);
        let result = arrange_prefix(&rows, &data, &keys, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= at
        });
        assert!(result.is_none());
        assert!(calls.get() >= at);
    }
    let (_, mut order) = arrange_prefix(&rows, &data, &keys, &|| false).unwrap();
    order.sort_unstable();
    assert_eq!(order, (0..rows.len()).collect::<Vec<_>>());
}

#[tokio::test]
#[ignore = "Measure cancellation at a fixed point in a local numeric ranking"]
async fn cancelled_album_rank_releases_the_next_click() {
    let Some(path) = std::env::var_os("LUMA_MIX_SEQUENCE") else {
        return;
    };
    let seed: Vec<(Profile, Option<u32>)> =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(seed.len(), 60);
    for observe in [false, true, true, false, false, true] {
        let profiles: Vec<_> = seed.iter().cycle().take(500).map(|p| p.0).collect();
        let rows: Vec<_> = (0..profiles.len())
            .map(|i| json!({"url":format!("https://example.invalid/{i}")}))
            .collect();
        let keys = store::track_keys(&rows);
        let start = Arc::new(tokio::sync::Notify::new());
        let reached = start.clone();
        let (release, wait) = std::sync::mpsc::channel();
        let (report, result) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(parallel::rank(move |stop| {
            let calls = std::cell::Cell::new(0);
            let ordered = arrange_prefix(&rows, &profiles, &keys, &|| {
                calls.set(calls.get() + 1);
                if calls.get() == 12 {
                    reached.notify_one();
                    wait.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                stop() && observe
            });
            report.send((calls.get(), ordered.is_some())).unwrap();
        }));
        tokio::time::timeout(Duration::from_secs(5), start.notified())
            .await
            .unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        let mut next = Box::pin(parallel::rank(|_| Instant::now()));
        assert!(futures_util::poll!(&mut next).is_pending());
        let resume = Instant::now();
        release.send(()).unwrap();
        let delay = next.await.unwrap() - resume;
        let (checks, complete) = result.await.unwrap();
        eprintln!(
            "CANCEL observe={observe} checks={checks} next_ms={:.4} complete={complete}",
            delay.as_secs_f64() * 1000.
        );
        assert_ne!(complete, observe);
    }
}

// No URLs are resolved. Build an isolated profile for each cold click.
// Wakeups are observed with a short poll so the measurement includes persistence.
#[tokio::test]
#[ignore = "Local Smart mix performance fixture"]
async fn album_startup_local_fixture() {
    for count in [10usize, 100, 500] {
        for run in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let (app, _) = crate::App::new(dir.path());
            let inner = &app.inner;
            let pid = {
                let mut e = inner.lock();
                let pid = e.lib.active.clone();
                let rows = (0..count).map(|i|json!({
                    "title":format!("Song {i}"), "url":format!("https://example.invalid/{i}"),
                    "artist":format!("Artist {}",(i*7)%19),"duration":180,
                    "mix_bpm":88+(i*29+run*7)%72, "mix_key":format!("{}A",1+(i*5)%12),
                    "mix_intro":((i*3)%17) as f64/10., "mix_outro":((i*7)%19) as f64/10.
                })).collect();
                e.lib.add(&pid, rows);
                e.s["crossfade_seconds"] = json!(5);
                pid
            };
            Library::flush_pending(inner).await;
            let t = Instant::now();
            let reply = Engine::harmonic_enable(inner, &pid).await;
            let ack = t.elapsed();
            assert_eq!(reply["state"], "running");
            timeout(Duration::from_secs(30), async {
                while inner.lock().harmonic_status()["state"] == "running" {
                    sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
            let ready = t.elapsed();
            let mut e = inner.lock();
            assert_eq!(e.harmonic_status()["state"], "done");
            assert_eq!(e.harmonic_status()["analyzed"], count);
            let name = e.lib.get(&pid).unwrap().tracks[count / 2]["url"].clone();
            let instance = e.instance;
            let reply = e
                .command(&json!({"cmd":"pl_play","id":pid,"url":name,"instance":instance}))
                .unwrap();
            assert!(reply["error"].is_null());
            let start = Instant::now();
            let upcoming = e.lookahead();
            e.prepare_endings(&upcoming);
            let scheduled = start.elapsed();
            assert_eq!(
                upcoming[0].meta,
                e.lib.get(&pid).unwrap().tracks[count / 2 + 1]
            );
            assert!(upcoming.len() <= 5);
            eprintln!(
                "album n={count} run={run} ack_us={} published_us={} schedule_us={}",
                ack.as_micros(),
                ready.as_micros(),
                scheduled.as_micros()
            );
        }
    }
}

#[tokio::test]
#[ignore = "Local Smart mix prefix timing and allocation fixture"]
async fn limited_album_startup_local_fixture() {
    for size in [500, 5000] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let inner = &app.inner;
        let pid = inner.lock().lib.active.clone();
        let rows: Vec<_> = (0..size)
            .map(|i| {
                json!({
                    "title":format!("Song {i}"), "url":format!("https://example.invalid/{i}"),
                    "duration":180, "mix_bpm":88+(i*29)%72, "mix_intro":0., "mix_outro":0.
                })
            })
            .collect();
        assert_eq!(inner.lock().lib.add(&pid, rows.clone()), size);
        for run in 0..5 {
            Library::flush_pending(inner).await;
            let t = Instant::now();
            let reply = Engine::harmonic_enable_scope(
                inner,
                &pid,
                "10",
                Some(10),
                None,
                MixSources::Allowed,
                false,
            )
            .await;
            let ack = t.elapsed();
            assert_eq!(reply["state"], "running");
            timeout(Duration::from_secs(10), async {
                while inner.lock().harmonic_status()["state"] == "running" {
                    sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
            let ready = t.elapsed();
            let mut e = inner.lock();
            assert_eq!(e.harmonic_status()["state"], "done");
            assert_eq!(e.harmonic.analyzed, 10);
            assert_eq!(e.lib.get(&pid).unwrap().tracks[10..], rows[10..]);
            eprintln!(
                "prefix size={size} run={run} ack_us={} published_us={} profile_bytes={}",
                ack.as_micros(),
                ready.as_micros(),
                e.harmonic.measurements.capacity() * std::mem::size_of::<Profile>()
            );
            e.harmonic_off(&pid);
            let restored = &e.lib.get(&pid).unwrap().tracks;
            assert!(
                restored
                    .iter()
                    .zip(&rows)
                    .all(|(a, b)| a["url"] == b["url"])
            );
        }
    }
}

#[tokio::test]
#[ignore = "Cold playlist without network access"]
async fn cold_album_plan_fixture() {
    for count in [10usize, 100, 500] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let inner = &app.inner;
        let pid = {
            let mut e = inner.lock();
            e.s["music_sites"] = json!([]);
            let pid = e.lib.active.clone();
            let rows = (0..count)
                .map(|i| json!({"url":format!("https://youtu.be/{i:011}"),"duration":120}))
                .collect();
            e.lib.add(&pid, rows);
            pid
        };
        Library::flush_pending(inner).await;
        let t = Instant::now();
        let plan = Engine::harmonic_plan(inner, &pid, "all", MixSources::Allowed).await;
        let planned = t.elapsed();
        assert_eq!(plan["total"], count);
        assert_eq!(plan["new_scans"], 0);
        assert_eq!(plan["deferred"], count);
        let start = Instant::now();
        Engine::harmonic_enable(inner, &pid).await;
        timeout(Duration::from_secs(10), async {
            while inner.lock().harmonic_status()["state"] == "running" {
                sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        let status = inner.lock().harmonic_status();
        assert_eq!(status["state"], "done");
        assert_eq!(status["processed"], count);
        assert_eq!(status["analyzed"], 0);
        eprintln!(
            "cold n={count} estimate={planned:?} published={:?} scans=0",
            start.elapsed()
        );
    }
}

#[test]
fn artist_ties_keep_every_acoustic_edge_and_never_repeat_an_occurrence() {
    let tracks: Vec<_> = ["A", "A", "B", "B", "C", "C"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| json!({"artist":name,"row_id":i}))
        .collect();
    let mut profiles = vec![
        Profile {
            bpm: Some(120),
            intro: Some(0),
            outro: Some(0),
            ..Default::default()
        };
        6
    ];
    let (mixed, mut order) = arrange(&tracks, &profiles).unwrap();
    assert_eq!(order[0], 0);
    assert!(mixed.windows(2).all(|p| p[0]["artist"] != p[1]["artist"]));
    order.sort_unstable();
    assert_eq!(order, [0, 1, 2, 3, 4, 5]);
    profiles[2].bpm = Some(190);
    let (_, order) = arrange(&tracks[..3], &profiles[..3]).unwrap();
    assert_eq!(order, [0, 1, 2]);
}

#[test]
fn an_import_can_separate_repeated_recordings_even_across_the_loop_boundary() {
    let rows = |names: &str| {
        names
            .chars()
            .enumerate()
            .map(|(i, name)| json!({"url":name.to_string(),"row_id":i.to_string()}))
            .collect::<Vec<_>>()
    };
    let profile = Profile {
        bpm: Some(120),
        intro: Some(0),
        outro: Some(0),
        ..Profile::default()
    };
    for (names, expected) in [
        ("AABC", [0, 2, 1, 3]),
        ("ABCA", [0, 1, 3, 2]),
        ("AABB", [0, 2, 1, 3]),
        ("AAAA", [0, 1, 2, 3]),
    ] {
        let input = rows(names);
        let (mixed, slots) = arrange(&input, &[profile; 4]).unwrap();
        assert_eq!(slots, expected);
        for (row, slot) in mixed.iter().zip(slots) {
            assert_eq!(row["row_id"], input[slot]["row_id"]);
        }
    }
    // Adjacent ends of an analysis prefix do not meet during playback.
    let list = rows("ABCAD");
    let mut measurements = [profile; 5];
    assert_eq!(
        arrange_prefix(
            &list,
            &measurements,
            &store::track_keys(&list[..4]),
            &|| false
        )
        .unwrap()
        .1,
        [0, 1, 2, 3, 4]
    );
    measurements[4] = Profile::default();
    assert_eq!(arrange(&list, &measurements).unwrap().1, [0, 1, 2, 3, 4]);
}

#[test]
fn short_mix_keeps_the_first_unmeasured_neighbor_out_of_a_repeat() {
    let list: Vec<_> = ["P", "A", "B", "A"].into_iter().enumerate()
        .map(|(i,name)| json!({"url":name,"row_id":i.to_string(),"artist":if i==2 {"Blue"}else{"Amber"}}))
        .collect();
    let profile = Profile::stored(&annotated_album()[0]).unwrap();
    let mut measurements = [profile; 4];
    // Artist separation must not put A immediately before the untouched A.
    assert_eq!(
        arrange_prefix(
            &list,
            &measurements,
            &store::track_keys(&list[..3]),
            &|| false
        )
        .unwrap()
        .1,
        [0, 1, 2, 3]
    );
    measurements[3] = Profile::default();
    assert_eq!(arrange(&list, &measurements).unwrap().1, [0, 1, 2, 3]);
    // Moving an unknown row to the end can itself expose an adjacent copy.
    let rows = [&list[1], &list[0], &list[3], &list[2]].map(Clone::clone);
    measurements.swap(1, 3);
    let (mixed, _) = arrange(&rows, &measurements).unwrap();
    assert!(mixed.windows(2).all(|p| p[0]["url"] != p[1]["url"]));
    assert_ne!(mixed.first().unwrap()["url"], mixed.last().unwrap()["url"]);
}

async fn local_mix_source() -> (
    String,
    Arc<std::sync::atomic::AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    use axum::{Router, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    let hits = Arc::new(AtomicUsize::new(0));
    let requests = hits.clone();
    let service = Router::new().route(
        "/silent.wav",
        get(move || {
            requests.fetch_add(1, Relaxed);
            async { wav(&[0; 32000]) }
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/silent.wav", socket.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(socket, service).await.unwrap() });
    (url, hits, server)
}

#[tokio::test]
async fn a_changed_mix_prefix_requires_a_new_link_estimate() {
    use crate::server::{json_response, post_request};
    use std::sync::atomic::Ordering::Relaxed;

    let (url, hits, server) = local_mix_source().await;
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let router = crate::server::router(app.clone());
    let pid = "edited";
    let instance = {
        let mut e = app.inner.lock();
        e.s["music_sites"] = json!(["127.0.0.1"]);
        e.lib.save_broadcast(
            pid,
            "Edited",
            vec![
                json!({"url":"https://example.invalid/a","mix_bpm":120,"mix_intro":0}),
                json!({"url":"https://example.invalid/b","mix_bpm":125,"mix_intro":0}),
                json!({"url":format!("{url}?old")}),
                json!({"url":url}),
            ],
        );
        e.instance
    };
    let request = |body| json_response(&router, post_request("/api/cmd", body));
    let mut body =
        json!({"cmd":"harmonic_plan","pid":pid,"instance":instance,"scope":"3","scan_links":true});
    let estimate = request(body.clone()).await;
    assert_eq!(estimate["link_scans"], 1, "{estimate}");
    assert!(estimate["link_plan"].is_string());
    assert_eq!(estimate["library_rev"], app.inner.lock().lib.rev);
    // Another dock moves the fourth track into the selected three.
    app.inner.lock().lib.move_track(pid, 3, 2, "");
    body["cmd"] = json!("harmonic_start");
    body["expected_total"] = estimate["total"].clone();
    body["link_plan"] = estimate["link_plan"].clone();
    let stale = request(body.clone()).await;
    if stale["state"] == "running" {
        finished(&app.inner).await;
    }
    assert_eq!(hits.load(Relaxed), 0, "{stale}");
    assert_eq!(stale["plan_changed"], true, "{stale}");

    // Restoring the prefix is enough. A new playhead and a longer tail are harmless.
    {
        let mut e = app.inner.lock();
        e.lib.move_track(pid, 2, 3, "");
        e.lib.set_pos(pid, 1);
        assert_eq!(
            e.lib.add(pid, vec![json!({"url":format!("{url}?tail")})]),
            1
        );
    }
    let valid = request(body).await;
    assert_eq!(valid["state"], "running", "{valid}");
    assert_eq!(finished(&app.inner).await["state"], "done");
    assert_eq!(hits.load(Relaxed), 1);
    server.abort();
}

#[tokio::test]
async fn resume_active_mix_fills_only_missing_rows_in_the_reviewed_prefix() {
    use crate::server::{json_response, post_request};
    use axum::{Router, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    let hits = Arc::new(AtomicUsize::new(0));
    let reads = hits.clone();
    let data = wav(&synthetic([261.63, 329.63, 392.], 120, 0, 0));
    let files = Router::new().route(
        "/one.wav",
        get(move || {
            reads.fetch_add(1, Relaxed);
            async move { data }
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/one.wav", socket.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(socket, files).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let pid = "album";
    let rows: Vec<_> = (0..500).map(|i| {
        let mut row = json!({"row_id":i.to_string(),"url":format!("https://example.invalid/{i}"),"duration":12});
        if i < 100 {
            row["mix_intro"] = json!(0.);
            row["mix_bpm"] = json!(90+i%40);
        } else {
            row["url"] = json!(url);
        }
        row
    }).collect();
    let before = {
        let (app, _) = crate::App::new(dir.path());
        app.inner
            .lock()
            .lib
            .save_broadcast(pid, "Album", rows.clone());
        let router = crate::server::router(app.clone());
        let instance = app.inner.lock().instance;
        let start = json_response(&router, post_request("/api/cmd", json!({
            "cmd":"harmonic_start","instance":instance,"pid":pid,"scope":"100","expected_total":100
        }))).await;
        assert_eq!(start["state"], "running");
        assert_eq!(finished(&app.inner).await["analyzed"], 100);
        app.inner.lock().lib.get(pid).unwrap().tracks.clone()
    };
    let (app, _) = crate::App::new(dir.path());
    let router = crate::server::router(app.clone());
    let instance = {
        let mut e = app.inner.lock();
        e.s["music_sites"] = json!(["127.0.0.1"]);
        e.instance
    };
    let send = |body| json_response(&router, post_request("/api/cmd", body));
    let mut body = json!({"cmd":"harmonic_plan","pid":pid,"instance":instance,"scope":"500","scan_links":true});
    let plan = send(body.clone()).await;
    assert_eq!(plan["cached"], 100);
    assert_eq!(plan["new_scans"], 1);
    body["cmd"] = json!("harmonic_start");
    body["analysis_only"] = json!(true);
    body["expected_total"] = plan["total"].clone();
    body["link_plan"] = plan["link_plan"].clone();
    let mut stale = body.clone();
    stale["link_plan"] = json!("stale");
    assert_eq!(send(stale).await["plan_changed"], true);
    let start = send(body.clone()).await;
    assert_eq!(start["state"], "running", "{start}");
    let cancel =
        send(json!({"cmd":"harmonic_cancel","instance":instance,"job":start["job"]})).await;
    assert_eq!(cancel["state"], "cancelled");
    assert_eq!(hits.load(Relaxed), 0);
    assert_eq!(send(body).await["state"], "running");
    assert_eq!(finished(&app.inner).await["analyzed"], 500);
    assert_eq!(hits.load(Relaxed), 1);
    server.abort();
    let mut e = app.inner.lock();
    let mixed = &e.lib.get(pid).unwrap().tracks;
    assert!(same_order(mixed, &before));
    assert_eq!(mixed[..100], before[..100]);
    assert!(mixed[100..].iter().all(|row| row["mix_bpm"] == 120));
    e.harmonic_off(pid);
    assert!(same_order(&e.lib.get(pid).unwrap().tracks, &rows));
}

#[tokio::test]
async fn standalone_analysis_reports_deferred_youtube_rows_and_reuses_playback_after_restart() {
    use crate::server::{json_response, post_request};
    let dir = tempfile::tempdir().unwrap();
    let pid = "album";
    let rows: Vec<_> = (0..500).map(|i| {
        let mut row = json!({"row_id":i.to_string(),"url":format!("https://youtu.be/{i:011}"),"duration":120});
        if i < 100 {row["mix_intro"] = json!(0.);}
        row
    }).collect();
    for pass in 0..2 {
        let (app, _) = crate::App::new(dir.path());
        let router = crate::server::router(app.clone());
        let instance = {
            let mut e = app.inner.lock();
            if pass == 0 {
                e.lib.save_broadcast(pid, "Album", rows.clone());
            } else {
                for row in &rows[101..] {
                    e.seed_test_profile(
                        &json!({"url":row["url"],"duration":120,"mix_intro":1,"mix_bpm":125}),
                    );
                }
            }
            e.instance
        };
        let start = json_response(
            &router,
            post_request(
                "/api/cmd",
                json!({
                    "cmd":"harmonic_start","instance":instance,"pid":pid,"analysis_only":true,
                    "scope":"all","expected_total":500
                }),
            ),
        )
        .await;
        assert_eq!(start["state"], "running", "{start}");
        let status = finished(&app.inner).await;
        assert_eq!(
            status["state"],
            if pass == 0 { "waiting" } else { "done" },
            "{status}"
        );
        assert_eq!(status["analysis_only"], true);
        assert_eq!(status["measured"], 100 + 400 * pass);
        assert_eq!(status["deferred"], 400 - 400 * pass);
        if pass == 0 {
            let row = &rows[100];
            app.inner.lock().seed_test_profile(
                &json!({"url":row["url"],"duration":120,"mix_intro":1,"mix_bpm":125}),
            );
            let key = url_key(string(row, "url"));
            Engine::apply_playback_measurement(&app.inner, &key);
            Engine::apply_playback_measurement(&app.inner, &key);
            Library::flush_pending(&app.inner).await;
            let update = app.inner.lock().harmonic_status();
            assert_eq!(update["measured"], 101);
            assert_eq!(update["deferred"], 399);
            let job = update["job"].as_u64().unwrap();
            let mut e = app.inner.lock();
            assert_eq!(e.harmonic_cancel(job + 1)["state"], "waiting");
            assert_eq!(e.harmonic_cancel(job)["state"], "cancelled");
            assert!(e.harmonic.follow.is_none());
            assert_eq!(e.lib.get(pid).unwrap().tracks[100]["mix_bpm"], 125);
        }
        let e = app.inner.lock();
        let list = e.lib.get(pid).unwrap();
        assert!(!list.smart_mix());
        assert!(same_order(&list.tracks, &rows));
        assert!(list.tracks[..100].iter().all(|row| row["mix_intro"] == 0.));
    }
    let (app, _) = crate::App::new(dir.path());
    let e = app.inner.lock();
    let list = e.lib.get(pid).unwrap();
    assert!(!list.smart_mix());
    assert!(list.tracks[100..].iter().all(|row| row["mix_bpm"] == 125));
}

#[tokio::test]
async fn album_mix_defers_links_until_explicitly_requested_even_after_restart() {
    use crate::server::{json_response, post_request};
    use std::sync::atomic::Ordering::Relaxed;

    let (url, hits, server) = local_mix_source().await;
    let dir = tempfile::tempdir().unwrap();
    let pid = "mixed";
    let rows = vec![
        json!({"url":"https://example.invalid/a","mix_bpm":120,"mix_intro":0}),
        json!({"url":url,"row_id":"first"}),
        json!({"url":"https://example.invalid/b","mix_bpm":125,"mix_intro":0}),
        json!({"url":url,"row_id":"last"}),
        json!({"url":"https://youtu.be/abcd1234567"}),
    ];
    for explicit in [false, true] {
        let (app, _) = crate::App::new(dir.path());
        let router = crate::server::router(app.clone());
        let instance = {
            let mut e = app.inner.lock();
            e.s["music_sites"] = json!(["127.0.0.1"]);
            if !explicit {
                e.lib.save_broadcast(pid, "Mixed", rows.clone());
            }
            e.instance
        };
        let request = |cmd: &str| {
            let mut body = json!({"cmd":cmd,"instance":instance,"pid":pid});
            if explicit {
                body["scan_links"] = json!(true);
            }
            json_response(&router, post_request("/api/cmd", body))
        };
        if explicit {
            assert_eq!(request("harmonic_off").await["ok"], true);
        }
        let estimate = request("harmonic_plan").await;
        assert_eq!(hits.load(Relaxed), 0);
        let start = request("harmonic_start").await;
        assert_eq!(start["state"], "running", "{start}");
        let result = finished(&app.inner).await;
        eprintln!(
            "explicit={explicit} plan={estimate} reads={} analyzed={}",
            hits.load(Relaxed),
            result["analyzed"]
        );
        assert_eq!(result["state"], "done", "{result}");
        assert_eq!(result["analyzed"], 2);
        assert_eq!(hits.load(Relaxed), usize::from(explicit));
        assert_eq!(estimate["cached"], 2);
        assert_eq!(estimate["link_scans"], 1);
        assert_eq!(estimate["new_scans"], usize::from(explicit));
        assert_eq!(estimate["deferred"], if explicit { 1 } else { 3 });
        assert_eq!(estimate.get("library_rev").is_some(), explicit);
        {
            let e = app.inner.lock();
            assert!(e.harmonic.ranking.is_some());
            assert_eq!(e.harmonic.completed.contains_key(pid), explicit);
        }
        if explicit {
            // An explicit continuation can retry the failed or silent file.
            // The ordinary off/on path below still does no extra reads.
            assert_eq!(request("harmonic_plan").await["new_scans"], 1);
            assert_eq!(hits.load(Relaxed), 1);
            assert_eq!(request("harmonic_off").await["ok"], true);
            assert_eq!(request("harmonic_plan").await["new_scans"], 0);
        }
    }
    server.abort();
}

#[tokio::test]
async fn cold_mix_with_only_external_links_keeps_original_slots() {
    use crate::server::{json_response, post_request};
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let router = crate::server::router(app.clone());
    let pid = "cold";
    let rows = vec![
        json!({"url":"https://example.invalid/a"}),
        json!({"url":"https://example.invalid/b"}),
    ];
    let instance = {
        let mut e = app.inner.lock();
        e.s["music_sites"] = json!([]);
        e.lib.save_broadcast(pid, "Cold", rows.clone());
        e.instance
    };
    let request = |cmd| {
        json_response(
            &router,
            post_request(
                "/api/cmd",
                json!({
                    "cmd":cmd,"pid":pid,"instance":instance
                }),
            ),
        )
    };
    let plan = request("harmonic_plan").await;
    assert_eq!(request("harmonic_start").await["state"], "running");
    let status = finished(&app.inner).await;
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(plan["link_scans"], 0);
    assert_eq!(plan["new_scans"], 0);
    assert_eq!(plan["deferred"], 2);
    assert_eq!(
        app.inner.lock().lib.get(pid).unwrap().tracks.as_ref(),
        &rows
    );
    assert_eq!(request("harmonic_off").await["ok"], true);
}

#[tokio::test]
async fn cold_youtube_mix_keeps_duplicates_and_learns_from_local_profiles_on_reenable() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let pid = "copies";
    let rows: Vec<_> = ["abcdefghijk", "lmnopqrstuv", "abcdefghijk"]
        .into_iter()
        .enumerate()
        .map(|(i, video)| {
            json!({
                "row_id":i.to_string(),"url":format!("https://youtu.be/{video}"),"duration":120
            })
        })
        .collect();
    {
        let mut e = inner.lock();
        e.lib.save_broadcast(pid, "Copies", rows.clone());
    }
    let plan = Engine::harmonic_plan(inner, pid, "all", MixSources::Allowed).await;
    assert_eq!(plan["new_scans"], 0);
    assert_eq!(plan["deferred"], 3);
    Engine::harmonic_enable(inner, pid).await;
    let cold = finished(inner).await;
    assert_eq!(cold["state"], "done");
    assert_eq!(cold["analyzed"], 0);
    {
        let mut e = inner.lock();
        assert_eq!(e.lib.get(pid).unwrap().tracks.as_ref(), &rows);
        e.harmonic_off(pid);
        for (row, bpm) in rows.iter().zip([120, 85]) {
            e.profiles.insert(
                &url_key(string(row, "url")),
                120.,
                Profile {
                    bpm: Some(bpm),
                    intro: Some(0),
                    outro: Some(0),
                    ..Default::default()
                },
            );
        }
    }
    Engine::harmonic_enable(inner, pid).await;
    assert_eq!(finished(inner).await["analyzed"], 3);
    let mut e = inner.lock();
    e.harmonic_off(pid);
    let restored = &e.lib.get(pid).unwrap().tracks;
    for (a, b) in restored.iter().zip(&rows) {
        assert_eq!(a["row_id"], b["row_id"]);
        assert_eq!(a["url"], b["url"]);
    }
}

#[test]
fn a_repeated_ranking_reuses_only_unchanged_inputs_and_preserves_new_artwork() {
    let mut tracks: Vec<_> = (0..5)
        .map(|id| {
            json!({
                "url":format!("https://example.invalid/{id}"),"row_id":id,"artist":"one",
                "mix_bpm":100+(id*9)%21,"mix_intro":0.1,"mix_outro":0.2
            })
        })
        .collect();
    let profiles: Vec<_> = tracks.iter().map(|t| Profile::stored(t).unwrap()).collect();
    let (_, order) = arrange(&tracks, &profiles).unwrap();
    let identity = |rows: &[Value]| ranking_key(rows, scan_key(rows.iter(), &Value::Null));
    let input = identity(&tracks);
    let last = Ranking {
        input,
        slots: Arc::new(order),
        profiles: Arc::new(profiles.clone()),
    };
    tracks[2]["thumbnail"] = json!("new");
    tracks[2]["title"] = json!("new title");
    let from_cache = last.apply(identity(&tracks), &tracks, &profiles).unwrap();
    assert_eq!(from_cache, arrange(&tracks, &profiles).unwrap());
    assert!(
        from_cache
            .0
            .iter()
            .any(|t| t["thumbnail"] == "new" && t["title"] == "new title")
    );
    let mut updated = profiles.clone();
    updated[1].bpm = Some(158);
    assert!(last.apply(input, &tracks, &updated).is_none());
    for name in ["artist", "row_id", "url"] {
        let mut edited = tracks.clone();
        edited[1][name] = json!("changed");
        assert!(last.apply(identity(&edited), &edited, &profiles).is_none());
    }
}

fn annotated_album() -> Vec<Value> {
    [100, 145, 101, 140]
        .into_iter()
        .enumerate()
        .map(|(i, bpm)| {
            json!({
                "url":format!("https://example.invalid/{i}"), "duration":120,
                "mix_bpm":bpm,"mix_intro":0.,"mix_outro":0.
            })
        })
        .collect()
}

fn interrupt_opening(e: &mut Engine, pid: &str, viewer: bool) -> u64 {
    let opening = &e.lib.get(pid).unwrap().tracks[0];
    let start = json!({"cmd":"pl_play","id":pid,"url":opening["url"],
        "row_id":opening["row_id"],"instance":e.instance});
    assert_eq!(e.command(&start), Some(json!({})));
    let id = e.current.as_ref().unwrap().id;
    e.position = 21.;
    let origin = if viewer {
        Origin::Order("viewer".into())
    } else {
        Origin::Manual
    };
    let next = e.entry(
        origin,
        json!({"url":"https://example.invalid/interruption","duration":120}),
        String::new(),
    );
    let play = json!({"cmd":"play_now","instance":e.instance,"eid":next.id});
    e.orders.push_back(next);
    assert_eq!(e.command(&play), Some(json!({})));
    assert_eq!(e.lib.peek().unwrap().1, 0);
    assert_eq!(e.lookahead()[0].id, id);
    id
}

fn assert_album_return(e: &mut Engine, expected: usize, id: u64) {
    assert_eq!(e.lib.peek().unwrap().1, expected);
    let next = &e.lookahead()[0];
    assert_eq!((next.id, next.resume_at), (id, 20.));
    e.finish(true);
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().id, id);
    assert_eq!(e.position, 20.);
    assert!(e.resume.is_none());
}

#[tokio::test]
async fn mixing_an_interrupted_opening_tracks_the_song_but_a_fresh_list_starts_at_zero() {
    for interrupted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let inner = &app.inner;
        let mut rows = annotated_album();
        rows[0].as_object_mut().unwrap().remove("mix_bpm");
        let (pid, id) = {
            let mut e = inner.lock();
            let pid = e.lib.active.clone();
            e.lib.add(&pid, rows.clone());
            let id = interrupted.then(|| interrupt_opening(&mut e, &pid, false));
            (pid, id)
        };
        Engine::harmonic_enable(inner, &pid).await;
        assert_eq!(finished(inner).await["state"], "done");
        let mut e = inner.lock();
        assert_eq!(e.lib.get(&pid).unwrap().tracks[3]["url"], rows[0]["url"]);
        if let Some(id) = id {
            assert_album_return(&mut e, 3, id);
        } else {
            assert_eq!(e.lib.peek().unwrap().1, 0);
            e.harmonic_off(&pid);
            assert_eq!(e.lib.peek().unwrap().1, 0);
        }
    }
}

#[test]
fn disabling_mix_after_a_viewer_interrupts_the_first_copy_resumes_that_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = "album";
    let mut rows = annotated_album();
    rows[2] = rows[0].clone();
    rows[0]["row_id"] = json!("a1");
    rows[2]["row_id"] = json!("a2");
    e.lib.save_broadcast(pid, "Album", rows.clone());
    let order = vec![2, 3, 0, 1];
    let sorted = order.iter().map(|&i: &usize| rows[i].clone()).collect();
    e.lib.apply_mix(pid, sorted, order, None, false);
    let id = interrupt_opening(&mut e, pid, true);
    e.harmonic_off(pid);
    assert_album_return(&mut e, 2, id);
    assert_eq!(e.current.as_ref().unwrap().meta["row_id"], "a2");
    assert_eq!(e.lookahead()[0].meta["url"], rows[3]["url"]);
}

#[test]
fn disabling_mix_preserves_an_interrupted_return_after_wrapping_past_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let mut rows = annotated_album();
    rows.truncate(2);
    e.lib.add(&pid, rows.clone());
    rows.reverse();
    e.lib.apply_mix(&pid, rows, vec![1, 0], None, false);
    let id = interrupt_opening(&mut e, &pid, true);
    assert!(e.skip_live());
    assert!(e.skip_live());
    let selection = e.selection.take().unwrap();
    assert!(e.valid_choice(&selection));
    e.activate(selection, false);
    e.enqueue_manual(json!({"url":"https://example.invalid/manual","duration":120}));
    e.finish(true);
    e.take_next();
    assert!(matches!(e.current.as_ref().unwrap().origin, Origin::Manual));
    assert_eq!(e.lib.peek().unwrap().1, 0);
    assert_eq!(e.lookahead()[0].id, id);
    e.harmonic_off(&pid);
    assert_album_return(&mut e, 1, id);
}

#[test]
fn an_unknown_duration_does_not_make_an_archived_profile_valid_for_a_different_cut() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let url = "https://example.invalid/long.wav";
    e.lib.add(
        &pid,
        vec![json!({"url":url,"duration":180,"mix_bpm":95,"mix_intro":2})],
    );
    let rows = [json!({"url":url})];
    let keys = store::track_keys(&rows);
    let missing = e
        .measurements()
        .lookup(&rows, &keys, 0..1, true, &|| false, |_, profile| {
            assert_eq!(profile.bpm, Some(95))
        });
    assert!(missing.is_empty());
    assert!(e.profiles.get(&keys[0], 180.).is_some());
    assert!(e.profiles.get(&keys[0], 120.).is_none());
    let saved = e.profiles.get(&keys[0], 0.).unwrap();
    let borrowed = saved.annotate(rows[0].clone());
    assert_eq!(borrowed["mix_duration"], 180);
    let incompatible = [json!({"url":url, "duration":120})];
    assert!(
        reuse(
            vec![Arc::new(vec![borrowed.clone()])],
            &incompatible,
            &keys,
            &[0],
            &|| false
        )
        .is_empty()
    );
    assert!(
        saved
            .annotate(incompatible[0].clone())
            .get("mix_bpm")
            .is_none()
    );
    for seconds in [120, 180] {
        let target = e.lib.create("Target", false, "");
        e.lib.add(&target, vec![borrowed.clone()]);
        e.lib.update_tracks(
            &target,
            vec![(0, url.to_owned(), json!({"duration":seconds}))],
        );
        let updated = &e.lib.get(&target).unwrap().tracks[0];
        assert!(updated.get("mix_duration").is_none());
        assert_eq!(updated.get("mix_bpm").is_some(), seconds == 180);
    }
}

#[test]
fn a_new_duration_invalidates_even_a_silent_measurement_at_publication() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let url = "https://example.invalid/silent.wav";
    let mut rows = annotated_album();
    rows[1] = json!({"url":url});
    e.lib.add(&pid, rows);
    let source = e.lib.get(&pid).unwrap().tracks.clone();
    let mut profiles: Vec<_> = source
        .iter()
        .map(|r| Profile::stored(r).unwrap_or_default())
        .collect();
    profiles[1] = Profile {
        intro: Some(0),
        outro: Some(0),
        source_seconds: 180,
        ..Profile::default()
    };
    let arranged =
        arrange_prefix(&source, &profiles, &store::track_keys(&source), &|| false).unwrap();
    e.harmonic.completed.insert(pid.clone(), 42);
    e.lib
        .update_tracks(&pid, vec![(1, url.into(), json!({"duration":120}))]);
    e.publish_mix(&pid, &source, arranged, &profiles);
    assert!(!e.harmonic.completed.contains_key(&pid));
    let list = e.lib.get(&pid).unwrap();
    assert!(list.completed_mix_rows().is_none());
    let updated = list.tracks.iter().find(|row| row["url"] == url).unwrap();
    assert!(updated.get("mix_intro").is_none());
}

#[test]
fn borrowing_a_measurement_twice_does_not_accumulate_duration_tolerance() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let url = "https://example.invalid/long.wav";
    e.lib.add(
        &pid,
        vec![json!({"url":url,"duration":120,"mix_bpm":95,"mix_intro":2})],
    );
    let near = [json!({"url":url, "duration":121})];
    let far = [json!({"url":url, "duration":122})];
    let keys = store::track_keys(&near);
    assert!(
        e.measurements()
            .lookup(&near, &keys, 0..1, true, &|| false, |_, p| assert_eq!(
                p.bpm,
                Some(95)
            ))
            .is_empty()
    );
    assert!(e.profiles.get(&keys[0], 122.).is_none());
    for seconds in [0., 121.] {
        let p = e.profiles.get(&keys[0], seconds).unwrap();
        let target = e.lib.create("Target", false, "");
        let tag = p.annotate(json!({"url":url,"duration":seconds}));
        e.lib.add(&target, vec![tag]);
        e.lib
            .update_tracks(&target, vec![(0, url.into(), json!({"duration":121}))]);
        let list = e.lib.get(&target).unwrap();
        assert_eq!(list.tracks[0]["mix_duration"], 120);
        assert!(reuse(vec![list.tracks.clone()], &far, &keys, &[0], &|| false).is_empty());
    }
}

#[tokio::test]
async fn a_late_duration_conflict_keeps_the_mix_eligible_for_a_retry_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let url = "https://example.invalid/uncertain.wav";
    let pid = {
        let mut e = inner.lock();
        let pid = e.lib.active.clone();
        let archive = e.lib.create("Archive", false, "");
        e.lib.add(
            &archive,
            vec![json!({"url":url,"duration":180,"mix_bpm":95,"mix_intro":2})],
        );
        let mut rows = annotated_album();
        rows[1] = json!({"url":url});
        e.lib.add(&pid, rows);
        e.harmonic_start(inner.clone(), &pid);
        e.lib
            .update_tracks(&pid, vec![(1, url.into(), json!({"duration":120}))]);
        pid
    };
    let status = finished(inner).await;
    assert_eq!(status["state"], "done");
    let stored = Library::load(dir.path());
    let list = stored.get(&pid).unwrap();
    assert!(list.completed_mix_rows().is_none());
    let updated = list.tracks.iter().find(|row| row["url"] == url).unwrap();
    assert!(updated.get("mix_bpm").is_none());
    assert_eq!(status["analyzed"], 3);
    let (reopened, _) = crate::App::new(dir.path());
    reopened.inner.lock().harmonic_off(&pid);
    reopened.inner.lock().s["music_sites"] = json!(["example.invalid"]);
    let plan = Engine::harmonic_plan(&reopened.inner, &pid, "all", MixSources::Allowed).await;
    assert_eq!(plan["new_scans"], 1, "{plan}");
}

#[tokio::test]
async fn a_burst_of_estimates_does_not_pin_lists_or_block_a_real_mix() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let (pid, db, rows) = {
        let mut e = inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, annotated_album());
        let rows = e.lib.get(&pid).unwrap().tracks.clone();
        (pid, e.profiles.clone(), rows)
    };
    let slot = db.estimate_slot().await.unwrap();
    let initial = Arc::strong_count(&rows);
    let request = || {
        Box::pin(Engine::harmonic_plan(
            inner,
            &pid,
            "all",
            MixSources::Allowed,
        ))
    };
    let mut queued: Vec<_> = (0..4).map(|_| request()).collect();
    for waiting in &mut queued {
        assert!(futures_util::poll!(waiting).is_pending());
    }
    assert!(request().await["error"].is_string());
    assert_eq!(Arc::strong_count(&rows), initial);
    queued.pop();
    let mut latest = request();
    assert!(futures_util::poll!(&mut latest).is_pending());
    drop(queued);
    inner.lock().harmonic_start(inner.clone(), &pid);
    assert_eq!(finished(inner).await["state"], "done");
    inner.lock().harmonic_off(&pid);
    inner
        .lock()
        .lib
        .add(&pid, vec![json!({"url":"https://youtu.be/abcd1234567"})]);
    drop(slot);
    let plan = latest.await;
    assert_eq!(plan["total"], 5);
    assert_eq!(plan["deferred"], 1);
    assert_eq!(plan["new_scans"], 0);
}

#[tokio::test]
async fn the_plan_checks_other_lists_without_learning_or_mutating_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let (pid, url) = {
        let mut e = inner.lock();
        let pid = e.lib.active.clone();
        let old = e.lib.create("Archive", false, "");
        let url = "https://youtu.be/abcd1234567";
        e.lib.add(&old,vec![
            json!({"url":url,"duration":120,"mix_bpm":100,"mix_intro":0}),
            json!({"url":"https://example.invalid/b.wav","duration":120,"mix_bpm":110,"mix_outro":0}),
            json!({"url":"https://example.invalid/c.wav","duration":180,"mix_bpm":120,"mix_intro":0})
        ]);
        e.lib.add(
            &pid,
            vec![
                json!({"url":"https://www.youtube.com/watch?v=abcd1234567","duration":120}),
                json!({"url":"https://example.invalid/b.wav","duration":121}),
                json!({"url":"https://example.invalid/c.wav","duration":120}),
            ],
        );
        (pid, url)
    };
    inner.lock().s["music_sites"] = json!(["example.invalid"]);
    for (scope, scans) in [("all", 1), ("2", 0)] {
        let plan = Engine::harmonic_plan(inner, &pid, scope, MixSources::Allowed).await;
        assert_eq!(plan["cached"], 2, "{plan}");
        assert_eq!(plan["deferred"], 0);
        assert_eq!(plan["new_scans"], scans);
    }
    assert!(inner.lock().profiles.get(&url_key(url), 120.).is_none());
    let result =
        Engine::harmonic_enable_scope(inner, &pid, "2", Some(2), None, MixSources::Allowed, false)
            .await;
    assert_eq!(result["state"], "running");
    assert_eq!(finished(inner).await["analyzed"], 2);
    assert_eq!(
        inner.lock().profiles.get(&url_key(url), 120.).unwrap().bpm,
        Some(100)
    );
}

#[tokio::test]
async fn repeat_mix_observes_new_measurements_even_after_a_full_cached_sort() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let rows = annotated_album();
    let pid = {
        let mut e = inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, rows.clone());
        pid
    };
    let mut previous = None;
    for run in 0..3 {
        Engine::harmonic_enable(inner, &pid).await;
        assert_eq!(finished(inner).await["state"], "done");
        let mut e = inner.lock();
        assert!(e.harmonic.ranking.is_some());
        let list = e.lib.get(&pid).unwrap().tracks.clone();
        if run == 1 {
            assert_eq!(previous.as_ref(), Some(&list));
        }
        if run == 2 {
            assert_eq!(
                list.iter()
                    .find(|row| row["url"] == rows[1]["url"])
                    .unwrap()["mix_bpm"],
                104
            );
        }
        previous = Some(list);
        e.harmonic_off(&pid);
        assert!(same_order(&rows, &e.lib.get(&pid).unwrap().tracks));
        if run == 1 {
            let mut profile = Profile::stored(&rows[1]).unwrap();
            profile.bpm = Some(104);
            e.profiles
                .insert(&url_key(string(&rows[1], "url")), 120., profile);
        }
    }
    {
        let mut e = inner.lock();
        let mut profile = Profile::stored(&rows[1]).unwrap();
        profile.bpm = Some(112);
        e.profiles
            .insert(&url_key(string(&rows[1], "url")), 120., profile);
        let id = e.harmonic_start_limit(inner.clone(), &pid, 4, MixSources::Allowed)["job"]
            .as_u64()
            .unwrap();
        assert_eq!(e.harmonic_cancel(id)["state"], "cancelled");
        assert_eq!(
            e.harmonic_start_limit(inner.clone(), &pid, 3, MixSources::Allowed)["state"],
            "running"
        );
    }
    assert_eq!(finished(inner).await["state"], "done");
    let e = inner.lock();
    assert_eq!(
        e.lib
            .get(&pid)
            .unwrap()
            .tracks
            .iter()
            .find(|row| row["url"] == rows[1]["url"])
            .unwrap()["mix_bpm"],
        112
    );
}

#[tokio::test]
async fn resuming_an_unpublished_mix_keeps_progress_but_refreshes_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let inner = &app.inner;
    let pid = {
        let mut e = inner.lock();
        let pid = e.lib.active.clone();
        let rows = annotated_album();
        e.lib.add(&pid, rows.clone());
        // Stop after a single cached result, before the worker can publish.
        let start = e.harmonic_start_limit(inner.clone(), &pid, 2, MixSources::Allowed);
        assert_eq!(e.harmonic.measurements.len(), 2);
        let mut profile = Profile::stored(&rows[0]).unwrap();
        Arc::make_mut(&mut e.harmonic.measurements)[0] = profile;
        e.harmonic_cancel(start["job"].as_u64().unwrap());
        profile.bpm = Some(112);
        e.profiles
            .insert(&url_key(string(&rows[0], "url")), 120., profile);
        let resumed = e.harmonic_start_limit(inner.clone(), &pid, 3, MixSources::Allowed);
        assert_eq!(e.harmonic.measurements.len(), 3);
        assert_eq!(resumed["processed"], 1);
        assert_eq!(resumed["analyzed"], 1);
        pid
    };
    let result = finished(inner).await;
    assert_eq!(result["state"], "done");
    assert_eq!(result["analyzed"], 3);
    let e = inner.lock();
    assert_eq!(e.lib.get(&pid).unwrap().tracks[0]["mix_bpm"], 112);
    assert_eq!(e.harmonic.measurements[0].bpm, Some(112));
}

// Local verification is deliberately separate from product persistence.
// Accept only the supplied edge lengths and SHA-256 receipts.
fn verified_edge(source: &[String; 3], first: bool) -> Vec<u8> {
    use ring::digest::{SHA256, digest};
    use std::fmt::Write;
    let [folder, head, tail] = source;
    let (name, expected) = if first {
        ("incoming.s16", head)
    } else {
        ("outgoing.s16", tail)
    };
    let path = std::path::Path::new(folder).join(name);
    let seconds = if first { 41 } else { 46 };
    assert_eq!(path.metadata().unwrap().len(), seconds * 44100 * 4);
    let bytes = std::fs::read(path).unwrap();
    let mut actual = String::new();
    for b in digest(&SHA256, &bytes).as_ref() {
        write!(actual, "{b:02x}").unwrap();
    }
    assert_eq!(&actual, expected);
    bytes
}

// Use the playback sampler with the first and last 24 seconds. No
// concatenation across the unobserved body, no device and no media cache.
#[test]
#[ignore = "Read at most ten pairs of user-supplied local stereo edges"]
fn profile_verified_local_edges() {
    let Some(input) = std::env::var_os("LUMA_LOCAL_EDGE_RECEIPTS") else {
        return;
    };
    let rows: Vec<[String; 3]> = serde_json::from_str(input.to_str().unwrap()).unwrap();
    assert!((1..=10).contains(&rows.len()));
    for source in rows {
        let edge = |first: bool| {
            const N: usize = 24 * 44100 * 4;
            let bytes = verified_edge(&source, first);
            let mut capture = Capture::new();
            capture.feed(if first {
                &bytes[..N]
            } else {
                &bytes[bytes.len() - N..]
            });
            let (mono, rest) = capture.windows();
            assert!(rest.is_none() && mono.len() == samples::WINDOW);
            mono
        };
        let p = measure(&edge(true), Some(&edge(false)), false);
        assert!(p.valid_values());
        eprintln!("PROFILE={}", serde_json::to_string(&p).unwrap());
    }
}

#[test]
#[ignore = "Run the queue planner on up to three consecutive verified local joins"]
fn verified_album_sequence_uses_each_recording_on_its_own_clock() {
    use crate::audio::crossfade::{CueHints, CueIndex, PreparedPair, render_cached_pair};
    #[derive(serde::Deserialize)]
    struct Recording {
        source: [String; 3],
        duration: f64,
        intro: f64,
        outro: f64,
    }
    let Ok(input) = std::env::var("LUMA_LOCAL_ALBUM_SEQUENCE") else {
        return;
    };
    let songs: Vec<Recording> = serde_json::from_str(&input).unwrap();
    assert!((2..=4).contains(&songs.len()));
    for (i, song) in songs.iter().enumerate() {
        assert!(song.duration.is_finite() && song.duration >= 46.);
        assert!(
            songs[..i]
                .iter()
                .all(|other| other.source[1..] != song.source[1..])
        );
    }
    let mut seek = 0.;
    let mut occupied = 0.;
    for pair in songs.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let tail = verified_edge(&a.source, false);
        let head = verified_edge(&b.source, true);
        let hints = CueHints {
            deep_entry: true,
            incoming_seconds: b.duration,
            intro: b.intro,
            outro: a.outro,
            ..Default::default()
        };
        let index = CueIndex::new(&head);
        let plan = render_cached_pair(&tail, &head, a.duration, hints, index.as_ref(), || true)
            .expect("no usable transition");
        let saved = PreparedPair::new(plan, &tail, &head).unwrap();
        // The middle recording starts on the incoming offset. The part
        // through recovery belongs to the previous transition.
        let segment = a.duration - seek;
        let (join, end, _) = saved.display_exit(a.duration, segment, b.duration).unwrap();
        assert!(join >= occupied && join < end);
        assert!(end - join <= a.duration - occupied);
        let replay = saved
            .reuse_after_seek(&tail, &head, a.duration, b.duration, None)
            .unwrap();
        assert_eq!(saved.plan.info["envelope"], replay.info["envelope"]);
        assert!(replay.info["envelope"].is_array());
        seek = replay.offset();
        occupied = saved.required_head_seconds();
        assert!(seek >= 0. && occupied > seek && occupied <= b.duration);
        let (cue, context) = replay.tonal_evidence(&tail, &head);
        let mut summary = json!({
            "join":join, "end":end, "segment":segment,
            "seek_in":seek, "occupied_in":occupied,
            "cue_harmony":cue, "phrase_context":context,
            "levels":replay.rehearsal_levels(&tail, &head)
        });
        for key in [
            "seconds",
            "intro",
            "outro",
            "matched",
            "dj_strategy",
            "tempo_ratio",
            "natural_drop_db",
            "style",
            "entry_section",
            "vocal_after",
            "center_swap",
            "recovery_seconds",
        ] {
            if let Some(value) = replay.info.get(key) {
                summary[key] = value.clone();
            }
        }
        eprintln!("CHAIN={summary}");
    }
}
