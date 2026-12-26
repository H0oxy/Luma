# CP Player

CP Player is a Rust music player for Windows with Twitch song requests and an OBS widget.

Run `cargo run --locked` for development. Check changes with `cargo test --locked` and `node --test tests/web.test.cjs tests/spotify.test.cjs`. Build both Windows packages with `build_installer.bat`.

For every GitHub release, follow the [release notes instructions](docs/development.md#github-release-notes) and compare the update with the previous stable version.

- [Development](docs/development.md) covers setup, tests, packaging and releases.
- [Bugs](docs/bugs.md) records symptoms, fixes and verification.
- [Playback navigation and settings](docs/bugs-navigation.md) covers rapid clicks, forward playback, panel settings and the earlier audit records.
- [Library recovery](docs/bugs-library-recovery.md) covers playlist files, identity, likes, the stop list and imports.
- [Playback recovery](docs/bugs-playback-recovery.md) covers short requests, proxies, trimmed intros, loops and the live graph.
- [Paid request recovery](docs/bugs-requests-recovery.md) covers Twitch sessions, rewards, DonatePay, DonateX and receipts.
- [Widget gallery](docs/widget-gallery.md) covers player designs, the standalone gallery and browser checks.
- [Track transitions](docs/crossfade.md) covers buffering, timing and playback.
- [Drum alignment](docs/crossfade-drums.md) covers matching active percussion before a quiet ending.
- [Automatic processing](docs/crossfade-auto.md) covers cue verification, vocal entrances and effect selection.
- [Foreground release](docs/crossfade-foreground.md) covers the outgoing presence-band EQ and reference comparison.
- [Overlap levels](docs/crossfade-levels.md) covers local normalization and gain recovery.
- [Comparing automatic transitions](docs/crossfade-selection.md) covers early rhythmic exits, unmarked intros and separate gain checks.
- [Musical timing comparison](docs/crossfade-dj.md) covers bounded phrase, rhythm relay and harmonic candidates.
- [Cue and filter trials](docs/crossfade-cues.md) covers alternate phrase endpoints and independent-band auditions.
- [Offline crossfade research](docs/crossfade-research.md) covers the test-only renderer, single-pair audit and decision checks.
- [Crossfade research results](docs/crossfade-research-results.md) covers recording splits, acoustic measurements and control outcomes.
- [Crossfade model checks](docs/crossfade-research-models.md) covers local Music Flamingo and Earshot tests, order effects and negative controls.
- [Playlist transition monitor](docs/crossfade-preview.md) covers pair previews, live graphs and the comparison with the Spotify recording.
- [Spotify](docs/spotify.md) covers public links, native sign-in and recording selection.
- [Harmonic ordering](docs/harmonic.md) covers playlist measurements, caching and pair selection.
- [Tempo checks](docs/harmonic-tempo.md) explains pulse verification and upgrades of saved measurements.
- [Review fixes](docs/review-fixes.md) summarizes the 0.7.1 review in Russian.
