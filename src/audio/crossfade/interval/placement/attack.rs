//! Confirm a local low-frequency return on the incoming source before
//! advancing any bass automation. The measured instant is relative to
//! the start of this exact overlap, after removing the existing lead.
#[cfg(test)]
use super::Plan;
use super::{FRAME, RATE};

const STEP: usize = RATE / 100;
// 25 Hz high pass and two 130 Hz low passes, stereo Butterworth sections.
const HP: [f64; 4] = [
    0.997484527988957,
    -1.994969055977914,
    -1.994962728368466,
    0.994975383587362,
];
const LP: [f64; 4] = [
    0.00008465374494439273,
    0.00016930748988878546,
    -1.9738076009464798,
    0.9741462159262573,
];

pub(in crate::audio::crossfade) fn low(pcm: &[u8]) -> Vec<f64> {
    let mut state = [[[0.; 2]; 3]; 2];
    pcm.as_chunks::<{ FRAME * STEP }>()
        .0
        .iter()
        .map(|piece| {
            let mut energy = 0.;
            for &[a, b, c, d] in piece.as_chunks::<FRAME>().0 {
                for (s, raw) in state.iter_mut().zip([[a, b], [c, d]]) {
                    let mut x = f64::from(i16::from_le_bytes(raw)) / 32768.;
                    for (memory, [b0, b1, a1, a2]) in s.iter_mut().zip([HP, LP, LP]) {
                        let y = b0 * x + memory[0];
                        memory[0] = b1 * x - a1 * y + memory[1];
                        memory[1] = b0 * x - a2 * y;
                        x = y;
                    }
                    energy += x * x;
                }
            }
            energy / (2 * STEP) as f64
        })
        .collect()
}

pub(in crate::audio::crossfade) fn find(
    power: &[f64],
    center: usize,
    radius: usize,
) -> Option<usize> {
    let mean = |i: usize, n: usize| power[i..i + n].iter().sum::<f64>() / n as f64;
    let left = center.saturating_sub(radius).max(40);
    let right = (center + radius).min(power.len().checked_sub(100)?);
    let edge = (left..=right)
        .filter_map(|i| {
            let before = mean(i - 12, 12);
            let after = mean(i, 12);
            let post = mean(i, 40);
            let body = mean(i + 40, 60);
            let weight = 1. - 0.5 * i.abs_diff(center) as f64 / radius as f64;
            (after > 1.8 * before
                && after > 0.0001
                && post > 0.00006
                && post > 1.3 * mean(i - 40, 40)
                && body > 0.35 * post)
                .then_some((i, weight * (after.sqrt() - before.sqrt())))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    // Refine from a window crossing to the start of the actual rise.
    let noise = mean(edge - 15, 10);
    let threshold = noise + (mean(edge, 12) - noise).max(0.) * 0.16;
    (edge - 4..=edge + 6).find(|&i| mean(i, 2) > threshold && mean(i - 3, 3) < threshold)
}

#[cfg(test)]
pub(in crate::audio::crossfade) fn locate(p: &Plan, head: &[u8]) -> Option<f32> {
    let pivot = p.info["pivot"].as_f64()?;
    let span = p.frames as f64 / STEP as f64;
    let center = (pivot * span).round() as usize;
    let radius = if p.info["matched"] == true { 12 } else { 65 };
    let first = center.saturating_sub(radius + 50);
    let start = (p.leading + first * STEP) * FRAME;
    let end = ((p.leading + (center + radius + 100) * STEP) * FRAME).min(head.len());
    let signal = low(head.get(start..end)?);
    let at = (first + find(&signal, center - first, radius)?) as f64 / span;
    (0.18..=0.82).contains(&at).then_some(at as f32)
}

#[test]
fn require_bass_after_the_first_hit_and_reject_a_flat_floor() {
    let mut x = vec![0.00001; 300];
    assert!(find(&x, 100, 20).is_none());
    x[104..116].fill(0.01);
    assert!(find(&x, 100, 20).is_none());
    x[116..].fill(0.005);
    assert!(find(&x, 100, 20).unwrap().abs_diff(104) <= 1);
    assert!(find(&x[..150], 100, 20).is_none());
}
