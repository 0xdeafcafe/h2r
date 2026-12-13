# The live sun's shadow lookup

Status: Built. Tests written, not yet run; not yet seen on a GPU.
Code: `crates/formats/shaders/src/psh/wgsl.rs` (`SUN_WGSL`: `xps_sun_shadow`, `xps_sun_shadow_at`, `xps_sun_map_lit`, `xps_sun_lit`, `xps_sun_lit_soft`; `SUN_MOVING_SCALE`, `SUN_TERMINATOR`), `crates/games/h3-render/src/lights.wgsl` (`h3_cascade_lit`), `crates/engine/native-render/src/particle_draw.wgsl` (`particle_sun_lit`). Tests: `crates/formats/shaders/tests/sun.rs`, `lightmap_arm.rs`, `crates/engine/native-render/tests/world_layers_gpu/sun_world.rs`.
Switch: none (the Lighting row's `dynamic`).

The lit fraction `S` under Dynamic
([dynamic-lighting.md](dynamic-lighting.md), "The frame") is the lesser of
two shadow maps' lit fractions: the static world's and the moving
casters'. One function serves every lookup: `xps_sun_lit` for the split and
objects, `xps_sun_lit_soft` for the bundle arm
([live-sun-facing.md](live-sun-facing.md)) and Halo 3's `h3_cascade_lit`
(through `xps_sun_shadow_at`, which takes the world position the pass
already has). The casters' alpha tests (leaves, fences, grates) are
[native-shadows.md](native-shadows.md), "Cutout casters".

## How it works

| Step | What it does |
|---|---|
| Fade | past the shadow's distance (`split.y`, clip w) the fragment is lit; from `split.x` to it the result fades to light, so the maps' reach is not a line on the ground |
| Offset | 1.5 texels of the map along the geometric normal turned to the sun (2.5 for the arm) |
| Bias | one texel of depth, plus 1.5 texels of the receiver's slope: `sqrt(1 - c^2) / max(c, 0.2)` for `c = n.l`, at most 4 |
| Taps | 4 hardware bilinear compares (`textureSampleCompareLevel`) half a texel apart in each map: a 3 by 3 texel footprint |
| Maps | slot 0 the static map, in the layer `split.z` names; slot 1 the moving map, in the corner (`SUN_MOVING_SCALE` of the width) of layer 2; the result is `min` of the two. A map reads light outside it and over the last fifth of its width |
| Terminator (arm only) | a face the eye sees turned from the sun (or within 0.25 of grazing) whose smooth shading normal faces the sun is looked up `SUN_TERMINATOR` world units nearer the sun, so its own neighbours do not shade it whole |

There is no blocker search and no Vogel disc: the penumbra is the
bilinear footprint, one to three texels (0.1 to 0.5 world units), not the
sun disc's.

## Interfaces

- **In.** The sun block, the depth array and its comparison sampler
  (`SUN_BINDINGS`, `sun_world::SunBlock`, `SunShared`); `info[k].x`
  (texel size) and `info[k].y` (a texel as depth) per slot; slot 2 is empty
  (its rows put every point outside).
- **Out.** `S` in `0..1`.

## Rules and limits

- Cost: at most 8 compares a pixel, none outside the maps. No
  derivatives, so the `explicit_lod` entries take it as is.
- Objects farther than `MOVING_HALF` (24 world units) from the camera
  cast no shadow.
- A caster thinner than a texel of the static map (0.25 world units) is
  lost to it.
- Under the terminator lift a caster nearer than a world unit along the
  light casts nothing on that facet.
- The particles keep their own lookup (`particle_sun_lit`): the same two
  maps, four taps each, no slope.

## Evidence

Not verified: none of this has run on a GPU. The look it replaces:
the lab audit of Coagulation under Dynamic (crops
`01-needler-hollow-shadow-row`, `03-centre-south-hard-wedge`,
`04-centre-west-low-lit-band`, `08-cliff-base-lit-patch`,
`14-dynterms-field-sun5-polygon`, `15-dynterms-cliffbase-sun5-sawtooth`)
wanted soft shadows where Retail's are soft blobs; the one-map design
trades the disc penumbra for a cheaper lookup, and the lab check is the
same cameras under Dynamic at `sun.yaw` 5.

## Related

[dynamic-lighting.md](dynamic-lighting.md),
[live-sun-facing.md](live-sun-facing.md),
[native-shadows.md](native-shadows.md).
