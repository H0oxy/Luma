//! Keep the audible entry and its device clocks alive until a manual selection has PCM.
use super::*;

// Retain the identity of the row traversed with Next, never its audio.
// Switching Mix off can release the decoder before a queued song starts.
#[derive(PartialEq)]
pub(super) struct PassedAuto {
    id: u64,
    pid: String,
    url: String,
    row: Value,
}

impl PassedAuto {
    fn capture(item: &Entry) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            id: item.id,
            pid: item.playlist_id()?.to_owned(),
            url: item.url().to_owned(),
            row: item.meta["row_id"].clone(),
        }))
    }

    fn position(&self, e: &Engine) -> Option<usize> {
        let (p, i) = e.lib.peek()?;
        // A replacement plan for the same recording has a different ID.
        let same = if p.smart_mix() {
            e.auto_row().is_some_and(|item| item.id == self.id)
        } else {
            e.auto_mix.is_none()
                && p.id == self.pid
                && p.tracks[i]["url"] == self.url
                && p.tracks[i]["row_id"] == self.row
        };
        same.then_some(i)
    }
}

#[derive(PartialEq)]
pub(super) enum Mode {
    Next { passed: Option<Arc<PassedAuto>> },
    Queue,
    // Preserve the click's retry policy if the album disappears before PCM.
    HeldQueue,
    History,
    // Stable across rapid Next clicks and a resumed sign-in challenge.
    Playlist { selected_at: u64 },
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
        let mode = if mode == Mode::Queue && self.deferred.contains(&item.id) {
            Mode::HeldQueue
        } else {
            mode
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
            self.requeue(0., Interruption::Previous);
        }
        for song in crossed.into_iter().rev() {
            self.queue_replay(song);
        }
        self.paused = false;
        self.select_entry(item, 0.);
    }

    // A sign-in prompt can outlive the last device callback. Both Next
    // and the dialog's Skip button must advance from that held choice.
    pub(super) fn selected_or_challenged(&self) -> Option<&Selection> {
        self.selection
            .as_ref()
            .or_else(|| self.youtube_prompt.as_ref()?.choice.as_ref())
    }

    // A click moves a private cursor. The playlist position, queue ownership
    // and redemption decisions change only when the chosen audio can start.
    pub(super) fn skip_live(&mut self) -> bool {
        if let Some(&Mode::Previous(depth)) = self.selection.as_ref().map(|s| &s.mode) {
            if depth == 1 {
                self.selection = None;
                self.wake();
            } else {
                self.select_previous(depth - 1);
            }
            return true;
        }
        let cursor = self.selected_or_challenged().filter(|s| {
            matches!(
                s.mode,
                Mode::Next { .. } | Mode::Queue | Mode::HeldQueue | Mode::Playlist { .. }
            ) && self.valid_choice(s)
        });
        let priority = self.immediate().is_some();
        // The new album is still private until its first frame. Repeated
        // Next clicks must continue that choice, even across a playlist switch.
        if !priority
            && let Some(s) = cursor
            && let Mode::Playlist { selected_at } = s.mode
            && let Origin::Playlist(pid) = &s.item.origin
            && let Some(i) = self.lib.find_row(pid, s.item.url(), &s.item.meta["row_id"])
        {
            let index = (i + 1) % self.lib.get(pid).unwrap().tracks.len();
            let pid = pid.clone();
            let Some(next) = self.playlist_entry(&pid, index) else {
                return false;
            };
            self.arm(Mode::Playlist { selected_at }, next);
            return true;
        }
        if !priority
            && let Some(s) = cursor.filter(|s| s.mode == Mode::HeldQueue)
            && self.deferred.contains(&s.item.id)
            && let Some(next) = self
                .orders
                .iter()
                .skip_while(|e| e.id != s.item.id)
                .nth(1)
                .cloned()
        {
            self.arm(Mode::Queue, next);
            return true;
        }
        let previous = cursor.map(|s| &s.item);
        let pair = self.auto_successor();
        // An arriving viewer can mask the pair between clicks or while the
        // decoder opens. Preserve the actual occurrence the user traversed.
        let passed = cursor
            .and_then(|choice| match &choice.mode {
                Mode::Next { passed } => passed.as_ref(),
                _ => None,
            })
            .filter(|step| step.position(self).is_some())
            .cloned()
            .or_else(|| pair.and_then(PassedAuto::capture));
        let auto_id = passed.as_ref().map(|step| step.id);
        let mode = Mode::Next { passed };
        if previous.is_none()
            && let Some(incoming) = pair
        {
            self.arm(mode, incoming.clone());
            return true;
        }
        let (first, queued) = {
            let mut queue = self.scheduled().filter(|e| !priority || e.is_request());
            let first = queue.clone().next();
            let queued = match previous {
                Some(item) if auto_id == Some(item.id) => first,
                Some(item) if matches!(item.origin, Origin::Playlist(_)) && !priority => None,
                Some(item) if queue.any(|e| e.id == item.id) => queue.next(),
                _ => first,
            };
            (first, queued)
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
                .map_or_else(
                    || (i + usize::from(auto_id.is_some())) % pl.tracks.len(),
                    |at| (at + 1) % pl.tracks.len(),
                );
            let pid = pl.id.clone();
            self.predict_song(&pid, index)
        } else {
            None
        };
        let Some(item) = next else { return false };
        self.arm(mode, item);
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
                    && (!matches!(choice.mode, Mode::Next { .. }) || *pid == self.lib.active)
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
            if choice.mode == Mode::HeldQueue {
                // A failed attempt to resume a held queue must leave it intact.
                // Forget any stale stream so another explicit click can retry.
                if let Some(item) = self.orders.iter_mut().find(|e| e.id == choice.item.id) {
                    item.ready = Arc::default();
                }
            } else if matches!(choice.mode, Mode::Queue | Mode::Next { .. }) {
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
            Mode::Next { passed } => {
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
                    if let Some(step) = passed
                        && let Some(index) = step.position(self)
                    {
                        self.lib.set_pos(&step.pid, index + 1);
                    }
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
            Mode::Queue | Mode::HeldQueue => {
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
            Mode::Playlist { selected_at } => {
                if ended {
                    self.finish_current(true);
                }
                self.play_playlist_entry(item, selected_at);
            }
            Mode::Previous(depth) => self.commit_previous(depth, item, ended),
            Mode::Restart => self.interrupt(0.),
        }
    }
}
