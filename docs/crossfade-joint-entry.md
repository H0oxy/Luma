# A quiet phrase and the final outgoing accent

## What changed in this comparison

On [the earlier q01 comparison](crossfade-quiet-openings.md) half the
time to an incoming bass entrance was available for an overlap. Nine
different attack times in B became exposed, but a middle-band event in
A lost level. That result stands. The [late handoff repair](crossfade-late-entrances.md)
addresses a separate execution problem.

For a punctual transition, test a narrower question. With exact
knowledge of the last exposed attack in A and a pair of supported
attacks missing from B, can the existing mixer finish the handoff
between them? Start with the unmodified Smart mix. Place the new
overlap only after that final exposed event, using the original exit.
Use the quiet opening to approach a sustained section, which may
or may not begin with a bass drop. Keep the existing processing
choices available. Never force a cue at a song-specific time.

## Sample

All recordings came from authorized local development material with
saved stereo edges. The screen excluded the earlier listening votes,
listening reserves and the outgoing recording with the
[reported surf-like tail](crossfade-morning-listening.md#future-sampling).
The initial inventory contained 74 recordings. Seventeen already had
an intact incoming edge on both the analyzer and the verified playback
clock. The unmodified edge detector screened the other 57.
Selection used only the original sources and prior controls.

Five openings showed a possible relative cut of at least two seconds
beyond technical padding. Only three of those five had two independently
supported stereo attacks 100–1,200 ms apart in the discarded section.
The other two had energy. The evidence cannot classify that energy as
a complete phrase or as silence.

Each of the three openings received two different tails. Four controls
covered a repeated opening with a busy tail, two cuts with no supported
pair of attacks and one with verified padding only. This gave ten new pairings,
ten different outgoing recordings and six different incoming recordings.
Repeated openings test sensitivity to the partner. These are correlated
observations, unsuitable for estimating the frequency of a problem or
a listener's preference in a music library.

The ten assignments were fixed before the integrated worker at
`6401736` rendered the controls, including interval selection. Each
capture checked the callback against the chosen control and recorded
the original input clocks, the decision, both isolated stereo parts
and the mix. All control measurements and the proposed rule were fixed
before rendering any alternative. Four cases formed the initial group.
The remaining six were held back.

## What the proposed placement must preserve

1. Consider the same unmarked cached personal pairs eligible for deep
   entry. Keep the established restrictions on resumed and protected
   starts, requests, reference transitions, synchronized beats, voice,
   effects, loops and rhythmic exits. Keep the existing cancellation
   and elapsed-time checks.
2. On the original 44.1 kHz stereo clocks find the last supported and
   exposed A attack within six seconds of its selected exit. Find the
   latest supported attack and reply in the omitted B phrase separated
   by 100–1,200 ms. The clocks come from the control and original sources.
   The player does not have these offline annotations at runtime.
3. Require at least two seconds of nontechnical relative loss and activity
   in two separate seconds. Look for an incoming body with sustained
   growth over 450 and 850 ms. Both parts must be at least 3 dB above
   the first two seconds, reach 300 PCM units RMS and reach half the
   strongest two-second RMS in seconds 2–18. Reuse the outgoing energy,
   low occupancy, pulse and lead checks from the first study.
4. Keep 100 ms of A after the attack and another 10 ms for timing error.
   End the overlap at least 10 ms before the earlier event of the B
   reply. Preserve the exit of A and allow only technical padding to
   be removed from B. Use the longest duration inside these bounds
   rounded down to 10 ms. Require 1–5 s and at most the control length.
   Keep the sustained incoming body after the handoff.
5. Apply the existing unmetered processing and preflight safety checks.
   In an instrumented copy, the demonstrably missing phrase supplies
   the reason to compare in place of a score bonus. The safety checks
   still apply. Separately check stereo
   and mono at 40 and 100 ms and at offsets of ±10 ms. Require at least
   two newly exposed, supported times 100–1,200 ms apart, stable at both
   offsets. Check the subsequent body and replies. Preserve shared notes
   and limit the loss at A's last exposed attack to 1.5 dB in both A
   and the sum. Include simultaneous marks within 20 ms of that attack.
6. Keep the 0.5 dB allowance on changes in both directions at 400 and
   1,000 ms. Include any window whose earlier or later half touches
   the overlap. For windows entirely outside, measure excess movement
   over the same source at the same time and in the same direction.
   Use the same frequency weighting on the sum and on each dry source.
   Retain whole-passage maxima separately. Check peaks, limiter, holes,
   simultaneous low hits and middle-band competition. These are test
   budgets, never human hearing thresholds.
7. For every control, inapplicable choice and safety rejection, require
   identical output samples, processed parts, envelope knots and clocks
   in the selected result. Check the prepared plan on click and after a
   seek, including both software outputs. Report any changed decision
   separately from the independent evidence for using it.

### What a restored attack means

The source must support the event in its band. For low, middle and
high bands the existing dry gates are −39, −41 and −45 dB respectively.
The processed event must reach at least its gate minus 6 dB and
stay within 6 dB of the other part or above it. The sum must rise at
least 1 dB above the other part. A stable time in the tables passes
all twelve observations across two durations, three offsets and the
stereo and mono projections. Multiple qualifying bands at one time
still count once. The probes also retain the preceding 100 ms of
competition, phase and active duration.

These are screening criteria. They describe the recorded signals and
cannot establish that a listener will notice or prefer a difference.

## Observations

The initial four contained three applicable cases. After two misses,
the review found that the last hit could survive while the surrounding
music fell away too fast. The remaining cases tested whether this also
happened with another opening or another tail. No rule changed. The
first table gives lost attack times and the largest fall between
adjoining windows touching the overlap, in dB. A count treats
simultaneous observations in different bands as one time.

| Pair | Omitted B (s) | Lost times | Trial overlap (s) | Stable restored times | 400 ms fall, stock → trial | 1 s fall, stock → trial |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| d01 | 10.00 | 7 | 2.65 | 7 | 2.61 → 3.53 | 1.25 → 4.92 |
| d02 | 3.75 | 2 | 1.00 | 2 | 6.09 → 12.40 | 1.52 → 16.76 |
| d04 | 5.50 | 12 | 1.33 | 10 | 3.49 → 11.55 | 2.23 → 9.35 |
| d05 | 10.00 | 7 | 2.12 | 7 | 3.39 → 4.39 | 3.76 → 5.53 |
| d06 | 3.75 | 2 | 1.83 | 2 | 3.46 → 18.18 | 2.03 → 11.56 |

The other five comparisons stayed outside the mechanism.

| Pair | Observation |
| --- | --- |
| d03 | Only 350 ms remained after protecting A's last exposed attack. |
| d07 | A retained a steady pulse over the opening also tested in d03 and d04. |
| d08 | Of 3.25 s skipped, the technical estimate was 110 ms. No supported pair. |
| d09 | A 7.75 s cut had no supported pair of attacks. |
| d10 | All 1.81 s were verified padding. Both clocks agreed. |

The five proposed mixes all failed preflight. The isolated comparisons
support keeping the incumbent even if a raw rise far outside the blend
is discounted.

* In d01 a 6.695 dB rise between 400 ms windows occurred entirely in B.
  Its overlap maximum was 4.78 dB against 4.66 dB for Smart. The real
  concerns were the fall during the transition and a 4.55 dB drop in
  the combined middle band at A's final attack, despite a gain of
  8.34 dB in A alone. An earlier exposed moment lost 1.55 dB.
* In d02 and d06 the omitted phrase became exposed. The later arrival
  lacked a confirmed nearby response and the overlap became much
  less even. In d02 two later times in B lost level as well.
* In d04 the last outgoing attack gained 13.35 dB in A and 7.04 dB
  in the sum at 100 ms. No shared attack failed. Yet at 1.21 s into
  the 1.33 s blend both dry recordings fell together. A lost about
  20.6 dB and B lost 12.2 dB between adjacent 400 ms windows. Aligning the
  last hit ahead of the opening failed to cover this rest.
* In d05 the last hit stayed within tolerance, but an earlier moment
  in A lost 2.00 dB and the transition still fell too fast.

Outside the overlap the maximum added movement relative to the dry
recording on its own clock was below 0.000001 dB for the five trials.
The measured scalar offsets for comparing a common passage were
−2.42, −0.27, −0.89, −1.73 and −0.29 dB in table order. The mixed
outputs kept the original input levels. No preference test was run.

## Reproduction and limits

The selected results matched the integrated worker across all ten
pairs, including 3,224,298 overlap frames, their processed parts,
envelopes and selected clocks. Each click and seek replay checked
15,575,679 frames per software output. The isolated runs used one
logical CPU and a 5% job cap. The stock worker took 84.38 s in total,
the instrumented worker took 84.93 s. Five interval comparisons alone
took 3.29 s in the second run. For those five pairs the complete worker
times were 43.04 s for stock and 45.70 s for the instrumented build.
Different background activity and one run per condition preclude
an overhead estimate. These times exclude source annotation and offline
assessment. This does not verify
a live timing target, physical device, stream or listener preference.

The private evidence is under `target/lab/entry`. Short SHA-256
prefixes identify the inventory (`52f000376cffde49`), sampling rule
(`dce461e20b88434c`), assignments (`b06d2bce13082ccc`), controls
and frozen method (`38d5535ecbaef2a8`), review after two proposals
(`d052646d61b53cad`), first four (`a8b8dfd722438f65`) and final
`diagnostic/study.json` (`749dd3dcc1b3b4ac`). The ledger verifies
the sealed inputs and the two software output traces against the
stock result. Cached music and private identifiers stay local.

## A different placement at the rest

The simultaneous fall in d04 supplies a concrete reason for a second
placement. Keep the two earlier results unchanged. Ask whether the
last attack of A could fill a gap *between* B's phrases and let the
return of B carry the end of A. Do this only when both sides of the
gap have a supported attack and reply. Use the same signed clocks,
exit, uncut musical opening, gain, processing, preflight and independent
pass conditions. No sweep through different timings.

Look for a 400 ms stretch with at least 3 dB of relief relative to
the adjacent 400 ms on each side. Both flanks must reach 80 PCM
units RMS. Keep 100 ms of the previous attack and a 10 ms reserve
before the next one. Both groups must be within 1.2 s of the center.
Use the quietest qualifying stretch on a 10 ms grid, earlier in a tie.
Put the last exposed outgoing attack at its center within 10 ms.
Require at least 100 ms from B's next attack to A's exit and evidence
of another exposed reply after it.

Only one opening qualified. Its central window was at 1.41 s, between
groups ending at 0.79 s and resuming at 2.48 s. The three consecutive
levels were −28.77, −41.06 and −37.33 dBFS. The required reply would
fall after the exit in d03. The pulse in d07 still ruled out placing
the overlap there. The two new partners had the lowest and highest
outgoing RMS among eligible tails with no previous pairing to this
head. Both choices and stock renders were fixed before testing any
rest placement. The table gives stock and trial steps in dB.

| Pair | Overlap (s) | Stable restored times | 400 ms fall | 400 ms rise | 1 s fall | 1 s rise |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| d04 | 2.85 | 8 | 3.49 → 4.90 | 4.35 → 7.35 | 2.23 → 5.83 | 2.48 → 4.12 |
| r01 | 3.63 | 7 | 4.13 → 4.59 | 4.80 → 7.47 | 0.91 → 5.24 | 3.80 → 5.74 |
| r02 | 3.67 | 8 | 3.35 → 3.56 | 4.70 → 2.23 | 1.16 → 3.24 | 2.81 → 2.04 |

The return after the rest and a following response were exposed in
all three. On d04 the 400 ms fall shrank from 11.55 to 4.90 dB.
At 2.42 s the incoming recording rose by 8.33 dB while A declined.
The mixed rise of 7.35 dB occurred during the blend. The existing
preflight rejected it on the local steps, continuity and jump.

On r01 the largest short rise already existed in A. Shortening the
blend left previously supported events in A without their former gain.
Eight band observations failed. The combined level at the last hit also
dropped by up to 1.60 dB. The review after these two comparisons kept
only the scheduled check of the louder tail. On r02 the short steps
passed. The longer fall and a low-energy gap remained. The final attack
gained at least 4.05 dB in A alone but the sum lost up to 5.20 dB.
The jump check independently vetoed the proposal.

These were three placements of a single opening. Their signed dB
comparisons describe the measured output. They cannot establish a
preference or generalize across recordings. All three original plans
were retained. The control and experimental workers took 20.32 and
23.46 s total, of which 3.42 s in the latter was spent in interval
checks. There were 4,696,650 selected frames per output per replay.
The private sampling, rule, review and final receipts under
`target/lab/entry/rest` begin `84690eea638ee5b3`, `b6797feafe92593b`,
`1039dd851918b16a` and `c08912c92bb2d9cf`.

A second calculation from the stored band levels reproduced all eight
sets of stable times. One r02 event illustrates the remaining ambiguity.
At 550 ms the high band qualified. In the 100 ms stereo window shifted
10 ms later, the other part reached −39.598 dB and the sum reached
−38.565 dB. The 1.033 dB difference cleared the test by just 0.033 dB.
The strongest 10 ms of the other part over the preceding 100 ms was
1.635 dB above the incoming event's unshifted 100 ms level. This could
mask the event. The 0.033 dB margin describes proximity to a test
boundary only. The independent count receipt begins `7abb0f50eb900e1e`.

The timing of a single outgoing event does not describe the support
available through a whole incoming phrase. Keep the existing on-time
decision. Reopen this branch only with independent evidence of sustained
support through the rest and the recovery, including both shoulders,
the last A event and the subsequent B response. The entire passage
was already observable. No full-track scan or voice model is warranted
by this failure.
