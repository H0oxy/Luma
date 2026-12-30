//! The next song takes over at the first mixed frame. Keep the existing
//! hardware callbacks and the outgoing PCM, but start fresh source clocks.
use super::*;
use serde_json::Value;

mod analysis;
mod blend;
mod dynamics;
mod effects;
mod ending;
pub(crate) use ending::{CueHints, estimate_ending};
#[cfg(test)]
mod generalization;
mod interval;
pub(crate) use interval::render_cached_pair;
#[cfg(test)]
mod musical;
mod prepared;
pub(crate) use prepared::{PairInputs, PreparedPair};
mod preview_pair;
mod reference;
#[cfg(test)]
pub(crate) use preview_pair::render_preview;
pub(crate) use preview_pair::{CueIndex, render_preview_with_cues};
pub(crate) use reference::Reference;
#[cfg(test)]
mod render_pair;
mod strategy;
mod stretch;
mod switching;
pub(crate) use analysis::{Plan, bpm, preview};
pub(super) use switching::Edges;
pub(crate) use switching::Switch;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timing;

pub(crate) const MAX_SECONDS: u32 = 12;
pub(crate) const MUSICAL_MAX_SECONDS: u32 = 18;

#[derive(Clone)]
pub(crate) struct TransitionGraph {
    pub(crate) revision: u64,
    pub(crate) report: Arc<Value>,
}

impl TransitionGraph {
    pub(super) fn next_revision() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
}

impl Plan {
    #[cfg(test)]
    pub(crate) fn tonal_evidence(&self, tail: &[u8], head: &[u8]) -> (Option<f32>, Option<f32>) {
        (
            analysis::dj::cue_harmony(self, tail, head),
            analysis::dj::phrase_context(self, tail, head),
        )
    }

    pub(crate) fn graph_report(&self) -> Value {
        let mut report = Value::Object(
            self.info
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(key, _)| key.as_str() != "waveform")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        );
        report["seconds"] = (self.frames as f64 / RATE as f64).into();
        if report["envelope"].is_null() {
            // Plain transitions already have a gain curve, even without
            // waveform/BPM analysis. Draw that curve without scanning PCM.
            report["envelope"] = blend::envelope(&self.curve, self.sweep.as_ref());
        }
        report
    }

    pub(crate) fn transition_graph(&self) -> TransitionGraph {
        TransitionGraph {
            revision: TransitionGraph::next_revision(),
            report: Arc::new(self.graph_report()),
        }
    }
}
pub(crate) const TAIL_SECONDS: f64 = 28.;
pub(crate) const HEAD_SECONDS: f64 = 20.;

pub(crate) fn head_bytes(seconds: f64) -> usize {
    ((seconds.min(TAIL_SECONDS) + 1.) * RATE as f64) as usize * FRAME
}

pub(crate) struct FadeContext {
    pub(crate) source_duration: f64,
    pub(crate) max_target_seconds: f64,
    pub(crate) inputs: Option<PairInputs>,
    pub(crate) prepared: Option<Arc<PreparedPair>>,
}

pub(crate) struct Parked {
    fade: Option<Fade>,
    edges: Edges,
}

// The drain future can be cancelled by a queue edit, seek or pause.
struct ExitMarker(Playback);
impl Drop for ExitMarker {
    fn drop(&mut self) {
        let mut b = self.0.buffers.lock();
        b.planned_exit = None;
        b.planned_graph = None;
        b.planned_pair = None;
    }
}

impl Playback {
    pub(crate) fn decoded(&self) -> f64 {
        let b = self.buffers.lock();
        (b.frames + (b.pcm.len() / FRAME) as u64) as f64 / RATE as f64
    }

    // Pause stops FFmpeg. Keep the mix and the independent volume ramps.
    // The incoming source reopens at the same frame through the normal seek.
    pub(crate) fn park(&self) -> (f64, Parked) {
        let mut b = self.buffers.lock();
        b.parked = true;
        let frames = if b.stream_required {
            b.stream_position
        } else {
            b.frames
        };
        let fade = b.fade.take_if(|f| !f.done());
        let edges = b.edges.advanced(frames);
        b.pcm.clear();
        (frames as f64 / RATE as f64, Parked { fade, edges })
    }

    pub(crate) fn resume_fade(&self, parked: Parked) {
        let mut b = self.buffers.lock();
        b.fade = parked.fade;
        b.edges = parked.edges;
    }

    #[cfg(test)]
    pub(crate) fn crossfade_active(&self) -> bool {
        self.buffers.lock().fade.as_ref().is_some_and(|f| !f.done())
    }

    #[cfg(test)]
    pub(crate) fn reserved_bytes(&self) -> usize {
        self.buffers.lock().limit
    }

    pub(crate) fn reserve_tail(&self, seconds: f64) {
        let mut b = self.buffers.lock();
        // A cached recording can have up to 48 seconds of runout in
        // addition to the overlap and the standby decoder's head start.
        b.limit = CAPACITY.max(((seconds.min(66.) + 1.) * RATE as f64) as usize * FRAME);
        let extra = b.limit.saturating_sub(b.pcm.len());
        b.pcm.reserve_exact(extra);
    }

    async fn planning_slot(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.planner
            .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1)))
            .clone()
            .acquire_owned()
            .await
            .expect("the engine's live planner is never closed")
    }

    // At decoder EOF the device can still consume the front of the queue.
    // Keep the gain and first frame from one instant, then address the
    // remaining bytes relative to the fixed end, even across a ring wrap.
    fn snapshot_tail(
        &self,
        mut yield_device: impl FnMut(),
    ) -> Option<(Vec<u8>, usize, Option<normalize::Level>)> {
        let capacity = self.buffers.lock().pcm.len();
        let mut tail = Vec::with_capacity(capacity);
        let mut b = self.buffers.lock();
        let len = b.pcm.len();
        if len > capacity {
            return None;
        }
        let end = b.frames as usize + len / FRAME;
        let level = b.live_gain.as_ref().map(|g| g.0.lock().clone());
        loop {
            // Abandon an invalidated plan or a device that overtook the copy.
            if b.parked
                || !b.pcm.len().is_multiple_of(FRAME)
                || b.frames as usize + b.pcm.len() / FRAME != end
            {
                return None;
            }
            let left = len - tail.len();
            let start = b.pcm.len().checked_sub(left)?;
            let n = left.min(256 * 1024);
            let (front, back) = b.pcm.as_slices();
            let offset = start.saturating_sub(front.len());
            let front = &front[start.min(front.len())..];
            let first = n.min(front.len());
            tail.extend_from_slice(&front[..first]);
            tail.extend_from_slice(&back[offset..offset + (n - first)]);
            if n == left {
                return Some((tail, end, level));
            }
            // Releasing and immediately reacquiring can starve the callback
            // on a shared core. Only the planner yields, never the device.
            drop(b);
            yield_device();
            b = self.buffers.lock();
        }
    }

    pub(crate) async fn plan_fade(
        &self,
        head: &[u8],
        seconds: f64,
        smart: bool,
        incoming: Option<&LiveGain>,
        hints: CueHints,
        context: FadeContext,
    ) -> Option<(Plan, Option<Arc<PreparedPair>>)> {
        let FadeContext {
            source_duration,
            max_target_seconds,
            inputs,
            prepared,
        } = context;
        // A cancelled spawn_blocking cannot stop DSP already in progress.
        // Wait asynchronously before cloning PCM; a new generation shares
        // the same permit, so rapid edits cannot stack live workers.
        let slot = self.planning_slot().await;
        let ceiling = if smart && !hints.preserve_edges {
            MUSICAL_MAX_SECONDS
        } else {
            MAX_SECONDS
        };
        let max_target = (max_target_seconds.max(0.) * RATE as f64) as usize;
        let max = ((seconds.min(f64::from(ceiling)) * RATE as f64) as usize).min(max_target);
        let (tail, length, outgoing) = self.snapshot_tail(std::thread::yield_now)?;
        let head = head.to_vec();
        let incoming = incoming.map(|g| g.0.lock().clone());
        let (mut plan, saved) = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            // A live normalizer can change across a seek. Only fixed-gain
            // PCM may keep a confirmed plan with its exact edge hashes.
            let fixed = smart && !hints.preserve_edges && outgoing.is_none() && incoming.is_none();
            if fixed
                && let Some(prepared) = prepared
                && prepared.plan.target() <= max_target
                && let Some(plan) = prepared.reuse_after_seek(
                    &tail,
                    &head,
                    source_duration,
                    hints.incoming_seconds,
                    inputs.as_ref(),
                )
            {
                return Some((plan, Some(prepared)));
            }
            // The one-third music budget belongs to the source recording,
            // not the shortened segment after a user seek. Buffer checks
            // still forbid consuming any frames that are not available.
            let source_length = if smart && !hints.preserve_edges && source_duration.is_finite() {
                length.max((source_duration * RATE as f64).round() as usize)
            } else {
                length
            };
            // Paid requests must finish their protected listening time
            // before the join, including any silence or tempo trim.
            let bounded_tail = &tail[tail.len().saturating_sub(max_target.saturating_mul(FRAME))..];
            let plan = Plan::prepare(
                bounded_tail,
                &head[..head.len().min(head_bytes(TAIL_SECONDS))],
                max,
                source_length,
                smart,
                hints,
                (outgoing, incoming),
            )
            .filter(|p| p.target() <= max_target)
            .or_else(|| {
                (smart && max_target != usize::MAX)
                    .then(|| Plan::protected_fallback(bounded_tail, &head, max, source_length))
                    .flatten()
            })?;
            // A restricted paid handoff is not a general plan for this pair.
            let saved = if fixed
                && bounded_tail.len() == tail.len()
                && plan.info["preserve_edges"] != true
                && source_duration.is_finite()
                && source_duration > plan.target() as f64 / RATE as f64
            {
                let mut copy = plan.clone();
                copy.info["join"] = (source_duration - copy.target() as f64 / RATE as f64).into();
                copy.info["seconds"] = (copy.frames as f64 / RATE as f64).into();
                PreparedPair::new(copy, &tail, &head).map(|p| Arc::new(p.with_inputs(inputs)))
            } else {
                None
            };
            Some((plan, saved))
        })
        .await
        .ok()??;
        let graph = if let Some(pair) = &saved {
            TransitionGraph {
                revision: pair.revision,
                report: Arc::new(plan.graph_report()),
            }
        } else {
            plan.transition_graph()
        };
        // Reuse the displayed report when these exact curves begin playing.
        plan.info["plan_revision"] = format!("pair:{}", graph.revision).into();
        self.wait_fade_graph(
            plan.exit_window(),
            Some(graph),
            saved.clone().map(|p| (p, hints)),
        )
        .await;
        Some((plan, saved))
    }

    pub(crate) fn planned_pair(&self) -> Option<(Arc<PreparedPair>, CueHints)> {
        self.buffers.lock().planned_pair.clone()
    }

    pub(crate) fn planned_graph(&self) -> Option<TransitionGraph> {
        self.buffers.lock().planned_graph.clone()
    }

    // Called only after restoring B for ordinary playback at EOF. Never
    // count the discarded padding as played or drop a queued mirror block.
    pub(crate) fn trim_missed_padding(&self, plan: &Plan) -> f64 {
        let Some(padding) = plan.missed_padding.filter(|&n| n > 0) else {
            return 0.;
        };
        let mut b = self.buffers.lock();
        let frames = b.pcm.len() / FRAME;
        if frames >= plan.target().saturating_sub(RATE / 25)
            || !b.pcm.len().is_multiple_of(FRAME)
            || b.stream_required
            || b.edges.release_started(b.frames)
            || b.fade.as_ref().is_some_and(|f| !f.done())
        {
            return 0.;
        }
        let remove = padding.min(frames);
        b.edges.clear_release();
        b.pcm.truncate((frames - remove) * FRAME);
        remove as f64 / RATE as f64
    }

    pub(crate) async fn wait_fade(&self, window: (usize, usize)) {
        self.wait_fade_graph(window, None, None).await;
    }

    async fn wait_fade_graph(
        &self,
        (target, cut): (usize, usize),
        graph: Option<TransitionGraph>,
        pair: Option<(Arc<PreparedPair>, CueHints)>,
    ) {
        let _marker = ExitMarker(self.clone());
        {
            let mut b = self.buffers.lock();
            let end = b.frames as usize + b.pcm.len() / FRAME;
            b.planned_exit = Some((
                end.saturating_sub(target) as f64 / RATE as f64,
                end as f64 / RATE as f64,
                cut as f64 / RATE as f64,
            ));
            b.planned_graph = graph;
            b.planned_pair = pair;
        }
        self.wait_remaining_frames(target).await;
    }

    pub(crate) async fn wait_remaining_seconds(&self, seconds: f64) {
        self.wait_remaining_frames((seconds * RATE as f64) as usize)
            .await;
    }

    async fn wait_remaining_frames(&self, target: usize) {
        // Let normal output and error handling continue during this wait.
        // Recompute from the device cursor after each wake, never wall time.
        loop {
            let frames = self.buffers.lock().pcm.len() / FRAME;
            if frames <= target {
                return;
            }
            time::sleep(Duration::from_secs_f64(
                (frames - target) as f64 / RATE as f64,
            ))
            .await;
        }
    }
}

impl Output {
    pub(crate) fn transition(
        &mut self,
        next: Playback,
        plan: &mut Plan,
        head: Vec<u8>,
        allow_stream_overlap: bool,
    ) -> Result<(usize, f64), Vec<u8>> {
        let mut head = VecDeque::from(head);
        let Some(devices) = self.devices.as_ref() else {
            return Err(head.into());
        };
        let mut result = None;
        let swapped = devices.transition(&self.playback, &next, |old, new| {
            result = plan.transfer_checked(old, new, &mut head, allow_stream_overlap);
            result.is_some()
        });
        if !swapped {
            return Err(head.into());
        }
        self.playback = next;
        result.ok_or_else(|| head.into())
    }
}

impl Plan {
    fn prepare(
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
        smart: bool,
        hints: CueHints,
        levels: (
            Option<super::normalize::Level>,
            Option<super::normalize::Level>,
        ),
    ) -> Option<Self> {
        let mut plan = Self::prepare_timing(tail, head, max, length, smart, hints, levels.clone())?;
        if smart {
            plan.confirm_missed_padding(tail, head, hints);
            strategy::foreground_release(&mut plan, tail, head, &levels);
        }
        Some(plan)
    }

    fn prepare_timing(
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
        smart: bool,
        hints: CueHints,
        levels: (
            Option<super::normalize::Level>,
            Option<super::normalize::Level>,
        ),
    ) -> Option<Self> {
        if !smart || hints.preserve_edges {
            return Self::prepare_base(
                tail,
                head,
                max.min(MAX_SECONDS as usize * RATE),
                length,
                smart,
                hints,
                levels,
            );
        }
        let mut plan = Self::prepare_base(
            tail,
            head,
            max.min(MAX_SECONDS as usize * RATE),
            length,
            smart,
            hints,
            levels.clone(),
        )?;
        if let Some(other) = analysis::dj::choose(
            &plan,
            tail,
            head,
            max,
            length,
            hints.incoming_seconds,
            &levels,
        ) {
            plan = other;
        }
        strategy::focus_bass(&mut plan, tail, head, &levels);
        strategy::spectral_mix(&mut plan, tail, head, &levels);
        plan.record_envelope();
        Some(plan)
    }

    // The indexed search can replace the initial plan. Check the winning
    // cut once, off the device thread, before authorizing a shorter drain.
    fn confirm_missed_padding(&mut self, tail: &[u8], head: &[u8], hints: CueHints) {
        if hints.deep_entry
            && !hints.preserve_edges
            && hints.reference.is_none()
            && self.leading > 0
            && self.leading * FRAME > hints.fallback_bytes(head, true)
        {
            let padding = ending::hidden_ending(tail, 15 * (RATE / 100) * FRAME).unwrap_or(0);
            self.missed_padding = Some(padding.min(self.trailing));
        }
    }

    fn protected_fallback(tail: &[u8], head: &[u8], max: usize, length: usize) -> Option<Self> {
        let mut plan = Self::plain(
            max.min(5 * RATE)
                .min(length / 3)
                .min(tail.len() / FRAME)
                .min(head.len() / FRAME),
        )?;
        plan.info["preserve_edges"] = true.into();
        plan.record_envelope();
        Some(plan)
    }

    fn prepare_base(
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
        smart: bool,
        hints: CueHints,
        levels: (
            Option<super::normalize::Level>,
            Option<super::normalize::Level>,
        ),
    ) -> Option<Self> {
        let fallback = || Self::protected_fallback(tail, head, max, length);
        let Some(mut plan) = Self::entry(tail, head, max, length, smart, hints, levels.clone())
        else {
            return if hints.preserve_edges {
                fallback()
            } else {
                None
            };
        };
        if smart {
            if max >= 4 * RATE
                && plan.info["simple"] != true
                && plan.info.get("vocal_after").is_none()
                && plan.info.get("musical_entry").is_none()
                && plan.info.get("loop_beats").is_none()
                && plan.info["volume_mode"] != "carry"
                && !matches!(plan.info["style"].as_str(), Some("drums" | "phrase"))
                && plan.target() + 2 * RATE < tail.len() / FRAME
                && let Some(cut) = analysis::release::propose(tail, plan.trailing)
                && cut < length
                && let Some(mut other) = Self::window(
                    &tail[..tail.len() - cut * FRAME],
                    head,
                    max,
                    length - cut,
                    ending::Mode::BeforeFade,
                    CueHints { outro: 0., ..hints },
                    levels.clone(),
                )
                && other.trailing <= RATE / 4
            {
                other.trailing += cut;
                other.info["outro"] = (other.trailing as f64 / RATE as f64).into();
                if strategy::prefer_exit(&plan, &other, tail, head, &levels) {
                    other.info["rhythmic_exit"] = true.into();
                    plan = other;
                }
            }
            if let Some(candidates) =
                analysis::pickup::propose(&plan, tail, head, max, hints.incoming_seconds)
            {
                let arranged = candidates.into_iter().filter_map(|mut p| {
                    if p.source_frames() > length.saturating_sub(p.trailing) / 3 {
                        return None;
                    }
                    strategy::arrange(&mut p, tail, head);
                    dynamics::adapt(&mut p, tail, head, levels.0.clone(), levels.1.clone());
                    Some(p)
                });
                if let Some(other) = strategy::best_pickup(&plan, arranged, tail, head, &levels) {
                    plan = other;
                }
            }
            if let Some(reference) = hints.reference {
                let candidate = reference
                    .candidate(tail, head, max, hints.incoming_seconds, &levels)
                    .filter(|p| p.source_frames() <= length.saturating_sub(p.trailing) / 3);
                reference.select(&mut plan, candidate, tail, head, &levels);
            }
            strategy::audition(&mut plan, tail, head, &levels);
        }
        if hints.preserve_edges
            && (plan.leading != 0 || plan.trailing != 0 || plan.retimed.is_some())
        {
            return fallback();
        }
        if hints.preserve_edges {
            plan.info["preserve_edges"] = true.into();
        }
        plan.record_envelope();
        Some(plan)
    }

    fn entry(
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
        smart: bool,
        hints: CueHints,
        levels: (
            Option<super::normalize::Level>,
            Option<super::normalize::Level>,
        ),
    ) -> Option<Self> {
        let mode = if smart {
            ending::Mode::Smart
        } else {
            ending::Mode::Ordinary
        };
        let initial = Self::window(tail, head, max, length, mode, hints, levels.clone())?;
        if !smart
            || max < 4 * RATE
            || initial.leading > RATE / 2
            || initial.info["matched"] == true
            || initial.info["simple"] == true
            || initial.info.get("vocal_after").is_some()
            || initial.target() + RATE > tail.len() / FRAME
        {
            return Some(initial);
        }
        let Some(skip) = analysis::entrance::propose(head, hints.intro) else {
            return Some(initial);
        };
        let remaining = (hints.incoming_seconds * RATE as f64) as usize;
        let budget = max.min(remaining.saturating_sub(skip) / 3);
        if budget < 4 * RATE {
            return Some(initial);
        }
        let later = CueHints {
            intro: 0.,
            incoming_seconds: (remaining - skip) as f64 / RATE as f64,
            ..hints
        };
        let Some(mut other) = Self::window(
            tail,
            &head[skip * FRAME..],
            budget,
            length,
            mode,
            later,
            levels.clone(),
        ) else {
            return Some(initial);
        };
        // A musical entry must not chain another cut or erase a return
        // in the first recording. Compare the rendered stereo levels.
        if other.leading > RATE / 5
            || other.trailing > initial.trailing
            || other.frames < 3 * RATE
            || other.target() + RATE > tail.len() / FRAME
        {
            return Some(initial);
        }
        other.leading += skip;
        other.info["intro"] = other.offset().into();
        if strategy::prefer_entry(&initial, &other, tail, head, &levels, hints.intro == 0.) {
            other.info["musical_entry"] = true.into();
            return Some(other);
        }
        Some(initial)
    }

    fn window(
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
        mode: ending::Mode,
        hints: CueHints,
        levels: (
            Option<super::normalize::Level>,
            Option<super::normalize::Level>,
        ),
    ) -> Option<Self> {
        let smart = !matches!(mode, ending::Mode::Ordinary);
        let candidate = |limit, mode| {
            let mut plan = ending::plan(tail, head, limit, length, mode, hints)?;
            // A cached source already has its measured gain in the PCM.
            // For a cold source, check the release against the levels the
            // two callbacks will actually hear. Keep the same entrance.
            if plan.info.get("vocal_after").is_some()
                && (levels.0.is_some() || levels.1.is_some())
                && plan.target() + RATE / 2 <= tail.len() / FRAME
            {
                let old = levels
                    .0
                    .clone()
                    .map(|g| dynamics::project_lead(tail, g, None));
                let new = levels
                    .1
                    .clone()
                    .map(|g| dynamics::project_lead(head, g, Some(&plan)));
                if let Some(heard) = ending::plan(
                    old.as_deref().unwrap_or(tail),
                    new.as_deref().unwrap_or(head),
                    limit,
                    length,
                    mode,
                    hints,
                ) && heard.leading == plan.leading
                    && heard.info["vocal_after"] == plan.info["vocal_after"]
                    && heard.target().abs_diff(plan.target()) <= RATE
                {
                    plan = heard;
                }
            }
            if smart && plan.info["simple"] != true {
                strategy::arrange(&mut plan, tail, head);
            }
            dynamics::adapt(&mut plan, tail, head, levels.0.clone(), levels.1.clone());
            Some(plan)
        };
        let mut plan = candidate(max, mode)?;
        if smart && plan.info["simple"] != true {
            plan = strategy::refine(plan, tail, head, max, &levels, candidate);
        }
        Some(plan)
    }

    // Both device callbacks are locked here. The old cursor may have moved
    // since plan_fade woke up or while the engine revalidated the queue.
    fn transfer(
        &mut self,
        old: &mut Buffers,
        new: &mut Buffers,
        head: VecDeque<u8>,
    ) -> Option<(usize, f64)> {
        self.transfer_checked(old, new, &mut { head }, false)
    }

    fn transfer_checked(
        &mut self,
        old: &mut Buffers,
        new: &mut Buffers,
        head: &mut VecDeque<u8>,
        allow_stream_overlap: bool,
    ) -> Option<(usize, f64)> {
        let remaining = (old.pcm.len() / FRAME).checked_sub(self.trailing)?;
        let late = self.source_frames().checked_sub(remaining)?;
        // A local pickup can skip music without an indexed cue. Its cut
        // belongs to the reviewed overlap, never to a late fallback.
        if late > RATE / 25
            && (self.info.get("cue_at").is_some()
                || self.info["interval_verified"] == true
                || (self.leading > 0 && self.info["musical_entry"] == true))
        {
            return None;
        }
        let available = (head.len() / FRAME).checked_sub(self.leading)?;
        // A stretched tail starts with 40 ms of the exact source. Beyond
        // that we cannot splice into it without a jump in the waveform.
        let timed = self.sweep.is_some()
            || self.processing.active()
            || self.retimed.is_some()
            || self.info.get("balance_db").is_some()
            || self.info.get("contour_db").is_some()
            || self.info.get("dj_strategy").is_some();
        let stalled = late > RATE / 25 && timed;
        if stalled && self.missed_padding.is_some() {
            return None;
        }
        let frames = if stalled {
            remaining.min(available).min(self.frames)
        } else {
            self.frames.checked_sub(late)?
        };
        let minimum = if self.frames < RATE / 3 {
            RATE / 25
        } else {
            RATE / 4
        };
        if frames < minimum
            || frames > available
            || !old.pcm.len().is_multiple_of(FRAME)
            || old.stream_required && !allow_stream_overlap
            || new.stream_required && (old.bridge.is_none() && old.mirror.is_none())
            || old.failure.is_some()
            || old.warning.is_some()
            || old.transport.pausing()
            || old.edges.release_started(old.frames)
            || old.fade.as_ref().is_some_and(|f| !f.done())
            || old
                .live_gain
                .as_ref()
                .zip(new.live_gain.as_ref())
                .is_some_and(|(a, b)| Arc::ptr_eq(&a.0, &b.0))
        {
            return None;
        }
        if old.bridge.is_some() {
            new.bridge = Some(crate::bridge::Sender::open()?);
        }
        if late > 0 {
            let report = self.info.as_object_mut()?;
            report.remove("plan_revision");
            // A has already played these frames. Its start on the live
            // graph moves even when B keeps its entire opening.
            if let Some(join) = report.get_mut("join")
                && let Some(start) = join.as_f64()
            {
                *join = (start + late as f64 / RATE as f64).into();
            }
        }
        // A substantial delay changes the represented audio window. Keep
        // the actual curves, but do not draw obsolete bars over them.
        if late > RATE / 25 {
            for key in ["outgoing", "incoming", "waveform"] {
                self.info.as_object_mut()?.remove(key);
            }
        }
        // Advance the incoming beat by exactly the rendered frame count.
        // Never sacrifice a long opening to compensate for a stalled task.
        if stalled {
            self.info["matched"] = false.into();
            if self.info.get("mix_reference").is_some() {
                self.info["mix_reference"] = "fallback".into();
            }
            self.info["bass"] = false.into();
            self.info["bias"] = 0.into();
            self.recovery = 0;
            for key in [
                "tempo_ratio",
                "level_db",
                "recovery_seconds",
                "vocal_after",
                "tail_seconds",
                "volume_mode",
                "eq_mode",
                "filter_mode",
                "filter_curve",
                "tone_match",
                "center_swap",
                "effect",
                "loop_beats",
                "contour_db",
                "balance_db",
                "separation_db",
                "rhythmic_exit",
                "musical_entry",
                "cue_at",
                "bass_cue_at",
                "bass_relay",
                "natural_drop_db",
                "cue_quiet_entry",
                "entry_section",
                "section_db",
                "dj_strategy",
                "dj_beats",
                "dj_improvement",
                "dj_sync_error_ms",
                "bass_focus",
                "spectral_mix",
                "foreground_release",
                "pivot",
                "bass_width",
            ] {
                self.info.as_object_mut()?.remove(key);
            }
            self.sweep = None;
            self.processing = Default::default();
            self.retimed = None;
            self.curve = Self::plain(frames)?.curve;
            self.info["style"] = "plain".into();
            self.info["curve"] = "auto".into();
            self.info["simple"] = true.into();
            self.record_envelope();
        } else if late > 0
            && self.info["preserve_edges"] != true
            && (self.info["matched"] == true
                || self.info["dj_strategy"] == "relay"
                || self.info.get("vocal_after").is_some()
                || self.processing.effect.is_some()
                || self.retimed.is_some())
        {
            // Align beats, vocal entrances and returns aimed at a gap.
            // A gain contour or filter alone must not skip the first
            // samples just because the audio callback ran first.
            if late <= RATE / 25 && self.frames <= available {
                self.leading += late;
                self.info["intro"] = self.offset().into();
                if let Some(at) = self.info["vocal_after"].as_f64() {
                    self.info["vocal_after"] = (at - late as f64 / RATE as f64).into();
                }
            } else {
                self.info["matched"] = false.into();
                if matches!(self.info["dj_strategy"].as_str(), Some("phrase" | "relay")) {
                    for key in [
                        "dj_strategy",
                        "dj_beats",
                        "dj_sync_error_ms",
                        "dj_improvement",
                    ] {
                        self.info.as_object_mut()?.remove(key);
                    }
                }
            }
        }
        if self.info.get("vocal_after").is_some()
            && let Some(live) = &new.live_gain
        {
            live.0.lock().protect_lead(frames);
        }
        // A standby release is only a fallback, never an extra contour on a successful blend.
        old.edges.clear_release();
        head.drain(..self.leading * FRAME);
        // The output may have advanced since successor() allocated the
        // incoming buffers. Take the exact Play phase under the device lock.
        new.transport = old.transport.successor();
        new.broadcast_stream = old.broadcast_stream;
        new.reconnect_bridge = old.reconnect_bridge;
        new.mirror = old.mirror.take();
        new.limit = new.limit.max(head.len());
        new.pcm = std::mem::take(head);
        let pcm = if let Some((_, mut stretched)) = self.retimed.take() {
            stretched.drain(..late * FRAME);
            stretched
        } else {
            std::mem::take(&mut old.pcm)
        };
        new.fade = Some(Fade {
            pcm,
            gain: old.live_gain.take(),
            edges: old.edges.advanced(old.frames),
            index: 0,
            advance: if timed && !stalled { late } else { 0 },
            frames,
            recovery: self.recovery,
            curve: std::mem::take(&mut self.curve),
            sweep: self.sweep.take(),
            processing: std::mem::take(&mut self.processing),
            low: [[0.; 2]; 2],
            limit: 1.,
        });
        Some((new.pcm.len(), frames as f64 / RATE as f64))
    }
}

pub(crate) struct Fade {
    pcm: VecDeque<u8>,
    gain: Option<LiveGain>,
    edges: Edges,
    index: usize,
    advance: usize,
    frames: usize,
    recovery: usize,
    curve: Vec<[f32; 4]>,
    sweep: Option<blend::Sweep>,
    processing: strategy::Processing,
    low: [[f32; 2]; 2],
    limit: f32,
}

impl Fade {
    pub(super) fn done(&self) -> bool {
        self.index >= self.frames + self.recovery
    }

    // One lock per device block. Neither the old decoder nor the playlist
    // can block the callback. Both mixes share the same stereo peak guard.
    pub(super) fn block(&mut self) -> impl FnMut([i16; 2]) -> [i16; 2] + '_ {
        self.observed(|_, _| {})
    }

    // Only the planner needs separated, processed tracks. The device
    // instantiation has an empty observer and no extra meter or buffer.
    fn observed<'a>(
        &'a mut self,
        mut observe: impl FnMut([f32; 2], [f32; 2]) + 'a,
    ) -> impl FnMut([i16; 2]) -> [i16; 2] + 'a {
        let Self {
            pcm,
            gain,
            edges,
            index,
            advance,
            frames,
            recovery,
            curve,
            sweep,
            processing,
            low,
            limit,
        } = self;
        let mut gain = gain.as_ref().map(|g| g.0.lock());
        let step = (curve.len() - 1) as f32 / (*frames + *advance - 1) as f32;
        let end_gain = curve.last().unwrap()[1];
        let mut guarded = |frame: [f32; 2]| {
            let peak = frame[0].abs().max(frame[1].abs());
            *limit = (*limit + 0.0004).min(1.).min(32767. / peak.max(1.));
            frame.map(|s| (s * *limit).round() as i16)
        };
        move |incoming| {
            if *index >= *frames - 1 {
                let elapsed = *index + 1 - *frames;
                if elapsed >= *recovery {
                    *index = *frames + *recovery;
                    return incoming;
                }
                *index += 1;
                let scale = 1. + (end_gain - 1.) * dynamics::remaining(elapsed, *recovery);
                return guarded(incoming.map(|v| f32::from(v) * scale));
            }
            let mut read =
                || i16::from_le_bytes([pcm.pop_front().unwrap(), pcm.pop_front().unwrap()]);
            let mut outgoing = [read(), read()];
            if let Some(level) = &mut gain {
                outgoing = level.apply(outgoing);
            }
            outgoing = edges.outgoing(outgoing, *index as u64);
            // Catch up within the first quarter second. Start on the
            // original gain and finish the bass swap on the planned beat.
            let catch_up = (*index as f32 / (RATE / 4) as f32).min(1.) * *advance as f32;
            let pos = (*index as f32 + catch_up) * step;
            let at = (pos as usize).min(curve.len() - 2);
            let frac = pos - at as f32;
            let [a, b, x, y] =
                std::array::from_fn(|i| curve[at][i] * (1. - frac) + curve[at + 1][i] * frac);
            let mut first = [0.; 2];
            let mut second = [0.; 2];
            for ch in 0..2 {
                let l = outgoing[ch] as f32;
                let r = incoming[ch] as f32;
                // 150 Hz single-pole splits, independent for each song.
                if let Some(split) = &mut processing.bass {
                    low[0][ch] = split.low(0, ch, l);
                    low[1][ch] = split.low(1, ch, r);
                } else {
                    low[0][ch] += 0.021145 * (l - low[0][ch]);
                    low[1][ch] += 0.021145 * (r - low[1][ch]);
                }
                let mut pair = [a * l - x * low[0][ch], b * r - y * low[1][ch]];
                if let Some(band) = &mut processing.treble {
                    band.apply(
                        &mut pair,
                        [l, r],
                        [low[0][ch], low[1][ch]],
                        [a, b],
                        ch,
                        (at, frac),
                    );
                }
                if let Some(filter) = sweep {
                    pair = filter.process(pair, ch, at, frac);
                }
                first[ch] = pair[0];
                second[ch] = pair[1];
            }
            if let Some(effect) = &mut processing.effect {
                first = effect.apply(first, *index + *advance);
            }
            observe(first, second);
            *index += 1;
            guarded([first[0] + second[0], first[1] + second[1]])
        }
    }
}
