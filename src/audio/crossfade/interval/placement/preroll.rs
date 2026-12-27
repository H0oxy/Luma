//! A late, isolated consonant or percussion accent may survive the
//! broad-band descent. Restore the incoming pre-roll before trying to
//! carry a quiet tail through the arrival. No vocal identity is inferred.
use super::{FRAME, HOP, average, db};
#[cfg(test)]
use super::{Landing, Plan, RATE, attack::low, energy, ramp};

pub(super) fn detail(pcm: &[u8]) -> Vec<f64> {
    let mut previous = [0.; 2];
    pcm.as_chunks::<{ HOP * FRAME }>()
        .0
        .iter()
        .map(|w| {
            let mut sum = 0.;
            for &[a, b, c, d] in w.as_chunks::<FRAME>().0 {
                for (prev, raw) in previous.iter_mut().zip([[a, b], [c, d]]) {
                    let sample = f64::from(i16::from_le_bytes(raw)) / 32768.;
                    sum += (sample - *prev).powi(2);
                    *prev = sample;
                }
            }
            sum / (2 * HOP) as f64
        })
        .collect()
}

pub(super) fn final_accent(power: &[f64]) -> Option<usize> {
    let mut best = None;
    let mut start = None;
    let mut strength = 5.;
    for i in 10..power.len().saturating_sub(9) {
        let level = db(average(&power[i..i + 10]));
        let rise = level - db(average(&power[i - 10..i]));
        if level < -52. || rise < 5. {
            continue;
        }
        let first = *start.get_or_insert(i);
        if i > first + 16 {
            // Multiple returns cannot be assumed to be the same release.
            return None;
        }
        if rise > strength {
            best = Some(i);
            strength = rise;
        }
    }
    best
}

#[cfg(test)]
fn balance(old: &[f64], new: &[f64], arrival: usize, first: usize) -> Option<f32> {
    let before = |len| {
        old.get(arrival.checked_sub(len)?..arrival)
            .map(|w| db(average(w)))
    };
    let after = |len| new.get(first..first + len).map(|w| db(average(w)));
    let tail = before(100)?;
    let previous = db(average(old.get(arrival.checked_sub(200)?..arrival - 100)?));
    let reserve = previous - tail;
    // Leave the previous phrase louder than this tail. Do not recover
    // a noise floor, an isolated click or a second foreground voice.
    if reserve < 2. || tail < -35. || before(40)? > tail || after(100)? < -29. {
        return None;
    }
    let pressure = (after(40)? - before(40)?).max(after(100)? - tail);
    let lift = (pressure - 4.5).min(reserve).min(3.);
    (lift >= 1.).then_some(lift as f32)
}

#[cfg(test)]
fn bass_arrival(old: &[u8], new: &[u8], arrival: usize, first: usize) -> Option<()> {
    let old = low(old.get(arrival.checked_sub(30 * HOP)? * FRAME..arrival * FRAME)?);
    let new = low(new.get(first.checked_sub(20 * HOP)? * FRAME..(first + 15 * HOP) * FRAME)?);
    let after = db(average(&new[20..]));
    (db(average(&old[10..])) > -31. && after > -29. && after > db(average(&new[..20])) + 6.)
        .then_some(())
}

#[cfg(test)]
impl Landing {
    pub(in crate::audio::crossfade) fn preroll(
        &self,
        base: &Plan,
        old: &[u8],
        new: &[u8],
        name: &str,
    ) -> Option<Plan> {
        let lead = self.lead.min(self.first.saturating_sub(85 * HOP));
        if self.lead - lead < 20 * HOP || self.first - lead < 35 * HOP {
            return None;
        }
        let origin = self.join.checked_add(self.first - self.lead)?;
        let mut arrival = origin;
        let mut accent = None;
        let body_only = matches!(name, "tail_body" | "tail_body_swap");
        if body_only {
            // Only a quiet but audible high-frequency lead-in justifies
            // separating the upper band from a gain change on the tail.
            let pre = new.get((self.first - 22 * HOP) * FRAME..(self.first - 4 * HOP) * FRAME)?;
            if db(average(&detail(pre))) < -48. || db(average(&energy(pre))) > -30. {
                return None;
            }
        }
        let upbeat = matches!(name, "upbeat" | "upbeat_support");
        let mut half_beat = None;
        if name != "preroll" {
            let from = origin + 10 * HOP;
            let to = self.finish.min(origin + 85 * HOP);
            let at = from + final_accent(&detail(old.get(from * FRAME..to * FRAME)?))? * HOP;
            accent = Some(at);
            // Preserve a previously verified phase. Without a local grid,
            // wait for the transient itself to finish.
            arrival = if upbeat {
                let bpm = self.pulse?;
                let period = 60. * RATE as f64 / bpm;
                let head = new.get(..(self.first + 6 * RATE) * FRAME)?;
                if base.info["matched"] != true
                    || (base.info["bpm_in"].as_f64()? / bpm - 1.).abs() > 0.04
                    || !super::grid::verified_pickup(
                        &low(head),
                        &energy(head),
                        self.first / HOP,
                        period / HOP as f64,
                    )
                {
                    return None;
                }
                half_beat = Some(period / 2.);
                origin + (1.5 * period).round() as usize
            } else if let Some(bpm) = self.pulse {
                origin + (60. * RATE as f64 / bpm).round() as usize
            } else {
                at + 15 * HOP
            };
            let gap = if upbeat { 10..=35 } else { 0..=20 };
            if arrival + 2 * HOP < at
                || !gap.contains(&(arrival.saturating_sub(at) / HOP))
                || arrival > self.end + 60 * HOP
            {
                return None;
            }
        }
        let rise = self.first - lead;
        let join = arrival.checked_sub(rise)?;
        let len = old.len() / FRAME;
        if join < len - base.target()
            || self.finish.checked_sub(join)? > base.frames
            || self.finish.checked_sub(arrival)? < 35 * HOP
        {
            return None;
        }
        let boost = if body_only || matches!(name, "tail_support" | "tail_swap" | "upbeat_support")
        {
            balance(&energy(old), &energy(new), arrival / HOP, self.first / HOP)?
        } else {
            0.
        };
        let swap = matches!(name, "tail_swap" | "tail_body_swap");
        if swap {
            bass_arrival(old, new, arrival, self.first)?;
        }
        let edge = Landing {
            lead,
            join,
            end: self.end.max(arrival - (self.first - self.lead)),
            ..*self
        };
        let mut p = edge.variant(base, len, name)?;
        let n = (p.curve.len() - 1) as f64;
        let hit = rise as f64;
        let width = (12 * HOP) as f64;
        let center = hit - (9 * HOP) as f64;
        let mut upper = Vec::new();
        let rise_time = half_beat.unwrap_or(hit).min(0.55 * hit);
        for (i, [a, b, x, y]) in p.curve.iter_mut().enumerate() {
            let t = i as f64 * p.frames as f64 / n;
            *b = ramp(t / (9 * HOP) as f64);
            let shape = ramp(t / rise_time) * (1. - ramp((t - hit) / (48 * HOP) as f64));
            let gain = 10f32.powf(boost * shape / 20.);
            *a *= gain;
            if body_only {
                upper.push(1. - gain.recip());
            }
            if swap {
                let trade = ramp(0.5 + (t - center) / width);
                *x = *a * trade;
                *y = *b * (1. - trade);
            }
        }
        p.info["release_frame"] = self.end.into();
        p.info["late_accent_frame"] = accent.into();
        p.info["tail_support_db"] = boost.into();
        if body_only {
            p.processing
                .treble
                .get_or_insert_with(Default::default)
                .soften_exit(&upper, 0., 1.);
            p.info["tail_upper_unboosted"] = true.into();
        }
        if upbeat {
            p.info["pickup_beats"] = 0.5.into();
        }
        if swap {
            p.info["bass"] = true.into();
            p.info["eq_mode"] = "early".into();
            p.info["pivot"] = (center / p.frames as f64).into();
            p.info["bass_width"] = (width / p.frames as f64).into();
        }
        Some(p)
    }
}

#[test]
fn separate_a_last_accent_from_repeated_returns() {
    let mut hf = vec![1e-7; 75];
    assert!(final_accent(&hf).is_none());
    hf[21..28].fill(0.00005);
    assert!(final_accent(&hf).unwrap().abs_diff(21) <= 3);
    hf[55..62].fill(0.00005);
    assert!(final_accent(&hf).is_none());
}

#[test]
fn only_support_audible_falling_resonance() {
    let mut tail = vec![0.01; 315];
    let loud = vec![0.03; 200];
    assert!(balance(&tail, &loud, 280, 30).is_none());
    tail[180..240].fill(0.005);
    tail[240..].fill(0.003);
    assert_eq!(balance(&tail, &loud, 280, 30), Some(3.));
    assert!(balance(&tail, &loud, 170, 30).is_none());
    assert!(balance(&tail, &[1e-5; 200], 280, 30).is_none());
    tail[180..].fill(1e-7);
    assert!(balance(&tail, &loud, 280, 30).is_none());
}
