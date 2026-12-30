# Opening a track

These findings concern the first audible output on Windows. The comparison
build is `90769bb`. The app ran with one listener, a single foreground
selection, a normal lookahead queue and up to two local widget consumers.
The player volume was zero. A synthetic catalogue returned loopback URLs.
The media server sent generated stereo WAV bytes or a silent video test
pattern. No live service, browser session or production profile was used.

## A saved route could lose to an earlier open

A personal selection copied the current settings before its first socket
opened. Saving a proxy used to clear later requests and leave that copy
alive. Returning to the original address also made an old result appear
current.

Advance the route revision synchronously after a successful settings
write. Retire unresolved opens, clip lookups and old stream cells. Keep
the selected queue row and any already buffered playback. Check the
revision again on an immediate handoff and before starting background
work. When the old decoder has already supplied audio and then fails,
carry forward the played position and credit once. Discard its stale
diagnostic.

The tests in `engine::tests::starts` cover an unresolved lookup, a manual
selection, a late failure after output, and a pending clip. The ignored
Windows test `pending_proxy_socket_cannot_win_after_a_route_save` drives
the saved settings API and FFmpeg against two local proxies. A to B and
A to B to A both started fresh playback before the first A replied.
A late success and a late 407 left one advancing session, no extra
attempt and no connection to the direct listener.

## A personal Play could retry indefinitely at zero

The offline policy protected interrupted streams and viewer requests
but also kept retrying unheard personal songs. A fallback could repeat
the primary lookup inside every attempt.

A network outage before the first personal samples gets one retry at
most. A shared 22-second budget covers lookup, alternate catalogue,
handoff wait, retry delay and first decode. Expiry holds the same song
for Play or Skip. A waiting viewer request goes first and the unheard
song stays in the queue. An interrupted recording keeps its existing
recovery cursor. The viewer request and credit rules are unchanged.

In ten seconds of 170 ms simulated failures, lookups dropped from five
to two with one catalogue and from twelve to four with a fallback.
Both stopped on the original song at zero. A server sending no audio
hit the shared deadline at 22,012 ms without starting another lookup.

## Optional video delayed ready audio

An audio-only response used to launch a second search for video. This
could consume the entire 18-second lookup deadline even with OBS off. The older build
needed 18,092 ms from a playlist click to a positive playback clock
when the video lookup stalled. The patched debug build reached the same
point in 214 ms on the same input without starting a video lookup.

Return direct audio immediately. Retain the full manifest lookup for
a missing audio format and propagate access refusals. An active OBS
clip or automatic view can request missing video through `/clip`.
It uses a six-second guest lookup for the same canonical public or
unlisted recording. The identity, access and header checks are shared
with the existing YouTube adapter. The desktop widget requests no video.

Two concurrent clip consumers shared one lookup and each received a
playable MP4 header. A refused clip returned 404 without a second lookup
or an interruption. An inactive widget did no video work.

## An actionable error could disappear

When both candidate formats failed, the first format always supplied the
error. Which URL appeared first decided whether the user saw a proxy
authentication error or another wait. Keep the first successful result.
When neither succeeds, prefer the specific authentication, certificate
or setup error over a generic connection failure. The tests swap both
inputs and the order in which they fail. A shared deadline also keeps
the media stage when the YouTube audio address and saved proxy are
known. The message makes no claim that the tunnel completed.

## A third transfer could compete before the first sample

The recovery download began after 750 ms even when two distinct
renditions were already opening. Keep this delay for one rendition.
Give two renditions a second 750 ms window before starting a duplicate
transfer. A verified file can take over at any time. Once output begins,
the usual cache copy can run.

At a fixed 1.35 s response delay, the two-rendition case made two initial
requests instead of three. If both renditions genuinely stall, the rescue
starts 750 ms later. This is a tradeoff between concurrent requests
and recovery latency. A stalled single rendition retains the original
rescue window. In the muted Windows tests a single stalled order was
ready at 843 ms. Once playing, an early end and a stalled response
both switched to a complete cache copy in one session with no inserted
silence. In five local runs a slow primary alone took a median 492 ms
to produce samples. Two formats took a median 51 ms.

## Successful personal starts had no timing information

The player log now groups phases by a process-local number. For example,
`play=7 stage=first_pcm ms=184` gives the elapsed milliseconds since the
start of that action. Compare `extract_start` and `extract_end` for catalogue
work, `source_ready` or `cache_hit` for the decoder input, `first_pcm` for
the first decoded samples and `first_output` for the output callback.
`open_failed` marks a failed preparation. Multiple attempts keep the
same number. These timing rows omit titles, URLs, credentials and headers.
The callback and the first positive panel clock are software observations.
Neither measures the physical speaker or predicts a provider's response.
