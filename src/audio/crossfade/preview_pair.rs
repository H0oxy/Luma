//! Render a playlist transition without opening a device or moving the queue.
//! Both sources are interleaved stereo s16le at the device rate.
pub(crate) use super::analysis::CueIndex;
use super::{
    Buffers, CueHints, FRAME, HEAD_SECONDS, LiveGain, MAX_SECONDS, MUSICAL_MAX_SECONDS, Plan, RATE,
    TAIL_SECONDS, head_bytes,
};
use crate::audio::normalize::Level;
use serde_json::{Value, json};

#[cfg(test)]
pub(crate) fn render_preview(
    tail: &[u8],
    head: &[u8],
    duration: f64,
    hints: CueHints,
    live: [Option<&LiveGain>; 2],
) -> Option<Plan> {
    render_preview_with_cues(tail, head, duration, hints, live, None)
}

pub(crate) fn render_preview_with_cues(
    tail: &[u8],
    head: &[u8],
    duration: f64,
    mut hints: CueHints,
    live: [Option<&LiveGain>; 2],
    cues: Option<&CueIndex>,
) -> Option<Plan> {
    if !duration.is_finite()
        || duration <= 0.
        || !hints.incoming_seconds.is_finite()
        || hints.incoming_seconds <= 0.
        || [tail, head]
            .iter()
            .any(|pcm| pcm.len() < RATE / 2 * FRAME || !pcm.len().is_multiple_of(FRAME))
    {
        return None;
    }
    for cue in [&mut hints.intro, &mut hints.outro] {
        if !(0.15..=24.).contains(cue) {
            *cue = 0.;
        }
    }

    // Only the player's normal lookahead participates in planning. A few
    // extra seconds on either side provide context for the listener.
    let budget = duration.min(hints.incoming_seconds) / 3.;
    if budget < 0.4 {
        return None;
    }
    let limit = budget.min(f64::from(MAX_SECONDS));
    hints.reference = hints.reference.filter(|r| r.compatible(duration));
    let reserve = TAIL_SECONDS
        .max(hints.outro + limit + 6.)
        .max(hints.reference.map_or(0., |r| r.reserve()));
    let tail_bytes = ((reserve + 1.) * RATE as f64) as usize * FRAME;
    let length = ((duration * RATE as f64).round() as usize).max(tail.len() / FRAME);
    let decoded = tail;
    let (warmup, tail) = tail.split_at(tail.len().saturating_sub(tail_bytes));
    let lookahead = budget
        .min(HEAD_SECONDS)
        .max(hints.reference.map_or(0., |r| r.head()))
        .max((hints.intro + limit).min(hints.incoming_seconds - 1.25));
    // Prime the isolated meter on the available music before the analysis
    // window. A saved gain is already applied in the decoder.
    let [mut out, input] = live.map(|gain| gain.map(|_| Level::default()));
    if let Some(level) = &mut out {
        let start = if warmup.is_empty() { tail } else { warmup };
        level.prime(&start[..start.len().min(RATE / 100 * FRAME)].to_vec().into());
        advance(level, warmup);
    }
    let opening = &head[..head_bytes(lookahead).min(head.len())];
    let mut plan = Plan::prepare_timing(
        tail,
        opening,
        (budget.min(f64::from(MUSICAL_MAX_SECONDS)) * RATE as f64) as usize,
        length,
        true,
        hints,
        (out.clone(), input.clone()),
    )?;
    // Explore the longer verified local prefix only in background preparation.
    // The usual lookahead still owns the incumbent and every cold/live fallback.
    if hints.deep_entry
        && !hints.preserve_edges
        && hints.reference.is_none()
        && live.iter().all(Option::is_none)
        && plan.info.get("vocal_after").is_none()
        && plan.info.get("loop_beats").is_none()
        && let Some(cues) = cues
    {
        let levels = (None, None);
        let max = (budget.min(f64::from(MUSICAL_MAX_SECONDS)) * RATE as f64) as usize;
        let candidates = cues.candidates(&plan, tail, head, max, length, hints.incoming_seconds);
        let tested: Vec<_> = candidates
            .iter()
            .filter_map(|p| p.info["cue_at"].as_f64())
            .collect();
        let has_candidates = !candidates.is_empty();
        let base_harmony = has_candidates
            .then(|| super::analysis::dj::cue_harmony(&plan, tail, head))
            .flatten();
        let original_leading = plan.leading;
        let prepare = |mut p: Plan, base_harmony: Option<f32>| {
            cues.mark_cut(original_leading, &mut p);
            super::strategy::arrange(&mut p, tail, head);
            super::dynamics::adapt(&mut p, tail, head, None, None);
            if p.info.get("vocal_after").is_none() {
                super::strategy::focus_bass(&mut p, tail, head, &levels);
                super::strategy::spectral_mix(&mut p, tail, head, &levels);
            }
            p.record_envelope();
            if base_harmony.is_some_and(|before| {
                super::analysis::dj::cue_harmony(&p, tail, head)
                    .is_some_and(|after| after > before + 0.06)
            }) {
                return None;
            }
            Some(p)
        };
        let candidates = candidates
            .into_iter()
            .filter_map(|p| prepare(p, base_harmony));
        // A follow-up must account for the complete loss across both choices.
        let mut kept_opening = false;
        if has_candidates
            && let Some(selected) =
                super::strategy::best_pickup(&plan, candidates, tail, head, &levels)
        {
            if cues.keeps_foreground(original_leading, &selected) {
                plan = selected;
            } else {
                // A veto retains the incumbent, including its original cue.
                kept_opening = true;
            }
        }
        // Keep the incumbent search and its confirmed rhythm first. Compare
        // one distinct later event against that actual winner, not against
        // an already discarded plan. No additional decode or playlist scan.
        if !kept_opening
            && let Some(extra) = cues.later_candidate(
                &plan,
                tail,
                head,
                (max, length, hints.incoming_seconds),
                &tested,
            )
        {
            let harmony = super::analysis::dj::cue_harmony(&plan, tail, head);
            if let Some(extra) = prepare(extra, harmony)
                && let Some(selected) =
                    super::strategy::best_pickup(&plan, std::iter::once(extra), tail, head, &levels)
                && cues.keeps_foreground(original_leading, &selected)
            {
                plan = selected;
            }
        }
        if let Some(at) = cues.drop_anchor(&plan) {
            super::strategy::phrase_bass(&mut plan, tail, head, &levels, at);
        }
    }
    plan.confirm_missed_padding(tail, opening, hints);
    super::strategy::foreground_release(&mut plan, tail, head, &(out.clone(), input.clone()));
    // The late-standby emergency fade can start in silence when only the
    // normal preview was empty. Move that same plain fade to the confirmed
    // end without reopening the search, changing B, or cutting through A.
    let available = &decoded[decoded.len().saturating_sub(48 * RATE * FRAME)..];
    let tail = if !hints.preserve_edges
        && hints.reference.is_none()
        && live.iter().all(Option::is_none)
        && plan.target() * FRAME == tail.len()
        && plan.frames <= 2 * RATE
        && plan.retimed.is_none()
        && plan.info["style"] == "plain"
        && let Some(safe) = super::ending::hidden_ending(available, tail_bytes)
        && plan.source_frames() <= length.saturating_sub(safe) / 3
    {
        plan.trailing = safe;
        plan.info["outro"] = (safe as f64 / RATE as f64).into();
        available
    } else {
        tail
    };
    // Drawing consumes a copy of the tempo-corrected tail. Keep the
    // original plan for the main player's exact first mixed frame.
    plan.info = render(plan.clone(), tail, head, length)?;
    if let (Some(level), Some(meter)) = (&mut out, live[0]) {
        // Begin the real lead-in at exactly the level used by the planner.
        let at = (tail.len() / FRAME).checked_sub(plan.target())?;
        advance(level, &tail[..at.saturating_sub(4 * RATE) * FRAME]);
        *meter.0.lock() = level.clone();
    }
    Some(plan)
}

impl Plan {
    // Live plans can be cached without the full playlist graph. Render
    // only its missing preview metadata, preserving the verified decision.
    pub(crate) fn complete_preview(
        mut self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
    ) -> Option<Self> {
        if self.info["waveform"].is_array()
            && ["join", "before", "after", "seconds"]
                .iter()
                .all(|&key| self.info[key].as_f64().is_some())
        {
            return Some(self);
        }
        if !self.info["envelope"].is_array() {
            self.record_envelope();
        }
        let length = ((duration * RATE as f64).round() as usize).max(tail.len() / FRAME);
        self.info = render(self.clone(), tail, head, length)?;
        Some(self)
    }
}

fn advance(level: &mut Level, pcm: &[u8]) {
    for &[a, b, c, d] in pcm.as_chunks::<FRAME>().0 {
        level.apply([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]);
    }
}

fn render(mut plan: Plan, tail: &[u8], head: &[u8], length: usize) -> Option<Value> {
    let at = (tail.len() / FRAME).checked_sub(plan.target())?;
    let join = length.checked_sub(plan.target())?;
    let before = at.min(4 * RATE);
    let end = plan.leading + plan.frames;
    let after = (head.len() / FRAME).checked_sub(end)?.min(5 * RATE);
    let first = (at - before) * FRAME;
    let prefix = &tail[first..at * FRAME];
    let mut old = Buffers {
        pcm: tail[at * FRAME..].to_vec().into(),
        frames: join as u64,
        ..Default::default()
    };
    let mut next = Buffers::default();
    let (_, seconds) = plan.transfer(
        &mut old,
        &mut next,
        head[..(end + after) * FRAME].to_vec().into(),
    )?;
    let total = before + plan.frames + after;
    // The transferred PCM includes tempo correction and any loop. Draw
    // these sources before applying the separately reported gain curves.
    let outgoing = &next.fade.as_mut()?.pcm.make_contiguous()[..plan.frames * FRAME];
    let a = bands(
        prefix
            .as_chunks::<FRAME>()
            .0
            .iter()
            .chain(outgoing.as_chunks::<FRAME>().0),
        0,
        total,
    );
    let b = bands(
        next.pcm.make_contiguous().as_chunks::<FRAME>().0.iter(),
        before,
        total,
    );
    let peak = a
        .iter()
        .chain(&b)
        .map(|row| row.iter().sum::<f32>())
        .fold(1., f32::max);
    let wave = [a, b].map(|track| {
        track
            .into_iter()
            .map(|row| row.map(|x| (255. * x / peak).round() as u8))
            .collect::<Vec<_>>()
    });
    plan.info["waveform"] = json!(wave);
    plan.info["seconds"] = seconds.into();
    plan.info["before"] = (before as f64 / RATE as f64).into();
    plan.info["after"] = (after as f64 / RATE as f64).into();
    plan.info["join"] = (join as f64 / RATE as f64).into();

    Some(plan.info)
}

// The two rows use the same timeline and level scale. Integrate both
// channels independently to retain panned and opposite-phase material.
fn bands<'a>(
    frames: impl Iterator<Item = &'a [u8; FRAME]>,
    offset: usize,
    total: usize,
) -> Vec<[f32; 3]> {
    const COLUMNS: usize = 640;
    let mut bins = vec![[0.; 3]; COLUMNS];
    let mut low = [0.; 2];
    let mut top = [0.; 2];
    for (i, frame) in frames.enumerate() {
        let row = &mut bins[(i + offset) * COLUMNS / total];
        for (ch, &sample) in frame.as_chunks::<2>().0.iter().enumerate() {
            let x = f32::from(i16::from_le_bytes(sample));
            // Same 150 Hz and 3 kHz splits as the automatic EQ meter.
            low[ch] += 0.021145 * (x - low[ch]);
            top[ch] += 0.3478 * (x - top[ch]);
            row[0] += low[ch].powi(2);
            row[1] += (top[ch] - low[ch]).powi(2);
            row[2] += (x - top[ch]).powi(2);
        }
    }
    for value in bins.iter_mut().flatten() {
        *value = value.sqrt();
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_silence_keeps_the_last_music_in_the_prepared_graph_and_seek() {
        let mut tail = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(14 * RATE);
        let quiet = 3142 * (RATE / 100);
        tail.resize(tail.len() + quiet * FRAME, 0);
        let head = [[0; 2], 8000i16.to_le_bytes()].concat().repeat(20 * RATE);
        let hints = CueHints {
            incoming_seconds: 180.,
            deep_entry: true,
            ..Default::default()
        };
        let plan = render_preview_with_cues(&tail, &head, 180., hints, [None, None], None).unwrap();
        assert_eq!(plan.trailing, quiet - 4 * (RATE / 100));
        assert!(plan.target() > quiet);
        let join = (plan.info["join"].as_f64().unwrap() * RATE as f64).round() as usize;
        assert_eq!(join + plan.target(), 180 * RATE);
        assert_eq!(plan.info["waveform"][0].as_array().unwrap().len(), 640);
        let ready = super::super::PreparedPair::new(plan, &tail, &head).unwrap();
        let start = tail.len() - (ready.plan.target() + RATE / 2) * FRAME;
        assert!(
            ready
                .reuse_after_seek(&tail[start..], &head, 180., 180., None)
                .is_some()
        );
        assert!(
            ready
                .reuse_after_seek(&tail[start + FRAME..], &head, 180., 180., None)
                .is_none()
        );
    }

    #[test]
    fn expanding_the_view_cannot_trim_a_soft_return_or_a_protected_edge() {
        let body = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(14 * RATE);
        let mut tail = body.clone();
        tail.resize(tail.len() + 3 * RATE / 10 * FRAME, 0);
        tail.extend([[0; 2], 18i16.to_le_bytes()].concat().repeat(RATE / 10));
        tail.resize(tail.len() + 31 * RATE * FRAME, 0);
        let head = [vec![0; RATE * FRAME], body].concat();
        for preserve_edges in [false, true] {
            let hints = CueHints {
                incoming_seconds: 180.,
                preserve_edges,
                ..Default::default()
            };
            let plan = render_preview(&tail, &head, 180., hints, [None, None]).unwrap();
            if preserve_edges {
                assert_eq!((plan.leading, plan.trailing), (0, 0));
            } else {
                assert_eq!(plan.trailing, 31 * RATE - 4 * (RATE / 100));
                assert_eq!(plan.leading, RATE - 4 * (RATE / 100));
            }
        }
    }

    #[test]
    fn stereo_cues_and_waveforms_follow_the_playable_clip() {
        let left = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(9 * RATE);
        let right = [[0; 2], (-8000i16).to_le_bytes()].concat().repeat(9 * RATE);
        let old = [left, vec![0; 2 * RATE * FRAME]].concat();
        let new = [vec![0; 2 * RATE * FRAME], right].concat();
        let hints = CueHints {
            intro: 2.,
            outro: 2.,
            incoming_seconds: 11.,
            ..Default::default()
        };
        let plan = render_preview(&old, &new, 11., hints, [None, None]).unwrap();
        let info = &plan.info;
        let frames = |k: &str| (info[k].as_f64().unwrap() * RATE as f64).round() as usize;
        let before = frames("before");
        let seconds = frames("seconds");
        assert_eq!(before, 4 * RATE);
        assert!(frames("intro") > RATE && frames("outro") > RATE);
        assert!(seconds <= 11 * RATE / 3);
        assert_eq!(frames("join") + seconds + frames("outro"), 11 * RATE);
        assert!(info["envelope"].as_array().unwrap().len() > 1);
        assert_eq!(frames("join") + plan.target(), 11 * RATE);
        assert_eq!(plan.leading, frames("intro"));
        let waves = &info["waveform"];
        for i in [0, 1] {
            assert_eq!(waves[i].as_array().unwrap().len(), 640);
            assert_eq!(waves[i][(1 - i) * 639], json!([0, 0, 0]));
            assert_ne!(waves[i][i * 639], json!([0, 0, 0]));
        }
    }

    #[test]
    fn exact_cached_live_plan_gains_preview_metadata_without_reanalysis() {
        let tail = [8000i16.to_le_bytes(), [0; 2]].concat().repeat(6 * RATE);
        let head = [[0; 2], (-8000i16).to_le_bytes()].concat().repeat(4 * RATE);
        let mut plan = Plan::plain(2 * RATE).unwrap();
        plan.info["join"] = 88.0.into();
        plan.record_envelope();
        let curve = plan.curve.clone();
        let envelope = plan.info["envelope"].clone();
        let ready = super::super::PreparedPair::new(plan, &tail, &head).unwrap();
        let reused = ready.for_click(&tail, &head, 90., 90.).unwrap();
        assert!(reused.info.get("before").is_none());
        let rendered = reused.complete_preview(&tail, &head, 90.).unwrap();
        assert_eq!(rendered.info["join"], 88.);
        assert_eq!(rendered.info["before"], 4.);
        assert_eq!(rendered.info["after"], 2.);
        assert_eq!(rendered.info["seconds"], 2.);
        assert_eq!(rendered.info["waveform"][0].as_array().unwrap().len(), 640);
        assert_eq!(rendered.info["envelope"], envelope);
        assert_eq!(rendered.curve, curve);
    }

    #[test]
    fn retimed_audio_uses_source_time_for_the_cut_and_device_time_for_both_rows() {
        let tail = vec![0; 6 * RATE * FRAME];
        let head = vec![0; 4 * RATE * FRAME];
        let mut plan = Plan::plain(2 * RATE).unwrap();
        let stereo = [6000i16.to_le_bytes(), (-6000i16).to_le_bytes()].concat();
        plan.retimed = Some((2 * RATE + RATE / 10, stereo.repeat(2 * RATE).into()));
        let info = render(plan, &tail, &head, 90 * RATE).unwrap();
        assert_eq!(info["join"], 87.9);
        assert_eq!(info["before"], 3.9);
        assert_eq!(info["seconds"], 2.);
        assert_eq!(info["after"], 2.);
        assert_ne!(info["waveform"][0][400], json!([0, 0, 0]));
        assert_eq!(info["waveform"][1][400], json!([0, 0, 0]));
    }

    #[test]
    fn reject_incomplete_frames_and_limit_short_previews() {
        let pcm = [3000i16.to_le_bytes(), (-3000i16).to_le_bytes()]
            .concat()
            .repeat(3 * RATE);
        let hints = CueHints {
            incoming_seconds: 3.,
            ..CueHints::default()
        };
        for bad in [&pcm[..0], &pcm[1..], &pcm[..FRAME]] {
            assert!(render_preview(bad, &pcm, 3., hints, [None, None]).is_none());
            assert!(render_preview(&pcm, bad, 3., hints, [None, None]).is_none());
        }
        let info = render_preview(
            &pcm,
            &pcm,
            3.,
            hints,
            [Some(&LiveGain::default()), Some(&LiveGain::default())],
        )
        .unwrap()
        .info;
        assert!(info["seconds"].as_f64().unwrap() <= 1.);
        assert!(info["after"].as_f64().unwrap() < 3.);
    }
}
