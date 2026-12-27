use super::*;
use crate::audio::{Buffers, FRAME, crossfade::Plan};

// Numerical fixtures only. Use alternating wide and centred test
// signals to vary periodicity separately from level and stereo width.
#[derive(Clone, Copy, Debug)]
enum Pattern {
    Wide,
    Steady,
    Noise,
    Variable,
}

fn blocks(kind: Pattern, count: usize, level: i16) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(count * HOP * FRAME);
    let mut state = 27u32;
    for i in 0..count * HOP {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (((state as i32) as f32 / i32::MAX as f32) * f32::from(level)) as i16;
        let periodic = if i % 200 < 100 { level } else { -level };
        let mid = match kind {
            Pattern::Wide => 0,
            Pattern::Noise => noise,
            Pattern::Variable if (i / (4 * HOP)) % 5 == 3 => noise,
            _ => periodic,
        };
        let side = if matches!(kind, Pattern::Wide) {
            periodic
        } else {
            0
        };
        pcm.extend((mid + side).to_le_bytes());
        pcm.extend((mid - side).to_le_bytes());
    }
    pcm
}

#[test]
fn an_earlier_prominent_lead_guards_the_discarded_prefix() {
    let head = [
        blocks(Pattern::Wide, 200, 2000),
        blocks(Pattern::Variable, 130, 5000),
    ]
    .concat();
    let edge = Edge::new(&head, true, 0).unwrap();
    assert!((150..=200).contains(&protected_prefix(&edge).0));
    let wide = blocks(Pattern::Wide, 400, 2500);
    assert_eq!(
        protected_prefix(&Edge::new(&wide, true, 0).unwrap()).0,
        usize::MAX
    );
    let steady = blocks(Pattern::Steady, 400, 2500);
    assert_eq!(
        protected_prefix(&Edge::new(&steady, true, 0).unwrap()).0,
        usize::MAX
    );
}

#[test]
fn two_full_seconds_need_their_own_prominence_and_energy() {
    let levels = vec![1000.; 600];
    let mut profile = Foreground(
        (0..600)
            .map(|_| Band {
                mid: 800.,
                side: 0.,
            })
            .collect(),
    );
    // Each second must carry the line, even with no bass.
    assert!(profile.sustained(&levels, 0, 200, 200));
    assert!(!profile.sustained(&levels, 1, 200, 200));
    for part in &mut profile.0[100..200] {
        part.mid = 500.;
    }
    assert!(!profile.sustained(&levels, 0, 200, 200));
    // A wide backing fails independently of its mid-channel level.
    for part in &mut profile.0[100..200] {
        part.mid = 800.;
        part.side = 600.;
    }
    assert!(!profile.sustained(&levels, 0, 200, 200));
    for part in &mut profile.0[100..154] {
        part.side = 0.;
    }
    assert!(!profile.sustained(&levels, 0, 200, 200));
    for part in &mut profile.0[154..165] {
        part.side = 0.;
    }
    assert!(profile.sustained(&levels, 0, 200, 200));
    profile.0[164].side = 600.;
    assert!(!profile.sustained(&levels, 0, 200, 200));
}

#[test]
fn the_last_two_seconds_can_fall_between_analysis_windows() {
    let levels = vec![1000.; 600];
    let profile = Foreground(
        (0..600)
            .map(|i| Band {
                mid: 800.,
                side: if i < 49 { 800. } else { 0. },
            })
            .collect(),
    );
    assert!(!profile.sustained(&levels, 0, 200, 300));
    assert!(profile.sustained(&levels, 0, 249, 300));
}

#[test]
fn a_new_cue_only_protects_the_additional_cut_on_the_recording_clock() {
    let head = [
        vec![0; 24 * HOP * FRAME],
        blocks(Pattern::Variable, 600, 5000),
        blocks(Pattern::Variable, 400, 6000),
        blocks(Pattern::Variable, 400, 20000),
    ]
    .concat();
    let index = super::super::CueIndex::new(&head).unwrap();
    let mut base = Plan::plain(4 * RATE).unwrap();
    let mut late = base.clone();
    late.leading = 524 * HOP;
    late.info["cue_at"] = 6.24.into();
    assert!(index.keeps_foreground(base.leading, &late));
    // The follow-up moves only 50 ms beyond the first candidate, but
    // together they remove two full seconds of the same foreground.
    let mut near = late.clone();
    near.leading -= 5 * HOP;
    let start = late.leading - 200 * HOP;
    index.mark_cut(start, &mut near);
    assert_eq!(near.info["cue_quiet_entry"], true);
    assert!(index.keeps_foreground(start, &near));
    index.mark_cut(start, &mut late);
    assert_eq!(late.info["cue_quiet_entry"], true);
    assert!(!index.keeps_foreground(start, &late));
    assert!(!index.keeps_foreground(base.leading, &late));
    // Each individual 1.5 s choice fits. Both choices together lose a phrase.
    let mut first = late.clone();
    first.leading = 374 * HOP;
    let original = 224 * HOP;
    assert!(index.keeps_foreground(original, &first));
    assert!(index.keeps_foreground(first.leading, &late));
    assert!(!index.keeps_foreground(original, &late));
    base.leading = 324 * HOP;
    assert!(!index.keeps_foreground(base.leading, &late));
    base.leading += 1;
    assert!(index.keeps_foreground(base.leading, &late));
    base.leading = 0;
    // Moving the reference by one second admits a loud fourth second.
    late.info["cue_at"] = 7.24.into();
    assert!(index.keeps_foreground(base.leading, &late));
    late.info["cue_at"] = 10.24.into();
    assert!(index.keeps_foreground(base.leading, &late));
    late.info["cue_at"] = 30.0.into();
    assert!(!index.keeps_foreground(base.leading, &late));
}

#[test]
fn intermittent_noise_hits_and_unbroken_tones_are_not_a_voice() {
    let find = |bytes: &[u8]| entrance(&Edge::new(bytes, true, 5 * RATE).unwrap(), 500);
    let wide = blocks(Pattern::Wide, 240, 2400);
    for event in [Pattern::Steady, Pattern::Noise, Pattern::Wide] {
        let input = [&wide[..], &blocks(event, 150, 4700)].concat();
        assert_eq!(find(&input), None, "{event:?}");
    }
    let hit = [&wide[..], &blocks(Pattern::Variable, 10, 4700), &wide].concat();
    assert_eq!(find(&hit), None);
    let short = [&wide[..], &blocks(Pattern::Variable, 45, 4700)].concat();
    assert_eq!(find(&short), None);
}

#[test]
fn early_lead_keeps_a_quiet_release_through_the_attack_even_after_a_late_transfer() {
    let tail = blocks(Pattern::Wide, 800, 4900);
    for at in [218, 371] {
        let head = [
            blocks(Pattern::Wide, at, 2200),
            blocks(Pattern::Variable, 270, 5000),
        ]
        .concat();
        for late in [0, RATE / 100] {
            let mut plan = Plan::prepare(
                &tail,
                &head,
                5 * RATE,
                100 * RATE,
                true,
                Default::default(),
                (None, None),
            )
            .unwrap();
            assert_eq!(plan.info["style"], "lead");
            let tail_frames = plan.frames - at * HOP;
            assert!((35 * HOP..=95 * HOP).contains(&tail_frames));
            let [a, b, x, y] = plan.curve[at];
            assert!((0.05..=0.21).contains(&a));
            assert_eq!([b, x, y], [1., a, 0.]);
            assert_eq!((plan.leading, plan.trailing, plan.recovery), (0, 0, 0));
            assert_eq!(plan.curve.last().unwrap(), &[0., 1., 0., 0.]);
            assert!(plan.curve.windows(2).all(|p| p[0][0] >= p[1][0]));
            let mut old = Buffers {
                pcm: tail[tail.len() - (plan.target() - late) * FRAME..]
                    .to_vec()
                    .into(),
                ..Default::default()
            };
            let mut next = Buffers {
                volume: [1., 1.],
                ..Default::default()
            };
            plan.transfer(&mut old, &mut next, head.clone().into())
                .unwrap();
            assert_eq!(plan.leading, late);
            let actual = plan.frames - late;
            let mut result = vec![0; 2 * (actual + RATE)];
            for block in result.chunks_mut(706) {
                assert_eq!(next.render(block), block.len() / 2);
            }
            let dry = &head[plan.frames * FRAME..][..RATE * FRAME];
            assert!(
                result[actual * 2..]
                    .iter()
                    .flat_map(|x| x.to_le_bytes())
                    .eq(dry.iter().copied())
            );
        }
        let ordinary = Plan::prepare(
            &tail,
            &head,
            4 * RATE,
            100 * RATE,
            false,
            Default::default(),
            (None, None),
        )
        .unwrap();
        assert_eq!(ordinary.info["style"], "plain");
        assert_eq!(ordinary.frames, 4 * RATE);
    }
}

#[test]
fn live_leveling_does_not_boost_a_quiet_backing_into_the_first_word() {
    use crate::audio::LiveGain;

    let tail = blocks(Pattern::Wide, 800, 4900);
    let head = [
        blocks(Pattern::Wide, 300, 1800),
        blocks(Pattern::Variable, 320, 5500),
    ]
    .concat();
    let mut plan = Plan::prepare(
        &tail,
        &head,
        5 * RATE,
        100 * RATE,
        true,
        Default::default(),
        (None, Some(Default::default())),
    )
    .unwrap();
    assert_eq!(plan.info["style"], "lead");
    let mut old = Buffers {
        pcm: tail[tail.len() - plan.target() * FRAME..].to_vec().into(),
        ..Default::default()
    };
    let mut next = Buffers {
        live_gain: Some(LiveGain::default()),
        volume: [1., 1.],
        ..Default::default()
    };
    plan.transfer(&mut old, &mut next, head.into()).unwrap();
    let mut result = vec![0; 2 * RATE * 4];
    for block in result.chunks_mut(882) {
        assert_eq!(next.render(block), block.len() / 2);
    }
    // The remaining old sound is entirely in the side channel.
    // At the entrance the dry centre must not inherit the intro's boost.
    for pair in result[6 * RATE..][..RATE / 5].as_chunks::<2>().0 {
        let centre = (i32::from(pair[0]) + i32::from(pair[1])) / 2;
        assert!((centre.abs() - 5500).abs() <= 1, "{centre}");
    }
}

#[test]
fn the_release_follows_the_playing_level_instead_of_the_encoded_peak() {
    use crate::audio::normalize::Level;
    let tail = blocks(Pattern::Wide, 800, 18000);
    let head = [
        blocks(Pattern::Wide, 300, 1900),
        blocks(Pattern::Variable, 320, 5400),
    ]
    .concat();
    let mut level = Level::default();
    for &[a, b, c, d] in tail.as_chunks::<FRAME>().0 {
        level.apply([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]);
    }
    let plan = |gain| {
        let plan = Plan::prepare(
            &tail,
            &head,
            5 * RATE,
            100 * RATE,
            true,
            Default::default(),
            (gain, None),
        )
        .unwrap();
        assert_eq!(plan.info["style"], "lead");
        assert_eq!(plan.info["vocal_after"], 3.);
        plan
    };
    let raw = plan(None);
    let leveled = plan(Some(level));
    assert!(leveled.frames > raw.frames + 5 * HOP);
    assert!(leveled.curve[300][0] > raw.curve[300][0]);
    assert_eq!((leveled.leading, leveled.trailing), (0, 0));
}

#[test]
fn a_repeated_opening_handles_two_hops_of_padding_but_rejects_a_flat_bed() {
    let mut levels = vec![900.; 500];
    assert!(!repeated(&levels));
    for i in [4, 17, 91, 123, 187, 256, 269, 343, 375, 439] {
        levels[i] = 2200.;
    }
    assert!(repeated(&levels));
    levels[250..].fill(900.);
    assert!(!repeated(&levels));
}

#[test]
fn interior_cue_requires_repetition_in_both_recordings() {
    let mut tail = blocks(Pattern::Wide, 800, 4000);
    let mut head = blocks(Pattern::Wide, 800, 1800);
    for signal in [&mut tail, &mut head] {
        for hop in signal.chunks_mut(HOP * FRAME).skip(5).step_by(50) {
            for word in hop.as_chunks_mut::<2>().0 {
                *word = (i16::from_le_bytes(*word) * 2).to_le_bytes();
            }
        }
    }
    head.extend(blocks(Pattern::Wide, 320, 1300));
    head.extend(blocks(Pattern::Variable, 200, 5000));
    let old = Edge::new(&tail, false, 10 * RATE).unwrap();
    let new = Edge::new(&head, true, 10 * RATE).unwrap();
    let grid = old.rhythm().unwrap();
    let cue = choose(&old, &new, Some(&grid), 5 * RATE, 10 * RATE, None).unwrap();
    assert_eq!(cue.skip, 800);
    assert_eq!(cue.cut + cue.frames / HOP, 800);
    assert_eq!(cue.onset, 320);
    // Keep an extra quiet beat after the protected entrance.
    assert!(cue.frames / HOP >= cue.onset + 120);
    assert!(cue.residual <= 0.21);
    let flat = blocks(Pattern::Wide, 800, 4000);
    let flat = Edge::new(&flat, false, 10 * RATE).unwrap();
    assert!(choose(&flat, &new, Some(&grid), 5 * RATE, 10 * RATE, None).is_none());
    assert!(choose(&old, &new, Some(&grid), 5 * RATE, 6 * RATE, None).is_none());
    assert!(choose(&old, &new, Some(&grid), 5 * RATE, 10 * RATE, Some(0)).is_none());
}
