# Smart transition experiments with separate deck filters

## Decision on 29 December 2026

Keep the existing Smart sound. In 30 diagnostic transitions, six
produced a sustained change in the final mix. In three of those the
change helped the intended handover, but every one also weakened an
accent and triggered a level check. No policy reached the predefined
minimum of two safe, salient, on-task pairs per family. No new placement
search, automatic selector or shipping effect followed from this run.
The [later listening session](#follow-up-listening-on-29-december-2026)
reused six diagnostic pairs. The ten independent pairs remain unused.

| Musical task | Pairs | Applied | Salient | Salient and on task | Safety flag | Passed | Listener wins / losses / ties | Test p95, s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |
| Bass transfer | 10 | 10 | 5 | 2 | 9 | 0 | — / — / — | 8.26 |
| Space for an incoming lead | 10 | 9 | 1 | 1 | 6 | 0 | — / — / — | 9.81 |
| Sweep into a new phrase | 10 | 8 | 0 | 0 | 1 | 0 | — / — / — | 11.34 |

Each column counts distinct pairs. A flag on either variant counts once
even if the other variant is clean. Salience means passing a signal
screen. The tables describe the initial engineering run before any
listener responses. The later session is reported separately.

| Dry material | Pairs | Applied | Salient | Safety flag | Passed | Test p95, s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Strong pulse | 6 | 6 | 1 | 2 | 0 | 9.81 |
| Soft | 6 | 5 | 2 | 4 | 0 | 8.25 |
| Dense | 6 | 5 | 1 | 1 | 0 | 8.04 |
| Rising | 6 | 5 | 1 | 4 | 0 | 9.04 |
| Tension | 6 | 6 | 1 | 5 | 0 | 11.34 |

The guarded offline debug worker used one logical CPU and a 5% job
cap. Preparation includes indexing and planning on intact source edges.
Across 30 cases p95 was 9.81 s and none finished in a second. These
times describe only this test environment. No claim about faster
playback follows. A future integration still needs the actual cached
device path, 20/20 ready within a second and p95 at most 0.81 s against
the previous 0.71 s result.

## Reference observations

Forty local Mix observations gave 29 synchronized panels and 11 without
synchronization. Twelve of 15 two-bar panels showed a flat fader and
filters on both decks. Seven of 12 four-bar panels showed a quicker
exit by A. The 11 unsynchronized panels showed an S curve without a
filter. The separate list of fourteen settings was excluded.

In 38 panels with a readable center, the largest low-frequency share
change was at the center in 24 at 250 ms, 26 at 500 ms and 20 at both
widths. Only ten kept that result at both additional offsets of 100 ms
in either direction. A universal midpoint swap lacks support. The
archived mono sums cannot identify the separate decks or the behavior
of a proprietary automatic mixer. No missing reference was filled in.

The earlier listening choices combined multiple changes. A tie gives no
discrimination label. An earlier pair appeared twice under different
codes. Source hashes and edge comparisons now supplement the labels.
See [morning choices](crossfade-morning-listening.md) and
[existing placement evidence](crossfade-entry-evidence.md).

## Frozen comparison

The private study used seed 202612290012 and the audio tree of
`f07530e`, identical to `f39de35`. The source pool contained 119 local
masters including the separate technical pair. Each source provided an
intact 46 s tail and 41 s head in 44.1 kHz stereo. The 30 diagnostics
and ten general controls used 80 different masters. All 1,200
control-to-development recording combinations had archived head and
tail comparisons with no flagged overlap. Control artist codes were
distinct from each other and known development credits. Credit
proxies and missing labels on 30 development slots limit conclusions
about independent performers.

The sampling, source features, assignments and scoring rules were
sealed before rendering. The conditions receipt has SHA-256
`2eaa3b381a530544fa6d33da94a315f4a0c356bc45f22cf9855a98deff84d1b6`.
The private study retains the
scripts, seals, per-pair results, offline viewer and source identities
outside Git. Controls require a frozen selector before rendering.
A narrow policy would also require at least ten new eligible pairs and
ten new outside its domain.

Each family had two blocks of five pairs with different material.
Use the cached-pair path, preview, prepared plan reuse and real stereo
callback. Compare 441-frame blocks with an independent 512-frame replay
through the incoming suffix. The two processed decks reconstructed the
mixed output within half a PCM unit. Check identical source clocks,
fader knots, retiming and recovery. No case selected extra interval
placement or time stretching. The test-only filter inserts were neutral
at the edges, with an identical final second. No processing or fixtures
from the probe are linked into the player.

| Task | First intervention | Second intervention | Main failure |
| --- | --- | --- | --- |
| Bass | Restore B's bass as A's bass falls | Prepare B with low and high shelves while reducing A earlier | Loss of level and a late accent |
| Lead | Broad 1.25 kHz cut on A | Mid-channel cut on A and a small rise on B | The changed leadership was usually too short |
| Sweep | Staged high shelves on A | Open B before the anchor and soften A | Weak or short contrast on the audible mix |
| Natural handoff | Unchanged Smart on every pair | No extra EQ when evidence is weak | Retained for all cases |

The anchor used activity on both decks, the incoming rise, pulse
evidence and attacks or candidate phrase boundaries. Mid-channel
activity can be an instrument. The acoustic landmarks are estimates.
A better musical moment could exist outside these two fixed designs.

## What reached the output

Take the same four seconds of context on either side of the overlap
and recovery. Match gated K-weighted loudness with one attenuation per
excerpt and at least 1 dB of peak margin. Keep the 400 ms, 1 s and
3 s movements. The integrated difference rounded to 0.00000 LU on
every render. Independent FFmpeg checks of the longest supported
change relative to the threshold per family gave −20.0 LUFS on both
sides of B08, L07 and S10. The highest matched true peak estimate
across the whole panel was −5.18 dBTP.

Measure nine bands on centered 100 ms windows every 20 ms. Require
4 dB in two neighboring active bands with the same direction, or a
sustained change of leading deck with a 4 dB change in balance. Require
half a beat, at least 250 ms if uncertain, with coincident residual
support in both the mix and the target band. Disconnected peaks and
reversals cannot be added together. The local residual must be within
21 dB of the reference. These are engineering filters.

Of 54 variants, 47 first failed that contrast test, three first failed
the musical task and four first failed the 400 ms check. Three more
pairs had no suitable anchor. A raw or matched 400 ms change over
1.5 dB, an extra one-second step over 1 dB or a loss over 1 dB on
a protected event vetoed promotion. Also check pulse compatibility,
mono, double attacks, new silence, clipping, peak guard and true peak.

- B08 moved bass leadership from 2.72 s to 2.14 s. The two decks
  competed for 600 ms, down from 840 ms. Matched level dropped 2.51 dB
  and a protected event weakened. The other bass design lost 2.03 dB.
- L07 sustained a new lead for 240 ms but lost 1.69 dB on A's attack.
  Its raw dip was 1.51 dB and the matched dip was 1.48 dB.
- S10 changed two adjacent bands by 5.13 and 7.12 dB for 380 ms.
  This was short of the fixed 480 ms criterion. It also triggered a
  level check and conflicting pulse grids.

## What the starting position already removed

On the neutral plan, 21 tails and eight heads had at least one omitted
10 ms block above −50 dBFS. A more selective count uses dry peaks with
4 dB prominence above a relative activity floor, with the entire
100 ms window inside the omitted region. Six tails and five heads
contained such peaks across ten pairs. B10 had both, including 9.28 s
of active material and twelve peaks before B's selected entrance.

These are flags for reviewing musical placement. They may include
repetitions or intentional early exits. All variants shared the same
source positions, so EQ cannot restore these passages. No source
permissions, queue behavior, paid credit or player cuts were changed.

The separate ambience case used an 8.66 s overlap. The discarded
3.09 s of A and 0.11 s of B contained no 10 ms block above −50 dBFS.
Preview and callback agreed. This case is excluded from all 30 musical
diagnostics and supplies no preference vote.

## Before sending a listening comparison

Use the following checks before assigning X/Y.

1. Name the event, its position in each source, what should change
   in the mix, why that could help and which decision needs a listener.
   For a new hypothesis, start with a different musical action on a
   suitable transition. An example is a broad change in the outgoing
   timbre at a phrase boundary that leaves the next downbeat exposed.
2. On the same source clocks compare dry A and B, both processed parts
   and their stereo sum. Verify matched playback copies and raw output.
   Locate the occupied bands, direction and duration of the change in
   the sum. Check the rival voice or beat, the onset at 40 and 100 ms,
   continuation, the following accent and energy at 400 ms and 1 s.
   Separate a change of level from a change of timbre. Check both
   channels, mono, peak control, the end of the fade and recovery.
3. Withhold cases with a safety failure, unresolved masking, a redundant
   outcome or no plausible benefit. A nonzero residual, a 6 dB band
   change or a model label alone cannot establish what a listener hears.
   If only a metric changed, stop. Zero eligible pairs is a valid result.
4. Send at most one safe example per distinct unresolved decision.
   Separate detection from preference. Record uncertainty, device and
   listening conditions when available. Reserve fresh independent
   material for a frozen rule. Do not retry these six with small gain
   adjustments or change the independent sample after seeing a vote.

## Follow-up listening on 29 December 2026

The six examples in the local `listen.html` came from the development
set. The picker checked the signal screen and excluded new silence and
new peak samples, then ranked by duration relative to the screen.
It ignored the recorded musical and safety vetoes. All six failed the
400 ms check, four weakened a protected accent and three lacked support
for the intended benefit. **None qualified for a listener decision.**
Sending them was a selection error. The correct action was to withhold
all six and explain why.

Each X/Y used the same recordings, source positions, overlap, fader
and recovery. Both whole excerpts measured −20.0 LUFS. The order and
labels were randomized. The original export and the private assignment
key agree on study, session and all six pair identifiers.

| Pair | Case | Experimental filter | Smart | Experiment | Response | Result |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | L07 | `eq_center` | Y | X | Y | Smart |
| 2 | B08 | `eq_timbre` | X | Y | same | Same |
| 3 | B01 | `eq_timbre` | Y | X | same | Same |
| 4 | B07 | `eq_timbre` | Y | X | same | Same |
| 5 | B04 | `eq_timbre` | X | Y | same | Same |
| 6 | B05 | `eq_timbre` | X | Y | same | Same |

One listener chose Smart once and the experiment zero times. All five
bass answers were “same”. No answer selected “both good” or “both bad”.
There were no comments. The session recorded preference without a
separate detection trial. Device and level are unknown. These answers
give no reason to adopt either filter. They cannot establish a general
limit on hearing EQ or explain the L07 choice. Keep Smart unchanged.

Original export `Luma-EQ-answers-e3f375.json`, SHA-256
`4c5d581ffb43447192621fa050682e6775a869c6971a70571addf1dbaa65b295`.
Use UTF-8, LF and no newline after the closing brace to verify the hash.

```json
{
  "study": "luma-eq-20261229",
  "session": "e3f3750f2b740bcb",
  "answers": [
    {
      "pair": "1",
      "choice": "Y",
      "note": ""
    },
    {
      "pair": "2",
      "choice": "same",
      "note": ""
    },
    {
      "pair": "3",
      "choice": "same",
      "note": ""
    },
    {
      "pair": "4",
      "choice": "same",
      "note": ""
    },
    {
      "pair": "5",
      "choice": "same",
      "note": ""
    },
    {
      "pair": "6",
      "choice": "same",
      "note": ""
    }
  ]
}
```

### What the five bass comparisons repeated

Each used the same gesture with different timing. B's low shelf had
already returned to neutral 54–141 ms before the chosen point. The
setting on A was still −7 dB. The ledger reports the mean change in B
over six 20 ms samples near the point and the median change in B minus A
over a beat-relative interval. These are different measurements.
In every case the absolute mean bass change on B was under 0.002 dB.
B already led by more than 8 dB in two baseline intervals.

| Case | B low shelf restored before point, ms | Baseline B minus A, dB | Balance shift, dB | Largest matched dip, 400 ms, dB |
| --- | ---: | ---: | ---: | ---: |
| B08 | 80 | −4.40 | 6.92 | −2.51 |
| B01 | 118 | 8.42 | 6.62 | −2.22 |
| B07 | 80 | 0.30 | 6.53 | −1.90 |
| B04 | 141 | 10.26 | 6.45 | −2.62 |
| B05 | 54 | −4.03 | 6.48 | −2.58 |

The dip can occur elsewhere in the excerpt. The balance shift measures
relative power and cannot establish a change in the perceived role of
a note. Reviewing the archived settings explains the selection error.
The listener gave no reasons for the votes.
