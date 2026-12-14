# Native shadows

Status: Built. A shadowed dynamic light draws layers 10, 11 and 14 from native groups in the one frame; an object's shadow is drawn by the frame graph's object-shadow stage. Pixel parity and timing are not verified.
Code: `crates/engine/render-bridge/src/native_shadows.rs`, `crates/extensions/game-render/src/native_shadows_glue.rs`, `native_lights_glue.rs`, `native_lights_glue/host/shadow.rs`, `crates/engine/native-render/src/shadows.rs`, `shadow_gpu.rs`, `shadow_look.rs`, `frame_graph/shadows.rs`. Tests: `native_render::shadow_look`, `light_gpu`, `crates/engine/render-bridge/tests/native_shadows.rs`, `crates/engine/engine/tests/shadow_constants*.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Layer | Target | What it draws |
|---|---|---|
| 10 | 9 (depth map) or 10 (object mask) | casters, from list 2 (`0x004c1a78`) |
| 11 | the view's target | receivers, from list 1 (`0x004c1a60`) |
| 14 | target 1 and the shared depth surface | receivers when list bit 14 asks |

The shadow layers take the gathered lists from [native-light-gather.md](native-light-gather.md). A selected light with its shadow byte draws its layers 10, 11 and 14 from groups the game host builds (`native_lights_glue/host/shadow.rs`; [native-shadow-layers.md](native-shadow-layers.md), "A dynamic light's layers in the one frame"). Part of [native-renderer.md](../native-renderer.md); the light path it sits in is [native-lights.md](native-lights.md).

The object shadow list `0x000335e0` is a cut producer (`render_bridge::cut`, row `object_shadows`): no guest list, caster or layer runs for it, and the frame graph's object-shadow stage draws each object's shadow ("The object shadows in the one frame").

## How it works

### Caster enumeration and projection

`0x00044383` selects list 2 for layer 10 (`0x004c1a78`). The descriptor's OR word at +8 supplies scene bit 10. Layers 11 and 14 draw list 1 (`0x004c1a60`).

Each list has an independent active interval [first, count). Its layer mask selects candidates. A build can reject an item, the game sorts the surviving entries, and the entry loop drops an entry whose section is unavailable.

The geometry chooser `0x00030cd0` excludes render-record bit 10. With a matching template, BSP uses implementation 2. Models use 0 for the small colour mask or 1 for depth.

Alpha kill in a material can punch holes in either silhouette. A query-counting draw and an unknown build/draw pair do not draw.

`0x00048ee0` produces 36 words at `0x004c9798`, uploaded to hardware vertex constants 40 through 48. Layers 10 and 11 admit a range only when all 36 floating-point words match bit for bit with the resolved draw's constants. The range recorder uses the same vertex program, constants, winding, streams, depth/stencil state and scissors as the resolved draw.

- **Depth map.** Target 9 pairs the colour alias with a D24S8 level, cleared to depth 1 and stencil 0. `0x000495e0` enables solid polygon offset. Its constant offset comes from the float at `0x0045e46c`, its slope from `0x0045dc0c`. Pass bit 4 selects the depth clip control. `0x000496a0` restores the state. A shader writing W depth already applies the bias and disables the extra pipeline bias. The sampled result encodes D24 in RGB, most significant byte first, and stencil in alpha.
- **Object mask.** Pass bit 4 set with bit 5 clear selects target 10, with white RGB and zero alpha as its clear. It is a colour texture. The receiver reads the filtered mask after the game finishes the intermediate passes.

### Application and layer 14

Layer 11 retains `0x000496f0`'s `GREATER` shadow comparison (stored depth greater than projected reference), per-stage filtering/addressing, receiver shader, inherited stencil test and per-channel writes. The layer end restores the shadow comparison.

| Implementation | Sampled input | Effect on a passing fragment |
| --- | --- | --- |
| 0, 1, 6 | One or three projected samples of engine texture 13 and the gel at 10 | Write alpha only, blending off, equal depth, depth writes off |
| 2 | Gel | Same alpha-only write |
| 3 | Depth map at 13 | Multiply destination RGB by source RGB, alpha test GREATER, equal depth, preserve destination alpha |
| 4 | Filtered colour mask at 8 | Multiply destination RGB by source RGB, equal depth, preserve destination alpha |

The colour passes use source factor destination colour, destination factor zero, and ADD. The material chooses the shaders and combiner constants. The engine selects the receiver implementation from its flags, definition bit 5, material word at +0x3e and record bit 10. The original per-draw stencil reference, read/write masks and operations reach the same depth/stencil attachment.

**Layer 14 can draw.** List bit 14 requests target 1 and the shared depth surface. The caller resets stencil before drawing. The mask tested by `0x00044550` includes bit 14. `0x00015d70` chooses implementation 0 for a present layer-14 template, and the geometry builder passes it through. The stage records these ranges for shadowed lights at the verified target; other implementations, targets and callbacks keep the original draw. The light graph keeps this pass before 12/13 whenever the list requests it.

### Object chain

`0x000335e0` requires an active, checksum-matched lightmap with a bitmap (`0x000226d0`) and permission from the render override (`0x000335c0`). It enables object-shadow mode and sets up target 9 at 256×256. `0x00033400` walks the view's objects.

Mode 0 accepts all list flags, mode 1 requires bit 14 and mode 2 requires bit 15. Other modes admit none. It takes the first 32 eligible objects.

Eligibility and projection have separate tests:

- `0x0003d7f0` tests body byte +6 bit 0 (must be clear). Object
  definition word +0x18 selects mode 0 for bipeds and vehicles, or mode
  2 for any type. The fade comes from the scaled camera distance, the
  model's distance thresholds (`0x0004baf0`), and for units, body
  +0x2b0. A biped with body +0x10a bit 2 also has a tick-based fade.
  An attached object that fails its own test can inherit the parent's
  result.
- The 20-byte gather row carries the object in both the history key and
  caster slots, the eligibility fade and a projected-radius priority.
  The per-view history (`0x0003359b`, `0x000335ad`) targets four
  objects with a fade step of 0.005 and returns its current fade in the
  row. Fading entries can still reach the draw. Before accepting
  `0x00032350`, the observer verifies the list’s caster return site and both mode
  bytes. It checks ESI and the EDI countdown against the ranked rows above
  the saved registers in this call’s frame and matches both arguments
  against row words +8 and +12 (caster and fade).
- `0x00032350` tests eligibility again, requires a root object (body
  +0x14 is the none handle) and requires shadows enabled. The visibility
  check `0x0003d7c0` rejects a chain with object-header +2 bit 4 or
  body +4 bit 0 set. Creature type 12 takes `0x00032ce0`, which tests
  for a ground hit and draws separate geometry. In the main mask branch,
  `0x00031f50` expands the caster's extents over its descendants and
  `0x000320b0` checks the resulting transformed bounds.

**Direction and strength.** `0x0003dc90` selects the default lighting
sample at the default record's +0x1c for body +7 bit 0. Otherwise it takes the object's lighting record, making one when the object has none (`0x0003ddd0`), and returns record +0x54 once the record is lit (byte +3 set). The mask branch requires a sample.

A new record is unlit, so the caster draws no shadow for it until the object setup samples it. The caster makes this lookup in Rust (`engine::render::object_lighting`, `crates/engine/engine/src/render/object_lighting.rs`).

Its +0x0c vector becomes the projection's **forward**, along the cast shadow: `0x00032493` copies it, `0x000324b1` normalises it, and `0x00032905` passes that frame to the shadow setup. The receiver's hardware `c[41].xyz` is the opposite, toward the light (`0x00048f85`, `engine::shadow_constants`).

The sample's +0x1c must be positive. `0x00032438` multiplies it by the current eligibility fade and the ranked fade, and requires the product to exceed 0.09. `0x00032912` publishes that product as the light weight.

In the lighting-cache copy used by object materials the vector and scalar are at +0x1c and +0x2c respectively. The sample producer's default path sets the scalar to one (`0x000d4682`). Its tuned path evaluates a tag function from a clamped weighted colour at the caster (`0x000d3e46`, `0x000d3e92`).

Neither path measures brightness at the receiver.

The main branch sets pass flags `0x14`, renders the layer-10 silhouette, calls `0x000222a0` for the two filter passes through targets 10 → 11 → 10, and applies layer 11 with the filtered target 10. The native freeze is ordered at the start of 11. A native caster can therefore share its map with D3D casters and with the guest filter.

`light_gather::object_shadows::caster` drives admitted mask casters through projection setup and the tail at `0x0004a780`. A refused caster runs the guest function whole, including creature shadows. `object_shadows::run` restores both mode bytes after the last caster.

Each object and each additional-caster suffix at `0x00030ed0` starts a new generation.

### The object shadows in the one frame

`render_bridge::one_frame` draws the object shadows from Rust data, on the sun tiles' pass. No guest list, caster or layer runs for them.

```mermaid
flowchart LR
  E["game_record: nearby_casters::extract"] --> S["FrameScene::nearby_casters"]
  S --> P["frame_graph::shadows::plan: a stage before the view's first layer-7 stage"]
  P --> T["caster meshes into the depth atlas (SunShadows)"]
  T --> R["receivers multiply the scene colour"]
```

| Part | What it does | Code |
|---|---|---|
| Casters | At a game view's open, the first 32 roots (`GuestRead::with_sim_objects`) that pass retail's eligibility (`0x0003d7f0`) and whose sphere meets the frustum, or lies outside it with a shadow that reaches it, creatures excluded; ranked by the view's history to four, at the lighting sample's strength times the eligibility fade and the history's fade (see "Caster eligibility and ranking"). A display frame poses a caster that is an instance of its view with the instance's blended nodes (`frame_scene::Blended::apply`) | `scene_extract::layout::nearby_casters`, `render_bridge::scene_step::game_record` |
| Stage | One per game view with a caster above retail's draw threshold, after the view's last layer-3 to 5 stage and before its first of layer 7 or above, where retail draws its object shadows (`frame_graph::contact::anchors`; the view's last opaque stage when it has no base layer); none when the map's caster models or world receivers are not offered (`sun_casters::models_for`, `world_for`), under Shadows Off, and under the Dynamic lighting, whose cascades carry the casters (`sun_world::caster_meshes`; two shadows on one ground would double it) | `native_render::frame_graph::shadows` |
| Tiles | Each caster skinned on the CPU and drawn into its tile of one depth atlas along its lighting sample's direction; the frame's first stage plans every view's tiles, then skins and uploads only the casters whose tiles it redraws | `sun_tiles`, `sun_tiles_gpu::SunShadows`, `frame_graph::shadows` |
| Receivers | The structure parts of the view's clusters and of the placements its layer items name that the tile reaches, at the scene's W-buffer depth; no object receives, the caster included | `frame_graph::shadows::receiver_parts`, `sun_casters::WorldReceivers::shadow_parts`, `SunShadows::prepare_receivers` |

A level that supplies its own lighting projects along the normalized primary
direction. For a projected tile, `CasterModels::tile_direct_share` scales
the caster strength after Glamour by the share of direct light at the
body's sphere. The default share is one. The live sun's cascades use the
original admission strength independently of this baked light fit.

Retail projects an object's shadow on the environment, never on a character's body. Objects are not receivers here either: a receiver body is re-skinned on the CPU from the default variant and LOD, not from the sections the frame drew, so its depth missed the drawn body's and the multiply laid dark streaks and whole near-black bodies over characters and cutscene actors (`render.toggle pass.shadows` A/B, 2026-11-30). Test: `only_the_structure_receives_an_object_shadow`.

Casters are skinned on the CPU (`sun_casters::skin_within`) from the caster's node matrices, which a blended display frame replaces with its instance's blended nodes (`FrameScene::nearby_casters`, `Blended::apply`; test `a_shadow_caster_that_is_an_instance_takes_the_blended_nodes`). The Dynamic cascades take the same nodes (`Stage::set_casters`). A triangle with a vertex weighted on a node the scene does not hold, or on a matrix no build wrote (all three axes zero), is left out and logged once: skinned, it would reach to the world origin as a long dark streak. Test: `a_triangle_on_an_unwritten_or_missing_node_is_left_out_of_the_mesh`.

The caster and the GPU palette share the normalized weights from `Model::build_skinned`. Each vertex must receive the object's translation exactly once. Independent byte rounding can otherwise move adjacent corners in opposite directions as the object moves away from the world origin. The regression `quantized_weights_keep_the_caster_shape_far_from_the_origin` checks the triangle inside the caster's rejection radius.

The tile is fitted to the sphere of the skinned mesh (`sun_casters::tight_sphere`: its box's centre and farthest vertex), not the sim's sphere, so no triangle of the mesh falls outside the tile; a caster whose pose, sim sphere and model are unchanged keeps its sphere without being skinned again (`frame_graph::shadows::Fit`). The tile pass holds a vertex outside the depth range at its end rather than clipping it (`vs_tile`; test `a_caster_outside_the_tiles_depth_range_is_clamped_not_clipped`).

The mesh is still bounded: a triangle with a vertex beyond 1.5 radii of the sim's sphere (`sun_casters::FAR_RADII`) is left out (`sun_casters::skin_within`), because a stretched or wrongly weighted triangle drew a straight stripe of coverage across the tile, which the receivers read as a long dark band. The count is reported once per model as a gap naming its definition (`sun_casters::report_skin`). Tests: `a_triangle_beyond_one_and_a_half_radii_of_the_sphere_is_dropped_and_counted`, `far_triangles_are_reported_once_per_model`.

`render.sun_tiles` ([agent-api-render-checks.md](../../../extensions/agent/agent-api-render-checks.md)) reports each tile's atlas rectangle, caster, light and mesh bounds, longest edge and far vertices, and with `png` its atlas region (`native_render::sun_tap`). The meshes are measured only for the plans after a request (`sun_tap::ask`); otherwise the stage skins just the tiles it redraws.

### Distance fade

Retail fades an object shadow with distance behind its caster. `0x00032350` stores the depth plane's near and far distances in the shadow definition's `+0x2c` and `+0x30` (`0x00032539`, `0x00032557`). With `A` the caster's extent along the shadow's forward vector (`0x00031f50`, over the object and its descendants), `m` the larger of the unit forward vector's |x| and |y| and `k` the float at `0x0045dc0c` (2.0 on the disc), near is `A * k - A + m` and far is `A * k + m`. `0x00048ee0` stores forward over `far - near`, and the offset that makes it 0 at near, as the block's words 20 to 23, vertex constant `c[45]` (`engine::shadow_constants`, "The depth plane"). The receiver's vertex program uses `c[45]` (an instruction reading it appears in each of the six `shadow_buffer_application_lightmap` programs); which output it feeds, and so that the fade is a strength falling from 1 to 0, is read from the constants' shape and not from a decoded program.

With `A` the sphere's radius, that is the tile's depth `z` (0 at the sphere's light-facing side, 1 at its far side): full strength to `1 + 0.5 m / r`, none from `1.5 + 0.5 m / r` (`sun_tiles::depth_fade_range`, `depth_fade`). `fs_receive` multiplies the shadow by it, on the unclamped tile depth, so ground far behind a high caster is lit whatever the atlas holds there. `A` is the sphere's radius, not retail's walk over the descendants' extents, and `m` is retail's. Tests: `the_shadow_fades_from_the_spheres_far_side_to_one_radius_past_it`, `the_ground_far_behind_a_high_caster_is_lit` (`tests/world_layers_gpu/sun_tiles.rs`). The stage is `render.toggle pass.shadows` ([agent-api-edit.md](../../../extensions/agent/agent-api-edit.md#pass-toggles)); Shadows Off (`graphics.shadows`, `options::Shadows::Off`) plans no stage, and every other value plans it alike ([graphics-options.md](../post/graphics-options.md), "Shadows").

The caster walk includes the local biped independently of its first-person colour draw. The sphere sweeps along the lighting sample’s forward vector. The tile and its receiver use the opposite direction, towards the light, as in retail’s `c[41]` at `0x00048f85`.

The design of the tiles is [vibey-lighting-sun.md](vibey-lighting-sun.md). The mask chain above (layers 10 and 11 with the filter) is not drawn by the one frame. Limits: creatures' ground shadows are not drawn. Tests: `a_view_with_casters_gets_the_shadow_stage_after_its_last_opaque_stage` (`frame_graph/shadows.rs`), `a_shadow_falls_on_the_views_placements_as_well_as_its_clusters` (`sun_casters.rs`), `the_shadow_stage_runs_for_a_view_with_casters` (`tests/world_layers_gpu/frame_graph.rs`).

### Caster eligibility and ranking

`nearby_casters::extract` runs retail's gather (`0x00033400`) on Rust data: eligibility, a row per object, the ranked history, then the draw's threshold. A host with no game feeds the same steps roots from its tags (`nearby_casters::host_casters`, Studio's placed objects; [native-objects-host.md](../objects/native-objects-host.md), "Shadows").

```mermaid
flowchart LR
  O["root in the view"] --> E["eligibility 0x0003d7f0: verdict, fade"]
  E --> G["row: fade, priority (first 32)"]
  G --> H["history 0x0004a7c0 / 0x0004ac30: four, step 0.005"]
  H --> D["draw 0x00032350: sample x fade x weight > 0.09"]
```

| Step | Retail | Code |
|---|---|---|
| Hidden | body `+6` bit 0 set: not eligible | `nearby_casters::eligibility` |
| Policy | definition word `+0x18`: 0 admits body kinds 0 and 1 (bipeds, vehicles), 2 admits any, others none | `eligibility` |
| Distance fade | the detail byte of `0x0004baf0` over 255 (`0x0045dbb4`); a byte of 0 is not eligible. The camera distance (`0x004b9da0`, in doubles) is scaled by `0x004b9dcc`; the byte is 255 under the force-full-LOD byte `0x004ba019` or body `+4` bit 19, 0 with no model; past the last LOD distance it falls over seven radii (`0x0045dda8`) to its floor of 0.095 (`0x0045df60`) | `engine::render::object_fade::fades`, `fade_byte` |
| Dead biped | body kind 0 with `+0x10a` bit 2: `t = (tick - body+0xbc) * seconds-per-tick - 2.0` (`0x00510c54` `+8`, `+4`; `0x0045dc0c`), fade `1 - t` clamped to 1, in place of the distance fade; 0 or less (or NaN) is not eligible. The shadow holds two seconds after death and fades over one | `eligibility` |
| Camouflage | a biped's unit `+0x2b0`, when already in `[0, 1]`, scales the fade by `1 - v`; a biped or vehicle then scales it by `1 - clamp(v)` again; the result must stay above 0 | `eligibility` |
| Creature | body byte `+0xaa` 12 marks a creature, which takes `0x00032ce0`'s path; not drawn here | `Verdict::creature` |
| Row | `+0xc` the fade, `+0x10` the priority `2 r * pixel / max(|depth row . c|, 0.1)` (`0x004b9ed0`, the projection's depth row); byte 0 the local owner (`0x0003e9c0`: the local player's first-person camera, root kind 0, body `+0x13c` its identity) | `projected_size`, `extract` |
| History | per view (`0x005246f8 + 0x484 * view`): rows merge by object (`0x0004a7c0`), the four of highest priority rise by 0.005 a frame, the rest fall by it, a rate keeping its momentum (`0x0004ac30`, limit 4, step `0x3ba3d70a`); the render override's frozen flag (`0x00510c50` `+5`) skips the ranking | `Ranking`, `history::rank_and_fade` |
| Draw | sample `+0x1c` times (fade times weight) above 0.09 (`0x0045df88`) | `extract` |

The view's object list holds roots only, so the eligibility's inheritance from a parent never applies to these candidates. Row byte 3 (`keep`) is a stack byte retail never writes there; it is 0 here. The camera distance is retail's camera global, also under VR. Tests (`nearby_casters.rs`): `eligibility_follows_the_definitions_policy_and_the_hidden_bit`, `a_dead_bipeds_shadow_holds_two_seconds_then_fades_over_one`, `camouflage_scales_a_units_fade`, `a_rows_priority_is_its_projected_size`, `the_four_largest_rows_keep_their_shadow_and_the_rest_fade_out`, `the_smallest_of_five_casters_fades_out`; `the_detail_fade_falls_over_seven_radii_past_the_last_lod_distance` (`object_fade.rs`).

### Cutout casters

A caster whose material alpha-tests (grates, leaves, fences) casts its holes, in the object shadows' tiles and in the Dynamic cascades alike. `native_render::cutouts::pass_cutout` reads the test, as the Live solver's `scene::mask` does:

| Caster | Pass read | Code |
|---|---|---|
| Object | layer 10 at its first LOD that has one, the model implementation (1), as retail's mask draw selects it; without a layer 10, the layer-1 base-depth pass (implementation 0); neither: solid | `native_objects_glue::caster_cutout` |
| Structure part (cascades only) | layer 10, the structure's implementation (2); without a layer 10, the layer-1 base-depth pass (implementation 0) | `native_render::cutouts::world_cutouts`, `GpuWorld::attach_sun` |

The layer-1 fallback for both is the Live solver's (`scene::mask`).

The pass's render states give the test (`ALPHATESTENABLE`, `ALPHAFUNC`, `ALPHAREF`).

The tested stage is the one whose texel alpha the pass's combiners carry to the test, found by running the pass (`sun_casters::alpha_source`, through `shaders::psh::interp`, called by `native_objects_glue::tested_stage`): every 2D bitmap stage samples opaque white, then each in turn has its alpha alone at zero, and the first whose zero changes the outcome is the cutout's image. A leaf whose colour is stage 0 and whose cutout is the bump map's alpha on a later stage cuts by the bump map, not by stage 0's opaque alpha (which cast the card as a solid rectangle).

The shadow pass takes the render-state test on the stage's raw texel alpha, as it always has: the combiner outcome (an inverted alpha) is read only for the debug views' layer-3 pass (`cutouts::CutoutPass::Layer3`, [inspect.md](../../../apps/studio/inspect.md)), where an outcome that changes once along the alpha becomes the equivalent comparison on the raw alpha (`cutouts::step_test`), so the sampler filters the real alpha before the comparison; only an outcome of another shape maps the image through it. The casters' masks are not touched by it.

A test no stage changes is uniform: solid when it passes, nothing cast when it fails (`Cutout::empty`). Without a render-state test, a stage with `ALPHAKILL` kills a texel whose alpha is 0 (`shaders::psh::interp`), which is the test `GREATER` than 0 on that stage. The stage gives the alpha, its transform `c[18 + stage]`, addressing and filter.

Materials without an alpha test or with `ALWAYS` cast solid shadows. The loader reports unreadable tests and keeps those casters solid.

Halo 3 structure and object casters use `h3_render::objects::alpha_cutout`. For `alpha_test=simple`, the test reads one mask from the level pack. For `alpha_test=multiply_map`, it multiplies two alpha samples.

Each map applies its own scale and offset to the mesh UV, wraps and filters bilinearly. Alpha below one half lets light through. Each missing map contributes one, so a lone map still cuts holes.

The structure loader adds each mask by BSP material slot before `GpuWorld::attach_sun`. Slots with matching texture keys and transforms for both maps share the same mask and GPU buffer (`h3_render::world::sun_cutouts`). Models can load before the pack, so `native_objects_glue::ModelCutouts` resolves their masks when the first caster pass asks.

`sun_tiles_gpu::cut_block` holds both transforms, dimensions, addressing and filters in one uniform. The second width is zero for a single mask. `cut_texels` packs the alpha bytes consecutively in one storage buffer with padding only at the end. The tile, cascade and fixed world shaders pass raw UVs to the shared fragment test. `sun_casters::Cutout::covers` uses the same sampling order on the CPU.

A Halo 1 shader (`cutouts::other_game_shader`) casts solid without a per-material error: its alpha test is not read yet, and the object casters log that once as one gap (`native_objects_glue::caster_cutouts`). A pass with both a render-state test and `ALPHAKILL` takes the render-state test alone. Cutout casters draw with no culling, so a card casts from both sides.

`sun_casters::skin_cut` puts an alpha-tested material's triangles after the solid ones, one `CutoutRange` per cutout, with each vertex's texture coordinate. `SunMesh::with_cutouts` uploads the coordinates and takes each cutout's group (`sun_tiles_gpu::cut_group`, one per cutout and device, shared by every mesh). Each pass draws the solid indices with its depth pipeline and each cutout run with a pipeline whose fragment stage is `CUT_FRAGMENT_WGSL`'s `fs_cut`: it samples the alpha from a storage buffer (nearest or bilinear, the stage's addressing) and discards a fragment that fails the test. Where the pass's combiners do not carry the texel's alpha to the test as it is (an inverted alpha), `cutouts::pass_cutout_in` maps the image through the pass's outcome at each alpha (`sun_casters::alpha_passes`, run by `shaders::psh::interp`) and tests the result against 127. The test itself (`CUT_TEST_WGSL`, no bindings) is shared with the world's fixed pass, which draws the debug views ([inspect.md](../../../apps/studio/inspect.md#views)).

| Pass | Vertex stage | Solid | Cutout runs |
|---|---|---|---|
| Object-shadow tiles | `CUT_TILE_WGSL` | `0..solid` | `SunShadows::cut_pipeline` |
| Cascades and local shadow faces, objects | `sun_world::CUT_DEPTH_WGSL` | `0..solid` | `SunDepth::mesh_cut`, the coordinates as a second buffer (`sun_world::caster_meshes`) |
| Cascades and local shadow faces, structure | `sun_world::CUT_DEPTH_WGSL` | `SunGeometry::ranges` | `SunDepth::world_cut` over `SunGeometry::cutouts`, the coordinate read from `WorldVertex::uv` |

Tests: `an_alpha_tested_materials_triangles_run_after_the_solid_ones`, `the_cutout_is_the_stage_whose_alpha_the_test_reads`, `a_test_no_texture_decides_is_solid_or_empty`, `a_texkill_stage_is_the_cutout` (`sun_casters.rs`), `a_cutouts_block_and_texels_are_laid_out_for_the_program`, `the_sun_program_validates` (`sun_tiles_gpu.rs`), `the_cascade_cutout_program_validates` (`sun_world.rs`), `a_cutout_casters_hole_lets_the_light_through` (`tests/world_layers_gpu/sun_tiles.rs`), `a_cutout_casters_hole_lets_the_light_through_in_the_cascades` (`tests/world_layers_gpu/sun_world.rs`).

### Shadow entries

Layers 10, 11 and 14 take the same entries as diffuse and specular:

| Entry | How the shadow layer draws it |
|---|---|
| visible subparts | the spans' native ranges, a draw of its own (`LightModels::part_wound`); a range at an odd strip start with the front face reversed |
| state (`frame_scene::EntryState`) | `native_lights_glue::entry_state`: the toggle's rows on a model entry, an unmasked fade and the structure's upload while the device holds them, else `lights: host` |
| a LOD and pass selector | the material's pass at that level and selector (`shadow_look::shadow_look`, `receiver_look`), keyed by it in the resolver (`materials::Variant::selection`); a level or pass the material lacks is a named refusal (`LightRefusal::NoLayer`, `NoPass`) |

## Interfaces

- **In.** The light's caster and receiver groups and its shadow block
  (`c[40..48]`, `native_lights_glue/host/shadow.rs`); `FrameScene::nearby_casters`
  and the object shadows' layer-11 groups for the object-shadow stage.
- **Out.** A light's frozen map (`shadow_gpu::SampledMap`, depth or colour
  mask) bound at its receivers' engine texture 13 or 8; the object-shadow
  stage's tiles.
- **Guest points.** `LIGHT_GEOMETRY_DRAW` (`0x0004d0b0`, its seven stack
  arguments and 28-byte return declared in `engine::points`) and the cut
  `object_shadows` (`0x000335e0`).

## Rules and limits

- No guest layer, caster or filter runs. A light pass the host cannot
  draw is a named, logged gap, not a guest draw.
- A scaled view draws its shadow layers like an unscaled one: the map's
  viewport and the freeze are sized per target copy (`frozen_size`).

## Not verified

- Pixel parity of the layer 10, 11 and 14 draws against retail, on the Old Mombasa level and on the Vibey lighting setting at render scale 2.
- Application sites that those scenes do not exercise.
- The frame cost of row gathering, mask setup, decoding and per-range preparation.

## Related

[native-lights.md](native-lights.md), [native-shadow-layers.md](native-shadow-layers.md) (the layers drawn from the scene), [layer-draw.md](../../engine/layer-draw.md), [vibey-lighting.md](vibey-lighting.md), [native-ab.md](../../../graphics/notes/native-ab.md).
