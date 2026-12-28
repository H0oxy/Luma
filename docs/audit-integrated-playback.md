## What this repo does

Luma plays a local queue, imports playlists and takes Twitch or donation requests through a Windows player, its web panel and an OBS widget. The audit assumed one desktop with two panels, one widget, a main output and optional mirror, several thousand tracks, one ongoing import and up to five cached transitions competing with volume analysis. References below point to the original `1c6888b` source.

## Must fix

1. **Chat can undo a pause** (`src/twitch/eventsub/chat.rs:L57-65,L137-153`)
   - **What this is** A direct skip or the final vote can advance the current song.
   - **Problem** A chat event could wait for a viewer count, then skip the same song while the host had it paused.
   - **Fix** Reject paused skips both when reading the message and when applying it under the player lock. A test uses an active request and checks that no points decision appears.
   - **If we skip it** Paused music can start again and the viewer's request can end early.

2. **Restart can reopen a completed reward** (`src/twitch/redemptions.rs:L18-31`, `src/engine.rs:L643-670`)
   - **What this is** Twitch can send the same redemption event twice.
   - **Problem** The session remembered a closed ID only in memory. Confirming a decision removed that ID from the local history.
   - **Fix** Keep the private redemption ID, drop the completed reward and channel fields, and check the last 200 records before reserving. The panel receives none of these IDs.
   - **If we skip it** The same redeemed reward can enter the queue again after a restart.

3. **A song request can turn into roulette** (`src/donations.rs:L562-614`, `src/engine/orders.rs:L520-528`)
   - **What this is** The receipt records the type of paid request that the configured rules accepted.
   - **Problem** A regular request such as `!трек !spin` lost its command prefix and then matched the roulette trigger when replayed.
   - **Fix** Save the original choice with the text. Recheck current permissions when resuming and refuse a roulette request whose rule no longer applies.
   - **If we skip it** A viewer can pay for a song and get a random selection instead.

4. **Saving one playlist can break another** (`src/store/playlists.rs:L244-255,L321-349`)
   - **What this is** The library index names a separate file for each playlist.
   - **Problem** Moving a reused file after a batch was prepared left the new index pointing at a missing or unrelated file.
   - **Fix** Recheck the file type, size and modification time just before replacing the index. Discard only the files created by the failed attempt and rebuild once from the current library. Import preparation stays outside the player lock.
   - **If we skip it** The next launch can put the whole library in protected mode even though the previous session reported a successful import.

5. **The final save can fail silently** (`src/main.rs:L227-246`)
   - **What this is** The player closes its services and writes the remaining changes.
   - **Problem** A failed write of `playlists.json`, `player.json` or `airtime.json` could still return success after the panel stopped.
   - **Fix** Attempt each independent write and report all errors through the existing exit path. Preserve the read-only safeguards for data that never loaded.
   - **If we skip it** A user can close Luma unaware that settings, playlist position or broadcast data were lost.

6. **An unrelated deletion can block import recovery** (`src/server/spotify/progressive/batches.rs:L213-228`)
   - **What this is** The import saves a contiguous block of source rows. An earlier match can arrive later and must enter at its original rank.
   - **Problem** Deleting one song before that block shifted the saved range. The preview showed an unrelated track and the next batch rejected the intact rows.
   - **Fix** Record the first saved row ID and find it uniquely. Check the entire ordered block of IDs and URLs before inserting. Old checkpoints without this ID still require their original range to match.
   - **If we skip it** A valid partial import can become impossible to resume after routine edits.

7. **Changing languages can bypass a service ban** (`src/engine/interact.rs:L26-46,L209`)
   - **What this is** An individual restriction applies to one viewer and one service.
   - **Problem** The local bot and DonateX test feed used their translated names as identities.
   - **Fix** Compare stable service keys for old and new bans. Translate the visible label and keep the real DonateX feed independent.
   - **If we skip it** Changing the interface language can admit a blocked viewer or create a second ban.

8. **Restoring the last song repeats it** (`src/store.rs:L1266-1275`)
   - **What this is** The heart removes or restores the playing occurrence, including an intentional duplicate.
   - **Problem** Restoring the last row put the next-song cursor on that same row.
   - **Fix** Advance the cursor past the restored occurrence only when it was at the end. Preserve its ID and cues.
   - **If we skip it** The last track plays twice instead of returning to the top.

9. **A later pair can start first** (`src/engine/playback/endings/pairs.rs:L488-493`)
   - **What this is** One worker prepares cached transitions and shares decoder capacity with loudness analysis.
   - **Problem** B→C reserved the worker while all analysis slots were busy. A→B then became ready, yet B→C still started first when a slot opened.
   - **Fix** Recheck ready jobs in queue order after the slot opens. Wake the earlier waiter and give up the reservation. Let an active render finish.
   - **If we skip it** The next transition can miss its chance while a later song gets processed.

10. **A priority request leaves a stale graph on pause** (`src/engine/playback/auto.rs:L162-175`, `src/engine/playback/crossfade.rs:L176-186`)
    - **What this is** The panel shows which song will follow the current one.
    - **Problem** A user clicked A→B, paused and received priority request R. The forecast used the rule for starting audio and kept showing B.
    - **Fix** Predict priority independently of whether playback may start. Clear the stale preview and return to B if R is canceled.
    - **If we skip it** The host sees a plan that no longer describes the next transition.

11. **Deck and Jelly can show the wrong song first** (`src/engine.rs:L2014-2040`)
    - **What this is** Two cards represent the next positions, including songs without artwork.
    - **Problem** With A→B explicitly selected, adding personal song M made the cards show M before B while the graph still showed B.
    - **Fix** Use the same explicit successor for the first card and skip that occurrence when reading the remaining playlist. Keep priority requests ahead of the pair.
    - **If we skip it** The widget and the panel disagree even with a fully prepared transition.

12. **Queue cards can freeze during pause** (`web/widget.html:L1005-1024`)
    - **What this is** The widget receives queue updates even while the playing title is held still.
    - **Problem** Its early return kept the previous cards after a request arrived or was removed.
    - **Fix** Apply the current cards before the pause branch. Clear them when the widget is off or no song exists.
    - **If we skip it** Viewers can see the previous artwork until playback resumes.

13. **Deleted playlists can leave live search controls** (`web/panel.html:L3256-3295`)
    - **What this is** Search results belong to the list that requested them.
    - **Problem** Deleting the open target in a second panel could leave its buttons in the new active playlist.
    - **Fix** Reset the playlist editor, search results and preview together when the target or player changes.
    - **If we skip it** Adding a visible result can address a deleted playlist.

14. **A pending lookup holds the next playlist's button** (`web/panel.html:L3550-3559`)
    - **What this is** The same editor serves several playlists.
    - **Problem** A slow text search disabled the plus button in another list. Returning to the original list allowed the old results to reappear.
    - **Fix** Abort the outgoing text query and ignore its late callback. Leave already submitted imports running.
    - **If we skip it** A user must wait for an unrelated query and can see old hits for a new search.

15. **An older Jam response closes the next dialog** (`web/studio.js:L666-677`)
    - **What this is** The user starts Endless Jam from a search result.
    - **Problem** Closing that dialog and opening another before the start response arrived let the old callback close or re-enable the new dialog.
    - **Fix** Check that the same search, dialog and player are still active before applying the response.
    - **If we skip it** A new choice disappears or the start button becomes available twice.

16. **A second slider gesture loses its value** (`web/panel.html:L3187-3188`)
    - **What this is** The widget expansion delay is an adjustable range.
    - **Problem** The first change left an 800 ms timer that released the next drag. A state update then moved the slider back.
    - **Fix** Cancel the previous timer on each input, change or instance reset.
    - **If we skip it** An adjustment can jump to an earlier saved value.

17. **The compact preview shows unavailable glass** (`web/panel.html:L2509`)
    - **What this is** Pulse Glass uses the OBS filter's drawing status.
    - **Problem** The panel omitted this flag and the design assumed the filter was active.
    - **Fix** Pass the actual status to the preview, as the widget already does.
    - **If we skip it** The preview promises transparency while the widget uses a solid background.

## Should fix

18. **Hidden order rows are rebuilt during broadcast browsing** (`web/panel.html:L1821,L2306,L3696-3716`)
    - **What this is** Order history and broadcast summaries share a tab.
    - **Problem** A change to the library triggered a history request and rebuilt up to 200 invisible rows while viewing broadcasts.
    - **Fix** Skip the read and ignore late data while the order list is hidden. Refresh when returning to orders.
    - **If we skip it** An active import repeatedly spends browser time and local traffic on controls the user cannot see.

## Verification

The read-only pass covered the build and entry points, the loopback API, playback jobs, local writes, request handling, imports, Jam, the panel and widget. The initial list had 16 cases. Following the failed card and search cases to the next user action exposed two more. All 18 have focused checks. No change was made to the mixer, interval rules, package layout or dependencies.

### Panel and widget

Two isolated copies of the Rust router served the original and updated web assets to headless Chrome at 360 × 760 and 1280 × 920. The same synthetic lists and 200 history rows were used on both sides. A test controller supplied delayed catalogue replies and filter state. The browser used the normal command, library, history and widget endpoints. A simulated playing frame initialized the paused widget without driving the physical player.

| Action | Original | Updated |
| --- | --- | --- |
| Toggle the heart twice on the fourth row of A, B, C, C | Fourth row again | First row next, all four saved unchanged |
| Rename a playlist ten times on the broadcast tab | 10 hidden requests and 2,000 inserted rows | 0 hidden requests and 0 inserted rows |
| Return to orders | 200 existing rows | One refresh, 200 current rows |
| Delete open list in another session | Old search editor visible | Empty, closed editor |
| Leave a slow search and come back | Old results reappear | Old request aborted, new search retained |
| Resolve the first of two Jam starts | Second dialog closes | Second dialog stays open and busy |
| Drag to 13 s, then hold at 47 s through a refresh | Jumps to 13 s | Holds at 47 s |
| Simulate filter off, on, off | Glass throughout | Solid, glass, solid |
| Add a priority order on pause | First artwork slot stays empty | Request artwork loads, then clears on cancellation |

Controls behind the fixed navigation while scrolling were reachable. Hit tests on the final queue and history rows passed. Neither browser run raised an uncaught script exception.

### Storage

A browser test appended X, Y, X, Z from a synthetic catalogue and delayed Y. A second client removed the preceding song after the file contained X, X, Z. The test stopped the server with Y pending and reopened the same data in another process. The original panel showed an empty preview and could not save Y. The updated panel restored 3/4 and looked up only Y. Resuming in the panel and repeating the command during and after recovery kept the same job, playlist and three saved row IDs. Both the library API and the file contained X, Y, X, Z.

An isolated copy moved one reused file after preparation and put unrelated content at its former path. The original published once and could not reload. The update prepared twice, kept the unrelated file and restored both lists. A second test also covers a missing file without replacement.

The table reports time inside the publication call while the player would hold its lock, in milliseconds. One guarded debug worker ran 35 synced batches of 12 rows on each fixture. The first three warmed the local cache. The remaining 32 samples used the same target growth on both versions. File preparation ran separately.

| Other lists and rows | Original median / 95th percentile | Updated median / 95th percentile |
| --- | --- | --- |
| 2 lists, 24 rows | 0.47 / 0.54 | 0.56 / 0.68 |
| 40 lists, 4,000 rows | 0.51 / 0.66 | 1.22 / 1.28 |

The extra file checks cost about 0.71 ms at the larger median. This is a local timing of the publication function. Network matching, real UI latency and drive failure rates were outside the measurement. The checks use metadata and a bounded retry. They cannot detect arbitrary changes preserving the same metadata or prevent a later external move.

### Playback and automated checks

- The ordinary suite passed 836 Rust tests and 202 JavaScript tests. Rust formatting, Clippy on all targets with warnings denied and the changed scripts passed.
- Four additional FFmpeg tests used synthetic loopback recordings. They covered two clocks in a shared window, invalidation of an offline cached file, five queued pairs and the explicit graph click. A→B started before B→C after both became ready. Four shared windows were reused. Five pairs took 10.70 s in a debug run with one logical CPU and a 5% job limit. This timing does not establish a five-second release target.
- One more opt-in test used the main output with test gain at zero. An isolated copy also cleared all output buffers after counting nonzero ones. The count was zero. The normal transition command reached A, paused, resumed, handed off to B and continued to C.
- Restart checks replayed events for four outcomes including played, refunded, refused and already fulfilled rewards. Old confirmed IDs erased by previous builds cannot be recovered. The replay guard covers IDs still in the latest 200 local records. Receipts that predate the roulette field retain their old interpretation because the raw text is unavailable.

### Cases ruled out

Changing a duplicate's row ID already invalidated both preview endpoints. A dropped job that had begun a blocking render retained the single worker and could only publish privately. Ordinary unpaused Jam already gave priority to a viewer request. An edit within the saved import range still blocks insertion. No extra fixes were needed for those paths.

**Verdict** The reproduced integration failures are fixed in the working branch. The installed player is unchanged.

**Not checked** Live Twitch and payment services, external music catalogues, an actual OBS scene or bridge, a physical mirror, subjective audio quality, production throughput and packaging were not exercised. The audit followed connected high-risk paths. It did not examine every line of the native filter, signal analysis, installer or provider adapters.
