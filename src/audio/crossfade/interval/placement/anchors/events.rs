//! Candidate musical events on a common 10 ms source grid. The start of
//! the recording, its first audible note and its first kick need not agree.
use super::super::{attack, average, bridge, db, decay, ending, grid, percentile, preroll};
use super::pulse::support;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Event {
    pub tick: usize,
    pub kind: &'static str,
    pub pulses: usize,
    pub period: Option<f64>,
}

impl Event {
    fn new(
        tick: usize,
        kind: &'static str,
        hits: &[usize],
        bpm: Option<f64>,
        outgoing: bool,
    ) -> Self {
        let (pulses, period) = support(hits, tick, bpm, outgoing);
        Self {
            tick,
            kind,
            pulses,
            period,
        }
    }
}

fn level(x: &[f64], start: usize, n: usize) -> f64 {
    db(average(&x[start..start + n]))
}

pub(super) struct Exit {
    pub points: Vec<Event>,
    pub release: usize,
    pub last: usize,
}

pub(super) fn exits(
    old: &[f64],
    low: &[f64],
    tail: &[u8],
    end: usize,
    bpm: Option<f64>,
) -> Option<Exit> {
    let (release, body) = ending(old, end)?;
    let hits = bridge::hits(low);
    let mut points = vec![Event::new(release + 5, "phrase_end", &hits, bpm, true)];
    let mut add = |t: usize, kind| {
        if t >= old.len() {
            return;
        }
        let point = Event::new(t, kind, &hits, bpm, true);
        if let Some(near) = points.iter_mut().find(|e| t.abs_diff(e.tick) < 10) {
            if point.pulses >= 3 && point.pulses > near.pulses {
                *near = point;
            }
        } else {
            points.push(point);
        }
    };
    if let Some(bpm) = bpm.filter(|b| (55.0..=220.).contains(b))
        && let Some(t) = grid::next_hit(old, release, body, 6000. / bpm)
    {
        add(t.round() as usize, "pulse");
    }
    // A final low pulse can precede the end of the broad-band decay.
    // Do not mistake a one-beat hole in an ongoing pattern for an exit.
    if let Some(&hit) = hits
        .iter()
        .rev()
        .find(|&&i| i <= release && i + 120 >= release)
        && let Some(bpm) = bpm.filter(|b| (55.0..=220.).contains(b))
    {
        let t = hit + (6000. / bpm).round() as usize;
        if t.abs_diff(release) <= 65
            && t < low.len()
            && support(&hits, t, Some(bpm), true).0 == 4
            && low[t..]
                .windows(12)
                .all(|w| db(average(w)) < level(low, hit, 8) - 6.)
        {
            add(t, "missing_pulse");
        }
    }
    let last = old.windows(10).rposition(|w| db(average(w)) > -36.)? + 5;
    let mut last = last.max(release);
    if last > release + 400 {
        return None;
    }
    let detail = preroll::detail(tail);
    let origin = release.saturating_sub(10);
    let solo = detail
        .get(origin..)
        .and_then(preroll::final_accent)
        .map(|t| t + origin);
    if let Some(t) = solo.or_else(|| decay::echo(&detail, release)) {
        last = last.max(t + 12);
        if last > release + 400 || last + 8 >= old.len() {
            return None;
        }
        add(t + 14, "final_accent");
    }
    if old[release..last]
        .windows(15)
        .any(|w| db(average(w)) < -50.)
    {
        return None;
    }
    if last > release + 40 {
        add(last + 5, "decay_end");
    }
    Some(Exit {
        points,
        release,
        last,
    })
}

pub(super) fn first_sound(full: &[f64]) -> Option<usize> {
    let local = |n: usize| {
        percentile(
            &full
                .get(..n)?
                .windows(5)
                .map(|w| db(average(w)))
                .collect::<Vec<_>>(),
            0.8,
        )
    };
    // A later loud section should not move an already audible pickup.
    let body = local(400).filter(|v| *v >= -36.).or_else(|| local(800))?;
    let floor = (body - 24.).clamp(-50., -40.);
    let at = full.windows(3).position(|w| db(average(w)) > floor)?;
    let tick = (at..at + 3).find(|&i| db(full[i]) > floor)?;
    (tick <= 800 && body >= -36.).then_some(tick)
}

pub(super) fn entrances(full: &[f64], low: &[f64], first: usize, bpm: Option<f64>) -> Vec<Event> {
    let hits = bridge::hits(low);
    let mut events = vec![Event::new(first, "first", &hits, bpm, false)];
    // Require a quiet preparation, a resolved rise and sustained musical
    // material. A loud isolated kick or every beat in a groove is not a drop.
    let mut previous = None;
    for hit in hits.iter().copied() {
        if hit < 52 || hit + 110 > low.len() || hit < first + 25 {
            continue;
        }
        let Some(onset) = attack::find(low, hit, 10) else {
            continue;
        };
        let t = super::pulse::main_attack(low, onset);
        if t < 50
            || t + 100 > low.len()
            || t < first + 25
            || previous.is_some_and(|p| t.abs_diff(p) < 70)
        {
            continue;
        }
        let body = level(low, t, 40);
        let rise = body - level(low, t - 50, 50);
        let (pulses, period) = support(&hits, t, bpm, false);
        if rise < 6.
            || level(full, t + 40, 60) < -34.
            || (pulses < 2 && rise < 10.)
            || average(&low[t + 40..t + 100]) < 0.35 * average(&low[t..t + 40])
        {
            continue;
        }
        let previous_body = previous.map(|p| level(low, p, 40)).or_else(|| {
            low[first..t - 25]
                .windows(60)
                .filter(|w| w.as_chunks::<20>().0.iter().all(|s| db(average(s)) > -35.))
                .map(|w| db(average(w)))
                .max_by(f64::total_cmp)
        });
        let kind = if let Some(before) = previous_body {
            if t < first + 75 || level(low, t - 60, 60) > body.min(before) - 6. {
                continue;
            }
            "return"
        } else {
            "first_bass"
        };
        events.push(Event {
            tick: t,
            kind,
            pulses,
            period,
        });
        previous = Some(t);
    }
    // A full-band rest and instrumental pickup can resolve without a bass hit.
    for t in (first + 40)..full.len().min(1200).saturating_sub(100) {
        if level(full, t, 8) < -30.
            || level(full, t, 8) < level(full, t - 30, 30) + 9.
            || level(full, t + 8, 80) < -33.
            || [8, 28, 48, 68]
                .iter()
                .filter(|&&d| level(full, t + d, 20) >= level(full, t - 30, 30) + 3.)
                .count()
                < 3
            || db(full[t]) < level(full, t, 8) - 6.
            || events.iter().any(|e| e.tick.abs_diff(t) < 65)
        {
            continue;
        }
        events.push(Event::new(t, "body", &hits, bpm, false));
    }
    events.sort_by_key(|e| e.tick);
    events
}

#[test]
fn a_quiet_preparation_can_precede_a_sustained_late_entrance() {
    let mut full = vec![1e-10; 1100];
    full[115..150].fill(0.00006);
    full[411..].fill(0.0014);
    let low = vec![1e-10; full.len()];
    let first = first_sound(&full).unwrap();
    assert_eq!(first, 115);
    let events = entrances(&full, &low, first, None);
    assert_eq!(
        events.iter().map(|e| e.tick).collect::<Vec<_>>(),
        [115, 411]
    );
}

#[test]
fn separate_a_quiet_pickup_two_bass_sections_and_an_isolated_hit() {
    let mut full = vec![1e-8; 850];
    full[18..].fill(0.002);
    full[70..78].fill(0.04);
    let mut low = vec![1e-8; 850];
    low[70..78].fill(0.03);
    low[200..350].fill(0.008);
    low[480..].fill(0.08);
    let first = first_sound(&full).unwrap();
    assert_eq!(first, 18);
    let e = entrances(&full, &low, first, None);
    assert_eq!(e.len(), 3);
    assert_eq!(e[1].kind, "first_bass");
    assert!(e[1].tick.abs_diff(200) <= 1);
    assert_eq!(e[2].kind, "return");
    assert!(e[2].tick.abs_diff(480) <= 1);
    full[..3].fill(0.03);
    assert_eq!(first_sound(&full), Some(0));
}

#[test]
fn a_new_foreground_after_a_break_is_not_a_release() {
    let mut old = vec![0.02; 1000];
    old[800..].fill(1e-7);
    let low = vec![1e-7; old.len()];
    let end = exits(&old, &low, &[], 800, None).unwrap();
    assert!(end.release.abs_diff(800) <= 4);
    old[950..].fill(0.01);
    assert!(exits(&old, &low, &[], 800, None).is_none());
    old[910..970].fill(0.001);
    old[970..].fill(1e-7);
    assert!(exits(&old, &low, &[], 800, None).is_none());
}
