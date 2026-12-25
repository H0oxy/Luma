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

pub(crate) struct CueIndex {
    quiet: usize,
    levels: Vec<f32>,
    bass: Vec<f32>,
    treble: Vec<f32>,
    grids: Vec<Rhythm>,
    points: Vec<(usize, Kind, f32, usize)>,
    protected: usize,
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
                (300..=3200).contains(&at)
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
        points.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut unique: Vec<(usize, Kind, f32, usize)> = vec![];
        for point in points {
            if unique
                .iter()
                .any(|p| p.1 == point.1 && p.0.abs_diff(point.0) <= 10)
            {
                continue;
            }
            unique.push(point);
            if unique.len() == 8 {
                break;
            }
        }
        if unique.is_empty() {
            return None;
        }
        let protected = lead::protected_prefix(&edge);
        Some(Self {
            quiet: edge.quiet,
            levels: edge.levels,
            bass: edge.bass,
            treble: edge.treble,
            grids,
            points: unique,
            protected,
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

    // Only repeated material may be passed over. A later landmark does
    // not by itself authorize dropping a unique opening or a lead.
    fn repeat_prefix(&self, skip: usize, beat: f64) -> bool {
        if skip > self.protected || skip < 150 {
            return false;
        }
        [4., 8., 16.].into_iter().any(|beats| {
            let period = (beats * beat).round() as usize;
            period >= 100
                && skip >= period
                && skip + period + 2 <= self.levels.len()
                && [&self.levels, &self.bass, &self.treble]
                    .into_iter()
                    .filter(|s| entrance::similar(s, skip, period, 0.12, 0.64))
                    .nth(1)
                    .is_some()
        })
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
        let Some(a) = old
            .rhythm()
            .filter(Rhythm::steady)
            .or_else(|| local_rhythm(&old, n.saturating_sub(1600), n))
        else {
            return vec![];
        };
        if old.quiet != 0 {
            return vec![];
        }
        let incoming_frames = (incoming * RATE as f64) as usize;
        let mut ranked = vec![];
        for &(y, kind, strength, grid) in &self.points {
            let b = &self.grids[grid];
            if !(300..=3200).contains(&y) || !can_retime(a.beat, b.beat) {
                continue;
            }
            // Give the new section its pickup; start the decoder before
            // the musical landmark instead of cutting on the drop itself.
            for beats in [4., 8., 16.] {
                let half = (beats * a.beat / 2.).round() as usize;
                if half >= n || half < 75 {
                    continue;
                }
                let near = n - half;
                for &x in &a.hits {
                    if x.abs_diff(near) as f64 > a.beat * 0.26 || x >= n {
                        continue;
                    }
                    let source = 2 * (n - x) * HOP;
                    let frames =
                        (source as f64 * b.beat / a.beat / HOP as f64).round() as usize * HOP;
                    let source = if source.abs_diff(frames) < RATE / 40 {
                        frames
                    } else {
                        source
                    };
                    if source.max(frames) > max
                        || frames < 2 * RATE
                        || source > duration.saturating_sub(base.trailing) / 3
                        || source > n * HOP
                        || source + RATE / 2 > n * HOP
                    {
                        continue;
                    }
                    let span = frames / HOP;
                    let before = if kind == Kind::Lead {
                        span.saturating_sub(65)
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
                    if leading > 24 * RATE
                        || leading > incoming_frames / 6
                        || skip + span + 100 > self.levels.len()
                        || leading + 3 * frames > incoming_frames
                        || (extra_cut
                            && (leading <= base.leading + RATE
                                || !self.repeat_prefix(skip, b.beat)))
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
                            accent_error(&a, b, x, y, n - source / HOP..n, skip..skip + span)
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
                                cut: 0,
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
                    let outgoing_change =
                        rms(&old.levels[x..]) / rms(&old.levels[n - source / HOP..x]).max(100.);
                    let score = strength + fit
                        - 0.22 * outgoing_change
                        - leading as f32 / RATE as f32 * 0.026;
                    ranked.push((score, y, kind, frames, skip, join, cue, grid));
                }
            }
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut selected = vec![];
        let mut last_point = None;
        for (_, y, kind, frames, skip, join, cue, grid) in ranked.into_iter().take(4) {
            let b = &self.grids[grid];
            if selected.len() >= 2 {
                break;
            }
            if last_point.is_some_and(|p: usize| p.abs_diff(y) < 75) {
                continue;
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
                if dj::verified_sync(&mut plan, &old, &shifted).is_none() {
                    continue;
                }
            }
            plan.trailing += base.trailing;
            plan.info["outro"] = (plan.trailing as f64 / RATE as f64).into();
            plan.info["musical_entry"] = true.into();
            plan.info["entry_section"] = kind.name().into();
            plan.info["cue_at"] = ((self.quiet + y * HOP) as f64 / RATE as f64).into();
            last_point = Some(y);
            selected.push(plan);
        }
        selected
    }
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
        if !(300..=3200).contains(&at) || at < span || at + 2 * span >= n {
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
        } else if dj::phase(grid, at as f64, bar) == Some(0) {
            let upper = rms(&e.treble[at..at + span]) / rms(&e.treble[at - span..at]).max(50.);
            if (upper > 1.3 || level > 1.3 || low > 1.3) && attack > 1.15 {
                result.push((at, Kind::Phrase, 0.65 + 0.15 * upper.min(2.)));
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
}
