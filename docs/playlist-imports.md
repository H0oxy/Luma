# Playlist imports

Open **Playlists → Import** or **Settings → Playlist imports**. The two
settings rows and the active account use the same connected badge as the
audio settings. The badge shows a saved connection. A provider can still
reject a request because of the region, account permissions or a rate limit.

## Choosing playlists

- Paste a public link in a playlist field, or use **Paste and import** in
  the dialog. Clipboard reading requires a click. If the browser denies
  clipboard access, paste into the field manually.
- Choose Spotify or Yandex Music. After sign-in the dialog loads playlists
  from that account automatically. Check individual rows or **Select all**.
  Liked Songs is a separate choice. Switching accounts clears the selection.
- A single selection or a link defaults to a new playlist with the original
  title. The destination selector also offers existing Luma playlists.
  Appending preserves the name and source, even for an empty playlist.
- Selecting several playlists creates all their destinations together.
  The current playlist remains selected. Each temporary title changes to
  the source title once it arrives, unless you renamed the playlist first.
- **Merge into one playlist** always creates a new playlist named Spotify
  or Yandex Music in the current language, even for a single selection.
  Merge in display order, with Liked Songs first if selected. The first
  playlist containing a catalogue ID keeps all its occurrences. Later
  playlists skip that ID. A catalogue error stops the merge before any
  tracks are added. The empty destination remains available for a retry.
- Spotify pages through the full list and Yandex Music resolves all returned
  track IDs in batches of 100. A public Spotify embed may expose fewer items.
  Desktop Mix has its own import limit.

## Watching and resuming an import

The dialog shows the saved count, the source size and up to three tracks
from the end of the saved list. Open its title to browse the whole playlist
while the import runs. Switching views, minimizing the dialog or closing a
dock leaves the import running. The compact bar reopens the same job. A
late response never selects a different playlist or changes playback.

The counter advances only after the playlist file and index are published.
Missing matches, blocked recordings and lookup errors do not count as saved.
A late match is inserted at its original rank. For example, A and C can
already be playable while B is pending. Repeated songs occupy separate rows
with independent playback, removal, move and Mix controls.

Cancel preserves the rows on disk. After cancellation, a failed lookup or
an application restart, open the compact bar and choose **Resume import**.
Luma waits for this click before contacting a service. It retries pending
and failed rows in their existing destinations. A catalogue that was still
loading is read again. Completed playlists in a selection stay complete.
An empty result from one catalogue cannot close a row while the other
enabled catalogue failed. The row stays available for a retry.
**Finish without the remaining tracks** removes the outstanding checkpoints
and keeps all saved rows. A failed initial write cannot create a checkpoint.

Separate imports continue after a catalogue read error or a change to
one destination. If a link created a new playlist, its original starting
playlist may be removed without blocking the new one. Changing music
sources stops the current attempt. Resume uses the current settings and
checks the stop list again. If the destination was deleted or the imported
range was manually reordered or removed, Luma will not guess where a late
row belongs. Keep the edited list and start another import if needed.

An unambiguous YouTube playlist or SoundCloud set link also creates a
destination while its track listing loads. The existing extractor returns
up to 500 ready rows together. These are saved in one batch before missing
metadata is filled in the background. Ambiguous links keep the single-track
path until the extractor identifies a collection.

## Checkpoints

One selection has a stable job ID. A resumed worker has a new attempt ID.
After a resume, send the displayed `attempt` with Cancel, Resume or Finish.
An old command returns the current status without changing the new worker.
The dock status names the job and attempt. The OBS widget receives no import details.
Only one import runs at a time. Two concurrent lookups can finish in either
order. A bounded channel keeps lookups running during a disk write. Save
the first match immediately, then batch up to 128 lookup results. The wait
after a ready result grows from 250 to 900 ms as the playlist fills.

An exact catalogue ID needs one match per destination and attempt. All its
source slots still get separate row IDs. The background metadata pass also
shares one request per exact recording URL within the batch. Different query
strings remain distinct. The writer rechecks each position and skips rows
with known durations, including an earlier copy of the same recording.

The private `import` field in a playlist file stores the target, original
slots, catalogue metadata, progress and an ordered digest of the saved
range. It never contains an OAuth grant or proxy settings. Credentials stay
in the existing provider stores. Library API responses omit the checkpoint.
Until a Liked Songs catalogue arrives, its checkpoint also records a local
login ID for Spotify or a digest of the Yandex user ID. Spotify keeps the
login ID across token refreshes. A fresh Spotify sign-in, even to the same
account, requires a new selection if this catalogue had yet to arrive.
An older missing owner marker also requires a fresh selection. Already
saved catalogues continue from disk and no longer require a marker.
Prepare and sync the candidate files outside the playback lock. Recheck the
attempt, library revision, source settings and block list before replacing
the index. Only then publish the new rows and progress to the panel.
Completed groups drop their checkpoints in the last row transaction.

## Accounts and metadata

[Spotify setup](spotify.md) uses PKCE. The picker reads
[the current user's playlists](https://developer.spotify.com/personal/documentation/web-api/reference/get-a-list-of-current-users-playlists)
and [saved tracks](https://developer.spotify.com/personal/documentation/web-api/reference/get-users-saved-tracks).
Construct requests from offsets and fixed paths. Ignore external paging URLs.
Liked Songs requires library read permission and never uses an embed.

Yandex Music accepts shared `/playlists/{uuid}` links, including `lk.`
identifiers, and `/users/{owner}/playlists/{kind}`. The personal
`/collection/tracks` link needs a connected account. The implementation uses
[unofficial catalogue endpoints](https://ym.marshal.dev/api/) and may need
updates if the service changes. HTTP 451 is reported as a regional restriction.

The sign-in link opens Yandex OAuth directly. The separate [token instructions](https://ym.marshal.dev/token/#implicit-oauth) explain the redirect.
The masked field accepts a token or the Yandex Music redirect address.
The panel extracts the token locally and clears the field. Treat it as a
password. The server verifies the account ID and stores the token and ID
in Windows Credential Manager for this installation. Only the fixed Yandex
Music API receives the OAuth header. Redirects are disabled. The settings
response contains only connection flags for these two services.

Own and saved playlists come from separate requests. A failure reading saved
playlists leaves the user's own playlists available with a warning.
Ignore zero-track placeholders and show the Liked Songs count from the
account's short ID list. The panel validates service identity and link
domains before displaying a response. Resolve short track rows in batches of
100 IDs and restore their original order.
No account playlists are edited and no audio comes from either catalogue.

## Matching and checks

Use the enabled music sources. Prefer a matching YouTube recording, then
try SoundCloud when enabled. With only SoundCloud enabled, skip YouTube.
The SoundCloud matcher checks credits, duration, edition, previews and DRM.
Keep the matched recording's metadata. A different edition may be found.
Recheck the active source settings, destination and stop list when saving.

Run `cargo test --locked --bin luma server::spotify` and
`node --test tests/spotify.test.cjs tests/web.test.cjs`. Fixtures use a
temporary library and simulated credentials. See [development](development.md)
for full verification.

## Local measurements

The comparison uses the same Windows machine and unoptimized test profile
for the pre-import build `9aec29a` and the progressive build. Each run has
a new process, a temporary profile, a selected control track and an empty
catalogue cache. The application router, playlist store and player commands
are real. A loopback service supplies synthetic metadata. No provider, audio
device or media stream participates.

The catalogue takes 24 ms to return the source list. Matching takes 3 to
5 ms per row except for one slow response of 85 ms every 23 rows. Both
versions allow two in-flight lookups. A flat link delivers all rows in the
listing response. Both fixtures leave every eighth duration empty. The
background pass takes 8 ms per detail request. These are requested delays,
subject to timer resolution and scheduling.

Measure from the import command to successful index replacement for the
playlist, first saved track and all rows. Time the final metadata flush
from the last row publication. The command receipt is sampled separately
and may overlap that pass. Reopen the library and verify order and durations.
The times below describe this fixture only.

Five paired runs alternated which build ran first. All 40 runs finished
without a guard suspension. Each cell gives separate medians in milliseconds
for the previous → progressive builds. Writes count playlist file publications
including metadata. Each also replaces the index once.

| Input | Playlist | First track | All rows | Receipt | Metadata | Through flush | Writes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Catalogue 12 | 204.7 → 7.7 | 204.7 → 69.2 | 204.7 → 191.9 | 218.7 → 207.4 | 20.7 → 18.0 | 224.6 → 209.7 | 2 → 5 |
| Catalogue 512 | 5632.5 → 7.2 | 5632.5 → 71.5 | 5632.5 → 4922.2 | 5633.0 → 4935.2 | 492.7 → 497.5 | 6126.0 → 5418.3 | 2 → 11 |
| Flat 12 | 33.7 → 6.1 | 33.7 → 51.3 | 33.7 → 51.3 | 33.8 → 68.5 | 16.6 → 19.2 | 50.2 → 70.9 | 2 → 3 |
| Flat 480 | 41.1 → 18.7 | 41.1 → 51.7 | 41.1 → 51.7 | 41.2 → 59.3 | 465.6 → 464.8 | 505.7 → 516.3 | 2 → 3 |

Both builds fetched one listing each. The two catalogues needed 12 and 512
matches and 2 and 64 details respectively. The flat lists needed zero matches
and 2 and 60 details. Releasing a slot as soon as its lookup finishes removes
the wait behind a slower earlier result. With 512 rows, the first track
reached disk in 62.7 to 73.6 ms and all rows took 4.88 to 4.95 seconds. The
small catalogue's completion ranges overlap. The flat fixtures already have
all tracks at once. Publishing their empty destination and syncing files
cost an extra 11 to 18 ms before the tracks reached disk. The flat command
also changed from an inline result to a polled receipt.

A concurrent client polled state and refreshed the library on revision
changes, alternating Play and Pause on the selected entry and checking its
identity and state. A separate thread sampled the engine lock every 1 ms.
The table gives median per-run p95 values in milliseconds. The last column
is the largest observed lock wait across all five runs.

| Input | State and library | Play or Pause | Longest engine wait |
| --- | ---: | ---: | ---: |
| Catalogue 12 | 0.49 → 0.57 | 0.16 → 0.15 | 1.17 → 0.85 |
| Catalogue 512 | 3.49 → 4.06 | 0.16 → 0.14 | 3.60 → 0.91 |
| Flat 12 | 0.61 → 0.47 | 0.12 → 0.11 | 1.01 → 0.68 |
| Flat 480 | 3.93 → 4.21 | 0.16 → 0.13 | 3.63 → 0.77 |

### Repeated recordings

A separate 480-row flat fixture repeats each of the 30 URLs with missing
durations once. Compare the first progressive implementation `5c11312`
with the shared metadata pass. Both runs preserve all 480 distinct row IDs.
In three paired trials the median detail pass fell from 465.4 to 234.8 ms,
with 60 → 30 requests. Time to the final flush fell from 522.6 to 291.3 ms.
Both versions wrote three playlist files and replaced the index three times.
The older release collapsed repeated rows, so this comparison starts at
the first version with equivalent output.

### Dock timing and keyboard focus

Three additional paired runs used the real panel in headless Chrome with
separate profiles. The driver pasted a playlist link, minimized the dialog,
opened the new playlist as soon as its sidebar button appeared and clicked
the mini player's Play or Pause button during the import. Each click had to
change its accessible label and toggle the same entry in the player state.
Time starts at the import click. Completion requires both a full list in
the DOM and a hidden progress strip. These browser runs are separate from
the higher-frequency API measurements above.

| Rows | Playlist button | First row | All rows | Completion |
| --- | ---: | ---: | ---: | ---: |
| 12 | 204.7 → 23.8 | 206.4 → 59.2 | 206.4 → 183.5 | 932.3 → 183.5 |
| 512 | 5521.3 → 21.7 | 5533.7 → 68.7 | 5533.7 → 4746.8 | 6368.1 → 4749.2 |

The cells give old → new median elapsed milliseconds. The final state event
now triggers an immediate progress read when the dock knows the destination.
The timer remains a fallback. Only a confirmed receipt closes the import.

On the 512-row runs, 111 control clicks on the previous build and 92 on
the progressive build started before the list filled. Median click-to-label
latency stayed at 1.8 ms. The pooled p95 rose from 2.2 to 3.2 ms and the
maximum from 3.4 to 4.7 ms. The p95 animation frame interval across the
whole browser trial was 17.8 → 17.7 ms and the longest gap was 38.6 → 20.2 ms.
The small catalogue had only six clicks per build before the list filled.

A separate test held B until A and C were visible. After a forced process
exit the same profile received two concurrent resume calls and another
after completion. The service received just one request for B. Reopening
the library gave A, B and C in the original playlist with C's row ID intact.
Additional dock checks covered cancellation, a reload, another selected
playlist, keyboard focus on C or another sidebar button, direct links and
panel widths of 320, 420, 530 and 1130 pixels.
