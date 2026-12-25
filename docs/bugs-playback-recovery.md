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
  coverage reach settlement. Its old fixture set only the duration counter.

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

## Manual transition documentation

The bundled guide previously described Next and chat skip as direct changes.
Both translations now describe the independent manual switch, its default
1.5-second duration and its 0.1–3 second range. The labels match
`web/studio.js`. The duration limits and defaults match `Engine::manual_fade_ms`.

## December 20 audit follow-up

The [0.7.3 fixes](bugs.md#073-audit-follow-up) remain in the following paths.
This is a source comparison. The new cases above extend findings 13 and 15.

| Finding | Current behavior |
| --- | --- |
| 7 | `Entry::resolve` leaves failed fallback preloads retryable. |
| 9 | The cache limits completed copies to 12, each file to 128 MiB and total reservations to 512 MiB. |
| 13, 15 | The engine separates listening time from seek position and invalidates old signed streams on a route change. |
| 18 | EventSub buffers two ordered checks. Each music lookup has a 25-second budget. |
| 25, 26 | Playback retains the gain mode on resume and bounds cached seeks by measured duration. An explicit seek may adopt a verified prepared gain for a saved transition. |
| 27–29 | Requeued requests retain a source position. Failure streaks belong to the active playlist. Mirror position and rendered credit use distinct counters. |
| 30 | Format selection prefers a declared audio codec. |
| 31–33 | Priority preparation waits for decoded audio, checks queue priority and respects pause. |
| 34 | Validation and playback recheck the applicable request policy. |

## Optional integration tests

The Windows test process exited with 0xc0000005 during the local preview
graph check while another suite was also running. The graph check passed
alone and then with 12 other local tests, using one test thread and
`RUST_MIN_STACK=16777216`. These runs changed both concurrency and available
stack space. The cause remains unconfirmed. The successful cases include
the five cached transitions across Next, Previous and pause, simultaneous
orders, imports and cache recovery from synthetic loopback recordings.
