# Playlist recovery, likes and the stop list

## A deleted playlist could become the roulette target again

After a restart, creating a playlist could reuse the largest deleted numeric
ID. The saved roulette selection then pointed to unrelated music. New playlists
use a random ID prefixed with `p`. Existing IDs stay unchanged. A missing target
still requires the streamer to select another playlist.

The restart test deletes a legacy numeric target, creates a replacement with
the same name and then repeats the operation with a newly generated ID.

## A missing playlist could break the next launch

Saving playlist B used to reuse the filename of unchanged playlist A even
when another program had moved or replaced that file. The next launch could
fail to load the whole library. Before reusing a filename, compare the file
type, size and modification time with the saved snapshot. If it no longer
matches, write the in-memory playlist to a free filename before publishing
the new index. Leave external files alone.

Tests remove or replace A while the player is running, edit B and reopen
both playlists. The replacement remains intact. Size and modification time
cannot identify edits that preserve both values. A playlist already missing
at startup still blocks saving because there is no in-memory copy to restore.

## An interrupted first launch could disable saving permanently

An initial write could create the playlist directory and fail before writing
the index. On restart, initialize a new library only when the index is absent
and the directory is confirmed empty. Tests cover an empty directory and a
directory containing an unreferenced file. The latter remains protected.

## A second heart click could undo the first one

Two panels could both display the same unliked track and send a toggle.
The main and mini players now send the library revision displayed with that
track. The server checks it under the same lock as the update. A repeated
request using the old revision fails and the first addition stays saved.
The panel test checks the request body and the server test submits it twice.

## An artist name containing a slash could bypass a word rule

The panel and server treated every slash as a link. They now recognize web
links and domain names followed by a path. Tests cover a slash inside an artist name, a
short YouTube link without a scheme and a title lookup that skips word rules.

## A song could stay blocked after removal in history

Multiple spellings of a YouTube link could create separate rules for one
track. Adding a rule now reuses the saved spelling and title. Unblocking a
song in history removes all matching URL rules and their cached titles.
Deleting a row in the stop-list editor still removes only that exact rule.
Tests seed two aliases, a word rule and another track, then check the
remaining rules, titles and history flag.

## Waiting imports could keep using an old proxy

The import task used to hold the initial proxy and allowed sites for the
whole playlist. Each pending metadata lookup now checks the current settings
after acquiring a background slot and again before falling back from a file
probe. Disabling a site skips its remaining lookups. A test changes the proxy
before the third track and disables the site before starting a lookup.
Requests already in progress can finish on the route they started with.

## Playlist picker lost its selection or displayed empty rows

Clicking the active tab cleared the current selection and started another
account request. The panel now ignores that click. It checks the provider,
request revision, player instance and row URLs before updating the picker.
The previous picker displayed empty Yandex Music records, while the separate
Liked Songs row had no count. Skip empty placeholders and count the short track
IDs from the likes response. Panel tests use a delayed page, mixed links
and a repeated click. Service fixtures verify the count and empty rows.

## A playlist import could rename an empty local playlist

The picker reused the normal add action and opened the current playlist
to display progress. An empty destination could then inherit the imported
name and source. The dialog now owns progress and passes an explicit
destination. The destination is now visible before the first track arrives.
Tests cover a previously empty library, separate and merged selections,
appending without renaming, cancellation and opening a result by choice.

## The import picker overflowed the dock or lost its progress

The widest option in the destination menu set the minimum width of the
footer. Constrain the grid column and select, and wrap the option labels
in browsers that support customizable selects. Test long names at 320,
420 and 530 px and check that the dialog has no horizontal scroll range.

Closing the dialog hid the only progress view. The dock now keeps one
polling loop and shows the current lookup in a compact bar. Tests minimize,
reopen and reload the dock, then check completion and cancellation. The OBS
widget receives no job reference.

## A changed account or destination could invalidate the picker

A Spotify permission upgrade could finish before the user cancelled the
pending login. A late logout then erased the new grant. Cancel only the
pending attempt and recheck the session after reading the liked count.
Reject malformed Yandex Music likes without panicking. Refresh destinations
when the local library changes and require a new choice after deletion.
Local API fixtures and panel tests cover these races and damaged credentials.

## A slow lookup or a restart could hide the entire import

Previously an ordered stream held later matches behind an earlier slow one.
The final write ran only after every lookup finished. An application exit
lost all unfinished work, and two occurrences of the same recording were
collapsed. The [import worker](playlist-imports.md#checkpoints) now saves
finished slots independently in source order. The player and panel use a
row ID alongside the URL when handling an imported occurrence.

An isolated A/B/C fixture holds B, verifies A and C on disk and reopens the
same profile. Retrying twice keeps one C and fills the gap with B. Other
tests cover a failed index write, a deleted target, route changes, repeated
Mix cues, partial batch failures, stop-list filtering and cancellation.
Panel tests browse away during a pending import and move a repeated entry.

## Restarting during a catalogue read could replace a manual name

The recovery path initially treated the current playlist name as the
automatic placeholder. Persist the original placeholder independently
and replace it only if the name still matches. Leave an existing empty
playlist unchanged until a row is ready. A regression test renames the
destination, reopens the profile and delivers a different source title.

## Late imports moved keyboard focus

In a real dock, focusing C before B had finished made the problem visible.
The renderer reused C's DOM node but detached the entire list before
inserting B. The browser dropped focus. Insert new rows before the existing
nodes, append contiguous tails and replace only rows whose metadata changed.
Use the existing full reorder path for moved rows. The panel test guards
against detaching C for an insertion or a metadata change to another row.

The same update used to rebuild both the sidebar and the playlist grid.
A keyboard user could lose focus on an unrelated playlist even though its
view stayed open. Keep the buttons for unchanged playlist IDs and redraw
only the labels, artwork and current state that changed.

## Shuffle could invalidate a pending import

A late match needs the saved rows in source order. The server now checks
the destination's private import checkpoint before shuffling it. Finish the
import or keep the saved rows using **Finish without the remaining tracks**
before reordering that list. Other playlists remain available.

The [shuffle test](playlist-order.md#explicit-shuffle) checks the stored
row IDs and metadata after reopening the library, including several rows
for the same recording. The server test rejects stale and unfinished
actions. The panel test opens an inactive playlist without reordering it,
then sends one shuffle command for that exact playlist.

## Editing or interrupting a repeated song could target its neighbor

The heart could remove the first copy while the second one was playing.
Clicking it again removed the second copy too. A delayed removal from
another tab could also delete an imported copy after the original row
without an ID had gone. Moving another row or accepting a request could
then send the cursor back to that copy.

Use the saved occurrence for the heart when the song belongs to the target
personal playlist. Turning the heart back on appends that occurrence with
its ID and cues. A different destination or history still uses recording
identity. A destructive edit or an internal resume must match the row.
URL-only playback from older docks prefers an untagged row if one remains.
Clients editing an imported row must carry its `row_id` and the target's
`target_row` for a drag. A stale removal leaves other copies intact.

The [local audit](audit-playback-and-widget.md) used two panels and both
heart buttons. Rust tests also reopen the saved playlist, check the next
row after a drag and an interruption, and reject a late Smart mix result
after two equal URLs with distinct row IDs traded places.

## A retry could affect a different import attempt or playlist

A late Cancel or Finish command addressed only a job, so another dock
could stop its replacement. All job controls now check the displayed
attempt. An early state announcement and the original response share one
receipt. Only a successful receipt clears the unchanged input in its
original view.

A stale starting playlist used to block a valid new target. Publication
now checks that target and its saved order. A conflict stays local to the
affected playlist. The other selected lists continue. Catalogue failures
remain retryable when another source has no match. An unfinished Liked
Songs read verifies the saved owner before requesting the catalogue.
[Review tests](review-playback-imports.md) cover a restart, two attempts,
a changed login and an explicitly edited destination.

## A transition could follow a different occurrence of the same recording

The dock, preload and handoff could match two rows by URL. Selecting a
later copy then showed the first join. A deleted copy could still start
from its old plan. Both endpoints now check occurrence IDs. Resume and
preview use the same row as playback. Tests check the actual dock buttons,
reject a stale click and leave the surviving row in its original place.

## Shifted import ranges and stale files

Removing a song before an incomplete import could change the preview and
block recovery. The checkpoint now names the first saved occurrence. A
unique match must still pass the original full-range check. Tests remove
an unrelated row, restart, insert a missing match between identical songs
and resume twice. A changed or ambiguous range stays protected.

An external move during a different playlist's write could leave the new
index unreadable. Check reused files again at publication and retry once
from the intact library. A [local test](audit-integrated-playback.md)
replaced one file just before commit and verified both lists after reload.
Exit now reports failures for playlists, settings and broadcast storage
after attempting the other independent writes.

Restoring the playing last song with the heart could point the cursor at
that same row. The restore path keeps the end cursor after insertion.
Tests check the next song and the saved IDs with and without a duplicate.
