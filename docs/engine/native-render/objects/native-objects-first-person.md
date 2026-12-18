# Native objects: the first person

For translated first-person parts under Dynamic, `surface_fog::first_person`
scales the combined opaque light in linear space. This includes the
accumulation texture and reflections. The night hemisphere sets the tint
at night. The auxiliary projection receives no world fog or shadow lookup.

Retail, the HUD and separate emissive passes keep their own inputs.

Status: The Rust game frame gathers each local player's pose and submits
its opaque weapon, arm and body parts to the graph. Part of stage 2
([native-objects.md](native-objects.md)).
Code: `crates/engine/render-bridge/src/native_first_person.rs` (`frame_prepare`, `frame_draw`), `crates/extensions/game-render/src/native_first_person_glue.rs`, `native_first_person_load.rs`, `crates/engine/engine/src/render/light_gather/{first_person_items,first_person_effects}.rs`. Tests: `crates/engine/render-bridge/tests/native_first_person.rs`, `crates/engine/engine/tests/light_gather_differential.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Piece | Value |
|---|---|
| Guest entry | `0x0003fdf0` (`points::FIRST_PERSON_DRAW`), `ret 4`, AL = 1; the call (0 or 1) is the stack argument, the mode is in `eax` |
| Cut row | `first_person` in `render_bridge::cut::CUTS`; producer `feature::native_first_person` (`cut::OWN_PRODUCER`); census row `partial` |
| Slot | `native_first_person::SLOT`, `ViewSlot::FirstPerson` (slot 10), after the world's transparents (slot 9), before the flare query |
| View | the frame step's `ViewKind::FirstPerson`; its parts, in the view's order, are the arms and weapon |
| Split | the guest's: `0x0003fdf0` tests the stack argument at `0x0003ffa0` |
| Other slot-10 entries | the first-person lights (`0x000404b0`, [native-lights.md](../lighting/native-lights.md)) and the sorted pass `0x00040870` |
| Call 0 | layers 1, 3, 8, 20 and 7, then layer 2 when `0x00044370` says so (`0x00040284`) |
| Call 1 | layer 16 only (`0x0003ffbf` sets it, `0x00040010` jumps to the same draw at `0x00040284`); `native_first_person::LATE_LAYER` is 16 |

Viewmodel requests draw once the map worker publishes their definition and the pipeline is ready on a following frame. A failed model reports its datum and load error, and a stopped worker its own. A refused pipeline is a gap ([Pipelines](#pipelines)).

## Third person and first person

The first-person weapon and arms are drawn by `0x0003fdf0`, called twice from `render_scene_passes` (`0x0002c2b3` with argument 0, `0x0002c2c2` with argument 1, the first-person lights `0x000404b0` between them), after the transparents. They are not drawn by the base layers' layer-3 call, which the caller check pins.

They have no camera of their own: `0x0003fdf0` and its call site (`0x0002c1d0`..`0x0002c2c2`) set none, so they draw with the render camera record (`0x004b9da0`) and the projection the game view drew with. In first person that record is the player's: the first-person camera update `0x0023c110` takes its field of view from `0x00187130` (its only caller), so the weapon and the world share one field of view. The arms and weapon sit in front of it in world space, posed by their node matrices.

The look-down body is a separate first-person model. `0x00166198`
checks the representation's body model against the unit's model node
count and checksum and tests its camera pitch threshold. At
`0x0016621f` it writes a row using the unit's world-space node matrices.
The arm row at `0x001660d8` and the weapon rows at `0x0016617a`
use camera-relative poses. The VR own body writes the unit's own render
model over that row, or after the rows
([The own body](../../../extensions/game/vr-head-look.md#the-own-body)).

## The cut

The game frame calls `native_first_person::frame_prepare` for each view.
The pose gather selects the camera unit and composes the weapon and arm
matrices. Before the world's gather, `prefetch` queues each distinct missing
model in pose order through `Host::want`. It skips requests already in flight
or awaiting a frame swap.

The first person's effects (`frame_effects`) run after the
main view's gather has published the visibility struct (`one_frame::MAIN_STEPS`):
each system's update `0x00174420` reads that struct's cluster bits, region
rows and windows, and its block is the physics heap's between frames, so
the rows of an earlier frame name windows past the block. Private section and palette scratch supplies the frame scene
with the selected parts and shader rows. `frame_draw` queues the mounted
models in the existing first-person pass; a missing non-base shader pass
panics with the shader and its layer mask.

`frame_draw` checks the gather's model count (`0x004c1bd4`) and the
host's `hidden_reason` for the local seat before opening a view. The
Forge editing camera keeps the seat's HUD and omits the posed arms,
weapon and look-down body. The gather still identifies the first-person
owner for the world pass.

A visible view requests missing models through `Host::want`. At the
first missing node map it leaves the view empty for that frame. The
host checks for a failed or lost answer. Loading models never holds a frame.

The load compiles every drawn part of each section, a transparent one
(kind 4) too, so the layer-15 items of a part with no layer 3 find their
part in `LitObjects::plan_layer_item`. A part the model's own materials
leave out of its layers has no part there, and the item's plan names
`NoPart`.

The loaded set supplies each section's node map and disc-ordered part
headers. Retail reads these parts through the resident section pointer
at `0x00044a33`. The native item and layer walks read the mounted
headers for part kind, material, size, topology and subpart range.

The loader's set is used from the frame after its
load finished (`MapState::activate`): `timeline::frames()` must pass the
load's frame, and the frame step's swap (`frame_wait::swapped`) counts
it. Without that count the view waits on its models forever.

## Items

The pose gather fills the camera unit and its model rows at
`0x004c1bd0`. Each row names its model and lighting owner and supplies
its posed matrices. The section chooser uses the highest first-person
LOD and the model's section remaps. A private record table holds the
selected sections and their palette offsets for this view.

`first_person_items::mounted_records` reads the private record indices, selects
the visible parts and their shader levels, and returns their layer masks.

The scene stores the base parts, their owners, subparts and matrix rows
under the view's player and viewport. A part whose layer word holds
layer 1, 8, 20, 7 or 15 (`viewmodels::FIRST_PERSON_ITEM_LAYERS`) also
takes one item per pass of that layer (`Host::layer_pass_count`) in the
view's layer pass, layer 15's at level 0. A part with no layer 3 takes
only its items. The view holds the auxiliary state toggle's rows and clip
(`0x00012d50`, `View::aux_depth`, read when the view opens in
`native_first_person::frame_draw`): retail draws the arms and weapon with
record bit 11 under it, which scales the view rows and the W clip's near end
so their depth falls in front of the world's.

A part of layer 3 or of an item
layer with `PartFlags::AUX_DEPTH` draws with those rows and clip
(`native_first_person_glue::aux_for`), so the weapon does not intersect a
wall and layer 3's `Equal` test meets layer 1's depth. The items take the
same rows as layer 3, and the display frame blends and rebinds both alike
([framescene-display-rate.md](../../../graphics/framescene-display-rate.md)).

## Effects

`0x00174220` with argument 1, which the body calls after its prologue, is ported (`engine::render::light_gather::first_person_effects`). It walks the particle systems (`[0x00510c74]`) in index order and selects each one that meets all of:

- its effect's owner is the current user (`[0x004b9ed8]`) with the first-person camera (`0x00155760` answers 0);
- its location reads (`+0x30`);
- it has no parent (`+0x4c`);
- it is in a visible cluster (the bits at `[0x00547f88 + 0x21c]`, which `one_frame::main_vis` writes after the view's gather; [native-particles.md](native-particles.md), "The per-view update") or has the definition's bit 9.

The per-view update `0x00174420` of each selected system stays a guest call (its stamps, which the effects shadow keeps render-private, and particle draws, [framescene.md](../../frame-scene/frame-scene.md)). It is made at the stack depth the guest makes it (`RESERVE`), with the selection bytes' upper stack bytes as the guest pushes them.

The selection is read again after each update. A particle model's definition (`PRTM`, `prt3`) is the guest's `0x001751d0`, called once per system. A system whose definition does not read stops the walk: the drop `effects`.

## Drops

A model still loading can draw on a later frame. An unreadable section
or palette or unsupported part names its
cause on the Rust frame.

A frame that posed a first person but drew none of it counts
`first_person_skipped_<cause>` in `render.scene` (`native_first_person::Skipped`):

| `<cause>` | Meaning |
|---|---|
| `pipelines_warming` | a variant of the view's layer 1 or 3 draws is still compiling; no part draws and the frame is held (`frame_wait::hold("first_person")`), as the objects stage's is, for at most `WARM_FRAMES` frames in a row ([Pipelines](#pipelines)) |
| `sections` | the view's sections did not read (a gap, logged once) |
| `unresident` | a model the view draws is not resident yet (asked for) |
| `stale_set` | the model set is not the current map's |

A view whose pose gather leaves the model count `0x004c1bd4` at 0 counts the
gate that closed, `first_person_gather_<why>` in `render.scene`
(`native_first_person::gather_gate`, over the gates of `0x0003d2c0`):

| `<why>` | Gate |
|---|---|
| `observer_unit` | the scripted camera at `[0x00510c6c]` is active in mode 4 and the gather accepts its target unit at `+0x3c` into `0x004c1bd0` |
| `view_unit_word` | `[0x004b72c0]` is not -1 |
| `no_user` | the view's user `[0x004b9ed8]` is -1 |
| `camera_kind_<kind>`, `camera_blend` | the user's camera is not the first person's (`0x0023c110`), or its blend is not `[0x0045dbd8]` (`0x00155760` not 0) |
| `no_player` | the user's player in `[[0x004e8c20] + 0xc]` is -1 |
| `pose_zero_blind` | `0x00165f16` returned 0: campaign (`[[0x004e6948] + 8]` 1) with the Blind skull's byte `[0x004f55e2]` set |
| `pose_zero_no_slot_on` | `0x00165f16` returned 0: neither slot of the user's block (`[0x004e9bc8] + 0x20cc * user + 0xc`, `0x1010` each) has flag bit 0, which the slot finish `0x00166d75` sets only for a bound animation (a weapon whose first-person graph lacks the action, or whose lookup is out of string-ID order) |
| `pose_zero_no_slot_weapon` | `0x00165f16` returned 0: neither slot holds a weapon (`+4` -1) |
| `pose_zero_block_empty`, `pose_zero_block_unit_differs` | `0x00165f16` returned 0: the block's unit (`+4`) is -1 or not the player's |
| `pose_zero_selection` | `0x00165f16` returned 0: the block's representation (`+8`) is outside the globals' player representations (`[[0x004e034c] + 0x138]`) |
| `pose_zero_past_gates` | `0x00165f16` returned 0 past every gate above: the memory read afterwards is not what the call saw |

## Host

`native_first_person_load` mounts the requested render model. Each
part's program inherits the native opaque pass state. The host plans
the frame scene's parts through `LitObjects::plan_part_of` and the
view's layer items through `LitObjects::plan_layer_item`, warms their
pipelines and pushes them at the view's transparents slot in call 0's
order:

| Order | Stage | Why |
|---|---|---|
| 1 | layer 1 (`native_layers_glue::push_object_layer_at`), into Game(1) and the scene depth | writes the depth that layer-3 passes testing `Equal` without writes need (`fp_arms`, part of each weapon), and the accumulation layer 3 samples |
| 2 | layer 3, `FirstPersonPass` | the base parts |
| 3 | layers 8, 20, 7 | as the scene's objects |

### Pipelines

`Host::draw_frame` asks for the pipeline of every draw of the view, layer 3's
and each layer's, in one pass (`LitObjects::frame_pipeline_states`), so
all the view's variants compile together. `WarmGate::admit` then decides:

| Pipelines | The view |
|---|---|
| all ready | draws |
| a layer 1 or 3 draw's compiling (`holds_view`), under `WARM_FRAMES` (600) frames since the wait began | draws nothing; the frame is held (`pipelines_warming`) |
| only a later layer's item compiling (layers 7, 8, 20) | draws its ready draws; the item joins when ready |
| one compiling past `WARM_FRAMES` | draws its ready draws; a gap names each one left out (model, section, part, shader, layer, pass) until it is ready |
| one failed, or its model or variant gone | draws the rest; a gap names it |

Layer 3 holds the view because the arms and weapon are its parts; layer 1
because it writes the depth and accumulation layer 3 draws over. A later
layer's item is an illumination or a reflection over them, left out until
ready as the scene's objects leave theirs. A Halo 1 assault rifle's
counter digits are such an item (layer 7, `illum_detail`): their variant
is the level's own and compiles behind its queue, about 550 frames on Rat
Race, and holding the view for it hid the arms and rifle that long.

The layer items compile as the scene's objects' do, so they share its
gaps. `fp_arms`' layer-8 pass (`default_environment_map_tangent_space`)
reflects through a cube bitmap on stage 3 (`dot_rflct_spec`). Each
bitmap stage compiles with its image's shape, as the structure's layers
do (`stage_images::layered_dimension`): the load's stage source
(`stage_images::MapStageSource`) decodes a cube or volume whole,
`object_program::object_pass_shaped` and `object_layer_pass_in` compile
the stage as that shape, and `LitProgramInput::layered` carries the
image to `LitObjects::program`, which binds it as a cube or 3D view.

### Shield overlays

The shield and overshield on the arms are not layer 2: `fp_arms` has
no layer-2 pass. They are variant overlays (`0x0004bf8f`..`0x0004c032`,
`sections::effects`): the object visit draws the model again with an
override shader from the hlmt's row `[hlmt+0x64]`.

| Overlay | Active when | First person | Third person | Alpha |
|---|---|---|---|---|
| shield impact | body `+0xf4` above 0 | row `+0x80` | row `+0x88` | body `+0xf0` |
| overshield | body `+0xf0` above `[0x45dbc0]` | row `+0xec` | row `+0xf4` | `[0x45dbc0]` minus body `+0xf0` |

On Lockout they are `materchief_plasma_shield_fp` and
`materchief_overshield_fp`, both transparent templates with layer-15
passes only, so they draw in the first person's sorted pass
`0x00040870` (slot 10).

| Step | Third person | First person |
|---|---|---|
| records | `frame_models`: `Walk::visit` emits each active overlay's records (flags bit 15, the shader in the override table, alpha into the lighting's `+0x77`) before the base ones | `viewmodels::extract` does the same for the first owner's model, the arms |
| parts | the override shader's layer word, 15 alone: a sorted entry each (`record_parts`) | an item of the view's layer-15 pass, level 0 |
| compile | `override_materials`: the layer-15 passes of every shader an `hlmt` row names (`variant_overlay_shaders`) over every part | `native_first_person_load::overlay_materials`, the same set |
| draw | the scene's sorted list in slot 9 (`native_objects_glue::frame`) | a layer stage after layer 3 in the view's transparents slot, in record order |

A pass that reads an input the object path does not give (`object_program::inputs_supported`) is a logged gap and draws nothing.

A shader property an object function drives reads the arms' and weapon's function values, evaluated at the setup from the shaders of the parts each object's records draw (`setup::viewmodels`, [native-objects.md](native-objects.md), "Object function inputs"). A stage bitmap that does not decode logs the stage source's reason (`StageSource::refusal`).

A part sampling engine texture 3 binds the frame graph's accumulation
colour target, Game(1), at its logical size.

The load compiles with the world objects' supplies, from
`native_objects_glue`: one source for the engine stages
(`object_engine_stages`), the lightmap stage (`engine_lightmap`) and the
vertex programs (`vertex_program`).

| Supply | World objects | First person |
|---|---|---|
| Engine texture 3 (texture accumulation) | bound | bound |
| View and scene copies (engine texture 17) | bound for the sorted handlers' layers | none: no sorted handler draws them |
| Engine texture 27 | the rasterizer default (`bind_default_engine_textures`) | the weapon screen copy, target `0x10` |
| Normalisation cube, uniform lightmap | as loaded | as loaded |

A record's layer-3 implementation comes from the record writer's
lighting choice `0x0002d000`. A model record whose `+0xc` bits 18..28
are `0x7ff` gets 2 or 3 (1 is a BSP lightmap instance, 0 the BSP, 4
never). On Lockout's `fp_arms` (`h2 shader lockout
'objects\characters\masterchief\fp\shaders\fp_arms'`), both sample engine
texture 3 at stage 0 (`lightmap_dynamic`).

Implementations 0 and 1 read
`v7` and `v8`, which only a placed record's lightmap streams give, and
implementation 4 (`sh_dynamic`) reads `c[29]`, which no layer-3 draw
sets: a first-person record draws none of them
([native-objects-programs.md](native-objects-programs.md), "The vertex
streams"). The part publishes only the implementations that compile. A record that
picks another one panics with the part and the implementation
(`one_frame: first-person model ... the part has no implementation n`).

### The weapon screen (engine texture 27)

The engine-texture table binds 27 (`0x00019ad5`) to target `0x10` while the fog byte `[0x00485a76]` is set, else to the rasterizer default. The scene passes set the byte around the player chain and the first person (`0x0002c1d9`), so only the first person samples the target: the sniper rifle's scope screen (`fp_sniper_rifle`, shader `sniper_rifle_screen`, layer 7). Target `0x10`'s case in `0x00014f60` (`[0x00015164]` is 7, `0x00014ffc`) binds the texture `[0x00509374]`: 64 by 64, `A8R8G8B8`, swizzled (`0x00014850`), so the stage reads it in normalized coordinates. Table entry `0x10` is never made, so the size words `0x00019b15` writes are 0, as the resolver leaves them.

The player chain (`0x0002c1d0`..`0x0002c2a6`) fills it. With the view's user on its first-person camera (`0x00155760` gives 0), it takes the player's unit's held weapon (`+0x212` into the handles at `+0x218`, `0x000cbd50`).

When both floats at the weapon definition's `+0x314` and `+0x318` are non-zero, `0x0002afa0` draws a fan over the whole target (the rectangle `[0x0045dc90]`, 64.0). Its setup `0x0002b000` binds target `0x10` and samples the view's target at stage 0, linear and clamped.

Its attribute callback `0x0002b220` sets each corner's coordinate about the centre anchor (`0x001396c7(4)`: the HUD frame's midpoints, with y where the aim point projects). The half extents are the raster rectangle's (`0x00485648`) width times `+0x314` and height times `+0x318`, each times 0.5. The view's target is linear, so the coordinates are its pixels.

The native frame makes the same copy:

- `scene_extract::hud::weapon_screen` reads the chain and gives the window (`WeaponScreen::source`).
- `native_first_person_glue` pushes `FrameOp::CopyRegion` of that window of the scene colour into `Slot(0x00509378)` (`frame_graph::targets::WEAPON_SCREEN_SLOT`), before the first person's stages.
- The frame graph filters it onto the whole target (`Targets::copy_region`).
- The first person's load compiles 27 as an engine stage (`EngineStages::weapon_screen`, `ObjectPass::weapon_screen`).
- Its stages name the slot in `Stage::samples` and bind it (`LitObjects::set_weapon_screen`).

A frame whose weapon does not zoom leaves the target as the last copy left it. The copy writes alpha as well, which retail's colour write mask (`0x10101`) leaves.

## Tests

| Test | Shows |
|---|---|
| `the_plan_keeps_the_pose_gather_for_the_frame` | the frame retains the pose gather |
| `a_swap_counts_the_frame_a_loaded_set_waits_on` | the swap advances the frame a loaded set waits on |
| `first_person_draws_after_the_world_transparents` | slot order |
| `each_call_draws_its_layers` | the call split |
| `an_unreadable_part_is_a_named_drop` | the drop name |
| `the_first_persons_view_takes_the_render_camera_the_game_view_drew_with` | the camera |
| `a_committed_pass_draws_every_planned_part_and_names_each_drop` (`native_first_person_glue`) | the host's pass |
| `the_weapon_screen_window_is_normalized_over_the_guest_target` (`native_first_person_glue`), `the_weapon_screen_reads_the_zoomed_window_about_the_centre`, `the_weapon_screen_needs_a_first_person_users_unit` (`scene_extract::hud`), `the_weapon_screen_slot_is_its_64_square_texture` (`frame_graph::targets`), `the_object_binder_follows_the_engine_texture_supply` (`object_program`) | the weapon screen copy and its binding |
| `a_compiling_variant_holds_the_view_until_the_budget_then_draws_without_it`, `a_failed_variant_never_holds_the_view`, `a_gap_names_the_model_part_shader_and_layer` (`native_first_person_glue`) | the pipeline gate and its gap's name |
| `first_person_items_match_the_lifted_original` (`engine/tests/light_gather_differential.rs`) | runs `0x0003fdf0` lifted to the end of its record loop against the item build, byte for byte |

The tests down to `the_first_persons_view_takes_the_render_camera_the_game_view_drew_with`, and the cut row's, are in `render-bridge/tests/native_first_person.rs`. The unit tests of `first_person_effects` drive the walk with `entry::testing::run` (index order, an update that retires a later system, a third-person camera, a particle model's guest definition). The first-person lights are the lights stage's ([native-lights.md](../lighting/native-lights.md)).
