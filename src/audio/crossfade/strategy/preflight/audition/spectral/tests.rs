use super::*;
use crate::audio::Buffers;

fn matched() -> Plan {
    let mut p = Plan::plain(8 * RATE).unwrap();
    p.info["simple"] = false.into();
    p.info["matched"] = true.into();
    p.info["bass"] = true.into();
    p.info["pivot"] = 0.5.into();
    p.info["bass_width"] = 0.4.into();
    p.center_beat = Some((0.5, 0.0625));
    p
}

fn source(f: f32, channel: usize) -> Vec<u8> {
    (0..12 * RATE)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            let wave = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
            let v = (3600. * wave(70. + 30. * channel as f32)
                + 5800. * wave(f)
                + 2300. * wave(5200. + f)) as i16;
            let mut out = [0; FRAME];
            out[2 * channel..2 * channel + 2].copy_from_slice(&v.to_le_bytes());
            out
        })
        .collect()
}

#[test]
fn sharper_bass_split_rejects_sub_bass_and_preserves_highs() {
    let gain = |hz: f32| {
        let mut split = BassSplit::default();
        let mut sum = [0f32; 2];
        for i in 0..RATE {
            let raw = 10000. * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
            let high = raw - split.low(0, 0, raw);
            if i > RATE / 4 {
                sum[0] += raw.powi(2);
                sum[1] += high.powi(2);
            }
        }
        (sum[1] / sum[0]).sqrt()
    };
    assert!(gain(60.) < 0.15);
    assert!(gain(100.) < 0.35);
    assert!(gain(1000.) > 0.98);
    let mut p = matched();
    let curve = p.curve.clone();
    shape(&mut p, 0.5, 0.0625, true, Shape::BassOnly);
    assert!(p.curve.iter().zip(curve).all(|(a, b)| a[..2] == b[..2]));
    assert!(p.processing.bass.is_some());
}

#[test]
fn spectrum_shapes_hold_faders_and_pass_the_bass_on_the_attack() {
    for mode in [
        Shape::Filter(Filter::LowBoth),
        Shape::Filter(Filter::HighBoth),
        Shape::Bands,
    ] {
        let mut p = matched();
        let edges = [p.curve[0], *p.curve.last().unwrap()];
        shape(&mut p, 0.5, 0.0625, true, mode);
        let n = p.curve.len() - 1;
        assert_eq!(edges, [p.curve[0], p.curve[n]]);
        let [a, b, x, y] = p.curve[n * 2 / 5];
        assert!(a > 0.75 && b > 0.75 && x < 0.001 && (b - y).abs() < 0.001);
        let [a, b, x, y] = p.curve[n / 2];
        assert!(a > 0.75 && b > 0.75 && (a - x).abs() < 0.001 && y < 0.001);
        assert!(p.info["bass_width"].as_f64().unwrap() * 8. <= 0.221);
        p.record_envelope();
        let row = &p.info["envelope"][50];
        if matches!(mode, Shape::Bands) {
            assert_eq!(row.as_array().unwrap().len(), 10);
            assert!(row[6].as_f64().unwrap() > 0.5 && row[7].as_f64().unwrap() > 0.5);
        } else {
            assert_eq!(row.as_array().unwrap().len(), 6);
            assert_eq!(row[4], 0.);
            assert_eq!(row[5], 0.);
        }
        // Actual playback must finish at the unmodified next source.
        let (a, b) = (source(550., 0), source(670., 1));
        let mut old = Buffers {
            pcm: a[a.len() - p.target() * FRAME..].to_vec().into(),
            ..Default::default()
        };
        let mut next = Buffers {
            volume: [1., 1.],
            ..Default::default()
        };
        p.transfer(&mut old, &mut next, b.clone().into()).unwrap();
        let mut out = vec![0i16; 2 * (8 * RATE + 250)];
        for block in out.chunks_mut(882) {
            assert_eq!(next.render(block), block.len() / 2);
        }
        assert!(
            out[16 * RATE..]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .eq(b[8 * RATE * FRAME..].iter().copied().take(250 * FRAME))
        );
    }
}

#[test]
fn balanced_filter_preserves_endpoints_and_limits_fader_overlap() {
    let mut moderate = matched();
    let mut full = moderate.clone();
    let original = moderate.curve.clone();
    shape(&mut moderate, 0.5, 0.0625, true, Shape::Balanced);
    shape(
        &mut full,
        0.5,
        0.0625,
        true,
        Shape::Filter(Filter::HighBoth),
    );
    assert_eq!(moderate.curve.first(), original.first());
    assert_eq!(moderate.curve.last(), original.last());
    let at = original.len() / 2;
    for (side, &a) in original[at][..2].iter().enumerate() {
        let b = full.curve[at][side];
        assert!((moderate.curve[at][side] - (0.65 * a + 0.35 * b)).abs() < 1e-5);
    }
    assert_eq!(moderate.info["filter_mode"], "high_both");
    assert_eq!(moderate.info["bass_focus"], true);
    moderate.record_envelope();
    assert!(
        moderate.info["envelope"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row[4].as_f64().unwrap() <= 0.551 && row[5].as_f64().unwrap() <= 0.551)
    );
}

#[test]
fn cue_bass_can_follow_an_incoming_attack_without_claiming_beat_match() {
    let mut p = matched();
    p.info["matched"] = false.into();
    p.center_beat = None;
    let original = p.curve.clone();
    shape(&mut p, 0.6, 0.10, true, Shape::CueBass);
    assert_eq!(p.info["matched"], false);
    assert!(p.curve.iter().zip(original).all(|(a, b)| a[..2] == b[..2]));
    let finish = p.info["pivot"].as_f64().unwrap() + 0.5 * p.info["bass_width"].as_f64().unwrap();
    assert!((finish - 0.6).abs() < 1e-5);
}

#[test]
fn late_spectral_plan_drops_filters_and_extended_graph() {
    let a = source(550., 0);
    let b = source(670., 1);
    let mut p = matched();
    shape(&mut p, 0.5, 0.0625, true, Shape::Bands);
    p.info["foreground_release"] = true.into();
    p.info["filter_curve"] = "cutoff".into();
    p.record_envelope();
    assert_eq!(p.info["envelope"][0].as_array().unwrap().len(), 10);
    let late = RATE / 10;
    let mut old = Buffers {
        pcm: a[a.len() - (p.target() - late) * FRAME..].to_vec().into(),
        ..Default::default()
    };
    let mut next = Buffers {
        volume: [1., 1.],
        ..Default::default()
    };
    p.transfer(&mut old, &mut next, b.into()).unwrap();
    assert!(p.info.get("spectral_mix").is_none());
    assert!(p.info.get("foreground_release").is_none());
    assert!(p.info.get("filter_curve").is_none());
    assert_eq!(p.info["envelope"][0].as_array().unwrap().len(), 6);
    assert!(!next.fade.as_ref().unwrap().processing.active());
}

#[test]
fn spectral_choice_rejects_protected_or_missing_cue_sources() {
    let a = source(550., 0);
    let b = source(670., 1);
    for key in ["vocal_after", "loop_beats", "mix_reference", "pivot"] {
        let mut p = matched();
        if key == "pivot" {
            p.info["matched"] = false.into();
            p.info.as_object_mut().unwrap().remove("pivot");
            p.center_beat = None;
        } else {
            p.info[key] = 1.into();
        }
        let curve = p.curve.clone();
        spectral_mix(&mut p, &a, &b, &(None, None));
        assert_eq!(p.curve, curve);
        assert!(p.info.get("spectral_mix").is_none());
    }
}

#[test]
fn spectral_choice_improves_the_rendered_pair() {
    let a = source(550., 0);
    let b = source(670., 1);
    let mut p = matched();
    let base = Trial::measure(&p, &a, &b, &(None, None));
    spectral_mix(&mut p, &a, &b, &(None, None));
    let next = Trial::measure(&p, &a, &b, &(None, None));
    println!(
        "spectral {:?} level {:.2} -> {:.2}, bass overlap {:.2} -> {:.2}, mid masking {:.2} -> {:.2}",
        p.info["spectral_mix"],
        base.cost,
        next.cost,
        bass_overlap(&base.stems),
        bass_overlap(&next.stems),
        masking(&base.stems),
        masking(&next.stems)
    );
    assert!(p.info.get("spectral_mix").is_some());
    assert_eq!(p.target(), 8 * RATE);
    assert!(bass_overlap(&next.stems) < bass_overlap(&base.stems) * 0.85);
    assert!(next.cost <= base.cost + 0.40);
}
