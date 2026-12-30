//! One admission policy for public lookups, private verification, oEmbed and cover delivery.
//! Never cache stream URLs, credentials, extractor output or failed decisions.
use super::{Issue, background_permit, fallback};
use anyhow::Result;
use parking_lot::Mutex;
use reqwest::{
    StatusCode,
    header::{HeaderMap, RETRY_AFTER},
};
use serde_json::Value;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, LazyLock},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::{Notify, OnceCell, Semaphore, SemaphorePermit};

const STEP: Duration = Duration::from_millis(350);
// Eight starts per second on the image CDN, outside the extractor queue.
const COVER_STEP: Duration = Duration::from_millis(125);
const TTL: Duration = Duration::from_secs(120);
const METADATA_LIMIT: usize = 192;
const RESULT_LIMIT: usize = 64;
const MAX_WAITING: usize = 32;
const URGENT_RESERVE: usize = 4;
static WAITING: Semaphore = Semaphore::const_new(MAX_WAITING);
static URGENT_WAITING: Semaphore = Semaphore::const_new(URGENT_RESERVE);
static BACKGROUND: Semaphore = Semaphore::const_new(2);
static ALL: Semaphore = Semaphore::const_new(3);
static PROVIDER: LazyLock<Throttle> = LazyLock::new(Default::default);

#[derive(Default)]
pub(crate) struct Throttle {
    turn: tokio::sync::Mutex<()>,
    clock: Mutex<Clock>,
    rejected: Notify,
}

#[derive(Default)]
struct Clock {
    next: Option<Instant>,
    blocked: Option<Instant>,
    strikes: u8,
}

impl Clock {
    fn check(&self, now: Instant) -> Result<()> {
        if self.blocked.is_some_and(|until| now < until) {
            return Err(Issue::RateLimit.into());
        }
        Ok(())
    }

    fn reject(&mut self, now: Instant, retry: Option<Duration>, jitter: Duration) {
        let delay = Duration::from_secs(15 << self.strikes.min(4)) + jitter;
        self.strikes = self.strikes.saturating_add(1);
        // Cap our own backoff, but never shorten a server's explicit wait.
        let delay = delay.max(retry.unwrap_or_default());
        self.extend(now, delay);
    }

    fn extend(&mut self, now: Instant, delay: Duration) {
        let until = now
            .checked_add(delay)
            .unwrap_or(now + Duration::from_secs(86400));
        self.blocked = self.blocked.max(Some(until));
    }
}

pub(super) fn applies(query: &str) -> bool {
    query.starts_with("ytsearch1:") || query.starts_with("ytsearch5:") || fallback::youtube(query)
}

pub(crate) fn is_limited(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<Issue>(),
        Some(Issue::RateLimit | Issue::Busy)
    )
}

type Permits = (Option<SemaphorePermit<'static>>, SemaphorePermit<'static>);

fn urgent() -> bool {
    super::URGENT.try_with(|_| ()).is_ok()
}

// Stop waiting for the provider, the shared extractor and the next start
// time on the same rejection. A running request keeps its permits.
pub(super) async fn admit<T>(
    youtube: bool,
    slots: impl Future<Output = Result<T>>,
) -> Result<(Option<Permits>, T)> {
    if !youtube {
        return Ok((None, slots.await?));
    }
    tokio::select! {
        biased;
        _ = PROVIDER.rejected.notified() => Err(Issue::RateLimit.into()),
        result = async {
            let permits = enter().await?;
            let slots = slots.await?;
            PROVIDER.start(STEP).await?;
            Ok((Some(permits), slots))
        } => result,
    }
}

async fn enter() -> Result<Permits> {
    PROVIDER.clock.lock().check(Instant::now())?;
    // One slot stays available for a click or promoted preload.
    let queue = if urgent() { &URGENT_WAITING } else { &WAITING };
    let _waiting = queue.try_acquire().map_err(|_| Issue::Busy)?;
    let background = background_permit(&BACKGROUND).await?;
    Ok((background, ALL.acquire().await?))
}

fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    // A valid but elapsed HTTP date still identifies a throttled 503.
    let date = httpdate::parse_http_date(value).ok()?;
    Some(date.duration_since(now).unwrap_or_default())
}

impl Throttle {
    async fn start(&self, step: Duration) -> Result<()> {
        // Serialize only launches. A cancelled wait consumes no future slot.
        let _turn = self.turn.lock().await;
        let next = {
            let clock = self.clock.lock();
            clock.check(Instant::now())?;
            clock.next
        };
        if let Some(at) = next {
            tokio::time::sleep_until(at.into()).await;
        }
        let mut clock = self.clock.lock();
        let now = Instant::now();
        clock.check(now)?;
        clock.next = Some(now + step);
        Ok(())
    }

    fn success(&self) {
        let mut clock = self.clock.lock();
        if clock.check(Instant::now()).is_ok() {
            clock.strikes = 0;
            clock.blocked = None;
        }
    }

    fn reject(&self, wait: Option<Duration>) {
        let jitter = Duration::from_millis(rand::random_range(0..=1500));
        self.clock.lock().reject(Instant::now(), wait, jitter);
        self.rejected.notify_waiters();
    }

    pub(crate) fn response(&self, status: StatusCode, headers: &HeaderMap) -> Result<()> {
        let after = headers
            .get_all(RETRY_AFTER)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|s| retry_after(s, SystemTime::now()))
            .max();
        if status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::SERVICE_UNAVAILABLE && after.is_some())
        {
            self.reject(after);
            return Err(Issue::RateLimit.into());
        }
        if status.is_success() {
            self.success();
        }
        Ok(())
    }

    fn blocked_until(&self) -> Option<Instant> {
        self.clock
            .lock()
            .blocked
            .filter(|until| *until > Instant::now())
    }

    // Metadata or stream refusals also stop optional covers. A thumbnail
    // refusal must not prevent a listener from starting a recording.
    pub(crate) fn cover_pause(&self) -> Option<Instant> {
        self.blocked_until().max(PROVIDER.blocked_until())
    }

    pub(crate) async fn cover_slot<'a>(&self, slots: &'a Semaphore) -> Option<SemaphorePermit<'a>> {
        tokio::select! {
            biased;
            _ = self.rejected.notified() => None,
            _ = PROVIDER.rejected.notified() => None,
            result = async {
                if self.cover_pause().is_some() {
                    return None;
                }
                let slot = slots.acquire().await.ok()?;
                self.start(COVER_STEP).await.ok()?;
                self.cover_pause().is_none().then_some(slot)
            } => result,
        }
    }
}

pub(super) fn success() {
    PROVIDER.success();
}

pub(super) fn response(status: StatusCode, headers: &HeaderMap) -> Result<()> {
    PROVIDER.response(status, headers)
}

pub(crate) fn blocked_until() -> Option<Instant> {
    PROVIDER.blocked_until()
}

pub(crate) async fn wait_for_retry() {
    // Another decoder may have extended the same pause while we slept.
    while let Some(until) = blocked_until() {
        tokio::time::sleep_until(until.into()).await;
    }
}

pub(crate) fn check_stream(stream: &super::Stream) -> Result<()> {
    if stream.youtube_cdn() {
        PROVIDER.clock.lock().check(Instant::now())?;
    }
    Ok(())
}

fn retry_header(detail: &str, now: SystemTime) -> Option<Duration> {
    detail
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = if line.starts_with('[') {
                line.split_once(']')?.1
            } else {
                line
            };
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case("retry-after")
                .then(|| retry_after(value, now))?
        })
        .max()
}

// A helper may log the HTTP status and header separately, even after
// the first PCM block. Do not retain diagnostic text or stream URLs.
#[derive(Default)]
pub(crate) struct ResponseLog {
    rate: bool,
    unavailable: bool,
    retry: Option<Duration>,
}

impl ResponseLog {
    fn parse(&mut self, detail: &str) -> Option<Duration> {
        let lower = detail.to_ascii_lowercase();
        self.rate |= [
            "http error 429",
            "429 too many requests",
            "server returned 429",
            "http 429",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
            || lower.lines().any(|line| {
                let line = line.trim();
                line == "too many requests" || line.ends_with(": too many requests")
            });
        self.unavailable |= ["http error 503", "server returned 503", "http 503"]
            .iter()
            .any(|needle| lower.contains(needle));
        let header = retry_header(detail, SystemTime::now());
        self.retry = self.retry.max(header);
        header
    }

    pub(crate) fn throttled(&self) -> bool {
        self.rate || self.unavailable && self.retry.is_some()
    }

    // A cancelled reader may never reach EOF. Stop launches on the first
    // refusal, then honor later headers without charging a second strike.
    pub(crate) fn inspect(&mut self, detail: &str) {
        let blocked = self.throttled();
        let header = self.parse(detail);
        if !blocked && self.throttled() {
            PROVIDER.reject(self.retry);
        } else if blocked && let Some(delay) = header.filter(|wait| !wait.is_zero()) {
            PROVIDER.clock.lock().extend(Instant::now(), delay);
            PROVIDER.rejected.notify_waiters();
        }
    }
}

pub(crate) fn reports_limit(detail: &str) -> bool {
    let mut log = ResponseLog::default();
    log.parse(detail);
    log.throttled()
}

// The shared slot holds only the public display record. A failed operation
// reaches all its current callers but is removed before a subsequent lookup.
type Lookup<T> = Arc<OnceCell<(Instant, Result<T>)>>;
type Index<T = Value> = Mutex<HashMap<(String, u64), Lookup<T>>>;
static METADATA: LazyLock<Index> = LazyLock::new(Default::default);
static RESULTS: LazyLock<Index<super::Listing>> = LazyLock::new(Default::default);

fn route(proxy: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    proxy.hash(&mut hash);
    hash.finish()
}

pub(super) async fn metadata(
    url: &str,
    proxy: &str,
    fetch: impl Future<Output = Result<Value>>,
) -> Result<Value> {
    let Some(page) = fallback::public_page(url).filter(|page| fallback::youtube(page)) else {
        return fetch.await;
    };
    cached(
        &METADATA,
        METADATA_LIMIT,
        (page, route(proxy)),
        fetch,
        |_| true,
    )
    .await
}

pub(super) async fn oembed(
    page: &str,
    proxy: &str,
    fetch: impl Future<Output = Result<Value>>,
) -> Result<Value> {
    if !fallback::youtube(page) {
        return fetch.await;
    }
    // Callers already pass a canonical public page. oEmbed gives a title
    // and author only, which cannot replace the extractor's duration.
    cached(
        &METADATA,
        METADATA_LIMIT,
        (format!("embed:{page}"), route(proxy)),
        async {
            let reply = fetch.await?;
            Ok(serde_json::json!({"title":reply["title"],"author_name":reply["author_name"]}))
        },
        |info| !super::string(info, "title").is_empty(),
    )
    .await
}

pub(super) async fn related(
    page: &str,
    proxy: &str,
    fetch: impl Future<Output = Result<Vec<Value>>>,
) -> Result<Vec<Value>> {
    if !fallback::youtube(page) {
        return fetch.await;
    }
    // A Jam result changes over time. Share only concurrent reads.
    static ACTIVE: LazyLock<Index<Vec<Value>>> = LazyLock::new(Default::default);
    cached(
        &ACTIVE,
        MAX_WAITING,
        (page.to_owned(), route(proxy)),
        fetch,
        |_| false,
    )
    .await
}

pub(super) async fn listing(
    query: &str,
    proxy: &str,
    single: bool,
    fetch: impl Future<Output = Result<super::Listing>>,
) -> Result<super::Listing> {
    // Share public search hits before applying each caller's matching and
    // blacklist rules. A playlist URL may have changed since the last import.
    let key = if !single && query.starts_with("ytsearch5:") && query.len() <= 1024 {
        query.to_owned()
    } else if single
        && let Some(page) = fallback::public_page(query).filter(|p| fallback::youtube(p))
    {
        page
    } else {
        return fetch.await;
    };
    cached(
        &RESULTS,
        RESULT_LIMIT,
        (key, route(proxy)),
        async {
            let result = fetch.await?;
            if single {
                let expected = crate::store::url_key(query);
                if result
                    .1
                    .iter()
                    .any(|row| crate::store::url_key(super::string(row, "url")) != expected)
                {
                    return Err(Issue::Missing.into());
                }
            }
            Ok(result)
        },
        |(_, rows, _, truncated)| {
            !truncated
                && (1..=5).contains(&rows.len())
                && rows.iter().all(|row| {
                    let url = super::string(row, "url");
                    fallback::youtube(url) && fallback::public_page(url).as_deref() == Some(url)
                })
        },
    )
    .await
}

// Preserve typed errors for retry, authorization and rate-limit decisions.
// These lookups never carry a private session or a playable stream.
fn shared_error(error: &anyhow::Error) -> anyhow::Error {
    if let Some(issue) = error.downcast_ref::<Issue>() {
        (*issue).into()
    } else if let Some(unavailable) = error.downcast_ref::<super::Unavailable>() {
        unavailable.clone().into()
    } else if error.is::<super::YoutubeVerification>() {
        super::YoutubeVerification.into()
    } else {
        anyhow::anyhow!("{error}")
    }
}

async fn cached<T: Clone>(
    index: &Index<T>,
    capacity: usize,
    key: (String, u64),
    fetch: impl Future<Output = Result<T>>,
    keep: impl FnOnce(&T) -> bool,
) -> Result<T> {
    let cell = {
        let mut entries = index.lock();
        entries.retain(|_, entry| match entry.get() {
            Some((at, result)) => result.is_ok() && at.elapsed() < TTL,
            None => Arc::strong_count(entry) > 1,
        });
        if entries.len() >= capacity && !entries.contains_key(&key) {
            if let Some(oldest) = entries
                .iter()
                .filter_map(|(k, cell)| Some((k, cell.get()?.0)))
                .min_by_key(|(_, time)| *time)
                .map(|(k, _)| k.clone())
            {
                entries.remove(&oldest);
            } else {
                return Err(Issue::Busy.into());
            }
        }
        let cell = entries.entry(key.clone()).or_default();
        // One owner in the index plus one per caller. Bound even a single
        // hot key without denying a ready hit or consuming a network slot.
        let limit = MAX_WAITING + if urgent() { URGENT_RESERVE } else { 0 };
        if cell.get().is_none() && Arc::strong_count(cell) > limit {
            return Err(Issue::Busy.into());
        }
        cell.clone()
    };
    // Only the initializer owns a running request. A waiter can take
    // over if the first caller goes away, so mark ownership inside it.
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let owner = AtomicBool::new(false);
    let load = cell.get_or_init(|| {
        owner.store(true, Relaxed);
        async move {
            let data = fetch.await;
            (Instant::now(), data)
        }
    });
    tokio::pin!(load);
    let (_, value) = tokio::select! {
        biased;
        value = &mut load => value, // A ready hit needs no provider access.
        _ = async {
            let rejected = PROVIDER.rejected.notified();
            if blocked_until().is_none() {
                rejected.await;
            }
        } => {
            if !owner.load(Relaxed) {
                return Err(Issue::RateLimit.into());
            }
            load.await
        }
    };
    if !value.as_ref().is_ok_and(keep) {
        let mut entries = index.lock();
        if entries
            .get(&key)
            .is_some_and(|entry| Arc::ptr_eq(entry, &cell))
        {
            entries.remove(&key);
        }
    }
    value.as_ref().cloned().map_err(shared_error)
}

#[cfg(test)]
pub(crate) fn reset_for_fixture() {
    *PROVIDER.clock.lock() = Clock::default();
}

#[cfg(test)]
mod tests;
