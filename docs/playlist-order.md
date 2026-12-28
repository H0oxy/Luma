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
