//! Local phase evidence on one side of a proposed source event.
//! A tempo hint alone never counts as a measured pulse.
use super::super::{average, db};
use super::events::Event;

// A much softer grace note may precede the sustained low attack. Do not
// move the first audible sound. Only refine the later bass landmark.
pub(super) fn main_attack(low: &[f64], at: usize) -> usize {
    let Some(w) = low.get(at..at + 33) else {
        return at;
    };
    let level = |i| db(average(&w[i..i + 6]));
    let Some(peak) = (8..=27).max_by(|&a, &b| level(a).total_cmp(&level(b))) else {
        return at;
    };
    if level(peak) < level(0) + 9. || level(peak) < level(peak - 7) + 6. {
        return at;
    }
    let threshold = level(peak) - 8.;
    at + (peak.saturating_sub(4)..peak + 5)
        .find(|&i| db(average(&w[i..i + 2])) >= threshold)
        .unwrap_or(peak)
}

#[test]
fn refine_a_soft_pickup_without_moving_an_equal_second_attack() {
    let mut x = vec![0.00001; 60];
    x[10..16].fill(0.001);
    x[30..36].fill(0.001);
    assert_eq!(main_attack(&x, 10), 10);
    x[30..36].fill(0.03);
    assert!(main_attack(&x, 10).abs_diff(30) <= 1);
}

pub(super) fn support(
    hits: &[usize],
    tick: usize,
    bpm: Option<f64>,
    outgoing: bool,
) -> (usize, Option<f64>) {
    let intervals: Vec<_> = hits
        .iter()
        .filter_map(|&t| {
            let d = if outgoing {
                tick.checked_sub(t)?
            } else {
                t.checked_sub(tick)?
            };
            (23..=444).contains(&d).then_some(d as f64)
        })
        .collect();
    let hint = bpm.filter(|b| (55.0..=220.).contains(b)).map(|b| 6000. / b);
    let mut best = (0, f64::INFINITY, None);
    for period in hint.into_iter().chain(intervals.iter().map(|d| d / 4.)) {
        if !(27.0..=110.).contains(&period) {
            continue;
        }
        let mut errors = Vec::new();
        for n in 1..=4 {
            let time = period * n as f64;
            if let Some(distance) = intervals
                .iter()
                .map(|t| (t - time).abs())
                .filter(|&x| x <= 4.)
                .min_by(f64::total_cmp)
            {
                errors.push(distance);
            }
        }
        let count = errors.len();
        let residual = errors.iter().sum::<f64>();
        // An inferred period must account for all four neighboring beats.
        // A stored tempo can tolerate one missing attack in that window.
        if (count == 4 || count == 3 && hint == Some(period))
            && (count > best.0 || count == best.0 && residual < best.1)
        {
            best = (count, residual, Some(period));
        }
    }
    (best.0, best.2)
}

pub(super) fn aligned(old: Event, new: Event) -> bool {
    let Some((a, b)) = old.period.zip(new.period) else {
        return false;
    };
    let ratio = a.max(b) / a.min(b);
    ratio <= 1.03 || old.pulses.min(new.pulses) == 4 && (ratio / 2. - 1.).abs() <= 0.03
}

#[test]
fn infer_both_directions_but_do_not_invent_an_octave_from_one_hit() {
    assert_eq!(
        support(&[100, 150, 200, 250], 300, None, true),
        (4, Some(50.))
    );
    assert_eq!(
        support(&[100, 150, 200, 250], 50, None, false),
        (4, Some(50.))
    );
    assert_eq!(support(&[150, 200, 250], 50, None, false), (0, None));
    assert_eq!(
        support(&[150, 200, 250], 50, Some(120.), false),
        (3, Some(50.))
    );
    assert_eq!(support(&[250], 50, Some(120.), false), (0, None));
}
