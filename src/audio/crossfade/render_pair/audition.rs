//! Test-only pair comparisons. Measure both processed sources before the
//! limiter and verify every output sample against the normal callback.
use super::{Buffers, FRAME, Instant, Pair, Path, Plan, RATE, Write, fs, presence, release, tone};
use release::anchors::early;
use serde_json::json;
use std::collections::BTreeMap;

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
        let clock = Instant::now();
        let exchange = variants
            .split(',')
            .any(tone::exchange::requested)
            .then(|| tone::exchange::Exchange::measure(tone.as_ref()?, base, self.head))
            .flatten();
        let exchange_ms = clock.elapsed().as_secs_f64() * 1000.;
        let sides = variants.split(',').any(|v| v.starts_with("face_"));
        let residual = variants.split(',').any(|v| v == "anchor_residual");
        let mut relief = None::<presence::residual::Relief>;
        let mut why_no_relief = "no_residual_reference";
        let source_ramps = variants.split(',').any(|v| {
            matches!(
                v,
                "anchor_edge"
                    | "anchor_beat"
                    | "anchor_interval"
                    | "anchor_earlier"
                    | "anchor_later"
            )
        });
        let mut fronts = BTreeMap::new();
        let reference_keys = variants
            .split(',')
            .filter(|v| v.starts_with("early_"))
            .map(early::reference)
            .collect::<Vec<_>>();
        let anchors = (sides || variants.split(',').any(|v| v.starts_with("anchor_"))).then(|| {
            let start = Instant::now();
            let search = release::anchors::search(base, self.first, self.head, variants);
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            let report = json!({"elapsed_ms":elapsed, "search":search.report});
            fs::write(root.join("anchors.json"), report.to_string()).unwrap();
            (search, elapsed)
        });
        let shade = variants.split(',').any(|v| v.starts_with("part_"));
        let mut focus = None::<presence::Focus>;
        if shade || sides {
            assert_eq!(variants.split(',').next(), Some("base"));
        }
        for name in variants.split(',') {
            assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
            let output = root.join(name);
            fs::create_dir(&output).unwrap();
            let start = Instant::now();
            let mut opening = json!({});
            let result = match name {
                "base" => Some(base.clone()),
                "anchor_neutral" | "anchor_relief" => relief
                    .as_ref()
                    .and_then(|r| r.trial(name == "anchor_relief")),
                key if key.starts_with("early_") => {
                    let reference = fronts.remove(early::reference(key));
                    match early::trial(reference, self.first, self.head, &mut opening) {
                        Ok(p) => Some(p),
                        Err(why) => {
                            opening["reason"] = why.into();
                            None
                        }
                    }
                }
                key if key.starts_with("face_") => {
                    let (search, elapsed) = anchors.as_ref().unwrap();
                    search
                        .shoulders(base, self.first, self.head, key)
                        .map(|mut p| {
                            p.info["anchor_search_ms"] = (*elapsed).into();
                            p
                        })
                }
                key if key.starts_with("part_") => focus.as_ref().and_then(|f| f.apply(base, key)),
                key if key.starts_with("anchor_") => {
                    let (search, elapsed) = anchors.as_ref().unwrap();
                    search
                        .variant(base, self.first.len() / FRAME, key)
                        .map(|mut p| {
                            p.info["anchor_search_ms"] = (*elapsed).into();
                            p
                        })
                }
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
                key if tone::exchange::requested(key) => exchange
                    .as_ref()
                    .and_then(|point| point.apply(base, key))
                    .map(|mut p| {
                        p.info["exchange_ms"] = exchange_ms.into();
                        p
                    }),
                key if is_tone(key) => tone.as_ref().and_then(|study| study.apply(base, key)),
                _ => panic!("unknown candidate {name}"),
            };
            let Some(mut p) = result
                .filter(|p| p.leading + p.frames + p.recovery + RATE <= self.head.len() / FRAME)
            else {
                let mut why = json!({"candidate":name,"location_ms":location_ms,
                    "tone_ms":tone_ms,"intro_ms":intro_ms,"decision":"ineligible",
                    "decay_ms":decay_ms,"release_detected":landmarks.is_some()});
                if tone::exchange::requested(name) {
                    why["exchange_ms"] = exchange_ms.into();
                    why["confirmed_attack"] = exchange.is_some().into();
                }
                if name.starts_with("early_") {
                    why["early_bass"] = opening;
                }
                if matches!(name, "anchor_neutral" | "anchor_relief") {
                    why["residual"] = why_no_relief.into();
                }
                fs::write(output.join("skip.json"), why.to_string()).unwrap();
                continue;
            };
            assert!(p.leading <= base.leading && p.trailing <= base.trailing);
            if reference_keys.contains(&name) {
                fronts.insert(name, p.clone());
            }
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
            if sides || source_ramps || residual {
                // The UI preview has 101 points. Keep every knot for the
                // independent check of the actual low coefficient.
                fs::write(
                    output.join("knots.json"),
                    serde_json::to_vec(&p.curve).unwrap(),
                )
                .unwrap();
            }
            if let Some((_, stretched)) = &p.retimed {
                let mut file = fs::File::create_new(output.join("retimed.s16")).unwrap();
                let (front, back) = stretched.as_slices();
                file.write_all(front).unwrap();
                file.write_all(back).unwrap();
            }
            let reference = (name == "anchor_residual").then(|| p.clone());
            self.write(&output, p, true);
            if let Some(plan) = reference {
                let stems = fs::read(output.join("stems.f32")).unwrap();
                let started = Instant::now();
                match presence::residual::Relief::measure(plan, &stems) {
                    Ok(r) => {
                        relief = Some(r);
                        why_no_relief = "insufficient_knots";
                    }
                    Err(reason) => why_no_relief = reason,
                }
                let report = json!({"elapsed_ms":started.elapsed().as_secs_f64()*1000.,
                    "eligible":relief.is_some(),"reason":relief.is_none().then_some(why_no_relief)});
                fs::write(root.join("residual.json"), report.to_string()).unwrap();
            }
            if name == "base" && shade {
                let stems = fs::read(output.join("stems.f32")).unwrap();
                let start = Instant::now();
                let measured = presence::Focus::measure(base, &stems);
                let timing = start.elapsed().as_secs_f64() * 1000.;
                let report = json!({"elapsed_ms":timing,"measurement":measured});
                fs::write(root.join("presence.json"), report.to_string()).unwrap();
                focus = measured;
            }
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
    if let Some(sweep) = &mut fade.sweep {
        sweep.meter_opening();
    }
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
    if let Some(report) = fade.sweep.as_ref().and_then(|s| s.opening_report(frames)) {
        fs::write(dir.join("sweep.json"), report.to_string()).unwrap();
    }
    assert_eq!(processed.len(), (frames - 1) * 16);
    fs::File::create_new(dir.join("stems.f32"))
        .unwrap()
        .write_all(&processed)
        .unwrap();
}
