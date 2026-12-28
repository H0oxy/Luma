//! Approximate levels on the two dry source clocks. The independent audit
//! still checks phase, peaks and limiter behavior on the actual callback.
use super::{FRAME, HOP, db};
use crate::audio::normalize::Meter;

#[derive(Clone, Copy, Default)]
struct Level {
    k: f64,
    middle: f64,
    center: f64,
}

pub(super) struct Profile {
    edge: usize,
    sums: Vec<Level>,
}

impl Profile {
    pub(super) fn measure(samples: &[u8], from: usize, to: usize) -> Self {
        let data = samples.as_chunks::<{ FRAME * HOP }>().0;
        let edge = from.min(data.len());
        let stop = to.min(data.len()).max(edge);
        let mut meters = [Meter::default(), Meter::default()];
        let mut low = [0.; 2];
        let mut high = [0.; 2];
        let mut sums = vec![Level::default()];
        let mut sum = Level::default();
        for row in &data[edge..stop] {
            for frame in row.as_chunks::<FRAME>().0 {
                let mut both = 0.;
                for (i, &sample) in frame.as_chunks::<2>().0.iter().enumerate() {
                    let s = i16::from_le_bytes(sample);
                    sum.k += 0.5 * meters[i].energy(s);
                    let x = f64::from(s) / 32768.;
                    low[i] += 0.021145 * (x - low[i]);
                    high[i] += 0.3478 * (x - high[i]);
                    let part = high[i] - low[i];
                    both += 0.5 * part;
                    sum.middle += 0.5 * part * part;
                }
                sum.center += both * both;
            }
            sums.push(sum);
        }
        Self { edge, sums }
    }

    // Zero outside the retained recording. Missing time still belongs in
    // the denominator. Round-off can only produce a tiny negative residue.
    fn at(&self, tick: isize) -> Level {
        let index = (tick.max(0) as usize).saturating_sub(self.edge);
        self.sums[index.min(self.sums.len() - 1)]
    }

    fn level(&self, tick: isize, n: isize) -> Level {
        let a = self.at(tick);
        let b = self.at(tick + n);
        let count = (n as usize * HOP) as f64;
        Level {
            k: (b.k - a.k).max(0.) / count,
            middle: (b.middle - a.middle).max(0.) / count,
            center: (b.center - a.center).max(0.) / count,
        }
    }
}

impl Level {
    fn prominence(self) -> f64 {
        // A broad center proxy. The occupancy cost varies continuously.
        let strength = ((db(self.center) + 39.) / 8.).clamp(0., 1.);
        let width = ((self.center / self.middle.max(1e-10) - 0.4) / 0.4).clamp(0., 1.);
        strength * width
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(super) struct Estimate {
    pub peak: f64,
    pub shared: f64,
}

impl Estimate {
    pub(super) fn cost(self) -> f64 {
        self.peak.max(self.shared) + 0.2 * (self.peak + self.shared)
    }
}

// Use the largest adjacent step within the front, then the amount of shared
// center energy. This is a risk estimate, never a vocal or genre classifier.
pub(super) fn estimate(old: &Profile, new: &Profile, exit: usize, entry: usize) -> Estimate {
    let a = exit as isize;
    let b = entry as isize;
    let sum = |d, n| db(old.level(a + d, n).k + new.level(b + d, n).k);
    let mut peak: f64 = 0.;
    for (n, limit) in [(10, 6.), (40, 5.), (100, 5.)] {
        for d in -10..=10 {
            peak = peak.max((sum(d, n) - sum(d - n, n)).abs() / limit);
        }
    }
    let shared = (-10..120)
        .map(|d| {
            old.level(a + d, 12)
                .prominence()
                .min(new.level(b + d, 12).prominence())
        })
        .sum::<f64>()
        / 75.;
    Estimate { peak, shared }
}

#[test]
fn retained_edges_have_their_original_level_and_no_power_outside() {
    let pcm = 9000i16.to_le_bytes().repeat(2 * HOP * 30);
    let v = Profile::measure(&pcm, 5, 20);
    assert_eq!(v.level(-6, 11).k, 0.);
    assert_eq!(v.level(20, 1).k, 0.);
    assert!(v.level(5, 2).k > 0.);
    assert!((v.level(5, 2).k - 2. * v.level(3, 4).k).abs() < 1e-12);
    let left = Profile::measure(&pcm, 0, 20);
    let same = estimate(&left, &left, 10, 10);
    assert!(same.peak.is_finite() && same.shared.is_finite());
}
