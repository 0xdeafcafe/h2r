# Live GI checkpoint: 03a_oldmombasa BSP 0 (2026-12-05)

The first run of slice G1 ([live-gi.md](../lighting/live-gi.md)) on the
owner's disc: does what the disc names as a source (sun, sky, glow, light
definitions) explain the retail lightmap?

Commit `b37b60ee0f`, a dev-profile `h2`, M1 Max, other sessions compiling:

```
h2 lighting bake 03a_oldmombasa --bsp 0 --out <new dir>
```

| | |
|---|---|
| triangles, surfels | 35,832; 139,965 (the grid coarsened to fit the 150,000 cap) |
| receivers | 473,467 on 541 pages, each page halved (2 by 2 mean): 1.47 M at level 0 is over the 500,000 cap |
| links, probes | 27.5 M; 5,457 |
| rays back-facing / lost | 15.66 M / 19,792 |
| sources | 1 sun, 1 sky, 3 glow, 0 light definitions (all 51 placed lamps refused: custom placement shape) |
| cache, time | 151.6 MB; load 7.0 s, trace 305 s, solve and fit 12.8 s |
| explained share, fill off | **61.8%** (bar 60%: met) |
| held-out luminance error, median / p90 | **41.9%** / 137.7% (bar 25%: not met) |
| held-out colour error | 0.0180 |

The disc's sources explain most of the light; the per-texel fit does not
meet its bar. Leads, unmeasured: the back-facing share (each triangle's
winding normal, no smoothed normals), the refused lamps, and the halved
pages.
