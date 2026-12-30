# CP Player

CP Player is a Rust music player for Windows with Twitch song requests and an OBS widget.

Run `cargo run --locked` for development. Check changes with `cargo test --locked` and `node --test tests/web.test.cjs tests/spotify.test.cjs tests/gallery.test.cjs`. Build both Windows packages with `build_installer.bat`.

For every GitHub release, follow the [release notes instructions](docs/development.md#github-release-notes) and compare the update with the previous stable version.

Before any crossfade X/Y, apply the [listening checks](docs/gesture-trials.md#before-sending-a-listening-comparison). Send only safe comparisons that change a named musical event in the full mix and could resolve a real decision.

- [Development](docs/development.md) covers setup, tests, packaging and releases.
- [Bugs](docs/bugs.md) records symptoms, fixes and verification.
- [Music source diagnostics](docs/bugs-music-sources.md) covers browser compatibility, consent, SoundCloud matching and error reporting.
- [Music proxy diagnostics](docs/bugs-music-proxy.md) covers saved checks, HTTP and HTTPS tunnels, audio server failures, retry limits and shared covers.
- [Local integration](docs/local-integration-20261228.md) records the verified product lineage and retained offline tools.
- [December 25 audit](docs/audit-2026-12-25.md) records the earlier local baseline.
- [Widget gallery](docs/widget-gallery.md) covers the standalone demo and shared browser dependencies.
- [Widget lifetime](docs/widget-lifecycle.md) covers OBS visibility, reconnects and shared stereo spectrum samples.
- [Personal overlay](docs/personal-overlay.md) covers animated desktop widgets, the Windows fallback, shortcuts, controls and capture limits.
- [Overlay measurements](docs/overlay-performance.md) records the WebView2 timing, memory, frame and playback checks.
- [Offline crossfade research](docs/crossfade-research.md) links the original [findings](docs/crossfade-research-results.md) and [models](docs/crossfade-research-models.md).
- [Deck filter trials](docs/gesture-trials.md) records the fixed-clock EQ comparisons, rejected candidates, listener responses and untouched controls.
- [Accents at the splice](docs/crossfade-accents.md) checks which omitted peaks survive an earlier entrance or later exit in the actual mix.
- [Quiet endings](docs/crossfade-runouts.md) separates quiet music, retained ambience, masked entrances and missing context in a prepared blend.
- [Incoming level](docs/crossfade-incoming-levels.md) separates missing, attenuated and competing foregrounds on ten new pairs.
- [Incoming gain and competing parts](docs/crossfade-exposure.md) checks 40 known joins and three nearby changes to the outgoing cut.
- [Pulse checks](docs/crossfade-pulse-checks.md) compares delayed entrances, predicted gaps and double hits against both original recordings.
- [Playback recovery](docs/bugs-playback-recovery.md) covers listening credit, proxy changes and transition state after seeking.
- [Track startup](docs/playback-starts.md) covers route changes, first audio, retry budgets, optional video, backup timing and the personal playback log.
- [Windows endpoint position](docs/device-position.md) records clock measurements and retry limits after local output failure.
- [Navigation](docs/bugs-navigation.md) covers repeated clicks, replay order and stale panel settings.
- [Library recovery](docs/bugs-library-recovery.md) covers playlist files, likes, the stop list and imports.
- [Paid request recovery](docs/bugs-requests-recovery.md) covers Twitch sessions, rewards, donation feeds and receipts.
- [Playback and widget audit](docs/audit-playback-and-widget.md) covers repeated rows, request cancellation, panel layout and OBS scene changes.
- [Playback and import review](docs/review-playback-imports.md) covers the post-0.10.0 findings, fixes and local verification.
- [Integrated player audit](docs/audit-integrated-playback.md) covers the queue planner, request replay, library publication and panel checks on the 0.10.0 integration.
- [Track transitions](docs/crossfade.md) covers buffering, timing and playback.
- [PCM snapshots](docs/audio-snapshots.md) records device callback latency and consistent copies while the queue drains.
- [Local PCM underruns](docs/audio-underruns.md) covers short output ramps, gap counters and independent stream timing.
- [Decoder standby](docs/decoder-standby.md) records measured memory and switching costs and the decision to keep the current reserve.
- [Drum alignment](docs/crossfade-drums.md) covers matching active percussion before a quiet ending.
- [Automatic processing](docs/crossfade-auto.md) covers cue verification, vocal entrances and effect selection.
- [Musical timing](docs/crossfade-dj.md) covers local rhythm, pitch evidence and stereo checks.
- [Entry and exit points](docs/crossfade-cues.md) covers cached landmarks, protected introductions and verified shorter overlaps.
- [Entry evidence](docs/crossfade-entry-evidence.md) tracks source clocks, actual output and late handoffs on the integrated planner.
- [Relative placement](docs/crossfade-placement-transfer.md) compares the same entrance over different parts of the outgoing recording.
- [Morning listening](docs/crossfade-morning-listening.md) records the separate blind results and future sampling exclusions.
- [Quiet openings](docs/crossfade-quiet-openings.md) tests the missing phrase, outgoing room and low entrance together.
- [Late entrances](docs/crossfade-late-entrances.md) compares relative cuts, technical padding and actual starts after the splice deadline.
- [Quiet phrases and outgoing accents](docs/crossfade-joint-entry.md) checks the selected handoff against the last exposed attack and the incoming phrase.
- [Outgoing midrange](docs/crossfade-foreground.md) covers one-sided EQ and the checks that keep it optional.
- [Overlap levels](docs/crossfade-levels.md) covers local normalization and gain recovery.
- [Comparing automatic transitions](docs/crossfade-selection.md) covers early rhythmic exits, unmarked intros and separate gain checks.
- [Playlist transition monitor](docs/crossfade-preview.md) covers pair previews, live graphs and queue lookahead.
- [Playlist imports](docs/playlist-imports.md) covers the Spotify and Yandex Music picker, batch saves and recording sources.
- [Playlist order](docs/playlist-order.md) covers Jam recommendations, artist spacing and local measurements.
- [Spotify](docs/spotify.md) covers public links, native sign-in and recording selection.
- [Album mix measurements](docs/album-mix.md) covers local timings, request limits and the ranking comparison.
- [Large playlists](docs/album-scaling.md) covers bounded prefix work and command latency.
- [Album transition evidence](docs/album-transitions.md) compares key labels with the overlap and nearby phrases.
- [Harmonic ordering](docs/harmonic.md) covers playlist measurements, caching and pair selection.
- [Tempo checks](docs/harmonic-tempo.md) explains pulse verification and upgrades of saved measurements.
- [Review fixes](docs/review-fixes.md) summarizes the 0.7.1 review in Russian.
