# Smart mix transition monitor

## Auto and playback

The right column follows the playing song and its playlist neighbor. Narrow
docks use an expandable strip. Each Auto button belongs to the preceding
song. The last button selects the last-to-first transition.

**Symptom.** Auto could play over the current song, used a separate volume
and stopped shortly after the overlap. Preparing a pair could take two
consecutive network reads plus a stereo WAV render and transfer.

**Cause.** The panel played a generated clip in the browser while the
original device player kept running.

**Fix.** An explicit `play_transition` pauses the current device player
after validating the selection. It opens both sources in parallel, skips
to at most four seconds before the planned join on A and reserves B in
the engine. The device clock drives the transition. A click explicitly
requests this one blend even if automatic mixing is off. Existing device
volume, pause and seek controls apply throughout. At the join, the engine
transfers the incoming PCM, intro offset and running decoder into ordinary
playback. B plays beyond the graph and the normal queue continues from B.
The ordinary priority request policy still applies. Closing the panel
does not stop the music. A failed preparation leaves the player paused.

A second click cancels the previous preparation. New transport commands
invalidate the saved generation. The player rechecks the instance, ordered
pair, cues, library, source settings and block list before selection.
The outgoing queue position changes only when both sides are ready.

## Data flow

A read-only `mix_preview` never selects a track. The visible panel requests
a cached pair first. Only the active pair can trigger a delayed automatic
network lookup. Read up to 48 seconds at the end and 41 at the beginning.
Plan against the ordinary playback windows. Hold one speculative pair
for up to 60 seconds with a local incoming file or 12 seconds with a
network decoder. An explicit click can claim these open pipes and their
plan. One speculative job and one foreground job can run at a time.
Each preparation has a 30-second timeout.

The graph contains 640 columns per source from aligned audio before
gain and EQ. Integrate both channels in three bands. Blue shows gain,
yellow shows bass and violet dashes show filter amount. For independent
three-band control, mint shows midrange gain and lilac shows high-band gain. Both sides share a
scale. The shaded margins compress time around the central overlap.
Only graph data reaches the panel. The device clock places the cursor.
The Now-player graph shows the start countdown before overlap. Once the
incoming track takes over, keep the actual outgoing/incoming pair visible
until the mixer's last mixed frame, even when there is no further queue
entry. The small state descriptor samples the real fade index, its span and
late-start catch-up, not a second clock or an independently generated plan.
The existing animation-frame loop extrapolates only between state updates
and moves a composited overlay at the display refresh rate. It does not
redraw the waveform or request the report on each frame. A pause freezes
the device index and the graph; a seek discards it. Reuse an identical
plan revision across the actual handoff rather than displaying a loading
placeholder. Switch to the next pair after the overlap ends.
At a handoff, fetch `transition_preview` on a new transition revision.
Check the outgoing playlist and URL and the incoming occurrence ID.
Follow the actual overlap until the incoming clock reaches the intro
plus the mixed seconds, then show the next pair.

## Queue lookahead

For smart crossfades, use the same predicted queue as media prefetch.
Prepare adjacent ordered pairs from the current song through the next
three to five positions (up to five pairs for six recordings). Ordinary
ending scans still cover only the current and nearest successor. Include
natural handoffs across all queue origins; skip alternate recordings,
repeats, resumed successors and protected request edges. The future
outgoing cue belongs to its own playlist row/profile, not the current
song. Keep unchanged pairs when editing or advancing the queue. Keep at
most three recently removed verified ready jobs for quick Next/Previous,
along with the existing last confirmed live pair. A pause or imminent
request cancels pending work, not completed decisions. Disabling smart
or gapless mode clears the set.

Wait for both completed local copies without new network work or
pinning a file while its neighbor downloads. If a cached recording lacks
its fixed gain, request the existing local loudness measurement; coalesce
equal requests and retry a failed pass once. Wait for gains before
acquiring the shared decoder budget and single pair worker. Ready inputs
need no unconditional sleep. Read one window at a time. Only one pair
can decode or render at a time, while ready cached edges can be prepared
even if another edge is waiting for a file. A cancelled blocking render
keeps its worker permit until it returns, and cannot publish to a
replacement job. Keep upcoming cache files preferentially, and refill
an evicted previously completed prefetch slot without retrying a never
successful lookup on every wake.

Each result keeps the plan, waveform and two PCM fingerprints. It
retains no open decoder or source file. A retimed plan can keep up to
18 seconds of processed stereo audio for a verified long musical candidate. The graph can use this result
directly. A click reopens both sources and verifies the samples before
using the plan. Normal playback checks the actual decoder windows after
EOF and keeps its normal transport and queue checks. Changed files, cues,
gains, insufficient remaining audio or live normalization require the
usual on-demand calculation. Playback never waits for a pending job.
The panel distinguishes missing files, pending loudness and actual
planning. If a plan failed for unchanged inputs or cannot currently be
used, it reports a live calculation at the transition instead of an
endless preparation message. Ready plans notify the panel immediately.

## Duration

The playlist header estimates one pass, excluding the wraparound pair,
interruptions and requests. Suppress the estimate if durations are
unknown or smart crossfade is off. Start with the cue hints and a tempo
estimate of eight beats, or sixteen at nearby tempos, bounded by the
available material. Substitute each plan as it becomes available. Deduct
the skipped intro, discarded tail and source time consumed during the
overlap. A tempo-adjusted exit consumes overlap seconds times the source
ratio. Each ordered pair contributes once. The estimate belongs to this
open playlist and does not trigger network or analysis jobs.

## Verification

A muted loopback fixture begins with a different playing song. It selects
A, pauses and resumes in the lead-in, switches to B, plays past the 41 s
buffer and reaches C. Another fixture compares a warm click with its
cached graph and checks that viewing alone leaves the cursor unchanged.
Node tests exercise the shared clock, cancellation, wraparound, duration,
and the absence of a browser audio player.

The queue tests cover reordering, invalidating changed marks, requests,
pause, length limits, altered samples and partial buffers. The optional
`cached_pair_is_ready_offline_and_expires_with_a_file` fixture uses
FFmpeg, two local WAV recordings and a stopped loopback server to check
both graph preparation and invalidation on file eviction.
The six-copy offline fixture prepares five ordered edges in 1.09 s in
an optimized local run with 16 s synthetic WAVs. It advances, goes back
and pauses, checks the same prepared plan identities without reanalysis,
and rejects only the edges touching an invalidated file. The result
measures the preparation of already downloaded short fixtures, not a
guarantee for long recordings or network downloads. A separate offline
fixture verifies automatic measurement of missing normalized gains and
an explicit live-calculation status after a failed plan.

## What the recording illustrates

The 6 min 31 s desktop recording contains at least 41 distinct preview
pairs. Timestamps below identify visible settings. They do not measure
the exact onset of each transition. Playback was inspected with sound
around 00:15, 03:05, 03:37, 04:17 and 06:13. Switching selections
also cuts the captured sound.

| Time | Tempo | Observed choice |
| --- | --- | --- |
| 00:15 | 180 to 177 | Two bars, slow volume curves and a central bass swap |
| 00:37 | 174 to 85 | No beat matching despite a near half-time relation |
| 01:00 | 172 to 170 | Four bars, overlap, filtered entrance and late bass swap |
| 03:05 | 110 to 115 | Two bars with both gains high and high-pass sweeps |
| 03:24 | 120 to 120 | Four bars with three-band EQ and no filter |
| 03:37 | 120 to 120 | Four bars, rising entrance and low-pass exit |
| 04:17 | 140 to 132 | Two bars with low-pass sweeps on both parts |
| 04:27 | 132 to 135 | Four bars, rising entrance and low-pass exit |
| 06:13 | 176 to 93 | Slow handoff with an audible space before the new attack |

Across those 41 observations, 30 show beat matching enabled (19 two-bar
and 11 four-bar spans). All 11 unmatched examples use the slow volume
curve without filtering. A filter is shown for 22 pairs. Bass changes
centrally on 36, late on two, and three use three-band EQ. Effects and
loops are off throughout the sample. This describes one recording.
It cannot establish the service's general selection algorithm or filter
frequencies. Luma uses the [measured response of its own candidate
mixes](crossfade-selection.md) to decide.
