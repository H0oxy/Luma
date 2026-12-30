# Proxy feedback and IPv4 TLS proxies

**Symptom.** Saving a proxy gave no evidence of connectivity. An HTTP
proxy can tunnel an HTTPS site using CONNECT, while an HTTPS proxy also
encrypts the hop to the proxy. The old setting accepted only HTTP.
[FFmpeg's TLS transport](https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/tls.c)
uses HTTP CONNECT only for an HTTP proxy URL. Passing an HTTPS proxy
URL directly to that option can send the connection to the origin.

**Fix.** Save and check are separate. A click checks only the saved
revision, once, within eight seconds. Luma opens a tunnel to
`www.google.com:443`, checks its certificate and expects a 204 from
[`/generate_204`](https://android.googlesource.com/platform/packages/modules/NetworkStack/+/562658beeccdc8d89d6489d662fc8a57af358a36/src/com/android/networkstack/util/NetworkStackUtils.java).
No account, redirects, IP lookup services or music requests are involved.
A successful probe does not establish access to a catalogue. Changing
the route invalidates the response. A concurrent check is declined.
The expandable help offers four examples with a documentation-only IPv4
address. Each copy button reads its own static code sample. Opening or
copying an example neither changes the saved proxy nor starts a check.

Settings replies omit user information. Only an explicit reveal action
from the local panel with a matching instance and revision can read the
saved URL. The field hides again on collapse or tab switch. Credentials
remain in the user's local settings. [HTTP Basic](https://www.rfc-editor.org/rfc/rfc7617.html#section-4)
over a plain HTTP proxy exposes them on the first hop. HTTPS proxies
need a trusted certificate matching the supplied IP address or host.

## Returning to settings lost the last proxy check

Tab changes used to discard the result and the next settings read showed
only “Saved”. The existing proxy URL and credentials already survived a
restart. Now one optional record in the same private settings file holds
the outcome, duration, UTC timestamp and a binding to the exact saved URL.
Only the outcome code and times reach the panel. Editing or clearing the
route removes the record in the same write. Offline edits invalidate it too.
The panel shows the last check in local time, hides credentials on leaving
and never runs a probe to refresh the label.

The router and panel fixtures cover a successful check, a 407, a late
reply, reloading the panel, restarting the player and changing only the
username or password. No credentials are copied into the check record.

## Proxy transport checks

Luma uses the [yt-dlp Requests handler](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/yt_dlp/networking/_requests.py)
for TLS proxy support when available. For FFmpeg each HTTPS input owns
a temporary loopback adapter. It accepts a per-input random credential
and the selected CONNECT authority only, verifies the proxy certificate
and closes with the child. FFmpeg verifies the stream certificate.
Plain HTTP inputs and switches to other servers are unsupported on this
route. There is no fallback to a direct connection.

## A reset before the proxy authentication challenge could block playback

A successful settings check could coexist with zero decoded frames.
FFmpeg 9.0.2 and 9.1 both sent an anonymous CONNECT, then Basic after
a 407. Both decoded the same four samples. Both failed with Windows
10054 when the loopback proxy reset the anonymous connection instead.
The settings client and the packaged resolver sent Basic immediately.
This reproduces a failure mode without identifying the cause at a live proxy.

On this specific CONNECT read reset, playback before its first PCM frame
and a separate background copy before its first cache write may each
retry once for HTTPS through the same authenticated HTTP proxy. The
existing local adapter restricts the target and sends Basic on the first
upstream request. FFmpeg verifies the stream certificate. An explicit
proxy refusal or another reset holds personal playback without a retry
loop. A generic FFmpeg 4xx alone cannot identify a bad password.
The Windows test filters `proxy_reset_before_pcm` and
`proxy_tls_endpoint_and_packaged_helpers` exercise the two failures,
exact PCM, credential isolation and absence of direct traffic.

**Local verification.** The panel tests cover both languages, narrow
screens, masking, stale results and all error messages. Router fixtures
reject a missing origin, an injected destination and stale revisions.
The opt-in Windows test in [loopback.rs](../src/music/proxy/loopback.rs)
uses an ephemeral CA and a local HTTPS origin. It checks the proxy and
site separately, verifies reqwest and four exact PCM samples from the
packaged FFmpeg, and requires the packaged yt-dlp to reject an untrusted
proxy without contacting the origin. The same helper accepts the local
proxy and a neutral response with that CA trusted only by the test
process. Neither run opens a direct socket. No certificate is installed.

## YouTube returned metadata but no audio

See [track startup](playback-starts.md) for the later shared deadline,
route revision checks and the handling of generic network outages.

**Symptom.** The test page responded, then the same song stayed at zero
with repeated lookups. A separate diagnostic with a public, non-musical
recording had already seen a successful proxy CONNECT and no audio bytes
with both FFmpeg and another client. That observation does not identify a
provider fault. Repeating the request is unnecessary for product tests.

**Cause.** The resolver and decoder already shared the configured proxy.
An initial TLS read failure on the media host was classified as a general
network outage. That recovery path can wait indefinitely. The manual
selection path made the same decision while the previous song played.

**Fix.** Observe the real decoder before its first PCM frame. Require a
YouTube page, a googlevideo.com host or subdomain and a configured proxy.
Keep a proxy refusal, a failed certificate, a TLS read error and an
unconfirmed decoder deadline distinct. Only repeat a transient audio open
once. A fresh lookup keeps the same proxy. Never diagnose a 407 from an
unspecified 4xx. Do not fetch a separate sample or expose signed URLs.

On a repeated failure, hold the personal song for Play or Skip, and stop
outstanding cache work on that pause. A failed manual switch preserves
the audible predecessor and the queued row. The neutral site check keeps
its own timestamp. A later successful remote audio open or a changed
route clears the in-memory warning. A successful site check cannot clear
an audio warning. No audio diagnostic is written to the settings file.

**Verification.** Use the `youtube_audio` Rust filter and the proxy tests
in [web.test.cjs](../tests/web.test.cjs). Cover mixed TLS and HTTP errors,
lookalike hosts, failed and successful opens, queue retention, expired
settings revisions and the absence of implicit checks. Local fixtures
are evidence of player behavior only. They cannot establish availability
of a particular remote audio server.

FFmpeg 9.1 on Windows produced the same TLS pull error and code -138
when the test proxy accepted CONNECT but the TLS peer did not answer,
and when the peer completed TLS and read the GET without replying. The
test used a 1.25 s read timeout. The application still uses 15 seconds.
A closed TLS response instead produced an early-end warning followed
by a TLS I/O error. With a rejected Basic challenge, the native path
reported an unspecified 4xx, while the separate proxy check identified
407. The ambiguous response stops automatic retries without accusing
the user of entering the wrong password.

## Covers bypassed the saved route

**Symptom.** The player could have a working audio route while the dock,
an OBS scene or the desktop widget still showed a blank cover. Each view
could also request the same image independently.

**Cause.** Browser fetches, image elements and error fallbacks used the
remote URL directly. Only the native desktop card read the music proxy.

**Fix.** The panel, playlist rows, search, history, transition preview,
gallery, OBS, desktop themes and order notices now request image bytes
through a marked local POST to `/api/artwork`. Both pages restrict image
sources to local assets, blobs and inline data. The Windows fallback
shares the same Rust cache. Changing the saved route cancels old work
and replaces the cache. Views receive a revision number only.

Only listed HTTPS image hosts and standard ports are eligible. The
client rejects redirects, URL credentials, oversized responses and
unknown file signatures. It sends no browser headers or account data.
An unreachable proxy or an unsupported host leaves a placeholder.
The connectivity check, audio resolver and decoder remain independent.

The cache holds at most 48 entries and 16 MiB of completed image data.
Each response is limited to 4 MiB. The same URL shares a transfer while
any view still needs it. Different resolutions have separate URLs.
Successful results expire after ten minutes and misses after 20 seconds.
At most three downloads can run per route, with two artwork requests per
page. Only nearby playlist rows load, and playback takes the next slot.

**Verification.** Run the `artwork::tests` filter, then the ignored
`artwork_route_shares_one_authenticated_tunnel_between_native_and_web_clients`
test on Windows. Local HTTP and HTTPS proxy fixtures verify a single
authenticated tunnel, a valid PNG, no incoming credentials at the image
origin and reuse by three browser clients plus the native reader. Tests
also cover cancellation, 407, cache limits, route changes, host checks
and local-origin requirements. The browser suite covers failed images,
late results, idle tiles, rapid skips and recovery on the same song.

## A cover refusal triggered more requests for the same recording

The image endpoint returned 404 for a 429 with Retry-After. A large
cover then tried four resolutions and other visible rows could continue
through the same CDN. Caching one failed URL for 20 seconds did not
cover the other sizes or preserve the server's deadline.

Use the same admission clock, Retry-After parser and increasing backoff
as public lookups, with a separate clock for the YouTube artwork hosts.
Space image starts by at least 125 ms within the existing three download
slots. A provider pause also stops optional artwork. An image-only
refusal leaves playback admission and unrelated image hosts available.
A route change cancels old downloads but keeps the image pause. A
successful in-flight request cannot shorten it. Cached images stay
available and blocked misses cannot evict them.

The local endpoint returns 429 with the remaining wait rounded up to
seconds. The browser stops trying resolutions and waits before trying
the current cover again. A throttled thumbnail can retry on a subsequent
visit after the deadline. Scrolling does not create per-row retry timers.
An ordinary missing resolution can still fall back to a smaller one.

The four candidate requests dropped to one with a mock 429 and a
60-second wait. A 503 with the same header also made one call. The
local router returned the remaining wait and still served a ready GIF.
The queue fixture covered a 503 with an HTTP date, occupied image
slots, a round trip through another route and unrelated artwork.
Another test observed 134.82 ms between two mock starts, then refused
a queued third request. Browser tests cover expiry, the visible row
and the 404 fallback. All checks used local responses.

## Album rows requested the current cover while it was loading

The page could ask for other sizes of a video thumbnail while the player
was already retrieving its largest cover. The native cache shares identical
URLs, but different sizes have different URLs. Leave those rows in the
queue and give the free request slot to another cover. Once playback has
an image the rows can use its existing blob. A skipped song releases
visible rows to request their original images. Hidden rows cancel as before.

A 390 px Chromium dock with six synthetic rows held the playback response
until a different cover was visible. Compared with `a746f13`, local
`/api/artwork` requests fell from eight to four. Requests for the shared
image fell from five to one and its distinct sizes from three to one.
The album header and three rows used one blob instead of four. These are
browser calls to a mock endpoint. They do not measure provider traffic.
