# Music source diagnostics

## YouTube sign-in methods on Windows

**Symptom.** The panel offered the same six browsers on every machine.
Helium and Yandex Browser were missing. The same retry prompt covered a
busy browser, a protected session and a rejected video. The file choice
did not explain what the file contained.

**Cause.** The panel and the server kept separate lists. The sign-in code
also replaced all nonzero extractor exits with one message. A browser
directory can exist without a usable signed-in session.

**Fix.** On a current [personal challenge](bugs-settings.md#youtube-sign-in-challenge),
the local panel can request or refresh the detected methods. Discovery
checks standard directory metadata only. The response includes display
labels, fixed identifiers, compatibility flags, tool availability and the
canonical YouTube link. Opening the link is a separate website action.
It cannot connect an account to Luma. The bundled tool has
[no supported YouTube OAuth flow](https://github.com/yt-dlp/yt-dlp/wiki/Extractors#logging-in-with-oauth).

| Offered when detected | Scope |
| --- | --- |
| Chrome, Edge, Firefox, Brave, Chromium, Opera, Vivaldi, Naver Whale | Native Windows names from the [yt-dlp options](https://github.com/yt-dlp/yt-dlp#filesystem-options). The helper chooses its recent profile. |
| [Helium](https://github.com/yt-dlp/yt-dlp/issues/14638), [Yandex Browser](https://browser.yandex.com/help/ru/personalization/profile) | The Chromium profile option is limited to the browser's own standard Default directory. |
| [Opera GX](https://github.com/yt-dlp/yt-dlp/issues/13988) | The Opera profile option points only to Opera GX Stable. |
| [LibreWolf](https://github.com/yt-dlp/yt-dlp/issues/16751), Zen Browser | The Firefox profile option requires a single unambiguous directory in that browser's own profile root. |

These last three rows use the standard profile API. Compatibility is
conditional. Nonstandard locations, ambiguous derivative profiles and
missing directories are omitted. [Windows session protection](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html)
can prevent use even after exiting a browser. Luma does not disable it,
switch accounts, fall back to another browser or install software.

A separate confirmation submits an ID. The server refuses extra fields,
paths and command-line fragments. Discovery and retry both validate the
challenge. A missing bundled helper disables retry. The native picker
still accepts only an existing YouTube-only Netscape session file.
Never share a session file. The reuse checkbox starts unchecked and
clears on a different choice. Only fixed localized errors can reach the
panel, including protected, locked or missing sessions, denied access,
unsupported options, unavailable videos, renewed challenges, rate
limits, connectivity and unknown failures. Logs and playback headers
must never include private diagnostics or cookies.

**Verification.** Checked the bundled Windows tool 2026.12.12 using
version metadata and help only. Rust fixtures use empty temporary folders,
including a Unicode path, and synthetic error text. They check all 13
identifiers, missing and ambiguous roots, option injection, stale targets
and a private marker in a long diagnostic. Panel tests cover refreshing the list, changing
permission, file-only mode, missing tools and late results. An isolated
Chromium session exercised the actual panel in both languages at seven
widths with intercepted local responses, including cancellation,
reopening and retries. No installed profile, session file or online video
was used to verify account access.

## Website sign-in and track access

**Symptom.** Selecting a detected browser looked like signing in. The
dialog showed a long file explanation and a generic refusal even when an
earlier tool warning explained why access failed.

**Cause.** Discovery only checks directory metadata. The browser may
protect a session or use another profile. The shared helper suppressed
warnings, including session expiry before a final sign-in challenge.
Getting a playable public response cannot establish an account identity.

**Fix.** The main action opens the fixed [YouTube sign-in page](https://www.youtube.com/signin)
through the system browser. The player validates the current personal
challenge first and accepts no URL, session or profile in this action.
The [shell result](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shellexecutew)
only confirms dispatch. Luma does not poll the browser or start a retry.
[YouTube Data API authorization](https://developers.google.com/youtube/v3/guides/authentication)
covers API resources such as playlists. It cannot authorize this playback
helper. [Chrome](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html)
and [Edge](https://learn.microsoft.com/en-us/deployedge/microsoft-edge-browser-policies/applicationboundencryptionenabled)
can bind protected data to the browser on Windows.

Only a separate confirmation starts a check. Only sign-in checks retain
private warnings within the existing bounded error buffer. The parser
returns fixed messages and preserves a specific network or video denial.
An export with only expired rows is rejected before use. Zero or empty
expiry means a session cookie and establishes no account status.
The optional permission label describes reuse until exit. A check ID
binds cancellation to the current attempt, even across multiple docks.

**Verification.** A separate debug instance served its embedded panel to
an isolated Chromium profile. Four empty browser directories and a local
diagnostic stub produced the sign-in challenge, the Helium protection
message and a slow guest check. Cancelling preserved the queue and the
challenge. No private diagnostic marker reached the responses, JSON files
or log. Separate browser fixtures exercised six viewports from 280 × 410
to 1366 × 868 in Russian and English. They intercepted the website action
to keep the system browser and real accounts out of the test. The tests
also cover invalid and expired synthetic exports, late cancellations,
stale challenges and conflicting network and profile diagnostics.

## Retry a personal YouTube track without an account

**Symptom.** The sign-in dialog obscured the existing guest retry. Play
can resume a paused song, but it controls the previous song when a
different selection is waiting for verification.

**Fix.** Both challenges already revoke temporary permission in Luma.
The guest button clears the panel selection and consent, then sends one
action bound to the instance, prompt and entry. The existing resolver
uses the canonical public or unlisted video, the configured route and
the bundled helper. It explicitly disables file and browser cookies and
sets both retry counts to zero. A lookup can involve multiple HTTP
requests. There is no automatic second attempt. Browser data is unchanged.
An access challenge can still require sign-in.

The normal playback path reuses a successful lookup. A refusal retains
the prompt, personal queue and position. Skip advances from the held
choice or the paused track. It cannot skip an unrelated predecessor.
Stale prompts, extra source or consent fields and paid requests are
ineligible. The old Play and Disconnect controls remain available.

**Verification.** Mocked engine tests cover single lookup, stale and
mixed input, resume, keeping the previous song live and explicit skip.
The panel tests cover rapid clicks, late results, no bundled tool and
cleared consent. An isolated Chromium run exercised the real panel in
Russian and English at seven widths with intercepted responses for
failure, skip and success. No browser session or online recording was used.

## SoundCloud fallback after a failed YouTube lookup

**Symptom.** The player could report that no suitable recording existed
when a search had actually returned entries. The old message combined
empty results, failed matching, inaccessible audio and failed detail
checks. For a clicked selection the sign-in dialog dropped this reason.

**Cause.** The [SoundCloud extractor](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/soundcloud.py#L380-L404)
can provide an array of publisher credits and a different uploader.
[Flat processing](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/YoutubeDL.py#L1956-L1971)
fills common fields on a copy and can return the original entry.
[SoundCloud distinguishes the performer from the account](https://developers.soundcloud.com/blog/api-artist-metadata/).
With only the array present, the old adapter returned the label as
the artist. A matching account could also hide conflicting credits.
The old log alone cannot identify which condition affected a real song.

**Decision.** Keep the [existing fallback limits](bugs.md#repeated-attempts-to-play-unavailable-youtube-recordings).
Inspect at most five results, verify at most two public pages and keep
one 18-second deadline. Check both title fields, artist boundaries, all
listed credits and version markers. Whitespace, separators and a small
list of upload labels are normalized. Missing or nonpositive candidate
duration fails. A known target retains the existing five percent tolerance
clamped to 3–12 seconds. No fuzzy score or new duration threshold is used.

An explicit credit outranks an artist named in the title and corroborated
by the uploader. The second case also requires a known original duration.
The account alone cannot certify a match. Collapse duplicate public URLs.
Two different pages with the same best evidence stop automatic replacement.
Check the returned page, credit, title, version, duration, public access,
selected audio formats, blocklist and order rules again. A weaker credit
on the detail page cannot win. Private links, previews and DRM stay out.
The original queue entry and existing rules for starting a fallback stay
in place.

The dialog shows only a fixed localized reason for the current challenge,
including no hits, insufficient source data, incompatible metadata, tied
results, access or preview restrictions, player policy, loss of connection,
timeout and failed verification. The retryable sign-in state survives an
offline second source. Catalogue imports still distinguish a definitive
miss from a lookup failure.

**Offline verification.** The same [synthetic rows](../src/music/fallback/fixtures.rs)
were evaluated through the old and new eligibility checks. The old lookup
returned the uploader for the array-only credit. These are targeted
fixtures. They do not measure catalogue accuracy.

| Decision on the 30 rows | Before | After |
| --- | ---: | ---: |
| Accepted out of 9 intended matches | 5 | 9 |
| Accepted out of 21 negative controls | 7 | 0 |

The four recovered cases use two array-only credits and two service
labels. The seven new refusals cover conflicting or incomplete credits,
an uploader without a byline, a private result, a secret link and a nested
preview. Additional offline tests reverse candidate order, duplicate a URL,
simulate a changed detail page, hit both search limits and inject network
and verification failures. No live catalogue, playback or sign-in was
used. A match based on metadata cannot prove identical audio.

See [Music proxy diagnostics](bugs-music-proxy.md) for neutral site
checks, saved credentials, CONNECT recovery and YouTube audio timeouts.

## Source errors and one startup check per tool

**Symptom.** Some lookup failures displayed the first line from yt-dlp.
That could be a warning preceding the real failure, a private location,
an option intended for a terminal, or a signed URL. A missing helper
could cause a personal playlist to move through more than one entry.

**Cause.** Formatting raw text mixed presentation with decisions about
retries, alternate sources and manifests. Presence of an executable did
not show whether it worked. A local configuration failure could appear
to be a problem with the recording.

**Fix.** Drain stderr continuously, retain at most its last 16 KiB in
memory and classify the last error. The handler returns fixed messages
in the current language. It shares categories across ordinary lookups,
YouTube sign-in and SoundCloud. Explicit YouTube verification, known
rights claims and format retries retain separate handling. A proxy
configuration failure or an unusable shared helper can hold a personal
track for manual retry or skip. The existing viewer order path stays
separate. No source restriction is reset by a retry.

After serving the panel, Luma schedules one background pass with a
1.5-second grace period. Checks run in sequence at below-normal priority
on Windows, each with a five-second timeout. They use the adjacent
`tools` directory and never search PATH or invoke an installer.
The process remembers results in memory until exit. A failing check
alone does not block playback, generate a notice or change user settings.

| Component | Offline check |
| --- | --- |
| FFmpeg | Version banner and 16 mono samples of generated silence on stdout |
| Deno | Local version against [yt-dlp's minimum 2.3.0](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/yt_dlp/utils/_jsruntime.py) with [update checks disabled](https://docs.deno.com/runtime/reference/env_variables/) |
| yt-dlp | Version only, with user configuration, plugins, updates, cookies and cache disabled |
| ffprobe | Version when present. Optional and absent in the standard package. |

**Verification.** Synthetic tests cover missing and truncated files, runtime
compatibility, invalid banners, failed PCM output, repeated checks, long
warnings and private markers in both languages. In two guarded runs of
the packaged helpers the sequential checks took 685 and 398 ms after the grace
period. This is separate from the time to serve the first state response.
Use the ignored `portable_proxy_and_missing_tools` test with
`LUMA_PORTABLE_ZIP` for the packaged executable or without it for the
Cargo binary. The test copies only the executable into a disposable
directory and uses a loopback proxy with a synthetic 407 response.
The debug copy served settings in 872 ms. Play after the background
check reported the missing yt-dlp with the same queue entry. The test
also checks that the log and responses omit the synthetic credential.

### Cold process creation could stall the panel during the check

**Symptom.** The first state reply took 211–227 ms in `3b018a5` and
213–228 ms in the initial candidate `ade1912`. A four-run comparison in
old/new/new/old order on an empty profile looked fine at first. During
the background checks the longest state response rose from 16–17 ms
to 263–278 ms in the new build.

**Cause.** In the pinned Tokio 1.55.1 package, `Command::output` calls
`spawn` before returning a future. A Windows process launch could block
the runtime worker serving the panel. Keeping the same candidate and
varying the tools in the temporary copy gave a 16 ms maximum without
helpers, 178 ms with only FFmpeg, 274 ms with only Deno and 18 ms with
only yt-dlp. The first stalls began near the 1.5-second grace period.

**Fix.** Dispatch process creation through `spawn_blocking`. Keep the
piped result, cancellation on drop, timeout and sequential order. The
checks never run on the audio callback.

**Verification.** Use a fresh directory, a muted empty profile and one
runtime worker. After the first state reply, poll `/api/state` every
75 ms for 3.65 seconds. Flag any reply longer than one polling interval.
Under the same CPU limit, two debug copies peaked at 266 and 283 ms
before the change. Two fixed copies peaked at 26 and 28 ms. The results
describe local stress tests. Desktop loads and file caches vary.

### A cancelled decoder could lose a provider pause

A 429 could arrive while the media pipe was still open. Recording it only
at EOF let cancellation or an unrelated cache write failure discard it.
The next preload also slept until its original deadline even after a later
response extended the pause. It could spend its one retry too early.

Record a refusal when it arrives. Extend that same pause on a subsequent
Retry-After without counting another strike. When there are several
headers, honor the longest valid wait. Recheck the deadline before the
nearest successor retries. Promotion and cancellation still stop the wait.

The serial mock fixtures keep the writer open and cancel the consumer
after 429 and 503 responses. They check a 150 s minimum, multiple headers,
an elapsed HTTP date, one strike and an extension while a retry sleeps.
The tests use an in-memory pipe and a local clock. No live provider is
involved.

The batch command looked for English text or a numeric status. A typed
provider refusal uses localized text and bypassed the panel's local pause.
Check the error type first and retain the text fallback. The dock test
verifies both forms and keeps local queue saturation separate.

### Sharing lookups exhausted a Windows test worker stack

The batch rejection test overflowed the default stack even in isolation.
Passing the extractor by value nested its state in the cache initializer
and each outer timeout. Pin each fetch in the caller and pass a reference
through the sharing layer. With the same debug toolchain, the listing
future shrank from 68,944 to 6,712 bytes and the command future from
208,440 to 24,232 bytes. These are type sizes, not peak stack usage.
The original consent, ticket, path and private link checks passed without
changing the stack limit. The temporary size probes were removed.
