# When a quiet introduction disappears during a late handoff

The [punctual comparison](crossfade-quiet-openings.md) revealed a
different defect in the device handoff. Smart can start B beyond the
verified lead-in even without an explicit musical cue. If the device
cursor passed the splice deadline, the replacement blend lost the
timed processing but still spent the original cut. This also affected
pairs where a punctual overlap was ineligible for a new arrangement.

## Before and after

These five cases use the same local source edges, settings and queue.
The two start columns show the first position of B in seconds with the
handoff delayed by 1,765 frames. The last column is the technical part
of A omitted by the new natural ending. A dash denotes an active blend.

| Pair | Before | After | Actual handoff | A padding in seconds |
| --- | ---: | ---: | --- | ---: |
| q01 | 5.50 | 0.00 | Natural ending | 9.87 |
| q03 | 0.00 | 0.00 | Plain blend | — |
| q06 | 10.00 | 0.00 | Natural ending | 0.22 |
| q08 | 1.81 | 1.81 | Plain blend | — |
| q09 | 7.75 | 0.00 | Natural ending | 6.70 |

On q01 the missed plan had authorized an exit 10.05 s before EOF.
The final 366,125 frames of the file were exact digital zeros.
Playing the entire padded file at this point would add over eight
seconds of silence. The stereo check allows 435,267 frames including
near silence to be omitted and leaves a 40 ms reserve. On q06 the
planned exit was 11.17 s early. Only 0.22 s qualified as padding.
The distinction matters in both directions.

The q03 control also exposed outdated graph data. A plain blend with
bass disabled retained a 9.0 s bass marker and a 34.32 dB drop after
its strategy was discarded. The first capture tracked these two
fields. A follow-up test exposed the stale `musical_cue` relay mode.
Clear all three fields in the API data for that plain replacement.
The q08 baseline already started at a verified lead-in. Its transfer
stayed identical.

## Decision and limits

A trial on q01 retained the quiet opening in a replacement plain blend.
It recovered eight supported attacks at 1,765 frames of delay and seven
at two seconds. The 400 ms and one-second movement checks did not both
pass. Part of the rise belonged to the recording after the overlap.
The two-second delay also produced a larger fall within the overlap.
Do not choose another fader using those two results.

Instead, keep the full introduction under the existing natural playback
rules when a late replacement would spend an unconfirmed cut. Use the
existing stereo padding check on A while preparing the plan. Cap the
result by the planned exit. A seek backed only by sparse anchors
authorizes no removal. The engine requires an eligible personal pair
and gapless playback. It leaves active releases, ongoing fades, required
stream delivery and queued mirror samples alone. The discarded padding
counts toward decoded duration validation only. A successful trim
avoids adding the ordinary fallback ramp across A's last phrase.

For these recovered pairs the transition becomes sequential. A can play
for longer than its original cue, especially q06. No new overlap has
been approved. This change leaves synchronized, on-time playback alone
and never forces the general planner to start B at zero.

## Verification

The failing reproduction on `5b9e22f` skipped 187,425 frames of a
synthetic stereo pickup. A second failure retained a stale bass cue.
[Timing regressions](../src/audio/crossfade/timing.rs) exercise the
original analyzer, both buffer owners and mirror accounting. The
[seek regression](../src/audio/crossfade/prepared.rs) checks that the
same recording shifted by 23 frames keeps its recovery guard but loses
the permission to truncate the outgoing samples.

The local harness ran 15 isolated panel API trials. It called
`mix_preview` then `play_transition` against the real command router and
consumed the result through the engine drain and natural introduction
path. It checked the decoded source offsets before comparing joins.
The five WAV seeks added 0–18 frames outside the reference edge.
All five before/after previews matched exactly. Replaying the prepared
plans at delays of 0, 1,764, 1,765 and 88,200 frames kept the original
choices through 40 ms. q01 also went through the full route at both
on-time points.

For each of q01, q06 and q09, drain recovered the full 1,808,100-frame
incoming head at both late timings. The graph returned to pending,
the playlist advanced once and the incoming position was zero. Both
software outputs agreed on 4,649,946 outgoing frames across the six
runs. They matched the original with the normal launch ramp applied.
The last difference from raw PCM was at the 2,205-frame boundary,
50 ms after preview launch. All six final phrases matched the original
samples through the retained end.

This exercise used local recordings, normalization off, a controlled
cursor and no physical sound device. It checks bytes, timing and state.
It does not establish listener preference or the real frequency of
missed handoffs. The private rule and receipt hashes start with
`b2d1f605cac0d4b3` and `91fc5fdc30c19b46` in `target/lab/entry/`.
No listener vote or earlier decision has been changed.

Two additional q03 runs recorded the relay field through the same
router before and after the fix. At 1,765 frames the three stale
values were the only differences in the drain record. The original
preview was identical. Both unexpired handoffs retained the relay,
and both late transfers discarded it. The extended receipt begins
`2982469c395e96f7`.

## Padding after a missed local pickup

An additional check on [t08](crossfade-placement-transfer.md#a-different-finding-on-t08)
found a second consequence of that missed pickup. At `8573f6b`, B
was intact but the natural ending still played all the padding on A.
The check used for relative fade cuts specifically excluded local
musical pickups. Remove that exclusion for the same eligible personal
plans. The check runs once during preparation, before a device handoff.
It confers no permission to trim an inexact retained tail.

The original plan would have skipped 437,913 frames at the end of A.
The last 132 consecutive 10 ms cells were below the existing silence
gate independently in each channel. Keep the 40 ms release reserve.
Of the resulting 56,448 removable frames, only the last 24,308 were
exact digital zeros. The maximum absolute sample in the permitted
interval was 19 in signed 16-bit PCM. The same 381,465 frames of
earlier material that would have been skipped in the planned overlap
were kept on the natural route.

At 1,765 and 88,200 frames of delay the ending shortened by exactly
1.28 s. The decoded ending used in the test contained 860,310 frames.
Each software output delivered 803,862 of them in each late replay.
They matched the source after accounting for the 50 ms startup ramp.
The playing cursor excluded all removed samples. The incoming buffer
kept all 1,808,100 frames, the graph went back to pending and the
playlist advanced once. The only changes in the two drain records
were the amount of padding removed and the resulting played time.

At zero and exactly 40 ms of delay both original mixes, preview
clocks and incoming positions survived unchanged. The four isolated
API calls used the same three-frame decoder correction described in
the original report. The synthetic timing test failed before the
fix on two seconds of padding and passed after it, retaining the
usual last 40 ms. Private rule and replay hashes start with
`143b08775ca5abd6` and `9b3d9f7bd56366f0`.

Four separate [Windows switching tests](../src/engine/switching.rs)
used temporary player profiles, zero output volume and synthetic WAV
streams on loopback. A manual restart kept the exact beginning.
Both directions between a personal track and a viewer request kept
the expected overlap and live graph. A short paid fixture played its
full three seconds, produced one completion and no refund. These
controls exercised the real output path without any payment, broadcast
or listening evaluation. The musical recordings stayed on the
software outputs described above.
