//! One cancellable export per player, independent of the playback cache.
use super::{Server, error, response, restarted, text};
use crate::{i18n, media, music};
use anyhow::{Context, Result, ensure};
use axum::Json;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::{sync::watch, time::timeout};

pub(super) type Slot = Arc<Mutex<Option<(String, watch::Sender<()>)>>>;

pub(super) async fn command(server: &Server, d: &Value) -> Json<Value> {
    let id = text(&d["job"]);
    let (page, title, proxy, dir) = {
        let e = server.app.inner.lock();
        if d["instance"] != e.instance {
            return error(restarted());
        }
        if id.is_empty() || id.len() > 64 {
            return error(i18n::text("Неверный номер загрузки", "Invalid download ID"));
        }
        if d["cmd"] == "download_cancel" {
            let slot = server.download.lock();
            let cancelled = slot
                .as_ref()
                .is_some_and(|(key, tx)| key == id && tx.send(()).is_ok());
            return response(json!({"cancelled":cancelled}));
        }
        if d["permitted"] != true || !matches!(text(&d["format"]), "mp3" | "mp4") {
            return error(i18n::text(
                "Проверьте формат и право на скачивание",
                "Check the format and permission to download",
            ));
        }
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
        (
            page,
            text(&track["title"]).to_owned(),
            text(&e.s["music_proxy"]).to_owned(),
            e.dir.join("Downloads"),
        )
    };

    let video = d["format"] == "mp4";
    run(&server.download, id, async {
        let track = music::download_track(&page, &proxy, video).await?;
        export(&dir, &title, &track, video).await
    })
    .await
}

async fn run(slot: &Slot, id: &str, save: impl Future<Output = Result<String>>) -> Json<Value> {
    let (tx, mut cancel) = watch::channel(());
    {
        let mut slot = slot.lock();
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
            Ok(Ok(path)) => response(json!({"path":path})),
            Ok(Err(err)) => error(err),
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
        "Не удалось сохранить файл в папке Downloads",
        "Could not save the file in Downloads",
    );
    tokio::fs::create_dir_all(dir).await.context(write_error)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)
        .context(write_error)?
        .into_temp_path();
    let mut cmd = media::ffmpeg();
    cmd.args(["-xerror", "-abort_on", "empty_output_stream"]);
    media::remote(&mut cmd, &track.audio, &track.proxy, 0.);
    if video {
        let stream = track
            .video
            .as_ref()
            .context(i18n::text("Нет видео для MP4", "No video for MP4"))?;
        if stream.url != track.audio.url {
            media::remote(&mut cmd, stream, &track.proxy, 0.);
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
        assert!(server.download.lock().is_none());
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
            run(&server.download, "two", async { Ok("saved".into()) })
                .await
                .0["path"],
            "saved"
        );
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
