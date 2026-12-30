<p align="center">
  <img src="web/icon.png" width="64" alt="">
</p>
<h1 align="center">Luma</h1>
<p align="center">
  <strong>Mix your playlist and viewer requests right inside OBS.</strong><br>
  Windows x64 · English and Russian · No Twitch account required to listen
</p>

<p align="center">
  <a href="https://github.com/H0oxy/Luma/releases/download/v0.12.0/Luma_Setup_0.12.0.exe"><strong>Download for Windows</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/H0oxy/Luma/releases/download/v0.12.0/Luma_Portable_0.12.0.zip">Portable ZIP</a>
  &nbsp; · &nbsp;
  <a href="https://github.com/H0oxy/Luma/releases/tag/v0.12.0">What’s new in 0.12.0</a>
</p>

<p align="center">
  <img src="docs/media/luma-island-mini.gif" width="100%" alt="The Island widget expands for two viewer requests, then folds back into one line.">
  <br>
  <strong>Island in Mini mode</strong> expands for viewer requests, then folds back into a single line.
</p>

## Your OBS dock

Manage requests, reorder the queue and set separate levels for your headphones and stream.

<p align="center">
  <img src="docs/media/luma-dock.png" width="720" alt="Luma’s OBS dock with the playlist menu, viewer requests, queue, volume controls and widget preview.">
</p>

## Smart crossfade

<p align="center">
  <img src="docs/media/phrase-cues.gif" width="394" alt="Illustration of two musical cues lining up on a shared accent.">
  <img src="docs/media/smart-crossfade.gif" width="334" alt="Illustration of a fast yellow bass swap during a longer blue volume fade.">
</p>

Luma compares possible exits and entrances before the next song starts. Open **Now → Crossfade graph** to follow the mix. In these examples, yellow shows bass and blue shows volume. [How it works](docs/crossfade.md)

## New OBS widgets

![Four of the new Mini layouts in Luma. Vinyl has a spinning record, Garden frames the title in flowers, Jellyfish glows over a dotted timeline and Purr wears headphones.](docs/media/obs-widgets.png)

Try **Vinyl**, **Garden**, **Jellyfish** or **Purr** in the widget picker. The same browser source follows your selection.

## Set up your stream

1. Install Luma or unpack the entire ZIP and run `Luma/luma.exe`.
2. Add `http://127.0.0.1:8735/panel` as a custom browser dock in OBS.
3. Add `http://127.0.0.1:8735/widget` as a **500 × 440** browser source. Pick a design from the preview.

- **Requests** — take Twitch Channel Points and [donation requests](docs/donations.md), then return to your playlist.
- **[Playlist imports](docs/playlist-imports.md)** — choose Spotify or Yandex Music playlists and Liked Songs. Save them separately or together and follow matching in the dock.
- **Jam** — start from a playlist track and keep the recommendations coming.
- **Downloads** — save eligible MP3 or MP4 files with the creator’s permission.

[Setup guide (EN / RU)](https://github.com/H0oxy/Luma/releases/download/v0.12.0/Luma_Guide.html) · [OBS Bridge](docs/bugs-bridge.md) · [Build from source](docs/development.md)
