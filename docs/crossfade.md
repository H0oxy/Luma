# Automatic track transitions

## Smooth switching

Luma has separate controls for automatic transitions and manual navigation.

| Setting | Default | Behavior |
| --- | --- | --- |
| `switch_fade_ms` | 5000 ms | Ordinary automatic fade, 100–5000 ms. Zero disables it. |
| `switch_fade_manual` | On | Fade on Next, chat skip and explicit selection when audio is available. |
| `switch_fade_manual_ms` | 1500 ms | Duration of a manual fade, 100–3000 ms. |
| `crossfade_gapless` | On | Allow verified edge trims. Turning this off preserves the source edges. |
| `crossfade_seconds` | See player settings | Zero turns Smart off. A positive value enables automatic timing. |

A manual selection keeps the current song playing until the chosen decoder
is ready. The available outgoing audio and incoming duration limit the
overlap. If a second selection interrupts a mix, the player retires the
older fade. It joins the latest track from the last mixed stereo sample
over about 5 ms, or from zero if the last output block ended in silence.
Turning off manual fading restores an immediate switch.

A priority request that interrupts a personal track follows a different
rule. It can carry up to 150 ms of the current mix into the new handoff.
This leaves the audio callback with one active mixer.

With Smart off, ordinary automatic transitions between personal tracks
start with a constant-power fade. The player can adjust for unequal
levels and trim sustained silence when the setting permits. For an
ordinary natural change involving a viewer request, the outgoing and
incoming ramps run in sequence. Both outputs receive the transition
before microphone ducking and individual volume controls.

## Smart crossfade

Smart chooses the timing and processing for each eligible pair. The
ordinary fade duration still controls the fallback. Changing it leaves
a confirmed Smart plan intact. A pending fallback release can be resized
or cancelled until it starts. An audible release runs to completion
without another fade on top.

The engine follows the actual queue, including playlists, Jam, manual
entries, Twitch rewards and donations. Queue priority and request
settlement remain independent of musical ranking.

- A resumed successor keeps its source position. A short or unknown-length
  paid request keeps its opening. The additional search for later musical
  entrances excludes Twitch orders and donations on either side.
- The outgoing paid request must meet the listening threshold before
  takeover. The budget includes any skipped ending and the source time
  consumed by tempo adjustment. Moving the seek cursor adds no credit.
  A short request can finish normally under the [coverage rules](bugs-playback-recovery.md).
- If Smart cannot fit the available audio, the player can use a bounded
  plain overlap or finish the track. A plan restricted by the paid
  listening budget cannot replace the general plan for a recording pair.

## Timing and levels

The planner analyzes decoded 44.1 kHz stereo audio off the device thread.
The normal Smart buffers allow about 29 seconds at the outgoing end and
21 seconds at the incoming start. A saved ending hint or a longer verified
plan can increase the outgoing reserve. The temporary ending scan uses
the current track and nearest successor. It reads a saved profile or up
to 48 seconds of an already cached file.

If the entire ordinary window is silent, a longer local stereo window
can reveal the actual ending. The player checks each channel from the
end in 10 ms blocks. With sufficient earlier material, it can move the
short plain fallback to the last signal, retaining 40 ms of decay.
This keeps the incoming start and fade duration. A return of sound in
either channel limits the cut. Explicit reference transitions, protected
edges and live gain adjustment bypass this correction.

An ordinary Smart overlap is capped at 12 seconds. A supported 32-beat
candidate can use up to 18 seconds. The source duration, decoded buffers
and request limits still apply. The selected timing determines the audio
used for [level matching](crossfade-levels.md), bass exchange and any
[additional midrange attenuation](crossfade-foreground.md). A linked
stereo peak guard acts on the combined signal.

## Automatic transitions on rhythmic material

Smart compares repeated attacks, accent patterns and changes in energy
around the candidate handoff. Half-time and double-time pulses can match
on alternating beats. The player checks the alignment of the rendered
audio before reporting synchronization. Weak evidence can still guide
fade length without changing the speed of either source.

See [musical timing](crossfade-dj.md) for beat and pitch checks,
[entry and exit points](crossfade-cues.md) for the cached search, and
[automatic processing](crossfade-auto.md) for lead entrances and effects.

## Seeking and queue changes

The engine validates the successor and transition settings again during
the final buffer drain. A changed queue, audio route, source or gain can
invalidate a pending transition. Playback can finish without waiting
for the [background worker](crossfade-preview.md#queue-lookahead).

A seek before a prepared join can reuse the original plan if the complete
outgoing span plus half a second of context remains. The engine checks
the incoming opening, overlap and gain recovery against the saved audio.
The original recording lengths determine the one-third overlap budget.
A seek past the join requires a new decision.

The player compares fingerprints of decoded sections first. With matching
local files and fixed gains, it can tolerate a small resampling difference
using stereo waveform checks and a common shift of at most 4 ms. A
retimed tail is regenerated from the actual audio when needed. A loop
requires the original outgoing fingerprint. Pausing preserves valid
plans and the playback position. A paused graph alone cannot authorize
a handoff.

## Verification

The Rust tests cover interrupted manual fades, output padding, short
requests, long silent endings, single-channel attacks, seek reuse and
late transfers. The [transition monitor](crossfade-preview.md) describes
graph and queue checks. See [Windows verification](development.md#verification)
for packaged playback tests.
