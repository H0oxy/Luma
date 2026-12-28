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
