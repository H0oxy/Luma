//! An explicit playlist join uses the same clocks, devices and handoff as
//! a natural overlap. No queue item is consumed while the pair is opening.
use super::*;
use crate::audio::{LiveGain, crossfade::Plan};

pub(crate) struct AutoSource {
    pub source: Source,
    pub pcm: crate::media::Prepared,
    pub seek: f64,
    pub live_gain: Option<LiveGain>,
}

#[derive(Clone, Copy)]
pub(crate) struct AutoSelection {
    generation: u64,
    selected_at: u64,
}

pub(in crate::engine) struct AutoMix {
    next: Entry,
    ready: Option<(Start, Plan)>,
    normalized: bool,
    proxy: String,
}

impl AutoSource {
    const END_LIMIT: u32 = 48;

    fn ending_seek(expected: f64) -> f64 {
        (expected - 46.).max(0.)
    }

    fn ending_duration(seek: f64, span: f64, expected: f64) -> Option<f64> {
        if span >= f64::from(Self::END_LIMIT) {
            return None;
        }
        crate::media::check_duration(seek + span, expected).ok()?;
        Some(seek + span)
    }

    // Two adjacent planned edges can share the very same local decoder
    // only when the ending would also have been opened at frame zero.
    // The caller preserves the original head length for the first plan.
    pub(super) async fn shared_ending(&mut self, expected: f64) -> Option<f64> {
        if self.seek != 0. || expected <= 0. || Self::ending_seek(expected) != 0. {
            return None;
        }
        let bytes = self.pcm.mix_window(Self::END_LIMIT).await?;
        let (span, aligned) = crate::audio::pcm_time(bytes.len());
        if !aligned || span <= 0. {
            return None;
        }
        Self::ending_duration(self.seek, span, expected)
    }

    // Background analysis and an explicit click must decode the same window.
    pub(crate) async fn window(
        mut source: Source,
        outgoing: bool,
        live_gain: Option<LiveGain>,
    ) -> Option<Self> {
        use crate::{audio::pcm_time, media::check_duration};
        let expected = source.expected;
        // Two seconds of margin for rounded catalogue durations. Never
        // present a truncated download or an arbitrary middle as the end.
        let (seek, limit) = if outgoing {
            (Self::ending_seek(expected), Self::END_LIMIT)
        } else {
            (0., 41)
        };
        let mut pcm = source.prepare(seek).await.ok()?;
        let bytes = pcm.mix_window(limit).await?;
        let (span, aligned) = pcm_time(bytes.len());
        if !aligned || span <= 0. {
            return None;
        }
        let duration = if outgoing {
            Self::ending_duration(seek, span, expected)?
        } else {
            if expected > 0. {
                check_duration(span, expected.min(f64::from(limit))).ok()?;
            }
            if span < f64::from(limit) {
                span
            } else {
                expected
            }
        };
        source.expected = duration;
        Some(AutoSource {
            source,
            pcm,
            seek,
            live_gain,
        })
    }

    fn start(self, item: &mut Entry, settings: &Value) -> Option<Start> {
        let Source {
            track,
            local,
            expected,
            gain,
        } = self.source;
        policy(item, &track, expected, settings).ok()?;
        if track.proxy == string(settings, "music_proxy") {
            item.ready = Arc::new(OnceCell::new_with(Some(Ok(track.clone()))));
        } else if local.is_none() {
            return None;
        }
        Some(Start {
            trace: None,
            capture: None,
            key: item.key(),
            track,
            pcm: self.pcm,
            continuation: None,
            expected,
            gain,
            live_gain: self.live_gain,
            local: local.is_some(),
            seek: self.seek,
        })
    }
}

impl Engine {
    pub(crate) fn pause_for_auto(&mut self) -> AutoSelection {
        self.paused = true;
        let (played, fade) = self.playback.park();
        self.interrupt(self.position + played);
        self.playback.resume_fade(fade);
        AutoSelection {
            generation: self.generation,
            selected_at: self.next_id,
        }
    }

    pub(crate) fn auto_pending(&self, choice: AutoSelection) -> bool {
        self.generation == choice.generation && self.paused && self.selection.is_none()
    }

    pub(crate) fn play_transition(
        &mut self,
        choice: AutoSelection,
        pid: &str,
        index: usize,
        sources: [AutoSource; 2],
        plan: Plan,
    ) -> Option<u64> {
        if !self.auto_pending(choice) {
            return None;
        }
        let count = self.lib.get(pid)?.tracks.len();
        let mut a = self.playlist_entry(pid, index)?;
        let mut b = self.playlist_entry(pid, (index + 1) % count)?;
        let [left, right] = sources;
        let start = left.start(&mut a, &self.s)?;
        let incoming = right.start(&mut b, &self.s)?;
        let id = a.id;
        self.play_playlist_entry(a, choice.selected_at);
        self.position = start.seek;
        self.playback.soften_start(100, start.expected - start.seek);
        self.prepared = Some(start);
        self.auto_mix = Some(Box::new(AutoMix {
            next: b,
            ready: Some((incoming, plan)),
            normalized: self.s["normalize"] == true,
            proxy: self.proxy.clone(),
        }));
        Some(id)
    }

    // The pair is one explicit selection, even with other personal songs
    // queued. A priority request or a reordered playlist supersedes it.
    pub(in crate::engine) fn auto_successor(&self) -> Option<&Entry> {
        self.auto_row()
            .filter(|_| self.priority_request().is_none())
    }

    // A temporary priority request can go away. Leaving the pair in
    // the library is final, even if an edit later restores the same row.
    pub(in crate::engine) fn discard_stale_auto(&mut self) {
        if self.auto_mix.is_some() && self.auto_row().is_none() {
            self.auto_mix = None;
        }
    }

    pub(in crate::engine) fn auto_row(&self) -> Option<&Entry> {
        let mix = self.auto_mix.as_ref()?;
        if mix.normalized != (self.s["normalize"] == true) || mix.proxy != self.proxy {
            return None;
        }
        let next = &mix.next;
        let Origin::Playlist(pid) = &next.origin else {
            return None;
        };
        let (p, i) = self.lib.peek()?;
        (p.id == *pid && p.smart_mix() && next.matches_row(&p.tracks[i])).then_some(next)
    }

    pub(super) fn auto_plan(&self, next: &Entry) -> Option<&Plan> {
        let mix = self.auto_mix.as_ref()?;
        // Repeat occurrences keep their prepared starts and distinct
        // queue positions, but the renderer never blends a song into itself.
        if next.id != mix.next.id || next.audio_key() == self.current.as_ref()?.audio_key() {
            return None;
        }
        Some(&mix.ready.as_ref()?.1)
    }

    pub(super) fn auto_target(&self, next: &Entry) -> Option<(usize, usize)> {
        self.auto_plan(next).map(Plan::exit_window)
    }

    pub(super) fn take_auto(&mut self, next: &Entry) -> Option<(Start, Plan)> {
        let mix = self.auto_mix.as_mut()?;
        (next.id == mix.next.id).then(|| mix.ready.take()).flatten()
    }

    // A Next click on the lead-in starts B at its beginning, without
    // opening a second copy or applying the now obsolete automatic plan.
    pub(super) fn claim_auto_start(&mut self, next: &Entry) -> Option<Start> {
        if self.auto_successor()?.id != next.id {
            return None;
        }
        let (start, _) = self.take_auto(next)?;
        policy(next, &start.track, start.expected, &self.s).ok()?;
        Some(start)
    }

    // If EOF beats the blend (including two occurrences of the same
    // recording), keep the same successor as the marker and Next button.
    pub(in crate::engine) fn finish_auto_lead(&mut self, completed: bool) -> bool {
        let Some(next) = self.auto_successor().cloned() else {
            return false;
        };
        let start = self.claim_auto_start(&next);
        self.finish_current(completed);
        if !completed {
            self.paused = false;
        }
        self.select_entry(next, start.as_ref().map_or(0., |s| s.seek));
        self.prepared = start;
        true
    }

    #[cfg(test)]
    pub(crate) fn check_auto_resume_at_eof(&mut self) {
        let next = self.auto_successor().unwrap().id;
        // The loopback fixture opened both sources. Substitute the last
        // second of device callbacks for the first decoder.
        drop(self.prepared.take().unwrap());
        let output = self.playback.clone();
        output.feed_stereo(44100);
        output.callback(441 * 97, false);
        self.draining = true;
        self.command(&json!({"cmd":"pause"}));
        output.callback(4410, false);
        assert!(output.pause_ready());
        self.park_playback();
        assert!(self.paused && self.prepared.is_some());
        assert_eq!(self.current.as_ref().unwrap().id, next);
        self.command(&json!({"cmd":"pause"}));
        assert!(!self.paused && self.prepared.is_some());
        assert_eq!(self.current.as_ref().unwrap().id, next);
        assert_eq!(self.position, 0.);
    }

    pub(super) fn advance_mix(&mut self, next: Entry) {
        let selected = self.auto_successor().is_some_and(|item| item.id == next.id);
        self.finish(true);
        if selected {
            self.select_entry(next, 0.);
        } else {
            self.take_next();
        }
    }
}

#[test]
fn another_album_can_use_the_public_auto_stream_without_its_cue_or_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let a = json!({"url":"https://example.test/a","duration":180.});
    let b = json!({"url":"https://youtu.be/abcdef12345","duration":180.});
    let rows = vec![a, b.clone()];
    e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows.clone());
    e.lib.apply_mix(&pid, rows, vec![0, 1], None, false);
    let other = e.lib.create("Other", false, "");
    e.lib.add(
        &other,
        vec![b.clone(), json!({"url":"https://example.test/c"})],
    );
    e.play_at(&pid, 0);
    let mut next = e.playlist_entry(&pid, 1).unwrap();
    next.resume_at = 12.;
    let stream = Arc::new(Track {
        initial: None,
        secondary: None,
        checked: std::time::Instant::now(),
        meta: json!({"url":b["url"],"duration":180.,"repeatable":true}),
        site: "youtube.com".into(),
        audio: music::Stream {
            url: "https://cdn.invalid/b".into(),
            headers: String::new(),
        },
        video: None,
        proxy: e.proxy.clone(),
    });
    next.remember_stream(&stream, &e.s);
    e.auto_mix = Some(Box::new(AutoMix {
        next: next.clone(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
    assert_eq!(e.auto_successor().unwrap().id, next.id);
    assert!(e.upcoming.is_empty());
    let cmd =
        json!({"cmd":"pl_play","id":other,"url":b["url"],"row_id":null,"instance":e.instance});
    assert_eq!(e.command(&cmd), Some(json!({})));
    let item = e.current.as_ref().unwrap();
    assert_ne!(item.id, next.id);
    assert_eq!(item.playlist_id(), Some(other.as_str()));
    assert_eq!(item.resume_at, 0.);
    assert_eq!(e.position, 0.);
    assert!(e.auto_mix.is_none());
    assert!(!Arc::ptr_eq(&item.ready, &next.ready));
    assert!(item.track().is_some_and(|t| Arc::ptr_eq(t, &stream)));
}

#[tokio::test]
async fn removing_one_copy_cancels_the_explicit_join_to_that_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = vec![
        json!({"url":"https://example.test/a"}),
        json!({"url":"https://example.test/b","row_id":"b1","thumbnail":"https://example.test/b.jpg"}),
        json!({"url":"https://example.test/b","row_id":"b2"}),
    ];
    e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows.clone());
    e.lib.apply_mix(&pid, rows, vec![0, 1, 2], None, false);
    e.take_next();
    let next = e.playlist_entry(&pid, 1).unwrap();
    e.auto_mix = Some(Box::new(AutoMix {
        next: next.clone(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
    assert!(e.auto_successor().is_some());
    assert_eq!(e.lookahead()[0].id, next.id);
    assert_eq!(e.cover_preload(1), ["https://example.test/b.jpg"]);
    assert_eq!(
        e.poster_cards()[0]["thumbnail"],
        "https://example.test/b.jpg"
    );
    // Inspect tasks synchronously, before the runtime can start a lookup.
    e.prefetch_next();
    assert!(!e.upcoming.iter().any(|job| job.item.url() == next.url()));
    e.lib.remove_row(&pid, next.url(), &next.meta["row_id"]);
    assert!(e.auto_successor().is_none());
    e.prefetch_next();
    assert!(e.upcoming.iter().any(|job| job.item.meta["row_id"] == "b2"));
    for job in &e.upcoming {
        job.task.abort();
    }
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().meta["row_id"], "b2");
    assert_eq!(e.lib.peek().unwrap().1, 0);
}

#[test]
fn leaving_and_returning_to_the_same_album_cannot_revive_an_auto_pair() {
    for change_list in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        let other = e.lib.create("Other", false, "");
        e.lib
            .add(&other, vec![json!({"url":"https://test.invalid/q"})]);
        let tracks: Vec<_> = (0..3)
            .map(|i| json!({"url":format!("https://test.invalid/{i}")}))
            .collect();
        e.lib.add(&pid, tracks.clone());
        e.lib
            .apply_mix(&pid, tracks.clone(), vec![0, 1, 2], None, false);
        e.enqueue_manual(json!({"url":"https://test.invalid/manual"}));
        let manual = e.orders[0].id;
        e.play_at(&pid, 0);
        let id = e.current.as_ref().unwrap().id;
        let next = e.playlist_entry(&pid, 1).unwrap();
        e.auto_mix = Some(Box::new(AutoMix {
            next,
            ready: None,
            normalized: e.s["normalize"] == true,
            proxy: e.proxy.clone(),
        }));
        e.position = 21.;
        e.command(&json!({"cmd":"pause"}));
        assert!(e.paused && e.auto_successor().is_some() && e.deferred.contains(&manual));
        if change_list {
            for list in [&other, &pid] {
                e.select_background(list);
                e.discard_stale_resume();
            }
            assert!(e.deferred.is_empty());
        } else {
            e.harmonic_off(&pid);
            e.lib.apply_mix(&pid, tracks, vec![0, 1, 2], None, false);
            assert!(e.deferred.contains(&manual));
            e.enqueue_manual(json!({"url":"https://test.invalid/fresh"}));
        }
        assert!(e.auto_successor().is_none());
        assert_eq!(e.current.as_ref().unwrap().id, id);
        assert!(e.paused && e.position == 21.);
        let expected = e.orders[0].id;
        assert_eq!(e.lookahead()[0].id, expected);
        e.command(&json!({"cmd":"skip"}));
        if e.current.is_none() {
            e.take_next();
        }
        assert_eq!(e.current.as_ref().unwrap().id, expected);
    }
}

#[test]
fn rapid_next_on_an_explicit_pair_predicts_the_prepared_occurrence_then_manual_additions() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let tracks: Vec<_> = (0..3)
        .map(|i| json!({"url":format!("https://test.invalid/{i}")}))
        .collect();
    e.lib.add(&pid, tracks.clone());
    e.lib.apply_mix(&pid, tracks, vec![0, 1, 2], None, false);
    e.take_next();
    let incoming = e.playlist_entry(&pid, 1).unwrap();
    e.auto_mix = Some(Box::new(AutoMix {
        next: incoming.clone(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
    e.enqueue_manual(json!({"url":"https://test.invalid/manual"}));
    let prediction = e.lookahead();
    assert_eq!(prediction[0].id, incoming.id);
    assert_eq!(prediction[1].url(), "https://test.invalid/manual");
    assert_eq!(prediction[2].url(), "https://test.invalid/2");
    for expected in prediction.iter().take(3) {
        assert!(e.skip_live());
        let target = &e.selection.as_ref().unwrap().item;
        assert_eq!(target.url(), expected.url());
        if target.url() == incoming.url() {
            assert_eq!(target.id, incoming.id);
        }
    }
    e.selection = None;
    assert!(e.skip_live() && e.skip_live());
    let second = e.selection.take().unwrap();
    e.activate(second, false);
    assert_eq!(e.current.as_ref().unwrap().url(), prediction[1].url());
    assert_eq!(e.lookahead()[0].url(), prediction[2].url());
}

#[cfg(test)]
fn audition_across_the_album_boundary(e: &mut Engine) {
    e.s["orders_first"] = json!(true);
    let pid = e.lib.active.clone();
    let rows: Vec<_> = ["a", "b", "c"]
        .map(|code| json!({"url":format!("https://test.invalid/{code}"),"duration":120}))
        .into();
    e.lib.add(&pid, rows.clone());
    e.lib.apply_mix(&pid, rows, vec![0, 1, 2], None, false);
    e.play_at(&pid, 2);
    e.paused = false;
    e.auto_mix = Some(Box::new(AutoMix {
        next: e.playlist_entry(&pid, 0).unwrap(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
}

#[tokio::test]
async fn a_late_request_cannot_undo_a_double_next_across_the_album_boundary() {
    use crate::server::{json_response, post_request};

    for before_start in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let router = crate::server::router(app.clone());
        let (instance, eid, next) = {
            let mut e = app.inner.lock();
            audition_across_the_album_boundary(&mut e);
            e.enqueue_manual(json!({"url":"https://test.invalid/manual"}));
            e.playback.feed_stereo(44100);
            e.playback.callback(441, false);
            (e.instance, e.current.as_ref().unwrap().id, e.lookahead())
        };
        assert_eq!(next[0].url(), "https://test.invalid/a");
        assert_eq!(next[1].url(), "https://test.invalid/manual");
        assert_eq!(next[2].url(), "https://test.invalid/b");
        let mut skip = json!({"cmd":"skip","instance":instance,"eid":eid});
        for expected in &next[..2] {
            let response = json_response(&router, post_request("/api/cmd", skip.clone())).await;
            assert_eq!(response["navigation_eid"], expected.id);
            skip["after_eid"] = response["navigation_eid"].clone();
        }
        let mut e = app.inner.lock();
        assert_eq!(e.snapshot()["pending"]["eid"], next[1].id);
        let request = |e: &mut Engine| {
            e.s["music_sites"] = json!(["test.invalid"]);
            let url = "https://test.invalid/viewer";
            e.received("o", "viewer", url);
            e.commit_order(
                "o".into(),
                url.into(),
                Ok((json!({"url":url,"title":"Viewer","duration":180}), None)),
            );
            assert!(e.orders.front().unwrap().is_request());
        };
        if before_start {
            request(&mut e);
        }
        let choice = e.selection.take().unwrap();
        assert!(e.valid_choice(&choice));
        e.activate(choice, false);
        if !before_start {
            request(&mut e);
        }
        assert_eq!(e.current.as_ref().unwrap().id, next[1].id);
        let forecast = e.lookahead();
        assert_eq!(forecast[0].url(), "https://test.invalid/viewer");
        for expected in [forecast[0].url(), next[2].url()] {
            e.finish(true);
            e.take_next();
            assert_eq!(e.current.as_ref().unwrap().url(), expected);
        }
        assert_eq!(forecast[1].url(), next[2].url());
        assert!(e.orders.is_empty());
    }
}

#[test]
fn disabling_mix_while_the_manual_successor_opens_preserves_the_committed_skip() {
    for timing in ["started", "failed", "opening", "between", "third"] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        audition_across_the_album_boundary(&mut e);
        let pid = e.lib.active.clone();
        let manual = "https://test.invalid/manual";
        e.enqueue_manual(json!({"url":manual}));
        assert!(e.skip_live());
        assert_eq!(
            e.selection.as_ref().unwrap().item.url(),
            "https://test.invalid/a"
        );
        if timing == "between" {
            e.harmonic_off(&pid);
        }
        assert!(e.skip_live());
        assert_eq!(e.selection.as_ref().unwrap().item.url(), manual);
        if timing != "started" {
            e.harmonic_off(&pid);
            assert!(e.auto_successor().is_none());
            assert_eq!(e.lib.peek().unwrap().1, 0);
        }
        if timing == "third" {
            assert!(e.skip_live());
            assert_eq!(
                e.selection.as_ref().unwrap().item.url(),
                "https://test.invalid/b"
            );
            assert_eq!(e.orders[0].url(), manual);
            continue;
        }
        if timing == "failed" {
            e.fail_choice("offline");
            assert_eq!(e.lookahead()[0].url(), "https://test.invalid/a");
            continue;
        }
        let choice = e.selection.take().unwrap();
        e.activate(choice, false);
        if timing == "started" {
            e.harmonic_off(&pid);
        }
        assert_eq!(e.current.as_ref().unwrap().url(), manual);
        assert_eq!(e.lookahead()[0].url(), "https://test.invalid/b", "{timing}");
        e.finish(true);
        e.take_next();
        assert_eq!(e.current.as_ref().unwrap().url(), "https://test.invalid/b");
    }
}

#[test]
fn disabling_mix_preserves_another_occurrence_of_the_skipped_recording() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let mut rows = vec![
        json!({"url":"https://test.invalid/c","row_id":"c"}),
        json!({"url":"https://test.invalid/a","row_id":"a1"}),
        json!({"url":"https://test.invalid/a","row_id":"a2"}),
    ];
    e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows.clone());
    rows.swap(1, 2);
    e.lib.apply_mix(&pid, rows, vec![0, 2, 1], None, false);
    e.play_at(&pid, 0);
    e.auto_mix = Some(Box::new(AutoMix {
        next: e.playlist_entry(&pid, 1).unwrap(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
    e.enqueue_manual(json!({"url":"https://test.invalid/manual"}));
    assert!(e.skip_live());
    assert_eq!(e.selection.as_ref().unwrap().item.meta["row_id"], "a2");
    assert!(e.skip_live());
    e.harmonic_off(&pid);
    let choice = e.selection.take().unwrap();
    e.activate(choice, false);
    assert_eq!(
        e.current.as_ref().unwrap().url(),
        "https://test.invalid/manual"
    );
    assert_eq!(e.lookahead()[0].meta["row_id"], "a1");
}

#[test]
fn a_priority_request_selected_before_auto_does_not_consume_the_album_opening() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    audition_across_the_album_boundary(&mut e);
    let incoming = e.auto_successor().unwrap().id;
    let donation = e.entry(
        Origin::Donation(Donation {
            label: "D".into(),
            test: false,
        }),
        json!({"url":"https://test.invalid/donation"}),
        "viewer".into(),
    );
    let id = donation.id;
    e.orders.push_front(donation);
    assert!(e.skip_live());
    let choice = e.selection.take().unwrap();
    assert_eq!(choice.item.id, id);
    e.s["orders_first"] = json!(false);
    assert_eq!(e.auto_successor().unwrap().id, incoming);
    e.activate(choice, false);
    assert_eq!(e.current.as_ref().unwrap().id, id);
    assert_eq!(e.lookahead()[0].url(), "https://test.invalid/a");
    e.finish(true);
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().url(), "https://test.invalid/a");
}

#[test]
fn next_tracks_the_exact_prepared_occurrence_when_a_request_arrives_between_clicks() {
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        audition_across_the_album_boundary(&mut e);
        let id = e.auto_successor().unwrap().id;
        assert!(e.skip_live());
        assert_eq!(e.navigation_target(), Some(id));
        let order = e.entry(
            Origin::Order("o".into()),
            json!({"url":"https://test.invalid/viewer"}),
            "viewer".into(),
        );
        let viewer = order.id;
        e.orders.push_front(order);
        assert!(e.skip_live());
        let choice = e.selection.take().unwrap();
        assert_eq!(choice.item.id, viewer);
        if replace {
            let pid = e.lib.active.clone();
            let next = e.playlist_entry(&pid, 0).unwrap();
            assert_ne!(next.id, id);
            e.auto_mix.as_mut().unwrap().next = next;
        }
        e.activate(choice, false);
        assert_eq!(e.current.as_ref().unwrap().id, viewer);
        assert_eq!(
            e.lookahead()[0].url(),
            if replace {
                "https://test.invalid/a"
            } else {
                "https://test.invalid/b"
            }
        );
    }
}

#[test]
fn repeated_recording_at_eof_keeps_the_auto_row_ahead_of_new_manual_additions() {
    for pause in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        let rows = vec![
            json!({"url":"https://example.test/a","row_id":"a1"}),
            json!({"url":"https://example.test/a","row_id":"a2"}),
            json!({"url":"https://example.test/c","row_id":"c"}),
        ];
        e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows.clone());
        e.lib.apply_mix(&pid, rows, vec![0, 1, 2], None, false);
        e.take_next();
        let next = e.playlist_entry(&pid, 1).unwrap();
        e.auto_mix = Some(Box::new(AutoMix {
            next: next.clone(),
            ready: None,
            normalized: e.s["normalize"] == true,
            proxy: e.proxy.clone(),
        }));
        e.enqueue_manual(json!({"url":"https://example.test/manual"}));
        assert_eq!(e.lookahead()[0].id, next.id);
        e.paused = false;
        e.s["crossfade_seconds"] = 5.into();
        let forecast = e.active_transition(true);
        assert_eq!(forecast["ready"], false);
        assert_eq!(forecast["reason"], "repeat");
        if pause {
            let p = e.playback.clone();
            p.feed_stereo(44100);
            p.callback(441 * 97, false);
            e.draining = true;
            e.command(&json!({"cmd":"pause"}));
            p.callback(4410, false);
            assert!(p.pause_ready());
            e.park_playback();
        } else {
            assert!(e.finish_auto_lead(true));
        }
        assert_eq!(e.paused, pause);
        assert_eq!(e.current.as_ref().unwrap().id, next.id);
        assert_eq!(e.current.as_ref().unwrap().meta["row_id"], "a2");
        assert_eq!(e.position, 0.);
        assert_eq!(e.lookahead()[0].url(), "https://example.test/manual");
        assert_eq!(e.lookahead()[1].meta["row_id"], "c");
    }
}
