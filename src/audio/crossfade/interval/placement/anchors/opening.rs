//! An active file can start at sample zero with a naturally rising note.
//! Keep sharp leading transients out of this experiment, including either
//! channel of a stereo recording with a quiet opposite side.
use super::super::{Landing, Plan, average, ramp};
use super::{FRAME, HOP, RATE};

pub(super) fn safe(head: &[u8], tick: usize) -> bool {
    if tick >= 2 {
        // A single sharp sample may be buried by the 30 ms detector.
        // Decline if a strong transient would precede the end of the ramp.
        let open = (tick * HOP * 78 / 100).min(12 * HOP);
        return head.get(..open * FRAME).is_some_and(|s| {
            s.as_chunks::<2>()
                .0
                .iter()
                .all(|&b| i16::from_le_bytes(b).unsigned_abs() < 650)
        });
    }
    let Some(first) = head.get(..4 * HOP * FRAME) else {
        return false;
    };
    let frames = first.as_chunks::<FRAME>().0;
    [0, 2].into_iter().all(|side| {
        let x: Vec<_> = frames
            .iter()
            .map(|s| f64::from(i16::from_le_bytes([s[side], s[side + 1]])) / 32768.)
            .collect();
        let delta: Vec<_> = x.windows(2).map(|w| w[1] - w[0]).collect();
        let power: Vec<_> = x.iter().map(|v| v * v).collect();
        let peak = |s: &[f64]| s.iter().map(|v| v.abs()).fold(0., f64::max);
        let edge = RATE / 200;
        peak(&x[..RATE / 1000]) < 0.03
            && average(&power[..RATE / 1000]) < 0.25 * average(&power[HOP..])
            && average(&power[..HOP]) < 0.5 * average(&power[2 * HOP..])
            && peak(&x[..edge]) < peak(&x[edge..])
            && peak(&delta[..edge]) <= 1.4 * peak(&delta[edge..])
    })
}

pub(super) fn apply(p: &mut Plan, edge: Landing) {
    // A coarse normalized curve can lose the entire first transient.
    // Evaluate the source-time ramps directly, including the final frame.
    let rising = edge.first < 2 * HOP;
    let spacing = if rising { RATE / 1000 } else { RATE / 250 };
    let intervals = (p.frames - 1).div_ceil(spacing).max(200);
    let hold = edge.end.saturating_sub(edge.join);
    let step = (p.frames - 1) as f64 / intervals as f64;
    let open = if rising {
        (0.005 * RATE as f64 / step).round().max(1.) * step
    } else {
        (edge.first as f64 * 0.78).min(0.12 * RATE as f64)
    };
    p.curve = (0..=intervals)
        .map(|i| {
            let t = i as f64 * step;
            let out = 1. - ramp((t - hold as f64) / (p.frames - 1 - hold) as f64);
            let input = if rising {
                (t / open).min(1.) as f32
            } else {
                ramp(t / open)
            };
            [out, input, 0., 0.]
        })
        .collect();
    p.info["volume_mode"] = if rising {
        "rising_start"
    } else {
        "source_release"
    }
    .into();
    p.info["open_frames"] = open.into();
    p.info["hold_frames"] = hold.into();
    p.info["curve_intervals"] = intervals.into();
}

#[test]
fn require_a_rising_signal_in_both_channels() {
    let mut x = Vec::new();
    for i in 0..4 * HOP {
        x.extend_from_slice(&(i as i16 * 3).to_le_bytes().repeat(2));
    }
    assert!(safe(&x, 0));
    for offset in [0, 2, FRAME * 100 + 2] {
        let mut y = x.clone();
        y[offset..offset + 2].copy_from_slice(&22000i16.to_le_bytes());
        assert!(!safe(&y, 0));
    }
    assert!(!safe(&[], 0));
    let mut click = vec![0; 30 * HOP * FRAME];
    click[2..4].copy_from_slice(&15000i16.to_le_bytes());
    assert!(!safe(&click, 25));
    for frame in click[HOP * FRAME..].as_chunks_mut::<FRAME>().0 {
        frame.copy_from_slice(&[0x01, 0x44, 0x01, 0x44]);
    }
    assert!(!safe(&click, 0));
}
