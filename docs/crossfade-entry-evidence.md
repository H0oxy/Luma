# Which recording frames reach an automatic entrance?

## Decision

Keep the existing choice of musical positions, DSP and silence settings.
The player sometimes loses real input **before** its final comparison.
Restoring the discarded frames did not reliably restore the opening in
the stereo sum. All four alternative timings had independent safety
problems. A separate [handoff defect](bugs-playback-recovery.md#a-missed-local-pickup-could-still-discard-the-introduction)
had a reproducible fix. This branch does not install an application.

The [blind results](crossfade-morning-listening.md) are separate evidence.
They arrived after the six development decisions. The subsequent
[placement check](crossfade-placement-transfer.md) moves B on A's timeline
without skipping a different part of B.

## Conditions fixed before rendering

- Use the integrated 0.10.0 code at `6401736`, including
  `render_cached_pair` and the optional verified interval. The older
  research tree at `65e2a84` lacks the integrated selection path. Its
  stereo measurement tools supplied independent observations only.
- Screen the 32 remaining eligible local development recordings from
  R69, R70, R73 and R83 using dry signals. Exclude the earlier accent,
  backing and placement examples and the listening reserve. Use one
  pair of pre-normalized stereo edges per recording, 46 s at A's end
  and 41 s at B's start, signed 16-bit samples at 44,100 Hz. No new
  music, library scan, votes or artist-based scoring.
- Freeze ten new pairings with twenty distinct source fingerprints and
  eighteen credit tokens. The first six and last four do not share
  credit tokens. The recordings come from existing development material.
  This is a diagnostic sample, not a population estimate.
- Six B openings show directed growth in the existing dry trajectory
  test, four do not. A late bass marker requires a low-band attack at a
  build or section boundary. Trim the loudest 160 ms in each of three
  consecutive 1.28 s windows. Require all three after the attack to be
  at least −37 dB and at least 3 dB over the preceding median with a
  −48 dB floor. This is a sampling rule, not a hearing threshold.
- Keep an early attack available in e01, check a sustained late arrival
  in e02 and verify true padding in e06. Independently allow a generated
  26 s drop to win. A later landmark and B's playback start are separate.
  Require two safe development cases and one further reserved case before
  recommending another listening comparison. No tuning after the split.

## From the decoder to the output

B starts at frame zero of its original decoded head. The first column of
counts gives the length of exact digital zero on both channels. The
absolute near-silence measurement uses the existing 10 ms level grid,
a sustained prefix and a 40 ms reserve. It need not agree with exact
zero. Fade and soft entry are proposals relative to the body of the song.
A join uses the original duration rounded to frames, less the source
overlap and trailing cut. With no retiming in this sample, B frame
`f >= start` lands at A join plus `f - start`. Earlier B frames have no
mixed counterpart.

| Pair | Zero frames | Absolute trim ms | Fade / soft ms | B start frames | A join frames | Overlap frames | Earlier supported times |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| e01 | 1 | 0 | 0 / 0 | 0 | 7336189 | 529200 | 0 |
| e02 | 946 | 0 | 0 / 0 | 0 | 12450879 | 276535 | 0 |
| e03 | 0 | 0 | 3750 / 0 | 165375 | 4889811 | 441000 | 2 |
| e04 | 4209 | 280 | 750 / 0 | 33075 | 5165611 | 277636 | 0 |
| e05 | 1087 | 0 | 7750 / 0 | 341775 | 8358556 | 390156 | 0 |
| e06 | 80995 | 1810 | 0 / 0 | 79821 | 8348216 | 286149 | 0 |
| e07 | 0 | 0 | 5500 / 0 | 242550 | 15349159 | 529200 | 12 |
| e08 | 15909 | 380 | 0 / 0 | 16758 | 6374704 | 217934 | 0 |
| e09 | 1931 | 0 | 0 / 0 | 0 | 8155266 | 309760 | 0 |
| e10 | 21485 | 860 | 1000 / 2590 | 114219 | 3677420 | 291580 | 1 |

A supported time is a dry stereo front with continuing energy. Coincident
bands count once. Separate fronts need not represent separate notes.
The five starts beyond the absolute trim have different causes.

- The outer third of the relative fade is weak versus the inner third in
  e03 and e05. The ratios are 0.335 and 0.252. In e03 three band marks
  share two times, frames 81496 and 114219. Four earlier middle-band
  marks in e05 lack independent support.
- The e04 comparison is too short for the pulse exception. Quiet signal
  is gone but the first supported attack at 2.447 s remains.
- In e07 and e10 the discarded passage fails the pulse check. The first
  two e07 attacks are at 120 and 320 ms. In e10 the stronger of two trim
  proposals removes a supported 927 ms event. No separate supported
  answer occurs within 100–1,200 ms. Keep that case unresolved.

The zero-budget cue index can still see the earlier source.
`Edge::new` with a real overlap budget removes the relative proposal
before `Plan::analyze` compares starts. Each observed analysis used the
start in the table with no additional phrase skip. The option to keep
the start in `energy_candidates` keeps the incumbent offset. The interval
pass requires a zero offset. No offer started before the incumbent.
All ten original decisions stayed on the base plan with the interval
budget still valid. This rules out a deadline miss in this sample.

### What the final rating actually considered

Each entry gives playback start and landmark in seconds. Obstacles are
in check order and include the remaining failures after the first veto.
Mid means overlapping midrange, foreground means the change of foreground,
and quiet is the additional quiet-entry requirement.

| Pair | Start → landmark | Failed checks |
| --- | --- | --- |
| e01 | 6 → 9 | Continuity |
| e03 | 25.83 → 31 | Mid, 400 ms, score |
| e03 | 24.16 → 29.33 | Mid, 400 ms, 1 s, foreground, score |
| e03 | 25.52 → 31 | Mid, 400 ms, score |
| e03 | 28.19 → 33.67 | Mid, 400 ms, 1 s, score |
| e04 | 0.75 → 2.43 | Foreground |
| e05 | 7.75 → 9.9 | 400 ms, 1 s, foreground, score |
| e05 | 13.27 → 16.27 | Mid, 400 ms, 1 s, foreground, score |
| e05 | 11.15 → 14.15 | Mid, 1 s, foreground, score |
| e06 | 1.81 → 3.3 | 1 s, continuity |
| e07 | 5.5 → 7.44 | 400 ms, 1 s, continuity, score |
| e08 | 6.4 → 7.9 | 1 s, continuity, quiet, score |
| e08 | 0.38 → 2.78 | 1 s, continuity, score |

No deep finalist reached rating in e02, e09 or e10. The e02 dry low
arrival at 5.041 s already passed the stereo and mono exposure checks.
The 6.271 s base plan retains it. Moving it to the midpoint without
cutting B would require about 10.08 s, above the 6.5 s first-pass
unmetered budget. This observation alone does not justify a new cut.
In e05 the 11.71 s bass cue changes the band exchange inside the overlap.
It does not set the playback start.

### Two controlled timing comparisons

Offer the absolute trim alongside the incumbent when a relative cut
removed a front with a reply. First keep A and its duration fixed.
Separately, try the existing unmetered midpoint geometry for the first
verified missing front. Use twice its distance from the absolute start
on the 10 ms grid, within 2–6.5 s and both duration budgets. Keep the end
of A, B speed, knot table, processing and gain recovery. The shorter
case changes the real-time duration of the same normalized envelope.
Exclude protected, matched, retimed, vocal, reference and loop plans.
The e05 fixed comparison is a negative control because the early mark is
unconfirmed and moving B breaks the existing bass relay alignment.

In an isolated test copy, submit the unchanged processing to the final
cue rating. Capture both outputs even for rejected proposals. Compare the
physical attacks with 40 and 100 ms windows, shifted ±10 ms. Include
stereo, mono, each channel, phase, 130–200 Hz, the previous 100 ms
masker and following 10 ms cells. Compare actual PCM and common excerpts
with one downward level adjustment per version. Measure A and B exposure
on their own clocks. Preserve the existing checks on clipping, limiter
reduction, bass doubles, new 150 ms holes, new 300 ms competition and
changes in both directions at 400 ms and 1 s. None of these checks
establishes listener preference.

| Pair | Overlap s | Rated 400 ms step dB | Rated 1 s step dB | Longest low-energy run ms | Lost A / B band events |
| --- | ---: | ---: | ---: | ---: | ---: |
| e03 fixed | 10 | 3.21 → 7.89 | 2.29 → 5.55 | 190 → 710 | 5 / 2 |
| e03 midpoint | 3.70 | 3.21 → 13.06 | 2.29 → 11.72 | 190 → 1670 | 0 / 2 |
| e05 fixed | 8.847 | 5.25 → 21.19 | 1.97 → 12.69 | 130 → 2690 | 0 / 7 |
| e07 fixed | 12 | 7.65 → 11.73 | 3.81 → 9.34 | 190 → 400 | 1 / 0 |

At 1.848 s in e03, 100 ms of dry B measured −35.44 dB. The fixed version
delivered −53.25 dB against −25.76 dB of A. The midpoint delivered
−37.56 dB against −30.46 dB of A, and the sum was −29.64 dB. Only the
second attack at 2.590 s passed the full restoration check. Neither
version recovered both attacks. A cut has no dB baseline.

In e07 the two early events reached only −67.07 and −58.05 dB in their
bands against −35.48 and −22.87 dB from A. At the later low hit, 7.45 s
into B, the level-matched 100 ms sum rose **24.03 dB**. The late change
is substantial but comes with a longer dip and an additional loss on A.
The earlier timing options therefore remain offline. The missing
evidence is an entrance that preserves a supported phrase while keeping
the late arrival, the end of A and the safety checks intact. The relevant
events already fit in the decoded head. No longer map or source separation
is justified by these blockers alone.

## Playlist marks and protected boundaries

Repeat the ten decisions with a separate 24 s, 8 kHz mono library
measurement of B. Stereo verification and live fallback were logged
on the same original clock. Eight complete results were identical.
The mark changed e02 from 0 to 400 ms and e08 from 380 to 450 ms.
Neither introduced a missing supported attack. Their first upper-band
or middle-band attacks remained weak in isolation and under A. In e02
the 100 ms incoming band fell from −51.71 to −62.45 dB. The low arrival
at 5.041 s remained exposed. The difference in the incoming part alone
does not measure the change perceived in the mixture.

A generated one-second steady 1 kHz prefix with peak 424 followed by
peak 8485 provides a caution. At the same one-second library mark, a
steady tone, a phase-opposed tone, a left-only tone and the existing
low-level padding control all lost 960 ms. Without the mark they kept
their prefixes. Digital zeros retained the usual 40 ms reserve either
way. Protected playback kept every frame. The existing Windows test uses
a low-level tone to represent padding. A constant RMS contour alone cannot
identify intent. Changing a global threshold on this example could also
break intentional gapless playback. A real, independently verified
musical omission caused by a mark is needed to revisit this case.

The positive control used regular generated 500 ms pulses with a level
change at 26 s. The integrated worker chose B at 24 s with two seconds
of approach, a four-second matched overlap and no additional end cut.
With deep entry disabled or both edges protected, B started at zero.
This demonstrates a legal later choice. No detector identified a
confident lead in the ten longer indexes. The vocal check here covers
existing lead protection, centre-band competition and foreground changes.
It cannot distinguish a singer from a similarly placed instrument.

## Execution and independent replay

1. Preserve the unmodified test binary at `6401736`. Use the ignored
   `render_local_pair` test with `LUMA_PAIR_DEEP=1` and
   `LUMA_PAIR_AUDITION=base,anchor_interval`. Verify the original queue
   choice with `verified_cached_pair_matches_callback_pcm` on 512-frame
   blocks. The comparison uses the actual selected output.
2. In an isolated test build, record each input slice's offset from the
   original B buffer, both trim proposals and their reason, the original
   landmark grid, offers and rating terms. Require identical clock fields,
   knots, float parts and mixed PCM before comparing an intervention.
   Scope the trace to the test thread. No instrumentation runs in the app.
3. Reopen the cached plan via `for_click` and reuse it two seconds before
   the join after a simulated seek. Compare both real software callbacks
   in blocks of 127, 480, 1,024, 256 and 2,048 frames against the capture.
   Check the consumed B bytes, the full overlap, gain recovery and the
   remaining unmodified audio. All ten matched, with 3,549,150 overlap
   frames and 17,087,427 checked stereo frames per device per pass.
4. Send `mix_preview` and `play_transition` to the Axum `/api/cmd` router
   with temporary profiles and local WAV fixtures for e03 and e07. Use
   silence outside the authorized edges and round fixture lengths to
   seconds. Stop the loopback file service after filling the cache.
   Preview and click produced identical graphs. The active compact report
   retained the same envelope and deliberately omitted the waveform.
   The playlist advanced exactly once. Both B heads matched exactly.
   For e07 the cached decoder returned 2,028,587 A frames after seeking,
   13 fewer than the nominal 46 s. Its entire common suffix matched.
   Correcting the A origin by those 13 frames (0.295 ms) reconciled the
   join. B still began at frame 242550. Both e03 source windows matched
   directly. No real device, browser, stream, payment or packaged build
   was used in this comparison.

The separate delayed-transfer regression uses a real generated repeated
pickup selected at frame 218736 (4.96 s), without an indexed cue.
The original consumed all 218736 even when the five-second overlap lost
two seconds. A separate forced timed sweep lost its first 2646 frames
after dropping the musical processing. Both regression tests failed on
the original. After the guard change, a delay through frame 1764 keeps
the selected entrance. At frame 1765 and after a two-second stall the
head is preserved for the existing fallback. The punctual PCM and float
parts were byte-identical across builds.

### Cost and receipts

Under a single guarded offline worker and a 5% job cap, the unoptimized
original queue measurements totaled 52.79 s for e01–05 and 35.17 s for
e06–10. Summing the separately timed instrumented indexes gives 1.05 s
and 0.95 s. Instrumented worker totals were 55.08 s and 34.76 s.
The diagnostic API runs with decoder tracing took 19.29 s and 10.40 s
to prepare e03 and e07. The warmed commands returned in 2.12 and
2.54 ms. These are isolated test costs. No release queue deadline,
time to audible output or five-pair throughput target was established.
Runs were sequential in groups of one to three.

Private receipts are under `target/lab/entry/`. The initial protocol
begins `515006d65e71cb6d`, the timing definitions `ce3027a597275014`,
the development decision `631b97f73ca9fbe8`, the ten-pair ledger
`26fa1c3c7e78113a`, the API check `34245847ead2b350` and the delayed
control `45a20a6f3f3f4ef9`. Each pair keeps `release/verified.json`,
`trace1/receipt.json`, `trace1/original.json` and the marked run.
Where applicable `clock1/candidates/audit.json` contains the complete
source-clock comparisons. The PCM and personal identifiers stay local.
