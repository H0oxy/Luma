use super::*;

fn submit(app: &App, id: &str) -> Result<Value> {
    let mut data = sample("125", "RUB", "!трек Song");
    data["id"] = json!(id);
    data["username"] = json!(id);
    app.donations
        .submit("local", Payment::read("local", &data).unwrap())
}

#[test]
fn inaccessible_history_does_not_consume_a_payment_id() {
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("history.json");
    std::fs::write(&history, "broken").unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = rules("command", "!трек");
    assert_eq!(app.donations.summary()["history_blocked"], true);
    assert!(submit(&app, "first").is_err());
    assert!(!app.donations.receipts.path.exists());
    assert_eq!(std::fs::read_to_string(&history).unwrap(), "broken");
    std::fs::write(history, "[]").unwrap();
    assert_eq!(submit(&app, "first").unwrap()["accepted"], true);
    assert_eq!(app.donations.summary()["history_blocked"], false);
    assert_eq!(submit(&app, "first").unwrap()["duplicate"], true);
}

#[test]
fn failed_receipt_publication_neither_queues_nor_completes_an_order() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = rules("command", "!трек");
    let receipts = &app.donations.receipts;
    let mut orders = app.donations.rx.lock().take().unwrap();
    std::fs::create_dir(&receipts.path).unwrap();
    assert!(submit(&app, "first").is_err());
    assert!(orders.try_recv().is_err());
    assert!(receipts.pending().is_empty());
    std::fs::remove_dir(&receipts.path).unwrap();
    assert_eq!(submit(&app, "first").unwrap()["accepted"], true);
    let order = orders.try_recv().unwrap();
    let ids = HashSet::from([order.id.as_str()]);
    let backup = dir.path().join("previous.json");
    std::fs::rename(&receipts.path, &backup).unwrap();
    std::fs::create_dir(&receipts.path).unwrap();
    assert!(receipts.complete(&ids).is_err());
    assert!(receipts.is_pending(&order.id));
    std::fs::remove_dir(&receipts.path).unwrap();
    std::fs::rename(backup, &receipts.path).unwrap();
    receipts.complete(&ids).unwrap();
    assert!(ReceiptBook::new(dir.path()).pending().is_empty());
    assert_eq!(submit(&app, "first").unwrap()["duplicate"], true);
}

#[test]
fn receipt_recovery_preserves_old_ids_and_resumes_intake_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("donation-receipts.json");
    std::fs::write(&file, "broken").unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = rules("command", "!трек");
    assert_eq!(app.donations.summary()["receipts_ready"], false);
    assert!(submit(&app, "new").is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "broken");
    std::fs::write(&file, r#"["local/previous"]"#).unwrap();
    assert_eq!(submit(&app, "previous").unwrap()["duplicate"], true);
    assert_eq!(app.donations.summary()["receipts_ready"], true);
    assert_eq!(submit(&app, "new").unwrap()["accepted"], true);
    assert_eq!(
        std::fs::read_to_string(&file)
            .unwrap()
            .matches("local/")
            .count(),
        2
    );
}

#[tokio::test]
async fn disabling_donations_during_handoff_records_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    app.inner.lock().s["donation_rules"] = rules("command", "!трек");
    assert_eq!(submit(&app, "first").unwrap()["accepted"], true);
    app.inner.lock().s["donation_rules"]["enabled"] = json!(false);
    let worker = app.donations.start();
    timeout(Duration::from_secs(2), async {
        while app.inner.lock().history()["items"][0]["status"] != "refused" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    app.donations.shutdown(worker).await.unwrap();
    let (reopened, _) = App::new(dir.path());
    let history = reopened.inner.lock().history();
    assert_eq!(history["items"][0]["user"], "first");
    assert_eq!(history["items"][0]["status"], "refused");
}

#[tokio::test]
async fn shutdown_accounts_for_playing_queued_and_buffered_orders_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = App::new(dir.path());
    seed_song(&app);
    let hub = &app.donations;
    let worker = hub.start();
    for id in ["first", "second"] {
        assert_eq!(submit(&app, id).unwrap()["accepted"], true);
    }
    timeout(Duration::from_secs(2), async {
        while app.inner.lock().snapshot()["queue"]
            .as_array()
            .unwrap()
            .len()
            != 3
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    {
        let mut e = app.inner.lock();
        let eid = e.snapshot()["queue"][0]["eid"].clone();
        let instance = e.instance;
        e.command(&json!({"cmd":"play_now","instance":instance,"eid":eid}));
        assert_eq!(e.snapshot()["now"]["user"], "first");
    }
    assert_eq!(submit(&app, "buffered").unwrap()["accepted"], true);
    hub.shutdown(worker).await.unwrap();
    assert!(submit(&app, "late").is_err());
    assert!(replies.try_recv().is_err());
    let state = app.inner.lock().snapshot();
    assert_eq!(state["queue"].as_array().unwrap().len(), 1);
    assert_eq!(state["queue"][0]["kind"], "order");
    let (reopened, _) = App::new(dir.path());
    let history = reopened.inner.lock().history();
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for id in ["first", "second", "buffered"] {
        let row = items.iter().find(|r| r["user"] == id).unwrap();
        assert_eq!(row["status"], "interrupted");
        assert_eq!(row["title"], "Song");
        assert_eq!(row["donation"], "Бот · 125 RUB");
        assert_eq!(submit(&reopened, id).unwrap()["duplicate"], true);
    }
    assert_eq!(submit(&reopened, "late").unwrap()["accepted"], true);
}

#[tokio::test]
async fn accepted_donation_survives_crashes_before_validation_and_while_queued() {
    let dir = tempfile::tempdir().unwrap();
    let (first, _) = App::new(dir.path());
    seed_song(&first);
    assert_eq!(submit(&first, "paid").unwrap()["accepted"], true);
    // Crash before the worker has even taken the request from RAM.
    drop(first);
    for _ in 0..2 {
        let (app, _) = App::new(dir.path());
        seed_song(&app);
        assert_eq!(submit(&app, "paid").unwrap()["duplicate"], true);
        let worker = app.donations.start();
        timeout(Duration::from_secs(2), async {
            loop {
                let queue = app.inner.lock().snapshot()["queue"].clone();
                if queue
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["user"] == "paid")
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        {
            let queue = app.inner.lock().snapshot()["queue"].clone();
            assert_eq!(
                queue
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["user"] == "paid")
                    .count(),
                1
            );
        }
        assert_eq!(app.donations.receipts.pending().len(), 1);
        // Forcefully stop this instance while the track is still queued.
        worker.abort();
        let _ = worker.await;
        drop(app);
    }
    let (app, _) = App::new(dir.path());
    seed_song(&app);
    let worker = app.donations.start();
    timeout(Duration::from_secs(2), async {
        while app.inner.lock().snapshot()["queue"]
            .as_array()
            .unwrap()
            .len()
            != 2
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    app.donations.shutdown(worker).await.unwrap();
    let (app, _) = App::new(dir.path());
    assert!(app.donations.receipts.pending().is_empty());
    assert_eq!(submit(&app, "paid").unwrap()["duplicate"], true);
    assert_eq!(
        app.inner.lock().history()["items"][0]["status"],
        "interrupted"
    );
}

#[tokio::test]
async fn restart_reconciles_terminal_history_before_replaying_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    seed_song(&app);
    assert_eq!(submit(&app, "done").unwrap()["accepted"], true);
    drop(app);
    // Crash after the terminal history write but before marking the receipt done.
    store::write_json(&dir.path().join("history.json"), &json!([
        {"id":1,"status":"played","decision":"played","donation":"Bot · 125 RUB","donation_receipt":"local/done","user":"done","title":"Song"}
    ])).unwrap();
    let (app, _) = App::new(dir.path());
    assert!(app.donations.receipts.pending().is_empty());
    assert_eq!(submit(&app, "done").unwrap()["duplicate"], true);
    let history = app.inner.lock().history();
    assert_eq!(history["items"].as_array().unwrap().len(), 1);
    assert!(history["items"][0].get("donation_receipt").is_none());
    let saved: Value =
        serde_json::from_slice(&std::fs::read(&app.donations.receipts.path).unwrap()).unwrap();
    assert_eq!(saved, json!(["local/done"]));
}
