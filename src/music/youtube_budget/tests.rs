use super::*;
use std::cell::Cell;

#[test]
fn backoff_respects_both_http_forms_and_never_opens_early() {
    let now = Instant::now();
    let epoch = SystemTime::UNIX_EPOCH;
    assert_eq!(retry_after("300", epoch), Some(Duration::from_secs(300)));
    assert_eq!(
        retry_after("Thu, 01 Jan 1970 00:05:00 GMT", epoch),
        Some(Duration::from_secs(300))
    );
    assert_eq!(retry_after("tomorrow", epoch), None);
    let mut clock = Clock::default();
    for n in [15, 30, 60, 120, 240, 240] {
        clock.reject(now, None, Duration::from_secs(1));
        assert!(clock.check(now + Duration::from_secs(n)).is_err());
        assert!(clock.check(now + Duration::from_secs(n + 1)).is_ok());
    }
    clock.reject(now, Some(Duration::from_secs(600)), Duration::ZERO);
    clock.reject(now, None, Duration::ZERO);
    assert!(clock.check(now + Duration::from_secs(599)).is_err());
    assert!(clock.check(now + Duration::from_secs(600)).is_ok());
}

#[test]
fn helper_limits_preserve_the_http_date() {
    let message =
        "HTTP Error 503: Service Unavailable\r\nretry-AFTER: Thu, 01 Jan 1970 00:05:00 GMT";
    assert!(reports_limit(message));
    assert_eq!(
        retry_header(message, SystemTime::UNIX_EPOCH),
        Some(Duration::from_secs(300))
    );
    assert_eq!(
        retry_header(
            "Retry-After: 2\n[https] Retry-After: 180\nRetry-After: 3",
            SystemTime::UNIX_EPOCH
        ),
        Some(Duration::from_secs(180))
    );
    assert!(reports_limit("[https] Server returned 429"));
    assert!(reports_limit(
        "HTTP Error 503\n[https @ 123] Retry-After: 150"
    ));
    assert!(!reports_limit("WARNING: playlist titled Too Many Requests"));
    assert!(!reports_limit("HTTP Error 503: Service Unavailable"));
    assert!(!reports_limit("HTTP Error 403: Forbidden"));
}

#[tokio::test]
async fn concurrent_metadata_shares_success_until_expiry_and_isolates_routes() {
    let index = Index::default();
    let calls = Cell::new(0);
    let read = |route| {
        cached(
            &index,
            METADATA_LIMIT,
            ("id".into(), route),
            async {
                calls.set(calls.get() + 1);
                tokio::task::yield_now().await;
                Ok(serde_json::json!({"title":"local"}))
            },
            |_| true,
        )
    };
    let (a, b) = tokio::join!(read(1), read(1));
    assert_eq!(a.unwrap(), b.unwrap());
    read(1).await.unwrap();
    assert_eq!(calls.get(), 1);
    read(2).await.unwrap();
    assert_eq!(calls.get(), 2);
    let expired = OnceCell::new_with(Some((Instant::now() - TTL, Ok(Value::Null))));
    index.lock().insert(("id".into(), 1), Arc::new(expired));
    read(1).await.unwrap();
    assert_eq!(calls.get(), 3);
}

#[tokio::test]
async fn concurrent_failures_are_shared_but_later_requests_can_retry() {
    let index = Index::default();
    let calls = Cell::new(0);
    let read = || {
        cached(
            &index,
            1,
            ("test".into(), 1),
            async {
                calls.set(calls.get() + 1);
                tokio::task::yield_now().await;
                Err::<Value, _>(Issue::Restricted.into())
            },
            |_| true,
        )
    };
    let (a, b) = tokio::join!(read(), read());
    for result in [a, b] {
        assert_eq!(
            result.unwrap_err().downcast_ref::<Issue>(),
            Some(&Issue::Restricted)
        );
    }
    assert_eq!(calls.get(), 1);
    assert!(index.lock().is_empty());
    assert!(read().await.is_err());
    assert_eq!(calls.get(), 2);
}

#[tokio::test]
async fn one_pending_key_leaves_room_for_a_click_without_retaining_unbounded_callers() {
    let index = Index::default();
    let lookup = || {
        cached(
            &index,
            1,
            ("same".into(), 1),
            std::future::pending::<Result<Value>>(),
            |_| true,
        )
    };
    let mut group = (0..MAX_WAITING)
        .map(|_| Box::pin(lookup()))
        .collect::<Vec<_>>();
    for task in &mut group {
        assert!(futures_util::poll!(task).is_pending());
    }
    let mut click = std::pin::pin!(super::super::URGENT.scope(None, lookup()));
    assert!(futures_util::poll!(&mut click).is_pending());
    let mut extra = std::pin::pin!(lookup());
    let failure = futures_util::poll!(&mut extra);
    assert!(matches!(failure, std::task::Poll::Ready(Err(e))
        if e.downcast_ref::<Issue>() == Some(&Issue::Busy)));
    group.truncate(MAX_WAITING - 2);
    let mut again = std::pin::pin!(lookup());
    assert!(futures_util::poll!(&mut again).is_pending());
}

#[tokio::test]
async fn cover_starts_are_spaced_and_a_late_success_does_not_clear_a_pause() {
    let gate = Throttle::default();
    let slots = Semaphore::new(3);
    let first = gate.cover_slot(&slots).await.unwrap();
    let entered = Instant::now();
    let second = gate.cover_slot(&slots).await.unwrap();
    let gap = entered.elapsed();
    assert!(gap >= COVER_STEP - Duration::from_millis(3));
    let mut waiting = std::pin::pin!(gate.cover_slot(&slots));
    assert!(futures_util::poll!(&mut waiting).is_pending());
    assert!(
        gate.response(StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new())
            .is_err()
    );
    assert!(matches!(
        futures_util::poll!(&mut waiting),
        std::task::Poll::Ready(None)
    ));
    let until = gate.blocked_until().unwrap();
    assert!(until >= entered + Duration::from_secs(15));
    gate.response(StatusCode::OK, &HeaderMap::new()).unwrap();
    assert_eq!(gate.blocked_until(), Some(until));
    assert_eq!(slots.available_permits(), 1);
    drop((first, second));
    gate.clock.lock().blocked = Some(Instant::now());
    assert!(gate.cover_slot(&slots).await.is_some());
    gate.response(StatusCode::OK, &HeaderMap::new()).unwrap();
    assert_eq!(gate.clock.lock().strikes, 0);
    eprintln!("mock cover gap {gap:?}");
}

#[tokio::test]
#[ignore = "Isolated mock of provider admission under saturation"]
async fn a_late_limit_wakes_queued_lookups_before_a_permit_is_released() {
    use super::super::{URGENT, run_extractor};
    reset_for_fixture();
    let a = enter().await.unwrap();
    let b = enter().await.unwrap();
    let urgent = URGENT.scope(None, enter()).await.unwrap();
    let lookup = || run_extractor("ytsearch5:waiting", "", &[], std::path::PathBuf::new());
    let mut background = std::pin::pin!(lookup());
    let mut click = std::pin::pin!(URGENT.scope(None, lookup()));
    assert!(futures_util::poll!(&mut background).is_pending());
    assert!(futures_util::poll!(&mut click).is_pending());
    let started = Instant::now();
    ResponseLog::default().inspect("HTTP Error 429\nRetry-After: 180");
    let outcome = tokio::time::timeout(Duration::from_millis(200), async {
        tokio::join!(&mut background, &mut click)
    })
    .await;
    eprintln!(
        "queued background and click after late 429 {:?}",
        started.elapsed()
    );
    let (left, right) = outcome.expect("waiting for an occupied slot after 429");
    for result in [left, right] {
        assert_eq!(
            result.unwrap_err().downcast_ref::<Issue>(),
            Some(&Issue::RateLimit)
        );
    }
    assert_eq!(ALL.available_permits(), 0);
    assert_eq!(WAITING.available_permits(), MAX_WAITING);
    drop((a, b, urgent));
    reset_for_fixture();

    // A provider slot may already have been granted to a task waiting
    // for a shared extractor, or for permission to start its next call.
    let slot = Semaphore::new(0);
    let acquire = || async { Ok(slot.acquire().await?) };
    let mut queued = std::pin::pin!(admit(true, acquire()));
    let mut other = std::pin::pin!(admit(false, acquire()));
    let covers = Throttle::default();
    let mut image = std::pin::pin!(covers.cover_slot(&slot));
    assert!(futures_util::poll!(&mut image).is_pending());
    let _turn = PROVIDER.turn.lock().await;
    let mut delayed = std::pin::pin!(admit(true, async { Ok(()) }));
    assert!(futures_util::poll!(&mut queued).is_pending());
    assert!(futures_util::poll!(&mut other).is_pending());
    assert!(futures_util::poll!(&mut delayed).is_pending());
    assert_eq!(BACKGROUND.available_permits(), 0);
    let mut log = ResponseLog::default();
    log.inspect("HTTP Error 503");
    assert!(futures_util::poll!(&mut delayed).is_pending());
    log.inspect("Retry-After: 150");
    assert!(matches!(
        futures_util::poll!(&mut image),
        std::task::Poll::Ready(None)
    ));
    assert_eq!(covers.cover_pause(), blocked_until());
    assert!(
        matches!(futures_util::poll!(&mut queued), std::task::Poll::Ready(Err(e)) if is_limited(&e))
    );
    assert!(
        matches!(futures_util::poll!(&mut delayed), std::task::Poll::Ready(Err(e)) if is_limited(&e))
    );
    assert_eq!(BACKGROUND.available_permits(), 2);
    assert!(futures_util::poll!(&mut other).is_pending());
    slot.add_permits(1);
    assert!(other.await.is_ok());
    // This old response can deliver another header after the original
    // pause ended. Only a genuine extension may interrupt a new caller.
    PROVIDER.clock.lock().blocked = Some(Instant::now());
    let mut next = std::pin::pin!(admit(true, async { Ok(()) }));
    assert!(futures_util::poll!(&mut next).is_pending());
    log.inspect("Retry-After: 0");
    assert!(blocked_until().is_none());
    assert!(futures_util::poll!(&mut next).is_pending());
    log.inspect("Retry-After: Thu, 01 Jan 1970 00:05:00 GMT");
    assert!(futures_util::poll!(&mut next).is_pending());
    log.inspect("Retry-After: 60");
    assert!(
        matches!(futures_util::poll!(&mut next), std::task::Poll::Ready(Err(e)) if is_limited(&e))
    );
    reset_for_fixture();
    ResponseLog::default().inspect("HTTP Error 429\nRetry-After: 0");
    assert!(blocked_until().is_some());
    reset_for_fixture();
}

#[tokio::test]
#[ignore = "Isolated mock of provider refusals during an active search"]
async fn a_shared_search_stops_waiting_on_a_refusal_but_keeps_the_owner_and_ready_hits() {
    use super::super::URGENT;

    for status in [429, 503] {
        reset_for_fixture();
        let query = format!("ytsearch5:shared refusal {status}");
        let query = query.as_str();
        let (finish, release) = tokio::sync::oneshot::channel();
        let mut owner = std::pin::pin!(listing(query, "", false, async {
            release.await.unwrap();
            Ok((
                String::new(),
                vec![serde_json::json!({"url":"https://www.youtube.com/watch?v=fixture0074"})],
                true,
                false,
            ))
        }));
        let click = || {
            URGENT.scope(
                None,
                listing(query, "", false, async {
                    panic!("duplicate search started");
                }),
            )
        };
        let mut waiting = std::pin::pin!(click());
        if status == 503 {
            // The initializer can be a former waiter after cancellation.
            let mut cancelled = Box::pin(listing(query, "", false, std::future::pending()));
            assert!(futures_util::poll!(&mut cancelled).is_pending());
            assert!(futures_util::poll!(&mut owner).is_pending());
        }
        assert!(futures_util::poll!(&mut owner).is_pending());
        assert!(futures_util::poll!(&mut waiting).is_pending());
        let mut log = ResponseLog::default();
        log.inspect(&format!("HTTP Error {status}"));
        if status == 503 {
            assert!(futures_util::poll!(&mut waiting).is_pending());
        }
        log.inspect("Retry-After: 60");
        let start = Instant::now();
        let (first, later) = tokio::join!(
            tokio::time::timeout(Duration::from_millis(100), &mut waiting),
            tokio::time::timeout(Duration::from_millis(100), click())
        );
        eprintln!(
            "shared {status} before and after refusal {:?} ready {} {}",
            start.elapsed(),
            first.is_ok(),
            later.is_ok()
        );
        // The helper may still return usable public metadata. A refusal
        // should neither cancel it nor hide a completed, local cache hit.
        assert!(futures_util::poll!(&mut owner).is_pending());
        finish.send(()).unwrap();
        let expected = owner.await.unwrap();
        let hit = click().await;
        let paused = blocked_until().is_some();
        reset_for_fixture();
        assert_eq!(hit.unwrap(), expected);
        assert!(paused);
        for outcome in [first, later] {
            assert!(
                matches!(outcome, Ok(Err(e)) if e.downcast_ref::<Issue>() == Some(&Issue::RateLimit))
            );
        }
    }
}

#[tokio::test]
async fn cancelled_leader_releases_the_key_and_capacity_is_bounded() {
    let index = Index::default();
    let first = || {
        cached(
            &index,
            1,
            ("same".into(), 1),
            std::future::pending::<Result<Value>>(),
            |_| true,
        )
    };
    let lookup = |key: &str| {
        cached(
            &index,
            1,
            (key.into(), 1),
            async { Ok(Value::Bool(true)) },
            |_| true,
        )
    };
    let mut leader = Box::pin(first());
    let mut follower = Box::pin(lookup("same"));
    assert!(futures_util::poll!(&mut leader).is_pending());
    assert!(futures_util::poll!(&mut follower).is_pending());
    assert!(lookup("other").await.is_err_and(|e| is_limited(&e)));
    drop(leader);
    assert_eq!(follower.await.unwrap(), true);
    assert_eq!(lookup("other").await.unwrap(), true);
    assert_eq!(index.lock().len(), 1);
    assert!(index.lock().contains_key(&("other".into(), 1)));
}

#[tokio::test]
async fn public_search_is_shared_before_filtering_but_playlists_are_fresh() {
    let calls = Cell::new(0);
    let request = || async {
        calls.set(calls.get() + 1);
        tokio::task::yield_now().await;
        Ok((
            String::new(),
            vec![serde_json::json!({
                "url":"https://www.youtube.com/watch?v=fixture0001","title":"local"
            })],
            true,
            false,
        ))
    };
    let q = "ytsearch5:local fixture";
    let (a, b) = tokio::join!(
        listing(q, "", false, request()),
        listing(q, "", false, request())
    );
    let mut a = a.unwrap();
    a.1.clear();
    assert_eq!(b.unwrap().1.len(), 1);
    assert_eq!(listing(q, "", false, request()).await.unwrap().1.len(), 1);
    assert_eq!(calls.get(), 1);
    listing(q, "route", false, request()).await.unwrap();
    listing("ytsearch5:local fixture edition", "", false, request())
        .await
        .unwrap();
    assert_eq!(calls.get(), 3);
    for _ in 0..2 {
        listing(
            "https://www.youtube.com/watch?v=fixture0001&list=test",
            "",
            false,
            request(),
        )
        .await
        .unwrap();
    }
    assert_eq!(calls.get(), 5);
    for link in [
        "https://youtu.be/fixture0001",
        "https://www.youtube.com/watch?v=fixture0001",
    ] {
        listing(link, "", true, request()).await.unwrap();
    }
    assert_eq!(calls.get(), 6);
}

#[tokio::test]
async fn a_single_watch_listing_rejects_a_redirect_to_another_video_before_caching() {
    let calls = Cell::new(0);
    let count = &calls;
    let read = |id: &'static str| async move {
        count.set(count.get() + 1);
        Ok((
            String::new(),
            vec![serde_json::json!({
                "url":format!("https://www.youtube.com/watch?v={id}")
            })],
            false,
            false,
        ))
    };
    let page = "https://youtu.be/fixture0071";
    assert!(listing(page, "", true, read("fixture0072")).await.is_err());
    let row = listing(page, "", true, read("fixture0071")).await.unwrap();
    assert_eq!(
        row.1[0]["url"],
        "https://www.youtube.com/watch?v=fixture0071"
    );
    assert_eq!(
        listing(page, "", true, read("fixture0072")).await.unwrap(),
        row
    );
    assert_eq!(calls.get(), 2);
}

#[tokio::test]
async fn a_cancelled_lookup_releases_its_inflight_search_when_the_route_returns() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let revision = app.inner.lock().proxy_revision;
    let query = "ytsearch5:cancelled route fixture";
    let stale = crate::engine::Engine::while_current(
        &app.inner,
        |e| e.proxy_revision == revision,
        listing(query, "", false, std::future::pending()),
    );
    tokio::pin!(stale);
    assert!(futures_util::poll!(&mut stale).is_pending());
    for proxy in ["http://127.0.0.1:8080", ""] {
        let mut e = app.inner.lock();
        e.s["music_proxy"] = serde_json::json!(proxy);
        e.refresh_route();
    }
    let fresh = listing(query, "", false, async {
        Ok(("fresh".into(), Vec::new(), false, false))
    });
    tokio::pin!(fresh);
    assert!(futures_util::poll!(&mut fresh).is_pending());
    assert!(stale.await.is_none());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), fresh)
            .await
            .unwrap()
            .unwrap()
            .0,
        "fresh"
    );
}

#[tokio::test]
async fn oembed_shares_the_public_title_only_and_does_not_replace_metadata() {
    let calls = Cell::new(0);
    let request = || async {
        calls.set(calls.get() + 1);
        tokio::task::yield_now().await;
        Ok(serde_json::json!({"title":"local","author_name":"A","html":"embed"}))
    };
    let link = "https://www.youtube.com/watch?v=fixture0002";
    let (a, b) = tokio::join!(oembed(link, "", request()), oembed(link, "", request()));
    let a = a.unwrap();
    assert_eq!(a, b.unwrap());
    assert!(a.get("html").is_none());
    assert_eq!(calls.get(), 1);
    let info = metadata(link, "", async { Ok(serde_json::json!({"duration":120})) })
        .await
        .unwrap();
    assert_eq!(info["duration"], 120);
}

#[tokio::test]
#[ignore = "Isolated mock of provider starts, recovery and metadata sharing"]
async fn local_provider_budget_fixture() {
    let calls = Cell::new(0);
    let request = || async {
        calls.set(calls.get() + 1);
        tokio::time::sleep(Duration::from_millis(8)).await;
        Ok(serde_json::json!({"title":"fixture"}))
    };
    let started = Instant::now();
    for _ in 0..3 {
        let (a, b) = tokio::join!(request(), request());
        assert_eq!(a.unwrap(), b.unwrap());
    }
    let direct = started.elapsed();
    assert_eq!(calls.replace(0), 6);
    let repeated = Instant::now();
    for _ in 0..3 {
        let (a, b) = tokio::join!(
            metadata("https://youtu.be/abcd1234567", "", request()),
            metadata("https://www.youtube.com/watch?v=abcd1234567", "", request())
        );
        assert_eq!(a.unwrap(), b.unwrap());
    }
    let shared = repeated.elapsed();
    assert_eq!(calls.get(), 1);
    // Three duplicate pairs for each downstream request type. Count
    // mock invocations separately from local callers sharing the answer.
    let lookup = || async {
        let info = request().await?;
        Ok((
            String::new(),
            vec![serde_json::json!({
                "url":"https://www.youtube.com/watch?v=fixture0199",
                "title":info["title"]
            })],
            true,
            false,
        ))
    };
    let link = "https://www.youtube.com/watch?v=fixture0199";
    let query = "ytsearch5:provider request matrix";
    calls.set(0);
    let baseline = Instant::now();
    for _ in 0..3 {
        let (a, b) = tokio::join!(lookup(), lookup());
        assert_eq!(a.unwrap(), b.unwrap());
        let (a, b) = tokio::join!(request(), request());
        assert_eq!(a.unwrap(), b.unwrap());
    }
    let raw = baseline.elapsed();
    assert_eq!(calls.replace(0), 12);
    let improved = Instant::now();
    for _ in 0..3 {
        let (a, b) = tokio::join!(
            listing(query, "", false, lookup()),
            listing(query, "", false, lookup())
        );
        assert_eq!(a.unwrap(), b.unwrap());
        let (a, b) = tokio::join!(oembed(link, "", request()), oembed(link, "", request()));
        assert_eq!(a.unwrap(), b.unwrap());
    }
    let grouped = improved.elapsed();
    assert_eq!(calls.get(), 2);
    eprintln!("12 catalogue and title lookups {raw:?}, 2 shared {grouped:?}");
    let saturated = WAITING.try_acquire_many(MAX_WAITING as u32).unwrap();
    assert!(enter().await.is_err_and(|e| is_limited(&e)));
    let direct_click = super::super::URGENT.scope(None, enter()).await.unwrap();
    drop((saturated, direct_click));
    let a = enter().await.unwrap();
    let b = enter().await.unwrap();
    assert_eq!(BACKGROUND.available_permits(), 0);
    let urgent = super::super::URGENT.scope(None, enter()).await.unwrap();
    assert_eq!(ALL.available_permits(), 0);
    PROVIDER.start(STEP).await.unwrap();
    let t = Instant::now();
    PROVIDER.start(STEP).await.unwrap();
    let gap = t.elapsed();
    assert!(gap >= STEP - Duration::from_millis(2));
    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, "2".parse().unwrap());
    headers.append(RETRY_AFTER, "180".parse().unwrap());
    let before = Instant::now();
    assert!(response(StatusCode::TOO_MANY_REQUESTS, &headers).is_err());
    assert!(blocked_until().unwrap() >= before + Duration::from_secs(180));
    drop((a, b, urgent));
    assert!(enter().await.is_err());
    success();
    assert!(enter().await.is_err());
    // Construct a command without starting FFmpeg. Even a ready video
    // URL must stop before attaching a proxy or opening a connection.
    let video = super::super::Stream {
        url: "https://fixture.googlevideo.com/video".into(),
        headers: String::new(),
    };
    let mut command = crate::media::ffmpeg();
    let lease = crate::media::remote(&mut command, &video, "", 0.);
    assert!(lease.is_err_and(|e| is_limited(&e)));
    reset_for_fixture();
    PROVIDER.clock.lock().blocked = Some(Instant::now() + Duration::from_millis(10));
    let mut wait = Box::pin(wait_for_retry());
    assert!(futures_util::poll!(&mut wait).is_pending());
    let mut log = ResponseLog::default();
    log.inspect("HTTP Error 429");
    assert!(blocked_until().is_some());
    log.inspect("Retry-After: 180");
    log.inspect("HTTP Error 429\nRetry-After: 3");
    assert!(
        tokio::time::timeout(Duration::from_millis(30), wait)
            .await
            .is_err()
    );
    assert_eq!(PROVIDER.clock.lock().strikes, 1);
    assert!(blocked_until().unwrap() >= before + Duration::from_secs(180));
    reset_for_fixture();
    eprintln!(
        "6 mock lookups {direct:?}, 1 shared {shared:?}, two independent starts {gap:?} apart"
    );
}

#[tokio::test]
async fn metadata_rejects_a_different_recording_before_sharing_its_title() {
    let page = "https://youtu.be/abcd1234568";
    let read = |result: &'static str| {
        metadata(page, "", async move {
            let item = super::super::single_recording(
                page,
                serde_json::json!({"webpage_url":result,"title":"actual"}),
            )?;
            Ok(super::super::display_metadata(&item))
        })
    };
    let bad = read("https://www.youtube.com/watch?v=abcd1234569")
        .await
        .unwrap_err();
    assert_eq!(bad.downcast_ref::<Issue>(), Some(&Issue::Missing));
    let good = read("https://www.youtube.com/watch?v=abcd1234568")
        .await
        .unwrap();
    assert_eq!(good["title"], "actual");
    assert!(good.get("url").is_none());
}

#[tokio::test]
async fn simultaneous_jam_reads_share_only_the_current_batch() {
    let calls = Cell::new(0);
    let read = || {
        related("https://www.youtube.com/watch?v=abcd1234561", "", async {
            calls.set(calls.get() + 1);
            tokio::task::yield_now().await;
            Ok(vec![Value::from(calls.get())])
        })
    };
    let (a, b) = tokio::join!(read(), read());
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(calls.get(), 1);
    read().await.unwrap();
    assert_eq!(calls.get(), 2);
}
