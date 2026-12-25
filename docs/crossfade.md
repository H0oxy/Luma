# Automatic track transitions

## Smooth switching

The playback settings expose independent controls for ordinary transitions
and smart crossfades. `switch_fade_ms` accepts 100–5000 ms, defaults to
5000 ms and uses zero for off. The switch_fade_manual setting defaults to true:
manual Next, chat skip and explicit selection can overlap already buffered
audio as soon as the chosen decoder is ready. Turning it off restores
the direct switch. The separate switch_fade_manual_ms setting accepts
100–3000 ms, defaults to 1500 ms, and is independent of ordinary or smart
automatic fading. The actual overlap remains bounded by available decoded audio.
Seeking and blocking retain their existing behavior.
During an existing overlap, the new handoff uses only up to 150 ms of
the existing mixed signal instead of stacking another mixer.
The crossfade_gapless setting defaults to true. Disable it to preserve the original
source edges; when a smart plan would cut them, use a plain overlap instead.

When smart crossfade is off, automatic personal-track transitions use
constant-power gains without tempo detection or bass processing. For
level differences above 3 dB, move the crossfade toward a gradual change
in dB. Trim sustained silence at the end and silent lead-ins of at least
750 ms, leaving 40 ms on each trimmed side. A long release can move
the join earlier. The decoded frames and
one third of each recording limit the overlap. A priority viewer request
can take over buffered personal audio as soon as the request is ready.
For a natural handoff involving a request, apply half
the duration to the outgoing volume and half to the incoming volume with
no early completion or discarded frames. The same ramps can smooth a
repeat, resume or other non-overlapping handoff. Both outputs receive
the same envelope before ducking and individual volume controls.

The player checks the current track and the nearest next queue slot
for numeric ending hints from the shared profile index or up to 48 seconds
of the completed cache file at 8 kHz mono. Smart preparation follows the
existing 3-5-track media lookahead with up to five ordered stereo plans,
one worker at a time; it retains a small verified recent-pair history.
No extra media download is triggered for either check. Drop temporary
estimates and cancel pending work on removal or pause; preserve valid
ready pairs.
Never request media for this check. A saved playlist outro or a quiet
ending in the cache can extend the stereo buffer to 67 seconds. Both
modes confirm the cut on stereo PCM. A second below both −46 dBFS and
3% of a sustained reference qualifies as noise. Keep 160 ms of decay.
See [how stereo marks and late starts are handled](crossfade-auto.md#playlist-marks).

## Smart crossfade

The panel provides one switch. For compatibility with existing profiles
and the playlist shortcut, zero in `crossfade_seconds` disables the
feature and any valid positive value enables automatic planning.
Saved `crossfade_curve`, `crossfade_bass` and `crossfade_beat` values
do not override the decision for a pair of tracks. The ordinary
duration slider controls the simple automatic transition and fallback
release/attack, not the Smart blend or the manual duration. Smart gets
priority whenever a candidate is available: the fallback release arms on
an explicit preparation failure or when only 0.4 seconds remain without
a viable plan. A prepared overlap clears an unstarted fallback release;
after a release is audible, the natural blend is rejected instead of
layering both curves. A fallback
release cannot start during another blend or its recovery.

The main progress bar shades the actual incoming transition violet and
the planned outgoing source range peach, including any skipped source edges.
It displays an upper bound on the overlap from the start, then reads the
existing nearest-pair plan when cached audio and fixed gains are ready.
The estimate is dimmer; the actual device-cursor plan supersedes it.
The dimmer part of a confirmed zone and its negative time label represent
the skipped edge, not the overlap. The incoming range describes the
original handoff for that playback occurrence, surviving seek and pause
without applying the sound effect again. A new queue head invalidates the
outgoing projection. Snapshot reads allocate no media decoders, do not
request a preview, and do not schedule analysis. A completed plan survives
pause if still valid; no new preparation starts while paused. If a live
normalizer or an uncached decoder prevents exact PCM reuse, pause freezes
only the compact displayed report and absolute range, labeled as a paused
plan rather than a new confirmed mix. Resume keeps that preliminary graph
until a freshly verified plan supersedes it. A changed successor, settings,
source or seek invalidates the snapshot; it never becomes a playback plan.
The compact player keeps the zones on its existing scrubber.

Smart crossfade
applies to natural changes across personal, Jam, playlist, Twitch points,
donation and other request queues in either direction. A resumed track
uses its original resume position without trimming the incoming cue.
The stream device must be available for a requested track. An outgoing paid
request must already have the required 30 seconds actually heard before
it can overlap; otherwise finish it normally and reuse the next decoder.
Paid requests near the minimum audible-time threshold or with unknown duration keep their full opening to preserve
the existing refund rule. Smart handoffs never change queue priority.
An immediate request or manual choice reuses available PCM without waiting
for a natural ending; the fast smart path samples a small bounded set of
stereo frames per source to adapt gain when both normalizations are fixed.
If the data is unavailable, the constant-power fade remains the fallback.

The player prepares transitions after FFmpeg reaches a verified end.
It normally reserves 29 seconds of outgoing PCM and requests up to
21 seconds of incoming PCM for Smart mode. The normal five-second
transition reserves 16 seconds on the outgoing side. Late duration
confirmation from metadata or a verified cache file can enable a mix
while the output drains. An unverified EOF still follows recovery rules.
Both modes can use a [partial window](crossfade-auto.md#successor-with-no-known-duration)
when the next decoder stalls for 150 ms after the first six seconds.
If only silence remains when the standby opens, fade it in immediately.
A fallback ramp protects against stalls. Once audible it finishes
without a jump back to full volume. A new selection, changed audio
route, rule rejection or queue edit can invalidate a pending transition.
If the next eligible song changes or arrives late, the engine discards
the stale preparation and plans again while enough audio remains.
It rechecks the head before committing. A setting changed after
analysis started can defer the new behavior to the following transition.

## Timing and levels

The buffered audio, a third of each track's remaining length and a
12-second ordinary ceiling bound the overlap. A verified 32-beat musical
candidate may use up to 18 seconds of already available PCM. Analysis runs off the audio thread
on decoded stereo PCM at 44.1 kHz.

- Use 10 ms RMS blocks. Trim sustained near-silence of at least 150 ms
  with a 40 ms safety margin. Short low-level edges around a rhythmic
  section keep 80 ms before an attack and 160 ms after an ending.
- For longer fades compare 250 ms windows with a reference supported by
  at least two seconds of the same recording. Look inward from the edge.
  Require a weak outer 750 ms and at least 2.25 seconds below 64% of
  the reference. Keep 1.75 seconds of a swell or 1.25 seconds of a
  release around this threshold. A steep drop into noise keeps half a
  second. This works even without a beat and leaves an internal breakdown
  alone if a loud section follows. Compare the outer and inner thirds
  of a sustained quiet passage before treating it as a long fade. Preserve
  steady passages at either end. Check a proposed cut for a stable pulse
  independently of the louder body. Phrase matching can still choose a
  musical cue. The incoming clock includes the skipped intro. The panel
  reports both cuts. Audio files stay intact.
- Estimate tempo from total energy, bass and adjacent-sample differences.
  Check periodic attacks and reinforce a grid with repeated accents
  over multiple beats. Protect quiet rhythmic passages independently
  from the louder body. A weak grid can suggest an overlap length
  without authorizing time stretching. [Smart mix](harmonic.md#measurements)
  also uses this detector on its 8 kHz mono samples. It shares the tempo
  limits and phrase classification to rank pairs. Playback chooses the
  actual cuts, timing and filters from the available stereo buffers.
  For similar tempos compare patterns of
  strong and weak beats up to three beats apart and align a beat near
  the middle. Half and double tempos can align on alternating beats.
  Require at least three corresponding attacks spanning a third of the
  actual overlap. A lone coincidence cannot justify a rhythmic match.
- In the absence of a match, five seconds is the starting duration.
  A sustained release or a rising entrance can extend it to nine.
  When the projected mix has a dip or jump of 2.5 dB or more, try
  longer overlaps in half-second steps up to the same limit. Estimate
  power in one-second windows using the planned gain curve. Prefer
  smaller steps and shallower dips, with a penalty for added duration.
  Compare the first and final thirds of the selected overlap. Adjust
  the midpoint and let one source fill space left by the other's
  natural fade. Both modes can then apply [local level matching](crossfade-levels.md)
  to the actual overlap and return to unity after the handoff.
- For bass near 150 Hz, prefer a gap between incoming beats near the
  level-adjusted center. Limit conflicting bass patterns to a 650 ms
  handoff. A stereo-linked peak guard limits high peaks during the mix.

Each source retains its own normalization. The callback interpolates
precomputed gains and mixes before microphone ducking, headphone and
stream gains. Both outputs stay open. Old mirror frames keep their
place without advancing the new song. Pause saves the outgoing PCM,
filter state and gain progress, including single-track ramps. Nested
interruptions preserve each song's live normalization. Seek and skip
discard the overlap.
The private transition report contains downsampled levels, titles,
timing, curve and confident estimates. The transition report is in memory only.

## Automatic transitions on rhythmic material

To choose a handoff, Auto compares
short sections around candidate beats. Compress peaks before measuring
sustained level and upper-band changes so one loud kick cannot decide the
transition. Compare accents separately. A gap of exactly one missing beat
between hits or a release just after the last kick can mark a change.

Prefer eight beats for a short break and sixteen for a long build or
steady, fast material requiring tempo correction. An uncorrected drift
above 2.5% falls back to smooth blending. This prevents a drifting
half-time pair from forcing a late two-second change.

When the natural edges lack a clear handoff and both grids are steady,
try pairs of interior beats. Compare sustained levels, changes in bass
and brightness, and shared accents around each candidate. Consider
8, 16 and 32 pulses so a double-time estimate can still cover four
bars. A longer build needs a continuing low end and fading brightness.
Look for a rising section before skipping an audible introduction.
Reject exits followed by returning loud material. Limit additional
cuts to six seconds at the start and eight seconds at the end, within
the same PCM buffers. Neither filenames nor catalogue metadata enter
this decision.

- If the ending loses energy or brightness, bring up the next track
  through the first half. Close a low-pass filter on the old track after
  the swap and taper the outgoing gain across the remaining interval.
- A dying, relatively quiet ending and an already active entrance favor
  high-pass filters. A soft intro that grows as the old song recedes
  favors low-pass filters. Open the incoming filter before the exchange
  and close the outgoing filter afterward. A high-pass entrance opens
  over 60% of the first half. Other ramps use their whole half. Above a
  6 dB level difference, spread the louder source's change across the
  whole transition, including blends without a filter sweep.
- Transfer the bass in about a third of a beat ending on the incoming
  attack. With no detectable outgoing pulse, only a sustained release
  can use that grid for an aligned exchange. A quiet intro can instead
  suggest a [four-bar overlap](crossfade-levels.md#quiet-entrances) without a sync claim.
  The graph plots the applied gain, bass settings and filter strength.
  See [drum alignment before a coda](crossfade-drums.md) and [automatic processing](crossfade-auto.md).

Auto can also correct accumulating drift when both
grids have at least six regular attacks, the faster tempo is within 8%
of the slower one and enough hits remain in the overlap. The detector avoids stretching half-time guesses. Use stereo waveform similarity overlap-add on the buffered
outgoing ending only, preserving pitch and sharing splice points across
channels. Keep sharp attacks away from seams. Work runs once off the
audio thread. The incoming track, its playback clock and the original
recordings keep their natural timing. Uncertain timing falls back to the existing alignment or
smooth crossfade. Dense vocals, irregular rhythms and weak attacks can
still fool the detector.

## Musical candidate comparison

The existing Smart plan remains the reference while the background
planner compares a bounded set of other musical windows for the same
two recordings. See [bounded musical timing comparison](crossfade-dj.md).
This adds no switch, decoder, file download, or additional queued pair.
Ordinary automatic fade and the manual fade keep their existing controls.

## Review fixes

- Fixing both cues to the initial silence trims could miss an earlier
  change of arrangement. Use the selected source range for stretching,
  gain calculations, preview levels and playback position. Synthetic
  stereo pairs exercise both tempo directions and compare the first
  rendered frames with the exact source position. Other tests cover
  quiet active passages, irregular attacks and partial decoder buffers.
- Downsampling the whole incoming buffer after the device reached the
  handoff could consume the 40 ms alignment allowance. Prepare a separate
  capture before waiting and adopt it only on a successful plan. Manual
  Next and ordinary EOF keep an untouched standby capture.

- At 90 and 84 BPM the old 4% threshold ruled out synchronization.
  At 175 and 174 BPM a long equal-power mix could mask an active
  entrance. Synthetic stereo fixtures check a four-bar build, a two-bar
  high-pass exchange, a low-pass entrance and a release without a pulse.
  Check pitch, attacks, channel phase and a sustained note under the
  beats. A forced splice on the wrong phase could cancel the note just
  before a kick. Allow about 1 ms of phase search there.
- The outgoing buffer and rendered overlap can now have different lengths.
  Start against the source cursor. Keep 40 ms of the original PCM for
  a late callback, catch up the envelope before the bass exchange and
  drop a stale splice for a plain fade. Tests cover both tempo directions,
  pause, resume, the first and last samples and late handoffs.

- The device could consume another block after the alignment calculation.
  Recheck both buffers at handoff and advance the incoming cursor by the
  same amount for a matched pair up to 40 ms late. Larger delays drop the
  match flag. Tests cover a 573-frame delay, pause and resume, and distinct
  attacks 300 frames apart within the same 10 ms analysis block. A clear
  transient can refine the anchor to a sample frame. Isolated clicks and
  ambiguous attacks keep the block estimate.

- Loud material before a short transition shifted the bass crossover from
  60% to 43% despite identical audio at the join. Processing the full
  buffer also let a beat in the preceding verse shorten a beatless ending.
  Keep the longer tempo estimate, verify hits at the join, and compute
  gain from the selected blocks only. PCM tests change both surrounding
  passages and vary the outgoing buffer by a partial block.
- The playlist paired 75 and 150 BPM but playback shortened the transition
  to two seconds. Both now use the same tempo comparison. Tests check actual
  coincidences in both directions for 60/120, 75/150 and 100/200 BPM at
  5, 6 and 10 seconds. The hit threshold scales with mean support per beat
  to avoid losing the fast tempo on longer transitions.
- Refreshing the queue during preparation could open a second decoder for
  the same recording. The cache now skips starts owned by an opening or
  prepared decoder until playback or cancellation. Tests exercise both
  states and cancellation. A 6-second Windows loopback run showed no
  duplicate decoder across 332 process samples.
- Manual Next could open a sixth stream in a five-song burst. The mix
  owned the standby and discarded it when the outgoing recording was
  silent. Next now claims the same decoder, including any intro already
  buffered. If no mix is possible, an unchanged queue head can start
  normally at EOF. The burst test checked the audio fingerprint of each
  song across 20 streamed and 20 cached switches.
- A graph reconstructed from preferences could misrepresent the
  actual transition. Both smart and ordinary fades now supply the
  applied envelope. Test all six channels, shared scale and preserved
  history when toggling smart mode. Show no graph before the first mix.
- A five-second overlap between steady tones had only 2.76 seconds
  with both sources at or above 25% of their reference RMS. Slower
  endpoint easing consumed much of the blend. The new curve measured
  3.90 seconds. With an 18-second linear fade and an eight-second swell,
  anchoring to EOF left only 1.41 seconds above that threshold even
  with a 12-second smart fade. The PCM regression now requires at least
  3.70 seconds and checks the combined level every 10 ms.
- The volume and bass ramps shared a beat fraction, which could open an
  entrance in 165 ms at 174 BPM. Separate the envelopes. The fast
  two-bar fixture checks volume at 10% and 90% and the incoming bass
  after the exchange.
- Quiet intros and endings could lose entire bars to the fade detector.
  Tests keep all 9.60 and 6.56 seconds at 12–25% of the body amplitude
  with unrelated tempos, plus the first attack of a 4.80-second intro.
- Late additions and reorders could reduce the overlap to zero. The
  Windows test checks a three-second overlap on nine-second sources in
  both cases. The open settings graph follows the applied transition
  revision and ignores stale responses.
- Pause and priority requests could restore full volume during a release.
  Carry the envelope offset forward. During an overlap, render up to
  150 ms of the continuing mix for the priority fade. PCM tests compare
  consecutive samples across each handoff.

## Verification

The old five-second blend could start entirely inside a silent ending.
With a 24-second loopback WAV of initially unknown duration, 8.6 seconds
of silence and a 0.8-second silent intro, both modes started around
10.45 seconds and overlapped for 4.99 seconds. The PCM test also covers
a 34-second silent tail, opposite stereo phase and a late returning section.

Run `cargo test --locked crossfade` for the DSP, timing and queue tests.
On Windows with FFmpeg and two muted output streams, run
`cargo test --locked --jobs 1 --bin luma crossfade -- --ignored --nocapture --skip render_local_pair --test-threads=1`.
The fixture uses 440 Hz in the first track's left channel and 880 Hz
in the second track's right channel. It verifies the 160 ms intro skip,
a pause during overlap, the new clock and a complete second track.
Set `CP_PLAYER_CROSSFADE_SECONDS=12` for 36-second sources with
normalization. A steady beatless pair should get a five-second blend
even when an old profile saved a twelve-second maximum.

The ordinary variant checks that the same quiet intro stays intact and
the transition has no BPM report. Pure PCM tests cover a five-second
constant-power mix, priority handoff and every frame on both outputs for
a short request. Burst tests check that manual Next remains a direct cut when manual fading is disabled.

| Mode | Measured overlap | Time between adjacent device callbacks |
| --- | --- | --- |
| Ordinary (5 s) | 4.990 s | 9.40 ms |
| Auto (steady tones) | 4.987 s | 10.10 ms |

These are single loopback runs. Callback spacing measures scheduling.
The fixture does not measure acoustic latency or live OBS output.

An offline comparison against `e03be15` used 12 decoded stereo tracks,
all 132 ordered pairs of different tracks, 29-second tails and 21-second
heads. Render each planned overlap with the Rust mixer and include three
seconds on either side. Measure the largest absolute difference in dB
between successive one-second RMS windows, moving the pair of windows
in 100 ms steps. The median of these maxima fell from 3.77 to 3.58 dB.
21 pairs improved by more than 1 dB and 10 worsened by more than 1 dB.
The measurement includes natural musical changes and different source
positions. It cannot establish listener preference or vocal compatibility.
No recording or per-track timing table is part of the player.

## Stable timeline marks after seek

- **Symptom:** Seeking erased the incoming mark; the outgoing mark appeared
  only during the final buffer drain.
- **Cause:** Source-time display data depended on a cancellable device wait.
- **Fix:** Keep historical incoming data on the same entry, derive a passive
  outgoing estimate, reuse a completed pair if its source span and cache
  identity still match, then let the actual live plan take precedence.
- **Verification:** Focused seek and queue tests, an offline synthetic
  cached-pair test, a panel test and the existing muted smart-overlap test.

## Changes during the final buffer drain

- **Symptoms:** A changed automatic mode could wait for EOF, an unstarted
  release kept its former duration, and a queue edit could briefly show the
  previous successor's live marker before the drain task cancelled it.
- **Cause:** The drain retained the old transition settings across its
  retries, the release guard treated an armed contour as already audible,
  and the UI read a buffer marker without its candidate identity.
- **Fix:** Refresh only transition controls on retry (keep the decoder's
  route and normalization contract); cancel or resize a release until it
  actually starts; validate queue identity, cue, reference and settings
  before publishing a live marker. Never change an audible release.
- **Verification:** Independent regression tests reproduced each symptom
  before the fix. The muted natural Smart overlap and short paid order
  still pass.

Live planning also uses one engine-local permit shared across playback
generations. Cancelling an asynchronous waiter cannot stop an already running
blocking render, so the permit lives in that worker until completion. A
subsequent planner waits before copying PCM. Playback itself never waits
for this permit; it can finish normally or use its existing fallback.

## Current-pair graph in the player

The volume card switches to a graph of the current track and actual next
candidate, including viewer orders and explicit selections. The same
toggle stays visible in the narrow mobile layout; the graph replaces,
rather than duplicates, the sliders. The settings graph remains the last
completed transition, useful for comparing what was played.

Panel snapshots carry a small candidate/graph descriptor. Only the open
graph asks for its compact report when that descriptor changes. The report
is taken from an existing prepared pair or a confirmed live plan; it omits
the separate high-resolution playlist waveform. A pending pair shows its
titles and a waiting state, not invented waveforms. The read-only command
never invokes the interactive preview endpoint, opens a decoder, schedules
analysis or consumes the queue. A cancelled plan and an old response cannot
paint a different candidate; no graph is fetched when the card is closed.

### Pair availability and stable settings

The simple automatic fade is a fallback when Smart is enabled. Editing its
duration (including turning it off) no longer invalidates a confirmed Smart
plan. The final fallback deadline reads the current setting and can resize
only a release that has not become audible.

A verified cache file supplies the actual duration, even when catalogue
metadata differs, without probing or decoding again. Repeats, protected requests and tracks that
are too short for overlap now show an explicit no-overlap state instead of
a perpetual spinner. The descriptor uses a compact pair/revision token.

Pair preparation waits for the shared decoder slot outside its decode
timeout. If a file is replaced while waiting, it releases the slots and
waits for the new copy. A failed analysis is not repeated for identical
files and gains; replacement or a changed measured gain permits another
attempt. The one-worker budget remains enforced across cancellation.

The fade settings include a shortcut to the upcoming graph in the main
player. The mobile graph and settings switches have 44 px touch targets.

## Seeking across a prepared musical handoff

The full-recording one-third budget applies when choosing a new plan.
A seek before an already selected source-frame join may reuse that plan
even when the remaining segment is less than three times its audible
overlap. For example, a 5.3 s overlap plus a 14.9 s discarded outro fits
within a 25 s remaining segment of a 198 s recording.

Require the full planned tail plus the existing half-second fingerprint
margin, the original duration and incoming-scope limits, and unchanged
queue, cues, cache file identities, fixed gains and matching decoded sections.
Read enough of the standby to check the original intro, overlap and gain
recovery. If a seek crosses the join, or the real samples or live level
contract differ, the normal shorter-segment planner remains the fallback.
The paid-listening threshold is still rechecked before a transition.

A fixed-gain confirmed playback plan can replace its speculative cached
pair before seeking or pausing, using only the actual decoder input stamp. A single queue-local retained plan also covers a live
decoder whose files have not finished downloading. The actual decoded sections must still match during handoff. The active graph
uses the same plan revision across confirmed and preliminary states and
reuses its one compact report in the panel. No per-seek planner or
additional decoder is created.

The preview and the timeline marker use the same prepared exit range,
even while the live gain still makes the graph preliminary. When the
listener explicitly seeks before that join and a measured local gain is
now ready, the reopened decoder adopts that fixed gain. Pausing or
continuous playback does not change the live gain contract.

Hash each decoded section once. Independent local decoder starts can
produce small resampler differences, so the fixed-gain reopen path may
also check distributed stereo waveform anchors, but only when both
actual decoder files and gains match the saved input stamp: one common shift
of at most 4 ms, similar energy, and tight local and mean error bounds.
A retimed ending is regenerated from the actual decoded frames, never
played from an approximate witness. A mismatched recording, changed
level, or insufficient remaining material still requires a new plan.
The fallback smart gapless planner uses the original source duration for
its one-third budget, bounded by the available remaining PCM.

The active graph includes a color-coded legend for its actual curves,
plan status and overlap duration, and separate groups for blending,
highlights, adjustments and track edges. The groups wrap on mobile.

## Confirmed transition reports and paid limits

The timeline, upcoming graph and seek bounds prefer the same validated
local duration. A copy rejected as a partial recording cannot authorize
a prepared exit. At EOF, live planning uses the actual decoded length.
For a paid request, its remaining protected listening time bounds the
entire outgoing source window, including discarded silence and tempo
correction. Keep the final audible-time check before taking over the
track. A bounded plain overlap is available if musical analysis cannot
fit that window, and a restricted plan does not replace a general pair.

Every fallback records the curves it actually plays. If a substantial
late handoff changes the audio window, omit stale waveform bars rather
than suggest that they still line up with the live curves. An explicit
playlist preview of a verified live plan fills in missing waveform and
lead-in metadata from the existing plan without repeating its analysis.

A live planning guard cancels pending background work for the same
ordered pair and prevents it from restarting while the live future is
active. A blocking calculation that already began may finish, but its
stale result is discarded and playback never waits for it. Ready plans
and unrelated pairs are not cancelled.
