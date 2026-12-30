//! Play/Pause applies once to the complete mix, before the independent outputs.
use super::{Buffers, Duration, FRAME, Playback, RATE, VecDeque, scale, time};

const RAMP: usize = RATE / 10;
// Allow the 100 ms tail and the mirror's 250 ms queue to drain. A stopped
// device or a missing Bridge acknowledgement must not trap the player here.
const TIMEOUT: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests;

struct Release {
    start: usize,
    length: usize,
    left: usize,
    deadline: time::Instant,
}

pub(super) struct Transport {
    phase: usize,
    release: Option<Release>,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            phase: RAMP,
            release: None,
        }
    }
}

impl Transport {
    // Keep an unfinished Play ramp across a source change. A replacement
    // during Pause must never inherit the old command or its deadline.
    pub(super) fn successor(&self) -> Self {
        Self {
            phase: if self.pausing() { 0 } else { self.phase },
            release: None,
        }
    }

    pub(super) fn pausing(&self) -> bool {
        self.release.is_some()
    }

    pub(super) fn starting(&self) -> bool {
        self.phase == 0 && !self.pausing()
    }

    pub(super) fn limit(&self, n: usize) -> usize {
        self.release.as_ref().map_or(n, |r| n.min(r.left))
    }

    pub(super) fn apply(&mut self, frame: [i16; 2]) -> [i16; 2] {
        if let Some(r) = &mut self.release {
            r.left -= 1;
            self.phase = r.start * r.left / r.length;
        } else if self.phase < RAMP {
            self.phase += 1;
        } else {
            return frame;
        }
        let t = self.phase as f32 / RAMP as f32;
        scale(frame, t * t * (3. - 2. * t))
    }
}

impl Buffers {
    pub(super) fn recent_output(&self) -> bool {
        self.last_frame
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
    }

    pub(super) fn stream_drained(&self) -> bool {
        if self.bridge.is_some() {
            self.stream_position == self.frames
        } else {
            self.mirror
                .as_ref()
                .map_or(!self.stream_required, VecDeque::is_empty)
        }
    }

    fn pause_deadline(&self) -> Option<time::Instant> {
        let r = self.transport.release.as_ref()?;
        (r.left > 0 || !self.stream_drained()).then_some(r.deadline)
    }
}

impl Playback {
    // The device can still call back until the old stream is dropped.
    // Close both cursors under the render lock before reading either one.
    pub(crate) fn stop_output(&self) {
        self.buffers.lock().parked = true;
    }

    pub(crate) fn at_end(&self) -> bool {
        let b = self.buffers.lock();
        b.frames > 0 && b.pcm.is_empty() && (!b.stream_required || b.stream_position == b.frames)
    }

    pub(crate) fn begin_pause(&self) -> bool {
        let mut b = self.buffers.lock();
        let start = b.transport.phase;
        // Even a quiet first block gets the full reversal window. Only a
        // short source buffer can shorten it, never silence from padding.
        let length = if start == 0 {
            0
        } else {
            RAMP.min(b.pcm.len() / FRAME)
        };
        // The last primary block may still be in the mirror or OBS. In
        // that case hold the cursor for the acknowledgement only.
        if !b.recent_output() || (length == 0 && b.stream_drained()) {
            return false;
        }
        b.transport.release = Some(Release {
            start,
            length,
            left: length,
            deadline: time::Instant::now() + TIMEOUT,
        });
        true
    }

    pub(crate) fn reverse_pause(&self) -> bool {
        self.buffers.lock().transport.release.take().is_some()
    }

    pub(crate) fn fade_in(&self) {
        self.buffers.lock().transport.phase = 0;
    }

    pub(crate) fn starting(&self) -> bool {
        self.buffers.lock().transport.starting()
    }

    pub(crate) fn pausing(&self) -> bool {
        self.buffers.lock().transport.pausing()
    }

    pub(crate) fn pause_ready(&self) -> bool {
        self.buffers
            .lock()
            .pause_deadline()
            .is_none_or(|end| time::Instant::now() >= end)
    }

    pub(crate) async fn wait_for_pause(&self) {
        loop {
            let Some(end) = self.buffers.lock().pause_deadline() else {
                return;
            };
            if time::timeout_at(end, self.consumed.notified())
                .await
                .is_err()
            {
                return;
            }
        }
    }
}
