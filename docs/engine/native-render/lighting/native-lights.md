# Native renderer stage 4: lights and shadows

Status: Partly built. The Rust game view gathers light references from its portal flood and runs the per-view retail ranking and fade. Native diffuse and specular stages draw the ranked lights and host lights over visible BSP sections, placements and posed scene objects. A selected projected light with a dynamic shadow draws its casters, receivers and layer 14 from native groups before its lit layers. First-person relighting, object-shadow masks and animated gels need scene producers in the Rust frame. Live coverage is unverified.
Code: `crates/engine/engine/src/render/light_gather/typed.rs`, `crates/engine/render-bridge/src/native_lights.rs`, `native_lights/view.rs`, `native_lights/chosen.rs`, `native_lights/host.rs`, `crates/extensions/game-render/src/native_lights_glue.rs`, `native_lights_glue/models.rs`, `native_lights_glue/host.rs`, `native_lights_glue/host/shadow.rs`, `crates/engine/native-render/src/lights.rs`, `light_gpu.rs`, `light_models.rs`, `crates/engine/scene-extract/src/layout/light_passes.rs`, `crates/engine/scene-extract/src/light_groups.rs`, `crates/engine/scene-extract/src/lights/gather.rs`, `crates/engine/frame-scene/src/light_group.rs`. Constants, implementations and the native look are in [native-lights-constants.md](native-lights-constants.md). Tests: `scene_extract::lights::gather::tests`, `crates/engine/render-bridge/tests/native_lights.rs`, `native_lights_split.rs`, `crates/engine/engine/tests/light_passes.rs`, `light_constants.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

Part of [native-renderer.md](../native-renderer.md). The dynamic lights are not layers of the scene list: after layer 7, `render_scene_passes` calls `render_dynamic_lights` (`0x00031c80`, `points::RENDER_DYNAMIC_LIGHTS`), which gathers each visible light's geometry into a list of its own and draws layers 10 to 14 over it, one light at a time.

| Path | Guest entry | Where it draws | Page |
|---|---|---|---|
| Dynamic lights | `0x00031c80` (per light `0x00031170`) | layers 10 to 14, one light at a time, after layer 7 | this page |
| Object shadows | `0x000335e0` (per caster `0x00032350`) | layers 10 and 11, before layer 7 | [native-shadows.md](native-shadows.md) |
| First-person lights | `0x000404b0` | layers 11 to 14 over the first-person view, after the scene | this page, "First-person lights from the scene" |
| Shader gels | `0x0003a550` | target 13 | [native-gels.md](../objects/native-gels.md) |

[native-lights-constants.md](native-lights-constants.md) holds the light's constants, the engine textures and implementations, and the native look. [native-shadows.md](native-shadows.md) covers layers 10, 11 and 14.

```mermaid
flowchart LR
  G[view portal flood] --> F[visible handles]
  F --> R[rank and fade per view]
  R --> C[frame scene light items]
  C --> P[diffuse and specular stages]
```

## Stage 4: lights and shadows

The light path in the order the game draws it ([vibey-lighting.md](vibey-lighting.md), "The light render path", has the light records and the definition flags).

### Which lights exist (Code, `h2 disasm`)

Three constructors make the records the light pass ranks. The sim's
tick walk and record update (`sim_objects::lights`) run over all of them.

| Constructor | Made by | Flags at birth (`+2`) | World position (`+0x84`) |
|---|---|---|---|
| `0x000c0520`, placed | `0x000c09c0` (from the game activation `0x0018f01b` and from `0x0015a07f`), one call per scenario light placement (`scnr +0xe8`, `0x6c` bytes; palette `+0xf0`) | 5 (live, placed), and `0x20` when the placement byte `+0x3e` has bit 2 | the placement's, at once; `+8` holds the placement index |
| `0x000c0230`, an object's attachment | object creation (`0x000bedb9`) | 1 (live), or 0 when its argument byte has bit 0 | none until the link (`0x000c2d00`) poses it at the owner's (`+0x4c`) marker (`+0x54`) |
| `0x000c0350`, an effect's light part | effects (`0x0017acab`, `0x0017acdd`) | 1, or `0x11` (timed) | the effect's point, or local to a marker parent `+0x58` |

The record update `0x000c0c80` sets the active bit (2) only while the
light is lit: intensity above 0 and a colour above 0. The link
`0x000c2d00` returns at once for a light that is not active. An attached
light whose function is off (a muzzle flash, a headlight with no driver)
stays at flags 1 with its world position 0 and lists in no cluster. That
is retail's state, not a missing write.

`0x000c0520` skips a placement whose definition has no `+0x94` reference
when the definition's bit 0 is set, or when the placement's word `+0x40`
is 3 (lightmaps only) and the options mode (`[[0x004e6948] + 8]`) is
neither 4 nor 5. A campaign is mode 1 and a multiplayer game mode 2,
so there a lightmaps-only fixture is never a dynamic light: its light is
in the lightmap ([gpu-lightmaps.md](gpu-lightmaps.md), step 5b).

Lighting Dynamic keep the rule: a lightmaps-only placement
is never a live light under any Lighting value. Its light is in retail's
lightmap, and under Lightmaps Rebaked in our bake, which takes every
placement as the tools did ([gpu-lightmaps.md](gpu-lightmaps.md)); drawing
it live as well would count it twice.

Coagulation has 21 placements. Twenty (`mp_sphere_blue`, `_red`, `_white_darker`) are
`+0x40` 3, so the game makes one placed light: placement 12,
`coag_underwater_light` (`+0x40` 1), a frustum at (105.41, -107.44,
2.26), colour 0.24 0.27 0.41. The map's other dynamic lights are its
weapons' and vehicles' attachments and effect parts (`h2 lights
coagulation`).

`0x000c00a0`, the last call of the objects' BSP activation `0x000b6bb0`,
links every light with no owner and no marker parent (the placed ones)
into the new BSP's clusters. `0x000c0110`, the first call of the
deactivation, takes the linked lights out of the lists. The lights table
reads the guest's array again right after each one
(`sim_objects::table::lifecycle`, `Host::lights_changed`).

`sim.lights` names each light's constructor (`source`) and a placed
light's `placement` ([agent-api-checks.md](../../../extensions/agent/agent-api-checks.md), "sim.lights").

### Glow lights

Under Lighting Dynamic each visible glowing object (a
self-illuminated material, no `ligh` of its own) casts a live sphere
light of its glow's colour, drawn as a host light in those frames alone.
Retail draws none. [glow-lights.md](glow-lights.md) has the design.

### The path (Code, `h2 disasm`)

- **Visible lights.** `0x00031c80` builds the visible-light list
  from the main view's cluster light references and its supplementary
  unclustered player lights. `0x00031910` checks the handles at
  `[0x00547f98]` and accepts up to 128. Each accepted row holds the
  light datum, root owner, weight from the light record's `+0x100`
  and a separate projected-size priority. `0x0004a7c0` merges the rows
  by datum into a per-view history of up to 32. `0x0004ac30` promotes
  local lights, suppresses duplicate owners with exceptions, orders the
  remaining rows by projected size and fades their weights towards a
  budget of three (`visible::RETAIL_LIMIT`; Lighting Dynamic ranks
  `lights.budget`, [dynamic-lighting.md](dynamic-lighting.md), "Gunfire and explosions"). Lights fading out can still draw. For each
  light above the weight threshold (`[0x0045dc58]`) it re-poses an attached light
  (`0x00031dac`), poses its volume (`0x000c17f0`), takes a slot of the
  first-person table for it (the table at `0x004c6700`, eight slots of
  `0x408` bytes, the datum at `+0x400`, count `[0x00509440]`), decides
  the shadow (`0x00031e02`), fills the light's visibility struct
  `0x0054aa68` (`0x000c1d90`, `0x001320f0`, `0x00031660`, and the extra
  call `0x00031c20` for definition bit 22), writes its render records
  (`0x0002cb30`, `0x00133390`, `0x00133520`, `0x00133720`) and their
  part visibility (`0x00044720`), and calls `render_light_passes` once.
  The passes fill the light's item lists `0x004c1a60` and `0x004c1a78`
  from those records (`0x00040e90`). Step by step in
  [native-light-gather.md](native-light-gather.md).
- **One light's passes.** `0x00031170` (`points::RENDER_LIGHT_PASSES`; its
  only caller is `0x00031f26`): EAX the `ligh` datum, ECX a context from
  `0x000c17f0` (the posed light volume, decoded by
  `engine::render::light_volume`). Its first word is the effective shape
  after a scenario placement override. A sphere (zero) sets per-light
  flag bit 0, while a nonzero shape passes the shape test for casting
  a shadow. The stack holds `(light
  datum, &position, shadow byte, weight)`, `ret 0x10`. It sets the light's
  constants (`0x0004a1e0`, which takes 1024.0) and the flags
  `[0x004ba014]` and `[0x004ba018]`, then: with the shadow bit, the shadow
  projection (`0x00048ee0`, `0x24` dwords at `0x004c9798`) and layer 10
  (shadow generate into target 9, cleared to depth 1.0); layer 11 (shadow
  apply, `ShadowFunc GREATER`) when shadowed, bit 1 or definition bit 5;
  `0x00030ed0` when shadowed, the byte at `[0x00510c50]+5` set and
  `[0x004ba134]` positive (not traced); layer 14 (opaque,
  depth write, role unknown); layer 12 (diffuse) and, with bits 0 and 1,
  layer 13 (specular), each on `0x004c1a60` through the layer draw
  (`0x00044550`). Before each of layers 11, 14, 12 and 13 it sets
  stencil mode 0 (`0x00015370`, the test off); it sets none before
  layer 10. It ends by turning stencil off, clearing the scissor,
  setting the view's target back (`0x00014bc0`) and zeroing both flag
  words. `scene_extract::layout::light_passes` gives the steps a light's
  flags and lists make, and each light goes into the frame scene's open
  view with them (`frame_scene::SceneLight`, framescene.md, slice 3).
- **Object shadows.** `0x000335e0(mode)` (from `0x0002c021`, before layer
  7) picks up to 32 casters (`0x00033400`, entries of `0x14` bytes) and
  calls `0x00032350` (stdcall, two words of the entry, `ret 8`) for each:
  its constants and projection (`0x0004a1e0`, `0x00048ee0`), layer 10
  into target 10 (S: 128x128,
  flags `0x14`: bit 4 picks that target) and layer 11 over what the
  shadow falls on.
- **First-person lights.** `0x000404b0` (from `0x0002c2b9`, after the
  first-person draw `0x0003fdf0`) draws the recorded lights again over the
  first-person view. Its table (`0x004c6700`, `0x408` bytes an entry, the
  count at `[0x00509440]`) holds per light up to 32 render records
  (`0x20` bytes each), then the light datum at `+0x400` and the record
  count at `+0x404`; the gather's record at `0x004c6b00` is the datum of
  the first entry. Per entry with records it rebuilds the light's list
  `0x004c1a60` from them (`0x000402b0`: the records copied into the
  render records at `0x004ba138`, their items built by `0x00041040`),
  poses the light volume (`0x000c17f0`, a local of its frame) and calls
  `0x0004a1e0` at `0x0004057e` (EDX the datum, shadow 0, weight 1). It
  sets the flags itself: bit 0 when the volume's first word is 0, bit 1
  when a colour B global is above 0, no shadow bits
  (`light_passes::first_person_steps`). Then, each after stencil mode 0
  and drawn when the list's mask has its layer: layer 11 on the view's
  target, 14 on target 1, 12 on the view's target and, with flag bits 0
  and 1, 13 on the view's target. The layer draws return to
  `0x00040642`, `0x000406ab`, `0x00040718` and `0x0004079c`
  (`render_bridge::native_lights::FIRST_PERSON_LAYERS`).

### The visible-light gather in Rust

The list at `[0x00547f88 + 0x10]` that `0x00031910` ranks is built by the
main view's visibility gather, and `scene_extract::lights::gather` builds
the same list from sim data (`h2 disasm 0x00132220`, `0x00132a30`,
`0x000c3140`, `0x000c3950`, `0x00163c80`). It reads no front-end
product: `read_world` takes the light datums, the light references per
cluster (heads `[0x004e0310]`, nodes `[0x004e0314]`), the tag table and
the capacity of the list's allocation, and `gather` takes the view's
visible clusters and clip from `scene_extract::visibility`. The guest
indexes the datum array, the node pool and the heads unchecked
(`0x00132a30`, `0x0013246e`), so `read_world` refuses only a missing
array or an unmapped read; a slot past an array's end is a record it
reads, and `active` skips it. `read_world_why` names the read that
failed, and the `one_frame: light reference partition unreadable` gap
prints it.

- Per visible cluster, in the order reached, each referenced light is
  tested by `0x00132a30`: live, brightness and colour tests
  (`0x000c3140`, as `visible::active`), not already stamped, then the
  clip of the view's mode over the light's bounds (`+0x18`, `+0x24`): the
  cluster's frusta, the view sphere plus the light's radius, or none.
  View flag `0x80` takes a light the clip rejects.
- A light is appended only below capacity minus one (`0x00163c80`) and
  stamped only when appended, so a clipped or refused light can still be
  listed through a later cluster, and a light in two clusters is listed
  once.
- The tail (`0x00132589`) follows for a view whose start cluster is set:
  the first four lights in slot order that `0x000c3950` takes (owner test
  `0x00031520`, definition bits `0x20` and `0x40000`, none when the view
  index `[0x004b9ed4]` is `-1`), each appended when it has no cluster, is
  live and is not stamped.
- View flag `0x10` lists no lights.

The order of the result is the guest's append order, which the ranking
reads. `the_light_gather_equals_the_guest_list` runs a fixture with lights
inside and outside the view, one behind a portal, one not live, one
listed from two clusters and the player-only tail, and compares the
result with the guest's list read from guest memory.
`the_gather_stops_at_the_guests_cap` covers the capacity.

The light frame is a cut producer (`render_bridge::cut::CUTS`, row
`dynamic_lights`); the gather feeds `native_lights::draw_view`.

### The light pass in the one frame

`native_lights::draw_view` runs once per game view, after the view's
visibility (`render_bridge::one_frame`). It gathers the view's light
references from the flood, ranks them as `0x00031910` does (history
writes included), takes the candidates' constants from
`scene_extract::lights::candidates_with_weights`, and puts the candidates
and the host's own lights into the scene (`scene_step::frame_lights`).
`Host::draw_view_lights` then draws each ranked light and each host light
as a sphere over the visible BSP sections, placements and posed scene
objects (`native_lights_glue/host.rs`, `frame_light_items`): layers 12
and 13 with the constants extraction made for the light
(`native_lights::chosen::ready`, `native_lights::host::constants`).

The ranking (`light_gather::visible::from_handles`) and the candidate
builder test the same eligibility, `candidate_eligible` (through
`native_scene_lists::light_candidate_eligible`), so every selected light
has a candidate. The builder also needs the record to pass
`LightRecord::check`. A scenario-placed light (flag 4) keeps its aim
point in `+0x90`, not `position + forward`, and `check` takes it as it
is (`a_selected_placed_light_aimed_past_its_forward_has_a_candidate` in
`native_lights/view.rs`).

The guest's `0x00031c80` and `0x00031170` never run. A frame with no
renderer set (`native_lights::has_host`) draws no light. What the one
frame cannot take panics by name:

| Panic | When |
|---|---|
| `one_frame: light host` | no host is set when a view has lights |
| `one_frame: selected light <handle> (definition <datum>) has no candidate: <reason>` | the ranking selected a light the candidate builder refused; the reason is the record's `LightRecord::check` error, or a tag or field that did not read |
| `one_frame: light <handle> constants or animated gel` | a selected light has no constants, or its gel is a shader's |
| `one_frame: light <handle> shadow projection` | a light whose shadow byte is set has no shadow projection in its constants |
| `lights: light <handle> shadow map of <size>, outside target 9` | the projection's map is larger than target 9 (512x512) |
| `lights: a light's shadow map whose depth does not read as bits` | target 9's depth is not single-sampled `Depth32FloatStencil8` with texture binding |

A shader gel's steps have no scene producer in the one frame yet. A
light's layers 10, 11 and 14 are in "Dynamic shadows from a light".

### Counters

The light pass counts each step in the frame record (`timeline::native::Stage::Lights`):

| Column | Counted by | Holds |
|---|---|---|
| `native_lights_walk_views` | `native_lights::draw_view` | the views the light pass ran for; with `walk_examined` at 0 the views gathered no light, with both at 0 the pass never ran |
| `native_lights_walk_examined` | `native_lights::draw_view` | the lights the view's flood gathered |
| `native_lights_walk_suppressed` | `native_lights::draw_view` | gathered lights the ranking left out: not a candidate, ranked or faded out |
| `native_lights_examined` | `Glue::frame_light_items` | lights handed to the host: ranked, host and Vibey's own |
| `native_lights_scene_stages` | `native_lights_glue::push_at` | light stages pushed into the frame |
| `native_lights_scene_dropped` | `native_lights_glue/host.rs`, `unlit` | ranked or host lights that drew nothing this frame |

A dropped light is named once by the gap `one_frame: light <handle> <why>`:
`constants or animated gel` (no constants, a shader gel, or no sphere),
`host constants`, or `meets no lit part in the view` (no structure part in
its sphere has a lit material pass, and no object part meets it). A light
still loading (its world, a material variant, the model parts) is neither
drawn nor dropped. On a Halo 3 level a light that a Halo 3 surface took
(`h3_render::lights::offer`, which lights those surfaces in their own pass)
is not named for meeting no Halo 2 lit part: that is the Halo 3 path's draw.

A light's colour is the record's two colours (`+0xd4`, `+0xe0`), which the
sim's record update `c0c80` writes from the `ligh` colours, the colour
function and the owner's damage (`sim_objects::lights::record`). The
light's globals weight them (`engine::light_constants::light_globals`,
frame `+0x50` and `+0x5c`), the constants carry them (`colour_a`,
`colour_b`), and the pass puts them in the registers the material's own
layer-12 and layer-13 passes read (`light_look::colour_uniforms`). The
passes are the material's retail passes translated
(`program::translate_pass`), so a bumped material lights its bump map per
pixel through engine texture 1, the vector normalisation cube, as retail does.

### Entry state

The geometry draw's prologue `0x0004d640` sets three things beyond an
entry's bindings, and its epilogue `0x0004d720` puts them back. The
entry carries them (`frame_scene::EntryState`, read by
`scene_extract::light_groups::entry`):

| State | Where | The host draws it with | Held when |
|---|---|---|---|
| `aux_depth` | bit 11 on a record, an object's or the structure's (`0x0004d6a2` tests the flags alone): the auxiliary state toggle `0x00012d50` (the first person's arms and weapon) | the toggle's `c[0..3]` and clip range (`light_gpu::model_part`, `object_program_gpu::with_aux_depth`) | the device holds the toggle's values off (`native_objects_glue::aux_depth_at_rest`) |
| `fade` | the record's fade byte `+0x1a` below `0xff`: a stipple pattern | nothing: unmasked | the stipple is off and at rest (`stipple_off`, `stipple_at_rest`) |
| `shader_flag`, `structure`, `uncopied` | the shader's flag bit 0 (`+0x16`); the active structure's parameter block (`+0x214` above 0); the frame's structure target copy not made (`0x00509430`) | nothing: the guest's prologue uploads the block (`0x0003c650`, `0x0003d000`) and a program with flag bit 20 makes the copy (`0x0003bea0`) | `structure`: the device and the engine hold every word of the upload (`native_objects_glue::structure_at_rest`). `uncopied`: no pass of the layer's draws has flag bit 20 (`LightProgram::copies_target`) |

- `shader_flag` alone always holds (its residency request sets no device
  state); the rest is the R1 object items' rule
  ([native-objects-fade.md](../objects/native-objects-fade.md)).
- Every light and shadow layer takes an entry with state
  (`light_groups::state_taken`), and the host draws it the same way in
  each (`native_lights_glue::entry_state`). On the per-handler path
  (`dispatched_entry`) it stays `State`, as does a toggle whose values
  do not read.
- The host checks again at the draw (`gathered_draws`), and a flagged
  entry before the frame's copy drops the light when a program of the
  layer has flag bit 20 (`lights: host`).

Tests: `an_objects_toggle_and_a_fade_byte_are_the_entrys_state_and_every_light_layer_takes_it`
(`scene_extract::light_groups`),
`a_flagged_shader_is_entry_state_with_the_structures_block_and_the_frames_target_copy`,
`a_part_toggling_the_auxiliary_state_draws_with_its_rows_and_clip`
(`native_render::light_gpu`).

### Visible subparts

The emitter `0x0004daa0` draws a record's visible subparts, not the
whole part, when they fall short of it: spans of the part's source
indices (`scene_extract::layout::world_ranges::emissions`). In strip
topology each subpart is its own strip; in list topology consecutive
ones are one list. The entry carries the spans (`LightEntry::subparts`;
`None` is the whole part).

The native buffers hold each part's triangles in source order, the
degenerate ones dropped, and for the world those naming a vertex past
the section's. `native_render::subpart_map::TriangleMap` counts the kept
triangles before each source position, so each span is one native range:

| Topology | A span maps when | Else |
|---|---|---|
| list | it starts and ends on a triangle | no range |
| strip | it starts at an even position | the span's native triangles |
| strip | it starts at an odd position: a sub-strip winds each window by its parity from its own start, so every triangle winds the other way | the same native triangles, drawn with the front face reversed |

- Every layer takes an entry with subparts (`light_groups::taken`): the
  shadow layers draw the spans as diffuse and specular do. Only the
  per-handler path stays `Subparts`.
- The host draws a structure entry's spans from
  `world::light_parts::ResidentRanges::subpart_draws_wound`, an object's
  from `LightModels::part_wound`, each range with whether it winds the
  other way. Such a range is a draw of its own, its pass's cull with the
  front face reversed (`program::reversed_winding`, `Planned::cull`); a
  pass that culls nothing is unchanged. Layers 10, 11 and 14 split a
  model entry's ranges the same way (`split_wound`), and a structure
  run keeps each range's winding.
- A span past the part or off a triangle has no range: the light is
  refused (`lights: host`).

Tests: `visible_subparts_short_of_the_whole_part_are_the_entrys_spans_in_every_layer`
(`scene_extract::light_groups`),
`a_strip_with_degenerates_maps_each_even_sub_strip_to_its_own_native_triangles`
(`subpart_map`; its odd start is `wound`'s reversed range),
`a_reversed_winding_flips_the_culled_face_s_front_and_leaves_an_unculled_pass`,
`visible_subparts_of_a_strip_with_degenerates_draw_their_own_native_triangles`
(`world/light_parts.rs`),
`an_object_entrys_visible_subparts_draw_their_own_triangles_of_a_strip_with_degenerates`
(`light_models.rs`).

### Dynamic shadows from a light

Retail's loop sets a light's shadow byte (`0x00031e02..0x00031e37`) when
all four hold, and `native_lights::view` decides it the same way
(`shadow_byte`, `casts`):

| Test | Where |
|---|---|
| definition bit 3 clear | the `ligh` definition's flags |
| dynamic shadows on | `[0x004ba020]` nonzero |
| strength above the threshold | record `+0xf8` above `[0x0045dbd8]` (0.0, `comiss`/`jbe`: a NaN casts nothing) |
| not a sphere | the posed volume's kind nonzero |

A light with the byte takes its shadowed constants and its projection
(`scene_extract::lights`, through
`engine::shadow_constants::shadow_globals_for_casting_light`, which takes
the casters' scene bit 10 as set: the native frame never writes
`[0x004c1a80]`). `0x00031170` keeps the byte only when the caster list
has layer 10 (`0x0003119b`); with no caster the light draws unshadowed.

`native_lights_glue/host/shadow.rs` builds the groups (`0x00031660`,
`light_gather::geometry`) from the parts the light's sphere meets:

| Row | Lit (list 1, `0x1000`) | Casts (list 2, `0x2000`) |
|---|---|---|
| structure (clusters, placements) | always | unless definition bit 16 |
| object | its owner's bits (`0x3800`, `owner_flags`), every object with no owner | the same, unless definition bit 17 |

Each material's implementation comes from the layer's chooser
(`0x00015d70`; none when the template has no pass in the layer): layer
10 `shadows::generation` (2 structure, 1 object depth), layer 11
`shadows::application`, layer 14 implementation 0. The steps, all at
`Slot::Opaque` in the frame graph:

```mermaid
flowchart LR
  B[bind target 9, clear depth 1 stencil 0] --> C[layer 10 casters, c40..48]
  C --> F[freeze D24 bits]
  F --> R[layer 11 receivers on the view target]
  R --> O[layer 14 on target 1]
  O --> L[layers 12 and 13, shadowed constants]
```

- The casters draw in the map's viewport of target 9 (`caster_view`,
  `c[10]` and `c[11]` from the map size).
- `Freeze` turns the region the casters drew into a depth-bits map on
  each copy (`frozen_size`, `gfx::depth_bits::DepthBits::convert_region`),
  and the receivers sample it as `LightDraw::shadow_map`.
- No new pipeline: every step uses the shadow-look programs and the light
  stage (`resolver.world_shadow`, `world_receiver`, `model_shadow`,
  `model_receiver`).

Tests: `the_shadow_byte_takes_the_loops_four_tests`,
`a_placed_frustum_lamp_casts_with_dynamic_shadows_and_a_strength`
(`native_lights/view.rs`), the groups, choosers and map tests in
`native_lights_glue/host/shadow.rs`, and
`the_mode_follows_the_casters_bit_then_the_falloff`
(`engine::shadow_constants`).

Retail steps not drawn: the layer-begin polygon offset (`0x000495e0`)
and the additional casters (`0x00030ed0`). The owner match compares the
owner, not the root owner, and the rows come from the sphere test, not
retail's frustum visibility.

### Gathered light and shadow geometry

A sphere light draws the world's structure parts (clusters and
placements) from the world's buffers, in the order of the world's indices
(`native_lights_glue/host.rs`, `parts`), and the posed scene objects it
meets from model parts (`LightModels::part_wound`): each entry a draw
of its own, in the sorted order with duplicates kept, a part that is not
held refused by name. A part whose pass the light programs cannot read (`Keep::Refused`: an unsupplied constant, a fog-register read) is named once and left out of its light or shadow; the other parts draw (`skip_refused`). The pass's scissor is the whole target cut to the view's
rect (`LAYER_SCISSOR`). A pass whose pipeline or texture group is still
being made draws nothing that frame (`gpu_pending`).

### Gathered groups in the scene

A scene object's parts draw from model parts built once per map on a worker
(`native_lights_glue/models.rs`, `native_render::light_models`), at the
first object a light meets. The loader takes drawable parts whose index fits
the item argument's low byte, including transparent parts.

It stores their triangles in one index buffer per section, including the list
interpretation of a strip when the record clears its strip bit. The section
holds its decompression rows and its vertices once
per (vertex shader, classification) that the parts' materials' layer-12
and layer-13 implementations name, gathered through the declaration that
program's input semantics give over the section's streams. Their stage
images load as the world's do, through the stage palettes bound at the
ask.

Programs whose declarations are equal share one vertex buffer. The load
uploads every buffer, and a `DeviceBuffer` drops its bytes at the upload:
the device's copy, which unified memory counts in the process, is the
only one. The numbers are in
[2026-12-03-05a-opening.md](../notes/2026-12-03-05a-opening.md).

A utility worker resolves the pass with the light's inputs and
compiles it for the buffer of the program the look names at the entry's
sorted classification (`light_look::compile_light_model`: the
declaration's registers and fetch; reads of the node rows `c[50..]`,
relative to `a0.x` from there as a skinned program does, and of the
decompression `c[170..172]`), cached by material, layer,
implementation, inputs, model, section and classification. Each object entry
is a draw of its own: its node rows from the scene at `c[50..]` and its
section's decompression at `c[170..172]`
(`light_gpu::ModelGeometry`, `model_vertex`), over a pipeline with the
section's vertex layout (`LightGpu::pipeline`, `ModelLayout`).

It refuses, issuing nothing, object parts before the model parts load, a part whose
raw range, topology or classification no buffer was built for, node rows
past the palette, and any state the resolved-draw path refuses.

### First-person lights

The retail first-person pass (`0x000404b0`) is not replayed. A light
lights the first-person view's object parts in the same sphere draw as the
world's (`host_light`'s object pass over `View::instances`), with the
parts' node rows. A part with subparts lights the spans the emitter
submits for them (`PartDraw::emissions`, read at extraction by
`world_ranges::emissions`, or from a mounted section's subpart table by
`object_walk::mounted_emissions`), which become its entry's spans. A part
that toggles the auxiliary state draws with its view's rows and clip
(`View::aux_depth`, `ModelDraw::aux_depth`). A part whose spans or view
aux depth were not read is named once (`gap`: `object light part with
subparts whose spans extraction did not read`, `... auxiliary depth the
view does not hold`) and left out, and the light draws over the rest.

### What a native light draws

- **Geometry.** The sorted diffuse and specular layers use the same
  planner as whole scene groups. Each entry identifies a cluster,
  placement or posed model section, its source index span and topology,
  shader datum, LOD variant, pass selector, implementation and vertex
  class. The BSP's light parts include opaque and transparent geometry
  from the shared buffers, even when layer 3 leaves the base draw to
  D3D. Placements use the rigid program and its three transform rows.
  Object draws keep their own node palette and section decompression.
  A visibility mask can use the resident part when the emitter selects
  one span covering that entire part.
- **At indexed emission.** The host matches the sorted slot, render
  record, owner, shader selection, index address, topology and count
  before substituting a resident draw; posed draws also check the live
  transform constants. When a dynamic light needs its handler, the
  native indexed path can record the emitted range with the handler's
  streams, constants, textures and raster state (partial visibility,
  per-part state). A generated gel needs the light's producer and a
  matching texture view on each copy. A failed reservation retains the
  original draw.
- **Behind the light.** A light pass's projective fetch (the gel, the
  attenuation volume: `Project2d`, `Project3d`) divides by `w`, which is
  negative for a fragment behind the light and would mirror it back into
  the texture and light it up to the light's plane. The light passes
  compile with `PixelOptions::behind_clip` (`program::behind_scope`,
  set in `compile_light`) for each bound stage: a fetch with `w < 0` reads
  the stage's border colour instead (see "Not verified").
- **Shading.** Each draw takes its view constants and W range at issue,
  the light's 36 frame words in `c[31..39]`, material colours and
  inherited culling. A pass that sets no `CULLMODE` draws with the cull
  the layer setup leaves (`0x0001bbf0`: `CULLMODE` and `FRONTFACE`
  clockwise, run on the first draw after each layer draw `0x00044550`),
  or with what the last earlier pass of that layer that sets it left
  (`fog_gpu::RunningCull`, `native_lights_glue::inherit_culls`); each layer
  of a light starts over. The guest's render-state shadow is not read.
  The sphere projection supplies six float
  words in guest memory. The scissor is the viewport, as layers 12 and
  13 leave it when they bind the view target, scaled per copy as a
  half-open pixel rectangle; empty rectangles cover no pixels.
- **Material animation.** A shader whose `+0x24` block `+0x3c` is set
  animates its passes' constants. A lit pass compiles from its baseline
  and keeps the animation (`light_look::animated_light_look`,
  `LightProgram::animation`, `layer_pass::PassAnimation`); each light's
  preparation samples it at the render clock (`prepare_planned`), and the
  draw puts the sampled constants under the light's colours
  (`LightDraw::sample`). A property an object function drives (`+0x3c`
  input non-zero, or a ranged curve's range input) compiles from a
  baseline where every function value is 0, as an object's pass does. A
  structure part draws with no lighting current, so `0x0001b230` makes no
  provider call (`0x0001b24c`) and every function input reads 0. A
  model part draws with its object's lighting (`0x0004d9c0` makes the
  render record's `+0x10` current through `0x0001bd50`) and samples the
  function values the setup took for its instance
  (`object_program::with_lighting_inputs`, the open objects' `Instance::lighting`);
  a model part whose values were not taken is left out by name
  (`animated constants: ObjectAnimation`), the light's other parts drawn.
  A pass the sampler cannot apply is refused by its name
  (`LightRefusal::AnimationSample`) and the guest's passes draw the
  light; the shadow layers' passes are not sampled. Tests:
  `an_animated_pass_is_refused_unless_sampled_and_then_compiles_from_its_baseline`,
  `an_object_function_driven_light_pass_compiles_and_samples_its_parts_values`
  (`light_look.rs`).
- **Device state a pass reads.** Two reads of the device are supplied at the light's call (`prepare_planned`, `LightDevice`), not refused:
  - **Fog.** A pass whose pixel shader reads the fog register (`program::reads_fog`) takes the fog unit and colour of its own fog words over the device's (`LightLook::fog`, `LightProgram::fog_unit`: `FogWords::resolve`, then `native_render::guest_shader::d3d_fog`, as the water and fog layers do) in `pixel.fog` and `pixel.fog_color`. A pass without a final combiner stays refused.
  - **`c[18]`.** A caster program that reads `c[18]` without its material setting it (`shadow_buffer_generation`: `oT0 = (uv * c[172] * c[18]) * c[20]`) takes the hardware register, which is the material bank's row (`SETUP_CONTEXT + 0x1630`, `native_objects_glue::bank_row18`) as `0x00018e80` uploads it before the draw (`LightProgram::reads_c18`, `shadow_look::INHERITED_REGISTER`). Any other unset register is still refused.
  - **`c[31..39]`.** A caster or receiver program may read the light's frame: `0x0003a550` uploaded it before layers 10, 11 and 14 draw and `0x00048ee0` writes only `c[40..48]`, so a draw with a projection carries both blocks (`LightDraw::uniforms`: `light_vertex`, then `shadow_vertex`). Test: `a_shadow_program_reading_the_light_frame_compiles`, `caster_packets_draw_a_tiny_scene_with_the_groups_projection`.
  A draw whose words do not resolve is named once and left out (`part_refused`). Tests: `a_caster_reading_c18_takes_the_banks_row`, `a_pass_reading_the_fog_register_takes_the_devices_fog` (`shadow_look.rs`).
- **Stencil.** Layers 11, 14, 12 and 13 each follow stencil mode 0, so their passes draw with the test off. A light pass whose implementation sets a stencil state of its own draws it (`PassState::stencil`, in the light pipeline and the packet's reference); its words must be set whole or the pass is refused `Unset` (`LightRefusal::State`). No pass on the disc sets one ([vibey-lighting.md](vibey-lighting.md), "Stencil: every use, named"). Elsewhere a depth with no stencil aspect draws with the test off, as on D3D (`fog_gpu::layer_stencil`), and object, first-person, decal and sky draws take the stencil they are given ([native-objects-first-person.md](../objects/native-objects-first-person.md), "Host").
- **Shadows.** Layer 10's casters draw into a depth texture of our own from the light's projection (`0x00048ee0`, ported as a pure function), as [native-shadows.md](native-shadows.md) describes. Layer 11's receivers mark the shadow in the view target's alpha (`GREATER`), and layers 12 and 13 read it, as retail does ("Dynamic shadows from a light").

### Stage textures

A material's light passes are one GPU pass per program
(`light_gpu::LightGpu`): layers 12 and 13, layer 11's receivers with
their Sharp and local programs, layer 14 and layer 10's casters, for each
light type that reaches the material. They sample the same bitmaps, so
the material worker (`native_lights_glue/materials.rs`, `Worker::compiled`)
takes each bitmap stage's texture from one pool
(`light_stage_pool::StagePool`, through `light_gpu::pooled_stage`): one
upload per image, keyed by model set, stage, bitmap, image and the signed
channels its upload biases.

| Pool entry | Kept |
|---|---|
| Leased: a live pass holds it (`light_stage_pool::Lease`) | while any pass holds it |
| Idle | least recently used out first, past `IDLE_BUDGET` (256 MiB) |

The pool's bytes are the live passes' distinct images plus at most the
idle budget, whatever number of lights is in view. Its total is the
`native.light_stage_texture_bytes` probe. A live edit of a world image
drops its pool entries (`Resolver::refresh_images`), and a pass holding a
pooled texture takes the edit in a texture of its own, as a retained pass
does (`LightGpu::edit_image`), since other passes sample the pooled one.

The load's images are `native_lights_glue/stage_image.rs`'s `StageImage`s
(world and model sets). The world set is warmed at the load: each image
the structure's lit materials name is decoded and uploaded behind the
load screen, once per signed-channel bias its stages' sampler states
read, so no decoded CPU copy survives the load and a first bind takes
its texture (the pattern of `light_models::DeviceBuffer`). The model set stays
lazy (`Reader::decode`, `light_image` over `native_map::open`): which
models ever draw lit is what the game spawns, which the load pass cannot
predict, so only a bind of an image some light samples pays for its
pixels, and that bind decodes on the resolver's worker and logs nothing (by design). A world-set image decoded at a bind (a bias the load did not warm) logs once as a warning.

Presence checks (`Glue::binds`) read the key set. The holder keeps the
texture it made, so an idle pool entry's trim frees the pool's count of
it, not the texture. A live edit's image stays a pixel `Image`
(`Shared::edited`) and takes the pool as before.
Tests: `light_stage_pool::tests`,
`pooled_passes_of_one_image_share_its_texture` (`light_gpu.rs`),
`an_uploaded_stage_image_keeps_no_pixels`,
`a_lazy_stage_image_decodes_at_its_bind_and_keeps_no_pixels` and
`a_warmed_stage_image_binds_without_decoding` (`stage_image.rs`).

## Rules and limits

- A whole scene group of layer 12 or 13 can skip its handlers for both structure and model entries. Individual indexed emissions keep the handler's ordering and use its resolved draw as the fallback.
- A material with an unsupplied input or unsupported shadow map binding can decline the resident plan. The indexed path requires a supported resolved shader and state and all sampled resources on each target copy.
- The game view owns the light gather and ranking. The per-light guest gather and its record walks are outside this path. See [native-light-gather.md](native-light-gather.md).
- Diagnostics print as `native-lights:` on stderr: at load, each light texture with its size or why it did not load, plus resident structure parts and unread materials; at run time, each refusal reason on its first occurrence, and counts by reason every 1800 host decisions.

## Not verified

- That retail's frustum and gel passes read nothing behind the light: "Behind the light" is derived from a lit region ending at a straight line on 03a, not from the retail pass's own cut (a clip stage, an attenuation term or the NV2A's divide).
- Real-map admission counts and pixel parity for mixed gathered models, placements and BSP parts whose base draw stays on D3D.
- A first-person light's layers drawn from the scene against the guest's (pixel parity over the first-person weapon in a lit room), and that the target bound at the loop's start is the first person's.
- A shadowed light's layers 10, 11 and 14 against retail (pixel parity on 03a_oldmombasa's projected lights), including the caster viewport and the receivers' texcoord scale.
- An object entry's layers 12 and 13 drawn from the scene against its handler's draw (`render.compare` on a scene with a lit object); that the sorted entry's classification is the one the model parts are built for (`classification` from the section's `+0x14`), and that the light frame needs no per-object transform.
- Pixel parity at equal presents, with render scale 1 and 2, with the lights stage on and off (`impl.render.native=off`). Captures from a run with zero native submissions establish no light coverage, and a scene with zero shader-gel admissions says nothing about the target-13 binding.
- That reservations are not dropped and the invariant counters stay zero, in `native_lights_v*_reference_ranges` and the other `lights` stage counters of `H2_FRAME_STATS`.
- The time of the light site after parity is established.

## Related

[native-lights-constants.md](native-lights-constants.md), [native-renderer.md](../native-renderer.md), [native-light-gather.md](native-light-gather.md), [native-shadows.md](native-shadows.md), [native-gels.md](../objects/native-gels.md), [vibey-lighting.md](vibey-lighting.md), [layer-draw.md](../../engine/layer-draw.md).
