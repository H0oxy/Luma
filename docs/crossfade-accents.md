# Which accents survive an earlier entrance or later exit?

On December 29 the [fixed-clock filter study](gesture-trials.md) flagged
ten of 30 neutral Smart pairs with dry peaks outside the chosen blend.
This follow-up changed the timing of one source. It preserved the
processing, level curves, overlap duration, recovery and playback rate.
All ten comparisons retained the original transition. No new detector follows
from this study.

## Sample and controls

The flagged edges contained 47 dry peaks. On the one pair with both
edges flagged, B10, four outgoing peaks had 350 ms mid-channel waveform
correlations of 0.99 or higher with earlier material. The experiment
moved B alone. It tracked the other 43 peaks across the ten pairs.
This is a check of flagged development examples, with no estimate of
how often the problem occurs across playlists.

The first group included two notes after a quiet second (S01), the
last group of an extended opening (B10) and the end of a pulse and
reply (S10). Five further small groups used different materials.
Choose a target on the dry recording before inspecting the alternative.
For A, keep the last marked event. For a short opening in B, keep
the first one. For a long active opening, use the closest figure
following at least 1.2 s between marks. In B10 that figure began at
7.58 s. Moving the entrance cannot give the very first peak at 80 ms
much gain while preserving the original fader.

Use the smallest shift that puts the target at least 60 ms inside
the region where its nominal gain reaches −6 dB. Round up in measured
pulse periods when the pulse agrees in two halves and a multiple fits.
Otherwise round up to 10 ms or use the entire available margin. B09
ran out of margin. The nominal gain cannot predict the energy of the
other part or the action of the filters.

The isolated test used the cached planner at `393e6f3` on untrimmed
local normalized stereo edges. The original PCM, two processed
parts and envelope knots matched the preceding study byte for byte
on every pair. Click and seek reuse agreed. A clone of each plan
changed only the head or tail frame count for audio processing.
The 441 and 512 frame callbacks agreed through the remaining incoming
recording, including 2,558,444 overlap frames per condition.
The offline variants are diagnostics. They have no new production
preview, queue or device decision.

## Results

A shift on A moves its exit later. A shift on B moves its entrance
earlier. The two level columns give the
quietest complete K-weighted windows inside the overlap after matching
the full comparison excerpts, in LUFS. The excerpts include four
seconds before the join and after recovery. One attenuation per
excerpt yielded −20.0 LUFS in the independent FFmpeg meter for
all 20 files, within 0.1 LU per comparison.

| Pair | Edge | Shift (s) | New exposed times / marked | 400 ms before → after | 1 s before → after |
| --- | --- | ---: | ---: | ---: | ---: |
| S01 | B | 1.40 | 0 / 2 | −23.3 → −29.5 | −22.0 → −26.2 |
| B10 | B | 4.40 | 1 / 12 | −22.6 → −24.5 | −20.5 → −24.1 |
| S10 | A | 5.64 | 6 / 6 | −32.4 → −38.4 | −27.7 → −35.0 |
| B05 | A | 5.10 | 2 / 4 | −24.1 → −27.4 | −23.4 → −23.5 |
| S04 | B | 1.64 | 0 / 1 | −24.1 → −27.0 | −22.7 → −25.3 |
| B04 | A | 3.52 | 0 / 3 | −23.9 → −24.3 | −21.8 → −22.9 |
| S09 | B | 3.30 | 1 / 2 | −23.1 → −39.7 | −21.6 → −32.2 |
| L04 | A | 4.60 | 9 / 9 | −27.2 → −27.7 | −24.8 → −26.6 |
| B09 | B | 1.25 | 0 / 2 | −27.0 → −26.8 | −24.9 → −26.1 |
| B08 | A | 2.50 | 2 / 2 | −21.6 → −23.4 | −21.0 → −22.6 |

Of 43 omitted times, 21 became exposed in at least one band. Only S10,
L04 and B08 exposed the target with a supported reply or preceding
accent. All three worsened the low-level check. On L04 the duration
of centered midrange competition also grew from 720 to 900 ms. On S01
moving the first note into the overlap still left its lower mids up
to 11.7 dB below A across observations. On B05 all four omitted events
had waveform correlations above 0.99 with earlier samples. Restoring a
repeat is an artistic choice.

Four alternative blends weakened at least one previously exposed attack.
Two increased the mono deficit. Two increased the duration or longest
span of centered competition by at least 120 ms and one did so for bass.
No new resolved cross-deck double bass hit or missed confirmed pulse
passed the conservative flagging conditions. Some recordings had
insufficient low hits for either check. This cannot establish rhythmic
continuity by itself.

## Measurement boundaries

Each exposed time needs support in the same band across 60 and 100 ms
Hann windows, centered at the mark and ±10 ms, in stereo and mono.
Require the dry band above its floor, the wet part within 6 dB of
that floor or higher, within 6 dB of the competitor or higher and
the sum at least 1 dB over the competitor. Require a rise of at least
1 dB from a preceding local minimum in both the dry signal and sum.
The absolute floors were −39 dBFS at 30–250 Hz, −41 dBFS at 250–500
and 500–4000 Hz, and −45 dBFS at 4–16 kHz. Previously exposed peaks
were compared on their own source clocks, before and after matching.
Short level movements, clipping, limiter action, true peak, pulse,
bass and middle competition and mono loss were checked separately.

The auxiliary local Music Flamingo INT8 run described three dry excerpts
and six individual 6.51 s mix windows without titles or variant labels.
Each mix pair had a separate loudness match in stereo and mono. Several
answers hit the 52-token limit. The descriptions of speech, instruments
and rhythm could not establish the presence or loss of a particular
word. Center energy can come from an instrument. Neither the model nor
the signal checks supply a listener preference.

The local evidence in `Luma-Accent-Lab-20261229` includes the method,
per-event tables, callback receipts and model resource traces. The
diagnosis receipt begins `7d18c09a930effca` and the outcome receipt
`b3675ee7208e18df`. The independent control pairs of the earlier
study have not been opened. No recording is part of the repository.
