# The shade step in lockstep: one submission a round of the whole wave

Supports [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) ("The shade
step's time") and [gpu-paths.md](../lighting/gpu-paths.md) ("Memory
profiles").

## 2026-12-09

The waves and the round gate at `5f9565d0ee`. One Mac (10 cores, 8 of them
performance) shared with other sessions compiling, playing and baking:
its load ran 56 to 90 while the runs below were taken, so the submits
column, which the old code left timing-dependent and the new one makes a
property of the plan, is the one to compare; the wall columns name their
load. A submit and its wait cost about 1 ms on the idle Mac and about
10 ms on this loaded one, so each submit the shade sheds is a straight
10 ms off a loaded rebake's critical path.

```sh
h2 lighting lightmaps <map> --bsp 0 --tier standard --data <dir>   # a rebake: transport and fit cached
grep -E 'shade phases|phases, memory|standard [0-9.]+ s \(' <log>
```

### What the step gave before (master `792e5429e8`)

Three runs a BSP, best wall of the three:

| BSP | Load | Submits (of requests) | Shade, summed | Steps wall | Whole rebake |
|---|---|---|---|---|---|
| coagulation (105 pages) | 56 to 64 | 671 to 675 (809) | 8.4 to 12.9 s | 7.5 to 10.3 s | 18.8 s |
| midship (23 pages) | 57 to 65 | 170 to 176 (197) | 4.3 to 4.8 s | 4.2 to 4.9 s | 10.4 s |
| 05a_deltaapproach (149 pages) | 60 to 90 | 935 to 943 (1129) | 11.7 to 16.2 s | 8.8 to 22.3 s | 28.1 s |

On a quiet Mac (load 12 to 15) the same shade step sums to 3.7 s in 660
to 773 submits ([2026-12-09-bake-critical-path.md](2026-12-09-bake-critical-path.md)),
and the two pages shaded side by side could only merge what happened to
be waiting: 8 or 16 pages in flight, each keeping the whole work budget,
merged 794 requests into 239 or 173 submits, at 896 MiB against a group's
768 MiB ([not-adopted.md](../../notes/not-adopted.md)).

### The design

A group's pages are planned before any starts (`shade::plan_page`: the
layer's frame, or a layer that traces no ray) and the framed pages pack
largest first (`bsp::shade_waves`) into waves whose pages' strips and
seam seeds together hold at most `shade::WORK_BYTES` (112 MiB): a small
page, whole, holds its real bytes (`shade::real_strip_bytes`, its fixed
part counted only for the batches its texels fill) plus one lattice
group's seam-seed work (`shade::GHOST_BYTES`, about 10 MiB), so about
ten small pages go at once; a page whose whole page would not fit shades
alone over strips of the budget. Each page of a wave shades on a thread
of its own through the coalescer's round gate (`coalesce::Coalescer`):
a request waits until every page in flight has asked or finished, then
one submission carries them all. Every submit carries a request of every
page still in flight, so a wave submits exactly as many times as its
deepest page asks, however the other pages' requests fall inside those
rounds (`coalesce::tests::a_wave_shares_rounds`); the pages' strips and
batches change, but no ray and no texel's arithmetic does
(`shade::tests::strips_give_the_whole_page`), so the layers, bundles and
live bounce files are bit for bit what they were.

### The runs after

The lane that wrote the change could not build or run the changed
binary: a lane's shell is held to `cargo check -p <crate> --tests`
(the `lane-no-wait` hook), so the release build and the runs above with
it are taken at merge. What to
read: submits fall from about 670 a Coagulation rebake to the sum over
the waves of each wave's deepest page's rounds, expected in the low
hundreds; the shade's summed time loses about 10 ms a submit shed under
load; and the hash check must print nothing:

```sh
(cd <data>/lightmaps && find . -type f \( -name '*.h2lm' -o -name '*.h2lb' \) | sort | xargs shasum -a 256) \
  | diff <reference> -
```
