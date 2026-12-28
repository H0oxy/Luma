use super::*;
use crate::audio::crossfade::PreparedPair;
use serde_json::Value;
use std::{fs, path::PathBuf};

#[test]
fn no_interval_without_the_same_full_opening() {
    let a = vec![0; 4 * RATE * FRAME];
    let b = vec![0; 3 * RATE * FRAME];
    let p = Plan::plain(2 * RATE).unwrap();
    assert!(choose(&p, &a, &b, 2 * RATE, || true).is_none());
    assert!(choose(&p, &a, &b, 2 * RATE, || false).is_none());
    assert!(placement::candidates(&p, &a[..a.len() - 1], &b).is_none());
}

#[test]
fn a_declining_source_is_still_the_same_recording_when_join_is_off_grid() {
    let join = 3 * RATE + 133;
    let mut frames = vec![Sample::default(); 5 * RATE];
    for (tick, sample) in frames.iter_mut().enumerate() {
        let old = if (join - START + tick) / HOP == 310 {
            0.4
        } else {
            0.
        };
        sample.wet[0] = [old; 2];
        sample.dry[0] = sample.wet[0];
        sample.mix = sample.wet[0];
    }
    let p = bands::Profile::measure(&frames, join, RATE);
    let at = p.source(0, 309..312).unwrap();
    assert_eq!(at[0][bands::FULL].0[0], 0.);
    assert!((at[1][bands::FULL].0[0] - 0.16).abs() < 1e-6);
    assert_eq!(at[2][bands::FULL].0[0], 0.);
    assert!(p.source(0, 0..1).is_none());
}

#[test]
fn opposing_phase_and_overlapping_bodies_are_not_independent_evidence() {
    let source = Sample {
        dry: [[0.24; 2], [-0.24; 2]],
        wet: [[0.24; 2], [-0.24; 2]],
        mix: [0.; 2],
    };
    let p = vec![source; 5 * RATE];
    let actual = bands::Profile::measure(&p, 3 * RATE, RATE);
    assert!(!actual.safe(&actual, 0));
    assert!(dynamics::check(&p, START, RATE).is_none());
}

// No device, network or file writes. This exercises the very same queue
// function used by prepare_pair and replays its saved decision into the
// output callback. The expected PCM comes from a separate offline render.
#[test]
#[ignore = "Supply a measured local pair directory and an independent expected audition"]
fn verified_cached_pair_matches_callback_pcm() {
    let folder = PathBuf::from(std::env::var_os("LUMA_INTERVAL_PAIR").unwrap());
    let expected = std::env::var("LUMA_INTERVAL_EXPECTED").unwrap();
    assert!(matches!(expected.as_str(), "base" | "anchor_interval"));
    let data: Value = serde_json::from_slice(&fs::read(folder.join("cues.json")).unwrap()).unwrap();
    let a = fs::read(folder.join("outgoing.s16")).unwrap();
    let b = fs::read(folder.join("incoming.s16")).unwrap();
    let hints = CueHints {
        intro: data["intro"].as_f64().unwrap_or_default(),
        outro: data["outro"].as_f64().unwrap_or_default(),
        incoming_seconds: data["dur_b"].as_f64().unwrap(),
        deep_entry: true,
        ..Default::default()
    };
    let duration = data["dur_a"].as_f64().unwrap();
    let index = CueIndex::new(&b);
    let clock = Instant::now();
    let plan = render_cached_pair(&a, &b, duration, hints, index.as_ref(), || true).unwrap();
    let elapsed = clock.elapsed();
    let chosen = plan.info["interval_verified"] == true;
    eprintln!(
        "queue {:?}, interval {}, {} frames, checks {}",
        elapsed, chosen, plan.frames, plan.info["interval_checks"]
    );
    assert_eq!(chosen, expected == "anchor_interval");
    assert!(plan.info["waveform"].is_array());
    assert_eq!(plan.info["seconds"], plan.frames as f64 / RATE as f64);
    if chosen {
        assert_eq!(plan.info["interval_checks"].as_array().unwrap().len(), 3);
        assert_eq!(
            plan.info["envelope"].as_array().unwrap().len(),
            plan.curve.len()
        );
    }
    let saved = PreparedPair::new(plan, &a, &b).unwrap();
    let mut p = saved
        .reuse_after_seek(&a, &b, duration, hints.incoming_seconds, None)
        .unwrap();
    let click = saved
        .for_click(&a, &b, duration, hints.incoming_seconds)
        .unwrap();
    assert_eq!(p.info, click.info);
    assert_eq!(p.curve, click.curve);
    let pos = a.len() - p.target() * FRAME;
    let mut old = Buffers {
        pcm: a[pos..].to_vec().into(),
        ..Default::default()
    };
    let mut new = Buffers {
        volume: [1.; 2],
        ..Default::default()
    };
    p.transfer(&mut old, &mut new, b.into()).unwrap();
    let target = fs::read(folder.join("auditions").join(expected).join("mix.s16")).unwrap();
    assert_eq!(pos + new.pcm.len(), target.len());
    assert!(target[..pos] == a[..pos]);
    for (i, chunk) in target[pos..].chunks(512 * FRAME).enumerate() {
        let mut out = vec![0; chunk.len() / 2];
        assert_eq!(new.render(&mut out), chunk.len() / FRAME);
        for (f, (raw, actual)) in chunk
            .as_chunks::<FRAME>()
            .0
            .iter()
            .zip(out.as_chunks::<2>().0)
            .enumerate()
        {
            assert_eq!(decode(*raw), *actual, "stereo frame {}", i * 512 + f);
        }
    }
}
