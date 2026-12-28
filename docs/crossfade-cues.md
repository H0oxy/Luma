# Choosing an entrance on cached recordings

## Source positions

The playback start of the incoming track and the musical accent used
for the handoff are separate positions. Starting before the accent can
keep the instrumental pickup audible. The graph reports the cue on the
recording's original timeline.

With fixed gains and enough local audio, the player can index up to
41 seconds of the incoming recording. The index belongs to the cached
file and gain. It keeps measurements in 10 ms steps, including the case
where no usable entrance was found. A different file or gain requires
a new index.

The search considers sustained changes in bass or energy, supported bar
starts and possible lead entrances. It checks local pulses around the
events. The first prominent hit may still be part of a build. A distinct
later event can compete against the current choice. The planner also
checks whether it can approach a cue from the original start.

## Protecting the opening

The [pair registration test](../src/engine/playback/endings/pairs/tests.rs)
checks both sides of the same playlist row when a viewer request or
donation takes its place. The track ID alone cannot authorize a cut.

The extra search is disabled for viewer orders and donations, resumed
entrances, protected source edges and explicit reference transitions.
On eligible personal tracks, a later start must be within both 30 seconds
and one sixth of the incoming duration. A candidate needs sufficient
material for the overlap and evidence that the earlier passage can be
skipped. A confirmed earlier lead limits the cut.

An additional check looks for sustained centre-band activity in a passage
that would newly be omitted. It compares two separate seconds of that
passage with the music at the proposed cue. Both rounds of the search
use the original entrance as their starting point, so small successive
cuts cannot reset the comparison. A rejected cut leaves the preceding
plan in place. An instrument can occupy the same frequencies as a voice,
and short or quiet words can escape detection.

## When the handoff is late

The device cursor can advance while the engine checks the next song.
An indexed cue, a verified interval or a local musical pickup that skips
part of B is valid only through 40 ms of delay. That limit comes from
the original samples available for the splice. It is not a hearing
threshold. On a later handoff, the player retains both buffers, finishes
A and rechecks the queue. A normal start of B can still remove verified
padding. See the [handoff regression](bugs-playback-recovery.md#a-missed-local-pickup-could-still-discard-the-introduction).

A relative level change can also suggest a cut without a cue. If a
timed mix degrades to a plain fade after the deadline, that cut must
fit the ordinary EOF permission. Otherwise the engine restores the
incoming recording. When gapless playback permits it, both this path
and a missed local pickup can remove independently verified padding
from an exact tail. The device cursor and listening credit exclude
the skipped frames. See the
[late entrance tests](crossfade-late-entrances.md).

## Shorter overlap with the original opening

The background worker can also check an unretimed transition that already
starts the next track at zero. This comparison requires at least 36 seconds
in the outgoing recording and 45 in the incoming recording. It excludes
synchronized, looped, effect and explicit cue plans.

The alternative keeps the incoming opening, shortens the overlap and
cannot skip more of the outgoing ending. The worker checks the proposed
position and positions 10 ms earlier and later. Each must preserve the
first supported attack and pass the stereo level and source contribution
checks. Missing evidence, a failed check or an expired comparison budget
keeps the existing Smart plan. A cancelled job cannot publish a replacement.

See [queue lookahead](crossfade-preview.md#queue-lookahead) for reuse
after a pause, queue edit or seek.
