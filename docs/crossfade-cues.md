# Cue and filter trials

The two screen recordings supplied on 2026-12-26 show distinct volume,
bass EQ and filter controls. In 14 of 28 sampled panels the visible filter
was enabled together with beat matching; other panels use smooth level
curves or independent EQ. This is a sample of the recordings, not a
description of Spotify's internal algorithm or exact cutoff frequencies.

## Search and evaluation

The verified local cue index now admits early sustained landmarks from
one second onward. An unmetered entrance may compare a different overlap
length around a measured landmark while preserving the original entry
exactly. A verified rhythm lock is not replaced by an unmetered candidate.
The prior centred search still has four attempts and at most two rendered
candidates. A distinct integer-beat window can move the exchange between
32 and 68 percent of the overlap, after the incumbent searches. At most
one additional rendered whole-bar candidate is considered. Supported
matching bar phases rank above mismatched phases; unknown metre is neutral.

An outgoing alternative can remove at most one second (and no more than
two beats) of demonstrably weak runout at a supported bar boundary.
Check the full-band and low/high envelopes, recent pulse support, the
preceding body and a returning attack. A more pronounced improvement in
the actual rendered mix is required before shortening the source. The
sync check reads the selected outgoing frames rather than the old EOF.
Requests, protected leads, imported references, loops, stale prepares and
existing short-budget paths retain their existing restrictions. No new
decoder, setting, playlist scan or callback analysis is introduced.

After the existing spectral comparison, a verified rhythmic winner with
a regular sweep can compare one additional logarithmic cutoff movement.
The cutoff control progresses linearly and the wet filter engages rapidly;
the independently measured bass and main faders remain unchanged. Reject
worse peak, masking, collision, low-band dip or level steps with the
existing stereo trial. If accepted, the graph labels the purple control
as cutoff position, not wet strength or exact Hertz. Late plain fallback
clears that marker. Tone shading, special airy exits and protected leads
do not inherit this experimental curve.

## Offline band relay

The ignored local renderer accepts the test-only environment variable
LUMA_BASS_RELAY with values instruments_first, bass_first or mirrored.
The first opens the incoming mid/high bands ahead of a short complementary
bass exchange; the second introduces bass before opening those bands.
The mirrored test brings incoming mids/highs up to 30% of their native
control gain before a smooth 400-800 ms transfer centred at the bass
handoff. The outgoing mids/highs retain a matching 30% tail after the
transfer; neither band is boosted above unity. The exact bass exchange,
source clocks, overlap, headroom and gain recovery remain unchanged.
Forced auditions return to the exact dry incoming source, are not available
in live playback and do not establish listener preference.

## Verification and limits

The final comparison used four previously supplied pairs, eight
preselected random-library pairs and four cross-library pairs selected
by a seeded near-tempo sampling rule. All sixteen retained identical
rendered transition PCM (including one-second shoulders), source positions, and confirmed synchronization compared with
the original build on these inputs. The intermediate search missed a
previously confirmed lock; restoring the centred shortlist before the
additional candidates corrected it. The early-entry and safe-runout
synthetic tests verify that the wider search can offer real alternatives.
No audible improvement has yet been established across the real test set.

The forced relay audition used two matched and one unmatched pair.
Their source clocks and overlap lengths were identical across A/B/C;
maximum adjacent full-band RMS changes generally increased with the
forced treatments. These variants remain offline until listening and
further measured comparisons justify a live policy.
The mirrored addition preserved the same source clocks on the three
audition pairs. Its 400 ms / one-second maximum full-band RMS steps were
6.38/6.75, 2.88/2.84 and 4.83/3.88 dB versus the bass-first variant's
4.18/4.65, 4.26/4.15 and 5.32/4.08 dB. It improves that metric on two
examples and worsens it on the first; listener preference remains open.

Four near-tempo end-to-end offline renders took about 288-770 ms with
the revised build (326-799 ms before); the timings include process,
analysis, PCM render and disk I/O, not isolated planning latency.
