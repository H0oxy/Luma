# Local decoder standby measurements

## Decision on 29 December 2026

Retain the current policy of one prepared start per distinct resolved
recording in the configured lookahead. The smaller reserve cut steady
memory use. The final confirmation lost continuity and the fifth entry
responded more slowly. All limited-start code stayed in the experiment.

## Candidate tested

The prototype kept all three to five predicted files and their download
priorities. For verified local copies, it opened FFmpeg only for the
first two distinct playable entries. An earlier stream occupied a slot.
An unresolved entry did not. Remote starts beyond the first two slots
retained their delays and promotions. The playing track and a candidate
already claimed by a transition had their own decoders. Transfer and
analysis processes remained independent.

The prototype protected all predicted files at the cache byte limit.
Without that protection, a new transfer could evict a predicted file as
soon as its standby decoder stopped holding a reference. A test exhausted
the byte budget using permits, changed the prediction order and verified
that removing the prediction enables eviction again.

## Procedure

Compare the same debug build settings on Windows with FFmpeg 9.0.2.
Use one logical processor, a 5% job CPU cap and a 4 GiB commit limit.
Use private profiles, zero output levels, real device callbacks and
distinct synthetic stereo WAVs at 44.1 kHz from a loopback server.
Keep normalization and the manual fade off for the timing comparison.
After the first real callback, allow 875 ms of preparation and a 455 ms
hold. Send each new Next command 65 or 137 ms after observing the previous
live track. Match the first callback to the requested recording, check
the pre-volume frequency band and remaining order count, and count opens.

Use nearest-rank p95 from the command to the first callback with new PCM.
Also measure the interval between the last old and first new callbacks.
Count both an unattached device callback and a shortage of source samples
while attached. The predeclared rejection threshold was a repeatable
burst p95 penalty above one 10 ms block, a wrong recording, duplicate
stream, shorter file prediction window or missed planned transition.
Report direct selection of the fifth recording separately.

Private commit uses [PrivateUsage](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex)
for the player and its FFmpeg children at the end of the hold.
[Job CPU time](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-jobobject_basic_accounting_information)
includes exited workers. It has coarse granularity over short bursts.

## Why a global cap was rejected

First run two passes in opposite order on three-second tracks. Each cell
contains 60 Next commands over 12 bursts. The imminent transition had
already claimed one file, separate from the parked processes. A delayed
source needed 220 ms for the first streaming response and four seconds
for a background range response.

| Uniform start limit | FFmpeg MiB, copied | Next p95, copied | Next p95, delayed |
| --- | ---: | ---: | ---: |
| Five | 100.62 | 17.06 ms | 17.80 ms |
| Two | 60.23 | 17.22 ms | 137.55 ms |
| One | 40.05 | 17.05 ms | 131.04 ms |

Keep remote starts. Prefer two local starts to absorb a second click.
In the 16-second screening run with the final scheduling strategy,
one and two starts both passed 30 clicks without an empty callback.
Mean CPU time per burst was 151 and 117 ms respectively. The additional
ready file cost about 20 MiB in this fixture.

## Cancellation experiment

A local FFmpeg process can still be writing when the user skips a
long track. During one 30-switch trace, closing that process accounted
for a median 2.83 ms of the 3.00 ms the device spent detached.
Dispatching directly to a blocking worker still left a 3.51 ms p95
detachment and three empty callbacks on this constrained CPU.

The candidate queued the release on the runtime, then dispatched the child
and its file pin to a blocking worker. The handoff proceeded without waiting
for Windows to stop FFmpeg. The trace showed 0.47 and 0.59 ms p95
detachment and no empty callbacks in two sets of 30 switches.
The candidate preserved normal cleanup for completed processes, remote
sources and unused starts. A separate test kept a child waiting for input
and verified that cancellation closed stderr and released the file budget.

## Confirmation

Compare the unmodified standby code at `0f72a54` against the proposed
local limit with deferred cleanup. Add the same timing probes to both
test executables. Use 16-second tracks with the automatic handoff off
for the burst comparison. Start each round after all former routes have
expired and all former FFmpeg children have exited. Run six bursts of
five commands at each of the two cadences per build.

| Metric across 60 switches per build | Current | Two local starts |
| --- | ---: | ---: |
| Completed files before first switch | 5 | 5 |
| FFmpeg processes including current | 6 | 3 |
| Median FFmpeg private commit | 121.29 MiB | 60.71 MiB |
| Median player and FFmpeg private commit | 141.58 MiB | 81.25 MiB |
| Median job CPU time through preparation | 539.06 ms | 460.94 ms |
| Median job CPU time per burst | 46.88 ms | 125.00 ms |
| Median job CPU time over the full round | 593.75 ms | 601.56 ms |
| Next to PCM, p95 | 10.17 ms | 10.12 ms |
| Last old to first new callback, p95 | 10.96 ms | 12.49 ms |
| Switches with an unattached device block | 1 | 2 |
| Shortage while attached during the switches | 0 | 0 |
| Confirmed missing frames over entire rounds | 0 | 468 |

All commands played the expected recording with the expected queue size.
There were no duplicate stream opens. The 468 missing frames amount to
10.6 ms. The spans around every switch had zero source shortages, so
the incident was outside those spans. The traces do not establish its
cause. The runs also do not establish a reliable change in CPU while
idle. The latency threshold passed, but the memory saving did not come
with a clean continuity result.

Direct selection of a fifth cached song had a maximum response of 6.42 ms
in three control runs and 33.56 ms in three candidate runs. The previous
song continued while the selection opened. Earlier exploration also
measured a slower fifth selection with either smaller reserve.

Both builds delivered all five Smart overlaps, three at one second and
two at three seconds. All retained the 160 ms intro and produced no
missing frames. Actual overlaps were 0.986–0.996 s and 2.988–2.992 s
for the current build, 0.986–0.999 s and 2.995–2.999 s for the candidate.
These checks used synthetic signals and the Windows output clock. They
do not establish a listening preference or predict all network conditions.
