use super::*;
use crate::App;
use axum::{Json, Router, routing::post};
use futures_util::{SinkExt, StreamExt};
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::{accept_async, tungstenite::Message};

fn notification() -> Value {
    json!({"id":81,"user_id":42,"type":"donation",
       "vars":{"comment":"!трек Song","sum":"125.00","currency":"RUB","name":"Alice"}})
}

#[test]
fn notification_ids_flags_and_private_channels_are_checked() {
    let n = notification();
    let mut data = json!({"notification":n});
    assert!(publication(&data, 43).is_none());
    data["transaction"] = json!({"type":"donation","status":"wait"});
    assert!(publication(&data, 42).is_none());
    for id in [Value::Null, json!(""), json!(-1), json!(0), json!("0")] {
        data = json!({"notification":n});
        data["notification"]["id"] = id;
        assert!(publication(&data, 42).is_none());
    }
    let mut encoded = n.clone();
    encoded["vars"]["currency"] = Value::Null;
    encoded["vars"] = json!(encoded["vars"].to_string());
    let (_, row) = publication(
        &json!({"notification":encoded,"transaction":{"currency":"RUB"}}),
        42,
    )
    .unwrap();
    let read = |v: &Value| Payment::read("donatepay_ru", v);
    assert_eq!(read(&row).unwrap().currency, "RUB");
    for flag in ["test", "isTest", "is_test", "is_replay"] {
        let mut row = n.clone();
        row["vars"][flag] = json!(true);
        assert!(read(&row).is_none());
    }
}

#[tokio::test]
async fn recovery_retries_the_same_cursor_after_an_outage_and_a_failed_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = json!({"enabled":true,"priority":true,
        "mode":"command","command":"!трек","ranges":[{"currency":"RUB","min":"125","max":""}]});
    let sink = Sink {
        hub: app.donations.clone(),
        provider: "donatepay_ru",
    };
    let mut orders = app.donations.rx.lock().take().unwrap();
    let mut cursor = Cursor::DonatePay(Some(100));
    let mut live = Cursor::DonatePay(None);
    let mut first = notification();
    first["id"] = json!(101);
    let mut next = notification();
    next["id"] = json!(102);
    let page = json!({"status":"success","data":[next,first]});
    let stale = json!({"status":"success","data":vec![json!({"id":100}); 50]});
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route(
            "/error",
            post(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
        )
        .route("/stale", post(move || async move { Json(stale) }))
        .route("/page", post(move || async move { Json(page) }));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = Client::builder().no_proxy().build().unwrap();
    let path = &app.donations.receipts.path;
    let (socket, disconnected) = watch::channel(());
    drop(socket);
    let stalled = catch_up(
        &mut cursor,
        &sink,
        |_| client.post(format!("{url}/stale")),
        0,
        Some(&disconnected),
    );
    assert!(!timeout(Duration::from_secs(3), stalled).await.unwrap());
    assert!(matches!(cursor, Cursor::DonatePay(Some(100))));
    let (_socket, connected) = watch::channel(());
    let mut attempts = 0;
    let request = |cursor: &Cursor| {
        assert!(matches!(cursor, Cursor::DonatePay(Some(100))));
        attempts += 1;
        match attempts {
            1 => return client.post(format!("{url}/error")),
            2 => std::fs::create_dir(path).unwrap(),
            3 => {
                std::fs::remove_dir(path).unwrap();
                // The socket delivers 102 before the history retry can return 101.
                deliver(&json!({"notification":next}), 42, &sink, &mut live).unwrap();
                return client.post(format!("{url}/stale"));
            }
            4 => {}
            _ => panic!("unexpected retry"),
        }
        client.post(format!("{url}/page"))
    };
    let complete = timeout(
        Duration::from_secs(3),
        catch_up(&mut cursor, &sink, request, 0, Some(&connected)),
    )
    .await
    .unwrap();
    server.abort();
    assert!(complete);
    assert_eq!(attempts, 4);
    assert!(matches!(cursor, Cursor::DonatePay(Some(102))));
    deliver(&json!({"notification":next}), 42, &sink, &mut cursor).unwrap();
    for id in [102, 101] {
        assert!(
            orders
                .try_recv()
                .unwrap()
                .id
                .ends_with(&format!("notification:{id}"))
        );
    }
    assert!(orders.try_recv().is_err());
}

#[tokio::test]
async fn signed_live_publications_arrive_before_the_poll_and_recovery_cannot_duplicate_them() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = json!({"enabled":true,"priority":true,
        "mode":"command","command":"!трек","ranges":[{"currency":"RUB","min":"125","max":""}]});
    let mut orders = app.donations.rx.lock().take().unwrap();
    let client = Client::builder().no_proxy().build().unwrap();
    let auth = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/sign", auth.local_addr().unwrap());
    let router = Router::new().route(
        "/sign",
        post(|form: String| async move {
            let fields = url::form_urlencoded::parse(form.as_bytes())
                .collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(fields["access_token"], "local-key");
            assert_eq!(fields["channels[]"], "$public:42");
            assert_eq!(fields["client"], "client-1");
            Json(json!({"channels":[{"channel":"$public:42","token":"signed"}]}))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(auth, router).await.unwrap() });
    for (provider, host) in [
        ("donatepay_ru", "donatepay.ru"),
        ("donatepay_eu", "donatepay.eu"),
    ] {
        let sink = Sink {
            hub: app.donations.clone(),
            provider,
        };
        let mut cursor = Cursor::DonatePay(None);
        let req = cursor
            .request(&client, "local-key", provider)
            .build()
            .unwrap();
        assert_eq!(req.url().host_str(), Some(host));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws_url = format!("ws://{}", listener.local_addr().unwrap());
        let channel = "$public:42";
        let producer = tokio::spawn(async move {
            let mut socket = accept_async(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let first = socket.next().await.unwrap().unwrap();
            let connect: Value = serde_json::from_slice(&first.into_data()).unwrap();
            assert_eq!(connect["params"]["token"], "connection");
            socket
                .send(Message::text(
                    json!({"id":1,"result":{"client":"client-1"}}).to_string(),
                ))
                .await
                .unwrap();
            let second = socket.next().await.unwrap().unwrap();
            let sub: Value = serde_json::from_slice(&second.into_data()).unwrap();
            assert_eq!(sub["params"]["token"], "signed");
            assert_eq!(sub["params"]["channel"], channel);
            let event = |channel: &str| json!({"result":{"channel":channel,"data":{"data":{"notification":notification()}}}});
            let frames = [
                json!({"id":2,"result":{}}),
                event("$public:7"),
                event(channel),
                event(channel),
            ];
            socket
                .send(Message::text(
                    frames
                        .iter()
                        .map(Value::to_string)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ))
                .await
                .unwrap();
            socket.close(None).await.unwrap();
        });
        let feed = Centrifuge {
            url: &ws_url,
            channel,
            socket: "connection",
        };
        let (ready, mut subscribed) = watch::channel(());
        let run = feed.run(
            &sink,
            Some(ready),
            |id| subscribe(&client, &url, "local-key", id, channel),
            |data| deliver(data, 42, &sink, &mut cursor),
        );
        assert!(timeout(Duration::from_secs(3), run).await.unwrap().is_err());
        assert!(subscribed.changed().await.is_ok());
        producer.await.unwrap();
        assert_eq!(*sink.hub.links[provider].status.lock(), "online");
        let order = orders.try_recv().unwrap();
        assert_eq!(order.label, "DonatePay · 125.00 RUB");
        assert_eq!(order.user, "Alice");
        assert_eq!(order.query, "Song");
        assert!(matches!(cursor, Cursor::DonatePay(Some(81))));
        cursor
            .accept(&json!({"status":"success","data":[notification()]}), &sink)
            .unwrap();
        assert!(orders.try_recv().is_err());
    }
    server.abort();
}
