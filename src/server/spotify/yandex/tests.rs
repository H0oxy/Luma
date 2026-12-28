use super::*;
use axum::{
    Form, Json, Router,
    http::HeaderMap,
    routing::{get, post},
};

const TOKEN: &str = "fake-long-private-token";

async fn fixture(router: Router, token: Option<&str>) -> Api {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut api = Api::new(token, None).unwrap();
    api.root = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    api
}

fn song_row(key: u64) -> Value {
    json!({"id":key,"title":"Test","artists":[{"name":"Sample"}],"durationMs":152350,"version":"Live"})
}

#[test]
fn shared_links_only_accept_playlist_paths() {
    for link in [
        "https://music.yandex.ru/users/me.test/playlists/42",
        "https://music.yandex.ru/playlists/lk.0e318ec6-b624-4fa2-a73a-ce4e255acac2",
        "https://music.yandex.ru/collection/tracks",
    ] {
        let share = format!("{}/?utm=secret#fragment", link.replace(".ru/", ".kz/"));
        assert_eq!(Source::parse(&share).unwrap().link(), link);
    }
    for bad in [
        "http://music.yandex.ru/playlists/foo",
        "https://music.yandex.ru.evil/playlists/id",
        "https://user@music.yandex.ru/playlists/id",
        "https://music.yandex.ru:444/playlists/id",
        "https://music.yandex.ru/users/abc%2Fdef/playlists/123",
        "https://music.yandex.ru/users/me/playlists/12/other",
        "https://music.yandex.ru/album/42",
        "https://music.yandex.ru/playlists/..",
    ] {
        assert!(Source::parse(bad).is_none());
    }
}

#[tokio::test]
async fn public_metadata_skips_sign_in_and_rejects_mismatched_lists() {
    let api = fixture(
        Router::new()
            .route(
                "/playlist/lk.123",
                get(|headers: HeaderMap| async move {
                    assert!(!headers.contains_key("authorization"));
                    Json(
                        json!({"result":{"playlistUuid":"lk.123","title":"Test","tracks":[
                            {"id":"11","track":song_row(11)}, {"track":song_row(11)},null
                        ]}}),
                    )
                }),
            )
            .route(
                "/users/12/playlists/55",
                get(|| async { Json(json!({"result":{"kind":54,"title":"Wrong","tracks":[]}})) }),
            ),
        None,
    )
    .await;
    assert!(api.read(&Source::Likes).await.is_err());
    let list = api.read(&Source::Shared("lk.123".into())).await.unwrap();
    assert_eq!(list.songs.len(), 2);
    assert_eq!(list.songs[0].id, list.songs[1].id);
    assert_eq!(list.skipped, 1);
    assert_eq!(list.songs[0].title, "Test (Live)");
    assert_eq!(list.songs[0].seconds, 152.35);
    assert!(
        api.read(&Source::User("12".into(), "55".into()))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn connection_and_likes_use_the_vault_and_preserve_order() {
    let dir = tempfile::tempdir().unwrap();
    let api=fixture(Router::new()
        .route("/account/status",get(|headers:HeaderMap|async move{
            assert_eq!(headers["authorization"],format!("OAuth {TOKEN}"));
            Json(json!({"result":{"account":{"uid":17}}}))
        }))
        .route("/users/17/playlists/list",get(||async{
            Json(json!({"result":[{"kind":3,"uid":17,"title":"Likes"},{"kind":501,"uid":17,"title":"Old transfer","trackCount":0},{"kind":104,"uid":"17","title":"Own","trackCount":2}]}))
        }))
        .route("/users/17/likes/playlists",get(||async{
            Json(json!({"result":[{"playlist":{"kind":"9","owner":{"uid":18},"title":"Saved"}}]}))
        }))
        .route("/users/17/likes/tracks",get(||async{
            Json(json!({"result":{"library":{"tracks":[{"id":"3"},{"id":1},{"id":2}]}}}))
        }))
        .route("/tracks",post(|Form(fields):Form<HashMap<String,String>>|async move{
            assert_eq!(fields["track-ids"],"3,1,2");
            Json(json!({"result":[song_row(2),song_row(3),song_row(4)]}))
        })),Some(TOKEN)).await;
    assert!(!Api::load(dir.path()).unwrap().connected());
    api.save(dir.path(), TOKEN).await.unwrap();
    let mut restored = Api::load(dir.path()).unwrap();
    restored.root = api.root;
    let library = restored.library().await.unwrap();
    assert_eq!(library["lists"].as_array().unwrap().len(), 2);
    assert_eq!(library["liked_count"], 3);
    assert_eq!(library["lists"][0]["title"], "Own");
    assert_eq!(
        library["lists"][1]["url"],
        "https://music.yandex.ru/users/18/playlists/9"
    );
    assert!(!library.to_string().contains(TOKEN));
    let list = restored.read(&Source::Likes).await.unwrap();
    assert_eq!(list.skipped, 1);
    assert_eq!(
        list.songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["3", "2"]
    );
    Api::logout(dir.path()).unwrap();
    assert!(!Api::load(dir.path()).unwrap().connected());
}

#[tokio::test]
async fn long_lists_and_likes_resolve_every_batch_in_order() {
    let ids = || (1..=613).map(|id| json!({"id":id})).collect::<Vec<_>>();
    let mut api = fixture(
        Router::new()
            .route(
                "/users/17/likes/tracks",
                get(move || async move { Json(json!({"result":{"library":{"tracks":ids()}}})) }),
            )
            .route(
                "/playlist/long",
                get(move || async move {
                    Json(json!({"result":{"title":"List","trackCount":613,"tracks":ids()}}))
                }),
            )
            .route(
                "/tracks",
                post(|Form(fields): Form<HashMap<String, String>>| async move {
                    let batch: Vec<_> = fields["track-ids"]
                        .split(',')
                        .rev()
                        .map(|key| song_row(key.parse().unwrap()))
                        .collect();
                    assert!(batch.len() <= 100);
                    Json(json!({"result":batch}))
                }),
            ),
        Some(TOKEN),
    )
    .await;
    api.uid = Some("17".into());
    for src in [Source::Shared("long".into()), Source::Likes] {
        let list = api.read(&src).await.unwrap();
        assert_eq!(list.songs.len(), 613);
        assert_eq!(list.songs[612].id, "613");
        assert_eq!(list.skipped, 0);
    }
}

#[tokio::test]
async fn selected_lists_are_saved_independently_or_merged_in_order() {
    use crate::{
        App,
        server::{
            Server,
            spotify::{Destination, Import, Job, progressive::run},
        },
    };
    let api = fixture(
        Router::new()
            .route(
                "/playlist/first",
                get(|| async {
                    Json(json!({"result":{"title":"First","tracks":[song_row(1),song_row(2)]}}))
                }),
            )
            .route(
                "/playlist/second",
                get(|| async {
                    Json(json!({"result":{"title":"Second","tracks":[song_row(2),song_row(3)]}}))
                }),
            ),
        None,
    )
    .await;
    for merge in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let server = Server::new(app);
        let pid = server.app.inner.lock().lib.active.clone();
        let route = server.import_settings();
        let task = tokio::spawn(std::future::pending::<()>());
        let job = Job {
            key: "batch".into(),
            yandex: true,
            collections: if merge { 1 } else { 2 },
            completed: vec![],
            title: String::new(),
            pending: Default::default(),
            destination: if merge {
                Destination::Merged
            } else {
                Destination::New
            },
            total: 0,
            processed: 0,
            matched: 0,
            result: None,
            task: Some(task.abort_handle()),
            progress: Default::default(),
        };
        let items = |s: &str| Import::Yandex(api.clone(), Source::Shared(s.to_owned()));
        let groups = if merge {
            vec![vec![items("first"), items("second")]]
        } else {
            vec![vec![items("first")], vec![items("second")]]
        };
        // Even a completely empty existing playlist must remain untouched.
        let lookup = |song: Song| {
            let frame = server.spotify.progress(&json!({"job":"batch"})).0;
            assert_eq!(frame["current"], "Sample — Test (Live)");
            async move {
                Ok(Some(
                    json!({"url":format!("https://soundcloud.com/test/{}",song.id),"title":song.id,"duration":song.seconds}),
                ))
            }
        };
        server.spotify.jobs.lock().push_front(job);
        let dock = crate::server::snapshot(&server, false);
        assert_eq!(
            dock["import_job"],
            json!({"job":"batch","service":"yandex"})
        );
        assert!(
            crate::server::snapshot(&server, true)
                .get("import_job")
                .is_none()
        );
        run(&server, "batch", &route, Some(groups), lookup)
            .await
            .unwrap();
        let status = server.spotify.progress(&json!({"job":"batch"})).0;
        assert_eq!(status["done"], true);
        assert!(status["current"].is_null());
        assert!(
            crate::server::snapshot(&server, false)
                .get("import_job")
                .is_none()
        );
        assert_eq!(status["result"]["ok"], true);
        let e = server.app.inner.lock();
        assert!(e.lib.get(&pid).unwrap().tracks.is_empty());
        assert_eq!(e.lib.lists.len(), if merge { 2 } else { 3 });
        let titles = |id: &str| {
            e.lib
                .get(id)
                .unwrap()
                .tracks
                .iter()
                .map(|t| t["title"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        if merge {
            assert_eq!(status["skipped"], 1);
            assert_eq!(
                status["result"]["name"],
                crate::i18n::text("Яндекс Музыка", "Yandex Music")
            );
            assert_eq!(
                titles(status["result"]["pid"].as_str().unwrap()),
                ["1", "2", "3"]
            );
        } else {
            let reports = status["reports"].as_array().unwrap();
            assert_eq!(reports.len(), 2);
            assert_eq!(reports[0]["name"], "First");
            assert_eq!(reports[1]["name"], "Second");
            assert_eq!(titles(reports[0]["pid"].as_str().unwrap()), ["1", "2"]);
            assert_eq!(titles(reports[1]["pid"].as_str().unwrap()), ["2", "3"]);
        }
        task.abort();
    }
}

#[tokio::test]
async fn malformed_likes_return_an_error_and_broken_credentials_allow_reconnection() {
    use crate::{
        App,
        server::{Server, spotify::command},
    };
    let mut api = fixture(
        Router::new().route(
            "/users/17/likes/tracks",
            get(|| async { Json(json!({"result":[]})) }),
        ),
        Some(TOKEN),
    )
    .await;
    api.uid = Some("17".into());
    assert_eq!(api.read(&Source::Likes).await.unwrap_err(), invalid());

    let dir = tempfile::tempdir().unwrap();
    let (app, _) = App::new(dir.path());
    let server = Server::new(app);
    let instance = server.app.inner.lock().instance;
    vault::write(&dir.path().join(ACCOUNT), &json!({"uid":17})).unwrap();
    let result = command(&server, &json!({"cmd":"yandex_status","instance":instance}))
        .await
        .0;
    assert_eq!(result["ok"], true);
    assert_eq!(result["connected"], false);
    assert!(result["error"].is_string());
    Api::logout(dir.path()).unwrap();
}

#[tokio::test]
async fn rejected_login_is_redacted_and_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let api = fixture(
        Router::new().route(
            "/account/status",
            get(|| async { (StatusCode::UNAUTHORIZED, TOKEN) }),
        ),
        Some(TOKEN),
    )
    .await;
    assert!(
        !api.save(dir.path(), TOKEN)
            .await
            .unwrap_err()
            .contains(TOKEN)
    );
    assert!(!Api::load(dir.path()).unwrap().connected());
    assert!(Api::new(Some("https://example.com/token"), None).is_err());
}

#[tokio::test]
async fn merged_likes_bind_the_owner_even_when_the_first_link_is_public() {
    use crate::server::spotify::{Import, LikesOwner};
    let mut api = fixture(Router::new(), Some(TOKEN)).await;
    api.uid = Some("12345678901234".into());
    let imports = [
        Import::Yandex(api.clone(), Source::Shared("public".into())),
        Import::Yandex(api.clone(), Source::Likes),
    ];
    let owner = LikesOwner::group(&imports).unwrap().unwrap();
    let saved = serde_json::to_string(&owner).unwrap();
    assert!(!saved.contains("12345678901234") && !saved.contains(TOKEN));
    let restored = serde_json::from_str(&saved).unwrap();
    assert!(owner.check(Some(&restored)).is_ok());
    api.uid = Some("12345678901235".into());
    for stale in [None, Some(&restored)] {
        let wrong = Import::Yandex(api.clone(), Source::Likes);
        let expected = LikesOwner::Yandex(api.library_owner().unwrap())
            .check(stale)
            .unwrap_err();
        assert_eq!(wrong.load(&Value::Null, stale).await.err(), Some(expected));
    }
}
