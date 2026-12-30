//! Crossfade natural transitions across queues. A prepared
//! candidate is speculative until the exact queue head is revalidated.
use super::*;
use crate::audio::Output;
use crate::audio::crossfade::{CueHints, FadeContext, PairInputs, Reference};
use tokio::sync::oneshot;

// A manual Next can select the same recording while we are reading its
// intro or waiting for the mix point. Hand that decoder to prepare_head.
const TRANSITION_KEYS: [&str; 3] = ["crossfade_seconds", "switch_fade_ms", "crossfade_gapless"];
const LIVE_KEYS: [&str; 7] = [
    "device_self",
    "device_stream",
    "music_proxy",
    "normalize",
    "crossfade_seconds",
    "switch_fade_ms",
    "crossfade_gapless",
];

fn live_settings(settings: &Value) -> [Value; LIVE_KEYS.len()] {
    LIVE_KEYS.map(|key| settings[key].clone())
}

// The ordinary slider is a fallback control when Smart owns the pair.
// Toggling it must not cancel an already valid Smart plan.
fn same_live_option(key: &str, a: &Value, b: &Value, smart_mode: bool) -> bool {
    match key {
        "crossfade_seconds" => {
            (a.as_u64().unwrap_or_default() > 0) == (b.as_u64().unwrap_or_default() > 0)
        }
        "switch_fade_ms" if smart_mode => true,
        _ => a == b,
    }
}

pub(in crate::engine) struct PendingMix {
    item: Entry,
    proxy: String,
    normalize: bool,
    settings: [Value; LIVE_KEYS.len()],
    reference: Option<Reference>,
    request: oneshot::Sender<oneshot::Sender<Start>>,
}

// Display only. A paused stream or live normalizer cannot necessarily
// replay the exact old PCM, but need not erase the existing graph.
pub(in crate::engine) struct FrozenMix {
    epoch: u64,
    outgoing: String,
    next: Entry,
    settings: [Value; LIVE_KEYS.len()],
    reference: Option<Reference>,
    range: (f64, f64, f64),
    revision: String,
    report: Value,
}

impl Engine {
    pub(super) fn claim_mix(&mut self, item: &Entry) -> Option<oneshot::Receiver<Start>> {
        if let Some(start) = self.claim_auto_start(item) {
            let (send, receive) = oneshot::channel();
            send.send(start).ok()?;
            return Some(receive);
        }
        let pending = self.pending_mix.take_if(|mix| {
            same(&mix.item, item)
                && mix.proxy == self.proxy
                && mix.normalize == (self.s["normalize"] == true)
                && item.resume_at == 0.
                && item.heard == 0.
                && item.gain == mix.item.gain
        })?;
        let (send, receive) = oneshot::channel();
        pending.request.send(send).ok()?;
        Some(receive)
    }

    pub fn reserve_mix(&self) {
        if let Some(item) = &self.current {
            if self.auto_mix.is_some() {
                self.playback.reserve_tail(48.);
                return;
            }
            let mut window = reserve(item, &self.s);
            if smart(&self.s)
                && item.meta.get("spotify_mix").is_some()
                && let Some((p, i)) = self.lib.peek()
                && p.smart_mix()
                && let Some(cue) = Reference::pair(&item.meta, &p.tracks[i])
            {
                window = window.max(cue.reserve());
            }
            if window > 0. && gapless(&self.s) {
                // A saved playlist measurement is also a hint when the
                // current stream has no completed local copy yet.
                let saved = self.current_outro();
                let quiet = self.endings.seconds(&item.audio_key()).max(saved);
                window = window.max(quiet + seconds(item, &self.s) + 6.);
                // A verified stereo runout can exceed both the cached mono
                // hint and the ordinary standby window. Keep the same pair
                // and seek/paid checks as the marker, plus reserve_tail's 1 s.
                if smart(&self.s)
                    && let Some(((join, end, _), "prepared")) = self.forecast_exit()
                {
                    window = window.max(end - join);
                }
            }
            self.playback.reserve_tail(window);
        }
    }

    pub(super) fn reference(&self, next: &Entry) -> Option<Reference> {
        self.reference_for(self.current.as_ref()?, next)
    }

    pub(super) fn reference_for(&self, old: &Entry, next: &Entry) -> Option<Reference> {
        let pid = match &old.origin {
            Origin::Playlist(pid) | Origin::Replay(Some(pid)) => pid,
            _ => return None,
        };
        let Origin::Playlist(target) = &next.origin else {
            return None;
        };
        if pid != target
            || !smart(&self.s)
            || !self.lib.get(pid)?.smart_mix()
            || old.audio_key() != old.key()
            || next.audio_key() != next.key()
        {
            return None;
        }
        Reference::pair(&old.meta, &next.meta)
    }

    fn cached_edge(&self, item: &Entry, intro: bool) -> f64 {
        // Profiles are keyed by the actual resolved recording, including a
        // fallback recording. Only playlist annotations require the original key.
        self.profiles
            .edge_hint(&item.audio_key(), item.duration(), intro)
            .filter(|seconds| (0.15..=24.).contains(seconds))
            .unwrap_or_default()
    }

    pub(super) fn mix_intro(&self, item: &Entry) -> f64 {
        if item.resume_at > 0. || item.heard > 0. {
            return 0.;
        }
        intro(item).max(self.cached_edge(item, true))
    }

    // Do not settle a short paid request early based on a speculative overlap.
    pub(super) fn request_overlap_safe(&self) -> bool {
        self.current.as_ref().is_some_and(|item| {
            !item.is_request()
                || matches!(item.origin, Origin::Test)
                || item.total_heard(&self.playback) >= REFUND_BEFORE
        })
    }

    pub(super) fn current_outro(&self) -> f64 {
        let Some(item) = &self.current else { return 0. };
        // A playlist can be measured or restored during this very song.
        // Read the same row as the dock without scanning a large list.
        if let Origin::Playlist(pid) | Origin::Replay(Some(pid)) = &item.origin
            && let Some(p) = self.lib.get(pid)
            && let Some(i) = p.pos.checked_sub(1)
            && let Some(row) = p.tracks.get(i).filter(|r| item.matches_row(r))
        {
            return cue(item, row, "mix_outro").max(self.cached_edge(item, false));
        }
        self.mix_outro(item)
    }

    pub(super) fn mix_outro(&self, item: &Entry) -> f64 {
        cue(item, &item.meta, "mix_outro").max(self.cached_edge(item, false))
    }

    // Current successor in actual priority order, without allocating an Entry
    // or opening a stream. The playlist row remains usable during cold lookahead.
    fn display_next(&self) -> Option<(&Value, Option<&Entry>, f64)> {
        Some(
            if let Some(next) = self
                .selection
                .as_ref()
                .map(|s| &s.item)
                .or_else(|| self.priority_request())
                .or_else(|| self.auto_successor())
                .or_else(|| self.next_order())
            {
                (&next.meta, Some(next), next.resume_at)
            } else {
                let (p, i) = self.lib.peek()?;
                let row = p.tracks.get(i)?;
                let saved = self.resume.as_ref().filter(|(item, _)| {
                    item.matches_row(row) && item.playlist_id() == Some(p.id.as_str())
                });
                // Previous can return a fresh playlist successor before the
                // standby list refreshes. The saved entry already owns that row.
                let next = self
                    .upcoming
                    .iter()
                    .map(|job| &job.item)
                    .find(|item| {
                        matches!(&item.origin, Origin::Playlist(pid) if pid == &p.id)
                            && item.matches_row(row)
                            && saved.is_none_or(|(s, _)| {
                                item.id == s.id
                                    && item.resume_at == s.resume_at
                                    && item.heard == s.heard
                            })
                    })
                    .or_else(|| saved.map(|(item, _)| item));
                let resume = saved
                    .map(|(_, at)| *at)
                    .or_else(|| {
                        self.earlier
                            .get(store::row_key(row))
                            .filter(|point| point.pid == p.id)
                            .map(|point| point.at)
                    })
                    .unwrap_or_default();
                (row, next, resume)
            },
        )
    }

    // Prefer the same verified file duration as playback and seek. Once the
    // active decoder has started, keep its recorded duration even after eviction.
    pub(in crate::engine) fn display_duration(
        &self,
        row: &Value,
        entry: Option<&Entry>,
    ) -> Option<f64> {
        let valid = |seconds: &f64| *seconds > 0. && seconds.is_finite();
        let catalogue = entry
            .and_then(Entry::track)
            .and_then(|t| t.meta["duration"].as_f64())
            .filter(valid)
            .or_else(|| row["duration"].as_f64().filter(valid));
        let current = entry
            .filter(|e| e.gain.is_some() && self.current.as_ref().is_some_and(|c| c.id == e.id))
            .map(Entry::duration)
            .filter(valid);
        let key = entry.map_or_else(|| url_key(string(row, "url")), Entry::audio_key);
        if let Some(copy) = self.cache.file(&key) {
            let known = catalogue.or_else(|| copy.track.meta["duration"].as_f64().filter(valid));
            let expected = known.unwrap_or_default().max(current.unwrap_or_default());
            if valid(&copy.seconds) && crate::media::check_duration(copy.seconds, expected).is_ok()
            {
                return Some(copy.seconds);
            }
        }
        current.or(catalogue)
    }

    // Derive a stable forecast from the real next candidate, the existing
    // lookahead and the cached plan. This is read-only: snapshots do not
    // allocate a new queue entry, open audio or schedule analysis.
    pub(in crate::engine) fn forecast_exit(&self) -> Option<((f64, f64, f64), &'static str)> {
        let old = self.current.as_ref()?;
        if self.target().is_some() {
            return None;
        }
        let duration = self
            .display_duration(&old.meta, Some(old))
            .unwrap_or_default();
        let segment = (duration - self.position).max(0.);
        if !duration.is_finite() || segment <= 0. {
            return None;
        }
        if self.paused
            && let Some(saved) = self.frozen_display()
        {
            return Some((saved.range, "prepared"));
        }
        let (row, next, resume) = self.display_next()?;
        let smart = smart(&self.s);
        let limit = if smart && gapless(&self.s) {
            f64::from(crate::audio::crossfade::MUSICAL_MAX_SECONDS)
        } else {
            seconds(old, &self.s)
        };
        let free = self.playback.free_tail(segment);
        let fallback = || {
            // A non-overlapping release may be used for a short request or
            // a repeat of the same recording. Do not promise a blend.
            let seconds = (self.switch_fade_ms() as f64 / 2000.)
                .min(segment / 3.)
                .min(free);
            (seconds > 0.).then_some(((duration - seconds, duration, 0.), "estimate"))
        };
        if limit <= 0. || (!smart && (next.is_some_and(Entry::is_request) || resume > 0.)) {
            return fallback();
        }
        // Never show a natural overlap into the same actual recording.
        if next.map_or_else(|| url_key(string(row, "url")), Entry::audio_key) == old.audio_key() {
            return fallback();
        }
        let paid_budget = paid_overlap_budget(old, segment).min(free);
        let known_span = self
            .display_duration(row, next)
            .map(|s| (s - resume).max(0.));
        let span = known_span.unwrap_or_default();
        let budget = if smart
            && gapless(&self.s)
            && resume == 0.
            && next.is_none_or(|n| n.heard == 0. && !protect_request_intro(n, span))
        {
            (duration.min(known_span.unwrap_or(duration)) / 3.).min(segment)
        } else {
            segment.min(known_span.unwrap_or(segment)) / 3.
        };
        let overlap = limit.min(budget).min(paid_budget);
        let minimum = if smart { 0.4 } else { 0.05 };
        if let Some(next) = next {
            if let Some((target, cut)) = self.auto_target(next) {
                let target = crate::audio::pcm_time(target * 4).0;
                let cut = crate::audio::pcm_time(cut * 4).0;
                if target <= segment && target <= paid_budget {
                    return Some(((duration - target, duration, cut), "prepared"));
                }
            }
            // The graph already displays this prepared plan even when a
            // live gain may require revalidation. Its provisional marker
            // must describe the very same range, not a generic maximum.
            if let Some((_, range, provisional)) =
                self.prepared_for_display(next, duration, segment, span, resume, paid_budget)
            {
                return Some((range, if provisional { "estimate" } else { "prepared" }));
            }
        }
        if let Some(saved) = self.frozen_display() {
            return Some((saved.range, "prepared"));
        }
        if overlap < minimum {
            return fallback();
        }
        // Until stereo PCM confirms the cut, only advertise an upper bound
        // on overlap, not a fictional exact intro/outro cut.
        Some(((duration - overlap, duration, 0.), "estimate"))
    }

    pub(in crate::engine) fn adopt_prepared_gain_on_seek(&mut self, pos: f64) {
        let Some(old) = &self.current else { return };
        if self.s["normalize"] != true || old.live_gain.is_none() {
            return;
        }
        let key = old.audio_key();
        let Some(file) = self.cache.file(&key) else {
            return;
        };
        let Some(gain) = self.cache.gain(&key) else {
            return;
        };
        let Some((row, Some(next), resume)) = self.display_next() else {
            return;
        };
        if next.live_gain.is_some() {
            return;
        }
        let Some(duration) = self
            .display_duration(&old.meta, Some(old))
            .filter(|&d| d == file.seconds)
        else {
            return;
        };
        let segment = (duration - pos).max(0.);
        let span = self
            .display_duration(row, Some(next))
            .map(|d| (d - resume).max(0.))
            .unwrap_or_default();
        let paid_budget = paid_overlap_budget(old, self.playback.heard() + segment);
        if self
            .prepared_for_display(next, duration, segment, span, resume, paid_budget)
            .is_some_and(|(_, _, provisional)| !provisional)
        {
            // Only at a user seek, not during uninterrupted playback or
            // pause/resume. The cached gain is now available and matches
            // the verified preview, and the same local file is reopened.
            let old = self.current.as_mut().unwrap();
            old.gain = Some(gain);
            old.live_gain = None;
        }
    }

    fn prepared_for_display(
        &self,
        next: &Entry,
        duration: f64,
        segment: f64,
        span: f64,
        resume: f64,
        paid_budget: f64,
    ) -> Option<(
        Arc<crate::audio::crossfade::PreparedPair>,
        (f64, f64, f64),
        bool,
    )> {
        let old = self.current.as_ref()?;
        if !smart(&self.s)
            || !gapless(&self.s)
            || resume != 0.
            || next.heard != 0.
            || span <= 0.
            || segment <= 0.
            || old.audio_key() != old.key()
            || next.audio_key() != next.key()
            || old.audio_key() == next.audio_key()
            // A present file rejected by display_duration must not advertise
            // a prepared plan just because its end lies within 0.5 s.
            || self.cache.file(&old.audio_key()).is_some_and(|c| c.seconds != duration)
            || self.cache.file(&next.audio_key()).is_some_and(|c| c.seconds != span)
            || protect_request_intro(next, span)
        {
            return None;
        }
        let hints = CueHints {
            intro: self.mix_intro(next),
            outro: self.current_outro(),
            reference: self.reference(next),
            deep_entry: deep_entry(old, next),
            incoming_seconds: span,
            ..Default::default()
        };
        let (prepared, provisional) = match self.prepared_mix(&old.meta, &next.meta, hints) {
            Some(plan) => (plan, false),
            None => (self.standby_preview(next, hints)?, true),
        };
        let range = prepared.display_exit(duration, segment, span)?;
        (range.1 - range.0 <= paid_budget).then_some((prepared, range, provisional))
    }

    // Only the small descriptor is included in routine panel snapshots.
    // The full compact report is copied on demand, while the graph is visible.
    pub(crate) fn active_transition(&self, include_report: bool) -> Value {
        let Some(old) = &self.current else {
            return json!({"key":"idle","status":"idle","ready":false});
        };
        // A natural overlap changes current to the incoming recording at
        // its first mixed frame. The actual pair stays visible until the
        // last mixed frame instead of prematurely showing the next pair.
        if self.last_mix["eid_in"].as_u64() == Some(old.id)
            && self.last_mix["track_epoch"].as_u64() == Some(self.track_epoch)
            && self.last_mix["envelope"].is_array()
            && let Some((elapsed, span, advance)) = self.playback.mix_clock()
        {
            let rev = self.last_mix["rev"].as_u64().unwrap_or_default();
            let revision = self.last_mix["plan_revision"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("mix:{rev}"));
            let status = if self.paused {
                "mixing_paused"
            } else {
                "mixing"
            };
            let mut view = json!({
                "key":format!("mix:{}:{rev}:{status}", self.track_epoch),
                "status":status,"ready":true,"plan_revision":revision,
                "title_out":self.last_mix["title_out"],"title_in":self.last_mix["title_in"],
                "cursor":{"elapsed":elapsed,"span":span,"advance":advance}
            });
            if include_report {
                let mut report = self.last_mix.clone();
                report.as_object_mut().unwrap().remove("waveform");
                view["preview"] = report;
            }
            return view;
        }
        let Some((row, next, resume)) = self.display_next() else {
            return json!({"key":format!("{}:none",self.track_epoch),"status":"no_next","ready":false,
                "title_out":old.meta["title"]});
        };
        let duration = self
            .display_duration(&old.meta, Some(old))
            .unwrap_or_default();
        let segment = (duration - self.position).max(0.);
        let known_span = self
            .display_duration(row, next)
            .map(|s| (s - resume).max(0.));
        let span = known_span.unwrap_or_default();
        let free = self.playback.free_tail(segment);
        let paid_budget = paid_overlap_budget(old, segment);
        let mut status = if self.target().is_some() {
            "switching"
        } else if !smart(&self.s) && self.switch_fade_ms() == 0 {
            "disabled"
        } else {
            "pending"
        };
        let mut revision = String::new();
        let mut report = None;
        let mut join = None;
        if self.paused
            && let Some(saved) = self.frozen_display()
        {
            status = "paused";
            join = Some(saved.range.0);
            revision = saved.revision.clone();
            if include_report {
                report = Some(saved.report.clone());
            }
        } else if self.target().is_none() {
            if let Some(graph) = self
                .playback
                .planned_graph()
                .filter(|_| self.live_exit_current())
            {
                status = "live";
                join = self
                    .playback
                    .transition_status()
                    .0
                    .map(|(a, _, _)| self.position + a);
                revision = format!("pair:{}", graph.revision);
                if include_report {
                    report = Some((*graph.report).clone());
                }
            } else if let Some(next) = next {
                if let Some(plan) = self.auto_plan(next) {
                    status = "prepared";
                    join = self
                        .auto_target(next)
                        .map(|(target, _)| duration - crate::audio::pcm_time(target * 4).0);
                    revision = format!("auto:{}", next.id);
                    if include_report {
                        report = Some(plan.graph_report());
                    }
                } else if let Some((prepared, range, provisional)) = self.prepared_for_display(
                    next,
                    duration,
                    segment,
                    span,
                    resume,
                    paid_budget.min(free),
                ) {
                    status = "prepared";
                    join = Some(range.0);
                    revision = format!("pair:{}", prepared.revision);
                    if include_report {
                        let mut graph = prepared.plan.graph_report();
                        if provisional {
                            graph["provisional"] = json!(true);
                        }
                        report = Some(graph);
                    }
                }
            }
        }
        if status == "pending"
            && let Some(saved) = self.frozen_display()
        {
            status = if self.paused { "paused" } else { "prepared" };
            join = Some(saved.range.0);
            revision = saved.revision.clone();
            if include_report {
                report = Some(saved.report.clone());
            }
        }
        let mut reason = "";
        if status == "pending" {
            let smart = smart(&self.s);
            let minimum = if smart { 0.4 } else { 0.05 };
            reason = if old.audio_key()
                == next.map_or_else(|| url_key(string(row, "url")), Entry::audio_key)
            {
                "repeat"
            } else if paid_budget < minimum
                || (!smart
                    && (old.is_request() || next.is_some_and(Entry::is_request) || resume > 0.))
            {
                "protected"
            } else if free < minimum
                || (duration > 0. && segment / 3. < minimum)
                || known_span.is_some_and(|span| span / 3. < minimum)
            {
                "short"
            } else {
                ""
            };
            if !reason.is_empty() {
                status = "no_overlap";
            } else if self.paused {
                status = "paused_pending";
            } else if smart
                && (!gapless(&self.s)
                    || resume > 0.
                    || next.is_some_and(|n| {
                        n.heard > 0.
                            || protect_request_intro(n, span)
                            || old.audio_key() != old.key()
                            || n.audio_key() != n.key()
                            || self.pair_unavailable(old, n)
                    }))
            {
                // A failed or inapplicable preview must not look like a
                // calculation which is still running. The live planner
                // will check the actual decoded frames at the handoff.
                status = "awaiting_live";
            } else if smart {
                let keys = [
                    old.audio_key(),
                    next.map_or_else(|| url_key(string(row, "url")), Entry::audio_key),
                ];
                reason = if keys.iter().any(|key| self.cache.preview_failed(key)) {
                    status = "awaiting_live";
                    "source"
                } else if keys.iter().any(|key| self.cache.file(key).is_none()) {
                    "files"
                } else if self.s["normalize"] == true
                    && keys.iter().any(|key| self.cache.gain(key).is_none())
                {
                    "gain"
                } else {
                    ""
                };
            }
        }
        let title_out = string(&old.meta, "title");
        let title_in = string(row, "title");
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut token = DefaultHasher::new();
        (
            self.track_epoch,
            old.id,
            next.map(|n| n.id),
            store::row_key(row),
            string(row, "url"),
            title_out,
            title_in,
            status,
            reason,
            &revision,
        )
            .hash(&mut token);
        let key = format!("{:016x}", token.finish());
        let mut view = json!({"key":key,"status":status,"reason":reason,"title_out":title_out,"title_in":title_in,
            "ready":matches!(status,"prepared"|"live"|"paused")});
        // The library cursor alone does not include manual and viewer
        // priorities. Identify the exact occurrence selected by display_next.
        view["audition"] = json!(self.auto_successor().is_some() && self.target().is_none());
        let playlist = next.map_or(Some(self.lib.active.as_str()), Entry::playlist_id);
        if let Some(pid) = playlist {
            view["playlist_in"] = json!(pid);
            view["url_in"] = row["url"].clone();
            if let Some(id) = row.get("row_id") {
                view["row_in"] = id.clone();
            }
        }
        if !revision.is_empty() {
            view["plan_revision"] = json!(revision);
        }
        if let Some(join) = join.filter(|x| x.is_finite() && *x >= 0.) {
            view["join"] = json!(join);
        }
        if let Some(mut report) = report {
            report["title_out"] = json!(title_out);
            report["title_in"] = json!(title_in);
            view["preview"] = report;
        }
        view
    }

    // A snapshot can race with the drain's cancellation. Hide the old live
    // plan immediately if its exact candidate or transition settings changed.
    pub(in crate::engine) fn live_exit_current(&self) -> bool {
        if let Some(next) = self.auto_successor() {
            return self.auto_target(next).is_some();
        }
        let Some(mix) = &self.pending_mix else {
            return false;
        };
        self.mix_candidate_current(&mix.item, &mix.settings, mix.reference)
    }

    fn mix_candidate_current(
        &self,
        item: &Entry,
        settings: &[Value; LIVE_KEYS.len()],
        reference: Option<Reference>,
    ) -> bool {
        if LIVE_KEYS
            .iter()
            .zip(settings)
            .any(|(key, value)| !same_live_option(key, &self.s[*key], value, smart(&self.s)))
        {
            return false;
        }
        if let Some(next) = self.next_order() {
            return same(item, next)
                && item.audio_key() == next.audio_key()
                && intro(item) == intro(next)
                && reference == self.reference(next);
        }
        let Some((p, i)) = self.lib.peek() else {
            return false;
        };
        let row = &p.tracks[i];
        if item.playlist_id() != Some(p.id.as_str()) || !item.matches_row(row) {
            return false;
        }
        let (resume, heard) = self
            .resume
            .as_ref()
            .filter(|(item, _)| item.matches_row(row) && item.playlist_id() == Some(p.id.as_str()))
            .map(|(item, at)| (*at, item.heard))
            .or_else(|| {
                self.earlier
                    .get(store::row_key(row))
                    .filter(|point| point.pid == p.id)
                    .map(|point| (point.at, point.heard))
            })
            .unwrap_or_default();
        let current_reference = self.current.as_ref().and_then(|old| {
            (matches!(&old.origin, Origin::Playlist(pid) | Origin::Replay(Some(pid)) if pid == &p.id)
                && smart(&self.s)
                && p.smart_mix()
                && old.audio_key() == old.key()
                && item.audio_key() == item.key())
            .then(|| Reference::pair(&old.meta, row))
            .flatten()
        });
        item.resume_at == resume
            && item.heard == heard
            && intro(item) == cue(item, row, "mix_intro")
            && reference == current_reference
    }

    fn frozen_display(&self) -> Option<&FrozenMix> {
        let saved = self.frozen_mix.as_ref()?;
        let old = self.current.as_ref()?;
        let (row, next, resume) = self.display_next()?;
        if self.target().is_some()
            || !saved.next.matches_row(row)
            || saved.next.resume_at != resume
            || next
                .is_some_and(|n| !same(&saved.next, n) || saved.next.audio_key() != n.audio_key())
            || saved.epoch != self.track_epoch
            || saved.outgoing != old.audio_key()
            || self.elapsed() >= saved.range.0
            || !self.mix_candidate_current(&saved.next, &saved.settings, saved.reference)
        {
            return None;
        }
        let paid = old.is_request() && !matches!(old.origin, Origin::Test);
        if paid
            && old.total_heard(&self.playback) + (saved.range.0 - self.elapsed()).max(0.)
                < REFUND_BEFORE
        {
            return None;
        }
        Some(saved)
    }

    pub(in crate::engine) fn freeze_display_mix(&mut self) {
        let graph = self.active_transition(true);
        if graph["ready"] != true
            || !matches!(
                graph["status"].as_str(),
                Some("live" | "prepared" | "paused")
            )
        {
            self.frozen_mix = None;
            return;
        }
        let Some(revision) = graph["plan_revision"]
            .as_str()
            .filter(|s| s.starts_with("pair:"))
        else {
            return;
        };
        let report = graph["preview"].clone();
        if !report["envelope"].is_array() {
            return;
        }
        let Some(old) = &self.current else { return };
        let (next, range) = if graph["status"] == "live" {
            let Some(mix) = &self.pending_mix else { return };
            let (Some((a, b, cut)), _, true, _) = self.playback.transition_status() else {
                return;
            };
            (
                mix.item.clone(),
                (self.position + a, self.position + b, cut),
            )
        } else {
            let Some((_, Some(next), _)) = self.display_next() else {
                return;
            };
            let Some((range, "prepared")) = self.forecast_exit() else {
                return;
            };
            (next.clone(), range)
        };
        if !range.0.is_finite() || self.elapsed() >= range.0 {
            return;
        }
        self.frozen_mix = Some(FrozenMix {
            epoch: self.track_epoch,
            outgoing: old.audio_key(),
            reference: self.reference(&next),
            next,
            settings: live_settings(&self.s),
            range,
            revision: revision.to_owned(),
            report,
        });
    }

    // An unopened next source must never make the outgoing volume jump.
    // Preserve the actual confirmed plan before a seek drops its decoder.
    // A changed queue head, settings or input stamp cannot promote it.
    pub(in crate::engine) fn remember_live_mix(&mut self) {
        if !self.live_exit_current() {
            return;
        }
        let Some((pair, hints)) = self.playback.planned_pair() else {
            return;
        };
        let Some(old) = self.current.as_ref().filter(|a| a.audio_key() == a.key()) else {
            return;
        };
        let Some(next) = self
            .pending_mix
            .as_ref()
            .map(|m| &m.item)
            .filter(|b| b.audio_key() == b.key())
        else {
            return;
        };
        let (old, next) = (old.meta.clone(), next.meta.clone());
        self.remember_pair(&old, &next, hints, pair);
    }

    pub(super) fn soften_automatic_end(&self) {
        if self.target().is_none() && (self.next_order().is_some() || self.lib.peek().is_some()) {
            self.playback.soften_end(self.switch_fade_ms());
        } else {
            // The queue may have emptied after a fallback was armed. Keep
            // an already audible ramp, but do not fade into a removed song.
            self.playback.can_overlap();
        }
    }
}

// Preserve the on/off state of old profiles. Historical duration, curve
// and filter preferences no longer constrain automatic planning.
fn smart(settings: &Value) -> bool {
    settings["crossfade_seconds"].as_u64().unwrap_or_default() > 0
}

fn gapless(settings: &Value) -> bool {
    settings["crossfade_gapless"] != false
}

fn cue_seconds(item: &Entry, seconds: f64) -> f64 {
    if (0.15..=24.).contains(&seconds) && item.audio_key() == item.key() {
        seconds
    } else {
        0.
    }
}

fn cue(item: &Entry, row: &Value, field: &str) -> f64 {
    let measured = row["mix_duration"]
        .as_f64()
        .or_else(|| row["duration"].as_f64())
        .unwrap_or_default();
    if !crate::store::same_mix_duration(measured, item.duration()) {
        return 0.;
    }
    cue_seconds(item, row[field].as_f64().unwrap_or_default())
}

fn intro(item: &Entry) -> f64 {
    cue(item, &item.meta, "mix_intro")
}

// How much of the end may be consumed (overlap AND trimmed outro) while
// leaving the protected audible time intact. Seeking is not listening time.
fn paid_overlap_budget(item: &Entry, audible: f64) -> f64 {
    if item.is_request() && !matches!(item.origin, Origin::Test) {
        (item.heard + audible - REFUND_BEFORE).max(0.)
    } else {
        f64::INFINITY
    }
}

pub(super) fn protect_request_intro(item: &Entry, duration: f64) -> bool {
    item.is_request()
        && !matches!(item.origin, Origin::Test)
        && duration < REFUND_BEFORE + crate::audio::crossfade::TAIL_SECONDS + 1.
}

// New content-skipping candidates are restricted to personal recordings.
pub(super) fn deep_entry(old: &Entry, next: &Entry) -> bool {
    [old, next]
        .iter()
        .all(|e| !matches!(e.origin, Origin::Order(_) | Origin::Donation(_)))
}

fn head_seconds(smart: bool, duration: f64, budget: f64, expected: f64, intro: f64) -> f64 {
    let base = if smart {
        budget.min(crate::audio::crossfade::HEAD_SECONDS)
    } else {
        budget.min(duration + 5.)
    };
    if intro == 0. {
        return base;
    }
    // Read enough *past* the mark to verify the onset and mix audible
    // material. head_bytes adds another second and caps the allocation.
    base.max((intro + duration).min(expected - 1.25))
}

// A successor can supply enough decoded music for a blend long before
// its independent download completes. Only the download can set the
// duration here. A buffered prefix bounds this blend and nothing else.
async fn incoming_span(
    inner: &Shared,
    start: &mut Start,
    mark: f64,
    smart: bool,
    limit: f64,
) -> f64 {
    if start.expected > 0. {
        return (start.expected - start.seek).max(0.);
    }
    let cache = inner.lock().cache.clone();
    let context = if smart {
        crate::audio::crossfade::HEAD_SECONDS
    } else {
        5.
    };
    let probe = context.max(mark + 3. * limit.min(5.));
    tokio::select! {
        biased;
        copy = cache.wait_for_file(&start.key) => {
            start.expected = copy.seconds;
            (copy.seconds - start.seek).max(0.)
        }
        Some(bytes) = start.pcm.head(probe, mark) => crate::audio::pcm_time(bytes.len()).0,
    }
}

pub(super) fn seconds(item: &Entry, settings: &Value) -> f64 {
    if smart(settings) {
        f64::from(crate::audio::crossfade::MAX_SECONDS)
    } else if item.is_request() {
        0.
    } else {
        settings["switch_fade_ms"]
            .as_u64()
            .unwrap_or_default()
            .min(5000) as f64
            / 1000.
    }
}

// Give a slow standby decoder a head start. In Smart mode also leave
// space for a quiet lead-in / runout without spending the actual blend.
pub(super) fn reserve(item: &Entry, settings: &Value) -> f64 {
    let overlap = seconds(item, settings);
    if overlap == 0. {
        0.
    } else if smart(settings) {
        crate::audio::crossfade::TAIL_SECONDS
    } else {
        overlap + 10.
    }
}

fn head(e: &mut Engine, generation: u64, settings: &Value) -> Option<Entry> {
    if e.generation != generation
        || e.paused
        || e.target().is_some()
        || LIVE_KEYS
            .iter()
            .any(|k| !same_live_option(k, &e.s[*k], &settings[*k], smart(settings)))
        || (e.auto_mix.is_none()
            && e.current
                .as_ref()
                .is_none_or(|old| seconds(old, settings) == 0.))
    {
        return None;
    }
    transition_next(e)
}

fn transition_next(e: &mut Engine) -> Option<Entry> {
    let item = if let Some(next) = e.auto_successor() {
        next.clone()
    } else if let Some(item) = e.next_order() {
        item.clone()
    } else {
        let (p, i) = e.lib.peek()?;
        let pid = p.id.clone();
        e.predict_song(&pid, i)?
    };
    let old = e.current.as_ref()?;
    if (!smart(&e.s)
        && (old.is_request() || item.is_request() || item.resume_at != 0. || item.heard != 0.))
        || item.audio_key() == old.audio_key()
    {
        return None;
    }
    Some(item)
}

// EOF can win even before the standby has opened. Mark only an eligible
// natural successor. A manual selection or interruption clears the mark.
pub(super) fn marked_successor(e: &mut Engine) -> bool {
    gapless(&e.s)
        && !e.paused
        && e.target().is_none()
        && e.current
            .as_ref()
            .is_some_and(|old| seconds(old, &e.s) > 0.)
        && transition_next(e).is_some_and(|item| {
            item.resume_at == 0.
                && item.heard == 0.
                && !protect_request_intro(&item, item.duration())
        })
}

pub(super) async fn apply_natural_intro(
    inner: &Shared,
    generation: u64,
    item: &Entry,
    start: &mut Start,
) {
    if start.continuation.is_some()
        || start.seek != 0.
        || item.heard != 0.
        || protect_request_intro(item, start.expected)
        || start.key != item.key()
    {
        return;
    }
    let hints = CueHints {
        intro: {
            let e = inner.lock();
            if e.generation != generation || !gapless(&e.s) {
                return;
            }
            e.mix_intro(item)
        },
        ..CueHints::default()
    };
    {
        // A late or partial standby must not hold up the next track for
        // a slow network. Cancellation keeps all PCM already read.
        let _ = tokio::time::timeout(
            Duration::from_millis(150),
            start.pcm.head(hints.intro.max(3.), hints.intro),
        )
        .await;
    }
    let smart = {
        let e = inner.lock();
        if e.generation != generation
            || e.target().is_some()
            || seconds(item, &e.s) == 0.
            || !gapless(&e.s)
        {
            return;
        }
        smart(&e.s)
    };
    let head = start.pcm.buffered_head();
    let bytes = hints.fallback_bytes(head, smart);
    if bytes > 0 {
        // The profile still describes the complete original recording.
        if let Some(tap) = &mut start.capture {
            tap.feed(&head[..bytes]);
        }
        start.seek += start.pcm.discard_intro(bytes);
    }
}

fn same(a: &Entry, b: &Entry) -> bool {
    a.resume_at == b.resume_at
        && a.heard == b.heard
        && match (&a.origin, &b.origin) {
            (Origin::Playlist(x), Origin::Playlist(y)) => x == y && a.matches_row(&b.meta),
            _ => a.id == b.id && a.url() == b.url(),
        }
}

// Observe queue changes without consuming the playback loop's wake.
// Manual Next has its own channel to claim an in-flight decoder.
async fn head_changed(
    updates: &mut tokio::sync::watch::Receiver<()>,
    inner: &Shared,
    generation: u64,
    settings: &Value,
    expected: Option<&Entry>,
    reference: Option<Reference>,
) {
    let mut backup_ms = settings["switch_fade_ms"].clone();
    while updates.changed().await.is_ok() {
        let mut e = inner.lock();
        if e.generation != generation {
            return;
        }
        if e.target().is_some() {
            continue;
        }
        // Even a drain with no eligible candidate must wake when the user
        // enables Smart or adjusts the automatic mode.
        if TRANSITION_KEYS
            .iter()
            .any(|key| !same_live_option(key, &e.s[*key], &settings[*key], smart(settings)))
        {
            return;
        }
        if smart(settings) && backup_ms != e.s["switch_fade_ms"] {
            backup_ms = e.s["switch_fade_ms"].clone();
            // The fallback deadline is independent of the current slider.
            // If already armed, refresh its unheard duration, not Smart DSP.
            if e.playback.has_release() || e.playback.decoded() - e.playback.played() <= 0.4 {
                e.soften_automatic_end();
            }
        }
        match (expected, head(&mut e, generation, settings)) {
            (Some(old), Some(new))
                if same(old, &new)
                    && intro(old) == intro(&new)
                    && e.reference(&new) == reference => {}
            (None, None) => e.soften_automatic_end(),
            _ => break,
        }
    }
}

pub(super) async fn drain(
    inner: &Shared,
    generation: u64,
    settings: &Value,
    mut out: Output,
    playback: &Playback,
    length: f64,
    (outgoing_file, outgoing_gain): (Option<&Arc<crate::media::CacheFile>>, f64),
) -> Result<bool> {
    let soften = || {
        let e = inner.lock();
        if e.generation == generation {
            e.soften_automatic_end();
        }
    };
    let mut updates = inner.lock().events.changes();
    let mut effective = settings.clone();
    loop {
        let (request, requested) = oneshot::channel();
        let (candidate, prepared, reference) = {
            let mut e = inner.lock();
            if e.generation != generation {
                return Ok(false);
            }
            // The active decoder's route and gain contract cannot change
            // here. Transition controls can, so refresh just those keys.
            for key in TRANSITION_KEYS {
                effective[key] = e.s[key].clone();
            }
            let settings = &effective;
            let item = head(&mut e, generation, settings);
            if smart(settings) && item.is_some() {
                // A verified smart candidate owns the tail. Disarm a merely
                // speculative simple release, never one already audible.
                playback.can_overlap();
            } else {
                e.soften_automatic_end();
            }
            let prepared = item.as_ref().and_then(|next| e.auto_target(next));
            let reference = item.as_ref().and_then(|next| e.reference(next));
            e.pending_mix = item
                .as_ref()
                .filter(|_| prepared.is_none())
                .map(|item| PendingMix {
                    item: item.clone(),
                    proxy: e.proxy.clone(),
                    normalize: settings["normalize"] == true,
                    settings: live_settings(settings),
                    reference,
                    request,
                });
            (item, prepared, reference)
        };
        let settings = &effective;
        let changed = head_changed(
            &mut updates,
            inner,
            generation,
            settings,
            candidate.as_ref(),
            reference,
        );
        tokio::pin!(changed);
        // An unopened or stalled smart source gets the entire useful mix
        // window. Only at its minimum viable overlap do we arm a short
        // simple release, and only if a real plan has not already won.
        let fallback = async {
            if smart(settings) && candidate.is_some() {
                playback.wait_remaining_seconds(0.4).await;
                soften();
            }
            std::future::pending::<()>().await
        };
        tokio::pin!(fallback);
        // When the queue is empty or preparation fails, wait for a different
        // candidate or EOF. Repeated state notifications must not retry a URL.
        let (item, mut start, requested, planned) = tokio::select! {
            biased;
            done = out.finish() => return done.map(|()| false),
            _ = &mut changed => continue,
            Some(ready) = async {
                let attempt = async {
                    // Release a manual Next waiting on this channel if opening
                    // the decoder fails, even while we keep watching the queue.
                    let item = candidate.as_ref()?;
                    if let Some(target) = prepared {
                        // Keep the open incoming source in the engine until the
                        // handoff. Pausing the lead-in cancels this wait only.
                        if !playback.can_overlap() {
                            return None;
                        }
                        playback.wait_fade(target).await;
                        let mut e = inner.lock();
                        if e.generation != generation { return None; }
                        let (start, plan) = e.take_auto(item)?;
                        return Some((item, start, requested, Some(plan)));
                    }
                    let start = prepare(inner, item, item.resume_at, false, item.trace(), None).await.ok()?;
                    Some((item, start, requested, None))
                }.await;
                if attempt.is_none() { soften(); }
                attempt
            } => ready,
            _ = &mut fallback => unreachable!(),
        };
        // Keep an unmodified start available for manual Next and for a
        // normal handoff if silence or a short clip rules out a mix.
        let plan = tokio::select! {
            biased;
            Ok(reply) = requested => {
                let _ = reply.send(start);
                return out.finish().await.map(|()| false);
            }
            done = out.finish() => {
                done?;
                if length > 0. {
                    crate::media::check_duration(playback.played(), length)?;
                }
                None
            }
            _ = &mut changed => continue,
            Some(plan) = async {
                let attempt = async {
                    if let Some(plan) = planned {
                        return Some((plan, None));
                    }
                    // At EOF the decoder, not catalogue metadata, determines
                    // how much audio remains. On the stream route count only
                    // audible frames already sent, plus the unplayed remainder.
                    let actual_segment = playback.decoded();
                    let (source_duration, paid_budget) = {
                        let e = inner.lock();
                        let audible = playback.heard() + (actual_segment - playback.played()).max(0.);
                        let available = playback.free_tail(actual_segment);
                        (e.position + actual_segment, paid_overlap_budget(e.current.as_ref()?, audible).min(available))
                    };
                    // Leave an unblended middle on short interludes.
                    let smart = smart(settings);
                    let minimum = if smart { 0.4 } else { 0.05 };
                    if paid_budget < minimum { return None; }
                    let limit = seconds(item, settings);
                    let preserve_edges = !gapless(settings) || start.seek > 0. || item.heard > 0. || protect_request_intro(item, start.expected);
                    let mark = if preserve_edges || start.key != item.audio_key() { 0. } else { inner.lock().mix_intro(item) };
                    let span = incoming_span(inner, &mut start, mark, smart, limit).await;
                    let budget = if smart && !preserve_edges && source_duration.is_finite() {
                        (source_duration.min(span) / 3.).min(actual_segment)
                    } else { actual_segment.min(span) / 3. }.min(paid_budget);
                    let duration = limit.min(budget);
                    let reference = reference.filter(|r| r.compatible(source_duration));
                    let hints = CueHints {
                        reference: if preserve_edges { None } else { reference },
                        intro: mark,
                        outro: if preserve_edges {0.} else {inner.lock().current_outro()},
                        incoming_seconds: span,
                        preserve_edges,
                        deep_entry: inner.lock().current.as_ref().is_some_and(|old| deep_entry(old, item)),
                    };
                    let fixed = smart && !preserve_edges && start.live_gain.is_none();
                    let inputs = outgoing_file.zip(start.pcm.cache_file())
                        .filter(|_| fixed)
                        .map(|(a, b)| PairInputs::new([a, b], [outgoing_gain, start.gain]));
                    let get_prepared = |e: &Engine| {
                        if !fixed { return None; }
                        let a = e.current.as_ref()?;
                        if a.live_gain.is_some() { return None; }
                        let pair = e.prepared_mix(&a.meta, &item.meta, hints)?;
                        let (join, end, _) = pair.display_exit(source_duration, actual_segment, span)?;
                        (end - join <= paid_budget).then_some(pair)
                    };
                    let mut prepared = get_prepared(&inner.lock());
                    if duration < minimum && prepared.is_none() {
                        return None;
                    }
                    // Only an already verified local pair can ask for more
                    // than the ordinary standby decoder's 29 s head limit.
                    let deep_window = |pair: Option<&Arc<crate::audio::crossfade::PreparedPair>>| {
                        let pair = pair?;
                        let stamp = pair.inputs.as_ref()?;
                        (pair.required_head_seconds() > 29.
                            && inputs.as_ref().is_some_and(|actual| stamp.same(actual)))
                            .then(|| (pair.required_head_seconds().ceil() as u32 + 1).min(41))
                    };
                    if start.expected > 0. && deep_window(prepared.as_ref()).is_none() {
                        let head = head_seconds(smart, duration, budget, span, mark)
                            .max(reference.map_or(0., Reference::head))
                            // head_bytes already adds a second of context.
                            .max(prepared.as_ref().map_or(0., |p| (p.required_head_seconds() - 0.99).max(0.)));
                        start.pcm.head(head, mark).await?;
                    }
                    let window = if smart { budget } else { duration };
                    let _priority = if smart {
                        let mut e = inner.lock();
                        if e.generation != generation { return None; }
                        // The background worker may have finished during the head read.
                        if prepared.is_none() { prepared = get_prepared(&e); }
                        let a = e.current.as_ref()?.meta.clone();
                        Some(e.prioritize_live_pair(&a, &item.meta))
                    } else { None };
                    if let Some(seconds) = deep_window(prepared.as_ref())
                        && start.pcm.buffered_head().len() < crate::audio::pcm_bytes(f64::from(seconds))
                    {
                        start.pcm.mix_window(seconds).await?;
                    }
                    if !playback.can_overlap() {
                        return None;
                    }
                    let bytes = start.pcm.buffered_head();
                    // Downsample the intro before plan_fade waits for the device cursor.
                    // Keep the original capture empty: Next or EOF can still take this
                    // decoder and feed the same bytes through normal playback.
                    let mut capture = start.capture.as_ref().and_then(|_| {
                        inner.lock().profiles.capture(&start.key, start.expected)
                    });
                    if let Some(tap) = &mut capture {
                        tap.feed(bytes);
                    }
                    let (plan, saved) = playback.plan_fade(bytes, window, smart, start.live_gain.as_ref(), hints, FadeContext { source_duration, max_target_seconds: paid_budget, inputs, prepared }).await?;
                    start.capture = capture;
                    Some((plan, saved.map(|pair| (pair, hints))))
                }.await;
                if attempt.is_none() { soften(); }
                attempt
            } => Some(plan),
            _ = &mut fallback => unreachable!(),
        };
        let finished = plan.is_none();
        let mut skipped_padding = 0.;
        {
            let mut e = inner.lock();
            let next = head(&mut e, generation, settings);
            if !finished
                && next.as_ref().is_none_or(|n| {
                    !same(item, n) || intro(item) != intro(n) || e.reference(n) != reference
                })
            {
                continue;
            }
            if let Some(next) = next
                && same(item, &next)
                && policy(&next, &start.track, start.expected, &e.s).is_ok()
            {
                let Some((mut plan, saved)) = plan else {
                    if start.capture.is_some() {
                        start.capture = e.profiles.capture(&start.key, start.expected);
                    }
                    e.advance_mix(next);
                    e.current.as_mut().unwrap().ready = item.ready.clone();
                    e.natural_intro_for = e.current.as_ref().map(|current| current.id);
                    e.prepared = Some(start);
                    return Ok(true);
                };
                let safe = e.request_overlap_safe();
                if safe {
                    let bytes = start.pcm.take_head();
                    let incoming = playback.successor();
                    if let Some(gain) = &start.live_gain {
                        incoming.normalize_live(gain.clone());
                    }
                    incoming.volume(
                        e.s["volume_self"].as_f64().unwrap_or(0.5),
                        e.s["volume_stream"].as_f64().unwrap_or(0.7),
                    );
                    if next.is_request() && !string(&e.s, "device_stream").is_empty() {
                        incoming.require_stream();
                    }
                    match out.transition(incoming.clone(), &mut plan, bytes, safe) {
                        Ok((written, seconds)) => {
                            start.seek += plan.offset();
                            start.pcm.skip_intro(plan.offset());
                            let mut info = plan.info.take();
                            info["rev"] = json!(e.last_mix["rev"].as_u64().unwrap_or_default() + 1);
                            info["seconds"] = json!(seconds);
                            let previous = e.current.as_ref().unwrap();
                            info["title_out"] = json!(string(&previous.meta, "title"));
                            if let Origin::Playlist(pid) | Origin::Replay(Some(pid)) =
                                &previous.origin
                            {
                                info["playlist_out"] = json!(pid);
                                info["url_out"] = json!(previous.url());
                                if let Some(row) = previous.meta.get("row_id") {
                                    info["row_out"] = row.clone();
                                }
                            }
                            info["title_in"] = json!(string(&next.meta, "title"));
                            if let Some((pair, hints)) = saved {
                                let old = previous.meta.clone();
                                e.remember_previous_pair(&old, &next.meta, hints, pair);
                            }
                            e.advance_mix(next);
                            // A preview of a different pair may still be open. Bind
                            // the live graph to this exact playback occurrence.
                            info["eid_in"] = json!(e.current.as_ref().unwrap().id);
                            info["track_epoch"] = json!(e.track_epoch);
                            e.last_mix = info;
                            e.current.as_mut().unwrap().ready = item.ready.clone();
                            e.playback = incoming;
                            e.position = start.seek;
                            e.mark_entry_mix(
                                start.seek,
                                plan.offset() > 0. && item.resume_at == 0.,
                            );
                            start.continuation = Some((out, written));
                            e.prepared = Some(start);
                            return Ok(true);
                        }
                        Err(bytes) => {
                            start.pcm.restore_head(bytes);
                            if gapless(settings)
                                && e.current.as_ref().is_some_and(|old| deep_entry(old, &next))
                            {
                                skipped_padding = playback.trim_missed_padding(&plan);
                            }
                        }
                    }
                }
            }
        }
        if !finished {
            // A confirmed quiet ending already has a release. Applying the
            // manual fallback ramp here could bury the final phrase of A.
            if skipped_padding == 0. {
                soften();
            }
            out.finish().await?;
            {
                // Duration validation concerns decoded frames, including
                // verified padding. Playback credit uses the device cursor.
                crate::media::check_duration(playback.played() + skipped_padding, length)?;
                let mut e = inner.lock();
                if let Some(next) = head(&mut e, generation, settings)
                    && same(item, &next)
                    && policy(&next, &start.track, start.expected, &e.s).is_ok()
                {
                    // The unconsumed head will be captured by normal playback.
                    if start.capture.is_some() {
                        start.capture = e.profiles.capture(&start.key, start.expected);
                    }
                    e.advance_mix(next);
                    e.current.as_mut().unwrap().ready = item.ready.clone();
                    e.natural_intro_for = e.current.as_ref().map(|current| current.id);
                    e.prepared = Some(start);
                    return Ok(true);
                }
            }
        }
        return Ok(false);
    }
}

#[test]
fn a_resolved_shorter_cut_ignores_borrowed_cues_before_and_after_mix_off() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = vec![
        json!({"url":"https://example.test/a","mix_duration":180,"mix_intro":2.4,"mix_outro":8.6}),
        json!({"url":"https://example.test/b","duration":180.}),
    ];
    e.lib.add(&pid, rows.clone());
    e.lib.apply_mix(&pid, rows, vec![0, 1], None, false);
    e.take_next();
    assert_eq!(e.current_outro(), 8.6);
    e.current.as_mut().unwrap().meta["duration"] = json!(120);
    assert_eq!(e.current_outro(), 0.);
    assert_eq!(e.mix_intro(e.current.as_ref().unwrap()), 0.);
    e.harmonic_off(&pid);
    assert_eq!(e.current_outro(), 0.);
}

#[tokio::test]
async fn late_album_duration_uses_the_prepared_graph_without_reopening_the_successor() {
    use crate::audio::crossfade::{PreparedPair, render_preview};
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let url = "https://example.test/b";
    let a = json!({"url":"https://example.test/a","duration":180.});
    e.s["crossfade_seconds"] = json!(5);
    e.s["crossfade_gapless"] = json!(true);
    e.s["normalize"] = json!(false);
    e.seed_test_profile(&json!({"url":url,"duration":180,"mix_bpm":95,"mix_intro":2.}));
    e.lib.add(&pid, vec![a.clone(), json!({"url":url})]);
    e.play_at(&pid, 0);
    // Inspect the single-threaded queue before any network future can run.
    e.prefetch_next();
    let next = e.upcoming[0].item.clone();
    let task = e.upcoming[0].task.id();
    assert_eq!(e.mix_intro(&next), 2.);
    e.lib.update_tracks(
        &pid,
        vec![(1, url.into(), json!({"title":"Short cut","duration":120.}))],
    );
    e.prefetch_next();
    for job in &e.upcoming {
        job.task.abort();
    }
    let b = transition_next(&mut e).unwrap();
    assert_eq!(b.id, next.id);
    assert_eq!(e.upcoming[0].task.id(), task);
    assert!(Arc::ptr_eq(&b.ready, &next.ready));
    assert_eq!(e.mix_intro(&b), 0.);
    let tail = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(14 * 44100);
    let head = [[0; 2], 8000i16.to_le_bytes()].concat().repeat(14 * 44100);
    let hints = CueHints {
        deep_entry: true,
        incoming_seconds: 120.,
        ..Default::default()
    };
    let plan = render_preview(&tail, &head, 180., hints, [None, None]).unwrap();
    let pair = Arc::new(PreparedPair::new(plan, &tail, &head).unwrap());
    e.remember_pair(&a, &b.meta, hints, pair.clone());
    let graph = e.active_transition(false);
    assert_eq!(
        graph["plan_revision"],
        format!("pair:{}", pair.revision),
        "{graph}"
    );
    assert_eq!(graph["title_in"], "Short cut");
}

#[test]
fn newly_measured_playing_row_and_next_intro_supply_both_marks() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let first = json!({"url":"https://example.test/a","duration":180.});
    let second = json!({"url":"https://example.test/b","duration":180.});
    e.lib.add(&pid, vec![first.clone(), second.clone()]);
    e.take_next();
    let url = e.current.as_ref().unwrap().url().to_owned();
    assert_eq!(e.current_outro(), 0.);
    let mut rows = vec![first, second];
    rows[0]["mix_outro"] = json!(8.6);
    rows[1]["mix_intro"] = json!(5.5);
    e.lib.apply_mix(
        &pid,
        rows,
        vec![0, 1],
        Some(crate::store::MixFocus::Playing(url)),
        false,
    );
    e.s["crossfade_seconds"] = json!(12);
    assert_eq!(e.current_outro(), 8.6);
    assert!(marked_successor(&mut e));
    assert_eq!(intro(&transition_next(&mut e).unwrap()), 5.5);
    assert_eq!(head_seconds(true, 8., 8., 24., 5.5), 13.5);
    assert_eq!(head_seconds(false, 5., 8., 24., 5.5), 10.5);
    assert_eq!(head_seconds(true, 8., 8., 24., 0.), 8.);
    assert_eq!(head_seconds(true, 5., 5., 15., 13.), 13.75);
    e.s["crossfade_seconds"] = json!(0);
    e.s["switch_fade_ms"] = json!(0);
    assert!(!marked_successor(&mut e));
    e.s["crossfade_seconds"] = json!(12);
    assert!(e.skip_live());
    assert!(!marked_successor(&mut e));
    e.finish(true);
    assert!(e.natural_intro_for.is_none());
    assert_eq!(e.position, 0.);
}

#[test]
fn natural_intro_respects_alternates_short_requests_and_later_selections() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(12);
    let item = |e: &mut Engine, origin, id| {
        e.entry(
            origin,
            json!({"url":format!("https://example.test/{id}"),"mix_intro":5.5}),
            String::new(),
        )
    };
    let first = item(&mut e, Origin::Manual, 1);
    let mut second = item(&mut e, Origin::Manual, 2);
    second.alternative = Some("https://example.test/alternate".into());
    assert_eq!(intro(&second), 0.);
    let request = item(&mut e, Origin::Order("o".into()), 3);
    assert_eq!(intro(&request), 5.5);
    e.select_entry(first, 0.);
    e.orders.push_back(request);
    assert!(!marked_successor(&mut e));
    e.orders.clear();
    second.alternative = None;
    second.heard = 10.;
    e.orders.push_back(second);
    assert!(!marked_successor(&mut e));
    e.natural_intro_for = e.current.as_ref().map(|item| item.id);
    e.interrupt(1.);
    assert!(e.natural_intro_for.is_none());
}

#[test]
fn legacy_limits_do_not_force_smart_mix_or_shorten_plain_fades() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let song = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a"}),
        String::new(),
    );
    let mut settings = json!({"crossfade_seconds":1,"crossfade_beat":false,"crossfade_curve":"linear","switch_fade_ms":5000});
    assert!(smart(&settings));
    assert_eq!(seconds(&song, &settings), 12.);
    assert!(reserve(&song, &settings) >= 25.);
    settings["crossfade_seconds"] = json!(0);
    assert!(!smart(&settings));
    assert_eq!(seconds(&song, &settings), 5.);
    assert!(reserve(&song, &settings) >= 10.);
}

#[test]
fn only_the_matching_manual_start_can_claim_a_mix() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let item = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a"}),
        String::new(),
    );
    let (request, mut requested) = oneshot::channel();
    e.pending_mix = Some(PendingMix {
        item: item.clone(),
        proxy: e.proxy.clone(),
        normalize: true,
        settings: live_settings(&e.s),
        reference: None,
        request,
    });
    let mut other = item.clone();
    other.id += 1;
    assert!(e.claim_mix(&other).is_none());
    other.id = item.id;
    other.resume_at = 0.5;
    assert!(e.claim_mix(&other).is_none());
    e.s["normalize"] = json!(false);
    assert!(e.claim_mix(&item).is_none());
    e.s["normalize"] = json!(true);
    let _waiting = e.claim_mix(&item).unwrap();
    assert!(requested.try_recv().is_ok());
    assert!(e.claim_mix(&item).is_none());
}

#[test]
fn smart_crossfade_accepts_all_queue_origins_and_rejects_stale_candidates() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(6);
    e.s["orders_first"] = json!(false);
    let settings = e.s.clone();
    for (i, origin) in [
        Origin::Test,
        Origin::Order("o".into()),
        Origin::Donation(Donation {
            label: "donor".into(),
            test: false,
        }),
    ]
    .into_iter()
    .enumerate()
    {
        let song = e.entry(
            Origin::Manual,
            json!({"url":"https://example.test/a"}),
            String::new(),
        );
        let order = e.entry(
            origin,
            json!({"url":format!("https://example.test/{i}")}),
            "viewer".into(),
        );
        assert_eq!(seconds(&order, &settings), 12.);
        e.select_entry(song.clone(), 0.);
        e.orders.push_back(order.clone());
        let generation = e.generation;
        assert!(head(&mut e, generation, &settings).is_some());
        e.orders.clear();
        let test = matches!(order.origin, Origin::Test);
        e.select_entry(order, 0.);
        e.orders.push_back(song);
        let generation = e.generation;
        assert!(head(&mut e, generation, &settings).is_some());
        assert_eq!(e.request_overlap_safe(), test);
        e.current.as_mut().unwrap().heard = REFUND_BEFORE;
        assert!(e.request_overlap_safe());
        e.orders.clear();
    }
    let song = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a"}),
        String::new(),
    );
    e.select_entry(song, 0.);
    for url in ["https://example.test/b", "https://example.test/c"] {
        let entry = e.entry(Origin::Manual, json!({"url":url}), String::new());
        e.orders.push_back(entry);
    }
    let generation = e.generation;
    let planned = head(&mut e, generation, &settings).unwrap();
    e.orders.swap(0, 1);
    assert!(!same(
        &planned,
        &head(&mut e, generation, &settings).unwrap()
    ));
    e.s["crossfade_seconds"] = json!(0);
    assert!(head(&mut e, generation, &settings).is_none());
    e.s = settings.clone();
    e.command(&json!({"cmd":"seek","t":1.}));
    assert!(head(&mut e, generation, &settings).is_none());
    assert_eq!(e.orders.len(), 2);
    assert!(replies.try_recv().is_err());
}

#[test]
fn same_recording_different_redemptions_keep_live_fulfillment() {
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        e.s["orders_first"] = json!(false);
        let settings = e.s.clone();
        let old = e.entry(
            Origin::Manual,
            json!({"url":"https://example.test/old"}),
            String::new(),
        );
        e.select_entry(old, 0.);
        let meta = json!({"url":"https://example.test/shared","duration":180.});
        let a = e.entry(Origin::Order("a".into()), meta.clone(), "First".into());
        let b = e.entry(Origin::Order("b".into()), meta, "Second".into());
        let (aid, bid) = (a.id, b.id);
        e.orders.extend([a, b]);
        let generation = e.generation;
        let prepared = head(&mut e, generation, &settings).unwrap();
        assert_eq!(prepared.id, aid);
        e.external_status("a", true);
        if replace {
            assert_eq!(e.clear_orders(&[aid].into_iter().collect()), 1);
            let candidate = head(&mut e, generation, &settings).unwrap();
            assert_eq!(candidate.id, bid);
            assert!(!same(&prepared, &candidate));
            e.advance_mix(candidate);
            assert!(!e.current.as_ref().unwrap().fulfilled);
        } else {
            // The prepared copy has the old fulfillment state. Commit uses the live entry.
            e.advance_mix(prepared);
            assert!(e.current.as_ref().unwrap().fulfilled);
            e.finish(false);
            e.take_next();
        }
        assert_eq!(e.current.as_ref().unwrap().id, bid);
        assert!(replies.try_recv().is_err());
        e.finish(false);
        assert_eq!(replies.try_recv().unwrap(), ("b".into(), false));
        e.finish(false);
        assert!(replies.try_recv().is_err());
        assert_eq!(e.log.len(), 2);
        assert_eq!(e.log[0]["status"], "fulfilled");
        assert_eq!(e.log[1]["status"], "pending");
        assert_eq!(e.log[1]["decision"], "refund");
    }
}

#[test]
fn forecast_and_entry_survive_seek_and_only_follow_the_real_next_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["switch_fade_ms"] = json!(5000);
    e.s["orders_first"] = json!(false);
    let old = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a","duration":180.}),
        String::new(),
    );
    let b = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.}),
        String::new(),
    );
    let c = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/c","duration":15.}),
        String::new(),
    );
    e.select_entry(old, 0.);
    e.orders.extend([b, c]);
    e.entry_mix = Some((0., 4.5, 1.));
    let before = e.snapshot()["now"]["transition"].clone();
    // Before confirmation, the marker represents the extended musical upper bound.
    assert_eq!(before["exit"], json!([162., 180., 0.]));
    assert_eq!(before["exit_state"], "estimate");
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(e.forecast_exit());
    }
    println!("1000 estimated marker reads: {:?}", started.elapsed());
    for position in [30., 50., 5.] {
        e.command(&json!({"cmd":"seek","t":position}));
        let after = &e.snapshot()["now"]["transition"];
        assert_eq!(after["entry"], before["entry"]);
        assert_eq!(after["exit"], before["exit"]);
        assert_eq!(after["blending"], false);
    }
    e.orders.swap(0, 1);
    let after = &e.snapshot()["now"]["transition"];
    assert_eq!(after["entry"], before["entry"]);
    assert_eq!(after["exit"], json!([175., 180., 0.]));
    e.s["crossfade_seconds"] = json!(0);
    e.s["switch_fade_ms"] = json!(1000);
    assert_eq!(e.forecast_exit().unwrap().0, (179., 180., 0.));
    // With both modes enabled Smart uses its own 5-second budget, not 1.
    e.s["crossfade_seconds"] = json!(5);
    assert_eq!(e.forecast_exit().unwrap().0, (175., 180., 0.));
    e.orders.clear();
    assert!(e.snapshot()["now"]["transition"]["exit"].is_null());
    let short = e.entry(
        Origin::Order("short".into()),
        json!({"url":"https://example.test/short","duration":20.}),
        String::new(),
    );
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/next","duration":180.}),
        String::new(),
    );
    e.select_entry(short, 0.);
    e.orders.push_back(next);
    assert_eq!(e.forecast_exit().unwrap().0, (19.5, 20., 0.));
    e.s["switch_fade_ms"] = json!(0);
    assert!(e.forecast_exit().is_none());
}

#[test]
fn actual_duration_survives_cache_eviction_and_drives_panel_timeline() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    let url = "https://example.test/a";
    let meta = json!({"url":url,"duration":180.});
    let old = e.entry(Origin::Manual, meta.clone(), String::new());
    let track = Track {
        initial: None,
        secondary: None,
        checked: Instant::now(),
        meta,
        site: "localhost".into(),
        audio: music::Stream {
            url: url.into(),
            headers: String::new(),
        },
        video: None,
        proxy: String::new(),
    };
    assert!(old.ready.set(Ok(Arc::new(track))).is_ok());
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.}),
        String::new(),
    );
    e.select_entry(old, 0.);
    // Playback previously adopted a valid local duration instead of the
    // catalogue estimate. The local copy is no longer available.
    let current = e.current.as_mut().unwrap();
    current.meta["duration"] = json!(178.75);
    current.gain = Some(0.);
    e.orders.push_back(next);
    assert!(
        e.cache
            .file(&e.current.as_ref().unwrap().audio_key())
            .is_none()
    );
    assert_eq!(e.now(true).unwrap()["duration"], 178.75);
    assert_eq!(e.forecast_exit().unwrap().0, (160.75, 178.75, 0.));
    e.command(&json!({"cmd":"seek","t":180.}));
    assert_eq!(e.position, 178.25);
}

#[test]
fn prepared_standby_reserves_the_music_before_a_long_silent_runout() {
    use crate::audio::crossfade::{PreparedPair, render_preview};
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["crossfade_gapless"] = json!(true);
    e.s["normalize"] = json!(false);
    let rows =
        ["a", "b"].map(|v| json!({"url":format!("https://example.test/{v}"),"duration":180.}));
    let a = e.entry(Origin::Manual, rows[0].clone(), String::new());
    let b = e.entry(Origin::Manual, rows[1].clone(), String::new());
    e.select_entry(a, 0.);
    e.orders.push_back(b);
    e.paused = false;
    let mut tail = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(14 * 44100);
    tail.resize(tail.len() + crate::audio::pcm_bytes(31.42), 0);
    let head = [[0; 2], 8000i16.to_le_bytes()].concat().repeat(20 * 44100);
    let hints = CueHints {
        deep_entry: true,
        incoming_seconds: 180.,
        ..Default::default()
    };
    let plan = render_preview(&tail, &head, 180., hints, [None, None]).unwrap();
    let pair = Arc::new(PreparedPair::new(plan, &tail, &head).unwrap());
    e.remember_pair(&rows[0], &rows[1], hints, pair.clone());
    assert_eq!(e.current_outro(), 0.);
    e.reserve_mix();
    let capacity = e.playback.reserved_bytes();
    let graph = e.active_transition(true);
    assert_eq!(graph["plan_revision"], format!("pair:{}", pair.revision));
    assert!(capacity > crate::audio::pcm_bytes(33.88));
    assert!(
        pair.reuse_after_seek(&tail[tail.len() - capacity..], &head, 180., 180., None)
            .is_some()
    );
    e.orders.clear();
    e.reserve_mix();
    assert_eq!(e.playback.reserved_bytes(), crate::audio::pcm_bytes(29.));
}

#[test]
fn paid_overlap_budget_uses_decoded_length_and_actual_listening_credit() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["switch_fade_ms"] = json!(0);
    let old = e.entry(
        Origin::Order("paid".into()),
        json!({"url":"https://example.test/a","duration":35.}),
        "viewer".into(),
    );
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.}),
        String::new(),
    );
    e.select_entry(old, 0.);
    e.orders.push_back(next);
    assert_eq!(e.forecast_exit().unwrap().0, (30., 35., 0.));
    assert_eq!(paid_overlap_budget(e.current.as_ref().unwrap(), 34.5), 4.5);
    assert_eq!(paid_overlap_budget(e.current.as_ref().unwrap(), 29.5), 0.);
    assert!(!e.request_overlap_safe());
    // Seeking cannot count as audible time. Previously rendered credit can.
    e.position = 10.;
    assert!(e.forecast_exit().is_none());
    e.current.as_mut().unwrap().heard = 10.;
    assert_eq!(e.forecast_exit().unwrap().0, (30., 35., 0.));
    assert_eq!(paid_overlap_budget(e.current.as_ref().unwrap(), 24.5), 4.5);
    assert!(!e.request_overlap_safe());
    e.current.as_mut().unwrap().heard = 30.;
    assert!(e.request_overlap_safe());
}

#[tokio::test]
async fn enabling_smart_during_an_idle_drain_wakes_the_candidate_loop() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let (mut updates, generation, settings) = {
        let mut e = app.inner.lock();
        e.s["crossfade_seconds"] = json!(0);
        e.s["switch_fade_ms"] = json!(0);
        let updates = e.events.changes();
        let settings = e.s.clone();
        e.s["crossfade_seconds"] = json!(5);
        e.wake();
        (updates, e.generation, settings)
    };
    tokio::time::timeout(
        Duration::from_secs(1),
        head_changed(&mut updates, &app.inner, generation, &settings, None, None),
    )
    .await
    .expect("a new transition mode must not wait for EOF");
}

#[test]
fn a_live_marker_cannot_describe_the_old_queue_head() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["switch_fade_ms"] = json!(5000);
    e.s["orders_first"] = json!(false);
    let old = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a","duration":180.}),
        String::new(),
    );
    let b = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.}),
        String::new(),
    );
    let c = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/c","duration":15.}),
        String::new(),
    );
    e.select_entry(old, 0.);
    e.orders.extend([b.clone(), c]);
    let (request, _requested) = oneshot::channel();
    e.pending_mix = Some(PendingMix {
        item: b,
        proxy: e.proxy.clone(),
        normalize: e.s["normalize"] == true,
        settings: live_settings(&e.s),
        reference: None,
        request,
    });
    e.playback.mock_planned_exit((150., 180., 8.));
    assert_eq!(e.snapshot()["now"]["transition"]["exit_state"], "live");
    let active = e.current.as_ref().unwrap().id;
    let original = e.s.clone();
    let generation = e.generation;
    e.s["switch_fade_ms"] = json!(0);
    assert_eq!(
        e.snapshot()["now"]["transition"]["exit_state"],
        "live",
        "editing a backup must not hide a valid Smart plan"
    );
    assert!(head(&mut e, generation, &original).is_some());
    assert_eq!(e.current.as_ref().unwrap().id, active);
    e.s["switch_fade_ms"] = json!(5000);
    // The panel may take a snapshot before the drain task handles the wake.
    e.orders.swap(0, 1);
    let transition = e.snapshot()["now"]["transition"].clone();
    assert_eq!(transition["exit_state"], "estimate");
    assert_eq!(transition["exit"], json!([175., 180., 0.]));
    e.orders.clear();
    assert!(e.snapshot()["now"]["transition"]["exit"].is_null());
}

#[test]
fn active_graph_uses_actual_fade_clock_until_overlap_ends() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let incoming = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","title":"B","duration":180.}),
        String::new(),
    );
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/c","title":"C","duration":180.}),
        String::new(),
    );
    e.select_entry(incoming, 1.);
    e.paused = false;
    e.orders.push_back(next);
    e.last_mix = json!({"eid_in":e.current.as_ref().unwrap().id,"track_epoch":e.track_epoch,"rev":7,"plan_revision":"pair:17","title_out":"A","title_in":"B",
        "seconds":4.,"envelope":[[1.,0.,1.,0.,0.,0.],[0.,1.,0.,1.,0.,0.]]});
    e.playback.mock_mix_clock(1., 4., 0.02);
    let first = e.active_transition(false);
    assert_eq!(first["status"], "mixing");
    assert_eq!(first["title_out"], "A");
    assert_eq!(first["title_in"], "B");
    assert_eq!(first["plan_revision"], "pair:17");
    assert_eq!(first["cursor"]["elapsed"], 1.);
    assert_eq!(first["cursor"]["advance"], 0.02);
    assert!(first["cursor"]["span"].as_f64().unwrap() > 4.);
    assert!(first.get("preview").is_none());
    let full = e.active_transition(true);
    assert_eq!(full["preview"]["envelope"], e.last_mix["envelope"]);
    e.playback.mock_mix_clock(2., 4., 0.02);
    assert_eq!(e.active_transition(false)["key"], first["key"]);
    assert_eq!(e.active_transition(false)["cursor"]["elapsed"], 2.);
    e.command(&json!({"cmd":"pause"}));
    let paused = e.active_transition(true);
    assert_eq!(paused["status"], "mixing_paused");
    assert_eq!(paused["cursor"]["elapsed"], 2.);
    assert_eq!(paused["preview"]["envelope"], full["preview"]["envelope"]);
    e.command(&json!({"cmd":"pause"}));
    assert_eq!(e.active_transition(false)["cursor"]["elapsed"], 2.);
    e.playback.mock_mix_clock(4., 4., 0.02);
    let after = e.active_transition(false);
    assert_eq!(after["title_out"], "B");
    assert_eq!(after["title_in"], "C");
    assert!(after.get("cursor").is_none());
    // Requeueing can keep the same entry id, but an old natural graph
    // must not attach to a later manual fade or restored playback.
    let resumed = e.current.as_ref().unwrap().clone();
    e.select_entry(resumed, 0.);
    e.playback.mock_mix_clock(1., 4., 0.02);
    let new_occurrence = e.active_transition(false);
    assert_eq!(new_occurrence["title_out"], "B");
    assert!(new_occurrence.get("cursor").is_none());
}

#[test]
fn priority_request_replaces_a_live_jam_graph_and_returns_to_the_same_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (app, mut replies) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["normalize"] = json!(false);
    e.s["orders_first"] = json!(true);
    e.s["music_sites"] = json!(["youtube.com"]);
    let song = |n: u32, title: &str| json!({"title":title,"duration":180.,"url":format!("https://www.youtube.com/watch?v={n:011}")});
    let a = song(0, "A");
    let pid = e.lib.active.clone();
    e.lib.add(&pid, vec![a.clone()]);
    e.take_next();
    e.paused = false;
    e.start_mix(
        string(&a, "url").into(),
        "A".into(),
        "a".into(),
        vec![song(1, "B"), song(2, "C")],
    );
    e.enqueue_manual(song(3, "M"));
    let ids = |e: &Engine| e.orders.iter().map(|t| t.id).collect::<Vec<_>>();
    let original = ids(&e);
    assert_eq!(original.len(), 3);
    let (request, mut waiting) = oneshot::channel();
    e.pending_mix = Some(PendingMix {
        item: e.orders[0].clone(),
        proxy: e.proxy.clone(),
        normalize: false,
        settings: live_settings(&e.s),
        reference: None,
        request,
    });
    e.playback.mock_planned_graph((165., 180., 10.));
    let before = e.active_transition(true);
    assert_eq!(before["status"], "live");
    assert_eq!(before["title_in"], "B");

    e.received("r", "Viewer", "demo");
    e.commit_order("r".into(), "demo".into(), Ok((song(4, "R"), None)));
    let r = e.target().unwrap();
    let after = e.active_transition(true);
    assert_eq!(after["status"], "switching");
    assert_eq!(after["title_in"], "R");
    assert_ne!(before["key"], after["key"]);
    assert!(after.get("preview").is_none());
    assert!(!e.live_exit_current());
    let (generation, settings) = (e.generation, e.s.clone());
    assert!(head(&mut e, generation, &settings).is_none());
    assert!(e.play_now(r));
    assert!(matches!(
        waiting.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert_eq!(ids(&e), original);
    assert!(replies.try_recv().is_err());
    e.current.as_mut().unwrap().heard = REFUND_BEFORE;
    e.finish_current(true);
    e.take_next();
    assert_eq!(replies.try_recv().unwrap(), ("r".into(), true));
    assert!(replies.try_recv().is_err());
    assert_eq!(e.current.as_ref().unwrap().id, original[0]);
    e.stop_mix();
    assert_eq!(ids(&e), original[2..]);
}

#[test]
fn live_graph_survives_pause_without_a_reusable_pcm_pair() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["normalize"] = json!(true);
    e.s["orders_first"] = json!(false);
    let old = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a","duration":180.,"title":"A"}),
        String::new(),
    );
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.,"title":"B"}),
        String::new(),
    );
    let other = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/c","duration":180.,"title":"C"}),
        String::new(),
    );
    e.select_entry(old, 0.);
    e.paused = false;
    e.orders.extend([next.clone(), other]);
    let show_live = |e: &mut Engine| {
        let (request, _requested) = oneshot::channel();
        e.pending_mix = Some(PendingMix {
            item: next.clone(),
            proxy: e.proxy.clone(),
            normalize: true,
            settings: live_settings(&e.s),
            reference: None,
            request,
        });
        e.playback.mock_planned_graph((165., 180., 10.));
    };
    show_live(&mut e);
    assert!(
        e.playback.planned_pair().is_none(),
        "simulate a live normalizer or uncached source"
    );
    let before = e.active_transition(true);
    assert_eq!(before["status"], "live");
    assert!(before["preview"]["envelope"].is_array());

    e.command(&json!({"cmd":"pause"}));
    assert!(e.paused);
    assert!(e.playback.planned_graph().is_none());
    let paused = e.active_transition(true);
    assert_eq!(paused["status"], "paused");
    assert_eq!(paused["ready"], true);
    assert_eq!(paused["plan_revision"], before["plan_revision"]);
    assert_eq!(paused["preview"]["envelope"], before["preview"]["envelope"]);
    assert!(e.active_transition(false).get("preview").is_none());
    assert_eq!(e.forecast_exit(), Some(((165., 180., 10.), "prepared")));
    assert!(
        e.prepared_mix(
            &e.current.as_ref().unwrap().meta,
            &next.meta,
            CueHints::default()
        )
        .is_none(),
        "a display snapshot must never become an executable PCM plan"
    );

    e.command(&json!({"cmd":"pause"}));
    assert!(!e.paused);
    let resumed = e.active_transition(true);
    assert_eq!(resumed["status"], "prepared");
    assert_eq!(resumed["plan_revision"], before["plan_revision"]);
    assert_eq!(
        resumed["preview"]["envelope"],
        before["preview"]["envelope"]
    );
    // The next actual plan must replace the display-only snapshot.
    show_live(&mut e);
    let new = e.active_transition(true);
    assert_eq!(new["status"], "live");
    assert_ne!(new["plan_revision"], before["plan_revision"]);
    e.command(&json!({"cmd":"pause"}));
    assert_eq!(
        e.active_transition(true)["plan_revision"],
        new["plan_revision"]
    );
    // Reordering a paused queue never shows the old pair's graph.
    e.orders.swap(0, 1);
    let changed = e.active_transition(true);
    assert_eq!(changed["title_in"], "C");
    assert_eq!(changed["status"], "paused_pending");
    assert!(changed.get("preview").is_none());
    e.orders.swap(0, 1);
    e.command(&json!({"cmd":"seek","t":30.}));
    assert!(e.frozen_mix.is_none());
    assert_eq!(e.active_transition(false)["status"], "paused_pending");
}

#[test]
fn active_graph_does_not_wait_forever_for_an_ineligible_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    e.s["crossfade_seconds"] = json!(5);
    e.s["switch_fade_ms"] = json!(5000);
    e.s["orders_first"] = json!(false);
    let old = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a","duration":180.,"title":"A"}),
        String::new(),
    );
    let repeat = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/a","duration":180.,"title":"repeat"}),
        String::new(),
    );
    e.select_entry(old, 0.);
    e.orders.push_back(repeat);
    let same = e.active_transition(true);
    assert_eq!(same["status"], "no_overlap");
    assert_eq!(same["ready"], false);
    assert!(same.get("preview").is_none());
    e.orders.clear();
    let short = e.entry(
        Origin::Order("short".into()),
        json!({"url":"https://example.test/s","duration":20.,"title":"short"}),
        String::new(),
    );
    let next = e.entry(
        Origin::Manual,
        json!({"url":"https://example.test/b","duration":180.,"title":"B"}),
        String::new(),
    );
    e.select_entry(short, 0.);
    e.orders.push_back(next);
    assert_eq!(e.active_transition(true)["status"], "no_overlap");
}

#[tokio::test]
async fn repeated_playlist_rows_have_independent_preloads_and_resume_points() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = vec![
        json!({"url":"https://example.test/a"}),
        json!({"url":"https://example.test/b","row_id":"b1"}),
        json!({"url":"https://example.test/b","row_id":"b2"}),
    ];
    e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows);
    e.take_next();
    let old = e.playlist_entry(&pid, 1).unwrap();
    e.upcoming.push(Preload {
        item: old.clone(),
        task: tokio::spawn(async {}),
        promoted: tokio::sync::watch::channel(false).0,
        cached_once: false,
    });
    let other = e.playlist_entry(&pid, 2).unwrap();
    assert_ne!(old.id, other.id);
    assert!(!same(&old, &other));
    let settings = live_settings(&e.s);
    assert!(e.mix_candidate_current(&old, &settings, None));
    e.lib.set_pos(&pid, 2);
    assert!(!e.mix_candidate_current(&old, &settings, None));
    e.resume = Some((old, 32.));
    e.earlier.insert(
        "b2".into(),
        PlaylistPosition {
            pid: pid.clone(),
            at: 12.,
            heard: 13.,
            gain: None,
            live_gain: None,
            alternative: None,
        },
    );
    let (_, prepared, at) = e.display_next().unwrap();
    assert!(prepared.is_none());
    assert_eq!(at, 12.);
    let predicted = e.predict_song(&pid, 2).unwrap();
    assert!(e.mix_candidate_current(&predicted, &settings, None));
    e.take_next();
    assert_eq!(e.position, 12.);
    assert_eq!(e.current.as_ref().unwrap().meta["row_id"], "b2");
}
