# Quiet releases, background sound and a late entrance

On December 29 the [accent study](crossfade-accents.md) led to a separate
question. Can moving A earlier close a long low interval without losing
the first exposed attack of B? Keep the current decision. A fixed level
criterion covered up early entrances, an attack anchor left smaller gaps,
and a longer analysis window changed the balance of the new mix. These
are measurements on development sources. There is no new listening vote.

## What was actually in the audio

Use the original 46 s stereo tail as the A clock and the first 41 s as
the B clock. The analysis uses 44,100 Hz and the existing normalized
levels. A gap here means a run of 100 ms K-weighted mix windows below
−34 LUFS. It can contain music. Test 400 ms windows on a 10 ms grid for
sustained level. The last A window ending at or above −30 LUFS and the
first sustained 250 ms run of B windows at or above that level are
diagnostic time references. Neither is a silence or noise classifier.

- **T01** is the excluded [morning item 05](crossfade-morning-listening.md#future-sampling).
  The corresponding private key, both master and edge identities and
  the earlier mix hash beginning `7cc7ce52d713e6a5` all agree. The listener
  described surf-like sound. For the first 100 ms of the overlap, A
  alone measures −25.8 LUFS, B after processing −74.0 and the sum −25.8.
  The selected ending retains A to 42.91 s. There is ample outgoing
  signal inside the plan. Its origin is uncertain. Only the archived
  baseline entered this diagnostic check. There was no new audition,
  rendering, model input, training or validation case for this recording.
- **S02** is an opposite control. A sustained narrow spectral line
  continues through the decline at 27.52 s and the dominant frequency
  changes around 28.4 s. The recording retains tonal energy to about
  33.2 s. The current marked plan ends A at 27.74 s, before that change.
  At 7.2 s into the overlap the dry A level is −33.0 LUFS, the processed
  A level −66.6 and B −21.9. The early part is already attenuated.
  The later part is outside the plan. Preserve this distinction and
  veto any **additional** trim. L10 has a separate sustained low tone
  during its release. A long quiet ending alone cannot authorize a cut.
- **L08** has a long, irregular bed after the main change. The first
  100 ms of processed B measure −88.2 LUFS even though the same dry
  samples measure −14.3. The bed includes a peak of −18.87 dBFS.
  An auxiliary local Music Flamingo INT8 description of a 6.51 s bed
  sample with 15.88 dB diagnostic gain suggested ambient sound. That
  assisted sample does not establish a source or a preference.
- **N02** pairs two previously measured development recordings in
  new roles. The main outgoing level ends by 14.42 s of the 46 s edge.
  With playlist landmarks the join at 22.404 s is already deep into
  the weak section. A four-second preview preceding the join misses
  part of the actual drop. A second dip in B occurs more than two
  seconds after the unmarked overlap ends. B alone contains that dip.

## Two moves with fixed processing

First place the onset of sustained processed B by the end of A support.
Then preserve the first exposed B mark with its preceding 310 ms of
measurement context and a 10 ms margin. Change A only, in whole 10 ms
steps. Use the same entry in B, overlap, filters, gain curves, recovery
and rate. Compare with playlist landmarks (marked) and without them.
Cold and marked L08 had identical baseline PCM. The unchanged S02
control needed no move. The exposure test uses the same bands and
twelve observations per time as the [earlier study](crossfade-accents.md#measurement-boundaries).

| Anchor | Pair | Landmarks | A earlier (s) | Longest low interval (s) | B marks losing support |
| --- | --- | --- | ---: | ---: | ---: |
| Level | L08 | Yes | 7.76 | 7.8 → 0.4 | 5 / 16 |
| Level | N02 | Yes | 12.22 | 12.3 → 0.3 | 7 / 16 |
| Level | N02 | No | 12.38 | 12.2 → 0.4 | 6 / 24 |
| Attack | L08 | Yes | 5.77 | 7.9 → 2.1 | 0 / 16 |
| Attack | N02 | Yes | 9.09 | 12.2 → 3.1 | 0 / 16 |
| Attack | N02 | No | 9.03 | 12.2 → 3.1 | 1 / 24 |

Each full comparison starts at the same A frame and ends at the same
B frame. FFmpeg measured −20.0 LUFS for all twelve. The common start
depends on the proposed advance, which can move the 100 ms grid and
the integrated gain slightly between rows. The processed B arrays
before comparison gain were identical in every row. There were no
newly cut marked A attacks. Both 441 and 512 frame callbacks agreed
on 10,354,680 frames per condition, including the rest of B. These
tests execute prepared PCM at its intended position. They supply no
evidence of a late device handoff.

The level anchor replaced the gap with masking. On marked N02 all
seven lost events had an opposing part over 6 dB stronger in a
previously exposed band. With the attack anchor, unmarked N02 still
lost support at 4.90 s of B. Its processed band remained at −44.43 dBFS
while minimum contrast in the sum fell from 6.42 to 0.73 dB. Eight of
twelve observations passed. The attack anchor on L08 raised the worst
mono deficit inside the overlap from 0.04 to 1.90 dB. No new double
bass hit or verified pulse break was detected. Missing pulse evidence
cannot establish continuity.

Two checks were sensitive to context. Moving the original fall from
before the join into the overlap increased the maximum fall **inside**
the blend. On attack-aligned L08, over the complete common-source
comparison, the worst 400 ms fall instead decreased from 31.98 to
27.54 dB. Matching only four seconds before each join made the new
B in marked N02 appear about 3.83 dB lower on the attack trial.
The difference in full comparison gains was only 0.07 dB. All original
vetoes remain recorded. In particular a shorter gap alone did not pass.

## Is the earlier music available to the planner?

The unmarked view starts 17 s into the N02 edge. The marked view
starts at 13 s. The stereo runout calculation depends on a sustained
reference. Supplying the available 46 s to that same calculation
in an isolated build moved the N02 cut from 12.54 or 16.16 s to
23.43 s. On L08 the runout cut stayed at zero. On S02 the marked
runout cut changed by just 10 ms. These are runout estimates before
the separate musical fade analysis.

Only N02 warranted a complete wider-window plan. Both hint conditions
produced identical alternative PCM. The marked overlap increased
from 7.436 to 12 s. Both versions kept the B start at 2.59 s. The
longest low interval fell to 0.4 s. Centered midrange competition
increased from zero to 820 ms, bass competition to 120 ms and two
previously exposed B events lost support in the marked comparison.
A longer view alone is insufficient. No lookahead change, level rule
or crossfade change shipped.

The local evidence under `Luma-Accent-Lab-20261229/low` includes
the conditions, reference traces, landmarks, per-event values,
waveform receipts and full-context checks. The receipt for 216 local
artifacts begins `7b7571e3aff2a50a`. Independent holdouts remain sealed.
