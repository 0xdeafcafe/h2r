# The live bounce's passes: measured, then a gather pass and a 12-pass settle

Supports [live-bounce.md](../lighting/live-bounce.md) ("The schedule",
"The pages", "Cost") and [dynamic-live-gi.md](../lighting/dynamic-live-gi.md)
("Bounces").

## 2026-12-08

The bench, `crates/engine/native-render/examples/live_bounce_bench.rs`,
installs a real BSP's `.h2lb` over its bundle on a headless device (the
sun map over no geometry: every surfel lit) and runs the passes as
`plan` and `record` do, each pass under its own `gfx::timing` label.
Laptop M1 Max, base `8d98c71b24`, another session's game drawing on the
same GPU the whole time (so maxima are noisy; means are what the tables
give).

```sh
cargo build --release -p native-render --example live_bounce_bench
target/release/examples/live_bounce_bench <data>/lightmaps/coagulation-bsp0/<state>.h2lb
# H2_BENCH_CONVERGENCE=1: the CPU's error after N passes
# H2_BENCH_DUMP=<file> / H2_BENCH_COMPARE=<file>: the Dynamic fixed point, texel by texel
```

| BSP | Surfels | Links | Gathers | Gather words | Bundle texels received |
|---|---|---|---|---|---|
| Coagulation 0 | 149,558 | 2,913,513 | 221,310 | 7,066,999 | 2,802,512 |
| Ascension 0 | 136,642 | 2,771,436 | 367,492 | 11,516,947 | 4,099,960 |

### Where the time went (master)

Under master one compute pass held every kernel. Its GPU time a frame:

| | Coagulation | Ascension |
|---|---|---|
| Dynamic burst (a drag: every surfel bounced, every page received, each frame) | 6.82 ms | 11.18 ms |
| Dynamic, a sun change to settled (mean over 27 frames) | 1.68 ms | 3.91 ms |
| Evolved trickle (a quarter of the links, an eighth of the pages) | 1.56 ms | 2.50 ms |
| Frames a change takes to settle: Dynamic, Evolved | 27, 192 | 27, 192 |
| Reference (first Evolved or Dynamic frame to live) | 12 frames | 12 frames |

The receive was the cost: each bundle texel summed the 32 words of each
of the four gathers about it, twice (live and reference), so each gather
was read up to 16 times a frame, and Dynamic's sky and lamps per gather
as often. The settle was 48 full passes (192 quarter-slices) where the
fixed point needs far fewer:

| Passes from another sun's fixed point | 4 | 8 | 12 | 16 |
|---|---|---|---|---|
| Coagulation, worst surfel's `D + I` error | 8.2% | 0.51% | 0.03% | under 0.005% |
| Ascension | 6.7% | 0.59% | 0.06% | 0.01% |

### What changed

| Change | Where |
|---|---|
| `cs_gather` lights each gather of the received pages once (one dispatch over the slice's list, made at install); `cs_receive` blends four lit gathers | `live_bounce.wgsl`, `LiveBounce::gather_list` |
| `E_ref` per gather kept once at the reference's end (`cs_keep_gathers`) instead of summed every frame | the same |
| Radiance as halves, 8 bytes a surfel (by hand, `half_bits`) | the same |
| Every working frame bounces every surfel; a change settles in 12 passes (`SETTLE_PASSES`), the last frame receiving every page; the reference is 16 passes | `level_packs::live_bounce` (`BOUNCE_SLICES` 1, `SETTLE_FRAMES` 12, `TRICKLE_FRAMES` 9, `REFERENCE_PASSES` 16) |
| A pass a step, each timed under its own label | `LiveBounce::record` |

### After

| | Coagulation | Ascension |
|---|---|---|
| Dynamic burst (drag) GPU a frame | 4.86 ms (gathers 1.86, receive 1.66, links 1.01, relight 0.25) | 4.84 ms |
| Dynamic, a sun change: frames, GPU a frame | 12, 2.8 ms | 12, 2.2 ms |
| Evolved, a sun change: frames, GPU a frame | 12, 2.1 ms (links 1.1, gathers 0.4, receive 0.4, relight 0.2) | 12, 2.3 ms |
| Reference | 4 frames | 4 frames |

| Speed-up | Coagulation | Ascension |
|---|---|---|
| Evolved: frames to settle a sun change | 192 to 12: 16x | 16x |
| Evolved: GPU to settle a sun change (frames x mean) | 300 ms to 26 ms: 11.5x | 480 ms to 28 ms: 17x |
| Dynamic: frames to settle | 27 to 12: 2.25x | 2.25x |
| Dynamic: GPU to settle (frames x mean) | 45 ms to 34 ms: 1.3x | 106 ms to 26 ms: 4x |
| Dynamic: a drag's frame | 6.8 to 4.9 ms: 1.4x | 11.2 to 4.8 ms: 2.3x |
| First frame of Evolved or Dynamic to a moving bounce | 12 to 4 frames: 3x | 3x |

The same result: the Dynamic fixed point at a moved sun, read back as the
objects read it, against master's (the bench's dump and compare), each
channel's difference over the larger of it and 1% of the brightest:

| | Worst | Mean | Over 2% |
|---|---|---|---|
| Coagulation, 8.4M channels | 0.76% | 0.0005% | 0 |
| Ascension, 12.3M channels | 2.1% | 0.0009% | 2 |

The gather pass with radiance still in `f32` matched master's to the bit
(worst 0.0000): the differences are the halves' rounding.

### Tried and dropped

| Experiment | Result |
|---|---|
| A gather's words read side by side, 32 lanes a gather, summed in workgroup memory | the gather pass 2.0 ms to 2.7 ms on Coagulation: its cost is the random radiance reads, not the words' |
| A gather dispatch a page (105 on Coagulation) | the gathers of every page 2.0 ms to 4.1 ms: a compute pass's dispatches run one after another, and a page's are too few to fill the GPU |

### Left

The receive is still a dispatch a page (each binds its baked ambient):
1.7 ms of a Dynamic drag frame. A burst every frame of a drag or a day
cycle receives every page; a slower sun could trickle. Neither the
links' order nor the surfels' was changed for locality.
