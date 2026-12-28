# CP Player

CP Player is a Rust music player for Windows with Twitch song requests and an OBS widget.

Run `cargo run --locked` for development. Check changes with `cargo test --locked` and `node --test tests/web.test.cjs tests/spotify.test.cjs tests/gallery.test.cjs`. Build both Windows packages with `build_installer.bat`.

For every GitHub release, follow the [release notes instructions](docs/development.md#github-release-notes) and compare the update with the previous stable version.

- [Development](docs/development.md) covers setup, tests, packaging and releases.
- [Bugs](docs/bugs.md) records symptoms, fixes and verification.
- [Local integration](docs/local-integration-20261228.md) records the verified product lineage and retained offline tools.
- [December 25 audit](docs/audit-2026-12-25.md) records the earlier local baseline.
- [Widget gallery](docs/widget-gallery.md) covers the standalone demo and shared browser dependencies.
- [Offline crossfade research](docs/crossfade-research.md) links the original [findings](docs/crossfade-research-results.md) and [models](docs/crossfade-research-models.md).
- [Playback recovery](docs/bugs-playback-recovery.md) covers listening credit, proxy changes and transition state after seeking.
- [Navigation](docs/bugs-navigation.md) covers repeated clicks, replay order and stale panel settings.
- [Library recovery](docs/bugs-library-recovery.md) covers playlist files, likes, the stop list and imports.
- [Paid request recovery](docs/bugs-requests-recovery.md) covers Twitch sessions, rewards, donation feeds and receipts.
- [Playback and widget audit](docs/audit-playback-and-widget.md) covers repeated rows, request cancellation, panel layout and OBS scene changes.
- [Playback and import review](docs/review-playback-imports.md) covers the post-0.10.0 findings, fixes and local verification.
- [Integrated player audit](docs/audit-integrated-playback.md) covers the queue planner, request replay, library publication and panel checks on the 0.10.0 integration.
- [Track transitions](docs/crossfade.md) covers buffering, timing and playback.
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
- [Harmonic ordering](docs/harmonic.md) covers playlist measurements, caching and pair selection.
- [Tempo checks](docs/harmonic-tempo.md) explains pulse verification and upgrades of saved measurements.
- [Review fixes](docs/review-fixes.md) summarizes the 0.7.1 review in Russian.
