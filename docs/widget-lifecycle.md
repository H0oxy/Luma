# OBS viewer lifetime and shared spectrum

## A hidden source kept running

OBS can keep the browser alive when a scene leaves the program. The
viewer kept its event stream, video request, artwork and animations.
Each viewer and visible dock also sampled the same audio independently.

The viewer listens for the [OBS browser events](https://github.com/obsproject/obs-browser#js-bindings).
Either a visible source or an active source stays live, including an OBS
preview. Two negative signals start a 2.5 s grace period. When OBS has
not supplied both flags, page visibility is the fallback. Returning
during the grace period reuses the connection and the current clip.
Page exit and OBS exit release them immediately.

After the grace period the viewer closes its event stream, aborts
pending reads, clears notices, cancels animation work and unloads the
muted video. The server drops the clip process with the HTTP response.
The same Auto session retains its motion verdict. A still image cannot
start another eight-second check just because a scene returned. An
already moving clip goes directly back to the video layout. Designs
release their effects without fetching the other family's stylesheet.
On return a compact snapshot supplies the current clock, player ID
and order cursor. An ordinary network interruption on a visible page
still recovers missed orders. An intentional suspension discards them.
An identical state event updates the heartbeat and anchors the local
clock to the last reported time. This avoids parsing the same data a
second time and prevents extrapolation across a stalled decoder.

The dock uses its own subscription. Opening the gallery still works
with no OBS viewer. No process detection, playback commands, Bridge
audio changes or airtime decisions are involved.

The viewer warms at most one speculative next cover. Deck and Jelly
keep their visible queue slots independently until the slot changes.
A hidden viewer releases both kinds of artwork. The
[shared artwork cache](bugs-music-proxy.md#covers-bypassed-the-saved-route)
keeps a transfer alive for a visible dock or desktop viewer. When the last
reader leaves, its pending download is cancelled.

## Many readers, one analyzer

The server caches one complete stereo result per 1/60 s time slot,
track occurrence and playback session. A request for five bands reads
the prefix of the same seven-value result. Idle or paused output returns
no levels. Each event stream keeps its own 17 ms timer and can skip
late ticks. An idle cache has no producer, timer or retained audio.
The FFT runs outside the engine and audio buffer locks.

## Verification

The Rust meter test counts calls for two readers, a pause, a seek and
a deck handoff. The artwork test checks the viewer and dock limits.
The web tests cover short transitions, preview, stale fetches and event
streams, page restoration, obsolete covers and a fresh order cursor.
Run the [development checks](development.md#verification) from the source root.

## Local measurements

The comparison used f07530e and an instrumented development copy in
separate temporary profiles. Both played the same 165 s locally generated
test pattern and tone over loopback with both outputs muted and no Bridge.
Count actual spectrum calls, sample child processes twice a second and
measure response data received by Chrome. The guard limited the process
tree to one logical CPU and 5% of system CPU. Chrome used software rendering.
Each playback observation lasted 30 s after settling, pause lasted 20 s.
The inactive period excludes the grace interval.

| Condition | FFT/s before → after | Level events/s after | Received MB before → after | FFmpeg children before → after |
| --- | ---: | ---: | ---: | ---: |
| Paused | 0 → 0 | 0 | 0.014 → 0.015 | 0 → 0 |
| Visible | 53.2 → 51.0 | 56.2 | 1.14 → 1.15 | 3 → 3 |
| Hidden | 57.2 → 0 | 0 | 1.14 → 0 | 3 → 2 |
| Two active | 109.7 → 54.7 | 111.7 | 2.27 → 2.30 | 4 → 4 |
| Preview only, other viewer hidden | 110.5 → 52.2 | 57.6 | 2.29 → 1.15 | 4 → 3 |

With one hidden viewer, Chrome CPU fell from 13.21% to 0.37% of one
logical CPU, player CPU from 3.77% to 2.04%. The remaining FFmpeg
children serve playback. The session continued and the audio clock
advanced 30.01 s during the hidden window. System-wide GPU activity
was 9.56% and 15.27% respectively. These counters include unrelated
applications and cannot demonstrate per-viewer GPU savings.

In the updated browser trial the track ID returned after 90 ms and the
muted video was playing within 250 ms of the audio clock after 166 ms.
This measures recovery only. An earlier constrained two-viewer trial
recorded a later instantaneous offset of 0.52 s. The update frequency
is a count of received events, not a display refresh measurement.
The dock-only check displayed all 21 gallery tiles without opening a
viewer or clip, suspended the meter on hide and resumed it on return.

An isolated OBS 33.0.3 scene switched to an empty scene and back twice
with streaming, audio capture, recording and replay disabled. With the
browser retained, the FFT counter stayed at 253 across the 3.40 s
settled interval away. With source shutdown enabled it stayed at 540
for 6.57 s. In both cases the source displayed the current track again,
levels resumed and the player kept its session. These times describe
the observed intervals without work. They do not measure startup delay.
The browser lifecycle check also traversed Island, Orbit, Deck, Pulse,
Shards, Garden, Panorama and Purr, including page restore and OBS exit.

## Large video leads after an audio stall

Two Chrome viewers sampled the non-seekable local stream about every
100 ms for 30 s. The median absolute differences between the muted
video and the extrapolated player clock were 20 and 28 ms in 0.11.0
and 20 and 26 ms with shared metering. The tails were worse in the
second run. The two 95th percentiles grew from 589 and 592 ms to
1,158 ms each. The actual player advanced 25.51 s and 24.65 s
respectively. Both traces include periods when audio advanced only
a fraction of the wall time. One included a 1.65 s lead by the video.
All samples still had decoded video available. These two uncontrolled
stalls do not isolate the effect of sharing the spectrum.

The original correction never ran below 0.65 times normal speed.
At that limit a 1.6 s lead persists above 250 ms for at least 3.86 s
even after the audio clock has fully recovered. The viewer now lets
only the muted video slow further when more than 350 ms ahead. It
keeps at least quarter speed, keeps the normal correction near sync
and leaves the acceleration and minimum forward buffer unchanged.
No seek or replacement decoder is needed.

To isolate the controller, a separate check held the incoming state
feed and its fallback poll in a test page, let the actual muted video
continue and provided the same four leads against a normally advancing
clock. It used the real 250 ms progress timer and read back video
position every 42 ms. Each page issued a single clip request.

| Initial lead | Time to within 250 ms before → after | Time to within 38 ms before → after |
| --- | ---: | ---: |
| 80 ms | 0 → 0 ms | 182 → 196 ms |
| 320 ms | 240 → 234 ms | 839 → 891 ms |
| 900 ms | 1,886 → 1,038 ms | 2,509 → 1,694 ms |
| 1,600 ms | 3,883 → 1,968 ms | 4,488 → 2,575 ms |

These are first crossings. The test also required four consecutive
readings within 38 ms. The two small leads use the existing rate curve.
A deterministic web test checks those limits, recovery from 1.6 s
and that the same video source remains attached. The test measures
recovery after a stall. It cannot prevent the underlying stall.

The final two-viewer run, with normal state delivery restored, advanced
the player 25.57 s in 30 s. The median differences were 18 and 17 ms,
the 95th percentiles 432 and 456 ms. The longest observed periods over
250 ms lasted 799 ms on both pages. This trace is a regression check.
Only the separate experiment above reproduces identical starting errors.
