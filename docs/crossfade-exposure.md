# Incoming gain and overlapping parts

## Can B open a little earlier while A stays intact?

The [ten foreground checks](crossfade-incoming-levels.md) found seven
early leads heavily attenuated even on B alone. They did not distinguish
broadband gain from spectral attenuation. On December 29 a further screen
covered those ten pairs and the [30 gesture baselines](gesture-trials.md).
This was diagnostic reuse of 80 distinct masters. The earlier inventory flagged
34 of these individually as seen. None of the 40 pairings
repeated the 101 recorded pairs in either order. The excluded noise-tail
item and both independent reserves stayed out.

Verify the 441 and 512 frame PCM receipts, separated channels and curve
identities first. Use the same first 400 ms periodic or central mark on
dry B and 100 ms observations every 10 ms. Require 16 supported starts.
A strong rival A has at least −24 LUFS stereo during the event and mid
above −32 dBFS on at least 16 active starts. Measure mid and stereo in
the 500–4000 Hz band. For a useful B window require mid above −41 dBFS,
no more than 9 dB of mid loss and a deficit under 6 dB against A in both
projections. These are level checks. They cannot establish intelligibility.

Screen the measured B contribution by dividing out the existing positive
broadband gains at the exact sample positions. Keep true zeros. This
estimates what could be available at unity with the same processing.
The filter history and peak guard still reflect the original playback.
The estimate cannot replace a new render. A change requires at least
12 dB median B loss and fewer than 16 useful starts. Find the least
flat gain that would satisfy all three conditions at 16 active starts.
Look for an existing gain point at most 1.2 s ahead and no higher
than unity, reached 100 ms into the event. The diagnostic would advance only the
B gain clock and let the original clock catch it before the end.
The 1.2 s limit belongs to this small-move hypothesis.

| First applicable observation | Pairs |
| --- | ---: |
| No dry mark | 4 |
| Mark begins before the retained source | 1 |
| End of the mark crosses into recovery | 1 |
| A below the pressure requirement | 7 |
| Loss below 12 dB or sufficient existing support | 10 |
| Insufficient support even at estimated unity | 9 |
| Required gain first appears beyond the limit | 8 |
| Eligible for an isolated gain advance | 0 |

For example, F01 lost 25.87 dB in mid. At the median sample the B
fader was already within 0.15 dB of unity. Removing the fader in the
estimate still left 25.81 dB loss. In F03 the same estimate reduced
15.72 dB loss to 0.25 dB, yet A was strong enough to leave only six
useful starts. The table gives the eight cases where the gain path
did reach the estimated minimum later on.

| Pair | Required gain (dB) | Best gain within limit (dB) | First adequate point ahead (s) |
| --- | ---: | ---: | ---: |
| B01 | −8.85 | −11.83 | 1.57 |
| B02 | −7.59 | −12.03 | 1.68 |
| B03 | −2.23 | −4.92 | 1.65 |
| L03 | −0.85 | −16.91 | 2.98 |
| L04 | −3.26 | −7.32 | 2.22 |
| S02 | −1.44 | −13.21 | 3.60 |
| S03 | −1.63 | −9.62 | 2.77 |
| S10 | −5.45 | −8.62 | 2.49 |

The screen therefore produced no 1.2 s candidate. It says nothing about
the safety of a larger rearrangement. No gain curve changed. The private
`Luma-Accent-Lab-20261229/opening` receipt starts with `6f155cbce6807ebe`.

## A quieter outgoing slot for an already supported B

Three of the original 30 pairs have a different problem. B is already
strong enough in isolation and A still overlaps its opening. Reapply
the earlier [coverage and timing method](crossfade-incoming-levels.md)
without changing the original cutoffs. A covered observation needs B
at least −41 dBFS and within 9 dB of dry, with A higher by at least 6 dB
in mid and 3 dB in stereo. Count the number of 10 ms observation starts.
These counts summarize overlapping 100 ms windows. They do not measure
the duration of a lost word.

Seek the nearest A slot with at least 4 dB median relief on the covered
starts. Step by 20 ms within 1.2 s, and prefer the quieter slot for a tie.
Leave at least 40 ms of known source after the cut. Allow a single move
on each pair. Require relief of at least 4 dB on the original covered
starts and a decrease of at least 160 ms in coverage over the whole event.
Protect both parts against lost accents, double attacks, worsening
pulse, increased competition and level or mono penalties.

| Pair | Move A earlier (ms) | Mid relief on old covered starts (dB) | Covered before / after (ms) | Simultaneous bass before / after (ms) |
| --- | ---: | ---: | ---: | ---: |
| L06 | 100 | 4.61 | 210 / 240 | 380 / 460 |
| L10 | 280 | 4.15 | 310 / 310 | 1,360 / 1,540 |
| S08 | 80 | 4.68 | 180 / 130 | 540 / 660 |

L06 illustrates the risk of optimizing the old covered starts alone.
A different part of the phrase became covered. L10 lost all previously
exposed bands of the outgoing attack at 36.00 s in the 46 s tail.
S08 gained only 50 ms. The detector at 20 ms resolution reported
two low attacks at 4.50 and 4.64 s in the overlap. The subsequent
[pulse checks](crossfade-pulse-checks.md) did not confirm a double
at finer resolution. Contrast at B's 1.54 s bass attack fell by
11.62 dB even though its own processed level stayed fixed.

All three cached references on `12056e8` reproduced the previous PCM,
stems and knots. Both callback sizes agreed on 10,789,506 stereo frames
after the joins across all six renders. B matched before and after the
peak guard. No new limiting or pulse break was detected. FFmpeg measured
−20.0 LUFS on all six equal-context clips. No move passed.

The short, title-free opening of each B went separately to local
Music Flamingo INT8. It suggested instrumental material in L06 and L10
and a possible voice in S08. This is weak context over 6.51 s. It does
not localize words or prove a preference. The model never selected or
compared the mixes. The private `pressure` result receipt starts with
`8e6852e46ad4898b`. The gain and slot checks leave the current player
unchanged.

## Does the three-band choice hide the first mark in F01?

F01 was the only three-band exchange in the 40 existing examples.
An isolated test on `1128e7f` saved the incumbent just before the
planner chose the spectral exchange and the selected plan from the
same call. Both used the same source positions, 244,609 frames of
overlap and no stretch or recovery. Both gain and EQ changed together.
The selected PCM and two processed parts reproduced the archived
Smart output byte for byte. Blocks of 441 and 512 frames agreed on
1,801,044 frames after each join. FFmpeg measured −20.0 LUFS and
−8.3 dBTP on both matched excerpts.

The first 160 ms of B excluded by both cuts peaked at 19 PCM units.
A periodic mark on dry B started at 210 ms, 50 ms inside the overlap.
It lasted 400 ms. Its source is uncertain. Both plans retained it.

| Measure during the mark | Incumbent | Selected Smart |
| --- | ---: | ---: |
| Median B fader, dB | −15.69 | −0.15 |
| Median B mid loss, dB | 15.74 | 25.87 |
| Median B relative to A in mid, dB | −19.11 | −28.39 |
| Stereo mix over 400 ms, raw LUFS | −13.705 | −13.721 |
| Stereo mix over 400 ms, matched LUFS | −18.119 | −18.130 |
| First sustained mid support, s from join | 3.27 | 3.27 |

Independent band controls account for the difference between nominal
gain and B's actual contribution. In the 500–4000 Hz range all 37
short windows (40 ms) and 31 longer windows (100 ms) failed to expose
B in either plan, including L, R and mono separately. The maximum
absolute change of that band in the matched stereo sum was 0.0871 dB
and 0.0441 dB respectively. Centers were spaced 10 ms apart. Sustained
support here means 16 consecutive 100 ms observations passing the
original checks. Timing refers to the first center in that run.

Other parts of the blend changed. At 2.97 s the matched 25–130 Hz sum
was 7.24 dB lower in a 100 ms window. A's last upper-band accent at
4.947 s lost a median 3.52 dB on A across the original views. The
centered 100 ms raw sum lost 3.39 dB at 4–16 kHz. Contrast across the
original stereo and mono views stayed above 5.6 dB. The next marked
B bass attack at 5.000 s changed by +0.07 dB in the raw 30–250 Hz
sum. All five previously exposed marks stayed supported. The two
positions 53 ms apart describe different bands and do not establish
a double bass hit.

The incumbent already suppressed this entrance. Reverting the decision
would not restore it. The later loss on A deserves caution. No new
curve, selector or listening request follows. The private
`spectral_results` receipt starts with `48435816a23fd1bd`.
