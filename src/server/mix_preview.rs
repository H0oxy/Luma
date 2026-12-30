//! Read-only graphs and explicit playback share the same two open decoders.
//! The client identifies a pair, but only the library supplies sources.
use super::{Engine, Json, Server, Value, error, json, response, restarted, text};
use crate::{
    audio::{
        LiveGain,
        crossfade::{CueHints, PairInputs, Plan, Reference, render_preview_with_cues},
        pcm_bytes, pcm_time,
    },
    engine::AutoSource,
    i18n,
    media::{Cache, Cached, Source, check_duration},
    music, store,
};
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[cfg(test)]
mod tests;

#[derive(Clone, PartialEq)]
struct Pair {
    rows: [Value; 2],
    settings: Value,
    // A background measurement can change the plan without editing either row.
    intro: f64,
    outro: f64,
}

impl Pair {
    fn rows<'a>(e: &'a Engine, d: &Value) -> Option<[&'a Value; 2]> {
        let playlist = e.lib.get(d["pid"].as_str()?)?;
        if !playlist.smart_mix() || playlist.tracks.len() < 2 {
            return None;
        }
        let i = usize::try_from(d["index"].as_u64()?).ok()?;
        let from = playlist.tracks.get(i)?;
        let to = &playlist.tracks[(i + 1) % playlist.tracks.len()];
        if from["url"] != d["from"].as_str()?
            || to["url"] != d["to"].as_str()?
            || from["row_id"] != d["from_row"]
            || to["row_id"] != d["to_row"]
        {
            return None;
        }
        Some([from, to])
    }

    fn current(&self, e: &Engine, d: &Value) -> bool {
        // The player wakes on unrelated events too. Avoid cloning rows,
        // reloading edge hints and copying a large blacklist on every wake.
        Self::rows(e, d) == Some([&self.rows[0], &self.rows[1]])
            && Server::current_route(e, &self.settings)
            && ["normalize", "crossfade_gapless", "blacklist"]
                .iter()
                .all(|key| self.settings[*key] == e.s[*key])
    }

    fn select(e: &Engine, d: &Value) -> Option<Self> {
        let [from, to] = Self::rows(e, d)?;
        let mut settings = Server::route(e);
        settings["normalize"] = e.s["normalize"].clone();
        settings["crossfade_gapless"] = e.s["crossfade_gapless"].clone();
        settings["blacklist"] = e.s["blacklist"].clone();
        Some(Self {
            rows: [from.clone(), to.clone()],
            settings,
            intro: e.playlist_edge_hint(to, true),
            outro: e.playlist_edge_hint(from, false),
        })
    }

    fn hints(&self) -> CueHints {
        let [a, b] = &self.rows;
        CueHints {
            preserve_edges: self.settings["crossfade_gapless"] == false,
            deep_entry: true,
            reference: Reference::pair(a, b),
            intro: self.intro,
            outro: self.outro,
            ..Default::default()
        }
    }
}

struct Ready {
    sources: [AutoSource; 2],
    plan: Plan,
    interval_revision: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Reuse {
    OtherPair,
    Expired,
    Display,
    Play,
}

fn reuse(
    cached: &Pair,
    requested: &Pair,
    saved: Option<u64>,
    current: Option<u64>,
    play: bool,
) -> Reuse {
    if cached != requested {
        Reuse::OtherPair
    } else if saved != current {
        Reuse::Expired
    } else if play {
        Reuse::Play
    } else {
        Reuse::Display
    }
}

impl Ready {
    // Pausing may clear the lookahead. Check the actual decoder inputs,
    // without requiring the same speculative job to survive the click.
    fn inputs_current(&self, pair: &Pair, cache: &Cache, inputs: &PairInputs) -> bool {
        (0..2).all(|i| {
            let source = &self.sources[i];
            let row = &pair.rows[i];
            let key = store::url_key(text(&row["url"]));
            source.live_gain.is_none()
                && inputs.gains[i] == source.source.gain
                && source.source.local.as_ref().is_some_and(|file| {
                    inputs.files[i].ptr_eq(&Arc::downgrade(file))
                        && cache
                            .file(&key)
                            .is_some_and(|entry| Arc::ptr_eq(&entry.path, file))
                })
                && (pair.settings["normalize"] != true
                    || cache.gain(&key) == Some(source.source.gain))
        })
    }
}

// Keep at most one graph's pipes hot for a short time. Foreground
// clicks have a separate lane so a slow speculative lookup cannot
// block them. Superseded clicks are cancelled before committing.
#[derive(Clone)]
pub(super) struct Previews {
    last: Arc<Mutex<Option<(Pair, Ready, std::time::Instant)>>>,
    manual: Arc<Semaphore>,
    clicks: tokio::sync::watch::Sender<()>,
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            last: Default::default(),
            manual: Arc::new(Semaphore::new(1)),
            clicks: tokio::sync::watch::channel(()).0,
        }
    }
}

impl Previews {
    pub(super) fn cancel_pending(&self) {
        self.clicks.send_replace(());
    }

    fn warm(&self, pair: Pair, ready: Ready) {
        let when = std::time::Instant::now();
        let ttl = if ready.sources[1].source.local.is_some() {
            60
        } else {
            12
        };
        *self.last.lock() = Some((pair, ready, when));
        let last = Arc::downgrade(&self.last);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(ttl)).await;
            if let Some(last) = last.upgrade() {
                last.lock().take_if(|(_, _, stamp)| *stamp == when);
            }
        });
    }
}

fn known_duration(row: &Value, meta: &Value) -> f64 {
    meta["duration"]
        .as_f64()
        .filter(|v| *v > 0.)
        .or_else(|| row["duration"].as_f64())
        .unwrap_or_default()
}

async fn decode(
    row: &Value,
    settings: &Value,
    cache: &Cache,
    cached: Option<Cached>,
    outgoing: bool,
) -> Option<AutoSource> {
    let url = row["url"].as_str()?;
    let (track, local, measured) = match cached {
        Some(file) => (file.track, Some(file.path), Some(file.seconds)),
        None => {
            let track = if let Some(mut track) = music::direct::playlist(url, settings).await {
                track.initial = None;
                track
            } else {
                music::analysis_track(url, text(&settings["music_proxy"]))
                    .await
                    .ok()?
            };
            (Arc::new(track), None, None)
        }
    };
    if store::banned(settings, &track.meta).is_some() {
        return None;
    }
    let known = known_duration(row, &track.meta);
    if let Some(seconds) = measured
        && known > 0.
    {
        check_duration(seconds, known).ok()?;
    }
    let expected = measured.unwrap_or(known);
    let gain = if settings["normalize"] == true {
        cache.gain(&store::url_key(url))
    } else {
        Some(0.)
    };
    let source = Source {
        track,
        local,
        gain: gain.unwrap_or_default(),
        expected,
    };
    AutoSource::window(source, outgoing, gain.is_none().then(LiveGain::default)).await
}

fn stale() -> Json<Value> {
    error(i18n::text(
        "Плейлист изменился. Выберите переход ещё раз",
        "The playlist changed. Select the transition again",
    ))
}

pub(super) async fn show(server: &Server, d: &Value) -> Json<Value> {
    let (pair, cache) = {
        let e = server.app.inner.lock();
        if d["instance"] != e.instance {
            return error(restarted());
        }
        let Some(pair) = Pair::select(&e, d) else {
            return stale();
        };
        (pair, e.cache.clone())
    };
    let [a, b] = &pair.rows;
    for row in [a, b] {
        if music::allow(text(&row["url"]), &pair.settings).is_err()
            || store::banned(&pair.settings, row).is_some()
        {
            return error(i18n::text(
                "Трек недоступен для прослушивания",
                "Track unavailable for preview",
            ));
        }
    }
    // The renderer never blends two occurrences of the same recording.
    // Reject the audition before pausing or opening either decoder.
    if store::url_key(text(&a["url"])) == store::url_key(text(&b["url"])) {
        return error(i18n::text(
            "Повтор трека без сведения",
            "Repeat without overlap",
        ));
    }
    let play = d["cmd"] == "play_transition";
    let previews = &server.previews;
    let hints = pair.hints();
    let lookup = |e: &Engine| e.prepared_mix(a, b, hints);
    let (generation, newer, prepared) = {
        let mut e = server.app.inner.lock();
        if Pair::select(&e, d).as_ref() != Some(&pair) {
            return stale();
        }
        // A click pauses playback, which clears the queue lookahead.
        // Capture the immutable plan before that cancellation.
        let prepared = lookup(&e);
        let generation = play.then(|| {
            previews.cancel_pending();
            e.pause_for_auto()
        });
        (generation, previews.clicks.subscribe(), prepared)
    };
    // Ordinary previews, including pairs outside the lookahead, keep
    // their existing hot pipes until a verified interval supersedes them.
    let interval = prepared
        .as_ref()
        .filter(|p| p.plan.info["interval_verified"] == true);
    let interval_revision = interval.map(|p| p.revision);
    let inputs = interval.and_then(|p| p.inputs.clone());
    let cancelled = || Json(json!({"ok":false, "cancelled":true}));
    let commit = |ready: Ready| {
        let mut e = server.app.inner.lock();
        if newer.has_changed().unwrap_or(true) {
            return cancelled();
        }
        // A click is already decoding its chosen profile. A background
        // measurement may supersede a passive graph, but must not leave
        // the unchanged playlist paused midway through this click.
        let Some(current) = Pair::select(&e, d) else {
            return stale();
        };
        if current.rows != pair.rows
            || current.settings != pair.settings
            || ready.interval_revision.is_some()
                && inputs
                    .as_ref()
                    .is_none_or(|stamp| !ready.inputs_current(&pair, &cache, stamp))
        {
            return stale();
        }
        // A read may have raced a background decision while opening the
        // decoders. Do not display or cache the superseded result.
        if !play
            && (current != pair
                || lookup(&e)
                    .filter(|p| p.plan.info["interval_verified"] == true)
                    .map(|p| p.revision)
                    != interval_revision)
        {
            return Json(json!({"ok":false, "pending":true}));
        }
        let mut data = json!({"preview": ready.plan.info});
        if let Some(token) = generation {
            let Some(id) = e.play_transition(
                token,
                text(&d["pid"]),
                d["index"].as_u64().unwrap() as usize,
                ready.sources,
                ready.plan,
            ) else {
                return error(i18n::text("Воспроизведение изменилось", "Playback changed"));
            };
            data["eid"] = id.into();
        } else {
            previews.warm(pair.clone(), ready);
        }
        response(data)
    };
    let hit = {
        let mut last = previews.last.lock();
        if let Some((key, ready, _)) = last.as_ref() {
            match reuse(key, &pair, ready.interval_revision, interval_revision, play) {
                Reuse::Display => return response(json!({"preview":ready.plan.info})),
                Reuse::Play => last.take(),
                Reuse::Expired => {
                    last.take();
                    None
                }
                Reuse::OtherPair => None,
            }
        } else {
            None
        }
    };
    if let Some((_, ready, _)) = hit {
        return commit(ready);
    }
    let [left, right] = [a, b].map(|row| cache.file(&store::url_key(text(&row["url"]))));
    // Keep decode's resolved-track checks when returning a graph without opening FFmpeg.
    if !play
        && let Some(warm) = &prepared
        && [(a, &left), (b, &right)].iter().all(|(row, copy)| {
            copy.as_ref().is_some_and(|file| {
                let known = known_duration(row, &file.track.meta);
                store::banned(&pair.settings, &file.track.meta).is_none()
                    && (known <= 0. || check_duration(file.seconds, known).is_ok())
            })
        })
    {
        return response(json!({"preview":warm.plan.info}));
    }
    if !play && d["auto"] == true && (left.is_none() || right.is_none()) {
        return Json(json!({"ok":false, "pending":true}));
    }
    let slot = if play {
        None
    } else if let Ok(slot) = server.preview_slot.clone().try_acquire_owned() {
        Some(slot)
    } else {
        return response(json!({"busy":true, "error":i18n::text(
            "Готовится другой переход", "Another preview is in progress"
        )}));
    };
    let valid =
        |e: &Engine| generation.is_none_or(|choice| e.auto_pending(choice)) && pair.current(e, d);
    let read = async {
        // Waiting for the manual lane is part of the cancellable operation.
        let slot = match slot {
            Some(slot) => slot,
            None => previews.manual.clone().acquire_owned().await.ok()?,
        };
        let (left, right) = tokio::try_join!(
            async {
                decode(a, &pair.settings, &cache, left, true)
                    .await
                    .ok_or(())
            },
            async {
                decode(b, &pair.settings, &cache, right, false)
                    .await
                    .ok_or(())
            }
        )
        .ok()?;
        let mut left = left;
        let hints = CueHints {
            incoming_seconds: right
                .source
                .expected
                .max(pcm_time(right.pcm.buffered_head().len()).0),
            ..hints
        };
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let tail = left.pcm.buffered_head();
            let head = right.pcm.buffered_head();
            let warm = prepared.filter(|_| {
                left.live_gain.is_none()
                    && right.live_gain.is_none()
                    && left.source.local.is_some()
                    && right.source.local.is_some()
            });
            let reused = warm
                .and_then(|p| p.for_click(tail, head, left.source.expected, hints.incoming_seconds))
                .and_then(|p| p.complete_preview(tail, head, left.source.expected));
            // A failed PCM check may fall back to A. Do not stamp that
            // independently rendered plan with the interval's revision.
            let interval_revision = reused.as_ref().and(interval_revision);
            let plan = reused.or_else(|| {
                let cues = if hints.deep_entry
                    && !hints.preserve_edges
                    && hints.reference.is_none()
                    && hints.incoming_seconds >= 45.
                    && left.source.local.is_some()
                    && left.live_gain.is_none()
                    && right.live_gain.is_none()
                {
                    right
                        .source
                        .local
                        .as_ref()
                        .and_then(|f| f.cue_index(head, right.source.gain))
                } else {
                    None
                };
                render_preview_with_cues(
                    tail,
                    head,
                    left.source.expected,
                    hints,
                    [left.live_gain.as_ref(), right.live_gain.as_ref()],
                    cues.as_deref(),
                )
            })?;
            let cut = plan.info["join"].as_f64()? - plan.info["before"].as_f64()?;
            let skip = pcm_bytes((cut - left.seek).max(0.));
            if skip >= left.pcm.buffered_head().len() {
                return None;
            }
            left.seek += left.pcm.discard_intro(skip);
            Some(Ready {
                sources: [left, right],
                plan,
                interval_revision,
            })
        })
        .await
        .ok()?
    };
    let mut interrupted = newer.clone();
    let read = Engine::while_current(&server.app.inner, valid, read);
    tokio::select! {
        biased;
        _ = interrupted.changed() => cancelled(),
        result = tokio::time::timeout(Duration::from_secs(30), read) => match result {
            Ok(Some(Some(ready))) => commit(ready),
            Ok(None) => cancelled(),
            _ => error(i18n::text(
                "Не удалось подготовить переход. Повторите позже",
                "Could not prepare this transition. Try again later",
            )),
        }
    }
}
