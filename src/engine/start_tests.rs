//! Opening a personal track uses the same settings API as the dock.
use super::*;
use tower::ServiceExt;

async fn save_proxy(app: &App, proxy: &str) {
    let instance = app.inner.lock().instance;
    let request = axum::http::Request::post("/api/settings")
        .header("Host", "localhost:8735")
        .header("Origin", "http://localhost:8735")
        .header("Content-Type", "application/json")
        .header("X-Luma", "1")
        .body(axum::body::Body::from(
            json!({"instance":instance, "music_proxy":proxy}).to_string(),
        ))
        .unwrap();
    let result = crate::server::router(app.clone())
        .oneshot(request)
        .await
        .unwrap();
    let body = axum::body::to_bytes(result.into_body(), 65536)
        .await
        .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["ok"], true);
}

#[tokio::test]
async fn saving_a_route_twice_cancels_the_old_lookup_even_for_the_same_address() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let a = "http://127.0.0.1:8123";
    save_proxy(&app, a).await;
    let (generation, id, first) = {
        let mut e = app.inner.lock();
        e.enqueue_manual(track(1));
        e.take_next();
        e.enqueue_manual(track(2));
        let current = e.current.as_ref().unwrap();
        (e.generation, current.id, current.ready.clone())
    };
    // Hold the original resolver before it can return a media address.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let pending = first.get_or_init(|| async {
        rx.await.unwrap();
        Err(music::Unavailable("stale".into()))
    });
    tokio::pin!(pending);
    assert!(futures_util::poll!(&mut pending).is_pending());
    let start = play_current(&app.inner, generation);
    tokio::pin!(start);
    assert!(futures_util::poll!(&mut start).is_pending());
    save_proxy(&app, "http://127.0.0.1:8124").await;
    save_proxy(&app, a).await;
    tx.send(()).unwrap();
    pending.await;
    assert!(
        timeout(Duration::from_secs(1), start)
            .await
            .unwrap()
            .is_none()
    );
    let e = app.inner.lock();
    assert_eq!(e.proxy_revision, 3);
    assert_ne!(generation, e.generation);
    assert_eq!(e.current.as_ref().unwrap().id, id);
    assert!(!Arc::ptr_eq(&first, &e.current.as_ref().unwrap().ready));
    assert!(!e.paused && !e.reconnecting && e.proxy_audio_error.is_none());
    assert_eq!(e.orders.len(), 1);
    assert!(e.notices.is_empty() && replies.try_recv().is_err());
}

#[tokio::test]
async fn saving_a_route_keeps_output_and_reopens_a_pending_manual_choice() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let (generation, target, original) = {
        let mut e = app.inner.lock();
        e.enqueue_manual(track(1));
        e.take_next();
        e.playback.airtime_block(false);
        e.enqueue_manual(track(2));
        let item = e.orders.front().unwrap().clone();
        let original = item.ready.clone();
        e.arm(Mode::Queue, item);
        (e.generation, e.target().unwrap(), original)
    };
    save_proxy(&app, "http://127.0.0.1:8124").await;
    let e = app.inner.lock();
    assert_eq!(e.generation, generation);
    assert_eq!(e.elapsed(), 0.01);
    assert_eq!(e.target(), Some(target));
    let choice = &e.selection.as_ref().unwrap().item;
    assert!(!Arc::ptr_eq(&original, &choice.ready));
    assert_eq!(e.orders.front().unwrap().id, choice.id);
}

// Use one fresh, muted player for each observation. The target listener
// must stay untouched even when an old proxy delivers a late error.
#[tokio::test]
#[ignore = "Windows output, FFmpeg and loopback HTTP only"]
async fn pending_proxy_socket_cannot_win_after_a_route_save() {
    use axum::{Router, response::IntoResponse, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    for (back_to_a, reject) in [(false, false), (true, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _rx) = App::new(dir.path());
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/silence.wav", target.local_addr().unwrap());
        let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let old = format!("http://{}", a.local_addr().unwrap());
        let new = format!("http://{}", b.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let opened = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let delayed = {
            let hits = hits.clone();
            let opened = opened.clone();
            let release = release.clone();
            Router::new().fallback(get(move |headers| {
                let first = hits.fetch_add(1, Ordering::SeqCst) == 0;
                let (opened, release) = (opened.clone(), release.clone());
                async move {
                    if first {
                        opened.notify_one();
                        release.notified().await;
                        if reject {
                            return axum::http::StatusCode::PROXY_AUTHENTICATION_REQUIRED
                                .into_response();
                        }
                    }
                    full(headers).await
                }
            }))
        };
        let other = Router::new().fallback(get(full));
        let sa = tokio::spawn(async move { axum::serve(a, delayed).await.unwrap() });
        let sb = tokio::spawn(async move { axum::serve(b, other).await.unwrap() });
        save_proxy(&app, &old).await;
        let id = {
            let mut e = app.inner.lock();
            e.s["music_sites"] = json!(["127.0.0.1"]);
            e.s["volume_self"] = json!(0.);
            e.s["volume_stream"] = json!(0.);
            e.s["normalize"] = json!(false);
            e.s["crossfade_seconds"] = json!(0);
            e.enqueue_manual(json!({"url":url,"title":"Fixture","duration":3}));
            e.take_next();
            e.current.as_ref().unwrap().id
        };
        let worker = tokio::spawn(run(app.inner.clone()));
        timeout(Duration::from_secs(3), opened.notified())
            .await
            .unwrap();
        save_proxy(&app, &new).await;
        if back_to_a {
            save_proxy(&app, &old).await;
        }
        let wait_until = |at| {
            let inner = app.inner.clone();
            async move {
                timeout(Duration::from_secs(3), async {
                    while inner.lock().playback.played() < at {
                        sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .unwrap()
            }
        };
        // Require fresh audio before delivering the stale response.
        wait_until(0.18).await;
        let before = hits.load(Ordering::SeqCst);
        let generation = app.inner.lock().generation;
        release.notify_one();
        wait_until(0.72).await;
        {
            let e = app.inner.lock();
            assert_eq!(e.generation, generation);
            assert_eq!(e.current.as_ref().unwrap().id, id);
            assert_eq!(e.current.as_ref().unwrap().track().unwrap().proxy, e.proxy);
            assert_eq!(e.session, 1);
            assert!(!e.paused && !e.reconnecting && e.proxy_audio_error.is_none());
            assert!(e.notices.is_empty());
            assert_eq!(before, hits.load(Ordering::SeqCst));
            assert_eq!(before > 1, back_to_a);
            eprintln!(
                "return_to_a={back_to_a} rejection={reject} old_requests={before} elapsed={:.3} session={}",
                e.elapsed(),
                e.session
            );
        }
        assert!(
            timeout(Duration::from_millis(50), target.accept())
                .await
                .is_err()
        );
        worker.abort();
        let _ = worker.await;
        sa.abort();
        sb.abort();
    }
}

#[test]
fn cold_personal_network_failure_holds_once_without_consuming_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let mut e = app.inner.lock();
    e.enqueue_manual(track(1));
    e.enqueue_manual(track(2));
    e.take_next();
    let first = e.current.as_ref().unwrap().id;
    let next = e.orders.front().unwrap().id;
    let error = music::Issue::Network.into();
    assert!(e.retry(0, &error));
    assert!(!e.retry(1, &error));
    assert!(e.paused && !e.reconnecting);
    assert_eq!(e.current.as_ref().unwrap().id, first);
    assert_eq!(e.orders.front().unwrap().id, next);
    assert!(e.log.is_empty() && replies.try_recv().is_err());
    e.command(&json!({"cmd":"pause","eid":first}));
    assert!(!e.paused);
    assert_eq!(e.current.as_ref().unwrap().id, first);
    e.command(&json!({"cmd":"skip","eid":first}));
    if e.current.is_none() {
        e.take_next();
    }
    assert_eq!(e.current.as_ref().unwrap().id, next);
}

#[test]
fn temporary_network_loss_after_personal_output_keeps_the_resume_clock() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let mut e = app.inner.lock();
    e.enqueue_manual(track(1));
    e.take_next();
    e.playback.airtime_block(false);
    let error = music::Issue::Network.into();
    for number in [1, 2, 5, u8::MAX] {
        assert!(e.retry(number, &error));
        assert_eq!(e.elapsed(), 0.01);
        assert!(e.reconnecting && !e.paused);
    }
}

#[test]
fn a_cold_personal_failure_yields_to_a_waiting_order_without_losing_either_item() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let mut e = app.inner.lock();
    e.enqueue_manual(track(1));
    e.take_next();
    let first = e.current.as_ref().unwrap().id;
    let paid = enqueue(&mut e, 2);
    assert!(!e.retry(1, &music::Issue::Network.into()));
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().id, paid);
    assert!(!e.paused && e.log.is_empty() && replies.try_recv().is_err());
    assert_eq!(e.orders.front().unwrap().id, first);
}

#[tokio::test]
async fn expired_proxy_clip_cannot_start_a_decoder_after_a_route_change() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let (eid, original) = {
        let mut e = app.inner.lock();
        let page = "https://www.youtube.com/watch?v=fixture0001";
        let mut item = regression::local(&mut e, Origin::Manual, page.into());
        let track = Arc::get_mut(&mut item.ready)
            .unwrap()
            .get_mut()
            .unwrap()
            .as_mut()
            .unwrap();
        Arc::get_mut(track).unwrap().meta["repeatable"] = json!(true);
        let eid = item.id;
        e.orders.push_back(item);
        e.take_next();
        e.playback.airtime_block(false);
        e.s["widget_mode"] = json!("off");
        assert!(e.active_clip(eid).is_none());
        e.s["widget_mode"] = json!("clip");
        assert!(e.active_clip(eid).is_some());
        assert!(e.active_clip(eid + 1).is_none());
        assert_eq!(e.personal_snapshot()["now"]["clip"], false);
        assert_eq!(e.widget_snapshot()["now"]["clip"], true);
        (eid, e.clip_video.clone())
    };
    // Keep the shared cell occupied so this test never runs a real lookup.
    let held = original.get_or_init(std::future::pending);
    tokio::pin!(held);
    assert!(futures_util::poll!(&mut held).is_pending());
    let consumer = Engine::clip(&app.inner, eid, 0.);
    tokio::pin!(consumer);
    assert!(futures_util::poll!(&mut consumer).is_pending());
    save_proxy(&app, "http://127.0.0.1:8124").await;
    assert!(
        timeout(Duration::from_secs(1), consumer)
            .await
            .unwrap()
            .is_none()
    );
    let e = app.inner.lock();
    assert!(!Arc::ptr_eq(&original, &e.clip_video));
    assert_eq!(e.elapsed(), 0.01);
    assert!(!e.paused);
}

#[tokio::test]
async fn late_route_failure_keeps_played_time_once_and_never_rejects_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    let (generation, id, old) = {
        let mut e = app.inner.lock();
        e.enqueue_manual(track(1));
        e.take_next();
        let current = e.current.as_ref().unwrap();
        (e.generation, current.id, current.ready.clone())
    };
    let (release, wait) = tokio::sync::oneshot::channel();
    let previous = old.get_or_init(|| async {
        wait.await.unwrap();
        Err(music::Unavailable("stale".into()))
    });
    tokio::pin!(previous);
    assert!(futures_util::poll!(&mut previous).is_pending());
    let play = play_current(&app.inner, generation);
    tokio::pin!(play);
    assert!(futures_util::poll!(&mut play).is_pending());
    app.inner.lock().playback.airtime_block(false);
    save_proxy(&app, "http://127.0.0.1:8124").await;
    save_proxy(&app, "").await;
    let fresh = app.inner.lock().current.as_ref().unwrap().ready.clone();
    let next = fresh.get_or_init(std::future::pending);
    tokio::pin!(next);
    assert!(futures_util::poll!(&mut next).is_pending());
    release.send(()).unwrap();
    previous.await;
    assert!(futures_util::poll!(&mut play).is_pending());
    let e = app.inner.lock();
    let current = e.current.as_ref().unwrap();
    assert_eq!(current.id, id);
    assert_eq!(e.position, 0.01);
    assert_eq!(current.heard, 0.01);
    assert_eq!(e.playback.heard(), 0.);
    assert!(e.notices.is_empty() && e.log.is_empty() && replies.try_recv().is_err());
}
