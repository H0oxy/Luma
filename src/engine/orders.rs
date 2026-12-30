//! Separate reservation, parallel catalogue work and ordered queue insertion.
use super::*;
use music::timing;

const VALIDATION_BUDGET: Duration = Duration::from_secs(25);
const METADATA_TTL: Duration = Duration::from_secs(300);
const STREAM_TTL: Duration = Duration::from_secs(30);
type Accepted = (Value, Option<Arc<Track>>);
pub type Validation = Result<Accepted>;

// Only concurrent, identical checks share catalogue work. The reservation,
// rule check at insertion and Twitch decision still belong to each viewer.
pub(super) struct Check {
    query: String,
    settings: Value,
    revision: u32,
    imminent: bool,
    result: OnceCell<Result<Accepted, String>>,
}

impl Check {
    async fn lookup(&self, text: &str) -> Validation {
        self.result
            .get_or_init(|| async {
                music::vet(text, &self.settings, self.imminent)
                    .await
                    .map(|(meta, track)| (meta, track.map(Arc::new)))
                    .map_err(|e| e.to_string())
            })
            .await
            .clone()
            .map_err(anyhow::Error::msg)
    }
}

impl Entry {
    pub(super) fn trace(&self) -> Option<music::Trace> {
        self.received.map(|time| music::Trace::Order(self.id, time))
    }
    fn matches_order(&self, oid: &str) -> bool {
        matches!(&self.origin,Origin::Order(id) if id==oid)
    }
}

impl Engine {
    pub(crate) fn already_fulfilled(&self, oid: &str) -> bool {
        self.checking.get(oid).is_some_and(|item| item.fulfilled)
    }

    pub fn order_count(&self) -> usize {
        self.checking.len()
            + self
                .orders
                .iter()
                .chain(&self.current)
                .filter(|e| matches!(e.origin, Origin::Order(_)))
                .count()
    }

    pub(super) fn event(&mut self, entry: &Entry, status: &str) {
        let mut data = json!({"id":entry.id,"status":status,"user":entry.user});
        if status == "accepted" {
            for field in ["title", "artist", "thumbnail"] {
                data[field] = entry.meta[field].clone();
            }
            self.added = data.clone();
        }
        self.events.send(data);
    }

    pub fn widget_shown(&self, instance: u32, id: u64, status: &str) {
        if self.instance == instance && matches!(status, "received" | "accepted" | "rejected") {
            timing(
                self.traces
                    .iter()
                    .find(|(k, _)| *k == id)
                    .map(|&(id, time)| music::Trace::Order(id, time)),
                &format!("widget_{status}"),
            );
        }
    }

    #[cfg(test)]
    pub fn received(&mut self, oid: &str, user: &str, text: &str) {
        self.receive_twitch(oid, user, text, None);
    }

    pub fn receive_twitch(
        &mut self,
        oid: &str,
        user: &str,
        text: &str,
        reward: Option<crate::twitch::Reward>,
    ) {
        if self.checking.contains_key(oid)
            || self
                .orders
                .iter()
                .chain(&self.current)
                .any(|e| e.matches_order(oid))
        {
            return;
        }
        let mut item = self.entry(
            Origin::Order(oid.to_owned()),
            json!({"title":text}),
            user.into(),
        );
        let start = Instant::now();
        item.reward = reward;
        item.received = Some(start);
        if self.traces.len() >= 256 {
            self.traces.pop_front();
        }
        self.traces.push_back((item.id, start));
        timing(item.trace(), "received");
        // A redemption is still an unverified query. Keep the playing song
        // on screen until we can show the final track or a decline.
        self.checking.insert(oid.into(), item);
    }

    pub fn external_status(&mut self, oid: &str, played: bool) {
        if played {
            // A reward with auto-fulfilment still gets music, but can no
            // longer be refunded, even when the song fails validation.
            if let Some(item) = self
                .checking
                .get_mut(oid)
                .into_iter()
                .chain(self.orders.iter_mut())
                .chain(&mut self.current)
                .find(|e| e.matches_order(oid))
            {
                if !item.fulfilled {
                    item.fulfilled = true;
                    self.notice(crate::i18n::text(
                        "Twitch уже отметил заказ выполненным. Вернуть баллы нельзя",
                        "Twitch has already marked the request as fulfilled. Points cannot be refunded",
                    ));
                }
                return;
            }
        } else {
            let removed = if let Some(item) = self.checking.remove(oid) {
                self.event(&item, "rejected");
                Some(item)
            } else if let Some(i) = self.orders.iter().position(|e| e.matches_order(oid)) {
                self.retract_requests(&[self.orders[i].id]);
                self.orders.remove(i)
            } else if let Some(item) = self.current.as_ref().filter(|e| e.matches_order(oid)) {
                self.retract_requests(&[item.id]);
                self.interrupt(0.);
                self.current.take()
            } else {
                None
            };
            if let Some(item) = removed {
                self.record(
                    "refund",
                    &item,
                    crate::i18n::text("Заказ отменён в Twitch", "Request canceled on Twitch"),
                );
                self.wake();
            }
        }
        self.confirm_order(oid, played);
    }

    pub fn reject_order(&mut self, oid: &str, reason: &str) {
        let Some(item) = self.checking.remove(oid) else {
            return;
        };
        self.event(&item, "rejected");
        self.record("refused", &item, reason);
        self.save_history();
        if !item.fulfilled {
            let _ = self.reply.send((oid.into(), false));
        }
        timing(item.trace(), "rejected");
        self.notice(crate::tr!(
            "Заказ от {} не принят: {reason}",
            "Request from {} rejected: {reason}",
            item.user
        ));
    }

    pub fn commit_order(&mut self, oid: String, text: String, result: Validation) {
        // Cancellation, logout or a duplicate result can win the race.
        if !self.checking.contains_key(&oid) {
            return;
        }
        let checked = result.and_then(|(meta, track)| {
            self.check_viewer(&self.checking[&oid])?;
            music::recheck(&text, &meta, &self.s)?;
            Ok((meta, track))
        });
        let (meta, track) = match checked {
            Ok(valid) => valid,
            Err(err) => {
                self.reject_order(&oid, &err.to_string());
                return;
            }
        };
        let item = self.checking.remove(&oid).unwrap();
        self.queue_validated(item, &text, meta, track);
    }

    fn queue_validated(
        &mut self,
        mut item: Entry,
        text: &str,
        meta: Value,
        track: Option<Arc<Track>>,
    ) {
        item.meta = meta;
        // A completed check may have waited for an earlier viewer in
        // the FIFO. Keep the reservation but drop an obsolete stream.
        if let Some(t) = track
            && self.current_stream_route(&t)
        {
            if t.meta["repeatable"] == true
                && music::fallback::youtube(item.url())
                && item.meta["from_youtube"] != true
            {
                item.search = music::query(text, &self.s)
                    .ok()
                    .filter(|q| q.starts_with("ytsearch1:"));
            }
            let _ = item.ready.set(Ok(t));
        }
        // A direct stream may omit the artwork already displayed in the
        // poster stack. Only reuse a cover for the very same recording.
        if string(&item.meta, "thumbnail").is_empty()
            && !item.url().is_empty()
            && let Some(saved) = self
                .current
                .iter()
                .chain(self.upcoming.iter().map(|job| &job.item))
                .map(|entry| &entry.meta)
                .chain(self.lib.upcoming())
                .find(|meta| {
                    string(meta, "url") == item.url()
                        && Self::is_cover_url(string(meta, "thumbnail"))
                })
        {
            item.meta["thumbnail"] = saved["thumbnail"].clone();
        }
        timing(item.trace(), "queued");
        self.event(&item, "accepted");
        let at = if matches!(item.origin, Origin::Donation(_))
            && self.s["donation_rules"]["priority"] != false
        {
            self.orders
                .iter()
                .rposition(|e| matches!(e.origin, Origin::Donation(_)))
                .map_or(0, |i| i + 1)
        } else {
            self.personal_start()
        };
        self.orders.insert(at, item);
        self.wake();
    }

    fn check_for(&mut self, query: String) -> Arc<Check> {
        // Only share public YouTube aliases. Each viewer's original
        // text still passes the request rules before and after the lookup.
        let query = music::fallback::public_page(&query)
            .filter(|page| music::fallback::youtube(page))
            .unwrap_or(query);
        let imminent = !self.paused && self.personal_start() < self.prefetch_count();
        self.checks.retain(|c| c.strong_count() > 0);
        if let Some(check) = self
            .checks
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .find(|c| {
                c.revision == self.proxy_revision
                    && c.query == query
                    && c.imminent == imminent
                    && c.settings == self.s
            })
        {
            return check;
        }
        let check = Arc::new(Check {
            query,
            settings: self.s.clone(),
            revision: self.proxy_revision,
            imminent,
            result: OnceCell::new(),
        });
        self.checks.push(Arc::downgrade(&check));
        check
    }

    fn repeat(&self, query: &str, text: &str) -> Option<Accepted> {
        // A previous text search can identify a recording, never authorize it.
        // Reuse only a fresh result for the exact query and the same route.
        let key = if query.starts_with("ytsearch1:") {
            let item = self
                .orders
                .iter()
                .rev()
                .chain(&self.current)
                .chain(self.previous.iter().rev())
                .find(|e| e.search.as_deref() == Some(query))?;
            let track = item.track()?;
            if track.proxy != string(&self.s, "music_proxy")
                || track.checked.elapsed() > METADATA_TTL
                || item.alternative.is_some()
            {
                return None;
            }
            item.key()
        } else {
            url_key(query)
        };
        let (track, seconds) = self.recent_track(&key)?;
        let mut meta = track.meta.clone();
        // Keep the catalogue duration if it is more restrictive.
        let duration = meta["duration"].as_f64().unwrap_or_default().max(seconds);
        meta["duration"] = json!(duration);
        music::recheck(text, &meta, &self.s).ok()?;
        Some((meta, Some(track)))
    }

    fn recent_track(&self, key: &str) -> Option<(Arc<Track>, f64)> {
        if let Some(cached) = self.cache.file(key) {
            if !repeatable(&cached.track, key)
                || cached.track.checked.elapsed() > METADATA_TTL
                || !cached.path.is_file()
            {
                return None;
            }
            Some((cached.track, cached.seconds))
        } else {
            self.recent_stream(key).map(|track| (track, 0.))
        }
    }

    pub(super) fn current_stream_route(&self, track: &Track) -> bool {
        track.proxy == string(&self.s, "music_proxy")
            && self.proxy_changed_at.is_none_or(|at| track.checked >= at)
    }

    // A viewer or a queued library row can name a recording whose stream
    // is already verified but whose local cache file is not ready yet.
    pub(super) fn recent_stream(&self, key: &str) -> Option<Arc<Track>> {
        self.current
            .iter()
            .chain(self.auto_successor())
            .chain(&self.orders)
            .chain(self.upcoming.iter().map(|j| &j.item))
            .chain(self.resume.iter().map(|(item, _)| item))
            .filter_map(Entry::track)
            .find(|t| {
                t.checked.elapsed() <= STREAM_TTL
                    && self.current_stream_route(t)
                    && repeatable(t, key)
            })
            .cloned()
    }
}

fn repeatable(t: &Track, key: &str) -> bool {
    t.meta["repeatable"] == true && url_key(string(&t.meta, "url")) == key
}

// A pasted watch link refers to one video even when it also carries a mix.
// Resolve its public metadata and stream together. A playlist import, stale
// search result or non-video link must never take this path.
impl ManualAdd {
    fn enqueue_resolved(&self, e: &mut Engine, track: Arc<Track>) -> Value {
        e.queue_manual(track.meta.clone(), Some(track), Some(self))
    }

    pub(crate) async fn queue_video(&self, inner: &Shared, source: &str) -> Option<Value> {
        queue_video_with(self, inner, source, music::resolve).await
    }
}

async fn queue_video_with(
    add: &ManualAdd,
    inner: &Shared,
    source: &str,
    resolve: impl AsyncFnOnce(&str, &str) -> Result<Track>,
) -> Option<Value> {
    let key = url_key(source);
    let video_id = key.strip_prefix("yt:")?;
    let (proxy, revision) = {
        let mut e = inner.lock();
        if let Some(reason) = store::banned(&e.s, &json!({"url":source})) {
            return Some(json!({"error":reason}));
        }
        if let Some((track, _)) = e.recent_track(&key) {
            return Some(add.enqueue_resolved(&mut e, track));
        }
        // A pasted library recording is equivalent to adding the saved
        // row in the dock. The ID check avoids parsing thousands of URLs.
        if let Some(meta) = e
            .lib
            .lists
            .iter()
            .flat_map(|list| list.tracks.iter())
            .find(|meta| {
                let url = string(meta, "url");
                url.contains(video_id) && url_key(url) == key && !string(meta, "title").is_empty()
            })
            .cloned()
        {
            return Some(add.enqueue(&mut e, meta));
        }
        // Far-away requests would sit on expiring links. Let the usual
        // metadata import handle them until they enter the lookahead.
        if e.paused || e.scheduled().count() >= e.prefetch_count() {
            return None;
        }
        (string(&e.s, "music_proxy").to_owned(), e.proxy_revision)
    };
    let current = |e: &Engine| {
        e.proxy_revision == revision
            && string(&e.s, "music_proxy") == proxy
            && music::allow(source, &e.s).is_ok()
    };
    let changed = || {
        Some(json!({"error":crate::i18n::text(
            "Источники музыки изменились. Добавьте трек ещё раз",
            "Music sources changed. Add the track again."
        )}))
    };
    let lookup = music::URGENT.scope(None, resolve(source, &proxy));
    let track = match Engine::while_current(inner, current, lookup).await {
        Some(Ok(track)) => track,
        // A flat listing can still supply metadata when no playable format
        // was advertised. It cannot resolve an access refusal or an outage.
        Some(Err(err))
            if matches!(
                err.downcast_ref::<music::Issue>(),
                Some(music::Issue::Format)
            ) =>
        {
            return None;
        }
        Some(Err(err)) => return Some(json!({"error":err.to_string()})),
        None => return changed(),
    };
    if url_key(string(&track.meta, "url")) != key {
        return Some(json!({"error":music::Issue::Missing.to_string()}));
    }
    let mut e = inner.lock();
    if !current(&e) {
        return changed();
    }
    if let Some(reason) = store::banned(&e.s, &json!({"url":source})) {
        return Some(json!({"error":reason}));
    }
    Some(add.enqueue_resolved(&mut e, Arc::new(track)))
}

// A local rehearsal uses the same checks, widget events and queue priority,
// but never owns a redemption ID, a history decision or a Twitch reply.
pub async fn test_order(inner: Shared, text: String) -> Result<()> {
    local_request(
        inner,
        text,
        crate::i18n::text("Тест", "Test").into(),
        Origin::Test,
        None,
    )
    .await
}

pub async fn donation(inner: Shared, request: &crate::donations::Request) -> Result<()> {
    local_request(
        inner,
        request.query.clone(),
        request.user.clone(),
        Origin::Donation(Donation {
            label: request.label.clone(),
            test: request.test,
        }),
        Some(request),
    )
    .await
}

impl Engine {
    // Called after the playback task and the donation worker stop. A
    // selection borrows a queued entry, so it must not be recorded twice.
    pub(crate) fn interrupt_donations(&mut self, waiting: Vec<crate::donations::Request>) {
        let mut unfinished = Vec::new();
        if let Some(item) = self
            .current
            .take_if(|e| matches!(e.origin, Origin::Donation(_)))
        {
            unfinished.push(item);
        }
        for item in std::mem::take(&mut self.orders) {
            if matches!(item.origin, Origin::Donation(_)) {
                unfinished.push(item);
            } else {
                self.orders.push_back(item);
            }
        }
        for r in waiting {
            let mut item = self.entry(
                Origin::Donation(Donation {
                    label: r.label,
                    test: r.test,
                }),
                json!({"title": r.query}),
                r.user,
            );
            item.donation_receipt = Some(r.id);
            unfinished.push(item);
        }
        if unfinished.is_empty() {
            return;
        }
        for item in unfinished {
            self.record(
                "interrupted",
                &item,
                crate::i18n::text("Плеер закрыт", "Player closed"),
            );
        }
        self.save_history();
    }
}

fn check_donation(settings: &Value, donation: &Donation) -> Result<()> {
    anyhow::ensure!(
        settings["donation_rules"]["enabled"] == true,
        crate::i18n::text(
            "Заказы за донаты отключены",
            "Donation requests are disabled"
        )
    );
    anyhow::ensure!(
        !donation.test || settings["donation_rules"]["donatex_tests"] == true,
        crate::i18n::text(
            "Приём тестовых донатов DonateX выключен",
            "DonateX test donations are disabled"
        )
    );
    Ok(())
}

async fn local_request(
    inner: Shared,
    text: String,
    user: String,
    origin: Origin,
    receipt: Option<&crate::donations::Request>,
) -> Result<()> {
    let item = {
        let mut e = inner.lock();
        if matches!(origin, Origin::Test) {
            anyhow::ensure!(
                !e.manual_full(),
                crate::i18n::text("Очередь заполнена", "The queue is full")
            );
        }
        let mut item = e.entry(origin, json!({"title":text}), user);
        item.donation_receipt = receipt.map(|r| r.id.clone());
        if let Origin::Donation(donation) = &item.origin
            && let Err(error) = check_donation(&e.s, donation).and_then(|_| e.check_viewer(&item))
        {
            // The payment was already accepted before the settings changed.
            e.record("refused", &item, &error.to_string());
            e.save_history();
            return Err(error);
        }
        e.event(&item, "received");
        item
    };
    let chosen = {
        let e = inner.lock();
        // Only a whole message could select roulette. A stripped command
        // can leave an identical song title. Old receipts lack that bit.
        match (
            receipt.and_then(|r| r.roulette),
            roulette_trigger(&e.s, &text, "donations"),
        ) {
            (Some(false), _) | (None, false) => Ok(text),
            (_, true) => e.spin(),
            (Some(true), false) => Err(anyhow::anyhow!(crate::i18n::text(
                "Правила рулетки изменились. Заказ не принят",
                "Roulette rules changed. Request declined",
            ))),
        }
    };
    let (text, result) = match chosen {
        Ok(text) => {
            let result = check_request(inner.clone(), None, &text).await;
            (text, result)
        }
        Err(e) => (String::new(), Err(e)),
    };
    let mut e = inner.lock();
    let result = result.and_then(|(meta, track)| {
        if matches!(item.origin, Origin::Test) {
            anyhow::ensure!(
                !e.manual_full(),
                crate::i18n::text("Очередь заполнена", "The queue is full")
            );
        } else if let Origin::Donation(donation) = &item.origin {
            check_donation(&e.s, donation)?;
            e.check_viewer(&item)?;
        }
        music::recheck(&text, &meta, &e.s)?;
        Ok((meta, track))
    });
    match result {
        Ok((meta, track)) => e.queue_validated(item, &text, meta, track),
        Err(err) => {
            e.event(&item, "rejected");
            if matches!(item.origin, Origin::Donation(_)) {
                e.record("refused", &item, &err.to_string());
                e.save_history();
            }
            return Err(err);
        }
    }
    Ok(())
}

pub async fn validate(inner: Shared, oid: String, text: String) -> Validation {
    check_request(inner, Some(&oid), &text).await
}

async fn check_request(inner: Shared, oid: Option<&str>, text: &str) -> Validation {
    let trace = oid.and_then(|id| inner.lock().checking.get(id).and_then(Entry::trace));
    let active = |e: &Engine| oid.is_none_or(|id| e.checking.contains_key(id));
    timing(trace, "validation_start");
    // A route change retires the shared lookup. Retry only live
    // reservations within the same overall timeout, in FIFO order.
    let lookup = async {
        loop {
            let check = {
                let mut e = inner.lock();
                anyhow::ensure!(
                    active(&e),
                    crate::i18n::text("Заказ отменён", "Request canceled")
                );
                let query = music::query(text, &e.s)?;
                if let Some(reason) = store::banned(&e.s, &json!({"url":query})) {
                    anyhow::bail!(reason);
                }
                if let Some(repeat) = e.repeat(&query, text) {
                    timing(trace, "repeat_hit");
                    return Ok(repeat);
                }
                e.check_for(query)
            };
            let current = |e: &Engine| active(e) && e.proxy_revision == check.revision;
            let work = music::URGENT.scope(trace, check.lookup(text));
            if let Some(result) = Engine::while_current(&inner, current, work).await {
                return result;
            }
        }
    };
    let result = tokio::time::timeout(VALIDATION_BUDGET, lookup).await;
    timing(trace, "validation_end");
    result.context(crate::i18n::text(
        "Время проверки заказа истекло (25 с)",
        "Request verification timed out (25 s)",
    ))?
}

#[cfg(test)]
pub async fn order(inner: Shared, oid: String, user: String, text: String) {
    inner.lock().received(&oid, &user, &text);
    let result = validate(inner.clone(), oid.clone(), text.clone()).await;
    inner.lock().commit_order(oid, text, result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_recovered_donation_keeps_the_original_message_kind() {
        for (message, enabled, queued) in [("!трек !spin", true, true), ("!spin", false, false)]
        {
            let dir = tempfile::tempdir().unwrap();
            let (app, _) = crate::App::new(dir.path());
            let hub = &app.donations;
            let token = "local-test-key-outside-of-settings-012345";
            hub.configure(&json!({"action":"connect","provider":"local","token":token}))
                .unwrap();
            {
                let mut e = app.inner.lock();
                e.s["donation_rules"] = json!({"enabled":true,"priority":true,"mode":"command","command":"!трек",
                    "ranges":[{"currency":"RUB","min":"1","max":""}]});
                e.s["interaction"]["roulette"] = json!({"trigger":"!spin","donations":true});
                e.try_save_settings().unwrap();
            }
            let data =
                json!({"id":"one","currency":"RUB","amount":10,"username":"Ana","message":message});
            let auth = format!("Bearer {token}");
            assert_eq!(hub.local(&auth, &data).unwrap()["accepted"], true);
            drop(app);
            let (restored, _) = crate::App::new(dir.path());
            let check = {
                let mut e = restored.inner.lock();
                e.s["interaction"]["roulette"]["donations"] = enabled.into();
                let query = music::query("!spin", &e.s).unwrap();
                e.check_for(query)
            };
            // A literal search has a local result. Roulette has no eligible pool.
            let meta = json!({"title":"Literal","url":"https://www.youtube.com/watch?v=abcdef12345","duration":120});
            assert!(check.result.set(Ok((meta, None))).is_ok());
            let hub = &restored.donations;
            let worker = hub.start();
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    {
                        let e = restored.inner.lock();
                        if !e.orders.is_empty() || !e.log.is_empty() {
                            assert_eq!(!e.orders.is_empty(), queued, "{message}");
                            if queued {
                                assert_eq!(e.orders[0].meta["title"], "Literal");
                            } else {
                                assert_eq!(e.log[0]["status"], "refused");
                            }
                            break;
                        }
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            restored.inner.lock().s["interaction"]["roulette"]["donations"] = true.into();
            assert_eq!(hub.local(&auth, &data).unwrap()["duplicate"], true);
            hub.shutdown(worker).await.unwrap();
        }
    }

    #[tokio::test]
    async fn shutdown_cancels_an_inflight_donation_lookup_without_losing_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let hub = &app.donations;
        let token = "local-test-key-outside-of-settings-012345";
        hub.configure(&json!({"action":"connect","provider":"local","token":token}))
            .unwrap();
        let check = {
            let mut e = app.inner.lock();
            e.s["donation_rules"] = json!({"enabled":true,"priority":true,"mode":"message","command":"",
                "ranges":[{"currency":"RUB","min":"1","max":""}]});
            let query = music::query("Song", &e.s).unwrap();
            e.check_for(query)
        };
        // Occupy the shared lookup without ever contacting a catalogue.
        let hold = check.result.get_or_init(std::future::pending);
        tokio::pin!(hold);
        assert!(futures_util::poll!(&mut hold).is_pending());
        let data =
            json!({"id":"one","currency":"RUB","amount":10,"username":"Listener","message":"Song"});
        let auth = format!("Bearer {token}");
        let worker = hub.start();
        assert_eq!(hub.local(&auth, &data).unwrap()["accepted"], true);
        tokio::time::timeout(Duration::from_secs(2), async {
            while Arc::strong_count(&check) == 1 {
                tokio::task::yield_now().await;
            }
            hub.shutdown(worker).await.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(Arc::strong_count(&check), 1);
        let history = app.inner.lock().history();
        assert_eq!(history["items"].as_array().unwrap().len(), 1);
        assert_eq!(history["items"][0]["status"], "interrupted");
        assert_eq!(history["items"][0]["user"], "Listener");
        assert_eq!(history["items"][0]["title"], "Song");
        assert_eq!(hub.local(&auth, &data).unwrap()["duplicate"], true);
    }

    fn watch_track(url: &str) -> Track {
        Track {
            initial: None,
            secondary: None,
            checked: Instant::now(),
            meta: json!({"url":url,"title":"Manual"}),
            site: "youtube.com".into(),
            audio: music::Stream {
                url: "https://cdn.test/a".into(),
                headers: String::new(),
            },
            video: None,
            proxy: String::new(),
        }
    }

    #[tokio::test]
    async fn manual_watch_priority_follows_the_click_instead_of_the_lookup() {
        for added_first in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (app, _) = crate::App::new(dir.path());
            let url = "https://youtu.be/fixture0004";
            let pid = {
                let mut e = app.inner.lock();
                let pid = e.lib.active.clone();
                let song = |n| json!({"title":n,"url":format!("https://example.com/{n}")});
                e.lib.add(&pid, vec![song("A"), song("B"), song("C")]);
                if !added_first {
                    e.play_at(&pid, 1);
                }
                pid
            };
            let ready = Notify::new();
            let add = ManualAdd::new(&app.inner);
            let work = queue_video_with(&add, &app.inner, url, async |_, _| {
                ready.notified().await;
                Ok(watch_track(url))
            });
            tokio::pin!(work);
            assert!(futures_util::poll!(&mut work).is_pending());
            if added_first {
                app.inner.lock().play_at(&pid, 1);
            }
            ready.notify_one();
            assert_eq!(work.await, Some(json!({})));
            let mut e = app.inner.lock();
            let expected = if added_first { "C" } else { "Manual" };
            assert_eq!(e.lookahead()[0].meta["title"], expected);
            let held = e.orders[0].id;
            assert_eq!(e.deferred.contains(&held), added_first);
            let current = e.current.as_ref().unwrap().id;
            let skip = json!({"cmd":"skip","instance":e.instance,"eid":current});
            assert_eq!(e.command(&skip), Some(json!({})));
            e.take_next();
            assert_eq!(e.current.as_ref().unwrap().meta["title"], expected);
            if added_first {
                assert!(e.play_now(held));
                assert_eq!(e.current.as_ref().unwrap().url(), url);
            }
        }
    }

    #[tokio::test]
    async fn terminal_watch_failures_do_not_fall_through_to_a_second_listing() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let url = "https://youtu.be/fixture0003";
        for error in [
            anyhow::Error::from(music::Issue::Restricted),
            music::Issue::ProxyAuth.into(),
            music::Issue::Login.into(),
            music::Issue::RateLimit.into(),
            music::YoutubeVerification.into(),
            music::Unavailable("unavailable".into()).into(),
        ] {
            let message = error.to_string();
            let reply = queue_video_with(
                &ManualAdd::new(&app.inner),
                &app.inner,
                url,
                async move |_, _| Err(error),
            )
            .await;
            assert_eq!(reply.unwrap()["error"], message);
        }
        let missing_format = queue_video_with(
            &ManualAdd::new(&app.inner),
            &app.inner,
            url,
            async |_, _| Err(music::Issue::Format.into()),
        )
        .await;
        assert!(missing_format.is_none());
        let mismatch = queue_video_with(
            &ManualAdd::new(&app.inner),
            &app.inner,
            url,
            async |_, _| Ok(watch_track("https://youtu.be/fixture0088")),
        )
        .await;
        assert_eq!(
            mismatch.unwrap()["error"],
            music::Issue::Missing.to_string()
        );
        assert!(app.inner.lock().orders.is_empty());
    }

    #[tokio::test]
    async fn returning_to_the_previous_route_drops_the_old_watch_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let ready = Notify::new();
        let opened = Cell::new(false);
        let add = ManualAdd::new(&app.inner);
        let work = queue_video_with(
            &add,
            &app.inner,
            "https://youtu.be/fixture0004",
            async |_, _| {
                ready.notified().await;
                opened.set(true);
                Err(music::Issue::Network.into())
            },
        );
        tokio::pin!(work);
        assert!(futures_util::poll!(&mut work).is_pending());
        for route in ["http://127.0.0.1:8080", ""] {
            let mut e = app.inner.lock();
            e.s["music_proxy"] = json!(route);
            e.refresh_route();
        }
        ready.notify_one();
        assert!(work.await.unwrap()["error"].is_string());
        assert!(!opened.get());
        assert!(app.inner.lock().orders.is_empty());
    }

    #[tokio::test]
    async fn manual_watch_link_reuses_a_saved_song_offline_and_enforces_the_stop_list() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let meta = json!({"title":"Saved song","duration":180.,"url":"https://www.youtube.com/watch?v=abcdef12345"});
        {
            let mut e = app.inner.lock();
            let pid = e.lib.active.clone();
            e.lib.add(
                &pid,
                vec![
                    json!({"url":"https://example.test/abcdef12345","title":"Other"}),
                    meta.clone(),
                ],
            );
        }
        let add = || {
            ManualAdd::new(&app.inner)
                .queue_video(
                    &app.inner,
                    "https://youtu.be/abcdef12345?list=RDMMabcdef12345",
                )
                .now_or_never()
                .unwrap()
                .unwrap()
        };
        assert_eq!(add(), json!({}));
        {
            let mut e = app.inner.lock();
            assert_eq!(e.orders[0].meta, meta);
            assert!(e.orders[0].track().is_none());
            e.s["blacklist"] = json!(["Saved song"]);
        }
        assert!(add()["error"].is_string());
        assert_eq!(app.inner.lock().orders.len(), 1);
    }

    #[tokio::test]
    async fn pasted_video_reuses_the_watch_link_without_importing_the_mix() {
        use futures_util::FutureExt;
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let url = "https://www.youtube.com/watch?v=abcdef12345";
        let link = "https://youtu.be/abcdef12345?list=RDMMabcdef12345";
        let t = Arc::new(Track {
            initial: None,
            secondary: None,
            checked: Instant::now(),
            meta: json!({"url":url,"title":"Test song","duration":180.,"repeatable":true}),
            site: "youtube.com".into(),
            audio: music::Stream {
                url: "https://cdn.test/a".into(),
                headers: String::new(),
            },
            video: None,
            proxy: String::new(),
        });
        let add = |page| {
            ManualAdd::new(&app.inner)
                .queue_video(&app.inner, page)
                .now_or_never()
                .unwrap()
        };
        ManualAdd::new(&app.inner).enqueue_resolved(&mut app.inner.lock(), t.clone());
        assert_eq!(add(link), Some(json!({})));
        {
            let mut e = app.inner.lock();
            assert_eq!(e.orders.len(), 2);
            assert!(Arc::ptr_eq(e.orders[1].track().unwrap(), &t));
            assert_ne!(e.orders[0].id, e.orders[1].id);
            e.s["blacklist"] = json!(["Test song"]);
        }
        assert!(add(link).unwrap()["error"].is_string());
        assert!(add("https://www.youtube.com/playlist?list=abcdef12345").is_none());
        let mut e = app.inner.lock();
        assert_eq!(e.orders.len(), 2);
        e.s["music_proxy"] = json!("http://127.0.0.1:5000");
        e.paused = true;
        drop(e);
        assert!(add(link).is_none());
    }

    #[tokio::test]
    async fn text_repeat_reuses_only_an_exact_fresh_and_still_allowed_youtube_result() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let url = "https://www.youtube.com/watch?v=abcdef12345";
        let text = "Artist   song";
        let q = "ytsearch1:Artist song";
        let meta =
            json!({"title":"Track","url":url,"duration":20.,"like_count":2,"repeatable":true});
        let t = Arc::new(Track {
            initial: None,
            secondary: None,
            checked: Instant::now(),
            meta: meta.clone(),
            site: "youtube.com".into(),
            audio: music::Stream {
                url: "https://cdn.test/audio".into(),
                headers: String::new(),
            },
            video: None,
            proxy: String::new(),
        });
        e.received("one", "a", text);
        e.commit_order("one".into(), text.into(), Ok((meta, Some(t.clone()))));
        assert_eq!(e.orders.len(), 1);
        assert_eq!(e.orders[0].user, "a");
        assert!(Arc::ptr_eq(
            &e.repeat(q, "Artist song").unwrap().1.unwrap(),
            &t
        ));
        assert!(
            e.repeat("ytsearch1:Artist song live", "Artist song live")
                .is_none()
        );
        assert!(!e.snapshot().to_string().contains("ytsearch1:"));
        e.s["music_proxy"] = json!("http://127.0.0.1:5000");
        assert!(e.repeat(q, text).is_none());
        e.s["music_proxy"] = json!("");
        e.s["music_min_likes"] = json!(3);
        assert!(e.repeat(q, text).is_none());
        e.s["music_min_likes"] = json!(0);
        e.s["blacklist"] = json!(["Track"]);
        assert!(e.repeat(q, text).is_none());
        e.s["blacklist"] = json!([]);
        let queued = e.orders.front_mut().unwrap();
        queued.alternative = Some("https://soundcloud.com/artist/song".into());
        assert!(e.repeat(q, text).is_none());
        e.orders[0].alternative = None;
        e.orders[0].ready = Ready::default();
        let mut old = Arc::try_unwrap(t).ok().unwrap();
        old.checked = Instant::now() - METADATA_TTL - Duration::from_secs(1);
        assert!(e.orders[0].ready.set(Ok(Arc::new(old))).is_ok());
        assert!(e.repeat(q, text).is_none());
    }

    #[tokio::test]
    async fn donatex_tests_recheck_stop_words_on_the_resolved_title() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let check = {
            let mut e = app.inner.lock();
            e.s["donation_rules"] = json!({"enabled":true, "donatex_tests":true});
            e.s["blacklist"] = json!(["Forbidden"]);
            e.check_for("ytsearch1:Song".into())
        };
        let meta = json!({"title":"Forbidden song", "url":"https://www.youtube.com/watch?v=abcdef12345", "duration":60.});
        assert!(check.result.set(Ok((meta, None))).is_ok());
        let order = || {
            local_request(
                app.inner.clone(),
                "Song".into(),
                "Alice".into(),
                Origin::Donation(Donation {
                    label: "Тест DonateX".into(),
                    test: true,
                }),
                None,
            )
        };
        assert!(
            order()
                .await
                .unwrap_err()
                .to_string()
                .contains("чёрном списке")
        );
        app.inner.lock().s["donation_rules"]["donatex_tests"] = json!(false);
        assert!(order().await.unwrap_err().to_string().contains("выключен"));
        assert!(app.inner.lock().orders.is_empty());
    }

    #[test]
    fn viewer_requests_precede_a_personal_mix_without_interrupting_it() {
        for priority in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (app, mut replies) = crate::App::new(dir.path());
            let mut e = app.inner.lock();
            e.s["orders_first"] = json!(true);
            e.s["donation_rules"]["priority"] = json!(priority);
            for i in 0..50 {
                e.enqueue_manual(
                    json!({"title":format!("Song {i}"),"url":format!("https://example.test/{i}")}),
                );
            }
            e.take_next();
            let playing = e.current.as_ref().unwrap().id;
            assert!(e.check_for("viewer song".to_owned()).imminent);
            for origin in [
                Origin::Order("one".into()),
                Origin::Donation(Donation {
                    label: "DonateX".into(),
                    test: true,
                }),
                Origin::Test,
            ] {
                let item = e.entry(origin, Value::Null, "Viewer".into());
                e.queue_validated(
                    item,
                    "song",
                    json!({"title":"Song","url":"https://youtu.be/abcdefghijk"}),
                    None,
                );
            }
            let state = e.snapshot();
            assert_eq!(state["now"]["eid"], playing);
            assert!(e.immediate().is_none());
            let queued = state["queue"].as_array().unwrap();
            let personal = state["personal_queue"].as_array().unwrap();
            assert_eq!(queued.len(), 3);
            assert_eq!(queued[usize::from(!priority)]["donation_test"], true);
            assert_eq!(queued[usize::from(priority)]["kind"], "order");
            assert_eq!(queued[2]["kind"], "test");
            assert_eq!(personal.len(), 49);
            assert!(personal.iter().all(|row| row["kind"] == "manual"));
            let first = &queued[0]["eid"];
            let song = &personal[1]["eid"];
            for cmd in [
                json!({"cmd":"q_move","eid":song,"target":first}),
                json!({"cmd":"q_move","eid":first,"target":song,"after":true}),
                json!({"cmd":"q_move","eid":song,"to":0}),
            ] {
                assert!(e.command(&cmd).unwrap()["error"].is_string());
            }
            e.command(&json!({"cmd":"q_move","eid":song,"target":personal[0]["eid"]}));
            assert_eq!(e.snapshot()["personal_queue"][0]["eid"], *song);
            e.command(&json!({"cmd":"play_now","eid":song}));
            assert_eq!(e.snapshot()["personal_queue"][0]["eid"], playing);
            e.finish(true);
            e.take_next();
            assert_eq!(e.snapshot()["now"]["eid"], *first);
            assert!(replies.try_recv().is_err());
        }
    }

    #[test]
    fn paid_requests_wait_for_current_then_lead_fifo_without_points_or_refunds() {
        let dir = tempfile::tempdir().unwrap();
        let (app, mut replies) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        e.s["orders_first"] = json!(true);
        e.s["donation_rules"] = json!({"priority":true,"enabled":true});
        let current = e.entry(
            Origin::Order("now".into()),
            json!({"title":"current"}),
            "A".into(),
        );
        e.current = Some(current);
        for (i, origin) in [
            Origin::Order("one".into()),
            Origin::Donation(Donation {
                label: "DonateX".into(),
                test: false,
            }),
            Origin::Order("two".into()),
            Origin::Donation(Donation {
                label: "Donatty".into(),
                test: false,
            }),
        ]
        .into_iter()
        .enumerate()
        {
            let item = e.entry(origin, Value::Null, i.to_string());
            e.queue_validated(
                item,
                "song",
                json!({"title":"song","url":"https://youtu.be/abcdefghijk"}),
                None,
            );
        }
        assert_eq!(e.current.as_ref().unwrap().user, "A");
        assert!(e.immediate().is_none());
        assert_eq!(
            e.orders.iter().map(|t| t.user.as_str()).collect::<Vec<_>>(),
            ["1", "3", "0", "2"]
        );
        assert_eq!(e.orders[0].view()["refundable"], false);
        assert_eq!(e.order_count(), 3);
        e.cancel_orders();
        assert_eq!(e.orders.len(), 2);
        let before = e.pending_answers();
        let first = e.orders.pop_front().unwrap();
        e.answer(&first, false, "пропущен");
        let second = e.orders.pop_front().unwrap();
        e.answer(&second, true, "");
        assert_eq!(e.pending_answers(), before);
        assert!(replies.try_recv().is_err());
        assert_eq!(e.log.back().unwrap()["donation"], "Donatty");
        assert_eq!(e.log.back().unwrap()["status"], "played");
    }

    #[test]
    fn order_reuses_only_an_exact_upcoming_cover_before_announcement() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        let url = "https://example.test/one";
        let art = "https://example.test/one.jpg";
        e.lib.add(&pid, vec![json!({"url":url,"thumbnail":art})]);
        for (page, expected) in [("https://example.test/two", ""), (url, art)] {
            let item = e.entry(Origin::Test, Value::Null, "Test".into());
            e.queue_validated(item, page, json!({"url":page,"title":"Same title"}), None);
            assert_eq!(string(&e.added, "thumbnail"), expected);
            assert_eq!(
                string(&e.orders.back().unwrap().meta, "thumbnail"),
                expected
            );
        }
    }

    #[tokio::test]
    async fn concurrent_orders_abandon_the_old_route_without_dropping_the_viewer() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let url = "https://youtu.be/abcdef12345";
        let previous = {
            let mut e = app.inner.lock();
            e.received("one", "Alice", url);
            e.received("two", "Bob", url);
            e.check_for(url.into())
        };
        let hold = previous.result.get_or_init(std::future::pending);
        tokio::pin!(hold);
        assert!(futures_util::poll!(&mut hold).is_pending());
        let one = validate(app.inner.clone(), "one".into(), url.into());
        let two = validate(app.inner.clone(), "two".into(), url.into());
        tokio::pin!(one, two);
        assert!(futures_util::poll!(&mut one).is_pending());
        assert!(futures_util::poll!(&mut two).is_pending());
        let current = {
            let mut e = app.inner.lock();
            e.external_status("one", false);
            for proxy in ["http://127.0.0.1:5000", ""] {
                e.s["music_proxy"] = json!(proxy);
                e.refresh_route();
            }
            e.check_for(url.into())
        };
        assert!(!Arc::ptr_eq(&previous, &current));
        let meta = json!({"title":"Fresh","url":url,"duration":120});
        assert!(current.result.set(Ok((meta, None))).is_ok());
        let (cancelled, result) =
            tokio::time::timeout(Duration::from_secs(1), async { tokio::join!(one, two) })
                .await
                .unwrap();
        assert!(cancelled.is_err());
        let mut e = app.inner.lock();
        e.commit_order("two".into(), url.into(), result);
        assert_eq!(e.orders.len(), 1);
        assert_eq!(e.orders[0].meta["title"], "Fresh");
        assert_eq!(e.orders[0].user, "Bob");
    }

    #[test]
    fn reuse_requires_matching_rules_route_and_fresh_track() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let url = "https://youtu.be/abcdef12345";
        let first = e.check_for(url.into());
        assert!(Arc::ptr_eq(&first, &e.check_for(url.into())));
        assert!(Arc::ptr_eq(
            &first,
            &e.check_for("https://www.youtube.com/watch?v=abcdef12345".into())
        ));
        assert!(!Arc::ptr_eq(
            &first,
            &e.check_for("https://youtu.be/abcdef12346".into())
        ));
        assert!(!Arc::ptr_eq(
            &first,
            &e.check_for("https://example.test/watch?v=abcdef12345".into())
        ));
        e.s["music_min_likes"] = json!(1);
        assert!(!Arc::ptr_eq(&first, &e.check_for(url.into())));
        drop(first);
        let meta = json!({"url":url,"duration":20.,"like_count":2,"repeatable":true});
        let item = e.entry(Origin::Order("old".into()), meta.clone(), "a".into());
        let stream = |age| {
            Arc::new(Track {
                initial: None,
                secondary: None,
                checked: Instant::now() - age,
                meta: meta.clone(),
                site: "youtube.com".into(),
                audio: music::Stream {
                    url: "https://cdn.test/track".into(),
                    headers: String::new(),
                },
                video: None,
                proxy: String::new(),
            })
        };
        assert!(item.ready.set(Ok(stream(Duration::ZERO))).is_ok());
        e.orders.push_back(item);
        assert!(e.repeat(url, url).is_some());
        assert!(e.repeat("https://youtu.be/abcdef12346", url).is_none());
        e.s["music_proxy"] = json!("http://127.0.0.1:5000");
        assert!(e.repeat(url, url).is_none());
        e.s["music_proxy"] = json!("");
        e.s["music_min_likes"] = json!(3);
        assert!(e.repeat(url, url).is_none());
        e.s["music_min_likes"] = json!(1);
        e.orders[0].ready = Ready::default();
        assert!(
            e.orders[0]
                .ready
                .set(Ok(stream(STREAM_TTL + Duration::from_secs(1))))
                .is_ok()
        );
        assert!(e.repeat(url, url).is_none());

        // The second result was ready before the first viewer, then the
        // original route was restored while it was waiting for insertion.
        let delayed = stream(Duration::from_secs(1));
        for proxy in ["http://127.0.0.1:5000", ""] {
            e.s["music_proxy"] = json!(proxy);
            e.refresh_route();
        }
        let item = e.entry(Origin::Order("later".into()), meta.clone(), "b".into());
        e.queue_validated(item, url, meta, Some(delayed));
        assert!(e.orders.back().unwrap().matches_order("later"));
        assert!(e.orders.back().unwrap().track().is_none());
    }
}
