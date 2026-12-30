use super::*;

mod horizon;
mod interval_queue;

#[tokio::test]
async fn a_failed_preload_releases_the_pair_even_if_the_other_file_never_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let (cache, mut changes, next) = {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(
            &pid,
            vec![json!({"url":"https://example.invalid/a","duration":180})],
        );
        e.take_next();
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["crossfade_gapless"] = json!(true);
        e.s["normalize"] = json!(true);
        let next = e.entry(
            Origin::Manual,
            json!({"url":"https://example.invalid/b","duration":180}),
            String::new(),
        );
        e.orders.push_back(next.clone());
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_eq!(e.active_transition(false)["reason"], "files");
        (e.cache.clone(), e.events.changes(), next)
    };
    tokio::task::yield_now().await;
    cache.preload_failed(&next.key());
    tokio::time::timeout(Duration::from_secs(2), changes.changed())
        .await
        .unwrap()
        .unwrap();
    let mut e = app.inner.lock();
    assert_eq!(e.active_transition(false)["reason"], "source");
    for _ in 0..3 {
        e.prepare_pairs(std::slice::from_ref(&next));
        assert!(e.endings.1.jobs.is_empty());
    }
    cache.retain_jobs(&Default::default());
    e.prepare_pairs(&[next]);
    assert_eq!(e.endings.1.jobs.len(), 1);
    assert_eq!(e.active_transition(false)["reason"], "files");
}

#[tokio::test]
async fn pair_jobs_follow_ordered_neighbors_and_forget_removed_edges() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = (0..7)
        .map(|i| json!({"url":format!("https://example.test/{i}")}))
        .collect();
    e.lib.add(&pid, rows);
    e.take_next();
    e.paused = false;
    e.s["crossfade_seconds"] = json!(5);
    e.s["prefetch_count"] = json!(5);
    let mut next = e.lookahead();
    e.prepare_pairs(&next);
    assert_eq!(e.endings.1.jobs.len(), 5);
    let ids = |e: &Engine| {
        e.endings
            .1
            .jobs
            .iter()
            .map(|j| j.task.id())
            .collect::<Vec<_>>()
    };
    let old = ids(&e);
    next.swap(3, 4);
    e.prepare_pairs(&next);
    assert_eq!(ids(&e)[..3], old[..3]);
    assert!(ids(&e)[3..].iter().all(|id| !old.contains(id)));
    let old = ids(&e);
    next.swap(0, 1);
    e.prepare_pairs(&next);
    assert_eq!(ids(&e)[3..], old[3..]);
    assert!(ids(&e)[..3].iter().all(|id| !old.contains(id)));
    let old = ids(&e);
    next[0].meta["mix_intro"] = json!(3.);
    e.prepare_pairs(&next);
    assert_ne!(ids(&e)[0], old[0]);
    assert_eq!(ids(&e)[1..], old[1..]);
    let old = ids(&e);
    next[0].meta["mix_outro"] = json!(4.);
    e.prepare_pairs(&next);
    assert_ne!(ids(&e)[1], old[1]);
    assert_eq!(ids(&e)[0], old[0]);
    assert_eq!(ids(&e)[2..], old[2..]);
    let old = ids(&e);
    next[0].origin = Origin::Test;
    e.prepare_pairs(&next);
    assert_eq!(ids(&e), old);
    e.s["normalize"] = json!(e.s["normalize"] != true);
    e.prepare_pairs(&next);
    assert!(ids(&e).iter().all(|id| !old.contains(id)));
    // The same recording can move from a playlist to a long viewer request.
    // Neither adjacent plan may reuse permission to seek to a later cue.
    next[0].meta["duration"] = json!(180.);
    for origin in [
        Origin::Order("long".into()),
        Origin::Donation(Donation {
            label: "long".into(),
            test: false,
        }),
    ] {
        next[0].origin = Origin::Playlist(pid.clone());
        e.prepare_pairs(&next);
        assert!(e.endings.1.jobs[..2].iter().all(|j| j.key.deep_entry));
        let personal = ids(&e);
        next[0].origin = origin;
        e.prepare_pairs(&next);
        assert!(e.endings.1.jobs[..2].iter().all(|j| !j.key.deep_entry));
        let guarded = ids(&e);
        assert!(guarded[..2].iter().all(|id| !personal.contains(id)));
        assert_eq!(guarded[2..], personal[2..]);
    }
    next[0].origin = Origin::Order("short".into());
    next[0].meta["duration"] = json!(20.);
    e.prepare_pairs(&next);
    assert_eq!(ids(&e).len(), 3); // exclude only edges around the protected request
    e.paused = true;
    e.prepare_pairs(&next);
    assert!(ids(&e).is_empty());
}

#[tokio::test]
async fn live_pair_priority_suppresses_only_its_pending_edge_and_generation() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = (0..4)
        .map(|i| json!({"url":format!("https://example.test/{i}")}))
        .collect::<Vec<_>>();
    e.lib.add(&pid, rows.clone());
    e.take_next();
    e.paused = false;
    e.s["crossfade_seconds"] = json!(5);
    e.s["prefetch_count"] = json!(5);
    let next = e.lookahead();
    e.prepare_pairs(&next);
    let n = next.len();
    assert_eq!(e.endings.1.jobs.len(), n);
    let pending = Arc::downgrade(&e.endings.1.jobs[0].alive);
    let future = e.endings.1.jobs[1].task.id();
    let guard = e.prioritize_live_pair(&rows[0], &rows[1]);
    assert_eq!(e.endings.1.jobs.len(), n - 1);
    assert_eq!(pending.strong_count(), 0);
    e.prepare_pairs(&next);
    assert_eq!(e.endings.1.jobs[0].task.id(), future);
    assert_eq!(e.endings.1.jobs.len(), n - 1);

    let mut changed = next.clone();
    changed.swap(0, 1);
    e.prepare_pairs(&changed);
    assert_eq!(e.endings.1.jobs.len(), n);
    e.prepare_pairs(&next);
    assert_eq!(e.endings.1.jobs.len(), n - 1);
    drop(guard);
    e.prepare_pairs(&next);
    assert_eq!(e.endings.1.jobs.len(), n);

    let _guard = e.prioritize_live_pair(&rows[0], &rows[1]);
    e.generation += 1;
    e.prepare_pairs(&next);
    assert_eq!(e.endings.1.jobs.len(), n);
}

fn tone(hz: f32) -> Vec<u8> {
    tone_for(hz, 16)
}

fn tone_for(hz: f32, seconds: u32) -> Vec<u8> {
    let count = 8000u32 * seconds;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + 2 * count).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((count * 2).to_le_bytes());
    for i in 0..count {
        let phase = std::f32::consts::TAU * hz * (i % 8000) as f32 / 8000.;
        wav.extend(((phase.sin() * 6000.) as i16).to_le_bytes());
    }
    wav
}

#[tokio::test]
#[ignore = "Uses FFmpeg and loopback to compare shared and independent analysis windows"]
async fn shared_short_window_preserves_both_edge_clocks() {
    use axum::{Router, routing::get};
    let files = Router::new()
        .route("/one.wav", get(async || tone_for(315., 43)))
        .route("/two.wav", get(async || tone_for(630., 43)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap();
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let cache = app.inner.lock().cache.clone();
    let mut copies = Vec::new();
    for name in ["one", "two"] {
        let url = format!("http://{host}/{name}.wav");
        let key = url_key(&url);
        let track = music::direct::probe(&url, "").await.unwrap();
        cache.fetch(key.clone(), Arc::new(track), 43., false);
        copies.push(
            tokio::time::timeout(Duration::from_secs(8), cache.wait_for_file(&key))
                .await
                .unwrap(),
        );
    }
    serving.abort();
    let file = &copies[0];
    let lane = Arc::new(lane::Lane::default());
    let [a, b] = [Arc::new(()), Arc::new(())];
    let first = lane.register(&a, "a", || true);
    let next = lane.register(&b, "b", || true);
    first.acquire().await;
    let gain = -2.0;
    let deadline = || tokio::time::Instant::now() + Duration::from_secs(8);
    let opening = || edge::Opening::read(file.clone(), gain);
    let head = opening()
        .await
        .unwrap()
        .finish(&first, "b", deadline())
        .await;
    assert_eq!(head.bytes().len(), crate::audio::pcm_bytes(41.));
    assert_eq!(head.span, file.seconds);
    let ordinary = opening()
        .await
        .unwrap()
        .finish(&first, "absent", deadline())
        .await;
    assert!(head.bytes() == ordinary.bytes());
    ordinary.pass(&first);
    assert!(first.take(file, gain).is_none());
    // A verified prefix acquired just before the common deadline
    // remains usable even with a ready neighbor requesting the tail.
    let late = opening()
        .await
        .unwrap()
        .finish(&first, "b", tokio::time::Instant::now())
        .await;
    assert!(late.bytes() == head.bytes());
    late.pass(&first);
    assert!(first.take(file, gain).is_none());
    head.pass(&first);
    drop(first);
    next.acquire().await;
    let tail = next.take(file, gain).unwrap();
    let mut changed = file.clone();
    changed.seconds += 0.1;
    assert!(!tail.matches(&changed, gain));
    assert!(!tail.matches(file, gain + 0.1));
    assert!(!tail.matches(&copies[1], gain));
    next.share(tail);
    let (shared, end) = edge::outgoing(&next, file.clone(), gain).await.unwrap();
    assert!(next.take(file, gain).is_none());
    let (separate, reference) = edge::outgoing(&next, file.clone(), gain).await.unwrap();
    assert_eq!(end, reference);
    assert_eq!(shared.len(), crate::audio::pcm_bytes(43.));
    assert!(shared == separate);
    // A valid 41 s prefix is still usable if the recording ends too
    // early for the declared tail or if that tail has a nonzero seek.
    let c = Arc::new(());
    let _last = lane.register(&c, "c", || true);
    for expected in [46., 47.] {
        changed.seconds = expected;
        let head = edge::Opening::read(changed.clone(), gain)
            .await
            .unwrap()
            .finish(&next, "c", deadline())
            .await;
        assert_eq!(head.bytes().len(), crate::audio::pcm_bytes(41.));
        head.pass(&next);
        assert!(next.take(&changed, gain).is_none());
    }
}

#[tokio::test]
#[ignore = "Uses FFmpeg and loopback to simulate a refused copy with a working playback stream"]
async fn standby_graph_survives_a_failed_copy_without_a_seek_or_a_reopen() {
    use axum::{Router, routing::get};
    let files = Router::new()
        .route("/a.wav", get(async || tone(440.)))
        .route("/b.wav", get(async || tone(660.)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap();
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let cache = app.inner.lock().cache.clone();
    let [a, b] = ["a", "b"]
        .map(|id| json!({"url":format!("http://{host}/{id}.wav"),"title":id,"duration":16}));
    let left = string(&a, "url");
    let first = Arc::new(music::direct::probe(left, "").await.unwrap());
    cache.fetch(url_key(left), first, 16., true);
    tokio::time::timeout(Duration::from_secs(8), cache.wait_for_file(&url_key(left)))
        .await
        .unwrap();
    let track = Arc::new(music::direct::probe(string(&b, "url"), "").await.unwrap());
    serving.abort();
    let _ = serving.await;
    let next = {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, vec![a.clone()]);
        e.take_next();
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["crossfade_gapless"] = json!(true);
        e.s["normalize"] = json!(true);
        let next = e.entry(Origin::Manual, b.clone(), String::new());
        next.remember_stream(&track, &e.s);
        e.orders.push_back(next.clone());
        e.prepare_pairs(std::slice::from_ref(&next));
        next
    };
    cache.preload_failed(&next.key());
    cache.prime(vec![crate::media::Next {
        key: next.key(),
        position: 0.,
        gain: None,
        remote: Some((track.clone(), 16.)),
        draining: false,
    }]);
    let ready = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            {
                let mut e = app.inner.lock();
                e.prepare_pairs(std::slice::from_ref(&next));
                let graph = e.active_transition(true);
                if graph["ready"] == true {
                    break graph;
                }
            }
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(ready["preview"]["provisional"], true);
    assert!(ready["preview"]["envelope"].is_array());
    {
        let mut e = app.inner.lock();
        assert_eq!(e.position, 0.);
        assert!(
            e.prepared_mix(
                &a,
                &b,
                CueHints {
                    deep_entry: true,
                    ..Default::default()
                }
            )
            .is_none()
        );
        assert_eq!(e.forecast_exit().unwrap().1, "estimate");
        e.orders.front_mut().unwrap().id += 1;
        assert_eq!(e.active_transition(false)["ready"], false);
    }
    let source = Source {
        track,
        local: None,
        gain: 0.,
        expected: 16.,
    };
    let start = cache.prepare(&next.key(), &source, 0.).await.unwrap();
    assert!(start.buffered_head().len() >= crate::audio::pcm_bytes(15.9));
    assert!(cache.file(&next.key()).is_none());
}

#[tokio::test]
#[ignore = "Uses FFmpeg and loopback to verify queue planning without an active network"]
async fn cached_pair_is_ready_offline_and_expires_with_a_file() {
    use axum::{Router, routing::get};
    let files = Router::new()
        .route("/a.wav", get(async || tone(440.)))
        .route("/b.wav", get(async || tone(660.)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap();
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let cache = app.inner.lock().cache.clone();
    let rows = ["a", "b"]
        .map(|id| json!({"url":format!("http://{host}/{id}.wav"),"title":id,"duration":16}));
    for r in &rows {
        let url = string(r, "url");
        let key = url_key(url);
        let track = music::direct::probe(url, "").await.unwrap();
        cache.fetch(key.clone(), Arc::new(track), 16., false);
        tokio::time::timeout(Duration::from_secs(8), cache.wait_for_file(&key))
            .await
            .unwrap();
    }
    serving.abort();
    let started = Instant::now();
    {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, rows.to_vec());
        let response = e
            .command(&json!({"cmd":"pl_play","id":pid,"url":rows[0]["url"]}))
            .unwrap();
        assert!(response["error"].is_null());
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["normalize"] = json!(false);
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
        // Both files exist, but the worker has not run yet. Serving
        // the passive graph must not start another task or decode a file.
        let job = e.endings.1.jobs[0].task.id();
        let pending = e.active_transition(true);
        assert_eq!(pending["status"], "pending");
        assert_eq!(pending["title_out"], "a");
        assert_eq!(pending["title_in"], "b");
        assert!(pending.get("preview").is_none());
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
    }
    let warm = || {
        app.inner.lock().prepared_mix(
            &rows[0],
            &rows[1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            },
        )
    };
    let ready = tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            if let Some(ready) = warm() {
                break ready;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    eprintln!("offline album pair ready in {:?}", started.elapsed());
    assert!(ready.plan.info["seconds"].as_f64().unwrap() > 0.);
    assert_eq!(
        ready.plan.info["waveform"][0].as_array().unwrap().len(),
        640
    );
    {
        let mut e = app.inner.lock();
        // Register the actual standby entry through the playback loop.
        // This must reuse the already completed job for the same album pair.
        let job = e.endings.1.jobs[0].task.id();
        e.prefetch_next();
        assert_eq!(e.upcoming[0].item.meta["url"], rows[1]["url"]);
        // Both views read the same plan without an audition or a seek.
        let eid = e.current.as_ref().unwrap().id;
        let descriptor = &e.snapshot()["active_transition"];
        assert_eq!(descriptor["status"], "prepared");
        assert_eq!(descriptor["audition"], false);
        assert_eq!(descriptor["url_in"], rows[1]["url"]);
        let album = e.active_transition(true);
        assert_eq!(album["key"], descriptor["key"]);
        assert!(album["preview"]["envelope"].is_array());
        assert_eq!(e.current.as_ref().unwrap().id, eid);
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        assert_eq!(e.position, 0.);
        // The same recording can follow as a queued item. A panel lookup
        // must reuse the prepared pair, even while the HTTP server is down.
        let next = e.entry(Origin::Manual, rows[1].clone(), String::new());
        e.orders.push_back(next.clone());
        let forecast = e.forecast_exit().unwrap();
        assert_eq!(forecast.1, "prepared");
        assert_eq!(forecast.0.0, ready.plan.info["join"].as_f64().unwrap());
        let descriptor = e.active_transition(false);
        assert_eq!(descriptor["status"], "prepared");
        assert_eq!(descriptor["ready"], true);
        assert!(descriptor.get("preview").is_none());
        let graph = e.active_transition(true);
        assert_eq!(graph["key"], descriptor["key"]);
        assert_ne!(graph["key"], album["key"]);
        assert_eq!(graph["preview"]["envelope"], album["preview"]["envelope"]);
        assert_eq!(graph["preview"]["title_out"], "a");
        assert_eq!(graph["preview"]["title_in"], "b");
        assert!(graph["preview"]["envelope"].is_array());
        assert!(graph["preview"].get("waveform").is_none());
        // A catalog can be stale by more than the planner's half-second
        // range tolerance, but a verified complete local file is precise.
        e.current.as_mut().unwrap().meta["duration"] = json!(15.);
        assert_eq!(e.forecast_exit(), Some(forecast));
        assert_eq!(e.active_transition(true)["status"], "prepared");
        assert!((e.now(true).unwrap()["duration"].as_f64().unwrap() - 16.).abs() < 0.1);
        // Reject a short local file if later metadata exposes a truncation.
        e.current.as_mut().unwrap().meta["duration"] = json!(18.);
        assert_eq!(
            e.display_duration(&e.current.as_ref().unwrap().meta, e.current.as_ref()),
            Some(18.)
        );
        assert_ne!(e.active_transition(true)["status"], "prepared");
        e.current.as_mut().unwrap().meta["duration"] = json!(16.);
        let priority = e.prioritize_live_pair(&rows[0], &rows[1]);
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        drop(priority);
        e.orders.front_mut().unwrap().meta["duration"] = json!(0.);
        let unknown = e.active_transition(true);
        assert_eq!(
            unknown["status"], "prepared",
            "the verified local duration should suffice"
        );
        assert_eq!(unknown["preview"]["title_in"], "b");
        assert_eq!(e.forecast_exit().unwrap().1, "prepared");
        e.orders.front_mut().unwrap().meta["duration"] = json!(16.);
        let other = e.entry(
            Origin::Manual,
            json!({"url":"https://example.test/other","title":"other","duration":180.}),
            String::new(),
        );
        e.orders.push_front(other);
        let fresh = e.active_transition(true);
        assert_ne!(fresh["key"], graph["key"]);
        assert_eq!(fresh["title_in"], "other");
        assert_eq!(fresh["status"], "pending");
        assert!(fresh.get("preview").is_none());
        e.orders.pop_front();
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(e.forecast_exit());
        }
        println!("1000 cached marker reads: {:?}", started.elapsed());
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        for pos in [0.05, 0.] {
            e.command(&json!({"cmd":"seek","t":pos}));
            e.prepare_pairs(std::slice::from_ref(&next));
            assert_eq!(e.endings.1.jobs[0].task.id(), job);
            assert!(e.forecast_exit().is_some());
            assert!(e.snapshot()["now"]["transition"]["exit"].is_array());
        }
        assert_eq!(e.forecast_exit(), Some(forecast));
        // A seek close to the cached join leaves only a fraction of the
        // original song but all the samples needed to perform this mix.
        let join = forecast.0.0;
        e.command(&json!({"cmd":"seek","t":join-0.8}));
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        assert_eq!(e.forecast_exit(), Some(forecast));
        let after = e.active_transition(true);
        assert_eq!(after["key"], graph["key"]);
        assert_eq!(after["preview"]["bass"], graph["preview"]["bass"]);
        assert_eq!(after["preview"]["envelope"], graph["preview"]["envelope"]);
        assert_eq!(after["preview"]["seconds"], graph["preview"]["seconds"]);
        // Jumping into the planned overlap is different: do not advertise
        // the old plan as if its first mixed frame were still ahead.
        e.command(&json!({"cmd":"seek","t":join+0.1}));
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_ne!(e.active_transition(true)["status"], "prepared");
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        e.command(&json!({"cmd":"seek","t":0.}));
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_eq!(e.forecast_exit(), Some(forecast));
        e.command(&json!({"cmd":"pause"}));
        assert!(e.paused);
        e.prepare_pairs(std::slice::from_ref(&next));
        assert_eq!(e.endings.1.jobs[0].task.id(), job);
        assert_eq!(e.forecast_exit(), Some(forecast));
        e.paused = false;
        e.orders.pop_back();
    }
    let read_side = |r: &Value| cache.file(&url_key(string(r, "url"))).unwrap();
    let (a, t) = edge::read(read_side(&rows[0]), 0., true).await.unwrap();
    let (b, u) = edge::read(read_side(&rows[1]), 0., false).await.unwrap();
    assert_eq!(ready.for_click(&a, &b, t, u).unwrap().info, ready.plan.info);
    let left = read_side(&rows[0]);
    let right = read_side(&rows[1]);
    let stamp = PairInputs::new([&left.path, &right.path], [0., 0.]);
    let mut shifted = vec![0; 13 * 4];
    shifted.extend_from_slice(&b[..b.len() - shifted.len()]);
    assert!(ready.for_click(&a, &shifted, t, u).is_none());
    assert!(
        ready
            .reuse_after_seek(&a, &shifted, t, u, Some(&stamp))
            .is_some()
    );
    let wrong_files = PairInputs::new([&right.path, &left.path], [0., 0.]);
    let wrong_gain = PairInputs::new([&left.path, &right.path], [0., 1.]);
    for actual in [Some(&wrong_files), Some(&wrong_gain), None] {
        assert!(ready.reuse_after_seek(&a, &shifted, t, u, actual).is_none());
    }
    // A live pair with no decoder stamp cannot inherit a speculative job's
    // real file identities or gain, even if its exact PCM happened to match.
    let unverified = Arc::new(PreparedPair::new(ready.plan.clone(), &a, &b).unwrap());
    {
        let mut e = app.inner.lock();
        e.remember_pair(
            &rows[0],
            &rows[1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            },
            unverified.clone(),
        );
        assert!(Arc::ptr_eq(
            &e.prepared_mix(
                &rows[0],
                &rows[1],
                CueHints {
                    deep_entry: true,
                    ..Default::default()
                }
            )
            .unwrap(),
            &unverified
        ));
        assert!(
            unverified
                .reuse_after_seek(&a, &shifted, t, u, Some(&stamp))
                .is_none()
        );
        assert!(Arc::ptr_eq(
            &e.endings.1.jobs[0].result.get().unwrap().prepared,
            &ready
        ));
    }
    let verified = Arc::new(
        PreparedPair::new(ready.plan.clone(), &a, &b)
            .unwrap()
            .with_inputs(Some(stamp)),
    );
    {
        let mut e = app.inner.lock();
        e.remember_pair(
            &rows[0],
            &rows[1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            },
            verified.clone(),
        );
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
    }
    assert!(Arc::ptr_eq(&warm().unwrap(), &verified));

    assert!(
        app.inner
            .lock()
            .prepared_mix(
                &rows[1],
                &rows[0],
                CueHints {
                    deep_entry: true,
                    ..Default::default()
                }
            )
            .is_none()
    );
    // Normalization can finish long after the two files are present.
    // The pair should wake without an unrelated edit or playback event.
    let mut changes = app.inner.lock().events.changes();
    {
        let mut e = app.inner.lock();
        e.s["normalize"] = json!(true);
        e.prefetch_next();
    }
    assert!(warm().is_none());
    // No manual fetch: the pair itself requests missing gains for the
    // already downloaded files (the server is offline).
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            changes.changed().await.unwrap();
            if app.inner.lock().active_transition(false)["status"] == "prepared" {
                break;
            }
        }
    })
    .await
    .unwrap();
    {
        let mut e = app.inner.lock();
        let next = e.entry(Origin::Manual, rows[1].clone(), String::new());
        e.orders.push_back(next);
        // A live streaming gain can still be active while the background
        // cache has already computed a full normalized plan. Both views
        // must advertise the same provisional timing.
        let old = e.current.as_mut().unwrap();
        old.gain = Some(0.);
        old.live_gain = Some(crate::audio::LiveGain::default());
        let before = e.active_transition(true);
        assert_eq!(before["status"], "prepared");
        let (range, state) = e.forecast_exit().unwrap();
        assert_eq!(state, "prepared");
        assert_eq!(Some(range.0), before["join"].as_f64());
        // Explicit seek before the join opens the same cached fixed-gain
        // recording instead of unnecessarily inheriting the original live meter.
        e.command(&json!({"cmd":"seek","t":range.0-1.}));
        let old = e.current.as_ref().unwrap();
        assert!(old.live_gain.is_none());
        assert_eq!(old.gain, cache.gain(&old.audio_key()));
        let after = e.active_transition(true);
        assert_eq!(after["plan_revision"], before["plan_revision"]);
        assert_eq!(after["preview"]["envelope"], before["preview"]["envelope"]);
        assert_eq!(e.forecast_exit().unwrap().0, range);
        e.orders.pop_back();
    }
    let replay_pair = warm().unwrap();
    // Model a completed worker that found no usable transition. Keep it
    // terminal for the same file identities, not forever across eviction.
    let failed = {
        let mut e = app.inner.lock();
        let j = &mut e.endings.1.jobs[0];
        assert!(j.attempted.get().is_some());
        j.task.abort();
        j.task = tokio::spawn(async {});
        j.result = Arc::new(OnceLock::new());
        j.task.id()
    };
    sleep(Duration::from_millis(20)).await;
    {
        let mut e = app.inner.lock();
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
        assert_eq!(e.endings.1.jobs[0].task.id(), failed);
        let successor = e.entry(Origin::Manual, rows[1].clone(), String::new());
        e.orders.push_back(successor);
        assert_eq!(e.active_transition(true)["status"], "awaiting_live");
        e.orders.pop_back();
    }
    {
        let mut e = app.inner.lock();
        // A successful live mix pins one stamped pair, not its decoders.
        e.remember_previous_pair(
            &rows[0],
            &rows[1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            },
            replay_pair.clone(),
        );
        e.finish(true);
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().url(), string(&rows[1], "url"));
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
        e.position = 5.;
        e.entry_mix = Some((0., 8., 5.));
        e.current.as_mut().unwrap().heard = 1.;
        e.command(&json!({"cmd":"back"}));
        let next = e.lookahead();
        assert_eq!(next[0].resume_at, 0.);
        assert_eq!(next[0].heard, 0.);
        e.prepare_pairs(&next[..1]);
        assert!(
            e.endings.1.jobs.is_empty(),
            "the previous verified pair was recalculated"
        );
        let graph = e.active_transition(true);
        assert_eq!(graph["status"], "prepared");
        assert_eq!(
            graph["plan_revision"],
            format!("pair:{}", replay_pair.revision)
        );
        assert_eq!(
            graph["preview"]["envelope"],
            replay_pair.plan.info["envelope"]
        );
        assert_eq!(
            e.forecast_exit().unwrap().0.0,
            replay_pair.plan.info["join"].as_f64().unwrap()
        );
    }
    cache.invalidate(&url_key(string(&rows[1], "url")));
    assert!(warm().is_none());
    {
        let mut e = app.inner.lock();
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
        assert_ne!(e.endings.1.jobs[0].task.id(), failed);
    }
}

#[tokio::test]
#[ignore = "Uses FFmpeg and loopback to verify five precomputed queue edges"]
async fn five_cached_edges_survive_next_previous_and_pause() {
    use axum::{Router, routing::get};
    let files = Router::new().route(
        "/{name}",
        get(
            |axum::extract::Path(name): axum::extract::Path<String>| async move {
                tone(330. + 70. * name.trim_end_matches(".wav").parse::<f32>().unwrap())
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap();
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let cache = app.inner.lock().cache.clone();
    let rows = (0..6).map(|id| json!({"url":format!("http://{host}/{id}.wav"),"title":format!("song-{id}"),"duration":16})).collect::<Vec<_>>();
    for r in &rows {
        let url = string(r, "url");
        let key = url_key(url);
        let track = music::direct::probe(url, "").await.unwrap();
        cache.fetch(key.clone(), Arc::new(track), 16., false);
    }
    tokio::time::timeout(Duration::from_secs(12), async {
        for r in &rows {
            cache.wait_for_file(&url_key(string(r, "url"))).await;
        }
    })
    .await
    .unwrap();
    serving.abort();
    // Hold every analysis permit until B has delivered audio. This
    // cannot pass if opening B waits for the A→B analysis result.
    let mut held = Vec::new();
    for _ in 0..*crate::media::ANALYSIS_SLOTS {
        held.push(cache.analysis_slot().await);
    }
    {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, rows.clone());
        e.take_next();
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["normalize"] = json!(false);
        e.s["prefetch_count"] = json!(5);
        // A saved resume point makes the first edge ineligible. B→C can
        // reserve the worker but cannot start while analysis is busy.
        let mut next = e.lookahead();
        next[0].resume_at = 2.;
        e.prepare_pairs(&next);
        assert_eq!(e.endings.1.jobs.len(), 4);
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        while app.inner.lock().endings.1.lane.activity().1 == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    {
        let mut e = app.inner.lock();
        let later = e.endings.1.jobs[0].task.id();
        let next = e.lookahead();
        e.prepare_pairs(&next);
        assert_eq!(e.endings.1.jobs[1].task.id(), later);
        assert_eq!(e.endings.1.jobs.len(), 5);
        horizon::check_cached(&e, false);
    }
    let warm = |e: &Engine, i: usize| {
        e.prepared_mix(
            &rows[i],
            &rows[i + 1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            },
        )
    };
    let key = url_key(string(&rows[1], "url"));
    let b = cache.file(&key).unwrap();
    let source = Source {
        track: b.track,
        local: Some(b.path),
        expected: b.seconds,
        gain: 0.,
    };
    cache.prime(vec![crate::media::Next {
        key: key.clone(),
        position: 0.,
        gain: None,
        remote: None,
        draining: false,
    }]);
    let start = tokio::time::timeout(Duration::from_secs(8), cache.prepare(&key, &source, 0.))
        .await
        .unwrap()
        .unwrap();
    assert!(!start.buffered_head().is_empty());
    assert!(warm(&app.inner.lock(), 0).is_none());
    drop(start);
    drop(held);
    let started = std::time::Instant::now();
    let prepared = tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let ready = {
                let e = app.inner.lock();
                let jobs = &e.endings.1.jobs;
                assert!(
                    jobs[1].attempted.get().is_none() || jobs[0].attempted.get().is_some(),
                    "B→C started before the newly ready A→B"
                );
                (0..5).map(|i| warm(&e, i)).collect::<Option<Vec<_>>>()
            };
            if let Some(ready) = ready {
                break ready;
            }
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    println!("Five cached pairs ready offline in {:?}", started.elapsed());
    {
        let mut e = app.inner.lock();
        horizon::check_cached(&e, true);
        assert_eq!(
            e.endings
                .1
                .lane
                .reused
                .load(std::sync::atomic::Ordering::Relaxed),
            4,
            "B through E should each need just one analysis decoder"
        );
        e.finish(true);
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().url(), string(&rows[1], "url"));
        let next = e.lookahead();
        e.prepare_pairs(&next);
        assert!(Arc::ptr_eq(&warm(&e, 1).unwrap(), &prepared[1]));
        assert!(Arc::ptr_eq(&warm(&e, 0).unwrap(), &prepared[0]));
        e.position = 0.;
        e.command(&json!({"cmd":"back"}));
        let next = e.lookahead();
        e.prepare_pairs(&next);
        assert_eq!(e.current.as_ref().unwrap().url(), string(&rows[0], "url"));
        assert!(Arc::ptr_eq(&warm(&e, 0).unwrap(), &prepared[0]));
        assert_eq!(e.active_transition(true)["status"], "prepared");
        // Production pause keeps completed jobs and drops pending ones.
        e.paused = true;
        e.endings.pause();
        assert!(Arc::ptr_eq(&warm(&e, 0).unwrap(), &prepared[0]));
        e.paused = false;
        e.prepare_pairs(&next);
        assert!(Arc::ptr_eq(&warm(&e, 0).unwrap(), &prepared[0]));
        assert!(Arc::ptr_eq(&warm(&e, 4).unwrap(), &prepared[4]));
    }
    cache.invalidate(&url_key(string(&rows[2], "url")));
    {
        let e = app.inner.lock();
        horizon::check_invalidated(&e);
        assert!(warm(&e, 1).is_none());
        assert!(warm(&e, 2).is_none());
        assert!(Arc::ptr_eq(&warm(&e, 0).unwrap(), &prepared[0]));
    }
}
