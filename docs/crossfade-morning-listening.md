# Morning listening results, 28 December 2026

One listener compared ten blind X/Y excerpts. The order and control came
from the private Luma XY Morning key. The vote arrived after the six
development cases in the [entry study](crossfade-entry-evidence.md)
had been closed. None of the twenty sources in that study is the
outgoing a02 recording. No audio was rendered again for this record.

| Number | Pair | X | Y | Answer | Preferred version | Comparison |
| --- | --- | --- | --- | --- | --- | --- |
| 01 | b05 | position_00 | natural | Y | natural | Recorded dynamics |
| 02 | b01 | position_00 | base | Tie | — | Relative placement |
| 03 | a04 | intact | base | Y | base | Ordinary Smart over the preserved alternative |
| 04 | b03 | position_00 | natural | X | position_00 | Smooth fade over recorded dynamics |
| 05 | a02 | intact | base | Tie | — | Unusual outgoing ambience |
| 06 | b08 | base | position_00 | Y | position_00 | Relative placement |
| 07 | eq12 | smart | local_eq | Tie | — | Local equalization |
| 08 | b02 | natural | base | X | natural | Position and overlap level both changed |
| 09 | a07 | base | entry | Y | entry | Retained quiet introduction |
| 10 | b09 | position_00 | base | X | position_00 | Relative placement |

The reference is `position_00` in 01 and 04, `smart` in 07 and `base`
elsewhere. Across heterogeneous comparisons there were five choices of
the alternative, two of the reference and three ties. A tie records equal
preference. It does not establish that the sounds were indistinguishable.

### Implications for entry research

The alternative placement won twice with one tie in 02, 06 and 10. Those
experiments changed the timing of B relative to A by returning part of
A's ending. They cannot establish that cutting more or less of B would
produce the same result. The listener also preferred preserving a quiet
entrance in 09. The other opening treatments gave a reference choice
and a tie. The two controlled dynamics comparisons split. The result
in 08 cannot isolate timing from level. Keep the historical votes and
the frozen measurement criteria separate. Do not tune a detector to an
individual recording or promote an effect on these counts.

The listener liked the chosen alternatives and would like them made
available when appropriate. For adaptive selection, prioritize the five
preferred alternatives on different recordings. Preserve the controls
in 03 and 04 as counterexamples. Require a transferable reason to switch,
an identifiable event in the delivered mix and no new losses. Keep the
previous choice if evidence is missing. The listener considered the ties
likely to reflect poorly chosen examples. Future comparisons should use
different, more diagnostic passages, especially for EQ. A new listening
comparison still needs its own fixed selection and evaluation.

### What the two opening choices actually changed

The private key identifies the exact audition and the event used to
cut each excerpt. All four exports measured −23 LUFS integrated.
For a07 the selected file was the second, earlier-entry diagnosis.
The plain intact alternative in the original accent table was a
different render. Timing here uses the excerpt's actual start.

| Pair and version | Start in B | A end trim | Overlap | Processing | Event in excerpt | Excerpt length |
| --- | ---: | ---: | ---: | --- | ---: | ---: |
| a07 base | 9.750 s | 11.090 s | 8.219 s | swell | 5.770 s | 19.150 s |
| a07 entry, preferred | 0 s | 11.090 s | 5.625 s | smooth | 18.114 s | 31.494 s |
| a04 intact | 0 s | 0 s | 5.000 s | plain | 9.174 s | 23.520 s |
| a04 base, preferred | 1.020 s | 3.500 s | 4.000 s | release | 5.654 s | 20.000 s |

On a07 the initial relative trim passed a confirmed attack at frame
3871. Thirteen of nineteen supported marks passed the exposure check in
the preferred version, beginning at 3.56 s. The first remained weak.
The marked low arrival at 11.520 s in B moved from inside the crossfade
to after it. The saved 100 ms stereo sum in its band rose from −49.52 to
−11.57 dBFS. Applying the listening excerpts' respective gain adjustments
gives an estimated 36.03 dB change at that event before final encoding.
The 40 ms change after the same adjustment was 32.90 dB. These values
come from the voted pair's own measurements.

On a04 the full-band marker at frame 46756 and the supported middle-band
attack at frame 47285 both came after the original 44982-frame start.
Restoring the edges gained no earlier confirmed attack
and introduced closely spaced low hits. Keep such a case on the original
path. Both comparisons changed more than one variable, including excerpt
length. They cannot isolate the listener's reason. The private timing
receipt begins `6be16eb018b40378`. The corresponding band measurements
and separation of initial markers from supported events begin
`b4ebceb2c52878b7`.

The last four one-second windows of A in a07 have low-band power
9.4–10.2 dB below their three-band sum. A stays present through all
four windows. It does not fade monotonically. In the preferred a04
control, A declines but the low band stays within 1.1 dB of the sum.
Both b03 renders already start B at zero and show no energy in the
last four seconds of A at preview resolution. A falling overall level
alone would select the wrong example. Look for an actual lost phrase
and room in the shared bands. The private receipt `f76b401a3fcddbe8`
uses the saved eight-bit preview within each render. Its scale varies
between renders and a zero bin cannot prove digital silence.

### Future sampling

Exclude **the outgoing a02 recording** from general comparisons, including
a new pairing or a renamed copy. The source fingerprint begins
`066da130249ecff7`. The listener described the ending as
surf or similar noise. That is a listening observation with uncertain
source identification. The original remains intact. A dedicated study
of nonmusical tails could examine an earlier exit separately. Keep the
tie in this result.

The private receipt `target/lab/entry/morning.json` holds the recording
identity, source and edge fingerprints, the original comment and the
decoded responses. The private key SHA-256 begins `13f69c1d9f01bc0e`.
The receipt begins `9ddb35d1e09165af`. The client-facing audio and key
remain outside version control.
