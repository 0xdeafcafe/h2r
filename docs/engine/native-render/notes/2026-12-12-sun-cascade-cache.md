# Sun cascades: a kept static depth per cascade

Date: 2026-12-12. Code: `crates/engine/native-render/src/sun_world.rs`
(`SunDepth::record`, `CascadeCache`, `RowsKey`, `meeting`), `gpu.rs`
(`SunPass::cascades`). Design: [dynamic-lighting.md](../lighting/dynamic-lighting.md), "The frame".

## What

The "sun cascade" passes were the largest GPU cost under Lighting
Dynamic: 5.8 ms of an 18.2 ms frame (M3 Pro, Coagulation; 3 cascades of
2048 squared in one array). Every frame each cascade redrew the whole
static world and then every caster.

Now each cascade keeps its static world's depth in a cache layer
(`SunShared::cache`, +48 MiB). The cache layer is drawn only when its key
changes: the cascade's rows (`RowsKey`, bitwise; they hold the
texel-snapped fit and the sun's direction), the world's vertex buffer,
ranges and cutouts, the in-place edit count, the cache layer itself (a
new array) or a lost frame (`writes_lost`). Each frame the cache layer
is copied (`copy_texture_to_texture`) over the live layer, and only the
casters whose sphere meets that cascade's clip volume are drawn on top
(`LoadOp::Load`, depth `Less`, the same bias). Depth is a minimum, so the
live layer holds what the one-pass draw held. The fit was already
snapped to whole texels (`fit`), and the shadow test reads the same
`Cascade::rows` the pass drew with, so nothing about the lookup changes.
Casters were also drawn into all three cascades before; each cascade now
culls them to its own volume on the CPU with the sphere the mesh carries.

## Estimate (not measured)

- A still camera and sun: the static draw (most of the 5.8 ms) is
  skipped. The cost left is three 16 MiB layer copies (about 96 MiB of
  traffic, well under 1 ms on the M3 Pro) and the casters' draws.
- A moving camera: the fit moves by whole texels (cascade 0's texel is a
  few millimetres), so the key changes nearly every frame and the cache
  does not hit; the cost is the old one plus the copy. A turning camera
  changes the sphere's centre and misses too. Nothing is gained there
  until the cascade's snap cell is made coarser than a texel (a larger
  sphere and so softer shadows: a different result, not taken).
- The sun's direction changing every frame (a running day cycle) also
  misses; a paused or slow clock hits for as long as the rows are equal.

## Measure

```
h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'
```

Read the "sun cascade" label's total (it now sums the static passes and
the caster passes). Run it standing still, then walking, on Coagulation
under Lighting Dynamic, before and after this commit.
