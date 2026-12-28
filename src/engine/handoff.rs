//! Keep the audible entry and its device clocks alive until a manual selection has PCM.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Next,
    Queue,
    History,
    Playlist,
    Previous(usize),
    Restart,
}

pub(super) struct Selection {
    pub token: u64,
    pub item: Entry,
    pub mode: Mode,
}

impl Engine {
    pub(super) fn target(&self) -> Option<u64> {
        self.selection
            .as_ref()
            .map(|s| s.token)
            .or_else(|| self.immediate().map(|e| e.id))
    }

    pub fn navigation_target(&self) -> Option<u64> {
        self.selection
            .as_ref()
            .map(|s| s.item.id)
            .or_else(|| self.current.as_ref().map(|e| e.id))
    }

    pub(super) fn arm(&mut self, mode: Mode, item: Entry) {
        self.youtube_prompt = None;
        // The commit policy may change from automatic to manual while the
        // same request is opening. Keep polling its existing preparation.
        let token = if let Some(s) = &self.selection
            && s.item.id == item.id
            && s.item.resume_at == item.resume_at
            && s.item.gain == item.gain
        {
            s.token
        } else if self.immediate().is_some_and(|head| head.id == item.id) {
            item.id
        } else {
            self.id()
        };
        self.selection = Some(Selection { token, item, mode });
        self.wake();
    }

    // History owns no redemption. Reuse the resolved audio but never the
    // payment, playback clock or entry ID of an earlier play.
    fn replay(&mut self, item: Entry) -> Entry {
        let playlist = match item.origin {
            Origin::Playlist(pid) => Some(pid),
            Origin::Replay(pid) => pid,
            _ => None,
        };
        let mut replay = self.entry(Origin::Replay(playlist), item.meta, item.user);
        replay.ready = item.ready;
        replay.alternative = item.alternative;
        replay.search = item.search;
        replay
    }

    pub(super) fn queue_replay(&mut self, item: Entry) {
        let replay = self.replay(item);
        self.orders.insert(self.personal_start(), replay);
    }

    pub(super) fn select_previous(&mut self, depth: usize) {
        let Some(index) = self.previous.len().checked_sub(depth) else {
            return;
        };
        let item = self.replay(self.previous[index].clone());
        if self.playback.live() || self.selection.is_some() {
            self.arm(Mode::Previous(depth), item);
        } else {
            self.commit_previous(depth, item, false);
        }
    }

    fn commit_previous(&mut self, depth: usize, item: Entry, ended: bool) {
        let mut crossed = self.previous.split_off(self.previous.len() - depth);
        crossed.pop_front(); // The selected song becomes current.
        if ended {
            self.finish_current(true);
            if let Some(last) = self.previous.pop_back() {
                self.queue_replay(last);
            }
        } else {
            self.requeue(0., true);
        }
        for song in crossed.into_iter().rev() {
            self.queue_replay(song);
        }
        self.paused = false;
        self.select_entry(item, 0.);
    }

    // A click moves a private cursor. The playlist position, queue ownership
    // and redemption decisions change only when the chosen audio can start.
    pub(super) fn skip_live(&mut self) -> bool {
        if let Some(Mode::Previous(depth)) = self.selection.as_ref().map(|s| s.mode) {
            if depth == 1 {
                self.selection = None;
                self.wake();
            } else {
                self.select_previous(depth - 1);
            }
            return true;
        }
        let cursor = self
            .selection
            .as_ref()
            .or_else(|| self.youtube_prompt.as_ref()?.choice.as_ref())
            .filter(|s| {
                matches!(s.mode, Mode::Next | Mode::Queue | Mode::Playlist) && self.valid_choice(s)
            });
        let priority = self.immediate().is_some();
        let previous = cursor.map(|s| &s.item);
        let mut queue = self.orders.iter().filter(|e| !priority || e.is_request());
        let first = queue.clone().next();
        let queued = match previous {
            Some(item) if matches!(item.origin, Origin::Playlist(_)) && !priority => None,
            Some(item) if queue.any(|e| e.id == item.id) => queue.next(),
            _ => first,
        };
        // At the end of the queue, allow browsing the playlist as well.
        // A priority request would interrupt that playlist immediately.
        let stay = self.s["orders_first"] == true && self.orders.iter().any(Entry::is_request)
            || self.lib.peek().is_none();
        let next = if let Some(item) = queued.or_else(|| first.filter(|_| stay)) {
            if previous.is_some_and(|p| p.id == item.id) {
                return true;
            }
            Some(item.clone())
        } else if let Some((pl, i)) = self.lib.peek() {
            let index = previous
                .and_then(|item| match &item.origin {
                    Origin::Playlist(pid) if pid == &pl.id => {
                        self.lib.find_row(pid, item.url(), &item.meta["row_id"])
                    }
                    _ => None,
                })
                .map_or(i, |at| (at + 1) % pl.tracks.len());
            let pid = pl.id.clone();
            self.predict_song(&pid, index)
        } else {
            None
        };
        let Some(item) = next else { return false };
        self.arm(Mode::Next, item);
        true
    }

    pub(super) fn pending_view(&self) -> Option<Value> {
        let item = if let Some(choice) = &self.selection {
            if !self.valid_choice(choice) {
                return None;
            }
            &choice.item
        } else {
            self.immediate()?
        };
        let mut view = item.view();
        if let Origin::Playlist(pid) = &item.origin {
            view["playlist_id"] = json!(pid);
            if let Some(id) = item.meta.get("row_id") {
                view["row_id"] = id.clone();
            }
            view["url"] = json!(item.url());
        }
        Some(view)
    }

    fn discard_choice(&mut self, item: &Entry, reason: &str) {
        if let Origin::Playlist(pid) = &item.origin {
            if let Some(i) = self.lib.find_row(pid, item.url(), &item.meta["row_id"]) {
                self.lib.set_pos(pid, i + 1);
            }
            self.clear_resume(item);
        } else if let Some(queued) = self.remove_queued(item.id) {
            self.answer(&queued, false, reason);
        }
    }

    fn clear_resume(&mut self, item: &Entry) {
        self.resume.take_if(|(e, _)| e.id == item.id);
        self.earlier.remove(crate::store::row_key(&item.meta));
    }

    pub(super) fn valid_choice(&self, choice: &Selection) -> bool {
        if let Mode::Previous(depth) = choice.mode {
            return depth > 0 && depth <= self.previous.len();
        }
        match &choice.item.origin {
            // A history selection is prepared directly, without enqueuing a copy.
            Origin::Manual if choice.mode == Mode::History => true,
            Origin::Playlist(pid) if choice.mode != Mode::Restart => {
                self.lib
                    .find_row(pid, choice.item.url(), &choice.item.meta["row_id"])
                    .is_some()
                    && (choice.mode != Mode::Next || *pid == self.lib.active)
            }
            Origin::Order(_)
            | Origin::Donation(_)
            | Origin::Manual
            | Origin::Test
            | Origin::Replay(_)
                if choice.mode != Mode::Restart =>
            {
                self.orders.iter().any(|e| e.id == choice.item.id)
            }
            _ => true,
        }
    }

    pub(super) fn fail_choice(&mut self, reason: &str) {
        let choice = self.selection.take().unwrap();
        if self.valid_choice(&choice) {
            if matches!(choice.mode, Mode::Queue | Mode::Next) {
                self.discard_choice(&choice.item, reason);
            }
            if !matches!(choice.item.origin, Origin::Order(_) | Origin::Donation(_))
                || choice.mode == Mode::Restart
            {
                self.notice(crate::tr!(
                    "Не играет «{}»: {reason}",
                    "Cannot play “{}”: {reason}",
                    string(&choice.item.meta, "title")
                ));
            }
        }
        self.wake();
    }

    // Re-read the queued entry at commit time to keep Twitch's latest fulfillment state.
    pub(super) fn activate(&mut self, choice: Selection, ended: bool) {
        let mut item = choice.item;
        match choice.mode {
            Mode::Next => {
                // Rapid Next may cross several replay entries. Commit them
                // only now. Never consume a waiting viewer or manual request.
                let crossed = self
                    .orders
                    .iter()
                    .take_while(|entry| {
                        entry.id != item.id && matches!(entry.origin, Origin::Replay(_))
                    })
                    .count();
                if matches!(item.origin, Origin::Playlist(_)) {
                    self.clear_resume(&item);
                } else {
                    item = self.remove_queued(item.id).unwrap();
                }
                self.finish_current(ended);
                for _ in 0..crossed {
                    let replay = self.orders.pop_front().unwrap();
                    self.remember_previous(replay);
                }
                let at = item.resume_at;
                self.select_entry(item, at);
            }
            Mode::Queue => {
                if ended {
                    self.finish_current(true);
                }
                self.play_now(item.id);
            }
            Mode::History => {
                if ended {
                    self.finish_current(true);
                }
                self.play_selected(item);
            }
            Mode::Playlist => {
                if ended {
                    self.finish_current(true);
                }
                self.play_playlist_entry(item);
            }
            Mode::Previous(depth) => self.commit_previous(depth, item, ended),
            Mode::Restart => self.interrupt(0.),
        }
    }
}
