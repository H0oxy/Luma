# Paid requests and Twitch session recovery

## DonatePay reconnects

- **Symptom** After notification 100, a disconnect and a failed history request, notification 102 could hide a paid request with ID 101.
- **Cause** Live delivery and recovery advanced the same cursor. A failed page returned control to the socket, and another gap existed between a successful page and the next subscription.
- **Fix** Keep separate live and recovery cursors. Start one recovery pass when the replacement subscription succeeds or fails. Continue receiving live messages while retrying the interrupted page, respect the v1 delay and rate limit, and merge cursors only after recovery succeeds. The receipt journal deduplicates overlaps. With no previous ID, the first successful fallback still establishes a baseline without importing old donations.
- **Verification** A local notification fixture returns HTTP 503, blocks a journal write, delivers 102 over the live path and then returns both 102 and 101. Each payment enters the intake channel once. A full page of 50 stale IDs keeps the same cursor for the next retry on a live socket or a new connection after a disconnect. The regional WebSocket fixture checks the subscription acknowledgement.

## DonateX rotation during exit

- **Symptom** A normal exit could leave a spent refresh token on disk.
- **Cause** Shutdown aborted the feed while the provider was returning a replacement pair.
- **Fix** Serialize rotation and shutdown. Close intake, let an in-flight exchange finish within its existing 15-second request timeout, stop the feeds and retry any outstanding credential write. The original grant must still own the response.
- **Verification** A loopback token server holds a replacement pair until shutdown starts. A newly opened player reads both new tokens. Separate tests replace or disconnect the account during a refresh.

## Donation receipt publication

- **Symptom** A power loss could discard a receipt that had already been accepted in memory.
- **Cause** The old atomic replacement flushed a buffered writer without asking the filesystem to sync the temporary file.
- **Fix** Use `store::write_synced_json` for pending and completed receipts. Sync the file before atomic replacement, then update the in-memory book and release the request to the queue. Complete a receipt after its terminal history is saved.
- **Verification** Block replacement for each transition and check that failed intake sends nothing, completion stays pending and retry succeeds. Restart tests reconcile a saved history entry with a pending receipt. These tests exercise write failures and process restarts. They cannot establish hardware power-loss guarantees.

## Stale Twitch docks and abandoned reward edits

- **Symptom** An old dock could sign out a newly connected account or create a reward on another channel. An obsolete edit could block future edits indefinitely.
- **Cause** Several commands operated on whichever session was active when the server executed them. The editor kept its previous reward ID and retry timer across account switches.
- **Fix** Return the player instance and session number with `/api/twitch`. Require both for Twitch commands and recheck the session after acquiring the command lock. Advance the number on login attempts and session resets. Discard abandoned edits, including pending timers and invalid fields, on session changes and reward removal. A failed edit can also be explicitly canceled.
- **Verification** HTTP fixtures reject missing, stale and replayed references. A queued logout waits through a session change and then fails. Dock fixtures cover stale responses, account replacement, reward removal, failed saves and obsolete retry callbacks.

## Reward creation

- **Symptom** A fractional price could become one point and a fractional cooldown could be disabled. A purchase arriving before the creation response could remain unprocessed until reconnect.
- **Cause** The creation form bypassed edit validation and the server silently defaulted malformed numbers. EventSub could report a new reward before the player knew its ID.
- **Fix** Validate creation and edits in the panel and backend. Prices must be positive integers and cooldowns must be integers from 0 to 604800 seconds. Request a Helix reconciliation immediately after installing a new reward ID, including when its local save fails.
- **Verification** Rust and dock fixtures check invalid fields and the valid upper cooldown boundary. A delayed creation response lets the first purchase arrive early. The signaled scan recovers it once and a later redelivery is ignored.

## Twitch cancellation after acceptance

A cancellation from Twitch used to leave the last accepted song in the
panel state and both an acceptance and a rejection in widget replay.
An already accepted request now uses the same removal event as a direct
queue edit. Only a query still under review gets the decline card.
Twitch's confirmation still settles the local history entry.

The server test covers a playing song, a queued song, a pending check and
a repeated cancellation. A [browser check](audit-playback-and-widget.md)
verified that the newer card survives, replay contains only the removals,
and playback continues without a second decision.

## Paused skips and completed rewards

A chat skip could finish a paused request while waiting for a vote count.
Check the pause state at receipt and again under the engine lock. Tests
hold the direct skip and the winning vote across Pause and verify that
the decision waits for an active skip.

Confirming a reward used to erase its ID. Replaying a notification after a
restart could admit it again. The last 200 history rows now guard against
redelivery. Keep the final redemption ID local and omit it from the API.
Tests restart after four outcomes and also accept a new redemption.
IDs already erased by older versions cannot be recovered.

## Donation rules after restart

Removing the request prefix could turn a song title into a roulette
command. Persist the original choice with the accepted receipt. Legacy
receipts keep the previous interpretation because the full message was
never stored. A local donation fixture reopens a literal song request and
rejects an old roulette command when roulette has been disabled.

Translated labels could bypass a viewer block. Stable service keys now
match old bot and DonateX test labels across languages. Tests verify the
display label, replacement of an existing block and separation of the
real DonateX feed.

## Viewer checks after a music route change

Two concurrent viewer checks could wait on the old connection after a
switch from A to B and back to A. Matching the settings missed the change
of route. Conversely, two public YouTube links to one recording could
trigger two checks because their strings differed.

Match a public video by its canonical page, unchanged rules, urgency and
route revision. Keep a separate reservation and final rule check for each
viewer. An interrupted lookup restarts for live reservations under the
original 25-second deadline. If a completed result waited in FIFO order
during a route switch, retain its verified metadata and discard the old
stream.

An offline test blocks a shared lookup, cancels Alice, changes the route
twice and completes Bob with a new result. Additional assertions cover
short and full video links, a different ID, another host, changes to
request rules and a stale stream waiting for insertion.

## Direct file probes survived a change of route

The catalogue lookup watched the selected route. The preceding file
probe could finish on the old connection, even after switching away and
back again. That let a stale response fill a missing duration or add a
manual recording to the queue.

Watch file probes and catalogue lookups through the same engine change
notifications. Require the exact route revision and a still-pending
playlist row for background fills. Stop on cancellation before falling
back to a second source. Check the revision under the engine lock before
inserting a manual recording or committing a library update.

The loopback WAV fixture starts each probe, changes the route twice and
then waits for the response. Both stale results were accepted before the
fix. The fixture now rejects both and fills the duration on a fresh probe.

## A late refusal left queued lookups waiting

A provider response could arrive when all three lookup permits were
occupied. New requests saw the pause. A background lookup and a click
already waiting for permits could time out before seeing the refusal.

Listen for the same rejection while waiting for provider capacity,
the shared extractor or the start timer. Keep the final clock check.
A 503 only triggers the pause with a valid Retry-After. A running
request keeps its permits. Other providers keep their normal queue.

With all three permits held, the two waiting mocks still had no result
at a 200 ms deadline. After the change both returned the typed rate
limit in 175 µs in one run. A separate case holds the shared slot and
the launch timer, delivers a 503 followed by a header and checks that
both waits end. The unrelated provider completes once a slot opens.
No extractor, browser or external request is needed for either case.
A zero or expired header arriving after a pause has ended previously
woke new callers with a false refusal. The late-header check now tests
zero, a past date and a positive extension in that order. The first
429 still triggers backoff even with a zero Retry-After.

The cache also bounded active keys but previously retained unlimited
pending callers on the same key. Allow 32 callers including the leader
and reserve four additional places for urgent work. Count the live
owners under the index lock. A cancellation frees its place. The test
fills the group, admits a click, rejects a background duplicate as busy
and retries after two cancellations. Ready cache hits need no queue.

## A duplicate search could wait on a refused background import

Two callers can share a public metadata lookup. A provider refusal
woke tasks waiting for capacity but missed those waiting for the
same result. They could wait until the helper closed its output.

Watch for a refusal while waiting on an unfinished entry and check
the clock for callers joining during the pause. Give a ready hit
priority. Only the caller running the fetch should keep waiting for
the helper. It may still receive usable data. Track ownership when
initialization begins because a cancellation can promote a waiter.

In a local search mock, two clicks on the same query before and after
a 429 both missed a 100 ms deadline. They now receive the rate-limit
error while the owner stays open. The 503 case starts with a cancelled
owner and waits for a valid Retry-After. Both cases verify that the
result remains reusable during the pause without another fetch.

## Switching tracks discarded a refusal during stream lookup

A YouTube extractor could report a refusal while a promoted preload was
still looking up its stream. Switching tracks cancelled the process and
discarded the warning. Even a successful lookup could lose an early
warning after 16 KiB of newer diagnostics.

Process complete lines as they arrive, using one response log per
extractor. Keep a split line in the existing bounded private tail.
Inspect an unterminated final line at EOF. A refusal survives cancellation
after the line has been read. The extractor still stops with its caller,
and a usable result can finish without clearing the pause. The launch
limit covers subsequent lookups, not every request a helper has in flight.

Two serial, offline tests failed before the fix. In-memory pipes now
exercise 429 and 503 with split status and Retry-After lines while the
writer stays open. The next admission stops before its launch callback.
Additional cases cover a final header without a newline, eviction by a
long warning, one backoff for two warnings and an unrelated provider
returning the same diagnostic text without changing the YouTube clock.

## A queued album scan reopened a file already supplied by playback

A cache check ran before waiting for a decoder. Playback could publish
a complete file during the wait and the scan would still issue a range
request. Watch the file and the matching numeric profile while awaiting
remote work. A ready profile finishes the row without charging the scan
timer. A ready file drops pending network work and takes the local path.
If a native decoder already started, keep its handle and await its
result before trying a local fallback.

The loopback WAV regression holds the analysis slots, publishes the file
and releases the slots. Additional requests dropped from one to zero.
Separate tests publish an unrelated key, an incompatible cut and then a
matching profile without releasing a decoder. A blocked native decoder
also supplies its original result after the file arrives. The fallback
for a refused byte range and separate local edge windows still pass.

## Queueing the next album row reopened its public stream

The dock's queue action created a manual entry from the saved row. If
that recording was already next in the album and the local file was
still pending, the new queue ID lost the resolved input. The resolver
could ask for the same recording again before playback.

Keep the new ID, saved metadata and a separate readiness cell. Inside
the prefetch horizon only, reuse the existing public, repeatable YouTube
stream for the same video ID and current route, checked at most 30 s
ago. Reject an input checked before a route change, including a return
to the same proxy. Held entries stay cold. Ordinary playback checks
still apply.

The router regression sends the real queue command against a prepared
album neighbor with no file. Both the manual entry and its forecast
retain the same verified stream object. The test rejects expired,
foreign-route, pre-change, non-repeatable and different-video inputs.
It substitutes the lookup result before yielding and contacts no site.

## The first queue position kept the wrong retry after a reorder

During a provider pause the original first entry retained its delayed
attempt after a drag. The new first entry had already ended its task.
Moving the existing jobs preserved that decision.

Publish the forecast entry ID before deduplicating files. A refused
preload waits until that ID is next, then checks again after the
provider pause. An explicit selection or a paused player clears the
target. Activation, eviction from the forecast and a completed local
file can end the wait without a new lookup. A job still gets at most
one extra attempt for the provider refusal.

The serial fixture closes admission with a simulated 429 and moves B
ahead of A through the queue command. It then selects a viewer entry
with B's recording. Both personal jobs wait past the deadline. Removing
the viewer lets only B continue. Removing B then releases A. The test
supplies local outcomes before the pause expires. A separate regression
checks that the pause command revokes an old forecast before the worker
runs again, that resuming republishes it and that changing the music
route discards the old task.

## Opening a mix could start unwanted source scans

The default playlist switch scheduled remote analysis of each distinct
uncached non-YouTube recording in scope. A list without useful profiles
could also end in an error. Estimates and starts now default to saved
measurements and local files. The panel offers eligible links as a
separate choice for the displayed scope. The server still enforces the
site list. Viewer playback and ordinary preloading are independent.

A skipped file must stay eligible on a later pass. A local scan takes
a reference to the file when its group reaches the decoder. If the cache
evicted it, the job neither opens the link nor marks the pass complete.
The same applies to a link deferred before the first decoder turn.

An isolated command test counted one loopback read for two copies before
the change and zero by default afterward. Reopening the enabled mix,
restoring the order and selecting links caused one read for both copies.
The unmeasured YouTube row stayed deferred. A second test holds the
decoder, evicts the next WAV and restores it. Only the missing profile
is due on the next pass. The panel test changes scope, invokes a stale
button and verifies that a cancelled explicit start cannot carry link
permission into the next click.

## Timed preloads doubled the original retry

An upcoming YouTube entry with fallback enabled could make two primary
lookups on every network timer. If a timed attempt met a 503 with
Retry-After, the task ended before its one eligible post-pause attempt.
Only the initial call passed through the refusal handler.

Distinguish the first preload from a delayed lookup. The initial quick
retry remains available for a transient failure. The 1, 5, 20 and 60 s
timers each get one primary lookup. A refusal at any step can spend
one delay shared across the job. Recheck the live successor, promotion
and local file before trying again. A new pause still blocks all starts
through the shared provider gate.

The isolated test intercepted the extractor after admission, with a
one-word title that cannot start a second catalogue search. A continuous
network failure went from 10 starts to 6 over the original timers.
A foreground personal choice still made one attempt and a viewer request
two. These are counts of mock extractor starts. No site was contacted.
A second case returned a 503 on the first timer, requested 17 seconds
and then returned 429. The old task ended at the 503. The new one
waited for the requested interval, then stopped at the second refusal.

## A second click replaced the same album opening

While a row was loading, another click allocated a new entry and moved
the queue boundary past intervening manual additions. Keep the pending
selection or the same direct startup generation until playback begins.
Match the playlist, URL and row ID. A new occurrence can reuse a public,
repeatable YouTube stream checked within 30 seconds on the same route.
The Auto successor was missing from this lookup because it bypasses
regular preloads. A cross-album test shares its stream and checks that
the entry, lookup cell, starting position and plan stay independent.

The dock command tests hold an unresolved lookup across two clicks on
both startup paths. Only the earlier manual entry stays on hold. They
also cover a different copy, replay after output, pause, seek, recovery,
changed background, automatic advance and stale or private streams.
