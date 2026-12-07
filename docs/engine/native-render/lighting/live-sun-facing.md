# The live sun's facing on a lightmap bundle

Status: Built. Under Lighting Dynamic the layer-3 arm lights each texel with the live sun's facing on the texel's smooth shading normal and the cascades' filtered shade. Tests written, not yet run.
Code: `crates/formats/shaders/src/psh/wgsl.rs` (`xps_lm_live_sun`, `xps_lm_smooth`, `xps_sun_lit_soft`, `LightmapArmBlock::d`, `LightmapArmBlock::with_live_normal`), `crates/engine/native-render/src/program.rs` (`ProgramSet::install_bundle`, `BundleBatches::layers`), `live_bounce.rs` (`live_normal`, `normal_texels`), `gpu.rs` (`GpuWorld::sun_frame`), `sun_live.rs`; the normals in the `.h2lb` (`level_packs::live_bounce::normal_word`, `LiveBounce::texel_normal`, written by `light_bake::live::make`). Tests: `level_packs::lightmap_bundle::irradiance::live_sun_tests` (`facets_lit_on_the_smooth_normal_take_the_sun_alike`), `level-packs/src/live_bounce/tests.rs` (`normal_words_carry_a_unit_vector_and_none_is_zero`), `light-bake/src/tests/live_bounce.rs` (`each_gather_carries_its_receivers_shading_normal_not_the_facets`), `native-render/src/live_bounce.rs` (`the_normal_texels_cover_the_grid_with_each_gathers_normal`), `sun_world::tests` (`the_live_sun_param_turns_the_cascades_and_the_block`, `the_programs_find_the_eye_at_clip_w_zero`), `crates/formats/shaders/tests/lightmap_arm.rs` (`dynamic_lights_the_sun_on_the_smooth_normal_through_a_filtered_shadow`).
Switch: none (Lighting row Dynamic; `render.sun`, the `sun.yaw` and `sun.pitch` params).

```text
render.sun / sun.yaw, sun.pitch
        │  sun_live::direction
        ▼
GpuWorld::sun_frame ── cascades fitted to it ──► S = xps_sun_lit_soft at the pixel
        │                                         │
        └── SunBlock.light ──► xps_lm_live_sun ───┤
           .h2lb texel normals ─► (the sun in the ▼
           (smooth, per texel)     texel's frame) ─► k · max(0, dot(sun, n)) · S
```

## The facing

A bundle's sun layer stores the bake's sun in each texel's tangent frame,
and `V` ([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). The
frame is about the texel's smooth shading normal: the structure's vertex
normals interpolated at the texel. Lit with that vector, only `S` follows
the live sun, so lit and shaded faces never swap. Under Dynamic the arm
lights with the live sun turned into the texel's tangent frame instead,
which it rebuilds:

| In world space | In the tangent frame |
|---|---|
| the texel's smooth shading normal (`xps_lm_smooth`, below), on the side of the fragment's geometric normal `cross(dpdx(wpos), dpdy(wpos))` that the eye sees (the eye is `xps_sun_world(p, 0)`) | `z` |
| the bake's sun along the surface (`LightmapArmBlock::d`, the manifest's `Sun::direction`) | the layer's `xy` |
| the normal cross that | `z` cross `xy`: the frame is taken as right-handed |

The live sun's dots with the world frame are its tangent coordinates. The
CPU reference is `level_packs::lightmap_bundle::irradiance::live_sun_on`
(`live_sun` is it with the geometric normal for both). At the bake's sun it
gives the stored vector back.

**The smooth normal.** The arm reads it per pixel from the page's normal
texture: each receiver-grid texel's gather carries its receiver's shading
normal in the `.h2lb` (`texel_normal`, a `normal_word`: three snorm8 and
127, so an `Rgba8Snorm` texel reads `(n, 1)`). `live_bounce::live_normal`
uploads it per page at the grid's size, zero where no gather covers a
texel, and Dynamic's arm binds it in the `shade` layer's place (the shade
layer is Retail's and Vibey's; Dynamic shades with the cascades). The
block's `p.w` says the binding holds normals. The arm samples it at the
page's coordinates with the lightmap's sampler, so it is bilinear across
the grid. Where it reads no normal (`w` under 0.25: off every chart, no
`.h2lb`, an older file, `explicit_lod`) the arm lights on the geometric
normal.

Lit on the geometric normal, each triangle of a faceted surface took the
sun at its own cosine: Coagulation's field and cliff base drew each
triangle one flat shade, lit or dark as a unit. On the smooth normal the
facets take the sun as one surface, as the bake's own sun layer does.

## The shadow

`S` is `xps_sun_lit_soft`: the cascade the fragment's clip `w` selects,
looked up 2.5 texels off the surface along the geometric normal (turned to
the sun), as nine of the comparison sampler's 2 by 2 taps a texel apart,
tent-weighted 1 2 1 by 1 2 1. Those nine taps cover 4x4 texels, so the
lookup reads them as four `textureGatherCompare`s and weights each texel
(per axis `1 - f, 2 - f, 1 + f, f`, `f` the lookup's fraction): the same
filter in four fetches rather than nine. The edge is a ramp about two cascade texels
wide at every pixel, never a texel's step, and the same lit and unlit as
`xps_sun_lit` away from an edge. Objects and the split (`I + D · S`) keep
`xps_sun_lit`'s one compare.

## Limits

| Case | Effect |
|---|---|
| A mirrored chart (the bake's tangent sign `-1`) | the bump's response to the sun's azimuth about the normal is mirrored; the flat facing is exact |
| The terminator of a coarse curved surface | a facet that faces away from the sun is behind its neighbours in the cascades, so its shadow is the mesh's, though its smooth facing is small there |
| A level-1 receiver grid | the normal is the grid's, half the page's resolution, smoothed by the bilinear read |
| An `explicit_lod` pass (no derivatives) | the stored vector: the facing does not move, `S` does |
| The split (`I + D · S`, no bundle) | `D` holds the authored sun's facing: only `S` moves |
| No bake direction (`d.w` 0) or no live sun in the block | the stored vector |

## Not verified

- Nothing on this page has run on a GPU since the smooth normal and the
  filtered lookup: the lab check is Coagulation under Dynamic at `sun.yaw`
  5 and 95, `sun.pitch` 35, the field and the cliff base, with
  `lightmap.view 2` (the sun term alone).
- That 2.5 texels off the surface with taps one texel across keeps steep
  slopes free of acne in the far cascade.
- How many of a BSP's charts are mirrored. Storing the tangent sign in
  the bundle would remove the first limit.
- A capture sweep of `render.sun` on 05a_deltaapproach.
