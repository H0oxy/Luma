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
LUMA_BASS_RELAY with values instruments_first or bass_first. The first
opens the incoming mid/high bands ahead of a short complementary bass
exchange; the second introduces bass before opening those bands. Both
preserve the chosen source clocks, overlap and gain recovery. They reserve
overlap headroom and return to the exact dry incoming source. Forced
auditions are not available in live playback and do not imply that either
ordering is preferable on every recording.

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

Four near-tempo end-to-end offline renders took about 288-770 ms with
the revised build (326-799 ms before); the timings include process,
analysis, PCM render and disk I/O, not isolated planning latency.
