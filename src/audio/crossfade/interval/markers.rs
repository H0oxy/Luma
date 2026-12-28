//! Independent full-band landmarks on each original recording, before the
//! later articulation and pickup checks. All offsets are 10 ms source ticks.

const HOP: usize = 441;
const FRAME: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Marks {
    // out = [body - 110, body), tail = [release - 110, release).
    pub(super) body: usize,
    pub(super) release: usize,
    // entry and first share their left edge, with widths 15 and 115 ticks.
    pub(super) entry: usize,
}

// Match the float32 reduction over the interleaved stereo samples in
// landmarks.levels. Sum squares before smoothing, without folding to mono.
fn squares(samples: &[[u8; 2]]) -> f32 {
    if samples.len() > 128 {
        let (left, right) = samples.split_at(samples.len() / 2 / 8 * 8);
        return squares(left) + squares(right);
    }
    let square = |bytes| (f32::from(i16::from_le_bytes(bytes)) / 32768.).powi(2);
    let (groups, rest) = samples.as_chunks::<8>();
    let mut lanes = [0.; 8];
    for group in groups {
        for (sum, &bytes) in lanes.iter_mut().zip(group) {
            *sum += square(bytes);
        }
    }
    let [a, b, c, d, e, f, g, h] = lanes;
    let sum = ((a + b) + (c + d)) + ((e + f) + (g + h));
    rest.iter().fold(sum, |s, &bytes| s + square(bytes))
}

fn power(pcm: &[u8]) -> Vec<f64> {
    pcm.as_chunks::<{ FRAME * HOP }>()
        .0
        .iter()
        .map(|tick| f64::from(squares(tick.as_chunks::<2>().0) / (2 * HOP) as f32))
        .collect()
}

fn levels(power: &[f64], width: usize) -> Vec<f64> {
    let weight = 1. / width as f64;
    power
        .windows(width)
        .map(|window| {
            let mean = window.iter().map(|x| x * weight).sum::<f64>();
            10. * mean.max(1e-10).log10()
        })
        .collect()
}

fn percentile(values: &[f64], fraction: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let pos = (sorted.len() - 1) as f64 * fraction;
    let a = sorted[pos.floor() as usize];
    let b = sorted[pos.ceil() as usize];
    let t = pos.fract();
    if t < 0.5 {
        a + t * (b - a)
    } else {
        b - (1. - t) * (b - a)
    }
}

pub(super) fn locate(tail: &[u8], head: &[u8], trailing: usize) -> Option<Marks> {
    if tail.len() < 400 * HOP * FRAME || head.len() < 300 * HOP * FRAME {
        return None;
    }
    let end = (tail.len() / FRAME).checked_sub(trailing)? / HOP;
    let range = end.saturating_sub(1200)..end.saturating_sub(110);
    if range.len() < 300 {
        return None;
    }
    let outgoing = power(tail);
    let foreground = levels(&outgoing, 16);
    let strong = (percentile(&foreground[range], 0.65) - 4.5).max(-34.);
    let last = foreground.iter().rposition(|&x| x >= strong)?;
    if last < 110 {
        return None;
    }
    let body = last + 8;
    // Trailing trim only sets the body reference. The softer ending may
    // occur later and is searched over the entire original tail.
    let tail = levels(&outgoing, 10);
    let floor = (percentile(&tail[tail.len().saturating_sub(1200)..], 0.75) - 10.).max(-36.);
    let release = tail.iter().rposition(|&x| x > floor)? + 5;
    if body + 350 < release {
        return None;
    }
    let head = levels(&power(head), 10);
    let floor = (percentile(&head[..head.len().min(800)], 0.75) - 14.).max(-39.);
    let entry = head.iter().position(|&x| x > floor)? + 5;
    Some(Marks {
        body,
        release,
        entry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(ticks: usize) -> Vec<u8> {
        // Opposite polarities must survive the stereo RMS measurement.
        [0, 32, 0, 224].repeat(ticks * HOP)
    }

    #[test]
    fn quantiles_interpolate_between_ordered_levels() {
        let values = [-30., -10., -20., -40.];
        assert_eq!(percentile(&values, 0.75), -17.5);
        assert!((percentile(&values, 0.65) + 20.5).abs() < 1e-10);
    }

    #[test]
    fn source_centers_use_complete_windows_and_independent_clocks() {
        let tail = stereo(420);
        let mut head = stereo(300);
        head[..20 * HOP * FRAME].fill(0);
        let marks = locate(&tail, &head, 10 * HOP).unwrap();
        assert_eq!((marks.body, marks.release, marks.entry), (412, 415, 16));
        assert!(locate(&tail, &head, 10 * HOP + 1).is_none());
        head.fill(0);
        assert!(locate(&tail, &head, 0).is_none());
        assert!(locate(&tail, &head, usize::MAX).is_none());
    }
}
