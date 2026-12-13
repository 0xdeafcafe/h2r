# The live sun's facing on a lightmap bundle

Status: Built. The layer-3 arm lights a bundle texel with the live sun's facing and the cascades' soft shade. Dynamic's world stage is the cluster light ([dynamic-cluster-light.md](dynamic-cluster-light.md)), so these arm paths serve a program that draws the arm (a custom map's bundle). Tests written, not yet run.
Code: `crates/formats/shaders/src/psh/wgsl.rs` (`xps_lm_live_sun`, `xps_lm_smooth`, `xps_sun_lit_soft`, `LightmapArmBlock::d`, `LightmapArmBlock::with_live_normal`), `crates/engine/native-render/src/program.rs` (`ProgramSet::install_bundle`), `gpu.rs` (`GpuWorld::sun_frame`), `sun_live.rs`. Tests: `level_packs::lightmap_bundle::irradiance` (`live_sun`, `live_sun_on`), `sun_world::tests` (`the_live_sun_param_turns_the_cascades_and_the_block`), `crates/formats/shaders/tests/lightmap_arm.rs` (`dynamic_lights_the_sun_on_the_smooth_normal_through_a_filtered_shadow`).
Switch: none (Lighting row Dynamic; `render.sun`, the `sun.yaw` and `sun.pitch` params).

```text
render.sun / sun.yaw, sun.pitch
        │  sun_live::direction
        ▼
GpuWorld::sun_frame ── cascades fitted to it ──► S = xps_sun_lit_soft at the pixel
        │                                         │
        └── SunBlock.light ──► xps_lm_live_sun ───┤
                                 (the sun in the ▼
                                   texel's frame) ─► k · max(0, dot(sun, n)) · S
```

## The facing

A bundle's sun layer stores the bake's sun in each texel's tangent frame,
and `V` ([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). The
frame is about the texel's smooth shading normal: the structure's vertex
normals interpolated at the texel. Lit with that vector, only `S` follows
the live sun, so lit and shaded faces never swap. The arm's live path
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

**The smooth normal.** The arm reads it per pixel from the normal texture
bound in the `shade` layer's place (`xps_lm_smooth`), sampled at the page's
coordinates with the lightmap's sampler, so it is bilinear across the grid.
The block's `p.w` says the binding holds normals. Where it reads no normal
(`w` under 0.25) the arm lights on the geometric normal. Dynamic binds the
zero layer there, so it lights on the geometric normal, and Dynamic's world
stage is the cluster light ([dynamic-cluster-light.md](dynamic-cluster-light.md)),
which reads none of the bundle's layers.

## The shadow

`S` is `xps_sun_lit_soft`: the soft lookup of
[sun-soft-shadows.md](sun-soft-shadows.md), 2.5 texels
off the surface along the geometric normal (turned to the sun), at
least 1.5 texels wide. The arm passes the smooth normal and the eye too:
where the face the eye sees turns from the sun (or grazes it) and the
smooth normal faces it, the lookup is lifted `SUN_TERMINATOR` world units
towards the sun, so the facet's neighbours do not shade it whole and the
terminator follows the smooth shading. Objects and the split
(`I + D · S`) take `xps_sun_lit`, the same lookup at least a texel wide
with no lift.

## Limits

| Case | Effect |
|---|---|
| A mirrored chart (the bake's tangent sign `-1`) | the bump's response to the sun's azimuth about the normal is mirrored; the flat facing is exact |
| The terminator of a coarse curved surface | a facet turned from the sun is lifted a world unit towards it: a caster nearer than that along the light, on such a facet, casts nothing there |
| An `explicit_lod` pass (no derivatives) | the stored vector: the facing does not move, `S` does |
| The split (`I + D · S`, no bundle) | `D` holds the authored sun's facing: only `S` moves |
| No bake direction (`d.w` 0) or no live sun in the block | the stored vector |

## Not verified

- Nothing on this page has run on a GPU since the filtered lookup: the lab
  check is Coagulation under Dynamic at `sun.yaw`
  5 and 95, `sun.pitch` 35, the field and the cliff base, with
  `lightmap.view 2` (the sun term alone).
- That 2.5 texels off the surface with the receiver's plane keeps steep
  slopes free of acne in the static map, and that the lift clears the
  cliff triangles that went dark as a unit.
- How many of a BSP's charts are mirrored. Storing the tangent sign in
  the bundle would remove the first limit.
- A capture sweep of `render.sun` on 05a_deltaapproach.
