# December 28 local integration

## Product lineage

The common ancestor was `5742e04`. The two sides of the merge are
local `13cc4c4` and `3972549`. The latter descends from the tagged
0.10.0 release `9b50dc8`. Keeping both parents preserves the earlier
download, Jam, widget and local audit history alongside the public
release history. The application version remains 0.10.0.

- `5262030` includes the 100 ms transport fades, resumable playlist
  imports, Jam and explicit shuffle changes, cached transition
  tie-breaks, the compact widget state and review fixes.
- `1c6888b` adds the queue planner while retaining the interval
  renderer. This was the previously installed local build.
- `6401736` adds integrated playback, library and request fixes.
- `3972549` includes the late handoff repairs documented in
  [late entrances](crossfade-late-entrances.md). A missed overlap
  no longer consumes an unplayed musical pickup. A verified silent
  tail may still be shortened on the fallback route.

## Conflict resolution

All tracked application sources, embedded web assets, guide, build
scripts and Cargo inputs match `3972549`. The older release files
were already reorganized into interval and placement modules. Restoring
those historical files separately would duplicate the implementations.

The older local branch also contained the offline comparison tools,
their tests and reports, and a standalone widget gallery. Keep them
outside the packaged application. The gallery needs the same decoration
helper as the live widget. See the [standalone regression](widget-gallery.md#standalone-demo).

The audition variants in [quiet openings](crossfade-quiet-openings.md)
and [joint entry](crossfade-joint-entry.md) remain research comparisons.
The merge does not introduce new EQ curves or force earlier entrances.
The [development checks](development.md) include all three browser
test suites, the offline arithmetic fixtures and the isolated ZIP checks.
