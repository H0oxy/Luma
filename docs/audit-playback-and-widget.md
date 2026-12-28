## What this repo does

Luma plays one music stream on a Windows PC, with an optional second output.
The browser panel manages playlists, Jam and requests from viewers. I assumed
one or two open panels, an OBS widget, one import at a time and up to 128
personal queue entries.

The references below point to the original code at `163e0f7` on
`feature/playback-fades`. I traced playback, request handling, playlist
edits, imports, Jam and both web views. I prioritized loss of saved rows,
interruptions and incorrect public notices. I also checked startup work
and controls that depend on the display width.

## Must fix

1. **The heart deletes a different copy** (`src/store.rs:L1130-1151,L1230-1247`, `src/engine.rs:L1671-1675,L1926-1933`)
   - **What this is** The heart adds or removes music from a personal playlist.
   - **Problem** In A₁, B, A₂, C, playing A₂ and clicking the heart removed A₁ and a second click lost A₂ too. Two tabs confirming removal of an older row could also delete an imported copy.
   - **Fix** Match the occurrence in its own playlist and require that match for removal. Keep the recording lookup for other destinations and history.
   - **If we skip it** Undoing an unintended removal can lose both copies.

2. **Playback can jump to another occurrence** (`src/store.rs:L655-663,L1048-1057,L1153-1171`, `src/engine.rs:L1411-1424,L1750-1801`, `src/engine/harmonic.rs:L103-109`, `web/panel.html:L3333`)
   - **What this is** The playlist cursor identifies which row comes next.
   - **Problem** Removing a playing A₂ then moving D before B changed the next song from C to D. Moving imported A₂ ahead of an untagged A also made the older row play A₂, and a pending mix could miss a swap of equal URLs.
   - **Fix** Use the row ID for edits, playback, resumption and pending sorts. Preserve the previous next song when the playing row has gone.
   - **If we skip it** The next song can change after an unrelated edit.

3. **A canceled request can still appear on stream** (`src/engine/orders.rs:L118-160`, `src/server.rs:L73-90`)
   - **What this is** The widget replays recent events when a browser reconnects.
   - **Problem** After Twitch canceled an accepted order, replay still contained both acceptance and rejection. The player also retained the old acceptance.
   - **Fix** Retract accepted cards by their local ID, as the panel already does. Preserve a decline for a query that failed before acceptance.
   - **If we skip it** Viewers can see the wrong request after a cancellation.

## Should fix

4. **Widget startup reads the full panel** (`web/widget.html:L934-951`, `src/server.rs:L455-475`)
   - **What this is** The widget needs a starting playback state and a cursor for missed events.
   - **Problem** Its startup and fallback calls also fetched the personal queue and private panel data. A 128-row fixture sent about 19.6 kB per call.
   - **Fix** Use the compact state already sent by the widget event stream.
   - **If we skip it** Reloads and repeated fallback calls make the player assemble and send unrelated data.

5. **The analysis selector cuts off its label** (`web/studio.css:L77-82`, `web/studio.js:L757-765`)
   - **What this is** The control chooses whether a mix covers a number of tracks, a listening time or the whole playlist.
   - **Problem** On a 75-row playlist the Russian label was clipped at both 681 and 1920 pixels. The numeric field expanded to the same width as the selector.
   - **Fix** Give the selector room for its labels and let a long number wrap to its own line.
   - **If we skip it** People have to open the control to read its setting.

## Local verification

I compared disposable builds from the same source tree before and after the
fixes. The server used the application router and the normal panel and widget
assets. A local fixture supplied short generated WAV files, fake catalog
answers and order events. The output stayed muted. There were no catalog
downloads, logged-in accounts or external transactions.

### Saved rows and playback

- With 75 rows, I played the second occurrence and clicked the small heart
  and then the main one. Before the fix the counts were 75 → 74 → 73 and
  the heart stayed on. Afterward they were 75 → 74 → 75 and it turned off
  and on. The first copy survived. Adding the second back appends it to the
  end. A Rust test reopened the file and checked its ID and cues.
- Two panels confirmed deletion of the same untagged row in a five-row list.
  Before, the second confirmation took the count from four to three. After,
  all four remaining IDs stayed the same.
- In A₁, B, A₂, C, D I removed the playing A₂ and moved D ahead of B.
  Previously D became next. Now C stays next. With A₂ moved ahead of an
  older untagged A, selecting A used to start slot one. It now starts slot
  two. After removal and a priority request, the next row is B.
- The panel sends the first row ID with Listen. Older clients can still
  play by URL. To edit an imported row they must send its `row_id`, plus
  the destination's `target_row` for a drag. A regression test swaps two
  occurrences of one URL during a Smart mix scan and rejects its old result.
- With a partial import marker, shuffle remained blocked. The move and
  removal commands preserved the same edited order across both builds.
  A manual edit can prevent automatic resumption. See the existing
  [import recovery rules](playlist-imports.md). This probe did not run
  a provider import.

### Requests and Jam

- I opened the widget and injected cancellations at the same engine entry
  point used for Twitch updates. Previously three accepted requests left
  three acceptances and three rejections in replay. Now replay holds three
  ID-only removals. Canceling an older request leaves a newer card intact.
  All three local outcomes recorded a refund. No duplicate provider reply
  was sent and the personal playlist continued. A separate router test
  covers a repeated cancellation and a decline before acceptance.
- In the panel I picked the second copy, opened Similar tracks, added a
  suggestion, started Endless Jam and stopped it. In both builds the manual
  entry and viewer request survived, the automatic entries went away and
  the catalog stub saw two calls. A quick pause and resume during the
  request produced one local confirmation.

### Panel and OBS

I clicked the main and mini players, removed a viewer request and a manual
entry, opened the playlist and scrolled to its last row. I inspected the
paused player, list and settings in a private headless Chrome profile at
285, 320, 360, 390, 480, 681, 1060 and 1920 CSS pixels. Both runs completed
without a script error. The narrow view abbreviated a long title and the
last row was reachable above the player.

For the analysis selector I compared its rendered width with the intrinsic
width of a copy containing the selected option. I tried both languages,
all three choices and widths of 285, 320, 360, 440, 441, 681, 1060 and 1920
pixels. The label was short of space in 20 of 48 cases before and none
after. At 681 pixels the Russian track selector grew from 105 to 157
pixels for a label that needed 134. The containing field had no horizontal
overflow. A second check used 3, 4, 5, 6, 7, 8, 11 and 15 digits in both
languages at 285, 320, 441, 681 and 1920 pixels. All 80 values fitted
without scrolling. Values through six digits shared the selector row.

I used a private copy of the previous OBS 33.0.3 demo profile and scene
collection, with a 500 × 440 browser source on a 1280 × 720 canvas. The
stream, recording and replay buffer stayed off. Both builds passed.

| Action while away | On return | Additional widget loads | Old cards repeated |
| --- | --- | ---: | ---: |
| Keep the source loaded while Request ends | Aurora, playing | 0 | 0 |
| Shut the source down while Aurora ends | River, playing | 1 | 0 |

I counted loads from immediately before each scene switch. Changing the
shutdown setting itself reloaded the page separately. OBS screenshots
and the server agreed about both titles. The playback clock advanced,
scene changes issued no transport commands and the widget acknowledged
one original notice in total. OBS reported two memory leaks at shutdown
on both builds and with an empty browser page. This control does not
identify the source of the warning or measure long-session memory use.

### Widget request cost

I alternated the order of the two builds over five pairs of fresh processes.
Each process used one logical CPU and one local HTTP connection, a fixed
song with no cover and an idle transport. For each queue size I fetched
the full panel state as a control, then the path used by the served
widget. I warmed each path once, then timed 90 serial GETs through the
last response byte, excluding client JSON parsing. The table shows median
body lengths, pooled median times and nearest-rank p95 times for 450 calls
per cell. Times are in microseconds.

| Request | Manual rows | Bytes before → after | Median before → after | p95 before → after |
| --- | ---: | ---: | ---: | ---: |
| Widget | 0 | 2,096 → 426 | 391.5 → 236.7 | 422.1 → 265.2 |
| Widget | 20 | 4,816 → 426 | 497.3 → 235.9 | 522.8 → 261.5 |
| Widget | 128 | 19,562 → 426 | 1,035.3 → 226.9 | 1,120.3 → 252.1 |
| Panel | 128 | 19,562 → 19,562 | 1,055.5 → 1,057.5 | 1,130.2 → 1,133.3 |

At 128 rows the widget body shrank by 97.8%. Its median was lower in
each pair. An earlier unpaired control had variable tail latency, which
prompted the alternating run above. This measures a controlled loopback
request in a test build. It says nothing about audio delay, frame rate
or the time OBS takes to start. The regular widget event stream already
used the compact snapshot.

### Automated checks

The single-worker offline run passed formatting and Clippy on every target
with warnings denied. The default Rust suite passed 810 tests. Its 66
opt-in unit checks and two packaged-app tests stayed ignored. The panel
and Spotify suites passed all 193 JavaScript tests. The browser also parsed
the new CSS declarations. The manual scenarios above are separate from
the automated counts.

**Verdict** The five findings are fixed in the working branch. The OBS
scene changes and Jam checks were passing controls throughout. The changes
leave audio processing and request priority in place.

**Lean** The widget and its fallback share the existing compact snapshot.
The playlist code reuses the saved row IDs. No new dependency or background
worker was added.

**Not checked** Live accounts, actual payments or refunds, a public
broadcast, the user's own OBS setup, audible device output, packaging,
a signed release and an exhaustive review of the decoder, DSP and third-party
code. The optional tests include hardware, private data, native desktop,
external-tool and packaged-build scenarios outside this isolated run.
