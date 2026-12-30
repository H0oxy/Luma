# Development

Use Windows x64, stable Rust with the MSVC toolchain and Visual Studio C++ Build Tools. Use a recent stable compiler with Rust 2024 support. Keep the Cargo lockfile.

## Running

- Install yt-dlp, FFmpeg and Deno on PATH for development.
- Run `cargo run --locked` from the project directory or double-click `run.bat`. Pass `--panel` to open the panel explicitly.
- Debug builds read and write settings in the working directory. Release builds use the executable directory and prefer helper binaries in its `tools` subdirectory.
- On Windows, pass `--test-quiet-tray` to isolated debug launches with a saved test login. This skips the startup balloon only. The packaged smoke tests pass that flag and set `LUMA_PORTABLE_TEST=1` only on the isolated child. Release builds require both markers to skip the balloon. Tray registration, the first-run browser, explicit `--panel` and overlay notices keep their normal behavior. Run the `only_an_explicit_test_launch` test before launching a batch.
- The server binds to 127.0.0.1 on the configured port (8735 by default). A second launch opens the panel of the running instance.

## Windows distribution

Run `build.bat` for the portable folder and ZIP or `build_installer.bat` to also create the per-user Inno Setup 6 installer. The version comes from Cargo.toml. Keep batch scripts in CRLF format.

Use the packaging scripts for public builds. They remap the checkout, home directory and custom Cargo home in compiler diagnostics. Before publishing, verify that the executable contains no local profile paths and that the archive contains no user data.

The portable ZIP contains the player, FFmpeg, Deno, the yt-dlp Windows bundle (including `tools/_internal`) and the standalone `Гайд.html` next to the player. Keep the guide self-contained and save `build.ps1` as UTF-8 with BOM for Windows PowerShell 5.1. The portable test compares the extracted guide with its source.

Package the x64 `tools/WebView2Loader.dll` from the stable Microsoft.Web.WebView2 SDK. The packager checks its SHA-256 and searches the versioned cache, the flat cache, the local NuGet cache and VS 2022 Build Tools. Keep the loader local for offline packaging. The [desktop widget](personal-overlay.md) uses the installed [Evergreen Runtime](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution). Keep using the existing COM interfaces and query availability before use. Debug builds can use the SDK loader installed with VS. To test another loader, put the x64 DLL in `tools` beside the test executable.

### Windows helper pins, December 29

Use the following files relative to `build/rust-tools`. Each release archive was compared with the upstream digest before extraction. Verify the x64 PE machine and the exact binary hashes in `build.ps1`. The two signed binaries must have valid Microsoft and Deno Land signatures. The Gyan archive is distributed through a [Windows provider linked by FFmpeg](https://ffmpeg.org/download.html#build-windows).

| Stable source | Previous version | Preferred local file | Upstream archive digest |
| --- | --- | --- | --- |
| [yt-dlp folder build](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) | 2026.12.12 | `yt-dlp_2026.12.12_win.zip` | SHA-256 `838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7` |
| [Gyan FFmpeg 9.1 essentials ZIP](https://github.com/GyanD/codexffmpeg/releases/tag/9.1) | 9.0.2 | `ffmpeg-9.1/ffmpeg.exe` | SHA-256 `b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd` |
| [Deno 2.9.10 x86_64-pc-windows-msvc](https://github.com/denoland/deno/releases/tag/v2.9.10) | 2.9.8 | `deno-2.9.10/deno.exe` | SHA-256 `a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d` |
| [WebView2 SDK x64 native loader](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.4443.33) | 1.0.2903.40 | `webview2-1.0.4443.33/WebView2Loader.dll` | NuGet SHA-512 (base64) `iNDOkbiSHNefKVZGSZcs6gMuyCIAd874TL/OIjkQV0Bh40VZDe08eBF/DNA1DAWnvnQqpVyHbj2LGdP4NKpwOQ==` |

The published yt-dlp archive digest stayed unchanged. Retain the complete folder build. No ffprobe, Node executable or browser runtime is bundled. The JS panel has no npm lockfile. The [Tokio 1.55.1](https://github.com/tokio-rs/tokio/releases/tag/tokio-1.55.1) update replaces 1.54.2. Nine other compatible Windows dependency updates are recorded in `Cargo.lock`. Preserve the existing Windows bindings and the declared compatibility ranges.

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
- `src/artwork.rs` shares bounded image transfers between browser pages and the Windows fallback.
- `src/audio.rs` implements dual-device playback and the five-band analyzer.
- `src/server.rs` and `src/store.rs` implement the loopback API, validation and persistent data.
- `src/twitch.rs` and `src/twitch/` implement OAuth, Helix and EventSub. `redemptions.rs` handles pending purchase decisions, confirmations and reconnect recovery.
- `web/panel.html` and `web/widget.html` are compiled into the binary with `include_str!`. The panel header and favicon share `web/icon.png`, a 96 px copy of the icon served at `/icon.png`. Rebuild after changing any of these files.
- `web/designs/live.js` mounts the OBS designs shared by the dock, settings and viewer. Keep the options in `web/panel.html` and accepted theme IDs in `src/store.rs` in sync. Thorns (`thorns`, `thorns_ink`), Shards (`shards`) and Zine (`zine`) use `nocturne.js` and `nocturne.css`. The server embeds the two decorations from `ornaments.png`. Shards uses stills from the shared video during a transition.
