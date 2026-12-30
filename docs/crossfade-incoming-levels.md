# A foreground lost before competition with the other recording

On December 29 the [late handoff check](crossfade-late-entrances.md#indexed-playback-check)
left a different question. Can the exit of A cover the first lead in B,
even though B is present and strong enough on its own? In the first ten
new pairings no example met both conditions. Seven entrances were already
strongly attenuated in the contribution of B alone. An earlier gap in A
cannot supply the missing level of B. Do not select a new exit, increase
EQ or ship a vocal rule from these measurements.

## Recordings and timing

Use the normalized 46 s stereo tail of A and 41 s opening of B from
authorized local development files. The seed was 202612291020. Remove
both sides of [technical item 05](crossfade-runouts.md), voted examples,
prior reserved works, repeated masters and known pairings in either
direction. Twenty of the 25 unassigned development recordings fit the
credit grouping. Fourteen had participated in older technical pairings.
Neither an unseen-artist claim nor a population estimate is justified.
Three credits had a non-placeholder archival label, fifteen depended on
local display metadata and two remained unknown. The latter never occur
together. The prior EQ reserve and the new ten disjoint control pairs
remain closed. The new reserve was assigned from local metadata only.
Two of its artists have other titles in the historical training list.
Content independence would need a further check before any holdout use.

Locate an event on B alone in 50 ms windows every 10 ms. At 500–4000 Hz,
require at least 64% mid power and at least the higher of −41 dBFS and
14 dB below the 85th percentile. Look for an autocorrelation peak at
90–550 Hz of at least 0.48. Require six supporting starts in 100 ms and
sixteen in 400 ms. If no periodic event qualifies, repeat without the
periodicity condition. If neither exists, keep a negative control.
This measurement locates energy. Word boundaries remain unknown.

Rank short title-free dry openings by local AST voice scores and the
presence of a periodic or central event. Freeze the strongest eight
and two weak controls against alternating high and low outgoing
midrange levels before running the blend. The first 6.51 s were used
except for F09, where initial sound at 5.65 s prompted a second pass
from 4.65 s. The stock AST preprocessing warned about an empty mel filter.
Use these scores for ordering only. An independent Music Flamingo INT8
check disagreed on F01 and suggested processed vocal fragments on F02 and
a rhythmic voice on F03. None established a word, its time or its
intelligibility. Neither model scored or selected a mix.

## Same frames through the player

Use the unmodified cached Smart renderer at `167ac86`, with the playlist
profile derived from the outer 24 s of each edge and the indexed opening.
Each click must agree with reuse after a seek. At each event follow 31
overlapping 100 ms observations on a 10 ms grid through the dry recording,
the processed B contribution, A and the stereo sum. Require at least 16
supported starts in the 400 ms event. Test the B mid projection against
−41 dBFS and at most 9 dB loss against the dry mid at that instant.
Only count competition where B passes these checks but A is at least
6 dB above B in mid and 3 dB above it in stereo. These checks
estimate relative levels. Perception remains untested.

| Pair | Event on B (s) | B cut (s) | Offset into blend (s) | Median loss on B (dB) | Dry / processed / sum (LUFS) |
| --- | ---: | ---: | ---: | ---: | --- |
| F01 | 0.21 | 0.16 | 0.05 | 25.87 | −14.3 / −45.2 / −13.7 |
| F02 | 1.06 | 0.01 | 1.05 | 32.15 | −17.0 / −51.5 / −46.6 |
| F03 | 0.01 | 0.00 | 0.01 | 15.72 | −26.9 / −42.2 / −13.7 |
| F04 | 0.25 | 0.00 | 0.25 | 19.77 | −14.0 / −34.0 / −23.6 |
| F05 | 0.23 | 0.16 | 0.07 | 18.00 | −19.9 / −37.1 / −14.8 |
| F06 | 3.62 | 0.00 | 3.62 | 0.48 | −26.3 / −26.8 / −26.8 |
| F07 | 0.02 | 0.00 | 0.02 | 20.67 | −18.2 / −45.9 / −13.6 |
| F08 | 1.78 | 1.11 | 0.67 | 39.09 | −14.3 / −56.4 / −35.9 |

The loss column is the median paired change in the center band. The last
column gives full stereo K-weighted levels for the same 400 ms.
The two measurements use different bands and projections. All eight marks
began within the overlap. F06 crossed 20 ms into the following recovery
while B continued. The two controls F09 and F10 lacked a supported
foreground in the dry search window. Do not equate this with silence.

All 31 starts passed on F06. None passed on the other seven. The count
is unchanged with a 6 or 12 dB loss ceiling. Even ignoring the loss limit,
only F04 among those seven met the minimum with 22 observations, and
only two of its 31 showed the required A pressure. Do not equate any
attenuation with inaudibility. There was no supported case for the
planned A-only move within 1.2 s. The 441 and 512 frame callbacks agreed
on 17,769,654 frames after the joins. The observed stereo contributions
reconstructed the output within half a sample unit. All software
callbacks started on time. Device lag was outside this check.

## Why the whole clock matters

Measure consecutive non-overlapping 100 ms K-weighted windows below
−34 LUFS that intersect the handoff. The original outgoing edge starts
at zero in the table. The other seven marked runs were at most 0.1 s
long. The same three recordings were checked without playlist landmarks.

| Pair | Join (s) | Low interval (s) | Marked / unmarked duration (s) | Marked / unmarked mid loss (dB) |
| --- | ---: | --- | ---: | ---: |
| F02 | 30.29 | 21.8–34.4 | 12.6 / 12.6 | 32.15 / 32.08 |
| F08 | 36.00 | 24.8–38.2 | 13.4 / 13.4 | 39.09 / 38.97 |
| F06 | 34.56 | 34.7–34.8 | 0.1 / 0.1 | 0.48 / 0.48 |

Both long low intervals started before four seconds of pre-roll. The
first 400 ms windows at or above −30 LUFS sustained over 25 consecutive
starts in the processed B came 5.72 and 4.98 s after the marked joins.
The dry openings already had support at 0.00 and 0.76 s respectively.
The problem includes the position of the splice in A and the response
of the incoming level to a very quiet predecessor.

On F02 and F08, local assisted descriptions of three low sections suggested
ambient sound, with diagnostic gains of 12.11 to 25.01 dB. Median energy
around the strongest spectral line was 6–11% of the examined band per
200 ms window. Earlier F02 and the contrasting F06 retained stronger
lines and received instrumental descriptions. The F08 entrance received
a vocal-sample description. No foreground identity or permission to
cut follows from those labels. The original audio is unchanged.

The private local evidence in `Luma-Accent-Lab-20261229/voice` preserves
the frozen memberships, source coordinates, dry scores, profiles, PCM
and model checks. The receipt for 218 artifacts starts with
`236eebc88f314b98`, including a separate dry manifest starting with
`a909f24a84860131`. The unmarked checks add 5,375,790 frames after the
join. The following comparison tests whether the long interval and strong
attenuation can be addressed together without losing the outgoing release.

## Holding B until its opening can carry the transition

Keep the original plan. A private clock experiment exposed seven and
eight additional attacks in B but weakened the final exposed bass in A
by over 7 dB on both recordings. A faster rise in level was independently
sufficient to reject both proposals. No player, filter, order or accounting
logic changed. These two pairs provide no new listening preferences.

Screen all ten prepared mixes for at least 2 s below −34 LUFS touching
the blend, at least 2 s between the final supported A window and the
join, dry B support by 1.2 s, and an attenuated foreground. Only F02 and
F08 qualified. Use the end of the last 400 ms block of A at or above
−30 LUFS as a reference. Move the start of the blend earlier so the first
10 ms knot with B gain at or above −9 dB lands on this reference. First
test that move of A alone. Then at the very same A position, wait for
that knot before supplying the first retained B frame.

In the last test the observer inserted zeros in a private buffer ahead
of the retained B samples. The fader duration, gain knots, effects and
source offsets within B stayed fixed. The actual simultaneous music
therefore occupied a shorter interval. Keep the synthetic wait separate
from the actual B frame number. This method would require its own B clock
to be safe during live playback. No audio from the old listening panel
or the reserved sets entered this check.

| Pair and placement | Join A (s) | Wait (s) | Low interval in player / matched (s) | Mid loss on B (dB) | New B attacks | Worst 400 ms rise (dB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| F02 original | 30.29 | 0.00 | 12.6 / 15.4 | 32.15 | 0 | 3.12 |
| F02 earlier | 13.52 | 0.00 | 0.0 / 0.0 | 32.15 | 0 | 4.10 |
| F02 delayed B | 13.52 | 7.24 | 0.1 / 0.9 | 5.46 | 7 | 8.98 |
| F08 original | 36.00 | 0.00 | 13.4 / 15.7 | 39.09 | 0 | 10.28 |
| F08 earlier | 18.18 | 0.00 | 0.1 / 0.2 | 39.09 | 0 | 8.82 |
| F08 delayed B | 18.18 | 6.77 | 0.3 / 0.3 | 7.30 | 8 | 17.67 |

Use the same first A and last B sample for every full passage in a row
group. Count consecutive 100 ms observations below −34 LUFS in the
common source context. Moving a fixed level threshold relative to the
entire recording changes the count. At a 10 ms stride the two delayed
intervals lasted 0.23 and 0.42 s at player gain, or 0.88 and 0.47 s
after matching. The attack count uses both projections, both 60 and
100 ms windows and three offsets as in the [accent check](crossfade-accents.md).
The unchanged F06 control was outside the eligibility rule.

Moving A alone left the processed B event byte-identical in each pair.
Ten and eleven previously exposed times lost support respectively. With
the wait, F02 still lost the last A attack at 21.76 s. The bass component
dropped 7.86 dB or 7.78 dB after matching. F08 retained the attack at
24.44 s but lost 7.31 dB of bass, 7.18 dB after matching. The tolerance
was 1.5 dB. F08 also had a stronger mono deficit inside the blend, by
0.006 dB. The checks found no new double low hit, clipping, additional
limiting or confirmed pulse break. In F02 the largest interval between
observed low attacks around the blend increased from 400 to 1,420 ms.
The pulse check alone cannot certify musical continuity.

The seven passes including F06 measured −20.0 LUFS in FFmpeg with true
peaks at or below −7.8 dBTP. Both callback block sizes agreed on
13,126,365 frames after the joins including the diagnostic pre-roll.
The local `arrival` folder next to `voice` preserves the scheduled
coordinates, measured stems, full output and decisions. Its 59-file
receipt begins `64384862518ba3cc`.
