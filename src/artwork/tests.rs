use super::*;
use axum::http::{Request, StatusCode};
use tokio::{net::TcpListener, time::timeout};
use tower::ServiceExt;

#[test]
fn only_known_https_images_can_start_a_request() {
    for url in [
        "https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg",
        "https://i1.sndcdn.com/art.jpg",
        "https://avatars.yandex.net/get-music-content/1",
    ] {
        assert!(cover_url(url).is_some());
    }
    for url in [
        "https://ytimg.com/",
        "https://i.ytimg.com/\nart",
        "https://user:pass@i.ytimg.com/art",
        "https://api.music.yandex.net/account",
        "file:///C:/test.png",
        "http://i.ytimg.com/a.jpg",
        "https://127.0.0.1/art",
        "https://i.ytimg.com.example.org/art",
        "https://fake-ytimg.com/art",
        "https://user@i.ytimg.com/art",
        "https://i1.sndcdn.com:9999/art",
        "https://i.ytimg.com@localhost/art",
    ] {
        assert!(cover_url(url).is_none());
    }
}

const URL: &str = "https://cover-fixture.ytimg.com/cover.jpg";

#[tokio::test]
async fn only_small_complete_raster_responses_are_served() {
    let response = |status, bytes: Vec<u8>| {
        reqwest::Response::from(
            axum::http::Response::builder()
                .status(status)
                .body(reqwest::Body::from(bytes))
                .unwrap(),
        )
    };
    for (bytes, mime) in [
        (b"\xff\xd8\xff".as_slice(), "image/jpeg"),
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"GIF89a", "image/gif"),
        (b"RIFF....WEBP", "image/webp"),
        (b"....ftypavif", "image/avif"),
    ] {
        let image = read(response(200, bytes.to_vec())).await.unwrap();
        assert_eq!((image.0, image.1.as_ref()), (mime, bytes));
    }
    for (status, body) in [
        (200, b"<svg>".as_slice()),
        (200, b"<html>"),
        (200, b"RIFF....WAVE"),
        (302, b"GIF89a"),
        (206, b"GIF89a"),
    ] {
        assert!(read(response(status, body.to_vec())).await.is_none());
    }
    let mut full = vec![0; LIMIT];
    full[..6].copy_from_slice(b"GIF89a");
    assert_eq!(
        read(response(200, full.clone())).await.unwrap().1.len(),
        LIMIT
    );
    full.push(0);
    assert!(read(response(200, full)).await.is_none());
    assert!(Cache::new("invalid").builder().is_none());
}

#[test]
fn cache_bounds_storage_and_releases_abandoned_slots() {
    let cache = Cache::new("");
    let key = |n: usize| Url::parse(&format!("{URL}?id={n}")).unwrap();
    let data = Bytes::from(vec![1; LIMIT]);
    let populate = |i| {
        let slot = cache.slot(&key(i)).unwrap();
        assert!(
            slot.hit
                .set(Hit {
                    until: Instant::now() + Duration::from_secs(60),
                    image: Some(("image/jpeg", data.clone()))
                })
                .is_ok()
        );
        cache.trim();
    };
    for i in 0..4 {
        populate(i);
    }
    let keep = cache.slot(&key(0)).unwrap();
    populate(4);
    assert!(Arc::ptr_eq(&keep, &cache.slot(&key(0)).unwrap()));
    assert_eq!(cache.entries.lock().len(), 4);
    assert!(cache.slot(&key(1)).unwrap().hit.get().is_none());
    let active: Vec<_> = (10..10 + MAX_ENTRIES)
        .map(|i| cache.slot(&key(i)).unwrap())
        .collect();
    assert!(cache.slot(&key(999)).is_none());
    drop(active);
    assert!(cache.slot(&key(999)).is_some());
    assert_eq!(cache.entries.lock().len(), 1);
    let expired = cache.slot(&key(1)).unwrap();
    assert!(
        expired
            .hit
            .set(Hit {
                until: Instant::now(),
                image: None
            })
            .is_ok()
    );
    assert!(!Arc::ptr_eq(&expired, &cache.slot(&key(1)).unwrap()));
}

fn post(src: &str) -> Request<axum::body::Body> {
    local_request("/api/artwork", serde_json::json!({"url":src}))
}

fn local_request(path: &str, data: serde_json::Value) -> Request<axum::body::Body> {
    Request::post(path)
        .header("Host", "localhost:8735")
        .header("Origin", "http://localhost:8735")
        .header("X-Luma", "1")
        .header("Content-Type", "application/json")
        .body(data.to_string().into())
        .unwrap()
}

#[tokio::test]
async fn only_local_views_can_fetch_and_a_route_change_cancels_pending_reads() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _rx) = crate::App::new(dir.path());
    let router = crate::server::router(app.clone());
    for field in ["origin", "x-luma"] {
        let mut req = post(URL);
        req.headers_mut().remove(field);
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }
    let res = router
        .clone()
        .oneshot(post("https://127.0.0.1/private"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    for path in ["/panel", "/widget"] {
        let req = Request::get(path)
            .header("host", "localhost:8735")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = router.clone().oneshot(req).await.unwrap();
        assert_eq!(
            response.headers()["content-security-policy"],
            "img-src 'self' blob: data:"
        );
    }
    let cache = app.inner.lock().artwork.clone();
    let _all = cache.slots.acquire_many(3).await.unwrap();
    let old = router.clone().oneshot(post(URL));
    tokio::pin!(old);
    assert!(futures_util::poll!(&mut old).is_pending());
    assert_eq!(cache.entries.lock().len(), 1);
    let instance = app.inner.lock().instance;
    let req = local_request(
        "/api/settings",
        serde_json::json!({"instance":instance,"music_proxy":"http://127.0.0.1:8080"}),
    );
    let response = router.clone().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    {
        let e = app.inner.lock();
        assert!(!Arc::ptr_eq(&cache, &e.artwork));
        assert_eq!(e.widget_snapshot()["proxy_revision"], 1);
        assert_eq!(e.personal_snapshot()["proxy_revision"], 1);
    }
    assert_eq!(
        timeout(Duration::from_secs(1), old)
            .await
            .unwrap()
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

fn picture(status: u16, wait: &str) -> reqwest::Response {
    axum::http::Response::builder()
        .status(status)
        .header("retry-after", wait)
        .body(reqwest::Body::from("GIF89a"))
        .unwrap()
        .into()
}

#[tokio::test]
async fn throttled_cover_skips_other_sizes_hosts_and_rows_without_touching_music() {
    for status in [429, 503] {
        let cache = Cache::new("invalid");
        let before = crate::music::youtube_budget::blocked_until();
        let calls = std::cell::Cell::new(0);
        for src in [
            "https://i.ytimg.com/vi/abcdefghijk/maxresdefault.jpg",
            "https://i.ytimg.com/vi/abcdefghijk/sddefault.jpg",
            "https://img.youtube.com/vi/abcdefghijk/hqdefault.jpg",
            "https://i2.ytimg.com/vi/lmnopqrstuv/hqdefault.jpg",
        ] {
            let url = cover_url(src).unwrap();
            let response = async {
                calls.set(calls.get() + 1);
                Some(picture(status, "60"))
            };
            assert!(cache.download(&url, response).await.is_none());
        }
        eprintln!("cover HTTP {status} mock requests {}", calls.get());
        assert_eq!(calls.get(), 1);
        assert_eq!(crate::music::youtube_budget::blocked_until(), before);
        let other = cover_url("https://i.scdn.co/image/a").unwrap();
        assert!(
            cache
                .download(&other, async { Some(picture(200, "0")) })
                .await
                .is_some()
        );
    }
}

#[tokio::test]
async fn a_cover_pause_releases_the_waiting_queue_and_survives_route_changes() {
    let cache = Cache::new("invalid");
    let held = cache.slots.acquire_many(3).await.unwrap();
    let mut waiting = std::pin::pin!(cache.get(URL));
    assert!(futures_util::poll!(&mut waiting).is_pending());
    let date = httpdate::fmt_http_date(std::time::SystemTime::now() + Duration::from_secs(90));
    let reply = picture(503, &date);
    assert!(
        cache
            .youtube
            .response(reply.status(), reply.headers())
            .is_err()
    );
    assert!(matches!(
        futures_util::poll!(&mut waiting),
        std::task::Poll::Ready(None)
    ));
    assert!(cache.client.get().is_none());
    drop(held);
    let switched = cache.reroute("invalid-2");
    let back = switched.reroute("invalid");
    for view in [&cache, &switched, &back] {
        assert!((88..=90).contains(&view.retry_seconds(URL).unwrap()));
        assert!(view.get(URL).await.is_none());
        assert!(view.client.get().is_none());
        assert_eq!(view.retry_seconds("https://i.scdn.co/image/a"), None);
        assert_eq!(view.retry_seconds("http://i.ytimg.com/invalid"), None);
    }
}

#[tokio::test]
async fn a_local_artwork_refusal_reports_the_pause_without_evicting_ready_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let router = crate::server::router(app.clone());
    let cache = Cache::new("invalid");
    app.inner.lock().artwork = cache.clone();
    let slot = cache.slot(&cover_url(URL).unwrap()).unwrap();
    assert!(
        slot.hit
            .set(Hit {
                until: Instant::now() + Duration::from_secs(30),
                image: Some(("image/gif", Bytes::from_static(b"GIF89a")))
            })
            .is_ok()
    );
    let url = cover_url("https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg").unwrap();
    cache
        .download(&url, async { Some(picture(429, "60")) })
        .await;
    let refused = router.clone().oneshot(post(url.as_str())).await.unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        (59..=60).contains(
            &refused.headers()["retry-after"]
                .to_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        )
    );
    assert_eq!(
        router.oneshot(post(URL)).await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(cache.entries.lock().len(), 1);
    assert!(cache.client.get().is_none());
}

#[tokio::test]
async fn rejected_proxy_is_not_retried_for_each_view() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cache = Cache::new(&format!("http://demo:test@{}", proxy.local_addr().unwrap()));
    let refusal = async {
        let (mut io, _) = proxy.accept().await.unwrap();
        let mut buf = [0; 1024];
        let n = io.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"CONNECT cover-fixture.ytimg.com:443 HTTP/"));
        io.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
    };
    timeout(Duration::from_secs(2), async {
        let (a, b, ()) = tokio::join!(cache.get(URL), cache.get(URL), refusal);
        assert!(a.is_none() && b.is_none() && cache.get(URL).await.is_none());
        assert!(
            timeout(Duration::from_millis(50), proxy.accept())
                .await
                .is_err()
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn closing_one_view_keeps_the_other_views_tunnel_alive() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cache = Cache::new(&format!("http://{}", proxy.local_addr().unwrap()));
    let mut obs = Box::pin(cache.get(URL));
    let mut dock = Box::pin(cache.get(URL));
    timeout(Duration::from_secs(2), async {
        let (mut client, _) = tokio::select! {
            _ = &mut obs => panic!("request finished before CONNECT"),
            incoming = proxy.accept() => incoming.unwrap(),
        };
        let read = async {
            let mut reader = BufReader::new(&mut client);
            let mut line = String::new();
            while !line.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
            }
            assert!(line.starts_with("CONNECT cover-fixture.ytimg.com:443 HTTP/"));
        };
        tokio::select! {
            _ = &mut obs => panic!("request finished before proxy response"),
            _ = read => {}
        }
        assert!(futures_util::poll!(&mut dock).is_pending());
        drop(obs);
        let refusal = b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        client.write_all(refusal).await.unwrap();
        tokio::select! {
            _ = proxy.accept() => panic!("the dock opened a second connection"),
            result = &mut dock => assert!(result.is_none()),
        }
    })
    .await
    .unwrap();
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Windows and OpenSSL from Git for Windows. Private loopback proxy and ephemeral test CA only."]
async fn artwork_route_shares_one_authenticated_tunnel_between_native_and_web_clients() {
    use crate::music::proxy::loopback::{destination, identities};
    let dir = tempfile::tempdir().unwrap();
    let (_client, tls) = identities(dir.path());
    let ca = std::fs::read(dir.path().join("root.crt")).unwrap();
    for secure in [false, true] {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let scheme = if secure { "https" } else { "http" };
        let route = format!("{scheme}://demo:test@{}", proxy.local_addr().unwrap());
        let (app, _rx) = crate::App::new(dir.path());
        let cache = Cache::new(&route);
        let client = cache
            .builder()
            .unwrap()
            .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
            .build()
            .unwrap();
        assert!(cache.client.set(Some(client)).is_ok());
        app.inner.lock().artwork = cache.clone();
        let router = crate::server::router(app);
        let image = include_bytes!("../../web/icon.png");
        let serve = async {
            let (io, _) = proxy.accept().await.unwrap();
            let target = "cover-fixture.ytimg.com:443";
            let mut header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                image.len()
            )
            .into_bytes();
            header.extend_from_slice(image);
            if secure {
                destination(&tls, tls.accept(io).await.unwrap(), target, &header).await
            } else {
                destination(&tls, io, target, &header).await
            }
        };
        let request = || router.clone().oneshot(post(URL));
        timeout(Duration::from_secs(5), async {
            let (panel, obs, desktop, native, seen) =
                tokio::join!(request(), request(), request(), cache.get(URL), serve);
            assert!(seen.starts_with("GET /cover.jpg HTTP/1.1"));
            let (_, expected) = native.unwrap();
            assert_eq!(expected.as_ref(), image);
            for res in [panel, obs, desktop, request().await] {
                let res = res.unwrap();
                assert_eq!(res.status(), 200);
                assert_eq!(res.headers()["content-type"], "image/png");
                assert_eq!(res.headers()["cache-control"], "no-store");
                assert_eq!(res.headers()["x-content-type-options"], "nosniff");
                assert_eq!(
                    axum::body::to_bytes(res.into_body(), LIMIT).await.unwrap(),
                    expected
                );
            }
            assert!(
                timeout(Duration::from_millis(60), proxy.accept())
                    .await
                    .is_err()
            );
        })
        .await
        .unwrap();
    }
}
