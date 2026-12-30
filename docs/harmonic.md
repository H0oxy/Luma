# Playlist analysis and harmonic ordering

Smart mix is a switch on a personal playlist. Enabling it analyzes and
reorders that list in place. Disabling it restores the original order.
The current song keeps playing and its successor follows the selected
order. Viewer requests and the selected playlist stay unchanged. Renaming
a playlist or updating track metadata keeps the job. Publication checks
the URL sequence and applies the permutation to the latest rows so new
titles and durations survive. Changing the sequence cancels publication.

Smart mix uses saved measurements and available local files by default.
With fewer than two usable tracks it keeps the original order. Playback
can supply more measurements. For lists of up to 50 tracks choose
**Limit analysis** to see the same scope controls as on longer lists.
Choose all tracks, a track count or fractional hours. Include at least
two tracks. Unknown lengths use the known average or four minutes.

The local estimate runs outside the playback lock. It separates deferred
rows from new scans. **Include link analysis** shows how many additional
recordings are eligible. It changes only the estimate until the user
starts analysis or Smart mix. A new draft or a retry needs a fresh choice.
The estimate starts at 2 to 12 seconds per new scan and then follows
the measured rate. A failed estimate can be retried in the playlist.

**Start analysis** fills gaps in the first N visible rows without changing Smart mix or order.
With 100 measured rows among 500, selecting 500 needs at most 400 new scans.
The meter stays visible while waiting for playback or local files. Cancel, edits, a new job or restart end the wait.

The playlist file keeps a permutation in `original_order` only while the
mix is on. Each entry maps one playing slot to its original position.
Loading verifies its length and rejects duplicates and out-of-range slots.
The library API exposes only `smart_mix: true` and the current sequence.
Removing a track adjusts its neighbors' original slots. Additions go to
the end of both orders. Switch off before shuffling or dragging tracks.
Earlier versions' separate mixes remain independent playlists.

The private playlist file records `mix_version` (currently 5) alongside `original_order`.
On startup Luma refreshes enabled mixes with an older or missing version,
one playlist at a time. The background task uses saved profiles first and
row annotations second. It never opens a decoder or requests a recording.
It skips a changed track sequence or a disabled mix and stops on a library
write error. A list with fewer than two measurable songs stays pending.
The new permutation is composed with the saved one so switching off still
restores the user's sequence. A successful save prevents repeat work on
the next launch. Normal playback can enrich older measurements without
reordering a running list. Toggle the mix off and on to use those later
measurements in a new ordering. An upgrade preserves the exact order
of an imported mix containing verified adjacent references. Previously
the switch protected these pairs, but startup could still reorder them.
A restart test covers saved local profiles and restoration after upgrade.

Each analyzed row can include `mix_bpm` (beats per minute), `mix_key`
(Camelot code), `mix_intro` and `mix_outro` (seconds). Unknown measurements
are omitted from storage. The dock distinguishes a measured zero seconds
of quiet audio from a missing measurement (a dash). Unmeasured tracks
keep their relative order at the end. If moving or sorting songs adds
an immediate repeat of a recording, keep the prior order instead. Check
both the boundary of the selected prefix and the loop back to the start.
Two links to the same recording still have distinct playback positions.
With fewer than two suitable tracks the list stays unchanged. A cold
YouTube list can still enable the monitor and keep its original slots.
Toggle Smart mix again to rank newly learned profiles. The dock displays
these fields only while the mix is on.

## Measurements

- Prefer completed local cache files. For YouTube, use stored profiles,
  existing annotations or an available local file. Wait for normal
  playback to teach missing profiles. For other sources resolve the allowed page
  through the configured music route as background work. Read the opening
  and closing 24 seconds as 8 kHz mono. Recordings up to 48 seconds need
  one pass. An unknown duration can leave the ending unavailable.
- Check [tempo candidates](harmonic-tempo.md) from windows of up to ten
  seconds against local attacks in three bands. Prefer the
  group with most support within 3.5%, including half and double time.
  Break ties by direct support, total direct error and proximity to the
  median. Sparse or irregular attacks can still give ambiguous estimates.
- Estimate pitch classes with Goertzel power on half-second Hann windows
  from C2 to B5. Correlate with the Krumhansl–Kessler profiles documented in
  [music21](https://github.com/cuthbertLab/music21/blob/master/music21/analysis/discrete.py).
  Omit low-confidence or ambiguous keys. The [Camelot wheel](https://mixedinkey.com/camelot-wheel/)
  uses A for minor and B for major.
- The intro and outro are estimates of quiet material at either edge.
  Count 100 ms blocks until the first block reaches 45% of that edge's
  90th-percentile amplitude. If silence or hiss dominates the window, use
  the fifth loudest block to require half a second of support. A fully
  silent window has no reference. These measurements do not identify verse,
  chorus or vocal boundaries. Playback confirms cuts from the actual stereo audio.
  Keep the reported duration even when the soft passage has steady energy
  for at least 1.2 seconds. Include such material in the edge comparison.
  To limit isolated peaks, cap the level reference at 1.5 times the tenth
  loudest 10 ms block across the recording's sampled ends, with an 80-unit floor.
- Smart mode starts with the first measurable track. Compare the ending
  of one track to the opening of the next. Use up to ten active seconds
  at each end for key, up to twelve for rhythm and five for level and bass.
  Reuse the Goertzel windows, with no additional downloads. Compare tempo
  including half/double time, Camelot keys, energy, bass and quiet sections.
  Missing local estimates fall back to track-wide estimates. A level gap
  above 4 dB incurs an extra penalty. New profiles also store 12 quantized
  pitch-class amplitudes and the ratio of successive sample differences
  to full-band RMS in dB. Compare normalized pitch-class vectors by cosine
  distance and penalize changes in brightness above 3 dB. Reduce the weight
  of a track-wide key when both local spectra are available.
- Estimate the fit of eight and sixteen beat overlaps near each edge.
  Store pulse stability, sustained and upper-band changes and relative
  level around a possible bass exchange. Ignore windows that do not fit.
  The preview shares the playback pulse detector, tempo limits and
  phrase classification. Two steady, direct beats can qualify for tempo
  correction up to 8%. Penalize competing kicks, simultaneous drops,
  large level changes and pairs with no room for an entrance. Older
  profiles without these measurements still contribute their known data.
  For steady half-time pairs compare eight slow beats with sixteen fast
  beats. Account for both upper bands and the shorter available window
  even if a longer window scores better. With an uncertain local pulse,
  use the whole-track tempo as a secondary check. Existing profiles need
  no rescan. Normal playback can enrich earlier profiles.
  Measurements run once per edge. Comparing two profiles needs no audio
  or heap allocations.
- Version 5 estimates the power through each candidate transition. Old
  shapes use the two sustained level ratios at the midpoint. For steady,
  directly compatible local pulses, fresh profiles compare 8, 16 and
  32 beats within the 12-second playback budget. Each end stores four
  relative RMS values, the bass power share on either side, brightness
  and two 16-bit masks of low and high attacks on eighth-note slots.
  Combine the two power curves with an early, central or late bass
  exchange. Penalize holes, sudden steps, unlike timbres and conflicting
  accents. Retain a quarter of the shortest option's cost in case a
  longer blend is unavailable. These estimates guide ordering only.
  Timing and gain at playback still use the decoded stereo recordings.
- Keep the first track and protect a strong opening pair. Refine both
  greedy and existing routes, preferring the existing one on ties.
  Try earlier insertions for the last 24 songs, solve overlapping
  seven-track paths with both outside neighbors (128 by seven entries),
  then revisit up to 24 costly joins. Version 2 trades adjacent runs
  without reversing them, up to 24 times using a 65 by 65 cost table
  for the 64 costliest joins and free end.
  Version 3 checks the 24 worst slots for a direct nonadjacent swap.
  Each linear scan evaluates all four affected joins. Up to 64 tracks,
  also try ascending and descending tempos from the fixed opening,
  equating double time. Accept only a lower total cost for actual edges.
  Version 4 also trades two separated runs across four boundaries. It
  checks both ends of each run, keeps all interiors forward and preserves
  the opening. The best two compatible boundary exchanges are found with
  prefix and suffix maxima over the same cost table. Reject an exchange
  if its worst cost rises or it adds a measured level jump of at least
  6 dB. Accept only strictly lower total cost, for up to eight passes.
  Existing mixes are ranked from saved measurements once. At version 4, audio
  measurements remained unchanged. Version 5 enriches them on playback.

  On an explicit sort the first join can change if the next few songs fit
  better together. Compare up to seven movable tracks and their neighbor.
  Keep the opening competitive and reject a higher peak or a worse wrap.
  This ranking change leaves the saved version unchanged. Existing version
  5 mixes stay in their chosen order until the user toggles the switch.

  Ordering never changes audio. At playback, [Smart crossfade](crossfade.md#automatic-transitions-on-rhythmic-material)
  can temporarily adjust the outgoing tempo using the decoded audio.

Each sort memoizes directed pair scores for its immutable profile snapshot.
The [bounded table](album-scaling.md#crossing-the-1024-row-boundary)
holds up to 4 MiB. Larger lists keep the part that fits and compute
remaining scores on demand. After ranking, a repeated artist can
trade places only with a different known artist
with identical measurements. A short forward search or one step back
keeps the first row fixed and avoids introducing adjacent repeats.

## Resources and verification

A 512-candidate cap could exclude an exact tempo match. Tests place
it last at sizes 512, 513, 514 and 1000, checking equal and double
tempo and stable ties. A 120 BPM fixture now prefers a matching hi-hat
pattern to one shifted by half a beat at equal overall timbre.

One media scan runs per player. Two to four slots cover sampling,
including HTTP bodies, native decoding and measurement after FFmpeg.
The scan starts with one more track than sampling slots. After a batch
of successful scans it admits one more, up to twice the slots (4 to 8).
At most five catalogue lookups can run at once. Two consecutive failures
or a 20-second scan halve the target. During a playback start, reconnect,
selection or a dip below 500 ms of decoded audio, admit one track at a
time. Let in-flight work finish when the target shrinks. A blocking decoder
keeps its slot until it exits even after cancellation. The loudness writer
takes all permits so gain snapshots stay serialized. Playback does not take
these permits. Each scan has a 40 second budget.

The job starts near the playing row of the active list. Repeated recordings
with the same canonical ID and rounded duration share one scan. Playback
keeps separate row identities. The job updates profiles by original index as
each scan completes. The selected rows share one set of canonical keys
for profile lookups, duplicate detection and ordering. Cancellation
preserves successful results. On resume the worker reconciles them with
measurements acquired during playback.

Turning a completed mix off and back on used to rescan failed or silent
rows because both permutations replaced the source array. One session
marker per completed playlist now covers the original URL sequence,
rounded durations, measurement version, allowed sites and proxy. A match skips all media reads.
The job reports all rows processed, orders the latest profiles and saves.
A full permutation can be reused even when links are pending if source
inputs, profiles, artist credits and row identities match. Read current
titles and covers from the live rows. A single worker owns the cost matrix
until its sort exits, even after cancellation.
A regression with 14 measured rows and one silent WAV previously resumed
at 93%. It now makes no second request, even after mixing another list.
[Reopening an enabled mix](harmonic-tempo.md#reopening-a-saved-mix) restores its marker.
An explicit continuation ignores the completion marker, reuses valid profiles
and checks the selected links again. Only playback can supply cold YouTube rows.

## Reuse across playlists

Previously deleting all annotated playlists also lost their measurements.
The worker now checks `mix-profiles-v1.json` before scanning saved mixes
or resolving a recording. Missing entries can still be imported from old
mix annotations. A SHA-256 digest of the canonical key identifies a row.
Each value contains the rounded duration and numeric measurements with a
Camelot mode. Optional head and tail profiles keep old cache entries
readable. A full play can update a legacy row, even one with complete
edges from the previous tempo detector, without a network rescan.
Known durations must agree within one second. There are no
media links, titles, user identities, listening timestamps or audio samples
in this file. It holds up to 10,000 rows. At capacity, 250 entries are
evicted at once. Deleting the index while the player is closed resets it.

The playback producer samples the existing 44.1 kHz stereo data before
mixing, including the untrimmed incoming crossfade head. An unknown
initial duration can be confirmed during playback. A measured ending
can then complete a partial profile. The producer keeps an
opening window and a circular tail, each up to 384,000 bytes of 8 kHz
mono PCM. A [tempo check inside the song](harmonic-tempo.md#interior-tempo)
can use another 29 kB of level changes. Seeking, incomplete decoding
and complete profiles skip the background job. A single worker runs after
the decoder reaches the expected end. Playback never waits for this job.
Dirty snapshots are saved atomically, at most once per 15 seconds during
scanning and on completion or orderly exit. A failed write is retried.

## Reading remote recordings

Only `scan_links: true` includes allowed links. YouTube stays local.
A link estimate carries `library_rev` so the dock can refresh an older view before enabling Start.
Start echoes `link_plan` for the ordered URLs and row IDs. Changed rows reset to a local estimate.
`saved_only: true` takes precedence and skips all decoders. Native analysis uses Symphonia
and a Rust Opus decoder. See [album measurements](album-mix.md) for lookup budgets.

The job reuses HTTP connections on the configured route. Known long
recordings can fetch both ends concurrently. Each edge is capped at
768 KiB for compressed audio or 5 MiB for a direct WAV with a known
duration. Short recordings use one request up to twice that size.
Unknown lengths can require a second request after the first response.
Validate response ranges, size, available validators and any overlap.
Reject redirects, reads in the missing middle and inconsistent endings.
No temporary audio file is written for these reads.

On a fragmented YouTube M4A, seeking through a gap originally failed
because the reader visited every movie fragment. For a flat segment
index with adjacent media, validate the total duration, keep complete
fragments covering at least 24 seconds on each side and shorten the
in-memory index to these fragments. If a WebM seek lands in the following
cluster it can skip almost five seconds. Start six seconds early and trim
by presentation timestamp. Check EOF within 250 ms of the predicted
ending to catch imprecise variable-bitrate MP3 seeks.

If the native path cannot sample a source, use the existing FFmpeg
decoder with the same route and playback restrictions. Direct FFmpeg
probing returns opening samples. Other long recordings can sample both
ends concurrently within the shared decoder budget.

## Progress and cancellation

The dock reports fractional progress and updates the finish estimate
in place. A second annotated playlist can toggle during another scan.
Sort its saved profiles off the engine lock and check the URL sequence
again before publishing. The scanner keeps its progress and job ID.
The regression holds all decoder permits and edits the second list
between sorting and publication, avoiding a race in the test itself.
Late polling cannot undo cancellation. The switch accepts a measured
zero-second edge.

The server returns `eta_seconds` from elapsed monotonic time and the
number of new samples, including parallel work. The dock counts down
between completions. It shows an estimate pending the first sample
or after expiry and labels the ordering and saving phases separately.

Cancellation and shutdown abort outstanding requests and discard late results. Once
the new order has entered the library, the regular asynchronous
library writer publishes it. A write failure keeps the mix available for
the normal retry action and appears in analysis status.

## Verification

The ordering tests cover generated chords and beats, ties, missing
measurements and octave errors. The refresh tests cover old saved mixes,
a second launch, inactive mixes and restoration of the original order.
A cancelled analysis must leave the current playlist untouched.

The optional FFmpeg fixtures compare local and ranged reads, including
a changed entity tag or an incomplete response. The profile tests check
whether separate intro and outro measurements survive a restart.
See [tempo checks](harmonic-tempo.md#verification) for the limits of
edge estimates and [development](development.md#verification) for test
commands.
