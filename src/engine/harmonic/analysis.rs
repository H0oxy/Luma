//! Mono s16 at 8 kHz. Only the two edges can supply transition cues.
use crate::audio::crossfade::{MAX_SECONDS, bpm, preview};
use serde_json::{Value, json};
use std::f64::consts::TAU;

mod body;
pub(super) use body::Body;
mod ordering;
mod overlap;
mod tempo;
#[cfg(test)]
mod tests;

const RATE: usize = 8000;
const FRAME: usize = RATE / 100;
// This only schedules enrichment from normal playback. Old measurements
// remain usable for sorting immediately, even when offline.
// Versions 3/4 used uncentred pitch windows; remeasure on normal playback.
pub(super) const MEASUREMENT_VERSION: u8 = 5;
// A four-bar phrase at 84 BPM needs more than the ten-second key window.
const EDGE_FRAMES: usize = MAX_SECONDS as usize * (RATE / FRAME);

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Profile {
    pub bpm: Option<u32>,
    pub key: Option<(u8, char)>,
    // Tenths of a second of low-energy material on each edge.
    pub intro: Option<u16>,
    pub outro: Option<u16>,
    #[serde(default)]
    pub(super) measurement_version: u8,
    // Keep the original measured duration when a different or unknown
    // row length would let repeated reuse accumulate the tolerance.
    #[serde(skip)]
    pub(super) source_seconds: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) head: Option<EdgeProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) tail: Option<EdgeProfile>,
}

// Keep edge measurements in the private index. Playlists only carry the
// original, portable summary. Levels are relative to the track, not its gain.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct EdgeProfile {
    bpm: Option<u32>,
    key: Option<(u8, char)>,
    level: u8,
    bass: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shape: Option<preview::Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spectrum: Option<Spectrum>,
}

// Keep the evidence even when the key detector cannot pick one root.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Spectrum {
    chroma: [u8; 12],
    // Level of sample differences relative to full-band RMS (dB).
    brightness: i8,
}

impl Spectrum {
    fn new(notes: [f64; 12], high_ratio: f32) -> Self {
        let sum = notes.iter().sum::<f64>().max(f64::EPSILON);
        Self {
            chroma: notes.map(|power| (255. * (power / sum).sqrt()).round() as u8),
            brightness: (20. * high_ratio.log10()).round().clamp(-48., 6.) as i8,
        }
    }

    fn distance(self, next: Self) -> f32 {
        // Half the squared distance between unit vectors is their cosine
        // distance. Normalize once at measurement, outside the pair loop.
        let mut squared = 0u32;
        for i in 0..self.chroma.len() {
            let d = u32::from(self.chroma[i].abs_diff(next.chroma[i]));
            squared += d * d;
        }
        (squared as f32 / (2. * 255. * 255.)).min(1.)
    }
}

impl Profile {
    // Older Luma mixes already store the measurements. Validate the
    // annotations before using them in Camelot arithmetic or scoring.
    pub(super) fn stored(row: &Value) -> Option<Self> {
        let edge = |field: &str| {
            row[field]
                .as_f64()
                .filter(|v| (0.0..=24.).contains(v))
                .map(|v| (v * 10.).round() as u16)
        };
        let intro = edge("mix_intro");
        let outro = edge("mix_outro");
        if intro.is_none() && outro.is_none() {
            return None;
        }
        let key = row["mix_key"].as_str().and_then(|s| {
            let mode = s.chars().last()?;
            let number = s.strip_suffix(mode)?.parse::<u8>().ok()?;
            ((1..=12).contains(&number) && matches!(mode, 'A' | 'B')).then_some((number, mode))
        });
        let bpm = row["mix_bpm"]
            .as_u64()
            .filter(|n| (1..=400).contains(n))
            .map(|n| n as u32);
        if (row.get("mix_key").is_some() && key.is_none())
            || (row.get("mix_bpm").is_some() && bpm.is_none())
        {
            return None;
        }
        let source_seconds = row["mix_duration"]
            .as_u64()
            .unwrap_or_default()
            .try_into()
            .ok()?;
        if !crate::store::same_mix_duration(f64::from(source_seconds), super::duration(row)) {
            return None;
        }
        Some(Self {
            bpm,
            key,
            intro,
            outro,
            source_seconds,
            ..Self::default()
        })
    }

    pub(super) fn for_duration(mut self, measured: u32, duration: f64) -> Self {
        self.source_seconds = if measured == duration.round() as u32 {
            0
        } else {
            measured
        };
        self
    }

    pub fn valid(self) -> bool {
        self.intro.is_some() || self.outro.is_some()
    }

    pub(super) fn detailed(self) -> bool {
        self.measurement_version >= MEASUREMENT_VERSION
            && [self.head, self.tail]
                .into_iter()
                .all(|edge| edge.is_some_and(|e| e.shape.is_some() && e.spectrum.is_some()))
    }

    pub(super) fn valid_values(self) -> bool {
        let valid = |bpm: Option<u32>, key: Option<(u8, char)>| {
            bpm.is_none_or(|v| (1..=400).contains(&v))
                && key.is_none_or(|(n, m)| (1..=12).contains(&n) && matches!(m, 'A' | 'B'))
        };
        self.valid()
            && valid(self.bpm, self.key)
            && self.intro.is_none_or(|v| v <= 240)
            && self.outro.is_none_or(|v| v <= 240)
            && [self.head, self.tail]
                .into_iter()
                .flatten()
                .all(|edge| valid(edge.bpm, edge.key) && edge.level <= 40 && edge.bass <= 100)
    }

    pub fn useful(self) -> bool {
        self.bpm.is_some()
            || self.key.is_some()
            || self.intro.unwrap_or(0) > 0
            || self.outro.unwrap_or(0) > 0
            || self.head.is_some() && self.tail.is_some()
    }

    pub(super) fn annotate(self, mut track: Value) -> Value {
        if let Some(fields) = track.as_object_mut() {
            if self.source_seconds > 0 {
                fields.insert("mix_duration".into(), self.source_seconds.into());
            } else {
                fields.remove("mix_duration");
            }
            for (field, value) in [
                ("mix_bpm", self.bpm.map(|v| json!(v))),
                (
                    "mix_key",
                    self.key.map(|(n, mode)| json!(format!("{n}{mode}"))),
                ),
                ("mix_intro", self.intro.map(|v| json!(v as f64 / 10.))),
                ("mix_outro", self.outro.map(|v| json!(v as f64 / 10.))),
            ] {
                if let Some(v) = value {
                    fields.insert(field.into(), v);
                } else {
                    fields.remove(field);
                }
            }
        }
        if self.source_seconds > 0 {
            crate::store::check_mix_duration(&mut track);
        }
        track
    }

    // Jam has a relevant default already. Only use measured, steady local
    // pulses on the two facing edges. A whole-song BPM alone is ambiguous.
    pub(super) fn jam_cost(self, next: Self) -> Option<(f32, bool)> {
        let (a, b) = (self.tail?, next.head?);
        let (outgoing, incoming) = (a.shape?, b.shape?);
        if self.measurement_version != MEASUREMENT_VERSION
            || next.measurement_version != MEASUREMENT_VERSION
            || !outgoing.steady
            || !incoming.steady
            || self.outro.is_none()
            || next.intro.is_none()
        {
            return None;
        }
        let (grid, _) = outgoing.direct_fit(&incoming, Some((a.bpm?, b.bpm?)));
        Some((self.penalty(&next), grid >= 1.))
    }

    fn penalty(&self, next: &Self) -> f32 {
        self.penalty_with_limit(next, f32::INFINITY)
    }

    fn penalty_with_limit(&self, next: &Self, limit: f32) -> f32 {
        // Support half/double time. Relative major/minor and adjacent
        // fifths are closer than more distant keys on the Camelot wheel.
        let (tail, head) = (self.tail.as_ref(), next.head.as_ref());
        let pair = tail.zip(head);
        let shape = pair.and_then(|(a, b)| a.shape.as_ref().zip(b.shape.as_ref()));
        let keys = tail
            .and_then(|e| e.key)
            .or(self.key)
            .zip(head.and_then(|e| e.key).or(next.key));
        let keys = keys.filter(|((a, am), (b, bm))| {
            (1..=12).contains(a)
                && (1..=12).contains(b)
                && matches!(am, 'A' | 'B')
                && matches!(bm, 'A' | 'B')
        });
        let (harmony, distant) = keys.map_or((1.8, false), |((a, am), (b, bm))| {
            let distance = a.abs_diff(b);
            let steps = distance.min(12 - distance);
            match (steps, am == bm) {
                (0, true) => (0., false),
                (0, false) => (0.3, false),
                (1, true) => (0.4, false),
                _ => (1.4 + steps as f32 * 0.4, true),
            }
        });
        let edges = self
            .outro
            .zip(next.intro)
            .map_or(0.7, |(a, b)| f32::from(a.abs_diff(b).min(100)) / 50.);
        // An older summary next to a measured edge has an unknown
        // level difference. Do not rank it like a perfect match.
        let missing = if self.tail.is_some() != next.head.is_some() {
            0.5
        } else {
            0.
        };
        let texture = pair.map_or(edges + missing, |(a, b)| {
            // Intro/outro lengths matter less once we know the sound at
            // the actual join. Prefer a few small steps to one large jump.
            let gap = f32::from(a.level.abs_diff(b.level));
            let level = if shape.is_some() {
                // Large discrepancies can outlast the overlap even when
                // the mixer temporarily corrects the incoming level.
                gap * 0.10 + (gap - 4.).max(0.) * 0.20 + (gap - 5.).clamp(0., 5.) * 0.24
            } else {
                gap * 0.14 + (gap - 4.).max(0.) * 0.18
            };
            edges * 0.25 + level + f32::from(a.bass.abs_diff(b.bass)) * 0.012
        });
        // A track-wide key can describe the chorus rather than the join.
        // Trust it less when local pitch evidence is available on both sides.
        let spectrum = pair.and_then(|(a, b)| a.spectrum.zip(b.spectrum));
        let harmony = match (pair, spectrum) {
            (Some((a, b)), Some(_)) if a.key.is_some() && b.key.is_some() => harmony * 0.8,
            (_, Some(_)) => harmony * 0.5,
            _ => harmony,
        };
        // Only a supported direct grid can discount these two terms.
        // Ties retain the earlier candidate. Skip the expensive window
        // and chroma comparisons when this join cannot win.
        if harmony + texture >= limit && !shape.is_some_and(|(a, b)| a.steady && b.steady) {
            return f32::INFINITY;
        }
        let tempo = tail
            .and_then(|e| e.bpm)
            .or(self.bpm)
            .zip(head.and_then(|e| e.bpm).or(next.bpm));
        let transition =
            preview::penalty(tempo, shape, pair.map_or(0, |(a, b)| a.bass.min(b.bass)));
        let (harmony, contrast) = if let Some(((a, b), (left, right))) = pair.zip(spectrum) {
            let bright = f32::from(
                left.brightness
                    .abs_diff(right.brightness)
                    .saturating_sub(3)
                    .min(12),
            );
            let low = f32::from(a.bass.abs_diff(b.bass).saturating_sub(15)) / 10.;
            let contrast = 0.13 * bright + 0.10 * low + 0.10 * bright.min(low);
            (
                harmony + left.distance(right) * 2.4 + bright * 0.11,
                Some(contrast),
            )
        } else {
            (harmony, None)
        };
        let mut cost = transition + harmony + texture;
        if let Some(((a, b), (outgoing, incoming))) = pair.zip(shape) {
            cost += overlap::penalty(outgoing, incoming, a.bpm.zip(b.bpm));
            let local_clash = distant && a.key.is_some() && b.key.is_some();
            if local_clash {
                cost += 0.5;
            }
            // A tentative local tempo can describe a brief fill. Use
            // the broader recording as a weak tie breaker only then.
            if !(outgoing.steady && incoming.steady)
                && (a.bpm != self.bpm || b.bpm != next.bpm)
                && let Some((x, y)) = self.bpm.zip(next.bpm)
            {
                cost += (preview::drift(x, y) - 0.05).clamp(0., 0.12) * 6.;
            }
            if let Some(contrast) = contrast {
                // A shared pulse gives the mixer time to change the tone.
                // A complementary four-bar exchange can also bridge a
                // large level difference measured over the last five seconds.
                let (grid, link) = outgoing.direct_fit(incoming, a.bpm.zip(b.bpm));
                cost += contrast * (1. - 0.6 * grid);
                cost *= 1. - grid * (0.30 + 0.50 * link);
                cost += 0.18 * f32::from(a.level.abs_diff(b.level).saturating_sub(7)) * (1. - link);
                if local_clash {
                    cost += 0.55 * (1. - grid * link);
                }
                if let Some((x, y)) = tempo {
                    cost += (preview::drift(x, y) - 0.07).clamp(0., 0.15) * 20.;
                }
                if a.bpm.is_none() != b.bpm.is_none() {
                    cost += 0.5;
                }
            }
        }
        // A single abrupt cut matters more than several slight changes.
        cost + 0.5 * (cost - 3.).max(0.).powi(2)
    }
}

#[cfg(test)]
pub(super) fn arrange(tracks: &[Value], profiles: &[Profile]) -> Option<(Vec<Value>, Vec<usize>)> {
    arrange_from_slots(
        tracks,
        profiles,
        &crate::store::track_keys(tracks),
        None,
        &|| false,
    )
}

pub(super) fn arrange_from_slots(
    tracks: &[Value],
    profiles: &[Profile],
    keys: &[String],
    original: Option<&[usize]>,
    stop: &dyn Fn() -> bool,
) -> Option<(Vec<Value>, Vec<usize>)> {
    if stop() {
        return None;
    }
    let (mut order, mut unknown): (Vec<_>, Vec<_>) =
        (0..profiles.len()).partition(|&i| profiles[i].useful());
    if order.len() < 2 {
        return None;
    }
    if let Some(slots) = original {
        // Keep the existing opening. Use the same input sequence as a
        // fresh enable for all other ties, including unmeasured songs.
        order[1..].sort_unstable_by_key(|&i| slots[i]);
        unknown.sort_unstable_by_key(|&i| slots[i]);
    }
    let full = order.len() == tracks.len();
    let rows = &tracks[..profiles.len()];
    ordering::optimize(&mut order, profiles, full, stop);
    if stop() {
        return None;
    }
    separate_artists(&mut order, rows, profiles);
    separate_copies(&mut order, keys, profiles, full);
    if full {
        improve_return(&mut order, rows, keys, profiles);
    }
    order.extend(unknown);
    // Compare the actual neighbors, before partitioning unmeasured
    // tracks and after appending them. Older playlists lack row IDs.
    avoid_new_repeats(&mut order, keys, &tracks[rows.len()..]);
    let rows = order
        .iter()
        .map(|&i| profiles[i].annotate(tracks[i].clone()))
        .collect();
    Some((rows, order))
}

// The path solver has no right neighbor at the end. On a complete
// album only, prefer a closer return if neither internal join gets worse.
// Keep the opening pair, the artist spacing and the recording identities.
fn improve_return(order: &mut [usize], rows: &[Value], keys: &[String], profiles: &[Profile]) {
    let &[first, .., prev, a, b] = &*order else {
        return;
    };
    let gap = |i: usize, j: usize| Some(profiles[i].tail?.level.abs_diff(profiles[j].head?.level));
    let cost = |i: usize, j: usize| profiles[i].penalty(&profiles[j]);
    if keys[a] == keys[b]
        || gap(a, first)
            .zip(gap(b, first))
            .is_none_or(|(new, old)| new >= old)
        || cost(a, first) >= cost(b, first)
    {
        return;
    }
    for (x, y, i, j) in [(prev, b, prev, a), (b, a, a, b)] {
        if gap(x, y).zip(gap(i, j)).is_none_or(|(new, old)| new > old) || cost(x, y) > cost(i, j) {
            return;
        }
    }
    for (x, y) in [(prev, b), (a, first)] {
        let artist = crate::music::variety::artist(&rows[x]);
        if keys[x] == keys[y]
            || (!artist.is_empty() && artist == crate::music::variety::artist(&rows[y]))
        {
            return;
        }
    }
    let n = order.len();
    order.swap(n - 2, n - 1);
}

fn avoid_new_repeats(order: &mut Vec<usize>, keys: &[String], tail: &[Value]) {
    let n = order.len();
    let same = |a: &str, b: &str| !a.is_empty() && a == b;
    // A partial sort joins the untouched tail, never its own opening.
    // Only the two edges of the tail can gain a new neighbor.
    let key = |row: &Value| crate::store::url_key(crate::music::string(row, "url"));
    let outside = tail.first().zip(tail.last()).map(|(a, b)| (key(a), key(b)));
    let repeats = |path: &[usize]| {
        let first = &keys[path[0]];
        let last = &keys[path[n - 1]];
        let boundary = match &outside {
            Some((next, prev)) => usize::from(same(last, next)) + usize::from(same(prev, first)),
            None => usize::from(same(last, first)),
        };
        boundary
            + path
                .windows(2)
                .filter(|p| same(&keys[p[0]], &keys[p[1]]))
                .count()
    };
    let count = repeats(order);
    if count > 0 {
        let source = (0..n).collect::<Vec<_>>();
        if count > repeats(&source) {
            *order = source;
        }
    }
}

// Imports can contain distinct occurrences of one recording. Exchange
// neighbors only if this removes a repeat, creates none (including the
// wrap) and preserves both the sum and the worst directed join or better.
fn separate_copies(order: &mut [usize], keys: &[String], profiles: &[Profile], full: bool) {
    let n = order.len();
    if n < 4 {
        return;
    }
    let url = |i: usize| keys[i].as_str();
    let end = if full { n - 1 } else { n - 2 };
    for i in 1..end {
        let [a, b, c, d] = [order[i - 1], order[i], order[i + 1], order[(i + 2) % n]];
        let (x, y) = (url(b), url(c));
        if x.is_empty()
            || y.is_empty()
            || x == y
            || (url(a) != x && url(d) != y)
            || url(a) == y
            || url(d) == x
        {
            continue;
        }
        if profiles[b] != profiles[c] {
            let joints = |left: usize, right: usize| {
                let costs = [
                    profiles[a].penalty(&profiles[left]),
                    profiles[left].penalty(&profiles[right]),
                    profiles[right].penalty(&profiles[d]),
                ];
                (
                    costs.iter().sum::<f32>(),
                    costs.into_iter().fold(0., f32::max),
                )
            };
            let (total, peak) = joints(b, c);
            let (new_total, new_peak) = joints(c, b);
            if new_total > total || new_peak > peak {
                continue;
            }
        }
        order.swap(i, i + 1);
    }
}

// Only break ties between equivalent measurements. Do not trade a known
// musical entrance, a quiet tail or a verified pulse for artist variety.
fn separate_artists(order: &mut [usize], tracks: &[Value], profiles: &[Profile]) {
    if order.len() < 3 || !tracks.iter().any(|t| t["artist"].is_string()) {
        return;
    }
    // Most measured recordings have no interchangeable neighbor. Skip
    // artist normalization (including its first-use regex) in that case.
    if !(1..order.len()).any(|i| {
        let end = (i + crate::music::variety::WINDOW).min(order.len());
        order[i + 1..end]
            .iter()
            .any(|&j| profiles[order[i]] == profiles[j])
    }) {
        return;
    }
    let artists: Vec<_> = tracks.iter().map(crate::music::variety::artist).collect();
    for i in 1..order.len() {
        let repeated = &artists[order[i]];
        if repeated.is_empty() || repeated != &artists[order[i - 1]] {
            continue;
        }
        // The last run may have no later alternative. A single backwards
        // step can separate it without moving the opening track.
        if i >= 3
            && profiles[order[i - 2]] == profiles[order[i - 1]]
            && !artists[order[i - 2]].is_empty()
            && &artists[order[i - 2]] != repeated
            && &artists[order[i - 3]] != repeated
        {
            order.swap(i - 2, i - 1);
            continue;
        }
        let end = (i + crate::music::variety::WINDOW).min(order.len());
        for j in i + 1..end {
            let alternative = &artists[order[j]];
            if alternative.is_empty()
                || alternative == repeated
                || profiles[order[i]] != profiles[order[j]]
                || (j > i + 1
                    && (&artists[order[i + 1]] == alternative
                        || &artists[order[j - 1]] == repeated))
                || order.get(j + 1).is_some_and(|&n| &artists[n] == repeated)
            {
                continue;
            }
            order.swap(i, j);
            break;
        }
    }
}

fn levels(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<{ FRAME * 2 }>()
        .0
        .iter()
        .map(|part| {
            let power = part
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])).powi(2))
                .sum::<f32>();
            (power / FRAME as f32).sqrt()
        })
        .collect()
}

struct Boundary {
    // The displayed soft section can include an audible, steady part.
    quiet: u16,
    trim: usize,
}

fn edge(rms: &[f32], tail: bool) -> Option<Boundary> {
    let mut levels: Vec<_> = rms
        .as_chunks::<10>()
        .0
        .iter()
        .map(|frame| frame.iter().sum::<f32>() / 10.)
        .collect();
    if levels.len() < 10 {
        return None;
    }
    let mut ranked = levels.clone();
    let at = ranked.len() * 9 / 10;
    let mut reference = *ranked.select_nth_unstable_by(at, f32::total_cmp).1;
    // A long runout can put the 90th percentile inside silence or noise.
    // Require half a second of support before trusting the remaining audio.
    let sustained = ranked.len() - 5;
    let active = *ranked.select_nth_unstable_by(sustained, f32::total_cmp).1;
    if reference < 20. || reference < active * 0.1 {
        reference = active;
    }
    if reference < 20. {
        return None;
    }
    if tail {
        levels.reverse();
    }
    let quiet = levels.iter().position(|&v| v >= 0.45 * reference)?;
    // The mixer can retain a quiet backing. Compare it to the neighboring
    // track instead of describing the louder passage several bars away.
    // Require sustained energy at both ends to reject fades and noise.
    let gate = (0.08 * reference).max(80.);
    let mut trim = quiet;
    if quiet >= 12
        && let Some(at) = levels[..quiet].iter().position(|&v| v >= gate)
    {
        let part = &levels[at..quiet];
        let third = part.len() / 3;
        if third >= 4 {
            let outer = part[..third].iter().sum::<f32>();
            let inner = part[part.len() - third..].iter().sum::<f32>();
            let active = part.iter().filter(|&&v| v >= gate).count();
            if active * 4 >= part.len() * 3 && outer >= 0.8 * inner && inner >= gate * third as f32
            {
                trim = at;
            }
        }
    }
    Some(Boundary {
        quiet: quiet as u16,
        trim: trim * 10,
    })
}

// Bound the influence of a single 10 ms transient on the levels of
// both edges. Keep the peak scale of older measurements on dense audio.
fn reference(head: &[f32], tail: &[f32]) -> f32 {
    let mut levels: Vec<_> = head.iter().chain(tail).copied().collect();
    let peak = levels.iter().copied().fold(1., f32::max);
    if levels.len() < 10 {
        return peak;
    }
    let at = levels.len() - 10;
    let sustained = *levels.select_nth_unstable_by(at, f32::total_cmp).1;
    peak.min(1.5 * sustained.max(80.))
}

fn consensus(votes: &mut [u32]) -> Option<u32> {
    // A plain median of 80, 119 and 160 picks the unrelated 119 BPM.
    // Prefer a supported pulse family, then the best-supported octave.
    votes.sort_unstable();
    let &median = votes.get(votes.len() / 2)?;
    votes.iter().copied().max_by_key(|&bpm| {
        let mut related = 0;
        let mut direct = 0;
        let mut error = 0;
        for &other in votes.iter() {
            if preview::drift(bpm, other) <= 0.035 {
                related += 1;
                if other.max(bpm) * 2 < other.min(bpm) * 3 {
                    direct += 1;
                    error += bpm.abs_diff(other);
                }
            }
        }
        (
            related,
            direct,
            std::cmp::Reverse((error, bpm.abs_diff(median))),
        )
    })
}

// Reuse each half-second Goertzel calculation for the whole track and
// the corresponding edge. Never decode or transform the same audio twice.
#[derive(Default)]
struct Chroma {
    all: [f64; 12],
    head: [f64; 12],
    tail: [f64; 12],
}

fn chroma(bytes: &[u8], totals: &mut Chroma, start: Option<usize>, end: Option<usize>) {
    const N: usize = RATE / 2;
    let coefficients: [f64; 48] = std::array::from_fn(|i| {
        let hz = 440. * 2f64.powf((i as f64 - 33.) / 12.);
        2. * (TAU * hz / RATE as f64).cos()
    });
    let gain: Vec<_> = (0..N)
        .map(|i| 0.5 - 0.5 * (TAU * i as f64 / N as f64).cos())
        .collect();
    let mut window = vec![0.; N];
    for (n, chunk) in bytes.as_chunks::<{ N * 2 }>().0.iter().enumerate() {
        let center = n * 50 + 25;
        let opening = start.is_some_and(|s| (s..s + 1000).contains(&center));
        let closing = end.is_some_and(|e| (e.saturating_sub(1000)..e).contains(&center));
        let samples = chunk.as_chunks::<2>().0;
        // A DC offset has no pitch. Subtract the mean before windowing,
        // otherwise spectral leakage from a flat signal looks like notes.
        let mean = samples
            .iter()
            .map(|&s| i64::from(i16::from_le_bytes(s)))
            .sum::<i64>() as f64
            / N as f64;
        for ((item, &s), w) in window.iter_mut().zip(samples).zip(&gain) {
            *item = (f64::from(i16::from_le_bytes(s)) - mean) * w;
        }
        for (index, k) in coefficients.iter().enumerate() {
            let (mut a, mut b) = (0., 0.);
            for &x in &window {
                (a, b) = (x + k * a - b, a);
            }
            let power = a * a + b * b - k * a * b;
            // Integrate power to favor sustained notes over the dispersed
            // sidebands of strong rhythmic attacks.
            let power = power.max(0.);
            totals.all[index % 12] += power;
            if opening {
                totals.head[index % 12] += power;
            }
            if closing {
                totals.tail[index % 12] += power;
            }
        }
    }
}

fn key(pitches: [f64; 12]) -> Option<(u8, char)> {
    // Pearson correlation with the Krumhansl–Kessler pitch profiles.
    const MAJOR: [f64; 12] = [
        6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
    ];
    const MINOR: [f64; 12] = [
        6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
    ];
    let peak = pitches.iter().copied().fold(0., f64::max);
    if pitches.iter().filter(|&&n| n > peak * 0.1).count() < 3 {
        return None;
    }
    let normalize = |x: [f64; 12]| {
        let mean = x.iter().sum::<f64>() / 12.;
        let centered = x.map(|n| n - mean);
        let norm = centered
            .iter()
            .map(|n| n * n)
            .sum::<f64>()
            .sqrt()
            .max(f64::EPSILON);
        centered.map(|n| n / norm)
    };
    let notes = normalize(pitches);
    let mut best = (0., None);
    let mut runner_up = 0.;
    for (profile, offset, letter) in [(MAJOR, 7, 'B'), (MINOR, 4, 'A')] {
        let weights = normalize(profile);
        for root in 0..12 {
            let score = weights
                .iter()
                .enumerate()
                .map(|(i, w)| w * notes[(i + root) % 12])
                .sum::<f64>();
            if score > best.0 {
                runner_up = best.0;
                let number = (root * 7 + offset) % 12 + 1;
                best = (score, Some((number as u8, letter)));
            } else if score > runner_up {
                runner_up = score;
            }
        }
    }
    if best.0 > 0.48 && best.0 - runner_up > 0.035 {
        best.1
    } else {
        None
    }
}

fn describe(
    bytes: &[u8],
    levels: &[f32],
    reference: f32,
    notes: [f64; 12],
    tail: bool,
) -> (EdgeProfile, Option<tempo::Evidence>) {
    // Measure rhythm over the available overlap and energy over the five
    // nearest the handoff. A low-pass envelope can expose a kick pattern
    // hidden in a loud sustained vocal or guitar.
    let mut low = 0f32;
    let mut previous = 0f32;
    let mut treble = Vec::with_capacity(levels.len());
    let bass: Vec<_> = bytes
        .as_chunks::<{ FRAME * 2 }>()
        .0
        .iter()
        .map(|block| {
            let mut power = 0.;
            let mut high = 0.;
            for &sample in block.as_chunks::<2>().0 {
                let value = i16::from_le_bytes(sample) as f32;
                low += 0.111 * (value - low);
                power += low * low;
                high += (value - previous).powi(2);
                previous = value;
            }
            treble.push((high / FRAME as f32).sqrt());
            (power / FRAME as f32).sqrt()
        })
        .collect();
    let rms = |v: &[f32]| {
        let n = v.len().min(500);
        let slice = if tail { &v[v.len() - n..] } else { &v[..n] };
        (slice.iter().map(|x| x * x).sum::<f32>() / n.max(1) as f32).sqrt()
    };
    let volume = rms(levels).max(1.);
    let (bpm, shape, evidence) = tempo::measure([levels, &bass, &treble], tail, reference);
    let profile = EdgeProfile {
        bpm,
        shape: Some(shape),
        spectrum: Some(Spectrum::new(notes, rms(&treble) / volume)),
        key: key(notes),
        level: (20. * (reference / volume).log10()).round().clamp(0., 40.) as u8,
        bass: (100. * rms(&bass) / volume).round().min(100.) as u8,
    };
    (profile, evidence)
}

pub(super) fn measure(first: &[u8], last: Option<&[u8]>, complete: bool) -> Profile {
    let head = levels(first);
    let tail = last.map(levels);
    let intro = edge(&head[..head.len().min(2400)], false);
    let outro = if complete {
        edge(&head[head.len().saturating_sub(2400)..], true)
    } else {
        tail.as_deref().and_then(|levels| edge(levels, true))
    };
    if intro.is_none() && outro.is_none() {
        return Profile::default();
    }
    let votes: Vec<_> = head
        .chunks(1000)
        .chain(tail.as_deref().unwrap_or_default().chunks(1000))
        .filter_map(bpm)
        .collect();
    let mut pitches = Chroma::default();
    let closing = tail.as_deref().unwrap_or(&head);
    let start = intro.as_ref().map(|edge| edge.trim);
    let end = outro
        .as_ref()
        .map(|edge| closing.len().saturating_sub(edge.trim));
    chroma(
        first,
        &mut pitches,
        start,
        if complete { end } else { None },
    );
    if let Some(bytes) = last {
        chroma(bytes, &mut pitches, None, end);
    }
    let reference = reference(&head, tail.as_deref().unwrap_or_default());
    let head = start.map(|start| {
        let stop = head.len().min(start + 2400);
        describe(
            &first[start * FRAME * 2..stop * FRAME * 2],
            &head[start..stop],
            reference,
            pitches.head,
            false,
        )
    });
    let tail = end.map(|end| {
        let start = end.saturating_sub(2400);
        describe(
            &last.unwrap_or(first)[start * FRAME * 2..end * FRAME * 2],
            &closing[start..end],
            reference,
            pitches.tail,
            true,
        )
    });
    let (bpm, head, tail) = tempo::resolve(votes, head, tail);
    Profile {
        bpm,
        key: key(pitches.all),
        intro: intro.map(|edge| edge.quiet),
        outro: outro.map(|edge| edge.quiet),
        measurement_version: MEASUREMENT_VERSION,
        source_seconds: 0,
        head,
        tail,
    }
}
