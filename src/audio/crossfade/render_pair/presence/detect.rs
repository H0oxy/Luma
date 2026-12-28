use super::{Event, HOP};

#[derive(Default, Clone, Copy)]
pub(super) struct Energy {
    pub(super) stereo: [f64; 2],
    pub(super) center: [f64; 2],
}

// Measure broad, complementary bands. The independent Python auditor
// uses its own Butterworth filters, with a different crossover topology.
pub(super) fn bands(stems: &[u8]) -> [Vec<Energy>; 2] {
    let mut lower = [[0.; 2]; 2];
    let mut upper = [[0.; 2]; 2];
    let mut result = [Vec::new(), Vec::new()];
    for group in stems.as_chunks::<{ 16 * HOP }>().0 {
        let mut energy = [Energy::default(); 2];
        for frame in group.as_chunks::<16>().0 {
            for (s, pair) in frame.as_chunks::<8>().0.iter().enumerate() {
                let mut both = [0.; 2];
                for (ch, &raw) in pair.as_chunks::<4>().0.iter().enumerate() {
                    let x = f64::from(f32::from_le_bytes(raw)) / 32768.;
                    lower[s][ch] += 0.021145 * (x - lower[s][ch]);
                    upper[s][ch] += 0.3478 * (x - upper[s][ch]);
                    for (i, v) in [upper[s][ch] - lower[s][ch], x - upper[s][ch]]
                        .into_iter()
                        .enumerate()
                    {
                        energy[i].stereo[s] += 0.5 * v * v;
                        both[i] += 0.5 * v;
                    }
                }
                for (e, v) in energy.iter_mut().zip(both) {
                    e.center[s] += v * v;
                }
            }
        }
        for (vec, block) in result.iter_mut().zip(energy) {
            vec.push(block);
        }
    }
    result
}

fn db(x: f64) -> f64 {
    10. * x.max(1e-10).log10()
}

pub(super) fn find(rows: &[Energy], pivot: usize, high: bool) -> Option<Event> {
    let start = pivot.saturating_sub(78).max(43);
    let end = (pivot + 78).min(rows.len().saturating_sub(43));
    let power = |i: usize, n: usize, side: usize| {
        let mut full = 0.;
        let mut center = 0.;
        for r in &rows[i..i + n] {
            full += r.stereo[side];
            center += r.center[side];
        }
        let value = if high {
            full
        } else {
            0.55 * full + 0.45 * center
        };
        (db(value / (n * HOP) as f64), center / full.max(1e-10))
    };
    (start..end)
        .filter_map(|t| {
            let old = power(t, 4, 0).0;
            let new = power(t, 4, 1).0;
            let prior = power(t - 4, 4, 1).0;
            let rise = new - prior;
            let gap = old - new;
            if old.min(new) < if high { -43. } else { -38. }
                || !(-8.0..=7.).contains(&gap)
                || rise < 3.
                // A window that starts in silence can borrow the next
                // attack. Confirm the leading tick and two separate
                // shoulders above the incoming background.
                || power(t, 1, 1).0 < (new - 5.).max(prior + 1.)
                || [old, new].into_iter().enumerate().any(|(s, level)| {
                    let floor = if s == 1 { prior + 1. } else { -100. };
                    power(t + 4, 4, s).0 < (level - 6.).max(floor)
                        || power(t + 8, 4, s).0 < (level - 9.).max(floor)
                        || (!high && power(t, 8, s).1 <= 0.55)
                })
            {
                return None;
            }
            // A strong attack on the outgoing side deserves its own space.
            if (t - 4..=t + 6).any(|j| power(j, 4, 0).0 - power(j - 4, 4, 0).0 > 5.) {
                return None;
            }
            let score = 0.35 * rise - 0.035 * t.abs_diff(pivot) as f64 + (new + 22.).min(0.) * 0.12
                - 0.12 * gap.abs();
            Some(Event {
                tick: t,
                old_db: old,
                new_db: new,
                rise_db: rise,
                score,
            })
        })
        .max_by(|a, b| a.score.total_cmp(&b.score))
}

#[test]
fn require_two_active_sides_and_preserve_an_outgoing_accent() {
    let mut x = vec![Energy::default(); 400];
    for (i, bloc) in x.iter_mut().enumerate() {
        let a = HOP as f64 * 0.002;
        let b = if i < 200 { a / 10. } else { a };
        bloc.stereo = [a, b];
        bloc.center = [a, b];
    }
    assert_eq!(find(&x, 200, false).unwrap().tick, 200);
    let mut separate = x.clone();
    for q in &mut separate {
        // Either channel alone produces a mono/stereo power ratio of 0.5.
        q.center = q.stereo.map(|v| v * 0.5);
    }
    assert!(find(&separate, 200, false).is_none());
    let mut accent = x.clone();
    for q in &mut accent[..200] {
        q.stereo[0] *= 0.1;
        q.center[0] *= 0.1;
    }
    assert!(find(&accent, 200, false).is_none());
    for r in &mut x {
        r.center[0] = 0.;
    }
    assert!(find(&x, 200, false).is_none());
    assert!(find(&x, 200, true).is_some());
    assert!(find(&x[..100], 200, true).is_none());
}

#[test]
fn do_not_confirm_a_short_hit_by_moving_early_or_borrowing_a_second_hit() {
    let a = HOP as f64 * 0.002;
    for (width, echo) in [(4, false), (6, false), (8, false), (4, true)] {
        for background in [0., 0.4] {
            let mut rows = vec![Energy::default(); 400];
            for (i, row) in rows.iter_mut().enumerate() {
                let hit = (200..200 + width).contains(&i) || (echo && (208..212).contains(&i));
                let b = if hit { a } else { a * background };
                row.stereo = [a, b];
                row.center = [a, b];
            }
            for high in [false, true] {
                assert!(
                    find(&rows, 200, high).is_none(),
                    "{width} {echo} {background} {high}"
                );
            }
        }
    }
}
