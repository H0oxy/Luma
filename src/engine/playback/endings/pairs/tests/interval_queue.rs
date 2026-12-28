//! A device-free test of the actual queue prediction and decoded cache.
use super::*;
use axum::{Router, body::Bytes, routing::get};
use std::path::PathBuf;

// Surround only the unavailable material with silence. These sections sit
// outside the 46 s / 41 s decode windows and never enter the mix planner.
fn wav(pcm: &[u8], left: bool) -> Bytes {
    const WIDTH: usize = 44100 * 4;
    let frames = 60 * WIDTH;
    assert_eq!(pcm.len(), if left { 46 * WIDTH } else { 41 * WIDTH });
    let mut bytes = Vec::with_capacity(44 + frames);
    bytes.extend(b"RIFF");
    bytes.extend(((frames + 36) as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend(44100u32.to_le_bytes());
    bytes.extend((WIDTH as u32).to_le_bytes());
    bytes.extend(b"\x04\0\x10\0data");
    bytes.extend((frames as u32).to_le_bytes());
    assert_eq!(bytes.len(), 44);
    if left {
        bytes.resize(44 + frames - pcm.len(), 0);
    }
    bytes.extend(pcm);
    bytes.resize(44 + frames, 0);
    bytes.into()
}

#[tokio::test]
#[ignore = "Set LUMA_INTERVAL_PAIR to a measured 46/41s positive fixture. Local loopback and FFmpeg only."]
async fn interval_queue_reuses_measurement_after_seek() {
    let path = PathBuf::from(std::env::var_os("LUMA_INTERVAL_PAIR").unwrap());
    let a = wav(&std::fs::read(path.join("outgoing.s16")).unwrap(), true);
    let b = wav(&std::fs::read(path.join("incoming.s16")).unwrap(), false);
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let cache = app.inner.lock().cache.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap();
    let key = rand::random::<u128>();
    let paths = ["a", "b"].map(|v| format!("/{key}/{v}.wav"));
    let files = Router::new()
        .route(&paths[0], get(async move || a.clone()))
        .route(&paths[1], get(async move || b.clone()));
    let serving = tokio::spawn(async move { axum::serve(listener, files).await.unwrap() });
    let rows = paths.map(|s| json!({"url":format!("http://{host}{s}"),"title":s,"duration":60}));
    for row in &rows {
        let url = string(row, "url");
        let key = url_key(url);
        let track = music::direct::probe(url, "").await.unwrap();
        cache.fetch(key.clone(), Arc::new(track), 60., false);
        tokio::time::timeout(Duration::from_secs(14), cache.wait_for_file(&key))
            .await
            .unwrap();
        assert!(cache.file(&key).is_some());
    }
    serving.abort();
    {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, rows.to_vec());
        e.take_next();
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["crossfade_gapless"] = json!(true);
        e.s["normalize"] = json!(false);
        let next = e.lookahead();
        e.prepare_pairs(&next[..1]);
        assert_eq!(e.active_transition(true)["status"], "pending");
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
    let pair = tokio::time::timeout(Duration::from_secs(28), async {
        loop {
            if let Some(result) = warm() {
                break result;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let mut e = app.inner.lock();
    assert_eq!(pair.plan.info["interval_verified"], true);
    // Materialize the successor, as the real player does before exposing its plan.
    let next = e.entry(Origin::Manual, rows[1].clone(), String::new());
    e.orders.push_back(next);
    let graph = e.active_transition(true);
    assert_eq!(graph["status"], "prepared");
    assert_eq!(graph["preview"]["interval_verified"], true);
    assert_eq!(graph["preview"]["envelope"], pair.plan.info["envelope"]);
    assert_eq!(graph["plan_revision"], format!("pair:{}", pair.revision));
    let join = pair.plan.info["join"].as_f64().unwrap();
    assert_eq!(e.forecast_exit().unwrap().0.0, join);
    e.command(&json!({"cmd":"seek","t":join-2.}));
    let after = e.active_transition(true);
    assert_eq!(after["plan_revision"], graph["plan_revision"]);
    assert_eq!(after["preview"]["envelope"], graph["preview"]["envelope"]);
    e.s["crossfade_gapless"] = json!(false);
    let next = e.lookahead();
    e.prepare_pairs(&next[..1]);
    assert!(e.endings.1.jobs.is_empty());
    assert!(
        e.prepared_mix(
            &rows[0],
            &rows[1],
            CueHints {
                deep_entry: true,
                ..Default::default()
            }
        )
        .is_none()
    );
}
