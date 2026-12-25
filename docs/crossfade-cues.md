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
LUMA_BASS_RELAY with values instruments_first, bass_first, mirrored,
mirrored_early, mirrored_sharp, mirrored_balanced, adaptive_relay,
hybrid_bass, hybrid_mirror or adaptive_hybrid.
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


### Early and sharper offline relay trials

The early mirror preserves the original 30% instrumental shoulders but
completes the complementary bass transfer ahead of the selected cue:
a quarter beat, bounded to 70-160 ms, or 100 ms without confirmed rhythm.
The bass transfer itself is 60% of a beat, bounded to 140-360 ms, or 270 ms
without confirmed rhythm. The earlier audition sampled five unconfirmed
pairs; listening feedback preferred the current automatic plan on three
(one uncertain) and the early mirror on two. The user also noted a poor
cue on one pair. This motivates an adaptive comparison rather than a
mandatory EQ shape.

The sharp variant uses short, continuous piecewise-linear instrumental
shoulders with a 30% pickup and tail around the main transfer (220-400 ms
on a verified beat, 320 ms otherwise). The balanced variant keeps 55%
of the incumbent main-fader envelope, retaining the same time and band
controls. The experimental adaptive audition compares these two variants
and the early mirror against the incumbent stereo render, measuring
listening-band level steps, foreground movement, masking, bass overlap,
bass dip and peak. It retains the incumbent if no alternative passes the
guards and improves the score. It uses no artist or track-identity rules.

A new five-pair audition used one previously measured but unauditioned
rhythm-confirmed pair and four seeded new pairs. Two had confirmed rhythm.
All 25 output renders retain their source clocks, overlap length and dry
suffix. In all five cases the adaptive trial retained the incumbent:
there is no demonstrated general improvement yet. The sharp and balanced
variants can produce severe short-term level holes on weak or misaligned
sections (up to 32.65 dB adjacent 400 ms RMS difference in the fourth
example), so forcing them is unsuitable. Preserve these as listening
experiments only; no live strategy, portable or user-facing mode has
changed. The next comparison needs to account for actual musical
landmarks as well as the curve shape.


### Incumbent-preserving hybrid

Listening on the next five pairs again favored A, sometimes tied with a
mirror variant. Rather than force a new master envelope, retain A's
main faders, filter sweeps, bass splitter and source clocks. Hybrid I
blends 70% of the early complementary bass exchange into A's bass cuts.
Unmetered pairs inherit A's measured pivot rather than inventing a beat.
Hybrid J adds up to 30% of the mirrored mid/high attenuation locally
around the handoff; outside that window the existing controls are
unchanged. K auditions these two with the same guarded stereo comparison
and retains A unless the candidate improves the score.

Seven pairs were checked: the five last listened to, plus two previous
pairs on which the listener preferred the early mirror. I reduced the
400 ms maximum full-band RMS step versus forced E on all seven; its
worst step was 8.28 dB versus E's 15.99 dB. K selected I on one pair and
A on the other six. This supports retaining the incumbent faders, not
unconditionally preferring the hybrid. All 21 additional callback renders
passed the dry suffix assertion; A's fader and sweep envelope samples
are identical for I and J, with the same source clocks and overlap.
The two original recording files no longer existed at their supplied
paths during this run; the earlier recorded visual analysis was reused.
No live or portable change was made.
