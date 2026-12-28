//! Phase evidence near the actual ending. Never double a tempo just
//! because another tempo estimate happens to be close to that octave.
use super::{average, db};

#[derive(Debug)]
struct Pulse {
    phase: f64,
    strength: f64,
    cycles: usize,
}

fn pulse(old: &[f64], off: usize, level: f64, period: f64) -> Option<Pulse> {
    let power = 10f64.powf(level / 10.);
    let mut peaks = Vec::new();
    let mut x = 0.;
    let mut y = 0.;
    let mut sum = 0.;
    for i in off.saturating_sub(460)..off.saturating_sub(8) {
        let after = average(old.get(i + 5..i + 9)?);
        let rise = db(after) - db(average(&old[i..i + 4]));
        let weight = (rise - 1.5).max(0.) * (after / power).min(1.);
        let at = (i + 4) as f64;
        let (s, c) = (std::f64::consts::TAU * at / period).sin_cos();
        x += weight * c;
        y += weight * s;
        sum += weight;
        if weight >= 1. {
            peaks.push(at);
        }
    }
    if sum <= 0. {
        return None;
    }
    let phase = y.atan2(x) * period / std::f64::consts::TAU;
    let mut last = None;
    let mut cycles = 0;
    for t in peaks {
        let beat = (t - phase) / period;
        let cycle = beat.round() as i32;
        if (beat - beat.round()).abs() <= 0.15 && last != Some(cycle) {
            cycles += 1;
            last = Some(cycle);
        }
    }
    Some(Pulse {
        phase,
        strength: x.hypot(y) / sum,
        cycles,
    })
}

#[cfg(test)]
pub(super) fn matched_period(
    old: &[f64],
    off: usize,
    level: f64,
    bpm: f64,
    incoming: Option<f64>,
) -> f64 {
    let period = 6000. / bpm;
    if bpm * 2. <= 210.
        && incoming.is_some_and(|b| (b / (2. * bpm) - 1.).abs() <= 0.04)
        && let Some(fast) = pulse(old, off, level, period / 2.)
        && fast.cycles >= 4
        && fast.strength > 0.45
        && fast.strength > pulse(old, off, level, period).map_or(0., |p| p.strength) + 0.15
    {
        period / 2.
    } else {
        period
    }
}

pub(super) fn next_hit(old: &[f64], off: usize, level: f64, period: f64) -> Option<f64> {
    let p = pulse(old, off, level, period)?;
    if p.strength < 0.2 || p.cycles < 3 {
        return None;
    }
    let near = p.phase + ((off as f64 + 5. - p.phase) / period).round() * period;
    (-5.0..=26.).contains(&(near - off as f64)).then_some(near)
}

#[test]
fn require_local_pulse_evidence_before_resolving_a_half_tempo() {
    let mut old = vec![1e-6; 820];
    for start in (40..800).step_by(40) {
        old[start..start + 8].fill(0.1);
    }
    assert_eq!(matched_period(&old, 800, -10., 75., Some(150.)), 40.);
    assert_eq!(matched_period(&old, 800, -10., 75., Some(115.)), 80.);
    for start in (40..800).step_by(80) {
        old[start..start + 8].fill(1e-6);
    }
    assert_eq!(matched_period(&old, 800, -10., 75., Some(150.)), 80.);
    old.fill(0.);
    assert_eq!(matched_period(&old, 800, -10., 75., Some(150.)), 80.);
    assert!(next_hit(&old, 800, -10., 80.).is_none());
}

// A breath or other pickup can precede the repeated low attacks by half
// a beat. Verify the following pulse train and a real second attack.
// An octave relationship between two global tempo estimates is insufficient.
#[cfg(test)]
pub(super) fn verified_pickup(low: &[f64], full: &[f64], first: usize, period: f64) -> bool {
    if !(27.0..=110.0).contains(&period) {
        return false;
    }
    let attack = |power: &[f64], t: f64| {
        let center = t.round() as usize;
        (center.saturating_sub(4).max(5)..=center + 4).any(|i| {
            let Some(after) = power.get(i..i + 5) else {
                return false;
            };
            let level = db(average(after));
            level > -36. && level > db(average(&power[i - 5..i])) + 4.
        })
    };
    let start = first as f64;
    let main = start + 0.5 * period;
    if !attack(full, main) {
        return false;
    }
    let votes = |phase: f64| {
        (0..13)
            .filter(|&i| attack(low, phase + i as f64 * period))
            .count()
    };
    let shifted = votes(main);
    shifted >= 5 && shifted >= votes(start) + 2
}

#[test]
fn subdivision_needs_the_first_accent_and_more_repeated_low_attacks() {
    let mut power = vec![1e-6; 610];
    let mut full = power.clone();
    for at in (70..570).step_by(40) {
        power[at..at + 7].fill(0.02);
    }
    assert!(!verified_pickup(&power, &full, 50, 40.));
    full[70..77].fill(0.02);
    assert!(verified_pickup(&power, &full, 50, 40.));
    assert!(!verified_pickup(&power[..190], &full, 50, 40.));
    for at in (50..550).step_by(40) {
        power[at..at + 7].fill(0.02);
    }
    assert!(!verified_pickup(&power, &full, 50, 40.));
}
