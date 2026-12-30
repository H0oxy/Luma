# Album mix measurements

Measured locally on Windows on 2026-12-30. The reference was `3b2716e`.
The changes keep [album navigation](bugs-navigation.md#an-album-continued-the-previous-personal-queue),
[transition display](crossfade-preview.md) and [optional ordering](harmonic.md)
independent. Starting a row follows that album even with Smart mix off.
Ordinary playback prepares the current transition. Auto explicitly plays
a transition from a Smart mix.

See [large playlist timings](album-scaling.md) for a 10-row limit on
500 and 5,000 rows.

## Start and successor

The fixture creates a temporary profile, saves a list with measured
metadata and invokes the Smart mix command handler. It times the reply
and the completed publication separately, polling at 1 ms. After selecting
the middle row with `pl_play`, it checks the first predicted successor and
times scheduling its ending analysis. All values below are medians in ms,
reference → changed, with nine lists per size per build. The builds ran
in the sequence A B B A A B. Both used the unoptimized Rust test profile
with debug symbols off and one test thread.

| Rows | Command reply | Order published | Schedule successor | Panel update |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 0.048 → 0.046 | 5.556 → 4.248 | 0.601 → 0.612 | 0.92 → 0.85 |
| 100 | 0.089 → 0.077 | 18.382 → 9.715 | 0.503 → 0.487 | 4.29 → 4.02 |
| 500 | 0.295 → 0.222 | 111.675 → 64.978 | 0.530 → 0.649 | 26.39 → 24.61 |

Scheduling measures CPU work before decoding. A separate pair used two
16 s synthetic WAVs via loopback, stopped the server and waited for the
cached plan. Three observations per build gave 1.857 s → 1.796 s with
50 ms polling. That difference is too small to infer a decoder speedup.
Scheduling at 500 rows cost about 0.12 ms more. Reusing the same directed
pair scores helped the long sort. These timings do not predict network or
device latency.

The last column times the panel's Smart mix button in the Node DOM fixture
with a ready service, using the median of three five-run medians. It is
separate from engine time. The old visible playing pair scheduled 250 ms
and 4,500 ms timers, then issued two `mix_preview` commands. One allowed a
separate source lookup. The new panel waited for the player's ready state
and made one local `active_transition` read, with no preview timer and no
new source lookups. Timers were advanced virtually. These are command
counts, independent of how many HTTP calls an extractor might make.

## YouTube work budget

- A playlist scan defers unmeasured YouTube rows without local files.
  After a row selection, prefetch can open the nearest cold album
  successor. A later cold row ends the lookahead so a missing song cannot
  be skipped when planning pairs. Explicit requests have their own priority.
- Extractor and oEmbed launches share a 350 ms minimum spacing, two
  background slots and three total slots. Promotion can use the third.
  Extractor retries are disabled for these YouTube calls. The limits govern
  starts in Luma. They cannot count every internal HTTP transaction.
- Up to 32 background and four urgent callers can wait for admission.
  Concurrent public lookups share a result per canonical video and route.
  The two-minute cache holds up to 192 display records including separate
  oEmbed titles, plus 64 small listings for searches or single videos.
  Public results are filtered again for each caller. Never retain failed
  lookups, credentials, playable stream URLs or a full playlist. Jam shares
  only simultaneous reads. On route changes, abandon superseded work
  even if the user switches back before a result arrives.
- A speculative cold YouTube decoder tries the preferred rendition first.
  Its fallback can start after failure or promotion. Foreground playback
  retains its existing start policy. Opening media and reading byte ranges
  are separate from the metadata launch count.
- A 429 or a 503 with Retry-After starts a shared pause. The client delay
  doubles from 15 s to 240 s with 0–1.5 s jitter. A longer server delay
  wins, including an HTTP date. A stale success cannot lift an active pause.
  New YouTube CDN opens check the pause. The nearest relevant preload may
  try once after it expires. Cancelling the preload cancels its wait.
  Watch extractor warnings even on success. A decoder can report a status
  and a Retry-After on separate lines, including after the first PCM.
  Headers invisible to the subprocess cannot be honored by the player.

The mock repeats three pairs of concurrent metadata calls with 8 ms service
time. Six direct calls (40.80 ms) became one shared call (15.53 ms) in
the final run. Two distinct admissions were 353.53 ms apart. A 429 with a
180 s Retry-After rejected the next admission, including after a late success.
No live YouTube request was sent. This measures duplicate suppression and
provides no guarantee against provider throttling.

A second fixture issued 12 catalogue and title queries in 92.42 ms. Sharing
the two distinct requests took 31.76 ms. The mock decoder reported 429
and 503 separately from a 150 s Retry-After. Both stopped new opens for
at least that interval. The same lines from another site left the budget
unchanged.

For cold YouTube lists the old estimator counted each missing row as a new
scan. The new job completed with zero scans, retaining the original order.
The test disabled allowed sites and used synthetic IDs in temporary libraries.
Below are medians of five fresh profiles. Waiting for the save includes
timer and filesystem variation. Enabling this mode does not imply the
music has been analyzed. New evidence from playback is used on the next
explicit sort.

| Rows | Old planned scans | New planned scans | Estimate (ms) | Publication (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 10 | 0 | 0.361 | 2.954 |
| 100 | 100 | 0 | 0.742 | 5.292 |
| 500 | 500 | 0 | 2.703 | 11.557 |

## Ordering check

Used only the 60 distinct tracks in the 30 development pairs of the local
gesture study, with three start offsets (0, 7 and 17). These are repeated
views of the same pool. Both sides had usable annotations. Input retained
the measured level (rounded, inverted and clamped to 0–40), bass share,
tempo when a pulse was supported, onset and quiet tail in tenths of a second
from the 41 s head and 46 s tail windows. No audio, names or recording IDs
entered the comparison. This projection omits pitch, detailed spectrum and
phrase contours available to the full scorer.

| Offset | Route | Level gaps ≥6 | Direct BPM gaps >8% / known | Sum of absolute bass-share gaps (pp) |
| ---: | --- | ---: | ---: | ---: |
| 0 | Original | 30 | 37/40 | 2095 |
| 0 | Greedy | 20 | 15/37 | 1974 |
| 0 | Refined | 22 | 10/42 | 1631 |
| 7 | Original | 30 | 36/39 | 2155 |
| 7 | Greedy | 23 | 14/36 | 2090 |
| 7 | Refined | 22 | 12/41 | 1634 |
| 17 | Original | 29 | 36/39 | 2163 |
| 17 | Greedy | 22 | 13/36 | 2102 |
| 17 | Refined | 21 | 12/41 | 1582 |

The existing refinement reduced direct tempo mismatches and bass gaps
relative to greedy selection. Level gaps totaled 65 for each, and offset 0
got worse. The checkpoints cover 59 joins per route, excluding loopback.
Direct BPM differences can include half or double tempo. These diagnostics
support retaining the refinement with memoized costs. They do not prove
perceptual improvement. A separate tie fixture reduced adjacent artist
repeats from three to zero without changing any measured profile, moving
the first row or losing a duplicate. Different profiles retain priority
over artist spacing.

The gesture and EQ trial notes caution against equating a matched beat
with a good entrance. Existing edge measurements and playback guards stay
in charge of phrase, quiet-tail, level and bass decisions. No reliable
isolated vocal label is available here. No new vocal detector, DSP,
transition point or EQ policy was introduced.

### Full profiles and consecutive transitions

A second check used the same 60 development recordings. The player
measured the first and last 24 s of each receipt-verified stereo source.
The baseline is greedy tempo and key. The next column uses full v5
profiles. Each route keeps the first row and all occurrences. The three
groupings reuse the same material. Counts exclude the loop boundary.

| Grouping | Joins | Level gaps ≥6 dB | Folded tempo gaps >8% / known | Distant keys / known | Repeated credits / known |
| --- | ---: | ---: | ---: | ---: | ---: |
| 6 × 10 | 54 | 29 → 25 | 17/34 → 17/35 | 23/40 → 27/40 | 1/14 → 0/15 |
| 2 × 30 | 58 | 28 → 24 | 17/36 → 8/37 | 11/43 → 20/43 | 0/13 → 1/16 |
| 1 × 60 | 59 | 31 → 24 | 14/37 → 12/37 | 10/45 → 14/45 | 0/12 → 2/17 |

Level and pulse diagnostics come from the separate development annotations.
Keys come from the local edges with a recording-wide fallback. A distant
pair has more than one step around the Camelot wheel including a mode
change. The full route had 25 → 26 direct tempo gaps before folding and
23.64 → 17.95 summed bass-share differences. The extra check for a poor
second exit changed a synthetic ordering but left these nine routes intact.
The measurements show a tradeoff between energy continuity and key distance.

Three disjoint stretches of four tracks on the full route include
last → first. All nine cached plans passed the source clock and recovery
checks. There were four smooth, two swell, two release and one high-pass
plans. Two reported a rhythm match. The longest entrance offset was 7.75 s
with an annotation at 0.07 s and a 9.5 s quiet-edge estimate. The checks
do not establish that the skipped sound was dispensable. The planner used
personal tracks, gapless enabled and no reference pair. The test verified
exact reuse of the same inputs without running the device.

[Checking the chosen overlap](album-transitions.md) examines two more
joins with distant key labels on this route.

## Handoff checks

The panel test selects the middle cover, attempts to move a held entry
across the boundary and clicks the entry to return. The router test posts
the same commands to `/api/cmd` against a temporary library and reads
`/api/state`. The pair fixture compares job IDs, current entry, position,
descriptor key and preview envelope with the serving process stopped.
The audio tests use synthetic samples to check that a rapid manual change
discards older sources and an automatic release cannot stack with a
prepared transition. A priority interruption retains the existing short
mixed tail for continuity. These checks do not cover every output driver
or establish perceptual quality.

The first implementation (`a56890a`) passed 925 Rust tests with 82 ignored by default.
Five ignored local fixtures passed separately. All 237 Node tests passed.
Clippy checked all targets with warnings denied. The incremental build
copied cache files where the volume could not create hard links. No
portable build, live sign-in, user library, speakers or listening panel
were used.

## Follow-up checks

The follow-up run used three instrumented engine starts per size. Median
publication times for 10, 100 and 500 annotated rows were 4.560, 8.893
and 60.127 ms. A separate cold run at 500 deferred rows took 9.043 ms
and scheduled zero scans. These smaller samples check for regressions.
They cannot establish a further speedup over the nine-run comparison.
The offline pair took 1.783 s. Preparing the separate audition graph took
2.282 s and clicking it while warm took 0.699 ms.

The isolated desktop process served two albums to the panel scripts
without opening any WAVs. Its normal settings reader accepts only
supported providers. It rejected the loopback WAV host. Playback tests
therefore use a separate test-only router with loopback WAV fixtures.
The desktop process and router use temporary directories and muted
outputs. Neither test changes the system volume or the user's profile.

### Desktop timings

The debug application served the regular panel and loopback HTTP commands.
Each size used three fresh temporary profiles for each kind of input and
two repeat toggles per profile. All 54 runs verified the selected order
on repeat and the complete original order after switching off. Source
providers were disabled. Values in ms include the HTTP exchange, a 1 ms
poll and library persistence. The first run excludes process startup.

| Rows | Annotated first | Annotated repeat | Deferred first | Deferred repeat |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 5.230 | 2.587 | 3.183 | 2.797 |
| 100 | 18.256 | 2.938 | 3.203 | 3.204 |
| 500 | 67.492 | 7.887 | 7.728 | 5.940 |

For the first annotated 500 rows, median command acknowledgement took
0.535 ms. The 95th percentile of 114 state reads was 0.506 ms. Private
memory increased by a median 1.055 MiB to 5.457 MiB. Peak working set
was 25.141 MiB. Reading the published library took another 2.546 ms.
This tests local responsiveness without audio playback or browser layout.
A separate engine comparison alternated builds with and without canonical key
reuse. The 500-row publication medians were 65.200 and 63.749 ms.
Scheduling and save times varied too much to attribute the difference
to URL parsing alone.

A second comparison alternated `a56890a` and this revision in the order
A B B A A B B A A B B A. Each isolated process opened one 500-row
annotated list twice, switching off after each run. First publication
took a median 67.466 → 65.598 ms with overlapping ranges. On repeat, all
six newer runs were faster (6.479–8.802 ms versus 51.898–54.391 ms),
with medians of 53.243 → 7.415 ms. A separate 24-toggle run restored
the list every time. Private memory at exit was 7,244 KiB.

The follow-up passed 959 Rust tests with 88 skipped by default, all
249 Node tests and Clippy on all targets with warnings denied. The
separate fixture run covered eight local checks, including provider
timeouts and prepared starts. It preceded the last URL key reuse change.

### Served panel and automatic transition

Three isolated router tests use local 18 s WAVs, the normal engine and the
served panel scripts in the project's Node DOM fixture. They check the
served code against the worktree. This covers the panel event handlers,
HTTP commands and device state. It excludes browser layout and listening.

In the first run, selecting B in A B C held a prior manual M. The device
reported first output after 60 ms from the engine start. The panel observed
playback 131 ms after the click, the prepared B → C plan after 2,190 ms
and the graph after 2,206 ms. Opening Now Playing and returning to the
album shared one local report read. Pause held the clock. On resume the
player switched to C once, kept that overlap for about 5 s and left M on
hold. Reopening B with warm inputs showed its new graph after 17 ms.
The test issued no separate preview commands. It saw two loopback reads
per recording for A, B and C before the warm hits. These are local WAV
opens, separate from the metadata counts and the number of pair analyses.

The second run selected the second B in A B C B D A. Two rapid Next
clicks reached the last A. Previous and Next replayed real history and
returned to that occurrence. Selecting C in D C A predicted A. Both
runs restored the same M by clicking it.

A third run mixed A B C D into A D B C. With D playing, turning Mix off
kept its playback ID and clock, restored A B C D and replaced D → B with
D → A. The graphs appeared 15 ms and 29 ms after their respective plans
were ready. Next started A and kept M on hold.

## Reproduction

Run these fixtures serially, in a disposable profile with local tools.
The pair fixture needs FFmpeg. The panel checks also need Node and a Windows output device. The optional numeric comparison
`compare_local_album_edges` accepts a JSON array of numeric profiles
through `LUMA_MIX_EDGES`.

```powershell
$env:CARGO_PROFILE_TEST_DEBUG = '0'
cargo test --locked --offline --jobs 1 --bin luma -- --ignored --test-threads=1 --nocapture album_startup_local_fixture cached_pair_is_ready_offline_and_expires_with_a_file local_provider_budget_fixture cold_album_plan_fixture
cargo test --locked --offline --jobs 1 --bin luma -- --ignored --test-threads=1 --nocapture album_panel_
```
