# A quiet opening before a low entrance

## What the recording can establish

The [morning preference](crossfade-morning-listening.md) for a07 gives
a reason to preserve a quiet phrase when the outgoing part makes room.
The same listener preferred Smart on a04. On b03 both choices already
kept the opening. The useful distinction is a lost phrase plus space
in A and a later arrival suppressed by the incumbent. A falling overall
level alone cannot identify it.

The integrated Smart plan stayed available throughout this test. Only
one new pair qualified for comparison. Its alternative restored several
attacks but also weakened one on the way out. The normal playback
decision is unchanged. The separate [late handoff](crossfade-placement-transfer.md#a-different-finding-on-t08)
is an execution issue. This experiment concerns a punctual transition.

## Frozen comparison

Ten new pairings use twenty different source hashes from previously
authorized development material. The outgoing sources are from R42,
R46 and R50. Incoming sources are from different cohorts, including
R69, R70, R73 and R83. Some openings have appeared with other partners.
Neither the voted pairs nor the listening reserve were reused.
Exclude the a02 surf-like tail by fingerprint. Select on dry material
before rendering. Lock four pilots and six further checks. Keep the
same rule after the pilot.

Use the actual integrated worker at `6401736` for the control. The local
correction at `5b9e22f` leaves punctual playback unchanged. The alternative
was instrumented only in a private test copy.

1. Require a cached, fixed-gain personal pair already eligible for deep
   entry. Preserve protected edges, verified timing, reference plans,
   explicit marks, tempo matching, vocal timing, rhythmic exits, loops
   and effects. Respect the existing cancellation and time checks.
2. Require at least 2 s between the absolute padding reserve and the
   chosen start. Check for activity in two separate seconds and a
   100–1,200 ms attack and reply in that span. Look for an existing
   sustained low landmark 4–18 s from the reserve. The first 2 s must
   be at least 3 dB quieter than the landing. The plan must skip the
   arrival or have an incoming low gain at most 0.5 there.
3. Check four seconds before the same exit from A. Require an active
   release without a rebound, steady pulse, strong returning bass hit
   or detected lead. Require at least 3 dB of overall room and 9 dB of
   low-band room relative to the landing in B. Check the ratio of
   bass to the rest of A or its decline. These are engineering screens.
4. Keep the exit of A, start B at the technical reserve and use the
   existing unmetered Smart processing. Try half the time to the
   arrival, capped by the original overlap and 5 s. Require at least
   2 s. Recalculate the ordinary processing for that geometry.
   Compare the rendered result against the existing musical cue
   safeguards for levels, continuity, peaks and competing leads.
5. Check the actual stereo callback, mono, prior masking, real band
   energy, 40 and 100 ms attacks and responses. Match common passages
   with a single downward gain per version. Include 400 ms and 1 s
   changes in both directions, the full gain recovery, the remaining
   opening and protected events in A. Require at least two exposed
   supported fronts and a restored landing without added losses.

## Results

| Pair | B starts at | Overlap | Reason for the result |
| --- | ---: | ---: | --- |
| q01 | 5.50 s | 7.169 s | Early alternative reached preflight, failed level checks |
| q02 | 0 s | 6.000 s | Opening intact |
| q03 | 0 s | 12.000 s | Opening intact with the existing bass handoff |
| q04 | 0 s | 3.500 s | Opening intact |
| q05 | 0 s | 5.000 s | Opening intact |
| q06 | 10.00 s | 8.285 s | No qualifying low arrival in the window |
| q07 | 0 s | 5.000 s | Opening intact, existing interval check expired |
| q08 | 1.81 s | 3.840 s | Technical padding only |
| q09 | 7.75 s | 8.847 s | A still occupies the low band |
| q10 | 0 s | 3.892 s | Opening intact, DJ relay retained |

The nine ineligible cases provide fallback checks. They say nothing
about preference for an earlier start. The six checks after the pilots
contained no additional applicable case. All ten selected plans match
the control in clocks, PCM, both processed parts and envelope knots.
The comparison covers 2,801,792 overlap frames and 16,975,854 frames
per output per pass, including the rest of B, on click and after a seek.

### Why q01 matters

In q01 the relative fade detector skipped 5.50 s. The absolute gate
allowed no cut. A 6.50 s library suggestion also failed the stereo
confirmation. Smart saw a low entrance at 7.44 s with the B low fader
closed. The independently marked hit is at 7.45 s. A ends 10.05 s
before raw EOF in both versions.

The 3.72 s alternative exposed nine distinct supported band fronts
previously missing, between 0.523 and 4.30 s of B. The first two at
0.12 and 0.32 s were still weak. The 100 ms low-band stereo sum at the
arrival went from −35.70 to −9.84 dBFS. After a 2.20 dB passage adjustment
the change was +23.67 dB. The longest low-energy run in the existing
detector fell from 5,670 to 90 ms. These are specific gains on an
unselected render.

The largest 400 ms rise across the whole passage occurred **3.44 s
after A ended**. The mix rose 12.47 dB there and B alone rose 12.38 dB.
Within the overlap at 2.40 s of B, the mix rose 7.25 dB while B rose
8.43 dB. The original source explains much of the movement. A separate
fall of 3.99 dB at 1.44 s exceeded the control's 3.09 dB fall.
A supported middle-band attack in A at frame 1463679 of the dry tail
also lost 1.54 dB in 100 ms and the sum lost 3.62 dB, even though its
margin against B improved. A better margin cannot settle this comparison.

Keep the accepted safeguards. A future alternative needs to respect the
last exposed attack of A and separate source dynamics from new drops
introduced during overlap. The current observation does not justify
changing an EQ curve, a tolerance or a song-specific rule.

## Cost and reproducibility

With one worker under a 5% CPU cap, the unoptimized control queue summed
to 43.67 s for q01–05 and 28.13 s for q06–10. The instrumented version
took 46.05 and 28.52 s. The one additional q01 comparison took 1.34 s.
On q07 the existing interval pass returned the original plan after
2.29 s. A time check between operations cannot interrupt a running
operation. These values include debug instrumentation and do not establish
release throughput, audible startup time or subjective preference.

Private receipts in `target/lab/entry/` begin `60f28f97992f958c` for
the rule, `6df1e6ad24ec9096` for the pilot, `6a754f2f5421b132` for
the ten comparisons, `a7cb7354ab82d655` for q01 and `837342963f077e02`
for the two source clocks at the measured changes. The test ran one
to three pairs at a time, sequentially. There is no new listening vote.
