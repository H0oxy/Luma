use super::*;
use crate::{App, store::Library};
use std::path::Path;
use tokio::time::{Duration, sleep, timeout};

fn fresh(dir: &Path) -> Server {
    let (app, _) = App::new(dir);
    Server::new(app)
}

fn insert_job(server: &Server, destination: Destination) {
    server
        .spotify
        .jobs
        .lock()
        .push_front(Job::new("abc".into(), destination, 1, false));
}

fn source_rows(ids: &[&str]) -> Vec<Vec<Import>> {
    let songs = ids
        .iter()
        .map(|&id| api::Song {
            title: id.into(),
            id: id.into(),
            artists: vec!["Test".into()],
            seconds: 100.,
        })
        .collect();
    vec![vec![Import::Mix(mix::Import {
        list: Playlist {
            title: "Test list".into(),
            skipped: 0,
            songs,
        },
        id: "abcdef0123456789012345".into(),
        rows: Vec::new(),
    })]]
}

fn hit(id: &str) -> Value {
    json!({"title":id, "url":format!("https://soundcloud.com/test/{id}"),"duration":100})
}

fn titles(lib: &Library, pid: &str) -> Vec<String> {
    lib.get(pid)
        .unwrap()
        .tracks
        .iter()
        .map(|r| text(&r["title"]).into())
        .collect()
}

fn progress(server: &Server) -> Value {
    server
        .spotify
        .progress(&json!({"cmd":"spotify_progress","job":"abc"}))
        .0
}

async fn wait_for(server: &Server, condition: impl Fn(&Value) -> bool) -> Value {
    timeout(Duration::from_secs(8), async {
        loop {
            let frame = progress(server);
            if condition(&frame) {
                return frame;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}

// Never start a real media lookup. B stays pending until cancellation or a
// simulated shutdown. C must reach the on-disk playlist independently.
async fn interrupted(server: &Server) -> (String, tokio::task::JoinHandle<()>) {
    insert_job(server, Destination::New);
    let worker = server.clone();
    let task = tokio::spawn(async move {
        let route = worker.import_settings();
        run(
            &worker,
            "abc",
            &route,
            Some(source_rows(&["A", "B", "C"])),
            |song| async move {
                if song.id == "B" {
                    std::future::pending::<()>().await;
                }
                Ok(Some(hit(&song.id)))
            },
        )
        .await
        .unwrap();
    });
    server.spotify.jobs.lock()[0].task = Some(task.abort_handle());
    let partial = wait_for(server, |s| s["saved"] == 2).await;
    assert_eq!(partial["total"], 3);
    assert_eq!(partial["current"], "Test — B");
    assert_eq!(partial["preview"][1]["title"], "C");
    let pid = text(&partial["pid"]).to_owned();
    assert_eq!(titles(&server.app.inner.lock().lib, &pid), ["A", "C"]);
    (pid, task)
}

#[tokio::test]
async fn a_slow_middle_row_survives_restart_without_repeating_either_neighbor() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let original = server.app.inner.lock().lib.active.clone();
    server.app.inner.lock().s["music_proxy"] = json!("http://user:private-marker@127.0.0.1:8000");
    let (pid, task) = interrupted(&server).await;
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, &pid), ["A", "C"]);
    assert_eq!(disk.active, original);
    let playlist = disk.get(&pid).unwrap();
    let c = playlist.tracks[1].clone();
    assert!(
        !serde_json::to_value(playlist)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("import")
    );
    assert!(
        !playlist
            .import
            .as_deref()
            .unwrap()
            .to_string()
            .contains("private-marker")
    );
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    drop(server);
    let restored = fresh(dir.path());
    let status = progress(&restored);
    assert_eq!(status["resumable"], true);
    assert_eq!(status["saved"], 2);
    assert_eq!(status["pid"], pid);
    assert_eq!(
        crate::server::snapshot(&restored, false)["import_job"]["paused"],
        true
    );
    assert!(crate::server::snapshot(&restored, true)["import_job"].is_null());
    // Simulate playback of C before the late B arrives.
    restored.app.inner.lock().lib.set_pos(&pid, 2);
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "B");
            Ok(Some(hit("B")))
        },
    )
    .await
    .unwrap();
    for _ in 0..2 {
        let frame = control(&restored, &json!({"cmd":"spotify_resume","job":"abc"})).0;
        assert_eq!(frame["done"], true);
        assert_eq!(frame["saved"], 3);
        assert_eq!(frame["resumable"], false);
    }
    let disk = Library::load(dir.path());
    let list = disk.get(&pid).unwrap();
    assert_eq!(disk.lists.len(), 2);
    assert_eq!(disk.active, original);
    assert_eq!(list.pos, 3);
    assert_eq!(titles(&disk, &pid), ["A", "B", "C"]);
    assert_eq!(list.tracks[2], c);
    assert!(list.import.is_none());
}

#[tokio::test]
async fn cancel_and_keep_preserve_published_rows_and_invalidate_old_worker() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let (pid, task) = interrupted(&server).await;
    let instance = server.app.inner.lock().instance;
    let stopped = command(
        &server,
        &json!({"cmd":"spotify_cancel","job":"abc","instance":instance}),
    )
    .await
    .0;
    assert_eq!(stopped["saved"], 2);
    assert_eq!(stopped["resumable"], true);
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(titles(&Library::load(dir.path()), &pid), ["A", "C"]);
    let _ = command(
        &server,
        &json!({"cmd":"spotify_keep","job":"abc","instance":instance}),
    )
    .await;
    server
        .spotify
        .update("abc", |_| panic!("cancelled attempt regained ownership"));
    let frame = wait_for(&server, |s| s["done"] == true).await;
    assert_eq!(frame["result"]["kept"], true);
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, &pid), ["A", "C"]);
    assert!(disk.get(&pid).unwrap().import.is_none());
    assert!(fresh(dir.path()).spotify.jobs.lock().is_empty());
}

#[tokio::test]
async fn repeats_are_distinct_slots_but_share_a_lookup_and_keep_queue_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let pid = server.app.inner.lock().lib.active.clone();
    insert_job(&server, Destination::Append(pid.clone()));
    let requests = std::cell::RefCell::new(Vec::new());
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(source_rows(&["A", "B", "A", "C"])),
        |song| {
            requests.borrow_mut().push(song.id.clone());
            std::future::ready(Ok(Some(hit(&song.id))))
        },
    )
    .await
    .unwrap();
    assert_eq!(requests.into_inner(), ["A", "B", "C"]);
    assert_eq!(progress(&server)["saved"], 4);
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, &pid), ["A", "B", "A", "C"]);
    let tracks = &disk.get(&pid).unwrap().tracks;
    let a = &tracks[2];
    assert_ne!(a["row_id"], tracks[0]["row_id"]);
    let mut engine = server.app.inner.lock();
    let _ = engine.command(&json!({"cmd":"pl_play","id":pid,"url":a["url"],"row_id":a["row_id"]}));
    assert_eq!(engine.lib.get(&pid).unwrap().pos, 3);
    assert_eq!(engine.snapshot()["now"]["row_id"], a["row_id"]);
    assert_eq!(engine.snapshot()["upcoming"][0]["title"], "C");
    let _ = engine.command(
        &json!({"cmd":"pl_move","id":pid,"url":a["url"],"row_id":a["row_id"],
        "target":tracks[0]["url"],"target_row":tracks[0]["row_id"]}),
    );
    assert_eq!(
        engine.lib.get(&pid).unwrap().tracks[0]["row_id"],
        a["row_id"]
    );
    engine.lib.remove_row(&pid, text(&a["url"]), &a["row_id"]);
    engine.lib.remove_row(&pid, text(&a["url"]), &a["row_id"]);
    assert_eq!(titles(&engine.lib, &pid), ["A", "B", "C"]);
    assert_eq!(
        engine.lib.get(&pid).unwrap().tracks[0]["row_id"],
        tracks[0]["row_id"]
    );
}

#[tokio::test]
async fn deleting_an_unrelated_prefix_keeps_the_same_resumable_block() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let pid = server.app.inner.lock().lib.active.clone();
    server
        .app
        .inner
        .lock()
        .lib
        .add(&pid, vec![hit("A"), hit("B")]);
    insert_job(&server, Destination::Append(pid.clone()));
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(source_rows(&["X", "Y", "X", "Z"])),
        |song| async move {
            if song.id == "Y" {
                Err("temporary".to_owned())
            } else {
                Ok(Some(hit(&song.id)))
            }
        },
    )
    .await
    .unwrap();
    assert_eq!(progress(&server)["saved"], 3);
    let original = {
        let mut e = server.app.inner.lock();
        let list = e.lib.get(&pid).unwrap();
        let original = list.tracks.clone();
        let target = Target::deserialize(list.import.as_deref().unwrap()).unwrap();
        let mut edited = list.clone();
        // The two X rows carry different identities. A matching URL on
        // its own cannot justify moving the checkpoint.
        Arc::make_mut(&mut edited.tracks).swap(2, 3);
        assert_eq!(target.saved_start(&edited), None);
        let mut ambiguous = list.clone();
        Arc::make_mut(&mut ambiguous.tracks).push(original[2].clone());
        assert_eq!(target.saved_start(&ambiguous), None);
        // Pre-upgrade checkpoints can still use the original verified range.
        let mut old = list.import.as_deref().unwrap().clone();
        old.as_object_mut().unwrap().remove("first_saved");
        let legacy = Target::deserialize(&old).unwrap();
        assert_eq!(legacy.saved_start(list), Some(2));
        e.lib.set_pos(&pid, original.len());
        e.lib.remove_row(&pid, text(&hit("A")["url"]), &Value::Null);
        e.lib.add(&pid, vec![hit("After")]);
        assert_eq!(legacy.saved_start(e.lib.get(&pid).unwrap()), None);
        original
    };
    drop(server);
    let restored = fresh(dir.path());
    let frame = progress(&restored);
    assert_eq!(frame["pid"], pid);
    assert_eq!(frame["preview"][0]["title"], "X");
    assert_eq!(frame["preview"][2]["title"], "Z");
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "Y");
            Ok(Some(hit("Y")))
        },
    )
    .await
    .unwrap();
    for _ in 0..2 {
        let frame = control(&restored, &json!({"cmd":"spotify_resume","job":"abc"})).0;
        assert_eq!(frame["saved"], 4);
        assert_eq!(frame["resumable"], false);
    }
    let disk = Library::load(dir.path());
    let p = disk.get(&pid).unwrap();
    assert_eq!(titles(&disk, &pid), ["B", "X", "Y", "X", "Z", "After"]);
    assert_eq!(p.tracks[1], original[2]);
    assert_eq!(p.tracks[3], original[3]);
    assert_eq!(p.tracks[4], original[4]);
    assert_eq!(p.pos, 5);
    assert!(p.import.is_none());
}

#[tokio::test]
async fn empty_append_survives_removal_of_the_last_existing_row() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let pid = server.app.inner.lock().lib.active.clone();
    server.app.inner.lock().lib.add(&pid, vec![hit("Original")]);
    insert_job(&server, Destination::Append(pid.clone()));
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(source_rows(&["New"])),
        |_| async { Err("temporary".to_owned()) },
    )
    .await
    .unwrap();
    assert_eq!(progress(&server)["saved"], 0);
    server
        .app
        .inner
        .lock()
        .lib
        .remove_row(&pid, text(&hit("Original")["url"]), &Value::Null);
    drop(server);
    let restored = fresh(dir.path());
    assert_eq!(progress(&restored)["pid"], pid);
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |s| async move { Ok(Some(hit(&s.id))) },
    )
    .await
    .unwrap();
    assert_eq!(titles(&Library::load(dir.path()), &pid), ["New"]);
}

#[tokio::test]
async fn transient_errors_remain_retryable_and_a_blocked_hit_is_not_a_saved_row() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    insert_job(&server, Destination::New);
    server.app.inner.lock().s["blacklist"] = json!(["BlockedArtist"]);
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(source_rows(&["A", "B", "C", "BlockedArtist"])),
        |song| async move {
            if song.id == "B" {
                Err("temporary".to_owned())
            } else {
                Ok(Some(hit(&song.id)))
            }
        },
    )
    .await
    .unwrap();
    let frame = progress(&server);
    assert_eq!(frame["failed"], 1);
    assert_eq!(frame["saved"], 2);
    assert_eq!(frame["blocked"], 1);
    assert_eq!(frame["resumable"], true);
    let restored = fresh(dir.path());
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "B");
            Ok(Some(hit("B")))
        },
    )
    .await
    .unwrap();
    assert_eq!(
        titles(&Library::load(dir.path()), text(&frame["pid"])),
        ["A", "B", "C"]
    );
    assert_eq!(progress(&restored)["failed"], 0);
}

#[tokio::test]
async fn failed_publication_cannot_advance_any_view_or_leak_prepared_rows() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    insert_job(&server, Destination::New);
    let route = server.import_settings();
    let index = dir.path().join("playlists.json");
    let kept = dir.path().join("prior-index.json");
    let (checkpoint, path, prior) = (&server, &index, &kept);
    let outcome = run(
        &server,
        "abc",
        &route,
        Some(source_rows(&["A", "B"])),
        |song| async move {
            if song.id == "B" {
                wait_for(checkpoint, |s| s["saved"] == 1).await;
                // A directory in place of the file causes the next verified
                // prepare to fail. Only the test's own temporary profile is used.
                std::fs::rename(path, prior).unwrap();
                std::fs::create_dir(path).unwrap();
            }
            Ok(Some(hit(&song.id)))
        },
    )
    .await;
    assert!(outcome.is_err());
    let partial = progress(&server);
    let pid = text(&partial["pid"]);
    assert_eq!(partial["saved"], 1);
    assert_eq!(partial["preview"].as_array().unwrap().len(), 1);
    assert_eq!(titles(&server.app.inner.lock().lib, pid), ["A"]);
    std::fs::remove_dir(&index).unwrap();
    std::fs::rename(&kept, &index).unwrap();
    assert_eq!(titles(&Library::load(dir.path()), pid), ["A"]);
    let restored = fresh(dir.path());
    assert_eq!(progress(&restored)["saved"], 1);
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "B");
            Ok(Some(hit("B")))
        },
    )
    .await
    .unwrap();
    assert_eq!(titles(&Library::load(dir.path()), pid), ["A", "B"]);
}

#[tokio::test]
async fn stale_routes_and_deleted_targets_reject_late_hits() {
    for delete in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let server = fresh(dir.path());
        insert_job(&server, Destination::New);
        let route = server.import_settings();
        let worker = &server;
        let outcome = run(
            &server,
            "abc",
            &route,
            Some(source_rows(&["A", "B"])),
            |song| async move {
                if song.id == "B" {
                    let frame = wait_for(worker, |s| s["saved"] == 1).await;
                    let mut e = worker.app.inner.lock();
                    if delete {
                        e.lib.delete(text(&frame["pid"]));
                    } else {
                        e.s["music_proxy"] = json!("http://127.0.0.1:8888");
                    }
                }
                Ok(Some(hit(&song.id)))
            },
        )
        .await;
        assert!(outcome.is_err());
        let partial = progress(&server);
        let pid = text(&partial["pid"]);
        let disk = Library::load(dir.path());
        if delete {
            assert!(disk.get(pid).is_none());
        } else {
            assert_eq!(titles(&disk, pid), ["A"]);
        }
    }
}

#[tokio::test]
async fn separate_selection_retries_only_the_failed_list_and_preserves_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    server
        .spotify
        .jobs
        .lock()
        .push_front(Job::new("abc".into(), Destination::New, 2, false));
    let mut groups = source_rows(&["A", "B"]);
    groups.extend(source_rows(&["C", "D"]));
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(groups),
        |song| async move {
            if song.id == "B" {
                Err("retry this row".into())
            } else {
                Ok(Some(hit(&song.id)))
            }
        },
    )
    .await
    .unwrap();
    let frame = progress(&server);
    assert_eq!(frame["done"], true);
    assert_eq!(frame["resumable"], true);
    assert_eq!(frame["reports"][0]["error"], "retry this row");
    assert_eq!(frame["reports"][1]["ok"], true);
    assert_eq!(frame["pid"], frame["reports"][0]["pid"]);
    assert_eq!(frame["saved"], 1);
    let first = text(&frame["pid"]);
    let second = text(&frame["reports"][1]["pid"]);
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, first), ["A"]);
    assert_eq!(titles(&disk, second), ["C", "D"]);
    let restored = fresh(dir.path());
    assert_eq!(progress(&restored)["collections"], 1);
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "B");
            Ok(Some(hit("B")))
        },
    )
    .await
    .unwrap();
    let saved = Library::load(dir.path());
    assert_eq!(saved.lists.len(), 3);
    assert_eq!(titles(&saved, first), ["A", "B"]);
    assert_eq!(
        saved.get(second).unwrap().tracks,
        disk.get(second).unwrap().tracks
    );
}

#[tokio::test]
async fn mixed_repeats_keep_their_own_transition_and_order_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    insert_job(&server, Destination::New);
    let a = "1234567890123456789012";
    let b = "2345678901234567890123";
    let mix = mix::parse(
        &json!({"format":"luma-mix-v1","id":a,"title":"Test mix","tracks":[
            {"id":a,"title":"A","artists":["Test"],"ms":100000,"next":{"to":b,"a":90000,"b":1000,
            "overlap":5000,"custom":true,"sync":true,"itemSpeedA":1,"itemSpeedB":1}},
            {"id":b,"title":"B","artists":["Test"],"ms":100000},
            {"id":a,"title":"A","artists":["Test"],"ms":100000}
        ]}),
    )
    .unwrap();
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(vec![vec![Import::Mix(mix)]]),
        |song| async move { Ok(Some(hit(&song.title))) },
    )
    .await
    .unwrap();
    let frame = progress(&server);
    assert_eq!(frame["result"]["mix_pairs"], 1);
    let pid = text(&frame["pid"]);
    let disk = Library::load(dir.path());
    let list = disk.get(pid).unwrap();
    assert!(list.smart_mix());
    assert_eq!(titles(&disk, pid), ["A", "B", "A"]);
    assert_eq!(list.tracks[0]["spotify_mix"]["slot"], 0);
    assert_eq!(list.tracks[2]["spotify_mix"]["slot"], 2);
    assert!(list.tracks[2]["spotify_mix"]["next"].is_null());
    let last = &list.tracks[2];
    let mut e = server.app.inner.lock();
    let _ = e.command(&json!({"cmd":"pl_play","id":pid,"url":last["url"],"row_id":last["row_id"]}));
    e.harmonic_off(pid);
    assert_eq!(e.lib.get(pid).unwrap().pos, 3);
}

#[test]
fn early_link_targets_exclude_watch_links_credentials_and_unrelated_paths() {
    for link in [
        "https://music.youtube.com/playlist?list=PLabc&si=short",
        "https://www.youtube.com/playlist?list=PLabc",
        "https://soundcloud.com/test/sets/songs?utm_source=a",
    ] {
        assert!(playlist_link(link), "{link}");
    }
    for link in [
        "https://youtube.com/watch?v=abc&list=PLabc",
        "https://youtube.com/playlist?list=PLabc&access_token=test",
        "https://name:password@youtube.com/playlist?list=PLabc",
        "https://youtube.com.example/playlist?list=PLabc",
        "https://soundcloud.com/test/sets/songs/secret",
        "https://soundcloud.com/test/song",
    ] {
        assert!(!playlist_link(link), "{link}");
    }
}

#[tokio::test]
async fn a_flat_collection_is_published_in_order_with_its_original_truncation_notice() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let original = server.app.inner.lock().lib.active.clone();
    server.app.inner.lock().lib.add(&original, vec![hit("A")]);
    let response = direct(
        &server,
        &original,
        "https://soundcloud.com/test/sets/recordings",
        server.import_settings(),
        (
            "List".into(),
            vec![hit("D"), hit("C"), hit("D")],
            true,
            true,
        ),
    )
    .0;
    assert_eq!(response["service"], "link");
    let frame = timeout(Duration::from_secs(8), async {
        loop {
            let reply = server
                .spotify
                .progress(&json!({"cmd":"spotify_progress","job":response["job"]}))
                .0;
            if reply["done"] == true {
                return reply;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(frame["result"]["truncated"], true);
    assert_eq!(frame["saved"], 3);
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, &original), ["A"]);
    assert_eq!(titles(&disk, text(&frame["pid"])), ["D", "C", "D"]);
    assert_eq!(disk.active, original);
}

#[tokio::test]
async fn renaming_an_empty_destination_during_a_slow_read_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let destination = Destination::New;
    insert_job(&server, destination.clone());
    let empty = Target {
        key: "abc".into(),
        group: 0,
        yandex: false,
        flat: false,
        destination,
        pid: String::new(),
        name: "Temporary name".into(),
        rename_from: None,
        links: vec!["https://open.spotify.com/playlist/1234567890123456789012".into()],
        owner: None,
        data: None,
        base: 0,
        marks: vec![],
        order: vec![],
        first_saved: None,
        preview: vec![],
    };
    let initial = storage::seed(&server, "abc", &server.import_settings(), vec![empty])
        .await
        .unwrap();
    let pid = &initial[0].pid;
    server.app.inner.lock().lib.rename(pid, "Mine");
    drop(server);
    let restored = fresh(dir.path());
    let mut target = {
        let mut jobs = restored.spotify.jobs.lock();
        jobs[0].result = None;
        jobs[0].progress.targets[0].clone()
    };
    let entry = Arc::make_mut(&mut target);
    let mut source = source_rows(&["A"]);
    let data = source[0]
        .remove(0)
        .load(&restored.import_settings(), None)
        .await
        .unwrap();
    entry.data = Some(Arc::new(data));
    entry.marks = vec![Mark::Pending];
    storage::catalogue(&restored, "abc", &restored.import_settings(), target)
        .await
        .unwrap();
    assert_eq!(Library::load(dir.path()).get(pid).unwrap().name, "Mine");
}

#[tokio::test]
async fn a_concurrent_library_edit_wins_before_the_batch_is_reapplied() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    insert_job(&server, Destination::New);
    let original = server.app.inner.lock().lib.active.clone();
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    let player = server.app.inner.clone();
    let route = server.import_settings();
    let pid = storage::edit(
        &server,
        "abc",
        Some(&route),
        move |copy, _| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                let mut e = player.try_lock().expect("preparation held the engine lock");
                let id = e.lib.active.clone();
                e.lib.rename(&id, "Edited during the import");
            }
            Ok(copy.import_target(None, false, "New list", "").unwrap())
        },
        |_, _| {},
    )
    .await
    .unwrap();
    let saved = Library::load(dir.path());
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(saved.lists.len(), 2);
    assert_eq!(
        saved.get(&original).unwrap().name,
        "Edited during the import"
    );
    assert_eq!(saved.get(&pid).unwrap().name, "New list");
    assert_eq!(saved.active, original);
}

#[tokio::test]
async fn resuming_an_independent_destination_after_the_original_playlist_was_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let original = server.app.inner.lock().lib.active.clone();
    server
        .app
        .inner
        .lock()
        .lib
        .add(&original, vec![hit("existing")]);
    insert_job(&server, Destination::Playlist(original.clone()));
    run(
        &server,
        "abc",
        &server.import_settings(),
        Some(source_rows(&["A", "B"])),
        |song| async move {
            if song.id == "B" {
                Err("offline".into())
            } else {
                Ok(Some(hit(&song.id)))
            }
        },
    )
    .await
    .unwrap();
    let frame = progress(&server);
    let pid = text(&frame["pid"]);
    assert_ne!(pid, original);
    assert_eq!(frame["saved"], 1);
    server.app.inner.lock().lib.delete(&original);
    let restored = fresh(dir.path());
    restored.spotify.jobs.lock()[0].result = None;
    run(
        &restored,
        "abc",
        &restored.import_settings(),
        None,
        |song| async move {
            assert_eq!(song.id, "B");
            Ok(Some(hit(&song.id)))
        },
    )
    .await
    .unwrap();
    let disk = Library::load(dir.path());
    assert_eq!(titles(&disk, pid), ["A", "B"]);
    assert!(disk.get(&original).is_none());
    assert!(disk.get(pid).unwrap().import.is_none());
}

#[tokio::test]
async fn deleting_or_editing_one_target_leaves_the_other_selection_independent() {
    for deleted in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let server = fresh(dir.path());
        server
            .spotify
            .jobs
            .lock()
            .push_front(Job::new("abc".into(), Destination::New, 2, false));
        let mut groups = source_rows(&["A", "B"]);
        groups.extend(source_rows(&["C"]));
        let worker = &server;
        run(
            &server,
            "abc",
            &server.import_settings(),
            Some(groups),
            |song| async move {
                if song.id == "B" {
                    let frame = wait_for(worker, |s| s["saved"] == 1).await;
                    let mut e = worker.app.inner.lock();
                    let pid = text(&frame["pid"]);
                    if deleted {
                        e.lib.delete(pid);
                    } else {
                        e.lib.remove(pid, text(&hit("A")["url"]));
                    }
                }
                Ok(Some(hit(&song.id)))
            },
        )
        .await
        .unwrap();
        let frame = progress(&server);
        assert!(frame["reports"][0]["error"].is_string(), "{frame}");
        assert_eq!(frame["reports"][1]["ok"], true);
        assert_eq!(frame["resumable"], !deleted);
        let disk = Library::load(dir.path());
        let first = disk.get(text(&frame["reports"][0]["pid"]));
        if deleted {
            assert!(first.is_none());
        } else {
            assert!(first.unwrap().tracks.is_empty());
            assert!(first.unwrap().import.is_some());
        }
        let second = text(&frame["reports"][1]["pid"]);
        assert_eq!(titles(&disk, second), ["C"]);
        assert!(disk.get(second).unwrap().import.is_none());
    }
}

#[tokio::test]
async fn a_stale_panel_cannot_cancel_or_dismiss_a_new_worker() {
    let dir = tempfile::tempdir().unwrap();
    let server = fresh(dir.path());
    let (pid, task) = interrupted(&server).await;
    let instance = server.app.inner.lock().instance;
    server.spotify.jobs.lock()[0].progress.attempt = Some("new".into());
    let mut cancel = json!({"cmd":"spotify_cancel","job":"abc","instance":instance});
    for previous in [Value::Null, json!("old")] {
        cancel["attempt"] = previous;
        let reply = command(&server, &cancel).await.0;
        assert_eq!(reply["done"], false, "{reply}");
        assert_eq!(reply["attempt"], "new");
    }
    cancel["attempt"] = json!("new");
    assert_eq!(command(&server, &cancel).await.0["resumable"], true);
    assert!(task.await.unwrap_err().is_cancelled());
    for action in ["spotify_keep", "spotify_resume"] {
        let stale = json!({"cmd":action,"job":"abc","attempt":"old","instance":instance});
        let reply = command(&server, &stale).await.0;
        assert_eq!(reply["done"], true);
        assert_eq!(reply["attempt"], "new");
        assert_eq!(reply["resumable"], true);
    }
    let keep = json!({"cmd":"spotify_keep","job":"abc","attempt":"new","instance":instance});
    let started = command(&server, &keep).await.0;
    assert_ne!(started["attempt"], "new");
    assert!(started["attempt"].is_string());
    let frame = wait_for(&server, |s| s["done"] == true).await;
    assert_eq!(frame["result"]["kept"], true);
    assert_eq!(titles(&Library::load(dir.path()), &pid), ["A", "C"]);
}
