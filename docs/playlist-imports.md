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
- By default each checked list keeps its name and gets its own destination.
  The first can fill the currently selected empty playlist. An existing
  nonempty playlist keeps its name, source and recordings.
- **Merge into one playlist** concatenates the selected lists in display
  order, with Liked Songs first if selected. Keep the first occurrence of
  a catalogue ID, then deduplicate matched recording URLs at insertion.
  If a list cannot be read, the merged import stops before saving.
- Each source playlist contributes its first 500 slots, including skipped
  or unavailable entries. The panel reports truncation. A public Spotify
  embed may expose fewer items. Desktop Mix has its own import limit.

The server holds one job for a selection. Closing the dock leaves the job
running. The regular progress and cancellation commands work for either
service. Cancellation preserves finished playlists and prevents late writes.
Separate imports report individual failures and continue with the next
playlist. A destination or source settings change stops pending work.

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

For personal access, use the [token instructions](https://ym.marshal.dev/token/#implicit-oauth).
The masked field accepts a token or the Yandex Music redirect address.
The panel extracts the token locally and clears the field. Treat it as a
password. The server verifies the account ID and stores the token and ID
in Windows Credential Manager for this installation. Only the fixed Yandex
Music API receives the OAuth header. Redirects are disabled. The settings
response contains only connection flags for these two services.

Own and saved playlists come from separate requests. A failure reading saved
playlists leaves the user's own playlists available with a warning. Resolve
short track rows in batches of 100 IDs and restore their original order.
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
