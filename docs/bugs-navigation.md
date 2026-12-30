# Playback navigation and panel settings

## Rapid Previous and Next

Two presses of Previous on D could both select C while the decoder was
opening. Once C started, going back again discarded it. Next then jumped
from B to D or to an unrelated queue addition. A second dock click could
also reach the engine after the first switch but before the next panel frame.

- Count steps from the pending history position. Next unwinds pending
  steps. Failure leaves the previous entries and the playing song intact.
- On a successful switch, move the crossed songs into the personal queue
  in playback order. Replay entries have fresh IDs and no payment decisions.
  Keep the original queued request and its listening credit if it was still
  playing. A request that reached its end during the switch settles once.
- Keep viewer requests ahead of personal music. If a manual addition is
  waiting, put the interrupted playlist song before it. Otherwise resume
  the playlist at the interrupted song. Starting a specific playlist row
  clears automatic replays and keeps explicit additions available on hold.
- Both player controls send clicks in order. Within a one-second burst
  they can follow the exact entry acknowledged by the preceding command.
  A different track or player instance still rejects the stale operation.

The tests in `src/engine/navigation.rs` run both immediate and buffered
switches, a pending restart, cancellation, a decoder error, a viewer
request finishing mid-switch and a manual addition. The web tests check
the two controls against a delayed panel update and verify the replay label.

## Invalid settings and stale OBS edits

Malformed output names and a non-string proxy could reset routes. Browsers
omit the default port from HTTP origins, so the panel could also reject
itself on port 80. A password edited in one dock could overwrite a later
OBS connection change in another dock.

Check route types before mutation. Accept implicit HTTP ports only for
the existing local hosts when the configured port is 80. Compare the OBS
port shown by the password editor under the settings lock before saving.
The server tests exercise malformed routes, default port matching and
stale or mixed credentials. The store test
`every_player_preference_survives_a_restart` changes every default key,
plus interaction settings and request bans, writes a file and reloads it.

## Incomplete interaction settings

Saved chat commands without a roulette section could prevent the editor
from opening. An invalid follower duration or vote minimum could still
block saving after switching the control off. Fill missing sections from
defaults, keep saved commands and clear invalid hidden values. Web fixtures
exercise the old profile format and the resulting save request.

## Old results and hidden controls

Deleting the open playlist from another panel left search controls for
the old ID. Switching during a pending text lookup could also disable the
new list's add button. Reset the editor, cancel only its text lookup and
ignore a late response. A pending Jam start similarly checks that its
original dialog still owns the button.

The expansion slider could jump to the last saved value during a second
drag. Release only the current gesture. The Pulse Glass preview now
follows the drawing state and paused cards take queue changes immediately.
Opening broadcast history skips hidden order rows until the user returns.
The [browser checks](audit-integrated-playback.md) cover stale responses,
timing, both queue positions and the number of hidden history reads.

## An album continued the previous personal queue

Next, lookahead and the graph still followed the old personal queue.
A rapid second click could even advance the previous playlist.

At the first playable frame, hold the old personal entries by ID and
suspend Jam, including a first lookup still in flight. A failed selection
leaves the previous queue intact. New personal additions and history
replays play ahead of the album. Viewer orders keep their existing priority,
credit and resume rules. A held click remembers its retry policy until
handoff. A device failure clears the stream but preserves the ID even
if the album was deleted in flight. A test retries that same entry.
A successful click, new Jam or leaving the list releases the hold.
Drag within groups. The album wraps in its current order. Shuffle stays
explicit and Smart mix can restore the original slots.

The navigation fixtures select a middle row, wrap, interrupt, return to a
held entry, reject a move between groups and press Next before the pending
selection has audio. They compare the predicted and played entries. The
crossfade tests also cover equal URLs with distinct import row IDs.

## A late manual link displaced the next album row

Adding a link to the queue and then opening the middle of an album could
play the link next. The result depended on the time the source took to
reply. The queue allocated the manual entry ID only after the lookup.
A slow link therefore looked like a new addition to the album.

Reserve the ID before looking up the link. Retain the selection boundary
of the last album that started. Check capacity and the current block list
at insertion. An old link that arrives after the boundary goes on hold
without keeping a stream. The user can play it explicitly. A newer link
keeps its priority over album rows. A failed start leaves the previous
boundary intact. The same rule covers a single Spotify match, including\nthe time spent expanding a short share link.

A delayed watch resolver and a command against a loopback WAV both
reproduced the wrong priority before the fix. The tests now check the
prediction, Next, held entry recovery, an addition during a pending
switch, rapid Next, a failed switch and a delayed match.

## Album changes during a pending start

A failed cold start before a viewer request put the album row in the
order deque. It could survive deletion or run twice. A request interrupting
a history replay could instead lose the replay. Return failed album rows
to the library cursor. Preserve an interrupted replay with its own time
and no payment. A later explicit background selection also cancels a
conflicting album selection, including a pending sign-in or Auto preview.

The navigation fixtures keep or delete the failed album, continue through
Next and verify one viewer decision. They resume a replay at 28 seconds
and change the background with and without a sign-in prompt. The panel
command fixture changes the background while Auto waits for its decoder.

## Auto and Next disagreed about the next row

After an explicit A → B audition started, adding M could put M first in
the forecast or on Next while playback still had B open. A verified EOF
during pause release could discard B's decoder on resume.

Use the same validated successor for the card, marker, cover, lookahead,
Next and natural completion. Priority requests can mask the audition.
Resume the prepared start on its own clock. Invalidate it on route or
normalization changes. Adjacent copies keep their row IDs but never
overlap. The panel omits auditions, overlap estimates and plan counts
for identical URLs and common YouTube aliases. The server checks identity
before pausing or opening anything.

The fixtures compare B → M → C under successive clicks. With the loopback
file server stopped, a warmed audition can pause in the last second and
resume the prepared decoder. A seven-row panel case keeps both copies,
sends no repeat preview, checks a watch link, short link, wrap and other
hosts or ports, and finds five eligible pairs.

Switching P → Q → P while paused at 21 s or toggling Smart mix could revive
B ahead of a released manual track. Discard the pair when leaving its queue
or losing the row during an edit. Both tests check holds and Next separately.

During C → A, a viewer arriving while the second Next opened M could undo
the skip of A. Turning priority off after selecting a donation could skip A
without a click. Carry the prepared entry ID through Next and sign-in.
Advance only on successful start. Dock tests give M → viewer → B for either
arrival time. Engine tests cover a donation, a request between clicks, a new
entry and [turning Mix off while M opens](crossfade-preview.md#next-while-turning-mix-off).
After an output stall, Next lost a selection held for sign-in. Both dock
endpoints now advance from that choice and keep the predecessor until start.

## Album timeline ended before the device overlap

Subtracting the intro from song time ended the graph early after a late
start or cancelled seek. Both views now use the device cursor when present.
Check the occurrence, revision and outgoing row. A manual handoff hides
the ordinary graph and explains the mismatch in Smart mix. Tests cover
both modes, a changed occurrence, a cancelled seek and one local report
read across pause and resume (previously three).

Auto also used envelope progress for the elapsed readout. A 40 ms late
start showed 1 s at 990 ms. Advance only the marker during catch-up.
The dashed filter line always said strength in the canvas description.
Share the visible name for cutoff position or strength. Two saved plans
verified both clocks and labels in 20 simulated panel states.

After a local read failed, a one-second retry could use the pre-pause key.
Resolve the current plan at retry time. Bound a read shared between the
album and Now Playing to five seconds, even after the initial view closes.
Panel tests simulate both a 503 and a stalled read. Each makes two calls,
one for the original key and the other for the paused key.

## A fixed-size playlist edit kept a stale estimate

Replacing a track in another panel without changing the album length kept
the old estimate visible. The view key only tracked the count. Compare the
inputs that affect the scope before refreshing the estimate. Preserve the
draft and ignore title and cover changes. The panel test keeps a 14-track
draft on a 60-track list, skips a title update and sends one new local
estimate after a recording changes. No scan starts during these edits.
Reordering 120 rows while another scan hides this form also invalidates
the old estimate. The replacement waits until the form returns.

## A cancelled analysis could restore an older tempo

The unfinished job knew which rows had been measured. It skipped them
on resume even if normal playback had since improved their profiles.
Reconcile the selected range with the local index in the ranking worker.
Retain previous results on a cache miss and keep progress across a cancel.
A test resumes a three-row prefix after one result. It reports one row
immediately, three at completion and the updated 112 BPM instead of 100.

## A short mix could create an immediate repeat

A three-row sort changed P A B A to P B A A. Its duplicate check excluded
the first unmodified neighbor. Moving an unmeasured song to the end could
also uncover a repeat, and older albums lacked the row IDs that activated
the check. Compare the candidate with the actual prior sequence, including
the outside neighbors and the loop. Keep the prior order if the candidate
adds repeats. Fixtures cover the limit, an unmeasured middle row and two
different links to the same recording with and without row IDs.

## A request interrupted the first row before a reorder

Enabling Smart mix during a viewer or manual interruption could resume
the new opening instead of the interrupted song. Restoring the original
order could also select the wrong occurrence of a repeated recording.
Position zero represented both an idle list and a pending return. The
cursor at the end of a loop can also mean a return to row zero.

Map the actual return slot through the permutation when the resume entry,
playlist and next occurrence match. Only a live song advances to its
successor. Keep idle starts at the beginning. A request at 21 seconds
returns to the same song at 20 seconds with the usual one-second rewind.
Tests cover the first row moving to fourth, two copies with separate row
IDs, a manual interruption and a cursor wrapping after two skips.

## An estimate could hide a ready mix or start an unexpected scan

Visible annotations missed measurements in the numeric index or another
list. A delayed click could start fresh work after the other job ended.
Share one local estimate between the visible scope and status until the
scope, rows or job change. Keep the saved-only choice through start and
recheck a blocked scope if the estimate outlives the job. A remembered
job ID also let the other playlist's error replace the local label. Only
show polled errors for the open playlist. Keep direct command errors.

Panel tests reverse estimate and status delivery, edit a row, release
the scanner and fail a different album before a local click. With held
decoders the router selects three of four rows, reorders the two measured
ones, keeps the suffix and restores all four. An ordinary estimate then
still reports one new scan.

## Borrowed cues survived a different recording length

The profile index checked the requested duration, but a borrowed result
could lose the measured length when copied into a list. A second copy
could drift from 120 to 121 to 122 seconds. Keep the original seconds in
`mix_duration` on a row with an unknown or different rounded length.
Resolve the marker when real metadata arrives. When the difference is
greater than one second discard its tempo, key and both cues, and allow
the next ordinary mix to measure that row. Playback also checks the actual
entry length before using either cue.

Tests cover repeated borrowing, invalidation of silence at publication
and correction across restore and restart (three useful rows, one due).
When a duration arrived as 120 s, the graph kept a 2 s intro from a
180 s copy. Refresh the preload metadata in place. The test finds the
prepared plan and keeps the preload task and lookup cell.

## Quickly opening albums queued redundant library walks

With two lists of 51 rows, opening X, then Y, then X while the first
response was pending sent three local `harmonic_plan` commands. Each
could search the same playlist snapshots independently. Dropping stale
answers protected the screen but left the work running.

Share a single in-flight estimate per panel. A return to the same list
snapshot and scope can use its pending response. A different draft waits,
then checks that it is still visible and current. Limit the wait for a
stalled request to five seconds. Estimates leave playback and actual
mix starts independent. A player admits one estimate with up to four
waiters before it offers a retry. A waiter holds no playlist snapshot.
A cancelled start keeps the ranking worker until its current lookup ends.

The X, Y, X test now records one command. Y, X, Z sends Y and Z. On
timeout the latest scope of 16 rows replaces an obsolete 60-row draft.
A second test holds the estimate permit, fills the queue, cancels a
waiter, starts and restores a real mix, and verifies that the admitted
estimate sees a newly added fifth row. No external source is involved.

## The album graph hid the cue and kept the old start

The player distinguished a pickup at 18 s from a drop at 20 s. The album showed only the pickup. A device update to the same plan could move
the cursor while its caption still said 1:23. The collapsed dock showed only the two song names, even after cancellation.

Read the cue, strategy and trimmed ending from the shared graph report. Draw the marker inside the overlap, excluding the lead-in and release.
Update the caption and clock together without replacing the graph. The collapsed dock names both songs and shows the state before expansion.

Tests cover an early pickup, a vocal entrance, a cue exactly at the start, an obsolete cue beyond the overlap, and a join revised to 82.5 s
then 80 s. Each case used one local plan read. A headless Chromium check of the panel with local responses at 1440, 390 and 320 px found no
horizontal overflow. The collapsed strip stayed 46 px high at both narrow widths.

## A stale menu could select a different copy

Removing an ordinary row in one dock left a URL-only command in another
dock. The compatibility lookup could play, enqueue or start Jam from an
imported occurrence of the same URL. Send an explicit null row ID for the
ordinary occurrence and match it exactly. Only an omitted field permits
the legacy fallback. The command test removes the first row, rejects both
stale clicks, preserves the queue and follows the imported row on a fresh
click. Jam rechecks the occurrence before replacing its previous mix.

## The guide lost the active section when switching languages

Two missing links made the guide track the previous heading for Mix and Viewers.
Link every section in reading order. A Node check compares links to section IDs.
In Chromium, 18 navigation and language changes kept the section within one pixel.
