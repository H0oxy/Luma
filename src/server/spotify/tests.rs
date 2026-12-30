use super::*;
use crate::App;
use api::Song;

const ID: &str = "4cOdK2wGLETKBW3PvgPWqT";
const VIDEO: &str = "https://www.youtube.com/watch?v=abcdefghijk";

fn song(name: &str) -> Song {
    Song {
        id: ID.into(),
        artists: vec!["Валерий Меладзе".into()],
        title: name.into(),
        seconds: 216.3,
    }
}

fn hit(title: &str, artist: &str, duration: usize) -> Value {
    json!({"title":title,"artist":artist,"duration":duration,"url":VIDEO})
}

#[test]
fn shared_links_and_uris_resolve_to_fixed_catalog_ids_only() {
    assert_eq!(
        short_link("https://spotify.link/az98x?si=secret").as_deref(),
        Some("https://spotify.link/az98x")
    );
    assert!(short_link("https://spoti.fi.example.org/abc").is_none());
    assert!(short_link("https://spotify.link/abc/def").is_none());
    assert!(short_link("https://fake@spoti.fi/abc").is_none());
    assert_eq!(
        source(&format!("https://open.spotify.com/user/old/playlist/{ID}"))
            .unwrap()
            .1,
        ID
    );
    for kind in ["track", "playlist", "album"] {
        for input in [
            format!("spotify:{kind}:{ID}"),
            format!("https://open.spotify.com/intl-ru/{kind}/{ID}?si=secret#share"),
            format!("https://open.spotify.com/{kind}/{ID}/"),
            format!("https://open.spotify.com/embed/{kind}/{ID}?utm_source=generator"),
        ] {
            assert_eq!(source(&input), Some((kind.to_string(), ID.to_string())));
        }
    }
    for input in [
        format!("https://open.spotify.com.evil.example/track/{ID}"),
        format!("https://spoof@open.spotify.com/track/{ID}"),
        format!("https://open.spotify.com:9000/track/{ID}"),
        format!("https://open.spotify.com/artist/{ID}"),
        format!("https://open.spotify.com/playlist/{ID}/track/{ID}"),
        format!("https://open.spotify.com/playlist/{ID}%2F"),
        format!("spotify:track:{ID}:extra"),
        "https://spotify.link/secret".into(),
        "spotify:track:abc".into(),
    ] {
        assert!(source(&input).is_none());
    }
}

#[test]
fn matching_prefers_the_release_and_avoids_covers_edits_and_wrong_titles() {
    let route = json!({"music_sites":["youtube.com","youtu.be"]});
    let wanted = song("Магдалина");
    let best = |hits| matching::best(&wanted, hits, &route);
    let release = hit("Магдалина", "Валерий Меладзе - Topic", 216);
    let video = hit(
        "Валерий Меладзе — Магдалина (Официальный клип)",
        "Music",
        219,
    );
    let bad = vec![
        hit("Магдалина", "Other singer", 216),
        hit("Магдалина", "Валерий Меладзе", 152),
        hit("Магдалина", "Валерий Меладзе", 0),
        hit("Магдалина 2", "Валерий Меладзе", 216),
        hit("Магдалинария", "Валерий Меладзе", 216),
        hit("Валерий Меладзе - Магдалина (cover)", "Radio", 216),
        hit("Магдалина (Remix)", "Валерий Меладзе - Topic", 216),
        hit("Магдалина (Live)", "Валерий Меладзе - Topic", 216),
        hit("Магдалина (slowed + reverb)", "Валерий Меладзе", 216),
        hit("Валерий Меладзе - Магдалина | Тональность -2", "Music", 216),
    ];
    assert!(best(bad).is_none());
    assert_eq!(best(vec![video.clone()]), Some(video.clone()));
    assert_eq!(best(vec![video, release.clone()]), Some(release.clone()));
    assert!(matching::best(&song("Магдалина (Live)"), vec![release.clone()], &route).is_none());
    assert!(matching::best(&wanted, vec![release.clone()], &json!({"music_sites":[]})).is_none());
    let mut invalid = release;
    invalid["url"] = json!("https://www.youtube.com.evil.test/watch?v=abcdefghijk");
    assert!(best(vec![invalid]).is_none());
}

#[test]
fn matching_credits_featured_artists_and_verifies_a_separate_artist() {
    let route = json!({"music_sites":["youtube.com"]});
    let mut wanted = song("Ёлки (feat. Guest)");
    wanted.artists.push("Guest".into());
    let original = hit("Елки", "Валерий Меладзе - Topic", 216);
    assert_eq!(
        matching::best(&wanted, vec![original.clone()], &route),
        Some(original)
    );
    wanted.title = "Every Time".into();
    wanted.seconds = 92.;
    wanted.artists = vec!["LAZZY2WICE".into()];
    let official = hit("Every Time", "LAZZY2WICE", 92);
    assert_eq!(
        matching::best(&wanted, vec![official.clone()], &route),
        Some(official)
    );
    wanted.artists = vec!["Every".into()];
    assert!(matching::best(&wanted, vec![hit("Every Time", "Other", 92)], &route).is_none());
}

#[tokio::test]
async fn stale_panels_disabled_sources_and_invalid_targets_fail_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let instance = server.app.inner.lock().instance;
    let url = format!("spotify:playlist:{ID}");
    for data in [
        json!({"instance":instance.wrapping_add(1),"cmd":"spotify_status"}),
        json!({"instance":instance,"cmd":"spotify_import","url":url,"queue":true}),
        json!({"instance":instance,"cmd":"spotify_import","url":url,"id":"deleted"}),
        json!({"instance":instance,"cmd":"spotify_import","url":"https://unrelated.example"}),
        json!({"instance":instance,"cmd":"spotify_open","id":"../../other"}),
    ] {
        assert_eq!(command(&server, &data).await.0["ok"], false);
    }
    server.app.inner.lock().s["music_sites"] = json!([]);
    let data = json!({"instance":instance,"cmd":"spotify_search","q":"a"});
    assert_eq!(command(&server, &data).await.0, enable_sources().0);
    assert!(server.spotify.jobs.lock().is_empty());
}

#[tokio::test]
async fn personal_links_require_sign_in_and_never_request_a_public_card() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let instance = server.app.inner.lock().instance;
    for (cmd, url) in [
        ("spotify_import", "spotify:collection:tracks"),
        (
            "spotify_import",
            "https://open.spotify.com/intl-ru/collection/tracks",
        ),
        ("yandex_import", "https://music.yandex.ru/collection/tracks"),
    ] {
        let reply = command(&server, &json!({"cmd":cmd,"instance":instance,"url":url}))
            .await
            .0;
        assert_eq!(reply["login_required"], true);
    }
    assert!(server.spotify.jobs.lock().is_empty());
}

#[test]
fn soundcloud_only_import_creates_a_separate_playlist_and_preserves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let pid = server.app.inner.lock().lib.active.clone();
    let link = "https://music.yandex.ru/playlists/lk.123";
    let old = hit("Original", "Test", 120);
    let mut matched = hit("Matched", "Sample", 105);
    matched["url"] = json!("https://soundcloud.com/sample/matched");
    {
        let mut e = server.app.inner.lock();
        e.lib.add(&pid, vec![old.clone()]);
        e.s["music_sites"] = json!(["soundcloud.com"]);
    }
    let route = server.import_settings();
    assert!(sources_enabled(&route));
    assert!(!sources_enabled(&json!({"music_sites":[]})));
    let save = |track| {
        commit(
            &server,
            &Destination::Playlist(pid.clone()),
            link,
            &route,
            None,
            ("My music".into(), vec![track], true, false),
        )
        .0
    };
    assert_eq!(save(old.clone())["ok"], false);
    let result = save(matched.clone());
    assert_eq!(result["added"], 1);
    assert_ne!(result["pid"], pid);
    let e = server.app.inner.lock();
    assert_eq!(e.lib.get(&pid).unwrap().tracks.as_slice(), [old]);
    let new = e.lib.get(text(&result["pid"])).unwrap();
    assert_eq!(new.source, link);
    assert_eq!(new.tracks.as_slice(), [matched]);
}

#[tokio::test]
async fn spotify_queue_priority_is_reserved_before_expansion_and_matching() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let route = server.import_settings();
    let input = json!({"url":"https://spoti.fi/fixture","queue":true});
    let target = import_target(&server, &input, async |link| {
        assert_eq!(link, "https://spoti.fi/fixture");
        tokio::task::yield_now().await;
        Some(("track".into(), ID.into()))
    });
    tokio::pin!(target);
    assert!(futures_util::poll!(&mut target).is_pending());
    {
        let mut e = server.app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(
            &pid,
            vec![json!({"url":"https://example.com/A","title":"A"})],
        );
        e.command(&json!({"cmd":"pl_play","id":pid,"index":0}));
    }
    let save = |add| {
        commit(
            &server,
            &Destination::Queue,
            &format!("https://open.spotify.com/track/{ID}"),
            &route,
            Some(add),
            ("Song".into(), vec![hit("Song", "Artist", 88)], false, false),
        )
        .0
    };
    let (_, _, earlier) = target.await.unwrap();
    let later = import_target(&server, &input, async |_| Some(("track".into(), ID.into())))
        .await
        .unwrap()
        .2;
    assert_eq!(save(earlier.unwrap())["ok"], true);
    assert_eq!(save(later.unwrap())["ok"], true);
    let state = server.app.inner.lock().snapshot();
    let rows = state["personal_queue"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["deferred"], true);
    assert_eq!(rows[1]["deferred"], true);
}

#[test]
fn playlist_commit_rechecks_sources_destination_and_blocks_in_match_order() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let pid = server.app.inner.lock().lib.active.clone();
    let route = server.import_settings();
    let a = hit("One", "Test", 55);
    let mut b = hit("Two", "Test", 99);
    b["url"] = json!("https://www.youtube.com/watch?v=123456789ab");
    let url = format!("https://open.spotify.com/playlist/{ID}");
    let save = |target: &str, rows| {
        commit(
            &server,
            &Destination::Playlist(target.into()),
            &url,
            &route,
            None,
            ("My music".into(), rows, true, false),
        )
        .0
    };
    assert_eq!(save("deleted", vec![a.clone()])["ok"], false);
    server.app.inner.lock().s["music_proxy"] = json!("http://127.0.0.1:11111");
    assert_eq!(save(&pid, vec![a.clone()])["ok"], false);
    server.app.inner.lock().s["music_proxy"] = route["music_proxy"].clone();
    server.app.inner.lock().s["blacklist"] = json!(["Two"]);
    let result = save(&pid, vec![b, a.clone(), a.clone()]);
    assert_eq!(result["banned"], 1);
    assert_eq!(result["added"], 1);
    let e = server.app.inner.lock();
    let list = e.lib.get(&pid).unwrap();
    assert_eq!(list.source, url);
    assert_eq!(list.name, "My music");
    assert_eq!(list.tracks.as_slice(), [a]);
}

#[test]
fn explicit_targets_append_without_renaming_and_batch_choices_always_create() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let pid = {
        let mut e = server.app.inner.lock();
        e.lib.create("Mine", false, "original")
    };
    let route = server.import_settings();
    let input = json!({"destination":pid});
    assert_eq!(Destination::parse(&input, 2), Some(Destination::New));
    assert_eq!(
        Destination::parse(&json!({"merge":true,"destination":pid}), 1),
        Some(Destination::Merged)
    );
    assert_eq!(
        Destination::parse(&json!({"destination":null}), 1),
        Some(Destination::New)
    );
    let target = Destination::parse(&input, 1).unwrap();
    let save = |dest| {
        commit(
            &server,
            dest,
            "https://open.spotify.com/collection/tracks",
            &route,
            None,
            (
                "Liked Songs".into(),
                vec![hit("One", "Artist", 88)],
                true,
                false,
            ),
        )
        .0
    };
    assert_eq!(save(&target)["added"], 1);
    assert_eq!(save(&target)["added"], 0);
    assert_eq!(save(&Destination::Append("missing".into()))["ok"], false);
    let e = server.app.inner.lock();
    assert_eq!(e.lib.lists.len(), 2);
    let p = e.lib.get(&pid).unwrap();
    assert_eq!(p.name, "Mine");
    assert_eq!(p.source, "original");
    assert_eq!(p.tracks.len(), 1);
}

#[tokio::test]
async fn progress_recovers_after_reload_and_cancel_excludes_late_writes() {
    let state = State::default();
    let task = tokio::spawn(std::future::pending::<()>());
    state.jobs.lock().push_back(Job {
        key: "job1".into(),
        yandex: false,
        collections: 1,
        completed: Vec::new(),
        title: String::new(),
        pending: VecDeque::from(["Artist — Song".into()]),
        destination: Destination::Playlist("p".into()),
        total: 8,
        processed: 5,
        matched: 4,
        result: None,
        task: Some(task.abort_handle()),
        progress: Default::default(),
    });
    let current = state.progress(&json!({"cmd":"spotify_progress"})).0;
    assert_eq!(current["job"], "job1");
    assert_eq!(current["skipped"], 1);
    assert_eq!(current["id"], "p");
    assert_eq!(current["current"], "Artist — Song");
    assert!(state.status(json!({})).0["import_job"].is_null());
    assert_eq!(
        state
            .progress(&json!({"cmd":"spotify_cancel","job":"stale"}))
            .0["ok"],
        false
    );
    state.cancel_active(true);
    assert!(state.jobs.lock()[0].result.is_none());
    let stopped = state
        .progress(&json!({"cmd":"spotify_cancel","job":"job1"}))
        .0;
    assert_eq!(stopped["done"], true);
    assert!(stopped["current"].is_null());
    assert_eq!(stopped["result"]["ok"], false);
    state.update("job1", |_| panic!("late import after cancellation"));
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        state.progress(&json!({"cmd":"spotify_progress"})).0["job"],
        ""
    );
}
