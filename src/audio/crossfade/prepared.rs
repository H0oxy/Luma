//! A queue-local mix keeps the decision and the graph, never a decoder.
//! Verify PCM again because a stream, seek or standby can decode differently.
use super::{FRAME, Plan, RATE, TransitionGraph};
use crate::media::CacheFile;
use std::{
    hash::{DefaultHasher, Hasher},
    sync::{Arc, Weak},
};

// Decoder provenance, not just the current cache lookup for a URL. Weak
// references keep a prepared graph from extending a file's cache lifetime.
#[derive(Clone)]
pub(crate) struct PairInputs {
    pub(crate) files: [Weak<CacheFile>; 2],
    pub(crate) gains: [f64; 2],
}

impl PairInputs {
    pub(crate) fn new(files: [&Arc<CacheFile>; 2], gains: [f64; 2]) -> Self {
        Self {
            files: files.map(Arc::downgrade),
            gains,
        }
    }

    pub(crate) fn same(&self, actual: &Self) -> bool {
        self.gains == actual.gains
            && self
                .files
                .iter()
                .zip(&actual.files)
                .all(|(a, b)| a.ptr_eq(b))
    }
}

pub(crate) struct PreparedPair {
    pub(crate) plan: Plan,
    pub(crate) revision: u64,
    pub(crate) inputs: Option<PairInputs>,
    ends: [u64; 2],
    anchors: [Vec<Anchor>; 2],
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    hash.finish()
}

// Independent seek/resampler starts can differ by a few decoded samples.
// Keep a small, gain-sensitive waveform witness, never the full source PCM.
const SHIFT: usize = RATE / 250; // 4 ms, below the beat alignment tolerance
const BOX: usize = 8;
const POINTS: usize = 96;
const WINDOW: usize = BOX * POINTS;
const ANCHORS: usize = 16;

struct Anchor {
    at: usize,
    points: Vec<[i16; 2]>,
    energy: f64,
    informative: bool,
}

fn averaged(frame: &[[u8; FRAME]]) -> [i16; 2] {
    let mut total = [0i32; 2];
    for &[a, b, c, d] in frame {
        total[0] += i32::from(i16::from_le_bytes([a, b]));
        total[1] += i32::from(i16::from_le_bytes([c, d]));
    }
    total.map(|v| (v / BOX as i32) as i16)
}

fn anchors(bytes: &[u8]) -> Vec<Anchor> {
    let pcm = bytes.as_chunks::<FRAME>().0;
    let Some(span) = pcm.len().checked_sub(WINDOW + 2 * SHIFT + 4) else {
        return Vec::new();
    };
    (0..ANCHORS)
        .map(|i| {
            let at = SHIFT + 2 + i * span / (ANCHORS - 1);
            let points: Vec<_> = pcm[at..at + WINDOW]
                .as_chunks::<BOX>()
                .0
                .iter()
                .map(|x| averaged(x))
                .collect();
            let energy = points
                .iter()
                .flat_map(|p| p.iter())
                .map(|&v| f64::from(v).powi(2))
                .sum::<f64>();
            let movement = points
                .windows(2)
                .flat_map(|p| {
                    (0..2).map(move |ch| (f64::from(p[1][ch]) - f64::from(p[0][ch])).powi(2))
                })
                .sum::<f64>();
            let informative =
                energy > (2 * POINTS) as f64 * 100. * 100. && movement > 0.0004 * energy;
            Anchor {
                at,
                points,
                energy,
                informative,
            }
        })
        .collect()
}

// Require waveform agreement and almost the same level. A common shift is
// searched only once, then every distributed anchor must agree near it.
fn error(anchor: &Anchor, pcm: &[[u8; FRAME]], shift: isize) -> Option<(f64, f64)> {
    let start = anchor.at.checked_add_signed(shift)?;
    let samples = pcm.get(start..start + WINDOW)?;
    let mut delta = 0.;
    let mut energy = 0.;
    for (&a, b) in anchor
        .points
        .iter()
        .zip(samples.as_chunks::<BOX>().0.iter().map(|x| averaged(x)))
    {
        for (x, y) in a.into_iter().zip(b) {
            let y = f64::from(y);
            delta += (f64::from(x) - y).powi(2);
            energy += y * y;
        }
    }
    Some((delta / (anchor.energy + energy).max(1.), energy))
}

fn equivalent(anchors: &[Anchor], bytes: &[u8]) -> bool {
    let pcm = bytes.as_chunks::<FRAME>().0;
    if anchors.iter().filter(|a| a.informative).count() < 3 {
        return false;
    }
    let strongest = anchors
        .iter()
        .filter(|a| a.informative)
        .max_by(|a, b| a.energy.total_cmp(&b.energy))
        .unwrap();
    let Some((shift, best)) = (-(SHIFT as isize)..=SHIFT as isize)
        .filter_map(|s| error(strongest, pcm, s).map(|(v, _)| (s, v)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return false;
    };
    if best > 0.003 {
        return false;
    }
    let mut total_error = 0.;
    let mut measured = 0;
    for anchor in anchors {
        let quiet_floor = (2 * POINTS) as f64 * 100. * 100.;
        let best = (-2..=2)
            .filter_map(|offset| error(anchor, pcm, shift + offset))
            .filter(|&(_, power)| {
                if anchor.energy > quiet_floor {
                    (0.90..=1.10).contains(&(power / anchor.energy))
                } else {
                    power <= anchor.energy.max(quiet_floor) * 1.25
                }
            })
            .map(|(delta, _)| delta)
            .min_by(f64::total_cmp);
        let Some(delta) = best else { return false };
        if anchor.energy > quiet_floor {
            // A fractional resampler delay can disproportionately affect a
            // sharp transient. Require both a tight local and mean bound.
            if delta > 0.006 {
                return false;
            }
            total_error += delta;
            measured += 1;
        }
    }
    measured >= 3 && total_error <= measured as f64 * 0.003
}

impl PreparedPair {
    pub(crate) fn new(plan: Plan, tail: &[u8], head: &[u8]) -> Option<Self> {
        let sections = Self::sections(&plan, tail, head)?;
        let ends = sections.map(fingerprint);
        let anchors = sections.map(anchors);
        let revision = TransitionGraph::next_revision();
        Some(Self {
            plan,
            revision,
            inputs: None,
            ends,
            anchors,
        })
    }

    pub(crate) fn with_inputs(mut self, inputs: Option<PairInputs>) -> Self {
        self.inputs = inputs;
        self
    }

    fn sections<'a>(plan: &Plan, tail: &'a [u8], head: &'a [u8]) -> Option<[&'a [u8]; 2]> {
        // Include the complete discarded sections and gain recovery.
        let at = tail.len().checked_sub((plan.target() + RATE / 2) * FRAME)?;
        let end = (plan.leading + plan.frames + plan.recovery) * FRAME;
        Some([&tail[at..], head.get(..end)?])
    }

    fn check(plan: &Plan, tail: &[u8], head: &[u8]) -> Option<[u64; 2]> {
        Some(Self::sections(plan, tail, head)?.map(fingerprint))
    }

    // A display-only projection of the existing plan. No PCM clone or DSP.
    pub(crate) fn display_exit(
        &self,
        duration: f64,
        segment: f64,
        incoming: f64,
    ) -> Option<(f64, f64, f64)> {
        let p = &self.plan;
        let join = p.info["join"].as_f64()?;
        let (target, cut) = p.exit_window();
        let end = join + target as f64 / RATE as f64;
        // The one-third music budget belongs to the original recording,
        // not to the playback position. A seek before the saved join
        // merely removes already played context. Keep the same half
        // second of PCM used by the fingerprint check at playback.
        let length = (duration * RATE as f64).round() as usize;
        let max = (duration.min(incoming) / 3. * RATE as f64) as usize;
        if !duration.is_finite()
            || !segment.is_finite()
            || !incoming.is_finite()
            || duration <= 0.
            || segment <= 0.
            || incoming <= 0.
            || (end - duration).abs() > 0.5
            || target + RATE / 2 > (segment * RATE as f64).round() as usize
            || p.frames.max(p.source_frames()) > max
            || p.source_frames() > length.saturating_sub(cut) / 3
        {
            return None;
        }
        Some((join, end, cut as f64 / RATE as f64))
    }

    // When seeking, revalidate the original budget and the actual
    // ending, rather than recalculating the overlap from a shorter segment.
    pub(crate) fn reuse_after_seek(
        &self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
        incoming: f64,
        actual: Option<&PairInputs>,
    ) -> Option<Plan> {
        let allow_approximate = self
            .inputs
            .as_ref()
            .zip(actual)
            .is_some_and(|(saved, actual)| saved.same(actual));
        self.reuse_with_tolerance(tail, head, duration, incoming, allow_approximate)
    }

    fn reuse_with_tolerance(
        &self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
        incoming: f64,
        allow_approximate: bool,
    ) -> Option<Plan> {
        self.display_exit(
            duration,
            tail.len() as f64 / (FRAME * RATE) as f64,
            incoming,
        )?;
        let sections = Self::sections(&self.plan, tail, head)?;
        let exact: [bool; 2] = std::array::from_fn(|i| fingerprint(sections[i]) == self.ends[i]);
        if exact == [true; 2] {
            return Some(self.plan.clone());
        }
        // Sparse anchors are a decoder-drift check, never proof that two
        // different recordings are identical. Require the exact decoder
        // file identities and gains before allowing any hash mismatch.
        if !allow_approximate
            || !(0..2).all(|i| exact[i] || equivalent(&self.anchors[i], sections[i]))
        {
            return None;
        }
        // A loop also contains copied beats. Stretch alone cannot recreate it.
        if !exact[0] && self.plan.info.get("loop_beats").is_some() {
            return None;
        }
        let mut plan = self.plan.clone();
        if !exact[0]
            && let Some((source, pcm)) = &mut plan.retimed
        {
            // Never play saved PCM from a slightly shifted decoder. Apply
            // the already chosen source/target ratio to these actual frames.
            let end = tail.len().checked_sub(plan.trailing * FRAME)?;
            let start = end.checked_sub(*source * FRAME)?;
            *pcm = super::stretch::stretch(tail[start..end].as_chunks::<FRAME>().0, plan.frames);
        }
        Some(plan)
    }

    pub(crate) fn required_head_seconds(&self) -> f64 {
        (self.plan.leading + self.plan.frames + self.plan.recovery) as f64 / RATE as f64
    }

    pub(crate) fn for_click(
        &self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
        incoming: f64,
    ) -> Option<Plan> {
        let join = self.plan.info["join"].as_f64()?;
        let length = (duration * RATE as f64).round() as usize;
        if ((duration - join) * RATE as f64).round() as usize != self.plan.target() {
            return None;
        }
        let max = (duration.min(incoming) / 3. * RATE as f64) as usize;
        self.reuse(tail, head, max, length)
    }

    pub(crate) fn reuse(
        &self,
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
    ) -> Option<Plan> {
        let p = &self.plan;
        if p.frames.max(p.source_frames()) > max
            || p.source_frames() > length.saturating_sub(p.trailing) / 3
            || self.ends != Self::check(p, tail, head)?
        {
            return None;
        }
        Some(p.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_seek_before_the_saved_exit_keeps_the_original_long_outro() {
        let mut plan = Plan::plain((5.3 * RATE as f64).round() as usize).unwrap();
        plan.trailing = (14.9 * RATE as f64).round() as usize;
        let duration = 198.;
        let join = duration - plan.target() as f64 / RATE as f64;
        plan.info["join"] = join.into();
        let tail = vec![1; 29 * RATE * FRAME];
        let head = vec![2; 12 * RATE * FRAME];
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();
        assert_eq!(ready.display_exit(duration, 25., 180.).unwrap().0, join);
        assert!(ready.display_exit(duration, 20., 180.).is_none());
        assert!(ready.display_exit(duration + 2., 25., 180.).is_none());
        assert!(ready.display_exit(duration, 25., 10.).is_none());
        // The exact same ending after the seek is still available.
        let tail = &tail[4 * RATE * FRAME..];
        assert!(
            ready
                .reuse_after_seek(tail, &head, duration, 180., None)
                .is_some()
        );
        assert!(
            ready
                .reuse_after_seek(&tail[5 * RATE * FRAME..], &head, duration, 180., None)
                .is_none()
        );
        let mut changed = tail.to_vec();
        let n = changed.len() - 1;
        changed[n] ^= 1;
        assert!(
            ready
                .reuse_after_seek(&changed, &head, duration, 180., None)
                .is_none()
        );
    }

    #[test]
    fn seek_preserves_a_loop_only_with_the_original_outgoing_audio() {
        let mut tail: Vec<u8> = (0..2 * RATE)
            .flat_map(|i| (i as i16).wrapping_mul(67).to_le_bytes().repeat(2))
            .collect();
        let mut head = tail.clone();
        let mut plan = Plan::plain(RATE).unwrap();
        plan.info["join"] = 5.into();
        plan.info["loop_beats"] = 1.into();
        let beat = &tail[RATE * FRAME..3 * RATE * FRAME / 2];
        plan.retimed = Some((RATE, beat.repeat(2).into()));
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();

        head[0] ^= 1;
        let same = ready
            .reuse_with_tolerance(&tail, &head, 6., 6., true)
            .unwrap();
        assert_eq!(same.retimed, ready.plan.retimed);

        tail[RATE * FRAME] ^= 1;
        assert!(
            ready
                .reuse_with_tolerance(&tail, &head, 6., 6., true)
                .is_none()
        );
    }

    #[test]
    fn decoder_seek_delay_keeps_the_same_plan_but_different_audio_does_not() {
        let wave = |seed: u32, length: usize| {
            let mut rng = seed;
            let mut low = [0i32; 2];
            let mut out = Vec::with_capacity(length * FRAME);
            for _ in 0..length {
                for v in &mut low {
                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    *v = (*v * 3 + (rng >> 16) as i16 as i32) / 4;
                    out.extend((*v as i16).to_le_bytes());
                }
            }
            out
        };
        let duration = 198.;
        let mut plan = Plan::plain((11.7 * RATE as f64) as usize).unwrap();
        plan.trailing = (1.4 * RATE as f64) as usize;
        plan.info["join"] = (duration - plan.target() as f64 / RATE as f64).into();
        let tail = wave(17, 29 * RATE);
        let head = wave(61, 21 * RATE);
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();
        let shifted = |bytes: &[u8], n: usize| {
            let mut v = vec![0; n * FRAME];
            v.extend_from_slice(&bytes[..bytes.len() - n * FRAME]);
            v
        };
        let after = shifted(&tail[4 * RATE * FRAME..], 23);
        let incoming = shifted(&head, 13);
        assert!(
            ready
                .reuse(&after, &incoming, 18 * RATE, 198 * RATE)
                .is_none()
        );
        let reused = ready
            .reuse_with_tolerance(&after, &incoming, duration, 180., true)
            .expect("same recording and tiny decoder phase offset");
        assert_eq!(reused.frames, ready.plan.frames);
        assert_eq!(reused.curve, ready.plan.curve);
        // No decoder provenance, no shifted reuse, even if the anchors agree.
        assert!(
            ready
                .reuse_after_seek(&after, &incoming, duration, 180., None)
                .is_none()
        );
        // Model a replacement recording that changes a section between two
        // sparse anchors. The tolerant comparison cannot detect this edit
        // on its own and must never be attempted with unverified inputs.
        let mut changed_between = tail[4 * RATE * FRAME..].to_vec();
        let base = changed_between.len() - (ready.plan.target() + RATE / 2) * FRAME;
        let left = ready.anchors[0][0].at + WINDOW + SHIFT + 2;
        let right = ready.anchors[0][1].at - SHIFT - 2;
        assert!(right - left > RATE / 4);
        changed_between[base + left * FRAME..base + right * FRAME].fill(0);
        assert!(
            ready
                .reuse_with_tolerance(&changed_between, &head, duration, 180., true)
                .is_some()
        );
        assert!(
            ready
                .reuse_after_seek(&changed_between, &head, duration, 180., None)
                .is_none()
        );
        let wrong = wave(84, 25 * RATE);
        assert!(
            ready
                .reuse_with_tolerance(&wrong, &incoming, duration, 180., true)
                .is_none()
        );
        let too_late = shifted(&tail[4 * RATE * FRAME..], SHIFT + 20);
        assert!(
            ready
                .reuse_with_tolerance(&too_late, &head, duration, 180., true)
                .is_none()
        );
        let loud: Vec<_> = after
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&v| ((i16::from_le_bytes(v) as f32 * 0.7) as i16).to_le_bytes())
            .collect();
        assert!(
            ready
                .reuse_with_tolerance(&loud, &head, duration, 180., true)
                .is_none()
        );
    }

    // Optional real-decoder regression on the owner's existing MP3 library.
    // No source writes, playback, network or audio output.
    #[test]
    #[ignore = "Set LUMA_SEEK_LIBRARY and LUMA_SEEK_PAIRS to local numbered MP3 files"]
    fn local_decoder_seek_keeps_prepared_exit() {
        use std::{path::Path, process::Command, time::Instant};
        fn hidden(name: &str) -> Command {
            let mut cmd = Command::new(name);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            cmd
        }
        let dir = std::env::var_os("LUMA_SEEK_LIBRARY").unwrap();
        let pairs = std::env::var("LUMA_SEEK_PAIRS").unwrap();
        let files = std::fs::read_dir(dir)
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
        let pcm = |p: &Path, seek: f64, len: f64| {
            let out = hidden("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-filter_threads",
                    "1",
                    "-threads",
                    "1",
                    "-protocol_whitelist",
                    "file",
                    "-ss",
                    &format!("{seek:.6}"),
                    "-i",
                ])
                .arg(p)
                .args([
                    "-t",
                    &len.to_string(),
                    "-vn",
                    "-af",
                    "volume=-3.00dB",
                    "-f",
                    "s16le",
                    "-ac",
                    "2",
                    "-ar",
                    "44100",
                    "pipe:1",
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}: {}",
                p.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            out.stdout
        };
        for pair in pairs.split(',') {
            let (x, y) = pair.split_once('-').unwrap();
            let (a, b) = (find(x), find(y));
            let (da, db) = (dur(a), dur(b));
            let start = (da - 46.).max(0.);
            let tail = pcm(a, start, 48.);
            let head = pcm(b, 0., 41.);
            let duration = start + tail.len() as f64 / (FRAME * RATE) as f64;
            let hints = super::super::CueHints {
                incoming_seconds: db,
                ..Default::default()
            };
            let plan =
                super::super::render_preview(&tail, &head, duration, hints, [None, None]).unwrap();
            let plan = if std::env::var_os("LUMA_CUE_SCAN").is_some() {
                let started = Instant::now();
                let index = super::super::CueIndex::new(&head);
                let indexed = started.elapsed();
                let selected = super::super::render_preview_with_cues(
                    &tail,
                    &head,
                    duration,
                    super::super::CueHints {
                        deep_entry: true,
                        ..hints
                    },
                    [None, None],
                    index.as_ref(),
                )
                .unwrap();
                println!(
                    "{pair}: cue index {}, index {:?}, old entry {:.2}, new entry {:.2}, cue {}, total {:?}",
                    index.is_some(),
                    indexed,
                    plan.offset(),
                    selected.offset(),
                    selected.info["cue_at"],
                    started.elapsed()
                );
                assert!(selected.trailing <= plan.trailing || selected.info["cue_at"].is_null());
                if !selected.info["cue_at"].is_null() {
                    let at = selected.info["cue_at"].as_f64().unwrap();
                    assert!(
                        at >= selected.offset()
                            && at <= selected.offset() + selected.frames as f64 / RATE as f64
                    );
                }
                selected
            } else {
                plan
            };
            let target = plan.target() as f64 / RATE as f64;
            let pair_saved = PreparedPair::new(plan, &tail, &head).unwrap();
            // The user seeks very near the end but still before the join.
            let seek = (duration - (target + 2.).max(25.) + 0.013).max(start + 0.1);
            let after = pcm(a, seek, 48.);
            let actual_duration = seek + after.len() as f64 / (FRAME * RATE) as f64;
            let timer = Instant::now();
            let actual = pair_saved.reuse_with_tolerance(&after, &head, actual_duration, db, true);
            println!(
                "{pair}: seek {:.2}, target {:.2}, duration {:.4}->{:.4}, reused {}, compare {:?}",
                seek,
                target,
                duration,
                actual_duration,
                actual.is_some(),
                timer.elapsed()
            );
            let actual = actual.expect("same cached recording, still ahead of join");
            assert_eq!(actual.frames, pair_saved.plan.frames);
            assert_eq!(actual.curve, pair_saved.plan.curve);
            assert_eq!(actual.trailing, pair_saved.plan.trailing);
        }
    }

    #[test]
    fn shorter_budget_seek_stall_or_changed_samples_reject_the_plan() {
        let mut plan = Plan::plain(RATE).unwrap();
        plan.leading = RATE / 2;
        plan.trailing = RATE;
        plan.recovery = RATE / 4;
        let mut tail = vec![1; 4 * FRAME * RATE];
        let mut head = vec![3; 3 * FRAME * RATE];
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();
        let valid = |a: &[u8], b: &[u8]| ready.reuse(a, b, RATE, 5 * RATE).is_some();
        assert!(valid(&tail[FRAME * RATE..], &head));
        assert!(ready.reuse(&tail, &head, RATE - 1, 5 * RATE).is_none());
        assert!(ready.reuse(&tail, &head, RATE, 3 * RATE).is_none());
        assert!(!valid(&tail[FRAME * RATE * 2..], &head));
        assert!(!valid(&tail, &head[..FRAME * RATE * 3 / 2]));
        head[0] ^= 1;
        assert!(!valid(&tail, &head));
        head[0] ^= 1;
        tail[3 * FRAME * RATE] ^= 1;
        assert!(!valid(&tail, &head));
    }
}
