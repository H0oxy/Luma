//! Drive the served panel against the normal router, clock and playback worker.
use super::{App, json, recording};
use axum::{Router, routing::get};
use std::time::Duration;

#[tokio::test]
#[ignore = "Node, FFmpeg and muted Windows output, loopback WAV only"]
async fn album_panel_follows_the_selected_occurrence() {
    check("context", "abcbda").await;
}

#[tokio::test]
#[ignore = "Node, FFmpeg and muted Windows output, loopback WAV only"]
async fn album_panel_follows_the_automatic_overlap() {
    check("flow", "abc").await;
}

#[tokio::test]
#[ignore = "Node, FFmpeg and muted Windows output, loopback WAV only"]
async fn album_panel_restores_source_order_during_a_ready_mix() {
    check("restore", "abcd").await;
}

async fn check(case: &str, album: &str) {
    let dir = tempfile::tempdir().unwrap();
    let (app, _replies) = App::new(dir.path());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let inner = app.inner.clone();
    {
        let mut e = inner.lock();
        e.s["port"] = json!(addr.port());
        e.s["volume_self"] = json!(0.);
        e.s["volume_stream"] = json!(0.);
        e.sync_volume();
        e.s["normalize"] = json!(false);
        e.s["crossfade_seconds"] = json!(5);
        e.s["crossfade_gapless"] = json!(true);
        e.s["switch_fade_ms"] = json!(5000);
        e.s["music_sites"] = json!(["127.0.0.1"]);
        if e.snapshot()["paused"] != true {
            e.command(&json!({"cmd":"pause"}));
        }
        let row = |c: char| {
            json!({
                "title":c.to_ascii_uppercase().to_string(),
                "url":format!("http://{addr}/{c}.wav"),"duration":18
            })
        };
        assert!(e.enqueue_manual(row('m'))["error"].is_null());
        for (id, playlist) in [("p", album), ("q", "dca")] {
            let rows = playlist
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    let mut track = row(c);
                    if matches!(case, "context" | "restore") {
                        track["row_id"] = json!(format!("{id}{i}"));
                    }
                    if case == "restore" && id == "p" {
                        // Stored hints choose A D B C. The source successor
                        // of D is A, on the other side of the wrap.
                        track["mix_bpm"] = json!(120);
                        track["mix_key"] = json!(["8A", "9A", "10A", "8A"][i]);
                        track["mix_intro"] = json!(0);
                        track["mix_outro"] = json!(0);
                    }
                    track
                })
                .collect();
            e.lib.save_broadcast(id, id, rows);
        }
    }
    let mut files = Router::new();
    for (name, hz) in "abcdm".chars().zip([251., 373., 487., 607., 743.]) {
        let audio = axum::body::Bytes::from(recording(hz, 18));
        files = files.route(
            &format!("/{name}.wav"),
            get(move || async move {
                eprintln!("WAV {name}");
                ([("content-type", "audio/wav")], audio)
            }),
        );
    }
    let routes = crate::server::router(app).merge(files);
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let worker = tokio::spawn(crate::engine::run(inner));
    let mut node = crate::music::command("node");
    node.args([
        "--test-name-pattern=^local album panel$",
        "tests/web.test.cjs",
    ])
    .env("LUMA_PANEL_PORT", addr.port().to_string())
    .env("LUMA_PANEL_CASE", case)
    .env("NO_PROXY", "127.0.0.1")
    .env_remove("NODE_USE_ENV_PROXY");
    let result = tokio::time::timeout(Duration::from_secs(65), node.output()).await;
    worker.abort();
    server.abort();
    let output = result.unwrap().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    eprintln!("{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success() && stdout.contains("ALBUM_OK"));
}
