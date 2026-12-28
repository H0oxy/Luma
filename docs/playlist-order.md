# Playlist order and artist variety

## Jam

**Similar tracks** opens a one-off picker from a playlist row. **Start Jam**
still starts Endless Jam directly. The picker can also start Endless Jam.
The server resolves the row, including its import row ID, and ignores artist
names supplied by a client. See [Jam actions and cache](bugs-settings.md#cover-links-and-jam).

The public catalogue supplies an order without similarity scores.
After source and blocklist checks, each position considers the next twelve
eligible songs. Earlier ranks win ties. A known artist repeated in the last
eight positions costs 8, 4, 3, 2, 2, 1, 1 or 1 places, newest first. Matching
artist, cleaned title and duration within two seconds adds twelve places
of cost for a likely reupload. This is a soft preference. A solo artist can
fill the whole queue. Missing credits and common placeholder names carry
no artist penalty. Normalization affects matching only.

The first page considers the selected artist, the queue tail, the current
entry and recent playback. It is ranked before the 50-song display cut.
Reopening a cached picker, adding selected rows and starting from the same
search preserve the displayed order of surviving rows.

Endless Jam keeps 20 new songs per fill, with at most five personal entries
left when the existing worker requests more. It checks the current tail
again when results arrive. Already played and queued keys are excluded,
along with a rolling 2,048 Jam keys. The next scheduled lookup can use
another artist from the 25 recent seed pages. Repeated additions by one
artist preferentially replace that artist's older pages. Empty replies
retain the normal backoff and page rotation. There is no new worker or
extra lookup for artist variety.

## Local Jam comparison

The reference was `eb54527`. Both Windows test builds used the same ten
synthetic lists. Only the external extractor was replaced for these
requests. The actual command router, catalogue parser, cache and refill
worker ran without a decoder. Each run opened a picker, tested its queue
and session actions, then started directly and consumed two refills.
Each page had 64 rows except the short case, split into two overlapping
responses with a blocked item, a live item and a duplicate. Later pages
also offered a song from the preceding page.

The seed is A. **Pool** counts known non-A songs among the first 20
eligible catalogue rows. **Other** counts those artists' songs in the
first ten recommendations. **Artists** counts distinct known credits in
that ten. **Kept** counts original top-ten songs retained. **Rank** is the
mean original position of the new ten, with 1 best and 5.50 at baseline.

| Fixture | Pool | Other before | Other after | Artists before | Artists after | Kept | Rank |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Ten A first | 10 | 0 | 5 | 1 | 4 | 5 | 8.0 |
| A and B | 10 | 4 | 5 | 2 | 2 | 9 | 5.6 |
| Artist blocks | 17 | 7 | 7 | 4 | 4 | 9 | 5.7 |
| Already varied | 19 | 9 | 9 | 10 | 10 | 10 | 5.5 |
| A only | 0 | 0 | 0 | 1 | 1 | 10 | 5.5 |
| Missing credits | 3 | 1 | 1 | 2 | 2 | 9 | 5.8 |
| Artist aliases | 6 | 2 | 5 | 3 | 6 | 7 | 7.9 |
| Alternate uploads | 10 | 4 | 7 | 3 | 4 | 7 | 7.7 |
| First alternative at 25 | 0 | 0 | 0 | 1 | 1 | 10 | 5.5 |
| Short and filtered | 10 | 4 | 7 | 5 | 8 | 7 | 7.0 |
| Total or mean rank | 85 | 31 | 46 | 32 | 42 | 83 | 6.42 |

All 100 picks remained within the original top 20, with 19 the lowest
rank selected. Ordinal rank is only a proxy for catalogue relevance.
These fixtures do not measure subjective preference, musical similarity
or transition quality.

With three groups of 20 per list, counting the seed-to-first pair and
excluding pairs with unknown credits, adjacent artist repeats fell from
321/540 to 132/542. At refill boundaries they fell from 10/18 to 2/18.
Both remaining repeats were in the solo case. On the first fixture the
second page contained only A. The following lookup used the earlier H
after F. No generated URL repeated within a list. Stopping Jam retained
the manual and viewer entries.

Five paired runs alternated build order. Each build made 30 scheduled
lookups per run and 33 extractor calls including short responses, at most
one at a time. Median local times in the unoptimized builds were 1.67 to
1.96 ms for a cold picker, 0.68 to 0.79 ms for a cached direct start and
1.12 to 1.47 ms for a refill. Peak job commit across runs was 22.1 and
22.4 MiB respectively. No live provider latency is included.

A separate headless browser exercised the real panel on loopback. A
playlist row opened the picker, a single addition stayed in the queue
through both start and stop paths, and the same lookup served all three
actions. The picker fit widths of 320, 420 and 1130 CSS pixels.
Another run started Jam directly on a cold cache and previewed a different
playlist row during that session. The session ID and its 20 queue entries
stayed intact. A one-off addition survived Stop. Each seed used one
sequential lookup.

## Smart queue for Jam

With Smart crossfade and gapless playback enabled, a fresh Jam page or
refill can use [stored measurements](harmonic.md) after the artist pass.
This uses the existing controls. A pending manual selection, immediate
request or explicit playlist transition leaves the artist ranking in
charge. For a new session the first join follows the last entry that
survives replacing the old Jam, or the current recording. A refill uses
the actual queue tail. A request or alternate recording cannot supply
that first reference.

Only adjacent rows in the first ten can trade places, once per row.
The eleventh row can inform the last comparison. The rest of a normal
20-song fill stays in place, including the eight rows used for artist
memory. The picker, selected additions and the queue retain their order
after the initial choice. No existing playlist or order is rearranged.

- Try the in-memory profile lock once. Check at most twelve recordings
  including the reference. Require known durations within one second
  of the cache, current measurements, cue data and steady local pulses
  on the outgoing tail and both candidate heads. A missing measurement
  keeps the original choice for that comparison. Discard all proposed
  swaps if the two-millisecond selection budget expires.
- Promote a neighbor only within the flat region of the existing direct
  pulse fit (up to 3.5% tempo difference). A half-time match alone does
  not qualify. The Smart Mix cost includes local rhythm, relative edge
  levels, bass, pitch and spectral contrast. Require a drop of at least
  one cost unit and 25% on the first join, and at least one unit across
  the changed joins with comparable measurements. These are selection
  margins. They establish no threshold of audibility.
- Reject new adjacent artist repeats and increases in the existing
  eight-song artist and reupload penalty. Recheck the affected positions
  after each successful swap.

Selection starts no downloads, decoders, analysis jobs or pair plans.
The regular playback worker can prepare consecutive pairs of the chosen
queue as before. The extra ranking step never waits for a new
measurement or prepares competing full plans.

### Local comparison against `af23a6b`

Five paired Windows test runs alternated build order. The ten catalogue
fixtures above were reused with three 20-song batches per list. Eight
synthetic pulse trains from 100 to 152 BPM supplied profiles through the
normal measurement code, with half-amplitude intros for four signals.
The cache was seeded before timing. The same complete measurements scored
both orders offline, including for intentionally incomplete caches.

Each count includes the join from the seed. Fit counts use the direct
relative tempo gap `max(BPM) / min(BPM) - 1` up to 3.5%. The last column
counts distinct known artists in the first ten in both builds.

| Fixture | Fits before / 60 | Fits after / 60 | First ten before | First ten after | Artists |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ten A first | 12 | 14 | 2 | 2 | 4 |
| A and B | 30 | 30 | 4 | 4 | 2 |
| Artist blocks | 60 | 60 | 10 | 10 | 4 |
| Already varied | 60 | 60 | 10 | 10 | 10 |
| A only | 8 | 17 | 0 | 4 | 1 |
| Missing credits | 15 | 19 | 2 | 4 | 2 |
| Artist aliases | 17 | 17 | 3 | 3 | 6 |
| Alternate uploads | 15 | 17 | 1 | 2 | 4 |
| First alternative at 25 | 12 | 19 | 1 | 3 | 1 |
| Short and filtered | 12 | 14 | 3 | 5 | 8 |
| Total | 241 | 267 | 36 | 47 | 42 |

With full profiles, 18 swaps changed two of the ten immediate choices
and raised first-join fits from 3 to 5. Mean direct gap across 600 joins
fell from 15.99% to 14.79%. Mean heuristic cost fell from 21.54 to 19.91.
Relative edge-level gaps above 4 dB stayed at 235. This measures a tempo
proxy and the ranking model itself. No listening preference or audible
improvement was established.

Every group of ten kept its songs. The initial ten in each list kept the
same 46 tracks by other known artists in total and mean catalogue rank
6.42. Same-artist neighbors were 132/542 and 132/541 among pairs with
two known credits. Both builds had 2/18 at the refill boundaries. With
every third non-seed profile missing, fits reached 250/600. Empty and
old-version caches reproduced the baseline order exactly.

Each ten-list run per cache condition made the same 30 scheduled lookups
and 33 sequential extractor calls, including three supplementary replies.
The headless command benchmark recorded zero decoder starts, media
downloads and pair jobs during selection. Peak job commit was 28.1 and
28.3 MiB. Median local picker time with a full cache rose from 1.86 to
1.95 ms and refill time from 1.42 to 1.50 ms. Without profiles the picker
took 1.88 ms in both builds. These unoptimized timings include the local
API and exclude external provider latency.

### Queue ownership during playback

A headless browser used the playlist row, **Start Jam**, **Add to end of
queue**, the crossfade graph and **Stop Jam** in an isolated profile.
FFmpeg decoded local pulsed tones. The test build zeroed the output
buffers at the device boundary. With a 120 BPM tail, the original choice
was X at 150 BPM. Cached measurements promoted B at 120 BPM. With an
empty profile cache the panel still chose X. Background jobs from A
targeted only its chosen successor.

A local viewer order R arrived before B entered. The display changed from
A → B to A → R. A stale report key yielded no preview. Releasing a delayed
A → B response after R arrived could not repaint the graph. The original
B resumed the same Jam after R, one playback decision was recorded and
Stop left the manual entry in place. A separate local donation fixture
recorded a single completed receipt and rejected a duplicate. Pending
pair work also expired on manual reordering and Stop. No live provider,
Twitch account, payment or listener was involved.

## Explicit shuffle

Luma applies this permutation only on an explicit **Shuffle** command.
Browsing, playing or importing does not trigger it. During Smart Mix
or an unfinished import the server rejects a shuffle of that list. A saved
occurrence includes the URL, row ID and all of its metadata.

Luma draws a random permutation of row indices and groups known credits
in that order. The most frequent artist separates the other groups.
Dealing each group around the separators puts at most one row from that
group in a gap. Gap order, the songs in each gap and the start of the
cycle are randomized.

If one artist outnumbers all others together, spread that artist around
the whole cycle. Split a run across the ends so playing the list on repeat
keeps the spacing. Within that artist use recording URLs to space copies.
Apply the same artist spacing to the smaller set of remaining songs.
Missing credits stay independent except for copies of the same recording.
A single-artist list still gets a real shuffle.

For the active playlist the last queued item, or the current song when
the queue is empty, can rotate the start to a different artist and URL.
Viewing and shuffling another playlist leaves playback and the current
queue alone. The shuffle never calls the catalogue or a decoder.

## Local shuffle comparison

The ten personal lists use the first 32 eligible songs of the corresponding
Jam fixture plus an extra occurrence of rows 1, 8, 13 and 17. Each copy
has its own row ID. Both test builds start from the same original order for
each of 32 random seeds (38127 through 38158, using `StdRng` in the
measurement harness). Half the commands target the active list. Each
case includes a current entry, a viewer request and a manual addition.
The reference is the uniform shuffle in `eb54527`.

The table counts adjacent pairs with the same known artist across the 32
permutations. **First ten** counts just the nine internal pairs in the first
ten positions. Unknown credits do not count as a matching pair.

| Fixture | Full before | Full after | First ten before | First ten after |
| --- | ---: | ---: | ---: | ---: |
| Ten A first | 295 | 0 | 76 | 0 |
| A and B | 531 | 0 | 145 | 0 |
| Artist blocks | 134 | 0 | 36 | 0 |
| Already varied | 21 | 0 | 7 | 0 |
| A only | 1120 | 1120 | 288 | 288 |
| Missing credits | 35 | 0 | 12 | 0 |
| Artist aliases | 593 | 480 | 146 | 108 |
| Alternate uploads | 398 | 32 | 95 | 17 |
| First alternative at 25 | 673 | 608 | 164 | 157 |
| Short and filtered | 288 | 0 | 72 | 0 |
| Total | 4088 | 2240 | 1041 | 570 |

With M songs by the most frequent artist among N rows, at most N − M
other songs can separate them. The linear lower bound is
`max(0, 2M − N − 1)`. The 320 new draws reached that bound on these
fixtures. A real queue ending in that artist may shift the starting point.
The mean number of distinct known artists in the first ten rose from
4.10 to 4.34. In the 28-to-8 case the worst run across a loop fell from
19 songs to 4. The number of adjacent identical URLs fell from 40 to 0.
These results are specific to the tested distributions.

Both builds made zero catalogue calls for shuffle. All 11,520 rows per
build, including 1,280 intentional copies, matched after loading the saved
library. Each fixture produced 32 distinct permutations. Playlist focus,
the current entry and the two queued entries stayed intact. The browser
also shuffled an inactive playlist via the panel using the production
random generator and showed the same order as the reopened file.

Median local command time including the file write was 1.02 to 1.13 ms
for 36 rows. A separate 4,096-row list with 119 recurring artist labels
took 10.40 to 12.47 ms across five draws per build. Caching cleaned artist
labels for one shuffle reduced that new large-list time from 19.78 ms in
an earlier trial. Peak job commit was 38.9 and 39.3 MiB. These unoptimized
measurements include local persistence and exclude audio rendering.
