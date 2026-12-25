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
  Using two independently measured grids, rank overlaps near 4, 8, 16 and (when both bar phases are supported) 32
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

## Spectral handoffs

The reference recording illustrates 2-, 4- and 8-bar overlaps with
a narrow central bass exchange. Broad volume faders can remain open
while low-pass/high-pass sweeps carry the change. It also contains
large natural level drops; the player must not copy those blindly.

After normal timing and bass selection, compare the selected overlap
against a filter-led arrangement with near-unity faders and a real
three-band arrangement. Use the already verified incoming attack for
a 75-220 ms low-band transfer, then cross the mids and highs over
longer, independent intervals. Without a verified beat, compare only a
gentle three-band candidate on the existing cue, using 380 ms for bass;
do not claim a tempo match. A restrained candidate keeps the existing faders and filters if the
full arrangement is unsuitable. Its complementary 170 Hz two-pole
high-pass improves isolation of the inactive bass rather than relying
on the old single-pole split. Retain the previous plan on protected
vocals, explicit references, loops, unstable input, or insufficient PCM.
The final dry samples and incoming gain recovery remain unchanged.

Compare the actual stereo render. Evaluate bass overlap, the summed
stereo low-band dip, listening-band loudness steps, upper-band foreground
movement, competing midrange and peak. A potentially useful candidate
can share one bounded local power correction across both parts, using
the already measured reference as the target; re-render it before
acceptance. This is automatic and adds no device-thread analysis,
new decoder, queue entry or mode switch. The graph shows the applied
mids and highs when those independent controls are active.

The ordinary automatic planning ceiling stays at 12 seconds. The
musical search alone may use up to 18 seconds from the already buffered
PCM for a 32-beat candidate with a downbeat supported on both sides.
A longer candidate still has to pass post-stretch attack verification
and the actual render quality guards. Do not expand download or
decoder reserve just to search a longer transition. The final plan,
including the selected bands, is retained by the existing prepared-pair
cache and is eligible for the same seek reuse.

The optional local library test reads the existing MP3 files and computes
the same integrated loudness gain and decoder filter as the fixed-gain
player. It compares the previous and current planner on the same pair,
prints only numeric metrics and does not play or modify source files.
Set the folder and numbered pair list using `LUMA_SPECTRAL_LIBRARY` and
`LUMA_SPECTRAL_PAIRS`, and run
`cargo test --locked --release --bin luma spectral_local_library -- --ignored --nocapture --test-threads=1`.
Decoder child windows remain hidden on Windows.

Final comparison (2026-12-25, optimized build, local normalized MP3s):
14 pairs from the two supplied playlists passed the source-frame, peak
and level-step guards. The narrower bass-only arrangement won on one
pair (0047 to 0048 in the reference playlist): weighted competing bass
fell from 0.79 to 0.66 seconds-equivalent and the level cost moved from
1.59 to 1.62 dB. The other 13 kept the previous plan; the full filter-led
and three-band candidates were not accepted on those particular local
recordings. The generated independent-band fixture selected the full
three-band path (2.77 to 0.30 seconds-equivalent of shared bass, and
2.79 to 1.61 seconds-equivalent of overlapping midrange; level cost
0.02 to 0.13 dB). The measured additional planning time on these local
pairs was approximately 0 to 78 ms, once per prepared pair. These
are numeric comparisons, not a listening test or a claim that the
reference's exact mixes have been reproduced.

## Musical entry landmarks

A verified local personal-to-personal pair can compare the ordinary
prepared plan against later structural entry candidates. The existing
41-second background decoder window already supplies the context; the
normal 29-second live standby allocation is unchanged. The cache file
owns one compact 10 ms feature and landmark index at its exact fixed
gain, including a negative result. Eviction or a changed gain invalidates
the index; it stores no audio beyond the existing media cache.

Look for sustained bass/energy entrances, supported bar boundaries (including stable repeated passages) and
a possible lead entrance. Independently check up to three overlapping
local pulse windows, and up to four local windows around independently
measured spectral changes, so a change of metre in an opening cannot
become a fictitious global rhythm. Keep the strongest eight rhythmic
landmarks and four independent energy landmarks, with at most one
additional distinct later bass entrance in each index. A bass share
increase with sustained low-band energy can identify a compressed drop
even when the overall RMS barely rises. Use four-, eight- or
sixteen-beat pickup windows (32 beats only with supported bar starts and
the existing 18-second ceiling), compare incoming and outgoing
accent patterns and verify alignment against the actual stretched PCM.
The decoder starts before the selected landmark; the low-band handoff
can meet the drop while the existing lead envelope protects a likely vocal
entrance. These are signal heuristics, not lyric or stem recognition.
A landmark can also be reached from the existing entrance without
skipping any extra music. Only personal tracks can shorten a repeating or consistently quieter
pickup, at most 30 seconds or one sixth of the incoming recording.
A confirmed earlier lead blocks extra cuts. An ambiguous prominent
centre is not proof of an instrument or vocal: only a much stronger
sustained spectral entrance may reach comparison, and it must improve
the measured dry-shoulder level difference by more than 1.5 dB. This
personal-track DJ operation can omit quiet sung introductions. Viewer
requests do not acquire this extra cut policy.
Normally keep the outgoing end of the incumbent; a bounded weak runout
may be compared as described in [cue and filter trials](crossfade-cues.md).
Protect the one-third overlap budget and reject insufficient context or a
worse mixed result. When both tonal
windows contain reliable pitch evidence, reject a substantially more
dissonant candidate as well.
Rank the centred search cheaply and attempt at most four timing
candidates, rendering at most two. One additional whole-bar candidate may
be rendered after those attempts. When evidence is weak or the rendered
comparison does not improve, keep the already prepared transition.

The prepared result carries the original source entry and musical cue
timestamps on the same timeline; the active graph draws the cue and
labels the reason separately from the actual playback start. A natural
handoff may read beyond the ordinary standby limit only for a matching
verified local plan, using the existing decoder. A materially late
musical handoff is abandoned rather than skipping the opening into a
misaligned transition. Requests, resumed tracks, explicit references
and disabled gapless retain the existing protected policy; no additional
musical cuts are introduced for viewer requests.

Verification uses generated pulses and the optional existing local
decoder regression (`LUMA_CUE_SCAN=1` with `LUMA_SEEK_LIBRARY` and
`LUMA_SEEK_PAIRS`). Only numeric timings and selected cue locations are
printed, not audio.

On the generated 41-second prefix, the incumbent began at 0:00. The
extended plan began at 0:22, aligned its bass handoff to the measured
0:26 drop, retained the incumbent's ending, and reused the same cue after
a seek. The early-drop fixture retains its original start. A separate
fixture checks a local tempo change and one checks prior lead protection.

In the final debug run on local pairs 0015-0016 and 0023-0024 of the
supplied Random-Songs-500 folder, the incoming cue index took 135 and
214 ms respectively. Both retained the existing plan rather than
accept a weaker musical cut, and reuse after a seek took approximately
12 ms per pair. Earlier checks of three other local pairs also retained
the incumbent. This is a conservative signal-based comparison, not a
claim that the newly selected cue is audible on every recording.

## Reference comparison with actual rendered audio (2026-12-25)

The supplied desktop recording was inspected locally. Compare source
anchors using repeated short waveform correlations, not the absolute
recording clock or absolute recorded loudness. The examples demonstrate
multiple styles rather than a single preset:

- 01:47.09, 130 to 136 BPM, two bars: the incoming source enters near
  27.01 s, with a large sustained low-band entrance around 28.35 s.
  Both displayed faders are high, but the outgoing source actually
  dominates until the middle, followed by the incoming source.
- 00:56.18, 148 to 148 BPM, four bars: a strong incoming bass attack
  occurs near 13.17 s of the source, only about 30 ms after the
  displayed transition centre.
- 00:24.20, 120 to 117 BPM, eight bars: a long filtered overlap,
  with the incoming source starting around 12.29 s.
- 02:59.30, 180 to 184 BPM, four bars: the source pickup is only
  about 2.71 s. Its recorded level change is deliberate, so matching
  a single fixed loudness curve would be inappropriate.

The algorithm does not store any of these positions, titles or tempos.
It independently measures the actual decoded recordings and compares
local rhythm, spectral changes, adjacent listening-band level steps
and the longer dry-shoulder level difference. A candidate may have
original-speed playback when the two clocks cannot be verified.
Only with a clearly better shoulder difference, controlled small
local steps and limited foreground competition may a slight increase
in overlap be allowed. The previous confirmed mix is the fallback.
A moderate high-pass spectral candidate keeps most of the incumbent
fader curve instead of forcing both sources to full gain, and is
accepted only by the existing actual-render guards.

The offline `render_local_pair` test can now use `LUMA_PAIR_DEEP=1`
to rehearse the same background candidate path as a verified local
queue. It writes the resulting PCM and report into a user-authorized
local test directory and verifies exact continuation of the incoming
source. It does not open a playback device. Numerical comparisons
below combine cue and mix changes, not a controlled claim about EQ
alone; no subjective listening rating was available.

Final local render results, with the same fixed normalization on each
before/after pair:

| Pair | Ordinary entry | Chosen entry | Overlap | Reference entry |
| --- | ---: | ---: | ---: | ---: |
| 0026 to 0027, new supplied MP3s | 0.63 s | 26.87 s | 3.52 s | about 27.01 s |
| 0019 to 0020 | 0.17 s | 10.05 s | 6.50 s | about 9.92 s |
| 0036 to 0037 | 0.00 s | unchanged | 8.52 s | about 2.71 s |
| 0009 to 0010 | 3.75 s | unchanged | 5.63 s | about 12.29 s |

For the first pair, the seven-window broadband range decreased from
5.61 to 2.63 dB, and the low-band range from 18.47 to 5.26 dB. The
before-to-after low-band loss decreased from 16.85 to 1.53 dB; the
reference loss was approximately 1.7 dB. The confirmed new cue is
28.37 s. The selected mix did not verify beat synchronization; it kept
both source clocks at their original speeds. The high-pass and
cue-anchored alternatives were compared at that same selected window,
but a worse measured low-band dip or other quality guard correctly
rejected them. Filter settings are not copied from the recording.

For the second pair, the new cue is 13.05 s; the actual summed low-band
attack around the independently measured incoming 13.169 s event rose
by approximately 6.70 dB over adjacent 120 ms windows, compared with
about 6.68 dB in the reference. The mixed source is not declared
tempo-matched. The dry-shoulder level difference improved from
2.01 to 1.13 dB. Refusing a more excessive filter can preserve the
attack rather than artificially flattening it.

Two held-out local pairs (0015 to 0016 and 0023 to 0024 in Random-Songs-500)
were preselected before freezing the scoring rules. Neither exact
recording was used for this reference tuning. Both kept their existing
entries (0.00 and 4.00 s), and the prepared pair survived decoder seek
revalidation in 18 and 12 ms respectively in a debug run. Their one-time
landmark indexes took about 221 and 244 ms. These checks are finite
examples, not a proof of identical subjective audio on every song.


### Compare a subsequent musical event

The normal candidate search can spend multiple attempts on different
lengths at one event. Preserve its confirmed result, then compare at most
one additional valid entrance at least 1.25 seconds after its musical
handoff and distinct from all already composed candidates. The follow-up
uses a maximum of two rhythmic composition attempts, then the existing
unmetered fallback if appropriate. It uses the same cached incoming
features and already decoded prefix. No additional ending trim is
permitted in this second pass. Earlier lead protection, prefix safety,
duration limits, actual PCM timing, verified rhythm and harmony guards
still apply. An unmetered follow-up may keep the existing overlap and
source entrance when the later musical event is between 32 and 72 percent
of that window. The bass pivot may coincide with the measured event
without inventing a verified beat lock. The already selected plan remains
the comparison baseline.

The final 15 local-pair comparisons (three batches of five) retained
identical callback PCM, source clocks and rhythm decisions. One additional
valid landmark at 16.46 seconds was composed and auditioned; the measured
level step and required later entrance made it worse, so it was rejected.
The new synthetic tests verify a distinct later candidate, a bass-share
drop at constant full-band RMS, and a later handoff inside an existing
eight-second overlap without further opening trim. There is no demonstrated
audible improvement on the real sample yet. Median end-to-end render time was 549 ms before and 556 ms after (not isolated planner time).


### Compare natural dynamics and phrase context

The dry incoming source and the actual rendered stereo contribution now
provide evidence for a sustained bass event. Check short before/after
windows and the next 0.8 seconds. Credit only a simultaneous positive
level change that the dry recording supports, not an artificial dip,
overshoot, isolated kick or competing low end. The measured foreground
transfer may receive bounded credit when the dry musical change alone,
at the preceding effective channel gains, explains it. Peak, foreground
collision, rhythm, safe source ranges and continuity remain independent
guards. Unknown evidence receives no credit.

Compare confident pitch-class distributions from the measured bar (or a
bounded 3-second passage) immediately before and after the overlap. This
is a small soft preference for tonal continuity in the ordinary DJ and
deep cue comparisons, not a key guess or a forced match. If either body
has insufficient tonal evidence the preference is neutral.

For a verified cached personal pair, one additional candidate can align
the incumbent bass exchange to a sustained incoming drop already inside
25-75% of the overlap, keeping the original source clocks, main faders,
filters and bass splitter. The cut curves blend 70% of the early
complementary exchange into the incumbent. A verified rhythm must retain
its measured grid. The candidate must demonstrate actual source drop
support and improve the measured stereo mix without an excessive level
step, foreground jump, bass overlap, dip or peak.

Across three iterations on the same 20 local pairs (four batches of five,
including five distinct held-out previously prepared pairs), the final
version kept identical callback PCM and all source clocks and six
confirmed locks. The comparator found 11 supported natural-drop assessments
in eight pairs; one additional bass-cue candidate was auditioned on nine
pairs and none passed the guards and improved the score. Median complete
offline render wall time on the final comparison was 532 ms before and
556 ms after, not isolated callback or planner timing. Synthetic tests
also exercise the actual callback, a sustained source rise, an artificial
gap, double bass, and a manufactured foreground swap. No audible
improvement on these recordings has yet been established and the
build was installed in the portable distribution after passing both packaged smoke tests.
