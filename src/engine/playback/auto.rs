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
    pub(crate) fn pause_for_auto(&mut self) -> u64 {
        self.paused = true;
        let (played, fade) = self.playback.park();
        self.interrupt(self.position + played);
        self.playback.resume_fade(fade);
        self.generation
    }

    pub(crate) fn play_transition(
        &mut self,
        generation: u64,
        pid: &str,
        index: usize,
        sources: [AutoSource; 2],
        plan: Plan,
    ) -> Option<u64> {
        if self.generation != generation || !self.paused {
            return None;
        }
        let count = self.lib.get(pid)?.tracks.len();
        let mut a = self.playlist_entry(pid, index)?;
        let mut b = self.playlist_entry(pid, (index + 1) % count)?;
        let [left, right] = sources;
        let start = left.start(&mut a, &self.s)?;
        let incoming = right.start(&mut b, &self.s)?;
        let id = a.id;
        self.play_playlist_entry(a);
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
        let mix = self.auto_mix.as_ref()?;
        if mix.normalized != (self.s["normalize"] == true) || mix.proxy != self.proxy {
            return None;
        }
        let next = &mix.next;
        let Origin::Playlist(pid) = &next.origin else {
            return None;
        };
        let (p, i) = self.lib.peek()?;
        (p.id == *pid
            && p.smart_mix()
            && next.matches_row(&p.tracks[i])
            && self.priority_request().is_none())
        .then_some(next)
    }

    pub(super) fn auto_plan(&self, next: &Entry) -> Option<&Plan> {
        let mix = self.auto_mix.as_ref()?;
        if next.id != mix.next.id {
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
fn removing_one_copy_cancels_the_explicit_join_to_that_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let pid = e.lib.active.clone();
    let rows = vec![
        json!({"url":"https://example.test/a"}),
        json!({"url":"https://example.test/b","row_id":"b1"}),
        json!({"url":"https://example.test/b","row_id":"b2"}),
    ];
    e.lib.import_list(&pid).unwrap().tracks = Arc::new(rows.clone());
    e.lib.apply_mix(&pid, rows, vec![0, 1, 2], "", false);
    e.take_next();
    let next = e.playlist_entry(&pid, 1).unwrap();
    e.auto_mix = Some(Box::new(AutoMix {
        next: next.clone(),
        ready: None,
        normalized: e.s["normalize"] == true,
        proxy: e.proxy.clone(),
    }));
    assert!(e.auto_successor().is_some());
    e.lib.remove_row(&pid, next.url(), &next.meta["row_id"]);
    assert!(e.auto_successor().is_none());
    e.take_next();
    assert_eq!(e.current.as_ref().unwrap().meta["row_id"], "b2");
    assert_eq!(e.lib.peek().unwrap().1, 0);
}
