//! Shared Spotify and Yandex Music import jobs. Only matched YouTube or
//! SoundCloud recordings reach the regular playlist and manual queue code.
mod api;
mod matching;
mod mix;
mod progressive;
mod public;
#[cfg(test)]
mod tests;
mod yandex;

use super::{Server, clean, error, response, restarted, save_listing, text};
use crate::{engine::ManualAdd, i18n, music};
use api::{Api, Playlist};
use axum::Json;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, OnceLock},
};
use tokio::task::AbortHandle;

#[derive(Default, Clone)]
pub(super) struct State {
    api: Arc<OnceLock<Api>>,
    yandex_auth: Arc<tokio::sync::Mutex<()>>,
    jobs: Arc<Mutex<VecDeque<Job>>>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}

// Never request a panel-supplied URL. Rebuild the public link without tracking
// or private sharing parameters, and call only the fixed catalog API hosts.
fn source(input: &str) -> Option<(String, String)> {
    let parse = |kind: &str, id: &str| {
        ((matches!(kind, "track" | "playlist" | "album") && valid_id(id))
            || (kind == "collection" && id == "tracks"))
            .then(|| (kind.to_owned(), id.to_owned()))
    };
    let input = input.trim();
    if let Some(uri) = input.strip_prefix("spotify:") {
        let (kind, id) = uri.split_once(':')?;
        return parse(kind, id);
    }
    let url = url::Url::parse(input).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("open.spotify.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path: Vec<_> = url.path().trim_matches('/').split('/').collect();
    match path.as_slice() {
        [kind, id] => parse(kind, id),
        [locale, kind, id] if locale.starts_with("intl-") || *locale == "embed" => parse(kind, id),
        ["user", _, "playlist", id] => parse("playlist", id),
        _ => None,
    }
}

// A shortened share link needs only its redirect header. Never authorize
// the shortener, fetch a redirect destination or forward query parameters.
fn short_link(input: &str) -> Option<String> {
    let url = url::Url::parse(input.trim()).ok()?;
    let host = url.host_str()?;
    let code = url.path().strip_prefix('/')?;
    (url.scheme() == "https"
        && matches!(host, "spotify.link" | "spoti.fi")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && (3..=128).contains(&code.len())
        && code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then(|| format!("https://{host}/{code}"))
}

async fn import_target(
    server: &Server,
    d: &Value,
    expand: impl AsyncFnOnce(String) -> Option<(String, String)>,
) -> Option<(String, String, Option<ManualAdd>)> {
    // A short link may take several seconds to identify its track.
    let add = (d["queue"] == true).then(|| ManualAdd::new(&server.app.inner));
    let input = text(&d["url"]);
    let (kind, id) = if let Some(link) = short_link(input) {
        expand(link).await?
    } else {
        source(input)?
    };
    Some((kind, id, add))
}

async fn expand(link: String) -> Option<(String, String)> {
    let response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok()?
        .get(link)
        .send()
        .await
        .ok()?;
    if !response.status().is_redirection() {
        return None;
    }
    source(
        response
            .headers()
            .get(reqwest::header::LOCATION)?
            .to_str()
            .ok()?,
    )
}

fn expired() -> Json<Value> {
    error(i18n::text(
        "Цель импорта или настройки источников изменились. Повторите импорт",
        "The import destination or source settings changed. Import again.",
    ))
}

fn enable_sources() -> Json<Value> {
    error(i18n::text(
        "Включите YouTube или SoundCloud в источниках музыки.",
        "Enable YouTube or SoundCloud in Music sources.",
    ))
}

async fn yandex_command(server: &Server, d: &Value, cmd: &str) -> Json<Value> {
    let dir = server.app.inner.lock().dir.clone();
    let state = &server.spotify;
    let guard = state.yandex_auth.lock().await;
    if cmd == "yandex_logout" {
        state.cancel_active(true);
        return match yandex::Api::logout(&dir) {
            Ok(()) => response(json!({})),
            Err(reason) => error(reason),
        };
    }
    if cmd == "yandex_login" {
        return match yandex::Api::login(&dir, text(&d["token"]).trim()).await {
            Ok(()) => response(json!({})),
            Err(reason) => error(reason),
        };
    }
    let api = match yandex::Api::load(&dir) {
        Ok(api) => api,
        Err(reason) if cmd == "yandex_status" => {
            return state.status(json!({"connected":false,"error":reason}));
        }
        Err(reason) => return error(reason),
    };
    match cmd {
        "yandex_status" => state.status(json!({"connected":api.connected()})),
        "yandex_library" => {
            drop(guard);
            match api.library().await {
                Ok(data) => response(data),
                Err(reason) => error(reason),
            }
        }
        "yandex_batch" if api.connected() => selection(server, d, |link| {
            Some(Import::Yandex(api.clone(), yandex::Source::parse(link)?))
        }),
        "yandex_batch" => error(i18n::text(
            "Подключите Яндекс Музыку.",
            "Connect Yandex Music.",
        )),
        "yandex_import" => {
            let Some(source) = yandex::Source::parse(text(&d["url"])) else {
                return error(i18n::text(
                    "Нужна ссылка на плейлист Яндекс Музыки.",
                    "Enter a Yandex Music playlist link.",
                ));
            };
            if source == yandex::Source::Likes && !api.connected() {
                return response(
                    json!({"login_required":true,"error":i18n::text("Подключите Яндекс Музыку для импорта «Мне нравится».","Connect Yandex Music to import Liked Songs.")}),
                );
            }
            start(
                server,
                d,
                server.import_settings(),
                vec![Import::Yandex(api, source)],
                None,
            )
        }
        _ => error(i18n::text("Неизвестная команда", "Unknown command.")),
    }
}

pub(super) async fn command(server: &Server, d: &Value) -> Json<Value> {
    if d["instance"] != server.app.inner.lock().instance {
        return error(restarted());
    }
    let state = &server.spotify;
    let cmd = text(&d["cmd"]);
    if cmd == "yandex_authorize" {
        // Public browser sign-in link from the Yandex Music token guide.
        // The redirect remains on music.yandex.ru, outside the dock.
        crate::open_url(
            "https://oauth.yandex.ru/authorize?response_type=token&client_id=23cabbbdc6cd418abb4b39c32c41195d",
        );
        return response(json!({}));
    }
    if cmd == "yandex_guide" {
        crate::open_url("https://ym.marshal.dev/token/#implicit-oauth");
        return response(json!({}));
    }
    if cmd.starts_with("yandex_") {
        return yandex_command(server, d, cmd).await;
    }
    match cmd {
        "spotify_dashboard" => {
            crate::open_url("https://developer.spotify.com/dashboard");
            return response(json!({}));
        }
        "spotify_open_search" => {
            let query = clean(&d["q"]);
            if query.is_empty() || query.chars().count() > 250 {
                return error(i18n::text("Проверьте запрос", "Check your query."));
            }
            let mut url = url::Url::parse("https://open.spotify.com/search").unwrap();
            url.path_segments_mut().unwrap().push(&query);
            crate::open_url(url.as_str());
            return response(json!({}));
        }
        "spotify_open" => {
            let id = text(&d["id"]);
            if !valid_id(id) {
                return error(i18n::text("Неверный ID трека", "Invalid track ID."));
            }
            crate::open_url(&format!("https://open.spotify.com/track/{id}"));
            return response(json!({}));
        }
        "spotify_progress" | "spotify_cancel" => return state.progress(d),
        "spotify_resume" | "spotify_keep" => return progressive::control(server, d),
        _ => {}
    }
    let api = state.api(server);
    match cmd {
        "spotify_status" => state.status(api.status()),
        "spotify_login" => match api.login(text(&d["client_id"]).trim()).await {
            Ok(url) => {
                crate::open_url(&url);
                response(json!({}))
            }
            Err(reason) => error(reason),
        },
        "spotify_cancel_login" => {
            api.cancel_login();
            response(json!({}))
        }
        "spotify_logout" => {
            state.cancel_active(false);
            match api.logout() {
                Ok(()) => response(json!({})),
                Err(reason) => error(reason),
            }
        }
        "spotify_library" => match api.library(d["offset"].as_u64().unwrap_or_default()).await {
            Ok(data) => response(data),
            Err(failure) => response(json!({
                "error": failure.reason, "login_required":api.status()["connected"] != true
            })),
        },
        "spotify_batch" => {
            let status = api.status();
            if status["connected"] != true {
                return login_required();
            }
            selection(server, d, |link| {
                let (kind, id) = source(link)?;
                if kind != "playlist" && !(kind == "collection" && status["library_access"] == true)
                {
                    return None;
                }
                Some(Import::Spotify(api.clone(), kind, id))
            })
        }
        "spotify_search" | "spotify_import" => {
            let route = server.import_settings();
            if cmd == "spotify_import" {
                if let Some(data) = d.get("mix") {
                    let mix = match mix::parse(data) {
                        Ok(mix) => mix,
                        Err(reason) => return error(reason),
                    };
                    return start(server, d, route, vec![Import::Mix(mix)], None);
                }
                let Some((kind, id, add)) = import_target(server, d, expand).await else {
                    return error(i18n::text(
                        "Нужна полная ссылка open.spotify.com на трек, альбом или плейлист",
                        "Enter a full open.spotify.com track, album or playlist link.",
                    ));
                };
                if !Server::current_route(&server.app.inner.lock(), &route) {
                    return expired();
                }
                if kind == "collection" && api.status()["library_access"] != true {
                    return response(json!({"login_required":true,"error":i18n::text(
                        "Войдите в Spotify заново для доступа к «Мне нравится».",
                        "Sign in to Spotify again to read Liked Songs.")}));
                }
                return start(
                    server,
                    d,
                    route,
                    vec![Import::Spotify(api.clone(), kind, id)],
                    add,
                );
            }
            if !sources_enabled(&route) {
                return enable_sources();
            }
            let query = clean(&d["q"]);
            if query.is_empty() {
                return error(i18n::text("Введите название", "Enter a title."));
            }
            if api.status()["connected"] != true {
                return login_required();
            }
            match api.search(&query).await {
                Ok(_) if server.import_settings() != route => expired(),
                Ok(songs) => {
                    let results: Vec<_> = songs
                        .into_iter()
                        .map(|song| {
                            let mut row = json!(song);
                            row["url"] =
                                json!(format!("https://open.spotify.com/track/{}", song.id));
                            row
                        })
                        .collect();
                    response(json!({"results":results}))
                }
                Err(failure) => response(json!({
                    "error": failure.reason, "open_search": failure.restricted,
                })),
            }
        }
        _ => error(i18n::text(
            "Неизвестная команда Spotify",
            "Unknown Spotify command.",
        )),
    }
}

fn login_required() -> Json<Value> {
    response(json!({"login_required":true,"error":i18n::text(
        "Для поиска в Luma подключите Spotify или вставьте открытую ссылку",
        "Connect Spotify to search in Luma, or paste a public link.",
    )}))
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Destination {
    Queue,
    // Preserve the ordinary + button and Mix behaviour outside the picker.
    Playlist(String),
    Append(String),
    New,
    Merged,
}

impl Destination {
    fn parse(d: &Value, count: usize) -> Option<Self> {
        if d["queue"] == true {
            return Some(Self::Queue);
        }
        if d["merge"] == true {
            return Some(Self::Merged);
        }
        if count > 1 {
            return Some(Self::New);
        }
        match d.get("destination") {
            Some(Value::Null) => Some(Self::New),
            Some(Value::String(id)) => Some(Self::Append(id.clone())),
            Some(_) => None,
            None => Some(Self::Playlist(d["id"].as_str()?.to_owned())),
        }
    }

    fn id(&self) -> Option<&str> {
        match self {
            Self::Playlist(id) | Self::Append(id) => Some(id),
            _ => None,
        }
    }

    fn dialog(&self) -> bool {
        matches!(self, Self::Append(_) | Self::New | Self::Merged)
    }
}

struct Job {
    key: String,
    yandex: bool,
    collections: usize,
    completed: Vec<Value>,
    title: String,
    // At most BACKGROUND_LIMIT active lookup titles.
    pending: VecDeque<String>,
    destination: Destination,
    total: usize,
    processed: usize,
    matched: usize,
    result: Option<Value>,
    task: Option<AbortHandle>,
    progress: progressive::Progress,
}

impl Job {
    fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.result = Some(error(i18n::text("Импорт отменён", "Import cancelled.")).0);
    }

    fn record(&mut self, mut result: Value) {
        self.pending.clear();
        if self.collections == 1 {
            self.result = Some(result);
            return;
        }
        result["skipped"] = self.processed.saturating_sub(self.matched).into();
        result["title"] = std::mem::take(&mut self.title).into();
        self.completed.push(result);
        self.total = 0;
        self.processed = 0;
        self.matched = 0;
        if self.completed.len() == self.collections {
            self.result = Some(json!({"ok":true}));
            self.show_remaining();
        }
    }

    fn view(&self) -> Json<Value> {
        let mut data = json!({
            "job": self.key, "id":self.destination.id().unwrap_or_default(),
            "queue":self.destination == Destination::Queue, "dialog":self.destination.dialog(),
            "service":self.service(),
            "collections":self.collections, "finished":self.completed.len(), "title":self.title,
            "current":self.pending.front().filter(|_| self.result.is_none()),
            "reports": (self.result.is_some() && self.collections>1).then_some(&self.completed),
            "total":self.total, "processed":self.processed, "matched":self.matched,
            "skipped":self.processed.saturating_sub(self.matched), "done":self.result.is_some(), "result":self.result
        });
        self.add_progress(&mut data);
        response(data)
    }
}

impl State {
    fn api(&self, server: &Server) -> &Api {
        self.api.get_or_init(|| {
            let dir = server.app.inner.lock().dir.clone();
            Api::new(&dir)
        })
    }

    pub(super) fn connections(&self, server: &Server) -> (bool, bool) {
        let spotify = self.api(server).status()["connected"] == true;
        let dir = server.app.inner.lock().dir.clone();
        (spotify, yandex::saved(&dir))
    }

    fn status(&self, mut status: Value) -> Json<Value> {
        self.attach_job(&mut status);
        status["ok"] = true.into();
        Json(status)
    }

    // Only the dock needs the job identity to reattach after a reload.
    // Titles and counters stay in the dedicated progress response.
    pub(super) fn attach_job(&self, status: &mut Value) {
        if let Some(job) = self.jobs.lock().iter().find(|job| job.visible()) {
            status["import_job"] = json!({"job":job.key, "service":job.service()});
            if let Some(attempt) = job.attempt() {
                status["import_job"]["attempt"] = json!(attempt);
            }
            if job.result.is_some() {
                status["import_job"]["paused"] = true.into();
            }
        }
    }

    fn cancel_active(&self, yandex: bool) {
        if let Some(job) = self
            .jobs
            .lock()
            .front_mut()
            .filter(|j| j.yandex == yandex && j.service() != "link" && j.result.is_none())
        {
            job.cancel();
        }
    }

    fn progress(&self, d: &Value) -> Json<Value> {
        let mut jobs = self.jobs.lock();
        let key = text(&d["job"]);
        if key.is_empty() && d["cmd"] == "spotify_progress" {
            return jobs
                .iter()
                .find(|j| j.result.is_none() || j.resumable())
                .map_or_else(|| response(json!({"job":""})), Job::view);
        }
        let Some(job) = jobs.iter_mut().find(|j| j.key == key) else {
            return error(i18n::text(
                "Задача импорта не найдена",
                "Import job not found.",
            ));
        };
        if d["cmd"] == "spotify_cancel"
            && job.result.is_none()
            && job.attempt() == d["attempt"].as_str()
        {
            job.cancel();
        }
        job.view()
    }

    // Cancellation and the final library write must be mutually exclusive.
    fn update(&self, key: &str, action: impl FnOnce(&mut Job)) {
        if let Some(job) = self.jobs.lock().front_mut().filter(|j| j.running(key)) {
            action(job);
        }
    }
}

enum Import {
    Spotify(Api, String, String),
    Yandex(yandex::Api, yandex::Source),
    Mix(mix::Import),
    Link(String),
    Direct(Loaded),
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
enum LikesOwner {
    Spotify(u64),
    Yandex([u8; 32]),
}

impl LikesOwner {
    fn check(&self, expected: Option<&Self>) -> Result<(), String> {
        if expected != Some(self) {
            return Err(i18n::text(
                "Изменился аккаунт или вход. Завершите этот импорт и выберите «Мне нравится» заново.",
                "The account or login changed. Finish this import and select Liked Songs again.",
            ).into());
        }
        Ok(())
    }

    fn group(imports: &[Import]) -> Result<Option<Self>, String> {
        for import in imports {
            match import {
                Import::Spotify(api, kind, _) if kind == "collection" => {
                    return api.library_grant().map(Self::Spotify).map(Some);
                }
                Import::Yandex(api, yandex::Source::Likes) => {
                    return api.library_owner().map(Self::Yandex).map(Some);
                }
                _ => {}
            }
        }
        Ok(None)
    }
}

fn sources_enabled(route: &Value) -> bool {
    music::allow("https://youtube.com", route).is_ok() || music::fallback::enabled(route)
}

fn selection(server: &Server, d: &Value, parse: impl Fn(&str) -> Option<Import>) -> Json<Value> {
    let invalid = || {
        error(i18n::text(
            "Выберите плейлисты из одного аккаунта.",
            "Select playlists from one account.",
        ))
    };
    let Some(links) = d["urls"].as_array().filter(|v| !v.is_empty()) else {
        return invalid();
    };
    let mut seen = HashSet::new();
    let mut imports = Vec::new();
    for url in links {
        let link = text(url);
        if !seen.insert(link) {
            continue;
        }
        let Some(import) = parse(link) else {
            return invalid();
        };
        imports.push(import);
    }
    start(server, d, server.import_settings(), imports, None)
}

fn start(
    server: &Server,
    d: &Value,
    route: Value,
    imports: Vec<Import>,
    add: Option<ManualAdd>,
) -> Json<Value> {
    if !matches!(imports.first(), Some(Import::Link(_) | Import::Direct(_)))
        && !sources_enabled(&route)
    {
        return enable_sources();
    }
    let Some(destination) = Destination::parse(d, imports.len()) else {
        return expired();
    };
    if destination == Destination::Queue {
        if !matches!(imports.as_slice(), [Import::Spotify(_,kind,_)] if kind=="track") {
            return error(i18n::text(
                "В очередь можно добавить один трек",
                "Queue a single track.",
            ));
        }
    } else {
        let e = server.app.inner.lock();
        if destination.id().is_some_and(|pid| e.lib.get(pid).is_none()) {
            return expired();
        }
        if let Some(message) = e.lib.save_error()
            && !e.lib.can_retry()
        {
            return error(message);
        }
    }
    progressive::launch(server, destination, route, imports, add)
}

// Only unambiguous playlist URLs get an early placeholder. In particular a
// watch link with a list parameter can still be a single recording.
pub(super) fn playlist_link(source: &str) -> bool {
    let Ok(url) = url::Url::parse(source) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_start_matches("www.");
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    match host {
        "youtube.com" | "music.youtube.com" | "m.youtube.com" => {
            parts == ["playlist"]
                && url.query_pairs().any(|(k, v)| k == "list" && !v.is_empty())
                && url
                    .query_pairs()
                    .all(|(k, _)| matches!(k.as_ref(), "list" | "si" | "feature"))
        }
        "soundcloud.com" | "m.soundcloud.com" => {
            matches!(parts.as_slice(), [user,"sets",name] if !user.is_empty() && !name.is_empty())
                && url.query_pairs().all(|(k, _)| k.starts_with("utm_"))
        }
        _ => false,
    }
}

pub(super) fn start_link(server: &Server, pid: &str, source: &str, route: Value) -> Json<Value> {
    start(
        server,
        &json!({"id":pid}),
        route,
        vec![Import::Link(source.to_owned())],
        None,
    )
}

fn flat_list(
    source: &str,
    (title, tracks, _, truncated): (String, Vec<Value>, bool, bool),
) -> Loaded {
    let mut data = Loaded::from_list(
        Playlist {
            title,
            songs: vec![],
            skipped: 0,
        },
        false,
        source.to_owned(),
        true,
    );
    data.direct = tracks;
    data.truncated = truncated;
    data
}

pub(super) fn direct(
    server: &Server,
    pid: &str,
    source: &str,
    route: Value,
    items: (String, Vec<Value>, bool, bool),
) -> Json<Value> {
    start(
        server,
        &json!({"id":pid}),
        route,
        vec![Import::Direct(flat_list(source, items))],
        None,
    )
}

// A connected account can have less catalog access than the public card.
// Use one source for the entire import, even if a later page was denied.
async fn metadata(
    api: &Api,
    kind: &str,
    id: &str,
    card: impl Future<Output = Result<Playlist, String>>,
) -> Result<(Playlist, bool), String> {
    if api.status()["connected"] != true {
        return card.await.map(|list| (list, true));
    }
    let result = match kind {
        "playlist" => api.playlist(id).await,
        "album" => api.album(id).await,
        _ => api.track(id).await.map(|song| Playlist {
            title: String::new(),
            songs: vec![song],
            skipped: 0,
        }),
    };
    match result {
        Ok(list) => Ok((list, false)),
        Err(failure) if failure.restricted => card
            .await
            .map(|list| (list, true))
            .map_err(|_| failure.reason),
        Err(failure) => Err(failure.reason),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Loaded {
    list: Playlist,
    public: bool,
    rows: Vec<Value>,
    link: String,
    collection: bool,
    direct: Vec<Value>,
    truncated: bool,
}

impl Loaded {
    fn from_list(list: Playlist, public: bool, link: String, collection: bool) -> Self {
        Self {
            list,
            public,
            link,
            collection,
            rows: Default::default(),
            direct: vec![],
            truncated: false,
        }
    }

    fn len(&self) -> usize {
        self.direct.len().max(self.list.songs.len())
    }
}

impl Import {
    fn link(&self) -> String {
        match self {
            Self::Spotify(_, kind, id) => format!("https://open.spotify.com/{kind}/{id}"),
            Self::Yandex(_, source) => source.link(),
            Self::Mix(mix) => format!("https://open.spotify.com/playlist/{}", mix.id),
            Self::Direct(rows) => rows.link.clone(),
            Self::Link(link) => link.clone(),
        }
    }

    async fn load(self, route: &Value, owner: Option<&LikesOwner>) -> Result<Loaded, String> {
        match self {
            Self::Link(link) => {
                if !playlist_link(&link) || music::allow(&link, route).is_err() {
                    return Err(progressive::changed());
                }
                let items = music::listing(&link, text(&route["music_proxy"]), false)
                    .await
                    .map_err(|e| e.to_string())?;
                if !items.2 || items.1.is_empty() {
                    return Err(progressive::no_match());
                }
                Ok(flat_list(&link, items))
            }
            Self::Direct(rows) => Ok(rows),
            Self::Mix(mix) => Ok(Loaded {
                list: mix.list,
                public: false,
                rows: mix.rows,
                link: format!("https://open.spotify.com/playlist/{}", mix.id),
                collection: true,
                direct: vec![],
                truncated: false,
            }),
            Self::Yandex(api, source) => {
                if source == yandex::Source::Likes {
                    LikesOwner::Yandex(api.library_owner()?).check(owner)?;
                }
                Ok(Loaded::from_list(
                    api.read(&source).await?,
                    false,
                    source.link(),
                    true,
                ))
            }
            Self::Spotify(api, kind, id) => {
                let (list, public) = if kind == "collection" {
                    // Pin pagination to the session that passed the ownership check.
                    let generation = api.session();
                    LikesOwner::Spotify(api.library_grant()?).check(owner)?;
                    (api.liked(generation).await?, false)
                } else {
                    metadata(&api, &kind, &id, public::read(&kind, &id)).await?
                };
                Ok(Loaded::from_list(
                    list,
                    public,
                    format!("https://open.spotify.com/{kind}/{id}"),
                    kind != "track",
                ))
            }
        }
    }
}

// A single track keeps the ordinary queue and playlist semantics.
async fn single(server: &Server, key: &str, route: &Value, import: Import, add: Option<ManualAdd>) {
    let state = &server.spotify;
    let song = async {
        let data = import.load(route, None).await?;
        let song = data
            .list
            .songs
            .into_iter()
            .next()
            .ok_or_else(progressive::no_match)?;
        state.update(key, |job| {
            job.total = 1;
            job.title.clone_from(&song.title);
            job.pending
                .push_back(format!("{} — {}", song.artists.join(", "), song.title));
        });
        let item = matching::lookup(server, song, route).await?;
        Ok::<_, String>((data.link, item))
    }
    .await;
    state.update(key, |job| {
        let result = match song {
            Err(message) => error(message),
            Ok((link, item)) => {
                job.processed = 1;
                job.matched = usize::from(item.is_some());
                commit(
                    server,
                    &job.destination,
                    &link,
                    route,
                    add,
                    (job.title.clone(), item.into_iter().collect(), false, false),
                )
            }
        };
        job.record(result.0);
    });
}

fn commit(
    server: &Server,
    destination: &Destination,
    link: &str,
    route: &Value,
    add: Option<ManualAdd>,
    (title, mut hits, collection, truncated): music::Listing,
) -> Json<Value> {
    if hits.is_empty() {
        return error(i18n::text(
            "В выбранных источниках нет подходящих записей",
            "No matching recordings in the enabled sources.",
        ));
    }
    let mut e = server.app.inner.lock();
    if Server::route(&e) != *route
        || hits
            .iter()
            .any(|t| music::allow(text(&t["url"]), route).is_err())
    {
        return expired();
    }
    if destination == &Destination::Queue {
        let Some(add) = add else {
            return expired();
        };
        return response(add.enqueue(&mut e, hits.pop().unwrap()));
    }
    if let Some(message) = e.lib.save_error()
        && !e.lib.can_retry()
    {
        return error(message);
    }
    drop(e);
    let many = match destination {
        Destination::Append(_) => false,
        Destination::New | Destination::Merged => true,
        _ => collection,
    };
    save_listing(
        &server.app,
        destination.id(),
        link,
        route.clone(),
        (title, hits, many, truncated),
    )
}
