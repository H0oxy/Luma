//! Test-only pair comparisons. Measure both processed sources before the
//! limiter and verify every output sample against the normal callback.
use super::{Buffers, FRAME, Instant, Pair, Path, Plan, RATE, Write, fs, release, tone};
use serde_json::json;

impl Pair<'_> {
    pub(super) fn compare(&self, dir: &Path, base: &Plan, variants: &str) {
        let root = dir.join("auditions");
        fs::create_dir(&root).unwrap();
        let clock = Instant::now();
        let landmarks = release::locate(base, self.first, self.head);
        let location_ms = clock.elapsed().as_secs_f64() * 1000.;
        let clock = Instant::now();
        let decay_requested = variants.split(',').any(is_decay);
        let restored = (decay_requested
            || variants
                .split(',')
                .any(|v| matches!(v, "intro_only" | "short_only" | "short_intro")))
        .then(|| release::intro::locate(base, self.first, self.head))
        .flatten();
        let intro_ms = clock.elapsed().as_secs_f64() * 1000.;
        let clock = Instant::now();
        let decay = restored
            .filter(|_| decay_requested)
            .and_then(|edge| release::decay::Decay::locate(edge, base, self.first));
        let decay_ms = clock.elapsed().as_secs_f64() * 1000.;
        let clock = Instant::now();
        let tone = variants
            .split(',')
            .any(is_tone)
            .then(|| tone::Study::new(base, self.first, self.head))
            .flatten();
        let tone_ms = clock.elapsed().as_secs_f64() * 1000.;
        for name in variants.split(',') {
            assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
            let output = root.join(name);
            fs::create_dir(&output).unwrap();
            let start = Instant::now();
            let result = match name {
                "base" => Some(base.clone()),
                "intro_only" | "short_only" | "short_intro" => restored
                    .as_ref()
                    .and_then(|edge| edge.intro(base, self.first.len() / FRAME, name)),
                key if is_decay(key) => decay
                    .as_ref()
                    .and_then(|edge| edge.variant(base, self.first.len() / FRAME, key)),
                "opening" | "placement" | "release" | "pickup" | "support" | "after_beat"
                | "after_two" => landmarks
                    .as_ref()
                    .and_then(|edge| edge.variant(base, self.first.len() / FRAME, name)),
                "linger" | "pulse" | "pulse_swap" => landmarks
                    .as_ref()
                    .and_then(|edge| edge.bridge(base, self.first, self.head, name)),
                "preroll" | "late_pickup" | "tail_support" | "tail_swap" | "tail_body"
                | "tail_body_swap" | "upbeat" | "upbeat_support" => landmarks
                    .as_ref()
                    .and_then(|edge| edge.preroll(base, self.first, self.head, name)),
                key if is_tone(key) => tone.as_ref().and_then(|study| study.apply(base, key)),
                _ => panic!("unknown candidate {name}"),
            };
            let Some(mut p) = result
                .filter(|p| p.leading + p.frames + p.recovery + RATE <= self.head.len() / FRAME)
            else {
                let why = json!({"candidate":name,"location_ms":location_ms,
                    "tone_ms":tone_ms,"intro_ms":intro_ms,"decision":"ineligible",
                    "decay_ms":decay_ms,"release_detected":landmarks.is_some()});
                fs::write(output.join("skip.json"), why.to_string()).unwrap();
                continue;
            };
            assert!(p.leading <= base.leading && p.trailing <= base.trailing);
            if name != "base" {
                p.info.as_object_mut().unwrap().remove("waveform");
                p.record_envelope();
                p = p
                    .complete_preview(
                        self.first,
                        self.head,
                        self.track_frames as f64 / RATE as f64,
                    )
                    .unwrap();
            }
            p.info["audition"] = name.into();
            p.info["location_ms"] = location_ms.into();
            p.info["intro_ms"] = intro_ms.into();
            p.info["decay_ms"] = decay_ms.into();
            p.info["tone_ms"] = tone_ms.into();
            p.info["variant_ms"] = (start.elapsed().as_secs_f64() * 1000.).into();
            if let Some((_, stretched)) = &p.retimed {
                let mut file = fs::File::create_new(output.join("retimed.s16")).unwrap();
                let (front, back) = stretched.as_slices();
                file.write_all(front).unwrap();
                file.write_all(back).unwrap();
            }
            self.write(&output, p, true);
        }
    }
}

fn is_decay(name: &str) -> bool {
    matches!(name, "hold_tail" | "power_tail" | "after_echo")
}

fn is_tone(name: &str) -> bool {
    name.starts_with("eq_")
        || name.starts_with("flat_")
        || matches!(name, "split_hp" | "side_in" | "side_out" | "s_curve")
}

pub(super) fn capture(dir: &Path, mut probe: Buffers, pcm: &[i16]) {
    let fade = probe.fade.as_mut().unwrap();
    let frames = fade.frames;
    // The final sample and gain recovery belong to the incoming track alone.
    let mut processed = Vec::with_capacity((frames - 1) * 16);
    let incoming = probe.pcm.make_contiguous();
    assert!(incoming.len() >= pcm.len() * 2);
    {
        let mut observe = fade.observed(|a, b| {
            for x in [a[0], a[1], b[0], b[1]] {
                processed.extend_from_slice(&x.to_le_bytes());
            }
        });
        for (frame, expected) in incoming
            .as_chunks::<FRAME>()
            .0
            .iter()
            .zip(pcm.as_chunks::<2>().0)
        {
            let &[a, b, c, d] = frame;
            let actual = observe([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]);
            assert_eq!(actual, *expected);
        }
    }
    assert!(fade.done());
    assert_eq!(processed.len(), (frames - 1) * 16);
    fs::File::create_new(dir.join("stems.f32"))
        .unwrap()
        .write_all(&processed)
        .unwrap();
}
