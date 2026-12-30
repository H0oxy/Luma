use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        Html, IntoResponse, Redirect, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use futures_util::{StreamExt, stream};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, watch};
use tokio_util::io::ReaderStream;

use crate::{App, audio, engine::Engine, music, store};

mod download;
mod jam;
mod mix_preview;
mod proxy;
mod spotify;

// A watch receiver can skip notifications. Keep the actual events together
// with the cursor, so a slow widget and a reconnect both replay the same tail.
pub struct OrderEvents {
    orders: watch::Sender<VecDeque<Value>>,
    state: watch::Sender<()>,
    pub(crate) desktop_closed: watch::Sender<()>,
}

impl Default for OrderEvents {
    fn default() -> Self {
        Self {
            orders: watch::channel(VecDeque::new()).0,
            state: watch::channel(()).0,
            desktop_closed: watch::channel(()).0,
        }
    }
}

impl OrderEvents {
    fn cursor(&self) -> u64 {
        self.orders
            .borrow()
            .back()
            .and_then(|v| v["seq"].as_u64())
            .unwrap_or_default()
    }

    pub fn send(&mut self, data: Value) {
        // Never send the raw request, refusal reason or private Twitch IDs.
        let mut event = json!({"id":data["id"],"status":data["status"],"user":data["user"]});
        if data["status"] == "accepted" {
            for key in ["title", "artist", "thumbnail"] {
                event[key] = data[key].clone();
            }
        }
        self.publish(event);
    }

    pub fn removed(&mut self, ids: &[u64]) {
        if !ids.is_empty() {
            self.publish(json!({"status":"removed","ids":ids}));
        }
    }

    fn publish(&mut self, mut event: Value) {
        event["seq"] = json!(self.cursor() + 1);
        self.orders.send_modify(|events| {
            // Retract stale cards from reconnects too, without reusing a cursor.
            if let Some(ids) = event["ids"].as_array() {
                events.retain(|old| !ids.contains(&old["id"]));
            }
            // Keep receipt and final decision for an entire queue during reconnect.
            if events.len() == 2 * crate::twitch::MAX_ORDERS {
                events.pop_front();
            }
            events.push_back(event);
        });
    }

    // Audio transitions never serialize JSON or wait for a browser. Each
    // subscriber builds only the latest snapshot when it is ready to read.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.state.subscribe()
    }

    pub(crate) fn state_sender(&self) -> watch::Sender<()> {
        self.state.clone()
    }

    pub fn state_changed(&self) {
        let _ = self.state.send(());
    }
}

const SEARCH_TTL: Duration = Duration::from_secs(300);
const MAX_SEARCHES: usize = 8;

struct Search {
    id: String,
    created: Instant,
    settings: Value,
    jam: Option<jam::Seed>,
    tracks: Vec<Value>,
}

#[derive(Clone)]
struct Server {
    app: App,
    meter: Arc<Mutex<MeterFrame>>,
    save_scheduled: Arc<AtomicBool>,
    searches: Arc<Mutex<VecDeque<Search>>>,
    download: download::Slot,
    bridge_setup: Arc<tokio::sync::Mutex<()>>,
    preview_slot: Arc<Semaphore>,
    previews: mix_preview::Previews,
    spotify: spotify::State,
}

impl Server {
    fn new(app: App) -> Self {
        Self {
            spotify: spotify::State::restore(&app),
            previews: Default::default(),
            app,
            meter: Arc::default(),
            save_scheduled: Arc::default(),
            searches: Arc::default(),
            download: Default::default(),
            bridge_setup: Arc::default(),
            preview_slot: Arc::new(Semaphore::new(1)),
        }
    }

    fn import_settings(&self) -> Value {
        let e = self.app.inner.lock();
        Self::route(&e)
    }

    fn route(e: &Engine) -> Value {
        json!({"music_proxy":e.s["music_proxy"], "music_sites":e.s["music_sites"], "proxy_revision":e.proxy_revision})
    }

    fn current_route(e: &Engine, settings: &Value) -> bool {
        settings["proxy_revision"] == e.proxy_revision
            && settings["music_proxy"] == e.s["music_proxy"]
            && settings["music_sites"] == e.s["music_sites"]
    }

    // Keep only the display records returned by this player's recent searches.
    // A panel can select a URL, but it never supplies the metadata to store.
    fn search_results(&self, settings: Value, mut tracks: Vec<Value>) -> Json<Value> {
        let (instance, blacklist) = {
            let e = self.app.inner.lock();
            (e.instance, store::Blacklist::new(&e.s))
        };
        tracks.truncate(5);
        tracks.retain(|t| blacklist.reason(t).is_none());
        if tracks.is_empty() {
            return error(crate::i18n::text("Ничего не найдено", "No results found"));
        }
        self.remember_search(instance, settings, tracks, None)
    }

    fn remember_search(
        &self,
        instance: u32,
        settings: Value,
        tracks: Vec<Value>,
        jam: Option<jam::Seed>,
    ) -> Json<Value> {
        let id = rand::random::<u64>().to_string();
        let reply = response(json!({"instance":instance, "search_id":id, "results":tracks}));
        let mut searches = self.searches.lock();
        searches.truncate(MAX_SEARCHES - 1);
        searches.push_front(Search {
            id,
            created: Instant::now(),
            settings,
            jam,
            tracks,
        });
        reply
    }

    fn selected_track(&self, id: &Value, url: &str, settings: &Value) -> Option<Value> {
        let id = id.as_str()?;
        self.searches
            .lock()
            .iter()
            .find(|s| {
                s.jam.is_none()
                    && s.id == id
                    && s.created.elapsed() < SEARCH_TTL
                    && s.settings == *settings
            })?
            .tracks
            .iter()
            .find(|t| t["url"] == url)
            .cloned()
    }

    // Slider events are frequent; shutdown also flushes the latest settings.
    fn save_soon(&self) {
        if self.save_scheduled.swap(true, Ordering::Relaxed) {
            return;
        }
        let server = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let mut e = server.app.inner.lock();
            server.save_scheduled.store(false, Ordering::Relaxed);
            e.save_settings();
        });
    }
}

async fn donation_auth(State(server): State<Server>) -> Html<String> {
    let lang = crate::i18n::language(&server.app.inner.lock().s);
    Html(include_str!("../web/donation-auth.html").replace("__LANG__", lang))
}

pub fn router(app: App) -> Router {
    let port = app.inner.lock().s["port"].as_u64().unwrap_or(8735);
    Router::new()
        .route("/", get(async || Redirect::temporary("/panel")))
        .route(
            "/panel",
            get(async || Html(include_str!("../web/panel.html"))),
        )
        .route(
            "/guide",
            get(async || Html(include_str!("../guide/Гайд.html"))),
        )
        .route(
            "/api/harmonic",
            get(async |State(server): State<Server>| {
                Json(server.app.inner.lock().harmonic_status())
            }),
        )
        .route(
            "/downloads.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/downloads.js"),
                )
            }),
        )
        .route(
            "/studio.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/studio.js"),
                )
            }),
        )
        .route(
            "/spotify.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/spotify.js"),
                )
            }),
        )
        .route(
            "/mix-preview.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/mix-preview.js"),
                )
            }),
        )
        .route(
            "/studio.css",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../web/studio.css"),
                )
            }),
        )
        .route(
            "/panel-i18n.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/panel-i18n.js"),
                )
            }),
        )
        .route(
            "/icon.png",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    include_bytes!("../web/icon.png").as_slice(),
                )
            }),
        )
        .route(
            "/widget",
            get(async || Html(include_str!("../web/widget.html"))),
        )
        .route(
            "/widget-themes.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    concat!(
                        include_str!("../web/artwork.js"),
                        "\n",
                        include_str!("../web/music-meter.js"),
                        "\n",
                        include_str!("../web/widget-motion.js"),
                        "\n",
                        "const WidgetDesigns = (() => {\n",
                        include_str!("../web/designs/illustrations.js"),
                        "\n",
                        include_str!("../web/designs/face.js"),
                        "\n",
                        include_str!("../web/designs/changes.js"),
                        "\n",
                        include_str!("../web/designs/motion.js"),
                        "\n",
                        include_str!("../web/designs/nocturne.js"),
                        "\n",
                        include_str!("../web/designs/live.js"),
                        "\nreturn {variants, mountDesign};\n})();\n",
                        include_str!("../web/widget-themes.js")
                    ),
                )
            }),
        )
        .route(
            "/widget-themes.css",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../web/widget-themes.css"),
                )
            }),
        )
        .route(
            "/widget-designs.css",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    concat!(
                        include_str!("../web/designs/widgets.css"),
                        "\n",
                        include_str!("../web/designs/scenes.css"),
                        "\n",
                        include_str!("../web/designs/changes.css"),
                        "\n",
                        include_str!("../web/designs/live.css"),
                        "\n",
                        include_str!("../web/designs/nocturne.css")
                    ),
                )
            }),
        )
        .route(
            "/widget-ornaments.png",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    &include_bytes!("../web/designs/ornaments.png")[..],
                )
            }),
        )
        .route("/api/identity", get(async || "Luma"))
        .route("/api/state", get(state))
        .route(
            "/api/widget-state",
            get(
                async |State(server): State<Server>, Query(view): Query<Cursor>| {
                    Json(view.viewer().snapshot(&server))
                },
            ),
        )
        .route("/api/updates", get(updates))
        .route("/api/orders", get(orders))
        .route("/api/widget-shown", post(widget_shown))
        .route("/api/levels", get(levels))
        .route("/api/library", get(library))
        .route("/api/twitch", get(twitch))
        .route("/api/donations", get(donation_state).post(donation_setup))
        .route("/api/donations/incoming", post(donation_incoming))
        .route("/donations/auth", get(donation_auth))
        .route("/donations/donatex", get(donation_auth))
        .route("/api/history", get(history))
        // A 1080 x 1350 RGBA canvas may need nearly 6 MB even as PNG.
        // Keep the larger limit scoped to this binary upload.
        .route(
            "/api/wrapped",
            post(wrapped_png).layer(axum::extract::DefaultBodyLimit::max(6 * 1024 * 1024)),
        )
        .route("/api/settings", get(get_settings).post(post_settings))
        .route("/api/proxy", post(proxy::action))
        .route(
            "/api/artwork",
            post(artwork).layer(axum::extract::DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/api/cmd", post(command))
        .route("/api/youtube", post(youtube))
        .route("/clip", get(clip))
        .layer(middleware::from_fn_with_state(port, guard))
        .with_state(Server::new(app))
}

async fn guard(State(port): State<u64>, req: Request, next: Next) -> Result<Response, StatusCode> {
    let h = req.headers();
    let local = |host: &str| {
        host == format!("127.0.0.1:{port}")
            || host == format!("localhost:{port}")
            || port == 80 && matches!(host, "127.0.0.1" | "localhost")
    };
    if !h
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(local)
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let write = req.method() != Method::GET;
    if write || matches!(req.uri().path(), "/api/orders" | "/api/updates") {
        let valid_origin = h.get_all(header::ORIGIN).iter().all(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.strip_prefix("http://"))
                .is_some_and(local)
        });
        // Keep already-open OBS docks and existing local bots working across upgrades.
        let marked = ["X-Luma", "X-CP-Player"]
            .iter()
            .any(|key| h.get(*key).is_some_and(|v| v == "1"));
        if !valid_origin
            || (write && !marked)
            || (matches!(
                req.uri().path(),
                "/api/youtube" | "/api/proxy" | "/api/artwork"
            ) && !h.contains_key(header::ORIGIN))
        {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let panel = req.uri().path() == "/panel";
    let viewer = panel || req.uri().path() == "/widget";
    let mut res = next.run(req).await;
    if viewer {
        // A missing script or failed image must never send a browser to the remote CDN.
        res.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            header::HeaderValue::from_static("img-src 'self' blob: data:"),
        );
    }
    if panel {
        res.headers_mut().insert(
            header::X_FRAME_OPTIONS,
            header::HeaderValue::from_static("SAMEORIGIN"),
        );
    }
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(res)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtworkRequest {
    url: String,
}

async fn artwork(
    State(server): State<Server>,
    Json(request): Json<ArtworkRequest>,
) -> Result<Response, StatusCode> {
    let cache = server.app.inner.lock().artwork.clone();
    let Some((mime, bytes)) = cache.get(&request.url).await else {
        if let Some(wait) = cache.retry_seconds(&request.url) {
            return Ok((
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, wait.to_string())],
            )
                .into_response());
        }
        return Err(StatusCode::NOT_FOUND);
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

async fn state(State(server): State<Server>) -> Json<Value> {
    Json(snapshot(&server, false))
}

fn snapshot(server: &Server, widget: bool) -> Value {
    let mut state = {
        let e = server.app.inner.lock();
        if widget {
            let mut state = e.widget_snapshot();
            state["orders_seq"] = json!(e.events.cursor());
            return state;
        }
        let mut state = e.snapshot();
        state["orders_seq"] = json!(e.events.cursor());
        state["library_error"] = json!(e.lib.save_error());
        state["library_retry"] = json!(e.lib.can_retry());
        state
    };
    state["twitch"] = server.app.twitch.presence();
    server.spotify.attach_job(&mut state);
    state
}

async fn updates(State(server): State<Server>, Query(query): Query<Cursor>) -> Response {
    Sse::new(state_events(server, Audience::Dock, query.stereo)).into_response()
}

#[derive(Clone, Copy)]
enum Audience {
    Dock,
    Obs,
    Desktop,
}

impl Audience {
    fn snapshot(self, server: &Server) -> Value {
        match self {
            Self::Dock => snapshot(server, false),
            Self::Obs => snapshot(server, true),
            Self::Desktop => {
                let e = server.app.inner.lock();
                let mut state = e.personal_snapshot();
                state["orders_seq"] = json!(e.events.cursor());
                state
            }
        }
    }
}

// Keep one connection per page. Periodic snapshots correct the playback clock,
// refresh metadata and detect a stalled device even without a control command.
fn state_events(
    server: Server,
    audience: Audience,
    stereo: bool,
) -> impl futures_util::Stream<Item = Result<Event, Infallible>> {
    use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until};
    let widget = !matches!(audience, Audience::Dock);
    let rx = server.app.inner.lock().events.state.subscribe();
    let sync = Duration::from_millis(if widget { 600 } else { 1000 });
    // Match a 60 Hz widget without queuing stale samples on a slow client.
    let mut timer = interval(Duration::from_millis(17));
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    stream::unfold(
        (server, rx, Instant::now(), false, timer),
        move |(server, mut rx, next, meters, mut timer)| async move {
            tokio::select! {
                biased;
                change = rx.changed() => change.ok()?,
                _ = sleep_until(next) => {},
                _ = timer.tick(), if meters => {
                    let values = meter_values(&server, stereo);
                    let event = Event::default().event("levels").json_data(values).unwrap();
                    return Some((Ok(event), (server,rx,next,meters,timer)));
                }
            }
            let data = audience.snapshot(&server);
            let show_meter = if widget {
                data["widget"] != "off" && data["widget_meter"] != false
            } else {
                stereo
            };
            let meters = show_meter && data["now"]["playing"] == true;
            let event = Event::default().event("state").json_data(data).unwrap();
            Some((
                Ok(event),
                (server, rx, Instant::now() + sync, meters, timer),
            ))
        },
    )
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Cursor {
    instance: Option<u32>,
    after: Option<u64>,
    poll: bool,
    updates: bool,
    stereo: bool,
    desktop: bool,
}

impl Cursor {
    fn viewer(&self) -> Audience {
        if self.desktop {
            Audience::Desktop
        } else {
            Audience::Obs
        }
    }
}

async fn orders(
    State(server): State<Server>,
    headers: HeaderMap,
    Query(query): Query<Cursor>,
) -> Response {
    let (instance, mut rx, latest) = {
        let e = server.app.inner.lock();
        (e.instance, e.events.orders.subscribe(), e.events.cursor())
    };
    let resume = headers
        .get("Last-Event-ID")
        .and_then(|v| v.to_str().ok()?.split_once(':'))
        .and_then(|(id, seq)| Some((id.parse::<u32>().ok()?, seq.parse::<u64>().ok()?)));
    let (id, after) = resume.unwrap_or((
        query.instance.unwrap_or(instance),
        query.after.unwrap_or(latest),
    ));
    let after = if id == instance {
        after.min(latest)
    } else {
        latest
    };
    let pending = move |rx: &mut watch::Receiver<VecDeque<Value>>, cursor: u64| {
        rx.borrow_and_update()
            .iter()
            .filter(|v| v["seq"].as_u64().unwrap() > cursor)
            .cloned()
            .collect::<Vec<_>>()
    };
    if query.poll {
        return Json(json!({"instance":instance, "events":pending(&mut rx, after)}))
            .into_response();
    }
    let stream = stream::unfold((rx, after), move |(mut rx, mut cursor)| async move {
        loop {
            let batch = pending(&mut rx, cursor);
            if let Some(last) = batch.last() {
                cursor = last["seq"].as_u64().unwrap();
                let events = batch.into_iter().map(move |v| {
                    let id = format!("{instance}:{}", v["seq"]);
                    Ok::<_, Infallible>(Event::default().id(id).data(v.to_string()))
                });
                return Some((stream::iter(events), (rx, cursor)));
            }
            rx.changed().await.ok()?;
        }
    })
    .flatten();
    if query.updates {
        let closed = query
            .desktop
            .then(|| server.app.inner.lock().events.desktop_closed.subscribe());
        let events = stream::select(stream, state_events(server, query.viewer(), query.stereo));
        if let Some(mut closed) = closed {
            // WebView2 can retain a socket while shutting down. Retire this
            // subscription at controller close, independently of OBS or dock.
            return Sse::new(events.take_until(async move {
                let _ = closed.changed().await;
            }))
            .into_response();
        }
        return Sse::new(events).into_response();
    }
    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

#[derive(Deserialize)]
struct WidgetShown {
    instance: u32,
    id: u64,
    status: String,
}

async fn widget_shown(State(server): State<Server>, Json(data): Json<WidgetShown>) -> StatusCode {
    if !matches!(data.status.as_str(), "received" | "accepted" | "rejected") {
        return StatusCode::BAD_REQUEST;
    }
    server
        .app
        .inner
        .lock()
        .widget_shown(data.instance, data.id, &data.status);
    StatusCode::NO_CONTENT
}

#[derive(Default)]
struct MeterFrame {
    epoch: Option<Instant>,
    key: Option<((u64, u64), u128)>,
    stereo: Vec<f32>,
}

impl MeterFrame {
    fn read(
        &mut self,
        now: Instant,
        session: Option<(u64, u64)>,
        stereo: bool,
        sample: impl FnOnce() -> Vec<f32>,
    ) -> Vec<f32> {
        let Some(session) = session else {
            self.key = None;
            return vec![];
        };
        // Fixed slots avoid losing alternate frames to timer jitter. No timer
        // or FFT runs on behalf of a client that has stopped requesting data.
        let age = now.duration_since(*self.epoch.get_or_insert(now));
        let key = (session, age.as_nanos() * 60 / 1_000_000_000);
        if self.key != Some(key) {
            self.stereo = sample();
            self.key = Some(key);
        }
        let count = if stereo {
            self.stereo.len()
        } else {
            self.stereo.len().min(5)
        };
        self.stereo[..count].to_vec()
    }
}

fn meter_values(server: &Server, stereo: bool) -> Vec<f32> {
    // Serialize only readers. Neither the engine nor the output callback
    // waits for a transform, even if several SSE streams tick together.
    let mut frame = server.meter.lock();
    let (session, meter) = {
        let engine = server.app.inner.lock();
        (engine.meter_session(), engine.meter())
    };
    frame.read(Instant::now(), session, stereo, || meter.levels())
}

async fn levels(State(server): State<Server>, Query(query): Query<Cursor>) -> Json<Vec<f32>> {
    Json(meter_values(&server, query.stereo))
}

async fn history(State(server): State<Server>) -> Json<Value> {
    let e = server.app.inner.lock();
    let mut history = e.history();
    history["library_rev"] = json!(e.lib.rev);
    history["instance"] = json!(e.instance);
    Json(history)
}

async fn twitch(State(server): State<Server>) -> Json<Value> {
    Json(server.app.twitch.state())
}

#[derive(serde::Serialize)]
struct LibraryView {
    rev: u64,
    active: String,
    lists: Vec<store::Playlist>,
    instance: u32,
    blacklist: Value,
    blacklist_titles: std::collections::HashMap<String, String>,
}

async fn library(State(server): State<Server>) -> Json<LibraryView> {
    let e = server.app.inner.lock();
    // Playlist clones share the track arrays. Let Axum serialize the snapshot
    // after unlocking instead of rebuilding a JSON tree under the audio lock.
    Json(LibraryView {
        rev: e.lib.rev,
        active: e.lib.active.clone(),
        lists: e.lib.lists.clone(),
        instance: e.instance,
        blacklist: e.s["blacklist"].clone(),
        blacklist_titles: e.blacklist_titles(),
    })
}

async fn get_settings(State(server): State<Server>) -> Json<Value> {
    let (devices, inputs, bridge_file) = tokio::task::spawn_blocking(|| {
        (
            audio::devices(),
            audio::duck::inputs(),
            crate::bridge::installed(),
        )
    })
    .await
    .unwrap_or_default();
    let (spotify_connected, yandex_connected) = server.spotify.connections(&server);
    let e = server.app.inner.lock();
    let base = format!("http://127.0.0.1:{}", e.s["port"]);
    let mut out = json!({
        "lang":crate::i18n::language(&e.s), "language":e.s["language"],
        "input_devices":inputs, "ducking_status":e.ducker().status(),
        "spotify_connected":spotify_connected, "yandex_connected":yandex_connected,
        "instance":e.instance, "devices":devices,"bridge_present":bridge_file || e.s["obs_bridge"] == true,"panel_url":format!("{base}/panel"),"widget_url":format!("{base}/widget")
    });
    for k in store::MIX_KEYS {
        out[k] = e.s[k].clone();
    }
    for k in [
        "client_id",
        "music_min_views",
        "music_min_likes",
        "music_max_minutes",
        "music_sites",
        "donation_rules",
        "device_self",
        "device_stream",
        "orders_first",
        "normalize",
        "cover_transition",
        "music_glow",
        "obs_canvas",
        "obs_port",
        "widget_theme",
        "prefetch_count",
    ] {
        out[k] = e.s[k].clone();
    }
    proxy::describe(&mut out, &e);
    Json(out)
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn clean(v: &Value) -> String {
    text(v)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

fn response(mut value: Value) -> Json<Value> {
    if !value.is_object() {
        value = json!({});
    }
    value["ok"] = json!(value.get("error").is_none());
    Json(value)
}

fn error(message: impl ToString) -> Json<Value> {
    response(json!({"error":message.to_string()}))
}

type Reply = Result<Json<Value>, StatusCode>;

fn restarted() -> &'static str {
    crate::i18n::text(
        "Плеер был перезапущен. Обновите панель",
        "Luma restarted. Reload the dock.",
    )
}

fn update_settings(e: &mut Engine, apply: impl FnOnce(&mut Value)) -> Json<Value> {
    let old = e.s.clone();
    apply(&mut e.s);
    let proxy_changed = e.s["music_proxy"] != old["music_proxy"];
    if proxy_changed {
        e.s.as_object_mut().unwrap().remove("proxy_check");
    }
    if let Err(err) = e.try_save_settings() {
        e.s = old;
        return error(format!("{err:#}"));
    }
    if e.s["language"] != old["language"] {
        crate::i18n::activate(&e.s);
    }
    if proxy_changed {
        // Invalidate pending opens before acknowledging the save, even for A → B → A.
        e.refresh_route();
    }
    if e.s["normalize"] != old["normalize"] {
        e.invalidate_auto();
    }
    if store::MIX_KEYS.iter().any(|k| e.s[*k] != old[*k]) {
        e.ducker().configure(&e.s);
        if e.s["crossfade_seconds"] != old["crossfade_seconds"]
            || e.s["switch_fade_ms"] != old["switch_fade_ms"]
            || e.s["crossfade_gapless"] != old["crossfade_gapless"]
        {
            e.reserve_mix();
        }
    }
    e.wake();
    response(json!({}))
}

async fn donation_state(State(server): State<Server>) -> Json<Value> {
    response(server.app.donations.summary())
}

async fn donation_setup(State(server): State<Server>, Json(d): Json<Value>) -> Json<Value> {
    let hub = &server.app.donations;
    if d["action"] != "callback" && d["instance"] != server.app.inner.lock().instance {
        return error(restarted());
    }
    let result = if d["action"] == "callback" && d["provider"] == "donatex" {
        hub.complete_donatex(&d).await
    } else if d["action"] == "preview" {
        hub.preview(&d)
    } else {
        hub.configure(&d)
    };
    result.map(response).unwrap_or_else(error)
}

async fn donation_incoming(
    State(server): State<Server>,
    headers: HeaderMap,
    Json(d): Json<Value>,
) -> Json<Value> {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    server
        .app
        .donations
        .local(auth, &d)
        .map(response)
        .unwrap_or_else(error)
}

async fn post_settings(State(server): State<Server>, Json(d): Json<Value>) -> Reply {
    let fields = d.as_object().ok_or(StatusCode::BAD_REQUEST)?;
    if d.get("instance")
        .is_some_and(|id| *id != server.app.inner.lock().instance)
    {
        return Ok(error(restarted()));
    }
    if fields.contains_key("obs_password")
        && fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "obs_password" | "expected_obs_port" | "instance"
            )
        })
    {
        return Ok(error(crate::i18n::text(
            "Сохраните пароль OBS отдельно от других настроек",
            "Save the OBS password separately from other settings.",
        )));
    }
    let mut changes = serde_json::Map::new();
    if store::uses_glass(&d["widget_theme"]) && !crate::bridge::available(&server.app.inner.lock())
    {
        return Ok(error(crate::i18n::text(
            "Сначала установите Luma Bridge, перезапустите OBS и добавьте виджет в активную сцену",
            "Install Luma Bridge, restart OBS and add the widget to the active scene first.",
        )));
    }
    if d["device_self"] == crate::bridge::AUDIO || d["device_stream"] == crate::bridge::AUDIO {
        return Ok(error(crate::i18n::text(
            "Выберите «Настроить» в разделе «Звук», чтобы подключить OBS",
            "Select “Set up” under Audio to connect OBS.",
        )));
    }
    if let Some(v) = d.get("language") {
        if !crate::i18n::valid(v) {
            return Err(StatusCode::BAD_REQUEST);
        }
        changes.insert("language".into(), v.clone());
    }
    if let Some(password) = d.get("obs_password") {
        let password = password
            .as_str()
            .filter(|s| s.len() <= 512)
            .ok_or(StatusCode::BAD_REQUEST)?;
        let (key, signal) = {
            let e = server.app.inner.lock();
            if d.get("expected_obs_port")
                .is_some_and(|port| port != &e.s["obs_port"])
            {
                return Ok(error(crate::i18n::text(
                    "Порт OBS изменился. Проверьте порт перед изменением пароля.",
                    "The OBS port changed. Check the port before changing the password.",
                )));
            }
            (crate::obs::credential(&e), e.obs.changed.clone())
        };
        let password = password.to_owned();
        let result = tokio::task::spawn_blocking(move || {
            if password.is_empty() {
                crate::vault::delete(&key)
            } else {
                crate::vault::write(&key, &json!(password))
            }
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            return Ok(error(crate::i18n::text(
                "Не удалось обновить пароль OBS в диспетчере учётных данных Windows",
                "Could not update the OBS password in Windows Credential Manager.",
            )));
        }
        signal.notify_one();
        return Ok(response(json!({})));
    }
    if let Some(port) = d.get("obs_port") {
        let port = port
            .as_u64()
            .filter(|n| (1..=65535).contains(n))
            .ok_or(StatusCode::BAD_REQUEST)?;
        changes.insert("obs_port".into(), json!(port));
    }
    for (k, top) in [
        ("music_min_views", 2_000_000_000),
        ("music_min_likes", 2_000_000_000),
        ("music_max_minutes", 600),
    ] {
        if let Some(v) = d.get(k) {
            let n = v.as_f64().ok_or(StatusCode::BAD_REQUEST)? as i64;
            changes.insert(k.into(), json!(n.clamp(0, top)));
        }
    }
    if let Some(v) = d.get("donation_rules") {
        match crate::donations::Rules::parse(v) {
            Ok(valid) => {
                changes.insert("donation_rules".into(), json!(valid));
            }
            Err(err) => return Ok(error(err)),
        }
    }
    if let Some(v) = d.get("music_sites") {
        let sites = v.as_array().ok_or(StatusCode::BAD_REQUEST)?;
        changes.insert("music_sites".into(), store::music_sites(sites));
    }
    if let Some(v) = d.get("music_proxy") {
        let proxy = v.as_str().ok_or(StatusCode::BAD_REQUEST)?.trim();
        if !proxy.is_empty() && music::proxy::Route::parse(proxy).is_none() {
            return Ok(error(crate::i18n::text(
                "Введите адрес в формате http://хост:порт или https://хост:порт",
                "Enter http://host:port or https://host:port",
            )));
        }
        changes.insert("music_proxy".into(), json!(proxy));
    }
    if let Some(v) = d.get("widget_theme") {
        if !store::widget_theme(v) {
            return Err(StatusCode::BAD_REQUEST);
        }
        changes.insert("widget_theme".into(), v.clone());
    }
    for key in store::MIX_KEYS {
        if let Some(value) = d.get(key) {
            if !store::valid_mix_option(key, value) {
                return Err(StatusCode::BAD_REQUEST);
            }
            changes.insert(key.into(), value.clone());
        }
    }
    if let Some(v) = d.get("prefetch_count") {
        let count = v
            .as_u64()
            .filter(|n| (3..=5).contains(n))
            .ok_or(StatusCode::BAD_REQUEST)?;
        changes.insert("prefetch_count".into(), json!(count));
    }
    for k in [
        "normalize",
        "orders_first",
        "cover_transition",
        "music_glow",
        "obs_canvas",
    ] {
        if let Some(v) = d.get(k) {
            changes.insert(k.into(), json!(v.as_bool().ok_or(StatusCode::BAD_REQUEST)?));
        }
    }
    for k in ["device_self", "device_stream"] {
        if let Some(v) = d.get(k) {
            changes.insert(
                k.into(),
                json!(
                    v.as_str()
                        .ok_or(StatusCode::BAD_REQUEST)?
                        .chars()
                        .take(200)
                        .collect::<String>()
                ),
            );
        }
    }
    if let Some(v) = d.get("client_id") {
        let cid = v.as_str().ok_or(StatusCode::BAD_REQUEST)?;
        if let Err(err) = server.app.twitch.apply_client_id(cid).await {
            return Ok(error(format!("{err:#}")));
        }
    }
    if changes.is_empty() {
        return Ok(response(json!({})));
    }
    let mut e = server.app.inner.lock();
    let reconnect = changes.contains_key("obs_canvas") || changes.contains_key("obs_port");
    let mut result = update_settings(&mut e, |s| s.as_object_mut().unwrap().extend(changes));
    if d.get("music_proxy").is_some() && result.0["ok"] == true {
        proxy::describe(&mut result.0, &e);
    }
    if d.get("donation_rules").is_some() && result.0["ok"] == true {
        server
            .app
            .donations
            .set_enabled(e.s["donation_rules"]["enabled"] == true);
    }
    if reconnect && result.0["ok"] == true {
        e.obs.views = Value::Null;
        e.obs.status = "";
        e.obs.changed.notify_one();
    }
    Ok(result)
}

// Only resolve entries that are still blocked. A slow metadata request must
// never hold the playback lock or put a deleted entry back into the list.
async fn blocked_title(app: &App, d: &Value) -> Reply {
    static LOOKUPS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let entry = text(&d["entry"]);
    let _slot = LOOKUPS.acquire().await.unwrap();
    let proxy = {
        let e = app.inner.lock();
        if d["instance"] != e.instance {
            return Ok(error(restarted()));
        }
        if !store::blacklist_link(entry)
            || !e.s["blacklist"]
                .as_array()
                .is_some_and(|list| list.iter().any(|v| v == entry))
        {
            return Ok(response(json!({})));
        }
        if let Some(name) = store::blacklist_name(entry, text(&e.s["blacklist_titles"][entry])) {
            return Ok(response(json!({"title":name})));
        }
        text(&e.s["music_proxy"]).to_owned()
    };
    let Some(name) = music::fallback::blocked_title(entry, &proxy).await else {
        return Ok(response(json!({})));
    };
    let mut e = app.inner.lock();
    let previous = e.s["blacklist_titles"].clone();
    if store::blacklist_name(entry, text(&previous[entry])).is_none()
        && store::set_blacklist_title(&mut e.s, entry, Some(&name))
        && e.try_save_settings().is_err()
    {
        e.s["blacklist_titles"] = previous;
        return Ok(response(json!({"title":name})));
    }
    Ok(response(json!({"title":e.s["blacklist_titles"][entry]})))
}

// OBS docks do not always support browser downloads. Export only a portrait
// PNG into a fixed folder. Never interpret user text as a path or overwrite.
fn save_wrapped(dir: std::path::PathBuf, data: &[u8]) -> anyhow::Result<String> {
    use std::io::Write;
    anyhow::ensure!(
        data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x048\0\0\x05F")
            && data.ends_with(b"IEND\xaeB\x60\x82")
    );
    let folder = dir.join("Wrapped");
    std::fs::create_dir_all(&folder)?;
    let target = folder.join(format!("Luma-{:016x}.png", rand::random::<u64>()));
    let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
    tmp.write_all(data)?;
    tmp.persist_noclobber(&target)?;
    Ok(target.display().to_string())
}

#[derive(Deserialize)]
struct WrappedQuery {
    instance: u32,
    session: String,
}

async fn wrapped_png(
    State(server): State<Server>,
    Query(q): Query<WrappedQuery>,
    data: axum::body::Bytes,
) -> Reply {
    let dir = {
        let e = server.app.inner.lock();
        if q.instance != e.instance || !e.has_broadcast(&q.session) {
            return Ok(error(restarted()));
        }
        e.dir.clone()
    };
    let result = tokio::task::spawn_blocking(move || save_wrapped(dir, &data)).await;
    Ok(match result {
        Ok(Ok(path)) => response(json!({"path":path})),
        _ => error(crate::i18n::text(
            "Не удалось сохранить карточку в папке Wrapped",
            "Could not save your card in the Wrapped folder",
        )),
    })
}

async fn youtube(State(server): State<Server>, Json(d): Json<Value>) -> Json<Value> {
    match Engine::youtube(&server.app.inner, &d).await {
        Ok(result) => response(result),
        Err(message) => error(message),
    }
}

async fn command(State(server): State<Server>, Json(d): Json<Value>) -> Reply {
    let cmd = d["cmd"].as_str().ok_or(StatusCode::BAD_REQUEST)?;
    let app = &server.app;
    if cmd.starts_with("spotify_") || cmd.starts_with("yandex_") {
        return Ok(spotify::command(&server, &d).await);
    }
    if matches!(cmd, "mix_preview" | "play_transition") {
        return Ok(mix_preview::show(&server, &d).await);
    }
    if matches!(
        cmd,
        "download" | "download_cancel" | "download_folder" | "download_check" | "download_save"
    ) {
        return Ok(download::command(&server, &d).await);
    }
    if matches!(cmd, "open_track" | "jam" | "hist_jam" | "pl_jam") {
        return Ok(jam::from_track(&server, &d).await);
    }
    if matches!(cmd, "jam_add" | "mix_start") {
        return Ok(jam::add(&server, &d));
    }
    if matches!(
        cmd,
        "harmonic_start" | "harmonic_plan" | "harmonic_cancel" | "harmonic_off"
    ) {
        if d["instance"] != app.inner.lock().instance {
            return Ok(error(restarted()));
        }
        use crate::engine::MixSources;
        let sources = if d["saved_only"] == true {
            MixSources::Saved
        } else if d["scan_links"] == true {
            MixSources::Allowed
        } else {
            MixSources::Local
        };
        let result = if cmd == "harmonic_start" {
            let expected = d["expected_total"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok());
            Engine::harmonic_enable_scope(
                &app.inner,
                text(&d["pid"]),
                text(&d["scope"]),
                expected,
                d.get("link_plan").map(|v| v.as_str().unwrap_or_default()),
                sources,
                d["analysis_only"] == true || d["resume_mix"] == true,
            )
            .await
        } else if cmd == "harmonic_plan" {
            Engine::plan_analysis(
                &app.inner,
                text(&d["pid"]),
                text(&d["scope"]),
                sources,
                d["analysis_only"] == true,
            )
            .await
        } else {
            let mut e = app.inner.lock();
            match cmd {
                "harmonic_off" => e.harmonic_off(text(&d["pid"])),
                _ => e.harmonic_cancel(d["job"].as_u64().unwrap_or_default()),
            }
        };
        if cmd == "harmonic_off" {
            store::Library::flush_pending(&app.inner).await;
            if let Some(reason) = app.inner.lock().lib.save_error() {
                return Ok(error(reason));
            }
        }
        return Ok(response(result));
    }
    if matches!(
        cmd,
        "mix_stop"
            | "interaction"
            | "interaction_save"
            | "user_ban"
            | "user_unban"
            | "airtime"
            | "airtime_tracks"
            | "airtime_save"
            | "transition_preview"
            | "active_transition"
    ) {
        let mut e = app.inner.lock();
        if d["instance"] != e.instance {
            return Ok(error(restarted()));
        }
        let id = text(&d["session"]);
        let result = match cmd {
            "transition_preview" => json!({"preview":e.transition_preview()}),
            "active_transition" => {
                let current = e.active_transition(false);
                // A stale request should not even copy the new pair's report.
                let current = if d["key"] == current["key"] && current["ready"] == true {
                    e.active_transition(true)
                } else {
                    current
                };
                json!({"transition":current})
            }
            "mix_stop" => {
                if e.mix_epoch() != d["epoch"] {
                    return Ok(error(restarted()));
                }
                e.stop_mix();
                json!({})
            }
            "airtime" => {
                let mut summary = e.airtime_history();
                summary["ok"] = json!(true);
                return Ok(Json(summary));
            }
            "airtime_tracks" => e.airtime_tracks(id),
            "airtime_save" => e.save_airtime(id, &clean(&d["name"])),
            _ => {
                let old_interaction =
                    (cmd == "interaction_save").then(|| e.s["interaction"].clone());
                let result = match cmd {
                    "interaction_save" => e.save_interaction(&d["config"]),
                    "user_ban" | "user_unban" => e.moderate(&d),
                    _ => Ok(()),
                };
                if let Err(err) = result {
                    return Ok(error(err));
                }
                if let Some(old) = old_interaction {
                    app.twitch.update_chat_rules(&old, &e.s["interaction"]);
                }
                e.interaction_view()
            }
        };
        return Ok(response(result));
    }
    if cmd == "bl_title" {
        return blocked_title(app, &d).await;
    }
    if matches!(
        cmd,
        "bridge_install"
            | "bridge_audio"
            | "bridge_widget"
            | "bridge_remove"
            | "bridge_remove_cancel"
    ) {
        if d["instance"] != app.inner.lock().instance {
            return Ok(error(restarted()));
        }
        if d["confirmed"] != true {
            return Err(StatusCode::BAD_REQUEST);
        }
        let Ok(_guard) = server.bridge_setup.try_lock() else {
            return Ok(error(crate::i18n::text(
                "Уже идёт настройка OBS",
                "OBS setup is already in progress.",
            )));
        };
        {
            let mut e = app.inner.lock();
            if cmd == "bridge_remove_cancel" {
                if e.obs.removal.take().is_none() {
                    return Ok(error(crate::i18n::text(
                        "Удаление уже завершено или отменено",
                        "Removal has already finished or been cancelled.",
                    )));
                }
                e.obs.changed.notify_one();
                e.events.state_changed();
                return Ok(response(json!({})));
            }
            if e.obs.removal.is_some() {
                return Ok(error(crate::i18n::text(
                    "Ожидается удаление Bridge. Сначала отмените его в настройках.",
                    "Bridge removal is pending. Cancel removal in Settings first.",
                )));
            }
        }
        if cmd == "bridge_remove" {
            let removal = match tokio::task::spawn_blocking(crate::bridge::Removal::prepare).await {
                Ok(Ok(removal)) => removal,
                Ok(Err(err)) => return Ok(error(format!("{err:#}"))),
                Err(_) => {
                    return Ok(error(crate::i18n::text(
                        "Не удалось проверить Luma Bridge",
                        "Could not verify Luma Bridge.",
                    )));
                }
            };
            return Ok(match removal.request(&mut app.inner.lock()) {
                Ok(pending) => response(json!({"pending":pending})),
                Err(err) => error(format!("{err:#}")),
            });
        }
        if cmd == "bridge_install" {
            match tokio::task::spawn_blocking(crate::bridge::install).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Ok(error(format!("{err:#}"))),
                Err(_) => {
                    return Ok(error(crate::i18n::text(
                        "Не удалось установить Luma Bridge",
                        "Could not install Luma Bridge.",
                    )));
                }
            }
            let mut e = app.inner.lock();
            let result = update_settings(&mut e, |s| {
                s["obs_bridge"] = json!(true);
                if d["canvas"] == true {
                    s["obs_canvas"] = json!(true);
                }
            });
            if result.0["ok"] == true {
                crate::bridge::sync(&mut e);
                e.obs.changed.notify_one();
            }
            return Ok(result);
        }
        if !crate::bridge::online(&app.inner.lock()) {
            return Ok(error(crate::i18n::text(
                "Сначала установите Bridge и перезапустите OBS",
                "Install Bridge and restart OBS first.",
            )));
        }
        let outcome = match crate::bridge::setup_source(cmd == "bridge_audio").await {
            Ok(outcome) => outcome,
            Err(err) => return Ok(error(err)),
        };
        if cmd == "bridge_widget" {
            let mut e = app.inner.lock();
            crate::bridge::sync(&mut e);
            return Ok(response(
                json!({"existing":matches!(outcome,crate::bridge::SourceSetup::ExistingWidget)}),
            ));
        }
        let mut e = app.inner.lock();
        let result = update_settings(&mut e, |s| s["device_stream"] = json!(crate::bridge::AUDIO));
        crate::bridge::sync(&mut e);
        return Ok(result);
    }
    if cmd.starts_with("tw_") {
        if d["instance"] != app.inner.lock().instance {
            return Ok(error(restarted()));
        }
        return Ok(match app.twitch.panel_command(&d).await {
            Ok(value) => response(value),
            Err(err) => error(err),
        });
    }
    if cmd == "test_order" {
        if d["instance"] != app.inner.lock().instance {
            return Ok(error(restarted()));
        }
        let query = text(&d["text"]).trim();
        if query.is_empty() || query.chars().count() > 500 {
            return Ok(error(crate::i18n::text(
                "Укажите название или ссылку до 500 символов",
                "Enter a title or link of up to 500 characters.",
            )));
        }
        return Ok(
            match crate::engine::test_order(app.inner.clone(), query.to_owned()).await {
                Ok(()) => response(json!({})),
                Err(err) => error(err),
            },
        );
    }
    let pid = {
        let e = app.inner.lock();
        if (cmd.starts_with("pl_") || matches!(cmd, "hist_like" | "q_add"))
            && d.get("instance")
                .map_or(cmd == "q_add", |id| *id != e.instance)
        {
            return Ok(error(restarted()));
        }
        if (cmd.starts_with("pl_") && cmd != "pl_search" || matches!(cmd, "like" | "hist_like"))
            && let Some(message) = e.lib.save_error()
            && !e.lib.can_retry()
        {
            return Ok(error(message));
        }
        match text(&d["id"]) {
            "" => e.lib.active.clone(),
            id => id.to_owned(),
        }
    };
    if matches!(cmd, "pl_search" | "pl_add" | "q_add") {
        return Ok(import(&server, &d, &pid).await);
    }

    let mut e = app.inner.lock();
    let old_rev = e.lib.rev;
    if matches!(cmd, "like" | "hist_like")
        && d.get("library_rev").is_some_and(|rev| *rev != old_rev)
    {
        return Ok(error(crate::i18n::text(
            "Плейлист изменился. Обновите панель",
            "The playlist changed. Refresh the panel.",
        )));
    }
    let mut result = json!({});
    let name = text(&d["name"]);
    match cmd {
        "volume" if matches!(text(&d["which"]), "stream" | "self") => {
            let volume = d["value"]
                .as_f64()
                .ok_or(StatusCode::BAD_REQUEST)?
                .clamp(0., 1.);
            e.s[format!("volume_{}", text(&d["which"]))] = json!(volume);
            e.sync_volume();
            server.save_soon();
        }
        "widget_expand" => {
            e.s["widget_expand"] = json!(
                d["value"]
                    .as_i64()
                    .ok_or(StatusCode::BAD_REQUEST)?
                    .clamp(0, 60)
            );
            server.save_soon();
        }
        "widget" if store::widget_mode(&d["mode"]) => {
            return Ok(update_settings(&mut e, |s| {
                s["widget_mode"] = d["mode"].clone()
            }));
        }
        "pl_save" => e.lib.retry_save(),
        "pl_select" => {
            if e.lib.get(&pid).is_none() {
                return Ok(error(crate::i18n::text(
                    "Плейлист уже удалён",
                    "This playlist was already deleted.",
                )));
            }
            server.previews.cancel_pending();
            e.select_background(&pid);
        }
        "pl_create" => {
            result["pid"] = json!(e.lib.create(name, true, ""));
            e.wake();
        }
        "pl_rename" => e.lib.rename(&pid, name),
        "pl_delete" => e.lib.delete(&pid),
        "pl_shuffle" if e.lib.get(&pid).is_some_and(|p| p.smart_mix()) => {
            return Ok(error(crate::i18n::text(
                "Сначала выключите умный микс",
                "Turn off Smart mix first",
            )));
        }
        "pl_shuffle" if e.lib.get(&pid).is_some_and(|p| p.import.is_some()) => {
            return Ok(error(crate::i18n::text(
                "Сначала завершите импорт этого плейлиста, чтобы сохранить порядок треков",
                "Finish importing this playlist before shuffling it to preserve the incoming order.",
            )));
        }
        "pl_shuffle" => e.shuffle_playlist(&pid),
        "pl_remove" => e.lib.remove_row(&pid, text(&d["url"]), &d["row_id"]),
        "bl_add" | "bl_remove" => {
            if !e.s["blacklist"].is_array() {
                return Err(StatusCode::BAD_REQUEST);
            }
            let adding = cmd == "bl_add";
            let entry = if let Some(hid) = d.get("hid") {
                if d["instance"] != e.instance {
                    return Ok(error(restarted()));
                }
                let Some(url) = e.history_url(hid) else {
                    return Ok(error(restarted()));
                };
                url.to_owned()
            } else if adding {
                clean(&d["entry"])
            } else {
                text(&d["entry"]).to_owned()
            };
            let name = if adding {
                e.blacklist_title(&entry)
            } else {
                None
            };
            let reply = update_settings(&mut e, |s| {
                if adding {
                    store::add_blacklist_entry(s, &entry, name.as_deref());
                    return;
                }
                // History unblocks a track. The stop-list editor removes one exact rule.
                let key = d.get("hid").and_then(|_| store::blacklist_key(&entry));
                let keep =
                    |v: &str| v != entry && (key.is_none() || store::blacklist_key(v) != key);
                s["blacklist"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|v| v.as_str().is_none_or(keep));
                if let Some(titles) = s["blacklist_titles"].as_object_mut() {
                    titles.retain(|v, _| keep(v));
                }
            });
            if reply.0["ok"] == true {
                e.lib.rev += 1;
            }
            return Ok(reply);
        }
        _ => result = e.command(&d).ok_or(StatusCode::BAD_REQUEST)?,
    }
    if matches!(cmd, "back" | "skip") && result.get("error").is_none() {
        result["navigation_eid"] = json!(e.navigation_target());
    }
    if old_rev != e.lib.rev {
        e.discard_stale_resume();
    }
    if old_rev != e.lib.rev || matches!(cmd, "q_move" | "remove") {
        e.wake();
    }
    if (cmd.starts_with("pl_") || old_rev != e.lib.rev)
        && let Some(message) = e.lib.save_error()
    {
        return Ok(error(message));
    }
    Ok(response(result))
}

async fn import(server: &Server, d: &Value, pid: &str) -> Json<Value> {
    let settings = server.import_settings();
    let proxy = text(&settings["music_proxy"]);
    let valid = |e: &Engine| Server::current_route(e, &settings);
    let changed = || {
        error(crate::i18n::text(
            "Источники музыки изменились. Повторите поиск",
            "Music sources changed. Search again.",
        ))
    };
    if d["cmd"] == "pl_search" {
        let q = clean(&d["q"]);
        if q.is_empty() {
            return error(crate::i18n::text("Введите название", "Enter a title."));
        }
        if music::allow("https://youtube.com", &settings).is_err() {
            return error(crate::i18n::text(
                "Для поиска по названию включите YouTube в источниках музыки",
                "Enable YouTube in Music sources to search by title.",
            ));
        }
        let query = format!("ytsearch5:{q}");
        let search = music::listing(&query, proxy, false);
        return match Engine::while_current(&server.app.inner, valid, search).await {
            Some(Ok((_, tracks, _, _))) => server.search_results(settings, tracks),
            Some(Err(err)) => error(err),
            None => changed(),
        };
    }
    let app = &server.app;
    let source = text(&d["url"]).trim();
    if !source.starts_with("https://") && !source.starts_with("http://") {
        return error(crate::i18n::text(
            "Нужна ссылка на трек или плейлист (http…)",
            "Enter a track or playlist URL (http…).",
        ));
    }
    if let Err(err) = music::allow(source, &settings) {
        return error(err);
    }
    let queue = d["cmd"] == "q_add";
    if queue && let Some(id) = d.get("id") {
        // A stale playlist action must not become an arbitrary network lookup.
        let mut e = app.inner.lock();
        let Some(meta) = e
            .lib
            .requested_row(text(id), source, d.get("row_id"))
            .and_then(|index| e.lib.get(text(id))?.tracks.get(index))
            .filter(|t| t["url"] == source)
            .cloned()
        else {
            return error(crate::i18n::text(
                "Трек уже удалён из плейлиста",
                "This track was already removed from the playlist.",
            ));
        };
        return response(e.enqueue_manual(meta));
    }
    let add = queue.then(|| crate::engine::ManualAdd::new(&app.inner));
    if let Some(add) = &add
        && d.get("search_id").is_none()
        && let Some(result) = add.queue_video(&app.inner, source).await
    {
        return response(result);
    }
    if !queue && app.inner.lock().lib.get(pid).is_none() {
        return error(crate::i18n::text(
            "Плейлист не найден",
            "Playlist not found.",
        ));
    }
    if !queue && d.get("search_id").is_none() && spotify::playlist_link(source) {
        return spotify::start_link(server, pid, source, settings);
    }
    let track = match server.selected_track(&d["search_id"], source, &settings) {
        Some(track) => Some(track),
        None if d.get("search_id").is_some() => {
            return error(crate::i18n::text(
                "Результат устарел. Повторите поиск",
                "This result expired. Search again.",
            ));
        }
        None if music::direct::format(source).is_some() => {
            let probe = music::direct::metadata_for_file(source, &settings);
            let Some(meta) = Engine::while_current(&app.inner, valid, probe).await else {
                return changed();
            };
            meta
        }
        None => None,
    };
    let items = if let Some(meta) = track {
        (String::new(), vec![meta], false, false)
    } else {
        let lookup = music::listing(source, proxy, queue);
        match Engine::while_current(&app.inner, valid, lookup).await {
            Some(Ok(items)) => items,
            Some(Err(err)) => return error(err),
            None => return changed(),
        }
    };
    // Check both the submitted link and resolved tracks after a slow import.
    let current = server.import_settings();
    if current != settings {
        return changed();
    }
    if let Err(err) = music::allow(source, &current) {
        return error(err);
    }
    for track in &items.1 {
        if let Err(err) = music::allow(text(&track["url"]), &current) {
            return error(err);
        }
    }
    if let Some(add) = add {
        let (_, mut tracks, many, truncated) = items;
        if many || truncated || tracks.len() != 1 {
            return error(crate::i18n::text(
                "Нужна ссылка на один трек",
                "Enter a link to a single track.",
            ));
        }
        let mut e = app.inner.lock();
        if !valid(&e) {
            return changed();
        }
        if source != tracks[0]["url"]
            && let Some(reason) = store::banned(&e.s, &json!({"url":source}))
        {
            return error(reason);
        }
        return response(add.enqueue(&mut e, tracks.pop().unwrap()));
    }
    if items.2 && !items.1.is_empty() {
        return spotify::direct(server, pid, source, current, items);
    }
    apply_listing(app, pid, source, settings, items)
}

fn apply_listing(
    app: &App,
    pid: &str,
    source: &str,
    settings: Value,
    items: (String, Vec<Value>, bool, bool),
) -> Json<Value> {
    save_listing(app, Some(pid), source, settings, items)
}

fn save_listing(
    app: &App,
    pid: Option<&str>,
    source: &str,
    settings: Value,
    (title, mut tracks, many, truncated): (String, Vec<Value>, bool, bool),
) -> Json<Value> {
    let found = tracks.len();
    let mut e = app.inner.lock();
    if !Server::current_route(&e, &settings) {
        return error(crate::i18n::text(
            "Источники музыки изменились. Повторите импорт",
            "Music sources changed. Import again.",
        ));
    }
    let blacklist = store::Blacklist::new(&e.s);
    tracks.retain(|t| blacklist.reason(t).is_none());
    if tracks.is_empty() {
        let Some(pid) = pid else {
            return error(crate::i18n::text(
                "Все найденные треки в стоп-листе.",
                "All matched tracks are blocked.",
            ));
        };
        let Some(p) = e.lib.get(pid) else {
            return error(crate::i18n::text(
                "Плейлист не найден",
                "Playlist not found.",
            ));
        };
        return response(json!({"added":0,"found":found,"banned":found,"pid":pid,
            "name":p.name,"filling":0,"truncated":truncated}));
    }
    let banned = found - tracks.len();
    let (pid, added) = if many {
        let Some(result) = e.lib.collection(pid, &title, source, tracks) else {
            return error(crate::i18n::text(
                "Плейлист не найден",
                "Playlist not found.",
            ));
        };
        result
    } else {
        let Some(pid) = pid else {
            return error(restarted());
        };
        (pid.to_owned(), e.lib.add(pid, tracks))
    };
    // The target may have been deleted while the network request was pending.
    let Some(p) = e.lib.get(&pid) else {
        return error(crate::i18n::text(
            "Плейлист не найден",
            "Playlist not found.",
        ));
    };
    let name = p.name.clone();
    let first_new = p.tracks.len() - added;
    let bare: Vec<_> = p.tracks[first_new..]
        .iter()
        .enumerate()
        .filter(|(_, t)| t["duration"].as_f64().unwrap_or_default() <= 0.)
        .map(|(i, t)| (first_new + i, text(&t["url"]).to_owned()))
        .collect();
    e.wake();
    let result = response(json!({
        "added":added, "found":found, "banned":banned, "pid":pid, "name":name, "filling":bare.len(),
        "truncated":truncated
    }));
    if !bare.is_empty() {
        tokio::spawn(fill(app.clone(), pid, bare));
    }
    if let Some(message) = e.lib.save_error() {
        return error(message);
    }
    result
}

const BACKGROUND_LIMIT: usize = 2;
const METADATA_BATCH: usize = 32;

fn pending_metadata(app: &App, pid: &str, index: usize, url: &str) -> Option<(usize, Value)> {
    let e = app.inner.lock();
    let index = e.lib.get(pid)?.pending_index(index, url)?;
    music::allow(url, &e.s).ok()?;
    Some((index, Server::route(&e)))
}

async fn fill_one(
    app: &App,
    pid: &str,
    (index, url): (usize, String),
) -> Option<(usize, String, Value)> {
    // Share two metadata slots between imports. Leave room for playback in
    // the global yt-dlp pool and recheck the playlist after waiting.
    static SLOTS: Semaphore = Semaphore::const_new(BACKGROUND_LIMIT);
    let _slot = SLOTS.acquire().await.ok()?;
    let (index, settings) = pending_metadata(app, pid, index, &url)?;
    let valid = |e: &Engine| {
        Server::current_route(e, &settings)
            && e.lib
                .get(pid)
                .and_then(|list| list.pending_index(index, &url))
                .is_some()
    };
    // A cancelled direct probe must never fall through to a catalogue
    // request. The row or the route can disappear during either wait.
    if music::direct::format(&url).is_some() {
        let probe = music::direct::metadata_for_file(&url, &settings);
        if let Some(meta) = Engine::while_current(&app.inner, valid, probe).await? {
            return Some((index, url, meta));
        }
    }
    let lookup = music::meta(&url, text(&settings["music_proxy"]));
    let meta = Engine::while_current(&app.inner, valid, lookup)
        .await?
        .ok()?;
    Some((index, url, meta))
}

async fn fill(app: App, pid: String, urls: Vec<(usize, String)>) {
    fill_metadata(&app.inner, &pid, urls, |row| fill_one(&app, &pid, row)).await;
}

async fn fill_metadata<F>(
    inner: &crate::Shared,
    pid: &str,
    urls: Vec<(usize, String)>,
    lookup: impl Fn((usize, String)) -> F,
) where
    F: Future<Output = Option<(usize, String, Value)>>,
{
    // Keep the first occurrence in request order. Signed URLs with different
    // query strings must still go through their own route and lookup checks.
    let mut groups = std::collections::HashMap::new();
    let mut requests = Vec::new();
    for (index, url) in &urls {
        let slots = groups.entry(url.as_str()).or_insert_with(Vec::new);
        if slots.is_empty() {
            requests.push((*index, url.clone()));
        }
        slots.push(*index);
    }
    let pending = stream::iter(requests)
        .map(lookup)
        .buffer_unordered(BACKGROUND_LIMIT)
        .filter_map(std::future::ready)
        .flat_map(move |(index, url, meta)| {
            let mut slots = groups.remove(url.as_str()).unwrap();
            // A move may have changed the first index while we waited.
            slots[0] = index;
            stream::iter(
                slots
                    .into_iter()
                    .map(move |i| (i, url.clone(), meta.clone())),
            )
        });
    save_metadata(inner, pid, pending).await;
}

async fn save_metadata(
    inner: &crate::Shared,
    pid: &str,
    rows: impl stream::Stream<Item = (usize, String, Value)> + Unpin,
) {
    // Keep batches small under the playback lock. The position timer
    // coalesces writes during long imports. Flush the last rows on completion.
    let mut batches = rows.ready_chunks(METADATA_BATCH);
    while let Some(batch) = batches.next().await {
        inner.lock().lib.update_tracks(pid, batch);
    }
    store::Library::flush_pending(inner).await;
}

#[derive(Deserialize)]
struct Clip {
    eid: u64,
    #[serde(default)]
    t: f64,
}

async fn clip(State(server): State<Server>, Query(q): Query<Clip>) -> Result<Response, StatusCode> {
    if !q.t.is_finite() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut child = Engine::clip(&server.app.inner, q.eid, q.t.max(0.))
        .await
        .ok_or(StatusCode::NOT_FOUND)?;
    let stdout = child
        .stdout
        .take()
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    // Keep ownership of the kill-on-drop ffmpeg child until OBS disconnects.
    let stream = ReaderStream::with_capacity(stdout, 65536).map(move |chunk| {
        let _keep_alive = &child;
        chunk
    });
    Ok((
        [(header::CONTENT_TYPE, "video/mp4")],
        Body::from_stream(stream),
    )
        .into_response())
}

#[cfg(test)]
pub(crate) use tests::{json_response, post_request};

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tower::ServiceExt;

    #[test]
    fn meter_shares_full_frames_across_clients_and_invalidates_on_pause_and_seek() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let widget = Server::new(app);
        let dock = widget.clone();
        let start = Instant::now();
        let mut calls = 0;
        let mut read = |client: &Server, ms, session, stereo| {
            client
                .meter
                .lock()
                .read(start + Duration::from_millis(ms), session, stereo, || {
                    calls += 1;
                    vec![calls as f32; 7]
                })
        };
        assert!(read(&widget, 0, None, true).is_empty());
        assert_eq!(read(&dock, 0, Some((1, 1)), false), [1.; 5]);
        assert_eq!(read(&widget, 16, Some((1, 1)), true), [1.; 7]);
        assert_eq!(read(&widget, 17, Some((1, 1)), true), [2.; 7]);
        assert_eq!(read(&dock, 17, Some((1, 2)), false), [3.; 5]);
        assert!(read(&widget, 18, None, true).is_empty());
        assert_eq!(read(&dock, 19, Some((1, 2)), true), [4.; 7]);
        assert_eq!(read(&dock, 19, Some((2, 2)), true), [5.; 7]);
        for ms in 1000..2000 {
            read(&widget, ms, Some((2, 3)), true);
            read(&dock, ms, Some((2, 3)), false);
        }
        assert_eq!(calls, 65);
        assert!(meter_values(&widget, true).is_empty());
    }

    fn get_request(path: &str) -> Request {
        Request::get(path)
            .header(header::HOST, "127.0.0.1:8735")
            .body(Body::empty())
            .unwrap()
    }

    pub(crate) fn post_request(path: &str, data: Value) -> Request {
        Request::post(path)
            .header(header::HOST, "localhost:8735")
            .header(header::ORIGIN, "http://localhost:8735")
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-Luma", "1")
            .body(Body::from(data.to_string()))
            .unwrap()
    }

    pub(crate) async fn json_response(router: &Router, req: Request) -> Value {
        let response = router.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn youtube_signin_requires_a_local_panel_and_a_live_challenge() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app);
        let post = || post_request("/api/youtube", json!({"source":"fake-profile"}));
        let mut no_origin = post();
        no_origin.headers_mut().remove(header::ORIGIN);
        let mut remote = post();
        remote
            .headers_mut()
            .insert(header::ORIGIN, "https://example.org".parse().unwrap());
        let mut unmarked = post();
        unmarked.headers_mut().remove("X-Luma");
        for req in [no_origin, remote, unmarked] {
            assert_eq!(
                router.clone().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(json_response(&router, post()).await["ok"], false);
    }

    #[tokio::test]
    async fn twitch_commands_require_the_instance_and_the_session_that_rendered_the_dock() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app);
        let dock = json_response(&router, get_request("/api/twitch")).await;
        let instance = dock["instance"].as_u64().unwrap();
        let session = dock["session_id"].as_u64().unwrap();
        let logout = |instance, session| {
            post_request(
                "/api/cmd",
                json!({"cmd":"tw_logout","instance":instance,"session_id":session}),
            )
        };
        let missing = post_request("/api/cmd", json!({"cmd":"tw_logout","session_id":session}));
        assert_eq!(json_response(&router, missing).await["ok"], false);
        let missing = post_request("/api/cmd", json!({"cmd":"tw_logout","instance":instance}));
        assert_eq!(json_response(&router, missing).await["ok"], false);
        assert_eq!(
            json_response(&router, logout(instance + 1, session)).await["ok"],
            false
        );
        assert_eq!(
            json_response(&router, logout(instance, session)).await["ok"],
            true
        );
        assert_eq!(
            json_response(&router, logout(instance, session)).await["ok"],
            false
        );
    }

    #[tokio::test]
    async fn donations_are_opt_in_with_isolated_credentials_and_preview() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let instance = app.inner.lock().instance;
        let router = router(app.clone());
        let post = |data| post_request("/api/donations", data);
        let mut rules = json!(crate::donations::Rules::default());
        assert_eq!(rules["donatex_tests"], false);
        let sample =
            json!({"id":"example","message":"!трек Song","amount":"100.00","currency":"RUB"});
        let preview =
            post(json!({"action":"preview","rules":rules,"instance":instance,"sample":sample}));
        assert_eq!(json_response(&router, preview).await["query"], "Song");
        assert!(!dir.path().join("donation-receipts.json").exists());
        assert_eq!(app.inner.lock().order_count(), 0);
        let secret = "local-test-credential-never-public-123";
        let stale = post(
            json!({"instance":instance^1,"action":"connect","provider":"local","token":secret}),
        );
        assert_eq!(json_response(&router, stale).await["ok"], false);
        let token =
            post(json!({"instance":instance,"action":"connect","provider":"local","token":secret}));
        assert_eq!(json_response(&router, token).await["ok"], true);
        let callback = post(
            json!({"action":"callback","state":"unknown","provider":"donationalerts","token":secret}),
        );
        assert_eq!(json_response(&router, callback).await["ok"], false);
        let incoming = || {
            let mut req = post_request("/api/donations/incoming", sample.clone());
            req.headers_mut().insert(
                header::AUTHORIZATION,
                format!("Bearer {secret}").parse().unwrap(),
            );
            req
        };
        assert_eq!(json_response(&router, incoming()).await["ok"], false);
        rules["enabled"] = json!(true);
        rules["donatex_tests"] = json!(true);
        let save = |rules: &Value| {
            post_request(
                "/api/settings",
                json!({"instance":instance,"donation_rules":rules}),
            )
        };
        assert_eq!(json_response(&router, save(&rules)).await["ok"], true);
        let mut bad = rules.clone();
        bad["ranges"][0]["max"] = json!("0");
        assert_eq!(json_response(&router, save(&bad)).await["ok"], false);
        assert_eq!(store::settings(dir.path())["donation_rules"], rules);
        let no_key = post_request("/api/donations/incoming", sample.clone());
        assert_eq!(json_response(&router, no_key).await["ok"], false);
        assert_eq!(json_response(&router, incoming()).await["accepted"], true);
        assert_eq!(json_response(&router, incoming()).await["duplicate"], true);
        for path in ["/api/state", "/api/donations", "/api/settings"] {
            let data = json_response(&router, get_request(path)).await;
            assert!(!data.to_string().contains(secret));
        }
    }

    #[tokio::test]
    async fn only_local_hosts_and_panel_writes_are_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app);
        let pause = || post_request("/api/cmd", json!({"cmd":"pause"}));
        let mut no_header = pause();
        no_header.headers_mut().remove("X-Luma");
        let mut remote = pause();
        remote
            .headers_mut()
            .insert(header::ORIGIN, "https://example.com".parse().unwrap());
        let mut rebinding = get_request("/api/state");
        rebinding
            .headers_mut()
            .insert(header::HOST, "evil.test:8735".parse().unwrap());
        let foreign_stream = |url| {
            let mut req = get_request(url);
            req.headers_mut()
                .insert(header::ORIGIN, "https://example.com".parse().unwrap());
            req
        };
        for req in [
            no_header,
            remote,
            rebinding,
            foreign_stream("/api/orders?updates=true"),
            foreign_stream("/api/updates"),
        ] {
            assert_eq!(
                router.clone().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
        }
        let mut legacy = pause();
        legacy.headers_mut().remove("X-Luma");
        legacy
            .headers_mut()
            .insert("X-CP-Player", "1".parse().unwrap());
        assert_eq!(json_response(&router, legacy).await["ok"], true);
        let mut local = pause();
        local.headers_mut().remove(header::ORIGIN);
        assert_eq!(json_response(&router, local).await["ok"], true);
    }

    #[tokio::test]
    async fn default_http_port_only_accepts_implicit_local_ports_on_port_80() {
        for port in [80, 8735] {
            let dir = tempfile::tempdir().unwrap();
            let (app, _) = App::new(dir.path());
            app.inner.lock().s["port"] = json!(port);
            let router = router(app);
            for host in ["localhost", "127.0.0.1", "localhost:81", "example.test"] {
                let mut req = post_request("/api/settings", json!({"normalize":false}));
                req.headers_mut()
                    .insert(header::HOST, host.parse().unwrap());
                req.headers_mut()
                    .insert(header::ORIGIN, format!("http://{host}").parse().unwrap());
                let expected = if port == 80 && matches!(host, "localhost" | "127.0.0.1") {
                    StatusCode::OK
                } else {
                    StatusCode::FORBIDDEN
                };
                assert_eq!(
                    router.clone().oneshot(req).await.unwrap().status(),
                    expected
                );
            }
        }
    }

    #[tokio::test]
    async fn the_desktop_has_one_independent_view_even_with_obs_off() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _rx) = App::new(dir.path());
        {
            let mut e = app.inner.lock();
            e.s["widget_mode"] = json!("off");
            e.s["widget_theme"] = json!("orbit");
            e.s["personal_overlay"] = json!({"theme":"deck","mode":"auto","locked":true});
            e.obs.views = json!({"1":{"x":[0,1,1],"y":[0,1,0]}});
            let pid = e.lib.active.clone();
            e.lib.add(&pid, vec![json!({"title":"one","url":"https://example.test/1"}),
                json!({"title":"two","url":"https://example.test/2","thumbnail":"https://i.ytimg.com/2"})]);
            e.command(&json!({"cmd":"pl_play","id":pid,"index":0}))
                .unwrap();
        }
        let router = router(app.clone());
        let obs = json_response(&router, get_request("/api/widget-state")).await;
        assert_eq!(obs["widget"], "off");
        assert_eq!(obs["widget_theme"], "orbit");
        assert!(obs["canvas"].is_object());
        let local = json_response(&router, get_request("/api/widget-state?desktop=true")).await;
        assert_eq!(local["widget_theme"], "deck");
        assert_eq!(local["widget"], "auto");
        assert_eq!(local["now"]["clip"], false);
        assert_eq!(local["now"]["eid"], obs["now"]["eid"]);
        assert_eq!(
            local["poster_cards"][0]["thumbnail"],
            "https://i.ytimg.com/2"
        );
        assert_eq!(local["orders_seq"], obs["orders_seq"]);
        assert!(local.get("canvas").is_none() && local.get("personal_overlay").is_none());
        let mut events = router
            .clone()
            .oneshot(get_request(
                "/api/orders?updates=true&desktop=true&stereo=true",
            ))
            .await
            .unwrap()
            .into_body()
            .into_data_stream();
        let next = async |stream: &mut axum::body::BodyDataStream| {
            let chunk = tokio::time::timeout(Duration::from_millis(400), stream.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let line = std::str::from_utf8(&chunk)
                .unwrap()
                .lines()
                .find_map(|s| s.strip_prefix("data: "))
                .unwrap();
            serde_json::from_str::<Value>(line).unwrap()
        };
        assert_eq!(next(&mut events).await, local);
        {
            let mut e = app.inner.lock();
            e.s["personal_overlay"]["theme"] = json!("cassette");
            e.events.state_changed();
        }
        let changed = next(&mut events).await;
        assert_eq!(changed["widget_theme"], "cassette");
        assert!(changed.get("poster_cards").is_none());
        app.inner.lock().events.desktop_closed.send_replace(());
        assert!(
            tokio::time::timeout(Duration::from_millis(100), events.next())
                .await
                .unwrap()
                .is_none()
        );
        let mut fresh = router
            .clone()
            .oneshot(get_request(
                "/api/orders?updates=true&desktop=true&stereo=true",
            ))
            .await
            .unwrap()
            .into_body()
            .into_data_stream();
        assert_eq!(next(&mut fresh).await, changed);
        assert_eq!(
            json_response(&router, get_request("/api/widget-state")).await,
            obs
        );
    }

    #[tokio::test]
    async fn track_changes_reach_both_streams_before_the_clock_refresh() {
        async fn read_event(body: &mut axum::body::BodyDataStream, kind: &str) -> Value {
            let chunk = tokio::time::timeout(Duration::from_millis(400), body.next())
                .await
                .expect("transition did not wake subscriber")
                .unwrap()
                .unwrap();
            let event = std::str::from_utf8(&chunk).unwrap();
            assert!(event.contains(&format!("event: {kind}")));
            let line = event
                .lines()
                .find_map(|s| s.strip_prefix("data: "))
                .unwrap();
            serde_json::from_str(line).unwrap()
        }
        let dir = tempfile::tempdir().unwrap();
        let (app, _rx) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let tracks = ["first", "second"]
            .map(|name| json!({"url":format!("https://example.test/{name}"),"title":name}))
            .to_vec();
        app.inner.lock().lib.add(&pid, tracks);
        let router = router(app.clone());
        let subscribe = |path| {
            let req = get_request(path);
            let router = router.clone();
            async move {
                let response = router.oneshot(req).await.unwrap();
                assert_eq!(
                    response.headers()[header::CONTENT_TYPE],
                    "text/event-stream"
                );
                response.into_body().into_data_stream()
            }
        };
        let mut panel = subscribe("/api/updates").await;
        let mut widget = subscribe("/api/orders?updates=true").await;
        assert!(read_event(&mut panel, "state").await["now"].is_null());
        assert!(read_event(&mut widget, "state").await["now"].is_null());
        let request = post_request("/api/settings", json!({"language":"en"}));
        assert_eq!(json_response(&router, request).await["ok"], true);
        let full = read_event(&mut panel, "state").await;
        assert_eq!(full["language"], "en");
        assert_eq!(full["lang"], "en");
        assert_eq!(read_event(&mut widget, "state").await["lang"], "en");
        // Back-to-back commands should coalesce to the latest state for a slow reader.
        for index in 0..2 {
            let req = post_request("/api/cmd", json!({"cmd":"pl_play","id":pid,"index":index}));
            assert_eq!(json_response(&router, req).await["ok"], true);
        }
        let full = read_event(&mut panel, "state").await;
        let lean = read_event(&mut widget, "state").await;
        assert_eq!(full["now"]["title"], "second");
        assert_eq!(lean["now"]["title"], "second");
        assert_eq!(lean["now"]["eid"], full["now"]["eid"]);
        let initial = json_response(&router, get_request("/api/widget-state")).await;
        assert_eq!(initial, lean);
        assert!(full["queue"].is_array());
        assert!(full["now"]["liked"].is_boolean());
        for key in [
            "queue",
            "personal_queue",
            "notices",
            "twitch",
            "added",
            "import_job",
        ] {
            assert!(lean.get(key).is_none());
        }
        assert!(lean["now"].get("liked").is_none());
        app.inner
            .lock()
            .events
            .send(json!({"id":4,"status":"received","title":"private"}));
        let polled = json_response(&router, get_request("/api/widget-state")).await;
        assert_eq!(polled["orders_seq"], 1);
        assert_eq!(polled["instance"], full["instance"]);
        let chunk = tokio::time::timeout(Duration::from_millis(350), widget.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let order = std::str::from_utf8(&chunk).unwrap();
        assert!(order.contains("received") && !order.contains("private"));
        let pause = post_request("/api/cmd", json!({"cmd":"pause","eid":full["now"]["eid"]}));
        assert_eq!(json_response(&router, pause).await["ok"], true);
        assert_eq!(read_event(&mut panel, "state").await["paused"], true);
        assert_eq!(read_event(&mut widget, "state").await["paused"], true);
    }

    #[tokio::test]
    async fn points_widget_waits_for_the_queued_song_and_skips_the_checking_card() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let poll = || get_request("/api/orders?after=0&poll=true");
        {
            let mut e = app.inner.lock();
            e.received("one", "Alex", "raw search");
            e.received("two", "Vic", "untrusted text");
        }
        assert_eq!(json_response(&router, poll()).await["events"], json!([]));
        let song = json!({"title":"Matched song","artist":"Musician","duration":180.0,
            "thumbnail":"https://i.ytimg.com/vi/abcdef12345/hqdefault.jpg",
            "url":"https://www.youtube.com/watch?v=abcdef12345"});
        {
            let mut e = app.inner.lock();
            e.commit_order("one".into(), "raw search".into(), Ok((song.clone(), None)));
            e.reject_order("two", "blocked");
        }
        let batch = json_response(&router, poll()).await;
        let events = batch["events"].as_array().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["status"], "accepted");
        assert_eq!(events[0]["user"], "Alex");
        for field in ["title", "artist", "thumbnail"] {
            assert_eq!(events[0][field], song[field]);
        }
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["queue"][0]["eid"], events[0]["id"]);
        assert_eq!(events[1]["status"], "rejected");
        assert!(events[1].get("title").is_none());
        let removed = events[0]["id"].clone();
        app.inner
            .lock()
            .command(&json!({"cmd":"remove","eid":removed}))
            .unwrap();
        let replay = json_response(&router, get_request("/api/orders?after=2&poll=true")).await;
        assert_eq!(
            replay["events"],
            json!([{"seq":3,"status":"removed","ids":[removed]}])
        );
        assert!(app.inner.lock().snapshot()["added"].is_null());
    }

    #[tokio::test]
    async fn twitch_cancellation_retracts_live_and_replayed_acceptances_once() {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = App::new(dir.path());
        let router = router(app.clone());
        let (first, last) = {
            let mut e = app.inner.lock();
            for oid in ["a", "b", "c"] {
                e.received(oid, "Listener", "private query");
                if oid != "c" {
                    let track = json!({"title":oid,"url":format!("https://www.youtube.com/watch?v={oid}bcdef12345"),"duration":120});
                    e.commit_order(oid.into(), "private query".into(), Ok((track, None)));
                }
            }
            let s = e.snapshot();
            let first = s["queue"][0]["eid"].clone();
            let last = s["queue"][1]["eid"].clone();
            e.command(&json!({"cmd":"play_now","eid":first})).unwrap();
            assert_eq!(e.snapshot()["now"]["eid"], first);
            e.external_status("a", false);
            assert_eq!(e.snapshot()["added"]["id"], last);
            e.external_status("b", false);
            e.external_status("b", false);
            e.external_status("c", false);
            assert!(e.snapshot()["added"].is_null());
            assert_eq!(e.order_count(), 0);
            assert_eq!(e.history()["items"].as_array().unwrap().len(), 3);
            assert!(e.pending_answers().is_empty());
            (first, last)
        };
        assert!(replies.try_recv().is_err());
        let replay = json_response(&router, get_request("/api/orders?after=0&poll=true")).await;
        let events = replay["events"].as_array().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0], json!({"seq":3,"status":"removed","ids":[first]}));
        assert_eq!(events[1], json!({"seq":4,"status":"removed","ids":[last]}));
        assert_eq!(events[2]["status"], "rejected");
        assert!(events[2].get("title").is_none());
    }

    #[tokio::test]
    async fn clearing_orders_retracts_only_confirmed_cards_in_one_event() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let (first, last) = {
            let mut e = app.inner.lock();
            for oid in ["a", "b", "c"] {
                e.received(oid, "Listener", "raw");
                let track = json!({"title":oid,"url":format!("https://www.youtube.com/watch?v={oid}bcdef12345"),"duration":120});
                e.commit_order(oid.into(), "raw".into(), Ok((track, None)));
            }
            let state = e.snapshot();
            let first = &state["queue"][0]["eid"];
            let last = &state["queue"][1]["eid"];
            let clear = json!({"cmd":"clear_orders","instance":state["instance"],"eids":[first,last,first]});
            assert_eq!(e.command(&clear).unwrap()["removed"], 2);
            assert_eq!(e.command(&clear).unwrap()["removed"], 0);
            assert_eq!(e.snapshot()["added"]["id"], state["queue"][2]["eid"]);
            (first.clone(), last.clone())
        };
        let replay = json_response(&router, get_request("/api/orders?after=3&poll=true")).await;
        assert_eq!(
            replay["events"],
            json!([{"seq":4,"status":"removed","ids":[first,last]}])
        );
        // A widget reconnecting from before the burst must never flash old cards.
        let all = json_response(&router, get_request("/api/orders?after=0&poll=true")).await;
        assert_eq!(all["events"].as_array().unwrap().len(), 2);
        assert_eq!(all["events"][0]["seq"], 3);
        assert_eq!(all["events"][1], replay["events"][0]);
    }

    #[tokio::test]
    async fn widget_stream_replays_in_order_and_only_exposes_accepted_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let identity = router
            .clone()
            .oneshot(get_request("/api/identity"))
            .await
            .unwrap();
        assert_eq!(to_bytes(identity.into_body(), 32).await.unwrap(), "Luma");
        let send = |id, status| {
            app.inner.lock().events.send(json!({
                "id":id, "status":status, "user":"listener", "title":"song",
                "oid":"sensitive", "reason":"sensitive", "url":"sensitive"
            }))
        };
        send(100, "received");
        let s = json_response(&router, get_request("/api/state")).await;
        let instance = s["instance"].as_u64().unwrap();
        assert_eq!(s["orders_seq"], 1);
        let res = router
            .clone()
            .oneshot(get_request("/api/orders"))
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
        let mut body = res.into_body().into_data_stream();
        send(101, "received");
        send(100, "accepted");
        send(101, "rejected");
        for (seq, id, status) in [
            (2, 101, "received"),
            (3, 100, "accepted"),
            (4, 101, "rejected"),
        ] {
            let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let event = std::str::from_utf8(&chunk).unwrap();
            assert!(event.contains(&format!("id: {instance}:{seq}")));
            assert!(!event.contains("sensitive"));
            let data: Value = serde_json::from_str(
                event
                    .lines()
                    .find_map(|line| line.strip_prefix("data: "))
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(data["id"], id);
            assert_eq!(data["status"], status);
            assert_eq!(data["title"].is_string(), status == "accepted");
        }
        let mut reconnect = get_request("/api/orders?after=0");
        reconnect
            .headers_mut()
            .insert("last-event-id", format!("{instance}:3").parse().unwrap());
        let res = router.clone().oneshot(reconnect).await.unwrap();
        let mut body = res.into_body().into_data_stream();
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            std::str::from_utf8(&chunk)
                .unwrap()
                .contains(&format!("id: {instance}:4"))
        );
        let old_instance = format!("/api/orders?poll=true&after=0&instance={}", instance ^ 1);
        assert_eq!(
            json_response(&router, get_request(&old_instance)).await["events"],
            json!([])
        );
        for id in 0..crate::twitch::MAX_ORDERS {
            send(id, "received");
            send(id, "accepted");
        }
        let poll = json_response(&router, get_request("/api/orders?poll=true&after=0")).await;
        let tail = poll["events"].as_array().unwrap();
        assert_eq!(tail.len(), 2 * crate::twitch::MAX_ORDERS);
        for (id, pair) in tail.as_chunks::<2>().0.iter().enumerate() {
            assert_eq!(pair[0]["id"], id);
            assert_eq!(pair[0]["status"], "received");
            assert_eq!(pair[1]["id"], id);
            assert_eq!(pair[1]["status"], "accepted");
        }
        let ack = || {
            post_request(
                "/api/widget-shown",
                json!({"instance":instance,"id":101,"status":"received"}),
            )
        };
        let mut invalid = ack();
        invalid.headers_mut().remove("X-Luma");
        assert_eq!(
            router.clone().oneshot(invalid).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            router.oneshot(ack()).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn search_selection_adds_server_metadata_without_another_lookup() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let server = Server::new(app.clone());
        let pid = app.inner.lock().lib.active.clone();
        let a = json!({"title":"First", "url":"https://www.youtube.com/watch?v=abcdefghijk", "duration":120});
        let b = json!({"title":"Second", "url":"https://www.youtube.com/watch?v=123456789ab", "duration":60});
        let response = server
            .search_results(server.import_settings(), vec![a.clone(), b.clone()])
            .0;
        assert_eq!(response["results"][0], a);
        assert!(response["search_id"].is_string());
        let add = |t: &Value| {
            let body = json!({"cmd":"pl_add","id":pid,"url":t["url"],"title":"Wrong", "duration":1,
                "instance":response["instance"],"search_id":response["search_id"]});
            // A cache hit needs no external process or network await.
            command(State(server.clone()), Json(body))
                .now_or_never()
                .unwrap()
                .unwrap()
                .0
        };
        assert_eq!(add(&a)["added"], 1);
        assert_eq!(add(&a)["added"], 0);
        app.inner.lock().s["blacklist"] = json!(["Second"]);
        assert_eq!(add(&b)["banned"], 1);
        assert_eq!(
            app.inner.lock().lib.get(&pid).unwrap().tracks.as_slice(),
            [a]
        );
    }

    #[tokio::test]
    async fn stale_search_adds_never_turn_into_new_catalogue_requests() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let server = Server::new(app.clone());
        let pid = app.inner.lock().lib.active.clone();
        let url = "https://www.youtube.com/watch?v=fixture0005";
        let result = server
            .search_results(
                server.import_settings(),
                vec![json!({"url":url,"title":"First"})],
            )
            .0;
        let send = |cmd, id: &Value| {
            let mut d = json!({"cmd":cmd,"instance":result["instance"],"search_id":id,"url":url});
            if cmd == "pl_add" {
                d["id"] = json!(pid);
            }
            command(State(server.clone()), Json(d))
                .now_or_never()
                .unwrap()
                .unwrap()
                .0
        };
        for cmd in ["q_add", "pl_add"] {
            assert_eq!(send(cmd, &json!("expired"))["ok"], false);
        }
        for route in ["http://127.0.0.1:8080", ""] {
            let mut e = app.inner.lock();
            e.s["music_proxy"] = json!(route);
            e.refresh_route();
        }
        for cmd in ["q_add", "pl_add"] {
            assert_eq!(send(cmd, &result["search_id"])["ok"], false);
        }
        let e = app.inner.lock();
        assert!(e.lib.get(&pid).unwrap().tracks.is_empty());
        assert_eq!(e.snapshot()["personal_queue"], json!([]));
    }

    #[tokio::test]
    async fn disabled_sources_are_rejected_before_search_or_extraction() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let server = Server::new(app.clone());
        let pid = app.inner.lock().lib.active.clone();
        let result = post_settings(
            State(server.clone()),
            Json(json!({"music_sites":["vk.com","soundcloud.com"]})),
        )
        .await
        .unwrap();
        assert_eq!(result.0["ok"], true);
        assert_eq!(
            server.import_settings()["music_sites"],
            json!(["soundcloud.com"])
        );
        for d in [
            json!({"cmd":"pl_search","q":"track"}),
            json!({"cmd":"pl_add","url":"https://vk.com/song"}),
            json!({"cmd":"q_add","url":"https://youtu.be/abcdefghijk"}),
            json!({"cmd":"q_add","url":"https://www.youtube.com/watch?v=abcdefghijk"}),
            json!({"cmd":"pl_add","url":"https://soundcloud.com.example.com/song"}),
        ] {
            let result = import(&server, &d, &pid).now_or_never().unwrap();
            assert_eq!(result.0["ok"], false);
        }
    }

    #[test]
    fn manual_add_uses_only_current_search_or_playlist_metadata() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = App::new(dir.path());
        let server = Server::new(app.clone());
        let song =
            json!({"title":"First", "url":"https://soundcloud.com/test/track", "duration":120});
        let pid = app.inner.lock().lib.active.clone();
        app.inner.lock().lib.add(&pid, vec![song.clone()]);
        let rev = app.inner.lock().lib.rev;
        let result = server
            .search_results(server.import_settings(), vec![song.clone()])
            .0;
        let mut search = json!({"cmd":"q_add","instance":result["instance"],"url":song["url"],
            "search_id":result["search_id"],"title":"Wrong","user":"viewer","duration":1,"oid":"o"});
        let mut saved =
            json!({"cmd":"q_add","id":pid,"instance":result["instance"],"url":song["url"]});
        let send = |body: &Value| {
            command(State(server.clone()), Json(body.clone()))
                .now_or_never()
                .unwrap()
                .unwrap()
                .0
        };
        assert_eq!(send(&search), json!({"ok":true}));
        assert_eq!(send(&saved), json!({"ok":true}));
        app.inner.lock().s["blacklist"] = json!(["First"]);
        assert_eq!(send(&saved)["ok"], false);
        assert_eq!(send(&search)["ok"], false);
        app.inner.lock().s["blacklist"] = json!([]);
        search["search_id"] = json!("expired");
        saved["url"] = json!("https://soundcloud.com/test/missing");
        assert_eq!(send(&search)["ok"], false);
        assert_eq!(send(&saved)["ok"], false);
        let e = app.inner.lock();
        let state = e.snapshot();
        assert_eq!(e.order_count(), 0);
        assert_eq!(state["rev"], rev);
        assert_eq!(state["queue"], json!([]));
        assert_eq!(state["personal_queue"].as_array().unwrap().len(), 2);
        for item in state["personal_queue"].as_array().unwrap() {
            assert_eq!(item["title"], "First");
            assert_eq!(item["duration"], 120.);
            assert_eq!(item["user"], "");
            assert_eq!(item["kind"], "manual");
            assert_eq!(item["refundable"], false);
        }
        assert!(state["added"].is_null() && replies.try_recv().is_err());
    }

    #[test]
    fn search_results_expire_and_require_the_same_url_and_route() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let server = Server::new(app);
        let settings = server.import_settings();
        let url = "https://www.youtube.com/watch?v=abcdefghijk";
        let track = json!({"title":"Track","url":url,"duration":120});
        let search = || {
            server
                .search_results(settings.clone(), vec![track.clone()])
                .0["search_id"]
                .clone()
        };
        let other = Server::new(server.app.clone());
        let id = search();
        assert!(other.selected_track(&id, url, &settings).is_none());
        assert!(
            server
                .selected_track(&id, &format!("{url}&list=123"), &settings)
                .is_none()
        );
        let mut changed = settings.clone();
        changed["music_proxy"] = json!("http://127.0.0.1:8000");
        assert!(server.selected_track(&id, url, &changed).is_none());
        server.searches.lock()[0].created -= SEARCH_TTL;
        assert!(server.selected_track(&id, url, &settings).is_none());
        let second = search();
        for _ in 0..MAX_SEARCHES {
            search();
        }
        assert_eq!(server.searches.lock().len(), MAX_SEARCHES);
        assert!(server.selected_track(&second, url, &settings).is_none());
    }

    #[tokio::test]
    async fn wrapped_accepts_full_size_canvas_only_for_the_selected_session() {
        let dir = tempfile::tempdir().unwrap();
        store::write_json(
            &dir.path().join("airtime.json"),
            &json!([{
                "id":"stream","ticket":1,"started":10,"last_seen":20,"ended":20,"tracks":[]
            }]),
        )
        .unwrap();
        let (app, _) = App::new(dir.path());
        let instance = app.inner.lock().instance;
        let router = router(app);
        // Exercise the HTTP body limit and PNG envelope without decoding a bitmap.
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x048\0\0\x05F".to_vec();
        bytes.resize(2_200_000, 0);
        bytes.extend_from_slice(b"IEND\xaeB\x60\x82");
        let upload = |id: &str| {
            let mut req = post_request(
                &format!("/api/wrapped?instance={instance}&session={id}"),
                Value::Null,
            );
            req.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("image/png"),
            );
            *req.body_mut() = Body::from(bytes.clone());
            req
        };
        assert_eq!(json_response(&router, upload("expired")).await["ok"], false);
        assert!(!dir.path().join("Wrapped").exists());
        let saved = json_response(&router, upload("stream")).await;
        assert_eq!(saved["ok"], true);
        assert_eq!(
            std::fs::read(saved["path"].as_str().unwrap()).unwrap(),
            bytes
        );
    }

    #[tokio::test]
    async fn shuffle_leaves_checkpoints_alone_and_persists_every_completed_row() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let rows: Vec<_> = (0..8)
            .map(|i| {
                let key = i / 4;
                let artist = if key == 0 { "A" } else { "B" };
                json!({
                    "row_id": format!("row{i}"),
                    "url": format!("https://example.test/{key}"),
                    "title": format!("Song {key}"),
                    "artist": artist
                })
            })
            .collect();
        let (instance, active) = {
            let mut e = app.inner.lock();
            e.lib.save_broadcast("target", "Test", rows.clone());
            e.lib.import_list("target").unwrap().import =
                Some(std::sync::Arc::new(json!({"pending":[1]})));
            (e.instance, e.lib.active.clone())
        };
        let request = |instance| {
            post_request(
                "/api/cmd",
                json!({"cmd":"pl_shuffle","instance":instance,"id":"target"}),
            )
        };
        assert_eq!(json_response(&router, request(instance)).await["ok"], false);
        {
            let mut e = app.inner.lock();
            let p = e.lib.import_list("target").unwrap();
            assert_eq!(p.tracks.as_slice(), rows);
            assert!(p.import.take().is_some());
        }
        assert_eq!(
            json_response(&router, request(instance.wrapping_add(1))).await["ok"],
            false
        );
        assert_eq!(json_response(&router, request(instance)).await["ok"], true);
        let disk = store::Library::load(dir.path());
        assert_eq!(disk.active, active);
        let p = disk.get("target").unwrap();
        assert_eq!(p.pos, 0);
        assert!(
            p.tracks
                .windows(2)
                .all(|pair| pair[0]["artist"] != pair[1]["artist"])
        );
        let mut saved = p.tracks.to_vec();
        saved.sort_by(|a, b| text(&a["row_id"]).cmp(text(&b["row_id"])));
        assert_eq!(saved, rows);
    }

    #[tokio::test]
    async fn stale_album_click_cannot_select_an_imported_copy_of_a_removed_row() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let url = "https://soundcloud.com/test/shared";
        let pid = "album";
        let (instance, initial) = {
            let mut e = app.inner.lock();
            e.lib.save_broadcast(
                pid,
                "Album",
                vec![
                    json!({"title":"Original","url":url}),
                    json!({"title":"Other","url":"https://soundcloud.com/test/other"}),
                    json!({"title":"Imported","url":url,"row_id":"copy"}),
                    json!({"title":"Next","url":"https://soundcloud.com/test/next"}),
                ],
            );
            e.enqueue_manual(json!({"title":"Mine","url":"https://soundcloud.com/test/mine"}));
            (e.instance, e.snapshot())
        };
        let request = |cmd, row: Value| {
            post_request(
                "/api/cmd",
                json!({
                    "cmd":cmd,"instance":instance,"id":pid,"url":url,"row_id":row
                }),
            )
        };
        // A second dock removes the ordinary occurrence while the menu is open.
        assert_eq!(
            json_response(&router, request("pl_remove", Value::Null)).await["ok"],
            true
        );
        let add = json_response(&router, request("q_add", Value::Null)).await;
        let play = json_response(&router, request("pl_play", Value::Null)).await;
        assert_eq!((&add["ok"], &play["ok"]), (&json!(false), &json!(false)));
        let state = json_response(&router, get_request("/api/state")).await;
        for key in ["active", "personal_queue", "now"] {
            assert_eq!(state[key], initial[key], "{key}");
        }
        // A fresh click on the visible imported row still selects its own context.
        assert_eq!(
            json_response(&router, request("pl_play", json!("copy"))).await["ok"],
            true
        );
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["now"]["title"], "Imported");
        assert_eq!(state["upcoming"][0]["title"], "Next");
        assert_eq!(state["personal_queue"][0]["deferred"], true);
    }

    #[tokio::test]
    async fn album_row_command_publishes_the_real_successor_and_keeps_the_old_queue() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let (pid, instance) = {
            let mut e = app.inner.lock();
            let pid = e.lib.create("Album", false, "");
            e.lib.add(&pid, (0..4).map(|i|json!({
                "url":format!("https://example.invalid/{i}"),"title":format!("Track {i}"),"duration":120
            })).collect());
            e.enqueue_manual(json!({"url":"https://example.invalid/old","title":"Old"}));
            e.s["crossfade_seconds"] = json!(5);
            (pid, e.instance)
        };
        let request = post_request(
            "/api/cmd",
            json!({"cmd":"pl_play","id":pid,"instance":instance,
            "url":"https://example.invalid/2"}),
        );
        assert_eq!(json_response(&router, request).await["ok"], true);
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["now"]["title"], "Track 2");
        assert_eq!(state["active_transition"]["title_in"], "Track 3");
        assert_eq!(state["active_transition"]["playlist_in"], pid);
        assert_eq!(state["personal_queue"][0]["deferred"], true);
        let restore = post_request(
            "/api/cmd",
            json!({"cmd":"play_now","instance":instance,
            "eid":state["personal_queue"][0]["eid"]}),
        );
        assert_eq!(json_response(&router, restore).await["ok"], true);
        assert_eq!(
            json_response(&router, get_request("/api/state")).await["now"]["title"],
            "Old"
        );
    }

    #[tokio::test]
    async fn a_saved_mix_click_stays_local_if_the_other_scan_finishes_before_the_click() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let cache = app.inner.lock().cache.clone();
        let mut slots = Vec::new();
        for _ in 0..*crate::media::ANALYSIS_SLOTS {
            slots.push(cache.analysis_slot().await);
        }
        let rows: Vec<_> = (0..4).map(|i|json!({
            "url":format!("http://127.0.0.1:0/{i}.wav"),"title":format!("Song {i}"),"duration":120
        })).collect();
        let (pid, other, instance) = {
            let mut e = app.inner.lock();
            e.s["music_sites"] = json!(["127.0.0.1"]);
            let pid = e.lib.active.clone();
            e.lib.add(&pid, rows.clone());
            let archive = e.lib.create("Archive", false, "");
            let mut ready = vec![rows[0].clone(), rows[2].clone()];
            for track in &mut ready {
                track["mix_bpm"] = json!(120);
                track["mix_intro"] = json!(0);
            }
            e.lib.add(&archive, ready);
            let other = e.lib.create("Busy", false, "");
            e.lib.add(
                &other,
                vec![
                    json!({"url":"http://127.0.0.1:0/x.wav"}),
                    json!({"url":"http://127.0.0.1:0/y.wav"}),
                ],
            );
            (pid, other, e.instance)
        };
        let request = |body| post_request("/api/cmd", body);
        let busy = json_response(
            &router,
            request(
                json!({"cmd":"harmonic_start","pid":other,"instance":instance,"scan_links":true}),
            ),
        )
        .await;
        assert_eq!(busy["state"], "running");
        let plan = |n| {
            request(
                json!({"cmd":"harmonic_plan","pid":pid,"scope":format!("{n}"),"instance":instance,"scan_links":true}),
            )
        };
        assert_eq!(
            json_response(&router, plan(2)).await["can_mix_saved"],
            false
        );
        let estimate = json_response(&router, plan(3)).await;
        assert_eq!(estimate["can_mix_saved"], true);
        assert_eq!(estimate["saved_only"], true);
        assert_eq!(estimate["new_scans"], 0);
        let stop = request(json!({"cmd":"harmonic_cancel","instance":instance,"job":busy["job"]}));
        assert_eq!(json_response(&router, stop).await["state"], "cancelled");
        assert_eq!(json_response(&router, plan(3)).await["new_scans"], 1);
        let start = request(json!({"cmd":"harmonic_start","pid":pid,"instance":instance,
            "scope":"3","expected_total":3,"saved_only":true,"scan_links":true}));
        assert_eq!(json_response(&router, start).await["state"], "done");
        let status = json_response(&router, get_request("/api/harmonic")).await;
        assert_eq!(status["job"], busy["job"]);
        assert_eq!(status["state"], "cancelled");
        let library = json_response(&router, get_request("/api/library")).await;
        let tracks = &library["lists"][0]["tracks"];
        assert_eq!(tracks[1]["url"], rows[2]["url"]);
        assert_eq!(tracks[2]["url"], rows[1]["url"]);
        assert_eq!(tracks[3], rows[3]);
        let restore = request(json!({"cmd":"harmonic_off","pid":pid,"instance":instance}));
        assert_eq!(json_response(&router, restore).await["ok"], true);
        let saved = store::Library::load(dir.path());
        let original = &saved.get(&pid).unwrap().tracks;
        assert!(
            original
                .iter()
                .zip(&rows)
                .all(|(a, b)| a["url"] == b["url"])
        );
        assert_eq!(json_response(&router, plan(3)).await["new_scans"], 1);
    }

    #[tokio::test]
    async fn smart_mix_switch_uses_the_same_playlist_and_rejects_stale_edits() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let (pid, instance) = {
            let mut e = app.inner.lock();
            let pid = e.lib.active.clone();
            let tracks = [120, 81, 120]
                .into_iter()
                .enumerate()
                .map(|(i, bpm)| {
                    json!({"url":format!("https://test.invalid/{i}"), "title":i,
                    "mix_bpm":bpm,"mix_intro":0.0,"mix_outro":0.0})
                })
                .collect();
            e.lib.add(&pid, tracks);
            (pid, e.instance)
        };
        let command = |cmd, instance| {
            post_request(
                "/api/cmd",
                json!({"cmd":cmd,"instance":instance,"pid":pid,"id":pid,"from":1,"to":0}),
            )
        };
        let start = json_response(&router, command("harmonic_start", instance)).await;
        assert_eq!(start["state"], "running");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while app.inner.lock().harmonic_status()["state"] == "running" {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let library = json_response(&router, get_request("/api/library")).await;
        assert_eq!(library["lists"].as_array().unwrap().len(), 1);
        assert_eq!(library["lists"][0]["id"], pid);
        assert_eq!(library["lists"][0]["smart_mix"], true);
        assert_eq!(library["lists"][0]["tracks"][1]["title"], 2);
        assert_eq!(
            json_response(&router, get_request("/api/state")).await["smart_mix"],
            true
        );
        for cmd in ["pl_move", "pl_shuffle", "harmonic_start"] {
            assert_eq!(
                json_response(&router, command(cmd, instance)).await["ok"],
                false
            );
        }
        let stale = command("harmonic_off", instance.wrapping_add(1));
        assert_eq!(json_response(&router, stale).await["error"], restarted());
        assert!(app.inner.lock().lib.get(&pid).unwrap().smart_mix());
        assert_eq!(
            json_response(&router, command("harmonic_off", instance)).await["ok"],
            true
        );
        assert_eq!(
            json_response(&router, get_request("/api/state")).await["smart_mix"],
            false
        );
        let saved = store::Library::load(dir.path());
        let list = saved.get(&pid).unwrap();
        assert!(!list.smart_mix());
        assert_eq!(list.tracks[1]["title"], 1);
    }

    #[tokio::test]
    async fn history_moderation_uses_recorded_identity_and_canonical_track() {
        let dir = tempfile::tempdir().unwrap();
        let song = json!({"id":7,"status":"played","url":"https://youtu.be/0123456789a",
            "user":"Alice","requester_id":"viewer42","title":"Test"});
        store::write_json(&dir.path().join("history.json"), &json!([song])).unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let instance = app.inner.lock().instance;
        let command = |cmd, key: Value| {
            post_request(
                "/api/cmd",
                json!({
                    "instance":instance,"cmd":cmd,"hid":7,"name":"Other","minutes":10,"key":key
                }),
            )
        };
        let stale = post_request(
            "/api/cmd",
            json!({"cmd":"user_ban","instance":instance.wrapping_add(1),"hid":7,"minutes":0}),
        );
        assert_eq!(json_response(&router, stale).await["error"], restarted());
        let result = json_response(&router, command("user_ban", Value::Null)).await;
        assert_eq!(result["ok"], true);
        let ban = &result["bans"][0];
        assert_eq!(ban["name"], "Alice");
        assert_eq!(ban["source"], "Twitch");
        assert!(ban.get("uid").is_none());
        assert!(ban["until"].as_u64().unwrap() > 0);
        let cleared = json_response(&router, command("user_unban", ban["key"].clone())).await;
        assert_eq!(cleared["bans"], json!([]));
        let alias = "https://www.youtube.com/watch?v=0123456789a";
        app.inner.lock().s["blacklist"] = json!([alias]);
        for (cmd, expected) in [("bl_add", json!([alias])), ("bl_remove", json!([]))] {
            assert_eq!(
                json_response(&router, command(cmd, Value::Null)).await["ok"],
                true
            );
            assert_eq!(app.inner.lock().s["blacklist"], expected);
        }
        let short = "youtu.be/0123456789a";
        let other = "https://example.test/other";
        app.inner.lock().s["blacklist"] = json!([alias, "AC/DC", other]);
        let manual = post_request("/api/cmd", json!({"cmd":"bl_add","entry":short}));
        assert_eq!(json_response(&router, manual).await["ok"], true);
        assert_eq!(
            app.inner.lock().s["blacklist"],
            json!([alias, "AC/DC", other])
        );
        // Existing settings may contain both spellings and cached titles.
        {
            let mut e = app.inner.lock();
            e.s["blacklist"] = json!([alias, short, "AC/DC", other]);
            e.s["blacklist_titles"] = json!({alias:"A", short:"B", other:"C"});
            assert_eq!(e.history()["items"][0]["blocked"], true);
        }
        let remove = command("bl_remove", Value::Null);
        assert_eq!(json_response(&router, remove).await["ok"], true);
        {
            let e = app.inner.lock();
            assert_eq!(e.s["blacklist"], json!(["AC/DC", other]));
            assert_eq!(e.s["blacklist_titles"], json!({other:"C"}));
            assert_eq!(e.history()["items"][0]["blocked"], false);
        }
        let ledger = json_response(&router, command("airtime", Value::Null)).await;
        assert_eq!(ledger["ok"], true);
        assert_eq!(ledger["sessions"], json!([]));
        let analysis = json_response(&router, get_request("/api/harmonic")).await;
        assert_eq!(analysis["state"], "idle");
        assert!(save_wrapped(dir.path().into(), b"not an image").is_err());
        assert!(!dir.path().join("Wrapped").exists());
    }

    #[tokio::test]
    async fn repeated_current_like_does_not_remove_the_song() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let song = "https://example.test/song";
        let pid = {
            let mut e = app.inner.lock();
            let target = e.lib.active.clone();
            let source = e.lib.create("Import", true, "https://example.test/list");
            e.lib.add(&source, vec![json!({"url":song})]);
            e.command(&json!({"cmd":"pl_play","id":source,"url":song}))
                .unwrap();
            target
        };
        let router = router(app.clone());
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["now"]["liked"], false);
        let like = || {
            post_request(
                "/api/cmd",
                json!({
                    "cmd":"like", "instance":state["instance"], "eid":state["now"]["eid"],
                    "library_rev":state["rev"]
                }),
            )
        };
        assert!(json_response(&router, like()).await["added"].is_string());
        assert_eq!(json_response(&router, like()).await["ok"], false);
        assert_eq!(app.inner.lock().lib.find(&pid, song), Some(0));
    }

    #[tokio::test]
    async fn stale_panels_cannot_delete_save_or_toggle_history_likes() {
        let dir = tempfile::tempdir().unwrap();
        let song =
            json!({"id":1, "status":"played", "url":"https://example.test/song", "title":"Test"});
        store::write_json(&dir.path().join("history.json"), &json!([song])).unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.create("Test", true, "");
        let router = router(app.clone());
        let history = json_response(&router, get_request("/api/history")).await;
        let current = app.inner.lock().instance;
        let stale = current.wrapping_add(1);
        assert_eq!(history["instance"], current);
        assert_eq!(history["library_rev"], app.inner.lock().lib.rev);
        let library = json_response(&router, get_request("/api/library")).await;
        assert_eq!(library["instance"], current);
        assert_eq!(
            json_response(&router, get_request("/api/settings")).await["instance"],
            current
        );
        let like = |instance| {
            post_request(
                "/api/cmd",
                json!({
                    "cmd":"hist_like", "hid":1, "library_rev":history["library_rev"], "instance":instance
                }),
            )
        };
        for req in [
            post_request(
                "/api/settings",
                json!({"instance":stale,"orders_first":false}),
            ),
            post_request(
                "/api/cmd",
                json!({"cmd":"pl_delete","instance":stale,"id":pid}),
            ),
            post_request(
                "/api/cmd",
                json!({"cmd":"pl_play","instance":stale,"id":pid}),
            ),
            post_request(
                "/api/cmd",
                json!({"cmd":"pl_move","instance":stale,"id":pid}),
            ),
            post_request("/api/cmd", json!({"cmd":"q_add","instance":stale,"id":pid})),
            post_request("/api/cmd", json!({"cmd":"q_add","id":pid})),
            like(stale),
        ] {
            assert_eq!(json_response(&router, req).await["error"], restarted());
        }
        assert_eq!(app.inner.lock().s["orders_first"], true);
        assert_eq!(json_response(&router, like(current)).await["added"], "Test");
        assert_eq!(json_response(&router, like(current)).await["ok"], false);
        assert_eq!(app.inner.lock().lib.get(&pid).unwrap().tracks.len(), 1);
    }

    #[tokio::test]
    async fn collection_import_publishes_one_revision() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let source = "https://example.test/list";
        for (index, title) in ["First", "Second"].into_iter().enumerate() {
            let before = app.inner.lock().lib.rev;
            let song = json!({"url":"https://example.test/song","title":title,"duration":60});
            let settings = Server::route(&app.inner.lock());
            let reply = apply_listing(
                &app,
                &pid,
                source,
                settings,
                (title.into(), vec![song.clone(), song.clone()], true, false),
            );
            assert_eq!(reply.0["ok"], true);
            assert_eq!(reply.0["added"], 1);
            assert_eq!(app.inner.lock().lib.rev, before + 1);
            let saved = store::Library::load(dir.path());
            assert_eq!(saved.active, pid);
            assert_eq!(saved.lists.len(), index + 1);
            let list = saved.get(text(&reply.0["pid"])).unwrap();
            assert_eq!(list.id == pid, index == 0);
            assert_eq!(list.name, title);
            assert_eq!(list.source, source);
            assert_eq!(list.tracks.as_slice(), [song]);
            assert_eq!(saved.get(&pid).unwrap().name, "First");
        }
    }

    #[tokio::test]
    async fn collection_import_retries_the_populated_list_after_a_failed_write() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let own = json!({"url":"https://example.test/own","duration":60});
        app.inner.lock().lib.add(&pid, vec![own]);
        let before = app.inner.lock().lib.rev;
        let path = dir.path().join("playlists.json");
        let backup = dir.path().join("original.json");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        let song = json!({"url":"https://example.test/new","duration":60});
        let settings = Server::route(&app.inner.lock());
        let reply = apply_listing(
            &app,
            &pid,
            "https://example.test/list",
            settings,
            ("Mix".into(), vec![song.clone()], true, false),
        );
        assert_eq!(reply.0["ok"], false);
        {
            let e = app.inner.lock();
            assert!(e.lib.can_retry());
            assert_eq!(e.lib.rev, before + 1);
            assert_eq!(
                e.lib.lists[1].tracks.as_slice(),
                std::slice::from_ref(&song)
            );
        }
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&backup, &path).unwrap();
        assert_eq!(store::Library::load(dir.path()).lists.len(), 1);
        app.inner.lock().lib.retry_save();
        let saved = store::Library::load(dir.path());
        assert_eq!(saved.lists.len(), 2);
        assert_eq!(saved.lists[1].tracks.as_slice(), [song]);
    }

    #[tokio::test]
    async fn empty_import_does_not_convert_a_personal_list_or_create_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        app.inner.lock().s["blacklist"] = json!(["blocked"]);
        for with_track in [false, true] {
            if with_track {
                app.inner
                    .lock()
                    .lib
                    .add(&pid, vec![json!({"url":"https://example.test/1"})]);
            }
            let before = app.inner.lock().lib.rev;
            for tracks in [
                vec![],
                vec![json!({"title":"blocked","url":"https://example.test/2"})],
            ] {
                let count = tracks.len();
                let settings = Server::route(&app.inner.lock());
                let reply = apply_listing(
                    &app,
                    &pid,
                    "https://example.test/list",
                    settings,
                    ("remote".into(), tracks, true, true),
                );
                assert_eq!(reply.0["added"], 0);
                assert_eq!(reply.0["banned"], count);
                assert_eq!(reply.0["truncated"], true);
                let e = app.inner.lock();
                assert_eq!(e.lib.rev, before);
                assert_eq!(e.lib.lists.len(), 1);
                assert_eq!(e.lib.like_target().unwrap().id, pid);
            }
        }
        let router = router(app.clone());
        let create = post_request("/api/cmd", json!({"cmd":"pl_create","name":"B"}));
        let reply = json_response(&router, create).await;
        assert_eq!(reply["pid"], app.inner.lock().lib.active);
        let gone = post_request("/api/cmd", json!({"cmd":"pl_select","id":"missing"}));
        assert_eq!(json_response(&router, gone).await["ok"], false);
        assert_eq!(reply["pid"], app.inner.lock().lib.active);
    }

    #[tokio::test]
    async fn obs_pages_are_byte_identical_and_widget_receives_state() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        for (path, html) in [
            ("/panel", &include_bytes!("../web/panel.html")[..]),
            ("/widget", &include_bytes!("../web/widget.html")[..]),
            (
                "/widget-themes.css",
                &include_bytes!("../web/widget-themes.css")[..],
            ),
            (
                "/widget-ornaments.png",
                &include_bytes!("../web/designs/ornaments.png")[..],
            ),
        ] {
            let res = router.clone().oneshot(get_request(path)).await.unwrap();
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
            assert_eq!(to_bytes(res.into_body(), 1024 * 1024).await.unwrap(), html);
        }
        for (path, markers) in [
            (
                "/widget-themes.js",
                [
                    "function widgetFace(",
                    "function mountDesign(",
                    "nocturneMotion(",
                ],
            ),
            (
                "/widget-designs.css",
                [".jelly.clip", ".pulse[data-material", ".relic.clip"],
            ),
        ] {
            let res = router.clone().oneshot(get_request(path)).await.unwrap();
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
            let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
            let source = std::str::from_utf8(&bytes).unwrap();
            for marker in markers {
                assert!(source.contains(marker), "missing {marker} in {path}");
            }
            assert!(!source.contains("afterglow.webp"));
        }
        let missing = post_request("/api/cmd", json!({"cmd":"play_now","eid":999}));
        assert_eq!(json_response(&router, missing).await["ok"], false);
        let eid = {
            let mut e = app.inner.lock();
            e.enqueue_manual(json!({"title":"Test","url":"https://example.test/a"}));
            e.snapshot()["personal_queue"][0]["eid"].clone()
        };
        for cmd in [
            json!({"cmd":"widget","mode":"clip"}),
            json!({"cmd":"widget_expand","value":70}),
            json!({"cmd":"volume","which":"self","value":0.3}),
            json!({"cmd":"seek","t":1}),
            json!({"cmd":"play_now","eid":eid}),
        ] {
            assert_eq!(
                json_response(&router, post_request("/api/cmd", cmd)).await["ok"],
                true
            );
        }
        let s = json_response(&router, get_request("/api/state")).await;
        assert_eq!(s["now"]["eid"], eid);
        assert_eq!(s["widget"], "clip");
        assert_eq!(s["expand"], 60);
        assert_eq!(s["volume_self"], 0.3);
        assert_eq!(s["twitch"]["client_id"], false);
        assert_eq!(
            json_response(&router, get_request("/api/levels")).await,
            json!([])
        );
        assert_eq!(
            router
                .oneshot(get_request("/clip?eid=9&t=10.4"))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn playlist_write_errors_are_visible_and_retry_does_not_repeat_the_action() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let path = dir.path().join("playlists.json");
        let backup = dir.path().join("original.json");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();

        let command = |cmd| post_request("/api/cmd", cmd);
        let create = command(json!({"cmd":"pl_create","name":"Тест"}));
        let reply = json_response(&router, create).await;
        assert_eq!(reply["ok"], false);
        assert!(text(&reply["error"]).contains("playlists.json"));
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["library_error"], reply["error"]);
        assert_eq!(state["library_retry"], true);
        let save = || command(json!({"cmd":"pl_save"}));
        assert_eq!(json_response(&router, save()).await["ok"], false);

        let pid = app.inner.lock().lib.active.clone();
        let url = "https://example.test/music?track=101";
        let tracks = vec![json!({"url":url,"title":"Черновик","duration":180})];
        let settings = Server::route(&app.inner.lock());
        let result = apply_listing(&app, &pid, url, settings, ("".into(), tracks, false, false));
        assert_eq!(result.0["ok"], false);
        assert!(text(&result.0["error"]).contains("playlists.json"));

        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&backup, &path).unwrap();
        assert_eq!(store::Library::load(dir.path()).lists.len(), 1);
        assert_eq!(json_response(&router, save()).await["ok"], true);
        let state = json_response(&router, get_request("/api/state")).await;
        assert!(state["library_error"].is_null());
        assert_eq!(state["library_retry"], false);
        let saved = store::Library::load(dir.path());
        assert_eq!(saved.lists.len(), 2);
        assert_eq!(saved.get(&pid).unwrap().tracks.len(), 1);

        // A later failure in the background metadata updater must also be visible.
        let next = "https://example.test/music?track=102";
        app.inner.lock().lib.add(&pid, vec![json!({"url":next})]);
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        let row = (1, next.into(), json!({"title":"Трек"}));
        save_metadata(&app.inner, &pid, stream::iter([row])).await;
        let state = json_response(&router, get_request("/api/state")).await;
        assert_eq!(state["library_retry"], true);
        std::fs::remove_dir(&path).unwrap();
        assert_eq!(json_response(&router, save()).await["ok"], true);
        assert_eq!(
            store::Library::load(dir.path()).get(&pid).unwrap().tracks[1]["title"],
            "Трек"
        );
    }

    #[tokio::test]
    #[ignore = "Uses real FFmpeg and loopback HTTP"]
    async fn direct_import_and_duration_fill_preserve_the_file_url() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = {
            let mut e = app.inner.lock();
            e.s["music_sites"] = json!(["127.0.0.1"]);
            e.lib.create("Список", true, "")
        };
        let path = dir.path().join("music.wav");
        let out = music::command("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440",
                "-t",
                "1",
            ])
            .arg(&path)
            .output()
            .await
            .unwrap();
        assert!(out.status.success());
        let data = std::fs::read(path).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/some-track.wav?key=one",
            listener.local_addr().unwrap()
        );
        let route = Router::new().route("/some-track.wav", get(move || async move { data }));
        let server = tokio::spawn(async move { axum::serve(listener, route).await.unwrap() });

        let instance = app.inner.lock().instance;
        let queued = command(
            State(Server::new(app.clone())),
            Json(json!({"cmd":"q_add","instance":instance,"url":url})),
        );
        tokio::pin!(queued);
        assert!(futures_util::poll!(&mut queued).is_pending());
        {
            let mut e = app.inner.lock();
            let album = e.lib.create("Album", false, "");
            e.lib.add(
                &album,
                vec![json!({"url":"https://example.com/A","title":"A"})],
            );
            e.command(&json!({"cmd":"pl_play","id":album,"index":0}));
        }
        assert_eq!(queued.await.unwrap().0, json!({"ok":true}));
        let state = app.inner.lock().snapshot();
        assert_eq!(state["personal_queue"][0]["title"], "some track.wav");
        assert_eq!(state["personal_queue"][0]["deferred"], true);
        let result = import(
            &Server::new(app.clone()),
            &json!({"cmd":"pl_add","url":url}),
            &pid,
        )
        .await
        .0;
        assert_eq!(result["added"], 1, "{result}");
        assert_eq!(result["filling"], 0);
        let other = url.replace("key=one", "key=two");
        {
            let mut e = app.inner.lock();
            let entry = &e.lib.get(&pid).unwrap().tracks[0];
            assert_eq!(entry["url"], url);
            assert_eq!(entry["title"], "some track.wav");
            assert_eq!(entry["duration"], 1.);
            assert_eq!(e.lib.add(&pid, vec![json!({"url":other,"duration":0})]), 1);
        }
        // A slow file can finish after the user switches away and back.
        // Neither the queue nor a missing-duration fill may accept that result.
        let cycle_route = || {
            let mut e = app.inner.lock();
            for route in ["http://127.0.0.1:8080", ""] {
                e.s["music_proxy"] = json!(route);
                e.refresh_route();
            }
        };
        let stale = command(
            State(Server::new(app.clone())),
            Json(json!({"cmd":"q_add","instance":instance,"url":other})),
        );
        tokio::pin!(stale);
        assert!(futures_util::poll!(&mut stale).is_pending());
        cycle_route();
        let queued = stale.await.unwrap().0["ok"] == true;
        let pending = fill_one(&app, &pid, (1, other.clone()));
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        cycle_route();
        let filled = pending.await.is_some();
        assert_eq!((queued, filled), (false, false));
        assert_eq!(
            app.inner.lock().snapshot()["personal_queue"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        fill(app.clone(), pid.clone(), vec![(1, other.clone())]).await;
        let e = app.inner.lock();
        let entry = &e.lib.get(&pid).unwrap().tracks[1];
        assert_eq!(entry["url"], other);
        assert_eq!(entry["duration"], 1.);
        server.abort();
    }

    #[tokio::test]
    async fn slow_import_does_not_hide_ready_metadata_until_the_next_lookup() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let url = "https://example.test/slow";
        app.inner.lock().lib.add(&pid, vec![json!({"url":url})]);
        let rows = stream::iter([(0, url.into(), json!({"duration":12}))]).chain(stream::pending());
        assert!(
            save_metadata(&app.inner, &pid, rows)
                .now_or_never()
                .is_none()
        );
        app.inner.lock().lib.flush_on_exit().unwrap();
        let saved = store::Library::load(dir.path());
        assert_eq!(saved.get(&pid).unwrap().tracks[0]["duration"], 12);
    }

    #[tokio::test]
    async fn large_import_coalesces_writes_and_saves_the_last_partial_batch() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let urls: Vec<_> = (0..1000)
            .map(|i| format!("https://example.test/music?track={i}"))
            .collect();
        let tracks = urls
            .iter()
            .map(|url| json!({"url":url,"duration":0}))
            .collect();
        assert_eq!(app.inner.lock().lib.add(&pid, tracks), urls.len());
        let before = app.inner.lock().lib.rev;
        let rows = urls.into_iter().enumerate().map(|(i, url)| {
            if i == METADATA_BATCH {
                // Earlier results are visible before the shared timer or final flush.
                let saved = store::Library::load(dir.path());
                assert_eq!(saved.get(&pid).unwrap().tracks[0]["duration"], 0);
                assert_eq!(
                    app.inner.lock().lib.get(&pid).unwrap().tracks[0]["duration"],
                    1
                );
            }
            (i, url, json!({"duration":i + 1}))
        });
        save_metadata(&app.inner, &pid, stream::iter(rows)).await;
        assert_eq!(
            app.inner.lock().lib.rev - before,
            1000_usize.div_ceil(METADATA_BATCH) as u64
        );
        let saved = store::Library::load(dir.path());
        let tracks = &saved.get(&pid).unwrap().tracks;
        assert_eq!(tracks.len(), 1000);
        assert!(
            tracks
                .iter()
                .enumerate()
                .all(|(i, t)| t["duration"] == i + 1)
        );
    }

    #[tokio::test]
    async fn repeated_import_rows_share_one_metadata_request_after_a_move() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let a = "https://example.test/recording?key=a";
        let b = "https://example.test/recording?key=b";
        {
            let mut engine = app.inner.lock();
            let list = engine.lib.import_list(&pid).unwrap();
            for (i, url) in [a, b, a, a, a].into_iter().enumerate() {
                list.insert_import(i, json!({"url":url,"row_id":i.to_string()}));
            }
            // The first A already has metadata. All pending positions are stale.
            Arc::make_mut(&mut list.tracks)[0]["duration"] = json!(99);
        }
        let calls = Mutex::new(Vec::new());
        let urls = [a, a, b, a]
            .into_iter()
            .enumerate()
            .map(|(i, url)| (i + 5, url.to_string()))
            .collect();
        fill_metadata(&app.inner, &pid, urls, |(hint, url)| {
            calls.lock().push(url.clone());
            let index = app
                .inner
                .lock()
                .lib
                .get(&pid)
                .unwrap()
                .pending_index(hint, &url)
                .unwrap();
            let duration = if url == a { 12 } else { 23 };
            std::future::ready(Some((index, url, json!({"duration":duration}))))
        })
        .await;
        assert_eq!(calls.into_inner(), [a, b]);
        let saved = store::Library::load(dir.path());
        let rows = &saved.get(&pid).unwrap().tracks;
        assert_eq!(rows.len(), 5);
        for (i, duration) in [99, 23, 12, 12, 12].into_iter().enumerate() {
            assert_eq!(rows[i]["duration"], duration);
            assert_eq!(rows[i]["row_id"], i.to_string());
        }
    }

    #[tokio::test]
    async fn pending_metadata_obeys_new_proxy_and_site_settings() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let urls = [
            "https://example.test/a",
            "https://example.test/b",
            "https://example.test/c",
        ];
        {
            let mut e = app.inner.lock();
            e.s["music_sites"] = json!(["example.test"]);
            e.s["music_proxy"] = json!("");
            e.lib
                .add(&pid, urls.iter().map(|u| json!({"url":u})).collect());
        }
        for (index, url) in urls[..2].iter().enumerate() {
            assert_eq!(
                pending_metadata(&app, &pid, index, url).unwrap().1["music_proxy"],
                ""
            );
        }
        let proxy = "http://127.0.0.1:8080";
        app.inner.lock().s["music_proxy"] = json!(proxy);
        assert_eq!(
            pending_metadata(&app, &pid, 2, urls[2]).unwrap().1["music_proxy"],
            proxy
        );
        app.inner.lock().s["music_sites"] = json!([]);
        assert!(fill_one(&app, &pid, (2, urls[2].into())).await.is_none());
    }

    #[tokio::test]
    async fn stale_or_duplicate_tracks_do_not_start_background_lookups() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let url = "http://127.0.0.1:9/music?track=101";
        let track = json!({"url":url,"title":"Test","duration":0});
        let pid = {
            let mut e = app.inner.lock();
            let id = e.lib.create("Список", true, "");
            e.lib.add(&id, vec![track.clone()]);
            id
        };
        let settings = Server::route(&app.inner.lock());
        let result = apply_listing(
            &app,
            &pid,
            url,
            settings,
            ("".into(), vec![track], false, false),
        );
        assert_eq!(result.0["filling"], 0);
        assert_eq!(result.0["added"], 0);
        // Stale jobs return immediately, without awaiting an external process.
        app.inner.lock().lib.remove(&pid, url);
        let lookup = || fill_one(&app, &pid, (0, url.into())).now_or_never();
        assert_eq!(lookup(), Some(None));
        app.inner
            .lock()
            .lib
            .add(&pid, vec![json!({"url":url,"duration":20})]);
        assert_eq!(lookup(), Some(None));
        app.inner.lock().lib.delete(&pid);
        assert_eq!(lookup(), Some(None));
    }

    #[tokio::test]
    async fn unreadable_original_cannot_be_overwritten_by_the_fallback_library() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        std::fs::create_dir(&path).unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app);
        let state = json_response(&router, get_request("/api/state")).await;
        assert!(state["library_error"].is_string());
        assert_eq!(state["library_retry"], false);
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"original").unwrap();
        for cmd in ["pl_create", "pl_save"] {
            let req = post_request("/api/cmd", json!({"cmd":cmd}));
            assert_eq!(json_response(&router, req).await["ok"], false);
        }
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }

    #[tokio::test]
    async fn language_is_shared_by_the_dock_widget_and_auth_pages() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let initial = json_response(&router, get_request("/api/settings")).await;
        assert_eq!(initial["language"], "auto");
        for choice in ["en", "ru", "auto", "en"] {
            let req = post_request("/api/settings", json!({"language":choice}));
            assert_eq!(json_response(&router, req).await["ok"], true);
            let settings = json_response(&router, get_request("/api/settings")).await;
            let state = json_response(&router, get_request("/api/state")).await;
            let widget = app.inner.lock().widget_snapshot();
            let lang = if choice == "auto" {
                text(&initial["lang"])
            } else {
                choice
            };
            assert_eq!(settings["language"], choice);
            assert_eq!(state["language"], choice);
            assert_eq!(state["lang"], lang);
            assert_eq!(settings["lang"], lang);
            assert_eq!(widget["lang"], lang);
            assert_eq!(crate::i18n::is_en(), lang == "en");
            assert_eq!(store::settings(dir.path())["language"], choice);
            for path in ["/donations/auth", "/donations/donatex"] {
                let res = router.clone().oneshot(get_request(path)).await.unwrap();
                let bytes = to_bytes(res.into_body(), 100_000).await.unwrap();
                let html = std::str::from_utf8(&bytes).unwrap();
                assert!(html.contains(&format!("lang=\"{lang}\"")));
                assert!(!html.contains("__LANG__"));
            }
        }
        let res = router
            .clone()
            .oneshot(get_request("/panel-i18n.js"))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/javascript")
        );
        for invalid in [json!("de"), json!(null), json!(10), json!(["en"])] {
            let req = post_request(
                "/api/settings",
                json!({"language":invalid,"orders_first":false}),
            );
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
        let (restored, _) = App::new(dir.path());
        let e = restored.inner.lock();
        assert_eq!(e.s["language"], "en");
        assert_eq!(e.s["orders_first"], true);
        assert_eq!(restarted(), "Luma restarted. Reload the dock.");
    }

    #[tokio::test]
    async fn failed_settings_writes_return_errors_and_keep_previous_values() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let before = app.inner.lock().s.clone();
        let path = dir.path().join("player.json");
        std::fs::rename(&path, dir.path().join("original.json")).unwrap();
        std::fs::create_dir(path).unwrap();
        for req in [
            post_request(
                "/api/settings",
                json!({"orders_first":false,"language":"en"}),
            ),
            post_request("/api/cmd", json!({"cmd":"widget","mode":"off"})),
            post_request("/api/cmd", json!({"cmd":"bl_add","entry":"запрет"})),
        ] {
            let reply = json_response(&router, req).await;
            assert_eq!(reply["ok"], false);
            assert!(text(&reply["error"]).contains("player.json"));
            assert_eq!(app.inner.lock().s, before);
            assert!(!crate::i18n::is_en());
        }
    }

    #[tokio::test]
    async fn bridge_needs_explicit_confirmation_and_a_live_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let instance = app.inner.lock().instance;
        for cmd in [
            "bridge_install",
            "bridge_audio",
            "bridge_widget",
            "bridge_remove",
            "bridge_remove_cancel",
        ] {
            let req = post_request("/api/cmd", json!({"cmd":cmd,"instance":instance}));
            assert_eq!(
                router.clone().oneshot(req).await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
            let stale = post_request(
                "/api/cmd",
                json!({"cmd":cmd,"confirmed":true,"instance":null}),
            );
            assert_eq!(json_response(&router, stale).await["ok"], false);
        }
        for patch in [
            json!({"widget_theme":"glass"}),
            json!({"widget_theme":"pulse_glass"}),
            json!({"device_stream":crate::bridge::AUDIO}),
        ] {
            let req = post_request("/api/settings", patch);
            assert_eq!(json_response(&router, req).await["ok"], false);
        }
        let e = app.inner.lock();
        assert_eq!(e.s["obs_bridge"], false);
        assert_eq!(e.s["device_stream"], "");
        assert_eq!(e.s["widget_theme"], "island");
    }

    #[tokio::test]
    async fn mix_settings_default_to_five_seconds_and_keep_microphone_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let get = || get_request("/api/settings");
        let post = |d| post_request("/api/settings", d);
        let initial = json_response(&router, get()).await;
        assert_eq!(initial["ducking_status"], "off");
        assert_eq!(initial["ducking_hold_ms"], 1200);
        assert_eq!(initial["ducking_release_ms"], 900);
        assert!(initial["input_devices"].is_array());
        assert_eq!(initial["crossfade_seconds"], 5);
        assert_eq!(initial["switch_fade_ms"], 5000);
        assert_eq!(initial["switch_fade_manual"], true);
        assert_eq!(initial["switch_fade_manual_ms"], 1500);
        assert_eq!(initial["crossfade_gapless"], true);
        assert_eq!(initial["crossfade_curve"], "auto");
        assert_eq!(initial["crossfade_bass"], true);
        assert_eq!(initial["crossfade_beat"], true);
        for invalid in [
            json!({"crossfade_seconds":-1}),
            json!({"crossfade_seconds":13}),
            json!({"crossfade_seconds":2.5}),
            json!({"switch_fade_ms":-1}),
            json!({"switch_fade_ms":99}),
            json!({"switch_fade_manual":1}),
            json!({"switch_fade_manual_ms":3001}),
            json!({"switch_fade_manual_ms":0}),
            json!({"crossfade_gapless":"yes"}),
            json!({"switch_fade_ms":5001}),
            json!({"switch_fade_ms":300.5}),
            json!({"crossfade_curve":"unknown"}),
            json!({"crossfade_beat":1}),
            json!({"crossfade_bass":"false"}),
            json!({"ducking":"true"}),
            json!({"ducking_device":null,"ducking":true}),
            json!({"ducking_monitor":"false"}),
            json!({"ducking_threshold":-61}),
            json!({"ducking_threshold":-9}),
            json!({"ducking_reduction":2}),
            json!({"ducking_reduction":31}),
            json!({"ducking_hold_ms":199}),
            json!({"ducking_hold_ms":4001}),
            json!({"ducking_release_ms":99}),
            json!({"ducking_release_ms":3001}),
        ] {
            let res = router.clone().oneshot(post(invalid)).await.unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
        assert_eq!(app.inner.lock().ducker().status(), "off");
        let prefs = json!({
            "ducking":true, "ducking_device":"fixture", "ducking_threshold":-45,
            "ducking_reduction":16, "ducking_monitor":true, "crossfade_seconds":12,"switch_fade_ms":600,
            "ducking_hold_ms":1800, "ducking_release_ms":1300,
            "crossfade_curve":"rise", "crossfade_bass":false, "crossfade_beat":false,
            "crossfade_gapless":false,"switch_fade_manual":false,"switch_fade_manual_ms":1800
        });
        assert_eq!(
            json_response(&router, post(prefs.clone())).await["ok"],
            true
        );
        for saved in [
            store::settings(dir.path()),
            json_response(&router, get()).await,
        ] {
            for key in store::MIX_KEYS {
                assert_eq!(saved[key], prefs[key], "{key}");
            }
        }
        // App::new does not start the input worker or access a microphone.
        let state = app.inner.lock().snapshot();
        assert_eq!(state["ducking_status"], "connecting");
        assert!(state.get("ducking_device").is_none());
        let widget = app.inner.lock().widget_snapshot();
        assert!(widget.get("ducking_status").is_none());
        assert!(widget.get("ducking_device").is_none());
        assert_eq!(
            json_response(
                &router,
                post(json!({"ducking":false,"crossfade_seconds":0,"switch_fade_ms":0}))
            )
            .await["ok"],
            true
        );
        assert_eq!(app.inner.lock().ducker().status(), "off");
        assert_eq!(store::settings(dir.path())["crossfade_seconds"], 0);
        assert_eq!(store::settings(dir.path())["switch_fade_ms"], 0);
    }

    #[tokio::test]
    async fn playback_preferences_round_trip_to_panel_and_both_widget_transports() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        assert_eq!(app.inner.lock().s["prefetch_count"], 5);
        assert_eq!(app.inner.lock().s["music_glow"], false);
        for mode in ["mini", "auto"] {
            let cmd = post_request("/api/cmd", json!({"cmd":"widget","mode":mode}));
            assert_eq!(json_response(&router, cmd).await["ok"], true);
            assert_eq!(store::settings(dir.path())["widget_mode"], mode);
        }
        for invalid in [
            json!({"prefetch_count":2}),
            json!({"prefetch_count":6}),
            json!({"music_glow":"false"}),
            json!({"obs_canvas":1}),
            json!({"obs_port":0}),
            json!({"obs_port":65536}),
            json!({"obs_password":true}),
            json!({"widget_theme":"unknown"}),
            json!({"widget_theme":null}),
        ] {
            let response = router
                .clone()
                .oneshot(post_request("/api/settings", invalid))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
        let prefs = json!({"cover_transition":false,"music_glow":true,"prefetch_count":4,"widget_theme":"ticket"});
        assert_eq!(
            json_response(&router, post_request("/api/settings", prefs.clone())).await["ok"],
            true
        );
        for saved in [
            store::settings(dir.path()),
            json_response(&router, get_request("/api/settings")).await,
        ] {
            for (key, value) in prefs.as_object().unwrap() {
                assert_eq!(&saved[key], value);
            }
        }
        let e = app.inner.lock();
        for state in [e.snapshot(), e.widget_snapshot()] {
            assert_eq!(state["cover_transition"], false);
            assert_eq!(state["music_glow"], true);
            assert_eq!(state["widget_theme"], "ticket");
            assert_eq!(state["widget"], "auto");
        }
    }

    #[tokio::test]
    async fn mixed_obs_password_updates_leave_credentials_and_settings_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let instance = app.inner.lock().instance;
        let key = crate::obs::credential(&app.inner.lock());
        let post = |data| post_request("/api/settings", data);
        let set =
            post(json!({"instance":instance, "obs_password":"original","expected_obs_port":4455}));
        assert_eq!(json_response(&router, set).await["ok"], true);
        let path = dir.path().join("player.json");
        let before = std::fs::read(&path).unwrap();
        let settings = app.inner.lock().s.clone();
        for patch in [
            json!({"obs_password":"replacement", "obs_port":4557}),
            json!({"obs_password":"replacement", "expected_obs_port":4557}),
            json!({"obs_password":"", "expected_obs_port":4557}),
            json!({"instance":instance, "obs_password":"", "language":"en"}),
            json!({"instance":instance, "obs_password":"replacement", "unknown":null}),
        ] {
            let reply = json_response(&router, post(patch)).await;
            assert_eq!(reply["ok"], false);
            assert!(text(&reply["error"]).contains("OBS"));
            assert_eq!(crate::vault::read(&key).unwrap(), Some(json!("original")));
            assert_eq!(app.inner.lock().s, settings);
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
    }

    #[tokio::test]
    async fn obs_credentials_are_private_and_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        assert_eq!(app.inner.lock().s["obs_canvas"], false);
        for patch in [
            json!({"obs_canvas":true,"obs_port":4557}),
            json!({"obs_password":"test-secret-obs"}),
        ] {
            assert_eq!(
                json_response(&router, post_request("/api/settings", patch)).await["ok"],
                true
            );
        }
        let key = crate::obs::credential(&app.inner.lock());
        assert_eq!(
            crate::vault::read(&key).unwrap(),
            Some(json!("test-secret-obs"))
        );
        let saved = store::settings(dir.path());
        assert_eq!(saved["obs_port"], 4557);
        assert_eq!(saved["obs_canvas"], true);
        for output in [
            saved,
            json_response(&router, get_request("/api/settings")).await,
            json_response(&router, get_request("/api/state")).await,
            app.inner.lock().widget_snapshot(),
        ] {
            assert!(!output.to_string().contains("test-secret-obs"));
        }
        app.inner.lock().obs.views = json!({"1":{"x":[0,1,1]}});
        for patch in [json!({"obs_password":""}), json!({"obs_canvas":false})] {
            assert_eq!(
                json_response(&router, post_request("/api/settings", patch)).await["ok"],
                true
            );
        }
        assert!(crate::vault::read(&key).unwrap().is_none());
        assert!(app.inner.lock().widget_snapshot()["canvas"].is_null());
    }

    #[tokio::test]
    async fn blocked_tracks_keep_their_title_and_delete_by_original_url() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let instance = app.inner.lock().instance;
        let entry = "https://youtu.be/jirQpN2wr9A?si=123";
        let title = "Зомби апокалипсис";
        {
            let mut e = app.inner.lock();
            let pid = e.lib.active.clone();
            e.lib.add(
                &pid,
                vec![json!({"url":"https://www.youtube.com/watch?v=jirQpN2wr9A","title":title})],
            );
        }
        let router = router(app);
        let post = |cmd| {
            post_request(
                "/api/cmd",
                json!({"cmd":cmd,"entry":entry,"instance":instance}),
            )
        };
        assert_eq!(json_response(&router, post("bl_add")).await["ok"], true);
        let list = json_response(&router, get_request("/api/library")).await;
        assert_eq!(list["blacklist"], json!([entry]));
        assert_eq!(list["blacklist_titles"][entry], title);
        assert_eq!(
            crate::store::settings(dir.path())["blacklist_titles"][entry],
            title
        );
        assert_eq!(
            json_response(&router, post("bl_title")).await["title"],
            title
        );
        let stale = post_request(
            "/api/cmd",
            json!({"cmd":"bl_title","entry":entry,"instance":null}),
        );
        assert_eq!(json_response(&router, stale).await["ok"], false);
        assert_eq!(json_response(&router, post("bl_remove")).await["ok"], true);
        assert!(json_response(&router, post("bl_title")).await["title"].is_null());
        let s = crate::store::settings(dir.path());
        assert_eq!(s["blacklist"], json!([]));
        assert!(s["blacklist_titles"][entry].is_null());
    }

    #[tokio::test]
    async fn settings_reject_malformed_routes_without_resetting_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let post = |data| post_request("/api/settings", data);
        let initial = json!({"music_proxy":"http://127.0.0.1:8080","device_self":"Monitor","device_stream":"Stream"});
        assert_eq!(json_response(&router, post(initial)).await["ok"], true);
        let saved = app.inner.lock().s.clone();
        for invalid in [
            json!({"music_proxy":null}),
            json!({"device_stream":false}),
            json!({"device_self":[]}),
        ] {
            let reply = router.clone().oneshot(post(invalid)).await.unwrap();
            assert_eq!(reply.status(), StatusCode::BAD_REQUEST);
        }
        for invalid in ["http://", "http://localhost:bad"] {
            assert_eq!(
                json_response(&router, post(json!({"music_proxy":invalid}))).await["ok"],
                false
            );
        }
        assert_eq!(app.inner.lock().s, saved);
        assert_eq!(store::settings(dir.path()), saved);
    }

    #[tokio::test]
    async fn proxy_settings_mask_credentials_and_only_check_the_saved_revision() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app.clone());
        let instance = app.inner.lock().instance;
        let mock = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let saved = format!(
            "http://user:synthetic-secret@{}",
            mock.local_addr().unwrap()
        );
        let post = |action: &str, rev: u32| {
            post_request(
                "/api/proxy",
                json!({"instance":instance,"action":action,"revision":rev}),
            )
        };
        let body = json_response(
            &router,
            post_request(
                "/api/settings",
                json!({"instance":instance,"music_proxy":saved}),
            ),
        )
        .await;
        assert_eq!(body["ok"], true);
        assert_eq!(body["proxy_revision"], 1);
        assert_eq!(body["proxy_auth"], true);
        assert_eq!(
            body["music_proxy"],
            format!("http://{}", mock.local_addr().unwrap())
        );
        assert!(!body.to_string().contains("synthetic-secret"));
        let settings = json_response(&router, get_request("/api/settings")).await;
        assert!(!settings.to_string().contains("synthetic-secret"));
        for action in ["reveal", "check"] {
            let mut req = post(action, 1);
            req.headers_mut().remove(header::ORIGIN);
            assert_eq!(
                router.clone().oneshot(req).await.unwrap().status(),
                StatusCode::FORBIDDEN
            );
            assert_eq!(json_response(&router, post(action, 0)).await["ok"], false);
        }
        let injected = post_request(
            "/api/proxy",
            json!({"instance":instance,"action":"check","revision":1,"url":"https://example.test/"}),
        );
        assert_eq!(
            router.clone().oneshot(injected).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            json_response(&router, post("reveal", 1)).await["value"],
            saved
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(55), mock.accept())
                .await
                .is_err()
        );
        let reply = async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut client, _) = mock.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = client.read(&mut buf).await.unwrap();
            assert!(buf[..n].starts_with(b"CONNECT www.google.com:443 HTTP/1.1"));
            client.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nX-Private: synthetic-secret\r\n\r\n").await.unwrap();
        };
        let (r, ()) = tokio::join!(json_response(&router, post("check", 1)), reply);
        assert_eq!(r["status"], "auth");
        assert!(!r.to_string().contains("synthetic-secret"));
        let settings = json_response(&router, get_request("/api/settings")).await;
        assert_eq!(settings["proxy_check"]["status"], "auth");
        assert_eq!(settings["proxy_check"]["checked_at"], r["checked_at"]);
        assert!(!settings.to_string().contains("synthetic-secret"));
        let (again, _) = App::new(dir.path());
        let restored = json_response(&super::router(again), get_request("/api/settings")).await;
        assert_eq!(restored["proxy_check"], settings["proxy_check"]);
        assert!(restored["proxy_check"].get("route").is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(55), mock.accept())
                .await
                .is_err()
        );
        app.inner.lock().proxy_audio_error = Some(music::Issue::YoutubeAudioTls);
        let new = json_response(
            &router,
            post_request(
                "/api/settings",
                json!({"instance":instance,"music_proxy":"https://user:dummy@127.0.0.1:443"}),
            ),
        )
        .await;
        assert_eq!(new["proxy_revision"], 2);
        assert!(new["proxy_check"].is_null());
        assert_eq!(new["music_proxy"], "https://127.0.0.1:443");
        assert_eq!(app.inner.lock().snapshot()["proxy_revision"], 2);
        assert!(app.inner.lock().snapshot()["proxy_audio_error"].is_null());
        assert_eq!(json_response(&router, post("check", 1)).await["ok"], false);
    }

    #[tokio::test]
    async fn settings_validation_and_library_commands_are_persistent() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = App::new(dir.path());
        let router = router(app);
        let invalid = post_request(
            "/api/settings",
            json!({"music_proxy":"socks://test","orders_first":false}),
        );
        assert_eq!(json_response(&router, invalid).await["ok"], false);
        assert_eq!(store::settings(dir.path())["orders_first"], true);
        let valid = post_request(
            "/api/settings",
            json!({"music_sites":[" Example.COM ","", "SoundCloud.COM"],"music_max_minutes":777,"orders_first":false}),
        );
        assert_eq!(json_response(&router, valid).await["ok"], true);
        for cmd in [
            json!({"cmd":"pl_create","name":"Музыка"}),
            json!({"cmd":"bl_add","entry":"  стоп   слово "}),
        ] {
            assert_eq!(
                json_response(&router, post_request("/api/cmd", cmd)).await["ok"],
                true
            );
        }
        let s = store::settings(dir.path());
        assert_eq!(s["orders_first"], false);
        assert_eq!(s["music_sites"], json!(["soundcloud.com"]));
        assert_eq!(s["music_max_minutes"], 600);
        let l = json_response(&router, get_request("/api/library")).await;
        assert_eq!(l["lists"][1]["name"], "Музыка");
        assert_eq!(l["blacklist"], json!(["стоп слово"]));
        assert_eq!(store::Library::load(dir.path()).active, l["active"]);
    }
}
