# Volumes grid pass: slices in parallel (2026-12-12)

Measured before: `volumes grid` 9.5 to 12.7 ms on M1 Max (Coagulation, Dynamic), 160 x 90 x 64 grid.

## What was slow

Candidates (a) and (b) were already in `cs_froxels`: a column marches only to its reach
(its 3 x 3 tiles' farthest depth, `last`), and lamps are binned once a column against the
column's cone and the slices each spans. (c) to (e) are per-sample work that the picture
needs (the offsets, density, cascade taps and roof taps differ per froxel). The waste was the
shape: one thread per column, 14,400 threads for a 64-slice serial loop, each with 16-entry
private arrays indexed by a runtime lamp number. That is under half of what an M1 Max keeps
in flight, and every thread waited on its own texture and shadow latency with no other work to
hide it.

## What changed

`cs_froxels` is `workgroup_size(4, 4, 8)`: 16 columns a workgroup, 8 lanes deep.

- The lanes bin the column's lamps together (shared `span`, replacing the private `lo`/`hi`).
- Each lane takes slices `k = lane, lane + 8, ...` below `last`: the history read, the 1 or 4
  samples, the light and the transmittance, written to shared `folded`. A slice's light
  depends on no other slice. Lamps are summed in the same order, the same slices skip.
- One lane per column folds `l += t * light; t *= tr` front to back, in the old order.
- The lanes store `integrated_out` (past `last` the last value) and the missing history.

Same picture: every per-froxel input and the fold order are unchanged. The only difference
is float association of `t * light * (1 - tr) * (sigma / st)` (now `t * (light * ((1 - tr) *
(sigma / st)))`), about 1e-7 relative, below the f16 store. The dispatch is 40 x 23 groups
(`volumes_gpu.rs`, `FROXEL_COLUMNS`). Shared memory: 16 KB `folded` + 2 KB `span`.

## Expected saving

Estimate only (no run was made): 8 times the threads in flight should hide most latency of the
sample, shadow and roof reads; guess 2 to 4 times on the pass, so 3 to 6 ms. The 8 lanes each
rebuild the column's setup (reach, cone, 9 tile reads), a small share of the 64 slices' work.

## Measure

`h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'`, row `volumes grid`, before and
after the commit, same map and settings. If the fold lane shows up, raise `LANES`
(needs `workgroup_size`, `LANES` and the test together) or fold with a scan.
