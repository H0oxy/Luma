//! A compact index of musical landmarks on a verified incoming recording.
use super::super::{can_retime, dj, edge_rhythm, phrase::Join};
use super::{Blend, Edge, HOP, RATE, Rhythm, Style, accent_error, entrance, lead, pattern, rms};
use crate::audio::{
    FRAME,
    crossfade::{Plan, TAIL_SECONDS, head_bytes},
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Drop,
    Phrase,
    Lead,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Phrase => "phrase_cue",
            Self::Lead => "lead_cue",
        }
    }
}

// A second pass must compare another musical event, not another length
// around the first event. Times are on the incoming source clock.
struct Followup<'a> {
    after: f64,
    tested: &'a [f64],
}

impl Followup<'_> {
    fn accepts(&self, at: f64, kind: Kind, strength: f32) -> bool {
        kind != Kind::Lead
            && strength >= 0.8
            && at >= self.after + 1.25
            && self.tested.iter().all(|&p| (p - at).abs() >= 1.25)
    }
}

pub(crate) struct CueIndex {
    quiet: usize,
    levels: Vec<f32>,
    bass: Vec<f32>,
    treble: Vec<f32>,
    grids: Vec<Rhythm>,
    points: Vec<(usize, Kind, f32, usize)>,
    energy_points: Vec<(usize, Kind, f32)>,
    protected: usize,
    foreground: lead::Foreground,
    first_lead: Option<usize>,
}

impl CueIndex {
    pub(crate) fn new(head: &[u8]) -> Option<Self> {
        let edge = Edge::new(head, true, 0)?;
        let first_lead = lead::entrance(&edge, edge.levels.len());
        let mut grids = vec![];
        let mut points = vec![];
        let mut add = |grid: Rhythm| {
            let idx = grids.len();
            points.extend(
                landmarks(&edge, &grid)
                    .into_iter()
                    .map(|(at, kind, score)| (at, kind, score, idx)),
            );
            if let Some(at) = first_lead.filter(|&at| {
                (300..=3400).contains(&at)
                    && grid.hits.first().is_some_and(|&h| h <= at)
                    && grid.hits.last().is_some_and(|&h| at <= h + 150)
            }) {
                points.push((at, Kind::Lead, 1.1, idx));
            }
            grids.push(grid);
        };
        if let Some(grid) = edge.rhythm().filter(Rhythm::steady) {
            add(grid);
        }
        // A whole-opening tempo estimate may be masked by a spoken intro,
        // new drums or a tempo change. Independently check three bounded
        // overlapping windows; local hits retain their source coordinates.
        for start in [0, 1000, 2200] {
            if let Some(grid) = local_rhythm(&edge, start, (start + 1800).min(edge.levels.len())) {
                add(grid);
            }
        }
        // Find sustained spectral entrances independently of the global
        // grid, then check a bounded local rhythm through each entrance.
        // A quiet or irregular pickup may otherwise mask the later pulse.
        let energy_points = energy_landmarks(&edge);
        for &(at, kind, score) in &energy_points {
            if let Some(grid) = local_rhythm(
                &edge,
                at.saturating_sub(400),
                (at + 1000).min(edge.levels.len()),
            ) && let Some(&hit) = grid
                .hits
                .iter()
                .filter(|&&h| h.abs_diff(at) as f64 <= 0.24 * grid.beat)
                .min_by_key(|&&h| h.abs_diff(at))
            {
                let idx = grids.len();
                grids.push(grid);
                points.push((hit, kind, score, idx));
            }
        }
        points.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut unique: Vec<(usize, Kind, f32, usize)> = vec![];
        for point in points.iter().copied() {
            if unique
                .iter()
                .any(|p| p.1 == point.1 && p.0.abs_diff(point.0) <= 120)
            {
                continue;
            }
            unique.push(point);
            if unique.len() == 8 {
                break;
            }
        }
        // Preserve one additional, well-supported later drop if the
        // main ranking filled its budget with neighbouring bar variants.
        if unique.len() == 8
            && let Some(first) = unique.iter().map(|p| p.0).min()
            && let Some(extra) = points.into_iter().find(|p| {
                p.1 == Kind::Drop
                    && p.0 >= first + 200
                    && unique.iter().all(|q| q.0.abs_diff(p.0) >= 125)
            })
        {
            unique.push(extra);
        }
        if unique.is_empty() && energy_points.is_empty() {
            return None;
        }
        let (protected, foreground) = lead::protected_prefix(&edge);
        #[cfg(test)]
        if std::env::var_os("LUMA_CUE_TRACE").is_some() {
            println!(
                "  indexed cues {:?}, protected {:?}, lead {:?}",
                unique
                    .iter()
                    .map(|(at, k, _, g)| (*at as f64 / 100., k, grids[*g].bpm()))
                    .collect::<Vec<_>>(),
                (protected != usize::MAX).then_some(protected as f64 / 100.),
                first_lead.map(|p| p as f64 / 100.)
            );
        }
        Some(Self {
            quiet: edge.quiet,
            levels: edge.levels,
            bass: edge.bass,
            treble: edge.treble,
            grids,
            points: unique,
            energy_points,
            protected,
            foreground,
            first_lead,
        })
    }

    fn edge<'a>(&self, head: &'a [u8]) -> Option<Edge<'a>> {
        let end = self.quiet + self.levels.len() * HOP;
        Some(Edge {
            pcm: head
                .get(self.quiet * FRAME..end * FRAME)?
                .as_chunks::<FRAME>()
                .0,
            quiet: self.quiet,
            levels: self.levels.clone(),
            bass: self.bass.clone(),
            treble: self.treble.clone(),
        })
    }

    // A landmark alone never authorizes skipping a musical opening:
    // require repeating material or a strong sustained spectral change.
    fn can_skip_prefix(&self, skip: usize, at: usize, beat: f64) -> bool {
        if skip < 150 || self.first_lead.is_some_and(|lead| lead < skip) {
            return false;
        }
        let ambiguous = skip > self.protected;
        // A possibly voiced centre is not an instrumental-repeat licence.
        // On personal tracks only, allow a much stronger, sustained spectral
        // change to reach the comparison; require extra level proof there.
        let repeated = !ambiguous
            && [4., 8., 16.].into_iter().any(|beats| {
                let period = (beats * beat).round() as usize;
                period >= 100
                    && skip >= period
                    && skip + period + 2 <= self.levels.len()
                    && [&self.levels, &self.bass, &self.treble]
                        .into_iter()
                        .filter(|s| entrance::similar(s, skip, period, 0.12, 0.64))
                        .nth(1)
                        .is_some()
            });
        if repeated {
            return true;
        }
        // A quiet instrumental pickup need not repeat before the drop.
        // Permit it only if the whole discarded section is materially
        // weaker than the sustained incoming body, not merely one loud hit.
        let end = (at + 400).min(self.levels.len());
        if end.saturating_sub(at) < 200 {
            return false;
        }
        let body = rms(&self.levels[at..end]);
        let prefix = rms(&self.levels[..skip]);
        let low = rms(&self.bass[at..end]);
        let band_ratio = if ambiguous { 3. } else { 1.5 };
        body > 350.
            && body > (if ambiguous { 1.45 } else { 1.4 }) * prefix.max(100.)
            && (low > band_ratio * rms(&self.bass[..skip]).max(80.)
                || rms(&self.treble[at..end]) > band_ratio * rms(&self.treble[..skip]).max(50.))
            && self.levels[..skip]
                .chunks(100)
                .all(|part| rms(part) < 0.9 * body)
            && self.levels[at..end]
                .chunks(100)
                .all(|part| rms(part) > 0.65 * body)
    }

    // Both rounds are evaluated against the same physical entrance. A
    // small second move must not clear the first cut's level protection.
    pub(in crate::audio::crossfade) fn mark_cut(&self, original_leading: usize, plan: &mut Plan) {
        let skip = plan.leading.saturating_sub(self.quiet) / HOP;
        if skip > self.protected && plan.leading > original_leading + RATE / 10 {
            plan.info["cue_quiet_entry"] = true.into();
        }
    }

    // Check only the winning additional cut. Discarding a losing suggestion
    // earlier could put a different, longer cut into the candidate budget.
    pub(in crate::audio::crossfade) fn keeps_foreground(
        &self,
        original_leading: usize,
        selected: &Plan,
    ) -> bool {
        if selected.info["cue_quiet_entry"] != true || selected.leading <= original_leading {
            return true;
        }
        let start = original_leading
            .saturating_sub(self.quiet)
            .div_ceil(HOP)
            .max(self.protected);
        let skip = selected.leading.saturating_sub(self.quiet) / HOP;
        if skip.saturating_sub(start) < 200 {
            return true;
        }
        let Some(cue) = selected.info["cue_at"].as_f64() else {
            return false;
        };
        let frame = (cue * RATE as f64).round() as usize;
        let at = frame.saturating_sub(self.quiet) / HOP;
        at >= skip
            && at.saturating_add(200) <= self.levels.len()
            && !self.foreground.sustained(&self.levels, start, skip, at)
    }

    pub(in crate::audio::crossfade) fn candidates(
        &self,
        base: &Plan,
        tail: &[u8],
        head: &[u8],
        max: usize,
        duration: usize,
        incoming: f64,
    ) -> Vec<Plan> {
        self.candidates_from(base, tail, head, (max, duration, incoming), None)
    }

    // A real drop can be inside the incumbent overlap without requiring
    // a different source start. Keep a verified beat lock on its grid.
    pub(in crate::audio::crossfade) fn drop_anchor(&self, plan: &Plan) -> Option<f64> {
        if plan.info["bass"] != true
            || plan.info.get("vocal_after").is_some()
            || plan.info.get("loop_beats").is_some()
            || plan.processing.effect.is_some()
        {
            return None;
        }
        let seconds = plan.frames as f64 / RATE as f64;
        let pivot = plan.info["pivot"].as_f64().unwrap_or(0.5);
        let matched = plan.info["matched"] == true;
        self.points
            .iter()
            .map(|&(at, kind, strength, _)| (at, kind, strength, true))
            .chain(
                self.energy_points
                    .iter()
                    .map(|&(at, kind, strength)| (at, kind, strength, false)),
            )
            .filter_map(|(at, kind, strength, grid)| {
                if kind != Kind::Drop || strength < 0.8 {
                    return None;
                }
                let cue = (self.quiet + at * HOP) as f64 / RATE as f64;
                let relative = (cue - plan.offset()) / seconds;
                if !(0.25..=0.75).contains(&relative) {
                    return None;
                }
                if matched {
                    let (beat, period) = plan.center_beat?;
                    if !grid || period <= 0. {
                        return None;
                    }
                    let phase = (relative - f64::from(beat)) / f64::from(period);
                    if (phase - phase.round()).abs() > 0.18 {
                        return None;
                    }
                }
                Some((strength - 0.65 * (relative - pivot).abs() as f32, cue))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, cue)| cue)
    }

    pub(in crate::audio::crossfade) fn later_candidate(
        &self,
        base: &Plan,
        tail: &[u8],
        head: &[u8],
        limits: (usize, usize, f64),
        tested: &[f64],
    ) -> Option<Plan> {
        if base.info.get("vocal_after").is_some() || base.info.get("loop_beats").is_some() {
            return None;
        }
        let after = base.info["cue_at"].as_f64().unwrap_or_else(|| {
            let at = base
                .center_beat
                .map(|v| f64::from(v.0))
                .or_else(|| base.info["pivot"].as_f64())
                .unwrap_or(0.5)
                .clamp(0.15, 0.85);
            base.offset() + at * base.frames as f64 / RATE as f64
        });
        let search = Followup { after, tested };
        let accepts = |at, kind, score| {
            search.accepts((self.quiet + at * HOP) as f64 / RATE as f64, kind, score)
        };
        if !self
            .points
            .iter()
            .any(|&(at, kind, score, _)| accepts(at, kind, score))
            && !self
                .energy_points
                .iter()
                .any(|&(at, kind, score)| accepts(at, kind, score))
        {
            return None;
        }
        let mut candidate = self
            .candidates_from(base, tail, head, limits, Some(&search))
            .into_iter()
            .next()?;
        candidate.info["cue_followup"] = true.into();
        #[cfg(test)]
        if std::env::var_os("LUMA_CUE_TRACE").is_some() {
            eprintln!(
                "  distinct follow-up after {:.2}: {}",
                after, candidate.info["cue_at"]
            );
        }
        Some(candidate)
    }

    fn candidates_from(
        &self,
        base: &Plan,
        tail: &[u8],
        head: &[u8],
        limits: (usize, usize, f64),
        followup: Option<&Followup<'_>>,
    ) -> Vec<Plan> {
        let (max, duration, incoming) = limits;
        let accepts = |at, kind, score| {
            followup.is_none_or(|f| {
                f.accepts((self.quiet + at * HOP) as f64 / RATE as f64, kind, score)
            })
        };
        let end = tail.len().saturating_sub(base.trailing * FRAME);
        let Some(old) = Edge::new(
            &tail[end.saturating_sub(head_bytes(TAIL_SECONDS))..end],
            false,
            0,
        ) else {
            return vec![];
        };
        let Some(new) = self.edge(head) else {
            return vec![];
        };
        let n = old.levels.len();
        if old.quiet != 0 {
            return vec![];
        }
        let Some(a) = old
            .rhythm()
            .filter(Rhythm::steady)
            .or_else(|| local_rhythm(&old, n.saturating_sub(1600), n))
            .or_else(|| dj::boundary_grid(&old, false))
        else {
            return self.energy_candidates(base, &old, &new, limits, followup);
        };
        let incoming_frames = (incoming * RATE as f64) as usize;
        #[cfg(test)]
        if std::env::var_os("LUMA_CUE_TRACE").is_some() {
            println!(
                "  cues: {:?}; protected {:?}; first lead {:?}; old pulse {}",
                self.points
                    .iter()
                    .map(|(at, k, _, g)| (*at as f64 / 100., k, self.grids[*g].bpm()))
                    .collect::<Vec<_>>(),
                (self.protected != usize::MAX).then_some(self.protected as f64 / 100.),
                self.first_lead.map(|p| p as f64 / 100.),
                a.bpm()
            );
        }
        let mut ranked = vec![];
        let bar_a = dj::bar_phase(&a);
        // The second pass is an entry search: do not accumulate another exit trim.
        let ends = if followup.is_some() {
            vec![n]
        } else {
            outgoing_ends(&old, &a, bar_a)
        };
        for (&(y, kind, strength, grid), &end) in self
            .points
            .iter()
            .flat_map(|point| ends.iter().map(move |end| (point, end)))
        {
            let b = &self.grids[grid];
            if !accepts(y, kind, strength)
                || !(100..=3400).contains(&y)
                || !can_retime(a.beat, b.beat)
            {
                continue;
            }
            // Give the new section its pickup; start the decoder before
            // the musical landmark instead of cutting on the drop itself.
            let bar_b = dj::bar_phase(b);
            let cut = n - end;
            if cut > 0 && kind == Kind::Lead {
                continue;
            }
            for beats in [4., 8., 16., 32.] {
                let half = (beats * a.beat / 2.).round() as usize;
                if half >= end || half < 75 {
                    continue;
                }
                let near = end - half;
                for (&x, metered) in a.hits.iter().flat_map(|x| [false, true].map(|m| (x, m))) {
                    if x >= end
                        || x.abs_diff(near) as f64 > a.beat * if metered { 1.25 } else { 0.50 }
                        || metered && kind == Kind::Lead
                    {
                        continue;
                    }
                    // Compare the centred handoff against a whole measured
                    // bar span. The latter can pass the bass off-centre.
                    let source = if metered {
                        (beats * a.beat).round() as usize * HOP
                    } else {
                        2 * (end - x) * HOP
                    };
                    let frames =
                        (source as f64 * b.beat / a.beat / HOP as f64).round() as usize * HOP;
                    let source = if source.abs_diff(frames) < RATE / 40 {
                        frames
                    } else {
                        source
                    };
                    if source.max(frames) > max
                        || frames < 2 * RATE
                        || source > duration.saturating_sub(base.trailing + cut * HOP) / 3
                        || source > end * HOP
                        || source + RATE / 2 > end * HOP
                    {
                        continue;
                    }
                    // Only a supported eight-bar phrase can exceed the
                    // ordinary 12-second ceiling. The live cache has the
                    // same existing 18-second upper bound.
                    if source.max(frames) > crate::audio::crossfade::MAX_SECONDS as usize * RATE
                        && (beats != 32.
                            || kind == Kind::Lead
                            || dj::phase(&a, x as f64, bar_a) != Some(0)
                            || dj::phase(b, y as f64, bar_b) != Some(0))
                    {
                        continue;
                    }
                    let span = frames / HOP;
                    let before = if kind == Kind::Lead {
                        span.saturating_sub(65)
                    } else if metered {
                        let start = end - source / HOP;
                        let Some(pickup) = x.checked_sub(start) else {
                            continue;
                        };
                        let center = pickup as f64 * HOP as f64 / source as f64;
                        if !(0.32..=0.68).contains(&center) {
                            continue;
                        }
                        (center * span as f64).round() as usize
                    } else {
                        span / 2
                    };
                    let Some(skip) = y.checked_sub(before) else {
                        continue;
                    };
                    let leading = self.quiet + skip * HOP;
                    // A real musical boundary may also be reached from the
                    // original entrance. Do not cut content just to get a cue.
                    let extra_cut = leading > base.leading + RATE / 10;
                    if leading > 30 * RATE
                        || leading > incoming_frames / 6
                        || skip + span + 100 > self.levels.len()
                        || leading + 3 * frames > incoming_frames
                        || (extra_cut
                            && (leading <= base.leading + RATE
                                || !self.can_skip_prefix(skip, y, b.beat)))
                        || (kind != Kind::Lead && self.first_lead.is_some_and(|at| at <= y))
                    {
                        continue;
                    }
                    let (join, cue, fit) = if kind == Kind::Lead {
                        // The existing protected lead envelope brings the
                        // new voice to its native gain at its onset.
                        let Some(cue) =
                            lead::choose(&old, &new, Some(&a), frames, frames, Some(skip))
                        else {
                            continue;
                        };
                        if cue.skip != skip || cue.onset + skip != y || cue.cut != 0 {
                            continue;
                        }
                        (None, Some(cue), 0.45)
                    } else {
                        let Some(err) =
                            accent_error(&a, b, x, y, end - source / HOP..end, skip..skip + span)
                        else {
                            continue;
                        };
                        let fit =
                            pattern(&old, &new, x, y, (beats as usize).max(4), [a.beat, b.beat]);
                        if fit < 0.52 {
                            continue;
                        }
                        (
                            Some(Join {
                                cut,
                                skip,
                                source,
                                frames,
                                blend: Some(Blend {
                                    style: Style::Lowpass,
                                    center: before as f32 / span as f32,
                                    width: (0.32 * b.beat / span as f64) as f32,
                                    balance: [1.; 2],
                                }),
                            }),
                            None,
                            fit - err,
                        )
                    };
                    let outgoing_change = rms(&old.levels[x..end])
                        / rms(&old.levels[end - source / HOP..x]).max(100.);
                    // A supported common bar start is stronger evidence than
                    // two matching kicks. Unknown metre is neutral.
                    let phase = match (
                        dj::phase(&a, x as f64, bar_a),
                        dj::phase(b, y as f64, bar_b),
                    ) {
                        (Some(0), Some(0)) => 0.24,
                        (Some(l), Some(r)) if l == r => 0.05,
                        (Some(_), Some(_)) => -0.18,
                        _ => 0.,
                    };
                    let score = strength + fit + phase
                        - 0.22 * outgoing_change
                        - leading as f32 / RATE as f32 * 0.026
                        - 0.0015 * cut as f32
                        + if metered {
                            0.10 - 0.3 * (before as f32 / span as f32 - 0.5).abs()
                        } else {
                            0.
                        };
                    ranked.push((score, y, kind, frames, skip, join, cue, grid, cut, metered));
                }
            }
        }
        // Rehearse the existing centred search first. One additional
        // whole-bar candidate may compete with its winners, but cannot
        // consume their attempts or change their source clocks.
        ranked.sort_by(|a, b| a.9.cmp(&b.9).then_with(|| b.0.total_cmp(&a.0)));
        let mut selected = vec![];
        let mut tried: Vec<(usize, usize, usize, usize, bool)> = vec![];
        let mut metered_attempts = 0;
        for (_, y, kind, frames, skip, join, cue, grid, cut, metered) in ranked {
            if followup.is_some() && tried.len() >= 2 {
                break;
            }
            let b = &self.grids[grid];
            if metered {
                if metered_attempts >= 2 || selected.len() >= 3 {
                    break;
                }
            } else if selected.len() >= 2 || tried.len() >= 4 {
                continue;
            }
            if tried.iter().any(|&(at, length, end, pickup, was_metered)| {
                at.abs_diff(y) < 75
                    && length.abs_diff(frames) < RATE / 2
                    && end.abs_diff(cut) < 20
                    && (!metered && !was_metered || pickup.abs_diff(skip) < 12)
            }) {
                continue;
            }
            tried.push((y, frames, cut, skip, metered));
            if metered {
                metered_attempts += 1;
            }
            let vocal = cue.is_some();
            let frames = cue.as_ref().map_or(frames, |c| c.frames);
            let Some(mut plan) = Plan::compose(
                &old,
                &new,
                (Some(a.clone()), Some(b.clone())),
                (frames, !vocal),
                join,
                cue,
                None,
            ) else {
                continue;
            };
            if !vocal {
                let shifted = Rhythm {
                    beat: b.beat,
                    hits: b.hits.iter().filter_map(|&h| h.checked_sub(skip)).collect(),
                    accents: b
                        .hits
                        .iter()
                        .zip(&b.accents)
                        .filter_map(|(&h, &v)| (h >= skip).then_some(v))
                        .collect(),
                };
                // A claimed lock must survive the actual stretched PCM.
                if dj::verified_sync(&mut plan, &old, &shifted, cut * HOP).is_none() {
                    continue;
                }
                // The selected attack, not the nearest beat to 50%, owns
                // the later bass and spectral comparison.
                if metered {
                    let at = (y - skip) as f32 * HOP as f32 / plan.frames as f32;
                    plan.center_beat = Some((at, b.beat as f32 * HOP as f32 / plan.frames as f32));
                }
            }
            plan.trailing += base.trailing;
            plan.info["outro"] = (plan.trailing as f64 / RATE as f64).into();
            plan.info["musical_entry"] = true.into();
            if cut > 0 {
                plan.info["rhythmic_exit"] = true.into();
            }
            plan.info["entry_section"] = kind.name().into();
            plan.info["cue_at"] = ((self.quiet + y * HOP) as f64 / RATE as f64).into();
            selected.push(plan);
            if metered || followup.is_some() {
                break;
            }
        }
        if selected.is_empty() {
            self.energy_candidates(base, &old, &new, limits, followup)
        } else {
            selected
        }
    }

    // A musical entrance can improve the spectral/level handoff even if
    // the outgoing pulse is unclear. Never pretend that those clocks
    // match: the short relay runs at the recordings' original speeds.
    fn energy_candidates(
        &self,
        base: &Plan,
        old: &Edge<'_>,
        new: &Edge<'_>,
        limits: (usize, usize, f64),
        followup: Option<&Followup<'_>>,
    ) -> Vec<Plan> {
        let (max, duration, incoming) = limits;
        // An unmetered alternative cannot undo a verified rhythm lock.
        if base.info["matched"] == true {
            return vec![];
        }
        let limit = if followup.is_some() {
            base.frames
                .max(13 * RATE / 2)
                .min(crate::audio::crossfade::MAX_SECONDS as usize * RATE)
        } else {
            13 * RATE / 2
        };
        let budget = limit
            .min(max)
            .min(duration.saturating_sub(base.trailing) / 3)
            .min(old.pcm.len().saturating_sub(RATE / 2));
        if budget < 2 * RATE {
            return vec![];
        }
        let default_frames = base.frames.min(budget) / HOP * HOP;
        let incoming_frames = (incoming * RATE as f64) as usize;
        let before =
            (default_frames / 2 / HOP).min(if default_frames >= 6 * RATE { 300 } else { 150 });
        let base_skip = base
            .leading
            .checked_sub(self.quiet)
            .filter(|&f| followup.is_some() || f.is_multiple_of(HOP))
            .map(|f| f / HOP);
        let mut result = vec![];
        let mut points: Vec<_> = self
            .points
            .iter()
            .map(|&(at, kind, strength, grid)| (at, kind, strength, Some(grid)))
            .collect();
        points.extend(
            self.energy_points
                .iter()
                .map(|&(at, kind, score)| (at, kind, score, None)),
        );
        points.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut previous = None;
        for (at, kind, strength, grid) in points {
            if followup.is_some_and(|f| {
                !f.accepts((self.quiet + at * HOP) as f64 / RATE as f64, kind, strength)
            }) {
                continue;
            }
            if previous.is_some_and(|p: usize| p.abs_diff(at) < 80) {
                continue;
            }
            if kind == Kind::Lead || strength < 0.8 || self.first_lead.is_some_and(|p| p <= at) {
                continue;
            }
            // Try reaching a nearby landmark by changing the overlap
            // length, without throwing away even one more source frame.
            let keep_start = base_skip.and_then(|skip| {
                let distance = at.checked_sub(skip)? * HOP;
                // A later anchor can fit in the already available overlap
                // without trimming music to force it to the midpoint.
                if followup.is_some() {
                    let same = (base.frames / HOP * HOP).min(budget / HOP * HOP);
                    let relative = distance as f32 / same.max(1) as f32;
                    if same >= 2 * RATE && (0.32..=0.72).contains(&relative) {
                        return Some((skip, same));
                    }
                }
                let frames = 2 * distance;
                (frames >= 2 * RATE && frames <= budget).then_some((skip, frames))
            });
            let (skip, frames) = if let Some(window) = keep_start {
                window
            } else {
                let Some(skip) = at.checked_sub(before) else {
                    continue;
                };
                if default_frames < 2 * RATE
                    || self.quiet + skip * HOP <= base.leading + RATE
                    || !self.can_skip_prefix(skip, at, grid.map_or(0., |g| self.grids[g].beat))
                {
                    continue;
                }
                (skip, default_frames)
            };
            let leading = self.quiet + skip * HOP;
            if leading > 30 * RATE
                || leading > incoming_frames / 6
                || leading + 3 * frames > incoming_frames
                || skip + frames / HOP + 100 > self.levels.len()
            {
                continue;
            }
            let join = Join {
                cut: 0,
                skip,
                frames,
                source: frames,
                blend: None,
            };
            let Some(mut plan) = Plan::compose(
                old,
                new,
                (None, grid.map(|g| self.grids[g].clone())),
                (frames, false),
                Some(join),
                None,
                None,
            ) else {
                continue;
            };
            plan.trailing += base.trailing;
            plan.info["outro"] = (plan.trailing as f64 / RATE as f64).into();
            plan.info["musical_entry"] = true.into();
            plan.info["entry_section"] = kind.name().into();
            plan.info["cue_at"] = ((self.quiet + at * HOP) as f64 / RATE as f64).into();
            previous = Some(at);
            result.push(plan);
            if result.len() == 2 || followup.is_some() {
                break;
            }
        }
        result
    }
}

// Only consider ending a phrase a little earlier when the remaining
// material is demonstrably a weak decay. Never remove a final full bar,
// a quiet sustained phrase or a return of the music.
fn outgoing_ends(e: &Edge<'_>, grid: &Rhythm, bar: Option<usize>) -> Vec<usize> {
    let n = e.levels.len();
    let mut ends = vec![n];
    let span = (4. * grid.beat).round() as usize;
    let limit = (2. * grid.beat).round().min(100.) as usize;
    if bar.is_none() || span == 0 {
        return ends;
    }
    for &at in grid.hits.iter().rev() {
        let cut = n.saturating_sub(at);
        if cut > limit {
            break;
        }
        if cut < 20 || at < 2 * span || at >= n || dj::phase(grid, at as f64, bar) != Some(0) {
            continue;
        }
        let support = grid.hits.partition_point(|&h| h < at)
            - grid.hits.partition_point(|&h| h < at - 2 * span);
        if support < 5 {
            continue;
        }
        let body = rms(&e.levels[at - span..at]);
        let rest = &e.levels[at..];
        if body < 300.
            || rms(&e.levels[at - span / 2..at]) < 0.8 * body
            || rms(rest) > 0.35 * body
            || rest.chunks(20).any(|p| rms(p) > 0.55 * body)
            || [&e.bass, &e.treble]
                .into_iter()
                .any(|band| rms(&band[at..]) > 0.45 * rms(&band[at - span..at]).max(80.))
        {
            continue;
        }
        ends.push(at);
        break;
    }
    ends
}

fn energy_landmarks(e: &Edge<'_>) -> Vec<(usize, Kind, f32)> {
    let n = e.levels.len();
    let mut ranked = vec![];
    for at in (100..n.saturating_sub(180).min(3400)).step_by(2) {
        let level = rms(&e.levels[at..at + 45]) / rms(&e.levels[at - 45..at]).max(100.);
        if level < 0.80 {
            continue;
        }
        for (band, kind) in [(&e.bass, Kind::Drop), (&e.treble, Kind::Phrase)] {
            let before = rms(&band[at - 45..at]);
            let after = rms(&band[at..at + 45]);
            let ratio = after / before.max(80.);
            let attack = rms(&band[at..at + 12]) / rms(&band[at - 12..at]).max(80.);
            let sustain = rms(&band[at + 45..at + 130]);
            if level >= 0.95
                && ratio > 1.8
                && attack > 1.35
                && after > 150.
                && sustain > 0.7 * after
                && (level > 1.1 || ratio > 2.8)
            {
                ranked.push((at, kind, 0.65 + 0.23 * ratio.min(4.) + 0.12 * level.min(2.)));
            } else if kind == Kind::Drop
                && after > 300.
                && ratio > 1.6
                && attack > 1.25
                && sustain > 0.75 * after
                && rms(&band[at + 130..at + 180]) > 0.65 * after
            {
                let previous_share = before / rms(&e.levels[at - 45..at]).max(100.);
                let next_share = after / rms(&e.levels[at..at + 45]).max(100.);
                if next_share - previous_share > 0.12 {
                    ranked.push((at, kind, 0.8 + 0.15 * ratio.min(3.)));
                }
            }
        }
    }
    ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut result: Vec<(usize, Kind, f32)> = vec![];
    for mut p in ranked {
        if result.len() >= 4
            && (p.1 != Kind::Drop
                || result
                    .iter()
                    .map(|q| q.0)
                    .min()
                    .is_none_or(|first| p.0 < first + 200))
        {
            continue;
        }
        if result
            .iter()
            .any(|q| q.0.abs_diff(p.0) < if result.len() >= 4 { 125 } else { 100 })
        {
            continue;
        }
        // The broad energy envelope can lead a strong attack by half
        // a beat. Refine only the shortlist, at 10 ms resolution.
        let band = if p.1 == Kind::Drop {
            &e.bass
        } else {
            &e.treble
        };
        let latest = (p.0 + 50).min(n.saturating_sub(130)).min(3400);
        let rise = |at: usize| rms(&band[at..at + 12]) / rms(&band[at - 12..at]).max(80.);
        if let Some(at) = (p.0.saturating_sub(15).max(12)..=latest)
            .filter(|&at| rms(&band[at + 45..at + 130]) > 0.65 * rms(&band[at..at + 45]))
            .max_by(|&a, &b| rise(a).total_cmp(&rise(b)))
        {
            p.0 = at;
        }
        if result
            .iter()
            .any(|q| q.0.abs_diff(p.0) < if result.len() >= 4 { 125 } else { 100 })
        {
            continue;
        }
        result.push(p);
        if result.len() == 5 {
            break;
        }
    }
    result
}

fn local_rhythm(e: &Edge<'_>, start: usize, end: usize) -> Option<Rhythm> {
    if end.saturating_sub(start) < 600 {
        return None;
    }
    let mut grid = edge_rhythm(
        &e.levels[start..end],
        &e.bass[start..end],
        &e.treble[start..end],
    )
    .filter(Rhythm::steady)?;
    for h in &mut grid.hits {
        *h += start;
    }
    Some(grid)
}

fn landmarks(e: &Edge<'_>, grid: &Rhythm) -> Vec<(usize, Kind, f32)> {
    let n = e.levels.len();
    let span = (2. * grid.beat).round() as usize;
    let bar = dj::bar_phase(grid);
    let mut result = vec![];
    for &at in &grid.hits {
        if !(100..=3400).contains(&at) || at < span || at + 2 * span >= n {
            continue;
        }
        let before = rms(&e.bass[at - span..at]);
        let after = rms(&e.bass[at..at + span]);
        let low = after / before.max(80.);
        let level = rms(&e.levels[at..at + span]) / rms(&e.levels[at - span..at]).max(100.);
        let attack = rms(&e.bass[at..at + 10]) / rms(&e.bass[at - 10..at]).max(80.);
        // Several beats must support the new bass, not just one transient.
        if after > 300.
            && low > 1.55
            && (level > 1.12 || low > 1.8 && level > 0.9)
            && attack > 1.35
            && rms(&e.bass[at + span..at + 2 * span]) > 0.75 * after
        {
            result.push((at, Kind::Drop, low.min(3.) * 0.35 + level.min(2.) * 0.3));
        } else {
            let upper_after = rms(&e.treble[at..at + span]);
            let upper = upper_after / rms(&e.treble[at - span..at]).max(50.);
            let upper_attack = rms(&e.treble[at..at + 10]) / rms(&e.treble[at - 10..at]).max(50.);
            if upper > 1.8
                && level > 1.12
                && upper_attack > 1.35
                && rms(&e.treble[at + span..at + 2 * span]) > 0.75 * upper_after
            {
                result.push((at, Kind::Phrase, 0.8 + 0.2 * upper.min(3.)));
                continue;
            }
            if dj::phase(grid, at as f64, bar) != Some(0) {
                continue;
            }
            if attack > 1.15 {
                let changed = upper > 1.3 || level > 1.3 || low > 1.3;
                // A verified strong bar is also a possible musical pickup
                // without a volume rise. A later cut still needs the repeat
                // and lead-protection checks plus better rendered audio.
                let score = if changed {
                    0.65 + 0.15 * upper.min(2.)
                } else {
                    0.45
                };
                result.push((at, Kind::Phrase, score));
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    // Generated stereo pulses: no recording, no lyrics, no downloaded media.
    fn pulses(seconds: usize, drop: usize) -> Vec<u8> {
        (0..100 * seconds)
            .flat_map(|i| {
                let beat = i % 50;
                let amplitude: i16 = if beat < 6 { 3500 } else { 650 };
                let amplitude = if i >= drop * 100 {
                    amplitude * 2
                } else {
                    amplitude
                };
                [amplitude.to_le_bytes(), (-amplitude).to_le_bytes()]
                    .concat()
                    .repeat(HOP)
            })
            .collect()
    }

    #[test]
    fn earlier_exit_requires_a_measured_bar_and_a_weak_runout() {
        let grid = Rhythm {
            beat: 50.,
            hits: (0..=1200).step_by(50).collect(),
            accents: (0..=24)
                .map(|i| if i % 4 == 0 { 1. } else { 0.4 })
                .collect(),
        };
        let mut levels = vec![2000.; 1250];
        levels[1200..].fill(400.);
        let mut edge = Edge {
            pcm: &[],
            quiet: 0,
            levels: levels.clone(),
            bass: levels.clone(),
            treble: levels,
        };
        let bar = dj::bar_phase(&grid);
        assert_eq!(outgoing_ends(&edge, &grid, bar), vec![1250, 1200]);
        assert_eq!(outgoing_ends(&edge, &grid, None), vec![1250]);
        edge.levels[1240..].fill(2000.);
        assert_eq!(outgoing_ends(&edge, &grid, bar), vec![1250]);
        edge.levels[1100..].fill(400.);
        assert_eq!(outgoing_ends(&edge, &grid, bar), vec![1250]);
    }

    #[test]
    fn unmetered_early_landmark_can_change_the_window_without_skipping_music() {
        let tail = pulses(28, 0);
        let head = pulses(41, 2);
        let old = Edge::new(&tail, false, 0).unwrap();
        let new = Edge::new(&head, true, 0).unwrap();
        let mut index = CueIndex::new(&head).unwrap();
        index.points.clear();
        index.energy_points = vec![(200, Kind::Drop, 1.5)];
        index.first_lead = None;
        let mut base = Plan::plain(6 * RATE).unwrap();
        let choices =
            index.energy_candidates(&base, &old, &new, (12 * RATE, 180 * RATE, 180.), None);
        let selected = choices.first().expect("a cue at the original entrance");
        assert_eq!(selected.leading, base.leading);
        assert_eq!(selected.trailing, base.trailing);
        assert_eq!(selected.frames, 4 * RATE);
        assert_eq!(selected.info["cue_at"], 2.);
        assert_eq!(selected.info["matched"], false);
        base.info["matched"] = true.into();
        assert!(
            index
                .energy_candidates(&base, &old, &new, (12 * RATE, 180 * RATE, 180.), None)
                .is_empty()
        );
    }

    #[test]
    fn ambiguous_quiet_pickup_needs_strong_change_and_no_confirmed_lead() {
        let grid = Rhythm {
            beat: 50.,
            hits: (0..80).map(|i| i * 50).collect(),
            accents: vec![1.; 80],
        };
        let mut levels = vec![900.; 4000];
        let mut bass = vec![180.; 4000];
        levels[2800..].fill(2000.);
        bass[2800..].fill(1500.);
        let mut index = CueIndex {
            quiet: 0,
            treble: levels.clone(),
            levels,
            bass,
            grids: vec![grid],
            points: vec![],
            energy_points: vec![],
            protected: 0,
            foreground: lead::Foreground::default(),
            first_lead: None,
        };
        assert!(index.can_skip_prefix(2650, 2800, 50.));
        index.first_lead = Some(350);
        assert!(!index.can_skip_prefix(2650, 2800, 50.));
        index.first_lead = None;
        index.levels[200..300].fill(1900.);
        assert!(!index.can_skip_prefix(2650, 2800, 50.));
    }

    #[test]
    fn indexed_pickup_keeps_the_stereo_padding_check_for_a_late_exit() {
        let mut tail = pulses(28, 0);
        tail.truncate(tail.len() - 4 * HOP * FRAME);
        // The extra right-only sound falls below the combined RMS gate.
        // A missed mix must still play it and the following 40 ms release.
        tail.extend([[0; 2], 23i16.to_le_bytes()].concat().repeat(10 * HOP));
        tail.resize(tail.len() + 80 * HOP * FRAME, 0);
        let head = pulses(41, 26);
        let plan = crate::audio::crossfade::render_preview_with_cues(
            &tail,
            &head,
            180.,
            crate::audio::crossfade::CueHints {
                incoming_seconds: 180.,
                deep_entry: true,
                ..Default::default()
            },
            [None, None],
            Some(&CueIndex::new(&head).unwrap()),
        )
        .unwrap();
        assert!(plan.info.get("cue_at").is_some());
        assert!(plan.leading > 19 * RATE);
        assert!(plan.trailing > 80 * HOP);
        assert_eq!(plan.missed_padding, Some(76 * HOP));
    }

    #[test]
    fn extended_local_cue_preserves_pickup_and_selects_real_drop() {
        let tail = pulses(28, 0);
        let head = pulses(41, 26);
        let index = CueIndex::new(&head).expect("a repeated 26 s drop");
        let base = Plan::plain(5 * RATE).unwrap();
        let candidates = index.candidates(&base, &tail, &head, 12 * RATE, 180 * RATE, 180.);
        let chosen = candidates
            .iter()
            .find(|p| p.info["entry_section"] == "drop")
            .expect("at least one beat-verified musical candidate");
        let at = chosen.info["cue_at"].as_f64().unwrap();
        assert!((at - 26.).abs() < 0.1);
        assert!(chosen.offset() > 19. && chosen.offset() < at);
        assert_eq!(chosen.trailing, 0);
        assert!(chosen.info["matched"] == true);
        let mut protected = index;
        protected.protected = 100;
        assert!(
            protected
                .candidates(&base, &tail, &head, 12 * RATE, 180 * RATE, 180.)
                .is_empty()
        );
        let ordinary = crate::audio::crossfade::render_preview(
            &tail,
            &head,
            180.,
            crate::audio::crossfade::CueHints {
                incoming_seconds: 180.,
                ..Default::default()
            },
            [None, None],
        )
        .unwrap();
        let extended = crate::audio::crossfade::render_preview_with_cues(
            &tail,
            &head,
            180.,
            crate::audio::crossfade::CueHints {
                incoming_seconds: 180.,
                deep_entry: true,
                ..Default::default()
            },
            [None, None],
            Some(&CueIndex::new(&head).unwrap()),
        )
        .unwrap();
        eprintln!(
            "synthetic incumbent offset: {}, deep result: {}, cue: {}",
            ordinary.offset(),
            extended.offset(),
            extended.info["cue_at"]
        );
        assert!(extended.offset() > ordinary.offset() + 10.);
        assert!((extended.info["cue_at"].as_f64().unwrap() - 26.).abs() < 0.1);
        let curve = extended.info["envelope"].as_array().unwrap();
        let mid = (26. - extended.offset()) / (extended.frames as f64 / RATE as f64);
        let (swap, _) = curve
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let diff =
                    |v: &serde_json::Value| (v[2].as_f64().unwrap() - v[3].as_f64().unwrap()).abs();
                diff(a).total_cmp(&diff(b))
            })
            .unwrap();
        assert!((swap as f64 / (curve.len() - 1) as f64 - mid).abs() < 0.1);
        let prepared = crate::audio::crossfade::PreparedPair::new(extended, &tail, &head).unwrap();
        let reused = prepared
            .reuse_after_seek(&tail[3 * RATE * FRAME..], &head, 180., 180., None)
            .expect("the same source window retains the selected musical cue");
        assert_eq!(reused.info["cue_at"], prepared.plan.info["cue_at"]);
        assert_eq!(reused.offset(), prepared.plan.offset());
    }

    #[test]
    fn early_drop_can_keep_the_original_music_start() {
        let tail = pulses(28, 0);
        let head = pulses(41, 4);
        let index = CueIndex::new(&head).unwrap();
        let base = Plan::plain(5 * RATE).unwrap();
        let choices = index.candidates(&base, &tail, &head, 12 * RATE, 180 * RATE, 180.);
        assert!(
            choices
                .iter()
                .any(|p| p.offset() < 0.1 && (p.info["cue_at"].as_f64().unwrap() - 4.).abs() < 0.1)
        );
    }

    #[test]
    fn local_grid_uses_measured_hits_after_a_tempo_change() {
        let levels: Vec<_> = (0..4000)
            .map(|i| {
                let (at, beat) = if i < 1400 { (i, 50) } else { (i - 1400, 70) };
                if at % beat < 6 { 4000. } else { 600. }
            })
            .collect();
        let edge = Edge {
            pcm: &[],
            quiet: 0,
            levels: levels.clone(),
            bass: levels.clone(),
            treble: levels,
        };
        let later = local_rhythm(&edge, 1800, 3500).unwrap();
        assert!((later.beat - 70.).abs() < 1.);
        assert!(later.hits.iter().all(|&h| (1800..3500).contains(&h)));
    }

    #[test]
    fn energy_boundary_does_not_require_a_globally_detectable_beat() {
        let levels: Vec<_> = (0..4000)
            .map(|i| if i < 1300 { 500. } else { 1500. })
            .collect();
        let bass: Vec<_> = (0..4000)
            .map(|i| if i < 1300 { 100. } else { 1200. })
            .collect();
        let e = Edge {
            pcm: &[],
            quiet: 0,
            levels,
            bass,
            treble: vec![200.; 4000],
        };
        let found = energy_landmarks(&e);
        assert!(
            found
                .iter()
                .any(|(at, k, _)| at.abs_diff(1300) < 15 && *k == Kind::Drop)
        );
    }

    #[test]
    fn landmarks_require_sustained_bass_and_keep_distinct_candidates() {
        let hits: Vec<_> = (0..4000).step_by(50).collect();
        let grid = Rhythm {
            beat: 50.,
            accents: vec![1.; hits.len()],
            hits,
        };
        let levels: Vec<_> = (0..4000)
            .map(|i| {
                let pulse = if i % 50 < 8 { 2000. } else { 500. };
                pulse * if (1800..2600).contains(&i) { 2. } else { 1. }
            })
            .collect();
        let mut e = Edge {
            pcm: &[],
            quiet: 0,
            levels: levels.clone(),
            bass: levels.clone(),
            treble: levels,
        };
        assert!(
            landmarks(&e, &grid)
                .iter()
                .any(|p| p.0 == 1800 && p.1 == Kind::Drop)
        );
        e.bass[1800..2000].fill(200.);
        assert!(
            !landmarks(&e, &grid)
                .iter()
                .any(|p| p.0 == 1800 && p.1 == Kind::Drop)
        );
    }
    #[test]
    fn later_drop_is_a_distinct_candidate_and_does_not_skip_the_intro() {
        let tail = pulses(28, 0);
        let head = pulses(41, 3);
        let mut index = CueIndex::new(&head).unwrap();
        index.points.clear();
        index.energy_points = vec![(100, Kind::Drop, 1.5), (300, Kind::Drop, 1.4)];
        index.first_lead = None;
        let mut base = Plan::plain(2 * RATE).unwrap();
        base.info["cue_at"] = 1.0.into();
        let found = index
            .later_candidate(&base, &tail, &head, (12 * RATE, 180 * RATE, 180.), &[1.0])
            .expect("a second entrance after the first cue");
        assert_eq!(found.leading, base.leading);
        assert_eq!(found.info["cue_at"], 3.0);
        assert_eq!(found.info["cue_followup"], true);
        assert_eq!(found.info["matched"], false);
        assert!(
            index
                .later_candidate(
                    &base,
                    &tail,
                    &head,
                    (12 * RATE, 180 * RATE, 180.),
                    &[1.0, 3.0]
                )
                .is_none()
        );
        base.info["matched"] = true.into();
        assert!(
            index
                .later_candidate(&base, &tail, &head, (12 * RATE, 180 * RATE, 180.), &[1.0])
                .is_none()
        );
    }

    #[test]
    fn compressed_drop_changes_bass_share_without_a_loudness_jump() {
        let mut bass = vec![500.; 4000];
        bass[1800..].fill(875.);
        let mut edge = Edge {
            pcm: &[],
            quiet: 0,
            levels: vec![1800.; 4000],
            bass,
            treble: vec![400.; 4000],
        };
        assert!(
            energy_landmarks(&edge)
                .iter()
                .any(|(at, k, _)| *k == Kind::Drop && at.abs_diff(1800) < 20)
        );
        edge.bass[1840..].fill(500.);
        assert!(
            !energy_landmarks(&edge)
                .iter()
                .any(|(at, k, _)| *k == Kind::Drop && at.abs_diff(1800) < 20)
        );
    }
    #[test]
    fn later_drop_can_use_the_last_half_of_existing_overlap_without_new_trim() {
        let tail = pulses(28, 0);
        let head = pulses(41, 5);
        let mut index = CueIndex::new(&head).unwrap();
        index.points.clear();
        index.energy_points = vec![(550, Kind::Drop, 1.5)];
        index.first_lead = None;
        let mut base = Plan::plain(8 * RATE).unwrap();
        base.info["cue_at"] = 3.0.into();
        let found = index
            .later_candidate(&base, &tail, &head, (12 * RATE, 180 * RATE, 180.), &[3.0])
            .expect("a 5.5 second drop fits within the existing overlap");
        assert_eq!(found.leading, base.leading);
        assert_eq!(found.frames, base.frames);
        assert_eq!(found.info["cue_at"], 5.5);
        assert_eq!(found.info["matched"], false);
    }
    #[test]
    fn bass_anchor_uses_a_drop_inside_the_existing_source_window() {
        let head = pulses(41, 4);
        let mut index = CueIndex::new(&head).unwrap();
        index.points.clear();
        index.energy_points = vec![(400, Kind::Drop, 1.8), (1800, Kind::Drop, 2.0)];
        let mut base = Plan::plain(8 * RATE).unwrap();
        base.info["bass"] = true.into();
        assert_eq!(index.drop_anchor(&base), Some(4.0));
        base.info["matched"] = true.into();
        assert_eq!(index.drop_anchor(&base), None);
    }
}
