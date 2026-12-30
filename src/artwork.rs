//! One bounded image cache for the browser views and the Windows fallback.
use crate::music::youtube_budget::Throttle;
use axum::body::Bytes;
use futures_util::{
    FutureExt,
    future::{BoxFuture, WeakShared},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};
use url::Url;

const LIMIT: usize = 4 * 1024 * 1024;
const CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 48;

fn cover_url(raw: &str) -> Option<Url> {
    if raw.len() > 4096 || raw.contains('\\') || raw.chars().any(char::is_control) {
        return None;
    }
    let mut url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    let host = url.domain()?;
    // Only artwork hosts. Never turn a playlist entry into a general URL fetcher.
    (matches!(
        host,
        "img.youtube.com"
            | "yt3.ggpht.com"
            | "lh3.googleusercontent.com"
            | "avatars.yandex.net"
            | "avatars.mds.yandex.net"
            | "pic.rutube.ru"
    ) || [
        ".ytimg.com",
        ".sndcdn.com",
        ".scdn.co",
        ".rutubelist.ru",
        ".mzstatic.com",
        ".rtbcdn.ru",
        ".userapi.com",
    ]
    .iter()
    .any(|suffix| host.ends_with(suffix)))
    .then_some(url)
}

fn youtube_image(url: &Url) -> bool {
    url.domain().is_some_and(|host| {
        host.ends_with(".ytimg.com")
            || matches!(
                host,
                "img.youtube.com" | "yt3.ggpht.com" | "lh3.googleusercontent.com"
            )
    })
}

fn raster(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        _ if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        _ if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => Some("image/gif"),
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => Some("image/webp"),
        _ if matches!(bytes.get(4..12), Some(b"ftypavif" | b"ftypavis")) => Some("image/avif"),
        _ => None,
    }
}

type Image = (&'static str, Bytes);

async fn read(mut response: reqwest::Response) -> Option<Image> {
    if response.status() != reqwest::StatusCode::OK
        || response.content_length().is_some_and(|n| n > LIMIT as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > LIMIT - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let mime = raster(&bytes)?;
    Some((mime, bytes.into()))
}

struct Hit {
    until: Instant,
    image: Option<Image>,
}

#[derive(Default)]
struct Entry {
    hit: OnceLock<Hit>,
    pending: Mutex<Option<WeakShared<BoxFuture<'static, ()>>>>,
}
type Slot = Arc<Entry>;
type Entries = VecDeque<(Url, Slot)>;

pub(crate) struct Cache {
    proxy: String,
    client: OnceLock<Option<reqwest::Client>>,
    entries: Mutex<Entries>,
    youtube: Arc<Throttle>,
    slots: Semaphore,
    cancelled: watch::Sender<bool>,
}

impl Cache {
    pub(crate) fn new(proxy: &str) -> Arc<Self> {
        Self::with_budget(proxy, Arc::default())
    }

    fn with_budget(proxy: &str, youtube: Arc<Throttle>) -> Arc<Self> {
        Arc::new(Self {
            youtube,
            proxy: proxy.to_owned(),
            client: OnceLock::new(),
            entries: Mutex::default(),
            slots: Semaphore::new(3),
            cancelled: watch::channel(false).0,
        })
    }

    pub(crate) fn reroute(&self, proxy: &str) -> Arc<Self> {
        self.cancelled.send_replace(true);
        // Replace connections and cached images without resetting a server pause.
        Self::with_budget(proxy, self.youtube.clone())
    }

    fn pause(&self, url: &Url) -> Option<Instant> {
        youtube_image(url)
            .then(|| self.youtube.cover_pause())
            .flatten()
    }

    pub(crate) fn retry_seconds(&self, raw: &str) -> Option<u64> {
        let until = self.pause(&cover_url(raw)?)?;
        let wait = until.saturating_duration_since(Instant::now());
        Some((wait.as_secs() + u64::from(wait.subsec_nanos() != 0)).max(1))
    }

    fn builder(&self) -> Option<reqwest::ClientBuilder> {
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5));
        if !self.proxy.is_empty() {
            crate::music::proxy::Route::parse(&self.proxy)?;
            builder = builder.proxy(reqwest::Proxy::all(&self.proxy).ok()?);
        }
        Some(builder)
    }

    fn slot(&self, url: &Url) -> Option<Slot> {
        let mut entries = self.entries.lock();
        let now = Instant::now();
        entries.retain(|(_, slot)| match slot.hit.get() {
            Some(hit) => hit.until > now,
            None => Arc::strong_count(slot) > 1,
        });
        let slot = if let Some(i) = entries.iter().position(|(key, _)| key == url) {
            entries.remove(i)?.1
        } else {
            // A paused miss must not displace a ready cover.
            if self.pause(url).is_some() {
                return None;
            }
            if entries.len() == MAX_ENTRIES {
                let i = entries
                    .iter()
                    .position(|(_, slot)| slot.hit.get().is_some())?;
                entries.remove(i);
            }
            Arc::default()
        };
        entries.push_back((url.clone(), slot.clone()));
        Some(slot)
    }

    fn trim(&self) {
        let mut total = 0;
        let mut entries = self.entries.lock();
        // Keep the most recently used bytes, including concurrent readers' cheap clones.
        for i in (0..entries.len()).rev() {
            if let Some((_, bytes)) = entries[i].1.hit.get().and_then(|hit| hit.image.as_ref()) {
                if total + bytes.len() <= CACHE_BYTES {
                    total += bytes.len();
                } else {
                    entries.remove(i);
                }
            }
        }
    }

    async fn request(&self, url: &Url) -> Option<reqwest::Response> {
        let client = self
            .client
            .get_or_init(|| self.builder()?.build().ok())
            .as_ref()?;
        client.get(url.clone()).send().await.ok()
    }

    async fn download(
        &self,
        url: &Url,
        request: impl Future<Output = Option<reqwest::Response>>,
    ) -> Option<Image> {
        let youtube = youtube_image(url);
        let _slot = if youtube {
            self.youtube.cover_slot(&self.slots).await?
        } else {
            self.slots.acquire().await.ok()?
        };
        let response = request.await?;
        if youtube {
            self.youtube
                .response(response.status(), response.headers())
                .ok()?;
        }
        read(response).await
    }

    pub(crate) async fn get(self: &Arc<Self>, raw: &str) -> Option<Image> {
        let url = cover_url(raw)?;
        let slot = self.slot(&url)?;
        let mut cancelled = self.cancelled.subscribe();
        if *cancelled.borrow() {
            return None;
        }
        // The views own the download together. Closing one cannot interrupt another.
        // The cache keeps only a weak reference, so closing the last one aborts I/O.
        let load = {
            let mut pending = slot.pending.lock();
            if let Some(hit) = slot.hit.get() {
                return hit.image.clone();
            }
            if let Some(started) = pending.as_ref().and_then(WeakShared::upgrade) {
                started
            } else {
                let cache = self.clone();
                let target = slot.clone();
                let load = async move {
                    let image = cache.download(&url, cache.request(&url)).await;
                    if image.is_none() && cache.pause(&url).is_some() {
                        return;
                    }
                    let seconds = if image.is_some() { 600 } else { 20 };
                    let _ = target.hit.set(Hit {
                        until: Instant::now() + Duration::from_secs(seconds),
                        image,
                    });
                    cache.trim();
                }
                .boxed()
                .shared();
                *pending = load.downgrade();
                load
            }
        };
        tokio::select! {
            biased;
            _ = cancelled.wait_for(|stop| *stop) => None,
            _ = load => slot.hit.get()?.image.clone()
        }
    }
}

#[cfg(test)]
mod tests;
