//! One cancellable export per player, independent of the playback cache.
use super::{Server, error, response, restarted, text};
use crate::{i18n, media, music};
use anyhow::{Context, Result, ensure};
use axum::Json;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::{sync::watch, time::timeout};

mod batch;
mod folder;

pub(super) type Slot = Arc<Downloads>;

#[derive(Default)]
pub(super) struct Downloads {
    active: Mutex<Option<(String, watch::Sender<()>)>>,
    ready: Mutex<Option<batch::Prepared>>,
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
        let slot = server.download.active.lock();
        let cancelled = slot
            .as_ref()
            .is_some_and(|(key, tx)| key == id && tx.send(()).is_ok());
        return response(json!({"cancelled":cancelled}));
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
            batch::check(&server.download, text(&d["query"]).trim(), route, output),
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
        let (track, title) = if let Some((page, title)) = source {
            (
                music::download_track(&page, text(&route["music_proxy"]), output).await?,
                title,
            )
        } else {
            let track = batch::take(&server.download, d, &route, output)?;
            let title = text(&track.meta["title"]).to_owned();
            (track, title)
        };
        let path = export(&dir, &title, &track, output != music::Export::Mp3).await?;
        Ok(json!({"path":path,"height":track.meta["height"]}))
    })
    .await
}

async fn run(slot: &Slot, id: &str, save: impl Future<Output = Result<Value>>) -> Json<Value> {
    let (tx, mut cancel) = watch::channel(());
    {
        let mut slot = slot.active.lock();
        // Dropping the HTTP request also releases the slot.
        if slot.as_ref().is_some_and(|(_, tx)| !tx.is_closed()) {
            return error(i18n::text(
                "Загрузка уже идёт",
                "A download is already running",
            ));
        }
        *slot = Some((id.into(), tx));
    }
    tokio::select! {
        biased;
        _ = cancel.changed() => response(json!({"cancelled":true})),
        result = timeout(Duration::from_secs(900), save) => match result {
            Ok(Ok(data)) => response(data),
            Ok(Err(err)) => response(json!({"error":err.to_string(),"retryable":music::connection_lost(&err)})),
            Err(_) => error(i18n::text("Время загрузки истекло", "Download timed out")),
        }
    }
}

fn filename(title: &str, video: bool) -> String {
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
    format!(
        "Luma - {} - {:08x}.{ext}",
        name.trim(),
        rand::random::<u32>()
    )
}

async fn export(dir: &Path, title: &str, track: &music::Track, video: bool) -> Result<String> {
    let write_error = i18n::text(
        "Не удалось сохранить файл в выбранной папке",
        "Could not save the file in the selected folder",
    );
    tokio::fs::create_dir_all(dir).await.context(write_error)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)
        .context(write_error)?
        .into_temp_path();
    let mut cmd = media::ffmpeg();
    cmd.args(["-xerror", "-abort_on", "empty_output_stream"]);
    let input = |cmd: &mut tokio::process::Command, stream: &music::Stream| {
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
        media::remote(cmd, stream, &track.proxy, 0.);
    };
    input(&mut cmd, &track.audio);
    if video {
        let stream = track
            .video
            .as_ref()
            .context(i18n::text("Нет видео для MP4", "No video for MP4"))?;
        if stream.url != track.audio.url {
            input(&mut cmd, stream);
            cmd.args(["-map", "1:V:0"]);
        } else {
            cmd.args(["-map", "0:V:0"]);
        }
        cmd.args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-f", "mp4"]);
    } else {
        cmd.args(["-vn", "-c:a", "libmp3lame", "-q:a", "2", "-f", "mp3"]);
    }
    let status = cmd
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
        .status()
        .await
        .context(i18n::text(
            "Не удалось запустить FFmpeg",
            "Could not start FFmpeg",
        ))?;
    ensure!(
        status.success() && tmp.metadata().is_ok_and(|m| m.len() > 0),
        i18n::text(
            "FFmpeg не смог сохранить трек. Проверьте доступность потока и место на диске",
            "FFmpeg could not save the track. Check stream availability and free disk space"
        )
    );
    let path = dir.join(filename(title, video));
    tmp.persist_noclobber(&path).context(write_error)?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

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
        assert!(server.download.active.lock().is_none());
        let pending = run(&server.download, "one", std::future::pending());
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        assert_eq!(
            run(&server.download, "other", async { panic!() }).await.0["ok"],
            false
        );
        d["cmd"] = json!("download_cancel");
        d["job"] = json!("other");
        assert_eq!(command(&server, &d).await.0["cancelled"], false);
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
                let header = String::from_utf8(header).unwrap();
                let start = header
                    .lines()
                    .find_map(|s| s.strip_prefix("Range: bytes="))
                    .and_then(|s| s.split_once('-'))
                    .and_then(|(n, _)| n.parse::<usize>().ok())
                    .unwrap_or(0);
                offsets.push(start);
                let n = bytes.len();
                let headers = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{n}\r\nConnection: close\r\n\r\n",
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
        let dir = tempfile::tempdir().unwrap();
        timeout(
            Duration::from_secs(12),
            export(dir.path(), "resume", &track, false),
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
        assert!(export(dir.path(), "no video", &track, true).await.is_err());
        for (video, split) in [(false, false), (true, false), (true, true)] {
            let mut stream = track.audio.clone();
            if split {
                stream.url.push_str("?video");
            }
            track.video = Some(stream);
            let path = export(dir.path(), "../CON:<|> ?*% --exec", &track, video)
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
        server.abort();
        assert!(export(dir.path(), "failed", &track, false).await.is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 3);
    }
}
