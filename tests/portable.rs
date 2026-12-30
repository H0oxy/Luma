//! Smoke-test the actual Windows distribution using no installed media tools.
#![cfg(windows)]
use anyhow::{Context, Result, ensure};
use axum::{Router, routing::get};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    process::Command,
    time::{sleep, timeout},
};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn close_tray(pid: u32) -> Result<()> {
    // Limit WM_CLOSE to the test process and the Luma window class.
    unsafe {
        let mut window = std::ptr::null_mut();
        loop {
            window = FindWindowExW(
                std::ptr::null_mut(),
                window,
                w!("Luma_Tray"),
                std::ptr::null(),
            );
            ensure!(!window.is_null(), "test tray window not found");
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if owner == pid {
                ensure!(
                    PostMessageW(window, WM_CLOSE, 0, 0) != 0,
                    "cannot close test tray"
                );
                return Ok(());
            }
        }
    }
}

async fn extract_portable(dir: &Path) -> Result<PathBuf> {
    let zip = std::env::var_os("LUMA_PORTABLE_ZIP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join(concat!(
                "dist/Luma_Portable_",
                env!("CARGO_PKG_VERSION"),
                ".zip"
            ))
        });
    let extract = Command::new("tar.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(dir)
        .output()
        .await?;
    ensure!(
        extract.status.success(),
        "{}",
        String::from_utf8_lossy(&extract.stderr)
    );
    Ok(dir.join("Luma"))
}

#[tokio::test]
#[ignore = "Run build.bat first. Requires Windows Explorer and an audio output."]
async fn portable_with_bundled_tools() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = extract_portable(dir.path()).await?;
    ensure!(root.join("luma.exe").is_file(), "missing luma.exe");
    ensure!(
        root.join("tools/WebView2Loader.dll").is_file(),
        "missing WebView2 SDK loader for the personal overlay"
    );
    ensure!(
        !dir.path().join("CP_Player").exists() && !root.join("CP_Player.exe").exists(),
        "legacy distribution files in the portable archive"
    );
    let guide = fs::read_to_string(root.join("Гайд.html"))?;
    ensure!(
        guide.contains("luma.exe") && !guide.contains("CP_Player.exe"),
        "guide uses a different executable name"
    );
    ensure!(
        guide == include_str!("../guide/Гайд.html"),
        "packaged guide differs from the offline guide"
    );
    let source = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/sample.mp4", source.local_addr()?);
    let sample = Command::new(root.join("tools/ffmpeg.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:rate=5",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100",
            "-t",
            "10",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(root.join("sample.mp4"))
        .output()
        .await?;
    ensure!(
        sample.status.success(),
        "{}",
        String::from_utf8_lossy(&sample.stderr)
    );
    let video = fs::read(root.join("sample.mp4"))?;
    let routes = Router::new().route(
        "/sample.mp4",
        get(async move || ([("content-type", "video/mp4")], video)),
    );
    let server = tokio::spawn(async move { axum::serve(source, routes).await });
    let reserve = TcpListener::bind("127.0.0.1:0").await?;
    let port = reserve.local_addr()?.port();
    let base = format!("http://127.0.0.1:{port}");
    fs::write(
        root.join("player.json"),
        json!({"port":port,"volume_self":0.0,"volume_stream":0.0,"widget_mode":"clip","obs_bridge":false}).to_string(),
    )?;
    // A saved playlist can still play a local recording. New imports
    // must reject unlisted domains even when the file is on loopback.
    fs::write(
        root.join("playlists.json"),
        json!({"active":"1","lists":[{"id":"1","name":"Fixture","tracks":[
            {"url":url,"title":"sample"}
        ]}]})
        .to_string(),
    )?;
    // Suppress first-run browser launch. An empty Client ID disables Twitch.
    fs::write(
        root.join("player_token.json"),
        br#"{"access_token":"local-test"}"#,
    )?;
    drop(reserve);
    let startup = std::time::Instant::now();
    let mut child = Command::new(root.join("luma.exe"))
        .arg("--test-quiet-tray")
        .env("LUMA_PORTABLE_TEST", "1")
        .current_dir(&root)
        .env("PATH", r"C:\Windows\System32;C:\Windows")
        .kill_on_drop(true)
        .spawn()?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()?;
    let get = |path: &str| client.get(format!("{base}/{path}"));
    let cmd = |data: Value| {
        client
            .post(format!("{base}/api/cmd"))
            .header("X-Luma", "1")
            .json(&data)
    };
    timeout(Duration::from_secs(10), async {
        while get("api/state").send().await.is_err() {
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .context("portable did not start")?;
    println!(
        "Portable first state response in {} ms",
        startup.elapsed().as_millis()
    );
    let icon = get("icon.png").send().await?.error_for_status()?;
    ensure!(icon.headers()["content-type"] == "image/png");
    ensure!(icon.bytes().await?.as_ref() == include_bytes!("../web/icon.png"));
    let panel = include_str!("../web/panel.html");
    ensure!(panel.contains(r#"class="logo" src="icon.png""#));
    ensure!(panel.contains(r#"rel="icon""#) && panel.contains(r#"href="icon.png""#));
    for (page, original) in [
        ("panel", &include_bytes!("../web/panel.html")[..]),
        ("widget", &include_bytes!("../web/widget.html")[..]),
        ("downloads.js", &include_bytes!("../web/downloads.js")[..]),
        ("spotify.js", &include_bytes!("../web/spotify.js")[..]),
        (
            "mix-preview.js",
            &include_bytes!("../web/mix-preview.js")[..],
        ),
    ] {
        let content = get(page).send().await?.bytes().await?;
        ensure!(content.as_ref() == original, "{page} bytes differ");
    }
    let scripts = get("widget-themes.js").send().await?.text().await?;
    ensure!(scripts.contains("class MusicMeter"));
    let initial = get("api/state").send().await?.json::<Value>().await?;
    ensure!(initial["music_glow"] == false);
    let add = cmd(json!({"cmd":"pl_add","url":url}))
        .send()
        .await?
        .json::<Value>()
        .await?;
    ensure!(
        add["ok"] == false
            && add["error"]
                .as_str()
                .is_some_and(|s| s.contains("127.0.0.1")),
        "{add}"
    );
    let now = timeout(Duration::from_secs(25), async {
        loop {
            let state = get("api/state").send().await?.json::<Value>().await?;
            ensure!(state["notices"] == json!([]), "{state}");
            if state["now"]["playing"] == true
                && state["now"]["elapsed"].as_f64().unwrap_or_default() > 0.3
            {
                break Ok::<_, anyhow::Error>(state["now"].clone());
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .context("no playback from portable build")??;
    let levels = get("api/levels").send().await?.json::<Vec<f32>>().await?;
    ensure!(
        levels.len() == 5 && levels.iter().any(|v| *v > -80.),
        "{levels:?}"
    );
    let stereo = get("api/levels?stereo=true")
        .send()
        .await?
        .json::<Vec<f32>>()
        .await?;
    ensure!(
        stereo.len() == 7 && stereo[5..].iter().any(|v| *v > -80.),
        "{stereo:?}"
    );
    // The dock receives live samples on its existing stream, including
    // when the local output is muted. HTTP chunks may split an SSE event.
    let mut dock = get("api/updates?stereo=true")
        .send()
        .await?
        .error_for_status()?;
    let frame = timeout(Duration::from_secs(2), async {
        let mut bytes = Vec::new();
        while let Some(chunk) = dock.chunk().await? {
            bytes.extend_from_slice(&chunk);
            let text = String::from_utf8_lossy(&bytes);
            if let Some((_, tail)) = text.split_once("event: levels\ndata: ")
                && let Some((json, _)) = tail.split_once('\n')
            {
                return Ok::<Vec<f32>, anyhow::Error>(serde_json::from_str(json)?);
            }
        }
        anyhow::bail!("dock stream ended before the first sound sample")
    })
    .await
    .context("no live audio levels in the dock")??;
    ensure!(
        frame.len() == 7 && frame[5..].iter().all(|v| *v > -80.),
        "{frame:?}"
    );
    drop(dock);
    ensure!(now["clip"] == true, "{now}");
    for seek in [0., 4.5] {
        let clip = get(&format!("clip?eid={}&t={seek}", now["eid"]))
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        ensure!(
            clip.len() > 500 && &clip[4..8] == b"ftyp",
            "invalid OBS clip"
        );
        if seek > 0. {
            // The test video has only one keyframe. Without an edit list,
            // Chromium presents that first frame instead of the seek point.
            ensure!(
                clip.windows(4).any(|tag| tag == b"elst"),
                "missing edit list for a seek between keyframes"
            );
        }
    }
    // Auto should buffer enough of this ten-second clip to survive a brief
    // upstream pause. A four-second burst took six seconds to finish.
    let auto = cmd(json!({"cmd":"widget","mode":"auto"}))
        .send()
        .await?
        .json::<Value>()
        .await?;
    ensure!(auto["ok"] == true, "{auto}");
    let stream = get(&format!("clip?eid={}", now["eid"]))
        .send()
        .await?
        .error_for_status()?;
    let bytes = timeout(Duration::from_secs(4), stream.bytes())
        .await
        .context("Auto clip read-ahead is too short")??;
    ensure!(
        bytes.windows(4).any(|tag| tag == b"mfra"),
        "incomplete Auto clip"
    );
    for action in [json!({"cmd":"pause"}), json!({"cmd":"seek","t":4.5})] {
        cmd(action).send().await?.error_for_status()?;
    }
    let paused = get("api/state").send().await?.json::<Value>().await?;
    ensure!(
        paused["paused"] == true && paused["now"]["elapsed"] == 4.5,
        "{paused}"
    );
    cmd(json!({"cmd":"pause"}))
        .send()
        .await?
        .error_for_status()?;
    sleep(Duration::from_millis(900)).await;
    let playing = get("api/state").send().await?.json::<Value>().await?;
    ensure!(
        playing["now"]["playing"] == true
            && playing["now"]["eid"] == now["eid"]
            && playing["now"]["elapsed"].as_f64().unwrap_or_default() > 4.5,
        "{playing}"
    );
    close_tray(child.id().context("test process closed")?)?;
    ensure!(
        timeout(Duration::from_secs(5), child.wait())
            .await??
            .success()
    );
    server.abort();
    Ok(())
}

#[tokio::test]
#[ignore = "Start a temporary copy without a tools folder. Loopback proxy only."]
async fn portable_proxy_and_missing_tools() -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = tempfile::tempdir()?;
    let exe = if std::env::var_os("LUMA_PORTABLE_ZIP").is_some() {
        extract_portable(dir.path()).await?.join("luma.exe")
    } else {
        PathBuf::from(env!("CARGO_BIN_EXE_luma"))
    };
    let root = dir.path().join("no-tools");
    fs::create_dir(&root)?;
    fs::copy(exe, root.join("luma.exe"))?;
    let reserve = TcpListener::bind("127.0.0.1:0").await?;
    let port = reserve.local_addr()?.port();
    let base = format!("http://127.0.0.1:{port}");
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let addr = proxy.local_addr()?;
    fs::write(
        root.join("player.json"),
        json!({
            "port":port, "language":"en","volume_self":0.0,"volume_stream":0.0,"obs_bridge":false,
            "music_proxy":format!("http://example:private-test@{addr}")
        })
        .to_string(),
    )?;
    fs::write(
        root.join("player_token.json"),
        br#"{"access_token":"local-test"}"#,
    )?;
    fs::write(
        root.join("playlists.json"),
        json!({"active":"1","lists":[{"id":"1","name":"Fixture","tracks":[
            {"url":format!("{base}/synthetic"),"title":"Keep this track"}
        ]}]})
        .to_string(),
    )?;
    drop(reserve);
    let start = std::time::Instant::now();
    let mut child = Command::new(root.join("luma.exe"))
        .arg("--test-quiet-tray")
        .env("LUMA_PORTABLE_TEST", "1")
        .current_dir(&root)
        .env("PATH", r"C:\Windows\System32;C:\Windows")
        .kill_on_drop(true)
        .spawn()?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()?;
    let get = |path: &str| client.get(format!("{base}/api/{path}"));
    let post = |path: &str, value: Value| {
        client
            .post(format!("{base}/api/{path}"))
            .header("X-Luma", "1")
            .header("Origin", &base)
            .json(&value)
    };
    let settings = timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(response) = get("settings").send().await {
                break response.error_for_status()?.json::<Value>().await;
            }
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await??;
    println!(
        "Portable without helpers, first settings response in {} ms",
        start.elapsed().as_millis()
    );
    ensure!(settings["proxy_auth"] == true && settings["music_proxy"] == format!("http://{addr}"));
    ensure!(!settings.to_string().contains("private-test"));
    let state = timeout(Duration::from_secs(8), async {
        loop {
            let state = get("state").send().await?.json::<Value>().await?;
            if state["paused"] == true && state["notices"].to_string().contains("yt-dlp") {
                break Ok::<_, anyhow::Error>(state);
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("Missing yt-dlp should leave the personal queue on hold")??;
    ensure!(state["now"]["title"] == "Keep this track" && state["youtube_prompt"].is_null());
    ensure!(!state.to_string().contains("private-test"));
    ensure!(
        timeout(Duration::from_millis(80), proxy.accept())
            .await
            .is_err()
    );
    let check = post(
        "proxy",
        json!({"action":"check","instance":settings["instance"],"revision":settings["proxy_revision"]}),
    );
    let mock = async {
        let (mut io, _) = proxy.accept().await?;
        let mut bytes = [0; 1024];
        let size = io.read(&mut bytes).await?;
        ensure!(bytes[..size].starts_with(b"CONNECT www.google.com:443 HTTP/1.1"));
        io.write_all(
            b"HTTP/1.1 407 Proxy Authentication Required\r\nX-Private: private-test\r\n\r\n",
        )
        .await?;
        Ok::<_, anyhow::Error>(())
    };
    let (result, sent) = timeout(Duration::from_secs(8), async {
        tokio::join!(check.send(), mock)
    })
    .await?;
    sent?;
    let result = result?.error_for_status()?.json::<Value>().await?;
    ensure!(result["status"] == "auth" && !result.to_string().contains("private-test"));
    // Let the background scan finish. The next explicit retry can give a
    // precise hint, with the same entry and no automatic proxy check.
    sleep(Duration::from_millis(1850)).await;
    let eid = &state["now"]["eid"];
    post("cmd", json!({"cmd":"pause","eid":eid}))
        .send()
        .await?
        .error_for_status()?;
    timeout(Duration::from_secs(5), async {
        loop {
            let s = get("state").send().await?.json::<Value>().await?;
            if s["paused"] == true && s["notices"].to_string().contains("yt-dlp is missing") {
                ensure!(&s["now"]["eid"] == eid && s["youtube_prompt"].is_null());
                break Ok::<_, anyhow::Error>(());
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .context("Missing tool result was not used on retry")??;
    ensure!(
        timeout(Duration::from_millis(80), proxy.accept())
            .await
            .is_err()
    );
    close_tray(child.id().context("test process closed")?)?;
    ensure!(
        timeout(Duration::from_secs(5), child.wait())
            .await??
            .success()
    );
    let log = fs::read_to_string(root.join("player.log"))?;
    ensure!(
        !log.contains("private-test")
            && !log.contains(".. Press")
            && !log.contains("Proxy-Authorization")
    );
    Ok(())
}

fn synthetic_wav(hz: f32, seconds: u32) -> Vec<u8> {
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

fn serve_wav(headers: axum::http::HeaderMap, wave: &[u8]) -> axum::response::Response {
    use axum::{
        http::{HeaderValue, StatusCode, header},
        response::IntoResponse,
    };
    let len = wave.len();
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("bytes="))
        .and_then(|s| s.split_once('-'));
    let mut response = if let Some((from, to)) = range {
        let start = from.parse::<usize>().unwrap_or(len);
        let end = to.parse::<usize>().unwrap_or(len - 1).min(len - 1);
        if start > end || start >= len {
            return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        }
        let mut res = (StatusCode::PARTIAL_CONTENT, wave[start..=end].to_vec()).into_response();
        res.headers_mut().insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{len}")).unwrap(),
        );
        res
    } else {
        wave.to_vec().into_response()
    };
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
    response
        .headers_mut()
        .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response
}

#[tokio::test]
#[ignore = "Run an isolated portable build with two synthetic loopback WAVs and muted Windows outputs."]
async fn portable_active_graph_tracks_the_next_song() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = extract_portable(dir.path()).await?;
    ensure!(root.join("luma.exe").is_file());
    let source = TcpListener::bind("127.0.0.1:0").await?;
    let host = source.local_addr()?;
    let a = format!("http://{host}/a.wav");
    let b = format!("http://{host}/b.wav");
    let wav_a = std::sync::Arc::new(synthetic_wav(440., 18));
    let wav_b = std::sync::Arc::new(synthetic_wav(660., 18));
    let routes = Router::new()
        .route(
            "/a.wav",
            get(move |headers: axum::http::HeaderMap| {
                let wave = wav_a.clone();
                async move { serve_wav(headers, &wave) }
            }),
        )
        .route(
            "/b.wav",
            get(move |headers: axum::http::HeaderMap| {
                let wave = wav_b.clone();
                async move { serve_wav(headers, &wave) }
            }),
        );
    let serving = tokio::spawn(async move { axum::serve(source, routes).await });
    let reserve = TcpListener::bind("127.0.0.1:0").await?;
    let port = reserve.local_addr()?.port();
    let base = format!("http://127.0.0.1:{port}");
    fs::write(root.join("player.json"),json!({"port":port,"volume_self":0.0,"volume_stream":0.0,
        "widget_mode":"off","obs_bridge":false,"crossfade_seconds":5,"switch_fade_ms":5000,"normalize":false,"crossfade_gapless":true}).to_string())?;
    fs::write(
        root.join("playlists.json"),
        json!({"active":"1","lists":[{"id":"1","name":"Fixture","tracks":[
        {"url":a,"title":"Fixture A","duration":18},{"url":b,"title":"Fixture B","duration":18}]}]})
        .to_string(),
    )?;
    fs::write(
        root.join("player_token.json"),
        br#"{"access_token":"local-test"}"#,
    )?;
    drop(reserve);
    let mut child = Command::new(root.join("luma.exe"))
        .arg("--test-quiet-tray")
        .env("LUMA_PORTABLE_TEST", "1")
        .current_dir(&root)
        .env("PATH", r"C:\Windows\System32;C:\Windows")
        .kill_on_drop(true)
        .spawn()?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()?;
    let state = || async {
        Ok::<Value, anyhow::Error>(
            client
                .get(format!("{base}/api/state"))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?,
        )
    };
    let cmd = |data: Value| {
        let client = &client;
        let base = &base;
        async move {
            Ok::<Value, anyhow::Error>(
                client
                    .post(format!("{base}/api/cmd"))
                    .header("X-Luma", "1")
                    .json(&data)
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?,
            )
        }
    };
    // Local file metadata uses the fixture's basename once resolved.
    let title_is = |v: &Value, name: &str| {
        v.as_str().is_some_and(|s| {
            s.eq_ignore_ascii_case(name)
                || s.strip_prefix("Fixture ")
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
    };
    let wait_graph = |out: &'static str, incoming: &'static str| {
        let state = &state;
        async move {
            let mut last = String::new();
            timeout(Duration::from_secs(40), async {
                loop {
                    match state().await {
                        Ok(s) => {
                            let t = &s["active_transition"];
                            let summary =
                                json!({"now":s["now"]["title"],"playing":s["now"]["playing"],
                                "transition":t,"notices":s["notices"]})
                                .to_string();
                            if last != summary {
                                println!("Graph state: {summary}");
                                last = summary;
                            }
                            if title_is(&s["now"]["title"], out)
                                && title_is(&t["title_in"], incoming)
                                && t["ready"] == true
                            {
                                return Ok::<Value, anyhow::Error>(s);
                            }
                        }
                        Err(err) if last.is_empty() => {
                            last = err.to_string();
                            println!("Waiting for player: {err:#}");
                        }
                        Err(_) => {}
                    }
                    sleep(Duration::from_millis(100)).await;
                }
            })
            .await
            .with_context(|| format!("portable graph {out} -> {incoming} was not ready: {last}"))?
        }
    };
    let first = wait_graph("a", "b").await?;
    let instance = first["instance"].clone();
    let descriptor = &first["active_transition"];
    ensure!(
        descriptor.get("preview").is_none(),
        "periodic state leaked report"
    );
    let graph =
        cmd(json!({"cmd":"active_transition","instance":instance,"key":descriptor["key"]})).await?;
    ensure!(
        graph["ok"] == true
            && title_is(&graph["transition"]["preview"]["title_out"], "a")
            && title_is(&graph["transition"]["preview"]["title_in"], "b"),
        "{graph}"
    );
    ensure!(graph["transition"]["preview"]["envelope"].is_array());
    ensure!(graph["transition"]["preview"].get("waveform").is_none());
    // Rewind the same recording without restarting its historical entrance.
    let response =
        cmd(json!({"cmd":"seek","instance":instance,"eid":first["now"]["eid"],"t":0.})).await?;
    ensure!(response["ok"] == true, "{response}");
    let after_seek = timeout(Duration::from_secs(8), async {
        loop {
            let s = state().await?;
            let next = &s["active_transition"];
            if s["now"]["playing"] == true
                && s["now"]["session"] != first["now"]["session"]
                && title_is(&s["now"]["title"], "a")
                && next["ready"] == true
                && next["status"] == "live"
            {
                return Ok::<Value, anyhow::Error>(s);
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .context("saved plan did not return after seek")??;
    ensure!(
        after_seek["active_transition"]["plan_revision"] == descriptor["plan_revision"],
        "same pair was recalculated: {} -> {}",
        descriptor,
        after_seek["active_transition"]
    );
    let after_graph = cmd(json!({"cmd":"active_transition","instance":instance,
        "key":after_seek["active_transition"]["key"]}))
    .await?;
    ensure!(
        after_graph["transition"]["preview"]["envelope"]
            == graph["transition"]["preview"]["envelope"],
        "the retained envelope changed"
    );
    let second = wait_graph("b", "a").await?;
    ensure!(
        second["now"]["transition"]["entry"].is_array(),
        "missing actual Smart entry: {second}"
    );
    ensure!(second["transition_rev"].as_u64().unwrap_or_default() > 0);
    let last = cmd(json!({"cmd":"transition_preview","instance":instance})).await?;
    ensure!(
        title_is(&last["preview"]["title_out"], "a") && title_is(&last["preview"]["title_in"], "b"),
        "{last}"
    );
    // Interrupt Smart through the same HTTP commands as the panel. Its
    // cover can still name B after the first command has committed A.
    let eid = &second["now"]["eid"];
    let skip = cmd(json!({"cmd":"skip","instance":instance,"eid":eid})).await?;
    let destination = &skip["navigation_eid"];
    ensure!(
        skip["ok"] == true && destination.is_number() && destination != eid,
        "{skip}"
    );
    timeout(Duration::from_secs(5), async {
        loop {
            let s = state().await?;
            if &s["now"]["eid"] == destination && s["now"]["playing"] == true {
                ensure!(title_is(&s["now"]["title"], "a"));
                return Ok::<(), anyhow::Error>(());
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .context("Next did not start A")??;
    sleep(Duration::from_millis(70)).await;
    let back =
        cmd(json!({"cmd":"back","instance":instance,"eid":eid,"after_eid":destination})).await?;
    ensure!(
        back["ok"] == true && back["navigation_eid"].is_number(),
        "{back}"
    );
    let resumed = wait_graph("b", "a").await?;
    ensure!(resumed["now"]["eid"] == back["navigation_eid"]);
    let old_key = resumed["active_transition"]["key"].clone();
    let result = cmd(json!({"cmd":"pl_remove","instance":instance,"id":"1","url":a})).await?;
    ensure!(result["ok"] == true, "{result}");
    let stale = cmd(json!({"cmd":"active_transition","instance":instance,"key":old_key})).await?;
    ensure!(
        !title_is(&stale["transition"]["title_in"], "a")
            && stale["transition"].get("preview").is_none(),
        "stale graph served: {stale}"
    );
    close_tray(child.id().context("test process closed")?)?;
    ensure!(
        timeout(Duration::from_secs(5), child.wait())
            .await??
            .success()
    );
    serving.abort();
    Ok(())
}
