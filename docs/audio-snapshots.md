# PCM snapshots and device latency

## Live planner

On 29 December 2026 the [live planner](../src/audio/crossfade.rs) was
measured with the 0.11.0 audio code. The comparison was prompted by
the way [Bloodify separates its device from its producer](https://github.com/awesamarth/bloodify/blob/033a371/sound/mac/speaker.c#L194-L244).
Luma retains its existing device route, two clocks, PCM queue and
normalization. A shared lock still protects the state of a single
playback generation.

The decoder has reached EOF before `plan_fade` runs. The device can
drain the front while the end stays fixed. A 67 s reserve can hold
11,818,800 bytes of 44.1 kHz stereo s16 PCM. Previously one lock
covered the allocation and the entire copy.

- Acquire the existing planner permit before allocating. Read the
  capacity needed, release the PCM lock, then allocate once.
- Under the lock, capture the same initial source position, length and
  normalization state. Copy at most 256 KiB from the two parts of the
  ring before yielding the planner thread with the lock released.
- Address each remaining part from the decoded end. Stop if the
  playback was parked, the end moved, the queue is misaligned or the
  device overtook uncopied data. The caller retains the usual fallback.
- The callback itself never yields to the planner. Prepared pair
  identity, fade selection, paid limits, both device clocks and Bridge
  acknowledgements are unchanged.

## Measurements

The private probe opened two zero-volume
WASAPI streams on the same default endpoint. It fed synthetic stereo
with live normalization and checked every output sample for silence.
The test exercised the real route, primary and mirror callbacks at
441 frames per block. It repeated the planner's copy operation in
isolation, with no overlapping build, device change or network source.
Each pass took 100 snapshots at approximately 101 ms intervals with
phase offsets. Three warm-up copies were excluded. The 67 s comparison
pooled two runs per version in original, revised, revised, original order.

Nearest-rank percentiles in milliseconds. “Chunk” is the longest
continuous copy section per snapshot. “Total” is the full device
callback including route, PCM and normalization waits.

| Reserve | Version | Callbacks | PCM wait p99.9 | Route wait p99.9 | Total p99 | Total p99.9 | Chunk p95 | Snapshot p95 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 4 s | Original | 2,018 | 0.0003 | 0.0009 | 0.1076 | 0.1219 | 0.1325 | 0.1390 |
| 4 s | Revised | 2,018 | 0.0003 | 0.0008 | 0.1082 | 0.1206 | 0.0544 | 0.1307 |
| 29 s | Original | 2,018 | 0.4218 | 0.4372 | 0.1085 | 0.5826 | 0.6358 | 0.6379 |
| 29 s | Revised | 2,018 | 0.0276 | 0.0488 | 0.1080 | 0.1364 | 0.0661 | 0.6868 |
| 67 s | Original | 4,038 | 1.1646 | 1.1771 | 0.3724 | 1.2829 | 1.3356 | 1.3377 |
| 67 s | Revised | 4,038 | 0.0316 | 0.0590 | 0.1101 | 0.1594 | 0.0716 | 1.3717 |

At 67 s the number of callback waits on PCM over 100 µs fell from
24 to zero. Waiting for the live gain never exceeded 0.5 µs in these
runs. No callback took longer than its block and no source underrun
was observed in either version. This measures extra deadline margin.
It does not establish a change in audible dropouts or track preference.

Allocating outside the lock alone left p99.9 PCM wait at 1.23 ms.
Releasing and immediately reacquiring between 64 KiB copies left
1.26 ms, and a fair handoff varied from 1.07 to 1.27 ms. Yielding
outside the lock reduced waiting at both 64 KiB and 256 KiB. The
larger chunk needed 45 opportunities to yield at full capacity and
had the lower snapshot cost. Total snapshot p95 rose by 0.034 ms at
67 s and 0.049 ms at 29 s compared with the original code.

These are constrained debug measurements with one logical CPU and
a 5% job cap. The high copy frequency is deliberate. A normal track
needs far fewer snapshots. The timing probe uses identical clocks and
instrumentation on both paths. It does not time the entire Smart DSP
search or simulate a second independent hardware clock.

The [regressions](../src/audio/crossfade/tests.rs) consume both outputs
between copies of a wrapped queue. They compare all bytes, the original
gain, decoded end and remaining queue, then force invalidation by park,
truncation, unexpected growth, partial frames and a faster drain.
