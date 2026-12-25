use super::*;
use crate::audio::{
    Buffers,
    crossfade::{CueHints, MAX_SECONDS, MUSICAL_MAX_SECONDS},
};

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

// Only reads local media supplied by the owner; no network, output media
// or original file modifications. Compare the exact prior planner against
// the new candidate on the same pair; report numeric metrics only.
#[test]
#[ignore = "Set LUMA_SPECTRAL_LIBRARY to a local MP3 folder and LUMA_SPECTRAL_PAIRS to numbered pairs"]
fn spectral_local_library() {
    use std::{path::Path, process::Command, time::Instant};
    fn hidden(name: &str) -> Command {
        let mut cmd = Command::new(name);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        cmd
    }
    let dir = std::env::var_os("LUMA_SPECTRAL_LIBRARY").unwrap();
    let pairs = std::env::var("LUMA_SPECTRAL_PAIRS").unwrap();
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "mp3"))
        .collect::<Vec<_>>();
    let find = |n: &str| {
        files
            .iter()
            .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(n))
            .unwrap()
    };
    let dur = |p: &Path| {
        let out = hidden("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "csv=p=0",
            ])
            .arg(p)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<f64>()
            .unwrap()
    };
    // The installed player has normalization enabled. Measure the same
    // EBU summary and apply its existing fixed-gain/limiter function.
    let gain = |p: &Path| {
        let result = hidden("ffmpeg")
            .args([
                "-hide_banner",
                "-nostats",
                "-filter_threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(p)
            .args([
                "-vn",
                "-af",
                "ebur128=peak=true:framelog=quiet",
                "-f",
                "null",
                "-",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}: {}",
            p.display(),
            String::from_utf8_lossy(&result.stderr)
        );
        let report = String::from_utf8_lossy(&result.stderr);
        let metric = |label: &str| {
            report
                .lines()
                .rev()
                .find_map(|l| {
                    l.trim()
                        .strip_prefix(label)?
                        .split_whitespace()
                        .next()?
                        .parse::<f64>()
                        .ok()
                })
                .unwrap()
        };
        crate::audio::loudness_gain(metric("I:"), metric("Peak:"))
    };
    let pcm = |p: &Path, seek: f64, len: f64| {
        let mut cmd = hidden("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-ss",
            &seek.to_string(),
            "-i",
        ])
        .arg(p);
        if let Some(filter) = crate::audio::filter(gain(p)) {
            cmd.args(["-af", &filter]);
        }
        let result = cmd
            .args([
                "-t",
                &len.to_string(),
                "-threads",
                "1",
                "-vn",
                "-ac",
                "2",
                "-ar",
                "44100",
                "-f",
                "s16le",
                "-",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{} {:?}: {}",
            p.display(),
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        result.stdout
    };
    for pair in pairs.split(',') {
        let (x, y) = pair.split_once('-').unwrap();
        let (a, b) = (find(x), find(y));
        let (da, db) = (dur(a), dur(b));
        let tail = pcm(a, (da - 29.).max(0.), 29.);
        let head = pcm(b, 0., 21.);
        let length = (da * RATE as f64) as usize;
        let hints = CueHints {
            incoming_seconds: db,
            ..Default::default()
        };
        let max = ((da.min(db) / 3.) * RATE as f64) as usize;
        let levels = (None, None);
        let start = Instant::now();
        let mut base = Plan::prepare_base(
            &tail,
            &head,
            max.min(MAX_SECONDS as usize * RATE),
            length,
            true,
            hints,
            levels.clone(),
        )
        .unwrap();
        if let Some(p) = crate::audio::crossfade::analysis::dj::choose(
            &base,
            &tail,
            &head,
            max.min(MAX_SECONDS as usize * RATE),
            length,
            db,
            &levels,
        ) {
            base = p;
        }
        super::super::focus_bass(&mut base, &tail, &head, &levels);
        let old_time = start.elapsed();
        if std::env::var_os("LUMA_SPECTRAL_TRACE").is_some() {
            println!(
                "{pair} baseline: style {}, eq {}, filter {}, bass {}, pivot {}",
                base.info["style"],
                base.info["eq_mode"],
                base.info["filter_mode"],
                base.info["bass"],
                base.info["pivot"]
            );
        }
        let start = Instant::now();
        let plan = Plan::prepare(
            &tail,
            &head,
            max.min(MUSICAL_MAX_SECONDS as usize * RATE),
            length,
            true,
            hints,
            levels.clone(),
        )
        .unwrap();
        let new_time = start.elapsed();
        let old = Trial::measure(&base, &tail, &head, &levels);
        let new = Trial::measure(&plan, &tail, &head, &levels);
        println!(
            "{pair}: {:.2}s -> {:.2}s; matched {}->{}; spectral {}; cost {:.2}->{:.2}, bass {:.2}->{:.2}, mid {:.2}->{:.2}; CPU {:?}->{:?}",
            base.frames as f64 / RATE as f64,
            plan.frames as f64 / RATE as f64,
            base.info["matched"],
            plan.info["matched"],
            plan.info["spectral_mix"],
            old.cost,
            new.cost,
            bass_overlap(&old.stems),
            bass_overlap(&new.stems),
            masking(&old.stems),
            masking(&new.stems),
            old_time,
            new_time
        );
        assert!(plan.frames.max(plan.source_frames()) <= MUSICAL_MAX_SECONDS as usize * RATE);
        assert!(
            plan.target() <= tail.len() / FRAME
                && plan.leading + plan.frames + plan.recovery <= head.len() / FRAME
        );
        assert!(new.stems.peak <= old.stems.peak.max(31000.) + 1.);
        assert!(new.steps.iter().zip(old.steps).all(|(&x, y)| x <= y + 0.55));
    }
}
