//! Offline local changes after identifying competing attacks on the actual
//! stereo stems. Keep the clocks, faders, bass, filters and incoming EQ.
use super::{Plan, RATE, release};
use serde::Serialize;

mod detect;
pub(super) mod residual;
#[cfg(test)]
mod tests;

const HOP: usize = RATE / 100;

#[derive(Clone, Copy, Serialize)]
struct Event {
    tick: usize,
    old_db: f64,
    new_db: f64,
    rise_db: f64,
    score: f64,
}

#[derive(Serialize)]
pub(super) struct Focus {
    middle: Option<Event>,
    high: Option<Event>,
    pivot: usize,
}

impl Focus {
    pub(super) fn measure(base: &Plan, stems: &[u8]) -> Option<Self> {
        if !release::eligible(base) || base.frames < RATE * 2 || base.info["bass"] != true {
            return None;
        }
        // Adding a band must not turn a plain late callback into one
        // that catches up its automation or changes fallback behavior.
        if base.sweep.is_none()
            && !base.processing.active()
            && base.retimed.is_none()
            && ["balance_db", "contour_db", "dj_strategy"]
                .iter()
                .all(|&k| base.info.get(k).is_none())
        {
            return None;
        }
        assert_eq!(stems.len(), (base.frames - 1) * 16);
        let pivot =
            (base.info["pivot"].as_f64()? * base.frames as f64 / HOP as f64).round() as usize;
        let [middle, high] = detect::bands(stems);
        Some(Self {
            middle: detect::find(&middle, pivot, false),
            high: detect::find(&high, pivot, true),
            pivot,
        })
    }

    pub(super) fn apply(&self, base: &Plan, name: &str) -> Option<Plan> {
        if base.info.get("part_probe").is_some() {
            return None;
        }
        let shifted = name == "part_shift";
        let (mid, high) = match name {
            "part_mid" => (true, false),
            "part_high" => (false, true),
            "part_both" => (true, true),
            "part_shift" => (self.middle.is_some(), self.high.is_some()),
            _ => panic!("unknown upper-band trial"),
        };
        let mut p = base.clone();
        let n = p.curve.len().checked_sub(1)?;
        if n < 2 {
            return None;
        }
        let interval = (base.frames - 1) as f64 / n as f64;
        if interval > 1.2 * HOP as f64 {
            return None;
        }
        let mut probe = serde_json::Map::new();
        for (used, event, index, key) in [
            (mid, self.middle, 0, "middle"),
            (high, self.high, 2, "high"),
        ] {
            if !used {
                continue;
            }
            let point = event?;
            let at = (point.tick * HOP) as f64 / interval;
            let controls = if shifted {
                let gains = original(base, index)?;
                advance(&gains, at, 0.2 * RATE as f64 / interval)
            } else {
                local(n, at, interval, index == 2)
            };
            let Some(left) = controls.iter().position(|&x| x > 0.) else {
                if shifted {
                    continue;
                }
                return None;
            };
            let right = controls.iter().rposition(|&x| x > 0.)?;
            let band = p.processing.treble.get_or_insert_with(Default::default);
            let [mid_gain, high_gain] = if index == 0 { [1., 0.] } else { [0., 1.] };
            band.soften_exit(&controls, mid_gain, high_gain);
            probe.insert(
                key.into(),
                serde_json::json!({
                    "tick": point.tick,
                    "reference_frame": point.tick * HOP,
                    "first_knot": left, "last_knot": right,
                    "peak_cut": controls.iter().copied().fold(0., f32::max),
                }),
            );
        }
        if probe.is_empty() {
            return None;
        }
        p.info["part_probe"] = probe.into();
        p.info["control_points"] = (n + 1).into();
        Some(p)
    }
}

fn original(p: &Plan, index: usize) -> Option<Vec<f32>> {
    let curve = p.processing.treble.as_ref()?;
    (0..p.curve.len())
        .map(|i| Some(curve.band_gains(i, [1.; 2])?[index]))
        .collect()
}

// Advance an existing depth by up to 200 ms, with a triangular time warp.
// Read from the original coefficients so both bands remain independent.
fn advance(gain: &[f32], at: f64, shift: f64) -> Vec<f32> {
    let n = gain.len() - 1;
    (0..=n)
        .map(|i| {
            let distance = (i as f64 - at).abs();
            if distance >= 2. * shift || gain[i] <= 1e-5 {
                return 0.;
            }
            let u = (i as f64 + shift - 0.5 * distance).min(n as f64);
            let j = (u as usize).min(n - 1);
            let t = (u - j as f64) as f32;
            let desired = gain[j] * (1. - t) + gain[j + 1] * t;
            let change = (1. - desired / gain[i]).clamp(0., 1.);
            if change > 1e-5 { change } else { 0. }
        })
        .collect()
}

// Short piecewise-linear relief, with no change in level at the ends.
// The high band has shorter shoulders around the transient.
fn local(n: usize, at: f64, interval: f64, high: bool) -> Vec<f32> {
    let (begin, hold, end, depth) = if high {
        (55., 70., 175., 0.42)
    } else {
        (85., 110., 260., 0.36)
    };
    (0..=n)
        .map(|i| {
            let ms = (i as f64 - at) * interval * 1000. / RATE as f64;
            let up = ((ms + begin) / (begin - 10.)).clamp(0., 1.);
            let down = ((end - ms) / (end - hold)).clamp(0., 1.);
            (depth * up.min(down)) as f32
        })
        .collect()
}
