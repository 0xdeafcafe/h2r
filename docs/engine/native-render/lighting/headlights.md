# Vehicle headlights as beams

Status: Built; the live check is pending (see "Not verified").
Code: `crates/engine/engine/src/light_passes.rs` (`takes_headlight`, `spot_implementation`), `crates/extensions/game-render/src/native_lights_glue/host.rs` (`vehicle_owned`, `headlight_beam`, the two stages), `crates/engine/native-render/src/headlights.rs` (`beam`, `reach`, the soft disc), `crates/engine/native-render/src/glow_lights.rs` (the params). Diagnostics: `sim.lights` `host`, `render_bridge::native_lights::outcome`. Tests: `engine/tests/light_passes.rs` (`an_unshadowed_frustum_on_a_vehicle_takes_the_headlight_beam`), `game_render::native_lights_glue::host::tests::a_headlight_beam_draws_the_gel_program_over_the_parts_it_reaches`, `native_render::headlights::tests`, `native_render::glow_lights::tests`.
The [live controls](../../../apps/studio/inspect.md) are `headlights.beam`, `headlights.range` and `headlights.scale`.

Under Lighting Dynamic a vehicle's headlight draws as a soft-edged
cone that reaches far enough to drive by at night. Retail frames draw
retail's program with the light's own constants, unchanged.

| | Retail frames | Dynamic frames |
|---|---|---|
| Program (layer 12) | retail's choice: 3, or 0 for a bright colour B | 3, `lightaccum_frustum_no_specular_gel_tex` |
| Gel (texture 10) | the tag's; none for a gel-less tag | the tag's, else the renderer's soft disc |
| Reach | the tag's falloff and cutoff | times `headlights.range` (2.5) |
| Colour | the tag's | times `headlights.scale` (2) |

## Which lights

```mermaid
flowchart LR
  L[guest-drawn light] --> A{headlights_active}
  A -- no --> E[one stage, every Lighting]
  A -- yes --> T{takes_headlight}
  T -- no --> E
  T -- yes --> R[retail stage, Draws::Replaced]
  T -- yes --> B[beam stage, Draws::Spot]
  R --> F[Retail frames]
  B --> V[Dynamic frames]
```

| Test | Rule | Code |
|---|---|---|
| Frustum | pass flags without the context-zero bit (a sphere, a muzzle flash, is not one) | `engine::light_passes::takes_headlight` |
| No shadow | pass flags without the shadow bit: a shadowed cone keeps the shadowed path | the same |
| Third person | definition first byte without bit 5 (that is the flashlight, [flashlight-spot.md](flashlight-spot.md)) | the same |
| On a vehicle | the light record's driving object (`+0x4c`), else the object it hangs on (`+0x58`), is a live object of type 1; an object's attached `ligh` carries its vehicle at `+0x4c` alone | `host::vehicle_owned`, `guest_layout::view::objects::get` |

No tag or object is named. The rule reads the shape of the light and the
type of what carries it, so any vehicle's lamp of that shape is a
headlight.

## How the beam is made

| Step | Rule | Code |
|---|---|---|
| Gel | the tag's gel bitmap, else the soft disc under datum `0xfffe_fffe` (no tag has index `0xfffe`); the world's gels hold it from load | `native_render::headlights::{GEL, gel_image}`, `native_lights_glue::gels` |
| Program | an unshadowed frustum with a gel bound takes implementation 3 in layer 12 when drawn as a beam; layer 13 is retail's | `light_passes::spot_implementation` |
| Reach | `c[33]`, `c[34]` and `c[35]` (frame words 8 to 19) divided by the range. The fog word `dph(c[32] - v, c[35])` then reaches that much further, and the gel's projective coordinates (rows `c[33]`, `c[34]` over `c[35]`) are unchanged, so the cone keeps the tag's angles | `headlights::beam` |
| Parts | the posed frustum (the candidate's `LightVolume::Projected`: apex, axis, far depth and far half-extents) made `range` times as deep, in one sphere from apex to far face: the structure parts and the open view's objects it meets. The record's bounds (`+0x18`, `+0x24`) are not read; with no posed volume, those bounds scaled about the lamp (`c[32]`) | `headlights::frustum_reach`, `headlights::reach`, `host::parts`, `first_person::wanted` |
| Colour | colours A and B times the scale, encoded again as `0x000497a0` does: over 2 quartered (mode 2), over 1 halved (mode 1), clamped to `[0, 1]` | `headlights::beam` |
| Switch | `headlights.beam` 0 draws the one retail stage under every Lighting | `glow_lights::headlights_active` (the param, and the last walk drew Dynamic) |

### The soft disc

The disc is 64 texels square with its mip chain, grey with alpha 255,
as a `Y8` gel decodes. It is 1 inside 35% of its radius and falls by a
smoothstep to 0 at the rim, so the corners and the border are dark. The
gel spans the frustum, so the lit patch is an ellipse of the tag's field
of view and height stretch.

## Reach and strength

| Value | Default | Range | Why |
|---|---|---|---|
| `headlights.range` | 2.5 | 1 to 4 | A lamp of falloff 3 and cutoff 6 world units fades from 7.5 and ends near 15. At a Warthog's road speed that is one to two seconds of road ahead. 1 is the tag's reach. (**Design**) |
| `headlights.scale` | 2 | 0 to 8 | A lamp at brightness 0.5 lights at about its full colour (at most 0.96), so the colour scale mode stays 0 and the lit materials keep the program variants retail made for it. (**Design**) |

The fog is the only distance falloff of implementation 3 (no
attenuation volume), so the light at a given share of the reach is the
same at every range.

## What turns the light on

| Fact | Evidence |
|---|---|
| An attached light whose function is off stays at record flags 1, unlit and in no cluster: nothing draws it under any Lighting | [native-lights.md](native-lights.md), "Which lights exist" (**E**) |
| The Warthog's `headlights` object function is `driver_seat_power` scaled by `game_can_use_flashlights` | `crates/extensions/game/src/agent_methods/incursion/headlights.rs` (**Code**, read on the Incursion and Coagulation tags) |
| `game_can_use_flashlights` is the byte the script call of that name sets | `sim_script::natives::game::can_use_flashlights` (**Code**) |

So the lamp lights only with a driver in the seat and only after the
level's script allows flashlights. A level that never makes that call
leaves the headlights dark at night, beam or not (**S** for 03a: see
"Not verified").

## Rules and limits

- Retail frames, and a capture under Retail, draw retail's stage alone;
  `sim.hashes` does not move.
- With no gel, retail's stage samples an unbound texture 10 and is
  named once as a gap (`not drawn, lights: host: samples an unloaded
  gel`); the beam binds the disc.
- A shadowed vehicle lamp keeps the shadowed path and its own reach.
- Implementation 3 has no specular term: the beam is diffuse with the
  bump's N·L.
- Incursion's built ground and quick instances light by their own pass,
  `game-render/src/instance_draw/lamp.rs`, which keeps the tag's reach
  ([flashlight-spot.md](flashlight-spot.md), "Incursion surfaces").

## Not verified

- On 03a at night with a driver in the Warthog: `sim.lights` lists the
  headlight with `active` set and `intensity` above 0, and
  `hs.calls '{"builtin":"game_can_use_flashlights"}'` shows the level's
  script allowing flashlights.
- Under Dynamic the road ahead is lit to about 15 units, softly edged;
  under Retail the frame matches a build without this page's code.
- That every lit material the beam meets has implementation 3 (no
  `part_refused` lines naming it).
- That an attached light's record bounds (`bounds_centre`, `bounds_radius`) follow its pose. The retail stage picks its parts by them; `sim.lights` shows them beside `position`, and the light's `host.stages` show the sphere each stage used.

## Checking a headlight live

`sim.lights` carries the host's verdict on each light it was handed
([agent-api-checks.md](../../../extensions/agent/agent-api-checks.md), "sim.lights", `host`):

| `host` reads | Meaning |
|---|---|
| `branch` `every`, `vehicle` false | not taken for a vehicle's: the driving object is not a vehicle |
| `branch` `every`, `vehicle` null | `headlights.beam` off, or the last walk was not Dynamic |
| `branch` `headlight`, `spot` stage `result` `no_part` | its sphere met no lit part: compare `origin` and `radius` with `position` |
| `result` `loading: ...` every frame | a material variant or the model parts never arrive |
| `parts.refused` equal to `parts.met` | every part's pass is refused by name (the log's `pass refused`) |
| `record` `pending: ...` | a pipeline or texture group never completes on the GPU |
| `record` `drawn <n>` and still dark | the draw ran: look at the gel, fog and colour |

## Related

[flashlight-spot.md](flashlight-spot.md),
[native-lights.md](native-lights.md),
[native-lights-constants.md](native-lights-constants.md),
[dynamic-lighting.md](dynamic-lighting.md).
