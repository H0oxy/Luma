//! Session-only recommendations. One lookup in flight, no saved playlist,
//! and no decoder or history retained by this queue filler.
use super::*;
use crate::music::variety::{self, Recent};

const BATCH: usize = 20;

struct Seed {
    page: String,
    artist: String,
}

#[derive(Default)]
pub(super) struct Mix {
    epoch: u64,
    seeds: VecDeque<Seed>,
    source_artist: String,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
    ids: HashSet<u64>,
    title: String,
    retry: Option<Instant>,
    wake: Arc<Notify>,
    cancel: Arc<Notify>,
}

impl Mix {
    fn remember(&mut self, key: String) {
        self.seen.insert(key.clone());
        self.seen_order.push_back(key);
        if self.seen_order.len() > 2048 {
            self.seen.remove(&self.seen_order.pop_front().unwrap());
        }
    }

    fn add_seed(&mut self, page: String, artist: String) {
        if self.seeds.len() == 25 {
            // A long run of A should not evict the only B we could follow.
            let oldest = self
                .seeds
                .iter()
                .position(|s| s.artist == artist)
                .unwrap_or(0);
            self.seeds.remove(oldest);
        }
        self.seeds.push_back(Seed { page, artist });
    }

    fn rotate_seed(&mut self) -> Option<String> {
        // On a dry lookup keep rotating through every available page. Two
        // exhausted artists should not trap the worker on the same pair.
        let last = &self.seeds.back()?.artist;
        let index = if self.retry.is_none() && !self.source_artist.is_empty() {
            let alternative = |s: &Seed| !s.artist.is_empty() && s.artist != self.source_artist;
            self.seeds
                .iter()
                .rposition(|s| alternative(s) && &s.artist != last)
                .or_else(|| self.seeds.iter().rposition(alternative))
        } else {
            None
        };
        let next = self.seeds.remove(index.unwrap_or(self.seeds.len() - 1))?;
        let page = next.page.clone();
        self.source_artist.clone_from(&next.artist);
        self.seeds.push_front(next);
        Some(page)
    }

    pub(super) fn generated(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    pub(super) fn suspend(&mut self) {
        // Even a first Jam lookup can be in flight before seeds exist.
        self.epoch += 1;
        if !self.seeds.is_empty() {
            self.cancel.notify_one();
            self.cancel = Arc::new(Notify::new());
        }
    }

    pub(super) fn notify(&self) {
        if !self.seeds.is_empty() {
            self.wake.notify_one();
        }
    }
    pub(super) fn state(&self, suspended: bool) -> Value {
        if self.seeds.is_empty() {
            return Value::Null;
        }
        json!({"title":self.title,"suspended":suspended,"retry":self.retry.is_some(),"epoch":self.epoch})
    }
}

impl Engine {
    pub fn mix_epoch(&self) -> u64 {
        self.mix.epoch
    }
    pub fn stop_mix(&mut self) {
        self.mix.cancel.notify_one();
        let ids = std::mem::take(&mut self.mix.ids);
        self.orders.retain(|e| !ids.contains(&e.id));
        self.mix = Mix {
            epoch: self.mix.epoch + 1,
            wake: self.mix.wake.clone(),
            ..Mix::default()
        };
        self.mix.wake.notify_one();
        self.wake();
    }

    pub(crate) fn order_jam(&self, tracks: &mut [Value], seed: Option<&str>) {
        let mut recent = Recent::from_newest(
            self.previous
                .iter()
                .chain(&self.current)
                .chain(&self.orders)
                .rev()
                .map(|entry| &entry.meta),
        );
        if let Some(artist) = seed {
            recent.seed(artist);
        }
        let ranked = recent.order(
            tracks,
            if seed.is_some() {
                music::jam::DISPLAY_LIMIT
            } else {
                BATCH
            },
        );
        if self.s["crossfade_seconds"].as_u64().unwrap_or_default() == 0
            || self.s["crossfade_gapless"] == false
            || self.target().is_some()
            || self.auto_mix.is_some()
        {
            return;
        }

        // A new session replaces only the old generated rows. A refill
        // follows the actual queue tail, including any manual additions.
        let previous = self
            .orders
            .iter()
            .rev()
            .find(|row| seed.is_none() || !self.mix.ids.contains(&row.id))
            .or(self.current.as_ref())
            .filter(|row| !row.is_request() && row.audio_key() == row.key());
        self.profiles.refine_jam(
            previous.map(|row| &row.meta),
            ranked,
            tracks,
            Instant::now() + Duration::from_millis(2),
        );
    }

    pub fn start_mix(
        &mut self,
        page: String,
        title: String,
        artist: String,
        tracks: Vec<Value>,
    ) -> Value {
        self.stop_mix();
        self.resume_queue();
        self.mix.remember(url_key(&page));
        self.mix.source_artist.clone_from(&artist);
        self.mix.add_seed(page, artist);
        self.mix.title = title;
        // The picker already ordered this page. Start in the displayed order.
        let n = self.fill_mix(tracks, false);
        self.mix.wake.notify_one();
        json!({"added":n})
    }

    fn fill_mix(&mut self, tracks: Vec<Value>, refill: bool) -> usize {
        let mut skip = self.queued_keys();
        skip.extend(self.previous.iter().map(Entry::key));
        let blacklist = store::Blacklist::new(&self.s);
        // Only validate the rows that can reach this batch. The initial
        // preview already has its final order, refills need a short lookahead.
        let needed = BATCH + if refill { variety::WINDOW - 1 } else { 0 };
        let mut tracks: Vec<_> = tracks
            .into_iter()
            .filter(|track| {
                let url = string(track, "url");
                let key = url_key(url);
                !self.mix.seen.contains(&key)
                    && skip.insert(key)
                    && music::jam::seed(url, &self.s).is_ok()
                    && blacklist.reason(track).is_none()
            })
            .take(needed)
            .collect();
        if refill {
            self.order_jam(&mut tracks, None);
        }
        let mut n = 0;
        for track in tracks.into_iter().take(BATCH) {
            if self.manual_full() {
                break;
            }
            let url = string(&track, "url").to_owned();
            let artist = variety::artist(&track);
            if self.enqueue_manual(track)["error"].is_null() {
                self.mix.ids.insert(self.orders.back().unwrap().id);
                self.mix.remember(url_key(&url));
                self.mix.add_seed(url, artist);
                n += 1;
            }
        }
        n
    }

    fn next_seed(&mut self) -> Option<(u64, String, String)> {
        if self.album.is_some()
            || self.mix.seeds.is_empty()
            || self.orders.len() - self.personal_start() > 5
            || self.paused
            || self.mix.retry.is_some_and(|t| t > Instant::now())
        {
            return None;
        }
        self.mix
            .ids
            .retain(|id| self.current.iter().chain(&self.orders).any(|e| e.id == *id));
        let next = self.mix.rotate_seed()?;
        Some((
            self.mix.epoch,
            next,
            string(&self.s, "music_proxy").to_owned(),
        ))
    }
}

pub(super) async fn run(inner: Shared) {
    let wake = inner.lock().mix.wake.clone();
    loop {
        let (job, cancel) = {
            let mut e = inner.lock();
            (e.next_seed(), e.mix.cancel.clone())
        };
        let Some((epoch, page, proxy)) = job else {
            let retry = inner.lock().mix.retry;
            tokio::select! {
                _=wake.notified()=>{},
                _=sleep(retry.map_or(Duration::ZERO,|t|t.saturating_duration_since(Instant::now()))), if retry.is_some_and(|t|t>Instant::now()) =>{},
            }
            continue;
        };
        let allow = music::jam::seed(&page, &inner.lock().s).is_ok();
        let result = if allow {
            tokio::select! {
                _=cancel.notified()=>continue,
                result=tokio::time::timeout(Duration::from_secs(32), music::jam::related(&page,&proxy))=>result.ok().and_then(Result::ok)
            }
        } else {
            None
        };
        let mut e = inner.lock();
        if e.mix.epoch != epoch || string(&e.s, "music_proxy") != proxy {
            continue;
        }
        let n = e.fill_mix(result.unwrap_or_default(), true);
        e.mix.retry = (n == 0).then(|| Instant::now() + Duration::from_secs(45));
        e.events.state_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: usize, artist: &str) -> Value {
        json!({"artist":artist,"title":format!("song {n}"),"url":format!("https://www.youtube.com/watch?v={n:011}")})
    }

    #[test]
    fn a_new_page_continues_the_actual_queue_and_rotates_to_a_different_source() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let page = string(&song(0, "A"), "url").to_owned();
        let first = (1..=20)
            .map(|i| song(i, if i == 1 { "B" } else { "A" }))
            .collect();
        assert_eq!(
            e.start_mix(page, "Seed".into(), "a".into(), first)["added"],
            20
        );
        assert!(e.next_seed().is_none());
        e.orders.drain(..15);
        let (_, next, _) = e.next_seed().unwrap();
        assert_eq!(next, song(1, "B")["url"]);
        let prefix: Vec<_> = e.orders.iter().map(|t| t.id).collect();
        let mut second = vec![song(1, "B"), song(2, "A"), song(40, "A"), song(41, "C")];
        second.extend((42..=64).map(|i| song(i, "A")));
        assert_eq!(e.fill_mix(second, true), 20);
        assert!(
            prefix
                .iter()
                .enumerate()
                .all(|(i, id)| e.orders[i].id == *id)
        );
        assert_eq!(e.orders[4].meta["artist"], "A");
        assert_eq!(e.orders[5].meta["artist"], "C");
        assert_eq!(
            e.orders
                .iter()
                .map(Entry::key)
                .collect::<HashSet<_>>()
                .len(),
            25
        );
        assert!(
            e.orders
                .iter()
                .all(|t| t.meta["title"] != "song 1" && t.meta["title"] != "song 2")
        );
    }

    #[test]
    fn changing_the_route_twice_cancels_the_old_refill_and_preserves_jam() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        e.start_mix(
            string(&song(0, "A"), "url").into(),
            "Seed".into(),
            "a".into(),
            vec![song(1, "B")],
        );
        let (epoch, _, proxy) = e.next_seed().unwrap();
        let queued = e.orders[0].id;
        let cancel = e.mix.cancel.clone();
        let mut notified = Box::pin(cancel.notified());
        assert!(!notified.as_mut().enable());
        e.refresh_route();
        assert_eq!(e.mix.epoch, epoch);
        e.s["music_proxy"] = json!("http://127.0.0.1:8009");
        e.refresh_route();
        e.s["music_proxy"] = json!(proxy);
        e.refresh_route();
        assert!(notified.as_mut().enable());
        let (new_epoch, _, new_proxy) = e.next_seed().unwrap();
        assert_ne!(new_epoch, epoch);
        assert_eq!(new_proxy, proxy);
        assert_eq!(e.orders[0].id, queued);
        assert!(e.mix.generated(queued));
    }

    #[test]
    fn solo_pages_progress_and_short_searches_keep_an_alternative_in_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        e.start_mix(
            string(&song(0, "A"), "url").into(),
            "Seed".into(),
            "a".into(),
            vec![song(1, "A")],
        );
        assert!(e.next_seed().is_some());
        assert_eq!(
            e.fill_mix((2..42).map(|i| song(i, "A")).collect(), true),
            20
        );
        e.orders.clear();
        assert!(e.next_seed().is_some());
        assert_eq!(
            e.fill_mix((42..62).map(|i| song(i, "A")).collect(), true),
            20
        );
        e.mix.add_seed("alternate".into(), "b".into());
        for n in 0..100 {
            e.mix.add_seed(format!("solo {n}"), "a".into());
        }
        assert_eq!(e.mix.seeds.len(), 25);
        assert_eq!(e.mix.rotate_seed().as_deref(), Some("alternate"));
    }

    #[test]
    fn a_narrow_pool_can_follow_a_third_artist_and_dry_pages_keep_rotating() {
        let mut mix = Mix {
            source_artist: "b".into(),
            ..Mix::default()
        };
        for artist in ["b", "c", "a", "a"] {
            mix.add_seed(format!("{artist}{}", mix.seeds.len()), artist.into());
        }
        assert_eq!(mix.rotate_seed().as_deref(), Some("c1"));
        mix.retry = Some(Instant::now());
        let distinct: HashSet<_> = (0..4).map(|_| mix.rotate_seed().unwrap()).collect();
        assert_eq!(distinct.len(), 4);
    }

    #[test]
    fn long_sessions_age_out_one_seen_key_at_a_time() {
        let mut mix = Mix::default();
        for i in 0..=2048 {
            mix.remember(i.to_string());
        }
        assert_eq!(mix.seen.len(), 2048);
        assert!(!mix.seen.contains("0"));
        assert!(mix.seen.contains("1") && mix.seen.contains("2048"));
    }

    #[test]
    fn refill_keeps_the_playing_recommendation_owned_by_the_mix() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let song = |i: usize| json!({"url":format!("https://www.youtube.com/watch?v={i:011}"),"title":format!("song {i}")});
        e.start_mix(
            string(&song(0), "url").into(),
            "seed".into(),
            String::new(),
            (1..=6).map(song).collect(),
        );
        e.take_next();
        assert!(e.next_seed().is_some());
        let manual = e.manual_entry(song(40), None).unwrap();
        e.play_selected(manual);
        e.stop_mix();
        assert!(e.orders.is_empty());
        assert_eq!(e.current.as_ref().unwrap().meta, song(40));
    }
    #[test]
    fn only_own_generated_tracks_are_replenished_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let song = |i: usize| json!({"url":format!("https://www.youtube.com/watch?v={i:011}"),"title":format!("song {i}")});
        e.enqueue_manual(song(1));
        e.s["blacklist"] = json!([song(2)["url"]]);
        let started = e.start_mix(
            string(&song(0), "url").into(),
            "song 0".into(),
            String::new(),
            (0..50).map(song).collect(),
        );
        assert_eq!(started["added"], 20);
        assert!(e.next_seed().is_none());
        e.orders.truncate(5);
        assert!(e.next_seed().is_some());
        assert_eq!(e.fill_mix((0..50).map(song).collect(), true), 20);
        let request = e.entry(Origin::Test, song(77), "viewer".into());
        e.orders.push_front(request);
        e.stop_mix();
        assert_eq!(e.orders.len(), 2);
        assert!(e.orders[0].is_request());
        assert_eq!(e.orders[1].meta["title"], "song 1");
        assert!(e.next_seed().is_none());
    }
}
