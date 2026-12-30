//! Conservative retry cursor for a failed local WASAPI endpoint.
use super::*;

#[derive(Default)]
pub(super) struct EndpointClock {
    initial: Option<(usize, Duration)>,
    last: Option<(OutputStreamTimestamp, usize)>,
}

impl EndpointClock {
    // Belongs to the stream, including its initial silence and idle blocks.
    // CPAL starts its WASAPI frame counter at zero. The first writable
    // block measures the empty buffer and its lead is still fixed latency.
    pub(super) fn observe(&mut self, time: OutputStreamTimestamp, frames: usize) {
        if let Some((previous, _)) = self.last {
            if time.callback <= previous.callback || time.playback < previous.playback {
                self.initial = None;
            }
        } else {
            self.initial = time
                .playback
                .checked_duration_since(time.callback)
                .map(|d| (frames, d));
        }
        self.last = Some((time, frames));
    }

    pub(super) fn retry(&self, b: &Buffers, elapsed: Duration) -> Option<u64> {
        if b.broadcast_stream
            || b.stream_required
            || b.parked
            || b.transport.pausing()
            || b.underrun.events != 0
            || b.fade.is_some()
            || b.planned_exit.is_some()
        {
            return None;
        }
        let (capacity, fixed) = self.initial?;
        let (stamp, block) = self.last?;
        // Before the stream has built a queue, the device clock can
        // still be stationary for longer than a nominal device period.
        if stamp.playback.checked_duration_since(stamp.callback)? <= fixed {
            return None;
        }
        let end = b.pending[0]?;
        let lead = end.checked_duration_since(stamp.callback)?;
        if capacity > RATE / 4 || block > capacity || lead > Duration::from_millis(250) {
            return None;
        }
        let frames = |d: Duration| (d.as_secs_f64() * RATE as f64).round() as usize;
        let source = frames(end.checked_duration_since(stamp.playback)?);
        if source == 0 || source > block {
            return None;
        }
        // A live hardware clock can trail the position frozen by Stop.
        // Never replay more than the endpoint could still hold. Discount
        // padding and time spent waiting for the failure notification.
        let pending = frames(lead.checked_sub(fixed)?.checked_sub(elapsed)?);
        let bound = (capacity - (block - source)).checked_sub(frames(elapsed))?;
        let queued = pending.min(bound);
        (queued > 0).then(|| b.frames.saturating_sub(queued as u64))
    }
}

#[cfg(test)]
mod tests;
