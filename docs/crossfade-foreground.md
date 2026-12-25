# A softer outgoing foreground

The final transition can have a smooth level and a clean bass swap while
the old singer still competes with the next recording. The bass-only
processing does not remove that upper-midrange presence.

After choosing the complete timing, fader and bass arrangement, the
planner checks the rendered contributions from the two sources. It
measures centre and total midrange energy in 50 ms blocks, with local
smoothing. A strong centre is an indication of a foreground part, not
proof that it is a vocal. No artist, title, source-specific cue, stem
model or network analysis enters the decision.

- Require a sustained outgoing centre part and enough incoming music
  to carry the fade. Use a confirmed musical entrance if available,
  otherwise the beat or bass anchor. Do not duck a quiet opening.
- Compare a moderate and a deeper outgoing midrange cut, with a much
  smaller high-band cut; if no sweep is active, also compare a gentle
  high-pass exit with less midrange attenuation. Start near the musical
  handoff and move the controls smoothly over approximately 0.9 seconds,
  rather than following individual syllables. Keep the chosen faders,
  bass curves, source positions and duration.
- Reuse the existing band split and filter processor. Keep the outgoing
  and incoming band controls separate; the next recording is unaffected
  by this extra EQ. No delay or reverb is added to a competing lead.
- Compare actual stereo renders using fixed evidence from the original
  plan. A candidate must meaningfully reduce residual outgoing midrange
  without exceeding the limits on adjacent listening levels, peak, bass
  dip, overlap and audible transfer. Otherwise retain the original mix.
- Preserve explicit lead entrances, loops, imported reference plans,
  special quiet-intro carries and existing delayed effects. The EQ can
  also run on an edge-preserving smart transition: it never changes the
  source offsets, request credit or frame budget. Simple and short fades
  retain the existing behavior.

The extra work is one private render plus at most three candidate
renders of the already decoded overlap, after the final timing decision.
It does not run for every deep cue candidate, extend decoder lookahead,
spawn another worker, allocate in the audio callback or scan the
playlist. Prepared pairs retain the chosen plan and curves across seeks.
In an optimized local test, the extra pass took 59-77 ms on three
selected real pairs; an unchanged synthetic overlap took 11-13 ms.
These are preparation timings, not continuous playback CPU usage.
The graph reports the actual additional mid/high curves and a soft
foreground release label; a late plain fallback removes the label.

## Local comparison

Two user-supplied reference sections (approximately 01:47–01:51 and
00:56–01:03) showed the old source's midrange contribution decreasing
as the new one took over. Local waveform correlation supports that
observation, not an exact reconstruction of another player's DSP.
The reference uses faders, bass EQ and filters; no new echo was needed.

The two revised queue renders retained identical source clocks, overlap
length and fader/bass control curves compared with the previous build.
The outgoing-presence score (weighted seconds, lower is better) fell
from 0.273 to 0.133 and 0.097 to 0.025. The first accepted an exit
high-pass and a moderate mid cut; the second accepted mid-only processing.
The latter's measured mixed bass dip increased by 0.45 dB, within the
guard, while the other improved by 0.38 dB. The largest adjacent 400 ms
and 1 s listening-band changes changed from 2.84/2.05 to 2.69/2.04 dB
and remained 1.71/2.18 dB on the second pair.

Two other reference pairs had no sustained residual presence requiring
this processing and retained byte-identical rendered audio. Three
independent ordered pairs from two other local playlists were selected
before the final check. One reduced residual presence from 0.133 to
0.067; the other two retained their existing arrangements. The tests
also exercise quiet incoming music, a centred versus side-only part,
protected source edges, a known lead and exact dry playback after
handoff. These measurements do not establish listener preference or
identify isolated vocals. A centred instrument can receive the same EQ.
