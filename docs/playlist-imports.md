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
- Selecting multiple playlists creates one new playlist per nonempty result.
  The current playlist remains untouched. Names come from the source.
- **Merge into one playlist** always creates a new playlist named Spotify
  or Yandex Music in the current language, even for a single selection.
  Merge in display order, with Liked Songs first if selected. Keep the first
  occurrence of each catalogue ID and deduplicate matched recording URLs at
  insertion. A list read error stops the merged import before saving.
- Spotify pages through the full list and Yandex Music resolves all returned
  track IDs in batches of 100. A public Spotify embed may expose fewer items.
  Desktop Mix has its own import limit.

The server holds one job for a selection. Progress, cancellation and results
stay in the dialog. Only clicking a result opens its playlist. Closing the
dialog or dock leaves the job running. The dock snapshot advertises the job
ID and service to reconnect after a reload. A compact button above the main
view shows the current track and count. Click it to reopen the same job. Cancellation preserves finished playlists and prevents late writes.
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
