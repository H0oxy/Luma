<p align="center">
  <img src="web/icon.png" width="64" alt="">
</p>
<h1 align="center">Luma</h1>
<p align="center">
  <strong>Mix your playlist and viewer requests right inside OBS.</strong><br>
  Windows x64 · English and Russian · No Twitch account required to listen
</p>

<p align="center">
  <a href="https://github.com/H0oxy/Luma/releases/download/v0.9.0/Luma_Setup_0.9.0.exe"><strong>Download for Windows</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/H0oxy/Luma/releases/download/v0.9.0/Luma_Portable_0.9.0.zip">Portable ZIP</a>
  &nbsp; · &nbsp;
  <a href="https://github.com/H0oxy/Luma/releases/tag/v0.9.0">What’s new in 0.9.0</a>
</p>

![Smart crossfade illustration. Two waveforms share a moving playhead. The yellow bass curves switch faster than the blue volume curves.](docs/media/smart-crossfade.gif)

**Follow the handoff.** Open **Now → Crossfade graph** next to Volume. The cursor follows playback. Blue shows volume, yellow shows bass, mint shows midrange and violet shows filtering.

*These silent animations illustrate how transitions work. Each pair gets its own timing and curves.*

## Where should the next track start?

![Illustration of the outgoing and incoming cue markers moving into alignment on a shared accent.](docs/media/phrase-cues.gif)

**Smart crossfade** checks possible exits and entrances ahead of time. It can line up a drum hit while keeping the lead-in. If the analysis isn’t ready, playback continues. [How Luma prepares a transition](docs/crossfade.md)

## Skip as fast as you like

![Illustration of Next through A, B, C and D. Only C and D remain in the final fade.](docs/media/rapid-next.gif)

**Next** and **Previous** keep only the current pair in the fade. Set a separate manual fade from **0.1 to 3 seconds** or switch it off under **Settings → Playback → Track transitions**.

## New OBS widgets

![Four of the new Mini layouts in Luma. Vinyl has a spinning record, Garden frames the title in flowers, Jellyfish glows over a dotted timeline and Purr wears headphones.](docs/media/obs-widgets.png)

Try **Vinyl**, **Garden**, **Jellyfish** or **Purr** in the widget picker. The same browser source follows your selection.

## Set up your stream

1. Install Luma or unpack the entire ZIP and run `Luma/luma.exe`.
2. Add `http://127.0.0.1:8735/panel` as a custom browser dock in OBS.
3. Add `http://127.0.0.1:8735/widget` as a **500 × 440** browser source. Pick a design from the preview.

- **Requests** — take Twitch Channel Points and [donation requests](docs/donations.md), then return to your playlist.
- **Jam** — start from a playlist track and keep the recommendations coming.
- **Downloads** — save eligible MP3 or MP4 files with the creator’s permission.

[Setup guide (EN / RU)](https://github.com/H0oxy/Luma/releases/download/v0.9.0/Luma_Guide.html) · [OBS Bridge](docs/bugs-bridge.md) · [Build from source](docs/development.md)
