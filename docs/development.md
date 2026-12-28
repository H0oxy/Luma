# Development

Use Windows x64, stable Rust with the MSVC toolchain and Visual Studio C++ Build Tools. Use a recent stable compiler with Rust 2024 support. Keep the Cargo lockfile.

## Running

- Install yt-dlp, FFmpeg and Deno on PATH for development.
- Run `cargo run --locked` from the project directory or double-click `run.bat`. Pass `--panel` to open the panel explicitly.
- Debug builds read and write settings in the working directory. Release builds use the executable directory and prefer helper binaries in its `tools` subdirectory.
- The server binds to 127.0.0.1 on the configured port (8735 by default). A second launch opens the panel of the running instance.

## Windows distribution

Run `build.bat` for the portable folder and ZIP or `build_installer.bat` to also create the per-user Inno Setup 6 installer. The version comes from Cargo.toml. Keep batch scripts in CRLF format.

Use the packaging scripts for public builds. They remap the checkout, home directory and custom Cargo home in compiler diagnostics. Before publishing, verify that the executable contains no local profile paths and that the archive contains no user data.

The portable ZIP contains the player, FFmpeg, Deno, the yt-dlp Windows bundle (including `tools/_internal`) and the standalone `Гайд.html` next to the player. Keep the guide self-contained and save `build.ps1` as UTF-8 with BOM for Windows PowerShell 5.1. The portable test compares the extracted guide with its source.

The icon source is `assets/cp-player.png`. The Windows SDK resource compiler embeds `assets/cp-player.ico` as resource 101 via `build.rs`. Keep the 16 through 256 px representations when replacing the artwork. The tray loads the resource at the system small icon size. Inno Setup uses the same ICO.

The build script verifies the SHA-256 digest of the pinned yt-dlp Windows ZIP. It downloads the release from GitHub if missing. For offline packaging, cache the archive at `build/rust-tools/yt-dlp_2026.12.12_win.zip` and populate the Cargo cache first. Put standalone `ffmpeg.exe` and `deno.exe` in the same directory or install them on PATH. Keep the generated yt-dlp file list and its runtime files together when building the installer.

## GitHub release notes

For every update, compare the release tag with the previous stable release tag. Review the actual diff and tests, then write a short Russian section before the download links. Name the previous version in the heading and describe what users will notice, including any settings they need to change. Only include changes introduced since that release.

Link to the GitHub comparison using `https://github.com/H0oxy/Luma/compare/<previous-tag>...<new-tag>`. Keep the Portable ZIP, installer and Russian guide links in the download section. Omit checksum blocks from the description. Verify the published comparison and download links.

## Verification

Run the following checks from the project root.

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/web.test.cjs tests/spotify.test.cjs tests/gallery.test.cjs
.\build_installer.bat
cargo test --locked -- --include-ignored
```

For a low-load Rust run, use `cargo test --locked --jobs 1 -- --test-threads=1`. The two options limit compilation and test execution separately.

Run the standalone offline comparison fixtures with `python -B -m unittest discover -s tests/crossfade_audit` in an environment with NumPy and SciPy.

The Node tests run the embedded panel, widget and Spotify scripts against local fixtures without npm packages. Node is only required for this developer check.

The last command needs a Windows desktop with Explorer, an audio output, Windows tar.exe and the built portable ZIP. It additionally exercises FFmpeg interruptions with and without duration metadata, cached playback with the origin offline, a missing stream device, deferred loudness analysis, tray registration and the packaged executable extracted into an isolated temporary directory. The packaged test uses only Windows system folders on PATH and zero player volume. Twitch API and EventSub tests use local fixtures.

To smoke-test a particular portable ZIP, set `LUMA_PORTABLE_ZIP` to its
absolute path. Run the tests one at a time, for example:

```powershell
cargo test --locked --test portable portable_active_graph_tracks_the_next_song -- --ignored --nocapture
cargo test --locked --test portable portable_with_bundled_tools -- --ignored --nocapture
```

The graph smoke test serves two synthetic WAV files on loopback, checks
the actual upcoming pair and changes to it, seeks, and rejects an old
graph key after playlist editing. Both output volumes are zero. Neither
test reads the installed user's library.

## Code map

- `src/main.rs` and `src/tray.rs` handle startup, desktop integration and shutdown.
- `src/engine.rs` owns the queue, playback generation, position, order replies and history.
- `src/music.rs` handles search, metadata, thresholds and format selection via yt-dlp.
- `src/music/fallback.rs` matches YouTube tracks to available SoundCloud recordings and rechecks order restrictions.
- `src/media.rs` manages FFmpeg, streaming, cache validation and loudness measurement.
- `src/audio.rs` implements dual-device playback and the five-band analyzer.
- `src/server.rs` and `src/store.rs` implement the loopback API, validation and persistent data.
- `src/twitch.rs` and `src/twitch/` implement OAuth, Helix and EventSub. `redemptions.rs` handles pending purchase decisions, confirmations and reconnect recovery.
- `web/panel.html` and `web/widget.html` are compiled into the binary with `include_str!`. The panel header and favicon share `web/icon.png`, a 96 px copy of the icon served at `/icon.png`. Rebuild after changing any of these files.
- `web/designs/live.js` mounts the OBS designs shared by the dock, settings and viewer. Keep the options in `web/panel.html` and accepted theme IDs in `src/store.rs` in sync. Thorns (`thorns`, `thorns_ink`), Shards (`shards`) and Zine (`zine`) use `nocturne.js` and `nocturne.css`. The server embeds the two decorations from `ornaments.png`. Shards uses stills from the shared video during a transition.
