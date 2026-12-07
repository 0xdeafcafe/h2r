# The live sun's soft shadows

Status: Built. Tests written, not yet run; not yet seen on a GPU.
Code: `crates/formats/shaders/src/psh/wgsl.rs` (`SUN_WGSL`: `xps_sun_shadow`, `xps_sun_cascade`, `xps_sun_lit`, `xps_sun_lit_soft`; `sun_filter_radius` and the `SUN_*` constants), `crates/games/h3-render/src/lights.wgsl` (`h3_cascade_lit`). Tests: `crates/formats/shaders/tests/sun.rs`, `lightmap_arm.rs`, `crates/engine/native-render/tests/world_layers_gpu/sun_world.rs`.
Switch: none (the Lighting row's `dynamic`).

The cascades' lit fraction `S` under Dynamic
([dynamic-lighting.md](dynamic-lighting.md), "The frame") is soft where
the sun's disc makes it soft: crisp where a caster touches the
receiver, wide under a far caster. One function serves every lookup:
`xps_sun_lit` for the split and objects, `xps_sun_lit_soft` for the
bundle arm ([live-sun-facing.md](live-sun-facing.md)) and Halo 3's
`h3_cascade_lit`. The casters' alpha tests (leaves, fences, grates) are
[native-shadows.md](native-shadows.md), "Cutout casters".

## How it works

| Step | What it does | Constant (`shaders::psh`) |
|---|---|---|
| Cascade | the one the fragment's clip `w` falls in; over the last tenth of its depth it is blended into the next, and the last into full light, so no cascade edge is a straight line on the ground | `SUN_BLEND` 0.1 |
| Offset | 1.5 texels along the geometric normal turned to the sun (2.5 for the arm) | |
| Receiver plane | each tap compares against the receiver's own plane at that tap (the depth step per texel from the normal, held to 4 texels of depth per texel), so a wide disc on a slope does not shade the slope | |
| Blocker search | the centre texel and an 8-tap disc as wide as the widest filter, read with `textureLoad`; no blocker: lit; all blocked: shaded | `SUN_MAX_RADIUS` 0.5 world units |
| Filter | 12 compares (each the sampler's 2 by 2) on a disc of radius `gap · SUN_DISC_TAN`, `gap` the mean blocker's distance along the light; never under a texel (1.5 for the arm), at most `SUN_MAX_RADIUS` | `SUN_DISC_TAN`, tan 0.25° (a 0.5° disc) |
| Noise | the taps are a Vogel disc turned per pixel by interleaved gradient noise | |
| Terminator (arm only) | a face the eye sees turned from the sun (or within 0.25 of grazing) whose smooth shading normal faces the sun is looked up `SUN_TERMINATOR` world units nearer the sun, so its own neighbours do not shade it whole | `SUN_TERMINATOR` 1.0 |

The radius is in world units (`sun_filter_radius`), so a caster is as
soft in every cascade.

## Interfaces

- **In.** The sun block, the cascade array and its comparison sampler
  (`SUN_BINDINGS`, `sun_world::SunBlock`, `SunShared`); the block's
  `info[k].x` (texel size) and `info[k].y` (a texel as depth) give the
  world units per unit of depth.
- **Out.** `S` in `0..1`.

## Rules and limits

- Cost: at most 9 loads and 12 compares a pixel, twice inside a blend
  band. No derivatives, so the `explicit_lod` entries take it as is.
- A blocker thinner than the search disc's gaps can be missed: its
  partial shadow is then lit. The centre texel is always read, so a
  contact shadow is not.
- Under the terminator lift a caster nearer than a world unit along the
  light casts nothing on that facet.
- The particles keep their own four-tap lookup (`particle_draw.wgsl`,
  `particle_sun_lit`).

## Evidence

The look it answers: the lab audit of Coagulation under Dynamic (crops
`01-needler-hollow-shadow-row`, `03-centre-south-hard-wedge`,
`04-centre-west-low-lit-band`, `08-cliff-base-lit-patch`,
`14-dynterms-field-sun5-polygon`, `15-dynterms-cliffbase-sun5-sawtooth`):
hard polygon-edged shadows where Retail's are soft blobs.

Not verified: none of this has run on a GPU. The lab check is the same
cameras under Dynamic at `sun.yaw` 5.

## Related

[dynamic-lighting.md](dynamic-lighting.md),
[live-sun-facing.md](live-sun-facing.md),
[native-shadows.md](native-shadows.md).
