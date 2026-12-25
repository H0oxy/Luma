//! Trade the low end independently of the level curve. On a dense
//! overlap pass the upper band on a different part of the phrase too.
use super::{Passage, Plan, RATE, ratio, smooth};
use crate::audio::crossfade::blend::{Filter, Sweep};

// Complementary split: a 170 Hz second-order Butterworth high-pass
// removes more of the inactive track's sub than the original one pole.
// A zero cut remains exactly dry (raw - 0 * low).
#[derive(Clone, Default)]
pub(in crate::audio::crossfade) struct BassSplit {
    state: [[[f32; 2]; 2]; 2],
}

impl BassSplit {
    pub(in crate::audio::crossfade) fn low(&mut self, side: usize, ch: usize, input: f32) -> f32 {
        let state = &mut self.state[side][ch];
        let high = 0.98301905 * input + state[0];
        state[0] = -1.9660381 * input + 1.9657497 * high + state[1];
        state[1] = 0.98301905 * input - 0.9663265 * high;
        input - high
    }
}

#[derive(Clone, Default)]
pub(in crate::audio::crossfade) struct Treble {
    points: Vec<[f32; 2]>,
    mid: Vec<[f32; 2]>,
    state: [[f32; 2]; 2],
}

impl Treble {
    fn new(n: usize, pivot: f32) -> Self {
        // Let the new high end emerge ahead of the low end. Overlap
        // midrange normally, then soften the remaining old high end.
        let points = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                [
                    0.85 * smooth((t - pivot) / (1. - pivot)),
                    0.85 * smooth(1. - t / pivot),
                ]
            })
            .collect();
        Self {
            points,
            ..Default::default()
        }
    }

    // Independent mid and high-band attenuation under near-unity faders.
    pub(in crate::audio::crossfade) fn spectral(
        n: usize,
        hit: f32,
        period: f32,
        strength: f32,
    ) -> Self {
        let cuts = |x: f32| {
            let (new, old) = (x.clamp(0., 1.) * std::f32::consts::FRAC_PI_2).sin_cos();
            [strength * (1. - old.max(0.)), strength * (1. - new)]
        };
        let width = (4. * period).clamp(0.85, 1.);
        let left = (hit - width * 0.5).max(0.);
        let right = (hit + width * 0.5).min(1.);
        let mut points = Vec::with_capacity(n + 1);
        let mut mid = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            points.push(cuts(t));
            let middle = if t < hit {
                0.5 * (t - left) / (hit - left)
            } else {
                0.5 + 0.5 * (t - hit) / (right - hit)
            };
            mid.push(cuts(middle));
        }
        Self {
            points,
            mid,
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub(super) fn relay(n: usize, hit: f32, upper_width: f32, mode: &str) -> Self {
        let points: Vec<_> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                if matches!(mode, "mirrored_sharp" | "mirrored_balanced") {
                    let left = (hit - upper_width / 2.).max(0.05);
                    let right = (hit + upper_width / 2.).min(0.95);
                    let linear = |x: f32| x.clamp(0., 1.);
                    let pickup =
                        |distance: f32| linear((2. * upper_width - distance) / upper_width);
                    let exchange = linear((t - left) / (right - left));
                    let new = 0.30 * pickup(left - t) + 0.70 * exchange;
                    let old = 0.30 * pickup(t - right) + 0.70 * (1. - exchange);
                    // Bound the shoulders to zero at the outer edges.
                    return [
                        1. - old * linear((1. - t) / upper_width),
                        1. - new * linear(t / upper_width),
                    ];
                }
                if matches!(mode, "mirrored" | "mirrored_early") {
                    // A small audible pickup and matching runout frame
                    // the main transfer, without leaving both mids silent.
                    let left = (hit - upper_width / 2.).max(0.05);
                    let right = (hit + upper_width / 2.).min(0.95);
                    let exchange = smooth((t - left) / (right - left));
                    let new = 0.30 * smooth(t / left) + 0.70 * exchange;
                    let old = 0.30 * smooth((1. - t) / (1. - right)) + 0.70 * (1. - exchange);
                    return [1. - old, 1. - new];
                }
                let old = 1. - smooth((t - hit) / (1. - hit));
                let new = if mode == "bass_first" {
                    smooth((t - hit) / (1. - hit))
                } else {
                    smooth(t / (0.65 * hit))
                };
                [1. - old, 1. - new]
            })
            .collect();
        Self {
            mid: points.clone(),
            points,
            ..Default::default()
        }
    }

    #[cfg(test)]
    pub(super) fn hybrid(base: Option<&Self>, n: usize, hit: f32, width: f32, radius: f32) -> Self {
        let target = Self::relay(n, hit, width, "mirrored");
        let mut points = Vec::with_capacity(n + 1);
        let mut mid = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let amount = 0.30 * smooth(1. - (t - hit).abs() / radius);
            let mix = |original: [f32; 2], mirror: [f32; 2]| {
                std::array::from_fn(|s| original[s] + amount * (mirror[s] - original[s]))
            };
            points.push(mix(
                base.and_then(|v| v.points.get(i))
                    .copied()
                    .unwrap_or_default(),
                target.points[i],
            ));
            mid.push(mix(
                base.and_then(|v| v.mid.get(i)).copied().unwrap_or_default(),
                target.mid[i],
            ));
        }
        Self {
            points,
            mid,
            ..Default::default()
        }
    }

    // Add a smooth outgoing presence-band cut to the chosen EQ. Combine
    // attenuation multiplicatively and leave the incoming bands unchanged.
    pub(in crate::audio::crossfade) fn soften_exit(
        &mut self,
        amounts: &[f32],
        middle: f32,
        high: f32,
    ) {
        self.points.resize(amounts.len(), [0.; 2]);
        self.mid.resize(amounts.len(), [0.; 2]);
        for ((top, mid), &amount) in self.points.iter_mut().zip(&mut self.mid).zip(amounts) {
            mid[0] += (1. - mid[0]) * amount * middle;
            top[0] += (1. - top[0]) * amount * high;
        }
    }

    pub(in crate::audio::crossfade) fn band_gains(
        &self,
        at: usize,
        gain: [f32; 2],
    ) -> Option<[f32; 4]> {
        let mid = self.mid.get(at)?;
        let top = self.points[at];
        Some([
            gain[0] * (1. - mid[0]),
            gain[1] * (1. - mid[1]),
            gain[0] * (1. - top[0]),
            gain[1] * (1. - top[1]),
        ])
    }

    pub(in crate::audio::crossfade) fn apply(
        &mut self,
        pair: &mut [f32; 2],
        raw: [f32; 2],
        bass: [f32; 2],
        gain: [f32; 2],
        ch: usize,
        at: usize,
        frac: f32,
    ) {
        for side in 0..2 {
            let low = &mut self.state[side][ch];
            *low += 0.3478 * (raw[side] - *low);
            let weight = self.points[at][side] * (1. - frac) + self.points[at + 1][side] * frac;
            pair[side] -= gain[side] * weight * (raw[side] - *low);
            if !self.mid.is_empty() {
                let weight = self.mid[at][side] * (1. - frac) + self.mid[at + 1][side] * frac;
                pair[side] -= gain[side] * weight * (*low - bass[side]);
            }
        }
    }
}

#[test]
fn mirrored_relay_gives_the_incoming_instruments_a_pickup_and_the_old_a_tail() {
    let curve = Treble::relay(100, 0.5, 0.2, "mirrored");
    let gain = |i| curve.band_gains(i, [1., 1.]).unwrap();
    let near = |x: f32, y: f32| (x - y).abs() < 1e-5;
    assert_eq!(gain(0), [1., 0., 1., 0.]);
    assert_eq!(gain(100), [0., 1., 0., 1.]);
    assert!(near(gain(40)[1], 0.30));
    assert!(near(gain(60)[0], 0.30));
    assert!(near(gain(50)[0], 0.65) && near(gain(50)[1], 0.65));
    for i in 0..=100 {
        assert!(near(gain(i)[0], gain(100 - i)[1]));
    }
}

#[test]
fn mirrored_sharp_has_short_linear_shoulders_and_no_hard_sample_step() {
    let curve = Treble::relay(1000, 0.5, 0.04, "mirrored_sharp");
    let gain = |i| curve.band_gains(i, [1., 1.]).unwrap();
    assert_eq!(gain(0), [1., 0., 1., 0.]);
    assert_eq!(gain(1000), [0., 1., 0., 1.]);
    assert!(gain(300)[1] < 1e-5);
    assert!((gain(460)[1] - 0.30).abs() < 1e-5);
    assert!((gain(500)[1] - 0.65).abs() < 1e-5);
    for i in 1..=1000 {
        assert!((gain(i)[0] - gain(1000 - i)[1]).abs() < 1e-5);
        assert!(gain(i)[1] + 1e-5 >= gain(i - 1)[1]);
        assert!((gain(i)[1] - gain(i - 1)[1]).abs() < 0.03);
    }
}

#[test]
fn mirrored_hybrid_preserves_incumbent_upper_bands_outside_the_cue() {
    let base = Treble::spectral(100, 0.5, 0.05, 0.5);
    let mix = Treble::hybrid(Some(&base), 100, 0.5, 0.08, 0.20);
    assert_eq!(base.band_gains(0, [0.8, 0.]), mix.band_gains(0, [0.8, 0.]));
    assert_eq!(
        base.band_gains(20, [0.8, 0.4]),
        mix.band_gains(20, [0.8, 0.4])
    );
    assert_eq!(
        base.band_gains(90, [0.3, 0.8]),
        mix.band_gains(90, [0.3, 0.8])
    );
    assert_ne!(
        base.band_gains(50, [0.8, 0.8]),
        mix.band_gains(50, [0.8, 0.8])
    );
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Eq {
    None,
    Swap,
    ThreeBand,
    Fast,
    Gentle,
    Open,
    Fade,
}

impl Eq {
    fn name(self, pivot: f32) -> &'static str {
        match self {
            Self::None => "none",
            Self::Swap if pivot < 0.38 => "early",
            Self::Swap if pivot > 0.62 => "late",
            Self::Swap => "middle",
            Self::ThreeBand => "three_band",
            Self::Fast => "quick_cut",
            Self::Gentle => "smooth_cut",
            Self::Open => "bass_in",
            Self::Fade => "bass_out",
        }
    }
}

pub(super) fn choose(plan: &mut Plan, a: &Passage, b: &Passage) {
    let n = plan.curve.len() - 1;
    let mut pivot = plan.info["pivot"].as_f64().unwrap_or(0.5) as f32;
    let mut width = plan.info["bass_width"].as_f64().unwrap_or(0.4) as f32;
    let left = a.total.bass();
    let right = b.total.bass();
    let sync = plan.info["matched"] == true;
    let eq = if left.max(right) < 0.075 {
        Eq::None
    } else if plan.sweep.is_some() {
        // Keep the crossover tied to the detected break or kick.
        Eq::Swap
    } else if left < 0.085 {
        Eq::Open
    } else if right < 0.085 {
        Eq::Fade
    } else if a.total.brightness().min(b.total.brightness()) > 0.045
        && a.foreground.min(b.foreground) > 0.26
        && plan.frames >= 3 * RATE
    {
        Eq::ThreeBand
    } else if sync {
        Eq::Swap
    } else if a.change() < 0.45 && b.change() < 1.6 {
        pivot = 0.35;
        width = 0.45;
        Eq::Swap
    } else if b.change() > 2.2 && a.change() > 0.65 {
        pivot = 0.65;
        width = 0.45;
        Eq::Swap
    } else if left.min(right) > 0.52
        && plan.beat_frames.is_some()
        && plan.info["bpm_in"].is_number()
    {
        // Keep at most one kick on each side of the crossing.
        width = (0.45 * RATE as f32 / plan.frames as f32).clamp(0.06, 0.25);
        Eq::Fast
    } else if plan.beat_frames.is_none() && left.max(right) < 0.47 {
        width = 0.72;
        Eq::Gentle
    } else {
        Eq::Swap
    };
    if !sync
        && plan.info["cue_followup"] == true
        && matches!(eq, Eq::Swap | Eq::ThreeBand | Eq::Fast | Eq::Gentle)
        && let Some(at) = plan.info["cue_at"]
            .as_f64()
            .map(|at| ((at - plan.offset()) * RATE as f64 / plan.frames as f64) as f32)
            .filter(|at| (0.25..=0.75).contains(at))
    {
        pivot = at;
    }
    if eq == Eq::ThreeBand {
        plan.processing.treble = Some(Treble::new(n, pivot));
    }
    for (i, [old, new, x, y]) in plan.curve.iter_mut().enumerate() {
        let t = i as f32 / n as f32;
        let low = smooth(0.5 + (t - pivot) / width);
        [*x, *y] = match eq {
            Eq::None => [0., 0.],
            Eq::Open => [0., *new * smooth(1. - t / 0.8)],
            Eq::Fade => [*old * smooth((t - 0.2) / 0.8), 0.],
            _ => [(*old - (1. - low)).max(0.), (*new - low).max(0.)],
        };
    }
    plan.info["eq_mode"] = eq.name(pivot).into();
    plan.info["bass"] = (eq != Eq::None).into();
    if matches!(eq, Eq::None | Eq::Open | Eq::Fade) {
        plan.info.as_object_mut().unwrap().remove("pivot");
        plan.info.as_object_mut().unwrap().remove("bass_width");
    } else {
        plan.info["pivot"] = pivot.into();
        plan.info["bass_width"] = width.into();
    }
    if eq == Eq::ThreeBand || plan.sweep.is_some() || plan.frames < 2 * RATE {
        return;
    }
    if let Some(mode) = filter(a, b, sync) {
        plan.sweep = Some(Sweep::new(mode, 0.5, n + 1));
        plan.info["filter_mode"] = mode.name().into();
    }
}

fn filter(a: &Passage, b: &Passage, sync: bool) -> Option<Filter> {
    use Filter::*;
    let bright = ratio(a.first.high, b.first.high);
    let boom = ratio(a.first.low, b.first.low);
    let hot = ratio(b.first.power(), a.first.power());
    let broken = a.change() < 0.64;
    let treble = a.last.brightness();
    // Reject a dramatic sweep on an unmatched, balanced crossfade.
    if treble > 0.25 && a.last.bass() < 0.1 && broken && a.foreground < 0.25 {
        Some(AirOut)
    } else if sync && a.total.bass() > 0.52 && b.total.bass() > 0.52 {
        Some(HighBoth)
    } else if sync && b.first.brightness() > 0.10 && treble > 0.10 {
        Some(LowBoth)
    } else if hot > 1.3 && boom < 0.45 && treble > 0.12 {
        Some(HighInLowOut)
    } else if hot > 1.25 && boom < 0.38 {
        Some(HighIn)
    } else if bright < 0.38 && hot > 1.15 && b.foreground < 0.55 {
        Some(LowIn)
    } else if broken && a.last.bass() > 0.78 && b.last.bass() > 0.35 {
        Some(HighOut)
    } else if a.last.bass() > 0.67 && b.change() > 1.6 {
        Some(SoftHighOut)
    } else if treble > 0.17 && b.foreground > 0.55 && a.last.bass() < 0.3 {
        Some(LowOut)
    } else {
        None
    }
}
