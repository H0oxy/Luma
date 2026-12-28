//! Offline ablations. The name chooses the experiment, never a playback
//! setting. Compare EQ at identical clocks and faders before testing the
//! independent volume shapes on eligible shoulders.
use super::{FRAME, Plan, RATE, release, strategy};
use crate::audio::crossfade::blend::{Filter, Sweep};

pub(super) use release::attack;
pub(super) mod exchange;
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Volume {
    Current,
    Overlap,
    Diagonal,
    Incoming,
    Outgoing,
    Smooth,
}

fn smooth(t: f32) -> f32 {
    let v = t.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

impl Volume {
    fn gains(self, t: f32, edge: f32) -> [f32; 2] {
        let start = smooth(t / edge);
        let end = smooth((1. - t) / edge);
        let up = (t * 2.).min(1.);
        let down = ((1. - t) * 2.).min(1.);
        match self {
            Self::Current => unreachable!(),
            Self::Overlap => [end, start],
            Self::Incoming => [end, up],
            Self::Outgoing => [down, start],
            Self::Diagonal => [down, up],
            Self::Smooth => [smooth(1. - t), smooth(t)],
        }
    }
}

pub(super) struct Study {
    near: bool,
    attack: Option<f32>,
}

fn power(pcm: &[u8]) -> f64 {
    let v = pcm.as_chunks::<2>().0;
    v.iter()
        .map(|&s| (f64::from(i16::from_le_bytes(s)) / 32768.).powi(2))
        .sum::<f64>()
        / v.len() as f64
}

fn shoulders(p: &Plan, old: &[u8], new: &[u8]) -> Option<bool> {
    let dry;
    let a = if let Some((_, pcm)) = &p.retimed {
        dry = pcm.iter().copied().collect::<Vec<_>>();
        dry.as_slice()
    } else {
        let start = old.len().checked_sub(p.target() * FRAME)?;
        old.get(start..start + p.frames * FRAME)?
    };
    let b = new.get(p.leading * FRAME..(p.leading + p.frames) * FRAME)?;
    let len = RATE * FRAME / 4;
    let edges = |s: &[u8]| [power(&s[..len]), power(&s[s.len() - len..])];
    let [al, ar] = edges(a);
    let [bl, br] = edges(b);
    // Flat overlap is a separate hypothesis. Require a natural release
    // or a quiet pickup, and spare power at both edges.
    Some((ar < 0.5 * al || bl < 0.5 * br) && (al + bl).max(ar + br) < 0.10)
}

impl Study {
    pub(super) fn new(p: &Plan, tail: &[u8], head: &[u8]) -> Option<Self> {
        if !release::eligible(p) || p.info["bass"] != true || p.frames < 2 * RATE {
            return None;
        }
        let near = shoulders(p, tail, head)?;
        Some(Self {
            near,
            attack: attack::locate(p, head),
        })
    }

    pub(super) fn apply(&self, base: &Plan, name: &str) -> Option<Plan> {
        use Filter::*;
        use Volume::*;
        let seconds = base.frames as f32 / RATE as f32;
        let beat = base.beat_frames.map_or(0.5, |f| f as f32 / RATE as f32);
        let early = (0.23 * beat).clamp(0.07, 0.16) / seconds;
        if name == "eq_open" {
            let mut p = base.clone();
            remove_sweep(&mut p)?;
            p.info["attack_fraction"] = self.attack.into();
            return Some(p);
        }
        if matches!(name, "eq_shift" | "eq_shift_open") {
            return shift(base, self.attack?, early, seconds, name == "eq_shift_open");
        }
        let tight = name == "eq_tight";
        let bass_only =
            tight || matches!(name, "eq_focus" | "eq_carry" | "eq_steep" | "eq_steep_open");
        let (volume, mode) = match name {
            _ if bass_only => (Current, None),
            "eq_swap" | "eq_at" | "eq_early" | "eq_three" | "eq_mirror" | "eq_short" => {
                (Current, None)
            }
            "eq_hp" | "eq_early_hp" => (Current, Some(HighBoth)),
            "eq_lp" | "eq_early_lp" => (Current, Some(LowBoth)),
            "flat_swap" | "flat_three" | "flat_mirror" => (Overlap, None),
            "flat_hp" => (Overlap, Some(HighBoth)),
            "flat_lp" => (Overlap, Some(LowBoth)),
            "flat_late" => (Overlap, Some(LowInHighOut)),
            "split_hp" => (Diagonal, Some(HighBoth)),
            "side_out" => (Incoming, Some(HighOut)),
            "side_in" => (Outgoing, Some(HighIn)),
            "s_curve" => (Smooth, None),
            _ => panic!("unknown tone study {name}"),
        };
        if !self.near && matches!(volume, Overlap | Incoming | Outgoing) {
            return None;
        }
        let mut p = base.clone();
        let n = p.curve.len() - 1;
        let width = (0.28 * beat).clamp(0.09, 0.16) / seconds;
        let hit = if bass_only || name.starts_with("eq_early") || name == "eq_at" {
            self.attack?
        } else {
            0.5
        };
        let advance = if bass_only || name.starts_with("eq_early") {
            early
        } else {
            0.
        };
        let pivot = if name == "flat_late" {
            0.85
        } else {
            hit - advance
        };
        let left = p.curve[0][0];
        let right = p.curve[n][1];
        for (i, [a, b, x, y]) in p.curve.iter_mut().enumerate() {
            let t = i as f32 / n as f32;
            if volume != Current {
                let [out, inc] = volume.gains(t, 0.15 / seconds);
                *a = out * left;
                *b = inc * right;
            }
            let swap = smooth(0.5 + (t - pivot) / width);
            if bass_only && name != "eq_focus" {
                // Keep any audible bass pickup that A already allows and
                // never bring the old low end back after a handoff.
                let old = x.max(*a * swap);
                let new = y.min(*b * (1. - swap));
                // Preserve the note before the arrival. Apply only the
                // extra cut and opening over the final 70 to 10 ms.
                let weight = if tight {
                    smooth(((t - hit) * seconds + 0.070) / 0.060)
                } else {
                    1.
                };
                *x = (1. - weight) * *x + weight * old;
                *y = (1. - weight) * *y + weight * new;
            } else {
                *x = *a * swap;
                *y = *b * (1. - swap);
            }
        }
        p.info["attack_fraction"] = self.attack.into();
        p.info["advance_ms"] = (advance * seconds * 1000.).into();
        p.info["open_shoulders"] = self.near.into();
        if bass_only {
            if name.starts_with("eq_steep") {
                p.processing.bass = Some(Default::default());
            }
            if name == "eq_steep_open" {
                remove_sweep(&mut p)?;
            }
            p.info["bass_probe"] = name.into();
            p.info["probe_pivot"] = pivot.into();
            p.info["probe_width"] = width.into();
            if tight {
                // Require a measured crossing before reporting its advance.
                p.info.as_object_mut()?.remove("pivot");
            }
            record_crossing(&mut p);
            if tight {
                p.info["gate_before_attack_ms"] = serde_json::json!([70, 10]);
                let crossing = p.info["pivot"].as_f64()?;
                p.info["advance_ms"] =
                    ((f64::from(hit) - crossing) * f64::from(seconds) * 1000.).into();
            }
            return Some(p);
        }
        p.processing.bass = Some(Default::default());
        p.processing.treble = None;
        if name.ends_with("_three") {
            p.processing.audition_three_bands(n, hit, beat / seconds);
        }
        if name.ends_with("_mirror") || name == "eq_short" {
            let mut probe = base.clone();
            probe.center_beat = Some((hit, beat / seconds));
            let relay = if name == "eq_short" {
                "mirrored_sharp"
            } else {
                "mirrored"
            };
            if !strategy::experiment_band_relay(&mut probe, relay) {
                return None;
            }
            p.processing.treble = probe.processing.treble;
        }
        p.sweep = match mode {
            Some(m) => Some(Sweep::new(m, hit, p.curve.len()).progressive()?),
            None => None,
        };
        for key in [
            "filter_mode",
            "filter_curve",
            "tone_match",
            "foreground_release",
            "center_swap",
            "balance_db",
            "separation_db",
            "spectral_mix",
            "bass_focus",
        ] {
            p.info.as_object_mut()?.remove(key);
        }
        if volume != Current {
            p.info.as_object_mut()?.remove("contour_db");
            p.info["volume_mode"] = name.into();
        }
        if let Some(filter) = mode {
            p.info["filter_mode"] = filter.name().into();
            p.info["filter_curve"] = "cutoff".into();
        }
        p.info["eq_mode"] = name.into();
        p.info["pivot"] = pivot.into();
        p.info["bass_width"] = width.into();
        Some(p)
    }
}

fn remove_sweep(p: &mut Plan) -> Option<()> {
    p.sweep.take()?;
    for key in ["filter_mode", "filter_curve", "tone_match"] {
        p.info.as_object_mut()?.remove(key);
    }
    Some(())
}

// Report the actual relative crossover of the resulting automation.
// The measured source attack and the nominal probe center can both differ.
pub(in crate::audio::crossfade) fn record_crossing(p: &mut Plan) {
    let signed = |[a, b, x, y]: [f32; 4]| x / a.max(1e-6) - y / b.max(1e-6);
    for (i, pair) in p.curve.windows(2).enumerate() {
        let u = signed(pair[0]);
        let v = signed(pair[1]);
        if u < 0. && v >= 0. && pair[1][1] > 0.01 {
            p.info["pivot"] = ((i as f32 - u / (v - u)) / (p.curve.len() - 1) as f32).into();
            return;
        }
    }
}

// Preserve A's volume, upper bands, crossover circuit and transfer
// shape. Move the relative bass gains locally with a monotonic time map.
fn shift(base: &Plan, hit: f32, advance: f32, seconds: f32, clear: bool) -> Option<Plan> {
    let center = hit - advance;
    let delta = advance;
    if !(0.06999..=0.16001).contains(&(delta * seconds)) {
        return None;
    }
    let radius = (2. * delta + 0.18 / seconds).min(center).min(1. - center);
    if radius <= 1.5 * delta {
        return None;
    }
    let mut p = base.clone();
    let n = base.curve.len() - 1;
    let fraction = |i: usize, side: usize| {
        let row = base.curve[i];
        let fader = row[side];
        if fader < 1e-5 {
            return None;
        }
        let cut = row[side + 2] / fader;
        (-0.0001..=1.0001)
            .contains(&cut)
            .then_some(cut.clamp(0., 1.))
    };
    let mut last = [0., 1.];
    let arrival = (hit * n as f32).round() as usize;
    if fraction(arrival, 0)? >= 0.95 && fraction(arrival, 1)? <= 0.05 {
        return None;
    }
    let mut changed = false;
    for (i, row) in p.curve.iter_mut().enumerate() {
        let t = i as f32 / n as f32;
        let weight = smooth(1. - (t - center).abs() / radius);
        if weight == 0. {
            continue;
        }
        let u = (t + delta * weight) * n as f32;
        let j = (u as usize).min(n - 1);
        for side in 0..2 {
            let frac = u - j as f32;
            let v = fraction(j, side)? * (1. - frac) + fraction(j + 1, side)? * frac;
            if (side == 0 && v < last[side] - 0.0001) || (side == 1 && v > last[side] + 0.0001) {
                return None;
            }
            changed |= (v - fraction(i, side)?).abs() > 0.01;
            row[side + 2] = row[side] * v;
            last[side] = v;
        }
    }
    if !changed {
        return None;
    }
    if clear {
        remove_sweep(&mut p)?;
    }
    p.info["bass_probe"] = "local_shift".into();
    p.info["probe_pivot"] = center.into();
    p.info["attack_fraction"] = hit.into();
    p.info["advance_ms"] = (advance * seconds * 1000.).into();
    p.info["warp_ms"] = (delta * seconds * 1000.).into();
    record_crossing(&mut p);
    Some(p)
}
