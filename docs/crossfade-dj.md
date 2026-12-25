# Bounded musical timing comparison

Smart crossfade retains the previously selected and processed plan as the
reference. A second, automatic comparison uses the already decoded edges
of the current and next recordings; it creates no new mode, setting, media
request or queue entry. The existing normalized cached-pair preparation
stores the winner. The live planner can also compare candidates when at least
three seconds of audio remain ahead of each proposed handoff. A protected
entrance, verified phrase/drum handoff, loop, explicit reference, late standby,
invalidated pair, or disabled gapless trimming retains the existing path.

- Infer a possible four-beat bar only from repeated, distinguishable accent
  patterns. Uniform pulses and ambiguous bar phases remain unmetered.
  Using two independently measured grids, rank overlaps near 4, 8 and 16
  beats. A single coincident transient is insufficient. Verify the resulting
  PCM after any pitch-preserving stretch: at least three corresponding
  attacks, spanning a third of the overlap, with two thirds of the measured
  attacks supported, median error no more than 20 ms on the 10 ms grid.
- When reliable tempos are incompatible, try a short rhythm relay (around
  2.5, 4 or 5 seconds). Hand off the low frequencies at the incoming attack,
  keeping the previous and next audible beat interval regular. Do not mark
  the pair synchronized or stretch its source. Existing half/double-tempo
  decisions are not overridden.
- For local melodic competition, calculate a compact pitch-class fingerprint
  in each half-second block of the union of the possible overlaps. This is
  a soft semitone/tritone conflict measure, not a key or vocal classifier.
  Insufficient tonal evidence is unknown, not an improvement. For sustained,
  unmetered tonal material, compare shorter constant-power transitions
  without inventing rhythm or sacrificing either source edge.
- These alternatives keep the reference's verified source cuts exactly.
  Rank cheaply, then render no more than two alternatives through the
  actual stereo mixer and compare them to the reference. An additional
  power-preserving foreground adjustment may be tried once on a promising
  contender and on the winner. Require an improvement in the combined
  rhythm, harmony, stereo contribution and level score. Reject a worse
  peak, excessive 400 ms/1 s loudness step, or a more abrupt/conflicting
  foreground exchange. A smoother sum alone is not sufficient.

The report labels an accepted decision as phrase-aware, rhythm handoff,
or reduced melodic clash; it never exposes separate settings. A late
fallback drops these labels and the synchronization measurement. These
are deterministic audio heuristics, not a claim that arbitrary lyrics,
metre or harmony can be understood perfectly. The original Smart path
remains the fallback when the new evidence is weak or the stereo result
does not improve.

Targeted synthetic tests cover repeated accent confidence, compatible
and incompatible rhythmic clocks, actual PCM synchronization, unknown
pitch, conflicting unmetered tones, the real two-track mixer, dry
continuation, reuse of the prepared pair, and stale report removal.

A single optimized Windows run on synthetic signals measured the original
plan at 23.6 ms and the new full plan at 54.0 ms for the unmetered
conflicting pair (5.0 s reduced to 2.5 s). The separate DJ pass selected a
3.037 s rhythm relay in 53.1 ms for an intentionally long, incompatible
baseline. These are CPU-side fixture timings, not a guarantee of
provider or real-track latency. The existing offline cache test measured
1,000 marker reads in 57.5 ms in a debug build; snapshots did not rerun
the planner.

## Defined bass handoff

After choosing the musical window, compare a narrower complementary
low-band exchange at the existing cue. Finish at the incoming attack
when the accepted rhythm supports it (roughly 36% of a beat, bounded to
75-220 ms); for an unmetered exchange the proposed width is 380 ms.
The main volume and source clocks are unchanged. Apply equal-power low
gains without boosting either source. Existing voice/loop/reference
protections remain in effect.

Keep the alternative only when the actual filtered stereo parts show
less simultaneous low-frequency energy without an excessive bass dip,
listening-band level step, peak, foreground jump or collision. The graph
labels a winning adjustment as a defined bass handoff. If the original
exchange is already clear, do not add another render or effect.

In a generated two-tone/bass fixture, the weighted shared-low measure
fell from 2.07 to 0.92 seconds-equivalent; the level cost rose from 0.03
to 0.15, within the comparison guards. This measures a synthetic fixture,
not listening preference across all music.
