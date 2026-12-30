use super::*;

// Compare a 400 ms band at the actual midpoint to the mean power of
// the two adjacent seconds. The latter can include gain recovery.
fn midpoint_db(mix: &Render) -> Option<f32> {
    let end = mix.start + mix.count;
    if mix.start < 20 || mix.count < 8 || mix.blocks.len() < end + 20 {
        return None;
    }
    let at = mix.start + mix.count / 2;
    let mean = |part: &[Window]| part.iter().map(|w| w.weighted).sum::<f32>() / part.len() as f32;
    let before = mean(&mix.blocks[mix.start - 20..mix.start]);
    let after = mean(&mix.blocks[end..end + 20]);
    let middle = mean(&mix.blocks[at - 4..at + 4]);
    (before.min(after).min(middle) > 0.).then(|| 10. * (2. * middle / (before + after)).log10())
}

impl Plan {
    pub(crate) fn rehearsal_levels(&self, tail: &[u8], head: &[u8]) -> serde_json::Value {
        let mix = Render::new(self, tail, head, &(None, None));
        serde_json::json!({
            "midpoint_db": midpoint_db(&mix), "end_dip": mix.dips(),
            "steps_db": mix.changes().1, "shoulders_db": mix.continuity()
        })
    }
}

fn broad_dip() -> Render {
    let blocks = (0..160)
        .map(|i| {
            let level = if (65..95).contains(&i) { 0.005 } else { 0.04 };
            Window {
                weighted: level * HOP as f32,
                raw: level * HOP as f32,
                peak: 15000.,
            }
        })
        .collect();
    Render {
        blocks,
        start: 20,
        count: 120,
    }
}

#[test]
fn a_midpoint_dip_and_an_end_dip_are_separate_observations() {
    let mut mix = broad_dip();
    assert!((midpoint_db(&mix).unwrap() + 9.031).abs() < 0.001);
    assert!(!mix.dips());
    mix.blocks.truncate(mix.start + mix.count);
    assert!(midpoint_db(&mix).is_none());
}

#[test]
fn the_contour_reduces_a_sustained_dip_without_chasing_a_single_peak() {
    for protect in [true, false] {
        let mut proposal = broad_dip();
        if protect {
            proposal.blocks[80].peak = 32767.;
        }
        let mut plan = Plan::plain(6 * RATE).unwrap();
        let original = plan.curve.clone();
        let score = proposal.cost();
        let after = proposal.contour(&mut plan);
        assert!(after < score);
        assert!(plan.info["contour_db"].as_f64().unwrap() <= 3.);
        assert_eq!(plan.curve[0], original[0]);
        assert_eq!(plan.curve.last(), original.last());
        let ratio = plan.curve[100][1] / original[100][1];
        if protect {
            assert_eq!(ratio, 1.);
        } else {
            assert!(ratio > 1.3);
        }
        for (now, prev) in plan.curve.iter().zip(&original) {
            assert!((now[0] * prev[1] - now[1] * prev[0]).abs() < 0.00001);
        }
    }
}

#[test]
fn do_not_shape_a_break_or_overrule_the_vocal_and_decoder_guards() {
    let mut silent = broad_dip();
    for block in &mut silent.blocks[65..95] {
        *block = Window::default();
    }
    let mut plan = Plan::plain(6 * RATE).unwrap();
    silent.contour(&mut plan);
    assert_eq!(plan.curve, Plan::plain(6 * RATE).unwrap().curve);
    for voice in [false, true] {
        let mut plan = Plan::plain(6 * RATE).unwrap();
        if voice {
            plan.info["vocal_after"] = 5.5.into();
        }
        let tail = vec![0; FRAME * RATE * if voice { 9 } else { 6 }];
        let refined = refine(plan, &tail, &[], 12 * RATE, &(None, None), |_, _| {
            panic!("decoder too late or lead protected")
        });
        assert_eq!(refined.frames, 6 * RATE);
    }
}

#[test]
fn dry_run_keeps_real_input_clocks_intact_and_rejects_larger_cuts() {
    let loud = [6000i16, -6000, -6000, 6000]
        .map(i16::to_le_bytes)
        .as_flattened()
        .repeat(6 * RATE);
    let quiet = [300i16, -300, -300, 300]
        .map(i16::to_le_bytes)
        .as_flattened()
        .repeat(6 * RATE);
    let mut short = Plan::plain(2 * RATE).unwrap();
    short.info["matched"] = true.into();
    let mut cached = Level::default();
    for pair in [[100i16, 200]; 256] {
        cached.apply(pair);
    }
    let live = (Some(cached.clone()), Some(cached));
    let before = Render::new(&short, &loud, &quiet, &live);
    let after = Render::new(&short, &loud, &quiet, &live);
    assert_eq!(before.cost(), after.cost());
    // Supply a potentially better blend with an unapproved cut.
    let mut calls = 0;
    let kept = refine(
        short,
        &loud,
        &quiet,
        8 * RATE,
        &(None, None),
        |limit, mode| {
            assert!(matches!(mode, Mode::Unmatched));
            calls += 1;
            let mut plan = Plan::plain(limit).unwrap();
            plan.leading = RATE;
            Some(plan)
        },
    );
    assert!(calls > 0);
    assert_eq!((kept.frames, kept.leading), (2 * RATE, 0));
}
