# Adaptive crossfade research results

This is an isolated offline evaluation based on `b9f7d14`. No setting, production selector, playback graph, package or playlist was changed. See the [experiment protocol](crossfade-research.md) and [listening model checks](crossfade-research-models.md).

## Recording split

The original edge library included 20 historical pairs. The random sample used seed 26122607. The structural sample used seed 2026122602. An initial scan found 220 MP3s in the three supplied source folders. It measured the first and last 36 s of eligible recordings. The remaining library was not analyzed.

- Split the recordings first. Reserve random pair slots before ranking. Target close tempo and chroma, a supported 2:1 relation, close tempo with conflicting harmony or foreground, and unrestricted random pairs. Each structural group has five pairs on each side.
- The tempo check used local autocorrelation and grid persistence across half windows. The octave label is uncertain when both candidate pulses have support. Local chroma, Camelot relations, six-second energy and bass differences and centered activity are evidence about the source windows. They cannot establish subjective compatibility or identify a vocalist.
- A title review found 12 original control pairs contaminated by historical titles. Before any control mix was rendered, reselect 15 slots from the original holdout partition to retain disjoint groups. The final normalized artist-title check found zero intersections between 80 control recordings and training or intermediate validation. The 80 recordings in the structured subset have distinct file digests. Alternate edits with different names remain a risk.
- Retain 15 development cases in the final pilot. These include the five previously rated EQ pairs, the first two members per structured development group, one earlier EQ comparison and the manual reference pair. Development results guided iteration.
- Lock the executable, source file hashes, scripts, split, human-marked evaluation windows and development decisions before any holdout rendering. Use the first pair per structured group and the first simple random holdout. These five transitions give a small control sample. The complete control pool stays outside the tuning process.

The clean structured selection digest was `fba12a4418c39992b0d0d611186148f5db35ce8b8ddb80fa2b3dabd5890768c6`. The control freeze at 2026-12-26 03:19:34 UTC had digest `8f4aa7864f0097beae354593a4b301495fa5149d9aa894920c583a60924c22fd`. The optimized test executable was built with Rust 1.99.1 and had digest `1490bb0fa71023715e0f741a2c891fbf9efd63ce294047bacdd7e58dd755a470`.

A second sample was registered at 03:22:51 UTC after inspecting the primary results. Its seed was the first 64 bits of the original freeze digest. Draw one remaining member per stratum, keep the same executable and decision thresholds, report results separately and stop sampling. Registration digest `d551a43aabdb3ef9df38b86dacfb2d2dbfd19a7c8daea6d7270041fe97de3695`.

## Earlier trials

- The manually preferred D for IRIS OUT to DEMON’S SHOT begins at 130.285 s and 15.275 s. Its exchanged bass arrives at 132.190 s and 17.180 s. The unmodified automatic A starts at 141.130 s and 0, with 5.145 s of overlap. An early offline search found a low return at 17.180 s, a bass break at 132.215 s and a 1.908 s pickup starting at 130.287 s and 15.272 s. This requires omitting about 29.34 s of potentially active content. The result demonstrated localization only. Ordinary playback retains A.
- The first search produced six candidates in 35 trials. The skipped material ranged from 16.11 to 29.56 s. Keeping both source boundaries while trying a short handoff did not yield an accepted replacement. A short overlap alone could still place the wrong content together.
- With fixed clocks and volume, 31 of 35 pairs admitted early EQ tests. Four full early mirrors passed the preliminary safeguards. Eleven of 29 local shifts passed and only two improved the bass measure by over 0.10 dB. Forcing a mid and high band relay passed zero of 31. Progressive low-pass sweeps sometimes improved upper-band separation and did little for bass.
- In the sixth experiment, nine changes survived provisional tests on 60 comparisons. Three were bass changes and six were filter changes. Large upper-band losses and apparently improved drops accompanied by actual deficits in the mix motivated a stricter check on the rendered stems.
- In the five earlier listening comparisons, the user found the two sharp5 versions equivalent and rejected both options for fresh15, known7, fresh02 and fresh05. Neither alternative earned a preference on those four. These ratings apply only to those specific early EQ versions. Older preferences for A and occasionally E or I were qualitative background.
- The next trials separated placement, entrance level, sustained support and rhythmic release. Tests of visually suggested volume and filter combinations on sharp5, dev01 and dev16 found no safe general replacement. A 70–160 ms local shift of the relative bass controls alone moved the first 100 ms of incoming bass by at most 0.424 dB in six measured cases. High-pass attenuation in sharp5 still cost about 3.7 dB before the nominal exchange.
- Later revisions added independent checks on the final high accent and the softer pickup. A short onset can disappear underneath an otherwise favorable one-second average. The final selector includes a half-beat test and compares competing 40 ms onsets before allowing a stronger tail.

## R14 signal results

The table counts proposals. Human preferences on the new proposals are unknown. All 25 baseline mixes matched the original executable byte for byte. Of 67 renders including these references, 42 were alternatives. Unchanged outcomes include missing candidates and guard failures.

| Set | Pairs | Renders | Timing proposals | EQ proposals | Kept A |
| --- | ---: | ---: | ---: | ---: | ---: |
| Development | 15 | 52 | 5 | 1 | 9 |
| Primary control | 5 | 7 | 0 | 1 | 4 |
| Secondary control | 5 | 8 | 1 | 0 | 4 |

For the development pairs the two gain columns below come from separate inspection windows in each original recording. For the control they use the automatically located foreground and 150 ms entrance. Gains compare a processed source contribution with its aligned dry signal. Center reports simultaneous centered mid-band activity in seconds. K400 and K1000 are maximum absolute adjacent movements in dB over the overlap and 100 ms margins. They can increase on a legitimate transition.

| Case and proposal | Ending gain | Entry gain | Center seconds | K400 | K1000 |
| --- | ---: | ---: | ---: | ---: | ---: |
| fresh02 release | -20.57 → 0 | -23.82 → 0 | 5.63 → 0.21 | 3.52 → 2.40 | 1.23 → 2.53 |
| fresh15 linger | -6.41 → 0 | -38.84 → 0 | 0.18 → 0 | 3.70 → 15.92 | 2.03 → 6.32 |
| fresh05 support | -8.75 → 0 | -33.97 → +3 | 1.46 → 0.54 | 3.04 → 4.03 | 2.17 → 5.27 |
| dev11 release | -21.98 → 0 | -31.82 → 0 | 3.31 → 0.35 | 3.17 → 6.11 | 2.41 → 4.94 |
| known7 upbeat support | -28.78 → 0 | -50.91 → 0 | 2.89 → 0 | 2.70 → 5.81 | 1.55 → 6.75 |
| hold12 secondary release | -11.84 → 0 | -33.93 → 0 | 5.04 → 0.68 | 3.00 → 4.61 | 2.43 → 1.75 |

### Timing

- In fresh02 the full-track join moved from 79.34 to 89.34 s. The last two measured outgoing attacks and first two incoming attacks were within 0.01 dB of their original 50 ms powers. The nearest old and new transients were just 60 ms apart. Added 400 ms movement at the entrance fell from 1.14 to 0.09 dB. They may blend or sound crowded. The close low-rise count stayed zero.
- In fresh15 the 400 ms change was also present in the combined sources. A quieter resonance reduced the unassisted 17.58 dB movement to 15.92 dB. The dry and rendered entrances had the same 370 ms rest. Added 100 ms movement still rose from 2.46 to 3.28 dB. In fresh05 the lift reduced the simple release's K1000 from 7.72 to 5.27 dB. Fixed-window one-second excess relative to the source powers rose from 0.35 to 1.87 dB versus A.
- dev11 had stronger support for 148 BPM than for the slower 74 BPM local estimate. The phase concentrations were 0.889 and 0.099. The incoming estimate was 147 BPM. This supports a local subdivision on these recordings only.
- In known7 restoring 660 ms of source pre-roll exposed a possible collision. At 137 BPM the incoming low rises supported the shifted phase ten times versus twice on the first attack. The next 219 ms half beat reduced interference at the last high accent from +5.93 dB in the preceding experiment to -26.47 dB. Fixed-window incoming 400 ms excess decreased from 2.41 to 0.55 dB.
- In dev06 a late return risked masking the ending despite less simultaneous bass. In dev02 compensating the upper band for the old tail lift reduced masking by only 0.81 dB and still left +2.50 dB interference. dev07 entered at the first frame. dev01 had a stretched outgoing source. Keep A.
- Secondary hold12 had local half-rate estimates of 89.96 and 88.11 BPM, a 12A/3A key estimate and chroma correlation -0.145. Its join moved from 120.815 to 128.218 s, shortening overlap from 8.262 to 1.549 s. Two distinct outgoing rises lost 12.07 and 14.82 dB in A. The first two incoming rises lost 35.73 and 26.96 dB. All four were restored within 0.01 dB. A 210 ms quiet interval in the incoming recording was preserved to 10 ms resolution. The 100 ms rise at 1.13 s remained large and there were 140 ms more than 4 dB below the stronger source in the short-window inspection. This is a risk for continuity.

### EQ at identical positions and faders

- In sharp5 early bass exchange at a measured 1.95 s arrival reduced old bass by 6.53 dB and raised new bass by 6.02 dB in the first 100 ms. Mixed bass gained 5.41, 3.58 and 3.17 dB over 100, 250 and 400 ms. Similar-level bass decreased from 0.53 to 0.12 s. Close low rises decreased from three to one. The preceding 100 ms lost 5.50 dB. K400 stayed at 4.45 dB.
- Primary hold16 passed narrowly. Old and new contributions changed by -19.51 and +1.001 dB. Mixed bass gained 1.507 dB over 100 ms and lost 2.685 dB in the preceding 100 ms. The combined 200 ms gained 0.736 dB. At the previous outgoing transient, mixed low power lost 3.25 dB over 50 ms. Across the fixed four-second inspection, the duration of a K-weighted deficit exceeding 4 dB on 400 ms windows rose from 280 to 380 ms. The 400 ms low-band deficit while both dry sources were strong was zero for both. K1000 rose from 1.49 to 1.62 dB. The existing long tail trim and weak initial entrance persisted in both versions.
- hold10 doubled possible close attacks from two to four. hold18 and fresh12 added excessive movement. hold06 achieved too little. Other unchanged controls lacked an eligible alternative. No guard was relaxed after seeing a control.

### Additional checks

A separate post-hoc check located stereo magnitude increases over 20 ms using 2,048-sample Hann windows every 10 ms. Look for up to two peaks per source within 2.45 s of the source marker, allowing 80 ms across that marker. Require 140 ms spacing and a rise exceeding the median plus 1.5 median absolute deviations and a 0.002 floor. Measure the same events in the two mixes. Use centered 40 ms K-weighted windows every 10 ms over the first 1.8 s of an entrance. The quiet threshold is 12 dB below the incoming 85th percentile with a -42 dB lower limit. It found 590 ms in the 600 ms defect control and zero in the undamaged clip. This diagnostic is excluded from selection.

### Cost and reproducibility

Median base planning, landmark location and bass detection took 494.8, 4.31 and 0.74 ms on development. Full offline generation, analysis and selection had a 2.06 s median and 5.35 s maximum on prepared development edges. Primary and secondary median wall times were 8.45 and 8.25 s with initial input preparation and reference rendering on uncached cases. The maximum was 10.19 s. These are single-core offline measurements. The player has no dependency on this workflow.

The portable auditor reproduced decisions, rejection reasons, automatic region gains, major metrics and stereo spectral percentiles on seven cases spanning 28 renders. A separate end-to-end command check on fresh05 reproduced the selected PCM digest and reverified the capture. The energy comparison cannot determine listener preference. No full-library run or live playback was used.

## Shorter bass exchange after the control readout

Commit `9aaebc8` retains the tested R14 generator and portable comparison. After closing that readout, five development pairs tested whether a shorter move could protect the preceding note. There was no new control draw or revision of the R14 selections. The case list, earlier decisions and intended intervention were recorded before the additional Rust build. The new optimized test executable had digest `65969342f6f634f6f7e611dc03b377a480960e8226df427f1ddfdaebee144975`.

The R15 diagnostic interpolated between already filtered, pre-limiter outputs. It tested a joint ramp from 130 to 10 ms before the measured attack, a shorter joint ramp from 70 to 10 ms and the short ramp only on the outgoing side. The two endpoint reconstructions reproduced all five A and early renders exactly. Peaks stayed below the limiter. The shorter joint ramp offered most of the recovery without staggered processing. In sharp5 the staggered version gained only another 0.05 dB in the preceding 100 ms.

R16 uses the short ramp on the actual Rust control points before the filters. Leave the existing relative gains alone until the ramp, then apply the additional bass exchange gradually. The effective crossover depends on the existing curve and can precede this extra move. All 15 renders used the original callback. Each pair kept identical source clocks, faders, filter choice and upper-band envelopes. Both previous versions matched their original PCM and separate stems byte for byte.

| Development case | R14 preceding 100 ms | R16 preceding 100 ms | Following 100 ms for both | R16 signal checks |
| --- | ---: | ---: | ---: | --- |
| sharp5 | -5.50 | -1.50 | +5.41 | Pass |
| fresh15 | -2.83 | -1.08 | +1.55 | Loss at a neighboring attack |
| dev02 | -4.34 | -1.38 | -1.14 | Bass deficit and dual low energy |
| dev16 | -3.54 | -1.34 | +0.63 | No clear problem solved |
| fresh12 | +2.00 | +0.99 | +3.58 | Excess movement and longer dual bass |

All figures in this table are dB relative to A in the combined low band. In sharp5 the crossover moved from 115 to 41.7 ms ahead of the attack. The last 50 ms still lost 4.42 dB. The duration of comparable bass was 0.12 s for both experiments versus 0.53 s for A. The 250 ms bass deficit duration was 0.82 s versus 1.31 s for A. One close low-rise pair remained versus three in A. The additional variant took about 3 ms to construct and preview on this pair. No other case cleared the existing guards.

These five observations motivated a test-only probe. The evidence does not establish a general listener preference or justify changing playback defaults.

## Restoring a skipped entrance after the R16 readout

In the original A, a late drop could already skip substantial music. In hold10 the original cue trace moved from an anchor at 14.00 to 26.64 s and started the decoder at 25.14 s. Every omitted 100 ms stereo block exceeded -30 dBFS. The trace showed no protected prefix. A reconstruction of the incoming contours at the reported 152 BPM found eight-beat correlations of 0.689 and 0.647 on full and low levels. A repeated bass figure does not prove that the lead repeats. In dev12 a possible lead was flagged near 0.5 s, but the four-second body after the drop had 5.49 times the RMS and 7.43 times the low amplitude of the prefix. This can admit a quiet entrance cue for comparison even when an early centered part is present. Both cases are ordinary local recordings. No control recording was used for the next trial.

The R17 entry experiment was registered on five previously seen development pairs with unmatched A plans and long skips. Two were previously diagnosed. The others were the next compatible development case with such a skip and two earlier shuffled development cases above eight seconds. They provide no new holdout evidence. The test binary had SHA-256 `e69863a55c22c4b20cfd4c9a6505b6e7a476c9ddf95d6327f64050b2f3ee0227`. All five A renders matched the original PCM. Four complete sets and a single baseline gave 17 renders. All offset-only contrasts retained identical outgoing pre-limiter stem bytes. The median time for the additional search was 4.83 ms.

| Development pair | A intro skip | Above -36 dBFS | Full opening on A curve, first gain | Short release with full opening |
| --- | ---: | ---: | ---: | --- |
| dev12 | 14.35 s | 11.85 s | -50.03 dB | Incoming attack masked, 12.56 dB one-second step |
| fresh12 | 3.00 s | 1.90 s | -23.41 dB | Cut ending and 4.13 dB excess movement |
| dev03 | 6.35 s | 6.35 s | Unavailable | No eligible landing |
| fresh03 | 23.82 s | 23.72 s | -22.00 dB | Passed with the extended observation described below |
| fresh10 | 8.11 s | 6.71 s | -2.38 dB | Lost the final accent and masked the entrance |

For fresh03, the last strong note began 3.04 s before the later join. The initial three-second inspection correctly returned an unmeasured edge. Repeating the measurement of the same files with six seconds of lookback filled the missing dry region on the two shorter renders. The other regions, thresholds, PCM, slopes and prior R14/R16 results stayed unchanged. Report the first check and the later observation separately.

The shorter full-opening version moved the join from 203.494 to 210.744 s, reduced overlap from 6.50 to 1.49 s and recovered 0.90 s of outgoing activity above -36 dBFS. First entrance gain was 0.00 dB, final accent gain -0.001 dB. Both dry source clocks were preserved outside the changed overlap. Possible close low rises went from two to zero. The 400 ms and one-second steps worsened from 3.91 to 5.13 and from 2.21 to 2.79 dB. Keeping A's skip on the same shorter envelope gave 8.99 and 7.84 dB instead. These outcomes document a real preservation versus pace tradeoff. No new automatic choice was made.

## A sustained ending versus a series of echoes

The R18 comparison was registered before the next Rust render on fresh12 and fresh10 with prior waveform estimates plus three previously seen development controls, fresh06, new1 and sharp2. The executable SHA-256 was `6e76fcc870765b8b2d13ecf041b1534fb6e3b0cb1aa761056a2c703e34872941`. All five baselines matched. Both reused R17 short releases, the old and new stereo stems and their metrics reproduced exactly. The five pairs yielded 15 renders. Only two met the longer decay conditions. Neither was a new holdout.

On fresh12 A skipped 3.00 s of the entrance and 9.88 s of the ending. Of these, 1.90 and 3.50 s were above -36 dBFS. The short full-opening render still dropped 1.20 s of the audible decay above that threshold. Extending from a 1.88 s to a 3.92 s overlap at the same 170.876 s join recovered the remainder. The final 5.58 s excluded from both longer probes measured -54.55 dBFS with 100 ms above -42 dBFS. A's join was at 163.718 s.

At the same timing the two longer curves had identical incoming stems. Holding full level left 2.898 dB of incoming midrange dominance in the first 1.15 s against the 3 dB requirement. Applying the smoothstep to power left 4.27 dB of dominance and reduced the level of the last 1.1 s of resonance by 2.95 dB. Comparable bass fell from 0.86 s in A to zero. Close low attacks decreased from one to zero. The measured center overlap changed from 1.91 to 0.13 s. K-weighted steps worsened from 2.41 to 7.27 dB over 400 ms and from 1.78 to 4.55 dB over a second. The extra change beyond the dry power sum was 0.25 and 0.33 dB. The larger rise occurs around the entrance accent 3.38 s into the second recording.

On fresh10 neither longer ending cleared the masking checks. The delayed echo variant protected the ending but produced 9.35 and 12.73 dB steps. The other three pairs had no qualifying continuous decay, and each simpler short release was rejected. Further automation is unsupported.

## Listening files and local energy

The local report contains 13 blind contrasts on 11 pairs. Cases 05 and 10 compare two bass changes with the same baseline. Case 09 compares automatic A with the preferred manual D on different recording clocks. Case 13 compares D with the earlier offline return search on the same first outgoing frame and last incoming frame. No clips or model weights belong to the repository.

The first 12 cases received a post-selection check. The original, gain-matched and source-contribution measurements use two seconds on each side of a common incoming event. In case 11 the event is 23.82 s into the incoming recording and in 12 it is the accent at 3.38 s. In case 09 each version uses its own handoff. The other cases use the marked attack. All 24 listening files matched a single gain on the original stereo master within 16-bit rounding. For the 11 shared-clock contrasts the first and last seconds also matched the dry sources before gain adjustment. All control decisions stayed frozen.

| Case | WAV difference before | WAV difference after | Raw difference after | Incoming gain after, A → candidate |
| --- | ---: | ---: | ---: | ---: |
| 01 fresh02 | −1.11 | −2.28 | −2.28 | −13.28 → 0.00 |
| 02 fresh15 | +0.38 | −5.03 | −5.13 | −12.00 → 0.00 |
| 03 fresh05 | +0.18 | −5.74 | −6.34 | −15.17 → +2.93 |
| 04 dev11 | −0.56 | −5.58 | −5.58 | −18.49 → 0.00 |
| 06 known7 | −5.15 | +2.63 | +3.33 | −22.84 → 0.00 |
| 08 hold12 | −1.85 | −4.26 | −4.26 | −16.00 → 0.00 |
| 11 fresh03 | +1.28 | −2.78 | −4.28 | −9.74 → 0.00 |
| 12 fresh12 | −6.96 | −1.79 | −2.79 | −19.27 → 0.00 |

Differences are candidate minus A in dB. The last column compares the individual post-limiter incoming contribution with the aligned original before excerpt gain matching. The old track dominated in A by 17–25 dB on cases 02–04. Restoring the new entry made its naturally lower level more apparent. In case 12 the new version rose 5.05 dB across the two windows. A fell 0.12 dB. In cases 05 and 10 the corresponding post-marker difference from A was only +0.15 dB despite the +5.41 dB first 100 ms bass change.

In the longer case 11 excerpt mono bass loss exceeded 3 dB in 13 of 31 active blocks. The peak loss of 10.59 dB was also present in the original. None of the 797 comparable blocks in the 11 shared-clock contrasts exceeded the worse active original's loss by over 1 dB. The blocks and repeated baseline are dependent. This channel check is distinct from phase interaction between the two songs.

An independent [WAV-only check](crossfade-research.md#recheck-two-finished-excerpts) on all 26 X/Y files gave a maximum absolute within-pair integrated difference of 0.0865 LU. The largest deviation from an individual FFmpeg reading reported to 0.1 LU was 0.0554 LU. The first 12 cases reproduced both local K levels and the active mono measurements at the reported precision. Subtracting before rounding instead of after can change a displayed motion by 0.0001 dB.

### Direct comparison with the manual return

The handoff clocks were verified separately on untreated stereo audio from −3.6 to −2.4 s and +3.5 to +4.7 s, including checks on both halves. The incoming position was frame 757638 at 44.1 kHz in D and the early return trial. The trial's outgoing position was 232 frames later, or 5.26 ms. The two 13 s excerpts differ in duration by exactly those 232 frames. Both use a constant −1.20 dB adjustment. The stereo material matches exactly for the first four seconds and from 10 ms after the drop to the end of the matched clips.

In the original combined signal the search was 5.08 and 5.01 dB lower in the bass than D at −400…−300 and −300…−200 ms respectively. The difference in the last 100 ms before the drop was +0.17 dB. In the first 100 ms of the drop both reached −17.05 dBFS, within 0.01 dB of the incoming recording. The bass projection onto the two aligned originals left substantial residuals during the earlier deficit. Timing, filtering and phase cannot be separated from these two mixes alone. The result supports checking the entire pickup even when the attack timing matches. The long active trims remain ineligible for ordinary automatic playback.
