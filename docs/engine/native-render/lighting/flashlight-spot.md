# The flashlight as a spot

Status: Built; the live check is pending (see "Not verified").
Code: `crates/engine/engine/src/light_passes.rs` (`takes_spot`, `spot_implementation`), `crates/extensions/game-render/src/native_lights_glue/host.rs` (the two stages), `crates/extensions/game-render/src/native_lights_glue/host/first_person.rs` (`wanted`), `crates/engine/native-render/src/glow_lights.rs` (`skips_replaced`, the switch). Tests: `engine/tests/light_passes.rs` (`a_gelled_first_person_light_takes_the_gel_implementation_as_a_spot`), `game_render::native_lights_glue::host::first_person::tests::a_spot_lights_the_objects_with_the_gel_program`, `native_render::glow_lights::tests`.
The [live controls](../../../apps/studio/inspect.md) are `flashlight.spot` and `flashlight.focus`.

Retail's first-person flashlight lights every surface its volume reaches,
inside its cone or not. Under Lighting Dynamic it draws as a
spot inside the cone the `ligh` tag describes, with the
gel's soft edge, the distance falloff, the bump's N·L and nothing behind
the lamp. Retail frames draw retail's program unchanged.

## Why retail's flashlight is not a cone

| Fact | Evidence |
|---|---|
| The Chief's `flashlight` marker carries `flashlight_1p` (definition first byte bit 5) and `flashlight_3p`; both are frusta with a gel, `objects\characters\masterchief\bitmaps\flashlight_gel` (Y8, 128 square), and the no-shadow bit | `h2 lights zanzibar`, `h2 tag zanzibar 'objects\characters\masterchief\bitmaps\flashlight_gel'` (**V**) |
| `flashlight_1p`: field of view (`ligh +0x28`) 50°, height stretch (`+0x24`) 1, near width (`+0x20`) 0.1, falloff distance (`+0x2c`) 2, cutoff distance (`+0x30`) 6, colour 0.72 0.74 0.91. `flashlight_3p`: the same cone, range 5, brightness 0.6 | `h2 lights` (**V**) |
| Layer 12 takes implementation 4 for a bit-5 light (`0x00030da0`, `engine::light_passes::diffuse`) | **E**, [native-lights-constants.md](native-lights-constants.md), "Implementations" |
| Implementation 4, `lightaccum_frustum_tex_first_person_change_color`, samples no gel: stage 3 is `default_detail`. Its vertex program writes `oT0`..`oT2` (albedo, light vector, bump) and `oFog = dph(c[32] - v, c[35])`, a depth along the axis; nothing bounds the cone | `h2 shader 03a_oldmombasa 'scenarios\shaders\solo\spacestation\tile_metal_dark'`; `h2 extract-shaders`, then the `shaders` corpus example `--dump` of the program (**V**) |
| Implementation 3, `lightaccum_frustum_no_specular_gel_tex`, projects the gel: `oT3 = (dph(p, c[33]), dph(p, c[34]), …, w)`, `oD0.w = dph(c[32] - p, c[36])` (in front of the lamp), the same `oFog`; stage 3 is engine texture 10 (the gel) with border addressing (sampler address 4) | the same dumps (**V**) |

So the first-person flashlight lights the whole of every part it meets,
fading only with depth along its axis. Its third-person twin, which other
players see, is the gelled program.

## How it works

```mermaid
flowchart LR
  G[guest-drawn light] --> T{takes_spot}
  T -- no --> E[one stage, every Lighting]
  T -- yes --> R[stage: implementation 4, Draws::Replaced]
  T -- yes --> S[stage: implementation 3, Draws::Spot]
  R --> F[Retail frames]
  S --> V[Dynamic frames]
```

| Step | Rule | Code |
|---|---|---|
| Which light | definition bit 5, a gel bitmap bound (`LightConstants::gel`, `engine::light_passes::gel`), neither the context-zero nor the shadow flag | `light_passes::takes_spot`, `Sphere::takes_spot` |
| Retail stage | the light's passes as before, implementation 4; drawn where the frame does not emit glow | `Draws::Replaced`, `Stage::campaign_evolved_replaced`, `glow_lights::skips_replaced` |
| Spot stage | layer 12 takes implementation 3 (`SPOT_IMPLEMENTATION`) over the structure, placements and the open view's objects; layer 13 is retail's (none for this light) | `light_passes::spot_implementation`, `host::parts`, `first_person::wanted` |
| Cone and angles | The tag supplies the field of view, near width and height stretch. Focus magnifies the transverse components of the two gel rows (`c[33]`, `c[34]`) in a copy for the spot stage. | `native_lights_glue::host::focused_spot` |
| Soft edge | the gel's own falloff; outside the frustum the stage reads its border colour (`border_scope`), behind the lamp too (`behind_scope`) | [native-lights.md](native-lights.md), "Behind the light" |
| Distance | the fog word `c[35]` the frame block holds from the falloff and cutoff distances | the guest program |
| Bump | the material's bump stage dotted with the normalisation cube's light vector | the guest program |
| Shadow | the guest's shadowed path draws it, its layer 12 multiplied by layer 11's marks, which carry the gel | `native_lights_glue/host/shadow.rs` |
| Switch | `flashlight.spot` 0 draws the one retail stage under every Lighting | `glow_lights::spot_enabled`; the host makes the spot only while `glow_lights::spot_active` (the last walk drew Dynamic) |

## Focus

At the default focus of 1.2, the illuminated circle on a wall is about
five sixths of the authored diameter. The gel keeps its soft edge. The
projection along the lamp axis, colour, sway, distance falloff and cutoff
stay fixed.

A focus of 1 preserves the original projection. The range is
1 to 2 to keep the beam inside the geometry selected for the light.

[Halo 3 surfaces](../../../games/h3/dynamic-lighting.md#the-response-dynamic_light)
use a cone exponent for focus. Both paths use the existing light pass.

## Incursion surfaces

The generated terrain and quick instances draw outside the BSP light
lists. At frame start, `game-render/src/instance_draw/lamp.rs` reads
the local biped's ramped integrated light level. The beam follows
the drawn camera within one world unit of the biped. In a vehicle the
beam instead follows the live Warthog headlight marker and intensity,
matched by the parent datum and light definition.

`native-render/src/models.wgsl` applies a soft analytic cone and diffuse
facing term to these surfaces. Both beams end at six units. The flashlight
starts fading at two units and the headlights at three.

This pass has no
gel texture or separate shadow map. Draft instances stay flat.

## Rules and limits

- Retail frames, and a capture under Retail, draw implementation 4 alone;
  `sim.hashes` does not move.
- A material with no implementation 3 in its layer-12 pass is refused by
  name and the spot leaves that part dark.
- Implementation 3 has no specular "change colour" term (`v[10]`,
  `v[11]`) and no detail stage: the spot is the gel's diffuse alone, as
  `flashlight_3p` is in retail.
- Under Dynamic the flashlight has no shadow: `local_shadows::Source::of`
  keeps the no-shadow bit (`cone_shadows::NO_SHADOW`). A spot shadow map
  there means a receiver for the gel program, which is not built.
- The first-person pass over the Chief's own arms and gun
  (`Glue::first_person_light_items`) keeps retail's program.

## Not verified

- In a dark corridor on 03a with the flashlight on: under Retail the
  wall beside the beam is lit; under Dynamic only the gel's
  circle is, softly edged, fading by 6 units.
- That every lit material of the corridor has implementation 3 (no
  `part_refused` lines naming the spot).
- That the frame rows of the special frame (definition flags `0x20` and
  `0x40000`, the swaying first-person frame) project the gel where the
  camera looks.

## Related

[native-lights-constants.md](native-lights-constants.md),
[dynamic-lighting.md](dynamic-lighting.md),
[emitted-lights.md](emitted-lights.md),
[headlights.md](headlights.md) (the same gel program for vehicle headlights).
