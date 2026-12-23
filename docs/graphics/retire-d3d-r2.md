# Retiring D3D: R2, transparents and effects

Status: Partly built. Rust makes the bodies under the sorted dispatch; the rest of R2 is in retire-d3d.md, "Slices".
Code: see each section. Tests: named per section.
Switch: `impl.render.native` (on), listed in [switches.md](../runtime/switches.md).

A slice of [retire-d3d.md](retire-d3d.md), split from it by topic.

## R2's first slice

The display queue's order is a plan. `DisplayTransparentQueue::runs`
(`frame-scene/src/transparent.rs`) groups display geometry by the
reference ordinal it sorts after, and refuses a queue that is not
`order_exact` or has an unresolved cluster. Tests:
`display_geometry_runs_follow_the_reference_ordinal_they_sort_after`,
`a_queue_the_guest_must_order_has_no_runs`. `one_frame` draws the
queue's runs in that order; the guest's sorted dispatch `0x0001e370` does
not run.

## R2's shadow arm

The bodies under the sorted dispatch `0x0001e370` are made in Rust or run
by `one_frame`, never by the guest's loop:

| Body | Rust |
|---|---|
| Emission | `engine/src/particle_emission.rs`: the particle callback `0x00224550` to its emitter call, its callees `0x00173ba0`, `0x00248df0`, `0x0004efb0`, `0x00246cd0`, `0x00246d80`, `0x00131bb0`, `0x00131e50`, `0x00016ae0` |
| Ribbon | `engine/src/contrail_ribbon.rs`: the contrail builder `0x00042cf0` to its return, its callees `0x000bad50`, `0x00042c50`, `0x0017ca10` ("R2's ribbon arm") |

The frame counter `0x004ba034` is `effects_shadow::view_update::FRAME`; the
shared gate (`effects_shadow::Gate`) counts each frame once.


## R2's geometry arm

`render-bridge/src/effects_shadow/geometry.rs` models what the standard
transparent handler `0x00041020` makes per entry. The handler runs
`0x00040f60` with the build `0x0004cbf0` and the draw `0x0004d0b0`: it
takes the shader datum (`+0x24`) and render argument (`+0x28`), reads the
template's layer-15 word (pass count `>> 9`), and per pass `i` calls the
build `(shader, 0, 0, 15, i, argument, slot)` and, when its AL is set, the
draw. Layer 15 takes the build's generic arm (the jump table `0x0004d054`
sends layers 4 to 15 to `0x0004ce0f`), which
`native_world::scene_build::build` ports for layers 1, 3, 5 to 8, 15 and 16.

`predict` makes the 24-byte sort slot and AL in Rust. A `prt3` or `PRTM`
shader is answered like a `shad`: `geometry::instance` reads its material
instance through the group's singleton (`0x00137bd0`, then `[vtable + 0x28]`:
`0x002242a0` the tag data's `+0x90`, `0x00224d70` the `+0x24` of the tag at
its `+0x1c`). A shader the model refuses is named: `fault`,
`singleton_vtable` (a particle singleton without the retail vtable),
`not_shader`, `record`, `passes`, `layout`.

`answer_handler` is the `native_transparents_entry` hook on
`TRANSPARENT_GEOMETRY` (`render-bridge/src/native_transparents.rs`): it
submits the entry to an `AnswerHost` and returns (`ret 4`); a refusal is a
gap, logged once, and the entry draws nothing. The guest's handler never
runs. `one_frame`
draws the sorted geometry from the scene's items, so the handler's guest
loop does not run under it.

### The draw's material

The draw `0x0004d0b0` applies the pass's implementation
(`ResolvedImplementation`, from the shader's template at layer 15) to the
device. The native draw takes it from the world's layer-15 set; no draw is
compared with the guest's.

Tests: `effects_shadow/geometry/tests.rs`.

## R2's decals and weather

Built (**Code**): the scene holds both as typed items, read at the view's
layer 3 (`render-bridge/src/scene_step.rs`, `decals_and_weather`).

| Item | Read by | Holds | Slot |
|---|---|---|---|
| `DecalItem` (`frame-scene/src/decal.rs`) | `scene-extract/src/decals.rs` | mode 0 to 6, cluster, record, bitmap and image, tint (`+0x24`), the quad list's vertices | mode 0 in slot 2, 1 in slot 5, 2 to 6 in slot 7 |
| `EffectItem::WeatherPlate` (`frame-scene/src/effect.rs`) | `scene-extract/src/weather.rs` | per `weat` block element: window, three bitmaps, per-player scroll, tint | slot 9 |

Decals follow the guest's order: modes 0 to 6, each over the visible
cluster list `0x00547f94`, each bucket's chain from its head
(`[0x004ea94c] + 4 * (mode * 512 + cluster)`, link `+0x34`); a record
whose owner (`+0x38`) is met again in the view is skipped, as the callback's
frame marker skips it. A record that does not read is the view's
`decal_remainder`, counted `scene_decal_remainder`. `render.scene` carries
`scene_decal_items`, `scene_decal_quads`, `scene_weather_plates` and
`scene_weather_unread`.

`native_render::decal_scene` turns a view's decals into groups per slot with
each mode's depth and blend (`state`); `native_render::weather_scene` turns
a plate into its corners, layers and the depth test GREATER. Tests:
`decal_items_match_the_datum_list`, `decal_modes_draw_in_their_three_slots`,
`a_weather_plate_tests_against_scene_depth`, `a_plate_scrolls_per_player`,
`a_placed_plate_is_a_strip_of_four_vertices`. No host draws the
scene's decal groups yet; `0x00041cc0` and `0x000423c0` (object and
camouflage layers) are not the decals'.

The decal material is ported as data (`native_render::decal_material`:
each mode's render states from `0x000222d0` calls and its 60-word combiner
block from `0x00043a40`). Every scene decal takes its states and combiner
from the mode's Rust material, its vertex program from the map's `vrtx`
tag and its constants from the view (`mode_state`, `MapData` in
`game-render/src/native_decals_glue.rs`); no draw is the guest's. A call of
`0x00044040` returns without its body: the scene's items are what draws
([retire-d3d-decals.md](retire-d3d-decals.md)).

The weather plates draw from the scene's `WeatherPlate` items
(`scene_extract::weather`, `native_render::weather_scene`, above) in the
ribbon stage's slot 9 ("Weather" in native-particles.md); the plate draw
`0x00037a60` has no observer.

The scene's decal items draw in their mode's slot (the host above). Undrawn
items are `scene_dropped_decal_<cause>`.

## R2's answer

The modelled bodies do not run:

| Body | Made by |
|---|---|
| particle walk `0x00175610` | [`native_particle_walk`](../engine/native-render/objects/native-particles.md#walking-a-systems-particles) answers the whole walk and a refusal is a gap, logged once by name (`particle walk ... refused: <name>`), the walk drawing no particles; the callback `0x00224550` and the emitter never run |
| contrail builder `0x00042cf0` | the ribbon from `contrail_ribbon` written at its first argument, its writes, AL; `ret 0xc`. The polygon handler draws it by the native effect path |

The handlers' material setups run unless [R2's materials](#r2s-materials)
cuts them: the GPU particle systems and the contrail stage take their pipelines
from the setup's material, not from device state.

## R2's particle mirror

Built (**Code**): `native_render::particle_mirror`, the host
`game-render/src/native_particles_admission/mirror_host.rs`. The walk's
particles (`render_bridge::native_particle_walk`) are GPU particle
systems' births; the guest still owns and simulates the particle, and
the births are that frame's state alone (`GpuParticles::mirror`: nothing
survives, each birth is evaluated at its own age).

| Spawn | From the callback |
|---|---|
| `position` | its `position` argument; no velocity |
| `axis` | its `axis` argument (the particle's `+0x28`), for orientations 1 and 2 |
| `age`, `lifetime` | inputs 1 and 0 as the callback caches them; lifetime is age over life (life 0: unbounded), so life matches to float rounding |
| `random` | inputs 2, 3, 14, 15 |
| `guest` | inputs 4 to 10, 12, 13, which the definition's held lanes read ([native-particles.md](../engine/native-render/objects/native-particles.md#held-guest-inputs)) |
| `words`, `tint` | the particle's `+0x14`; its `+0x3c` with red moved to the low byte |
| system (`Key`) | the definition `[draw]`, bitmap `[draw + 4]`, the `tint` and `size` arguments (`Definition::tint`, `size_scale`) |

The system's `Definition` is `particle_definition::definition` of the `prt3`
at `[draw]` and the sprite sequences of the bitmap at `[draw + 4]` (read as
the callback reads them), with `0x0043f17c`, `0x004123ec` and the engine's
tables; then `particle_mirror::owned` for the `Key`'s tint and size. It is
built once a map per (definition, bitmap), refusals too (`Definitions`,
`mirror_host.rs`).

A walk the mirror's check refuses (`orientation_<class>`: `0x0023ea80`'s class,
definition `+4`, past 2), or whose system does not build (`tag_unread`, `bitmap_unread`,
`bitmap_sequences`, `bitmap_sprites`, or the `particle_definition::Refused`
name), or whose births hold a value past a bounded held lane's curve
(`held_beyond_the_curve`, that frame only), is a gap logged once by that name and the `prt3`'s path, and draws
no particles ([native-particles.md](../engine/native-render/objects/native-particles.md#walking-a-systems-particles)).

Tests: `mirror_host.rs`
(`a_system_is_built_once_a_map_by_tag_and_its_refusal_is_kept`,
`a_zeroed_tag_is_refused_for_its_missing_functions_and_a_bitmap_not_of_sprites_has_no_sheet`),
`particle_mirror.rs` (four), `native-render/tests/particles_compute_gpu.rs`
(`a_mirror_is_its_births_alone_each_evaluated_at_its_own_age`).

## R2's materials

Built (**Code**): the material each handler's setup leaves on the device,
made in Rust as data (`native_render::effect_material::Material`): the
state every cut setup's draws take
(`game-render/src/native_particles_admission/material_proof.rs`). The routines: [notes/2026-11-28-particle-routines.md](../engine/native-render/notes/2026-11-28-particle-routines.md).

| | Particles | Contrails |
|---|---|---|
| Setup | `0x002243c0` → `0x0023ea80` | `0x00035b00` → `0x00043720` → `0x00052d40` |
| Inputs, read at | the draw's entry: shader, layer, pass, the system's `+4`, the view matrix `[0x004687d0]` | the setup's entry: material block `e[+0xc]` (`+0x24` type, `+0x28` flags, `+0x2a` blend mode, `+0x2e` map flags), bitmap `e[+0x18]`, image `e[+0x1c]` |
| Port | `particle_material`: `STIPPLEENABLE` off, the reset's states with `[0x004670bc]` set (`RESET_STATES`), then implementation 0 of lod 0, layer, pass from `tags_material` (`0x00016b90`) for what `ShaderLibrary::drawn_shader` draws: a `shad` under its root's inputs, a `prt3`'s embedded postprocess (`+0x8c`) or a `PRTM`'s `shad` (`+0x1c`) under zero inputs; its game-time animation sampled at the render clock per setup | `contrail_material`: `0x00052d40` as data, the blend tables `0x004506b8`, `0x004506e8`, `0x00450718` copied from the image |
| Render and stage states | the implementation's, in set order; stage states as `0x000189a0` writes them | cull, colour write, blend, alpha test, stencil, depth, z bias; stage 0's addressing and filters |
| Combiner | the implementation's 60 words; a word its draw-time inputs drive refuses the cut (`combiner_driven`) | the 60 words built at `0x00484f68` |
| Textures | each bound stage's bitmap image (`0x000143c0`), an animated slot's at its frame over the slot's images (`0x0001b0a0`), the rasterizer data's bitmaps for engine textures 1, 9, 14 and 15, none for 4 and, after a reset, for every stage the implementation leaves | stage 0's bitmap image |
| Constants (hardware slots, register + 96) | implementation 0's `c[18 + i]` (`0x00018eab`), then `0xae..0xb0`, the view matrix; its vertex defaults (`Material::defaults`, `0x00018e3b`) | `0xae..0xb0`, the identity |
| Vertex program | program `class + 7` of implementation 0's `vrtx` | engine slot 4's program 0 |
| Vertex formats | the stream type the setup declares over the program's inputs, from the stream format table `0x0043f408`: the image's, read at the map's first particle setup and kept for the map (`material_proof::stream_formats`) | |

Not made, each a panic `unimplemented!("<kind>_material: <cause>")`
(`render-bridge/src/effect_materials.rs`), never the guest's setup:

| Reason | Kind | Branch |
|---|---|---|
| `not_shader` | particle | a tag other than a `shad`, `prt3` or `PRTM` in the shader's place |
| `object_animation`, `animation`, `property`, `wave`, `time`, `texture_transform`, `frame_size`, `texture_frame` | particle | an animated parameter that does not sample at the render clock: an object function's input or a ranged curve (the particle provider `0x0055edd8` is not read), an animated render state, a stage state on a stage the pass has no record for or a colour state with no held word, a curve that does not parse, a frame that is not finite. A gap in the proof only: the setup is cut either way and the GPU particle stage draws from the walk's own `look`, so the particles still draw |
| `engine_variant`, `engine_state`, `engine_texture`, `target_copy` | particle | a combiner variant or a state the draw's inputs choose, the lightmap or an engine texture that is a target or chosen at run time, the frame copy |
| `tags`, `no_vertex_shader`, `map_name` | particle | the shader does not resolve, or the map is not named; the map's library is read at its first particle setup, and one that does not read panics |
| `vertex_constant_driven`, `vertex_constant_lanes` | particle | a vertex constant from the draw's engine inputs or from an engine texture's size, a constant or default row not written whole |
| `state_unread` | both | the state arrays were not read at the draw's setup |
| `kind`, `blend_mode`, `view_matrix` | contrail | a block type other than 1, a blend mode past the tables, option bit 5 |
| `texture_unbound` | both | a bitmap with no images (an image not resident yet resolves, [`effect_material::resolve`]: the renderer decodes the bound image from the map) |
| `vertex_builtin`, `vertex_not_vrtx`, `vertex_program_index` | both | a built-in shader, a wrong group or stale datum, or a program outside the signed `vrtx` block count |
| `vertex_program_unread`, `vertex_program_size` | both | an unreadable or overflowing address, or a byte count outside 1 to 65,536 or inconsistent with the program header |
| `no_setup` | both | no setup read for the draw |

Not carried: the stipple pattern (`0x003f8cc0`) and the polygon offsets
`SetRenderState_ZBias` derives (slots 77 to 81); the cut draw takes them
from the device.

### The cut

Built (**Code**): `render-bridge/src/effect_materials.rs`. At every
setup's call (`0x0023ea80` returning to `0x0022441e`, `0x00043720`
returning to `0x00035b23`) the host (`Host::material_cut`) holds the
material as a supplied state and the setup does not run: `0x0023ea80`
returns AL 1 (`ret 0xc`), `0x00043720` returns (`ret 4`). These panic
with their cause: a call from another caller, a material the host cannot
make, a draw the device refuses, an emission or contrail draw before its
kind's first setup. The guest's setup never runs.

The cut draw (`d3d::Device::try_native_supplied_draw`,
`d3d/src/device/supplied.rs`):

| Takes | From |
|---|---|
| render words | the device's pushed state, then render slots 0..56 from the combiner (`SetPixelShader` copies them, `rep movsd` at `0x003fa4d5`), then the material's states |
| stage words | the device's, then the material's |
| combiner | the material's definition |
| constants | the device's, the material's rows over them (`c[18 + i]` from `0x00018eab`, the matrix at `0xae`) |
| program | the tag's, at slot 0 (`LoadVertexShader(program, 0)` at `0x0001c5c7`) |
| textures | the material's headers (an empty stage unbinds), the device's elsewhere |
| vertex format | particles: the declaration of stream type `0x2a`, or `0x2b` (`v0` four `S32K` shorts in 8 bytes) with both `[0x00470a38]` and `[0x00470a39]` set, over the program's inputs (`particle_material::vertex_formats`); contrails: the device's, which the kept declaration sets |

After it the device's constants, textures, combiner and inline run are as
before, so the guest's later draws find the state they left; only the
carried attributes stay, as the guest's emitter writes them too. The
host asks `Device::check_supplied` before it cuts: what it names panics.

Kept on every call, by name:

| Kept | Why |
|---|---|
| `0x0002c3b0`, `0x0001bd50` | they write no device state, but later draws read their writes: `0x0001bd50`'s environment cache `[0x00485a58]` and dirty words, and `0x00016b90`'s engine inputs from `0x0055edd8` |
| `0x00035b00`'s own setup (`0x00016b10`, the declaration from entry `+0x10`, `0x0001c6b0`, `0x0001c710`, `0x0001cf50`) | the declaration is not in the material |

Not made, panicking with the cause:

| Cause | Why |
|---|---|
| `combiner_driven` | a combiner word the draw's inputs drive |
| `vertex_constant_driven` | a vertex constant from the engine's inputs or an engine texture's size |
| `vertex_constant_lanes` | a constant row the resolver did not write whole |
| `vertex_program_size` | a program whose length is not its header's |
| `program`, `render_slot`, `stage_slot`, `constant_slot`, `vertex_format`, `texture_unread`, `texture_format`, `palette` | `check_supplied`: a palettized texture would take the device's palette |

Tests: `d3d/tests/admission_scope.rs`
(`a_cut_draw_uses_the_supplied_state_not_the_previous_draws`,
`the_device_state_after_a_cut_draw_is_the_guests`,
`a_cut_draw_without_a_program_is_refused_by_name`),
`native_particles_admission.rs`
(`a_cut_setups_material_is_the_state_its_draw_is_supplied`,
`a_material_the_supplied_draw_cannot_hold_keeps_the_guest_setup_by_name`,
`a_cut_particle_draw_names_the_walks_vertex_format`).

Tests: `effect_material.rs`
(`a_resident_image_binds_its_texture_and_others_fall_back_as_the_binder_does`,
`a_program_is_the_vrtx_element_at_its_index`),
`contrail_material.rs` (`the_blend_mode_comes_from_the_images_tables_and_mode_ten_turns_blending_off`,
`the_combiner_has_one_or_three_stages_then_the_blend_modes`),
`particle_material.rs` (`a_shad_or_a_particle_without_reset_reaches_the_shader_setup`,
`each_particle_shader_kind_makes_its_material_or_names_its_cause`,
`the_override_declares_the_emitters_short_corners_and_otherwise_the_float_stream`),
`effect_material.rs` (`a_programs_inputs_are_its_elements_semantic_list_by_register`).

## Related

- [retire-d3d.md](retire-d3d.md): the plan and the other slices.


### R2's emission arm

`engine::particle_emission::predict` makes, from the callback's entry,
what `0x00224550` pushes for the emitter: position, axis, size, rotation,
the packed colour, the frame blend, the two frame windows and the corners,
and its writes (the input cache at `state + 4i`, its mask `+0x44`, the
sequence at `draw + 8`). SSE in the original's operand order under the
guest's MXCSR, x87 under its control word, constants from the image; the
tag function is `function_eval`, the colour `opaque_animation::rgb`.

| Step | Guest |
|---|---|
| inputs the definition reads (`+0x98 & 0xf80f`), not cached, in bit order | `0x00173ba0`, `0x00248df0` cases 0 to 3, 11 to 15 |
| rotation `+0x4c`, colour `+0x1c`, alpha `+0x2c`, size `+0x3c` | `0x00246cd0`, `0x00246d80`; flag `0x180` tints by the particle's `+0x3c` |
| window and corners | flag `0x10000`: the definition's `+0xac`, `+0x9c`; else a type 3 bitmap's sequence (flag `0x10`), frame `+0x5c`, blend unless flag `0x20` |
| flips | flags 2 and 4 with the particle's `+0x14`, `+0x16` bit 0 |

Tests: `particle_emission/tests.rs`
(`the_inputs_the_definition_reads_are_cached_in_bit_order_and_masked`,
`the_emitter_words_point_into_the_callers_frame`,
`a_definition_window_flips_with_the_particle`,
`the_colour_lanes_are_clamped_before_they_are_packed`,
`a_sequence_bitmap_picks_the_particles_sequence_and_blends_two_frames`,
`what_the_model_cannot_read_is_a_named_refusal`),
and against the lifted original
`engine/tests/particle_emission_differential.rs` (feature `differential`,
needs the XBE).

### R2's ribbon arm

`engine::contrail_ribbon::predict` makes, from the builder's entry, what
`0x00042cf0(out, bytes, ribbon)` leaves: two vertices of 24 bytes a point
(position, along, across, packed colour), AL, and every other write. The
sorted handler `0x00035b00` reaches it through `0x0004b220` (stride 24).
SSE in the original's operand order under the guest's MXCSR, x87 under its
control word, constants from the image; the colour is packed as
`colour_pass::pack_colour`, the ease is `function_eval`'s `0x0017ca10`.

| Step | Guest |
|---|---|
| along and across words | the contrail's `+0x1c`, `+0x20`; the definition's `+0x1c` step and `+0x20` width, scaled by the contrail's `+0x14` (definition `+2` bits `0x40`, `0x80`) |
| colour and width | the point's stage (`+3`, the definition's `+0xe8` stages at `+0xec`) lerped by its `+0xc`, blended to the next by `+4` (point flag 2); out of range black and thin |
| tint | the contrail's object (`+8`) function source `0x000bad50`, else `[[0x00468710]]`; not with definition bit `0x80` |
| facing (definition `+0x18`) | 0 vertical; 1 and 2 flat in x and y; 4 across the step and the view `0x004b9da0`; 3 and above 4 return AL 0 after the texture words |
| fade | `0x00042c50`: mode `[[ribbon + 0xc] + 0x2c]` 1 or 2, by the view's angle to the normal the facing leaves (`ribbon + 0x10`); the stack's old bytes otherwise |
| ends | definition bits 1 and 2 clear unless set: the first pair's alpha (the contrail's `+0x30` word above 2), the last pair's (`ribbon + 0x14` vertices back) |

| Refusal | Why |
|---|---|
| `unbounded` | a list longer than 4096 points (`BUDGET`): the original would run on through a cycle |
| `fault`, `simd`, `x87` | an unreadable record, an unmasked SSE or x87 exception |

Tests: `contrail_ribbon/tests.rs`
(`a_ribbon_has_two_vertices_per_point_facing_the_camera`,
`the_texture_words_step_along_and_span_the_width`, `the_end_points_fade`,
`the_vertical_facing_stacks_the_pair_and_the_flat_one_spreads_it`,
`the_fade_is_the_views_angle_to_the_normal`,
`a_stage_out_of_range_is_black_and_thin`,
`a_point_blends_its_stage_into_the_next`,
`an_object_tints_the_colour_by_its_function_source`,
`an_unknown_facing_returns_zero_after_the_texture_words`,
`an_empty_list_still_clears_the_ends_it_is_told_of`,
`a_cycle_and_a_fault_are_named_refusals`), and against the lifted original
`engine/tests/contrail_ribbon_differential.rs` (feature `differential`,
needs the XBE).
