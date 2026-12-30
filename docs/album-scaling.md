# Scaling Smart mix selections

## Starting a short selection

A 10-row selection allocated one analysis profile per row of the entire
list. It also hashed every URL and duration under the playback lock and
every credit and row ID on the ranking worker. Only full scans read or
saved either key.

Allocate the selected profiles, extend a cancelled job on the same
snapshot as needed and keep any previous progress. Check the full
input and ranking keys only for complete lists. Keep detecting exported
reference pairs anywhere in the list. Only a fresh selection limits
the allocation, since a cancelled larger selection can be resumed.

The isolated `limited_album_startup_local_fixture` used five clicks per
size, initially persisted annotations and no source requests. Median
times below are in milliseconds. Bytes count the capacity of the Rust
profile vector. Process memory and the playlist rows themselves are
separate. Each trial checked the whole untouched suffix, then disabled
Smart mix and checked restoration of the URL order.

| Selected | Command reply | Publication | Profile storage in bytes |
| --- | ---: | ---: | ---: |
| 10 of 500 | 0.164 → 0.064 | 12.698 → 12.580 | 98,000 → 1,960 |
| 10 of 5,000 | 1.359 → 0.398 | 18.790 → 18.540 | 980,000 → 1,960 |

The command returned earlier. Publication still includes a full list
snapshot and persistence. Polling at 1 ms cannot establish a speedup
for that part.

## Full lists with a dense profile index

The earlier [album measurements](album-mix.md) included short annotations
or missing profiles. A richer input takes more work for each directed pair.
The local debug player served the same panel and HTTP commands,
with playback idle and external providers disabled. The fixture assigned
60 existing version 5 measurements to unique synthetic IDs in rotating
order. It used the real profile file and verified a cache hit on every row.
This exercises a full matrix without requiring 500 different recordings.

Each process ran a plan followed by three start and restore cycles. The
first column of times covers a fresh order after the plan. The second
covers the two subsequent orders. Both include polling until publication.
Reply times cover all three start commands. All times are medians in ms,
comparing `3c8322c` with the weak pulse correction. Run order alternated.

| Rows | Fresh processes per build | First order | Repeat | Start reply |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 2 | 7.393 → 3.025 | 2.813 → 2.701 | 0.343 → 0.295 |
| 100 | 2 | 24.908 → 23.866 | 3.062 → 3.118 | 0.405 → 0.395 |
| 500 | 5 | 222.968 → 230.935 | 7.203 → 7.124 | 0.483 → 0.531 |

At 500 the ranges overlapped (214–251 and 220–250 ms). During the
revised runs, the 95th percentile of 651 state requests was 0.496 ms.
The median difference in private bytes before planning and after first
publication grew from 0.656 to 0.793 MiB. This excludes temporary peaks.
The smaller samples include a single 12 ms first order at 10 rows.

All 54 cycles preserved the first row and all IDs, restored the input
order and requested zero scans. Within each profile the second and third
orders repeated the first. Across builds the 100-row fixture changed
95 positions in each round. The 10 and 500-row orders stayed identical.

## Measurements shared between playlists

The estimate and the worker consult the same versioned numeric index,
then annotations on the current rows and finally compatible annotations
in playlist snapshots. The last step checks only recording IDs still
missing from the selection. It runs outside the playback lock. A preview
does not teach the index. The ordinary worker can fill a miss without
replacing a newer playback result. A completed full scan skips another
search for silent or missing rows until the input or settings change.

A local fixture starts with an empty numeric index. Another list holds
a YouTube alias, a direct file within one second and a different cut
of a third recording. The estimate changed from zero cached rows, one
deferred row and two scans to two cached rows and one scan. The first
two rows alone require zero scans. The duration guard now adds a
transient source length to the Rust profile. The allocation counts above
describe the earlier build. The on-disk numeric index already stores
the source seconds separately.

## Reusing work inside one order

The first pass needs only a strictly better candidate. Without two
steady local pulses the supported grid discount cannot apply. The
weighted key term and texture then give a lower bound because every
remaining contribution is nonnegative. Skip further comparisons when
that bound ties or exceeds the current winner. Only complete scores
enter the directed cache. Later passes can ask for the rejected pair
again without a limit. The pulse and spectral calculations borrow the
profiles and keep the short-window fallback even if a longer option
reaches zero risk.

A sparse selection can use a matrix indexed by measured occurrences
alone. In the 500-row regression with 30 usable rows, that changes the
matrix from 250,000 to 900 four-byte entries. The solver now borrows
profiles through a list of original slots. This example needs a further
240 bytes for 30 indices on 64-bit Windows. The library remains shared.
The test compares the exact result against the full matrix with
repeated profiles and reversed, nonconsecutive original slots.

The 60 saved development profiles produced identical scores in all
3,600 directed cells including the diagonal against `48321df`. The
72 previous [sequence checks](album-transitions.md) gave the same
orders. These are multiple groupings of one pool, with no new audio
analysis.

## Crossing the 1,024-row boundary

The directed cost table used to disappear at row 1,025. Keep the
prefix that fits into 1,048,576 four-byte cells and compute the rest
on demand. A missing cell has its original directed score. There
is no eviction or reuse across albums. At 500 dense rows the table
still takes 1,000,000 bytes. Above the boundary it takes 4 MiB more
than the old uncached path. This cap applies to the table alone.

An isolated unoptimized Rust test timed allocation, route fitting and
the opening pass on three rotations of the recombined profiles below.
Here are the median CPU-side elapsed times in milliseconds.

| Rows | Prior | Bounded table |
| ---: | ---: | ---: |
| 500 | unchanged path | 167.259 |
| 1,024 | unchanged path | 478.338 |
| 1,025 | 1,346.746 | 480.791 |
| 1,500 | 1,988.445 | 1,556.080 |

The six paired comparisons alternated which variant ran first. All
six retained the exact full permutation and the starting row. This
measures the solver alone. A regular regression checks directed
scores on both sides of the last stored cell.

### Partially measured lists

Above 1,024 measured rows the solver used to address costs by position
in the entire list. If all useful rows came at the end, the first 4 MiB
could contain no usable pairs. Index the table by measured occurrence
and map back to the original row after ranking, including on cancellation.
Keep the dense path when no mapping is needed. A slot takes 8 bytes on
the test machine. This replaces a 200-byte profile copy per measured
row on the previous compact path. For 1,025 rows, the mapping adds
8,200 bytes to the old uncompressed path.

These are median solver times in milliseconds against `ff33161`.
A paired fixture supplied the same measured slots to each implementation,
alternating which ran first. It enabled the opening and return checks
for both variants. Each shape used three numeric rotations. All twelve
full sequences of measured slots matched exactly.

| Total | Measured positions | Prior | Indexed |
| ---: | --- | ---: | ---: |
| 500 | all | 159.382 | 159.628 |
| 500 | 30 scattered | 2.804 | 2.842 |
| 5,000 | last 1,025 | 1,288.145 | 491.409 |
| 5,000 | 1,400 spaced by three | 1,847.018 | 1,320.127 |

The two smaller cases overlap in range. The larger cases saved 62%
and 29% respectively. These times exclude playlist publication
and playback. The ordinary partial-list command omits the final wrap check.

The panel command fixture used 5,000 distinct
row IDs, the last 1,200 with stored tempo, key and trim hints. The real
router reported 3,800 deferred rows and zero new scans. In one run
the estimate took 31.1 ms, the start reply 1.57 ms and publication
222.3 ms from the command. These simpler annotations have no spectral
profiles. The test clicked the final measured row via `pl_play` and
checked the forecast crossing into the untouched block. Turning Mix
off kept the same playback ID and held request, restored all 5,000
rows and switched the forecast to the original neighbor. Playback
workers and external sites were disabled.

## Distinct profiles on the local panel

The stress fixture recombined the 60 saved numeric starts and endings
and varied level and bass within their valid ranges. Each head and
tail in a trial was distinct. These artificial combinations test the
workload only. They are unsuitable for judging transition quality.

The isolated Windows debug player served the local panel with external
music providers disabled. Three fresh processes per build and size
alternated the order of the builds. Each process ran three cycles of
plan, start, poll until publication, check the library and restore.
The first order excludes the preceding plan. Medians in milliseconds
compare `48321df` with the changes above.

| Rows | First plan | First order | Repeat order | Start reply |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 0.906 → 0.896 | 3.116 → 3.124 | 2.777 → 2.586 | 0.332 → 0.349 |
| 100 | 1.469 → 1.416 | 26.620 → 22.171 | 2.995 → 3.025 | 0.358 → 0.337 |
| 500 | 3.116 → 3.051 | 276.777 → 182.766 | 7.416 → 7.295 | 0.494 → 0.500 |

The 500-row first orders took 275–279 ms before and 181–192 ms after.
State response p95 went from 0.599 ms (482 samples) to 0.536 ms
(338 samples). Median private memory growth across first publication
rose from 0.793 to 0.875 MiB. This measures two snapshots per run
and excludes the temporary peak. At 100 rows the corresponding p95
rose from 0.576 to 0.723 ms. The three 10-row trials showed no clear
difference in first order time.

All 54 cycles preserved the anchor, matched every position across
builds and restored the original list. Each plan reported zero scans.
The results describe a populated local index in an idle player.

## Releasing a cancelled ranking

A cancelled request used to hold the single ranking permit until its
whole blocking sort finished. The waiting future now owns a receiver.
Dropping it signals the rank worker. The worker keeps its permit while it
exits. It checks between greedy choices, insertion scans, local windows
and reconnection passes. Library walks check every 64 rows. A partial
permutation is never returned. An in-progress pair comparison or URL
normalization pass still runs to completion.

The test `cancelled_album_rank_releases_the_next_click` repeats the 60
saved numeric profiles across 500 distinct row URLs. A barrier pauses
the worker after ten choices. Abort the caller, queue the next request
and measure the time between releasing the barrier and starting the new
worker. The control completes the sort despite the closed receiver.
Three interleaved runs per condition gave a median 138.40 ms for the
control and 0.19 ms with cancellation in a local Windows debug test.
These timings exclude UI transport and the new sort itself.

A separate test checks untouched score cache cells and another checks
a cancelled search with the only match at the end of the library.
The nine original 10, 30 and 60 row comparisons kept their full orders.
No audio or provider requests are needed for these tests.

## Switching the dock without replacing every row

Opening the transition rail can turn a desktop list into a narrow one.
In a 1,440 px frame the list went from 1,078 to 669 px. The old dock
rebuilt every track whenever it started a toggle below 741 px. Simply
keeping all rows let the browser remember taller off-screen measurements.
A return to row 46 could land on row 48, and row 234 could become 235.

Keep the rows, cover elements and event handlers by occurrence. The
plain row uses its existing responsive minimum height even after the
browser has skipped its contents. At 1,600 px and above the base of an
Auto row matches the 74 px minimum of an ordinary song. A row without
any measurements keeps Auto but omits empty metrics. Partial records
still distinguish a measured zero from an unknown edge. The two graph
thumbnails follow their URLs across pending and ready views.

### Offline browser check

An isolated headless Chrome process ran the embedded panel scripts
with a local response stub, a fresh profile and no player. It used
real animation frames and a 144 px PNG generated in memory. Six
comparisons alternated the order of the candidate and revision
`80852be`. The two frame widths were 720 and 1,440 px. After opening
a 500-song album and scrolling near the middle, each case clicked the
Smart mix switch twice. The fixture returned either the original
order or the permutation `i * 37 % count` for the measured prefix.
The suffix stayed in place. The stub accepted one passive graph read
per case and no audition. Every case restored the original row IDs,
scroll position and total height. Four visible covers were decoded.

| Width | Profile count | Enable (ms) | Restore (ms) | Cover POSTs across both clicks |
| ---: | ---: | ---: | ---: | ---: |
| 720 | 0 | 30.0 → 16.1 | 20.4 → 12.1 | 18 → 0 |
| 720 | 10 | 28.3 → 16.8 | 21.0 → 17.0 | 18 → 0 |
| 720 | 500 | 34.9 → 25.8 | 23.5 → 18.9 | 18 → 6 |
| 1,440 | 0 | 25.0 → 23.5 | 22.2 → 14.9 | 14 → 1 |
| 1,440 | 10 | 24.8 → 19.8 | 22.0 → 17.0 | 14 → 1 |
| 1,440 | 500 | 29.6 → 27.1 | 23.7 → 18.0 | 20 → 7 |

Times include the click, in-memory reply and synchronous layout. The
medians across those six cases went from 28.95 to 21.65 ms on enable
and from 22.10 to 17.00 ms on restore. They exclude real ranking and
network time. Each configuration ran once. The result is a workload
comparison, not a latency guarantee or a measurement of OBS.

Across both switches the dock rebuilt 4,500 rows before and zero
after. An album with no measurements had 9,500 descendant elements
instead of 12,500. Local `/api/artwork` calls after opening fell from
102 to 15, with 72 to zero on restore. Server caching and in-flight
sharing are separate. The mock counts do not measure CDN requests.
A second geometry fixture covered 10, 100 and 500 rows between 360
and 1,920 px. The Node regression checks that an off-screen row
brought into view keeps its cover and updates the Auto index.

## Local mixes with deferred links

An isolated debug router received seven complete 500-row starts with
350 numeric profiles drawn from 60 recordings, 100 unmeasured loopback
URLs and 50 cold YouTube rows. All estimates deferred 150 and requested
zero scans. Estimate and command acknowledgement medians were 4.81 and
0.27 ms. The first publication took 114.05 ms. Dropping only the ranking
before three warm starts gave 101.55 ms median, compared with 21.98 ms
when retained for three interleaved starts. Each run checked all 500
positions and the restore. Times include persistence and a 1 ms polling
interval. They exclude transport, rendering and actual playback.
