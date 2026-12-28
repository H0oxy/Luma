# Reducing competition in the outgoing midrange

Two lead parts can remain prominent at the same time even when the bass
change and total level are smooth. After selecting the timing and gain
curves, Smart measures the centre and total midrange of both processed
sources in 50 ms blocks. A strong centre can come from a voice or an
instrument.

The check requires a sustained outgoing part and enough incoming sound
to carry the handoff. The player compares two amounts of midrange
attenuation with a smaller reduction in the high band. If no filter sweep
is already active, it can also compare a high-pass exit. These changes
apply to the outgoing source only. The incoming controls, main faders,
source positions and overlap duration stay fixed.

The stereo mixer renders each proposal against the same reference.
The outgoing part must recede enough to justify the change. The comparison
also limits peaks, level steps, masking, bass overlap and dips. If no
proposal passes, the original processing stays in place.

Simple fades, overlaps shorter than two seconds, explicit lead entrances,
loops, reference plans, quiet-intro carries and existing effects bypass
this step. The [transition graph](crossfade-preview.md) describes the
selected controls. A fallback to a plain fade drops the extra EQ label.
