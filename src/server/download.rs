//! Independent transfers share one converter and never use the playback cache.
use super::{Server, error, response, restarted, text};
use crate::{i18n, media, music};
use anyhow::{Context, Result, ensure};
use axum::Json;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::watch, time::timeout};

mod batch;
mod folder;
mod load;
mod transfer;

pub(super) type Slot = Arc<Downloads>;

#[derive(Default)]
pub(super) struct Downloads {
    active: Mutex<Vec<(String, watch::Sender<()>)>>,
    ready: Mutex<HashMap<String, batch::Prepared>>,
    saving: Mutex<HashSet<String>>,
    client: Mutex<Option<(String, reqwest::Client)>>,
    converter: tokio::sync::Mutex<()>,
    load: Mutex<load::Load>,
    blocked: Mutex<Option<Instant>>,
    folder: Mutex<Option<(String, std::path::PathBuf)>>,
    picker: tokio::sync::Mutex<()>,
}

pub(super) async fn command(server: &Server, d: &Value) -> Json<Value> {
    let id = text(&d["job"]);
    if d["instance"] != server.app.inner.lock().instance {
        return error(restarted());
    }
    if d["cmd"] == "download_folder" {
        return folder::choose(&server.download).await;
    }
    if id.is_empty() || id.len() > 64 {
        return error(i18n::text("Неверный номер загрузки", "Invalid download ID"));
    }
    if d["cmd"] == "download_cancel" {
        let slot = &server.download;
        let cancelled = slot
            .active
            .lock()
            .iter()
            .any(|(key, tx)| key == id && tx.send(()).is_ok());
        let ticket = slot.ready.lock().remove(id);
        return response(json!({"cancelled":cancelled || ticket.is_some()}));
    }
    let Some(output) = music::Export::parse(d).filter(|_| d["permitted"] == true) else {
        return error(i18n::text(
            "Проверьте формат, качество и право на скачивание",
            "Check the format, quality and permission to download",
        ));
    };
    let route = server.import_settings();
    if d["cmd"] == "download_check" {
        return run(
            &server.download,
            id,
            batch::check(&server.download, d, route, output),
        )
        .await;
    }
    let (source, dir) = {
        let e = server.app.inner.lock();
        let mut dir = e.dir.join("Downloads");
        if let Some(key) = d.get("folder") {
            let folder = server.download.folder.lock();
            let Some((_, path)) = folder.as_ref().filter(|(id, _)| key == id) else {
                return error(i18n::text(
                    "Выберите папку заново",
                    "Select the folder again",
                ));
            };
            dir = path.clone();
        }
        if d["cmd"] == "download_save" {
            (None, dir)
        } else {
            let Some(track) = d["eid"].as_u64().and_then(|eid| e.current_track(eid)) else {
                return error(i18n::text("Трек сменился", "The track changed"));
            };
            let Some(page) = music::fallback::public_page(text(&track["url"])) else {
                return error(i18n::text(
                    "Скачивание доступно для публичных треков YouTube и SoundCloud",
                    "Downloads are available for public YouTube and SoundCloud tracks",
                ));
            };
            if let Err(err) = music::allow(&page, &e.s) {
                return error(err);
            }
            (Some((page, text(&track["title"]).to_owned())), dir)
        }
    };

    run(&server.download, id, async {
        let slot = &server.download;
        if let Some((page, title)) = source {
            let _claim = claim(slot, &page)?;
            let track = music::download_track(&page, text(&route["music_proxy"]), output).await?;
            let _lock = slot.converter.lock().await;
            let name = filename(&title, output != music::Export::Mp3, rand::random());
            let path = export(&dir, &name, &track, output != music::Export::Mp3, None).await?;
            Ok(json!({"path":path,"height":track.meta["height"]}))
        } else {
            let (page, track) = batch::take(slot, d, &route, output)?;
            let _claim = claim(slot, &page)?;
            transfer::save(slot, &dir, &page, track, output, d).await
        }
    })
    .await
}

struct Claim<'a>(&'a Slot, &'a str);
impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.saving.lock().remove(self.1);
    }
}
fn claim<'a>(slot: &'a Slot, page: &'a str) -> Result<Claim<'a>> {
    ensure!(
        slot.saving.lock().insert(page.to_owned()),
        i18n::text(
            "Эта запись уже скачивается",
            "Already downloading this recording"
        )
    );
    Ok(Claim(slot, page))
}

fn failure(err: anyhow::Error) -> Value {
    let msg = err.to_string();
    let rate = matches!(
        err.downcast_ref::<music::Issue>(),
        Some(music::Issue::RateLimit)
    ) || msg.contains("429")
        || msg.to_lowercase().contains("too many requests");
    let restricted = rate || msg.contains("401") || msg.contains("403");
    let retryable = !restricted && music::connection_lost(&err);
    json!({"error":msg,"retryable":retryable,"rateLimited":rate,"restricted":restricted,"restart":err.is::<transfer::Restart>()})
}

async fn run(slot: &Slot, id: &str, save: impl Future<Output = Result<Value>>) -> Json<Value> {
    let (tx, mut cancel) = watch::channel(());
    {
        let mut active = slot.active.lock();
        active.retain(|(_, tx)| !tx.is_closed());
        if active.len() >= 4 || active.iter().any(|(key, _)| key == id) {
            return error(i18n::text(
                "Загрузка уже идёт",
                "A download is already running",
            ));
        }
        active.push((id.into(), tx));
    }
    let task = async {
        loop {
            if slot.blocked.lock().is_some_and(|t| t > Instant::now()) {
                anyhow::bail!(i18n::text(
                    "HTTP 429. Повторите позже.",
                    "HTTP 429. Try again later."
                ));
            }
            let limit = slot.load.lock().limit();
            if slot
                .active
                .lock()
                .iter()
                .filter(|(_, tx)| !tx.is_closed())
                .take(limit)
                .any(|(key, _)| key == id)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        save.await
    };
    let mut data = tokio::select! {
        biased;
        _ = cancel.changed() => json!({"cancelled":true}),
        result = timeout(Duration::from_secs(3600), task) => match result {
            Ok(Ok(data)) => data,
            Ok(Err(err)) => failure(err),
            Err(_) => json!({"error":i18n::text("Время загрузки истекло", "Download timed out")}),
        }
    };
    if data["rateLimited"] == true {
        let mut until = slot.blocked.lock();
        if until.is_none_or(|t| t <= Instant::now()) {
            *until = Some(Instant::now() + Duration::from_secs(60));
        }
    }
    slot.load.lock().finish(&mut data);
    response(data)
}

fn filename(title: &str, video: bool, suffix: u64) -> String {
    let name: String = title
        .chars()
        .take(50)
        .map(|c| {
            if c.is_alphanumeric() || " -_()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ext = if video { "mp4" } else { "mp3" };
    format!("Luma - {} - {:08x}.{ext}", name.trim(), suffix)
}

async fn export(
    dir: &Path,
    name: &str,
    track: &music::Track,
    video: bool,
    local: Option<&[std::path::PathBuf]>,
) -> Result<String> {
    let write_error = i18n::text(
        "Не удалось сохранить файл в выбранной папке",
        "Could not save the file in the selected folder",
    );
    tokio::fs::create_dir_all(dir).await.context(write_error)?;
    load::space(dir, 0)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)
        .context(write_error)?
        .into_temp_path();
    let mut cmd = media::ffmpeg();
    cmd.args(["-xerror", "-abort_on", "empty_output_stream"]);
    let mut leases = Vec::new();
    let mut input =
        |cmd: &mut tokio::process::Command, stream: &music::Stream, index: usize| -> Result<()> {
            cmd.args(["-threads", "1"]);
            if let Some(paths) = local {
                cmd.args([
                    "-protocol_whitelist",
                    "file",
                    "-format_whitelist",
                    "mov,matroska,webm,mp3,ogg,flac,wav,aac,aiff",
                    "-i",
                ])
                .arg(&paths[index]);
                return Ok(());
            }
            // HTTP reconnect resumes at the byte offset for seekable inputs.
            // Do not restart a non-seekable stream or retry access denials.
            cmd.args([
                "-reconnect",
                "1",
                "-reconnect_on_network_error",
                "1",
                "-reconnect_on_http_error",
                "408,500,502,503,504",
                "-reconnect_max_retries",
                "2",
                "-reconnect_delay_max",
                "4",
                "-reconnect_delay_total_max",
                "8",
            ]);
            leases.extend(media::remote(cmd, stream, &track.proxy, 0.)?);
            Ok(())
        };
    input(&mut cmd, &track.audio, 0)?;
    if video {
        let stream = track
            .video
            .as_ref()
            .context(i18n::text("Нет видео для MP4", "No video for MP4"))?;
        if stream.url != track.audio.url {
            input(&mut cmd, stream, 1)?;
            cmd.args(["-map", "1:V:0"]);
        } else {
            cmd.args(["-map", "0:V:0"]);
        }
        cmd.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-f", "mp4"]);
    } else {
        cmd.args(["-vn", "-c:a", "libmp3lame", "-q:a", "2", "-f", "mp3"]);
    }
    let mut child = cmd
        .args([
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-threads",
            "1",
            "-y",
        ])
        .arg(&tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| music::Issue::Dependency(music::helpers::Tool::Ffmpeg))?;
    let status = loop {
        tokio::select! {
            result=child.wait()=>break result?,
            _=tokio::time::sleep(Duration::from_millis(500))=>load::space(dir,0)?,
        }
    };
    ensure!(
        status.success() && tmp.metadata().is_ok_and(|m| m.len() > 0),
        i18n::text(
            "FFmpeg не смог сохранить трек. Проверьте доступность потока и место на диске",
            "FFmpeg could not save the track. Check stream availability and free disk space"
        )
    );
    let path = dir.join(name);
    tmp.persist_noclobber(&path).context(write_error)?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    #[tokio::test]
    async fn reservations_and_rate_limits_apply_across_docks() {
        let slot = Slot::default();
        let first = claim(&slot, "page").unwrap();
        assert!(claim(&slot, "page").is_err());
        assert!(claim(&slot, "different").is_ok());
        drop(first);
        assert!(claim(&slot, "page").is_ok());
        assert_eq!(failure(anyhow::anyhow!("HTTP 429"))["rateLimited"], true);
        let busy = failure(music::Issue::Busy.into());
        assert_eq!(busy["rateLimited"], false);
        assert_eq!(busy["retryable"], false);
        let result = run(&slot, "test", async { Err(music::Issue::RateLimit.into()) })
            .await
            .0;
        assert_eq!(result["restricted"], true);
        assert_eq!(result["limit"], 1);
        assert_eq!(result["rateLimited"], true);
        assert_eq!(
            run(&slot, "next", async { panic!() }).await.0["rateLimited"],
            true
        );
    }

    #[tokio::test]
    async fn stale_or_forged_downloads_do_not_start_tools_and_only_the_owner_can_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(App::new(dir.path()).0);
        let (instance, eid) = {
            let mut e = server.app.inner.lock();
            e.enqueue_manual(json!({"title":"Test","url":"https://example.test/track"}));
            let eid = e.snapshot()["personal_queue"][0]["eid"].clone();
            e.command(&json!({"cmd":"play_now","eid":eid})).unwrap();
            (e.instance, eid)
        };
        let mut d = json!({"cmd":"download","job":"one","instance":instance,"eid":eid,
            "format":"mp3","permitted":true,"url":"https://youtu.be/abcdefghijk"});
        for (k, v) in [
            ("instance", Value::Null),
            ("eid", json!(999)),
            ("format", json!("../mp3")),
            ("permitted", json!(false)),
            ("url", json!("--exec")),
        ] {
            let mut invalid = d.clone();
            invalid[k] = v;
            assert_eq!(command(&server, &invalid).await.0["ok"], false);
        }
        assert!(server.download.active.lock().is_empty());
        let pending = run(&server.download, "one", std::future::pending());
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        assert_eq!(
            run(&server.download, "one", async { panic!() }).await.0["ok"],
            false
        );
        d["cmd"] = json!("download_cancel");
        d["job"] = json!("other");
        assert_eq!(command(&server, &d).await.0["cancelled"], false);
        let second = run(&server.download, "other", std::future::pending());
        tokio::pin!(second);
        assert!(futures_util::poll!(&mut second).is_pending());
        assert_eq!(command(&server, &d).await.0["cancelled"], true);
        assert_eq!(second.await.0["cancelled"], true);
        assert!(futures_util::poll!(&mut pending).is_pending());
        d["job"] = json!("one");
        assert_eq!(command(&server, &d).await.0["cancelled"], true);
        assert_eq!(pending.await.0["cancelled"], true);
        assert_eq!(
            run(&server.download, "two", async {
                Ok(json!({"path":"saved"}))
            })
            .await
            .0["path"],
            "saved"
        );
    }

    #[tokio::test]
    #[ignore = "Requires FFmpeg. Interrupted loopback MP3 with HTTP range support."]
    async fn download_resumes_at_the_missing_byte_after_a_network_drop() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // A non-indexed MP3 reads linearly, so the second range is the
        // reconnect itself instead of an initial seek past a WAV header.
        let sample = media::ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                "anullsrc=d=8",
                "-b:a",
                "320k",
                "-f",
                "mp3",
                "pipe:1",
            ])
            .output()
            .await
            .unwrap();
        assert!(sample.status.success());
        let bytes = sample.stdout;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/audio.mp3", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut offsets = vec![];
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    header.push(socket.read_u8().await.unwrap());
                }
                let header = String::from_utf8(header).unwrap().to_ascii_lowercase();
                let start = header
                    .lines()
                    .find_map(|s| s.strip_prefix("range: bytes="))
                    .and_then(|s| s.split_once('-'))
                    .and_then(|(n, _)| n.parse::<usize>().ok())
                    .unwrap_or(0);
                offsets.push(start);
                if start > 0 {
                    assert!(header.contains("if-range: \"test\""));
                }
                let n = bytes.len();
                let headers = format!(
                    "HTTP/1.1 206 Partial Content\r\nETag: \"test\"\r\nContent-Type: audio/mpeg\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{n}\r\nConnection: close\r\n\r\n",
                    n - start,
                    n - 1
                );
                socket.write_all(headers.as_bytes()).await.unwrap();
                let end = if offsets.len() == 1 { 131072 } else { n };
                socket.write_all(&bytes[start..end]).await.unwrap();
                if end == n {
                    return offsets;
                }
            }
        });
        let track = music::Track {
            initial: None,
            checked: std::time::Instant::now(),
            meta: json!({"title":"resume","resource":["sample","mp3"],"direct":true}),
            site: "localhost".into(),
            audio: music::Stream {
                url,
                headers: String::new(),
            },
            secondary: None,
            video: None,
            proxy: String::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        timeout(
            Duration::from_secs(12),
            transfer::save(
                &Slot::default(),
                dir.path(),
                "fixture",
                track,
                music::Export::Mp3,
                &json!({"batch":"test"}),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(server.await.unwrap(), [0, 131072]);
    }

    #[tokio::test]
    #[ignore = "Requires FFmpeg. Uses only synthetic silence and a loopback test video."]
    async fn local_download_exports_real_audio_and_video_and_cleans_up_errors() {
        use axum::{Router, routing::get};
        let dir = tempfile::tempdir().unwrap();
        let sample = media::ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                "color=size=64x64:duration=1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=d=1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                "-f",
                "matroska",
                "pipe:1",
            ])
            .output()
            .await
            .unwrap();
        assert!(sample.status.success());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/clip", listener.local_addr().unwrap());
        let router = Router::new().route("/clip", get(move || async move { sample.stdout }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut track = music::Track {
            initial: None,
            checked: std::time::Instant::now(),
            meta: Value::Null,
            site: "localhost".into(),
            audio: music::Stream {
                url,
                headers: String::new(),
            },
            secondary: None,
            video: None,
            proxy: String::new(),
        };
        assert!(
            export(dir.path(), "no video", &track, true, None)
                .await
                .is_err()
        );
        for (video, split) in [(false, false), (true, false), (true, true)] {
            let mut stream = track.audio.clone();
            if split {
                stream.url.push_str("?video");
            }
            track.video = Some(stream);
            let path = export(
                dir.path(),
                &filename("../CON:<|> ?*% --exec", video, rand::random()),
                &track,
                video,
                None,
            )
            .await
            .unwrap();
            assert_eq!(Path::new(&path).parent(), Some(dir.path()));
            let mut probe = media::ffmpeg();
            probe.arg("-i").arg(path).args(["-map", "0:a:0"]);
            if video {
                probe.args(["-map", "0:V:0"]);
            }
            let output = probe.args(["-f", "null", "-"]).output().await.unwrap();
            assert!(output.status.success());
        }
        let clone_track = || music::Track {
            initial: None,
            checked: Instant::now(),
            meta: json!({"resource":["fixture","av"],"title":"test","direct":true,"height":64}),
            site: track.site.clone(),
            audio: track.audio.clone(),
            video: track.video.clone(),
            secondary: None,
            proxy: String::new(),
        };
        let batch = tempfile::tempdir().unwrap();
        let options = json!({"batch":"batch1"});
        let out = music::Export::Mp4(720);
        let saved = transfer::save(
            &Slot::default(),
            batch.path(),
            "fixture",
            clone_track(),
            out,
            &options,
        )
        .await
        .unwrap();
        assert!(Path::new(text(&saved["path"])).exists());
        server.abort();
        let cached = transfer::save(
            &Slot::default(),
            batch.path(),
            "fixture",
            clone_track(),
            out,
            &options,
        )
        .await
        .unwrap();
        assert_eq!(cached["cached"], true);
        assert_eq!(cached["path"], saved["path"]);
        assert!(
            export(dir.path(), "failed", &track, false, None)
                .await
                .is_err()
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 3);
    }
}
