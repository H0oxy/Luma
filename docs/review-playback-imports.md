## What this change does

Changes from `9b50dc8` to `8b3e9e1` add Play and Pause fades,
resumable playlist imports, Jam ranking, explicit shuffle and a smaller
widget response. The expected load is one Windows player, its main and
optional mirror output, two docks and a widget, with one active import,
thousands of saved rows and requests arriving during playback. Line numbers refer to the reviewed revision.

## Must fix

1. **A finished request can be refunded or replayed** (`src/engine.rs:L521–532,L1313–1326,L1392–1418`)
   - **What this is** The Pause tail can deliver the final block before the engine handles its wake.
   - **Problem** Skip at this point can refund a fully played short request. Play now can put it back in the queue at its end.
   - **Fix** Use the verified end and the delivered output cursor before settling or requeuing a paused source.
   - **If we skip it** The same play earns a different decision depending on thread timing.

2. **Rounding changes the request decision** (`src/engine.rs:L135–159,L1325`, `src/engine/playback/crossfade.rs:L148–153`)
   - **What this is** The player accumulates listening credit across pauses and checks short-song coverage.
   - **Problem** 4.1 + 12.2 + 13.7 seconds can round below 30. A gap of exactly 50 ms can also fail the short-track allowance.
   - **Fix** Compare the boundaries on the output frame grid. Check one frame on either side.
   - **If we skip it** A listener can receive an incorrect refund even though all required frames were delivered.

3. **A parked output can still deliver samples** (`src/audio/crossfade.rs:L121–131`, `src/engine.rs:L521–559`)
   - **What this is** The mirror and OBS can trail the primary device.
   - **Problem** When the wait expires, a late mirror callback can advance a cursor that was already saved. A seek or selection can also leave the old Pause tail playing.
   - **Fix** Stop the old callbacks at the point that fixes the cursor. Preserve fast reversal while the same release is active.
   - **If we skip it** A late block can play again or change listening credit after a switch.

4. **An interrupted request restarts too early** (`src/engine/playback.rs:L79–80,L132–137`, `src/media.rs:L845–851`)
   - **What this is** A paused song can wait in the queue while another entry plays.
   - **Problem** Returning to a three-second recording parked at 2.7 seconds uses the seek slider limit of 2.5 seconds.
   - **Fix** Honor an in-range saved cursor in standby and foreground preparation. Keep the explicit seek limit.
   - **If we skip it** The last part plays twice.

5. **A transition can follow the wrong copy** (`src/engine/playback/auto.rs:L137–152`, `src/engine/playback/crossfade.rs:L156–218,L638–691,L1039–1045`, `web/mix-preview.js:L100–146`)
   - **What this is** An imported recording can occur more than once, with its own cues and resume point each time.
   - **Problem** With A, B₁ and B₂ in a mix, deleting B₁ can still activate B₁ and then play B₂. The panel also follows the first matching URL even when the second copy is current.
   - **Fix** Match occurrence IDs on both sides of the preview and live transition, and read the appropriate saved cursor.
   - **If we skip it** A deleted song can play, and the graph can describe another join.

6. **A temporary source failure becomes a permanent miss** (`src/server/spotify/matching.rs:L166–192`, `src/server/spotify/progressive/batches.rs:L234–238,L298–304`)
   - **What this is** Imports can consult two enabled catalogs for the same song.
   - **Problem** An error and a successful empty result, in either order, are treated as a definitive miss.
   - **Fix** Keep an error retryable unless the other catalog supplies a match.
   - **If we skip it** The checkpoint can disappear while a row still needs a retry.

7. **An old panel can end a newer import attempt** (`src/server/spotify.rs:L491–509`, `src/server/spotify/progressive.rs:L273–306`, `web/spotify.js:L723–764`)
   - **What this is** Resume reuses the visible job ID and assigns the worker a separate attempt.
   - **Problem** An old Cancel packet can stop the new run. An old Finish packet can discard its newer checkpoint after another failure.
   - **Fix** Bind the recovery and cancellation commands to the attempt displayed to the user.
   - **If we skip it** A late click in another dock can remove recovery options.

8. **A resumed favorites list can change owners** (`src/server/spotify/progressive.rs:L340–363,L448–482`, `src/server/spotify/api.rs:L194–203`, `src/server/spotify/yandex.rs:L281–288`)
   - **What this is** A favorites link identifies the signed-in account at read time.
   - **Problem** Stop before the catalog arrives, change accounts and resume. The same link now reads another library.
   - **Fix** Bind unloaded favorites to the original account or login. Keep credentials out of playlist files.
   - **If we skip it** Personal songs from a different account may be imported into the old target.

9. **The original playlist can block a separate destination** (`src/store/imports.rs:L18–29`, `src/server/spotify/progressive/storage.rs:L24–39`)
   - **What this is** Importing from a nonempty playlist can create a separate destination.
   - **Problem** Deleting the original list stops writes to the still valid new list, including after a restart.
   - **Fix** Validate the starting location when creating the target. Then check the actual destination and its checkpoint.
   - **If we skip it** A recoverable import cannot finish.

10. **One deleted target blocks other selected lists** (`src/server/spotify/progressive.rs:L497–531`, `src/server/spotify/progressive/storage.rs:L94–98`)
   - **What this is** A multi-list import creates independent destinations.
   - **Problem** Removing the first target can stop all remaining lists. Repeating Resume can get stuck on the same target.
   - **Fix** Keep independent targets available and report a deleted or edited target without guessing where its rows belong.
   - **If we skip it** A user may abandon other saved progress just to dismiss the blocked job.

11. **A fast progress update can beat the button response** (`web/spotify.js:L263–282,L313–325`)
   - **What this is** The panel can learn about a new import from both its live state and the original click.
   - **Problem** The live update can win, leaving a successful link in the input or showing the completion twice.
   - **Fix** Associate the initiating field with the matching job and ignore a second completion. Preserve later typing and focus.
   - **If we skip it** Pressing Enter again can start another import.

## Verification

The review was read-only. The following repairs and checks were a
separate step in the same branch. The local worker used offline Cargo,
a single build job and a single test thread. The private checks used
synthetic inputs with no external orders or catalogue audio.

| Control | Before repair | With the repair |
|---|---|---|
| Pause callback tests | Five failures among six focused tests | All six passed, plus the other seven transport controls |
| Split listening time | Exactly 30 seconds could refund | One frame short refunds, the boundary and one frame over settle |
| Three-second order, muted HTTP panel and mirror | Saved 2.73 s, returned at 2.50 s | Saved 2.72 s, returned at 2.72 s |
| Three Rust occurrence checks | Stale handoff, shared preload ID and stale click | All three passed |
| Panel following the second A in A, B, A, C | Selected the first A | Selected the second A and displayed C |
| Three import server controls | All three failed | Independent list, deleted starting location and stale commands passed |
| Import panel tests | 37 passed and 2 failed | 39 passed |

Each playback run recorded its own device cursor. The return error was
230 ms and then zero in these two trials. Both orders in the corrected
run settled once. The short-track check also tested a gap of 50 ms and
one frame on each side. The muted check used `/api/cmd`, `/api/state`,
real decoders and two outputs. The late mirror test injected callbacks
without a device. These checks measure delivery and accounting.

The local catalogue controls combined an empty result with a transient
error in both orders, checked two misses, two errors and a successful
fallback. A mock Spotify endpoint counted one request on first read,
one on restart after a token rotation and zero after a different sign-in.
The Yandex check included a merged list with a public first link.
The marker is removed when the catalogue is saved. Provider credentials
stay in their original stores.

A hidden Chrome profile used the real panel and HTTP router. Local
fixtures supplied the catalogue and cached waveforms. The output sink
was muted, with no external downloads. On a 360 × 760 dock the panel
showed two saved rows, A and C, while B was delayed. Two Cancel and
Resume cycles kept the same job and playlist. Late Cancel and Finish
requests from an older attempt had no effect. The saved order was A, B, C.
At 1280 × 920 the visible graph, Auto click and server agreed on
`item2` → `item3`. Replacing the first ID with `item0` failed even
though the recording URL was identical. These two fixture runs exercise
selection and persistence. The separate muted transport check plays audio.

## Concerns checked and dismissed

- A zero-length Pause release cannot divide by zero. The callback limits
  the frame count to the remaining tail before applying the curve.
- Reversing Pause while the source is live retains the session. A stalled
  mirror cannot grant the primary device's unconfirmed time.
- The worker already rechecks ownership at both transaction boundaries.
  The missing check was on the dock command. Existing A, C checkpoints
  resume B by slot and preserve repeats. The library response omits private
  checkpoint data.
- The Jam tie-break reads cached data within its existing budget. It
  does not add a catalogue search. A priority request replaces the
  pending automatic graph, settles once, then leaves manual and
  automatic entries in place. Stopping Jam retains manual entries.
- The widget event stream and fallback share a compact snapshot. Neither
  needs the full library or import identity. The separate
  [OBS scene controls](audit-playback-and-widget.md) already cover a
  reloaded source and a source kept alive. This repair leaves those
  interfaces unchanged.

Local logs and screenshots are indexed by
`target/lab/review/checkpoint.json` in the product worktree.

The standard checks passed on Windows. Cargo fmt and Clippy with warnings
denied were clean. Rust ran 821 passing tests and left 66 optional unit
and two portable tests ignored. Both Node suites passed all 196 tests.
The muted HTTP transport test above was an extra opt-in check.

**Verdict** All eleven findings were repaired and checked locally.
This review makes no release or deployment decision.

**Not checked** Live accounts, external payments or refunds, audible
playback, a new OBS scene run, public streaming and packaged binaries.
