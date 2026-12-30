//! Prepare plans, not five pairs of open decoders. Each task follows one
//! ordered edge of the predicted queue until either end changes.
use super::*;
use crate::{
    audio::crossfade::{CueHints, PairInputs, PreparedPair, Reference, render_cached_pair},
    media::Cached,
};
use std::sync::Weak;

mod edge;
mod lane;
mod standby;

#[derive(PartialEq, Clone)]
struct Pair {
    keys: [String; 2],
    intro: f64,
    outro: f64,
    reference: Option<Reference>,
    normalize: bool,
    deep_entry: bool,
}

impl Pair {
    fn new(a: &Value, b: &Value, hints: CueHints, normalize: bool) -> Self {
        let mark = |x: f64| if (0.15..=24.).contains(&x) { x } else { 0. };
        Self {
            keys: [a, b].map(|r| url_key(string(r, "url"))),
            intro: mark(hints.intro),
            outro: mark(hints.outro),
            reference: hints.reference,
            normalize,
            deep_entry: hints.deep_entry,
        }
    }

    fn gain_options(&self, cache: &Cache) -> [Option<f64>; 2] {
        if self.normalize {
            self.keys.each_ref().map(|key| cache.gain(key))
        } else {
            [Some(0.); 2]
        }
    }

    fn gains(&self, cache: &Cache) -> Option<[f64; 2]> {
        let [a, b] = self.gain_options(cache);
        Some([a?, b?])
    }

    fn available(&self, cache: &Cache) -> bool {
        self.gains(cache).is_some() && self.keys.iter().all(|k| cache.file(k).is_some())
    }
}

fn files_match(files: &[Weak<crate::media::CacheFile>; 2], key: &Pair, cache: &Cache) -> bool {
    key.keys.iter().zip(files).all(|(k, f)| {
        cache
            .file(k)
            .is_some_and(|c| Arc::as_ptr(&c.path) == f.as_ptr())
    })
}

impl PairInputs {
    fn valid(&self, key: &Pair, cache: &Cache) -> bool {
        key.gains(cache) == Some(self.gains) && files_match(&self.files, key, cache)
    }
}

// A failed loudness pass is a real attempted input too. Do not retry
// on every UI update, but re-enable the edge when a file or gain changes.
struct Attempt {
    files: [Weak<crate::media::CacheFile>; 2],
    gains: [Option<f64>; 2],
}

impl Attempt {
    fn new(a: &Cached, b: &Cached, key: &Pair, cache: &Cache) -> Self {
        Self {
            files: [&a.path, &b.path].map(Arc::downgrade),
            gains: key.gain_options(cache),
        }
    }

    fn valid(&self, key: &Pair, cache: &Cache) -> bool {
        self.gains == key.gain_options(cache) && files_match(&self.files, key, cache)
    }
}

struct Ready {
    prepared: Arc<PreparedPair>,
}

impl Ready {
    fn valid(&self, key: &Pair, cache: &Cache) -> bool {
        self.prepared
            .inputs
            .as_ref()
            .is_some_and(|inputs| inputs.valid(key, cache))
    }
}

struct Job {
    key: Pair,
    attempted: Arc<OnceLock<Attempt>>,
    result: Arc<OnceLock<Ready>>,
    task: tokio::task::JoinHandle<()>,
    alive: Arc<()>,
}

impl Job {
    fn reusable(&self, key: &Pair, cache: &Cache, paused: bool) -> bool {
        if self.key != *key {
            return false;
        }
        if let Some(ready) = self.result.get() {
            return ready.valid(key, cache);
        }
        if paused {
            return false;
        }
        // A failed analysis of the *same* inputs is terminal, but a replaced
        // cache file or newly measured gain makes it eligible again.
        !self.task.is_finished()
            || self
                .attempted
                .get()
                .is_some_and(|inputs| inputs.valid(key, cache))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// One confirmed live pair, even while its downloads are still in
// progress. The exact ending and incoming PCM are checked again when
// replayed; a known cache identity/gain stamp must also remain valid.
struct Retained {
    key: Pair,
    epoch: u64,
    prepared: Arc<PreparedPair>,
}

#[derive(Default)]
pub(super) struct Pairs {
    jobs: Vec<Job>,
    standby: Option<standby::Preview>,
    // A small verified history covers quick Next/Previous without pinning
    // decoders or downloads. Pending, obsolete tasks are never retained.
    recent: Vec<Job>,
    retained: Option<Retained>,
    previous: Option<(Pair, Ready)>,
    live: Option<(u64, [String; 2], Weak<()>)>,
    lane: Arc<lane::Lane>,
}

impl Pairs {
    pub(super) fn clear(&mut self) {
        self.jobs.clear();
        self.standby = None;
        self.recent.clear();
        self.retained = None;
        self.previous = None;
        self.live = None;
    }

    pub(super) fn pause(&mut self) {
        self.jobs.retain(|job| job.result.get().is_some());
        self.standby.take_if(|job| job.pending());
        self.live = None;
    }
}

impl Engine {
    pub(crate) fn prepared_mix(
        &self,
        a: &Value,
        b: &Value,
        hints: CueHints,
    ) -> Option<Arc<PreparedPair>> {
        if hints.preserve_edges {
            return None;
        }
        let key = Pair::new(a, b, hints, self.s["normalize"] == true);
        let queue = &self.endings.1;
        if let Some(saved) = &queue.retained
            && saved.epoch == self.track_epoch
            && saved.key == key
            && saved
                .prepared
                .inputs
                .as_ref()
                .is_none_or(|i| i.valid(&key, &self.cache))
        {
            return Some(saved.prepared.clone());
        }
        // A Previous operation changes the track epoch. Unlike a retained
        // in-flight stream, the one prior verified recording pair survives it.
        if let Some((saved, ready)) = &queue.previous
            && *saved == key
            && ready.valid(&key, &self.cache)
        {
            return Some(ready.prepared.clone());
        }
        queue.jobs.iter().chain(&queue.recent).find_map(|job| {
            let ready = job.result.get()?;
            (job.key == key && ready.valid(&key, &self.cache)).then(|| ready.prepared.clone())
        })
    }

    pub(in crate::engine::playback) fn pair_unavailable(&self, old: &Entry, next: &Entry) -> bool {
        let hints = CueHints {
            intro: self.mix_intro(next),
            outro: self.current_outro(),
            reference: self.reference_for(old, next),
            deep_entry: super::super::crossfade::deep_entry(old, next),
            ..Default::default()
        };
        let key = Pair::new(&old.meta, &next.meta, hints, self.s["normalize"] == true);
        self.prepared_mix(&old.meta, &next.meta, hints).is_some()
            || self.endings.1.jobs.iter().any(|job| {
                job.key == key
                    && job.task.is_finished()
                    && job.result.get().is_none()
                    && job
                        .attempted
                        .get()
                        .is_some_and(|attempt| attempt.valid(&key, &self.cache))
            })
    }

    // A real fixed-gain playback plan is stronger evidence than the
    // speculative preview. Reuse its exact PCM fingerprint on a seek
    // only while the same cache files, gains and pair still own the job.
    pub(in crate::engine) fn remember_pair(
        &mut self,
        a: &Value,
        b: &Value,
        hints: CueHints,
        prepared: Arc<PreparedPair>,
    ) {
        let key = Pair::new(a, b, hints, self.s["normalize"] == true);
        let queue = &mut self.endings.1;
        let job = queue.jobs.iter_mut().find(|j| j.key == key);
        // Only the plan's actual decoders can establish provenance. A
        // speculative worker's attempted inputs may be completely different.
        let stamped = prepared.inputs.is_some();
        if prepared
            .inputs
            .as_ref()
            .is_some_and(|i| !i.valid(&key, &self.cache))
        {
            return;
        }
        queue.retained = Some(Retained {
            key,
            epoch: self.track_epoch,
            prepared: prepared.clone(),
        });
        if stamped && let Some(job) = job {
            job.task.abort();
            job.alive = Arc::new(());
            job.result = Arc::new(OnceLock::from(Ready { prepared }));
        }
    }

    // Keep only the last confirmed, stamped handoff across track epochs.
    // An unverified stream must still be scoped to its playback occurrence.
    pub(in crate::engine) fn remember_previous_pair(
        &mut self,
        a: &Value,
        b: &Value,
        hints: CueHints,
        prepared: Arc<PreparedPair>,
    ) {
        let key = Pair::new(a, b, hints, self.s["normalize"] == true);
        let ready = Ready { prepared };
        if ready.valid(&key, &self.cache) {
            self.endings.1.previous = Some((key, ready));
        }
    }

    // Live never waits for a speculative planner. Drop pending work for
    // this ordered edge and prevent respawning it while the live future
    // owns the guard, without discarding a completed result.
    pub(in crate::engine) fn prioritize_live_pair(&mut self, a: &Value, b: &Value) -> Arc<()> {
        let keys = [a, b].map(|r| url_key(string(r, "url")));
        let queue = &mut self.endings.1;
        queue
            .jobs
            .retain(|job| job.key.keys != keys || job.result.get().is_some());
        let guard = Arc::new(());
        queue.live = Some((self.generation, keys, Arc::downgrade(&guard)));
        guard
    }

    pub(super) fn prepare_pairs(&mut self, next: &[Entry]) {
        if self.s["crossfade_gapless"] == false
            || self.s["crossfade_seconds"].as_u64().unwrap_or_default() == 0
        {
            self.endings.1.clear();
            return;
        }
        if self.immediate().is_some() {
            // The imminent request owns the network. Keep completed plans
            // for the next prediction instead of discarding all of them.
            self.endings.1.pause();
            return;
        }
        if self
            .endings
            .1
            .retained
            .as_ref()
            .is_some_and(|p| p.epoch != self.track_epoch)
        {
            self.endings.1.retained = None;
        }
        let mut previous = std::mem::take(&mut self.endings.1.jobs);
        let mut standby = self.endings.1.standby.take();
        previous.append(&mut self.endings.1.recent);
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let normalize = self.s["normalize"] == true;
        for (index, (from, b)) in std::iter::once(current)
            .chain(next.iter())
            .zip(next.iter().take(music::MAX_PREFETCH))
            .enumerate()
        {
            if index == 0 && self.auto_successor().is_some_and(|item| item.id == b.id) {
                // The selected pair carries its own verified plan.
                self.endings.1.retained = None;
                continue;
            }
            let position = if index == 0 {
                self.position
            } else {
                from.resume_at
            };
            if [from, b].iter().any(|e| e.audio_key() != e.key())
                || b.resume_at != 0.
                || b.heard != 0.
                // These handoffs cannot use a precomputed full edge plan.
                || super::super::crossfade::protect_request_intro(b, self.display_duration(&b.meta,Some(b)).unwrap_or_default())
                || from.is_request() && !matches!(from.origin, Origin::Test)
                    && from.heard + (self.display_duration(&from.meta,Some(from)).unwrap_or_default() - position).max(0.) <= REFUND_BEFORE + 0.4
                || from.audio_key() == b.audio_key()
            {
                if index == 0 {
                    self.endings.1.retained = None;
                }
                continue;
            }
            let hints = CueHints {
                intro: self.mix_intro(b),
                outro: if index == 0 {
                    self.current_outro()
                } else {
                    self.mix_outro(from)
                },
                reference: self.reference_for(from, b),
                deep_entry: super::super::crossfade::deep_entry(from, b),
                ..Default::default()
            };
            let key = Pair::new(&from.meta, &b.meta, hints, normalize);
            let queue = &mut self.endings.1;
            if index == 0 && queue.retained.as_ref().is_some_and(|p| p.key != key) {
                queue.retained = None;
            }
            if queue
                .previous
                .as_ref()
                .is_some_and(|(saved, ready)| *saved == key && ready.valid(&key, &self.cache))
            {
                // No speculative worker is needed for the previous pair.
                continue;
            }
            if index == 0
                && self.cache.preview_failed(&key.keys[1])
                && !self.cache.preview_failed(&key.keys[0])
            {
                queue.standby = standby
                    .take()
                    .filter(|job| job.matches(&key, self.track_epoch, b));
                if queue.standby.is_none() && !self.paused && !self.draining {
                    queue.standby = standby::Preview::start(
                        key,
                        self.track_epoch,
                        b,
                        &queue.lane,
                        self.cache.clone(),
                        self.events.state_sender(),
                    );
                }
                continue;
            }
            if queue.jobs.iter().any(|j| j.key == key)
                || key.keys.iter().any(|k| self.cache.preview_failed(k))
            {
                continue;
            }
            if let Some(i) = previous
                .iter()
                .position(|j| j.reusable(&key, &self.cache, self.paused))
            {
                queue.jobs.push(previous.remove(i));
                continue;
            }
            if self.paused
                || queue
                    .live
                    .as_ref()
                    .is_some_and(|(generation, keys, guard)| {
                        *generation == self.generation
                            && *keys == key.keys
                            && guard.strong_count() > 0
                    })
            {
                continue;
            }
            let result = Arc::new(OnceLock::new());
            let attempted = Arc::new(OnceLock::new());
            let alive = Arc::new(());
            let ready = key.clone();
            let cache = self.cache.clone();
            let work = prepare_pair(
                self.cache.clone(),
                queue
                    .lane
                    .register(&alive, &key.keys[0], move || ready.available(&cache)),
                key.clone(),
                attempted.clone(),
                result.clone(),
                Arc::downgrade(&alive),
                self.events.state_sender(),
            );
            let changed = self.changed.clone();
            let task = tokio::spawn(async move {
                work.await;
                // Refresh the prediction after file/gain preparation has
                // finished, including a terminal failure with known inputs.
                changed.notify_one();
            });
            queue.jobs.push(Job {
                key,
                attempted,
                result,
                task,
                alive,
            });
        }
        // Recently removed ready edges are useful when the user jumps back
        // or reorders the queue. They never hold cache files open. Bound
        // retained audio (a retimed overlap may contain several MiB).
        let queue = &mut self.endings.1;
        queue.lane.reorder(
            queue
                .standby
                .iter()
                .map(|s| &s.alive)
                .chain(queue.jobs.iter().map(|j| &j.alive)),
        );
        queue.recent = previous
            .into_iter()
            .filter(|j| {
                j.result.get().is_some_and(|r| r.valid(&j.key, &self.cache))
                    && !queue.jobs.iter().any(|active| active.key == j.key)
                    && j.key.normalize == normalize
            })
            .take(3)
            .collect();
        if next.is_empty() {
            queue.retained = None;
        }
    }
}

async fn prepare_pair(
    cache: Arc<Cache>,
    ticket: lane::Ticket,
    key: Pair,
    attempted: Arc<OnceLock<Attempt>>,
    result: Arc<OnceLock<Ready>>,
    alive: Weak<()>,
    state: tokio::sync::watch::Sender<()>,
) {
    // Wait for the ordinary lookahead downloads; never open a network
    // stream for a speculative pair. Cached files must also have gains
    // when normalization is enabled (including after a quick seek/back).
    let wait = |k: &str| {
        let cache = cache.clone();
        let normalize = key.normalize;
        let k = k.to_owned();
        async move {
            drop(cache.preview_file(&k).await.ok_or(())?);
            Ok::<_, ()>(!normalize || cache.ensure_cached_gain(&k).await)
        }
    };
    let (permit, inputs, a, b, slot) = loop {
        let (left, right) = if key.available(&cache) {
            (true, true)
        } else {
            ticket.defer();
            tokio::select! {
                _ = ticket.recheck() => continue,
                both = async { tokio::try_join!(wait(&key.keys[0]), wait(&key.keys[1])) } => match both {
                    Ok(ready) => ready,
                    Err(()) => {
                        let _ = state.send(());
                        return;
                    }
                },
            }
        };
        if !left || !right {
            if let (Some(a), Some(b)) = (cache.file(&key.keys[0]), cache.file(&key.keys[1])) {
                let attempt = Attempt::new(&a, &b, &key, &cache);
                // A concurrent gain completion may have made this edge ready.
                if attempt.gains.iter().any(Option::is_none) {
                    let _ = attempted.set(attempt);
                    return;
                }
            }
            continue;
        }
        // All prerequisites are ready. No unconditional one-second debounce
        // for cached successors; the single planner and analysis lane bound work.
        ticket.acquire().await;
        let slot = cache.analysis_slot().await;
        // A loudness pass can hold every slot while the queue changes.
        if !ticket.claim() {
            ticket.defer();
            continue;
        }
        // A copy can have been evicted while awaiting the other file or
        // decoder slot. Release both permits and wait for the new copy.
        if let (Some(gains), Some(a), Some(b)) = (
            key.gains(&cache),
            cache.file(&key.keys[0]),
            cache.file(&key.keys[1]),
        ) {
            let inputs = PairInputs::new([&a.path, &b.path], gains);
            let _ = attempted.set(Attempt {
                files: inputs.files.clone(),
                gains: inputs.gains.map(Some),
            });
            break (ticket, inputs, a, b, slot);
        }
        ticket.defer();
    };
    let cue_file = b.path.clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let decode = async {
        let left = edge::outgoing(&permit, a, inputs.gains[0]).await?;
        let right = edge::Opening::read(b, inputs.gains[1]).await?;
        Some((left, right))
    };
    let Ok(Some(((tail, duration), opening))) = tokio::time::timeout_at(deadline, decode).await
    else {
        return;
    };
    let incoming = opening.finish(&permit, &key.keys[1], deadline).await;
    drop(slot);
    let span = incoming.span;
    let hints = CueHints {
        intro: key.intro,
        outro: key.outro,
        incoming_seconds: span,
        reference: key.reference,
        deep_entry: key.deep_entry,
        ..Default::default()
    };
    // An in-flight blocking render cannot be aborted. Keep the one-worker
    // permit with it, and publish only to this job's private result cell.
    let _ = tokio::task::spawn_blocking(move || {
        if alive.strong_count() == 0 {
            return;
        }
        let head = incoming.bytes();
        let cues = (hints.deep_entry && hints.reference.is_none() && span >= 45.)
            .then(|| cue_file.cue_index(head, inputs.gains[1]))
            .flatten();
        if let Some(plan) =
            render_cached_pair(&tail, head, duration, hints, cues.as_deref(), || {
                alive.strong_count() > 0
            })
            && let Some(prepared) = PreparedPair::new(plan, &tail, head)
            && alive.strong_count() > 0
        {
            let _ = result.set(Ready {
                prepared: Arc::new(prepared.with_inputs(Some(inputs))),
            });
            // Push the new descriptor immediately, without a second
            // decoder, browser poll or speculative playback wake.
            let _ = state.send(());
        }
        if alive.strong_count() > 0 {
            incoming.pass(&permit);
        }
    })
    .await;
}

#[cfg(test)]
mod tests;
