# Playback recovery and transition controls

## A failed local output left part of the track in its queue

The retry cursor included all submitted frames even if the primary device
disappeared before consuming them. Use a [bounded WASAPI estimate](device-position.md)
only for confirmed personal output loss. The measurements cover
controlled stops, silence, cold starts, incomplete blocks, invalidation
events and retry from a verified file.

## An output failure discarded a verified track

- **Symptom** A local track stopped when the output device failed. Recovery
  went back to the source even though the entire recording was cached.
- **Cause** Formatting a CPAL error as text lost its type. After the first
  frames of a track started at zero, playback treated the error as evidence
  of a bad recording and removed its cache entry.
- **Fix** Keep the CPAL error through the output check with its localized
  context. Preserve the verified copy on a device error. The existing
  checks for truncated downloads, invalid durations and decoder failures
  still reject suspect recordings.
- **Verification** The device failure regression checks both the type and
  user-facing text. In a separate Windows test, feed a cached three-second
  silent WAV through the player, simulate a primary endpoint loss or
  invalidated stream and wait for the next real callback. Three runs per
  event per build used the same loopback server and zero gain. All six
  earlier attempts lost the file and issued four more HTTP requests each.
  All six fixed attempts retained the same file and issued zero requests.
  Median time from the event to resumed PCM fell from 1,084 to 43 ms.
  Two additional runs stopped the server before the simulated failure.
  The same cached file resumed in 44 and 46 ms. The device itself stayed
  connected and was immediately available.

## Play and Pause could cut a waveform abruptly

- **Symptom** Pausing an audible track could produce a click. Resuming
  started at full level. Near the end of a cached track, Play could repeat
  part of the last half second.
- **Cause** Pause immediately discarded decoded audio. Play reopened the
  source with the generic seek clamp, even for an exact device cursor.
- **Fix** The panel acknowledges Pause immediately. The primary callback
  applies a 100 ms smoothstep to the complete mix, before ducking and the
  separate device gains. A short buffered tail uses only its remaining
  whole frames. The engine waits for the mirror or Bridge acknowledgement
  before saving the cursor. A stalled output has a 500 ms deadline. Required
  streams still use the confirmed stream position and actual delivered time.
  Silence added by a callback advances neither clock.
  Play during this interval reverses the curve on the same decoder.
  Even a pause on the first rising block gets the full window when audio
  is available. If a track changes during the rise, the next mix inherits
  the last gain before its first output frame.
  After a completed pause, Play fades in over 4,410 source frames at
  44.1 kHz. A valid cached resume cursor can lie inside the final half
  second. Explicit seeks keep their existing limit. A verified end reached
  during the tail leaves the successor queued until Play.
- **Verification** The `audio::transport`, `engine::tests::transport` and
  in-memory Bridge tests cover frame boundaries, short tails, rapid clicks,
  position, stream lag, seek, queue ownership and credit. A constant stereo
  fixture at +12,000 and −6,000 reached the pause command at 10.010 s.
  On v0.10.0 the largest adjacent left-channel step was 12,000 in each
  direction. The same fixture now parks at 10.110 s with a maximum step
  of 5 on each ramp. This measures a discontinuity on the fixture only.

### Play/Pause integration checks

- The web test `both Play buttons follow the paused state and the final
  device cursor` checks the icons, the timer crossing a second boundary,
  the displayed entry ID and both volume settings. A separate headless
  Chrome run used the actual `/panel` in a temporary profile. A second
  click after 20 ms kept the same playback session in the mini player.
- Run `cargo test --locked panel_transport_keeps_one_decoder_and_one_request_credit -- --ignored --test-threads=1 --nocapture`
  on Windows with FFmpeg and an output device. The test starts its own
  HTTP server on loopback, uses silent WAVs and sets both player gains to
  zero. In the three-second fixture, pausing at 2.600 s resumed at 2.700 s.
  The viewer request received exactly 0.330 s of confirmed mirror credit
  before resuming and completing once. The test uses a local reply channel.
- Muted output tests kept the active Smart and ordinary overlap cursors
  stable after the tail and resumed both mixes. The OBS test uses the real
  sender against a private in-memory receiver. A live OBS scene and
  subjective listening were outside these checks.

## Repeated sections could settle a partly skipped short request

- **Symptom** Playing the first three seconds of a six-second request twice,
  seeking to five seconds and playing the last second could spend the points.
- **Cause** Total rendered time exceeded the source duration even though two
  seconds in the middle never played.
- **Fix** While a request has less than 30 seconds of rendered audio, retain
  its source intervals across pauses, seeks, requeues and decoder retries.
  At natural completion, merge overlaps and apply the existing 50 ms tolerance
  to the total uncovered time. The ordinary 30-second rule still counts replays.
  If a mirror dropped frames, its segment still contributes the actual rendered
  time toward 30 seconds. Only an uninterrupted segment can prove coverage
  for the short-track exception because the mirror exposes no gap locations.
- **Verification** `replaying_part_of_a_short_request_cannot_pay_for_skipped_audio`
  checks a skipped section, overlapping complete playback and a complete
  recording heard out of order. `completed_orders_count_only_audio_sent_to_the_stream`
  covers dropped stream frames and pause. The optional FFmpeg test
  `simultaneous_orders_share_one_probe_and_keep_separate_answers` drives
  three seconds of output callbacks so both the duration and source
  coverage reach settlement.

## An offline audio copy could restore a video URL from an old proxy

- **Symptom** After a proxy change, replaying cached audio could advertise
  a clip whose signed URL would reopen the former network route.
- **Cause** The queue cleared stale stream metadata, then cache preparation
  copied the original track back into the shared stream cell.
- **Fix** Preserve local audio. Accept its signed streams only on the current
  route, including explicit playlist transitions. Check the route again when
  publishing or opening a clip. A mismatched cached file can still supply local
  gain analysis. An invalid or evicted copy cannot restart its former download.
- **Verification** `switching_proxy_invalidates_signed_streams` checks both
  cache reuse after route invalidation and a late stale video result.

## Previous after seeking into a trimmed intro

- **Symptom** Returning to zero and playing five seconds of a six-second
  trimmed intro could make Previous jump directly to the prior song.
- **Cause** The restart threshold still subtracted the historical trim.
- **Fix** A seek into the skipped intro restores the original time origin
  for Previous. Keep the historical transition mark across seeks and pauses.
- **Verification** `previous_restarts_after_listening_inside_a_previously_trimmed_intro`
  checks both presses of Previous, with a pause after the seek.

## A historical transition could reappear as live

- **Symptom** Seeking back near the start of B could show A to B as live
  after its mixer had already finished.
- **Cause** Seeking leaves the current entry ID and historical revision intact.
- **Fix** Only follow an incoming transition while the engine reports
  `mixing` or `mixing_paused`. A status change invalidates the displayed pair.
- **Verification** The web test for the on-air overlap checks pause, seek,
  return to an earlier timestamp and a different playback occurrence.

## Seeking could silently remove a prepared loop

- **Symptom** The graph still showed a loop after the transition lost its
  copied beats.
- **Cause** Approximate decoder matching regenerated processed audio with
  time stretching even when only the incoming PCM changed.
- **Fix** Keep the processed tail if its fingerprint matches. When a loop's
  tail changes, discard the plan and let normal planning use the actual audio.
- **Verification** `seek_preserves_a_loop_only_with_the_original_outgoing_audio`
  changes each side independently while preserving the waveform anchors.

## Previous loses the next transition

An interrupted personal track could return to the queue with its old
position and listening counters. This prevented a fresh overlap. Returning
to a personal successor now starts a new playback occurrence from zero.
Viewer requests retain their position and credit. The engine can keep one
previously verified recording pair if the files, gains and marks still
match. The graph follows the current playback occurrence.

Queue and graph tests cover both directions of navigation and distinguish
a replay from an outstanding paid request.

## Slow or stale previews

The background worker used to discard completed pairs on navigation.
A cached recording without a gain could also wait indefinitely. The
[queue lookahead](crossfade-preview.md#queue-lookahead) keeps eligible
recent results, requests missing local gain measurements and reports
when the player will calculate the transition during playback.

A profile update could also leave a warm preview using an earlier cue.
The graph and click now share a key that includes the effective marks
from the playlist and profile. Tests change the profile while keeping the
playlist revision fixed. Other fixtures cover five cached pairs, pause,
file eviction and gain changes.

## Repeated manual skips

A manual skip during a fade could carry part of an older song into the
next transition. A manual selection now retires the previous mix and
joins from the last delivered stereo value. If the device block ended
with padding, the new fade starts from silence. The priority-request
path still carries a short part of the active mix.

The mixer tests isolate successive recordings on opposite channels and
check continuity after a buffer underrun. See [manual transition
settings](crossfade.md#smooth-switching) for the controls.

The source mixer sees silence in padded frames. The local device may
still be finishing a short ramp. Reuse its last delivered sample on a
new fade. The [route regression and WASAPI checks](audio-underruns.md#a-change-of-playback-during-recovery)
cover interrupted ramps and an empty block immediately before Play.

## Gaps and delayed titles between tracks

The engine previously opened a decoder and a new pair of output streams
when each track was selected. Even a cached recording could start late.
The panel and widget waited for their next poll to update the title.

The engine prepares a standby decoder for the predicted next file and
checks the file, position, gain and source again at activation. A changed
route requires a fresh open. Healthy audio streams can continue across
a handoff. Each song keeps its own playback cursor and request counters.
The panel subscribes to `/api/updates` and the widget to
`/api/orders?updates=true`. Clock refreshes and fallback polling cover
a stalled connection.

A matching direct file on an allowed host can reuse a recent probe at
offset zero. Seeking still uses the normal decoder path. Simultaneous
lookups can share a result while each order keeps its own queue position,
policy check and redemption decision.

The [transition checks](latency.md#track-transitions-in-074) cover two
device clocks, queue changes, late gain measurements and stale results.

## A late Pause callback could change the next command

Skip or Play now arriving after the final block could refund or requeue a
fully played short order. A late mirror callback could also play frames
past the parked position. Stop callbacks under the output lock before
taking credit. Only a draining decoder with no remaining source frames
and a confirmed required output can report completion at this boundary.

The 30-second credit and the 50 ms short-track gap are checked on the
output frame grid. A late return through the queue keeps a valid saved
cursor even inside the final half second. Explicit seeks keep their cap.
[Review tests](review-playback-imports.md) cover the boundary on both
sides, a stalled mirror and a muted return through the panel API.

## Cached pairs and paused priority

A later transition could reserve the only worker while all shared analysis
slots were busy. When the nearer pair became ready it still had to wait.
The worker checks its queue position again after obtaining a slot. The
five-pair test makes A→B eligible while B→C waits and verifies that A→B
starts first. Running renders keep their slot until they finish.

An explicit A→B graph could keep B while paused with priority request R.
Forecasts and the two upcoming widget cards now use the same priority and
explicit row rules. Actual playback still waits for Play. The
[integration checks](audit-integrated-playback.md) add a personal song,
pause, add R and cancel it. The graph returns to B and the personal song
keeps its place.

## A missed local pickup could still discard the introduction

A repeated musical pickup could start 4.96 s into the incoming recording
after a five-second transition lost two seconds of its overlap. With timed
processing a stalled transition could even become a plain fade and keep
the cancelled cut.

The transfer guard recognized an indexed cue and a verified interval.
The short-window planner can independently select a later musical entrance
and record only `musical_entry`. Its source offset survived the fallback.

Reject that transfer at the same deadline when the plan skips incoming
frames. Make the decision before touching either buffer. The existing
caller restores the head, finishes A and leaves the ordinary EOF checks
in charge of genuine padding. The admission deadline remains 40 ms.

The [source-clock tests](../src/audio/crossfade/timing.rs) let the actual
planner choose a repeated pickup. Zero and 1,764 frames of delay keep the
entrance. At 1,765 and 88,200 the caller retains both original buffers.
A [second regression](../src/audio/crossfade/render_pair/transfer_tests.rs)
covers a timed sweep and stretched tail with and without a cue. See the
[panel and playback measurements](crossfade-placement-transfer.md).

The same missed pickup could leave 1.28 s of verified padding playing
after the music ended in A. The check for a natural ending excluded
plans tagged `musical_entry`. Apply the ordinary stereo check to these
local cuts too. Keep 40 ms of release. The [gapless replay](crossfade-late-entrances.md#padding-after-a-missed-local-pickup)
preserved 381,465 frames that the original plan would have skipped
at the end of A. Both late replays kept B intact.

## A late plain fade could discard a quiet phrase

Even without a musical cue, the relative fade detector could choose
a start several seconds past an active introduction. A timed plan that
missed its deadline lost the processing but kept the cut. In one case
the graph still advertised the previous bass event.

Compare the proposed skip with the ordinary EOF permission during
preparation. Reject a late timed replacement that would exceed it.
Restore B and let A finish with at most its verified stereo padding
removed. In a valid plain replacement drop the stale bass marker,
relay mode and natural level change from the graph data.

The [before and after checks](crossfade-late-entrances.md) recover
5.50, 10.00 and 7.75 seconds on three late starts. A control retains
its 1.81 s technical skip. A second control keeps its start and loses
only the obsolete graph fields.

## An expired indexed blend left a gap after the music

On B10 a missed indexed transition restored B from frame zero but left
2.01 seconds of confirmed near silence on A. The indexed search built
a new plan after the original plan's stereo check. Verify the final
choice once on each preparation path. Keep the existing release,
per-channel check, planned exit cap and exact seek requirements.
[Two delayed router replays](crossfade-late-entrances.md#indexed-playback-check)
omitted exactly 88,641 frames, preserved the full entrance and advanced
the queue once. The punctual blend stayed byte-identical. A regression
also protects a right-only return below the combined RMS threshold.
