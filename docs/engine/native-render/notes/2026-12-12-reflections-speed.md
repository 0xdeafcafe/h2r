# Reflections Planar/Full cost, 2026-12-12

Reported (M1 Max, Coagulation): turning Reflections on raised the culled
world pass from 20.7 to 29.5 ms and volumes by 4.4 ms. This note records
what the code was checked for, what changed and what is left to measure.
Commit: the one that adds this page. Nothing here was run (code-only lane).

## What was checked

| Item | Finding |
| --- | --- |
| (a) mirror culls against the mirrored frustum and the plane | Already so. `WorldPass::mirror_parts` (`game-render/src/native_world_glue.rs`) keeps the resident parts whose bounds meet `mirror::frustum_of(request)`: the four sides, `w >= 0` and the clip row `c[2]` (the water's side of the plane). `ObjectsPass::mirrored_packets` tests each object's sphere by the same volume. A lake mirror has no GPU cull (`lake.rs` header). |
| (b) per-view passes rerun for mirrors | None. `Walk::mirror` / `lake_mirror` replay only stages with `Stage::mirrors()` (world, objects, sky). `VolumesStage` does not mirror and builds one grid per game view (`volumes_gpu.rs`, `grids` keyed by view). The +4.4 ms is not explained by code: see "To measure". |
| (c) lake mirror for occluded water | Off-screen and behind-camera planes are dropped by `lake::choose` (`screen_area`). Occlusion cannot be told on the CPU (the depth pyramid is a GPU resource of the view's own world pass), so an occluded pool still draws its mirror. Not changed. |
| (d) SSR copy with no reader | The copy stage is planned only for a view with a layer-8 stage or a mirrored water anchor, i.e. one that reads it. A layer-8 stage whose programs hold no marked fetch cannot be told from the frame graph (the mark is a compile-time pixel option), so no skip was added. |
| (e) march | `xps_ssr_trace` already exits at the first hit, stops at the viewport edge and bisects only the crossing step. A hierarchical depth march needs a view-space min-depth pyramid of the copy bound beside it (a new binding in group 2), and its hit must be shown equal on every pool; left for a measured lane. |

The mirrored world is drawn with no occlusion and no portal flood: the
depth buffer settles hidden walls. That is the rest of the 8.8 ms and it
cannot be culled by the view's pyramid (the mirror sees other surfaces).

## What changed

`shaders::psh::ssr::WGSL_LAKE` and `WGSL_POOL` loaded both lake mirrors
for every water fragment and selected one. They now load one, and none
where the view has no mirror (`lake.z <= 0.5`) or the march hit outright
(`h.a == 1`, the mix's whole answer). The picture is the same: the same
texel is read where it was used, and `mix(x, h, 1)` is `h`.
Saving: one to two texture loads per water fragment of a marked pass;
small (tenths of a ms where water fills the screen).

Test: `cargo xtask test -p shaders the_mirror_fetches_load_one_mirror`.

## Next, if the win is wanted

- Narrow a lake mirror's volume to the water's screen footprint. The
  lookup moves by the bump (`LAKE_DISTORTION` 0.25 viewport for a lake; a
  pool's bump is unbounded), so the margin is up to half the screen:
  only worth it for small lakes, and not for pools.
- A min-depth pyramid of the copy for the march (e).

## To measure

```
h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'
```

Run it at Reflections Retail, Planar and Full on the same commit and
tick, and compare per pass: `world` and `world mirror` (the stage timing
key `mirrored: true`), `lake clear`, `reflection_copy`,
`reflection_march`, and `volumes grid` / `volumes apply` apart. If the
volumes rise sits in `volumes apply`, it is the pass waiting on the
lake targets' work (timestamp attribution), not a rerun grid; if in
`volumes grid`, check `Grid::builds` for the view per frame.
