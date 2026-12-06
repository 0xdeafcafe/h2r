# Retiring D3D: R5, the rest of a game view

Status: Partly built. Fog, water and layers 2 and 17 draw per item; the sky's constants, rows, look and geometry come from the plan, and its cut passes over the guest's sky.
Code: `crates/rewrites/native-render/src/sorted_entries.rs`, `crates/rewrites/native-render/src/fog.rs` (`clear_fog`, `sorted_run`), `crates/rewrites/native-render/src/layer_pass.rs` (`sorted_layer_run`), `crates/rewrites/render-bridge/src/native_layers.rs` (`frame_layer`, `frame_late`). Tests: in those files, `crates/rewrites/render-bridge/tests/native_fog.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../runtime/switches.md).

R5 of [retire-d3d.md](retire-d3d.md) moves the rest of a game view off the
guest's draws: the sky, layers 2 and 17, the late layers 6 and 16, and
the passes named in "By caller" there. The rule is the plan's: an item a
stage cannot draw keeps its guest draw in its place, counted
`scene_kept_*` by cause.

## What is kept

Each counter is in `render.scene` (**Code**; causes in
[native-world-walk.md](../rewrites/native-render/world/native-world-walk.md), "What the scene cannot draw
keeps its guest draw").

| Stage | Counter | Kept |
|---|---|---|
| Layer 2, scene and alternate view | `scene_kept_2_*`, `scene_kept_alt2_*` | what the plan refuses, plus `set` and `entry` from the sorted runs |
| Layer 17 | `scene_kept_17_*` | the same, at the scene's view only |
| Colour pass, screen effects | `scene_kept_post_colour_*`, `scene_kept_post_screen_effect_*` | a call the host does not arm (`host`, `args`, `plan`, `arm`, the screen effect's preflight causes); a glow that draws nothing is not counted. A HUD widget's call is R6's |
| Flare fans | `scene_kept_flare_<site>_<cause>` | a fan left to the device: `boundary`, `entry`, `preparation` or the check's refusal (`flares::Refusal::cause`) |
| Fog, layer 16 | `scene_kept_16_*` | the walk's per-slot causes, `state` and `entry` from the sorted runs, objects' items, other callers, view refusals. A record with no layer-16 entry draws nothing and is not counted (`fog::guest_items`) |
| Water, layer 6 | `scene_kept_6_*` | as the fog's, plus `target_view` and `no_parts` |
| Sky strip | `scene_kept_sky_*` | extraction, view and range refusals, then `IndexedPass::for_sky`'s |

## Fog and water per item

`one_frame` takes layers 16 and 6 from the scene. `native_fog::draw_view`
and `native_water::draw_view` hand each view's visible clusters and
placements to the fog and water glue, which plans every item's parts into
the view's late layer of the frame scene (`scene_step::record_late`); the
frame's passes draw them in the scene's order. The guest's layer draw does
not run, so no item is held, passed over or kept.

## Layers 2 and 17

`one_frame` takes layers 2 and 17 from the scene: `native_layers::frame_layer`
and `frame_late` plan each visible cluster's and placement's parts into the
frame scene at the layer's slot. The guest's layer draw does not run.

## The sky from the plan

The game view calls `native_objects::frame_sky` before fog when the sky is
enabled. It resolves the selected scenario sky and updates the rest-pose
node count. Once the simulation publishes the matching pose, the producer
submits the model's layer-15 items to the frame scene.

The producer draws once the object worker's models are resident and the
items' pipelines are visible. Both wait on the frame clock
(`timeline::frames`): models published in a frame are resident from the
next one (`MapState::resident`), and a pipeline is visible the frame after
it was built (`gfx::compile::Pending::previous_frame`). Every `Swap` ticks
the clock (`render_bridge::frame_wait::swapped`). A clock behind the `Swap`
count stops the frame by name (`MapState::check_held_back`, over
`render_bridge::frame_wait::check_clock`) rather than
leaving the sky and every object undrawn.

| Wait | Until | Otherwise |
|---|---|---|
| Loader running | it publishes, inside the map load ([native-renderer.md](../rewrites/native-render/world/native-map-load.md)) | it finished with nothing: `sky loader ... finished without resident models`; after the map load: `sky: ... not resident after the map load` |
| Published, not resident | the next `Swap` | the clock is behind the `Swap`s: `published but never resident` |
| Pipeline building | the frame after it is built | it failed: `sky pipeline` |
| No transparent part with a layer-15 pass | never: nothing to draw, as on the Xbox; the load says so once | |

`0x0004c690` draws a part only when it is transparent (kind 4: it skips
kinds 0, 1 and 5, and `0x0013d9f0` passes only 4 and 5), has a material,
and its template has layer 15 (the mask bit at `0x0004c88a`). The load
takes the same parts (`native_objects_glue::sky::sky_part`).

Many skies are only blended layers: every Ascension sky shader is a
transparent template (`sky_one_alpha_env`, `two_alpha_clouds`,
`one_add_illum_detail`). Behind them is the frame's clear, the fog's or
the sky's clear colour (render-loop.md), not black.

## The sky's node rows

Each selected section gets its pose rows from
`scene_extract::layout::sky_rows::rows_of`.

| Step | Guest | Made from |
|---|---|---|
| Rest pose | `0x0003ea60` | the guest's rest matrices at `0x004c5040` (made once per sky model) |
| Sky matrix | `0x0003ebd0` | `sky +0x14` scale, `+0x80` angle, the elevation double at `0x0045dbe0`, the global up, `sky +0x18` times the camera |
| Node | `0x0003ebd0`'s loop, `0x00142a60` | the rest matrix plus `[0x004687a4]`, under the sky matrix |
| Rows | `0x001376c0` | under the node's inverse bind (`mode` node `+0x28`), three rows |

A section with no single node (`SECTION_NODE` -1) takes its node map's
palette as `0x00137800` builds it (from `0x0003e380`, detail level 4):
every node's rows, then the sky group's compound nodes (`mode +0x38`,
group `byte mode +0x3c + 4`), each the weighted sum of up to four of the
matrices so far (`m·w + sum`, the fourth weight `1 - sum`), then the
section's node map over them. The guest reads that map from the loaded
section (`+0x34`, its `+0x64`); the cut never runs `0x0003e380`, so that
pointer stays null and the native draw passes the map of the section it
read from the same raw block (`native_objects_glue::sky::Section`,
`tags::model::Section::node_map`). Every converted Halo 1 sky is such a
section. A model with flag bit 2 (one matrix) is declined, `palette`; a
group or record that does not read, `blend`; a node map that is empty or
names a matrix not made, `map`.

## The sky's program and textures

The object worker mounts sky models through the lit-model loader.
`native_objects_glue/sky.rs` selects the first permutation of each region
at detail level four and enumerates its part materials' layer-15 passes.
`LitObjects::plan_layer_item` resolves each material at the render clock
and supplies the shader, texture bindings, section decompression and draw
state to `ObjectsPass` in the view's late slot.

The strips inherit the opaque pass's device states with two changes
(`sky_states`), both the sky renderer's own:

| State | Value | Guest |
|---|---|---|
| `CULLMODE` | none | the strip draws both faces |
| `DEPTHCLIPCONTROL` | `0x10` (`D3DDCC_DEPTHCLAMP`) | `0x0004c690` pushes `0x10` to `NV097_SET_ZMIN_MAX_CONTROL` (`0x1d78`, shadow `0x004075e0`) at its entry and 0 at `0x0004c9e9` |

With the clamp the resolved draw's `w_clamp` holds the sky's W to the
view's clip range instead of clipping it, so a sky past the far plane
fills the background (and what an alpha-tested surface such as
mainmenu's water leaves uncovered) rather than leaving the clear colour.

## The sky and the fog

Halo 2 draws the sky, then the atmosphere's fog screen pass over the
whole view (`0x0002c0d1`, `one_frame::late::draw`). The sky writes no
depth, so the fog reads its pixels at the clear depth and covers them at
the fog's maximum density. Halo 1 fogs its level's surfaces and never
its sky.

| Sky | Tag path | Order in the view |
|---|---|---|
| Halo 2's own | anything else | sky, then fog: the sky is hazed |
| imported from Halo 1 | `halo1\...` (`h1store::key::PREFIX`) | fog, then sky: the sky is unfogged |
| imported from Halo 3 | `halo3\...` | fog, then sky: the sky draws under its materials' own atmosphere ([objects.md](../tools/h3/objects.md#the-skys-atmosphere)) |

The loader marks a map's Halo 1 and Halo 3 sky models
(`native_objects_glue::sky::unfogged_model_ids`); `late::draw` asks the
host (`native_objects::sky_after_fog`, `Host::sky_draws_after_fog`) and
draws such a sky after `native_fog_quad::draw_view`. The fog has already
covered the clear behind it, and the dome's opaque picture replaces it.

A Halo 3 level whose content authors no fog has no Halo 2 fog to draw:
its surfaces and object parts carry their materials' Halo 3 atmosphere
in their own pass ([materials.md](../tools/h3/materials.md#the-atmosphere)).

Blood Gulch's fog is peach (`1, 0.9, 0.77`), density 0.4, 3 to 100
units. Under it the dome's blue `(70, 92, 185)` drew as lavender
`(144, 147, 189)`. Drawn after the fog, it stays blue.

## The sky's steps

`render.scene` counts where the sky's frame stops and what it issues
(`native_sky::step`): `sky_no_sky`, `sky_rest_pose_held`,
`sky_no_layer_15_part`, `sky_pipeline_held`, `sky_pushed`, `sky_h3_pushed` (the stored Halo 3 parts' stage), and for each planned
draw `sky_draw_<depth compare>_zw<depth write>_blend<on>_rgba<channels>_clamp<on>`.

## The sky's cut

The frame owns the primary sky. The ocean's reflection (`water_end`,
`Device::sky`) plans the selected sky again through the same stage
(`native_objects::frame_mirrored_sky`) and pushes it after the
reflection's bind and clear of `Game(0x15)`, drawn under
the mirrored view's `c[0..12]` (`0x00012fa0`'s 48 words) at the target's
512 by 256 guest size (`native_objects_glue::sky::MirroredSky`).

## Not built

- **The flare passes, the post and layers 18, 19 and 21 from the scene.**
  `0x0002dd30`, `0x0002df00` and `0x00013870` still run, and their native
  passes draw into the device's live targets at the guest's calls. Cutting
  them needs the graph to own the view's targets. Layers 18, 19 and 21
  draw at their sorted entry in slot 9 or 10, after the view snapshot
  (`native_render::snapshot_gpu`). The water's full-size colour copy is
  there too (`snapshot_gpu::ColourCopies`).

Tests: `the_strips_rows_are_made_from_the_skys_tag_and_the_rest_pose`,
`the_product_is_the_guests_composition` (`sky_rows`),
`the_rows_arm_answers_after_its_matches_and_stops_at_a_difference` (`native_sky`),
`a_passed_over_entry_reads_as_passed_and_keeps_its_slot_and_neighbours`,
`the_cached_restore_list_reads_from_the_descriptor_table` (`sorted_entries`);
`the_host_gets_the_calls_words` (`tests/native_post.rs`),
`a_kept_post_call_or_flare_fan_counts_its_cause_and_owes_the_hud_nothing`
(`native_hud::kept`), `what_the_guest_still_draws_is_counted_scene_kept_by_cause`
(`tests/native_fog.rs`), `a_sky_strip_keeps_its_cull_and_each_refusal_is_named`
(`tests/world_layers_gpu.rs`), `a_kept_strip_is_counted_scene_kept_by_its_cause`
(`native_sky`), `the_world_layers_are_cut_in_their_slots` (`tests/cut.rs`).

## Related

- [retire-d3d.md](retire-d3d.md): the plan and the other slices.
- [native-renderer.md](../rewrites/native-render/native-renderer.md): the sky and residual geometry stages.
- [layer-draw.md](../rewrites/engine/layer-draw.md): the entry loop and its build.
- [native-water-fog.md](../rewrites/native-render/world/native-water-fog.md): the fog and water passes.
