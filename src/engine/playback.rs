use super::*;
use music::{Trace, timing};

mod auto;
mod crossfade;
pub(super) use auto::AutoMix;
pub(crate) use auto::AutoSource;
mod endings;
pub(super) use crossfade::{FrozenMix, PendingMix};
pub(super) use endings::Endings;

pub(super) struct Start {
    trace: Option<Trace>,
    capture: Option<super::harmonic::Capture>,
    pcm: crate::media::Prepared,
    continuation: Option<(crate::audio::Output, usize)>,
    track: Arc<Track>,
    key: String,
    local: bool,
    expected: f64,
    gain: f64,
    live_gain: Option<crate::audio::LiveGain>,
    seek: f64,
}

fn policy(item: &Entry, track: &Track, expected: f64, settings: &Value) -> Result<bool, Failure> {
    let alternate = track.site == "soundcloud.com"
        && (music::fallback::youtube(item.url()) || item.meta["from_youtube"] == true);
    if alternate {
        music::fallback::recheck(track, settings, false)
            .map_err(|e| Failure::Rejected(e.to_string()))?;
    }
    if let Some(reason) = store::banned(settings, &item.meta) {
        return Err(Failure::Rejected(reason));
    }
    // Recheck the resolved recording before its first output. A resume is
    // not a new order. Never transfer counts to a different recording.
    if item.is_request() && item.heard == 0. {
        let mut meta = track.meta.clone();
        let url = string(&meta, "url");
        if item.url() == url || item.key() == url_key(url) {
            for key in ["view_count", "like_count"] {
                if meta[key].is_null() {
                    meta[key] = item.meta[key].clone();
                }
            }
        }
        let duration = meta["duration"].as_f64().unwrap_or_default();
        meta["duration"] = json!(duration.max(expected));
        music::recheck(item.url(), &meta, settings)
            .map_err(|e| Failure::Rejected(e.to_string()))?;
    } else if !alternate && let Some(reason) = store::banned(settings, &track.meta) {
        return Err(Failure::Rejected(reason));
    }
    Ok(alternate)
}

// Bound one personal cold start, including all catalogues, retry sleeps
// and the decoder's first read. Do not put a deadline on playback itself.
const START_LIMIT: Duration = Duration::from_secs(22);
const BACKUP_DELAY: Duration = Duration::from_millis(750);

fn start_deadline(item: &Entry, requested: f64, trace: Option<Trace>) -> Option<Instant> {
    match trace {
        Some(Trace::Play(_, began)) if requested == 0. && item.heard == 0. => {
            Some(began + START_LIMIT)
        }
        _ => None,
    }
}

pub(super) fn start_outage(error: &anyhow::Error) -> bool {
    music::connection_lost(error)
        || music::youtube_budget::is_limited(error)
        || matches!(
            error.downcast_ref::<music::Issue>(),
            Some(music::Issue::StartTimeout | music::Issue::YoutubeStartTimeout)
        )
}

fn opening_trace(item: &Entry, previous: Option<Trace>) -> Option<Trace> {
    if item.is_request() {
        return item.trace();
    }
    previous.or_else(|| {
        let trace = Some(Trace::play());
        timing(trace, "start");
        trace
    })
}

async fn prepare(
    inner: &Shared,
    item: &Entry,
    requested: f64,
    last_try: bool,
    trace: Option<Trace>,
    pending: Option<tokio::sync::oneshot::Receiver<Start>>,
) -> Result<Start, Failure> {
    let open = async {
        if let Some(pending) = pending
            && let Ok(mut start) = pending.await
        {
            start.trace = trace;
            if matches!(trace, Some(Trace::Play(..))) {
                timing(trace, "first_pcm");
            }
            return Ok(start);
        }
        prepare_audio(inner, item, requested, last_try, trace).await
    };
    let result = if let Some(deadline) = start_deadline(item, requested, trace) {
        let expired = || {
            // A whole-start deadline can expire before FFmpeg's own read
            // timer. Keep the known stage without claiming CONNECT succeeded.
            let issue = if item.track().is_some_and(|t| {
                !t.proxy.is_empty()
                    && t.streams().0.youtube_cdn()
                    && music::fallback::youtube(string(&t.meta, "url"))
                    && inner.lock().cache.file(&item.audio_key()).is_none()
            }) {
                music::Issue::YoutubeStartTimeout
            } else {
                music::Issue::StartTimeout
            };
            Err(Failure::Stream(issue.into()))
        };
        if deadline <= Instant::now() {
            expired()
        } else {
            tokio::time::timeout_at(deadline.into(), open)
                .await
                .unwrap_or_else(|_| expired())
        }
    } else {
        open.await
    };
    if result.is_err() && matches!(trace, Some(Trace::Play(..))) {
        timing(trace, "open_failed");
    }
    result
}

async fn prepare_audio(
    inner: &Shared,
    item: &Entry,
    requested: f64,
    last_try: bool,
    trace: Option<Trace>,
) -> Result<Start, Failure> {
    let (cache, settings, login, resuming, revision) = {
        let e = inner.lock();
        // Only the active personal track can use a previously approved session.
        // Pending orders and speculative preloads always stay anonymous.
        let login = e
            .youtube_source
            .as_ref()
            .filter(|_| {
                !item.is_request()
                    && (e.current.as_ref().is_some_and(|cur| cur.id == item.id)
                        || e.selection.as_ref().is_some_and(|s| s.item.id == item.id))
                    && e.proxy == string(&e.s, "music_proxy")
                    && music::youtube::watch_url(item.url()).is_some()
            })
            .map(Arc::downgrade)
            .unwrap_or_default();
        let resuming = (requested > 0. && requested == item.resume_at)
            || (e.current.as_ref().is_some_and(|cur| cur.id == item.id) && e.playback.starting());
        (
            e.cache.clone(),
            e.s.clone(),
            login,
            resuming,
            e.proxy_revision,
        )
    };
    let original_key = item.audio_key();
    let cached = cache.file(&original_key);
    let track = if let Some(c) = &cached {
        item.remember_stream(&c.track, &settings);
        c.track.clone()
    } else {
        let mode = if requested > 0. || item.heard > 0. {
            Lookup::Recover
        } else if last_try {
            Lookup::Alternate
        } else {
            Lookup::Start
        };
        tokio::select! {
            biased;
            result = music::URGENT.scope(trace, item.resolve(&settings, mode, login)) =>
                result.map_err(Failure::Stream)?,
            copy = cache.wait_for_file(&original_key) => {
                item.remember_stream(&copy.track, &settings);
                copy.track
            }
        }
    };
    let key = item.audio_key();
    let mut cached = cached.or_else(|| cache.file(&key));
    if matches!(trace, Some(Trace::Play(..))) {
        timing(
            trace,
            if cached.is_some() {
                "cache_hit"
            } else {
                "source_ready"
            },
        );
    }
    loop {
        let track = cached
            .as_ref()
            .map_or_else(|| track.clone(), |c| c.track.clone());
        let known = track.meta["duration"]
            .as_f64()
            .filter(|d| *d > 0.)
            .unwrap_or(item.duration());
        if let Some(copy) = &cached
            && known > 0.
            && let Err(error) = crate::media::check_duration(copy.seconds, known)
        {
            // A download can finish after a later metadata probe exposed
            // the true duration. Never seek into a known partial recording.
            cache.invalidate(&key);
            if track.proxy != string(&settings, "music_proxy") {
                // Retry with fresh URLs rather than opening the old route remotely.
                return Err(Failure::Stream(error));
            }
            cached = None;
        }
        let local = cached.is_some();
        if !local {
            if inner.lock().proxy_revision != revision {
                return Err(Failure::RouteChanged);
            }
            if track.proxy != string(&settings, "music_proxy") {
                return Err(Failure::Stream(music::Issue::Proxy.into()));
            }
        }
        let expected = cached.as_ref().map_or(known, |c| c.seconds);
        policy(item, &track, expected, &settings)?;
        let seek = cached
            .as_ref()
            .map_or(requested, |c| c.seek(requested, resuming));
        // Keep the gain mode across seeks, order interruptions and reconnects.
        // A measured zero is different from a missing measurement.
        let (gain, live_gain) = if let Some(gain) = item.gain {
            (gain, item.live_gain.clone())
        } else if settings["normalize"] != true {
            (0., None)
        } else if let Some(gain) = cache.gain(&key) {
            (gain, None)
        } else {
            (0., Some(crate::audio::LiveGain::default()))
        };
        let source = Source {
            track: track.clone(),
            local: cached.map(|c| c.path),
            gain,
            expected,
        };
        // Two independent formats already protect a slow start. Give them
        // one extra window before opening the same URL again. A finished
        // copy can still take over immediately, even during the first window.
        let file = async {
            if key.starts_with("yt:") {
                let delay = if track.secondary.is_some() {
                    BACKUP_DELAY * 2
                } else {
                    BACKUP_DELAY
                };
                if let Ok(copy) = tokio::time::timeout(delay, cache.wait_for_file(&key)).await {
                    return copy;
                }
                if inner.lock().proxy_revision == revision {
                    cache.fetch(
                        key.clone(),
                        track.clone(),
                        expected,
                        settings["normalize"] == true,
                    );
                }
            }
            cache.wait_for_file(&key).await
        };
        let pcm = tokio::select! {
            biased;
            result = cache.prepare(&key, &source, seek) => result,
            copy = file, if !local => {
                cached = Some(copy);
                continue;
            }
        }
        .map_err(|err| {
            if local && seek == 0. {
                cache.invalidate(&key);
            }
            Failure::Stream(err)
        })?;
        timing(trace, "first_pcm");
        return Ok(Start {
            trace,
            capture: if requested == 0. {
                inner.lock().profiles.capture(&key, expected)
            } else {
                None
            },
            pcm,
            continuation: None,
            track,
            key,
            local,
            expected,
            gain,
            live_gain,
            seek,
        });
    }
}

pub(super) async fn prepare_head(
    inner: &Shared,
    generation: u64,
    id: u64,
) -> Option<(Entry, Start)> {
    let mut number = 0;
    let mut transient = false;
    let mut trace = None;
    loop {
        if number > 0 {
            wait_retry(inner, generation, number, true, trace).await;
        }
        let (mut item, proxy, revision, pending_mix) = {
            let mut e = inner.lock();
            if e.generation != generation || e.target() != Some(id) {
                return None;
            }
            let head = if let Some(choice) = &e.selection {
                &choice.item
            } else {
                e.immediate().unwrap()
            };
            let item = head.clone();
            let pending = e.claim_mix(&item);
            (item, e.proxy.clone(), e.proxy_revision, pending)
        };
        if number > 0 && !verified_file(&item, &proxy) {
            item.ready = Ready::default();
        }
        trace = opening_trace(&item, trace);
        let mut result = prepare(
            inner,
            &item,
            item.resume_at,
            number == RETRIES && !transient,
            trace,
            pending_mix,
        )
        .await;
        // The current track keeps playing while the ready decoder supplies
        // a small prefix. Never delay a priority/manual change for analysis.
        let (smart, trim, mark, fade) = {
            let e = inner.lock();
            let smart = e.s["crossfade_seconds"].as_u64().unwrap_or_default() > 0;
            let fade = match &e.selection {
                Some(choice) => choice.mode != Mode::Restart && e.s["switch_fade_manual"] != false,
                None => smart || e.switch_fade_ms() > 0,
            };
            (
                smart,
                e.s["crossfade_gapless"] != false,
                e.mix_intro(&item),
                fade,
            )
        };
        let mut trim_bytes = 0;
        if let Ok(start) = &mut result
            && fade
        {
            let may_trim = trim
                && start.seek == 0.
                && item.heard == 0.
                && start.key == item.key()
                && !crossfade::protect_request_intro(&item, start.expected);
            if smart || may_trim {
                let _ = tokio::time::timeout(
                    Duration::from_millis(100),
                    start.pcm.head(
                        if may_trim { mark.max(2.) } else { 1. },
                        if may_trim { mark } else { 0. },
                    ),
                )
                .await;
            }
            if may_trim {
                let hints = crate::audio::crossfade::CueHints {
                    intro: mark,
                    ..Default::default()
                };
                trim_bytes = hints.fallback_bytes(start.pcm.buffered_head(), smart);
            }
        }
        let mut e = inner.lock();
        if revision != e.proxy_revision || proxy != string(&e.s, "music_proxy") {
            return None;
        }
        // The current song may have reached EOF while the request was in
        // flight. Only the run loop knows whether it promoted this exact item.
        if e.generation != generation {
            return result.ok().map(|start| (item, start));
        }
        if e.target() != Some(id) {
            return None;
        }
        let result = result.and_then(|start| {
            policy(&item, &start.track, start.expected, &e.s)?;
            Ok(start)
        });
        let reason = match result {
            Ok(mut start) => {
                let smart_now = e.s["crossfade_seconds"].as_u64().unwrap_or_default() > 0;
                let may_commit_trim = e.s["crossfade_gapless"] != false
                    && smart_now == smart
                    && match &e.selection {
                        Some(choice) => {
                            choice.mode != Mode::Restart && e.s["switch_fade_manual"] != false
                        }
                        None => smart_now || e.switch_fade_ms() > 0,
                    };
                if trim_bytes > 0 && may_commit_trim {
                    if let Some(tap) = &mut start.capture {
                        tap.feed(&start.pcm.buffered_head()[..trim_bytes]);
                    }
                    start.seek += start.pcm.discard_intro(trim_bytes);
                }
                if let Some(choice) = e.selection.take() {
                    if !e.valid_choice(&choice) {
                        e.wake();
                        return None;
                    }
                    let manual = choice.mode != Mode::Restart && e.s["switch_fade_manual"] != false;
                    let ms = e.manual_fade_ms();
                    let remaining = (start.expected - start.seek).max(0.);
                    let fade = if manual {
                        e.playback.switch_fade(
                            ms,
                            remaining,
                            start.live_gain.as_ref(),
                            crate::audio::crossfade::Switch::Manual {
                                allow_stream: e.request_overlap_safe(),
                            },
                            smart_now.then(|| start.pcm.buffered_head()),
                        )
                    } else {
                        None
                    };
                    let attack = manual && fade.is_none();
                    e.activate(choice, false);
                    e.playback.start_priority(fade);
                    if attack {
                        e.playback.soften_start(ms, remaining);
                    }
                } else {
                    let duration = start.expected - start.seek;
                    let fade = if smart_now {
                        // Smart immediate transitions have their own bounded blend,
                        // independent of the simple automatic fallback slider.
                        e.playback.switch_fade(
                            5000,
                            duration,
                            start.live_gain.as_ref(),
                            crate::audio::crossfade::Switch::Priority,
                            Some(start.pcm.buffered_head()),
                        )
                    } else {
                        e.playback.priority_fade(
                            e.switch_fade_ms(),
                            duration,
                            start.live_gain.as_ref(),
                        )
                    };
                    e.play_now(id);
                    e.playback.start_priority(fade);
                }
                e.mark_entry_mix(start.seek, trim_bytes > 0 && may_commit_trim);
                e.current.as_mut().unwrap().ready = item.ready;
                e.prepared = Some(start);
                return None;
            }
            Err(Failure::Stream(err)) => {
                if err.is::<music::YoutubeVerification>() && e.challenge_selection(&err) {
                    return None;
                }
                transient = music::connection_lost(&err);
                let personal_outage =
                    start_deadline(&item, item.resume_at, trace).is_some() && start_outage(&err);
                if e.retry_stream(number, &err) && (!personal_outage || number == 0) {
                    if number == RETRIES {
                        e.notice(crate::i18n::text(
                            "Нет связи с площадкой. Следующий трек остаётся в очереди",
                            "Lost connection to the source. The next track is still in the queue",
                        ));
                    }
                    number = number.saturating_add(1);
                    continue;
                }
                if !item.is_request()
                    && (personal_outage
                        || music::setup_failure(&err)
                        || music::Issue::youtube_audio(&err).is_some())
                {
                    // The preceding track is still audible. Keep the requested
                    // row in the personal queue for a later click.
                    e.selection = None;
                    e.notice(err.to_string());
                    e.wake();
                    return None;
                }
                err.to_string()
            }
            Err(Failure::RouteChanged) => return None,
            Err(Failure::StreamDevice(reason) | Failure::Rejected(reason)) => reason,
        };
        if e.selection.is_some() {
            e.fail_choice(&reason);
            return None;
        }
        let rejected = e.remove_queued(id).unwrap();
        if matches!(rejected.origin, Origin::Test) {
            e.notice(crate::tr!(
                "Не удалось воспроизвести тестовый заказ: {reason}",
                "Could not play the test request: {reason}"
            ));
        } else {
            e.answer(&rejected, false, &reason);
        }
        e.wake();
        return None;
    }
}

// EOF promoted the candidate while its stream was opening. Reuse that
// exact open, but do not hold up a later command or a route change.
pub(super) async fn continue_open(
    inner: &Shared,
    changed: &Notify,
    generation: u64,
    revision: u32,
    mut pending: impl Future<Output = Option<(Entry, Start)>> + Unpin,
) {
    let valid = |e: &Engine| e.generation == generation && e.proxy_revision == revision;
    let ready = loop {
        tokio::select! {
            _ = changed.notified() => if !valid(&inner.lock()) { return },
            result = &mut pending => break result,
        }
    };
    let mut e = inner.lock();
    if let Some((item, start)) = ready
        && valid(&e)
        && let Some(current) = &mut e.current
        && current.id == item.id
    {
        current.ready = item.ready;
        e.prepared = Some(start);
    }
}

async fn attempt(
    inner: &Shared,
    generation: u64,
    item: Entry,
    last_try: bool,
    trace: Option<Trace>,
) -> Result<(), Failure> {
    let (start, requested, natural, revision) = {
        let mut e = inner.lock();
        if e.generation != generation {
            return Err(Failure::RouteChanged);
        }
        (
            e.prepared.take(),
            e.position,
            e.natural_intro_for == Some(item.id),
            e.proxy_revision,
        )
    };
    let mut start = match start {
        Some(ready) => ready,
        None => prepare(inner, &item, requested, last_try, trace, None).await?,
    };
    if natural {
        crossfade::apply_natural_intro(inner, generation, &item, &mut start).await;
    }
    let Start {
        trace,
        mut capture,
        pcm,
        continuation,
        track,
        key,
        local,
        expected,
        gain,
        live_gain,
        seek,
    } = start;
    let (cache, settings, playback) = {
        let mut e = inner.lock();
        if e.generation != generation {
            return Ok(());
        }
        e.natural_intro_for = None;
        let alternate = policy(&item, &track, expected, &e.s)?;
        if alternate && item.alternative.is_none() {
            e.notice(crate::i18n::text(
                "YouTube недоступен. Нашёл этот трек на SoundCloud",
                "YouTube is unavailable. Found this track on SoundCloud",
            ));
        }
        let same_route = track.proxy == string(&e.s, "music_proxy");
        if e.proxy_audio_error.is_some() && same_route && !local && track.streams().0.youtube_cdn()
        {
            e.proxy_audio_error = None;
        }
        let current = e.current.as_mut().unwrap();
        if alternate {
            current.alternative = Some(string(&track.meta, "url").to_owned());
        }
        // The cache may have refreshed an expired stream. Use its matching
        // video too, without replacing a newer lookup or changing routes.
        if local
            && same_route
            && url_key(string(&track.meta, "url")) == key
            && current
                .track()
                .is_none_or(|old| track.checked > old.checked)
        {
            current.ready = Arc::new(OnceCell::new_with(Some(Ok(track.clone()))));
        }
        current.fill(&track);
        current.gain = Some(gain);
        current.live_gain = live_gain.clone();
        if expected > 0. {
            current.meta["duration"] = json!(expected);
        }
        if let Some(gain) = live_gain {
            e.playback.normalize_live(gain);
        }
        e.position = seek;
        if natural && requested == 0. && seek > 0. {
            e.mark_entry_mix(seek, true);
        }
        e.session += 1;
        e.clip_video = Default::default();
        e.sync_volume();
        if item.is_request() && !string(&e.s, "device_stream").is_empty() {
            e.playback.require_stream();
        }
        (e.cache.clone(), e.s.clone(), e.playback.clone())
    };
    let notify = Arc::downgrade(inner);
    let backup = crate::media::Backup {
        cache: &cache,
        key: &key,
        gain,
        probed: Default::default(),
    };
    let confirmed = Notify::new();
    // A remote decoder can resume from cache mid-track. Only a decoder
    // opened locally from the start has a verified full PCM identity.
    let outgoing_file = pcm.cache_file().cloned();
    let play = async {
        inner.lock().reserve_mix();
        let mut out = pcm
            .play(
                playback.clone(),
                &settings,
                move |text| {
                    if let Some(inner) = notify.upgrade() {
                        inner.lock().notice(text);
                    }
                },
                &backup,
                continuation,
                |bytes| {
                    if let Some(tap) = &mut capture {
                        tap.feed(bytes)
                    }
                },
            )
            .await?;
        let mut length = expected;
        if length <= 0. {
            // A successful decoder EOF by itself may be a short transfer.
            // Accept late metadata or a verified cache copy while the last
            // frames are still playing, without delaying the output.
            length = backup.duration();
            if length <= 0. {
                inner.lock().soften_automatic_end();
                loop {
                    tokio::select! {
                        done = out.finish() => {
                            done?;
                            return Ok(false);
                        }
                        _ = confirmed.notified(), if backup.probed.get().is_none() => {}
                        _ = cache.wait_for_file(&key) => {}
                    }
                    length = backup.duration();
                    if length > 0. {
                        break;
                    }
                }
            }
            // If late confirmation exposes a short stream, let all the
            // validated frames play before retrying from the device cursor.
            let decoded = seek + playback.decoded();
            if let Err(error) = crate::media::check_duration(decoded, length) {
                out.finish().await?;
                return Err(error);
            }
            // A shorter estimate must not shorten the measured profile or
            // the overlap budget when the live decoder reached further.
            length = length.max(decoded);
        }
        if let Some(tap) = capture.take() {
            let db = inner.lock().profiles.clone();
            let owner = Arc::downgrade(inner);
            db.learn_with(key.clone(), length, tap, move |key| {
                if let Some(inner) = owner.upgrade() {
                    Engine::apply_playback_measurement(&inner, key);
                }
            });
        }
        let mix_settings = {
            let mut e = inner.lock();
            if e.generation != generation {
                return Ok(true);
            }
            if expected <= 0. {
                e.current.as_mut().unwrap().meta["duration"] = json!(length);
            }
            e.draining = true;
            e.changed.notify_one();
            let mix = (e.auto_mix.is_some() || crossfade::seconds(&item, &e.s) > 0.)
                && ["device_self", "device_stream", "music_proxy"]
                    .iter()
                    .all(|k| e.s[*k] == settings[*k]);
            if !mix {
                e.soften_automatic_end();
            }
            mix.then(|| e.s.clone())
        };
        if let Some(mix) = mix_settings {
            if crossfade::drain(
                inner,
                generation,
                &mix,
                out,
                &playback,
                length - seek,
                (outgoing_file.as_ref(), gain),
            )
            .await?
            {
                if expected <= 0.
                    && let Some(copy) = cache.file(&key)
                    && crate::media::check_duration(copy.seconds, length).is_err()
                {
                    cache.invalidate(&key);
                }
                return Ok(true);
            }
        } else {
            out.finish().await?;
        }
        crate::media::check_duration(seek + playback.played(), length)?;
        Ok(false)
    };
    tokio::pin!(play);
    // Fast starts defer the full download until the first output. A slow
    // YouTube open may already have started the same job in prepare().
    let first = async {
        playback.first_output().await;
        let same_route = {
            let mut e = inner.lock();
            if e.generation != generation {
                return;
            }
            if e.reconnecting {
                e.reconnecting = false;
                e.notice(crate::i18n::text(
                    "Воспроизведение восстановлено",
                    "Playback restored",
                ));
            }
            let same_route =
                e.proxy_revision == revision && track.proxy == string(&e.s, "music_proxy");
            if same_route {
                // Reopen a failed preview before waking the queue. Otherwise
                // the wake can observe the old failure and skip this pair.
                cache.fetch(
                    key.clone(),
                    track.clone(),
                    expected,
                    settings["normalize"] == true,
                );
            }
            e.wake();
            same_route
        };
        timing(trace, "first_output");
        // An evicted local copy must never restart a download via its former route.
        if !same_route && local && settings["normalize"] == true {
            cache.ensure_cached_gain(&key).await;
        }
    };
    tokio::pin!(first);
    let probe = async {
        // Give the independent cache copy a head start. Ask for metadata in
        // parallel with playback if a duration is still missing.
        tokio::select! {
            copy = cache.wait_for_file(&key) => return Some(copy.seconds),
            _ = sleep(Duration::from_secs(2)) => {}
        }
        let interrupted = {
            let e = inner.lock();
            if e.proxy_revision != revision || e.generation != generation {
                return None;
            }
            e.interrupted.clone().notified_owned()
        };
        let result = tokio::select! {
            biased;
            _ = interrupted => return None,
            result = music::meta(string(&track.meta, "url"), string(&settings, "music_proxy")) => result,
        };
        result
            .ok()
            .and_then(|v| v["duration"].as_f64())
            .filter(|seconds| *seconds > 0.)
    };
    tokio::pin!(probe);
    let mut started = false;
    let result: Result<bool> = loop {
        tokio::select! {
            biased;
            _=&mut first, if !started=>started=true,
            result=&mut play=>break result,
            duration=&mut probe, if expected<=0. && backup.probed.get().is_none()=> {
                let _ = backup.probed.set(duration);
                confirmed.notify_one();
                if let Some(seconds) = duration {
                    let mut e = inner.lock();
                    if e.generation == generation && e.proxy_revision == revision && let Some(current) = &mut e.current {
                        current.meta["duration"] = json!(seconds);
                    }
                }
            }
        }
    };
    // Report once per completed attempt, outside the device callback.
    let (events, missing) = playback.underruns();
    if events > 0 {
        crate::log(crate::tr!(
            "Нехватка PCM на локальном выходе. Эпизодов {events}, пропущено кадров {missing}",
            "Local PCM underruns. Episodes {events}, missing frames {missing}"
        ));
    }
    if let Some(seconds) = backup.probed.get().copied().flatten()
        && let Some(copy) = cache.file(&key)
        && crate::media::check_duration(copy.seconds, seconds).is_err()
    {
        cache.invalidate(&key);
    }
    if matches!(result, Ok(true)) {
        // The handoff has already verified the full source including
        // unplayed trailer frames. The old device clock stops at the join.
        return Ok(());
    }
    if let Err(err) = result {
        if err.is::<crate::audio::StreamUnavailable>() {
            return Err(Failure::StreamDevice(err.to_string()));
        }
        // A failed output did not invalidate the verified recording.
        if local && seek == 0. && playback.played() > 0. && !err.is::<crate::audio::DeviceError>() {
            cache.invalidate(&key);
        }
        return Err(Failure::Stream(err));
    }
    if expected <= 0. {
        if backup.probed.get().is_none() && cache.file(&key).is_none() {
            let _ = backup.probed.set(probe.await);
        }
        let duration = backup.duration();
        if duration <= 0. {
            return Err(Failure::Stream(anyhow::anyhow!(crate::i18n::text(
                "Площадка не подтвердила длительность трека",
                "The source did not confirm the track duration"
            ))));
        }
        let end = seek + playback.played();
        crate::media::check_duration(end, duration).map_err(Failure::Stream)?;
        if let Some(copy) = cache.file(&key)
            && crate::media::check_duration(copy.seconds, end).is_err()
        {
            cache.invalidate(&key);
        }
    }
    Ok(())
}

fn verified_file(item: &Entry, proxy: &str) -> bool {
    item.track()
        .is_some_and(|t| t.meta["direct_format"].is_string() && t.proxy == proxy)
}

// Do not carry a sleeping retry across EOF or wait out a network
// backoff after an independently validated copy has already arrived.
async fn wait_retry(
    inner: &Shared,
    generation: u64,
    number: u8,
    pending: bool,
    trace: Option<Trace>,
) {
    let (cache, key, interrupted, delay) = {
        let e = inner.lock();
        if e.generation != generation {
            return;
        }
        let target = if pending {
            e.selection
                .as_ref()
                .map(|s| &s.item)
                .or_else(|| e.immediate())
        } else {
            e.current.as_ref()
        };
        let Some(item) = target else { return };
        let pos = if pending { item.resume_at } else { e.position };
        let delay = retry_delay(number);
        let delay = start_deadline(item, pos, trace).map_or(delay, |end| {
            delay.min(end.saturating_duration_since(Instant::now()))
        });
        (
            e.cache.clone(),
            item.audio_key(),
            e.interrupted.clone().notified_owned(),
            delay,
        )
    };
    tokio::select! {
        _ = cache.wait_for_file(&key) => {}
        _ = interrupted => {}
        _ = sleep(delay) => {}
    }
}

fn retry_delay(number: u8) -> Duration {
    Duration::from_millis(match number {
        0 => 0,
        1 => 350,
        2 => 1200,
        3 => 2000,
        4 => 4000,
        5 => 8000,
        _ => 15000,
    })
}

pub(super) async fn play_current(inner: &Shared, generation: u64) -> Option<(u64, u64)> {
    let mut number = 0;
    let mut transient = false;
    let mut trace = None;
    loop {
        if number > 0 {
            // The outer select drops this sleep (or a pending lookup) on
            // pause, skip, seek or a new selection.
            wait_retry(inner, generation, number, false, trace).await;
        }
        let (item, revision, prepared) = {
            let mut e = inner.lock();
            if e.generation != generation {
                return None;
            }
            // The cache may have finished during the retry delay. Keep its stream
            // metadata for offline playback. Otherwise obtain a fresh signed URL.
            let current = e.current.as_ref().unwrap();
            // Verified direct files have a stable URL and a fixed demuxer.
            // Keep both on recovery instead of re-running catalogue extraction.
            if number > 0
                && !verified_file(current, &e.proxy)
                && e.cache.file(&current.audio_key()).is_none()
            {
                e.current.as_mut().unwrap().ready = Ready::default();
            }
            (
                e.current.clone().unwrap(),
                e.proxy_revision,
                e.prepared.as_ref().map(|ready| ready.trace),
            )
        };
        trace = prepared.unwrap_or_else(|| opening_trace(&item, trace));
        let outcome = attempt(
            inner,
            generation,
            item,
            number == RETRIES && !transient,
            trace,
        )
        .await;
        {
            let mut e = inner.lock();
            if e.generation != generation {
                return None;
            }
            if e.paused {
                e.park_playback();
                return None;
            }
            match outcome {
                Ok(()) => {
                    let target = e
                        .target()
                        .filter(|_| e.selection.as_ref().is_none_or(|s| e.valid_choice(s)));
                    if target.is_none() && e.finish_auto_lead(true) {
                        return None;
                    }
                    let marked = target.is_none() && crossfade::marked_successor(&mut e);
                    e.finish(true);
                    if let Some(token) = target {
                        if e.current.is_none() {
                            e.take_next();
                        }
                        return Some((token, e.generation));
                    }
                    if marked && e.current.is_none() {
                        e.take_next();
                        e.natural_intro_for = e.current.as_ref().map(|current| current.id);
                    }
                }
                Err(Failure::RouteChanged) => return None,
                Err(Failure::Rejected(reason)) => e.failed(&reason),
                Err(Failure::StreamDevice(error)) => {
                    let pos = e.position + e.playback.resume_position();
                    e.paused = true;
                    e.interrupt(pos);
                    e.notice(crate::tr!(
                        "{error}. Заказ на паузе. Проверьте выход «На стрим» и нажмите ▶",
                        "{error}. Request paused. Check the stream output and press ▶"
                    ));
                }
                Err(Failure::Stream(error)) => {
                    if revision != e.proxy_revision && !error.is::<crate::audio::DeviceError>() {
                        // This decoder had already buffered audio at the save.
                        // Retain its played position, never its route's failure.
                        e.retire_stream(&error);
                        e.reconnecting = false;
                        number = 0;
                        transient = false;
                        trace = None;
                        continue;
                    }
                    if e.playback.played() >= 3. {
                        number = 0;
                    }
                    if e.retry(number, &error) {
                        transient = music::connection_lost(&error);
                        number = number.saturating_add(1);
                        continue;
                    }
                }
            }
        }
        return None;
    }
}

#[tokio::test]
async fn expired_proxy_audio_deadline_preserves_the_known_media_stage() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let item = {
        let mut e = app.inner.lock();
        e.s["music_proxy"] = json!("http://127.0.0.1:8124");
        e.refresh_route();
        let page = "https://www.youtube.com/watch?v=fixture0001";
        let entry = e.entry(Origin::Manual, json!({"url":page}), String::new());
        let t = Track {
            initial: None,
            checked: Instant::now(),
            site: "youtube.com".into(),
            meta: entry.meta.clone(),
            audio: music::Stream {
                url: "https://fixture.googlevideo.com/stream".into(),
                headers: String::new(),
            },
            secondary: None,
            video: None,
            proxy: e.proxy.clone(),
        };
        assert!(entry.ready.set(Ok(Arc::new(t))).is_ok());
        e.orders.push_back(entry);
        e.take_next();
        e.current.clone().unwrap()
    };
    let trace = Some(Trace::Play(1, Instant::now() - START_LIMIT));
    let Err(Failure::Stream(error)) = prepare(&app.inner, &item, 0., false, trace, None).await
    else {
        panic!("expired launch started work")
    };
    let mut e = app.inner.lock();
    assert!(!e.retry(0, &error));
    assert!(e.paused && e.current.as_ref().unwrap().id == item.id);
    assert!(e.proxy_audio_error.is_some());
}

#[tokio::test]
async fn expired_personal_open_cannot_start_another_lookup_or_advance_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let item = {
        let mut e = app.inner.lock();
        e.enqueue_manual(json!({"url":"https://example.test/unavailable","title":"Test"}));
        e.take_next();
        e.current.clone().unwrap()
    };
    let trace = Some(Trace::Play(1, Instant::now() - START_LIMIT));
    let Err(Failure::Stream(error)) = prepare(&app.inner, &item, 0., false, trace, None).await
    else {
        panic!("expired launch started work")
    };
    assert_eq!(
        error.downcast_ref::<music::Issue>(),
        Some(&music::Issue::StartTimeout)
    );
    let mut e = app.inner.lock();
    assert!(!e.retry(0, &error));
    assert!(e.paused && e.current.as_ref().unwrap().id == item.id);
    assert!(item.ready.get().is_none());
}

#[tokio::test]
async fn natural_end_does_not_inherit_the_previous_network_timer() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let generation = {
        let mut e = app.inner.lock();
        let a = e.entry(
            Origin::Manual,
            json!({"url":"https://example.test/a"}),
            String::new(),
        );
        let b = e.entry(
            Origin::Manual,
            json!({"url":"https://example.test/b"}),
            String::new(),
        );
        e.select_entry(a, 0.);
        e.orders.push_back(b);
        assert!(e.skip_live());
        e.generation
    };
    let waiting = wait_retry(&app.inner, generation, 7, true, None);
    tokio::pin!(waiting);
    assert!(futures_util::poll!(&mut waiting).is_pending());
    app.inner.lock().finish(true);
    assert!(futures_util::poll!(&mut waiting).is_ready());
    assert_eq!(
        app.inner.lock().current.as_ref().unwrap().url(),
        "https://example.test/b"
    );
}

#[test]
fn playback_rechecks_the_resolved_order_and_keeps_only_matching_verified_counts() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let url = "https://rutube.ru/video/abcdef/";
    let mut item = app.inner.lock().entry(
        Origin::Order("o".into()),
        json!({"url":url,"duration":58.,"like_count":4,"view_count":50}),
        "viewer".into(),
    );
    let mut settings = json!({"music_sites":["rutube.ru","youtube.com","soundcloud.com"],
        "music_min_views":50,"music_min_likes":4,"music_max_minutes":1});
    let mut track = Track {
        initial: None,
        secondary: None,
        checked: Instant::now(),
        meta: json!({"url":url,"duration":58.}),
        site: "rutube.ru".into(),
        audio: music::Stream {
            url: String::new(),
            headers: String::new(),
        },
        video: None,
        proxy: String::new(),
    };
    // RuTube likes can come from a separate request during validation.
    assert!(policy(&item, &track, 58., &settings).is_ok());
    assert!(policy(&item, &track, 61., &settings).is_err());
    track.meta["duration"] = json!(61.);
    assert!(policy(&item, &track, 58., &settings).is_err());
    track.meta["duration"] = json!(58.);
    track.meta["like_count"] = json!(0);
    assert!(policy(&item, &track, 58., &settings).is_err());
    track.meta["like_count"] = Value::Null;
    settings["music_min_views"] = json!(51);
    assert!(policy(&item, &track, 58., &settings).is_err());
    settings["music_min_views"] = json!(50);
    settings["music_sites"] = json!(["youtube.com", "soundcloud.com"]);
    assert!(policy(&item, &track, 58., &settings).is_err());
    item.heard = 1.;
    assert!(policy(&item, &track, 58., &settings).is_ok());
    item.heard = 0.;
    item.meta["url"] = json!("https://www.youtube.com/watch?v=abcdef12345");
    track.site = "soundcloud.com".into();
    track.meta["url"] = json!("https://soundcloud.com/artist/song");
    assert!(policy(&item, &track, 58., &settings).is_err());
    track.meta["like_count"] = json!(4);
    track.meta["view_count"] = json!(50);
    assert!(matches!(policy(&item, &track, 58., &settings), Ok(true)));
}
