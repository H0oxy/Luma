//! Immediate handoffs for manual navigation and priority requests.
use super::*;

pub(crate) enum Switch {
    Priority,
    Manual { allow_stream: bool },
}

#[derive(Clone, Copy, Default)]
pub(in crate::audio) struct Edges {
    offset: u64,
    attack: u64,
    release: u64,
    end: u64,
    interrupted: Option<[i16; 2]>,
}

impl Edges {
    pub(super) fn outgoing(self, mut frame: [i16; 2], at: u64) -> [i16; 2] {
        // Join from the last delivered stereo value, never from another
        // track's queued samples. Apply the existing edge envelope once.
        const JOIN: u64 = RATE as u64 / 200;
        if at < JOIN
            && let Some(last) = self.interrupted
        {
            let t = at as f32 / JOIN as f32;
            let w = t * t * (3. - 2. * t);
            frame = std::array::from_fn(|ch| {
                let a = f32::from(last[ch]);
                (a + w * (f32::from(frame[ch]) - a)).round() as i16
            });
        }
        self.apply(frame, at)
    }

    pub(super) fn release_started(self, frames: u64) -> bool {
        self.release > self.end.saturating_sub(frames + self.offset)
    }

    pub(super) fn clear_release(&mut self) {
        self.release = 0;
    }

    pub(super) fn advanced(mut self, frames: u64) -> Self {
        self.offset += frames;
        self
    }

    pub(in crate::audio) fn apply(self, frame: [i16; 2], at: u64) -> [i16; 2] {
        let at = at + self.offset;
        let left = self.end.saturating_sub(at + 1);
        let t = if at < self.attack {
            at as f32 / self.attack as f32
        } else if left < self.release {
            left as f32 / self.release as f32
        } else {
            return frame;
        };
        scale(frame, t * t * (3. - 2. * t))
    }
}

fn frames(ms: u64) -> u64 {
    ms.min(5000) * RATE as u64 / 1000
}

impl Playback {
    #[cfg(test)]
    pub(crate) fn has_attack(&self) -> bool {
        self.buffers.lock().edges.attack > 0
    }

    #[cfg(test)]
    pub(crate) fn recent_peaks(&self) -> [u16; 2] {
        let b = self.buffers.lock();
        std::array::from_fn(|ch| {
            b.tail
                .iter()
                .map(|f| f[ch].unsigned_abs())
                .max()
                .unwrap_or(0)
        })
    }

    // A priority request can interrupt a personal track before its natural
    // end. Transfer queued frames only after the new decoder is ready.
    pub(crate) fn priority_fade(
        &self,
        ms: u64,
        duration: f64,
        incoming: Option<&LiveGain>,
    ) -> Option<Fade> {
        self.switch_fade(ms, duration, incoming, Switch::Priority, None)
    }

    pub(crate) fn switch_fade(
        &self,
        ms: u64,
        duration: f64,
        incoming: Option<&LiveGain>,
        switch: Switch,
        smart_head: Option<&[u8]>,
    ) -> Option<Fade> {
        if ms == 0 || !self.live() {
            return None;
        }
        let mut b = self.buffers.lock();
        if b.stream_required && !matches!(switch, Switch::Manual { allow_stream: true })
            || b.failure.is_some()
            || b.warning.is_some()
            || b.live_gain
                .as_ref()
                .zip(incoming)
                .is_some_and(|(a, b)| Arc::ptr_eq(&a.0, &b.0))
        {
            return None;
        }
        let mut count = (b.pcm.len() / FRAME).min(frames(ms) as usize);
        if duration > 0. {
            count = count.min((duration * RATE as f64 / 3.) as usize);
        }
        let mixing = b.fade.as_ref().is_some_and(|f| !f.done());
        let carry_mix = mixing && matches!(switch, Switch::Priority);
        if carry_mix {
            count = count.min(RATE * 15 / 100);
        }
        let mut plan = Plan::plain(count)?;
        // For an immediate smart switch, use a small bounded level sample
        // from the already decoded buffers instead of a second full DSP pass.
        if !mixing
            && b.live_gain.is_none()
            && incoming.is_none()
            && let Some(head) = smart_head
        {
            let available = count.min(head.len() / FRAME);
            if available >= RATE / 2 {
                let step = (available / 1024).max(1);
                let mut power = [0f32; 2];
                let mut n = 0;
                for i in (0..available).step_by(step) {
                    for channel in [0, 2] {
                        let j = i * FRAME + channel;
                        power[0] += f32::from(i16::from_le_bytes([b.pcm[j], b.pcm[j + 1]])).powi(2);
                        power[1] += f32::from(i16::from_le_bytes([head[j], head[j + 1]])).powi(2);
                        n += 1;
                    }
                }
                ending::balance_levels(
                    &mut plan,
                    (power[0] / n as f32).sqrt(),
                    (power[1] / n as f32).sqrt(),
                );
            }
        }
        // Preserve an already audible release for continuity, but never
        // carry a merely armed fallback into a successful immediate blend.
        if !b.edges.release_started(b.frames) {
            b.edges.clear_release();
        }
        let mut pcm = std::mem::take(&mut b.pcm);
        pcm.truncate(count * FRAME);
        let mut gain = b.live_gain.take();
        let mut edges = b.edges.advanced(b.frames);
        // Freeze at most 150 ms of the actual mix. Do this before ducking
        // and volume, with no third decoder or nested mixer in the callback.
        if carry_mix {
            let live = gain.take();
            let mut level = live.as_ref().map(|g| g.0.lock());
            let mut blend = b.fade.as_mut().unwrap().block();
            for frame in pcm.make_contiguous().as_chunks_mut::<FRAME>().0 {
                let raw = [
                    i16::from_le_bytes([frame[0], frame[1]]),
                    i16::from_le_bytes([frame[2], frame[3]]),
                ];
                let input = level.as_mut().map_or(raw, |l| l.apply(raw));
                let [left, right] = blend(input);
                frame[..2].copy_from_slice(&left.to_le_bytes());
                frame[2..].copy_from_slice(&right.to_le_bytes());
            }
        } else if mixing {
            edges.interrupted = if b.padded {
                Some([0; 2])
            } else {
                b.tail.back().copied()
            };
            b.fade = None;
        }
        Some(Fade {
            pcm,
            gain,
            edges,
            index: 0,
            advance: 0,
            frames: count,
            recovery: 0,
            curve: plan.curve,
            sweep: None,
            processing: Default::default(),
            low: [[0.; 2]; 2],
            limit: 1.,
        })
    }

    pub(crate) fn start_priority(&self, fade: Option<Fade>) {
        self.buffers.lock().fade = fade;
    }

    pub(crate) fn soften_start(&self, ms: u64, duration: f64) {
        let attack = frames(ms) / 2;
        self.buffers.lock().edges.attack = if duration > 0. {
            attack.min((duration * RATE as f64 / 3.) as u64)
        } else {
            attack
        };
    }

    pub(crate) fn entry_fade_seconds(&self) -> f64 {
        let b = self.buffers.lock();
        b.fade.as_ref().map_or(b.edges.attack, |f| f.frames as u64) as f64 / RATE as f64
    }

    // Read the mixer's actual envelope clock, not the catalogue time or
    // an estimated overlap. Seconds include the late-join catch-up.
    pub(crate) fn mix_clock(&self) -> Option<(f64, f64, f64)> {
        let b = self.buffers.lock();
        let f = b.fade.as_ref()?;
        if f.index >= f.frames || f.frames < 2 {
            return None;
        }
        let seconds = |n: usize| n as f64 / RATE as f64;
        Some((
            seconds(f.index),
            seconds(f.frames + f.advance - 1),
            seconds(f.advance),
        ))
    }

    pub(crate) fn transition_status(&self) -> (Option<(f64, f64, f64)>, bool, bool, bool) {
        let b = self.buffers.lock();
        let exit = b.planned_exit.or_else(|| {
            (b.edges.release > 0).then(|| {
                let end = b.edges.end.saturating_sub(b.edges.offset);
                (
                    end.saturating_sub(b.edges.release) as f64 / RATE as f64,
                    end as f64 / RATE as f64,
                    0.,
                )
            })
        });
        let releasing =
            b.edges.release_started(b.frames) && b.frames + b.edges.offset < b.edges.end;
        let blending = b.fade.as_ref().is_some_and(|f| f.index < f.frames)
            || b.frames + b.edges.offset < b.edges.attack
            || releasing;
        (exit, blending, b.planned_exit.is_some(), releasing)
    }

    #[cfg(test)]
    pub(crate) fn mock_planned_exit(&self, range: (f64, f64, f64)) {
        self.buffers.lock().planned_exit = Some(range);
    }

    #[cfg(test)]
    pub(crate) fn mock_planned_graph(&self, range: (f64, f64, f64)) {
        let mut b = self.buffers.lock();
        b.planned_exit = Some(range);
        b.planned_graph = Some(Plan::plain(5 * RATE).unwrap().transition_graph());
    }

    #[cfg(test)]
    pub(crate) fn mock_mix_clock(&self, seconds: f64, duration: f64, late: f64) {
        let frames = (duration * RATE as f64) as usize;
        let advance = (late * RATE as f64) as usize;
        let mut b = self.buffers.lock();
        b.fade = Some(Fade {
            pcm: VecDeque::new(),
            gain: None,
            edges: Default::default(),
            index: (seconds * RATE as f64) as usize,
            advance,
            frames,
            recovery: 0,
            curve: Plan::plain(frames + advance).unwrap().curve,
            sweep: None,
            processing: Default::default(),
            low: [[0.; 2]; 2],
            limit: 1.,
        });
    }

    // The next join cannot consume the end of the incoming fade or its
    // gain recovery. Segment starts at the seek, including after a pause.
    pub(crate) fn free_tail(&self, segment: f64) -> f64 {
        let b = self.buffers.lock();
        let Some(f) = b.fade.as_ref().filter(|f| !f.done()) else {
            return f64::INFINITY;
        };
        let occupied = b.frames + (f.frames + f.recovery - f.index) as u64;
        (segment - occupied as f64 / RATE as f64).max(0.)
    }

    pub(crate) fn has_release(&self) -> bool {
        self.buffers.lock().edges.release > 0
    }

    // A cold decoder can take the entire tail to open. Arm a normal release
    // first. Never jump back to full volume once the audience has heard it.
    pub(crate) fn can_overlap(&self) -> bool {
        let mut b = self.buffers.lock();
        if b.edges.release_started(b.frames) {
            return false;
        }
        b.edges.release = 0;
        true
    }

    pub(crate) fn soften_end(&self, ms: u64) {
        let mut b = self.buffers.lock();
        // Do not layer a fallback release over a planned exit, or change
        // the slope once the old release has become audible.
        if b.planned_exit.is_some() || b.edges.release_started(b.frames) {
            return;
        }
        if ms == 0 {
            b.edges.clear_release();
            return;
        }
        let pending = (b.pcm.len() / FRAME) as u64;
        let occupied = b.fade.as_ref().map_or(0, |f| {
            (f.frames + f.recovery).saturating_sub(f.index) as u64
        });
        let at = b.frames + b.edges.offset;
        let end = at + pending;
        // Preserve the middle of short clips.
        b.edges.attack = b.edges.attack.min(end / 3);
        b.edges.release = (frames(ms) / 2)
            .min(pending.saturating_sub(occupied))
            .min(end / 3);
        b.edges.end = end;
    }
}
