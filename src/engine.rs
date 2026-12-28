//! Queue ownership, player controls and order accounting.
//! All state transitions hold the same short lock. No lock spans a network or audio wait.
mod airtime;
mod blacklist;
mod handoff;
mod harmonic;
mod history;
mod interact;
mod mix;
mod orders;
mod playback;
mod youtube;
use crate::{
    Shared,
    audio::Playback,
    media::{Cache, Source, clip},
    music::{self, Track, string},
    store::{self, Library, url_key},
};
use anyhow::{Context, Result};
use handoff::{Mode, Selection};
pub use interact::roulette_trigger;
#[cfg(test)]
use orders::order;
pub use orders::{donation, queue_video, test_order, validate};
pub(crate) use playback::AutoSource;
use playback::{Start, play_current, prepare_head};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{Notify, OnceCell, mpsc::UnboundedSender},
    time::sleep,
};

const REFUND_BEFORE: f64 = 30.;
const MAX_MANUAL: usize = 128;
const RETRIES: u8 = 2;
type Ready = Arc<OnceCell<Result<Arc<Track>, music::Unavailable>>>;

struct Preload {
    item: Entry,
    task: tokio::task::JoinHandle<()>,
    promoted: tokio::sync::watch::Sender<bool>,
    cached_once: bool,
}

// Earlier interruptions retain playback coordinates, never a decoder or PCM.
struct PlaylistPosition {
    pid: String,
    at: f64,
    heard: f64,
    gain: Option<f64>,
    live_gain: Option<crate::audio::LiveGain>,
    alternative: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Lookup {
    Preload,
    Start,
    Alternate,
    Recover,
}

#[derive(Clone)]
struct Donation {
    label: String,
    test: bool,
}

#[derive(Clone)]
enum Origin {
    Playlist(String),
    Order(String),
    Donation(Donation),
    Manual,
    Test,
    Replay(Option<String>),
}

#[derive(Clone)]
struct Entry {
    id: u64,
    origin: Origin,
    meta: Value,
    user: String,
    requester_id: String,
    donation_receipt: Option<String>,
    ready: Ready,
    // Exact, accepted YouTube search. Never persisted or sent to the widget.
    search: Option<String>,
    // Keep the playlist URL stable when an alternate recording plays.
    alternative: Option<String>,
    // Audio actually rendered across pauses, seeks and requeues. A seek is not listening time.
    heard: f64,
    // Until the refund threshold, a complete play must also cover the source timeline.
    heard_ranges: Vec<(f64, f64)>,
    resume_at: f64,
    gain: Option<f64>,
    live_gain: Option<crate::audio::LiveGain>,
    reward: Option<crate::twitch::Reward>,
    fulfilled: bool,
    received: Option<Instant>,
}

impl Entry {
    fn playlist_id(&self) -> Option<&str> {
        match &self.origin {
            Origin::Playlist(pid) => Some(pid),
            _ => None,
        }
    }

    fn url(&self) -> &str {
        string(&self.meta, "url")
    }
    fn matches_row(&self, row: &Value) -> bool {
        row["url"] == self.url() && row["row_id"] == self.meta["row_id"]
    }
    fn key(&self) -> String {
        url_key(self.url())
    }
    fn duration(&self) -> f64 {
        self.meta["duration"].as_f64().unwrap_or_default()
    }
    fn is_request(&self) -> bool {
        matches!(
            self.origin,
            Origin::Order(_) | Origin::Donation(_) | Origin::Test
        )
    }
    fn total_heard(&self, playback: &Playback) -> f64 {
        crate::audio::frame_time(self.heard + playback.heard())
    }
    fn credit_audio(&mut self, start: f64, playback: &Playback) {
        let cursor = playback.resume_position();
        let seconds = playback.heard();
        self.heard = crate::audio::frame_time(self.heard + seconds);
        if self.heard >= REFUND_BEFORE {
            self.heard_ranges.clear();
        } else if seconds > 0. && seconds >= cursor && self.is_request() {
            // A lagging mirror can drop frames anywhere in a segment. Its total
            // still counts above, but it cannot prove continuous source coverage.
            self.heard_ranges.push((start, start + seconds));
        }
    }

    fn heard_full_track(&mut self, end: f64) -> bool {
        // A replay counts towards the 30 seconds, but cannot fill a different gap.
        self.heard_ranges
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = 0.;
        let mut cursor: f64 = 0.;
        for &(from, to) in &self.heard_ranges {
            covered += (to.min(end) - cursor.max(from)).max(0.);
            cursor = cursor.max(to);
        }
        covered > 0. && crate::audio::frame_time(covered + 0.05) >= crate::audio::frame_time(end)
    }

    fn remember_stream(&self, track: &Arc<Track>, settings: &Value) {
        if track.proxy == string(settings, "music_proxy") {
            let _ = self.ready.set(Ok(track.clone()));
        }
    }
    fn kind(&self) -> &str {
        match self.origin {
            Origin::Order(_) => "order",
            Origin::Donation(_) => "donation",
            Origin::Manual => "manual",
            Origin::Test => "test",
            Origin::Playlist(_) => "playlist",
            Origin::Replay(_) => "replay",
        }
    }
    fn view(&self) -> Value {
        json!({"eid":self.id,"kind":self.kind(),"refundable":!self.fulfilled && matches!(self.origin, Origin::Order(_)),
          "title":string(&self.meta,"title"),"artist":string(&self.meta,"artist"),
          "duration":self.duration(),"thumbnail":string(&self.meta,"thumbnail"),"user":self.user})
    }
    fn audio_key(&self) -> String {
        if let Some(page) = &self.alternative {
            return url_key(page);
        }
        if let Some(t) = self.track()
            && t.site == "soundcloud.com"
            && music::fallback::youtube(self.url())
        {
            return url_key(string(&t.meta, "url"));
        }
        self.key()
    }

    async fn resolve(
        &self,
        settings: &Value,
        mode: Lookup,
        login: std::sync::Weak<music::youtube::Source>,
    ) -> Result<Arc<Track>> {
        // Share both successful lookups and definite rights blocks with
        // playback. Network errors leave the cell empty for recovery.
        self.ready
            .get_or_try_init(|| async {
                let page = self.alternative.as_deref().unwrap_or(self.url());
                let can_switch = mode != Lookup::Recover
                    && self.heard == 0.
                    && music::fallback::youtube(page)
                    && music::fallback::enabled(settings);
                let proxy = string(settings, "music_proxy");
                if (!self.is_request() || self.meta["direct_format"].is_string())
                    && mode != Lookup::Recover
                    && let Some(track) = music::direct::playlist(page, settings).await
                {
                    return Ok(Ok(Arc::new(track)));
                }
                let result = if mode == Lookup::Alternate && can_switch {
                    // The decoder received no audio from either YouTube URL.
                    Err(anyhow::anyhow!(crate::i18n::text(
                        "YouTube не отдал звук",
                        "YouTube returned no audio"
                    )))
                } else {
                    let lookup = music::resolve(page, proxy).await;
                    if can_switch && lookup.as_ref().is_err_and(music::can_retry) {
                        // Retry transient extraction failures during prefetch,
                        // so the fallback can be ready before the switch.
                        music::resolve(page, proxy).await
                    } else {
                        lookup
                    }
                };
                let result = if result
                    .as_ref()
                    .is_err_and(|e| e.is::<music::YoutubeVerification>())
                    && let Some(source) = login.upgrade()
                {
                    source.resolve(page, proxy).await.map_err(|message| {
                        anyhow::Error::new(music::YoutubeVerification).context(message)
                    })
                } else {
                    result
                };
                match result {
                    Ok(track) => Ok(Ok(Arc::new(track))),
                    Err(err) if can_switch => {
                        let other =
                            music::fallback::find(&self.meta, settings, self.is_request()).await;
                        match other {
                            Ok(track) => Ok(Ok(Arc::new(track))),
                            // Keep the sign-in challenge retryable by the user
                            // even if the secondary catalogue is also offline.
                            Err(why) if err.is::<music::YoutubeVerification>() => {
                                let message = format!("{err}. {why}");
                                Err(err.context(message))
                            }
                            // A temporary outage during prefetch can be over by
                            // the time the listener actually reaches this song.
                            Err(why) if music::connection_lost(&err) => Err(err.context(why)),
                            Err(why) if mode == Lookup::Preload => Err(why),
                            Err(why) => Ok(Err(music::Unavailable(format!("{err}. {why}")))),
                        }
                    }
                    Err(err) => err.downcast::<music::Unavailable>().map(Err),
                }
            })
            .await?
            .clone()
            .map_err(Into::into)
    }
    fn track(&self) -> Option<&Arc<Track>> {
        self.ready.get()?.as_ref().ok()
    }
    fn fill(&mut self, t: &Track) {
        for k in ["title", "artist", "thumbnail"] {
            if t.meta["direct_format"].is_string() && !string(&self.meta, k).is_empty() {
                continue;
            }
            if !string(&t.meta, k).is_empty() {
                self.meta[k] = t.meta[k].clone();
            }
        }
        if t.meta["duration"].as_f64().is_some_and(|d| d > 0.) {
            self.meta["duration"] = t.meta["duration"].clone();
        }
    }
}

fn move_to(from: usize, target: usize, after: bool) -> usize {
    if from == target {
        return from;
    }
    target + usize::from(after) - usize::from(from < target)
}

pub struct Engine {
    pub(crate) instance: u32,
    pub(crate) events: crate::server::OrderEvents,
    pub(crate) obs: crate::obs::Canvas,
    airtime: airtime::Airtime,
    harmonic: harmonic::Job,
    pub(crate) profiles: Arc<harmonic::Profiles>,
    checking: HashMap<String, Entry>,
    checks: Vec<std::sync::Weak<orders::Check>>,
    traces: VecDeque<(u64, Instant)>,
    history_blocked: bool,
    history_dirty: bool,
    proxy: String,
    failures_for: Option<String>,
    // The panel and widget poll several times per second. Parse the playlist
    // URLs once per track or library change rather than on every poll.
    like_cache: Cell<Option<(u64, u64, bool)>>,
    pub s: Value,
    pub lib: Library,
    pub dir: PathBuf,
    pub(crate) cache: Arc<Cache>,
    pub(crate) donation_receipts: Arc<crate::donations::ReceiptBook>,
    reply: UnboundedSender<(String, bool)>,
    current: Option<Entry>,
    orders: VecDeque<Entry>,
    previous: VecDeque<Entry>,
    resume: Option<(Entry, f64)>,
    earlier: HashMap<String, PlaylistPosition>,
    upcoming: Vec<Preload>,
    endings: playback::Endings,
    position: f64,
    playback: Playback,
    draining: bool,
    pending_mix: Option<playback::PendingMix>,
    frozen_mix: Option<playback::FrozenMix>,
    auto_mix: Option<Box<playback::AutoMix>>,
    prepared: Option<Start>,
    selection: Option<Selection>,
    reconnecting: bool,
    paused: bool,
    youtube_prompt: Option<youtube::Challenge>,
    youtube_source: Option<Arc<music::youtube::Source>>,
    fails: u8,
    generation: u64,
    session: u64,
    track_epoch: u64,
    auto_attack_ms: u64,
    // Absolute source range of the actual incoming transition (including a trimmed intro).
    entry_mix: Option<(f64, f64, f64)>,
    // A seek into the trimmed intro restores it for Previous, while the graph keeps its mark.
    entry_rewound: bool,
    // Only the exact personal track promoted at a natural EOF may use
    // a verified intro when its overlap was not ready in time.
    natural_intro_for: Option<u64>,
    changed: Arc<Notify>,
    interrupted: Arc<Notify>,
    notices: VecDeque<Value>,
    added: Value,
    log: VecDeque<Value>,
    log_rev: u64,
    mix: mix::Mix,
    last_mix: Value,
    next_id: u64,
}

impl Engine {
    pub fn new(dir: &Path, reply: UnboundedSender<(String, bool)>, s: Value) -> Self {
        let mut engine = Self {
            instance: rand::random(),
            events: Default::default(),
            obs: Default::default(),
            airtime: airtime::Airtime::load(dir),
            harmonic: Default::default(),
            profiles: harmonic::Profiles::load(dir),
            checking: HashMap::new(),
            checks: Vec::new(),
            traces: VecDeque::new(),
            history_blocked: false,
            history_dirty: false,
            proxy: String::new(),
            failures_for: None,
            like_cache: Cell::new(None),
            s,
            lib: Library::load(dir),
            dir: dir.into(),
            cache: Cache::new(dir),
            donation_receipts: Arc::new(crate::donations::ReceiptBook::new(dir)),
            reply,
            current: None,
            orders: VecDeque::new(),
            previous: VecDeque::new(),
            resume: None,
            earlier: HashMap::new(),
            upcoming: Vec::new(),
            endings: Default::default(),
            position: 0.,
            playback: Playback::new(),
            draining: false,
            pending_mix: None,
            frozen_mix: None,
            auto_mix: None,
            prepared: None,
            selection: None,
            reconnecting: false,
            paused: false,
            youtube_prompt: None,
            youtube_source: None,
            fails: 0,
            generation: 0,
            session: 0,
            track_epoch: 0,
            auto_attack_ms: 0,
            entry_mix: None,
            entry_rewound: false,
            natural_intro_for: None,
            changed: Arc::new(Notify::new()),
            interrupted: Arc::new(Notify::new()),
            notices: VecDeque::new(),
            added: Value::Null,
            log: VecDeque::new(),
            log_rev: 1,
            mix: Default::default(),
            last_mix: Value::Null,
            next_id: 1,
        };
        engine.proxy = string(&engine.s, "music_proxy").into();
        engine.harmonic.restore(&engine.lib, &engine.s);
        engine.ducker().configure(&engine.s);
        engine.load_history();
        engine
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn entry(&mut self, origin: Origin, meta: Value, user: String) -> Entry {
        Entry {
            id: self.id(),
            origin,
            meta,
            user,
            requester_id: String::new(),
            donation_receipt: None,
            ready: Ready::default(),
            search: None,
            alternative: None,
            heard: 0.,
            heard_ranges: Vec::new(),
            resume_at: 0.,
            gain: None,
            live_gain: None,
            reward: None,
            fulfilled: false,
            received: None,
        }
    }
    pub fn notice(&mut self, text: impl Into<String>) {
        let id = self.id();
        let text = text.into();
        crate::log(&text);
        if self.notices.len() >= 20 {
            self.notices.pop_front();
        }
        self.notices.push_back(json!({"id":id,"text":text}));
    }

    pub fn try_save_settings(&mut self) -> Result<()> {
        store::write_json(&self.dir.join("player.json"), &self.s).context(crate::i18n::text(
            "Не удалось сохранить настройки в player.json",
            "Could not save settings to player.json",
        ))
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.try_save_settings() {
            self.notice(format!("{e:#}"));
        }
    }

    pub fn ducker(&self) -> crate::audio::duck::Ducker {
        self.playback.ducker()
    }

    pub fn sync_volume(&self) {
        self.playback.volume(
            self.s["volume_self"].as_f64().unwrap_or(0.5),
            self.s["volume_stream"].as_f64().unwrap_or(0.7),
        );
    }

    pub fn wake(&self) {
        self.mix.notify();
        self.events.state_changed();
        self.changed.notify_one();
    }
    fn elapsed(&self) -> f64 {
        self.position + self.playback.played()
    }

    fn toggle_pause(&mut self) {
        self.fails = 0;
        if self.paused {
            self.paused = false;
            if self.playback.reverse_pause() {
                // Still the same source, decoder, mix and device clocks.
                self.wake();
            } else {
                self.park_playback();
                self.playback.fade_in();
            }
        } else {
            self.remember_live_mix();
            self.freeze_display_mix();
            self.paused = true;
            self.selection = None;
            self.youtube_prompt = None;
            if self.current.is_some() && self.playback.begin_pause() {
                self.wake();
            } else {
                self.park_playback();
            }
        }
    }

    fn stop_paused(&self) -> bool {
        if !self.paused {
            return false;
        }
        self.playback.stop_output();
        self.draining && self.playback.at_end()
    }

    fn park_playback(&mut self) {
        // A short final tail can reach verified EOF during the release. Do
        // not reopen the last half second or charge a second request.
        if self.stop_paused() {
            self.finish(true);
            return;
        }
        let (played, fade) = self.playback.park();
        let auto = self.auto_mix.take();
        let entry_mix = self.entry_mix;
        let frozen = self.frozen_mix.take();
        self.interrupt(self.position + played);
        self.frozen_mix = frozen;
        self.entry_mix = entry_mix;
        self.auto_mix = auto;
        self.playback.resume_fade(fade);
    }

    // A previous decoder finishing after a seek or replacement must never
    // finish the new entry, even when both entries refer to the same URL.
    fn interrupt(&mut self, pos: f64) {
        if self.paused {
            self.playback.stop_output();
        }
        self.youtube_prompt = None;
        self.auto_attack_ms = 0;
        self.entry_mix = None;
        self.natural_intro_for = None;
        self.close_airtime_segment();
        if let Some(item) = &mut self.current {
            item.credit_audio(self.position, &self.playback);
        }
        self.prepared = None;
        self.pending_mix = None;
        self.frozen_mix = None;
        self.auto_mix = None;
        self.selection = None;
        self.reconnecting = false;
        self.draining = false;
        self.generation += 1;
        self.interrupted.notify_waiters();
        self.playback = self.playback.successor();
        self.sync_volume();
        self.position = pos;
        self.wake();
    }

    // Keep outstanding decisions across restarts even during a long Twitch outage.
    fn trim_history(log: &mut VecDeque<Value>) {
        let older = log.len().saturating_sub(200);
        if older > 0 {
            let mut index = 0;
            log.retain(|row| {
                index += 1;
                index > older || row["status"] == "pending" || row["donation_receipt"].is_string()
            });
        }
    }

    fn record(&mut self, decision: &str, item: &Entry, reason: &str) {
        let (oid, donation) = match &item.origin {
            Origin::Order(oid) => (Some(oid), None),
            Origin::Donation(d) => (None, Some(&d.label)),
            _ => return,
        };
        let id = self.id();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let status = if donation.is_some() {
            decision
        } else if item.fulfilled {
            "fulfilled"
        } else {
            "pending"
        };
        let reason = if item.fulfilled && reason.is_empty() {
            crate::i18n::text(
                "Награда уже выполнена в Twitch. Возврат недоступен",
                "Twitch has already marked this reward as fulfilled. No refund is available",
            )
        } else {
            reason
        };
        let mut row = json!({"id":id,"time":now,"status":status,"decision":decision,
            "oid":oid,"donation":donation,"reason":reason,
            "user":item.user,"title":string(&item.meta,"title"),"artist":string(&item.meta,"artist"),
            "thumbnail":string(&item.meta,"thumbnail"),"url":item.url(),"duration":item.duration()});
        if let Some(id) = &item.donation_receipt {
            row["donation_receipt"] = json!(id);
        }
        if !item.requester_id.is_empty() {
            row["requester_id"] = json!(item.requester_id);
        }
        if status == "pending"
            && let Some(reward) = &item.reward
        {
            row["broadcaster_id"] = json!(reward.broadcaster_id);
            row["reward_id"] = json!(reward.reward_id);
        }
        self.log.push_back(row);
    }

    pub fn pending_answers(&self) -> Vec<(String, bool)> {
        self.pending_rows()
            .map(|(id, row)| (id.to_owned(), row["decision"] == "played"))
            .collect()
    }

    pub fn confirm_order(&mut self, oid: &str, accepted: bool) {
        let Some(row) = self
            .log
            .iter_mut()
            .find(|row| row["status"] == "pending" && row["oid"] == oid)
        else {
            return;
        };
        let expected = row["decision"] == "played";
        let status = if accepted {
            "played"
        } else if row["decision"] == "refused" {
            "refused"
        } else {
            "refund"
        };
        row["status"] = json!(status);
        if let Some(map) = row.as_object_mut() {
            // Only the redemption ID is needed to reject a replay after restart.
            map.remove("decision");
            map.remove("broadcaster_id");
            map.remove("reward_id");
        }
        if accepted != expected {
            row["reason"] = json!(if accepted {
                crate::i18n::text(
                    "Twitch отметил заказ выполненным",
                    "Twitch marked the request as fulfilled",
                )
            } else {
                crate::i18n::text("Twitch отменил заказ", "Twitch canceled the request")
            });
            self.notice(crate::i18n::text(
                "Статус заказа в Twitch отличался от ожидаемого. История обновлена",
                "Twitch reported a different request status. Request history updated",
            ));
        }
        self.save_history();
    }

    pub fn cancel_orders(&mut self) {
        let before = self.log.len();
        let mut removed = Vec::new();
        // Twitch::stop sends the cancellations. Never enqueue those decisions twice.
        if matches!(
            self.current.as_ref().map(|e| &e.origin),
            Some(Origin::Order(_))
        ) {
            self.close_airtime_segment();
            let item = self.current.take().unwrap();
            removed.push(item.id);
            self.interrupt(0.);
            self.record(
                "refund",
                &item,
                crate::i18n::text("Выход из Twitch", "Signed out of Twitch"),
            );
        }
        for item in std::mem::take(&mut self.orders) {
            if matches!(item.origin, Origin::Order(_)) {
                removed.push(item.id);
                self.record(
                    "refund",
                    &item,
                    crate::i18n::text("Выход из Twitch", "Signed out of Twitch"),
                );
            } else {
                self.orders.push_back(item);
            }
        }
        for (_, item) in std::mem::take(&mut self.checking) {
            self.event(&item, "rejected");
            self.record(
                "refund",
                &item,
                crate::i18n::text(
                    "Выход из Twitch во время проверки",
                    "Signed out of Twitch during verification",
                ),
            );
        }
        if self.log.len() != before {
            self.save_history();
        }
        self.added = Value::Null;
        self.events.removed(&removed);
        self.wake();
    }

    fn retract_requests(&mut self, ids: &[u64]) {
        if self.added["id"]
            .as_u64()
            .is_some_and(|id| ids.contains(&id))
        {
            self.added = Value::Null;
        }
        self.events.removed(ids);
    }

    fn answer(&mut self, e: &Entry, accepted: bool, reason: &str) {
        self.answer_batch(std::slice::from_ref(e), accepted, reason);
    }

    fn answer_batch(&mut self, entries: &[Entry], accepted: bool, reason: &str) {
        if !accepted {
            let ids: Vec<_> = entries
                .iter()
                .filter(|e| e.is_request())
                .map(|e| e.id)
                .collect();
            self.retract_requests(&ids);
        }
        // Persist the entire batch before sending the first Twitch decision.
        let before = self.log.len();
        for e in entries {
            let decision = match (&e.origin, accepted) {
                (Origin::Order(_) | Origin::Donation(_), true) => "played",
                (Origin::Donation(_), false) => "skipped",
                (Origin::Order(_), false) => "refund",
                _ => continue,
            };
            self.record(decision, e, reason);
        }
        if self.log.len() == before {
            return;
        }
        self.save_history();
        for e in entries {
            if matches!(e.origin, Origin::Donation(_)) && !accepted {
                self.notice(crate::tr!(
                    "Донат от {} · {reason}",
                    "Donation from {} · {reason}",
                    e.user
                ));
            } else if let Origin::Order(oid) = &e.origin
                && !e.fulfilled
            {
                let _ = self.reply.send((oid.clone(), accepted));
                if !accepted {
                    self.notice(crate::tr!(
                        "Заказ от {} не сыгран: {reason}. Запрошен возврат баллов",
                        "Could not play the request from {}: {reason}. A points refund was requested",
                        e.user
                    ));
                }
            }
        }
    }

    pub fn history(&self) -> Value {
        let mut items: Vec<_> = self.log.iter().rev().take(200).cloned().collect();
        let keys = store::track_keys(&items);
        let missing = self.lib.like_target().map(|p| p.missing_keys(&keys));
        let blocked: HashSet<_> = self.s["blacklist"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(store::blacklist_key)
            .collect();
        for (row, key) in items.iter_mut().zip(&keys) {
            row["blocked"] = json!(blocked.contains(key));
            if let Some(fields) = row.as_object_mut() {
                fields.remove("oid");
                fields.remove("decision");
                fields.remove("broadcaster_id");
                fields.remove("reward_id");
                fields.remove("requester_id");
                fields.remove("donation_receipt");
            }
            row["liked"] = Value::Bool(
                !key.is_empty()
                    && missing
                        .as_ref()
                        .is_some_and(|set| !set.contains(key.as_str())),
            );
        }
        let mut history = json!({"rev":self.log_rev});
        history["items"] = Value::Array(items);
        history
    }

    fn playlist_entry(&mut self, pid: &str, index: usize) -> Option<Entry> {
        let meta = self.lib.get(pid)?.tracks.get(index)?.clone();
        let key = url_key(string(&meta, "url"));
        if let Some(job) = self.upcoming.iter().find(|job| {
            job.item.key() == key
                && job.item.meta["row_id"] == meta["row_id"]
                && matches!(&job.item.origin,Origin::Playlist(id) if id==pid)
                && self.current.as_ref().is_none_or(|e| e.id != job.item.id)
        }) {
            return Some(Entry {
                meta,
                heard: 0.,
                resume_at: 0.,
                gain: None,
                live_gain: None,
                alternative: None,
                ..job.item.clone()
            });
        }
        Some(self.entry(Origin::Playlist(pid.into()), meta, String::new()))
    }

    fn next_playlist_entry(&mut self, pid: &str, index: usize) -> Option<Entry> {
        let mut item = self.playlist_entry(pid, index)?;
        if let Some(point) = self
            .earlier
            .get(store::row_key(&item.meta))
            .filter(|p| p.pid == pid)
        {
            item.resume_at = point.at;
            item.heard = point.heard;
            item.gain = point.gain;
            item.live_gain.clone_from(&point.live_gain);
            item.alternative.clone_from(&point.alternative);
        }
        Some(item)
    }

    fn select_entry(&mut self, e: Entry, pos: f64) {
        if let Origin::Playlist(id) = &e.origin
            && let Some(i) = self.lib.find_row(id, e.url(), &e.meta["row_id"])
        {
            self.lib.set_pos(id, i + 1);
        }
        self.interrupt(pos);
        self.track_epoch += 1;
        self.entry_rewound = false;
        self.current = Some(e);
    }

    // Keep requests first in the playback deque. A personal queue can hold
    // a whole mix, but it should not delay a newly accepted viewer request.
    fn personal_start(&self) -> usize {
        self.orders.partition_point(Entry::is_request)
    }

    fn switch_fade_ms(&self) -> u64 {
        self.s["switch_fade_ms"].as_u64().unwrap_or(5000).min(5000)
    }

    fn manual_fade_ms(&self) -> u64 {
        self.s["switch_fade_manual_ms"]
            .as_u64()
            .unwrap_or(1500)
            .clamp(100, 3000)
    }

    fn mark_entry_mix(&mut self, seek: f64, trimmed: bool) {
        let seconds = self.playback.entry_fade_seconds();
        if trimmed || seconds > 0. {
            let cut = if trimmed { seek } else { 0. };
            self.entry_mix = Some((seek - cut, seek + seconds, cut));
        }
    }

    fn manual_full(&self) -> bool {
        // Rehearsals still share the dock's admission limit, separate from Twitch.
        // A pending history play is the only manual selection outside the queue.
        let pending = self
            .selection
            .as_ref()
            .is_some_and(|s| s.mode == Mode::History);
        self.orders
            .iter()
            .chain(&self.current)
            .filter(|e| matches!(e.origin, Origin::Manual | Origin::Test))
            .count()
            + usize::from(pending)
            >= MAX_MANUAL
    }

    pub fn enqueue_manual(&mut self, meta: Value) -> Value {
        self.queue_manual(meta, None)
    }

    fn enqueue_resolved(&mut self, track: Arc<Track>) -> Value {
        self.queue_manual(track.meta.clone(), Some(track))
    }

    fn manual_entry(&mut self, meta: Value) -> Result<Entry, Value> {
        if self.manual_full() {
            let message = crate::tr!(
                "В очереди уже {MAX_MANUAL} треков, добавленных вручную",
                "The queue already contains {MAX_MANUAL} manually added tracks"
            );
            return Err(json!({"error":message}));
        }
        if let Some(reason) = store::banned(&self.s, &meta) {
            return Err(json!({"error":reason}));
        }
        Ok(self.entry(Origin::Manual, meta, String::new()))
    }

    fn queue_manual(&mut self, meta: Value, track: Option<Arc<Track>>) -> Value {
        let item = match self.manual_entry(meta) {
            Ok(item) => item,
            Err(error) => return error,
        };
        if let Some(t) = track
            && t.proxy == string(&self.s, "music_proxy")
            && self.orders.len() < self.prefetch_count()
        {
            let _ = item.ready.set(Ok(t));
        }
        self.orders.push_back(item);
        self.wake();
        json!({})
    }

    // Called after a library edit, never from the periodic playback snapshot.
    // Moving another track ahead of a paused song keeps its position.
    pub fn discard_stale_resume(&mut self) {
        if self.resume.is_none() && self.earlier.is_empty() {
            return;
        }
        let Some(p) = self.lib.get(&self.lib.active) else {
            self.resume = None;
            self.earlier.clear();
            return;
        };
        if let Some((song, _)) = &self.resume
            && (!matches!(&song.origin, Origin::Playlist(id) if id == &p.id)
                || !p
                    .tracks
                    .iter()
                    .any(|t| store::row_key(t) == store::row_key(&song.meta)))
        {
            self.resume = None;
        }
        if !self.earlier.is_empty() {
            let urls: HashSet<_> = p.tracks.iter().map(store::row_key).collect();
            self.earlier
                .retain(|url, point| point.pid == p.id && urls.contains(url.as_str()));
        }
    }

    fn take_next(&mut self) {
        let attack = std::mem::take(&mut self.auto_attack_ms);
        self.mix.notify();
        if let Some(o) = self.orders.pop_front() {
            let at = o.resume_at;
            self.select_entry(o, at);
        } else if let Some((pl, i)) = self.lib.peek() {
            let pid = pl.id.clone();
            let row = store::row_key(&pl.tracks[i]);
            if let Some((e, at)) = self.resume.take_if(|(e, _)| {
                store::row_key(&e.meta) == row
                    && matches!(&e.origin, Origin::Playlist(id) if id == &pid)
            }) {
                self.select_entry(e, at);
            } else if let Some(e) = self.next_playlist_entry(&pid, i) {
                self.earlier.remove(store::row_key(&e.meta));
                let at = e.resume_at;
                self.select_entry(e, at);
            }
        }
        if attack > 0
            && let Some(item) = &self.current
        {
            self.playback.soften_start(
                attack.min(self.switch_fade_ms()),
                (item.duration() - self.position).max(0.),
            );
            self.mark_entry_mix(self.position, false);
        }
    }

    fn prefetch_count(&self) -> usize {
        self.s["prefetch_count"]
            .as_u64()
            .unwrap_or(music::MAX_PREFETCH as u64)
            .clamp(3, music::MAX_PREFETCH as u64) as usize
    }

    fn predict_song(&mut self, pid: &str, index: usize) -> Option<Entry> {
        if let Some((song, at)) = &self.resume
            && matches!(&song.origin, Origin::Playlist(id) if id == pid)
            && store::row_key(&song.meta) == store::row_key(self.lib.get(pid)?.tracks.get(index)?)
        {
            let mut item = song.clone();
            item.resume_at = *at;
            return Some(item);
        }
        self.next_playlist_entry(pid, index)
    }

    // Predict take_next without advancing a playlist or consuming an order.
    fn lookahead(&mut self) -> Vec<Entry> {
        let count = self.prefetch_count();
        let mut next: Vec<_> = self.orders.iter().take(count).cloned().collect();
        let Some((p, i)) = self.lib.peek() else {
            return next;
        };
        let (pid, len) = (p.id.clone(), p.tracks.len());
        for offset in 0..len.min(count - next.len()) {
            if let Some(item) = self.predict_song(&pid, (i + offset) % len) {
                next.push(item);
            }
        }
        next
    }

    // A paused forecast predicts the next Play without starting a handoff.
    fn priority_request(&self) -> Option<&Entry> {
        if self.s["orders_first"] != true
            || !matches!(
                self.current.as_ref()?.origin,
                Origin::Playlist(_) | Origin::Replay(_)
            )
        {
            return None;
        }
        self.orders.iter().find(|e| e.is_request())
    }

    fn immediate(&self) -> Option<&Entry> {
        if self.paused {
            None
        } else {
            self.priority_request()
        }
    }

    fn refresh_route(&mut self) {
        let proxy = string(&self.s, "music_proxy");
        if self.proxy == proxy {
            return;
        }
        self.proxy = proxy.to_owned();
        self.youtube_source = None;
        self.youtube_prompt = None;
        self.selection = None;
        self.cache.prime(Vec::new());
        for job in self.upcoming.drain(..) {
            job.task.abort();
        }
        self.cache.retain_jobs(&HashSet::new());
        for item in self
            .orders
            .iter_mut()
            .chain(&mut self.current)
            .chain(&mut self.previous)
            .chain(self.resume.iter_mut().map(|(e, _)| e))
        {
            item.ready = Ready::default();
        }
    }

    fn prefetch_next(&mut self) {
        self.refresh_route();
        if self
            .selection
            .as_ref()
            .is_some_and(|s| !self.valid_choice(s))
        {
            self.selection = None;
        }
        if let Some(choice) = &self.selection {
            // Preserve a matching standby decoder until prepare() claims it.
            self.cache.prioritize(choice.item.audio_key());
            self.upcoming.retain(|job| {
                if job.item.id == choice.item.id {
                    job.promoted.send_replace(true);
                } else if *job.promoted.borrow()
                    && self
                        .current
                        .as_ref()
                        .is_none_or(|current| current.id != job.item.id)
                {
                    // A second click superseded a promoted lookup. Release
                    // its slot now, without consuming the old queue entry.
                    job.task.abort();
                    return false;
                }
                true
            });
            return;
        }
        let immediate = self.immediate().map(|e| e.id);
        let mut wanted = HashSet::new();
        if let Some(head) = self.immediate() {
            wanted.insert(head.audio_key());
            wanted.insert(head.key());
        }
        if let Some(current) = &self.current {
            wanted.insert(current.audio_key());
            wanted.insert(current.key());
        }
        // A request about to interrupt a playlist owns the network until
        // the first frame is ready. Keep the current copy for resuming.
        let mut next = if immediate.is_some() || self.reconnecting {
            Vec::new()
        } else {
            self.lookahead()
        };
        self.prepare_endings(&next);
        self.cache.prioritize(
            self.immediate()
                .or_else(|| next.first())
                .map(Entry::audio_key)
                .unwrap_or_default(),
        );
        // Begin opening the next stream during a cold start too. Leave
        // an existing standby for the current song intact until it is claimed.
        if self.current.is_none() || self.reconnecting {
            self.cache.prime(Vec::new());
        } else if immediate.is_none()
            && (self.playback.live()
                || !self
                    .current
                    .as_ref()
                    .is_some_and(|item| self.cache.has_start(&item.audio_key())))
        {
            self.cache.prime(
                next.iter()
                    .map(|item| {
                        let gain = item
                            .gain
                            .or_else(|| (self.s["normalize"] != true).then_some(0.));
                        let remote = item
                            .track()
                            .filter(|t| {
                                t.proxy == self.proxy
                                    && (self.draining || !wanted.contains(&item.audio_key()))
                            })
                            .map(|t| {
                                let duration = t.meta["duration"]
                                    .as_f64()
                                    .filter(|v| *v > 0.)
                                    .unwrap_or(item.duration());
                                (t.clone(), duration)
                            });
                        crate::media::Next {
                            key: item.audio_key(),
                            position: item.resume_at,
                            gain,
                            remote,
                            draining: self.draining,
                        }
                    })
                    .collect(),
            );
        }
        next.retain(|e| {
            let fresh = wanted.insert(e.key());
            wanted.insert(e.audio_key());
            fresh
        });
        self.cache.retain_jobs(&wanted);
        // A slow first lookup may be waiting for YouTube verification.
        // First output wakes the engine to start the rest of the lookahead.
        // Keep existing work and manual selections independent of this gate.
        let cold_youtube = self.current.as_ref().is_some_and(|item| {
            item.track().is_none()
                && music::fallback::youtube(item.url())
                && self.cache.file(&item.audio_key()).is_none()
        });
        let mut old = std::mem::take(&mut self.upcoming);
        for (index, item) in next.into_iter().enumerate() {
            if let Some(i) = old.iter().position(|job| job.item.id == item.id) {
                let mut job = old.swap_remove(i);
                // A cached copy can disappear during a rapid Next/Previous
                // sequence. Refill that slot once it is missing, but do not
                // restart a never-successful network lookup on every wake.
                let cached = self.cache.file(&item.audio_key()).is_some();
                let evicted = job.cached_once && !cached;
                job.cached_once |= cached;
                if !*job.promoted.borrow() && !evicted {
                    self.upcoming.push(job);
                    continue;
                }
                job.task.abort();
            }
            let youtube = item.track().is_none() && music::fallback::youtube(item.url());
            if cold_youtube && youtube {
                continue;
            }
            let cache = self.cache.clone();
            let settings = self.s.clone();
            let changed = self.changed.clone();
            let pending = item.clone();
            let cached_once = cache.file(&item.audio_key()).is_some();
            let (promoted, priority) = tokio::sync::watch::channel(false);
            let task = tokio::spawn(async move {
                if cache.file(&pending.audio_key()).is_some() {
                    return;
                }
                if youtube && index > 0 {
                    let mut promoted = priority.clone();
                    tokio::select! {
                        _ = promoted.wait_for(|ready| *ready) => return,
                        _ = sleep(Duration::from_millis(300 * index as u64)) => {}
                    }
                }
                let resolve = || {
                    music::PRELOAD.scope(
                        priority.clone(),
                        pending.resolve(&settings, Lookup::Preload, Default::default()),
                    )
                };
                let mut result = resolve().await;
                // The lookahead entry is retained across queue updates.
                // A failed network lookup must not leave it empty forever.
                for seconds in music::PRELOAD_RETRIES {
                    if *priority.borrow() || !result.as_ref().is_err_and(music::connection_lost) {
                        break;
                    }
                    let mut promoted = priority.clone();
                    tokio::select! {
                        _ = promoted.wait_for(|ready| *ready) => return,
                        _ = sleep(Duration::from_secs(seconds)) => {}
                    }
                    result = resolve().await;
                }
                let Ok(t) = result else { return };
                if *priority.borrow() {
                    return;
                }
                let duration = t.meta["duration"]
                    .as_f64()
                    .filter(|d| *d > 0.)
                    .unwrap_or(pending.duration());
                cache.fetch(
                    pending.audio_key(),
                    t,
                    duration,
                    settings["normalize"] == true,
                );
                // The stream and its final cache key are now available.
                changed.notify_one();
            });
            self.upcoming.push(Preload {
                item,
                task,
                promoted,
                cached_once,
            });
        }
        for job in old {
            // A promoted item shares its in-flight lookup with play_current.
            if (self.current.as_ref().is_some_and(|e| e.id == job.item.id)
                || Some(job.item.id) == immediate)
                && !job.task.is_finished()
            {
                job.promoted.send_replace(true);
                self.upcoming.push(job);
            } else {
                job.task.abort();
            }
        }
    }

    // The background may end before the priority decoder is ready. Carry
    // that exact request into take_next without reordering the other entries.
    fn keep_priority(&mut self) {
        if let Some(id) = self.immediate().map(|e| e.id)
            && self.orders.front().is_some_and(|e| e.id != id)
            && let Some(request) = self.remove_queued(id)
        {
            self.orders.push_front(request);
        }
    }

    fn finish(&mut self, completed: bool) {
        if completed
            && let Some(s) = self.selection.take()
            && self.valid_choice(&s)
        {
            let fade = s.mode != Mode::Restart && self.s["switch_fade_manual"] != false;
            self.activate(s, true);
            if fade && let Some(item) = &self.current {
                self.playback.soften_start(
                    self.manual_fade_ms(),
                    (item.duration() - self.position).max(0.),
                );
                self.mark_entry_mix(self.position, false);
            }
            return;
        }
        self.keep_priority();
        let attack = if completed && self.playback.has_release() && self.target().is_none() {
            self.switch_fade_ms()
        } else {
            0
        };
        self.finish_current(completed);
        self.auto_attack_ms = attack;
    }

    fn finish_current(&mut self, completed: bool) {
        let completed = self.stop_paused() || completed;
        self.close_airtime_segment();
        let Some(mut e) = self.current.take() else {
            return;
        };
        e.credit_audio(self.position, &self.playback);
        let played = e.heard;
        if completed || played > 5. {
            self.fails = 0;
        }
        // The source cursor includes forward seeks and dropped mirror frames.
        // Only a genuinely complete short play can waive the 30-second rule.
        let ok = played >= REFUND_BEFORE || (completed && e.heard_full_track(self.elapsed()));
        e.heard_ranges.clear();
        self.answer(
            &e,
            ok,
            if ok {
                ""
            } else if completed {
                crate::i18n::text(
                    "воспроизведена только часть трека",
                    "only part of the track played",
                )
            } else {
                crate::i18n::text("пропущен стримером", "skipped by the streamer")
            },
        );
        self.remember_previous(e);
        self.interrupt(0.);
    }

    fn remember_previous(&mut self, item: Entry) {
        if self.previous.len() >= interact::MAX_AVOID {
            self.previous.pop_front();
        }
        self.previous.push_back(item);
    }

    fn failed(&mut self, reason: &str) {
        self.keep_priority();
        self.close_airtime_segment();
        let Some(e) = self.current.take() else { return };
        self.interrupt(0.);
        if matches!(e.origin, Origin::Order(_) | Origin::Donation(_)) {
            self.answer(&e, false, reason);
        } else {
            self.notice(crate::tr!(
                "Не играет «{}»: {reason}",
                "Cannot play “{}”: {reason}",
                string(&e.meta, "title")
            ));
            let Origin::Playlist(pid) = &e.origin else {
                return;
            };
            if self.lib.active != *pid {
                return;
            }
            if self.failures_for.as_ref() != Some(pid) {
                self.fails = 0;
                self.failures_for = Some(pid.clone());
            }
            self.fails += 1;
            let limit = self
                .lib
                .peek()
                .map_or(3, |(p, _)| p.tracks.len().min(3) as u8);
            if self.fails >= limit && self.orders.is_empty() {
                self.paused = true;
                self.fails = 0;
                self.notice(
                    crate::i18n::text(
                        "Не удалось открыть треки. Плейлист на паузе. Проверьте ссылки и подключение",
                        "Could not open the tracks. Playlist paused. Check the links and your connection",
                    ),
                );
            }
        }
    }
    fn requeue(&mut self, at: f64, restart_personal: bool) {
        if self.stop_paused() {
            self.finish_current(true);
            return;
        }
        self.close_airtime_segment();
        if let Some(mut e) = self.current.take() {
            // Previous deliberately starts the interrupted personal song
            // again from its beginning. Preserve viewer listening credit and
            // resume points, which are not interchangeable with replay history.
            let restart =
                restart_personal && matches!(e.origin, Origin::Manual | Origin::Playlist(_));
            if restart {
                e.heard = 0.;
                e.resume_at = 0.;
                e.gain = None;
                e.live_gain = None;
            } else {
                e.credit_audio(self.position, &self.playback);
            }
            match &e.origin {
                Origin::Order(_) | Origin::Donation(_) | Origin::Manual | Origin::Test => {
                    if !restart {
                        e.resume_at = self.position + self.playback.resume_position();
                    }
                    let at = if e.is_request() {
                        0
                    } else {
                        self.personal_start()
                    };
                    self.orders.insert(at, e);
                }
                Origin::Playlist(pid)
                    if restart_personal
                        && (self.personal_start() < self.orders.len()
                            || *pid != self.lib.active
                            || self.lib.find_row(pid, e.url(), &e.meta["row_id"]).is_none()) =>
                {
                    // A playlist resume would run after every manual addition
                    // or disappear altogether if the playlist had changed.
                    self.queue_replay(e);
                }
                Origin::Playlist(pid) => {
                    if *pid == self.lib.active
                        && let Some(index) = self.lib.find_row(pid, e.url(), &e.meta["row_id"])
                    {
                        self.lib.set_pos(pid, index);
                        let at = if at > 3. { at - 1. } else { 0. };
                        if let Some((prior, at)) = self.resume.replace((e, at))
                            && at > 0.
                            && let Origin::Playlist(pid) = &prior.origin
                            && *pid == self.lib.active
                        {
                            self.earlier.insert(
                                store::row_key(&prior.meta).to_owned(),
                                PlaylistPosition {
                                    pid: pid.clone(),
                                    at,
                                    heard: prior.heard,
                                    gain: prior.gain,
                                    live_gain: prior.live_gain,
                                    alternative: prior.alternative,
                                },
                            );
                        }
                    }
                }
                Origin::Replay(_) if restart_personal => self.queue_replay(e),
                Origin::Replay(_) => {}
            }
        }
    }
    fn remove_queued(&mut self, id: u64) -> Option<Entry> {
        let i = self.orders.iter().position(|e| e.id == id)?;
        self.orders.remove(i)
    }

    fn removed_from_queue(&mut self, entries: &[Entry]) {
        self.answer_batch(
            entries,
            false,
            crate::i18n::text("убран из очереди", "removed from the queue"),
        );
    }

    fn clear_orders(&mut self, ids: &HashSet<u64>) -> usize {
        // Only the confirmed rows are eligible. A request may already be
        // playing or a new one may have arrived while the dialog was open.
        let mut removed = Vec::new();
        for _ in 0..self.orders.len() {
            let item = self.orders.pop_front().unwrap();
            if item.is_request() && ids.contains(&item.id) {
                removed.push(item);
            } else {
                self.orders.push_back(item);
            }
        }
        if !removed.is_empty() {
            if self
                .selection
                .as_ref()
                .is_some_and(|s| removed.iter().any(|e| e.id == s.item.id))
            {
                self.selection = None;
            }
            self.removed_from_queue(&removed);
            self.wake();
        }
        removed.len()
    }

    fn play_now(&mut self, id: u64) -> bool {
        let Some(next) = self.remove_queued(id) else {
            return false;
        };
        self.play_selected(next);
        true
    }
    fn play_selected(&mut self, next: Entry) {
        self.requeue(self.elapsed(), false);
        self.paused = false;
        let at = next.resume_at;
        self.select_entry(next, at);
    }
    fn back(&mut self) {
        // While the decoder opens, the audible entry and history have not
        // moved yet. Step from the requested position, including a restart.
        match self.selection.as_ref().map(|s| s.mode) {
            Some(Mode::Previous(depth)) => return self.select_previous(depth + 1),
            Some(Mode::Restart) if !self.previous.is_empty() => return self.select_previous(1),
            _ => {}
        }
        let played_from_entry = self.elapsed()
            - self
                .entry_mix
                .filter(|_| !self.entry_rewound)
                .map_or(0., |(_, _, cut)| cut);
        if self.current.is_some() && (played_from_entry > 3. || self.previous.is_empty()) {
            if self.playback.live()
                && let Some(mut item) = self.current.clone()
            {
                item.resume_at = 0.;
                self.arm(Mode::Restart, item);
            } else {
                self.interrupt(0.);
            }
        } else {
            self.select_previous(1);
        }
    }

    fn playing_in(&self, pid: &str) -> &str {
        self.current
            .as_ref()
            .filter(|item| item.playlist_id() == Some(pid))
            .map(|item| store::row_key(&item.meta))
            .unwrap_or_default()
    }

    fn play_at(&mut self, pid: &str, index: usize) {
        let Some(next) = self.playlist_entry(pid, index) else {
            return;
        };
        if self.playback.live() {
            self.arm(Mode::Playlist, next);
        } else {
            self.play_playlist_entry(next);
        }
    }
    fn play_playlist_entry(&mut self, next: Entry) {
        let Origin::Playlist(pid) = &next.origin else {
            unreachable!()
        };
        self.lib.select(pid);
        // A direct selection starts a new path. Keep explicit queue additions.
        self.orders
            .retain(|e| !matches!(e.origin, Origin::Replay(_)));
        if matches!(
            self.current.as_ref().map(|e| &e.origin),
            Some(Origin::Order(_) | Origin::Donation(_) | Origin::Manual | Origin::Test)
        ) {
            self.requeue(0., false);
        } else {
            self.finish_current(false);
        }
        self.resume = None;
        self.earlier.clear();
        self.paused = false;
        self.select_entry(next, 0.);
    }

    pub fn command(&mut self, d: &Value) -> Option<Value> {
        let error = |ru, en| json!({"error":crate::i18n::text(ru, en)});
        let cmd = string(d, "cmd");
        let id = d["eid"].as_u64().unwrap_or_default();
        // The last acknowledged click may have committed between two frames.
        // Only a navigation command can follow that exact destination.
        let continued = matches!(cmd, "back" | "skip")
            && d["instance"] == self.instance
            && self
                .current
                .as_ref()
                .is_some_and(|e| d["after_eid"] == e.id);
        if matches!(
            cmd,
            "seek"
                | "skip"
                | "ban"
                | "pause"
                | "back"
                | "like"
                | "play_now"
                | "q_move"
                | "remove"
                | "pl_move"
                | "pl_play"
        ) && (d
            .get("instance")
            .is_some_and(|instance| *instance != self.instance)
            || (matches!(cmd, "seek" | "skip" | "ban" | "pause" | "back" | "like")
                && d.get("eid").is_some()
                && self.current.as_ref().map_or(0, |e| e.id) != id
                && !continued))
        {
            return Some(error(
                "Трек уже сменился. Обновите панель",
                "The track has changed. Refresh the panel",
            ));
        }
        let name = string(d, "name");
        let pid = if string(d, "id").is_empty() {
            self.lib.active.clone()
        } else {
            string(d, "id").to_owned()
        };
        let mut result = json!({});
        // Keep old clients working, but never play a stale row index if a URL was supplied.
        let track_index = |field: &str| match d["url"].as_str() {
            Some(url) if cmd == "pl_play" => self.lib.requested_row(&pid, url, &d["row_id"]),
            Some(url) => self.lib.find_row(&pid, url, &d["row_id"]),
            None => d[field].as_u64().map(|n| n as usize),
        };
        match cmd {
            "pause" => self.toggle_pause(),
            "seek" => {
                if let Some(e) = &self.current {
                    let t = d["t"].as_f64()?.max(0.);
                    let duration = self.display_duration(&e.meta, Some(e)).unwrap_or_default();
                    let pos = if duration > 0. {
                        t.min((duration - 0.5).max(0.))
                    } else {
                        t
                    };
                    let entry_mix = self.entry_mix;
                    self.entry_rewound |= entry_mix.is_some_and(|(_, _, cut)| pos < cut);
                    self.remember_live_mix();
                    self.adopt_prepared_gain_on_seek(pos);
                    self.interrupt(pos);
                    self.entry_mix = entry_mix;
                }
            }
            "skip" | "ban" => {
                if cmd == "ban"
                    && let Some(e) = &self.current
                {
                    let url = e.url().to_owned();
                    let title = string(&e.meta, "title").to_owned();
                    let old = self.s.clone();
                    if store::add_blacklist_entry(&mut self.s, &url, Some(&title)) {
                        if let Err(err) = self.try_save_settings() {
                            self.s = old;
                            return Some(json!({"error": format!("{err:#}")}));
                        }
                        self.lib.rev += 1;
                    }
                    self.notice(crate::tr!(
                        "«{title}» в чёрном списке",
                        "“{title}” is on the blocklist"
                    ));
                }
                if cmd == "skip"
                    && (self.playback.live() || self.selection.is_some())
                    && self.skip_live()
                {
                    return Some(result);
                }
                self.finish(false);
                self.paused = false;
                self.wake();
            }
            "back" => self.back(),
            "hist_play" => result = self.play_history(d),
            "play_now" => {
                if self.playback.live()
                    && let Some(item) = self.orders.iter().find(|o| o.id == id).cloned()
                {
                    self.arm(Mode::Queue, item);
                } else if !self.play_now(id) {
                    return Some(error(
                        "Трека уже нет в очереди",
                        "The track is no longer in the queue",
                    ));
                }
            }
            "like" => {
                if let Some(e) = &self.current {
                    result = self.lib.keep(&e.meta, name, e.playlist_id());
                }
            }
            "hist_like" => {
                result = if let Some(item) = self.log.iter().find(|x| x["id"] == d["hid"]) {
                    self.lib.keep(
                        item,
                        if name.trim().is_empty() {
                            crate::i18n::text("Избранное", "Favorites")
                        } else {
                            name
                        },
                        None,
                    )
                } else {
                    error("Нет в истории", "Not in history")
                }
            }
            "remove" => {
                let Some(o) = self.remove_queued(id) else {
                    return Some(error(
                        "Трека уже нет в очереди",
                        "The track is no longer in the queue",
                    ));
                };
                self.removed_from_queue(std::slice::from_ref(&o));
            }
            "clear_orders" => {
                if d["instance"] != self.instance {
                    return Some(error(
                        "Очередь уже изменилась. Обновите панель",
                        "The queue has changed. Refresh the panel.",
                    ));
                }
                let ids = d["eids"]
                    .as_array()?
                    .iter()
                    .map(Value::as_u64)
                    .collect::<Option<HashSet<_>>>()?;
                result["removed"] = json!(self.clear_orders(&ids));
            }
            "q_move" => {
                let Some(i) = self.orders.iter().position(|e| e.id == id) else {
                    return Some(error(
                        "Трека уже нет в очереди",
                        "The track is no longer in the queue",
                    ));
                };
                let request = self.orders[i].is_request();
                let to = if let Some(target) = d.get("target") {
                    let Some(j) = self
                        .orders
                        .iter()
                        .position(|e| *target == e.id && e.is_request() == request)
                    else {
                        return Some(error("Очередь уже изменилась", "The queue has changed"));
                    };
                    move_to(i, j, d["after"] == true)
                } else {
                    d["to"].as_u64()? as usize
                };
                if self
                    .orders
                    .get(to)
                    .is_none_or(|e| e.is_request() != request)
                {
                    return Some(error("Очередь уже изменилась", "The queue has changed"));
                }
                let item = self.orders.remove(i).unwrap();
                self.orders.insert(to, item);
            }
            "pl_move" if self.lib.get(&pid).is_some_and(|p| p.smart_mix()) => {
                return Some(error(
                    "Сначала выключите умный микс",
                    "Turn off Smart mix first",
                ));
            }
            "pl_move" if d.get("upcoming").is_some() => {
                let Some(urls) = d["upcoming"].as_array().filter(|urls| {
                    d["id"] == self.lib.active
                        && (2..=4).contains(&urls.len())
                        && urls.iter().all(Value::is_string)
                        && self.lib.upcoming().map(|t| &t["url"]).eq(urls.iter())
                }) else {
                    return Some(error(
                        "Очередь плейлиста уже изменилась",
                        "The playlist queue has changed",
                    ));
                };
                let index = |field: &str, id: &str| {
                    self.lib
                        .upcoming()
                        .zip(urls)
                        .position(|(t, u)| *u == d[field] && d[id] == t["row_id"])
                };
                let (Some(from), Some(target)) =
                    (index("url", "row_id"), index("target", "target_row"))
                else {
                    return Some(error(
                        "Трека нет в очереди плейлиста",
                        "The track is not in the playlist queue",
                    ));
                };
                self.lib
                    .move_upcoming(&pid, from, move_to(from, target, d["after"] == true));
            }
            "pl_move" => {
                let Some(from) = track_index("from") else {
                    return Some(error(
                        "Трек уже удалён из плейлиста",
                        "The track has already been removed from the playlist",
                    ));
                };
                let playing = self.playing_in(&pid).to_owned();
                let to = if let Some(target) = d.get("target") {
                    let Some(j) = target
                        .as_str()
                        .and_then(|u| self.lib.find_row(&pid, u, &d["target_row"]))
                    else {
                        return Some(error("Плейлист уже изменился", "The playlist has changed"));
                    };
                    move_to(from, j, d["after"] == true)
                } else {
                    d["to"].as_u64()? as usize
                };
                self.lib.move_track(&pid, from, to, &playing);
            }
            "pl_play" => {
                let Some(index) = track_index("index") else {
                    return Some(error(
                        "Трек уже удалён из плейлиста",
                        "The track has already been removed from the playlist",
                    ));
                };
                self.play_at(&pid, index);
            }
            _ => return None,
        }
        Some(result)
    }

    pub fn meter(&self) -> Playback {
        self.playback.clone()
    }

    pub fn current_track(&self, eid: u64) -> Option<&Value> {
        self.current
            .as_ref()
            .filter(|e| e.id == eid)
            .map(|e| &e.meta)
    }

    pub(crate) fn shuffle_playlist(&mut self, pid: &str) {
        let previous = self.orders.back().or(self.current.as_ref());
        self.lib.shuffle(
            pid,
            previous
                .filter(|_| pid == self.lib.active)
                .map(|row| &row.meta),
        );
    }

    pub fn queued_keys(&self) -> HashSet<String> {
        self.orders
            .iter()
            .chain(&self.current)
            .map(Entry::key)
            .collect()
    }

    pub fn clip(&self, eid: u64, seek: f64) -> Option<tokio::process::Child> {
        let cur = self.current.as_ref()?;
        if self.paused || cur.id != eid || !seek.is_finite() {
            return None;
        }
        clip(self.clip_track(cur)?, seek, self.s["widget_mode"] == "auto")
    }

    fn clip_track<'a>(&self, item: &'a Entry) -> Option<&'a Arc<Track>> {
        item.track()
            .filter(|track| track.video.is_some() && track.proxy == string(&self.s, "music_proxy"))
    }

    fn now(&self, panel: bool) -> Option<Value> {
        self.current.as_ref().map(|e| {
            let mut view = e.view();
            let track = e.track();
            let live = self.playback.live();
            let playlist = match &e.origin {
                Origin::Playlist(p) => self.lib.get(p),
                _ => None,
            };
            view["elapsed"] = json!(self.elapsed());
            view["playing"] = json!(live);
            view["loading"] = json!(!self.paused && !live);
            view["reconnecting"] = json!(self.reconnecting && !live);
            view["playlist"] = json!(playlist.map(|p| p.name.as_str()).unwrap_or_default());
            view["clip"] = json!(self.clip_track(e).is_some());
            view["session"] = json!(self.session);
            if !panel {
                if matches!(e.origin, Origin::Test | Origin::Donation(_)) {
                    view["kind"] = json!("order");
                }
                return view;
            }
            if let Some(duration) = self.display_duration(&e.meta, Some(e)) {
                view["duration"] = json!(duration);
            }
            if let Origin::Playlist(pid) = &e.origin {
                view["playlist_id"] = json!(pid);
                if let Some(id) = e.meta.get("row_id") {
                    view["row_id"] = id.clone();
                }
                // The cursor follows the playing song even when Smart mix
                // is toggled mid-track. Never scan the list on each tick.
                if let Some(p) = playlist.filter(|p| p.smart_mix())
                    && let Some(i) = p.pos.checked_sub(1)
                    && let Some(row) = p
                        .tracks
                        .get(i)
                        .filter(|t| store::row_key(t) == store::row_key(&e.meta))
                {
                    for field in ["mix_bpm", "mix_key"] {
                        if let Some(value) = row.get(field) {
                            view[field] = value.clone();
                        }
                    }
                }
            }
            if !live && !self.paused {
                view["cached"] = json!(self.cache.file(&e.audio_key()).is_some());
            }
            let (live_exit, blending, planned, releasing) = self.playback.transition_status();
            let exit = if self.target().is_some() {
                None
            } else if let Some((a, b, cut)) = live_exit
                && (planned && self.live_exit_current() || !planned && releasing)
            {
                Some((
                    (self.position + a, self.position + b, cut),
                    if planned { "live" } else { "fallback" },
                ))
            } else {
                self.forecast_exit()
            };
            view["transition"] = json!({
                "entry": self.entry_mix,
                "exit": exit.map(|(range, _)| range),
                "exit_state": exit.map(|(_, state)| state),
                "blending":blending,
            });
            view["url"] = json!(e.url());
            view["site"] = json!(track.map(|t| t.site.as_str()).unwrap_or_default());
            let liked = match self.like_cache.get() {
                Some((id, rev, value)) if id == e.id && rev == self.lib.rev => value,
                _ => {
                    let value = self.lib.liked(&e.meta, e.playlist_id());
                    self.like_cache.set(Some((e.id, self.lib.rev, value)));
                    value
                }
            };
            view["liked"] = json!(liked);
            view
        })
    }

    fn is_cover_url(url: &str) -> bool {
        url.starts_with("https://") || url.starts_with("http://")
    }

    // Warm art in the separate OBS browser without sending titles, order data or playback URLs.
    fn cover_preload(&self) -> Vec<&str> {
        let immediate = self.immediate();
        immediate
            .into_iter()
            .chain(
                self.upcoming
                    .iter()
                    .map(|job| &job.item)
                    .filter(|item| immediate.is_none_or(|head| item.id != head.id)),
            )
            .filter(|item| self.current.as_ref().is_none_or(|e| e.id != item.id))
            .map(|item| {
                let ready = item.track().map_or("", |t| string(&t.meta, "thumbnail"));
                if ready.is_empty() {
                    string(&item.meta, "thumbnail")
                } else {
                    ready
                }
            })
            .filter(|url| Self::is_cover_url(url))
            .take(self.prefetch_count())
            .collect()
    }

    // Preload jobs are deduplicated and can be cancelled or reordered. Keep
    // both actual queue positions even when one has no artwork yet.
    fn poster_cards(&self) -> Vec<Value> {
        let card = |meta: &Value, request: bool| {
            let mut url = string(meta, "thumbnail");
            if url.is_empty()
                && let Some(track) = self
                    .upcoming
                    .iter()
                    .find(|job| job.item.url() == string(meta, "url"))
                    .and_then(|job| job.item.track())
            {
                url = string(&track.meta, "thumbnail");
            }
            if !Self::is_cover_url(url) {
                url = "";
            }
            json!({"thumbnail":url,"request":request})
        };
        // An explicitly played pair keeps its second song ahead of the
        // personal queue. That same row is also the playlist cursor.
        let pair = self.auto_successor();
        let first = pair.or_else(|| self.priority_request());
        first
            .into_iter()
            .chain(
                self.orders
                    .iter()
                    .filter(|e| first.is_none_or(|f| f.id != e.id)),
            )
            .map(|e| card(&e.meta, e.is_request()))
            .chain(
                self.lib
                    .upcoming()
                    .skip(usize::from(pair.is_some()))
                    .map(|meta| card(meta, false)),
            )
            .take(2)
            .collect()
    }

    pub fn widget_snapshot(&self) -> Value {
        let mut state = json!({"lang":crate::i18n::language(&self.s),"cover_preload":self.cover_preload(),"instance":self.instance,"paused":self.paused,
            "cover_transition":self.s["cover_transition"],"music_glow":self.s["music_glow"],
            "widget":self.s["widget_mode"],"widget_theme":self.s["widget_theme"],"expand":self.s["widget_expand"]});
        state["now"] = self.now(false).unwrap_or_default();
        if crate::store::uses_glass(&self.s["widget_theme"]) {
            state["glass_active"] = json!(self.obs.bridge["drawing"] == true);
        }
        if !self.obs.views.is_null() {
            state["canvas"] = self.obs.views.clone();
        }
        if matches!(self.s["widget_theme"].as_str(), Some("deck" | "jelly")) {
            state["poster_cards"] = Value::Array(self.poster_cards());
        }
        state
    }

    pub fn snapshot(&self) -> Value {
        let upcoming: Vec<_> = self
            .lib
            .upcoming()
            .map(|t| {
                let mut row = json!({"url":t["url"], "title":t["title"], "artist":t["artist"],
                "thumbnail":t["thumbnail"], "duration":t["duration"]});
                if let Some(id) = t.get("row_id") {
                    row["row_id"] = id.clone();
                }
                row
            })
            .collect();
        let next = upcoming
            .first()
            .map(|t| string(t, "title"))
            .unwrap_or_default();
        let active = self.lib.get(&self.lib.active);
        let active_name = active.map(|p| p.name.as_str()).unwrap_or_default();
        let boundary = self.personal_start();
        let mut queue = Vec::with_capacity(boundary);
        let mut personal = Vec::with_capacity(self.orders.len() - boundary);
        let mut eta = self.request_delay();
        for item in &self.orders {
            if item.is_request() {
                let mut view = item.view();
                view["eta"] = json!(eta.map(f64::ceil));
                eta = Self::after_request(eta, item);
                if matches!(item.origin, Origin::Donation(Donation { test: true, .. })) {
                    view["donation_test"] = json!(true);
                }
                queue.push(view);
            } else if matches!(item.origin, Origin::Manual | Origin::Replay(_)) {
                personal.push(item.view());
            }
        }
        let mut state = json!({"lang":crate::i18n::language(&self.s),"language":self.s["language"],"cover_preload":self.cover_preload(),"instance":self.instance,"paused":self.paused,"added":self.added,"hist":self.log_rev,
            "history_blocked":self.history_blocked,"history_dirty":self.history_dirty,
            "next":next,"notices":self.notices,"rev":self.lib.rev,"active":self.lib.active,
            "active_name":active_name, "priority_eid":self.immediate().map(|e| e.id),
            "smart_mix":active.is_some_and(|p| p.smart_mix()),
            "volume_self":self.s["volume_self"],"volume_stream":self.s["volume_stream"],
            "ducking_status":self.ducker().status(),
            "crossfade_seconds":self.s["crossfade_seconds"],
            "cover_transition":self.s["cover_transition"],"music_glow":self.s["music_glow"],
            "bridge":self.obs.bridge,"bridge_removing":self.obs.removal.is_some(),"glass_active":self.obs.bridge["drawing"]==true,
            "canvas":self.obs.views,"obs_status":self.obs.status,"obs_canvas":self.s["obs_canvas"],
            "stream_device":!string(&self.s,"device_stream").is_empty(),"widget_theme":self.s["widget_theme"],
            "widget":self.s["widget_mode"],"expand":self.s["widget_expand"]});
        // Move the existing views into the response. json! would serialize
        // these owned values into another complete tree on every clock tick.
        state["now"] = self.now(true).unwrap_or_default();
        state["active_transition"] = self.active_transition(false);
        state["youtube_prompt"] = self.youtube_prompt_view();
        state["youtube_connected"] = json!(self.youtube_source.is_some());
        state["queue"] = Value::Array(queue);
        state["personal_queue"] = Value::Array(personal);
        state["airtime_rev"] = json!(self.airtime.rev);
        state["transition_rev"] = json!(self.last_mix["rev"].as_u64().unwrap_or_default());
        state["mix"] = self.mix.state();
        state["upcoming"] = Value::Array(upcoming);
        state["poster_cards"] = Value::Array(self.poster_cards());
        state["pending"] = self.pending_view().unwrap_or_default();
        state
    }
}

enum Failure {
    Rejected(String),
    StreamDevice(String),
    Stream(anyhow::Error),
}

impl Engine {
    fn retry(&mut self, attempt: u8, error: &anyhow::Error) -> bool {
        self.close_airtime_segment();
        let pos = self.position + self.playback.resume_position();
        crate::log(crate::tr!(
            "Сеанс {}: {pos:.3} с, попытка {}: {error}",
            "Session {}: {pos:.3} s, attempt {}: {error}",
            self.session,
            u16::from(attempt) + 1
        ));
        let Some(e) = &mut self.current else {
            return false;
        };
        e.credit_audio(self.position, &self.playback);
        self.position = pos;
        self.playback = self.playback.successor();
        self.draining = false;
        let interrupted = pos > 0. || e.heard > 0.;
        // An offline start must not silently consume the queue. A permanent
        // rejection is still final, and skip or pause cancels the retry.
        if (attempt < RETRIES && music::can_retry(error)) || music::connection_lost(error) {
            if (interrupted || attempt >= RETRIES) && !self.reconnecting {
                if interrupted {
                    self.notice(crate::tr!(
                        "Звук прервался на {pos:.1} с. Восстанавливаю воспроизведение",
                        "Audio cut out at {pos:.1} s. Restoring playback"
                    ));
                } else {
                    self.notice(crate::i18n::text(
                        "Нет связи с площадкой. Повторю загрузку этого трека",
                        "Lost connection to the source. Retrying this track",
                    ));
                }
                self.reconnecting = true;
                self.wake();
            }
            return true;
        }
        self.reconnecting = false;
        if error.is::<music::YoutubeVerification>()
            && !e.is_request()
            && !self.orders.iter().any(Entry::is_request)
        {
            // Hold this song instead of consuming the user's queue or playlist.
            // Play starts a fresh lookup. Skip still advances exactly once.
            e.ready = Ready::default();
            if e.alternative.is_none() && music::youtube::watch_url(e.url()).is_some() {
                self.youtube_source = None;
                self.youtube_prompt = Some(youtube::Challenge {
                    id: self.id(),
                    choice: None,
                });
            }
            self.paused = true;
            self.selection = None;
            for job in self.upcoming.drain(..) {
                job.task.abort();
            }
            self.notice(crate::tr!(
                "{error}. Нажмите ▶ для повтора или выберите другой трек",
                "{error}. Press ▶ to retry or choose another track"
            ));
            self.wake();
            return false;
        }
        if interrupted {
            if self.cache.file(&e.audio_key()).is_none() {
                e.ready = Ready::default();
            }
            self.paused = true;
            self.selection = None;
            self.notice(crate::tr!(
                "Не удалось продолжить с {pos:.1} с. Нажмите ▶ для повтора или пропустите трек. {error}",
                "Could not resume at {pos:.1} s. Press ▶ to retry or skip the track. {error}"
            ));
        } else {
            self.failed(&error.to_string());
        }
        false
    }
}

pub async fn run(inner: Shared) {
    tokio::select! {
        _ = mix::run(inner.clone()) => {},
        _ = run_playback(inner) => {},
    }
}

async fn run_playback(inner: Shared) {
    let changed = inner.lock().changed.clone();
    loop {
        let generation = {
            let mut e = inner.lock();
            if !e.paused && e.current.is_none() {
                e.take_next();
            }
            if !e.paused {
                e.prefetch_next();
            } else {
                e.cache.prioritize(String::new());
                e.cache.prime(Vec::new());
                e.endings.pause();
            }
            ((!e.paused || e.playback.pausing()) && e.current.is_some()).then_some(e.generation)
        };
        let Some(generation) = generation else {
            changed.notified().await;
            continue;
        };
        let play = play_current(&inner, generation);
        tokio::pin!(play);
        // Keep polling the background decoder while FFmpeg prepares the
        // queue head. Unrelated wakes must not restart that decoder.
        let mut candidate = None;
        let mut preparing = None;
        loop {
            let (target, pausing) = {
                let e = inner.lock();
                if e.generation != generation {
                    break;
                }
                (
                    e.target().map(|id| (id, e.proxy.clone())),
                    e.paused.then(|| e.playback.clone()),
                )
            };
            if let Some(output) = pausing {
                // Keep the output alive for its callbacks. Don't poll a new
                // decoder or allow a queued handoff to overtake the click.
                preparing = None;
                candidate = None;
                tokio::select! {
                    biased;
                    _ = changed.notified() => {}
                    _ = output.wait_for_pause() => {
                        let mut e = inner.lock();
                        if e.generation == generation && e.paused && e.playback.pause_ready() {
                            e.park_playback();
                        }
                    }
                }
                continue;
            }
            if target != candidate {
                preparing = target
                    .as_ref()
                    .map(|(id, _)| Box::pin(prepare_head(&inner, generation, *id)));
                candidate = target;
            }
            tokio::select! {
                biased;
                _=changed.notified()=>{
                    let mut e = inner.lock();
                    if e.generation != generation {break}
                    if !e.paused { e.prefetch_next(); }
                },
                ended=&mut play=>{
                    if let Some((token, next_generation)) = ended
                        && let Some((id, proxy)) = candidate
                        && id == token
                        && let Some(pending) = preparing
                    {
                        playback::continue_open(&inner, &changed, next_generation, &proxy, pending).await;
                    }
                    break;
                },
                _=async {preparing.as_mut().unwrap().await}, if preparing.is_some()=>{
                    preparing=None;
                    candidate=None;
                }
            }
        }
    }
}
#[cfg(test)]
mod tests;
