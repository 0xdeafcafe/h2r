# Sun cascades: a kept, scrolling static depth per cascade

Date: 2026-12-12. Code: `crates/engine/native-render/src/sun_world.rs`
(`fit`, `SunDepth::record`, `CascadeCache`, `RowsKey`, `scroll`,
`BLIT_WGSL`, `meeting`), `gpu.rs` (`SunPass::cascades`). Design:
[dynamic-lighting.md](../lighting/dynamic-lighting.md), "The frame".

Not adopted as the design: the three scrolling cascades and their copies
(about 96 MiB a frame) were replaced by one kept 1024 static map and a 512
map of the moving casters (`sun_world::Planner`,
[dynamic-lighting.md](../lighting/dynamic-lighting.md), "The frame"). The
measurements below are of the cascade cache.

## What

The "sun cascade" passes were the largest GPU cost under Lighting
Dynamic: 5.8 ms of an 18.2 ms frame (M3 Pro, Coagulation; 3 cascades of
2048 squared in one array). Every frame each cascade redrew the whole
static world and then every caster.

Each cascade now keeps its static world's depth in a cache layer
(`SunShared::cache`, +48 MiB) with the cell (`Cascade::cell`) its centre
was snapped to. A frame does one of three things to it:

| Plan (`Refresh`) | When | Work |
|---|---|---|
| Keep | same key and cell | the cache layer is copied over the live layer |
| Scroll | same key, a centre `(dx, dy)` cells away, both under the edge | one pass over the live layer: clear, the overlap read from the cache by a depth blit, the world drawn into the strips only (scissor); then the live layer is copied back to the cache |
| Redraw | another key, a shift of the edge or more, a new world, a lost frame | the world is drawn into the cache layer whole, then copied to the live layer |

Then only the casters meeting the cascade's clip volume are drawn on the
live layer (`LoadOp::Load`, depth `Less`, the same bias). Depth is a
minimum, so the live layer holds what drawing everything in one pass held.

The key (`RowsKey`) is the cascade's rows without the two offsets that
follow the snapped centre, with the world's buffers and edits. It does not
follow the camera's position or the way it faces: the radius is the
bounding sphere of the view's slice, so a move or a turn changes the centre
only.

## The depth anchor

A shift of the centre in `u` and `v` is a whole-texel shift of the layer
only if the depth of a world point does not change with it. It did: the
depth row's offset was `reach - dot(w, centre)`. `fit` now steps the
origin down to a multiple of `reach / 4` along the light
(`anchor = floor(dot(w, centre) / step) * step`) and the range grows by
the step (`depth = reach + radius + step`). The front plane is at or
beyond `reach` toward the sun of the slice's centre, as before, and the
slice's far side is inside the range. A centre that crosses a step changes
the depth row, so the key, and redraws every layer once.

Against the old fit:

- The world-space bias is the same: `Cascade::bias` is still one texel
  over the range, in depth units, so it is one texel in the world.
- The depth range is longer by `reach / 4` (about 25% for a map whose
  `reach` is its extent, and less once the radius is added). The
  rasteriser's constant bias (2 units of the format) and the 32-bit
  depth's resolution are a quarter coarser in world units, in the order of
  1e-5 of a world unit at `reach` 400: not visible.
- The shadow lookup reads the same `Cascade::rows` the passes were drawn
  with (`SunBlock::new` over the same cascades), so a lookup and a layer
  agree by construction.
- A scrolled layer's texels equal a full draw's, since the rows' `u` and
  `v` offsets are whole multiples of the texel. The rows are computed in
  `f32` (`-cu / radius`), so a triangle edge that lies on a texel centre
  to within `f32` rounding may fall on the other side of it in a strip
  and in a full draw. That is one texel on a rare edge.

## Estimate (not measured)

- Still camera and sun: the static draw is skipped; three 16 MiB copies
  (about 96 MiB of traffic) and the casters' draws remain.
- Walking: each cascade scrolls by a few texels (cascade 0's texel is a
  few millimetres, cascade 2's about a tenth of a world unit, so a step of
  about 1 to 2 texels in cascade 2 and more in cascade 0). A scroll draws
  two thin strips of the world and blits the overlap, and copies the layer
  back: about two layer copies and a blit per cascade a frame, against
  the whole static draw. The strips' cost is the world's draw calls (the
  ranges are drawn with a scissor, not culled, so each is a draw call
  with little filled).
- Turning in place moves the centres and scrolls the same way. The sun's
  direction changing every frame (a running day cycle) misses the key and
  redraws every layer; a paused or slow clock hits.
- A redraw costs the old draw plus one layer copy.

## Measure

```
h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'
```

Read the "sun cascade" label's total (it sums the static, strip, blit
and caster passes). Run it standing still, then walking and turning, on
Coagulation under Lighting Dynamic, before and after this commit; also
with the day cycle running.
