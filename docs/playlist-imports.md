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
**Finish without the remaining tracks** removes the outstanding checkpoints
and keeps all saved rows. A failed initial write cannot create a checkpoint.

Separate imports continue after a catalogue read error. Changing music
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

One selection has a stable job ID. Each attempt has a fresh internal ID.
The dock status names the job. The OBS widget receives no import details.
Only one import runs at a time. Two concurrent lookups can finish in either
order. A bounded channel keeps lookups running during a disk write. Save
the first match immediately, then batch up to 128 lookup results. The wait
after a ready result grows from 250 to 900 ms as the playlist fills.

The private `import` field in a playlist file stores the target, original
slots, catalogue metadata, progress and an ordered digest of the saved
range. It never contains an OAuth grant or proxy settings. Credentials stay
in the existing provider stores. Library API responses omit the checkpoint.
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
