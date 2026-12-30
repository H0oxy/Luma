# Evidence for album transitions

## Checking the chosen overlap

The [full-profile comparison](album-mix.md#full-profiles-and-consecutive-transitions)
found 14 distant key labels in 45 known joins on the 60-row route.
Only four of those 14 had key estimates at both adjacent edges. The others
used at least one recording-wide fallback. A distant label calls for a
closer look at the chosen time windows.

From the four pairs, two had already been checked for timing. Of the
remaining two, 51 → 38 had the largest directed transition cost (13.83).
The preceding pair 50 → 51 needed a fallback. Both were new relative to
the tempo and key baseline. The test read just four verified edges of
these three development recordings. Numbers refer to the zero-based
input indices in the same sealed development list.

| Join | Key steps | Plan | Overlap | Cue tension | Phrase tension |
| --- | ---: | --- | ---: | ---: | ---: |
| 50 → 51 | 5 with fallback | Smooth, beat match | 11.59 s | Unknown | Unknown |
| 51 → 38 | 2 from edges | Release | 3.50 s | 0.019899 | 0.057274 |

The listener would enter row 51 at 0 s. Its first transition ends at
11.59 s on its own clock. The next one starts at 117.81 s. Row 38 starts
at 0.30 s and its overlap and recovery reserve the first 11.80 s.
These are prepared timings without playback or a listening comparison.

`verified_album_sequence_uses_each_recording_on_its_own_clock` reuses
the selected plan. In test builds it calls the existing pitch checks on
the actual source windows. `cue_harmony` measures simultaneous pitch
classes with more weight near the handoff. `phrase_context` compares the
body before and after the overlap. Both require at least three supported
half-second blocks and support for at least half the relevant blocks.
A synthetic control moved a semitone clash between the two intervals.
Silencing only the overlap left the phrase measurement intact.

The engine vetoes an increase in cue tension above 0.06 relative to
another placement of the **same pair**. The rule for shortening a long
unmetered blend uses an unnormalized sum on a different window. Neither
rule rates unrelated songs on a common scale. There is no confirmed
conflict here to justify an order change. Missing pitch also leaves
compatibility undecided. Neither measurement identifies a vocal clash.

See the [reproduction steps](album-mix.md#reproduction). No source audio is stored in this repository.

## Closing a complete album

The normal route optimizer scores the path from the opening track
through the last song. The player can also return to the start.
When two final rows can change places, compare only the three affected
directed joins. Leave the first two songs in place. Require measured
level gaps and compare the existing profile costs as a separate check.
Both must improve on the return, with no increase at either internal
join. Reject new adjacent copies or a repeated known artist. A prefix
or a list with unmeasured rows has no such return.

Four synthetic edge levels in dB relative to each recording's peak
give a reproducible tie. Head and tail attenuations are (2, 2), (2, 8),
(8, 2) and (8, 14). Both paths have level steps of 0, 0 and 6 dB.
Finishing with row 3 instead of row 4 reduces the return step from
12 dB to 0. The order stays intact for a partial selection and for
the artist and recording conflicts in the fixture.

On the nine development lists, the conservative check made no change.
The offline comparison also considered moving two adjacent runs as units
and all permutations of the final seven slots with a fixed opening.
No variant improved the return while preserving the linear cost, peak
and the other checked evidence. On the 60-row list the lowest cyclic
cost among the seven-slot variants cut the return cost from 167.01 to
6.01. The last seven internal joins then cost 162.01 instead of 62.75.
The separate development annotations also showed one more tempo gap
and one more quiet join. The player does not make that trade.

## Repeated groupings

The local sequence fixture used four permutations of the same 60
development rows. Input slot i maps to (step × i + offset) modulo 60.
The step and offset pairs were (1, 0), (7, 3), (19, 13) and (29, 41).
Each run split the rows into groups of 10, 30 and 60 without changing
the first song in a group. All 36 routes retained each row once. The
opening and closing refinements did not change these particular routes.

Counts compare the greedy tempo and key baseline with the full profile
optimizer. They exclude loopback. Level, tempo and bar observations
come from separate annotations. Keys use the fallback described above.
These are repeated groupings of one set of recordings.

| Lists | Joins | ≥6 dB level steps | Folded tempo gap >8% / known | Distant keys / known | Close tempo with both bar estimates |
| --- | ---: | ---: | ---: | ---: | ---: |
| 24 × 10 | 216 | 114 → 107 | 70/137 → 67/137 | 93/160 → 113/163 | 3 → 4 |
| 8 × 30 | 232 | 118 → 97 | 59/145 → 47/146 | 61/175 → 85/175 | 11 → 12 |
| 4 × 60 | 236 | 120 → 94 | 52/146 → 48/144 | 30/182 → 58/179 | 14 → 4 |

Close tempo means a direct rate difference of at most 3% of the slower
rate. A bar estimate on each side does not demonstrate a phase match.
Across the four long routes, the direct tempo gap exceeded 8% in
94/146 → 99/144 cases. Consecutive known artist repeats were 3/47 →
6/62. Gaps over four seconds between annotated sounds occurred 97 →
92 times. The loss of potential beat matches and changes in the number
of known pairs limit conclusions from the level and bass measures.

## Pulse evidence beyond the labels

On the four 60-row orders, requiring two steady local pulses from the
version 5 profiles within 3.5% gives 28 contacts for the tempo and key
baseline and 26 for the full order. The intersection with the two
independent bar estimates and 3% rate check is only seven versus one.
Exactly four directed pairs in this pool meet both criteria.

Of the five distinct annotated pairs absent from the full orders,
36 → 39 and 38 → 37 lack a steady incoming pulse. The head of 55 is
11 dB further below its recording peak than the tail of 46. Rows
16 → 5 and 55 → 18 have comparable levels and reliable local rates.
Neither has a key at either measured edge. Both retain strong sustained
and upper-band energy on both sides of their 16-beat exchange. A shared
tempo alone cannot settle whether the foregrounds will collide.

In the first order, replacing 55 → 44 and 46 → 18 with 55 → 18 and
46 → 44 would bring the combined cost from 24.93 to 62.37 before
even reconnecting the path. Several routes use 5 → 16 or 18 → 55.
Those are different contacts with different observations. Counting the
reverse direction as the same transition would overstate the evidence.

## Weak pulse comparison

The first four groupings have 684 linear joins. Removing all handoff
evidence for uncertain half-time matches raised the count of level
steps of 6 dB or more from 298 to 310. The mean over the available
window pairs gave 307, using only the part of the score shared by all
windows gave 310 and the worst window gave 309. The comparison used
the same matrix inputs, ordering algorithm and renderer settings.
None of these broad replacements is enabled.

A narrower check addresses [contradictory handoff evidence](harmonic-tempo.md#uncertain-half-time-exchanges).
For another four groupings, the step and offset pairs were (11, 23),
(17, 31), (23, 5) and (37, 47). They use the same recordings. The
second group helped check sensitivity to order and starting point.

| Group | Changed lists | Level gaps ≥6 dB | Direct gaps >8% / known | Folded gaps >8% / known | Distant keys / known |
| --- | ---: | ---: | ---: | ---: | ---: |
| First | 3/36 | 298 → 297 | 296/427 → 291/427 | 162/427 → 165/427 | 256/517 → 261/516 |
| Second | 4/36 | 295 → 296 | 281/417 → 282/419 | 152/417 → 148/419 | 283/521 → 279/521 |

Over the 1,368 internal contacts the number of level changes of at least
12 dB stayed at 167. The 9 dB count grew from 321 to 327. Both orders
had 114 pairs with close steady local tempos. The four additional pairs
with close external bar estimates did not meet both local conditions.
The regression proves that an uncertain window can no longer turn two
predicted dips into a bonus when the estimates disagree. The order
comparison does not establish a general listening improvement.

The initial tempo and key routes are identical across comparisons.
The timing, pitch and
repeated grouping checks above refer to the earlier route in each case.

### Two consecutive contacts with uncertain pulse

The first revised long order includes rows 27 → 41 → 49. The first
contact occurred eight times across the revised groupings, up from
four. Both estimates of its overlap suggested a dip. The other contact
had conflicting estimates. This check used the queue planner on the
four corresponding receipt-verified edges and the existing preflight
renderer on its selected plans. No playback settings were changed.

| Join | Plan | Length | Incoming offset | Midpoint | Shoulder gap | Largest 400 ms step | Largest 1 s step |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 27 → 41 | Swell | 4.41 s | 1.75 s | +0.28 dB | 0.16 dB | 3.88 dB | 3.92 dB |
| 41 → 49 | Release, beat match | 8.58 s | 0.48 s | −0.54 dB | 0.11 dB | 8.06 dB | 3.55 dB |

The midpoint is 400 ms of weighted power around half the overlap,
relative to the mean power of the nearest second before and after it.
The latter may include gain recovery. The step columns use the largest
absolute change between neighboring windows of the specified length.
The queue plan showed no midpoint collapse or end-dip warning on these
contacts. An 8.06 dB step remains unassigned to the original music or
the transition. Neither a phase match nor a level trace proves that
the result sounds right.

Row 41 was occupied until 6.16 s and its next transition began at
189.80 s on its own timeline. The test rechecked the identical cached
envelopes and offsets. A synthetic one-eighth-power middle section
gave −9.03 dB without triggering the separate end-dip test.

## Consecutive changes and accent evidence

The 72 lists use eight groupings of the same 60 development recordings.
Each grouping has six lists of ten, two of thirty and one of sixty. The
test evaluated all 1,368 adjacent pairs and 1,296 triples per method,
excluding the wrap. An external level step compares the end of one
recording with the next opening in the study summaries. Two steps can
be minutes apart. They describe the sequence, not a dip within a mix.

| Indicator | BPM and key | Smart mix |
| --- | ---: | ---: |
| External level steps of at least 6 dB | 718 | 593 |
| Successive steps of at least 6 dB | 362 | 262 |
| Successive steps of that size in opposite directions | 85 | 40 |
| Both local pulses steady and within 8% | 189 | 262 |
| Two such pairs in succession | 50 | 81 |
| Separate bar labels on both sides and tempo within 3% | 57 | 44 |
| Both local pulse and separate bar criteria met | 24 | 10 |
| Local pulse fit with strong accent agreement | 47 | 72 |
| Local pulse fit with repeated low accent agreement | 10 | 28 |

For each window of 8, 16 or 32 beats, compare the two bass masks and
the two upper-band masks. Only bands with at least three attacks on
each side count. Use the best intersection over union across these
bands. Strong agreement means at least half the occupied slots shared
in every informative window. Low agreement means less than one quarter
in every window with at least two informative windows. These are
diagnostics of stored edge summaries. They cannot establish downbeats
or vocal separation at the actual cue.

### Short sequences from the primary long list

The two most frequent low-agreement contacts were 14 → 35 and 2 → 22
(seven occurrences each). A different contact, 19 → 46, accounted for
all thirteen occurrences of an incoming bass pickup under a separate
screen. Its incoming bass power share grew at least ten percentage
points, reached at least 20%, exceeded the outgoing share and had at
least two late accents. The outgoing level did not demonstrate a
build-up. No forced drop follows from this observation.

The same queue planner and preflight checks used above ran on those
contacts and their immediate successors. Each new join started after
the previous head and any gain recovery. The entry column is the
actual incoming offset. The level columns use the definitions above.

| Pair | Plan | Beat match | Length | Entry | Midpoint | Shoulder gap | End dip |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| 14 → 35 | Swell | No | 8.02 s | 0.42 s | −2.02 dB | 1.81 dB | No |
| 35 → 16 | Lowpass | Yes | 4.00 s | 13.58 s | −2.29 dB | 1.21 dB | No |
| 2 → 22 | Smooth | Yes | 5.26 s | 0.00 s | +0.98 dB | 7.74 dB | Yes |
| 22 → 27 | Smooth | No | 8.50 s | 8.01 s | +1.34 dB | 1.04 dB | No |
| 19 → 46 | Swell | No | 12.00 s | 8.25 s | −1.18 dB | 1.17 dB | No |
| 46 → 7 | Build | Yes | 3.05 s | 1.29 s | −1.94 dB | 1.67 dB | No |

The end-dip flag compares the second centered on the handoff with the
second before the overlap. It triggered on a beat-matched pair with a
positive midpoint. This flag alone cannot separate a quiet source from
gain changes. The 13.58 s entry of row 16 also needs care. The study
reports first sound at 0.07 s. That difference does not establish
whether the skipped material is musically dispensable. The checks
leave cue selection and rendering unchanged.

### Can moving an intact run avoid the observed dip?

For the primary 60-row order, keep the first two and last rows fixed.
Choose three internal boundaries including 2 → 22 and exchange the
two intervening runs without reversing either one. That gives 1,596
possibilities (choose two more boundaries from 57). Only three
directed contacts change, so the saved matrix gives the exact difference
without reading audio. Even the lowest-cost substitution raised the
sum by 6.77, added one repeated artist and lost two steady pulse fits.
It replaced 56 → 2, 2 → 22 and 54 → 47 with 56 → 22, 54 → 2 and
2 → 47. The latter already had a deep entry in an earlier check.

Among substitutions bringing row 22 closer in external level without
adding an artist repeat, the cheapest raised the sum by 7.02 and
increased the highest changed cost by 1.79. Across all seven orders
containing this pair, none of these exchanges retained both cost
bounds and artist spacing. The same search on the primary order gave
no cost-neutral way around 14 → 35 or 19 → 46. This does not exclude
other permutations. The measured risk remains open. There is no
general accent penalty or change to the playback policy from this test.

These runs used cached numeric rows and twelve verified source edges.
Neither the comparison nor the dry plan checks include listener votes.
