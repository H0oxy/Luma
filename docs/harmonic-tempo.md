# Tempo verification in smart mixes

## Unstable estimates at the join

**Symptom.** Repeated accents three eighth notes apart could pull
autocorrelation toward a different tempo. A recording could receive
conflicting values on the playlist and at playback, or a long overlap
could be synchronized to incidental hits.

**Cause.** The most prominent full-band attack need not follow the beat.
Counting hits within a regular grid can favour a busy passage even when
those hits are scattered across the phase of the proposed beat. A vote
from another part of the track can also conceal a tempo change.

**Fix.** Playback and playlist analysis share the detector in
`audio/crossfade/analysis/pulse.rs`. Measure 10 ms changes in the
complete signal, its bass and its upper frequencies. Compare the phase
of their attacks on the beat, eighths and sixteenths. Search a coarse
60–200 BPM range and refine candidates to 0.1 BPM. A replacement grid
requires support in two bands and actual anchors across the passage.
Leave an established half-time or double-time grid alone. With enough
observations, reject even a dense prior estimate when neither the
combined attacks nor a single band corroborates it.

The playlist analyzer in `engine/harmonic/analysis/tempo.rs` works on
8 kHz mono. At each end, inspect the nearest 12 seconds of usable music.
If the pulse is uncertain, try up to 24 seconds at the same endpoint.
Very short clips retain the shorter playback test.

- On longer clips check the effective number of attacks multiplied by
  the sum of squared phase concentrations at the three subdivisions.
  Require a value of 12 locally, or 6 locally and 12 on the wider
  passage. Try offsets of ±0.4 BPM to allow for rounding.
- Keep a vote from a ten-second window only in a tempo family supported
  by at least one edge. Allow half and double time. A lone unsteady
  estimate is insufficient for the whole recording.
- Use the resulting tempo on an unresolved edge only with evidence from
  that edge. This does not mark its grid as steady. A quiet or uncertain
  ending can still have a valid cut estimate and a level profile.

## Interior tempo

**Symptom.** Some recordings have a long opening and closing passage
without reliable attacks. Sorting these by a guessed local BPM can
produce two abrupt tempo changes. The main section can still be regular.

**Fix.** On tracks at least 72 seconds long, allow a separate check
only when both edge profiles exist and all three tempos are unknown.
Read seconds 24–48 from a complete local file. A fresh reader handles
MP4 files whose demuxer accepts a seek after EOF but returns no packets.
A failed second read leaves the existing edges intact. The range scan
never requests the middle. At playback, summarize the same section just
before the circular tail starts overwriting it. Retain the rises of
three log level envelopes at 100 Hz, under 29 kB. Search only after a
complete play. No interior audio is saved.

Compare the phase of the rises at 60–400 pulses per minute. Require a
second band to agree and both halves to confirm the pulse independently
within 1.5 pulses per minute. Fold rates above 200 down one octave.
Use the result only as a track-wide estimate for ordering. Never change
the edge tempos, imply a matched beat or move a cue on this evidence.

Tests cover a tempo change in the middle, a flat passage, partial packets,
restart and range-only analysis.

## Updating cached measurements

**Symptom.** An older row with both spectral and shape measurements
appeared complete, so its original tempo was never reconsidered.

**Fix.** The private profile has a `measurement_version` field. Missing
values deserialize as zero. They remain valid for sorting and immediate
reuse across playlists. The first complete playback that can measure
both ends updates the profile in the background. Interrupted playback
cannot erase it. No playlist-wide download is scheduled on upgrade.
Revision 1 covers both edges. Revision 2 records an interior tempo
attempt, including a negative result, to avoid repeating the same work.
Revisions 5/6 remove the DC offset from pitch-analysis windows and keep
previously measured edges when learning only the interior tempo. Older
profiles stay usable until naturally upgraded during playback.

The separate `mix_version` on a playlist controls its [ordering](harmonic.md).
After the initial upgrade of enabled mixes, new measurements affect the
next sort. A row is never moved in a playing queue just because its
profile was learned.

## Additional routes for short lists

For lists of up to 64 measured tracks with more than seven movable
entries, compare two additional starting orders. Fold octave-equivalent
tempos together, then visit them in ascending and descending order from
the anchor. The usual refinement and directed edge costs decide whether
to keep a change. Preserve the fixed prefix and the relative order of
identical profiles. The extra passes are skipped on longer playlists.

## Long lists

The boundary search can examine at most 64 difficult joins at once.
Above 128 measured songs another refinement pass can address gaps that
were not among the first candidates. Run the existing insertion, window,
exchange and reconnection steps once more without another greedy search.
The first track and the protected opening pair remain fixed. Shorter
lists keep the original pass count.

## Reopening a saved mix

The completion marker used to be lost on exit. The first toggle after
restarting could send every unmeasured row back to the scanner, even
after a successful ranking upgrade. At startup, reconstruct the original
slots of each enabled playlist in a temporary vector of references.
Use those slots and the current settings to rebuild its in-memory marker.
Turning a mix off restores the same sequence. A match on the next toggle
uses the latest saved measurements, including updates from playback.
No failed lookup is stored as a profile. No proxy information is written
to the playlist.

An enabled mix from an older version counts as complete if at least
two saved rows still have useful measurements. Adding or removing a
track or filling in a missing duration sets a private `mix_pending` flag.
Ordering incomplete data while another list owns the scanner also sets
it unless these exact inputs have already been scanned. A ranking
upgrade preserves the flag. On the next normal enable, these lists can
retry missing measurements. A title change alone has no effect.
Closing with the mix disabled also allows retries on a later launch.

A version upgrade previously used the already mixed sequence to break
ties. Toggling the mix could therefore choose other neighbours without
any new measurements. Preserve the existing first measured song and
order all remaining candidates by original slot before optimizing.
Keep unmeasured rows in their original relative order at the end.
With the same anchor and profiles, a refresh and a fresh enable now
produce the same order. A running track keeps its playback position.

Regression tests cover two restarts across a ranking upgrade with one
unmeasured row, edits, a site change, ties after a ranking upgrade and
a second list using saved measurements while the scanner is busy.

## Verification

The shared detector tests cover dotted accents, half time, short runs,
a dense false match, coincidental hits and changing tempos. Playlist
tests keep unrelated pulses on opposite ends separate. The persistence
test `cached_tempo_is_usable_until_one_complete_playback_upgrades_it`
loads an earlier row, completes a playback and verifies the updated
measurement after a second restart.

## Uncertain half-time exchanges

An eight-beat window lasts six seconds at 80 BPM and three seconds at
160 BPM. Two steady grids let the orderer compare eight beats of the
slower side with sixteen of the faster one. A replacement tempo can be
supported by attacks without establishing which window to trust.

Previously, the ordinary short-window preference still applied in the
uncertain case. With a quiet slow edge at 20% of its sustained level,
a fast edge with 20% and 100% in its two windows cost 3.301. Swapping
the fast observations cost only 0.695. The apparent advantage came
from the three-second window even when the six-second window predicted
a simultaneous dip.

When the faster window choice reverses the sign of the handoff score
and either predicts an energy dip, use just the dip seen in both.
An estimate shared by both windows still counts against a transition.
Other rows retain their existing timing and energy evidence. This
uses the same half-power midpoint estimate and score weights. It
does not change playback, seek positions or the saved profile version.

The regression covers both directions, one or both uncertain grids,
agreement between windows and a second example with a 40% slow edge.
At 50% and 87% on the faster side, both windows predict a dip. Their
order must not turn it into a bonus. See the [complete sequence
checks](album-transitions.md#weak-pulse-comparison).
