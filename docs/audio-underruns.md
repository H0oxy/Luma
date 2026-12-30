# Local PCM underruns

## Symptom and scope

When a decoder cannot supply a full device block, the first absent frame
used to drop directly to zero. A nonzero sample on return created a
second step. These steps can occur even though position, playback credit
and the outgoing stream are correct.

The [local output](../src/audio/underrun.rs) now eases the last stereo
sample toward zero over up to 132 frames at 44.1 kHz. Return blends from
the last delivered value to the current source over the same interval.
A gap shorter than the ramp can therefore recover before reaching zero.
Samples after recovery keep their original values and timing.

- Shape only the primary hardware buffer after metering, transport,
  ducking, stream copy, Bridge writes and accounting. Never enqueue the
  generated tail or advance a clock for it. Muting clears held values.
- Ignore startup silence. The decoder marks its end before draining
  the queue. An announced ending and the intentional Pause release
  keep their ordinary final sample and padding. If a gap ends just as
  Pause starts, recover within the existing release. The 100 ms transport
  curve and the original source deadline stay in effect.
- Count a gap only once another source frame confirms it. At the end
  of a playback attempt, log the number of confirmed episodes and
  missing stereo frames outside the callback. A trailing shortage with
  no recovery is excluded. Decoder failure and truncation checks still
  handle incomplete tracks.

## Choosing the duration

On 29 December 2026 a private offline probe compared hard padding,
2 ms, 3 ms and 5 ms on identical stereo blocks, using the player’s
actual primary and mirror callbacks. Each duration saw 37 signals
and four gaps. Each of the 592 cases ran as complete blocks and
again with irregular splits across both boundaries.

The test used opposite constant samples of magnitude 24,000 in the
left channel and half that in the right channel with reversed polarity.
The selection rule was the shortest envelope keeping both largest
adjacent-sample changes at or below 480 units in the left channel.
The two values in each cell are the drop and return maxima.

| Missing frames | Hard | 2 ms | 3 ms | 5 ms |
| ---: | ---: | ---: | ---: | ---: |
| 44 | 24,000 / 24,000 | 409 / 614 | 241 / 475 | 104 / 311 |
| 221, 882 or 4,410 | 24,000 / 24,000 | 409 / 409 | 273 / 273 | 164 / 164 |

Sines at 110, 440 and 1,200 Hz covered twelve phases each. For the
3 ms envelope the median change in summed squared second differences
was −30.83 dB at 44 missing frames and −30.97 dB for longer gaps.
The smallest reduction across the 144 tone cases was 4.05 dB.
There was no overshoot. A longer ramp softened the returning signal
more. For the shortest gap, RMS deviation over the first 220 returning
samples was 8,470 units at 3 ms and 12,399 at 5 ms.

The integrated callback reproduced the recorded metrics for all 148
selected cases with both block shapes. [Output tests](../src/audio/underrun/tests.rs)
also cover a single missing frame, interruptions around the ramp
boundary, a split short release, mute, parking and a fresh successor.
The [Bridge regression](../src/bridge.rs) verifies actual source frame
counts and delayed acknowledgements in shared memory. The ordinary
pause is compared sample by sample after the short recovery.

The probe measures waveform discontinuities, without listener ratings.
It cannot recover missing material, prevent decoder stalls or establish
how often they occur in everyday playback.

## A change of playback during recovery

A new playback owns fresh input, stream clocks and gap counters. It used
to start its local crossfade at full mixer output even when the previous
callback ended partway through a gap or its return. A repeated manual skip
could do the opposite and jump straight to zero. The mixer knew about
padded source frames, but only the local device had the final ramped sample.

The [device route](../src/audio/devices.rs) now keeps one optional stereo
value during a local ramp. A primary block of silence while detached,
parked or waiting for the first write replaces it with zero. A mirror
callback cannot change it. On a fresh fade the first real block uses that
value for the usual 132-frame return after stream delivery and accounting.
Play retains its own attack. A new endpoint, a plain restart or a continuous
switch needs no previous sample. No new callback lock or timer is involved.

The permanent regression first reproduced a step from 8,889 to 12,000.
A review also caught an early version which armed the new ramp on an
empty block and could replay 8,887 on Play. The regression covers these
two cases, a full gap, partial recovery, a detached primary callback,
a delayed write and uninterrupted audio. It checks both channels and
credit before and after the first real mirror frame.

### Matched callbacks on December 29

Each implementation ran 1,035 cases both whole and split. The inputs were
three continuous stereo recordings and two fixed-level controls, one
reversing polarity only after a gap. The tests imposed shortages of 1, 44,
131, 132 and 441 frames, including a return interrupted after 12 or 22
frames and a complete 132-frame recovery. Each run used the actual
manual, priority and automatic transfer methods. Manual and priority
also replaced an ongoing mix. Automatic used a fixed overlap.

The step is the larger absolute channel change between the last old
frame and the first new frame, in signed 16-bit PCM units. The table
covers 35 direct interruptions per recording, counted once per split pair.

| Source | Median step before / after | Maximum step before / after | Maximum adjacent change in first 3 ms after |
| --- | ---: | ---: | ---: |
| F01 | 5,045 / 1 | 12,094 / 2 | 4,227 |
| F03 | 5,764 / 1 | 8,357 / 1 | 2,703 |
| F06 | 927 / 0 | 3,015 / 1 | 376 |

The largest adjacent change includes movement in the recording itself.
Across the 105 cases its median fell from 3,569 to 2,106. Three F01
manual interruptions with 131, 132 or 441 frames missing had a larger
change by one unit, 1,832 to 1,833 at return index 127. The step at the
switch in those three cases was zero after the fix. For the constant
and reversed controls the largest switch step was 2 and 4 respectively,
below the predeclared limit of 240. After a detached or empty first block
the largest return step on the three recordings fell from 12,382 to 2.
Detached blocks themselves still emit silence, so this check covers
the return, excluding the earlier onset of that silence.

All 1,369,305 stereo frames at the mirror matched the baseline before
repeating the split runs. The previous output, clocks, credit, muted
output and local audio after frame 132 matched too. The full local
output matched for uninterrupted and fully recovered direct switches.

A second probe used one actual WASAPI stream per version. The device
buffer was always zero. The same callback rendered into separate memory
using the actual timestamps and block size. Each version ran three
recordings by three switch paths with zero, 44 or 441 frames missing.
All 54 first blocks of 441 stereo frames matched their offline results.
The largest join step in the 18 interrupted pairs fell from 5,932 to 1.
All nine gap-free pairs matched exactly. These are imposed shortages,
with no estimate of real-world frequency, acoustic output or preference.

Private receipts in `Luma-Accent-Lab-20261229/switch/grid` cover the
[route regression](../src/audio/devices.rs), both renderers, hashes and
measurements. The PCM receipt starts with `6b14ed1be281df00` and the
three exceptions with `3c0e73bd6d958ce4`.
