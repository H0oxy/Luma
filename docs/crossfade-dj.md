# Musical timing in Smart crossfade

Smart starts with a transition that fits the buffered audio. It can compare
other placements for the same two recordings without starting another
decoder. A different duration must still fit the source windows and the
limits on [trimming and request playback](crossfade.md#smart-crossfade).

## Rhythm and pitch

The planner estimates a local pulse on each side. Repeated differences
between strong and weak beats can establish the first beat of a bar.
An evenly accented pulse leaves the bar position unknown.

- With compatible pulses, the planner compares groups of 4, 8 and 16 beats.
  A 32-beat candidate requires evidence for both bar starts, enough decoded
  audio and a duration of at most 18 seconds.
- With incompatible pulses, a shorter handoff can place the bass change
  near an incoming attack. This option keeps both sources at their original
  speed. The graph reports synchronization only after checking the actual
  attacks in the processed audio.
- On sustained notes, the planner compares pitch-class energy in half-second
  blocks. Simultaneous semitones and tritones contribute to the conflict
  estimate. Weak tonal evidence leaves the comparison undecided.

When a small tempo adjustment is justified, the player stretches the outgoing
audio with WSOLA. Both stereo channels share the same splice positions. A
short attack in one channel can be obscured by a steady sound in the other.
The splice search checks the two channels separately and can shift both
reads together, preserving their separation and the following hop. It keeps
the original splice if moving would cross another attack, exceed the
available samples or worsen either channel's waveform match.

## Comparing the mix

The planner ranks possible timings before rendering a small number of
alternatives through the stereo mixer. It compares rhythmic alignment,
pitch conflict, the contribution of each source, peak levels and short
changes in loudness. A quieter sum can still mask the incoming phrase.
Weak or conflicting evidence keeps the existing transition.

After timing is settled, the player can compare a shorter bass exchange,
independent band gains and filter sweeps. It checks the resulting bass
overlap and dips against the existing mix. A separate [outgoing midrange
check](crossfade-foreground.md) can reduce competition near the handoff.

The [entry search](crossfade-cues.md) has additional restrictions for
cached recordings. All these decisions use the same Smart control.
