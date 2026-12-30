# Pulse checks on the two source clocks

These follow-ups used the existing 40 development joins from the
[exposure study](crossfade-exposure.md). All times are relative to the
start of the blend unless explicitly linked to an original recording.
The work is diagnostic. No listener chose between versions.

## Waiting for four incoming pulses

Eight early marks needed more time than the original 1.2 s budget.
Hold only B back by four of its measured pulse periods. Four pulses
need not be a bar. Keep all of A, the EQ, the envelope, the position
of B in its file and the fader duration fixed. The real sources now play
together for less time. Total output lasts longer. The silent interval
inserted before B is for offline measurement only. Counting it as played
music in the live engine would be wrong.

B02 and S02 lacked the required pulse support on at least one side.
On L03 and S03 the gain 100 ms into the delayed mark was still below
the prior minimum. The other four retained the whole mark and at least
one second of overlap. Demand 6 dB less median attenuation and at least
160 ms more exposure in the 400 ms mark. Keep the existing safety checks
on both sources and reject any new step over 240 PCM units at entry.

| Pair | Wait (s) | Real overlap (s) | Reduction in B mid loss (dB) | Added exposure (ms) | 400 ms minimum before / after (LUFS) | Largest 400 ms rise before / after (dB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B01 | 2.80 | 2.20 | +23.74 | 310 | −25.83 / −28.46 | 5.12 / 7.61 |
| B03 | 2.00 | 1.50 | +26.06 | 310 | −24.93 / −27.25 | 3.46 / 5.92 |
| L04 | 2.32 | 3.33 | +16.43 | 170 | −27.18 / −28.18 | 3.34 / 7.85 |
| S10 | 3.12 | 5.16 | +11.85 | 280 | −32.36 / −35.49 | 7.24 / 13.85 |

All four meet the exposure test. All four have a worse rise by over
1 dB. B01 and B03 retain the old exposed accents but leave A too quiet
before B. L04 loses bass contrast on A at 34.96 s of the source tail.
S10 loses at least one band on three A attacks. Its simultaneous bass
increases from 400 to 2,180 ms. No setting passed.

The 441 and 512 frame callbacks agreed on 14,166,684 frames after the
join, including 13,715,100 frames of real B. All 988,977 compared A
stem frames matched between versions. There was no limiting, clipping
or entry step in B. FFmpeg checked eight equal-musical-context excerpts
at −20.0 LUFS. The receipt for `Luma-Accent-Lab-20261229/pulse` starts
with `4608c6c7125a01dd`.

## Is there a missing hit?

A period extrapolation warned about B01 at 2.48 s on the incoming file.
The original recording has a hit at 1.78 s and the next detected one
at 2.90 s. There is no dry attack at the prediction. The 140 ms
K-weighted level matches the source within 0.001 dB. The dip before B
is a separate result and still rejects that move.

Revisit the stock mixes. Look for three consecutive supported low
onsets on one deck and a missing next attack in either direction.
Check the uncut source on the same clock, the processed parts and
the sum. Require a real attack between two mixed hits at least 1.6
periods apart. Check it in stereo and mono with both 60 and 100 ms
windows every 10 ms. An attack still resolved in a finer view is
evidence against removing a gap.

Of ten warnings on the 40 joins, seven have no corresponding dry
attack. B04 and B09 have attenuated attacks that still resolve in at
least one finer view. F02 has a suppressed attack at 3.36 s but lacks
the preceding low attack needed to show an interrupted sequence.
None warrants a correction for a missing beat.

## Two close low attacks

Six cross-deck candidates on five joins show two low peaks at
20 ms resolution. Require both peaks in all four finer views, 45–150 ms
apart and above −36 dBFS, with a valley of at least 2 dB. Require
each peak on the respective dry and processed side. Exclude an existing
double on either dry source. The earlier shifted S08 check is a separate
control. Its coarse 140 ms double is absent from all four stricter views.

Only S06 and F09 pass. A dominates the first peak and B the second by
at least 17.19 dB on S06 and 5.35 dB on F09. The two peaks on S06 differ by
19.34 dB in the 100 ms stereo view. The difference on F09 is 1.95 dB.
Timing alone cannot tell whether an offbeat belongs to the music.

Try just the exact distance between those peaks. Start the transition
earlier on A. Keep B and the processing on both decks unchanged.
On each source exclude the target neighborhood within 100 ms. Count
reciprocal nearest dry accents within 40 ms on the two clocks. Check
which original pairs survive by source time. The median below includes
all remaining nearest distances in both directions.

| Pair | Move (ms) | Original pairs | Retained | New | Median distance before / after (ms) | Attacks losing a band |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| S06 | 120 | 12 | 0 | 2 | 70.00 / 110.00 | 1 |
| F09 | 100 | 10 | 0 | 2 | 38.46 / 98.46 | 9 |

Both target doublets become a single peak in every view. S06 loses
midrange contrast at 5.52 s on B. In F09 three B attacks at 6.38, 6.62
and 7.54 s on the original lose every previously exposed band. A new
pair at 3.52 and 3.62 s in the blend passes all four doublet checks.
Neither proposed edit preserves the neighboring alignments.

On `12056e8` both stock callbacks reproduced the original mix, stems
and envelope knots. The two block sizes agreed on 6,736,716 frames
after the joins, B matched before and after the peak guard, and FFmpeg
measured −20.0 LUFS on all four matched clips. No clipping, limiting or
new pulse gap was detected. The `beats` result receipt starts with
`09f8acefd7bd011e`. No timing rule qualified for independent testing.

## Entry before A runs out of energy

The four cases without a pulse replay provide a separate test. For
each 400 ms and 1 s window within the blend, measure the earliest time
when A alone drops more than 1 dB below the original mixed minimum for
that same window size. Align B's first marked foreground to the earlier
of these two times. Allow one position only. Estimate the exposure at
the new position using the original maximum B gain within each 100 ms
observation, initially ignoring filter loss. Keep the existing safety
limits and require an additional 160 ms of actual exposure.

| Pair | Wait (s) | Estimated / observed exposure (ms) | Reduction in B mid loss (dB) | First B step (PCM units) |
| --- | ---: | ---: | ---: | ---: |
| B02 | 1.40 | 70 / — | — | — |
| L03 | 2.02 | 130 / — | — | — |
| S02 | 2.53 | 240 / 230 | 16.74 | 1.41 |
| S03 | 1.81 | 160 / 120 | 12.23 | 499.46 |

B02 and L03 did not qualify for rendering. S02 met the exposure goal
but lost high-band contrast on A at 23.70 s of its tail, while the
matched 400 ms minimum fell from −23.04 to −24.49 LUFS. S03 also lost
high-band contrast on A, at 35.52 s. The first processed B frame was
already above the 240 unit limit. This was a defect of the experiment.

Across the four renders the 441 and 512 frame callbacks agreed on
7,186,536 frames including 6,995,142 of real B. All 584,111 processed
A frames matched. Independent loudness was −20.0 LUFS throughout. No
new processing or timing reached playback. The `floor` receipt starts
with `507034506af946fd`.

## Is the abrupt step present in stock playback?

Check the actual joins against the adjacent original samples instead
of comparing the derivative with silence. On A the unprocessed step
can already span 5,948 signed PCM units. On B use the endpoint gain
at the exit, then unity where recovery ends. Keep the two S03 variants
separate. Their first B contributions are 0 and 499.46 units.

All 40 stock joins start with the exact A sample and zero B. At the
exit the largest added step is 0.674 units. The last guarded samples
agree with the unrounded stem sum within 0.496 units. In the seven
cases with a level return, the 2,469,600 recovery frames agree with
the intended gain within 0.501 units. The final step matches B exactly.
No measured transition reached full scale. These checks cover prepared
PCM in this set. They do not establish a universal click threshold.
The `ends` receipt starts with `da99400c453b1346`.
