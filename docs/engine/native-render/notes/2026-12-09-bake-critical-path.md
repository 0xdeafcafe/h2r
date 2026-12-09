# A Coagulation rebake's critical path: the live bounce's gathers, then the shade's round trips

Supports [live-bounce.md](../lighting/live-bounce.md) ("The file",
"Gathers") and [gpu-lightmaps.md](../lighting/gpu-lightmaps.md) ("The
shade step's time", "Tiers and times").

## 2026-12-09

Base `f01ac83651`, the cuts at `55f7d6e295` (the gathers) and
`3ab7929514` (the live bounce beside the bake). One Mac (10 cores, 8 of
them performance) shared with other sessions compiling, playing and
baking: its load ran 12 to 57 while these were taken, so wall times name
their load and the CPU column (`/usr/bin/time -l`) is the one to compare
across loads. `3ab7929514` rebakes 8 to 11 s at loads 30 to 50 in 40
further runs.

```sh
h2 lighting lightmaps coagulation --bsp 0 --tier standard --data <dir>   # a rebake: transport and fit cached
grep -E 'live bounce|standard [0-9.]+ s \(|phases, memory|shade phases' <log>
```

### A rebake before the cuts

At load 38: 14.9 s, of which the bake's own steps 6.8 s, the read 0.8 s
and the live bounce file 7.2 s after the bake (the span no phase line
covered). By `sample`, its ten threads sat in `light_bake::live::gather`
for the whole span, and the rebake's CPU fell by 19 s with that one cut
(34.8 s to 15.4 s user): 221,310 gathers at about 86 us each, nine
receivers' links inserted into a `BTreeMap`, then every dropped share's
nearest kept surfel found over the roots of 31 distances. The CPU profile
of the bake's own steps was small beside it: the bake's thread waits on
the device and on the finishing. (`sample` counts where a thread's stack
is at each sample, running or waiting for a core, so it says what a
loaded thread is in, not what it burns.)

### After

| Build | Load | Wall | CPU | Bake's steps | Live bounce |
|---|---|---|---|---|---|
| `f01ac83651` | 38 | 14.9 s | 34.8 s user, 1.8 s system | 6.8 s | 7.2 s, after the bake |
| `55f7d6e295` | 12 to 15 | 7.7 s | 15.4 s user | 4.6 s | 2.2 s, after the bake |
| `55f7d6e295` | 17 | 8.2 s | | 4.8 to 5.0 s | 2.3 to 2.4 s, after the bake |
| `3ab7929514` | 30 | 7.9 s | 17.5 s user, 1.7 s system | 6.7 s | 4.1 s, beside the bake |
| `3ab7929514` | 57 | 21.7 s | | 17.7 s | 18.3 s, beside the bake |

The live bounce's making alone, on three BSPs (before at load 80, after
at load 15 to 18, so an upper and a lower bound): Midship BSP 0 5.7 s to
1.8 to 2.0 s; Coagulation BSP 0 7.2 s to 2.3 s; 05a_deltaapproach BSP 0
10.3 s to 2.8 s. The bundles and live bounce files of the three hash the
same before and after each cut (`55f7d6e295`'s message).

### Where the rest goes

The bake's own steps, read from the phase lines of a rebake at load 15
and at load 30 (105 pages in 2 groups):

| Step | Load 15 | Load 30 | What it is |
|---|---|---|---|
| sun | 0.68 s | 1.52 s | each group's sun visibility, on the bake's thread |
| paths | 2.82 s | 3.53 s | the GPU's paths: prep 0.66 s, submit 0.28 s, the device 1.58 s, read 0.25 s (load 30: 0.57, 0.25, 2.31, 0.39) |
| shade | 3.7 s | 6.1 s | summed over the 2 threads that shade pages side by side |
| steps (wall) | 1.9 s | 3.1 s | both groups's finishing, of which the last group's 0.38 s (0.50 s) nothing overlaps |
| waited | 0.3 s | 0.69 s | the second group's head standing waiting for the first's finishing |

The first group's head runs with nothing beside it. On a quiet Mac the
heads (3.5 s over the two groups) are the critical path and the finishing
hides behind the second's. Loaded, the finishing stretches the more: the
shade makes 809 requests of the tracer (8.19M rays, about 12,000 a
request) and takes 660 to 773 submits for them, one submit and one wait a
request as often as not, at about 1 ms a round trip on the idle Mac and
about 10 ms at load 30 to 57 (its tracer time 1.8 s, then 2.9 to 6.1 s).
More pages in flight coalesce more requests into a submit (16 pages: 173
submits) but cannot go under the rounds a page's strips take one after
the other; the two tried are in [not-adopted.md](../../notes/not-adopted.md).

### Two stalls

Two rebakes in about 80 ran 347 s and 585 s with little CPU, both while
another session started a game or a bake on the same machine. Fifty-four
further rebakes with a sampler waiting for one to pass 30 s caught none.
The cause is not known; the sampled stack of a stalled one is the next
step.
