//! Two different reasons to preserve a tail. A second instrumental
//! attack can follow a genuine rest. A fading drum pattern can provide
//! a measured pulse even when the broad-band envelope has lost it.
#[cfg(test)]
use super::{FRAME, HOP, Landing, Plan, RATE, attack::low, energy, ramp};
use super::{average, db};

#[cfg(test)]
fn rest(input: &[f64]) -> Option<usize> {
    let opening = db(average(input.get(..15)?));
    if opening < -24. {
        return None;
    }
    let gap = (12..48).find(|&i| {
        input
            .get(i..i + 18)
            .is_some_and(|s| db(average(s)) < opening - 18.)
    })?;
    (gap + 18..105).find(|&i| {
        input
            .get(i..i + 5)
            .is_some_and(|s| db(average(s)) > opening - 6.)
    })
}

// Use actual low rises at regular intervals. Do not equate a louder
// syllable, the largest peak or a single click with a pulse train.
pub(super) fn hits(power: &[f64]) -> Vec<usize> {
    let mut list = Vec::<(usize, f64)>::new();
    for i in 8..power.len().saturating_sub(8) {
        let before = db(average(&power[i - 8..i]));
        let level = db(average(&power[i..i + 8]));
        let rise = level - before;
        if level < -33. || rise < 5. {
            continue;
        }
        if let Some((at, best)) = list.last_mut()
            && i - *at < 14
        {
            if rise > *best {
                *at = i;
                *best = rise;
            }
        } else {
            list.push((i, rise));
        }
    }
    list.into_iter().map(|x| x.0).collect()
}

#[cfg(test)]
fn next_pulse(hits: &[usize], release: usize, beat: f64) -> Option<usize> {
    hits.iter().copied().find(|&i| {
        (release + 5..=release + 55).contains(&i)
            && (1..=4).all(|n| {
                let expected = i as f64 - beat * n as f64;
                hits.iter().any(|&v| (v as f64 - expected).abs() <= 4.)
            })
    })
}

#[cfg(test)]
impl Landing {
    pub(in crate::audio::crossfade) fn bridge(
        &self,
        base: &Plan,
        old: &[u8],
        new: &[u8],
        name: &str,
    ) -> Option<Plan> {
        let len = old.len() / FRAME;
        if name == "linger" {
            let at = self.first * FRAME;
            let source = energy(new.get(at..at + 110 * HOP * FRAME)?);
            let delay = rest(&source)? * HOP + self.first - self.lead;
            if self.join + delay + RATE / 3 > self.finish || self.join + delay <= self.end {
                return None;
            }
            // Do not fill the pause with a prominent old note or word.
            let echo =
                energy(old.get((self.join + delay / 2) * FRAME..(self.join + delay) * FRAME)?);
            if echo.is_empty() || db(average(&echo)) > -30. {
                return None;
            }
            let mut p = self.variant(base, len, name)?;
            let n = p.curve.len() - 1;
            for (i, [a, ..]) in p.curve.iter_mut().enumerate() {
                let at = i as f64 * p.frames as f64 / n as f64;
                *a = 1. - ramp((at - delay as f64) / (p.frames - delay) as f64);
            }
            p.info["tail_hold_seconds"] = (delay as f64 / RATE as f64).into();
            return Some(p);
        }
        // Keep a previous verified alignment intact. Only reconsider
        // a tail with its own supported local low-frequency pulse.
        if base.info["matched"] == true {
            return None;
        }
        let bpm = base.info["bpm_out"]
            .as_f64()
            .filter(|v| (65.0..=185.0).contains(v))?;
        let first = self.first / HOP;
        let attack = hits(&low(new.get(..(first + 25) * HOP * FRAME)?))
            .into_iter()
            .find(|&x| x.abs_diff(first) <= 4)?;
        let start = (self.end / HOP).saturating_sub(420);
        let end = (self.end / HOP + 70).min(len / HOP);
        let grid = hits(&low(old.get(start * HOP * FRAME..end * HOP * FRAME)?));
        let beat = next_pulse(&grid, self.end / HOP - start, 6000. / bpm)? + start;
        // Restore a little quiet pre-roll where available, without
        // extending the skip or modifying the first attack.
        let lead = self.lead.min(attack.saturating_sub(18) * HOP);
        let rise = attack * HOP - lead;
        if rise < 12 * HOP {
            return None;
        }
        let join = (beat * HOP).checked_sub(rise)?;
        let frames = self.finish.checked_sub(join)?;
        if join < len - base.target() + RATE || frames > base.frames || frames < rise + RATE / 3 {
            return None;
        }
        let edge = Landing {
            lead,
            join,
            pulse: Some(bpm),
            ..*self
        };
        let mut p = edge.variant(base, len, name)?;
        p.info["pulse_frame"] = (beat * HOP).into();
        p.info["incoming_pulse_frame"] = (attack * HOP).into();
        if name == "pulse_swap" {
            let width = 10 * HOP;
            let center = rise - 6 * HOP;
            let n = p.curve.len() - 1;
            for (i, [a, b, x, y]) in p.curve.iter_mut().enumerate() {
                let at = i as f64 * frames as f64 / n as f64;
                let trade = ramp(0.5 + (at - center as f64) / width as f64);
                *x = *a * trade;
                *y = *b * (1. - trade);
            }
            p.info["bass"] = true.into();
            p.info["eq_mode"] = "early".into();
            p.info["pivot"] = (center as f64 / frames as f64).into();
            p.info["bass_width"] = (width as f64 / frames as f64).into();
        }
        Some(p)
    }
}

#[test]
fn wait_for_a_real_reentry_and_a_confirmed_grid() {
    let mut notes = vec![0.02; 130];
    assert!(rest(&notes).is_none());
    notes[37..].fill(0.00001);
    assert!(rest(&notes).is_none());
    notes[73..].fill(0.02);
    assert!(rest(&notes).unwrap().abs_diff(73) <= 4);
    let mut power = vec![0.00001; 360];
    for start in (75..340).step_by(50) {
        power[start..start + 9].fill(0.01);
    }
    let h = hits(&power);
    assert_eq!(next_pulse(&h, 310, 50.), Some(325));
    assert!(next_pulse(&h, 310, 40.).is_none());
    assert!(next_pulse(&h[2..], 310, 50.).is_none());
}
