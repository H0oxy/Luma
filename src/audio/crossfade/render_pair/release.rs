//! Look for a resolved ending and a first attack before trying a shorter
//! overlap. No retiming, extra skips or claims about a singer's identity.
use super::{FRAME, Plan, RATE};
use serde_json::json;

mod bridge;
pub(super) mod decay;
mod grid;
pub(super) mod intro;
mod preroll;

const HOP: usize = RATE / 100;

fn energy(pcm: &[u8]) -> Vec<f64> {
    pcm.as_chunks::<{ HOP * FRAME }>()
        .0
        .iter()
        .map(|w| {
            w.as_chunks::<2>()
                .0
                .iter()
                .map(|&s| {
                    let x = f64::from(i16::from_le_bytes(s)) / 32768.;
                    x * x
                })
                .sum::<f64>()
                / (2 * HOP) as f64
        })
        .collect()
}

fn db(x: f64) -> f64 {
    10. * x.max(1e-10).log10()
}
fn average(w: &[f64]) -> f64 {
    w.iter().sum::<f64>() / w.len() as f64
}
fn percentile(data: &[f64], p: f64) -> Option<f64> {
    let mut list = data.to_vec();
    let i = (p * list.len().checked_sub(1)? as f64).round() as usize;
    Some(*list.select_nth_unstable_by(i, f64::total_cmp).1)
}

// The last sustained event is more reliable than the first local dip.
// Check the entire remaining tail, including any previously trimmed audio.
fn ending(old: &[f64], end: usize) -> Option<(usize, f64)> {
    let meter: Vec<_> = old.windows(8).map(|w| db(average(w))).collect();
    let body = percentile(
        meter.get(end.saturating_sub(600)..end.checked_sub(65)?)?,
        0.65,
    )?;
    let cut = (body - 7.5).max(-41.);
    let at = meter.iter().rposition(|&x| x > cut)? + 4;
    if body < -32.
        || at + 55 > old.len()
        || at + 420 < end
        || db(average(&old[at + 30..(at + 65).min(old.len())])) > body - 8.
        || old[at + 30..]
            .windows(15)
            .any(|w| db(average(w)) > body - 7.5)
    {
        return None;
    }
    Some((at, body))
}

fn entry(new: &[f64], start: usize) -> Option<(usize, f64)> {
    let levels: Vec<_> = new.windows(5).map(|w| db(average(w))).collect();
    let body = percentile(levels.get(start..start + 400)?, 0.70)?;
    let floor = (body - 15.).max(-48.);
    let first = levels.iter().position(|&x| x >= floor)?;
    if first + 7 < start || first > start + 180 || body < -36. {
        return None;
    }
    let strength = |i: usize| {
        let prev = if i == 0 { -74. } else { db(new[i - 1]) };
        db(new[i]).min(body) - prev.max(floor - 18.)
    };
    let at = (first.saturating_sub(4)..(first + 16).min(new.len()))
        .max_by(|&a, &b| strength(a).total_cmp(&strength(b)))?;
    Some((at, body))
}

// A slowly decaying tail can carry an upbeat under its final resonance.
// Keep the full outgoing level until the later, quieter threshold.
fn resonance(old: &[f64], end: usize, body: f64) -> usize {
    let Some(last) = old.windows(8).rposition(|w| db(average(w)) > body - 4.5) else {
        return end;
    };
    let last = last + 4;
    if last + 45 > end {
        return end;
    }
    (last + 24).max(end - 40)
}

// Only lift a sustained quiet opening. An isolated attack followed by
// silence and a later downbeat must keep its original contrast.
fn support(new: &[f64], at: usize, body: f64) -> Option<f32> {
    let mut quiet = new
        .get(at..at + 300)?
        .as_chunks::<10>()
        .0
        .iter()
        .map(|w| db(average(w)));
    if !quiet.all(|x| (body - 20.0..body - 4.).contains(&x)) {
        return None;
    }
    let level = db(average(&new[at..at + 120]));
    let lift = ((body - level - 3.) * 0.65).min(3.);
    (lift >= 1.).then_some(lift as f32)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Landing {
    end: usize,
    first: usize,
    lead: usize,
    finish: usize,
    join: usize,
    pickup: usize,
    pulse: Option<f64>,
    lift: Option<f32>,
}

pub(super) fn eligible(p: &Plan) -> bool {
    p.processing.effect.is_none()
        && p.info["preserve_edges"] != true
        && ["mix_reference", "loop_beats", "vocal_after", "effect"]
            .iter()
            .all(|&key| p.info.get(key).is_none())
}

pub(super) fn locate(p: &Plan, tail: &[u8], head: &[u8]) -> Option<Landing> {
    if !eligible(p) || p.retimed.is_some() || p.frames < 2 * RATE {
        return None;
    }
    let old = energy(tail);
    let new = energy(head);
    let len = tail.len() / FRAME;
    let end = len.checked_sub(p.trailing)?;
    let origin = len.checked_sub(p.target())?;
    let (release, body) = ending(&old, end / HOP)?;
    // A previous rhythmic exit can precede a later active return. Do
    // not cut it again. Keep the whole tail, or decline the candidate.
    let restore = release > end / HOP + 100;
    if restore && p.info["rhythmic_exit"] != true {
        return None;
    }
    let (at, level) = entry(&new, p.leading / HOP)?;
    let lead = p.leading.min(at.saturating_sub(4) * HOP);
    let first = at * HOP;
    let delay = (first - lead) as f64 / HOP as f64;
    let early = if p.info["matched"] == true {
        resonance(&old, release, body)
    } else {
        release
    };
    let ideal = early as f64 + 5. - delay;
    let mut join = ideal;
    let mut pulse = None;
    let tempo = p.info["bpm_out"]
        .as_f64()
        .filter(|v| (55.0..=220.).contains(v));
    if p.info["matched"] == true {
        let period = grid::matched_period(&old, release, body, tempo?, p.info["bpm_in"].as_f64());
        pulse = Some(6000. / period);
        let initial = (origin as f64 + lead as f64 - p.leading as f64) / HOP as f64;
        join = initial + ((ideal - initial) / period).round() * period;
        if join < ideal - 10. {
            join += period;
        }
        if join + delay > release as f64 + 31. {
            return None;
        }
    } else if let Some(bpm) = tempo
        && let Some(t) = grid::next_hit(&old, release, body, 6000. / bpm)
    {
        join = t - delay;
        pulse = Some(bpm);
    }
    let join = (join * HOP as f64).round() as usize;
    let finish = if restore {
        len
    } else {
        end.max((release + 140) * HOP).min(len)
    };
    if join < origin + RATE
        || join + RATE * 35 / 100 > finish
        || finish - join > p.frames
        || lead + finish - join + p.recovery + RATE > head.len() / FRAME
    {
        return None;
    }
    // An unusually quiet, sustained instrumental may work under the
    // ending. Keep the alternative separate from the direct transition.
    let pickup = if level < body - 6.
        && p.info["matched"] != true
        && new.get(at..at + 220)?.as_chunks::<20>().0.iter().all(|w| {
            let v = db(average(w));
            v > body - 21. && v < body - 3.
        }) {
        p.info["bpm_in"]
            .as_f64()
            .filter(|x| (60.0..=210.).contains(x))
            .map_or(0, |tempo| (240. * RATE as f64 / tempo).round() as usize)
    } else {
        0
    };
    Some(Landing {
        end: release * HOP,
        first,
        lead,
        finish,
        join,
        pickup,
        pulse,
        lift: support(&new, at, body),
    })
}

fn ramp(t: f64) -> f32 {
    let t = t.clamp(0., 1.) as f32;
    t * t * (3. - 2. * t)
}

impl Landing {
    pub(super) fn variant(&self, base: &Plan, len: usize, name: &str) -> Option<Plan> {
        let mut p = base.clone();
        let mut join = self.join;
        // A quieter final syllable may still arrive after the main note.
        // Test the next one or two whole beats on the same established
        // grid. Keep both source boundaries and bound the potential gap.
        if matches!(name, "after_beat" | "after_two") {
            if base.info["matched"] != true {
                return None;
            }
            let beats = if name == "after_beat" { 1. } else { 2. };
            let offset = (beats * 60. * RATE as f64 / self.pulse?).round() as usize;
            join = join.checked_add(offset)?;
            let wait = join
                .checked_add(self.first - self.lead)?
                .saturating_sub(self.end);
            if wait > 60 * HOP || self.finish.checked_sub(join)? < 35 * HOP {
                return None;
            }
        }
        if name == "pickup" {
            if self.pickup == 0 {
                return None;
            }
            join = join.checked_sub(self.pickup)?;
            if join < len - base.target() || self.finish - join > base.frames {
                return None;
            }
        }
        let open =
            ((self.first - self.lead) as f64 * 0.78).clamp(0.006 * RATE as f64, 0.12 * RATE as f64);
        if name == "opening" {
            if self.lead != base.leading {
                return None;
            }
            let n = p.curve.len() - 1;
            let target = p.curve[n][1];
            for (i, [_, b, _, y]) in p.curve.iter_mut().enumerate().take(n).skip(1) {
                let fraction = if *b > 1e-6 { *y / *b } else { 1. };
                *b = b.max(target * ramp(i as f64 * p.frames as f64 / n as f64 / open));
                *y = *b * fraction;
            }
            p.info["volume_mode"] = "opening".into();
            return Some(p);
        }

        let frames = self.finish - join;
        let db = if name == "support" { self.lift? } else { 0. };
        if name == "placement" {
            // Same normalized automation as A, evaluated over a shorter span.
            p.frames = frames;
            p.beat_frames = None;
            p.center_beat = None;
        } else {
            p = Plan::plain(frames)?;
            let gain = 10f32.powf(db / 20.);
            if db > 0. {
                p.recovery = (3 * RATE).checked_sub(frames)?.min(2 * RATE);
                if p.recovery < RATE / 2 {
                    return None;
                }
            }
            let n = p.curve.len() - 1;
            let hold = self.end.saturating_sub(join);
            for (i, row) in p.curve.iter_mut().enumerate() {
                let at = i as f64 * frames as f64 / n as f64;
                let out = 1. - ramp((at - hold as f64) / (frames - hold) as f64);
                let input = gain * ramp(at / open);
                *row = [out, input, 0., 0.];
            }
        }
        p.leading = self.lead;
        p.trailing = len - self.finish;
        let rate = RATE as f64;
        p.info = json!({
            "style":"release","curve":"auto","intro":p.offset(),
            "outro":p.trailing as f64/rate,"bass":name=="placement" && base.info["bass"]==true,
            "bpm_in":base.info["bpm_in"],"bpm_out":base.info["bpm_out"],
            "matched":false,"was_matched":base.info["matched"]==true,
            "release_frame":self.end,"first_attack_frame":self.first,
            "landing_pulse_bpm":self.pulse,
            "volume_mode":name,"analysis_ms":base.info["analysis_ms"]
        });
        if db > 0. {
            p.info["level_db"] = db.into();
            p.info["recovery_seconds"] = (p.recovery as f64 / rate).into();
        }
        if name == "placement" {
            for key in [
                "level_db",
                "recovery_seconds",
                "filter_mode",
                "filter_curve",
                "eq_mode",
                "pivot",
                "bass_width",
                "bass_focus",
                "spectral_mix",
            ] {
                if let Some(value) = base.info.get(key) {
                    p.info[key] = value.clone();
                }
            }
        }
        Some(p)
    }
}

#[test]
fn keep_the_last_active_phrase_and_the_first_note() {
    let tail = [vec![0.025; 800], vec![0.00002; 200]].concat();
    let head = [vec![0.; 53], vec![0.01; 947]].concat();
    let (at, _) = ending(&tail, 820).unwrap();
    assert!(at.abs_diff(800) <= 4);
    assert_eq!(entry(&head, 0).unwrap().0, 53);
    assert!(entry(&head, 260).is_none());
    let mut returning = tail;
    returning[970..990].fill(0.024);
    assert!(ending(&returning, 820).is_none());
    assert!(ending(&[0.01; 500], 500).is_none());
    assert!(ending(&[0.; 500], 500).is_none());
    assert!(entry(&[0.; 200], 0).is_none());
}

#[test]
fn extra_level_requires_a_quiet_sustained_pickup_and_full_recovery() {
    let mut music = vec![0.002; 400];
    let lift = support(&music, 10, -15.).unwrap();
    assert!(lift > 0. && lift <= 3.);
    music[55..75].fill(0.);
    assert!(support(&music, 10, -15.).is_none());
    music[55..75].fill(0.05);
    assert!(support(&music, 10, -15.).is_none());
    let base = Plan::plain(5 * RATE).unwrap();
    let edge = Landing {
        end: 8 * RATE,
        first: RATE / 10,
        lead: 0,
        finish: 10 * RATE,
        join: 8 * RATE,
        pickup: 0,
        lift: Some(lift),
        pulse: None,
    };
    let p = edge.variant(&base, 10 * RATE, "support").unwrap();
    assert_eq!(p.frames + p.recovery, 3 * RATE);
    assert_eq!(p.curve[0], [1., 0., 0., 0.]);
    assert!((1.0..1.413).contains(&p.curve.last().unwrap()[1]));
    assert!(
        Landing { lift: None, ..edge }
            .variant(&base, 10 * RATE, "support")
            .is_none()
    );
}

#[test]
fn a_return_needs_a_full_tail_and_never_licenses_an_earlier_cut() {
    let old = [
        vec![0.04; 800],
        vec![0.0001; 100],
        vec![0.04; 100],
        vec![0.0001; 145],
    ]
    .concat();
    let (release, body) = ending(&old, 800).unwrap();
    assert!(release.abs_diff(1000) <= 4);
    assert_eq!(resonance(&old, release, body), release);
    let decay = [vec![0.04; 800], vec![0.01; 120], vec![0.0001; 145]].concat();
    let (release, body) = ending(&decay, 920).unwrap();
    assert!((release - 40..release).contains(&resonance(&decay, release, body)));
}

#[test]
fn variants_do_not_spend_additional_source_samples() {
    let mut p = Plan::plain(5 * RATE).unwrap();
    p.trailing = RATE;
    let edge = Landing {
        end: 8 * RATE,
        first: RATE / 10,
        lead: 0,
        finish: 10 * RATE,
        join: 8 * RATE,
        pickup: RATE,
        pulse: None,
        lift: None,
    };
    for name in ["placement", "opening", "release", "pickup"] {
        let variant = edge.variant(&p, 10 * RATE, name).unwrap();
        assert!(variant.leading <= p.leading && variant.trailing <= p.trailing);
        assert!(variant.curve.iter().flatten().all(|v| v.is_finite()));
        assert_eq!(variant.curve[0], [1., 0., 0., 0.]);
        assert_eq!(*variant.curve.last().unwrap(), [0., 1., 0., 0.]);
    }
    let slower = Landing {
        end: 8 * RATE + 25 * HOP,
        pulse: Some(120.),
        ..edge
    };
    assert!(slower.variant(&p, 10 * RATE, "after_beat").is_none());
    p.info["matched"] = true.into();
    assert!(edge.variant(&p, 10 * RATE, "after_beat").is_none());
    let beat = slower.variant(&p, 10 * RATE, "after_beat").unwrap();
    assert_eq!(beat.frames, RATE * 3 / 2);
    assert_eq!((beat.trailing, beat.leading), (0, 0));
    assert!(slower.variant(&p, 10 * RATE, "after_two").is_none());
    let close = Landing {
        end: 8 * RATE + 60 * HOP,
        ..slower
    };
    let second = close.variant(&p, 10 * RATE, "after_two").unwrap();
    assert_eq!(second.frames, RATE);
    for key in [
        "preserve_edges",
        "loop_beats",
        "vocal_after",
        "mix_reference",
        "effect",
    ] {
        let mut guarded = p.clone();
        guarded.info[key] = true.into();
        assert!(!eligible(&guarded));
    }
}
