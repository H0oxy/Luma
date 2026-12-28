//! Shared Spotify and Yandex Music import jobs. Only matched YouTube or
//! SoundCloud recordings reach the regular playlist and manual queue code.
mod api;
mod matching;
mod mix;
mod public;
#[cfg(test)]
mod tests;
mod yandex;

use super::{Server, clean, error, response, restarted, save_listing, text};
use crate::{i18n, music};
use api::{Api, Playlist};
use axum::Json;
use futures_util::{StreamExt, stream};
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
                    return start(server, d, route, vec![Import::Mix(mix)]);
                }
                let input = text(&d["url"]);
                let target = if let Some(link) = short_link(input) {
                    expand(link).await
                } else {
                    source(input)
                };
                let Some((kind, id)) = target else {
                    return error(i18n::text(
                        "Нужна полная ссылка open.spotify.com на трек, альбом или плейлист",
                        "Enter a full open.spotify.com track, album or playlist link.",
                    ));
                };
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

#[derive(Clone, Debug, PartialEq)]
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
    // At most BACKGROUND_LIMIT lookups are buffered. Show the first one
    // still waiting to be counted, in the same order as the playlist.
    pending: VecDeque<String>,
    destination: Destination,
    total: usize,
    processed: usize,
    matched: usize,
    result: Option<Value>,
    task: AbortHandle,
}

impl Job {
    fn cancel(&mut self) {
        self.task.abort();
        self.result = Some(error(i18n::text("Импорт отменён", "Import cancelled.")).0);
    }

    fn record(&mut self, mut result: Value) {
        self.pending.clear();
        if self.collections == 1 {
            self.result = Some(result);
            return;
        }
        result["skipped"] = (self.processed - self.matched).into();
        result["title"] = std::mem::take(&mut self.title).into();
        self.completed.push(result);
        self.total = 0;
        self.processed = 0;
        self.matched = 0;
        if self.completed.len() == self.collections {
            self.result = Some(json!({"ok":true}));
        }
    }

    fn view(&self) -> Json<Value> {
        response(json!({
            "job": self.key, "id":self.destination.id().unwrap_or_default(),
            "queue":self.destination == Destination::Queue, "dialog":self.destination.dialog(),
            "service":if self.yandex {"yandex"} else {"spotify"},
            "collections":self.collections, "finished":self.completed.len(), "title":self.title,
            "current":self.pending.front().filter(|_| self.result.is_none()),
            "reports": (self.result.is_some() && self.collections>1).then_some(&self.completed),
            "total":self.total, "processed":self.processed, "matched":self.matched,
            "skipped":self.processed - self.matched, "done":self.result.is_some(), "result":self.result
        }))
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
        if let Some(job) = self.jobs.lock().front()
            && job.destination.dialog()
            && job.result.is_none()
        {
            status["import_job"] =
                json!({"job":job.key, "service":if job.yandex {"yandex"} else {"spotify"}});
        }
    }

    fn cancel_active(&self, yandex: bool) {
        if let Some(job) = self
            .jobs
            .lock()
            .front_mut()
            .filter(|j| j.yandex == yandex && j.result.is_none())
        {
            job.cancel();
        }
    }

    fn progress(&self, d: &Value) -> Json<Value> {
        let mut jobs = self.jobs.lock();
        let key = text(&d["job"]);
        if key.is_empty() && d["cmd"] == "spotify_progress" {
            return jobs
                .front()
                .filter(|j| j.result.is_none())
                .map_or_else(|| response(json!({"job":""})), Job::view);
        }
        let Some(job) = jobs.iter_mut().find(|j| j.key == key) else {
            return error(i18n::text(
                "Задача импорта не найдена",
                "Import job not found.",
            ));
        };
        if d["cmd"] == "spotify_cancel" && job.result.is_none() {
            job.cancel();
        }
        job.view()
    }

    // Cancellation and the final library write must be mutually exclusive.
    fn update(&self, key: &str, action: impl FnOnce(&mut Job)) {
        if let Some(job) = self
            .jobs
            .lock()
            .front_mut()
            .filter(|j| j.key == key && j.result.is_none())
        {
            action(job);
        }
    }
}

enum Import {
    Spotify(Api, String, String),
    Yandex(yandex::Api, yandex::Source),
    Mix(mix::Import),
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
    start(server, d, server.import_settings(), imports)
}

fn start(server: &Server, d: &Value, route: Value, imports: Vec<Import>) -> Json<Value> {
    if !sources_enabled(&route) {
        return enable_sources();
    }
    let Some(destination) = Destination::parse(d, imports.len()) else {
        return expired();
    };
    let merge = destination == Destination::Merged;
    let collections = if merge { 1 } else { imports.len() };
    let yandex = matches!(imports.first(), Some(Import::Yandex(..)));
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
    let mut jobs = server.spotify.jobs.lock();
    if jobs.front().is_some_and(|j| j.result.is_none()) {
        return error(i18n::text("Импорт уже идёт", "An import is in progress."));
    }
    let key = rand::random::<u64>().to_string();
    let worker = server.clone();
    let job_key = key.clone();
    let target = destination.clone();
    let task = tokio::spawn(async move {
        // One cancellable job owns the entire selection, even if the dock closes.
        let groups = if merge {
            vec![imports]
        } else {
            imports.into_iter().map(|one| vec![one]).collect()
        };
        for group in groups {
            let valid = {
                let current = worker.app.inner.lock();
                Server::route(&current) == route
                    && target.id().is_none_or(|pid| current.lib.get(pid).is_some())
            };
            if !valid {
                worker
                    .spotify
                    .update(&job_key, |job| job.result = Some(expired().0));
                break;
            }
            run(&worker, &job_key, &route, group, |song| {
                matching::lookup(song, &route, || worker.import_settings() == route)
            })
            .await;
            if worker
                .spotify
                .jobs
                .lock()
                .front()
                .is_none_or(|job| job.key != job_key || job.result.is_some())
            {
                break;
            }
        }
    });
    jobs.truncate(3);
    jobs.push_front(Job {
        key: key.clone(),
        yandex,
        collections,
        completed: Vec::new(),
        title: String::new(),
        pending: VecDeque::new(),
        destination,
        total: 0,
        processed: 0,
        matched: 0,
        result: None,
        task: task.abort_handle(),
    });
    response(json!({"job":key}))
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

struct Loaded {
    list: Playlist,
    public: bool,
    rows: std::collections::HashMap<String, Value>,
    link: String,
    collection: bool,
}

impl Loaded {
    fn from_list(list: Playlist, public: bool, link: String, collection: bool) -> Self {
        Self {
            list,
            public,
            link,
            collection,
            rows: Default::default(),
        }
    }

    fn append(&mut self, other: Self) {
        self.list.songs.extend(other.list.songs);
        self.list.skipped += other.list.skipped;
        self.public |= other.public;
    }

    fn deduplicate(&mut self) -> usize {
        let total = self.list.songs.len() + self.list.skipped;
        let mut seen = HashSet::new();
        self.list.songs.retain(|song| seen.insert(song.id.clone()));
        total
    }
}

impl Import {
    async fn load(self) -> Result<Loaded, String> {
        match self {
            Self::Mix(mix) => Ok(Loaded {
                list: mix.list,
                public: false,
                rows: mix.rows,
                link: format!("https://open.spotify.com/playlist/{}", mix.id),
                collection: true,
            }),
            Self::Yandex(api, source) => Ok(Loaded::from_list(
                api.read(&source).await?,
                false,
                source.link(),
                true,
            )),
            Self::Spotify(api, kind, id) => {
                let (list, public) = if kind == "collection" {
                    (api.liked().await?, false)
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

async fn run<F>(
    server: &Server,
    key: &str,
    route: &Value,
    group: Vec<Import>,
    lookup: impl Fn(api::Song) -> F,
) where
    F: Future<Output = Result<Option<Value>, String>>,
{
    let state = &server.spotify;
    let mut combined: Option<Loaded> = None;
    for import in group {
        let loaded = match import.load().await {
            Ok(data) => data,
            Err(reason) => {
                state.update(key, |job| job.record(error(reason).0));
                return;
            }
        };
        if server.import_settings() != *route {
            state.update(key, |job| job.result = Some(expired().0));
            return;
        }
        if let Some(first) = &mut combined {
            first.append(loaded);
        } else {
            combined = Some(loaded);
        }
    }
    let Some(mut loaded) = combined else { return };
    if loaded.list.title.is_empty()
        && let Some(song) = loaded.list.songs.first()
    {
        loaded.list.title.clone_from(&song.title);
    }
    // Count original slots for progress, then match each recording once in order.
    let total = loaded.deduplicate();
    let Loaded {
        mut list,
        public,
        mut rows,
        mut link,
        collection,
    } = loaded;
    let imported = !rows.is_empty();
    state.update(key, |job| {
        if job.destination == Destination::Merged {
            let (service, library) = if job.yandex {
                (
                    i18n::text("Яндекс Музыка", "Yandex Music"),
                    "https://music.yandex.ru/collection/playlists",
                )
            } else {
                ("Spotify", "https://open.spotify.com/collection/playlists")
            };
            list.title = service.into();
            link = library.into();
        }
        job.title = list.title.clone();
        job.total = total;
        job.processed = total - list.songs.len();
    });
    let mut remaining = list.songs.len();
    let items = stream::iter(list.songs)
        .map(|song| {
            let attrs = rows.remove(&song.id);
            let name = format!("{} — {}", song.artists.join(", "), song.title);
            state.update(key, |job| job.pending.push_back(name));
            let lookup = lookup(song);
            async move {
                let mut hit = lookup.await?;
                if let (Some(row), Some(attrs)) = (&mut hit, attrs) {
                    row["spotify_mix"] = attrs;
                }
                Ok::<_, String>(hit)
            }
        })
        .buffered(super::BACKGROUND_LIMIT);
    futures_util::pin_mut!(items);
    let mut hits = Vec::new();
    let mut failures = 0;
    while let Some(outcome) = items.next().await {
        remaining -= 1;
        if server.import_settings() != *route {
            state.update(key, |job| job.result = Some(expired().0));
            return;
        }
        match outcome {
            Ok(hit) => {
                failures = 0;
                hits.extend(hit);
            }
            Err(reason) => {
                failures += 1;
                if failures >= 4 || (hits.is_empty() && remaining == 0) {
                    state.update(key, |job| job.record(error(reason).0));
                    return;
                }
            }
        }
        state.update(key, |job| {
            job.pending.pop_front();
            job.processed += 1;
            job.matched = hits.len();
        });
    }
    state.update(key, |job| {
        let mut result = commit(
            server,
            &job.destination,
            &link,
            route,
            &list.title,
            hits,
            collection,
        )
        .0;
        if imported && result["ok"] == true && result["added"].as_u64().unwrap_or_default() > 0 {
            let count = server
                .app
                .inner
                .lock()
                .enable_reference_mix(text(&result["pid"]));
            result["mix_pairs"] = count.into();
        }
        if public && collection {
            result["public_card"] = true.into();
        }
        job.record(result);
    });
}

fn commit(
    server: &Server,
    destination: &Destination,
    link: &str,
    route: &Value,
    title: &str,
    mut hits: Vec<Value>,
    collection: bool,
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
        return response(e.enqueue_manual(hits.pop().unwrap()));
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
        (title.to_owned(), hits, many, false),
    )
}
