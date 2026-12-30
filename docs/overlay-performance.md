# Personal overlay measurements

## What was measured

These are local Windows development checks on December 29, 2026.
The player, helper processes, WebView2 and any dock browser shared
one logical CPU and a hard 5% machine CPU budget. The machine had
75 Hz and 165 Hz displays. The frame callbacks often followed the
faster clock even when the overlay was placed on the other display.
The graphics process could consume nearly the whole CPU allowance.
Timings below are specific to this workload.

The baseline is the first animated implementation on the work branch.
Both versions share the same controller, stereo analyzer, reconnect
fixes, renderer and fixture. The comparison varies the repaint and
meter work. The original 0.11.0 release has no personal window.
The [OBS comparison](widget-lifecycle.md) uses that release as its
baseline.

Each run used a new profile, loopback source, local demo cover,
165 seconds of generated video and a 440 Hz tone. Both output volumes
were zero, the OBS viewer was off, and the Bridge was disabled. The
joint test opened the actual dock gallery in a separate headless browser.
It displayed all 21 tiles. No desktop recording or external music
service was used.

- CPU is the sum of process CPU time per second in percent of one
  logical CPU. Sum the WebView2 children separately from the player.
  The dock browser and FFmpeg are excluded from both numbers.
- Memory is mean private commit in MiB for the player and WebView2.
  The measurements use [PrivateUsage](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex).
  They exclude file cache, shared pages and device memory.
- GPU is the mean busiest GPU engine attributed to the same processes
  at each sample. Group Windows GPU Engine utilization by physical
  adapter and engine, then sum across the relevant process IDs within
  an engine. Read the [Windows performance counters](https://learn.microsoft.com/en-us/windows/win32/api/pdh/nf-pdh-pdhgetformattedcounterarrayw)
  about once a second. A missing counter gets no value.
- Frame rate counts [animation callbacks](https://developer.mozilla.org/en-US/docs/Web/API/Window/requestAnimationFrame)
  on the page. Count intervals over 50 ms separately. A callback is
  an opportunity to draw. Actual monitor presentation can differ.
  The first paint estimate is the second callback after the first
  valid state. Click readiness checks the window under a test point,
  without moving the user's pointer. Button latency starts on release.
- Count real spectrum evaluations and SSE deliveries separately.
  A request count excludes the sampler's control reads. SSE is a
  persistent connection. Zero new requests can coexist with active
  levels. Sample FFmpeg processes twice a second and record their
  launch sites, including short-lived probes.

## Which designs needed attention

The initial screen used software rendering in the diagnostic profile
to compare all 21 designs without the hardware driver dominating.
Each group of seven used a fresh player. Each design had five seconds
of playback after settling. Shards and Cassette were the costliest
on this test at approximately 80% and 74% of one CPU respectively.
This short screen selects cases for longer checks. The shipping
code does not set browser flags.

The cassette originally changed two inherited properties on every
animation callback. Each reel now rotates in a browser animation.
The clock adjusts the angular velocity for the remaining tape.
The full-radius period stays at five seconds. Changing layout moves
the same animations onto the new hubs. Pause, reduced motion and order
cards stop them. Leaving the theme releases them.

The desktop meter keeps processing every incoming sample. A movement
smaller than half a logical pixel can wait for the next paint.
Compare against the last painted wave so slow changes accumulate.
The moving phase of Pulse and the rotating Vinyl needle keep every
update. A steady-tone run wrote the Island meter 357 times in 8.3 s.
Two equal intervals with the threshold wrote it 199 and 178 times.
Fast movement can still update on every sample.

## Paired observations

The units for CPU and GPU are percentages as defined above. The
callback column shows opportunities per second and the number of gaps
over 50 ms for the whole interval. The last column compares the actual
audio clock advance with the wall clock in seconds. A slow audio clock
disqualifies a run from any claim about normal playback.

| Graphics and case | WebView CPU | Player CPU | Private MiB | GPU | FFT/s | Callbacks/s, gaps | Audio / wall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Hardware, gallery and Island before | 29.9 | 3.6 | 286.6 | 3.05 | 43.57 | 130.4, 25 | 23.23 / 30 |
| Hardware, gallery and Island after | 17.1 | 4.2 | 238.6 | 0.74 | 53.23 | 163.7, 3 | 29.13 / 30 |
| Hardware, Cassette after | 56.4 | 0.7 | 232.0 | 3.15 | 0 | 157.8, 0 | 29.63 / 30 |
| Software, Island before | 30.7 | 2.0 | 140.0 | 1.64 | 49.57 | 152.2, 7 | 27.77 / 30 |
| Software, Island after | 7.9 | 4.6 | 127.5 | 0.27 | 53.43 | 164.8, 0 | 30.00 / 30 |
| Software, Cassette before | 76.3 | 0.9 | 192.3 | 1.95 | 23.87 | 81.1, 4 | 14.17 / 30.71 |
| Software, Cassette after | 41.6 | 1.0 | 152.9 | 1.65 | 0 | 164.1, 1 | 29.39 / 30 |

With the gallery open, the overlay and dock received 56.07 and 55.33
level events per second in the updated run. The dock browser used 13.3%
of one logical CPU, down from 23.9%. After hiding the overlay, the dock
still received 58.22 events/s and the personal subscription received
zero. The worst gap in the joint run grew from 303 ms to 394 ms despite
the smaller count. The changes do not eliminate scheduling stalls.

In the updated software run, Island drew 887 of 1,765 samples in 30 s
with the steady tone. It made no fallback reads, compared with one
previously. Over 20 s of pause WebView2 used 0.1% of a CPU and the
player and browser used 126.8 MiB together. After closing, only the
player remained at 10.5 MiB. Both inactive periods had zero new widget
requests and zero FFT evaluations. The two playback children continued
while hidden. There were none on pause.

## Island on the normal graphics path

The continuous frame probe itself kept scheduling callbacks at up to
165 Hz. The hardware Island runs with this probe were inconsistent.
The initial and updated runs advanced only 17.94 s in 34.02 s and
10.64 s in 30.38 s, with 45 and 62 long gaps. A second pair removed
that callback loop on both sides. The native process sampler and
the start and click markers remained in place. The player used its
normal browser settings on the 75 Hz display at 95% opacity.

| Case | WebView CPU | Player CPU | Private MiB | GPU | FFT/s | Level events/s | Audio / wall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Paused before | 0.2 | 0.2 | 231.0 | 0.00 | 0 | 0 | 0 / 20 |
| Paused after | 0.2 | 0.0 | 232.5 | 0.00 | 0 | 0 | 0 / 20 |
| Locked before | 61.4 | 1.6 | 220.1 | 2.48 | 24.98 | 27.09 | 14.90 / 30.23 |
| Locked after | 14.9 | 5.3 | 219.6 | 0.74 | 52.83 | 57.60 | 29.40 / 30 |
| Hidden before | 0 | 0.0 | 10.8 | — | 0 | 0 | 20 / 20 |
| Hidden after | 0 | 0.2 | 11.2 | — | 0 | 0 | 20 / 20 |

Locked playback used the same two FFmpeg children in both runs. The
earlier overlay fell back to seven HTTP level reads. The updated run
needed none. Memory stayed roughly level in this comparison. The CPU
and clock improvements under contention are specific to this sample.

The first state reached the page after 825 and 771 ms respectively.
The first paint markers were 835 and 783 ms. The native window enabled
input after 827 and 773 ms. Windows hit testing at the middle of the
window succeeded later, at 3,194 and 2,084 ms. The latter is the
conservative readiness figure. The pause, resume and lock paint
markers followed button release by 26, 8 and 11 ms before and 20, 10
and 10 ms after. Hiding took 45 and 14 ms. Switching to Cassette
in the separate graphics test took 36 ms to the paint marker.
These are individual measurements, including scheduling delays under
the CPU cap. They are unsuitable as guarantees for an installed build.

## Shards under contention

The seven fragments use the same CSS keyframes, negative delays,
alternating direction and one shared shadow. With software rendering
the shadow was expensive even when the spectrum was off. In an
eight-second comparison in one process, unchanged motion used 78.5%
of a CPU. Stepping the easing function used 76.1% and removing the
shadow used 68.1%. Driving the same paused keyframes together at a
17 ms interval used 38.0% and kept the clock advancing for all eight
seconds. Reverting to native motion in the same process raised it
to 80.2%. The longer checks below isolate that timing change. Neither
side needed the meter. The hardware comparisons ran without continuous
frame probes, in opposite orders on the two monitors.

| Renderer, motion | WebView CPU | Player CPU | Private MiB | GPU | Audio / wall |
| --- | ---: | ---: | ---: | ---: | ---: |
| Software, original | 78.6 | 0.5 | 193.4 | 4.18 | 16.05 / 30.01 |
| Software, paced | 47.3 | 1.0 | 181.8 | 0.78 | 22.98 / 30 |
| 75 Hz, original | 78.7 | 0.2 | 290.8 | 1.91 | 4.43 / 30.25 |
| 75 Hz, paced | 77.4 | 0.3 | 255.7 | 1.30 | 14.38 / 30.46 |
| 165 Hz, original | 52.5 | 1.1 | 241.5 | 4.60 | 29.51 / 30 |
| 165 Hz, paced | 28.5 | 1.9 | 263.5 | 2.35 | 29.88 / 32.55 |

The paced version saved CPU on the main display but used an extra
22 MiB there. The entire capped job missed 3.08 s of process samples
near the end of that run. Switching back to Island took 135 ms instead
of 10 ms. On the other display the process with GPU counters alone
used 76.8% and 75.9% of a CPU respectively. An earlier unpaced run
there advanced 29.20 s in 30 s. The results are too variable to
attribute the pauses to one code path. In the software pair, callback
gaps over 50 ms fell from 49 to 9, but neither clock kept up.

The timer experiment was removed. The desktop uses the same CSS
animation as OBS. The retained optimization stops the unused spectrum
when music lighting is off. No test ran outside the guard. No driver
change, scheduling override or graphics flag is shipped.

## Limits found during testing

A WebView2 memory experiment used the installed
[memory target API](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_19)
only in an isolated measurement build. The runtime accepted Low on pause
and Normal on resume. During 20 s of visible pause, mean private commit
was 232.5 MiB with the default and 234.6 MiB with Low. Both consumed 0.2%
of one logical CPU and zero GPU, with no levels, polling or FFmpeg.
There was no measured reason to add the API to the product. Hiding the
overlay or using hide on pause closes the controller instead.

A diagnostic that combined repeated preview image exports with rapid
theme and size changes stalled in the graphics process. The isolated
test job was stopped. The control test and composition capture then
ran separately. The control test used the real window on two entries,
scale 130%, opacity 70%, lock, unlock, pause, automatic hiding, next,
previous, reset and rapid reopening. Both tests passed. Bitmap export
only exists in the measurement copy.

An alternative with seven independent moving shadow filters in Shards
consumed the entire CPU allowance and delayed the audio clock. It was
discarded. The design retains its original silhouette, moving pieces
and shared shadow.
