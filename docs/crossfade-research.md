# Offline tests for adaptive transitions

The experiments live under `#[cfg(test)]` in the local pair renderer and the strategy tests. They do not register a player setting, alter queue planning, run a model in the player or write a cache. The existing playback plan remains the fallback. See [measurements](crossfade-research-results.md) and [listening model checks](crossfade-research-models.md).

## Reproduce one pair

Use only authorized local audio. Create an empty directory under `target` with `outgoing.s16` and `incoming.s16`. These are normalized signed little-endian 16-bit stereo PCM, 44,100 Hz. The study used the last and first 48 s respectively, shortened only for a shorter file. A single measured gain per recording set a target of -14 LUFS and capped the source at -1 dBTP. Previously prepared edges retained their original gains. An optional `cues.json` supplies original durations in seconds as `dur_a` and `dur_b` and previously measured `intro` and `outro`. Keep untrimmed samples in the files. Reference mixes and protected requests are outside this test.

Use the project's hidden test launcher on Windows, one compiler job and one test thread. Set the following variables in that process alone. Start each run with a fresh directory. An existing `auditions` directory stops the run before overwriting results.

```powershell
$env:LUMA_PAIR_DIR = (Resolve-Path 'target/one-pair').Path
$env:LUMA_PAIR_DEEP = '1'
$env:LUMA_PAIR_AUDITION = 'base,release,linger,eq_carry'
cargo test --locked --offline --release --jobs 1 --bin luma render_local_pair -- --ignored --test-threads=1
```

Leave `LUMA_BASS_RELAY` unset. Omitting `LUMA_PAIR_AUDITION` retains the existing single-output test. Use an unmodified build in a separate input directory to check the baseline PCM independently. For the study this was the test executable built from `b9f7d14`.

The comma-separated probes share one measured base plan. An ineligible probe produces `skip.json`. A successful probe produces the following files in `auditions/<probe>/`.

| File | Meaning |
| --- | --- |
| `mix.json` | Full-track join in seconds, local source and render frame offsets, analysis and candidate timings, envelope and preview |
| `mix.s16` | Original outgoing prefix, real callback output, remaining incoming source |
| `stems.f32` | Four little-endian floats per frame, old left/right then new left/right, immediately before the shared limiter, in 16-bit sample units |
| `retimed.s16` | Aligned outgoing source, only when the baseline used time stretching |

The stem count is `output_frames - 1`. The last overlap sample belongs to the new recording, followed by any gain recovery. The observer repeats transfer from a cloned plan, compares every sample to the normal callback and verifies the stem count. The callback also renders up to two seconds of the dry continuation for direct comparison with the source file.

## Candidate families

These names address controlled experiments. None is a user mode.

| Probe | Variable under test |
| --- | --- |
| `base` | Unchanged automatic decision |
| `placement`, `opening` | Timing with existing normalized automation, or earlier opening at existing positions |
| `release`, `pickup`, `support` | Finish the foreground before the new attack, allow one quiet bar under the ending, or temporarily lift a sustained quiet entrance |
| `after_beat`, `after_two` | Next one or two confirmed pulses, with a bounded delay |
| `linger` | Carry a quiet resonance through a short recorded rest until the next attack |
| `pulse`, `pulse_swap` | Align a measured return in the low band, then separately test a short bass exchange |
| `preroll`, `late_pickup` | Recover a quiet lead-in and separately respect one isolated late accent |
| `tail_support`, `tail_swap` | Carry a declining ending under that pickup, with or without a bass exchange |
| `tail_body`, `tail_body_swap` | Apply the same faders and bass decisions, compensating the outgoing high band for the added gain |
| `upbeat`, `upbeat_support` | Place a verified half-beat pickup before the stronger incoming pulse train |
| `eq_shift`, `eq_shift_open`, `eq_open` | Warp local relative bass gains by 70–160 ms or remove the sweep as a separate variable |
| `eq_focus`, `eq_carry`, `eq_steep`, `eq_steep_open` | Move the exchange to a measured arrival, protect earlier bass notes, change the crossover circuit or remove the sweep |
| `eq_tight` | Apply the additional bass exchange gradually from 70 to 10 ms before the measured attack, leaving preceding notes under the existing automation |
| `eq_swap`, `eq_at`, `eq_early`, `eq_mirror`, `eq_short`, `eq_three` | Isolate nominal vs measured bass timing, mirrored or three-band EQ under fixed volume |
| `eq_hp`, `eq_lp`, `eq_early_hp`, `eq_early_lp` | Incoming cutoff sweep over the first half, outgoing over the second |
| `flat_swap`, `flat_hp`, `flat_lp`, `flat_three`, `flat_mirror`, `flat_late` | Near-flat gain through the overlap, 150 ms edge ramps, alternate EQ and filter geometry |
| `split_hp`, `side_in`, `side_out`, `s_curve` | Two half-volume ramps, one-sided diagonals or smooth volume under a short bass exchange |

The last two families deliberately change volume. Compare filters within one family before comparing different faders. The geometries were suggested partly by visual observations of an external mix editor. UI lines give no evidence of its actual processing, timing precision or perceived quality.

## Repeat the decision from raw captures

The optional [single-pair auditor](../tests/crossfade_audit/audit.py) was checked with Python 3.12.15, NumPy 2.2.6 and SciPy 1.15.3. Use a separate analysis environment. These are test tools with no installation or runtime step in the player. The command accepts one pair at a time, reads local files only and never launches a decoder, player, network request or model.

To reproduce the R14 trial use the complete list from `--variants` in place of the shorter example above. Each probe must have either a render or an explicit skip record. Supply the reference file from a separate run of the original renderer with the same input bytes, cues and deep flag. Use the same compiler, build profile and normalization.

```powershell
$env:LUMA_PAIR_DIR = (Resolve-Path 'target/one-pair').Path
$env:LUMA_PAIR_DEEP = '1'
$env:LUMA_PAIR_AUDITION = python -B tests/crossfade_audit/audit.py --variants
cargo test --locked --offline --release --jobs 1 --bin luma render_local_pair -- --ignored --test-threads=1
python -B tests/crossfade_audit/audit.py target/one-pair --baseline target/original/mix.s16 --output target/report.json
python -B tests/crossfade_audit/audit.py target/one-pair --baseline target/original/mix.s16 --verify target/report.json
python -B -m unittest discover -s tests/crossfade_audit -v
```

The report contains the chosen name, output digest, reasons for each refusal, dry landmarks, pulse lists, two-source activity, limiting, spectral changes, clock-independent input hashes and the EQ comparison if one was possible. The `steps` arrays are ordered mix, dry outgoing, dry incoming, aligned unity sum. Movement uses unnormalized callback levels. Matching excerpt loudness before listening is a separate step.

Keep the first audit separately. Verification checks the very same capture, including each plan file and both pre-limiter sides. A rerender has different timing fields and needs a new audit. Checking only the sum would miss changes of equal magnitude and opposite sign in the individual sides. A first capture still depends on the integrity of the renderer and the independently supplied reference.

The R14 selector was frozen before the control runs. This portable implementation was written afterwards and compared against saved captures. It uses no title, path-specific branch, manually chosen window or model output. Incomplete evidence must not authorize a new timing. A damaged or missing capture stops the audit.

## Later EQ check on one pair

The separate R16 comparison takes `base,eq_carry,eq_tight`. In a fresh directory, repeat the same hidden renderer command with the probe list from `audit.py --compare-eq --variants`. Supply `--compare-eq` on both audit and verification. It checks the reference audio, shared clocks, confirmed attack, faders, filter choice and upper bands. The comparison deliberately leaves `choice` and `output` null. Neither it nor a successful guard check changes the R14 selection.

The `low_mix_delta` keys are signed widths in milliseconds relative to the measured arrival. Negative keys cover the period ending at the arrival. Positive keys start at it. Values are changes in combined low-band energy in dB relative to A on the same samples. The test records the actual relative crossover separately from the nominal center of the underlying early curve.

## Full entrance controls

The separate R17 comparison uses `audit.py --compare-intro --variants` and the same flag for both audit and verification. Render a fresh directory with `base,intro_only,short_only,short_intro`. A is the original plan. The second keeps its entire automation and restores the incoming source to frame zero. The last two use a single shorter release, starting at the previous offset and zero respectively. The controls separate restoring an offset from changing the release geometry and faders. The latter two variables change together.

Require at least one second of skipped material, 50 active 10 ms blocks over -42 dBFS, an eligible unmatched pair, a resolved ending and a recoverable onset. Exclude an attack in the first 20 ms or too close to the old skip position. Use no additional level lift. Reject any changed outgoing stem or different automation within each offset contrast. Check both the first note and late accents with the R14 signal vetoes. Record discarded durations above -42, -36 and -30 dBFS on 100 ms stereo blocks, including the actual length of the last block. These durations do not identify a source or prove its musical importance.

The initial inspection missed a note preceding the later join by 3.04 s. The entry comparison now reads up to six seconds of the outgoing source before the join. R14 and R16 still read three. Results are descriptive and have no automatic winner.

## Longer endings with full introductions

Use `audit.py --compare-tail --variants` and add `--compare-tail` to audit and verification commands. This independent R18 comparison keeps `base` and `short_intro` from R17. It tests a longer ending only when a continuous decaying source still has material above -36 dBFS near the old endpoint. Reject a return after silence or renewed foreground activity. Each 100 ms window uses its starting index for checking continuity and its center as a source landmark. Allow up to 800 ms after the last such center, subject to the original duration budget.

- `hold_tail` retains unity until that marker and then fades.
- `power_tail` uses the existing smoothstep in power from the first detected release to the same endpoint. Its incoming stereo stem must match the hold exactly. Neither changes the new offset, first fader opening or fade duration between them.
- `after_echo` is separate. Detect at least two groups of renewed high-frequency activity and test a later entry so the first attack comes 140 ms after the last rise. Keep the same source ending.

A trial cannot restore music by moving the skip farther forward. The analyzer checks the two clocks, unmodified incoming stem and original R14 vetoes. A measured pass does not replace the ordinary automatic decision.

## Eligibility and source clocks

A timing alternative cannot increase either skipped source boundary. Effects, explicit edge protection, loop cues, annotated vocal entries and stored references are excluded. Timing changes also decline a stretched outgoing source. For fixed-clock probes the stretched PCM is saved for source-aligned checks. A later active return can only be restored with the entire available tail after an existing rhythmic exit.

The generator measures 10 ms stereo power blocks. A foreground release needs the last sustained 80 ms event above the six-second shoulder reference minus 7.5 dB. It checks the remaining tail for any renewed sustained energy. A 50 ms entrance detector refines the first attack from the local rise, retaining pre-roll where possible. A previously matched grid remains the timing origin. A double-rate subdivision requires four cycles, phase concentration above 0.45 and an advantage over the original period of more than 0.15. A separate pickup test requires a second attack and at least five recurring low rises with a two-cycle lead over the competing phase.

A late short accent is measured with first-difference energy, a proxy for high-frequency activity. A second distinct return disqualifies this special treatment. Restoring the quiet lead-in changes the frame at which mixing starts, so the audible onset is always computed as

```text
join_frames + (first_attack_frame - lead_frames)
```

All offsets are in stereo frames. The source of a late accent may be percussion, breath or a consonant. There is no source separation or lyric classifier.

## Offline decision checks

The separate local evaluator uses NumPy and SciPy on one CPU thread after rendering. Its input measurements and decisions are retained with the report. It is not called by the player. The reported timings distinguish generation from offline signal analysis.

1. Reconstruct the common stereo limiter in single precision for both processed sources. Require agreement with rounded callback samples to within 0.501 units. Check hashes, clocks, output length and the dry suffix.
2. Measure the stereo mix and aligned sources in 10 ms steps. The low probe uses a 25 Hz high pass and two 130 Hz low passes. Other probes cover 200–2,500 Hz and above 2,500 Hz. K-weighted adjacent 400 ms and one-second differences are local energy movements. Integrated excerpt loudness is measured separately.
3. Locate source-only foreground, softer tail and first entrance windows. Include renewed high-frequency activity after a long release. Early low-level high-band pickups have their own protection. Development listening marks and model responses are reserved for reporting.
4. Only consider replacing the timing when both edges are impaired. A must lose at least 4.5 dB at the ending and 9 dB at the arrival, or trim at least a quarter of the respective window. Keep each restored foreground and entrance within 0.75 dB of source level on the low side and preserve at least 95% of the marked interval. Require the first 1.15 s of incoming midrange to dominate by 3 dB. Recheck masking at 40 ms onsets before supporting the old tail.
5. Reject increased limiting beyond the guard, extra close low attacks, prolonged dual bass, phase cancellation, excessive center activity, unsupported level lifts and added abrupt movement. A confirmed pause and reentry may justify a large downward 400 ms step if the same rest is present in the new recording.
6. Among survivors prioritize fewer close attacks, less added movement, then smaller one-second and 400 ms changes. An EQ-only alternative needs a verified arrival, stronger incoming and weaker outgoing bass, no loss of neighboring notes and identical clocks, faders and upper-band automation. Default to A on missing evidence.

The absolute duration of two simultaneous centered bands naturally favors a shorter mix. A separate audit uses four seconds around the same outgoing and incoming events, including music outside the overlap. It compares 50, 100, 400 and 1,000 ms movement against the sum of aligned dry source powers. Report the duration below the stronger source as well as added movement. Phase, spectral change and close rises remain diagnostics. Two low rises 40–160 ms apart need not be two kick drums.

For blind excerpts choose the same first outgoing frame and the same final incoming frame. The dry shoulders are checked before gain matching. Moving a join changes the clip duration. The manual D reference necessarily uses different recording clocks, so listeners get matched durations around the exchange instead.

## Recheck two finished excerpts

The [WAV check](../tests/crossfade_audit/excerpts.py) accepts two local stereo 44.1 kHz 16-bit PCM files. Use the same Python environment as the capture audit. It needs no player, model, original source, network, or audio device. Pass the event time on each file's own clock. In the local report, case 13 compares the early return search with the manual reference.

```powershell
python tests/crossfade_audit/excerpts.py target/Luma-Research/audio/13-X.wav target/Luma-Research/audio/13-Y.wav --at 6.405260771 6.4
python -B -m unittest discover -s tests/crossfade_audit -p test_excerpts.py -v
```

Each result includes the SHA-256 of both PCM channels together, the marker frame, a separate estimate of integrated loudness, and K-weighted channel-mean power on the two seconds immediately before and after the marker. The local measurement has 500 ms of filter pre-roll and uses every sample, including rests. The integrated estimate uses the channel sum, 400 ms windows at 100 ms steps, an absolute gate at −70 LUFS and a relative gate 10 LU below the initial gated value. Below the gate there is no integrated result. The command keeps partially filled final blocks for the PCM digest.

The low-frequency check compares the channel average (L+R)/2 with the average stereo power at 25–130 Hz in consecutive 100 ms blocks. It only counts blocks above −42 dBFS. A channel fold can lose bass already present in the original production. A WAV alone cannot distinguish that from an interaction between songs. The separate source-aware diagnostic in the report uses both original recordings.

This command reports Y minus X. Labels are blind. Use the saved key when computing candidate minus baseline. Use the same incoming event for both clips, even if an earlier entrance was restored. The start of overlap can mark two different musical events.

## Reading saved transition summaries on December 29

The evaluation protocol separates lightweight
summaries from the single queue for rendering, builds, tests and model work.
The local trial read the bass, lead and sweep ledgers plus the edge checks
for 30 development pairs. The four JSON files totalled 174,532 bytes.
Each batch repeated all four summaries 48 times in one prewarmed Python
thread pool. All 384 passes returned the same sorted values. No audio,
models or held-out pairs were opened.

| Threads | Median wall time per batch | Median process CPU time | Median maximum sampled private memory |
| --- | ---: | ---: | ---: |
| 1 | 34.77 ms | 31.25 ms | 12.22 MiB |
| 2 | 33.78 ms | 31.25 ms | 12.27 MiB |

The order was 1, 2, 2, 1, 2, 1, 1, 2. Both configurations shared one
logical CPU and the existing five percent machine limit. Processor time
was quantized in 15.625 ms steps. The wall time difference was about
0.021 ms per four-file pass. Keep the current scheduling. This small
saving does not establish an end-to-end benefit for audio processing.
