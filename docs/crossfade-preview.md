# Smart mix transition monitor

## Auto and playback

During regular album playback the panel follows the same compact
`active_transition` report as Now Playing. This works with the original
order or Smart mix. A matching incoming playlist, URL and row ID bind
the report to its real successor. A new play, a changed plan, seeking
or a priority request can invalidate the display. Pending and no-overlap
states use the same explanations as the main graph.

The previous panel waited for a 250 ms preview timer and could escalate
to an independent source lookup after a further 4.5 seconds on a visible
playing pair. The ready plan now triggers one read immediately. A passive
neighbor preview always asks for local data only. The panel fixtures test
an overdue audition, stale reports, pause, a repeated URL, a seek and the
absence of an automatic play command.

In a Smart mix each Auto button opens the transition from its playlist row to the next.
The last row wraps to the first. Viewing a graph leaves the current track,
queue and playlist position unchanged.

An explicit `play_transition` validates the player instance and adjacent
recordings, then pauses the current output. The engine opens both sources
and starts up to four seconds before the planned join. The click requests
one transition even if automatic mixing is off. The player uses its
normal devices, volume controls and queue. Playback continues into the
incoming song after the graph ends. Closing the panel leaves playback
running.

A newer selection cancels a pending click. A failed preparation leaves
the player paused. The playlist advances only when both sides are ready.

## Data flow

The playlist's `mix_preview` request checks for a prepared pair first.
If decoding is needed, the preview can read up to 48 seconds at the end
of the outgoing track and 41 seconds at the beginning of the incoming
track. It can retain one pair of open decoders for up to 60 seconds
with a local incoming file or 12 seconds with a network decoder.

The key includes the ordered rows, playback settings and effective
entrance and exit hints. For an original playlist recording, the larger
valid hint from the row and its stored profile wins. The profile must
match the recording key and pass the duration check. A new measurement
can invalidate a warm graph and click without editing either playlist
row. Lookup and rendering use the same hints. A verified shorter
[overlap](crossfade-cues.md#shorter-overlap-with-the-original-opening)
also carries a revision so an earlier preview cannot supersede it.

## Queue lookahead

The background worker follows the media prefetch window of up to five
positions. After a direct album selection it stops before the first
uncached YouTube playlist row beyond the next song. It never predicts a
join across an omitted row. It can prepare up to five adjacent pairs. It skips
repeated recordings, alternate sources, resumed successors and protected
request edges. It waits for completed local files and any required fixed
gains before acquiring its decoder slot. Pair analysis starts no extra
downloads. Only one background pair can decode or render at a time.

A failed preload used to leave the graph waiting for a file that would
never arrive. A terminal source failure now releases speculative readers
and reports `awaiting_live` with reason `source`. A new playback download
clears the failure before waking the queue. The planner schedules pairs
before optional silence scans. Loopback tests cover a single 403, a
transient failure, and a normalized graph delivered by a state event
while the playback position is still zero.

A cancelled calculation keeps its worker permit until it returns.
Its result cannot replace another job. Unchanged neighbors retain their
plans across queue edits. The engine also keeps up to three recently
removed ready pairs and the last confirmed pair for navigation. A pause
or an imminent priority request cancels pending work while retaining
eligible completed plans. Disabling Smart or gapless playback clears
the background set.

A result stores the plan, waveform and fingerprints of both decoded
sections. It releases the decoders and files. Before using a plan, the
player checks the actual audio and remaining duration. A changed file,
gain or cue can require a new decision. Playback never waits for a
pending background job.

## Now Playing

The open volume card requests a compact report when the current pair or
plan revision changes. A pending plan shows its status and titles. This
read-only view never starts a decoder. Switching Smart off clears the
plot. The settings view retains the last completed transition.

The progress bar distinguishes the incoming transition, the projected
outgoing range and skipped source material. An estimate can be replaced
by a prepared plan and then by the live result. During the overlap, the
panel follows the actual mixer position and keeps both titles until the
last mixed frame. Pause freezes that position. A seek ends the live
display and retains the historical entry mark for the same song.

The playlist waveform represents the aligned sources before gain and EQ.
The legend identifies the selected gain, bass and filter controls and
any separate midrange and high-band curves. If a late handoff changes
the represented window, the engine omits the outdated waveform.

## Start time after a late handoff

The live playlist graph could show the original start on A even
though the overlap had already become shorter. In one delayed replay
the panel would display 2:21 while playback crossed into B at 2:22.
The incoming clock was correct. The stale field was the outgoing
`join` copied from the prepared pair.

When an accepted transfer is late, advance that field by the exact
number of source frames already consumed at 44.1 kHz. Apply this only
when a start was present. A matched incoming part may also advance,
but that is a separate decision. Leave the saved preview, rejected
handoffs and all audio processing untouched.

In the transfer regression a single 441-frame block first reproduced
30.00 s instead of 30.01 s. The updated check covers punctual, late,
retimed and rejected transfers. A separate local replay exercised
`mix_preview`, `play_transition`, decoding, the playback drain and two
in-memory output routes with real stereo samples.

| Pair | Callback (frames) | Late (frames) | Reported join before / after (s) | First B frame on both versions |
| --- | ---: | ---: | ---: | ---: |
| B03 | 441 | 0 | 141.88995 / 141.88995 | 0 |
| B03 | 441 | 6,615 | 141.88995 / 142.03995 | 0 |
| L01 | 512 | 240 | 184.21011 / 184.21556 | 37,725 |

B03 used a deliberate 150 ms delay. On L01 the four-second pre-roll
ended partway through a normal 512-frame block. At six positions per
case the corrected join matched the prepared time plus the observed
delay. The decoded end used to reconstruct absolute time differed from
the nominal whole-second source length by up to five samples. The
prepared graphs, B positions, playlist steps and all 5,922,630 output
stereo frames matched across versions. The local receipt for
`Luma-Accent-Lab-20261229/cursor` starts with `bb0116d4b71c1b82`.
The two routes used no physical speakers. This is a reporting fix.

## Next while turning Mix off

With Auto going from C to A and a manual M queued, pressing Next twice
moves from A to M. Disabling Mix before M opened used to discard the
only evidence that A had been passed. The same clicks yielded M → A or
M → B depending on decoder speed, even with identical list orders.

Keep the passed occurrence in the pending selection. While Mix is active,
its exact prepared ID must still match. After restoring the source order,
check the playlist, URL and row ID at the actual cursor. The selection
retains no decoder or plan for the passed row. Advance only after a
successful start. A failed manual start leaves A available. Tests switch
Mix off between clicks, before and after the start, press Next a third
time and restore another occurrence of the same URL.

## Late metadata while the transition is open

The incoming row can gain its title, cover, duration or measurements
after the dock has selected a pair. Previously the same occurrence IDs
and outgoing button left the old labels visible. A passive lookup could
also see the row change on the server and leave a cancellation message.

The dock now refreshes both labels and the collapsed heading, retaining
the chart and device cursor. Replacing the outgoing row transfers its
pressed and listening state. For a passive read only, a changed row
during preparation or changed timing on a ready graph schedules one
debounced, local-only preview of the revised pair. An unrelated edit
leaves the read alone. No edit repeats an explicit play command.
The panel tests delay the response across a library refresh, check both
covers, and update the live join again after the labels change.

## Standby preview

If the next file copy fails but its normal playback decoder opens, the
nearest transition can use up to 21 seconds of its buffered opening and
the current verified local ending. This is a one-shot, display-only
estimate. It opens no new stream, publishes no cache file and cannot
select playback gain or authorize a cut. Playback can interrupt the read
and keeps all the decoded bytes. A new recording, queue occurrence,
gain or verified file invalidates the estimate. The live graph takes
precedence. If neither source can supply the needed window, the panel
continues to explain that timing has to wait for playback.

## Duration

The playlist header estimates one pass, excluding the wraparound pair,
interruptions and requests. It uses available durations, edge hints and
tempo estimates, then substitutes prepared plans. The calculation counts
skipped edges and the source time used in each overlap once. It does
not start analysis or downloads.

## Verification

The preview tests cover ordered rows, a changed profile, a new interval
revision and a superseded click. The offline queue fixtures check Next,
Previous, pause, file eviction and missing gains. The packaged graph
test checks the upcoming pair, a seek and an edit that invalidates the
old graph key. See [Windows verification](development.md#verification).

`album_panel_restores_source_order_during_a_ready_mix` serves the
packaged panel over loopback with a temporary library, muted outputs
and generated WAVs. The Node fixture clicks Mix, selects D in A D B C,
waits for the D to B graph, then switches Mix off while D plays.
It checks the same playback ID and position, the restored A B C D
rows, one graph read per ready key, and Next starting A with B next.
The earlier manual request remains deferred throughout. No transition
button is pressed. The test uses the real router and engine without
starting the desktop tray. It requires Node and FFmpeg and runs
separately from ordinary unit tests.
