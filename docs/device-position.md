# Retry position after a Windows endpoint loss

## Scope

Use the estimate only to seek a personal track after a confirmed failure
of the local primary device. A normal callback still advances the submitted
position, meter and handoff clock exactly once. The existing credit,
airtime, mirror and Bridge clocks remain independent. Viewer requests
always resume from the existing position. Keeping a verified recording
after a device failure is a [separate fix](bugs-playback-recovery.md#an-output-failure-discarded-a-verified-track).

## Evidence and bounds

CPAL exposes a [callback time and predicted playback time](https://docs.rs/cpal/0.18.2/cpal/struct.OutputStreamTimestamp.html).
In the pinned 0.18.2 WASAPI backend, the prediction includes queued
audio and a fixed stream delay. The first writable block on a new stream
exposes the initial delay and the size of the empty output buffer.
Keep these values for the device lifetime, including silence between
tracks. The latest stamp and frame count update under the existing
route lock. No driver query, allocation or extra lock is needed there.

On failure, estimate how much of the last real PCM is still queued.
Subtract the initial delay and elapsed monotonic time from the predicted
end of the last source-backed block. Limit the result to the original
writable buffer after removing padding and allowing for elapsed time.
Clamp the retry point to the source frames submitted by this track.
This intentionally discounts the uncertain part of the queue.

- On Windows CPAL 0.18.2 reports backend endpoint loss with
  `DeviceNotAvailable` and an error message. A change of default with
  no replacement can use the same kind without a backend message.
  An invalidated stream may also keep delivering callbacks.
  Recheck this distinction if changing CPAL. Never parse localized text.
- Require fresh source frames in the last callback, an advancing clock
  and evidence that the endpoint has built a queue. Exclude an oversized
  or inconsistent timeline, a confirmed gap, pause, parking, planned
  exit and active crossfade. A later callback cancels the estimate.
- Limit recovery to the same playback generation and a typed device
  error. A seek, network retry or successive track cannot inherit the
  old estimate. Stream routes and required streaming are ineligible.

## Measurement

A private Windows harness opened a shared 44.1 kHz stereo s16 output,
performed normal PCM accounting at zero gain, and marked every WASAPI
buffer silent. For each controlled stop it read
[IAudioClock position and frequency](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getposition)
immediately before and after [Stop](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-stop).
The client recorded actual source spans independently of the callback
prediction. It checked the stopped cursor against
[buffer padding](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-getcurrentpadding)
and reset only its own stream. The measured period was 441 frames
(10 ms), the initial writable block was 1,036 frames, and reported
fixed latency was zero. Keep the two clock readings separate.

In 40 initial steady stops the p95 discrepancy between the final live
reading and the frozen position was 19.89 ms. Direct subtraction of
the CPAL prediction tracked the live reading within 0.023 ms at p95
but could replay nearly 20 ms relative to the stopped cursor. The
first bounded trial still exceeded 10 ms in two startup cases with
a single write. Recovery now requires evidence of a running queue.

In confirmation, request stops at twelve offsets from zero to 35 ms
after writing, including missed periods. The table shows nearest-rank
p95 absolute error in milliseconds across every stop in each row.
Fallbacks use the original position and stay in the totals.

| Test | Stops | Adjusted | Frozen before → after | Last live before → after |
| --- | ---: | ---: | ---: | ---: |
| Continuous | 60 | 55 | 23.49 → 9.25 | 43.36 → 19.98 |
| First one to four blocks | 96 | 66 | 23.49 → 23.49 | 41.84 → 23.49 |
| Three silent startup blocks | 60 | 55 | 23.49 → 8.75 | 30.00 → 19.27 |
| Partial final block | 60 | 45 | 15.99 → 8.62 | 35.87 → 19.98 |

The stopped position agreed with submitted frames less padding in all
276 trials. The 221 adjusted cases met the predeclared one-period
p95 limit in each group (9.59, 9.25, 8.89 and 8.87 ms respectively).
None rewound before the last live device reading. The frozen position
can fall slightly ahead of the estimate, by at most 0.53 ms here.
The first-block cases deliberately kept the original cursor, so the
aggregate startup p95 against the frozen position did not improve.
Forty separate gap controls kept the original position throughout.

## Recovery checks

Tests cover invalid timestamps, a changing block size, gaps, pause,
an old track's final timestamp, a new generation and live request
credit. Returning only silence can leave a predicted end from the prior
callback. With a one-millisecond timestamp overlap, the first prototype
could rewind 90 ms. Require evidence that the latest callback supplied
source frames before using the timestamp.

Two runs with real CPAL callbacks at zero volume exercised 54 events
before that final check and 36 after it. In the final run only the six
native primary invalidations selected a correction (15.03–23.29 ms).
The simulated default change, invalidated stream, missing default,
xrun and mirror loss continued without correction in all 30 cases.

In three end-to-end trials with the loopback server turned off, the
player retained the verified file, resumed at the calculated frame and
returned the first new PCM in 49–54 ms. The position moved back by
22.88–23.40 ms from the submitted frame count. The prior playback
counter did not change. Requests have a separate regression that
preserves the unadjusted cursor, listening credit and next entry.

The muted panel test retained one decoder and credited a viewer request
once. A short paid track finished without a spurious refund. Smart
handoffs from a personal track into a request and back produced 2.9995 s
and 2.9860 s overlaps. The last old and first new callbacks were 10.06
and 10.02 ms apart respectively.

All device errors were injected in the isolated process. No physical
output was disconnected, no system device was switched and no audio
was captured. A controlled stop measures a software cursor. Physical
unplug time, driver notification latency and acoustic delivery remain
unknown. Check the same cases on other drivers before broadening the
policy.
