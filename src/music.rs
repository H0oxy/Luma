//! Resolve catalog metadata and signed stream URLs using the standalone yt-dlp.
mod diagnostics;
pub mod direct;
pub mod fallback;
pub(crate) mod helpers;
pub mod jam;
pub(crate) mod proxy;
mod sources;
pub(crate) mod variety;
pub(crate) mod youtube;
pub(crate) mod youtube_budget;
use anyhow::{Context, Result, ensure};
pub(crate) use diagnostics::{Issue, extraction_error, setup_failure};
use helpers::Tool;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::{process::Command, sync::Semaphore, time::timeout};
use url::Url;

const FORMAT: &str = "bv*[height<=480][vcodec^=avc1]+ba/bv*[height<=480]+ba/b[height<=480]/b/ba";

pub fn tool(name: &str) -> PathBuf {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    };
    if let Ok(mut dir) = std::env::current_exe() {
        dir.pop();
        let bundled = dir.join("tools").join(&exe);
        if bundled.is_file() {
            return bundled;
        }
    }
    exe.into()
}

pub fn command(name: &str) -> Command {
    program(tool(name))
}

fn program(path: PathBuf) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    cmd.kill_on_drop(true).stdin(Stdio::null());
    cmd
}

fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_default()
}

pub fn allow(page: &str, settings: &Value) -> Result<()> {
    let h = host(page);
    let allowed = settings["music_sites"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|s| {
            let domain = s.trim().trim_start_matches("www.");
            !domain.is_empty() && (h == domain || h.ends_with(&format!(".{domain}")))
        });
    ensure!(
        http(page) && allowed,
        crate::tr!("сайт {h} не разрешён", "the site {h} is not allowed")
    );
    Ok(())
}

fn http(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

pub fn query(text: &str, settings: &Value) -> Result<String> {
    static DOMAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^([\w-]+\.)+[a-z]{2,}(/\S*)?$").unwrap());
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let first = text
        .split_whitespace()
        .next()
        .context(crate::i18n::text("пустой заказ", "empty request"))?;
    if first.contains("://") || DOMAIN.is_match(first) {
        let page = if first.contains("://") {
            first.to_owned()
        } else {
            format!("https://{first}")
        };
        allow(&page, settings)?;
        return Ok(page);
    }
    allow("https://youtube.com", settings).context(crate::i18n::text(
        "нужна ссылка, поиск по YouTube отключён",
        "YouTube search is off. Enter a link",
    ))?;
    Ok(format!("ytsearch1:{text}"))
}

fn check(info: &Value, settings: &Value) -> Result<()> {
    ensure!(
        !live(info),
        crate::i18n::text(
            "прямые трансляции не заказываются",
            "live streams cannot be requested"
        )
    );
    allow(string(info, "webpage_url"), settings)?;
    let limit = settings["music_max_minutes"].as_u64().unwrap_or_default();
    if limit > 0 {
        let dur = info["duration"]
            .as_f64()
            .filter(|n| *n > 0.)
            .context(crate::i18n::text(
                "неизвестна длительность",
                "unknown duration",
            ))?;
        ensure!(
            dur <= limit as f64 * 60.,
            crate::tr!("длиннее {limit} мин", "longer than {limit} min")
        );
    }
    for (field, key, label) in [
        (
            "view_count",
            "music_min_views",
            crate::i18n::text("просмотров", "views"),
        ),
        (
            "like_count",
            "music_min_likes",
            crate::i18n::text("лайков", "likes"),
        ),
    ] {
        let min = settings[key].as_u64().unwrap_or_default();
        if min > 0 {
            let actual = info[field].as_u64().with_context(|| {
                crate::tr!(
                    "площадка не показывает число {label}",
                    "the source does not report the number of {label}"
                )
            })?;
            ensure!(
                actual >= min,
                crate::tr!(
                    "{actual} {label}, нужно от {min}",
                    "{label}: {actual}, minimum {min}"
                )
            );
        }
    }
    Ok(())
}

pub fn sanitize(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if [
        "authorization:",
        "set-cookie:",
        "cookie:",
        "proxy-authorization",
        "password=",
    ]
    .iter()
    .any(|key| lower.contains(key))
    {
        return crate::i18n::text("Данные доступа скрыты", "Credentials hidden").into();
    }
    static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)https?://\S+").unwrap());
    let clean = URL.replace_all(error, crate::i18n::text("<ссылка>", "<link>"));
    clean.trim().chars().take(400).collect()
}

// Only an explicit rights restriction is final. A generic "Video unavailable"
// can also be a transient extraction or network failure.
#[derive(Clone, Debug)]
pub struct Unavailable(pub String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unavailable {}

// A sign-in challenge affects the YouTube session. Never cache it as
// a permanent failure of the recording or retry it like a socket error.
#[derive(Debug)]
pub(crate) struct YoutubeVerification;

impl std::fmt::Display for YoutubeVerification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::text(
            "YouTube просит войти и подтвердить, что вы не робот",
            "YouTube asks you to sign in to confirm you're not a bot",
        ))
    }
}

impl std::error::Error for YoutubeVerification {}

pub(crate) fn can_retry(error: &anyhow::Error) -> bool {
    !error.is::<Unavailable>()
        && !error.is::<YoutubeVerification>()
        && !matches!(
            error.downcast_ref::<Issue>(),
            Some(
                Issue::Dependency(_)
                    | Issue::StartTimeout
                    | Issue::YoutubeStartTimeout
                    | Issue::Proxy
                    | Issue::ProxyAuth
                    | Issue::YoutubeAudioRejected
                    | Issue::Certificate
                    | Issue::RateLimit
                    | Issue::Busy
                    | Issue::Login
                    | Issue::Restricted
            )
        )
}

// yt-dlp and FFmpeg report socket failures as text. Rights blocks and
// ordinary unsupported formats cannot be fixed by retrying a connection.
pub fn connection_lost(error: &anyhow::Error) -> bool {
    if !can_retry(error) {
        return false;
    }
    if matches!(error.downcast_ref::<Issue>(), Some(Issue::Network))
        || error.is::<tokio::time::error::Elapsed>()
        || matches!(
            error.downcast_ref::<fallback::Miss>(),
            Some(fallback::Miss::Offline | fallback::Miss::Timeout)
        )
    {
        return true;
    }
    connection_message(&format!("{error:#}").to_lowercase())
}

fn connection_message(message: &str) -> bool {
    [
        "timed out",
        "timeout",
        "connection reset",
        "connection aborted",
        "connection refused",
        "connection to tcp",
        "network is unreachable",
        "network unreachable",
        "network is down",
        "network is offline",
        "no route to host",
        "failed to resolve",
        "getaddrinfo",
        "temporary failure in name resolution",
        "name or service not known",
        "name resolution",
        "remote end closed",
        "youtube не ответил вовремя",
        "истекло время ожидания yt-dlp",
        "io error: error number -138 occurred",
        "stream ends prematurely",
        "error in the pull function",
        "io error: end of file",
        "server disconnected",
        "unexpected eof",
        "http error 502",
        "http error 503",
        "http error 504",
        "server returned 5xx",
        "502 bad gateway",
        "503 service unavailable",
        "504 gateway timeout",
        "нет данных от ffmpeg",
        "no data from ffmpeg",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

// A scope follows nested retries and SoundCloud searches. Spawned preloads
// deliberately do not inherit it. All background users share the same limit.
tokio::task_local! {
    pub static URGENT: Option<Trace>;
    pub static PRELOAD: tokio::sync::watch::Receiver<bool>;
}

// A prepared item can become current while still waiting behind two
// imports. Promote that same lookup instead of restarting extraction.
async fn background_permit(pool: &Semaphore) -> Result<Option<tokio::sync::SemaphorePermit<'_>>> {
    if URGENT.try_with(|_| ()).is_ok() {
        return Ok(None);
    }
    if let Ok(mut priority) = PRELOAD.try_with(Clone::clone) {
        tokio::select! {
            biased;
            result=priority.wait_for(|active|*active)=>{result?; Ok(None)},
            permit=pool.acquire()=>Ok(Some(permit?)),
        }
    } else {
        Ok(Some(pool.acquire().await?))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Trace {
    Order(u64, Instant),
    Play(u64, Instant),
}

impl Trace {
    pub(crate) fn play() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self::Play(NEXT.fetch_add(1, Ordering::Relaxed), Instant::now())
    }

    fn line(self, stage: &str) -> String {
        let (kind, id, start) = match self {
            Self::Order(id, start) => ("order", id, start),
            Self::Play(id, start) => ("play", id, start),
        };
        format!(
            "{kind}={id} stage={stage} ms={}",
            start.elapsed().as_millis()
        )
    }
}

pub fn timing(trace: Option<Trace>, stage: &str) {
    if let Some(trace) = trace {
        crate::log(trace.line(stage));
    }
}

// Resolve the entire lookahead concurrently while keeping a slot for a
// manual selection or an urgent request. Imports have their own lower cap.
pub const MAX_PREFETCH: usize = 5;
// Bounded recovery while a recording remains in the lookahead window.
pub const PRELOAD_RETRIES: [u64; 4] = [1, 5, 20, 60];
static BACKGROUND: Semaphore = Semaphore::const_new(MAX_PREFETCH);

async fn run_extractor(
    query: &str,
    proxy: &str,
    options: &[&str],
    executable: PathBuf,
) -> Result<std::process::Output> {
    // Shared across lookups from the player, Twitch and simultaneous imports.
    static SLOTS: Semaphore = Semaphore::const_new(MAX_PREFETCH + 1);
    ensure!(
        http(query)
            || query.starts_with("ytsearch1:")
            || query.starts_with("ytsearch5:")
            || query.starts_with("scsearch5:"),
        crate::i18n::text("Нужна ссылка HTTP или HTTPS", "Enter an HTTP or HTTPS link")
    );
    let urgent = URGENT.try_with(|v| *v).ok();
    let youtube = youtube_budget::applies(query);
    let (_admission, _slots) = youtube_budget::admit(youtube, async {
        Ok((
            background_permit(&BACKGROUND).await?,
            SLOTS.acquire().await?,
        ))
    })
    .await?;
    timing(urgent.flatten(), "extract_start");
    let mut cmd = program(executable);
    cmd.env("DENO_NO_UPDATE_CHECK", "1");
    // The bounded private diagnostic pipe also sees throttled subrequests
    // reported as warnings even when the extractor returns usable metadata.
    if !youtube
        && !options
            .iter()
            .any(|arg| matches!(*arg, "--cookies" | "--cookies-from-browser"))
    {
        cmd.arg("--no-warnings");
    }
    cmd.args([
        "--ignore-config",
        "--no-progress",
        "--encoding",
        "utf-8",
        "--dump-single-json",
        "--socket-timeout",
        "15",
        "--retries",
        if youtube { "0" } else { "1" },
        "--extractor-retries",
        if youtube { "0" } else { "1" },
        "--js-runtimes",
        "node",
    ]);
    let deno = tool("deno");
    if deno.is_absolute() {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    let ff = tool("ffmpeg");
    if ff.is_absolute() {
        cmd.arg("--ffmpeg-location").arg(ff);
    }
    if !proxy.is_empty() {
        ensure!(proxy::Route::parse(proxy).is_some(), Issue::Proxy);
        cmd.env_remove("no_proxy").env_remove("NO_PROXY");
        cmd.args(["--proxy", proxy]);
    }
    let (result, limited) = timeout(
        Duration::from_secs(90),
        diagnostics::run(cmd.args(options).arg("--").arg(query), youtube),
    )
    .await
    .context(crate::i18n::text(
        "истекло время ожидания yt-dlp",
        "yt-dlp timed out",
    ))?
    .map_err(|_| Issue::Dependency(Tool::YtDlp))?;
    timing(urgent.flatten(), "extract_end");
    if youtube {
        // An extractor may still return metadata after a throttled subrequest.
        // Honor that pause even when this lookup produced usable information.
        if limited {
            if !result.status.success() {
                return Err(Issue::RateLimit.into());
            }
        } else if result.status.success() {
            youtube_budget::success();
        }
    }
    Ok(result)
}

async fn extract(query: &str, proxy: &str, options: &[&str]) -> Result<Value> {
    let result = run_extractor(query, proxy, options, tool("yt-dlp")).await?;
    if !result.status.success() {
        return Err(extraction_error(&String::from_utf8_lossy(&result.stderr)));
    }
    serde_json::from_slice(&result.stdout).map_err(|_| Issue::unknown().into())
}

fn live(e: &Value) -> bool {
    e["is_live"] == true || matches!(e["live_status"].as_str(), Some("is_live" | "is_upcoming"))
}

pub fn string<'a>(obj: &'a Value, key: &str) -> &'a str {
    obj[key].as_str().unwrap_or_default()
}

fn first<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .map(|k| string(v, k))
        .find(|x| !x.is_empty())
        .unwrap_or_default()
}

// Flat SoundCloud search can return the publisher's credits only as a list.
// A partial credit (e.g. the first of two artists) identifies a different release.
fn artists(e: &Value) -> Option<String> {
    let names = e["artists"].as_array()?;
    let mut joined = String::new();
    for name in names {
        let name = name.as_str()?.trim();
        if name.is_empty() {
            return None;
        }
        if !joined.is_empty() {
            joined.push_str(", ");
        }
        joined.push_str(name);
    }
    (!joined.is_empty()).then_some(joined)
}

fn metadata(e: &Value) -> Value {
    let page = first(e, &["webpage_url", "url"]);
    let mut title = first(e, &["track", "title"]).to_owned();
    if title.is_empty() {
        // Only a filename can stand in for a missing title, never a signed
        // query or a fragment. Preserve the original URL for the player.
        title = page
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("?")
            .replace(['_', '-'], " ");
    }
    let mut thumb = string(e, "thumbnail").to_owned();
    if let Some(images) = e["thumbnails"].as_array() {
        let size = |t: &Value| t["width"].as_u64().unwrap_or(0);
        let width = images.iter().find(|t| string(t, "url") == thumb).map(size);
        if let Some(best) = images
            .iter()
            .filter(|t| !string(t, "url").is_empty())
            .max_by_key(|t| size(t))
            && (thumb.is_empty() || width.is_some_and(|w| size(best) > w))
        {
            thumb = string(best, "url").to_owned();
        }
    }
    if thumb.is_empty() && e["ie_key"] == "Youtube" && e["id"].is_string() {
        thumb = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", string(e, "id"));
    }
    let credit = (string(e, "artist").trim().is_empty()
        && e["artists"].is_array()
        && host(page) == "soundcloud.com")
        .then(|| artists(e))
        .flatten();
    let artist = credit
        .as_deref()
        .unwrap_or_else(|| first(e, &["artist", "channel", "uploader"]));
    json!({"url":page,"title":title,"artist":artist,
        "duration":e["duration"].as_f64().unwrap_or_default(),"thumbnail":thumb})
}

pub(crate) type Listing = (String, Vec<Value>, bool, bool);

pub async fn listing(url: &str, proxy: &str, single: bool) -> Result<Listing> {
    // Keep the extractor state in this future. Moving it through each
    // pending lookup, OnceCell and caller can overflow a Windows worker.
    let fetch = std::pin::pin!(read_listing(url, proxy, single));
    youtube_budget::listing(url, proxy, single, fetch).await
}

async fn read_listing(url: &str, proxy: &str, single: bool) -> Result<Listing> {
    // A dock add may be a watch link with a list parameter. Resolve the
    // selected video only, and never fetch a whole list just to reject it.
    let mut opts = vec![
        "--flat-playlist",
        "--ignore-no-formats-error",
        "--playlist-end",
    ];
    if single {
        opts.extend(["1", "--no-playlist"]);
    } else {
        opts.push("501");
    }
    let info = extract(url, proxy, &opts).await?;
    let entries = info["entries"].as_array();
    let many = entries.is_some();
    let list = entries
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(&info));
    let tracks = list
        .iter()
        .take(500)
        .filter(|e| !live(e))
        .map(metadata)
        .filter(|m| {
            let p = string(m, "url");
            http(p) && !(many && p.contains("/sets/"))
        })
        .collect();
    let title = info["title"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| host(url));
    Ok((title, tracks, many, list.len() > 500))
}

fn missing_format(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref::<Issue>(), Some(Issue::Format))
}

async fn one(q: &str, proxy: &str, light: bool) -> Result<Value> {
    lookup_one(q, proxy, light, false).await
}

// Validate the selected recording before a second format lookup, playback,
// order validation or caching can attach the result to the original row.
fn single_recording(query: &str, mut data: Value) -> Result<Value> {
    if data["entries"].is_array() {
        ensure!(
            data["entries"][0].is_object(),
            crate::i18n::text("ничего не найдено", "no results found")
        );
        data = data["entries"][0].take();
    }
    if let Some(expected) = youtube::watch_url(query) {
        let page = first(&data, &["webpage_url", "url"]);
        ensure!(
            youtube::watch_url(page).as_ref() == Some(&expected),
            Issue::Missing
        );
    }
    Ok(data)
}

async fn lookup_one(q: &str, proxy: &str, light: bool, analysis: bool) -> Result<Value> {
    let mut opts = vec!["--no-playlist", "--playlist-items", "1"];
    if light {
        opts.extend([
            "--ignore-no-formats-error",
            "--extractor-args",
            "youtube:player_skip=js;skip=dash,hls",
        ]);
    } else if analysis {
        // Prefer an indexed audio-only rendition for two bounded HTTP reads.
        opts.extend(["-f", "ba[ext=m4a][protocol=https]/ba/b"]);
    } else {
        opts.extend(["-f", FORMAT]);
    }
    let read = async |options: &[&str]| single_recording(q, extract(q, proxy, options).await?);
    if !fallback::youtube(q) && !q.starts_with("ytsearch1:") {
        return read(&opts).await;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(18);
    let lookup = async |args: &[&str]| {
        tokio::time::timeout_at(deadline, read(args))
            .await
            .context(crate::i18n::text(
                "YouTube не ответил вовремя",
                "YouTube timed out",
            ))?
    };
    if light || q.starts_with("ytsearch1:") {
        return lookup(&opts).await;
    }
    // Audio can start as soon as a direct rendition is available. Only a
    // live clip consumer may spend another lookup on optional video.
    let mut quick = opts.clone();
    quick.extend([
        "--extractor-args",
        "youtube:skip=dash,hls",
        "--socket-timeout",
        "6",
    ]);
    with_manifests(lookup(&quick).await, lookup(&opts), proxy).await
}

async fn with_manifests(
    quick: Result<Value>,
    full: impl Future<Output = Result<Value>>,
    proxy: &str,
) -> Result<Value> {
    match quick {
        Ok(info) if !live(&info) && parse_track(&info, proxy).is_err() => full.await,
        Err(e) if missing_format(&e) => full.await,
        result => result,
    }
}

pub async fn meta(url: &str, proxy: &str) -> Result<Value> {
    let fetch = async { Ok(display_metadata(&one(url, proxy, true).await?)) };
    youtube_budget::metadata(url, proxy, std::pin::pin!(fetch)).await
}

fn display_metadata(info: &Value) -> Value {
    let mut m = metadata(info);
    m.as_object_mut().unwrap().remove("url");
    m
}

// Re-run the rules at queue insertion, including the original site before
// redirects and any alternate recording chosen during validation.
pub fn recheck(text: &str, meta: &Value, settings: &Value) -> Result<()> {
    let q = query(text, settings)?;
    let mut info = meta.clone();
    info["webpage_url"] = meta["url"].clone();
    check(&info, settings)?;
    for candidate in [meta, &json!({"url":q})] {
        if let Some(reason) = crate::store::banned(settings, candidate) {
            anyhow::bail!(reason);
        }
    }
    Ok(())
}

pub async fn vet(text: &str, s: &Value, imminent: bool) -> Result<(Value, Option<Track>)> {
    let q = query(text, s)?;
    let proxy = string(s, "music_proxy");
    if s["music_min_likes"].as_u64().unwrap_or_default() == 0
        && s["music_min_views"].as_u64().unwrap_or_default() == 0
        && let Some(track) = direct::probe(&q, proxy).await
    {
        recheck(text, &track.meta, s)?;
        return Ok((track.meta.clone(), Some(track)));
    }
    // Resolve imminent orders while the old track is still playing. Farther
    // down the queue a signed URL can expire, so just validate the metadata.
    let can_switch = (fallback::youtube(&q) || q.starts_with("ytsearch1:")) && fallback::enabled(s);
    let started = Instant::now();
    let mut lookup = one(&q, proxy, !imminent).await;
    // Keep at least part of the validation budget for the alternate site.
    if can_switch
        && lookup.as_ref().is_err_and(can_retry)
        && let Some(left) = Duration::from_secs(16).checked_sub(started.elapsed())
        && let Ok(retry) = timeout(left, one(&q, proxy, !imminent)).await
    {
        lookup = retry;
    }
    let info = match lookup {
        Err(err) if youtube_budget::is_limited(&err) => return Err(err),
        Err(err) if can_switch => {
            let Ok(original) = fallback::order_meta(&q, proxy).await else {
                anyhow::bail!(crate::tr!(
                    "{err}. Укажите исполнителя и название трека вместо ссылки",
                    "{err}. Enter the artist and track title instead of a link"
                ));
            };
            let track = fallback::find(&original, s, true)
                .await
                .map_err(|why| anyhow::anyhow!("{err}. {why}"))?;
            let mut meta = track.meta.clone();
            meta["from_youtube"] = json!(true);
            return Ok((meta, Some(track)));
        }
        result => result?,
    };
    check(&info, s)?;
    let track = imminent.then(|| parse_track(&info, proxy)).transpose()?;
    Ok((order_metadata(&info), track))
}

fn order_metadata(info: &Value) -> Value {
    let mut meta = metadata(info);
    for key in ["view_count", "like_count"] {
        meta[key] = info[key].clone();
    }
    meta
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub url: String,
    pub headers: String,
}

impl Stream {
    pub(crate) fn youtube_cdn(&self) -> bool {
        let domain = host(&self.url);
        domain == "googlevideo.com" || domain.ends_with(".googlevideo.com")
    }

    fn from_format(format: &Value, info: &Value) -> Result<Self> {
        let url = string(format, "url");
        ensure!(
            http(url),
            crate::i18n::text("нет доступного потока HTTP", "no HTTP stream available")
        );
        let mut headers = String::new();
        if let Some(map) = format["http_headers"]
            .as_object()
            .or_else(|| info["http_headers"].as_object())
        {
            for (k, v) in map {
                if let Some(v) = v.as_str()
                    && !v.contains(['\r', '\n'])
                    && !k.contains(['\r', '\n'])
                {
                    headers.push_str(&format!("{k}: {v}\r\n"));
                }
            }
        }
        Ok(Self {
            url: url.into(),
            headers,
        })
    }
}

pub struct Track {
    pub initial: Option<direct::Initial>,
    pub checked: Instant,
    pub meta: Value,
    pub site: String,
    pub audio: Stream,
    pub secondary: Option<sources::Secondary>,
    pub video: Option<Stream>,
    pub proxy: String,
}

fn parse_track(info: &Value, proxy: &str) -> Result<Track> {
    ensure!(
        !live(info),
        crate::i18n::text(
            "прямые трансляции не играют",
            "live streams are not supported"
        )
    );
    let formats = info["requested_formats"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(info));
    let codec = |f: &Value, key: &str| !matches!(string(f, key), "" | "none" | "unknown");
    let audio = formats
        .iter()
        .filter(|f| http(string(f, "url")))
        .find(|f| codec(f, "acodec"))
        .or_else(|| {
            formats
                .iter()
                .find(|f| f["acodec"] != "none" && !codec(f, "vcodec") && http(string(f, "url")))
        })
        .context(crate::i18n::text("нет звука", "no audio"))?;
    let video = formats
        .iter()
        .find(|f| {
            codec(f, "vcodec")
                || (formats.len() == 1 && f["vcodec"] != "none" && !codec(f, "acodec"))
        })
        .and_then(|v| Stream::from_format(v, info).ok());
    let mut meta = order_metadata(info);
    // Keep only an eligibility bit, never raw extractor JSON or signed URLs.
    meta["repeatable"] = json!(
        info["is_drm"] != true
            && info["has_drm"] != true
            && (matches!(string(info, "availability"), "public" | "unlisted")
                || (string(info, "availability").is_empty() && info["webpage_url"] == info["url"]))
            && ["format_note", "format_id"]
                .iter()
                .all(|k| !string(info, k).to_lowercase().contains("preview"))
    );
    Ok(Track {
        initial: None,
        checked: Instant::now(),
        meta,
        site: host(string(info, "webpage_url")),
        audio: Stream::from_format(audio, info)?,
        secondary: sources::secondary(info, audio),
        video,
        proxy: proxy.into(),
    })
}

fn no_video() -> &'static str {
    crate::i18n::text(
        "MP4 недоступен — у трека нет доступного видео",
        "MP4 unavailable. No video stream for this track.",
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Export {
    Mp3,
    Mp4(u64),
}

impl Export {
    pub fn parse(d: &Value) -> Option<Self> {
        match (d["format"].as_str()?, d.get("quality")) {
            ("mp3", None) => Some(Self::Mp3),
            ("mp4", None) => Some(Self::Mp4(0)),
            ("mp4", Some(q)) if q == "max" => Some(Self::Mp4(0)),
            ("mp4", Some(q)) => match q.as_u64()? {
                h @ (480 | 720 | 1080 | 1440 | 2160) => Some(Self::Mp4(h)),
                _ => None,
            },
            _ => None,
        }
    }

    fn selector(self) -> String {
        match self {
            Self::Mp3 => "ba/b".into(),
            Self::Mp4(limit) => {
                let cap = if limit == 0 {
                    "[height>0]".into()
                } else {
                    format!("[height<={limit}]")
                };
                // Include muxed renditions in the same ranking as video-only streams.
                format!("bv*{cap}+ba/b{cap}/ba")
            }
        }
    }
}

pub async fn download_track(page: &str, proxy: &str, output: Export) -> Result<Track> {
    let soundcloud = page.starts_with("https://soundcloud.com/");
    ensure!(!soundcloud || output == Export::Mp3, no_video());
    // Only the creator-enabled download on SoundCloud. Never use playback
    // cookies, alternate recordings or private sharing links for exports.
    let format = if soundcloud {
        "download".into()
    } else {
        output.selector()
    };
    let mut args = vec!["--no-playlist", "--no-geo-bypass", "-f", &format];
    if matches!(output, Export::Mp4(_)) {
        args.extend(["--format-sort-force", "-S", "height,ext:mp4"]);
    }
    let info = extract(page, proxy, &args).await.map_err(|err| {
        if soundcloud && missing_format(&err) {
            Unavailable(
                crate::i18n::text(
                    "Автор не разрешил скачивание на SoundCloud",
                    "The creator has not enabled downloads on SoundCloud",
                )
                .into(),
            )
            .into()
        } else if output != Export::Mp3 && missing_format(&err) {
            anyhow::anyhow!(no_video())
        } else {
            err
        }
    })?;
    let mut track = download_source(&info, page, proxy, output != Export::Mp3)?;
    // Export metadata only. Never persist signed media URLs or headers.
    track.meta["resource"] = json!([
        info["id"],
        info["format_id"],
        track.meta["artist"],
        info["title"],
        info["duration"],
        info["isrc"]
    ]);
    track.meta["isrc"] = info["isrc"].clone();
    track.meta["original_title"] = info["title"].clone();
    track.meta["publisher"] = info["channel_id"].clone();
    track.meta["official"] = json!(
        info["channel_is_verified"] == true
            && !string(&info, "artist").is_empty()
            && string(&info, "artist").to_lowercase() == string(&info, "channel").to_lowercase()
    );
    let direct = |f: &Value| matches!(string(f, "protocol"), "http" | "https");
    track.meta["direct"] = json!(
        info["requested_formats"]
            .as_array()
            .map_or_else(|| direct(&info), |fs| fs.iter().all(direct))
    );
    if let Export::Mp4(limit) = output {
        let height = video_height(&info, limit).context(no_video())?;
        track.meta["height"] = json!(height);
    }
    Ok(track)
}

fn video_height(info: &Value, limit: u64) -> Option<u64> {
    let stream = match info["requested_formats"].as_array() {
        Some(fs) => fs
            .iter()
            .find(|f| !matches!(string(f, "vcodec"), "" | "none" | "unknown"))?,
        None => info,
    };
    stream["height"]
        .as_u64()
        .filter(|h| *h > 0 && (limit == 0 || *h <= limit))
}

fn download_source(info: &Value, page: &str, proxy: &str, video: bool) -> Result<Track> {
    let allowed = |f: &Value| {
        ["is_drm", "has_drm"]
            .iter()
            .all(|k| f[k].is_null() || f[k] == false)
            && ["format_note", "format_id"]
                .iter()
                .all(|k| !string(f, k).to_lowercase().contains("preview"))
    };
    let soundcloud = page.starts_with("https://soundcloud.com/");
    ensure!(
        soundcloud
            || matches!(
                string(info, "license"),
                "Creative Commons Attribution license (reuse allowed)"
                    | "CC BY"
                    | "CC0"
                    | "Public Domain"
            ),
        Unavailable(
            crate::i18n::text(
                "Нет подтверждённой открытой лицензии для скачивания",
                "No verified open license for download"
            )
            .into()
        )
    );
    ensure!(
        fallback::public_page(string(info, "webpage_url")).as_deref() == Some(page)
            && (!soundcloud || info["format_id"] == "download")
            && (info["availability"] == "public" || (soundcloud && info["availability"].is_null()))
            && allowed(info)
            && info["requested_formats"]
                .as_array()
                .is_none_or(|fs| fs.iter().all(allowed)),
        Unavailable(
            crate::i18n::text(
                "Скачивание этого трека недоступно",
                "This track is unavailable for download"
            )
            .into()
        )
    );
    let track = parse_track(info, proxy)?;
    ensure!(!video || track.video.is_some(), no_video());
    Ok(track)
}

pub async fn resolve(page: &str, proxy: &str) -> Result<Track> {
    ensure!(
        http(page),
        crate::i18n::text("некорректная ссылка на трек", "invalid track link")
    );
    parse_track(&one(page, proxy, false).await?, proxy)
}

pub(crate) async fn analysis_track(page: &str, proxy: &str) -> Result<Track> {
    ensure!(http(page), "invalid track link");
    let info = lookup_one(page, proxy, false, true).await?;
    let mut track = parse_track(&info, proxy)?;
    if matches!(string(&info, "protocol"), "http" | "https") && track.audio.url == info["url"] {
        track.meta["analysis_http"] = json!(true);
        track.meta["analysis_size"] = json!(info["filesize"].as_u64());
    }
    Ok(track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_wrong_recording_does_not_trigger_a_second_format_lookup() {
        let page = "https://youtu.be/abcd1234567";
        let result =
            json!({"entries":[{"webpage_url":"https://www.youtube.com/watch?v=abcd1234568"}]});
        let err = with_manifests(
            single_recording(page, result.clone()),
            async { panic!("wrong item should never cause a retry") },
            "",
        )
        .await
        .unwrap_err();
        assert_eq!(err.downcast_ref::<Issue>(), Some(&Issue::Missing));
        for query in ["ytsearch1:demo", "https://youtu.be/abcd1234568"] {
            let item = single_recording(query, result.clone()).unwrap();
            assert_eq!(item, result["entries"][0]);
        }
    }

    #[test]
    fn personal_timings_have_no_source_details_and_do_not_look_like_orders() {
        let first = Trace::play().line("first_pcm");
        let second = Trace::play().line("first_pcm");
        assert_ne!(
            first.split_whitespace().next(),
            second.split_whitespace().next()
        );
        for line in [first, second] {
            let parts: Vec<_> = line.split(' ').collect();
            assert_eq!(parts.len(), 3);
            assert!(
                parts[0]
                    .strip_prefix("play=")
                    .unwrap()
                    .parse::<u64>()
                    .is_ok()
            );
            assert_eq!(parts[1], "stage=first_pcm");
            assert!(parts[2].strip_prefix("ms=").unwrap().parse::<u64>().is_ok());
        }
        assert!(
            Trace::Order(7, Instant::now())
                .line("queued")
                .starts_with("order=7 stage=queued ms=")
        );
    }

    #[test]
    fn download_quality_limits_every_video_branch_and_checks_selected_height() {
        assert_eq!(
            Export::parse(&json!({"format":"mp3"})).unwrap().selector(),
            "ba/b"
        );
        for invalid in [
            json!({"format":"mp3","quality":480}),
            json!({"format":"mp4","quality":0}),
            json!({"format":"mp4","quality":"720"}),
            json!({"format":"mp4","quality":900}),
            json!({"format":"wav"}),
            json!({"format":"mp4","quality":"--exec"}),
        ] {
            assert!(Export::parse(&invalid).is_none());
        }
        for cap in [480, 720, 1080, 1440, 2160] {
            let output = Export::parse(&json!({"format":"mp4","quality":cap})).unwrap();
            assert_eq!(
                output
                    .selector()
                    .matches(&format!("[height<={cap}]"))
                    .count(),
                2
            );
            assert_eq!(video_height(&json!({"height":cap+1}), cap), None);
            assert_eq!(video_height(&json!({"height":cap}), cap), Some(cap));
        }
        assert_eq!(
            Export::parse(&json!({"format":"mp4","quality":"max"})),
            Some(Export::Mp4(0))
        );
        let split = json!({"height":1080,"requested_formats":[{"vcodec":"none"},{"height":720,"vcodec":"avc1"}]});
        assert_eq!(video_height(&split, 1080), Some(720));
        assert_eq!(video_height(&split, 480), None);
        assert_eq!(video_height(&json!({"height":4320}), 0), Some(4320));
        assert_eq!(video_height(&json!({}), 0), None);
    }

    #[test]
    fn download_checks_recording_rights_and_video_before_running_ffmpeg() {
        let page = "https://www.youtube.com/watch?v=abcdefghijk";
        let mut info = json!({"webpage_url":page,"availability":"public","license":"CC BY",
            "url":"https://example.test/a","acodec":"aac","vcodec":"none"});
        assert!(download_source(&info, page, "", false).is_ok());
        assert_eq!(
            download_source(&info, page, "", true)
                .err()
                .unwrap()
                .to_string(),
            no_video()
        );
        for (k, v) in [
            ("webpage_url", json!("https://youtu.be/0123456789a")),
            ("is_live", json!(true)),
            ("has_drm", json!(true)),
            ("format_note", json!("Preview")),
            ("availability", json!("subscriber_only")),
            ("license", Value::Null),
            ("license", json!("Standard YouTube License")),
        ] {
            let mut denied = info.clone();
            denied[k] = v;
            assert!(download_source(&denied, page, "", false).is_err());
        }
        info["requested_formats"] = json!([info.clone(),
            {"url":"https://example.test/v","vcodec":"avc1","acodec":"none"}]);
        assert!(download_source(&info, page, "", true).is_ok());
        info["requested_formats"][1]["is_drm"] = json!(true);
        assert!(download_source(&info, page, "", true).is_err());
        let page = "https://soundcloud.com/artist/track";
        let mut sc = json!({"webpage_url":page,"url":"https://example.test/a","acodec":"mp3"});
        assert!(download_source(&sc, page, "", false).is_err());
        sc["format_id"] = json!("download");
        assert!(download_source(&sc, page, "", false).is_ok());
    }

    #[test]
    fn missing_titles_use_only_the_file_name() {
        let page = "https://cdn.test/Звук_1-2.mp3?sig=secret/path#more";
        for field in ["url", "webpage_url"] {
            let track = metadata(&json!({field:page}));
            assert_eq!(track["url"], page);
            assert_eq!(track["title"], "Звук 1 2.mp3");
        }
        assert_eq!(
            metadata(&json!({"url":"https://a/b/#one/two"}))["title"],
            "b"
        );
        assert_eq!(
            metadata(&json!({"url":page,"title":"Track #1?"}))["title"],
            "Track #1?"
        );
    }

    #[tokio::test]
    async fn promotion_skips_the_background_backlog() {
        let pool = Semaphore::new(0);
        let (tx, rx) = tokio::sync::watch::channel(false);
        let mut waiting = std::pin::pin!(PRELOAD.scope(rx, background_permit(&pool)));
        assert!(futures_util::poll!(&mut waiting).is_pending());
        tx.send(true).unwrap();
        assert!(waiting.await.unwrap().is_none());
        assert!(
            URGENT
                .scope(None, background_permit(&pool))
                .await
                .unwrap()
                .is_none()
        );
    }
    #[tokio::test]
    async fn quick_lookup_never_waits_for_optional_video_and_recovers_missing_audio() {
        let audio = json!({"url":"https://cdn.test/a", "vcodec":"none", "acodec":"opus"});
        let video = json!({"url":"https://cdn.test/v", "vcodec":"avc1", "acodec":"none"});
        let both = json!({"requested_formats":[audio, video]});
        for ready in [&both, &audio] {
            assert_eq!(
                with_manifests(
                    Ok(ready.clone()),
                    async { panic!("unnecessary lookup") },
                    ""
                )
                .await
                .unwrap(),
                *ready
            );
        }
        for partial in [Ok(video.clone()), Err(Issue::Format.into())] {
            assert_eq!(
                with_manifests(partial, async { Ok(both.clone()) }, "")
                    .await
                    .unwrap(),
                both
            );
        }
        let denied = || Err(Unavailable("rights".into()).into());
        assert!(
            with_manifests(denied(), async { panic!("denied") }, "")
                .await
                .unwrap_err()
                .is::<Unavailable>()
        );
        assert!(
            with_manifests(Ok(video), async { denied() }, "")
                .await
                .unwrap_err()
                .is::<Unavailable>()
        );
    }

    #[test]
    fn english_request_errors_keep_the_same_limits_and_hide_stream_urls() {
        let settings = json!({
            "language":"en",
            "music_sites":["youtube.com"],
            "music_min_likes":2
        });
        crate::i18n::activate(&settings);
        assert_eq!(query("Кино", &settings).unwrap(), "ytsearch1:Кино");
        let mut track = json!({"webpage_url":"https://youtube.com/watch?v=abc","like_count":1});
        assert_eq!(
            check(&track, &settings).unwrap_err().to_string(),
            "likes: 1, minimum 2"
        );
        track["like_count"] = json!(2);
        check(&track, &settings).unwrap();
        assert_eq!(
            sanitize("HTTP 403 https://cdn.test/song?signature=secret"),
            "HTTP 403 <link>"
        );
        crate::i18n::activate(&json!({"language":"ru"}));
    }

    #[test]
    fn only_a_format_error_needs_manifest_fallback() {
        let missing = extraction_error("ERROR: [youtube] Requested format is not available");
        assert!(missing_format(&missing));
        assert!(!connection_lost(&missing));
        for msg in [
            "YouTube не ответил вовремя",
            "YouTube timed out",
            "истекло время ожидания yt-dlp",
            "yt-dlp timed out",
            "нет данных от FFmpeg",
            "no data from FFmpeg",
            "[tls @ 123] IO error: Error number -138 occurred",
            "[tls @ 456] Error in the pull function.",
            "Stream ends prematurely at 1130496, should be 2265067",
        ] {
            let error = anyhow::anyhow!("{msg}");
            assert!(connection_lost(&error));
            assert!(!missing_format(&error));
        }
        let denied = anyhow::anyhow!("HTTP error 403 Forbidden");
        assert!(!connection_lost(&denied));
        assert!(!missing_format(&denied));
    }

    #[test]
    fn youtube_verification_hides_extractor_instructions() {
        for wording in ["you’re", "you're", "you are"] {
            let err = extraction_error(&format!(
                "ERROR: [youtube] abcdef12345: Sign in to confirm {wording} not a bot. Use --cookies-from-browser or --cookies. See https://example.test/"
            ));
            let notice = err.to_string();
            assert!(notice.starts_with("YouTube"), "{notice}");
            assert!(!notice.contains("cookies") && !notice.contains("abcdef12345"));
            assert!(!can_retry(&err) && !connection_lost(&err) && !err.is::<Unavailable>());
        }
        let warning = "WARNING: network error. ".repeat(24);
        let err = extraction_error(&format!(
            "{warning}\nERROR: [youtube] abcdef12345: Sign in to confirm you're not a bot"
        ));
        assert!(err.is::<YoutubeVerification>());
        for line in [
            "ERROR: [youtube] Sign in to confirm your age",
            "ERROR: [example] Sign in to confirm you're not a bot",
        ] {
            assert!(!extraction_error(line).is::<YoutubeVerification>());
        }
    }

    #[test]
    fn explicit_claim_is_final_but_network_failure_can_retry() {
        let err = extraction_error(
            "ERROR: [youtube] BclvXpOt-GO: Video unavailable. It was blocked due to the claimed content by WMG.",
        );
        assert!(err.is::<Unavailable>());
        assert!(err.to_string().contains("WMG"));
        assert!(
            !extraction_error("ERROR: [youtube] Video unavailable. Connection timed out")
                .is::<Unavailable>()
        );
    }
    #[test]
    fn restrict_orders_and_redirects() {
        let s = json!({"music_sites":["youtube.com","soundcloud.com"],"music_max_minutes":10,"music_min_views":50,"music_min_likes":2});
        assert_eq!(query("  Кино  песня ", &s).unwrap(), "ytsearch1:Кино песня");
        assert_eq!(
            query("on.soundcloud.com/abc/ спасибо", &s).unwrap(),
            "https://on.soundcloud.com/abc/"
        );
        for url in [
            "",
            "http://127.0.0.1/x",
            "https://notyoutube.com",
            "rutube.ru/video/abc/",
            "https://vkvideo.ru/clip",
            "https://soundcloud.com.example.org/song",
            "https://youtube.com.evil.com/x",
            "file://youtube.com/video",
        ] {
            assert!(query(url, &s).is_err());
        }
        let info = json!({"webpage_url":"https://music.youtube.com/watch","duration":600,"view_count":50,"like_count":2});
        check(&info, &s).unwrap();
        for (k, v) in [
            ("webpage_url", json!("https://elsewhere.com")),
            ("duration", json!(601)),
            ("view_count", json!(49)),
            ("like_count", Value::Null),
            ("is_live", json!(true)),
        ] {
            let mut bad = info.clone();
            bad[k] = v;
            assert!(check(&bad, &s).is_err());
        }
    }
    #[test]
    fn prefer_high_resolution_art_and_preserve_unlisted_originals() {
        let mut e = json!({"thumbnail":"small", "thumbnails":[
            {"url":"large", "width":1280}, {"url":"small", "width":120}
        ]});
        assert_eq!(metadata(&e)["thumbnail"], "large");
        e["thumbnail"] = json!("original");
        assert_eq!(metadata(&e)["thumbnail"], "original");
        e["thumbnail"] = Value::Null;
        assert_eq!(metadata(&e)["thumbnail"], "large");
    }

    #[test]
    fn split_or_muxed_formats() {
        let a = json!({"url":"https://a","vcodec":"none","acodec":"opus"});
        let v = json!({"url":"https://v","acodec":"none","vcodec":"avc1"});
        let t = parse_track(&json!({"requested_formats":[v,a]}), "").unwrap();
        assert_eq!(t.audio.url, "https://a");
        assert_eq!(t.video.unwrap().url, "https://v");
        assert!(parse_track(&a, "").unwrap().video.is_none());
        let mux = parse_track(&json!({"url":"https://mux"}), "").unwrap();
        assert_eq!(mux.audio.url, mux.video.unwrap().url);
        let incomplete = json!({"url":"https://v","vcodec":"avc1"});
        let t = parse_track(&json!({"requested_formats":[incomplete,a]}), "").unwrap();
        assert_eq!(t.audio.url, "https://a");
        assert!(parse_track(&incomplete, "").is_err());
    }
}
