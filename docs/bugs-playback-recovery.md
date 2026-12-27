# Playback recovery and transition controls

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
