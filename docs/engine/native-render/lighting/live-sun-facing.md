# The live sun's facing on a lightmap bundle

Status: Built. Under Lighting Dynamic the layer-3 arm lights each texel with the live sun's facing and the cascades' shade.
Code: `crates/formats/shaders/src/psh/wgsl.rs` (`xps_lm_live_sun`, `LightmapArmBlock::d`), `crates/engine/native-render/src/program.rs` (`ProgramSet::install_bundle`), `gpu.rs` (`GpuWorld::sun_frame`), `sun_live.rs`. Tests: `level_packs::lightmap_bundle::irradiance::live_sun_tests`, `sun_world::tests` (`the_live_sun_param_turns_the_cascades_and_the_block`, `the_programs_find_the_eye_at_clip_w_zero`), `crates/formats/shaders/tests/lightmap_arm.rs`.
Switch: none (Lighting row Dynamic; `render.sun`, the `sun.yaw` and `sun.pitch` params).

```text
render.sun / sun.yaw, sun.pitch
        │  sun_live::direction
        ▼
GpuWorld::sun_frame ── cascades fitted to it ──► S at the fragment
        │                                         │
        └── SunBlock.light ──► xps_lm_live_sun ───┤
                               (the sun in the    ▼
                                texel's frame) ─► k · max(0, dot(sun, n)) · S
```

## The facing

A bundle's sun layer stores the bake's sun in each texel's tangent frame,
and `V` ([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). Lit
with that vector, only `S` follows the live sun, so lit and shaded faces
never swap. Under Dynamic the arm lights with the live sun turned into the
texel's tangent frame instead. The arm cannot see the bake's frame, so it
rebuilds it:

| In world space | In the tangent frame |
|---|---|
| the fragment's geometric normal, `cross(dpdx(wpos), dpdy(wpos))`, on the eye's side (the eye is `xps_sun_world(p, 0)`) | `z` |
| the bake's sun along the surface (`LightmapArmBlock::d`, the manifest's `Sun::direction`) | the layer's `xy` |
| the normal cross that | `z` cross `xy`: the frame is taken as right-handed |

The live sun's dots with the world frame are its tangent coordinates. The
CPU reference is `level_packs::lightmap_bundle::irradiance::live_sun`. At the
bake's sun it gives the stored vector back, up to the difference between
the geometric normal and the stored one. Retail and Vibey keep the stored
vector and `V`.

## Limits

| Case | Effect |
|---|---|
| A mirrored chart (the bake's tangent sign `-1`) | the bump's response to the sun's azimuth about the normal is mirrored; the flat facing is exact |
| An `explicit_lod` pass (no derivatives) | the stored vector: the facing does not move, `S` does |
| The split (`I + D · S`, no bundle) | `D` holds the authored sun's facing: only `S` moves |
| No bake direction (`d.w` 0) or no live sun in the block | the stored vector |

## Not verified

- That the geometric normal and the bake's stored normal agree closely
  enough on curved BSP surfaces that the tag's sun draws as Retail does.
- How many of a BSP's charts are mirrored. Storing the tangent sign in
  the bundle would remove the first limit.
- A capture sweep of `render.sun` on 05a_deltaapproach after this change.
