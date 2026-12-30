//! Additional, bounded DJ candidates. The existing plan owns all source
//! cuts; these alternatives only move the overlap within those exact edges.
use super::{
    Blend, Edge, HOP, Plan, RATE, Rhythm, Style, accent_error, can_retime, phrase::Join, rms,
    tempo_distance,
};
use crate::audio::{
    FRAME,
    crossfade::{TAIL_SECONDS, dynamics, head_bytes, strategy},
    normalize::Level,
};

#[derive(Clone, Copy, Debug)]
struct Window {
    source: usize,
    frames: usize,
    center: f32,
    synced: bool,
    beats: usize,
}

impl Window {
    fn from_plan(p: &Plan) -> Self {
        let center = p.info["pivot"].as_f64().unwrap_or(0.5)
            + p.info["bass_width"].as_f64().unwrap_or(0.) * 0.5;
        Self {
            source: p.source_frames(),
            frames: p.frames,
            center: center.clamp(0.15, 0.85) as f32,
            synced: p.info["matched"] == true,
            beats: 0,
        }
    }
}

// Infer a *possible* four-beat bar from repeated accent evidence, not from
// the first detected hit. A uniform beat or two equally strong phases is
// deliberately unmetered; we must not claim a musical downbeat there.
pub(super) fn bar_phase(r: &Rhythm) -> Option<usize> {
    let origin = *r.hits.first()? as f64;
    let mut sum = [0f32; 4];
    let mut count = [0; 4];
    for (&at, &accent) in r.hits.iter().zip(&r.accents) {
        let beat = (at as f64 - origin) / r.beat;
        if (beat - beat.round()).abs() > 0.09 {
            continue;
        }
        let i = beat.round() as usize % 4;
        sum[i] += accent;
        count[i] += 1;
    }
    if count.iter().any(|&n| n < 3) {
        return None;
    }
    let mean: [f32; 4] = std::array::from_fn(|i| sum[i] / count[i] as f32);
    let mut order = [0usize, 1, 2, 3];
    order.sort_by(|&a, &b| mean[b].total_cmp(&mean[a]));
    (mean[order[0]] > 1.18 * mean[order[1]].max(0.05)).then_some(order[0])
}

pub(super) fn phase(r: &Rhythm, at: f64, bar: Option<usize>) -> Option<usize> {
    let n = ((at - *r.hits.first()? as f64) / r.beat).round() as i64;
    Some((n - bar? as i64).rem_euclid(4) as usize)
}

fn nearest(r: &Rhythm, t: f64) -> Option<(usize, f32)> {
    let i = r.hits.partition_point(|&h| (h as f64) < t);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|i| Some((*r.hits.get(i)?, *r.accents.get(i)?)))
        .min_by(|a, b| (a.0 as f64 - t).abs().total_cmp(&(b.0 as f64 - t).abs()))
}

struct Pair<'a> {
    a: &'a Rhythm,
    b: &'a Rhythm,
    end: usize,
    bars: [Option<usize>; 2],
}

impl Pair<'_> {
    // All coordinates are in the measured 10 ms grid. The outgoing
    // duration can differ after pitch-preserving stretch.
    fn cost(&self, w: Window) -> f32 {
        let source = w.source as f64 / HOP as f64;
        let len = w.frames as f64 / HOP as f64;
        let start = self.end as f64 - source;
        let speed = source / len;
        let at = len * f64::from(w.center);
        let x = start + at * speed;
        let y = at;
        let old = nearest(self.a, x);
        let new = nearest(self.b, y);
        let mut clash = 0.;
        let mut weight = 0.;
        // Penalize double/misaligned attacks only where both sources
        // still have low-end authority. This allows a tempo relay when
        // trying to keep both drum patterns would sound worse.
        for (&hit, &accent) in self.a.hits.iter().zip(&self.a.accents) {
            let t = (hit as f64 - start) / speed;
            if t < 0. || t >= len {
                continue;
            }
            let width = if w.synced {
                self.b.beat * 1.3
            } else {
                self.b.beat * 0.65
            };
            let gain = (1. - ((t - at).abs() / width).min(1.)) as f32;
            if gain <= 0. {
                continue;
            }
            if let Some((other, strength)) = nearest(self.b, t) {
                if other as f64 >= len {
                    continue;
                }
                let delta = (other as f64 - t).abs();
                let audibility = gain * accent.min(strength).max(0.1);
                // Twenty milliseconds is not an extra rhythmic event.
                clash += audibility * ((delta - 2.).max(0.) / (0.32 * self.b.beat)).min(1.) as f32;
                weight += audibility;
            }
        }
        let phase_cost = old.zip(new).map_or(0., |((l, _), (r, _))| {
            let a = phase(self.a, l as f64, self.bars[0]);
            let b = phase(self.b, r as f64, self.bars[1]);
            match (a, b) {
                (Some(0), Some(0)) => 0.,
                (Some(a), Some(b)) if a == b => 0.32,
                (Some(_), Some(_)) if w.synced => 0.8,
                (_, Some(b)) if b != 0 => 0.3,
                _ => 0.,
            }
        });
        let timing = if w.synced {
            old.zip(new).map_or(0.7, |((l, _), (r, _))| {
                (((l as f64 - start) / speed - r as f64).abs() / (0.35 * self.b.beat)).min(1.)
                    as f32
            })
        } else {
            // In the relay count the audible old beat before the
            // handoff, and the first incoming beat after it. Avoid
            // a conspicuously short/long rhythmic interval.
            let before = self
                .a
                .hits
                .iter()
                .rev()
                .find(|&&h| (h as f64) < x)
                .map(|&h| (h as f64 - start) / speed);
            let after = self
                .b
                .hits
                .iter()
                .find(|&&h| (h as f64) >= y - 2.)
                .map(|&h| h as f64);
            before.zip(after).map_or(0.5, |(l, r)| {
                let period = (self.a.beat / speed + self.b.beat) * 0.5;
                ((r - l - period).abs() / period).min(1.) as f32
            })
        };
        0.9 * clash / weight.max(0.25) + 0.7 * timing + phase_cost
    }

    fn windows(&self, max: usize, available: usize) -> Vec<(f32, Window)> {
        let synced = can_retime(self.a.beat, self.b.beat);
        // Honest half/double-tempo pairs retain the existing strategy.
        if !synced && tempo_distance(self.a.beat, self.b.beat) <= 0.08 {
            return vec![];
        }
        let speed = if synced {
            self.a.beat / self.b.beat
        } else {
            1.
        };
        let mut best = [None; 4];
        let end = self.end * HOP;
        let count: &[f64] = if synced {
            if self.bars.iter().all(Option::is_some) {
                &[4., 8., 16., 32.]
            } else {
                &[4., 8., 16.]
            }
        } else {
            &[2.5, 4., 5.]
        };
        // At most the hits in the bounded PCM edges, never all songs.
        for &y in &self.b.hits {
            if y * HOP > max * 3 / 4 {
                break;
            }
            for &x in self.a.hits.iter().rev() {
                if x * HOP >= end {
                    continue;
                }
                if end - x * HOP > max {
                    break;
                }
                let gap = if synced {
                    0.
                } else {
                    (self.a.beat + self.b.beat) * 0.44
                };
                if y as f64 <= gap {
                    continue;
                }
                let source = (end as f64 - x as f64 * HOP as f64
                    + (y as f64 - gap) * HOP as f64 * speed)
                    .round() as usize;
                let frames = (source as f64 / speed).round() as usize;
                if source.min(frames) < 2 * RATE
                    || source.max(frames) > max
                    || source > end
                    || frames + RATE / 5 > available
                {
                    continue;
                }
                let center = (y * HOP) as f32 / frames as f32;
                if !(0.3..=0.7).contains(&center) {
                    continue;
                }
                let units = if synced {
                    frames as f64 / (self.b.beat * HOP as f64)
                } else {
                    frames as f64 / RATE as f64
                };
                let k = (0..count.len())
                    .min_by(|&i, &j| {
                        (units - count[i])
                            .abs()
                            .total_cmp(&(units - count[j]).abs())
                    })
                    .unwrap();
                if (units - count[k]).abs() > if synced { 1.1 } else { 0.65 } {
                    continue;
                }
                // Only a genuinely metered eight-bar candidate can exceed
                // the ordinary twelve-second ceiling; keep recovery context.
                if source.max(frames) > crate::audio::crossfade::MAX_SECONDS as usize * RATE
                    && (count[k] != 32.
                        || !synced
                        || frames + RATE > available
                        || phase(self.a, x as f64, self.bars[0]) != Some(0)
                        || phase(self.b, y as f64, self.bars[1]) != Some(0))
                {
                    continue;
                }
                let mut score = ((units - count[k]).abs() * 0.12) as f32;
                if synced {
                    let Some(error) = accent_error(
                        self.a,
                        self.b,
                        x,
                        y,
                        (end - source) / HOP..self.end,
                        0..frames.div_ceil(HOP),
                    ) else {
                        continue;
                    };
                    score += 0.45 * error;
                }
                let w = Window {
                    source,
                    frames,
                    center,
                    synced,
                    beats: if synced { count[k] as usize } else { 0 },
                };
                score += self.cost(w);
                if best[k].is_none_or(|(old, _)| score < old) {
                    best[k] = Some((score, w));
                }
            }
        }
        best.into_iter().flatten().collect()
    }
}

// Local pitch-class fingerprint, not a key guess. At most one small
// analysis per half second for the two existing PCM edges. A noisy or
// phase-cancelled block is unknown, not "incompatible".
type Pitch = [f32; 12];
const BLOCK: usize = RATE / 2;
fn pitches(pcm: &[[u8; FRAME]]) -> Vec<Option<Pitch>> {
    const DECIMATE: usize = 11;
    const N: usize = BLOCK / DECIMATE;
    let rate = RATE as f32 / DECIMATE as f32;
    let coef: [f32; 36] = std::array::from_fn(|i| {
        let hz = 130.8128 * 2f32.powf(i as f32 / 12.);
        2. * (std::f32::consts::TAU * hz / rate).cos()
    });
    let hann: Vec<_> = (0..N)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
        .collect();
    pcm.as_chunks::<BLOCK>()
        .0
        .iter()
        .map(|block| {
            let mut values: Vec<f32> = block
                .as_chunks::<DECIMATE>()
                .0
                .iter()
                .map(|frames| {
                    frames
                        .iter()
                        .map(|&[a, b, c, d]| {
                            f32::from(i16::from_le_bytes([a, b]))
                                + f32::from(i16::from_le_bytes([c, d]))
                        })
                        .sum::<f32>()
                        / (2. * DECIMATE as f32)
                })
                .collect();
            let mean = values.iter().sum::<f32>() / N as f32;
            for (x, w) in values.iter_mut().zip(&hann) {
                *x = (*x - mean) * w;
            }
            let energy = values.iter().map(|v| v * v).sum::<f32>();
            if energy < N as f32 * 80. * 80. {
                return None;
            }
            let mut pitch = [0f32; 12];
            for (i, k) in coef.into_iter().enumerate() {
                let (mut a, mut b) = (0f32, 0f32);
                for &v in &values {
                    (a, b) = (v + k * a - b, a);
                }
                pitch[i % 12] += (a * a + b * b - k * a * b).max(0.);
            }
            let peak = pitch.iter().copied().fold(0., f32::max);
            let total = pitch.iter().sum::<f32>();
            if peak < 0.018 * N as f32 * energy || peak < 0.18 * total {
                return None;
            }
            Some(pitch.map(|v| v / total))
        })
        .collect()
}
fn tension(a: &Pitch, b: &Pitch) -> f32 {
    let mut risk = 0.;
    for (i, &p) in a.iter().enumerate() {
        for d in [1, 6, 11] {
            risk += p * b[(i + d) % 12];
        }
    }
    risk
}
fn harmony(old: &[Option<Pitch>], new: &[Option<Pitch>], end: usize, w: Window) -> Option<f32> {
    let count = w.frames / BLOCK;
    let mut cost = 0.;
    let mut supported = 0;
    for i in 0..count {
        let t = (i as f32 + 0.5) * BLOCK as f32 / w.frames as f32;
        let from = (end - w.source + (w.source as f32 * t) as usize) / BLOCK;
        let a = old.get(from).and_then(Option::as_ref);
        let b = new.get(i).and_then(Option::as_ref);
        if let Some((a, b)) = a.zip(b) {
            let weight = (1. - (t - w.center).abs() * 2.).max(0.);
            cost += weight * tension(a, b) * 0.5;
            supported += 1;
        }
    }
    // A window with no tonal evidence cannot win merely because it
    // has fewer measurable notes. Estimate only with majority support.
    (supported >= 3 && supported * 2 >= count).then(|| cost * count as f32 / supported as f32)
}

// Compare tonal tension over the exact source windows of a new entry.
// Unknown pitch is not evidence that a different cue is harmonically better.
pub(in crate::audio::crossfade) fn cue_harmony(
    plan: &Plan,
    tail: &[u8],
    head: &[u8],
) -> Option<f32> {
    let source = plan.source_frames();
    let end = tail.len().checked_sub(plan.trailing * FRAME)?;
    let begin = end.checked_sub(source * FRAME)?;
    let old = pitches(tail.get(begin..end)?.as_chunks::<FRAME>().0);
    let new = pitches(
        head.get(plan.leading * FRAME..(plan.leading + plan.frames) * FRAME)?
            .as_chunks::<FRAME>()
            .0,
    );
    harmony(&old, &new, source, Window::from_plan(plan))
        .map(|cost| cost / (plan.frames / BLOCK).max(1) as f32)
}

// Compare tonal bodies on either side of the actual overlap, not just
// the simultaneous fragments. Use a short measured bar when available;
// unknown or percussion-only pitch is neutral, never evidence of a match.
pub(in crate::audio::crossfade) fn phrase_context(
    plan: &Plan,
    tail: &[u8],
    head: &[u8],
) -> Option<f32> {
    let span = |key| {
        let seconds = plan.info[key]
            .as_f64()
            .filter(|v| (55. ..=240.).contains(v))
            .map_or(3., |bpm| (240. / bpm).clamp(1.5, 3.5));
        (seconds * RATE as f64) as usize / BLOCK * BLOCK
    };
    let old_end = (tail.len() / FRAME).checked_sub(plan.target())?;
    let new_start = plan.leading + plan.frames;
    let old_begin = old_end.saturating_sub(span("bpm_out"));
    let new_end = (new_start + span("bpm_in")).min(head.len() / FRAME);
    let body = |pcm: &[u8]| {
        let notes = pitches(pcm.as_chunks::<FRAME>().0);
        let mut sum = [0f32; 12];
        let mut count = 0;
        for pitch in notes.iter().flatten() {
            for (a, &b) in sum.iter_mut().zip(pitch) {
                *a += b;
            }
            count += 1;
        }
        (count >= 3 && count * 2 >= notes.len()).then(|| sum.map(|v| v / count as f32))
    };
    let a = body(tail.get(old_begin * FRAME..old_end * FRAME)?)?;
    let b = body(head.get(new_start * FRAME..new_end * FRAME)?)?;
    Some(tension(&a, &b))
}

// Confirm that the actual stretched PCM still shares attacks with
// the incoming recording. Tempo metadata alone cannot mark a match.
pub(super) fn verified_sync(
    plan: &mut Plan,
    old: &Edge<'_>,
    incoming: &Rhythm,
    cut: usize,
) -> Option<f32> {
    let source = plan.source_frames();
    let bytes: &[u8] = if let Some((_, pcm)) = &mut plan.retimed {
        pcm.make_contiguous()
    } else {
        // The dry source is already stereo and frame aligned.
        let end = old.pcm.len().checked_sub(cut)?;
        let raw = old.pcm.get(end.checked_sub(source)?..end)?;
        raw.as_flattened()
    };
    let measured = Edge::new(bytes, true, 0)?;
    let pulse = measured.rhythm()?;
    let limit = plan.frames as f64 / HOP as f64;
    let offset = measured.quiet / HOP;
    let mut errors = vec![];
    let mut first = usize::MAX;
    let mut last = 0;
    let mut total = 0;
    for &hit in &pulse.hits {
        let hit = hit + offset;
        if hit as f64 >= limit {
            continue;
        }
        total += 1;
        if let Some((other, _)) = nearest(incoming, hit as f64)
            && (other as f64) < limit
            && hit.abs_diff(other) <= 3
        {
            errors.push(hit.abs_diff(other));
            first = first.min(hit);
            last = last.max(hit);
        }
    }
    if errors.len() < 3 || errors.len() * 3 < total * 2 || last - first < plan.frames / (3 * HOP) {
        return None;
    }
    errors.sort_unstable();
    let median = errors[errors.len() / 2];
    (median <= 2).then_some(median as f32 * 10.)
}

// A fade, change of instruments or a quiet pickup can hide a pulse
// across the full window. Retry only near the real boundary. Keep measured
// hits in source coordinates; the later stereo trial still verifies sync.
pub(super) fn boundary_grid(edge: &Edge<'_>, head: bool) -> Option<Rhythm> {
    edge.rhythm().filter(Rhythm::steady).or_else(|| {
        for hops in [1200, 800, 1600] {
            let n = edge.levels.len();
            if n < hops {
                continue;
            }
            let start = if head { 0 } else { n - hops };
            let end = start + hops;
            let Some(mut grid) = super::edge_rhythm(
                &edge.levels[start..end],
                &edge.bass[start..end],
                &edge.treble[start..end],
            )
            .filter(Rhythm::steady) else {
                continue;
            };
            let distance = if head {
                grid.hits[0]
            } else {
                hops - grid.hits.last().copied()?
            };
            if distance as f64 > 2.5 * grid.beat {
                continue;
            }
            for hit in &mut grid.hits {
                *hit += start;
            }
            return Some(grid);
        }
        None
    })
}

pub(in crate::audio::crossfade) fn choose(
    base: &Plan,
    tail: &[u8],
    head: &[u8],
    max: usize,
    length: usize,
    incoming: f64,
    levels: &(Option<Level>, Option<Level>),
) -> Option<Plan> {
    // Existing verified vocal/phrase/drum/reference decisions already own
    // musical timing. Never disturb them or invent a new trim.
    if base.frames < 2 * RATE
        || base.target() + 3 * RATE > tail.len() / FRAME
        || base.info["simple"] == true
        || base.info.get("vocal_after").is_some()
        || base.info.get("loop_beats").is_some()
        || base.info.get("mix_reference").is_some()
        || matches!(
            base.info["style"].as_str(),
            Some("drums" | "phrase" | "lead" | "overlap")
        )
        || base.info["volume_mode"] == "carry"
    {
        return None;
    }
    let end = tail.len().checked_sub(base.trailing * FRAME)?;
    let start = end.saturating_sub(head_bytes(TAIL_SECONDS));
    let old = Edge::new(&tail[start..end], false, 0)?;
    let new = Edge::new(head.get(base.leading * FRAME..)?, true, 0)?;
    if old.quiet != 0
        || new.quiet != 0
        || old.pcm.len() < base.source_frames()
        || new.pcm.len() < base.frames
    {
        return None;
    }
    let a = boundary_grid(&old, false);
    let b = boundary_grid(&new, true);
    #[cfg(test)]
    if std::env::var_os("LUMA_SPECTRAL_TRACE").is_some() {
        println!(
            "  boundary grids: {:?} -> {:?}",
            a.as_ref().map(Rhythm::bpm),
            b.as_ref().map(Rhythm::bpm)
        );
    }
    let pair = a.as_ref().zip(b.as_ref()).map(|(a, b)| Pair {
        a,
        b,
        end: old.levels.len(),
        bars: [bar_phase(a), bar_phase(b)],
    });
    let max = max
        .min(length.saturating_sub(base.trailing) / 3)
        .min(if incoming > 0. {
            ((incoming * RATE as f64) as usize).saturating_sub(base.leading) / 3
        } else {
            base.frames
        })
        .min((tail.len() / FRAME).saturating_sub(base.trailing + 3 * RATE));
    let mut windows = pair
        .as_ref()
        .map_or_else(Vec::new, |p| p.windows(max, new.pcm.len()));
    let harmonic_only =
        windows.is_empty() && base.frames >= 4 * RATE && base.info["matched"] != true;
    if windows.is_empty() && !harmonic_only {
        return None;
    }
    // No pitch scan outside the union of possible overlaps. In the
    // outgoing PCM round the first block backwards, preserving its clock.
    let scan = windows
        .iter()
        .map(|(_, w)| w.source)
        .max()
        .unwrap_or(0)
        .max(base.source_frames())
        .saturating_add(2 * HOP);
    let pitch_start = old.pcm.len().saturating_sub(scan).div_euclid(BLOCK) * BLOCK;
    let old_pitch = pitches(&old.pcm[pitch_start..]);
    let scan_in = windows
        .iter()
        .map(|(_, w)| w.frames)
        .max()
        .unwrap_or(0)
        .max(base.frames)
        .saturating_add(2 * HOP);
    let new_pitch = pitches(&new.pcm[..new.pcm.len().min(scan_in)]);
    let pitch_end = old.pcm.len() - pitch_start;
    let base_window = Window::from_plan(base);
    let base_harmony = harmony(&old_pitch, &new_pitch, pitch_end, base_window);
    if harmonic_only {
        if base_harmony.is_none_or(|risk| risk < 0.7) {
            return None;
        }
        // Unmetered pitched material: shorten overlapping harmonies
        // without guessing a pulse or sacrificing any source frames.
        windows = [5 * RATE, 4 * RATE, 5 * RATE / 2]
            .into_iter()
            .filter(|&n| n + RATE / 3 < base.frames && n <= max && n + RATE / 5 <= new.pcm.len())
            .map(|n| {
                (
                    0.,
                    Window {
                        source: n,
                        frames: n,
                        center: 0.5,
                        synced: false,
                        beats: 0,
                    },
                )
            })
            .collect();
    }
    let tonal = |w: Window| {
        base_harmony.map_or(0., |original| {
            1.2 * harmony(&old_pitch, &new_pitch, pitch_end, w).unwrap_or(original)
        })
    };
    let musical = |w: Window| {
        (if harmonic_only {
            0.
        } else {
            pair.as_ref().map_or(0., |p| p.cost(w))
        }) + tonal(w)
    };
    let initial = musical(base_window);
    for (score, w) in &mut windows {
        *score += tonal(*w);
    }
    windows.sort_by(|a, b| a.0.total_cmp(&b.0));
    if harmonic_only && windows.len() > 2 {
        let shortest = (0..windows.len())
            .min_by_key(|&i| windows[i].1.frames)
            .unwrap();
        windows.remove(shortest);
    }

    // Only the two strongest cheap candidates reach the stereo mixer.
    let candidates = windows
        .into_iter()
        .filter_map(|(_, mut w)| {
            if base.info["matched"] == true && !w.synced {
                return None;
            }
            if w.source.abs_diff(base.source_frames()) < RATE / 20
                && w.frames.abs_diff(base.frames) < RATE / 20
                && (w.center - Window::from_plan(base).center).abs() < 0.04
            {
                return None;
            }
            if w.synced {
                // Refine the chosen attacks at PCM resolution without changing
                // any source cut or allowing unsupported tempo correction.
                let x = (old.pcm.len() as f64 - w.source as f64
                    + f64::from(w.center) * w.source as f64)
                    / HOP as f64;
                let y = f64::from(w.center) * w.frames as f64 / HOP as f64;
                if let Some((left, right)) = a
                    .as_ref()
                    .zip(b.as_ref())
                    .and_then(|(a, b)| nearest(a, x).zip(nearest(b, y)))
                    && let Some((l, r)) = old.attack(left.0).zip(new.attack(right.0))
                {
                    let speed = w.source as f64 / w.frames as f64;
                    let shift = (r as f64 * speed).round() as isize - l as isize;
                    if let Some(source) = w.source.checked_add_signed(shift) {
                        let frames = (source as f64 / speed).round() as usize;
                        if source.min(frames) >= 2 * RATE
                            && source.max(frames) <= max
                            && (source.max(frames)
                                <= crate::audio::crossfade::MAX_SECONDS as usize * RATE
                                || w.beats == 32)
                            && source <= old.pcm.len()
                            && frames + RATE / 5 <= new.pcm.len()
                        {
                            w.source = source;
                            w.frames = frames;
                            w.center = (right.0 * HOP + r) as f32 / frames as f32;
                        }
                    }
                }
            }
            let score = musical(w);
            let level_a = rms(&old.levels[old.levels.len() - w.source / HOP..]);
            let level_b = rms(&new.levels[..w.frames / HOP]);
            let balance = level_a.min(level_b) / level_a.max(level_b).max(1.);
            let width = (0.38 * b.as_ref().map_or(50., |b| b.beat) as f32 * HOP as f32
                / w.frames as f32)
                .min(0.14);
            let join = Join {
                cut: 0,
                skip: 0,
                frames: w.frames,
                source: w.source,
                blend: (!harmonic_only).then_some(Blend {
                    style: if w.synced {
                        Style::Phrase
                    } else {
                        Style::Highpass
                    },
                    center: w.center,
                    width,
                    balance: [balance; 2],
                }),
            };
            let mut p = Plan::compose(
                &old,
                &new,
                (a.clone(), b.clone()),
                (w.frames, w.synced),
                Some(join),
                None,
                None,
            )?;
            if w.synced {
                // Both recorded attack patterns are now aligned. Keep the
                // broad gain crossfade smooth, handing only part of the low
                // band over at the selected beat instead of stacking a
                // second strong filter sweep on the musical phrase.
                p.curve = Plan::plain(w.frames)?.curve;
                let n = p.curve.len() - 1;
                let pivot = w.center - width * 0.5;
                for (i, [a, b, x, y]) in p.curve.iter_mut().enumerate() {
                    let t = i as f32 / n as f32;
                    let k = ((t - pivot) / width + 0.5).clamp(0., 1.);
                    let low = k * k * (3. - 2. * k);
                    *x = 0.65 * (*a - (1. - low)).max(0.);
                    *y = 0.65 * (*b - low).max(0.);
                }
                p.sweep = None;
                p.info["volume_mode"] = "phrase".into();
                p.info["eq_mode"] = (if pivot < 0.38 {
                    "early"
                } else if pivot > 0.62 {
                    "late"
                } else {
                    "middle"
                })
                .into();
                p.info.as_object_mut()?.remove("filter_mode");
            }
            if harmonic_only {
                // A flat, constant-power exchange is the safest way
                // to shorten overlapping harmonies without inventing
                // a rhythm, bass movement or spectral effect.
                p.curve = Plan::plain(w.frames)?.curve;
                p.sweep = None;
                p.beat_frames = None;
                p.center_beat = None;
                p.info["bass"] = false.into();
                p.info["style"] = "smooth".into();
                p.info.as_object_mut()?.remove("pivot");
                p.info.as_object_mut()?.remove("bass_width");
            }
            p.leading = base.leading;
            p.trailing = base.trailing;
            p.info["intro"] = p.offset().into();
            p.info["outro"] = (p.trailing as f64 / RATE as f64).into();
            p.info["dj_strategy"] = (if w.synced {
                "phrase"
            } else if harmonic_only {
                "harmonic"
            } else {
                "relay"
            })
            .into();
            if w.synced {
                p.info["dj_beats"] = w.beats.into();
            }
            if w.synced {
                let incoming_grid = b.as_ref()?;
                let error = verified_sync(&mut p, &old, incoming_grid, 0)?;
                p.center_beat = Some((
                    w.center,
                    incoming_grid.beat as f32 * HOP as f32 / w.frames as f32,
                ));
                p.info["dj_sync_error_ms"] = error.into();
            }
            if !harmonic_only && !w.synced {
                strategy::arrange(&mut p, tail, head);
            }
            // A tempo relay or quiet tonal exchange never stretches or
            // loops the outgoing material.
            if !w.synced && p.retimed.is_some() {
                return None;
            }

            dynamics::adapt(&mut p, tail, head, levels.0.clone(), levels.1.clone());
            Some((score, p))
        })
        .take(2);
    strategy::best_dj(base, initial, candidates, tail, head, levels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundary_grid_recovers_a_local_pulse_in_a_changing_tail() {
        let levels: Vec<_> = (0..2800)
            .map(|i| {
                if i < 1600 {
                    // A changing earlier passage does not define the handoff.
                    let at = i % (50 + i / 160);
                    if at < 4 { 2500. } else { 350. }
                } else if (i - 1600) % 41 < 5 {
                    3500.
                } else {
                    500.
                }
            })
            .collect();
        let edge = Edge {
            pcm: &[],
            quiet: 0,
            levels: levels.clone(),
            bass: levels.clone(),
            treble: levels,
        };
        let grid = boundary_grid(&edge, false).unwrap();
        assert!((grid.beat - 41.).abs() < 1.);
        assert!(grid.hits.iter().any(|&h| h > 2700));
    }

    fn grid(period: f64, first: usize, n: usize, metered: bool) -> Rhythm {
        Rhythm {
            beat: period,
            hits: (0..n)
                .map(|i| (first as f64 + i as f64 * period).round() as usize)
                .collect(),
            accents: (0..n)
                .map(|i| if !metered || i % 4 == 0 { 1. } else { 0.35 })
                .collect(),
        }
    }
    #[test]
    fn only_a_repeated_accent_can_establish_a_bar() {
        assert_eq!(bar_phase(&grid(50., 13, 32, true)), Some(0));
        assert_eq!(bar_phase(&grid(50., 13, 32, false)), None);
        assert_eq!(bar_phase(&grid(50., 13, 8, true)), None);
    }
    #[test]
    fn bounded_windows_sync_nearby_tempos_and_relay_incompatible_ones() {
        let a = grid(6000. / 145., 15, 60, true);
        for (bpm, synced) in [(140., true), (105., false)] {
            let b = grid(6000. / bpm, 25, 45, true);
            let pair = Pair {
                a: &a,
                b: &b,
                end: 2500,
                bars: [bar_phase(&a), bar_phase(&b)],
            };
            let windows = pair.windows(12 * RATE, 20 * RATE);
            assert!(!windows.is_empty(), "{bpm}");
            assert!(windows.len() <= 4);
            for (_, w) in windows {
                assert_eq!(w.synced, synced);
                assert!(w.frames.max(w.source) <= 12 * RATE);
                if !synced {
                    assert_eq!(w.frames, w.source);
                } else {
                    assert!((w.source as f64 / w.frames as f64 - a.beat / b.beat).abs() < 0.001);
                }
            }
        }
    }
    #[test]
    fn extended_eight_bar_candidate_requires_two_downbeat_grids_and_ready_pcm() {
        let a = grid(50., 0, 60, true);
        let b = grid(50., 0, 40, true);
        let mut pair = Pair {
            a: &a,
            b: &b,
            end: 2800,
            bars: [bar_phase(&a), bar_phase(&b)],
        };
        let windows = pair.windows(18 * RATE, 21 * RATE);
        assert!(
            windows
                .iter()
                .any(|(_, w)| w.beats == 32 && w.frames > 12 * RATE && w.frames <= 18 * RATE)
        );
        assert!(
            pair.windows(12 * RATE, 21 * RATE)
                .iter()
                .all(|(_, w)| w.frames <= 12 * RATE)
        );
        assert!(
            pair.windows(18 * RATE, 15 * RATE)
                .iter()
                .all(|(_, w)| w.frames <= 12 * RATE)
        );
        pair.bars[1] = None;
        assert!(
            pair.windows(18 * RATE, 21 * RATE)
                .iter()
                .all(|(_, w)| w.frames <= 12 * RATE)
        );
    }

    fn synthetic(bpm: f64, hz: f64, offset: f64, channel: usize) -> Vec<u8> {
        synthetic_backing(bpm, hz, offset, channel, 1200.)
    }
    fn synthetic_backing(bpm: f64, hz: f64, offset: f64, channel: usize, backing: f64) -> Vec<u8> {
        (0..22 * RATE)
            .flat_map(|i| {
                let t = i as f64 / RATE as f64;
                let phase = (t + offset) * bpm / 60.;
                let beat = phase.floor() as usize;
                let age = phase.fract() * 60. / bpm;
                let kick = (std::f64::consts::TAU * 78. * age).sin() * (-38. * age).exp();
                let tone = (std::f64::consts::TAU * hz * t).sin();
                let v = (backing * tone
                    + kick
                        * if beat.is_multiple_of(4) {
                            10500.
                        } else {
                            7000.
                        }) as i16;
                let mut f = [0u8; FRAME];
                f[channel * 2..channel * 2 + 2].copy_from_slice(&v.to_le_bytes());
                f
            })
            .collect()
    }
    #[test]
    fn dj_uses_the_rendered_pair_and_keeps_source_edges() {
        let old = synthetic(145., 261.6256, 0.07, 0);
        let new = synthetic(105., 277.1826, 0.19, 1);
        // Deliberately compare against a long, unsynchronized baseline
        // with both tonal parts audible. The DJ pass must improve it
        // through the actual playback mixer, not merely its cheap score.
        let mut base = Plan::plain(8 * RATE).unwrap();
        base.info["simple"] = false.into();
        base.info["style"] = "smooth".into();
        let start = std::time::Instant::now();
        let result = choose(&base, &old, &new, 12 * RATE, 66 * RATE, 66., &(None, None));
        println!(
            "DJ pair planning: {:?}; selected {:?}",
            start.elapsed(),
            result.as_ref().map(|p| (
                &p.info["dj_strategy"],
                &p.info["dj_improvement"],
                p.frames as f64 / RATE as f64
            ))
        );
        let mut p = result.expect("a dense unmatched pair should be improved");
        assert_eq!(p.info["dj_strategy"], "relay");
        assert!(p.info["dj_improvement"].as_f64().unwrap() > 0.18);
        assert!(p.frames < base.frames && p.retimed.is_none());
        assert_eq!((p.leading, p.trailing), (base.leading, base.trailing));
        let join = old.len() - p.target() * FRAME;
        let mut a = crate::audio::Buffers {
            pcm: old[join..].to_vec().into(),
            ..Default::default()
        };
        let mut b = crate::audio::Buffers {
            volume: [1., 1.],
            ..Default::default()
        };
        p.transfer(&mut a, &mut b, new.clone().into()).unwrap();
        let n = p.frames + p.recovery;
        let mut mixed = vec![0i16; 2 * n];
        assert_eq!(b.render(&mut mixed), n);
        for chunk in mixed.chunks(2 * RATE / 10) {
            assert!(chunk.iter().any(|v| v.abs() > 200), "gap in rendered audio");
        }
        let mut dry = vec![0i16; 2 * RATE / 10];
        assert_eq!(b.render(&mut dry), RATE / 10);
        assert!(
            dry.iter()
                .flat_map(|v| v.to_le_bytes())
                .eq(new[n * FRAME..].iter().copied().take(dry.len() * 2))
        );
    }

    #[test]
    fn nearby_tempos_choose_a_verified_phrase_not_just_a_bpm_match() {
        let old = synthetic_backing(145., 261.6256, 0.07, 0, 4500.);
        let new = synthetic_backing(140., 261.6256, 0.19, 1, 4500.);
        let mut base = Plan::plain(8 * RATE).unwrap();
        base.info["simple"] = false.into();
        base.info["style"] = "smooth".into();
        let p = choose(&base, &old, &new, 12 * RATE, 66 * RATE, 66., &(None, None))
            .expect("an unsynchronized baseline with compatible stable beats can be improved");
        assert_eq!(p.info["dj_strategy"], "phrase");
        assert_eq!(p.info["matched"], true);
        assert!(p.info["dj_sync_error_ms"].as_f64().unwrap() <= 20.);
        assert!(p.retimed.is_some());
        assert!((p.info["tempo_ratio"].as_f64().unwrap() - 140. / 145.).abs() < 0.01);
        assert_eq!((p.leading, p.trailing), (base.leading, base.trailing));
    }

    #[test]
    fn actual_pcm_attacks_must_confirm_the_sync_claim() {
        let a = synthetic(120., 261.6256, 0.07, 0);
        let b = synthetic(120., 261.6256, 0.07, 1);
        let old = Edge::new(&a, false, 0).unwrap();
        let incoming = Edge::new(&b, true, 0).unwrap();
        let mut pulse = incoming.rhythm().unwrap();
        let mut plan = Plan::plain(6 * RATE).unwrap();
        assert!(verified_sync(&mut plan, &old, &pulse, 0).is_some_and(|e| e <= 20.));
        for hit in &mut pulse.hits {
            *hit += 13;
        }
        assert!(verified_sync(&mut plan, &old, &pulse, 0).is_none());
        assert!(verified_sync(&mut plan, &old, &pulse, 13 * HOP).is_some());
    }
    fn tonal_wave(hz: f64, channel: usize) -> Vec<u8> {
        (0..16 * RATE)
            .flat_map(|i| {
                let t = i as f64 / RATE as f64;
                let v = (4500. * (std::f64::consts::TAU * hz * t).sin()) as i16;
                let mut out = [0u8; FRAME];
                out[channel * 2..channel * 2 + 2].copy_from_slice(&v.to_le_bytes());
                out
            })
            .collect()
    }
    #[test]
    fn tonal_evidence_distinguishes_the_overlap_from_the_surrounding_phrases() {
        let old = tonal_wave(261.6256, 0);
        let mut new = tonal_wave(277.1826, 1);
        let plan = Plan::plain(8 * RATE).unwrap();
        let split = 8 * RATE * FRAME;
        new[split..].copy_from_slice(&old[split..]);
        let inside = plan.tonal_evidence(&old, &new);
        new.rotate_left(split);
        let outside = plan.tonal_evidence(&old, &new);
        assert!(inside.0.unwrap() > outside.0.unwrap() + 0.06);
        assert!(outside.1.unwrap() > inside.1.unwrap());
        // Silence in just one window must never count as a compatible key.
        new[..split].fill(0);
        assert_eq!(plan.tonal_evidence(&old, &new), (None, outside.1));
        new[split..].fill(0);
        assert_eq!(plan.tonal_evidence(&old, &new), (None, None));
    }

    #[test]
    fn unmetered_conflicting_harmony_can_exchange_without_claiming_sync() {
        let old = tonal_wave(261.6256, 0);
        let new = tonal_wave(277.1826, 1);
        let mut base = Plan::plain(8 * RATE).unwrap();
        base.info["simple"] = false.into();
        base.info["style"] = "smooth".into();
        let p = choose(&base, &old, &new, 10 * RATE, 66 * RATE, 66., &(None, None))
            .expect("sustained incompatible pitched parts benefit from less simultaneous exposure");
        assert_eq!(p.info["dj_strategy"], "harmonic");
        assert_eq!(p.info["matched"], false);
        assert!(p.frames < base.frames && p.retimed.is_none());
        assert_eq!((p.leading, p.trailing), (base.leading, base.trailing));
    }

    #[test]
    fn current_planner_and_prepared_pair_use_the_same_dj_decision() {
        use crate::audio::crossfade::{CueHints, PreparedPair, render_preview};
        let old = tonal_wave(261.6256, 0);
        let new = tonal_wave(277.1826, 1);
        let hints = CueHints {
            incoming_seconds: 66.,
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let base = Plan::prepare_base(&old, &new, 12 * RATE, 66 * RATE, true, hints, (None, None))
            .unwrap();
        let old_time = t.elapsed();
        let t = std::time::Instant::now();
        let current =
            Plan::prepare(&old, &new, 12 * RATE, 66 * RATE, true, hints, (None, None)).unwrap();
        println!(
            "Old {:?} {} s; DJ {:?} {} s, strategy {}",
            old_time,
            base.frames as f64 / RATE as f64,
            t.elapsed(),
            current.frames as f64 / RATE as f64,
            current.info["dj_strategy"]
        );
        assert_eq!(current.info["dj_strategy"], "harmonic");
        assert!(current.frames < base.frames);
        assert_eq!(
            (current.leading, current.trailing),
            (base.leading, base.trailing)
        );
        let preview = render_preview(&old, &new, 66., hints, [None, None]).unwrap();
        assert_eq!(preview.info["dj_strategy"], current.info["dj_strategy"]);
        let prepared = PreparedPair::new(preview, &old, &new).unwrap();
        let verified = prepared.reuse(&old, &new, 12 * RATE, 66 * RATE).unwrap();
        assert_eq!(
            (verified.frames, verified.target()),
            (current.frames, current.target())
        );
        assert_eq!(verified.curve, current.curve);
        let preserved = Plan::prepare(
            &old,
            &new,
            12 * RATE,
            66 * RATE,
            true,
            CueHints {
                preserve_edges: true,
                ..hints
            },
            (None, None),
        )
        .unwrap();
        assert!(preserved.info.get("dj_strategy").is_none());
        assert_eq!((preserved.leading, preserved.trailing), (0, 0));
    }

    #[test]
    fn pitched_overlap_penalizes_conflicting_notes_but_not_silence() {
        let sine = |hz: f32| -> Vec<[u8; FRAME]> {
            (0..BLOCK)
                .map(|i| {
                    let v = (12000. * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin())
                        as i16;
                    let [a, b] = v.to_le_bytes();
                    [a, b, a, b]
                })
                .collect()
        };
        let one = pitches(&sine(261.6256))[0].unwrap();
        let same = pitches(&sine(523.2511))[0].unwrap();
        let clash = pitches(&sine(277.1826))[0].unwrap();
        assert!(tension(&one, &clash) > tension(&one, &same) + 0.2);
        assert!(pitches(&vec![[0; FRAME]; BLOCK])[0].is_none());
    }
}
