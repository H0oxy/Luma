//! Cancellable analysis and reversible ordering of a personal playlist.
mod analysis;
mod native;
mod parallel;
mod profiles;
mod ranges;
mod samples;
mod segments;
pub(crate) use profiles::Profiles;
pub(super) use samples::Capture;
#[cfg(test)]
mod tests;

use super::*;
#[cfg(test)]
use analysis::arrange;
use analysis::{Profile, measure};
use futures_util::{StreamExt, stream};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Weak,
};
use tokio::{task::AbortHandle, time::timeout};

const SCAN_BUDGET: Duration = Duration::from_secs(40);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MixSources {
    Saved,
    Local,
    Allowed,
}

#[derive(Default)]
pub(super) struct Job {
    id: u64,
    pid: String,
    state: &'static str,
    analysis_only: bool,
    deferred: usize,
    waiting: HashMap<String, Vec<usize>>,
    measured: usize,
    total: usize,
    processed: usize,
    analyzed: usize,
    estimated_end: Option<Instant>,
    seconds_per_scan: Option<f64>,
    result_pid: String,
    error: Option<&'static str>,
    task: Option<AbortHandle>,
    // Passive waiting must leave the scanner available to a new selection.
    follow: Option<AbortHandle>,
    // Also keep incomplete measurements until the next playlist job.
    source: Weak<Vec<Value>>,
    measurements: Arc<Vec<Profile>>,
    // Recover completed enabled mixes from their saved original slots.
    // Never persist a failed lookup as a measurement.
    completed: HashMap<String, u64>,
    // Retain a single permutation, never another copy of every playlist.
    ranking: Option<Ranking>,
}

struct Ranking {
    input: u64,
    slots: Arc<Vec<usize>>,
    profiles: Arc<Vec<Profile>>,
}

// Even when some links are deferred, an identical set of profiles can
// reuse the last order. Include the recording sequence as well as credits.
fn ranking_key(rows: &[Value], source: u64) -> u64 {
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    for row in rows {
        row["row_id"].hash(&mut hash);
        row["artist"].hash(&mut hash);
    }
    hash.finish()
}

impl Ranking {
    fn apply(
        &self,
        input: u64,
        rows: &[Value],
        profiles: &[Profile],
    ) -> Option<(Vec<Value>, Vec<usize>)> {
        if input != self.input
            || rows.len() != self.slots.len()
            || profiles != self.profiles.as_slice()
        {
            return None;
        }
        let mixed = self
            .slots
            .iter()
            .map(|&i| profiles[i].annotate(rows[i].clone()))
            .collect();
        Some((mixed, self.slots.as_ref().clone()))
    }
}

impl Job {
    pub(super) fn restore(&mut self, lib: &Library, settings: &Value) {
        for list in &lib.lists {
            let Some(rows) = list.completed_mix_rows() else {
                continue;
            };
            // Older versions saved the permutation, but no scan marker.
            if rows
                .iter()
                .filter(|row| Profile::stored(row).is_some_and(Profile::useful))
                .nth(1)
                .is_some()
            {
                self.completed
                    .insert(list.id.clone(), scan_key(rows, settings));
            }
        }
    }

    fn estimate(&mut self, start: Instant, now: Instant, samples: usize) {
        let left = self.total - self.processed;
        if samples > 0 {
            let rate = (now - start).as_secs_f64() / samples as f64;
            if samples >= 3 && rate >= 0.05 {
                self.seconds_per_scan = Some(rate);
            }
            if left > 0 {
                self.estimated_end = now.checked_add(Duration::from_secs_f64(rate * left as f64));
            }
        }
    }

    fn remaining(&self, now: Instant) -> Option<u64> {
        if self.state != "running" || self.processed >= self.total {
            return None;
        }
        let left = self.estimated_end?.checked_duration_since(now)?;
        Some(left.as_secs_f64().ceil() as u64)
    }

    fn fail(&mut self, message: &'static str) {
        self.state = "error";
        self.error = Some(message);
        self.task = None;
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(task) = self.follow.take() {
            task.abort();
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

// Measurements refer to exact source slots. A metadata lookup may replace
// the backing vector without changing which recordings occupy those slots.
fn same_order(current: &[Value], source: &[Value]) -> bool {
    std::ptr::eq(current, source)
        || current.len() == source.len()
            && current
                .iter()
                .zip(source)
                .all(|(a, b)| a["url"] == b["url"] && a["row_id"] == b["row_id"])
}

fn scan_settings(settings: &Value) -> Value {
    json!({"music_sites":settings["music_sites"],"music_proxy":settings["music_proxy"]})
}

// Applying and restoring an order both replace the original Arc. Ignore
// cosmetic metadata, but retry missing rows after an edit or route change.
fn scan_key<'a>(rows: impl IntoIterator<Item = &'a Value>, settings: &Value) -> u64 {
    let mut hash = DefaultHasher::new();
    analysis::MEASUREMENT_VERSION.hash(&mut hash);
    settings["music_sites"].hash(&mut hash);
    settings["music_proxy"].hash(&mut hash);
    for row in rows {
        string(row, "url").hash(&mut hash);
        (duration(row).round() as u32).hash(&mut hash);
    }
    hash.finish()
}

// The panel reviews source slots, not the global library revision. Playback
// advances, cover changes and edits to the unselected tail must not expire it.
// Keep provider settings out of this value and preserve all 64 bits in JS.
fn link_plan(rows: &[Value]) -> String {
    let mut tag = DefaultHasher::new();
    for row in rows {
        row["url"].hash(&mut tag);
        row["row_id"].hash(&mut tag);
    }
    format!("{:016x}", tag.finish())
}

// Limit the analysis to the first complete tracks in the original order.
fn analysis_count(rows: &[Value], scope: &str) -> Option<usize> {
    let count = match scope {
        "" | "all" => rows.len(),
        hours if hours.ends_with("h") => {
            let budget = hours.strip_suffix("h")?.parse::<f64>().ok()? * 3600.;
            if !budget.is_finite() || budget <= 0. {
                return None;
            }
            let (sum, known) = rows
                .iter()
                .map(duration)
                .filter(|s| *s > 0.)
                .fold((0., 0usize), |(sum, n), s| (sum + s, n + 1));
            let average = if known > 0 { sum / known as f64 } else { 240. };
            let mut used = 0.;
            rows.iter()
                .take_while(|row| {
                    let seconds = duration(row);
                    used += if seconds > 0. { seconds } else { average };
                    used <= budget
                })
                .count()
        }
        tracks => {
            let count = tracks.parse::<usize>().ok()?;
            if count == 0 {
                return None;
            }
            rows.len().min(count)
        }
    };
    Some(count)
}

fn arrange_prefix(
    rows: &[Value],
    profiles: &[Profile],
    keys: &[String],
    stop: &dyn Fn() -> bool,
) -> Option<(Vec<Value>, Vec<usize>)> {
    // Keep the full length visible so a prefix is never treated as a loop.
    let count = keys.len();
    let (mut mixed, mut order) =
        analysis::arrange_from_slots(rows, &profiles[..count], keys, None, stop)?;
    mixed.extend_from_slice(&rows[count..]);
    order.extend(count..rows.len());
    Some((mixed, order))
}

// A command holds only shared list snapshots. Canonicalization, reading
// the numeric index and matching older annotations all run off the engine lock.
struct Measurements {
    db: Arc<Profiles>,
    lists: Vec<Arc<Vec<Value>>>,
}

impl Measurements {
    fn lookup(
        self,
        rows: &[Value],
        keys: &[String],
        pending: impl IntoIterator<Item = usize>,
        learn: bool,
        stop: &dyn Fn() -> bool,
        mut hit: impl FnMut(usize, Profile),
    ) -> Vec<usize> {
        let annotation = |i: usize, profile| {
            if learn {
                self.db.fill(&keys[i], duration(&rows[i]), profile)
            } else {
                profile
            }
        };
        let mut missing = Vec::new();
        for (n, i) in pending.into_iter().enumerate() {
            if n % 64 == 0 && stop() {
                return missing;
            }
            if let Some(profile) = self.db.get(&keys[i], duration(&rows[i])) {
                hit(i, profile);
            } else if let Some(profile) = Profile::stored(&rows[i]) {
                hit(i, annotation(i, profile));
            } else {
                missing.push(i);
            }
        }
        if !missing.is_empty() && !self.lists.is_empty() {
            let shared = reuse(self.lists, rows, keys, &missing, stop);
            if !shared.is_empty() {
                let mut found = HashSet::with_capacity(shared.len());
                for (i, profile) in shared {
                    hit(i, annotation(i, profile));
                    found.insert(i);
                }
                missing.retain(|i| !found.contains(i));
            }
        }
        missing
    }

    fn profiles(self, rows: &[Value], keys: &[String], stop: &dyn Fn() -> bool) -> Vec<Profile> {
        let mut profiles = vec![Profile::default(); keys.len()];
        self.lookup(rows, keys, 0..keys.len(), false, stop, |i, p| {
            profiles[i] = p
        });
        profiles
    }
}

struct SavedMix {
    ordered: (Vec<Value>, Vec<usize>),
    profiles: Vec<Profile>,
}

async fn saved_mix(
    saved: Measurements,
    source: &Arc<Vec<Value>>,
    count: usize,
    slots: Option<Arc<Vec<usize>>>,
) -> Option<SavedMix> {
    let rows = source.clone();
    parallel::rank(move |stop| {
        let keys = store::track_keys(&rows[..count]);
        if stop() {
            return None;
        }
        let profiles = saved.profiles(&rows, &keys, stop);
        let ordered = if let Some(slots) = slots {
            analysis::arrange_from_slots(&rows, &profiles, &keys, Some(&slots), stop)?
        } else {
            arrange_prefix(&rows, &profiles, &keys, stop)?
        };
        Some(SavedMix { ordered, profiles })
    })
    .await
    .ok()?
}

impl Engine {
    fn measurements(&self) -> Measurements {
        Measurements {
            db: self.profiles.clone(),
            lists: self
                .lib
                .lists
                .iter()
                .map(|list| list.tracks.clone())
                .collect(),
        }
    }

    // A preview uses the original playlist recording from the beginning.
    // Match playback's edge range and keep a stronger playlist annotation.
    pub(crate) fn playlist_edge_hint(&self, row: &Value, intro: bool) -> f64 {
        let key = url_key(string(row, "url"));
        let mark = row[if intro { "mix_intro" } else { "mix_outro" }].as_f64();
        [mark, self.profiles.edge_hint(&key, duration(row), intro)]
            .into_iter()
            .flatten()
            .filter(|v| (0.15..=24.).contains(v))
            .fold(0., f64::max)
    }

    #[cfg(test)]
    pub(crate) fn seed_test_profile(&self, row: &Value) {
        self.profiles.insert(
            &url_key(string(row, "url")),
            duration(row),
            Profile::stored(row).unwrap(),
        );
    }

    // Once per ranking change, one playlist at a time. Never start a
    // decoder or a catalogue request as a side effect of opening Luma.
    pub(crate) async fn refresh_smart_mixes(inner: Shared) {
        let pending: Vec<_> = inner
            .lock()
            .lib
            .lists
            .iter()
            .filter(|list| list.needs_mix_refresh())
            .map(|list| list.id.clone())
            .collect();
        for pid in pending {
            let (source, db, slots) = {
                let mut e = inner.lock();
                if e.lib.save_error().is_some() {
                    return;
                }
                if !e.lib.get(&pid).is_some_and(|p| p.needs_mix_refresh())
                    || e.enable_reference_mix(&pid) > 0
                {
                    continue;
                }
                let list = e.lib.get(&pid).unwrap();
                (list.tracks.clone(), e.measurements(), list.original_slots())
            };
            let Some(mix) = saved_mix(db, &source, source.len(), slots).await else {
                continue;
            };
            let mut e = inner.lock();
            if e.lib.save_error().is_none()
                && e.lib
                    .get(&pid)
                    .is_some_and(|p| p.needs_mix_refresh() && same_order(&p.tracks, &source))
            {
                e.publish_mix(&pid, &source, mix.ordered, &mix.profiles);
            }
        }
    }

    fn mix_focus(&self, pid: &str) -> Option<store::MixFocus> {
        let playing = self.playing_in(pid);
        if !playing.is_empty() {
            return Some(store::MixFocus::Playing(playing.to_owned()));
        }
        let (song, _) = self.resume.as_ref()?;
        let (list, next) = self.lib.peek()?;
        (list.id == pid && song.playlist_id() == Some(pid) && song.matches_row(&list.tracks[next]))
            .then_some(store::MixFocus::Resume(next))
    }

    // Callers validate the sequence under this same engine lock.
    // Only re-annotate rows updated while the worker was sorting.
    fn publish_mix(
        &mut self,
        pid: &str,
        source: &Arc<Vec<Value>>,
        (mut tracks, order): (Vec<Value>, Vec<usize>),
        profiles: &[Profile],
    ) {
        let list = self.lib.get(pid).unwrap();
        let current = &list.tracks;
        let mut stale = 0;
        let mut incomplete = profiles.len() < source.len();
        if !Arc::ptr_eq(current, source) {
            for (row, &i) in tracks.iter_mut().zip(&order) {
                if current[i] != source[i] {
                    *row = if i >= profiles.len() {
                        current[i].clone()
                    } else {
                        if !store::same_mix_duration(
                            f64::from(profiles[i].source_seconds),
                            duration(&current[i]),
                        ) {
                            incomplete = true;
                            stale += usize::from(profiles[i].useful());
                        }
                        profiles[i].annotate(current[i].clone())
                    };
                }
            }
        }
        // Sorting available profiles while another list owns the scanner
        // must not mark unvisited rows as scanned across a restart.
        if incomplete {
            self.harmonic.completed.remove(pid);
        }
        if self.harmonic.pid == pid && self.harmonic.state == "running" {
            self.harmonic.analyzed = self.harmonic.analyzed.saturating_sub(stale);
            if self.harmonic.analysis_only {
                // Playback may have supplied a profile while the scan ran.
                self.harmonic.waiting.retain(|_, indices| {
                    indices.retain(|&i| !profiles[i].valid());
                    !indices.is_empty()
                });
                self.harmonic.deferred = self.harmonic.waiting.values().map(Vec::len).sum();
                self.harmonic.measured = tracks
                    .iter()
                    .take(profiles.len())
                    .filter(|row| Profile::stored(row).is_some())
                    .count();
                self.lib.update_measurements(pid, tracks);
                self.harmonic.source = Arc::downgrade(&self.lib.get(pid).unwrap().tracks);
                self.events.state_changed();
                return;
            }
        }
        let focus = self.mix_focus(pid);
        let pending = incomplete
            || !list.smart_mix()
                && profiles.iter().any(|p| !p.valid())
                && self.harmonic.completed.get(pid) != Some(&scan_key(current.iter(), &self.s));
        self.lib.apply_mix(pid, tracks, order, focus, pending);
        self.discard_stale_auto();
        self.wake();
    }

    // Only the last explicit selection can adopt future playback results.
    // A changed playlist invalidates the slot numbers. The shared index
    // still keeps the measurement for the next explicit pass.
    pub(super) fn apply_playback_measurement(inner: &Shared, key: &str) {
        let mut e = inner.lock();
        let job = &e.harmonic;
        if job.state != "waiting" || !job.waiting.contains_key(key) || e.lib.save_error().is_some()
        {
            return;
        }
        let pid = job.pid.clone();
        let Some(list) = e.lib.get(&pid) else { return };
        if !job.source.ptr_eq(&Arc::downgrade(&list.tracks)) {
            return;
        }
        let updates: Vec<_> = job.waiting[key]
            .iter()
            .filter_map(|&i| {
                let row = &list.tracks[i];
                let profile = e.profiles.get(key, duration(row))?;
                Some((i, profile.annotate(row.clone()), profile))
            })
            .collect();
        if updates.is_empty() {
            return;
        }
        let job = &mut e.harmonic;
        for (i, _, profile) in &updates {
            Arc::make_mut(&mut job.measurements)[*i] = *profile;
            job.measured += 1;
            job.analyzed += usize::from(profile.useful());
            job.deferred -= 1;
        }
        job.waiting
            .get_mut(key)
            .unwrap()
            .retain(|&i| !job.measurements[i].valid());
        if job.deferred == 0 {
            job.state = "done";
            if let Some(task) = job.follow.take() {
                task.abort();
            }
        }
        e.lib
            .update_measured_rows(&pid, updates.into_iter().map(|(i, row, _)| (i, row)));
        e.harmonic.source = Arc::downgrade(&e.lib.get(&pid).unwrap().tracks);
        e.events.state_changed();
        drop(e);
        let inner = inner.clone();
        tokio::spawn(async move {
            Library::flush_pending(&inner).await;
        });
    }

    pub fn harmonic_status(&self) -> Value {
        let j = &self.harmonic;
        // A failed library replacement leaves the mix in memory. Report
        // the failure until the standard Save again action succeeds.
        let error = if matches!(j.state, "done" | "waiting") {
            self.lib.save_error()
        } else {
            j.error
        };
        let state = if error.is_some() {
            "error"
        } else if j.id == 0
            || (j.state == "waiting"
                && !self
                    .lib
                    .get(&j.pid)
                    .is_some_and(|p| j.source.ptr_eq(&Arc::downgrade(&p.tracks))))
            || (j.state == "done"
                && !self
                    .lib
                    .get(&j.result_pid)
                    .is_some_and(|p| j.analysis_only || p.smart_mix()))
        {
            "idle"
        } else {
            j.state
        };
        let mut status = json!({
            "job": j.id, "pid":j.pid, "state":state,
            "analysis_only":j.analysis_only,"measured":j.measured,"deferred":j.deferred,
            "eta_seconds":j.remaining(Instant::now()),
            "total":j.total,"processed":j.processed,"analyzed":j.analyzed,"result_pid":j.result_pid
        });
        if let Some(reason) = error {
            status["error"] = json!(reason);
        }
        status
    }

    pub fn harmonic_cancel(&mut self, id: u64) -> Value {
        // After publication only the explicit off command restores the list.
        if id == self.harmonic.id
            && (self.harmonic.result_pid.is_empty() || self.harmonic.state == "waiting")
        {
            self.stop_harmonic();
        }
        self.harmonic_status()
    }

    pub fn stop_harmonic(&mut self) {
        if let Some(task) = self
            .harmonic
            .task
            .take()
            .or_else(|| self.harmonic.follow.take())
        {
            self.harmonic.state = "cancelled";
            self.harmonic.waiting.clear();
            task.abort();
        }
    }

    // A reference mix is already ordered. Re-enabling it must not shuffle
    // the pairs or compete with the background analyzer.
    pub(crate) fn enable_reference_mix(&mut self, pid: &str) -> usize {
        let Some(list) = self.lib.get(pid) else {
            return 0;
        };
        let count = list
            .tracks
            .windows(2)
            .filter(|rows| crate::audio::crossfade::Reference::pair(&rows[0], &rows[1]).is_some())
            .count();
        // An ordering upgrade must preserve the exported pairs too.
        // Applying the identity order updates only the version and
        // composes with the saved permutation used to turn the mix off.
        if count > 0 && (!list.smart_mix() || list.needs_mix_refresh()) {
            let focus = self.mix_focus(pid);
            let tracks = (*list.tracks).clone();
            let order = (0..tracks.len()).collect();
            self.lib.apply_mix(pid, tracks, order, focus, true);
            self.wake();
        }
        count
    }

    pub fn harmonic_off(&mut self, pid: &str) -> Value {
        if !self.lib.get(pid).is_some_and(|p| p.smart_mix()) {
            return json!({});
        }
        if self.harmonic.pid == pid
            && (self.harmonic.result_pid.is_empty() || self.harmonic.state == "waiting")
        {
            self.stop_harmonic();
        }
        let focus = self.mix_focus(pid);
        self.lib.restore_order(pid, focus);
        self.discard_stale_auto();
        self.wake();
        json!({})
    }

    fn publish_saved_mix(
        &mut self,
        pid: &str,
        source: &Arc<Vec<Value>>,
        mix: SavedMix,
    ) -> Result<(), Value> {
        if let Some(reason) = self.lib.save_error() {
            return Err(json!({"error":reason}));
        }
        if self.harmonic.task.is_some() && self.harmonic.pid == pid
            || self
                .lib
                .get(pid)
                .is_none_or(|p| p.smart_mix() || !same_order(&p.tracks, source))
        {
            return Err(
                json!({"error":crate::i18n::text("Плейлист изменился", "The playlist changed")}),
            );
        }
        self.publish_mix(pid, source, mix.ordered, &mix.profiles);
        Ok(())
    }

    #[cfg(test)]
    pub async fn harmonic_plan(
        inner: &Shared,
        pid: &str,
        scope: &str,
        sources: MixSources,
    ) -> Value {
        Self::plan_analysis(inner, pid, scope, sources, false).await
    }

    pub async fn plan_analysis(
        inner: &Shared,
        pid: &str,
        scope: &str,
        sources: MixSources,
        analysis_only: bool,
    ) -> Value {
        let unavailable =
            || json!({"error":crate::i18n::text("Оценка пока недоступна","Estimate unavailable")});
        let index = inner.lock().profiles.clone();
        let Some(slot) = index.estimate_slot().await else {
            return unavailable();
        };
        let (rows, saved, cache, rate, completed, sources, revision) = {
            let e = inner.lock();
            let Some(list) = e.lib.get(pid) else {
                return json!({"error":crate::i18n::text("Плейлист изменился","Playlist changed")});
            };
            (
                list.tracks.clone(),
                e.measurements(),
                e.cache.clone(),
                e.harmonic.seconds_per_scan,
                (
                    e.harmonic
                        .completed
                        .get(pid)
                        .copied()
                        .filter(|_| !analysis_only && !list.smart_mix()),
                    scan_settings(&e.s),
                    analysis_only,
                ),
                if e.harmonic.task.is_some() && e.harmonic.pid != pid {
                    MixSources::Saved
                } else {
                    sources
                },
                e.lib.rev,
            )
        };
        let scope = scope.to_owned();
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let mut plan =
                Self::estimate_mix(&rows, &scope, saved, &cache, rate, completed, sources);
            // Capture the revision with the rows. A later one could describe
            // an edit made while this estimate was running.
            if plan.get("link_plan").is_some() {
                plan["library_rev"] = json!(revision);
            }
            plan
        })
        .await
        .unwrap_or_else(|_| unavailable())
    }

    fn estimate_mix(
        rows: &[Value],
        scope: &str,
        mut saved: Measurements,
        cache: &Cache,
        rate: Option<f64>,
        (completed, settings, analysis_only): (Option<u64>, Value, bool),
        sources: MixSources,
    ) -> Value {
        let Some(count) = analysis_count(rows, scope) else {
            return json!({"error":crate::i18n::text("Некорректный лимит анализа","Invalid analysis limit")});
        };
        if count < 2 {
            return json!({"error":crate::i18n::text(
                "В этот лимит помещается меньше двух треков. Выберите больший лимит.",
                "Fewer than two tracks fit this limit. Choose a larger limit."
            )});
        }
        let reference = !analysis_only
            && rows
                .windows(2)
                .any(|p| crate::audio::crossfade::Reference::pair(&p[0], &p[1]).is_some());
        let saved_only = sources == MixSources::Saved;
        let mut links = 0;
        let mut deferred = 0;
        let mut useful = 0;
        let mut cached = count;
        let missing = if reference {
            0
        } else {
            let repeat = !saved_only
                && count == rows.len()
                && completed.is_some_and(|key| scan_key(rows.iter(), &settings) == key);
            // The repeat path reads the index and the current rows only.
            // Silent or missing rows do not turn into cache hits.
            if repeat {
                saved.lists.clear();
            }
            let keys = store::track_keys(&rows[..count]);
            let missing = saved.lookup(rows, &keys, 0..count, false, &|| false, |_, p| {
                useful += usize::from(p.useful());
            });
            cached -= missing.len();
            let mut scans = HashSet::new();
            for i in missing {
                let row = &rows[i];
                let key = &keys[i];
                let url = string(row, "url");
                let local = cache.file(key).is_some();
                if !local
                    && (music::fallback::youtube(url) || music::allow(url, &settings).is_err())
                {
                    deferred += 1;
                    continue;
                }
                if !local && sources != MixSources::Allowed {
                    deferred += 1;
                }
                if !repeat && !saved_only && scans.insert((key, duration(row).round() as u32)) {
                    links += usize::from(!local);
                }
            }
            if sources == MixSources::Local {
                scans.len() - links
            } else {
                scans.len()
            }
        };
        let (low, high) = rate.map_or((2., 12.), |rate| (rate * 0.6, rate * 2.));
        let mut plan = json!({"total":count,"cached":cached,"new_scans":missing,"deferred":deferred,
            "can_mix_saved":reference || useful>=2,"saved_only":saved_only,"link_scans":links,
            "eta_low":(missing as f64 * low).ceil() as u64,"eta_high":(missing as f64 * high).ceil() as u64,
            "estimated_duration":rows[..count].iter().any(|row| duration(row) <= 0.)});
        if sources == MixSources::Allowed && links > 0 {
            plan["link_plan"] = json!(link_plan(&rows[..count]));
        }
        plan
    }

    #[cfg(test)]
    pub async fn harmonic_enable(inner: &Shared, pid: &str) -> Value {
        Self::harmonic_enable_scope(inner, pid, "", None, None, MixSources::Allowed, false).await
    }

    pub async fn harmonic_enable_scope(
        inner: &Shared,
        pid: &str,
        scope: &str,
        expected_total: Option<usize>,
        expected_links: Option<&str>,
        sources: MixSources,
        analysis_only: bool,
    ) -> Value {
        let (source, saved, count) = {
            let mut e = inner.lock();
            let Some(list) = e.lib.get(pid) else {
                return json!({"error":crate::i18n::text("Плейлист изменился","Playlist changed")});
            };
            let Some(count) = analysis_count(&list.tracks, scope) else {
                return json!({"error":"Invalid playlist or analysis limit"});
            };
            if !analysis_only && list.smart_mix()
                || analysis_only
                    && (expected_total.is_none()
                        || sources == MixSources::Saved
                        || sources == MixSources::Allowed && expected_links.is_none())
                || expected_total.is_some_and(|expected| expected != count)
                || (sources == MixSources::Allowed
                    && expected_links.is_some_and(|tag| tag != link_plan(&list.tracks[..count])))
            {
                return json!({"plan_changed":true,"error":crate::i18n::text(
                    "Список треков для анализа изменился. Проверьте новую оценку.",
                    "The tracks selected for analysis changed. Review the new estimate."
                )});
            }
            if count < 2 {
                return json!({"error":crate::i18n::text(
                    "В этот лимит помещается меньше двух треков. Выберите больший лимит.",
                    "Fewer than two tracks fit this limit. Choose a larger limit."
                )});
            }
            if !analysis_only && e.lib.save_error().is_none() && e.enable_reference_mix(pid) > 0 {
                return json!({"state":"done","pid":pid,"result_pid":pid});
            }
            // The scanner can finish between displaying the saved-only
            // offer and the click. Never turn that click into a fresh scan.
            if sources != MixSources::Saved
                && (analysis_only || e.harmonic.task.is_none() || e.harmonic.pid == pid)
            {
                return e.start_harmonic_job(inner.clone(), pid, count, sources, analysis_only);
            }
            let Some(list) = e
                .lib
                .get(pid)
                .filter(|p| !p.smart_mix() && p.tracks.len() >= 2)
            else {
                return json!({"error":crate::i18n::text("Плейлист изменился", "The playlist changed")});
            };
            (list.tracks.clone(), e.measurements(), count)
        };
        let Some(mix) = saved_mix(saved, &source, count, None).await else {
            return json!({"error":crate::i18n::text(
                "Для микса нужны замеры хотя бы двух треков. Повторите после анализа.",
                "Mix needs at least two measured tracks. Try again after analysis."
            )});
        };
        if let Err(error) = inner.lock().publish_saved_mix(pid, &source, mix) {
            return error;
        }
        Library::flush_pending(inner).await;
        if let Some(reason) = inner.lock().lib.save_error() {
            return json!({"error":reason});
        }
        json!({"state":"done","pid":pid,"result_pid":pid})
    }

    #[cfg(test)]
    fn harmonic_start(&mut self, inner: Shared, pid: &str) -> Value {
        let count = self.lib.get(pid).map_or(0, |p| p.tracks.len());
        self.harmonic_start_limit(inner, pid, count, MixSources::Allowed)
    }

    #[cfg(test)]
    fn harmonic_start_limit(
        &mut self,
        inner: Shared,
        pid: &str,
        count: usize,
        sources: MixSources,
    ) -> Value {
        self.start_harmonic_job(inner, pid, count, sources, false)
    }

    fn start_harmonic_job(
        &mut self,
        inner: Shared,
        pid: &str,
        count: usize,
        sources: MixSources,
        analysis_only: bool,
    ) -> Value {
        if self.harmonic.task.is_some() {
            return json!({"error":crate::i18n::text(
                "Уже анализирую плейлист. Дождитесь окончания или отмените анализ.",
                "A playlist is being analyzed. Wait for it to finish or cancel it first."
            )});
        }
        let Some(list) = self.lib.get(pid).filter(|p| p.tracks.len() >= 2) else {
            return json!({"error":crate::i18n::text("В плейлисте нужно хотя бы два трека", "The playlist needs at least two tracks")});
        };
        if let Some(error) = self.lib.save_error() {
            return json!({"error":error});
        }
        let source = list.tracks.clone();
        let count = count.min(source.len());
        if count < 2 {
            return json!({"error":"At least two tracks are required"});
        }
        let mut completed = std::mem::take(&mut self.harmonic.completed);
        if completed.len() > self.lib.lists.len() {
            let ids: HashSet<_> = self.lib.lists.iter().map(|list| &list.id).collect();
            completed.retain(|pid, _| ids.contains(pid));
        }
        // A request for missing measurements must revisit deferred and failed
        // rows even if an earlier pass visited every slot. Never reuse a
        // permutation keyed by the original order for the playing order.
        let key =
            (!analysis_only && count == source.len()).then(|| scan_key(source.iter(), &self.s));
        let repeat = key.is_some_and(|key| completed.get(pid) == Some(&key));
        if key.is_none() {
            completed.remove(pid);
        }
        // Keep progress when growing or shrinking a cancelled selection.
        // A fresh prefix needs no profile storage for its untouched tail.
        let mut measurements = if !repeat && self.harmonic.source.ptr_eq(&Arc::downgrade(&source)) {
            std::mem::take(&mut self.harmonic.measurements)
        } else {
            Arc::default()
        };
        if !repeat && measurements.len() < count {
            Arc::make_mut(&mut measurements).resize(count, Profile::default());
        }
        let id = self.harmonic.id + 1;
        let ranking = self
            .harmonic
            .ranking
            .take()
            .filter(|_| key.is_some() && self.harmonic.pid == pid);
        let mut job = Job {
            id,
            state: "running",
            analysis_only,
            deferred: 0,
            waiting: HashMap::new(),
            measured: 0,
            pid: pid.into(),
            total: count,
            source: Arc::downgrade(&source),
            completed,
            // The previous ranking is evidence for comparison only. A
            // cancelled repeat must not publish stale profiles on resume.
            measurements,
            ranking,
            estimated_end: None,
            seconds_per_scan: self.harmonic.seconds_per_scan,
            processed: 0,
            analyzed: 0,
            result_pid: String::new(),
            error: None,
            task: None,
            follow: None,
        };
        let mut pending = Vec::new();
        if repeat {
            job.processed = job.total;
        } else {
            for (index, profile) in job.measurements.iter().take(count).enumerate() {
                if profile.valid() {
                    job.processed += 1;
                    job.analyzed += usize::from(profile.useful());
                } else {
                    pending.push(index);
                }
            }
        }
        // A click in the middle of an album should not wait behind its tail.
        if !pending.is_empty()
            && self.lib.active == pid
            && let Some((_, next)) = self.lib.peek()
        {
            let first = self
                .current
                .as_ref()
                .filter(|item| item.playlist_id() == Some(pid))
                .and_then(|item| self.lib.find_row(pid, item.url(), &item.meta["row_id"]))
                .unwrap_or(next);
            let start = pending.partition_point(|i| *i < first);
            pending.rotate_left(start);
        }
        let task = tokio::spawn(analyze(
            Arc::downgrade(&inner),
            id,
            source,
            pending,
            repeat,
            key,
            sources,
        ));
        job.task = Some(task.abort_handle());
        self.harmonic = job;
        self.harmonic_status()
    }

    fn harmonic_current(&mut self, id: u64, source: &Arc<Vec<Value>>) -> bool {
        let job = &mut self.harmonic;
        if job.id != id || job.state != "running" {
            return false;
        }
        if let Some(list) = self.lib.get(&job.pid) {
            let current = Arc::downgrade(&list.tracks);
            if job.source.ptr_eq(&current) {
                return true;
            }
            if same_order(&list.tracks, source) {
                // Compare row identities only once per changed snapshot.
                job.source = current;
                return true;
            }
        }
        job.fail(crate::i18n::text(
            "Плейлист изменился. Запустите анализ заново.",
            "The playlist changed. Restart the analysis.",
        ));
        false
    }
}

// Index only requested URLs. The queue and the library remain usable while
// the worker scans shared snapshots, including mixes from older versions.
fn reuse(
    lists: Vec<Arc<Vec<Value>>>,
    tracks: &[Value],
    keys: &[String],
    pending: &[usize],
    stop: &dyn Fn() -> bool,
) -> Vec<(usize, Profile)> {
    let mut needed: HashMap<&str, Vec<usize>> = HashMap::new();
    for &i in pending {
        if !keys[i].is_empty() {
            needed.entry(&keys[i]).or_default().push(i);
        }
    }
    let mut found = Vec::new();
    for (n, row) in lists.iter().rev().flat_map(|list| list.iter()).enumerate() {
        // A single miss can otherwise visit every recording in the library.
        if n % 64 == 0 && stop() {
            return Vec::new();
        }
        if needed.is_empty() {
            break;
        }
        if let Some(profile) = Profile::stored(row) {
            let key = url_key(string(row, "url"));
            let Some(indices) = needed.get_mut(key.as_str()) else {
                continue;
            };
            let old = if profile.source_seconds > 0 {
                f64::from(profile.source_seconds)
            } else {
                duration(row)
            };
            indices.retain(|&i| {
                let new = duration(&tracks[i]);
                if !store::same_mix_duration(old, new) {
                    return true;
                }
                found.push((i, profile.for_duration(old.round() as u32, new)));
                false
            });
            if indices.is_empty() {
                needed.remove(key.as_str());
            }
        }
    }
    found
}

async fn analyze(
    owner: Weak<parking_lot::Mutex<Engine>>,
    id: u64,
    tracks: Arc<Vec<Value>>,
    mut pending: Vec<usize>,
    repeat: bool,
    source_key: Option<u64>,
    sources: MixSources,
) {
    let Some((db, count)) = owner.upgrade().and_then(|inner| {
        let e = inner.lock();
        (e.harmonic.id == id).then(|| (e.profiles.clone(), e.harmonic.total))
    }) else {
        return;
    };
    let resumed = !repeat && pending.len() < count;
    let mut completed = source_key;
    // One canonical key per selected source slot, shared by the index,
    // library reuse, duplicate scans and ranking. Never hash the tail.
    let mut keys = Vec::new();
    if !pending.is_empty() {
        let (saved, cache) = {
            let Some(inner) = owner.upgrade() else {
                return;
            };
            let e = inner.lock();
            (e.measurements(), e.cache.clone())
        };
        let source = tracks.clone();
        let indices = std::mem::take(&mut pending);
        // A cancelled start may still be searching a large library.
        // Share the rank worker so the next start cannot stack another walk.
        let result = parallel::rank(move |stop| {
            let keys = store::track_keys(&source[..count]);
            if stop() {
                return (Vec::new(), Vec::new(), keys, false);
            }
            let mut found = Vec::with_capacity(indices.len());
            let mut missing = saved.lookup(&source, &keys, indices, true, stop, |i, p| {
                found.push((i, p))
            });
            if stop() {
                return (found, missing, keys, false);
            }
            let mut skipped_links = false;
            missing.retain(|i| {
                let youtube = music::fallback::youtube(string(&source[*i], "url"));
                if (sources == MixSources::Local || youtube) && cache.file(&keys[*i]).is_none() {
                    skipped_links |= !youtube;
                    // A cold album does not need one async task per deferred row.
                    found.push((*i, Profile::default()));
                    return false;
                }
                true
            });
            (found, missing, keys, skipped_links)
        })
        .await;
        let Ok((saved, missing, identities, skipped_links)) = result else {
            if let Some(inner) = owner.upgrade() {
                let mut e = inner.lock();
                if e.harmonic_current(id, &tracks) {
                    e.harmonic
                        .fail(crate::i18n::text("Ошибка анализа", "Analysis failed"));
                }
            }
            return;
        };
        // A later explicit link scan must still be possible after a restart.
        if skipped_links {
            completed = None;
        }
        pending = missing;
        keys = identities;
        if !saved.is_empty() {
            let Some(inner) = owner.upgrade() else {
                return;
            };
            let mut e = inner.lock();
            if !e.harmonic_current(id, &tracks) {
                return;
            }
            let job = &mut e.harmonic;
            let profiles = Arc::make_mut(&mut job.measurements);
            for (index, profile) in saved {
                profiles[index] = profile;
                if job.analysis_only && !profile.valid() {
                    job.deferred += 1;
                    job.waiting
                        .entry(keys[index].clone())
                        .or_default()
                        .push(index);
                }
                job.processed += 1;
                job.analyzed += usize::from(profile.useful());
            }
        }
    }
    let cached = count - pending.len();
    // Row identity is for playback. Identical audio only needs one scan,
    // including failed scans, even when both copies are in the first batch.
    let mut slots = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for index in pending {
        let row = &tracks[index];
        let id = (&keys[index], duration(row).round() as u32);
        let group = *slots.entry(id).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(index);
    }
    let started = Instant::now();
    let pool = ranges::Pool::default();
    let mut limit = parallel::Limit::new(*crate::media::ANALYSIS_SLOTS);
    let mut scans = stream::FuturesUnordered::new();
    let mut pending = groups.into_iter();
    loop {
        {
            let Some(inner) = owner.upgrade() else { return };
            let mut e = inner.lock();
            if !e.harmonic_current(id, &tracks) {
                return;
            }
            // A smaller limit drains existing work without cancelling a
            // download or issuing its requests a second time.
            let free = limit.available(&e).saturating_sub(scans.len());
            for indices in pending.by_ref().take(free) {
                let index = indices[0];
                let cache = e.cache.clone();
                // Claim the local file only when this group reaches the
                // decoder. Eviction cannot authorize a link or mark a scan.
                let input = if sources == MixSources::Allowed {
                    Some(ScanInput::Allowed(scan_settings(&e.s)))
                } else {
                    cache.file(&keys[index]).map(ScanInput::Local)
                };
                if input.is_none() {
                    completed = None;
                }
                let track = &tracks[index];
                let db = &db;
                let pool = &pool;
                let key = &keys[index];
                scans.push(async move {
                    let Some(input) = input else {
                        return (indices, Profile::default(), None);
                    };
                    let (profile, sample) =
                        measure_track(db, key, &cache, pool, track, input).await;
                    (indices, profile, sample)
                });
            }
        }
        let Some((indices, profile, sample)) = scans.next().await else {
            break;
        };
        if let Some((elapsed, success)) = sample {
            limit.completed(elapsed, success);
        }
        let Some(inner) = owner.upgrade() else { return };
        let mut e = inner.lock();
        if !e.harmonic_current(id, &tracks) {
            return;
        }
        let job = &mut e.harmonic;
        // Save by source index, never by completion order. Cancelled jobs
        // retain successful measurements for a restart of the same snapshot.
        let profiles = Arc::make_mut(&mut job.measurements);
        for index in indices {
            profiles[index] = profile;
            job.processed += 1;
            job.analyzed += usize::from(profile.useful());
        }
        // Account for the actual overlapping first batch, including this row.
        let samples = (job.processed - cached).max(scans.len() + 1);
        if sample.is_some() {
            job.estimate(started, Instant::now(), samples);
        }
    }
    drop(scans);
    if !repeat {
        db.flush(true).await;
    }
    let (data, source, analysis_only, prior) = {
        let Some(inner) = owner.upgrade() else { return };
        let mut e = inner.lock();
        if !e.harmonic_current(id, &tracks) {
            return;
        }
        let list = e.lib.get(&e.harmonic.pid).unwrap();
        (
            e.harmonic.measurements.clone(),
            list.tracks.clone(),
            e.harmonic.analysis_only,
            e.harmonic.ranking.take(),
        )
    };
    let list = source.clone();
    let db = db.clone();
    let refresh = resumed || !Arc::ptr_eq(&tracks, &source) || analysis_only && cached < count;
    let ordered = parallel::rank(move |stop| {
        // Full playback may have improved partial profiles since the last
        // mix. Read them again, including rows previously left unmeasured.
        let input = source_key.map(|key| ranking_key(&list, key));
        if keys.is_empty() {
            keys = store::track_keys(&list[..count]);
        }
        if stop() {
            return None;
        }
        let mut profiles = data;
        if repeat {
            profiles = Arc::new(
                Measurements {
                    db: db.clone(),
                    lists: Vec::new(),
                }
                .profiles(&list, &keys, stop),
            );
        } else if refresh {
            // Keep completed work across index eviction unless new
            // metadata identifies a different cut of this recording.
            for (i, row) in list.iter().take(count).enumerate() {
                if i % 64 == 0 && stop() {
                    return None;
                }
                let seconds = duration(row);
                let newer = db.get(&keys[i], seconds).unwrap_or_else(|| {
                    if store::same_mix_duration(f64::from(profiles[i].source_seconds), seconds) {
                        profiles[i]
                    } else {
                        Profile::default()
                    }
                });
                if newer != profiles[i] {
                    Arc::make_mut(&mut profiles)[i] = newer;
                }
            }
        }
        if stop() {
            return None;
        }
        if analysis_only {
            let mut rows = list.as_ref().clone();
            for (row, profile) in rows.iter_mut().zip(&profiles[..count]) {
                if profile.valid() {
                    *row = profile.annotate(row.take());
                }
            }
            return Some(((rows, (0..list.len()).collect()), profiles, None));
        }
        let ordered = prior
            .and_then(|ranking| ranking.apply(input?, &list, &profiles))
            .or_else(|| arrange_prefix(&list, &profiles, &keys, stop))
            .or_else(|| {
                if stop() {
                    return None;
                }
                // Playback can supply the missing measurements. Keep the
                // original slots until the user re-enables the mix.
                (sources == MixSources::Local
                    || list[..count]
                        .iter()
                        .any(|row| music::fallback::youtube(string(row, "url"))))
                .then(|| (list.as_ref().clone(), (0..list.len()).collect()))
            });
        ordered.map(|result| (result, profiles, input))
    })
    .await;
    let Some(inner) = owner.upgrade() else {
        return;
    };
    {
        let mut e = inner.lock();
        if !e.harmonic_current(id, &tracks) {
            return;
        }
        let Ok(Some((ordered, profiles, input))) = ordered else {
            e.harmonic.fail(crate::i18n::text(
                "Для сортировки нужно распознать параметры хотя бы двух треков.",
                "Sorting requires measurements for at least two tracks.",
            ));
            return;
        };
        if e.lib.save_error().is_some() {
            e.harmonic.fail(crate::i18n::text(
                "Не удалось сохранить плейлист. Проверьте доступ к файлу.",
                "Could not save the playlist. Check file access.",
            ));
            return;
        }
        let pid = e.harmonic.pid.clone();
        // Only remember the original inputs. Routes and durations may have
        // changed during the scan without invalidating the URL order.
        if let Some(key) = completed {
            e.harmonic.completed.insert(pid.clone(), key);
        } else {
            e.harmonic.completed.remove(&pid);
        }
        if repeat || refresh {
            e.harmonic.analyzed = profiles[..count].iter().filter(|p| p.useful()).count();
            e.harmonic.measurements = profiles.clone();
        }
        e.publish_mix(&pid, &source, ordered, &profiles[..count]);
        if let Some(input) = input
            && e.harmonic.analyzed >= 2
        {
            e.harmonic.ranking = e
                .lib
                .get(&pid)
                .and_then(|p| p.original_slots())
                .map(|slots| Ranking {
                    input,
                    slots,
                    profiles,
                });
        }
        e.harmonic.result_pid = pid;
    }
    loop {
        Library::flush_pending(&inner).await;
        {
            let mut e = inner.lock();
            if e.harmonic.id != id || e.harmonic.state != "running" {
                return;
            }
            if !e.lib.write_pending() {
                e.harmonic.task = None;
                e.harmonic.state = "done";
                if e.harmonic.deferred > 0 && e.lib.save_error().is_none() {
                    e.harmonic.state = "waiting";
                    let keys = e.harmonic.waiting.keys().cloned().collect();
                    let task = tokio::spawn(follow_local_files(owner, id, e.cache.clone(), keys));
                    e.harmonic.follow = Some(task.abort_handle());
                }
                e.events.state_changed();
                return;
            }
        }
        // A concurrent position change superseded the snapshot.
        sleep(Duration::from_millis(100)).await;
    }
}

// Playback and its ordinary prefetch can make a skipped row measurable.
// Try each newly available recording once, using the local decoder only.
async fn follow_local_files(
    owner: Weak<parking_lot::Mutex<Engine>>,
    id: u64,
    cache: Arc<Cache>,
    mut keys: HashSet<String>,
) {
    let pool = ranges::Pool::default();
    while !keys.is_empty() {
        let (key, file) = cache.wait_for_selected_file(&keys).await;
        keys.remove(&key);
        let (row, db) = {
            let Some(inner) = owner.upgrade() else { return };
            let e = inner.lock();
            let job = &e.harmonic;
            if job.id != id || job.state != "waiting" || e.lib.save_error().is_some() {
                return;
            }
            let Some(list) = e.lib.get(&job.pid) else {
                return;
            };
            if !job.source.ptr_eq(&Arc::downgrade(&list.tracks)) {
                return;
            }
            let Some(&i) = job.waiting.get(&key).and_then(|rows| rows.first()) else {
                continue;
            };
            (list.tracks[i].clone(), e.profiles.clone())
        };
        measure_track(&db, &key, &cache, &pool, &row, ScanInput::Local(file)).await;
        let Some(inner) = owner.upgrade() else { return };
        Engine::apply_playback_measurement(&inner, &key);
    }
}

fn duration(row: &Value) -> f64 {
    row["duration"].as_f64().unwrap_or_default()
}

// A dropped JoinHandle does not cancel spawn_blocking. Keep ownership
// outside the network future so a late file cannot start a second decode.
struct Scan<'a> {
    cache: &'a Cache,
    pool: &'a ranges::Pool,
    decoding: Option<tokio::task::JoinHandle<Option<Profile>>>,
}

enum ScanInput {
    Local(crate::media::Cached),
    Allowed(Value),
}

async fn measure_track(
    db: &Profiles,
    key: &str,
    cache: &Cache,
    pool: &ranges::Pool,
    track: &Value,
    input: ScanInput,
) -> (Profile, Option<(Duration, bool)>) {
    let seconds = duration(track);
    let start = Instant::now();
    let read = async {
        match input {
            ScanInput::Allowed(settings) => scan(cache, pool, key, track, &settings).await,
            ScanInput::Local(file) => Scan::new(cache, pool).local(file).await,
        }
    };
    let measured = tokio::select! {
        biased;
        profile = db.wait_for_playback(key, seconds) => return (profile, None),
        result = timeout(SCAN_BUDGET, read) => result.ok().flatten(),
    };
    let profile = match measured {
        Some(p) if p.outro.is_some() => db.fill(key, seconds, p),
        other => db.get(key, seconds).or(other).unwrap_or_default(),
    };
    (profile, Some((start.elapsed(), measured.is_some())))
}

async fn scan(
    cache: &Cache,
    pool: &ranges::Pool,
    key: &str,
    meta: &Value,
    settings: &Value,
) -> Option<Profile> {
    let mut work = Scan::new(cache, pool);
    // Prefer a file even if playback publishes it during a decoder wait,
    // a range read or the fallback lookup. Dropping remote work releases
    // pending permits before the local decoder tries to acquire one.
    let file = tokio::select! {
        biased;
        file = cache.wait_for_file(key) => file,
        result = work.remote(meta, settings) => return result,
    };
    work.local(file).await
}

impl<'a> Scan<'a> {
    fn new(cache: &'a Cache, pool: &'a ranges::Pool) -> Self {
        Self {
            cache,
            pool,
            decoding: None,
        }
    }

    async fn decode(
        &mut self,
        work: impl FnOnce() -> Option<Profile> + Send + 'static,
    ) -> Option<Profile> {
        debug_assert!(self.decoding.is_none());
        let result = self
            .decoding
            .insert(tokio::task::spawn_blocking(work))
            .await;
        self.decoding = None;
        result.ok()?
    }

    async fn local(&mut self, file: crate::media::Cached) -> Option<Profile> {
        if let Some(task) = self.decoding.take()
            && let Ok(Some(profile)) = task.await
        {
            return Some(profile);
        }
        {
            let slot = self.cache.analysis_slot().await;
            let cached = file.clone();
            if let Some(profile) = self
                .decode(move || {
                    let _slot = slot;
                    native::analyze_local(cached.path.open().ok()?, cached.seconds)
                })
                .await
            {
                return Some(profile);
            }
        }
        let source = Source {
            local: Some(file.path),
            track: file.track,
            expected: file.seconds,
            gain: 0.,
        };
        self.measure_windows(source, None).await
    }

    async fn remote_profile(
        &mut self,
        audio: &music::Stream,
        proxy: &str,
        seconds: f64,
        size: Option<u64>,
        wav: bool,
    ) -> Option<Profile> {
        let slot = self.cache.analysis_slot().await;
        let mut input = self
            .pool
            .fetch(&audio.url, &audio.headers, proxy, seconds, size, wav)
            .await?;
        self.decode(move || {
            let _slot = slot;
            let seconds = segments::compact(&mut input, seconds).unwrap_or(seconds);
            native::analyze(input, seconds)
        })
        .await
    }

    async fn remote(&mut self, meta: &Value, settings: &Value) -> Option<Profile> {
        let page = string(meta, "url");
        let mut first = None;
        // Never open a YouTube source to score an album. Normal playback
        // can supply the missing edges later without another remote lookup.
        if music::fallback::youtube(page) {
            return None;
        }
        music::allow(page, settings).ok()?;
        let proxy = string(settings, "music_proxy");
        let direct = if let Some(format) = music::direct::format(page) {
            let stream = music::Stream {
                url: page.to_owned(),
                headers: String::new(),
            };
            if format != "aiff"
                && let Some(profile) = self
                    .remote_profile(&stream, proxy, duration(meta), None, format == "wav")
                    .await
            {
                return Some(profile);
            }
            let _slot = self.cache.analysis_slot().await;
            music::direct::sample(page, proxy, format).await
        } else {
            None
        };
        let track = match direct {
            Some((track, head)) => {
                first = Some(head);
                track
            }
            None => {
                // Queue extra work before the provider's shorter lookup
                // timeout. This wait still counts toward SCAN_BUDGET.
                static LOOKUPS: tokio::sync::Semaphore =
                    tokio::sync::Semaphore::const_new(music::MAX_PREFETCH);
                let _lookup = LOOKUPS.acquire().await.ok()?;
                music::analysis_track(page, proxy).await.ok()?
            }
        };
        let expected = track.meta["duration"]
            .as_f64()
            .filter(|n| *n > 0.)
            .or_else(|| meta["duration"].as_f64())
            .unwrap_or_default();
        if first.is_none()
            && track.meta["analysis_http"] == true
            && let Some(profile) = self
                .remote_profile(
                    &track.audio,
                    proxy,
                    expected,
                    track.meta["analysis_size"].as_u64(),
                    false,
                )
                .await
        {
            return Some(profile);
        }
        let source = Source {
            local: None,
            track: Arc::new(track),
            expected,
            gain: 0.,
        };
        self.measure_windows(source, first).await
    }

    async fn measure_windows(&mut self, source: Source, first: Option<Vec<u8>>) -> Option<Profile> {
        let duration = source.expected;
        let short = duration > 0. && duration <= 48.;
        let (head, tail) = tokio::join!(
            async {
                match first {
                    Some(head) => Some(head),
                    None => source
                        .analysis_window(self.cache, 0., if short { 48 } else { 24 })
                        .await
                        .ok(),
                }
            },
            async {
                if duration > 48. {
                    source
                        .analysis_window(self.cache, duration - 24., 24)
                        .await
                        .ok()
                } else {
                    None
                }
            }
        );
        let head = head?;
        let slot = self.cache.analysis_slot().await;
        self.decode(move || {
            let _slot = slot;
            Some(measure(&head, tail.as_deref(), short))
        })
        .await
    }
}

#[test]
fn analysis_scope_is_bounded_and_tail_is_untouched() {
    let rows: Vec<_> = (0..500)
        .map(|n| json!({"url":format!("https://example.test/{n}"),"duration":240}))
        .collect();
    assert_eq!(analysis_count(&rows, "50"), Some(50));
    assert_eq!(analysis_count(&rows, "100"), Some(100));
    assert_eq!(analysis_count(&rows, "6h"), Some(90));
    assert_eq!(analysis_count(&rows, "8h"), Some(120));
    assert_eq!(analysis_count(&rows, "all"), Some(500));
    assert_eq!(analysis_count(&rows, "99"), Some(99));
    assert_eq!(analysis_count(&rows, "1.5h"), Some(22));
    assert_eq!(analysis_count(&rows, "950"), Some(500));
    for invalid in ["0", "-2", "0h", "NaNh", "infh", "-1h", "2.5"] {
        assert_eq!(analysis_count(&rows, invalid), None, "{invalid}");
    }
    let long = vec![
        json!({"duration":14400}),
        json!({"duration":14400}),
        json!({"duration":14400}),
    ];
    // Two four-hour recordings cannot fit into six hours.
    assert_eq!(analysis_count(&long, "6h"), Some(1));
    assert_eq!(analysis_count(&long, "8h"), Some(2));
    let mut unknown = rows.clone();
    unknown[0]["duration"] = json!(0);
    assert_eq!(analysis_count(&unknown, "6h"), Some(90));
    // Full source slots remain available for restoring the original order.
    let mut profiles = vec![Profile::default(); rows.len()];
    for (i, p) in profiles.iter_mut().take(100).enumerate() {
        *p = Profile::stored(&json!({"mix_bpm":100 + (i % 20), "mix_intro":0., "mix_outro":0.}))
            .unwrap();
    }
    let (mixed, order) =
        arrange_prefix(&rows, &profiles, &store::track_keys(&rows[..50]), &|| false).unwrap();
    assert_eq!(&mixed[50..], &rows[50..]);
    assert!(order[50..].iter().copied().eq(50..500));
    assert_eq!(mixed.len(), 500);
}
