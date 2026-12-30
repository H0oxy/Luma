//! A bounded index of numeric measurements, shared by playback and every playlist.
use super::Profile;
use crate::store;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use parking_lot::Mutex;
use ring::digest::{SHA256, digest};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tokio::sync::Semaphore;

const LIMIT: usize = 10_000;
// Include both detailed edges when estimating the largest compact index.
const MAX_INDEX_BYTES: u64 = 1280 * LIMIT as u64;
const FILE: &str = "mix-profiles-v1.json";
type Rows = HashMap<String, (u32, Profile)>;

mod jam;

#[derive(Default)]
struct State {
    rows: Rows,
    dirty: bool,
    last_write: Option<Instant>,
}

impl State {
    fn lookup(&self, id: &str, duration: f64) -> Option<Profile> {
        let (seconds, profile) = *self.rows.get(id)?;
        store::same_mix_duration(f64::from(seconds), duration)
            .then_some(profile.for_duration(seconds, duration))
    }
}

pub(crate) struct Profiles {
    path: PathBuf,
    data: Mutex<State>,
    writer: Arc<tokio::sync::Mutex<()>>,
    learning: Arc<Semaphore>,
    estimating: Arc<Semaphore>,
    estimate_waiters: Semaphore,
    learned: tokio::sync::Notify,
}

// Keys can contain private share tokens. Never persist URLs or audio.
fn id(key: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, key.as_bytes()))
}

impl Profiles {
    pub(crate) fn load(dir: &Path) -> Arc<Self> {
        let path = dir.join(FILE);
        let mut rows: Rows = path
            .metadata()
            .ok()
            .filter(|m| m.len() <= MAX_INDEX_BYTES)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if rows.len() > LIMIT {
            rows.clear();
        }
        rows.retain(|key, (_, p)| key.len() == 43 && p.valid_values());
        Arc::new(Self {
            path,
            data: Mutex::new(State {
                rows,
                ..Default::default()
            }),
            writer: Default::default(),
            learning: Arc::new(Semaphore::new(1)),
            estimating: Arc::new(Semaphore::new(1)),
            estimate_waiters: Semaphore::new(4),
            learned: tokio::sync::Notify::new(),
        })
    }

    // One read-only library walk per player, independently of interactive
    // starts and playback. Queued panels hold no playlist snapshots.
    pub(super) async fn estimate_slot(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let _waiting = self.estimate_waiters.try_acquire().ok()?;
        self.estimating.clone().acquire_owned().await.ok()
    }

    pub(super) fn get(&self, key: &str, duration: f64) -> Option<Profile> {
        let id = id(key);
        self.data.lock().lookup(&id, duration)
    }

    pub(in crate::engine) fn edge_hint(
        &self,
        key: &str,
        duration: f64,
        intro: bool,
    ) -> Option<f64> {
        self.get(key, duration)
            .and_then(|p| if intro { p.intro } else { p.outro })
            .map(|v| f64::from(v) / 10.)
    }

    pub(super) fn insert(&self, key: &str, duration: f64, profile: Profile) {
        self.update(key, duration, profile, |_| false);
    }

    // Register before reading the index. A compatible result may already
    // exist or arrive while an album waits for its decoder budget.
    pub(super) async fn wait_for_playback(&self, key: &str, duration: f64) -> Profile {
        let id = id(key);
        loop {
            let learned = self.learned.notified();
            if let Some(profile) = self.data.lock().lookup(&id, duration) {
                return profile;
            }
            learned.await;
        }
    }

    // Playback can finish between a cache miss and the end of a library
    // search or scan. Keep its exact edges in both the index and this sort.
    pub(super) fn fill(&self, key: &str, duration: f64, profile: Profile) -> Profile {
        self.update(key, duration, profile, |old| {
            profile.measurement_version == 0 || old.playback_ready(duration)
        })
    }

    fn update(
        &self,
        key: &str,
        duration: f64,
        profile: Profile,
        keep: impl FnOnce(Profile) -> bool,
    ) -> Profile {
        if !profile.valid_values() || key.is_empty() {
            return profile;
        }
        let id = id(key);
        let mut state = self.data.lock();
        if let Some(saved) = state.lookup(&id, duration).filter(|old| keep(*old)) {
            return saved;
        }
        let seconds = if profile.source_seconds != 0 {
            profile.source_seconds
        } else {
            duration.round() as u32
        };
        let row = (
            seconds,
            Profile {
                source_seconds: 0,
                ..profile
            },
        );
        if state.rows.get(&id) == Some(&row) {
            return profile;
        }
        if state.rows.len() >= LIMIT && !state.rows.contains_key(&id) {
            // Evict a small batch to amortize pruning without tracking listening history.
            let remove: Vec<_> = state.rows.keys().take(250).cloned().collect();
            for key in remove {
                state.rows.remove(&key);
            }
        }
        state.rows.insert(id, row);
        state.dirty = true;
        drop(state);
        self.learned.notify_waiters();
        profile
    }

    // Serialize writes outside both the audio callbacks and the engine lock.
    // The blocking task owns the writer permit even if its caller is cancelled.
    pub(crate) async fn flush(self: &Arc<Self>, force: bool) {
        let writer = if force {
            self.writer.clone().lock_owned().await
        } else if let Ok(guard) = self.writer.clone().try_lock_owned() {
            guard
        } else {
            return;
        };
        {
            let state = self.data.lock();
            if !state.dirty
                || (!force && state.last_write.is_some_and(|t| t.elapsed().as_secs() < 15))
            {
                return;
            }
        }
        let db = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _writer = writer;
            let rows = {
                let mut s = db.data.lock();
                s.dirty = false;
                s.last_write = Some(Instant::now());
                s.rows.clone()
            };
            if store::write_compact_json(&db.path, &rows).is_err() {
                db.data.lock().dirty = true;
            }
        })
        .await;
    }

    pub(crate) async fn shutdown(self: &Arc<Self>) {
        let _guard = self.learning.acquire().await;
        self.flush(true).await;
    }

    pub(in crate::engine) fn capture(
        &self,
        key: &str,
        seconds: f64,
    ) -> Option<super::samples::Capture> {
        // A stream can acquire a verified duration only at EOF. Keep the
        // bounded windows until then and validate them in learn().
        (seconds <= 0.
            || !self
                .get(key, seconds)
                .is_some_and(|p| p.playback_ready(seconds)))
        .then(super::samples::Capture::new)
    }

    #[cfg(test)]
    pub(super) fn learn(self: &Arc<Self>, key: String, seconds: f64, pcm: super::samples::Capture) {
        self.learn_with(key, seconds, pcm, |_| {});
    }

    pub(in crate::engine) fn learn_with(
        self: &Arc<Self>,
        key: String,
        seconds: f64,
        pcm: super::samples::Capture,
        learned: impl FnOnce(&str) + Send + 'static,
    ) {
        if !pcm.complete(seconds)
            || self
                .get(&key, seconds)
                .is_some_and(|p| p.playback_ready(seconds))
        {
            return;
        }
        let Ok(permit) = self.learning.clone().try_acquire_owned() else {
            return;
        };
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let old = db.get(&key, seconds);
            if old.is_some_and(|p| p.playback_ready(seconds)) {
                return;
            }
            let mut profile = pcm.profile(seconds, old);
            if !profile.detailed()
                && let Some(old) = old
            {
                if profile.tail.is_none() {
                    return;
                }
                // A quiet opening can leave only the ending measurable.
                profile.head = profile.head.or(old.head);
                profile.intro = profile.intro.or(old.intro);
                profile.bpm = profile.bpm.or(old.bpm);
                profile.key = profile.key.or(old.key);
            }
            db.insert(&key, seconds, profile);
            learned(&key);
        });
    }
}
