//! Keep a short rise on one side from disappearing under a louder steady channel.
use super::{GUARD, HOP, OVERLAP, RATE};

// A steady part in one channel can hide a sharp attack in the other.
// Keep the original shared timing references. A channel-only rise can
// protect a nearby splice, but must not move the rest of the beat grid.
pub(super) struct Attack {
    pub(super) at: usize,
    pub(super) shared: bool,
}

pub(super) fn detect(signal: &[[f32; 2]]) -> Vec<Attack> {
    const BLOCK: usize = RATE / 500;
    let peaks: Vec<_> = signal
        .chunks(BLOCK)
        .map(|block| {
            block.iter().fold([0_f32; 2], |[l, r], [x, y]| {
                [l.max(x.abs()), r.max(y.abs())]
            })
        })
        .collect();
    peaks
        .windows(7)
        .enumerate()
        .filter_map(|(i, w)| {
            let [l, r] = w[..6]
                .iter()
                .fold([128_f32; 2], |[l, r], &[x, y]| [l.max(x), r.max(y)]);
            let common = 2.5 * l.max(r);
            let shared = w[6][0].max(w[6][1]) > common;
            let [left, right] = if shared {
                [common; 2]
            } else {
                [2.5 * l, 2.5 * r]
            };
            if w[6][0] <= left && w[6][1] <= right {
                return None;
            }
            let start = (i + 6) * BLOCK;
            let onset = signal[start..]
                .iter()
                .take(BLOCK)
                .position(|[x, y]| x.abs() > left || y.abs() > right)?;
            Some(Attack {
                at: start + onset,
                shared,
            })
        })
        .collect()
}

// Compare the two proposed reads on each channel separately. A dominant
// channel must not pay for phase cancellation on the quieter one.
fn mismatch(signal: &[[f32; 2]], a: usize, b: usize) -> [f32; 2] {
    let mut delta = [0.; 2];
    let mut power = [1.; 2];
    for (x, y) in signal[a..a + OVERLAP].iter().zip(&signal[b..]) {
        for c in 0..2 {
            delta[c] += (x[c] - y[c]).powi(2);
            power[c] += x[c] * x[c] + y[c] * y[c];
        }
    }
    [delta[0] / power[0], delta[1] / power[1]]
}

// Shift both reads equally. This keeps the following hop on the original
// source clock. Include the skipped or repeated region between the reads.
pub(super) fn protect(
    signal: &[[f32; 2]],
    attacks: &[Attack],
    natural: usize,
    next: usize,
    earlier: usize,
    later: usize,
) -> (usize, usize) {
    const STEP: usize = RATE / 1000;
    let original = (natural, next);
    let lo = natural.min(next);
    let hi = natural.max(next) + OVERLAP;
    if natural == next || attacks.is_empty() {
        return original;
    }
    // The second read can repeat the end of a hit that began just before
    // it. Keep the same six milliseconds on both sides of the lookup.
    let i = attacks.partition_point(|hit| hit.at + 6 * STEP <= lo);
    let Some(hit) = attacks.get(i).filter(|h| !h.shared && h.at < hi) else {
        return original;
    };

    // Never cross another attack, even if the new splice itself is clear.
    let left = i.checked_sub(1).map_or(0, |j| attacks[j].at + GUARD);
    let right = attacks
        .get(i + 1)
        .map_or(signal.len(), |h| h.at.saturating_sub(GUARD));
    if lo < left || hi > right {
        return original;
    }
    let before = earlier.min(lo - left);
    let after = later.min(right - hi);
    let limit = mismatch(signal, natural, next).map(|d| d.min(0.5));
    // Keep at least 1 ms before and 6 ms after the onset untouched.
    for frames in (STEP..=HOP - OVERLAP).step_by(STEP) {
        for shift in [-(frames as isize), frames as isize] {
            if shift < 0 && (frames > before || hi - frames + STEP > hit.at)
                || shift > 0 && (frames > after || lo + frames < hit.at + 6 * STEP)
            {
                continue;
            }
            let a = natural.saturating_add_signed(shift);
            let b = next.saturating_add_signed(shift);
            let cost = mismatch(signal, a, b);
            if cost[0] <= limit[0] && cost[1] <= limit[1] {
                return (a, b);
            }
        }
    }
    original
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_the_original_stereo_crossing_when_both_gates_fire() {
        let mut signal = vec![[10000., 0.]; RATE / 10];
        signal[1000] = [10000., 3000.];
        signal[1001] = [30000., 0.];
        let hits = detect(&signal);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].shared);
        assert_eq!(hits[0].at, 1001);
    }

    #[test]
    fn a_nearby_attack_or_a_limited_budget_can_veto_the_move() {
        let signal = vec![[10000., 0.]; RATE / 5];
        let hits = [
            Attack {
                at: 4900,
                shared: false,
            },
            Attack {
                at: 5016,
                shared: true,
            },
        ];
        let trial = |h: &[Attack], remaining| protect(&signal, h, 4410, 4542, 0, remaining);
        assert_ne!(trial(&hits[..1], HOP - OVERLAP), (4410, 4542));
        assert_eq!(trial(&hits, HOP - OVERLAP), (4410, 4542));
        assert_eq!(trial(&hits[..1], 0), (4410, 4542));
        let near = [
            Attack {
                at: 4405,
                shared: true,
            },
            Attack {
                at: 4900,
                shared: false,
            },
        ];
        assert_eq!(trial(&near, HOP - OVERLAP), (4410, 4542));
    }

    #[test]
    fn refuse_a_new_phase_error_in_either_channel() {
        let hit = Attack {
            at: 4900,
            shared: false,
        };
        let mut signal = vec![[10000., 0.]; RATE / 5];
        // The shifted read would include this sample on only one side
        // of the overlap, while the original reads agree exactly.
        signal[5310][1] = 100.;
        for _ in 0..2 {
            assert_eq!(
                protect(
                    &signal,
                    std::slice::from_ref(&hit),
                    4410,
                    4542,
                    0,
                    HOP - OVERLAP
                ),
                (4410, 4542)
            );
            for pair in &mut signal {
                pair.swap(0, 1)
            }
        }
    }
}
