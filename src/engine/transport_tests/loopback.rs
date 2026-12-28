//! Run one at a time on Windows with an output device. All sources are
//! loopback silence and both Luma gains are zero before opening a device.
use super::*;
use axum::routing::get;

struct Panel {
    http: reqwest::Client,
    origin: String,
    instance: Value,
}

impl Panel {
    async fn command(&self, cmd: &str, eid: u64, seek: Option<f64>) -> Value {
        let mut data = json!({"cmd":cmd,"instance":self.instance,"eid":eid});
        if let Some(t) = seek {
            data["t"] = json!(t);
        }
        self.http
            .post(format!("{}/api/cmd", self.origin))
            .header("X-Luma", "1")
            .header("Origin", &self.origin)
            .json(&data)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn toggle(&self, id: u64) {
        let r = self.command("pause", id, None).await;
        assert_eq!(r["ok"], true, "{r}");
    }

    async fn state(&self) -> Value {
        self.http
            .get(format!("{}/api/state", self.origin))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

async fn wait_until(inner: &Shared, condition: impl Fn(&Engine) -> bool) {
    timeout(Duration::from_secs(8), async {
        while !condition(&inner.lock()) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Timed out: {}", inner.lock().snapshot()["now"]));
}

#[tokio::test]
#[ignore = "Muted main and mirror outputs, FFmpeg and loopback HTTP"]
async fn panel_transport_keeps_one_decoder_and_one_request_credit() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");
    let inner = app.inner.clone();
    let (manual, request, key, instance) = {
        let mut e = inner.lock();
        e.s["port"] = json!(port);
        e.s["volume_self"] = json!(0.);
        e.s["volume_stream"] = json!(0.);
        e.s["device_stream"] = json!(crate::audio::devices()[0]);
        e.s["music_sites"] = json!(["127.0.0.1"]);
        e.s["normalize"] = json!(false);
        e.s["switch_fade_ms"] = json!(0);
        e.s["crossfade_seconds"] = json!(0);
        let item = regression::local(&mut e, Origin::Manual, format!("{origin}/a.wav"));
        let queued = regression::local(
            &mut e,
            Origin::Order("local-request".into()),
            format!("{origin}/b.wav"),
        );
        let result = (item.id, queued.id, item.audio_key(), json!(e.instance));
        e.select_entry(item, 0.);
        e.orders.push_back(queued);
        e.paused = true;
        result
    };
    let routes = crate::server::router(app)
        .route("/a.wav", get(full))
        .route("/b.wav", get(full));
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let worker = tokio::spawn(run(inner.clone()));
    let panel = Panel {
        http: reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap(),
        origin,
        instance,
    };
    let initial = panel.state().await;
    assert_eq!(initial["paused"], true);
    assert_eq!(initial["now"]["eid"], manual);
    panel.toggle(manual).await;
    wait_until(&inner, |e| {
        e.playback.played() > 0.18 && e.cache.file(&key).is_some()
    })
    .await;
    let first = inner.lock().session;
    panel.toggle(manual).await;
    assert_eq!(panel.state().await["paused"], true);
    sleep(Duration::from_millis(20)).await;
    panel.toggle(manual).await;
    sleep(Duration::from_millis(160)).await;
    let active = panel.state().await;
    assert_eq!(active["now"]["session"], first);
    assert_eq!(active["now"]["playing"], true);
    assert_eq!(inner.lock().playback.inserted_silence(), 0);

    panel.toggle(manual).await;
    assert_eq!(panel.command("seek", manual, Some(2.4)).await["ok"], true);
    assert_eq!(panel.state().await["now"]["elapsed"], 2.4);
    panel.toggle(manual).await;
    wait_until(&inner, |e| e.elapsed() >= 2.6).await;
    let at = inner.lock().elapsed();
    panel.toggle(manual).await;
    wait_until(&inner, |e| e.paused && !e.playback.pausing()).await;
    let parked = inner.lock().position;
    assert!((parked - at - 0.1).abs() < 0.04);
    sleep(Duration::from_millis(120)).await;
    assert_eq!(panel.state().await["now"]["elapsed"], parked);
    panel.toggle(manual).await;
    wait_until(&inner, |e| e.playback.live()).await;
    assert_eq!(inner.lock().position, parked);
    eprintln!("HTTP pause at {at:.4}, resumed at {parked:.4}, rapid reversal kept session {first}");

    wait_until(&inner, |e| {
        e.current.as_ref().is_some_and(|c| c.id == request) && e.playback.heard() > 2.6
    })
    .await;
    assert_eq!(panel.command("pause", manual, None).await["ok"], false);
    let stream = inner.lock().playback.clone();
    panel.toggle(request).await;
    wait_until(&inner, |e| e.paused && !e.playback.pausing()).await;
    {
        let e = inner.lock();
        assert_eq!(e.current.as_ref().unwrap().heard, stream.heard());
        assert_eq!(e.position, stream.resume_position());
        assert_eq!(stream.played(), stream.heard());
        assert!(replies.try_recv().is_err());
        eprintln!(
            "HTTP request paused at {:.4}, mirror credited {:.4}",
            e.position,
            stream.heard()
        );
    }
    let (other, cursor) = {
        let mut e = inner.lock();
        let next = regression::local(
            &mut e,
            Origin::Order("other".into()),
            format!("{}/a.wav", panel.origin),
        );
        let id = next.id;
        e.orders.push_back(next);
        (id, e.position)
    };
    assert!(cursor > 2.5);
    assert_eq!(panel.command("play_now", other, None).await["ok"], true);
    wait_until(&inner, |e| {
        e.current.as_ref().is_some_and(|c| c.id == request) && e.playback.live()
    })
    .await;
    assert_eq!(inner.lock().position, cursor);
    eprintln!("HTTP request returned after another order at {cursor:.4}");
    assert_eq!(replies.try_recv().unwrap(), ("other".into(), true));
    let reply = timeout(Duration::from_secs(8), replies.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply, ("local-request".into(), true));
    assert!(replies.try_recv().is_err());
    assert_eq!(inner.lock().previous.len(), 3);
    worker.abort();
    server.abort();
}
