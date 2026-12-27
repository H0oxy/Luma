//! Short windows of the two rendered contributions, actual stereo sum,
//! and both dry sources. Keep a second grid for the old recording when
//! the original estimate began partway through a source cell.
use super::{HOP, RATE, START, Sample};
use std::ops::Range;

pub(super) const LOW: usize = 0;
pub(super) const MID: usize = 1;
pub(super) const HIGH: usize = 2;
pub(super) const FULL: usize = 3;
pub(super) const AT: usize = START / HOP;

// SOS in the same order as the offline causal filters in measure.py.
// With symmetric edge coefficients b2 = b0, a0 = 1.
type Coeff = [f64; 4];
const HP25: Coeff = [
    0.997484527988957,
    -1.994969055977914,
    -1.9949627283684663,
    0.9949753835873623,
];
const LP130: Coeff = [
    0.00008465374494441103,
    0.00016930748988882205,
    -1.9738076009464798,
    0.9741462159262574,
];
const MID_A: Coeff = [
    0.021673798128332356,
    0.04334759625666471,
    -1.5636706842918062,
    0.6543119675379547,
];
const MID_B: Coeff = [1., -2., -1.960717453217777, 0.9616334623951368];
const HP2500: Coeff = [
    0.7770237852040117,
    -1.5540475704080234,
    -1.5036953412992213,
    0.6043997995168271,
];
type State = [f64; 2];
fn filter(x: f64, [b, c, d, e]: Coeff, state: &mut State) -> f64 {
    let v = b * x;
    let y = v + state[0];
    state[0] = state[1] + c * x - d * y;
    state[1] = v - e * y;
    y
}
fn separate(x: f32, state: &mut [State; 6]) -> [f64; 4] {
    let x = f64::from(x);
    let hp = filter(x, HP25, &mut state[0]);
    let low = filter(hp, LP130, &mut state[1]);
    let mid = filter(x, MID_A, &mut state[3]);
    [
        filter(low, LP130, &mut state[2]),
        filter(mid, MID_B, &mut state[4]),
        filter(x, HP2500, &mut state[5]),
        x,
    ]
}
pub(super) fn db(p: f64) -> f64 {
    10. * p.max(1e-10).log10()
}

// L/R mean square for each wet side, the callback, then the dry sources.
// Retain the mid (mono) power for both wet sides and the sum too.
#[derive(Clone, Copy, Default)]
pub(super) struct Power(pub(super) [f64; 8]);
impl Power {
    fn add(&mut self, i: usize, left: f64, right: f64) {
        self.0[i] += 0.5 * (left * left + right * right);
        if i < 3 {
            self.0[5 + i] += 0.25 * (left + right).powi(2);
        }
    }
    pub(super) fn level(&self, i: usize) -> f64 {
        db(self.0[i])
    }
    pub(super) fn gain(&self, side: usize) -> f64 {
        self.level(side) - self.level(side + 3)
    }
    pub(super) fn other(&self, side: usize) -> f64 {
        self.level(1 - side) - self.level(side)
    }
}
pub(super) type Cell = [Power; 4];
pub(super) fn mean(blocks: &[Cell], band: usize) -> Power {
    let mut p = Power::default();
    for row in blocks {
        for (sum, &v) in p.0.iter_mut().zip(&row[band].0) {
            *sum += v;
        }
    }
    for v in &mut p.0 {
        *v /= blocks.len() as f64;
    }
    p
}

pub(super) struct Profile {
    pub(super) frames: usize,
    pub(super) join: usize,
    pub(super) cells: Vec<Cell>,
    outgoing: Vec<Cell>,
    head_gain: Option<f64>,
}

impl Profile {
    pub(super) fn measure(samples: &[Sample], join: usize, length: usize) -> Self {
        let offset = (HOP - join % HOP) % HOP;
        let mut cells = Vec::with_capacity(samples.len() / HOP);
        let mut outgoing = if offset != 0 {
            Vec::with_capacity(samples.len() / HOP)
        } else {
            Vec::new()
        };
        let mut state = [[[[0.; 2]; 6]; 2]; 5];
        let mut sum = Cell::default();
        let mut shifted = Cell::default();
        let mut gain = None;
        let finish = |s: &mut Cell| {
            let mut out = std::mem::take(s);
            for p in &mut out {
                for v in &mut p.0 {
                    *v /= HOP as f64;
                }
            }
            out
        };
        for (j, f) in samples.iter().enumerate() {
            for (i, [l, r]) in [f.wet[0], f.wet[1], f.mix, f.dry[0], f.dry[1]]
                .into_iter()
                .enumerate()
            {
                let left = separate(l, &mut state[i][0]);
                let right = separate(r, &mut state[i][1]);
                for band in 0..4 {
                    sum[band].add(i, left[band], right[band]);
                    if offset != 0 && j >= offset {
                        shifted[band].add(i, left[band], right[band]);
                    }
                }
            }
            if j + 1 == START + RATE / 200 && db(sum[FULL].0[4] / (RATE / 200) as f64) > -36. {
                gain = Some(sum[FULL].gain(1));
            }
            if (j + 1).is_multiple_of(HOP) {
                cells.push(finish(&mut sum));
            }
            if offset != 0 && j >= offset && (j + 1 - offset).is_multiple_of(HOP) {
                outgoing.push(finish(&mut shifted));
            }
        }
        Self {
            frames: length,
            join,
            cells,
            outgoing,
            head_gain: gain,
        }
    }

    pub(super) fn source(&self, side: usize, ticks: Range<usize>) -> Option<&[Cell]> {
        // Both admitted plans start the incoming recording at sample zero.
        let (cells, origin) = if side == 1 {
            (&self.cells, 0)
        } else {
            let c = if self.outgoing.is_empty() {
                &self.cells
            } else {
                &self.outgoing
            };
            (c, self.join.div_ceil(HOP))
        };
        let idx = |tick: usize| tick.checked_add(AT)?.checked_sub(origin);
        cells.get(idx(ticks.start)?..idx(ticks.end)?)
    }

    fn intact(&self, first: usize) -> bool {
        if first < 2 * HOP && self.head_gain.is_some_and(|x| x < -3.) {
            return false;
        }
        let at = AT + first / HOP;
        for (width, floor) in [(2, -1.), (4, -1.), (10, -0.5)] {
            let cells = &self.cells[at..at + width];
            let full = mean(cells, FULL);
            if (width >= 4 && full.level(4) < -60.)
                || (full.level(4) > -36. || width >= 4) && full.gain(1) < floor
            {
                return false;
            }
            if width < 4 {
                continue;
            }
            let low = mean(cells, LOW);
            if low.level(4) > -33.
                && (low.gain(1) < -1.
                    || low.level(2) < low.level(4) - 3.
                    || low.level(7) < low.level(2) - 3.
                    || low.other(1) > -3.)
            {
                return false;
            }
            if width == 4 && !accent(cells, 1) {
                return false;
            }
        }
        true
    }
    fn competition(&self) -> [usize; 3] {
        let span = (self.frames + HOP / 2) / HOP;
        let mut totals = [0; 3];
        for i in AT..AT + span {
            let frame = mean(&self.cells[i..i + 12], MID);
            if (0..2).all(|s| frame.level(5 + s) > -35. && frame.0[5 + s] > 0.65 * frame.0[s]) {
                totals[0] += 1;
            }
            let bass = mean(&self.cells[i..i + 10], LOW);
            if bass.level(0).min(bass.level(1)) > -34. && bass.other(0).abs() < 7. {
                totals[1] += 1;
                if bass.level(2) - db(bass.0[0] + bass.0[1]) < -2.5 {
                    totals[2] += 1;
                }
            }
        }
        totals
    }

    fn two_attacks(&self, band: usize) -> bool {
        let width = if band == LOW { 6 } else { 3 };
        let floor = if band == HIGH { -39. } else { -34. };
        let end = AT + self.frames.div_ceil(HOP) + 20;
        let mut hits = [Vec::new(), Vec::new()];
        let change = |i: usize, side: usize| {
            let left = mean(&self.cells[i - width..i], band);
            let right = mean(&self.cells[i..i + width], band);
            right.level(side) - left.level(side)
        };
        for i in AT - 20..=end {
            let v = mean(&self.cells[i..i + width], band);
            for (s, list) in hits.iter_mut().enumerate() {
                if v.level(s) <= floor || v.level(s) < v.level(2) - 8. {
                    continue;
                }
                let jump = change(i, s);
                if jump >= 5. && jump > change(i - 1, s) && jump >= change(i + 1, s) {
                    list.push(i);
                }
            }
        }
        // Opposite-source attacks close enough to sound like a flam.
        // Require an actual valley between peaks of the summed waveform.
        let level = |i: usize| mean(&self.cells[i..i + 2], band).level(2);
        hits[0].iter().any(|&a| {
            hits[1].iter().any(|&b| {
                if !(4..=16).contains(&a.abs_diff(b)) {
                    return false;
                }
                let (left, right) = (a.min(b), a.max(b));
                distinct_peaks(left, right, width, floor, level)
            })
        })
    }

    // Bounded three-band proxy for a large spectral discontinuity. The
    // separate high-resolution offline FFT comparison remains independent.
    fn change(&self) -> f64 {
        let mut costs = Vec::new();
        let vector = |w: &[Cell]| [LOW, MID, HIGH].map(|b| mean(w, b).0[2].sqrt());
        let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        for i in (AT - 10..=AT + self.frames / HOP + 10).step_by(2) {
            let a = vector(&self.cells[i - 6..i]);
            let b = vector(&self.cells[i..i + 6]);
            let denom = (dot(a, a) * dot(b, b)).sqrt();
            if denom > 1e-6 {
                costs.push(1. - dot(a, b) / denom);
            }
        }
        if costs.is_empty() {
            return f64::NAN;
        }
        let idx = (costs.len() - 1) * 95 / 100;
        *costs.select_nth_unstable_by(idx, f64::total_cmp).1
    }

    pub(super) fn safe(&self, base: &Self, first: usize) -> bool {
        let [center, low, cancel] = self.competition();
        let [a, b, c] = base.competition();
        center <= 75.min(a + 12)
            && low <= b + 12
            && cancel <= c + 5
            && self.intact(first)
            && self.change() <= base.change() + 0.12
            && ![LOW, MID, HIGH]
                .into_iter()
                .any(|band| self.two_attacks(band))
    }
}

fn distinct_peaks(
    left: usize,
    right: usize,
    width: usize,
    floor: f64,
    level: impl Fn(usize) -> f64,
) -> bool {
    let peak = |i: usize| level(i) > floor && level(i) > level(i - 1) && level(i) >= level(i + 1);
    (left - 1..=(left + width).min(right - 1)).any(|x| {
        peak(x)
            && (right - 1..=right + width).any(|y| {
                if !(4..=16).contains(&(y - x)) || !peak(y) {
                    return false;
                }
                let threshold = level(x).min(level(y));
                (x + 1..y).any(|p| level(p) <= threshold - 2.)
            })
    })
}

#[test]
fn stronger_second_bass_peak_cannot_hide_a_distinct_first_hit() {
    let level = |i| match i {
        21 => -26.,
        26 => -15.,
        _ => -42.,
    };
    assert!(distinct_peaks(20, 25, 6, -34., level));
    assert!(!distinct_peaks(20, 25, 6, -34., |i| if i == 26 {
        -15.
    } else {
        -42.
    }));
    assert!(distinct_peaks(20, 25, 3, -39., |i| level(i) - 10.));
}

pub(super) fn accent(cells: &[Cell], side: usize) -> bool {
    [MID, HIGH].into_iter().all(|band| {
        let p = mean(cells, band);
        p.level(3 + side) <= -36. || (p.gain(side) >= -1. && p.other(side) <= 6.)
    })
}
