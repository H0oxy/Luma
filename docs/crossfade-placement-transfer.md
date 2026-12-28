# Moving the entrance relative to the outgoing recording

## Why examine this separately?

In the [morning comparisons](crossfade-morning-listening.md) the listener
preferred a different relative placement on b08 and b09 and tied b01.
This supports testing timing on different music. It gives no reliable
criterion for deciding when to make that change. In particular, lowering
the level of A at one chosen frequency cannot predict that vote.

The two wins moved B later by 1.46 and 3.60 seconds on A's clock. In
the earlier receipts the 100 ms margin in the selected high band rose
by 0.879 and 16.420 dB, respectively. Total level in the same band fell
by 0.767 and 0.143 dB. The tie moved B by 550 ms, increased the middle
band margin by 4.254 dB and reduced the sum by 1.617 dB. None passed the
prior attack recovery test. These are existing observations. There was
no new render of any voted example. Preference may reflect the timing of
the phrase or other details outside that local measurement.

The [source-clock study](crossfade-entry-evidence.md) asked whether the
player could retain a different part of B. This test preserves B's
source position and returns a little more of A's ending. No settings,
treatment or protection rules change.

## Sampling and test

- Freeze ten additional pairings of twenty distinct recordings from the
  same eligible pool. The four pilots use eight previously screened
  recordings in new roles. The six remaining pairs use twelve recordings
  outside the initial ten pairs. The two groups share no recording or
  credit token. The reserved group includes repeated credits. These
  are independent of the voted pairs, with limited stylistic coverage.
- Use the integrated `6401736` queue worker, including interval selection.
  Compare the first placement nominated by the archived `65e2a84`
  `backing.propose` with that worker's actual selection. Include its
  supported near misses because b08 was one. Never seek a second
  placement in response to a disappointing render. Keep the four-pilot
  decision before examining the six remaining pairs.
- Move the join by 200–6,000 ms on a 10 ms grid within the existing A
  trim. Preserve the fractional frame position, A prefix, B head
  offset, overlap duration, playback rates, processing, envelope and
  gain recovery. Exclude protected and timed plans. Reject unsupported
  backing. Select the greatest minimum reduction across two attacks,
  then the smaller shift. Test one result per eligible pair.
- Use a supported attack and response 100–1,200 ms apart in the same
  band. Locate each physical front within 20 ms of the grid. Require
  the new 400 ms K-weighted backing to stay at least −35 dB and within
  3 dB of its old level or higher at both. For a dry opening, require
  at least 3 dB less A in that band for both 40 and 100 ms at both
  attacks, with no increase in the preceding 100 ms.
- Independently inspect the delivered mix at the attack, its reply,
  the first retained event, the original opening and any marked later
  arrival. Check ±10 ms, mono, both channels, phase, the 130–200 Hz
  range, previous masking and consecutive 10 ms cells. Compare
  original PCM and passages aligned in level with one downward gain per
  version. The latter is a measurement only. Preserve the existing
  attack recovery check and independent vetoes on losses, peaks, limiter
  action, energy holes, bass doubles, centre competition and rises and
  falls. These are diagnostic conditions for this experiment.
- Two safe pilots and one additional reserved case would justify
  proposing a further listening comparison. Do not select by title,
  weaken the safety tests or infer sound quality from a proxy.

## What reached the outputs

All ten integrated selections retained the base plan. Interval evaluation
was enabled and its budget remained valid. There were 3,863 alternative
grid positions. 1,029 retained adequate backing, 260 also reduced the
band and 146 passed the preceding-sound check. The last 146 belong to
17 contiguous regions on only three pairs. Adjacent ticks are dependent.

The two times are seconds into the decoded B head. A shift returns that
many milliseconds to A. The first two changes are the stereo B/A margin
and final sum in the target band over the first 100 ms. The third is
the change in that sum after matching passage levels. Losses count
previously exposed band events on the original A and B clocks. A loss
flag needs interpretation and need not represent a distinct lost note.

| Pair | Attacks, s | Band | Shift, ms | Dry opening | Margin, dB | Sum, dB | Aligned, dB | Lost A / B |
| --- | --- | --- | ---: | --- | ---: | ---: | ---: | --- |
| t01 | 3.441, 4.090 | Mid | 1270 | Yes | +7.40 | −1.32 | −1.40 | 0 / 0 |
| t02 | 5.101, 6.175 | Mid | 1650 | No | −3.19 | +1.04 | +1.01 | 2 / 13 |
| t03 | No supported reply | — | — | — | — | — | — | — |
| t04 | 4.140, 4.450 | High | 1400 | No | +5.98 | −0.45 | −0.31 | 0 / 1 |
| t05 | 2.343, 3.520 | High | 1440 | No | +3.26 | −1.33 | −1.17 | 0 / 0 |
| t06 | 3.050, 3.360 | Low | 690 | No | +2.75 | −1.00 | −1.04 | 4 / 8 |
| t07 | 7.762, 7.988 | Mid | 1750 | Yes | +11.70 | −1.10 | −0.88 | 12 / 12 |
| t08 | Timed pickup | — | — | — | — | — | — | — |
| t09 | No supported backing | — | — | — | — | — | — | — |
| t10 | 6.471, 6.700 | High | 4540 | Yes | +24.79 | −2.63 | −2.38 | 4 / 3 |

All seven selected attacks already passed the stereo and mono exposure
screen at each offset before the intervention. The seven alternatives
retained each sample of the processed incoming part before limiting.
No B event met the existing full benefit condition. There were 36
newly retained A band marks. Those marks were not all clear in the sum.
All seven placements had a separate safety objection.

- In t01 the local margin gain persisted for 400 ms. The strongest one
  second fall on the common passage worsened from 2.00 to 4.06 dB.
  In t05 the one-second rise around the join grew from 3.90 to 6.50 dB.
  The change also returned obscured events to A's ending.
- In t04 the initial relative trim already exceeded the absolute trim
  by 760 ms. Attacks at frames 45880, 60521 and 74368 were outside
  the retained B head. Changing A cannot bring them back.
- t06 and t07 introduced low hits close together. t07 also introduced
  competing midrange. In t09 the index marked a possible lead at
  1.85 s and the original start retained 570 ms before it. No eligible
  shift retained the backing. The other nine indexes reported no
  confident lead. This does not establish an absence of vocals.
- t10 had the largest margin increase. The reply at 6.700 s and a bass
  front at 7.390 s passed more shifted windows. Both already passed
  at the measured instant. Their aligned 100 ms sums fell by 6.12 and
  4.86 dB. A stronger margin can come from removing the other sound.

Check the complete windows before attributing a level change to the
mixer. Of twenty flagged 400 ms and one-second measurements, two were
byte-identical to A on t10, including both sides of the comparison.
They capture recorded dynamics. The other eighteen could not be
attributed to unchanged source PCM by this check alone. Windows overlap,
so this count is not a count of artifacts. The t10 local 400 ms fall
still increased from 5.59 to 10.01 dB and the exposure losses remain.

The pilot decision stands. Keep the user's preferred placement examples
as positive evidence for timing. The measured two-attack rule did not
find a safe way to select them automatically on other recordings. A
useful next observation would link a particular phrase or rhythm in the
delivered sum to a preference on independent examples with intact attacks.
Do not rerun this search by changing its thresholds.

## A different finding on t08

The timed t08 pair is ineligible for a relative placement trial. It
provides a real check of the [late handoff](bugs-playback-recovery.md#a-missed-local-pickup-could-still-discard-the-introduction).
There are no leading zero frames and no initial technical, relative or
phrase skip. The ordinary local comparison starts from zero and chooses
a repeated rise over that opening. The later cue search and interval
stage leave the winner alone. An entry at 12.57 s in this example is
an explicit musical decision. The recording contains sound from the
start. The dry maps contain 51 distinct supported event times before
the selected point. Repetition and musical importance are separate
questions. The observation warrants no blanket ban on a later choice.

The selected six-second matched transfer takes 245,997 source frames
from A for 264,600 output frames, follows the 172 to 160 BPM estimates,
leaves 437,913 frames at the end of A and starts B at frame 554,337.
The original overlap begins at frame 1,344,690 of the nominal 46 s tail.
The record has `musical_entry` and `entry_section = rise`, without
`cue_at`. An indexed cue was already protected against a missed transfer.

The panel test uses the real `mix_preview` and `play_transition` commands
on an isolated loopback cache. The test clock advances by a controlled
number of frames after preparing the overlap. This models lateness at
the handoff. It cannot establish how frequently it occurs. Neither an
intentional pause nor a requested seek is charged as elapsed audio.

| Delay in frames at 44.1 kHz | Start in B before | Start in B after | Route after |
| ---: | ---: | ---: | --- |
| 0 | 12.570 s | 12.570 s | 6.000 s low-pass overlap |
| 1,764 | 12.610 s | 12.610 s | 5.960 s low-pass overlap |
| 1,765 | 12.570 s | 0 s | A finishes, B starts normally |
| 88,200 | 12.570 s | 0 s | A finishes, B starts normally |

Originally the two late transfers removed the musical plan and used
5.538 s and 3.578 s plain fades, still discarding 554,337 source frames.
After the fix the engine withdraws the preview, waits for A to finish
and rechecks B's ordinary intro. All 1,808,100 buffered frames of B
survived byte for byte. This B has no removable padding. In each route
the track epoch and playlist cursor advanced once. Both software outputs
received the same samples in blocks of up to 480 frames. There was no
physical device or streaming service in the test. A subsequent
[gapless replay](crossfade-late-entrances.md#padding-after-a-missed-local-pickup)
also omitted 1.28 s of verified padding in A without changing any
of these four incoming starts.

The test posts both commands to the real router and uses local PCM in
an isolated cache. Seeking A in the decoder returned three fewer frames
than the nominal tail. All 2,028,597 shared frames matched, as did B
and the absolute graph position after this 0.068 ms correction.
Before and after, preview preparation took 3,707 and 3,843 ms in the
instrumented debug build. Starting the prepared transition took 2.36
and 2.63 ms respectively. These individual observations do not measure
a speed change. The private command and engine receipts begin
`8edc3aad36842254` and `84c5faab8bae3de1`.

### Measurements and reproducibility

Before judging a placement, compare selected PCM, both processed parts,
frame offsets and control data with the unmodified executable. Reopen
the prepared plan and repeat after a seek on both software callbacks.
The ten originals cover 2,958,479 overlap frames and 17,266,473 frames
per output per pass including the remaining head. The seven alternatives
cover 2,278,823 and 12,464,865 frames respectively.

The unoptimized queue calls took 32.74 s summed over t01–05 and
39.65 s over t06–10 under the same 5% single-worker job cap. Searching
the precomputed positions in the separate offline tool took about
99.46 ms total, excluding decoding, analysis, rendering and verification.
The player does not run that tool. These measurements cannot establish
the release build's latency or simultaneous queue throughput.

The private receipts are in `target/lab/entry/`. The sampling definition
begins `7531d4b21e164ac6`, the pilot decision `4da3804c56dcfde9`,
the ten-pair ledger `c19310ba43b1eb16` and the complete-window check
`aa96c079bf6a6e0a`. Each pair retains `release/verified.json`,
`release/proposal.json`, `move1/verified.json` and
`move1/assessment.json` with the source clocks. All measurements used
one to three pairs in sequence. No private recordings are in Git.
