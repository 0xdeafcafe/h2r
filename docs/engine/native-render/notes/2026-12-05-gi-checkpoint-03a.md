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

## Run 3: solid fallback for undecodable casters, frustum and custom lamps

Commit `25566ea3c4`, same command. P8 and P8Bump alpha casters cast solid (`scene/mask.rs`, `settle`); frustum and custom-shape placements bake (`solver/lamp.rs`).

| | run 2 | run 3 |
|---|---:|---:|
| explained share (fill off) | 62.0% | 74.2% |
| held-out median / p90 | 41.5% / 139.3% | 33.1% / 92.3% |
| rays lost | 19,790 | 0 |
| receivers' back-facing rays | 11.27 M | 5.84 M |
| sky scale (g) | 43.6 | 6.5 |
| glow `light_long` (g) | 0 | 346.9 |
| light definitions baked | 0 | 3 |

Still refused (log lines, 73 in all): textured gels (`ec_streetlamp` 10, `flickering_flourescent` 6, `ec_frustum_dim_yellow` 6, `ec_frustum_square_dim_blue` 2, …) and `alphamoon_fire` 6, authored dynamic-only. Bars not met.

## Run 4: gelled lamps, the over-cost by held-out median, noisy and low-link texels left out

Same command, on the fit and gel lanes (gel brightness only, its tint not carried).

| | run 3 | run 4 |
|---|---:|---:|
| explained share (fill off) | 74.2% | 85.8% |
| held-out median / p90 | 33.1% / 92.3% | 28.2% / 94.2% |
| with fill, median / p90 | 0.3% / 96.0% | 9.5% / 121.4% |
| light definitions baked | 3 | 6 |
| over-cost picked | 4 (fixed) | 1 |
| left out of fit and error | none | 74,143: 63,633 noisy halved, 15,805 low-link |
| gain picked | 1.15 | 1.15, the top of the grid |

Still refused: `flickering_flourescent` 6 and `alphamoon_fire` 6, both authored dynamic-only. The gain sits at the grid's top value both runs, so the grid may be too short. Median bar (25%) not met.

## Run 5: the gain grid widened, run 4's trace reused

`h2 lighting bake 03a_oldmombasa --bsp 0 --from <run 4> --gains 0.85,1.0,1.15,1.3,1.5,1.75,2.0 --out <dir>`, commit `112c5c7271`: the fit alone, 2 min 8 s (trace read in 0.1 s).

| | run 4 | run 5 |
|---|---:|---:|
| gain picked | 1.15 (grid top) | 2.0 (grid top) |
| held-out median / p90 | 28.2% / 94.2% | 21.1% / 68.1% |
| with fill, median / p90 | 9.5% / 121.4% | 0.7% / 44.5% |
| explained share (fill off) | 85.8% | 85.3% |

The bar reads met, but the number is not a test score: the held-out charts both pick the gain, transfer and over-cost and give the median, and 74,143 receivers (15.7%) are left out. The gain is at the grid's top again. A fair score needs charts the selection never sees and the same receivers across runs.
