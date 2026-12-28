# Smart mix transition monitor

## Auto and playback

Each Auto button opens the transition from its playlist row to the next.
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

The background worker follows the same three to five upcoming positions
as media prefetch. It can prepare up to five adjacent pairs. It skips
repeated recordings, alternate sources, resumed successors and protected
request edges. It waits for completed local files and any required fixed
gains before acquiring its decoder slot. Pair analysis starts no extra
downloads. Only one background pair can decode or render at a time.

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
