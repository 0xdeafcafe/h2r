# Placed objects with no guest

Status: World and Pose draw placed models with level lighting, overlays, sorted parts and shadows. Studio estimates the light from the BSP and sky tags.
Code: `crates/extensions/level-objects/src/host.rs` (`HostObjects`, `RestModel`), `src/host/loader.rs` (`HostLoader`), `src/loading.rs` and `src/models.rs` (`load_definition`), `src/read_ahead.rs` (`ReadAhead`), `src/casters.rs` (`CasterSet`), `src/plan.rs` (`opaque`, `held_objects`, `issue`), `src/seams.rs` (`Seams`). `crates/engine/scene-extract/src/layout/nearby_casters.rs` (`host_casters`). Tests: `level_objects::host::tests` (`posed_nodes_replace_rest_matrices`), `nearby_casters::tests::a_hosts_roots_are_ranked_as_the_pools`, `object_lighting::tests::the_defaults_read_from_the_executables_image`; the disc tests `studio::viewport::level::tests::the_coagulation_objects_draw_and_cast` and `studio::headless::pose_page::disc_pose_stage_by_the_game_renderer`.
Switch: none.

A host with no game (Studio's own drawing) draws a scenario's placed objects
with the game's own object code. `level_objects::host::HostObjects`
loads each placed definition through the map load's own step
(`load_definition`, which `load_objects` calls for every definition of the
map): the render model once per model (`preload_model`: its programs,
textures and coverage) and the definition's sun caster model
(`CasterSet::add`).

```text
 game:  load_objects  --+
                        +--> load_definition --> preload_model, CasterSet::add
 host:  HostObjects::load, ::load_ahead
```

A whole level loads with `HostObjects::load_ahead`: up to eight threads read
the render models, each on its own handle of the map, make their stage
textures and hand their programs' sources to a `shader_cache::Prewarm`, while
the caller uploads the definitions in their own order (`src/read_ahead.rs`,
the host's form of the
[game's read-ahead](native-objects-residency.md)). A model no reader sent is
read at its upload.

### One by one

Every load of a host goes through `HostLoader`. A host with one thread, whose
bytes come late or whose memory is small (the
[browser](../../../apps/studio-web/viewport-desk.md#the-levels-objects)),
drives it itself:

```text
 open ─> share ─> read(definition) ─> bytes ─> add ─> objects
                  the map alone                the device   what is loaded so far
```

| Step | Does |
|---|---|
| `share` | reads what every model draws with, so a later `read` leaves nothing in the loader but decoded images |
| `read` | resolves a definition and reads its model. It uploads nothing, so a caller can drop the answer and ask again |
| `release` | lets the decoded images go |
| `bytes` | what `add` would put on the device: images a model before it brought are not counted again |
| `add` | uploads it. What does not load is a gap |
| `objects` | a `HostObjects` of all that is loaded, which shares its models with the one before |

### The rest model

The host keeps one thing the game's load does not: each definition's rest
model (`RestModel`), made beside its caster model from the same default
variant (`native_render::model_load::default_model`). It holds the sections
the variant picks at their highest detail, each with its rigid node, and the
pose their node rows are made from (`sky_rows::TagPose`: each node's rest
matrix the inverse of its inverse bind, the drawn level's blend rows), which
the game reads from the object's records instead.

The load, the plans and the stages are the crate `level-objects`, which links
no game crate: `game-render` runs it over the guest's records, Studio and
`level-view` over a document's placements. What the running game answers
(the player's data folder, the cinematics' reflection tint, another map's
files, the built light, the display's lens) is passed to each load as
`Seams`: `game_render::native_objects_glue::SEAMS` in a process with the
game, `Seams::ALONE` in one without. Alone, Halo 3 parts have no texture
packs and Forge's hologram material does not resolve.

| Input | Game | Host |
|---|---|---|
| definitions | the scenario's palettes, then every object tag | the placed definitions |
| render model, programs, textures | `preload_model` | the same |
| caster model | `CasterSet::add` | the same |
| sections drawn | the object's render records | the default variant's, highest detail (`RestModel`) |
| nodes, rows | the object's node matrices, its records' node blocks | the placement after each rest matrix, or after each posed node (`HostPlacement::nodes`); `TagPose::rows` under the placement |
| implementation | the record's light class (`records::light_class`) | 2: no lightmap placement under an active lightmap |
| lighting | the record's copy after the sample (`0x0003dfe0`, `0x000d4080`) | a level light (`level_lighting`, `object_lighting::light::level_words`) or none |
| input defaults | `[0x004686d4] + 4`, `[0x00468710]` in memory | the same reads over `default.xbe` (`object_lighting::defaults_from_image`) |

A definition that does not load is a named gap (`HostObjects::gaps`); the
others draw. A definition with no render model (a sound scenery, an item
collection's empty entry) draws nothing, as in the game, and is no gap
(`HostObjects::drawless`).

## Placement

`HostObjects::place` pushes each placement into the open view as the
game's frame step pushes its objects (`frame.rs`). Each gets an instance
with its nodes, sphere, lighting and the inputs' defaults. Then each
layer-3 part of its drawn sections (`ModelCoverage::view_sections`) is
pushed with the section's rows.

At rest every row is the placement's: a node's matrix is the placement
after its rest matrix, and its rows are that under its inverse bind
(`0x001376c0`). A posed placement (`HostPlacement::nodes`) takes its nodes
in place of the rest matrices (`RestModel::posed`). Those are one
model-space matrix per node, what an animation composes
(`scenario_edit::native_view::posed_nodes`). A node's rows are then the
placement after the posed node after its inverse bind, as the game's are
after its animation, and its casters take the same nodes.

A pose that is not one matrix per node draws at rest, named. A part with
no layer-3 program is left out and named
(`Placed::left_out`). So are the sorted layer's parts, unless the stage
draws them ([the sorted layer](#the-sorted-layer)). Each entry has the full
text for a log and what it is of (`Lacks`: a layer of a material, a material, a
piece), for a host that says it in its own words.

The game samples the lightmap under each object to light it; that sample
runs on guest memory. A host gives a light (`HostPlacement::light`, a
`HostLight`: the level-light seam's `ObjectLight` and how the shadow falls),
which lands where the light build leaves its fields, or none: the object then
draws with the game's default lighting, the inputs' defaults, as an object
with no lighting record does.

An object's change colours live in its lighting record too: colour slots 0
to 3 at `+0x64`, their count at `+0x74`, packed as `0x0003dd10` packs the
body's (`HostPlacement::colours`, `lighting_record`). With none the shaders
read the default colour (white). `HostObjects::change_colours` gives a
definition's: each channel of its change colours block (`obje +0xac`)
from the initial permutation of its default variant, else the first,
halfway between its bounds. A channel with no permutation is white.

The game packs a new object's colours whatever its definition's flags
(`0x0003ddd0` calls `colours_at`). Only the update (`0x0003dd10`) tests
`obje +0x1c` bit 0. Chief's biped has the bit clear, and two channels:
olive armour and a darker green. The game picks a permutation by weight
and a point between the bounds at random; the host's pick is the same
every time.

`HostObjects::load_to_dress` keeps each definition's render geometry after
the load, and `HostObjects::dress` makes a `Dress` from it with the
permutations the caller picks: the parts drawn and the model that casts the
shadow. `HostObjects::wear` puts one on and `HostObjects::undress` puts back
the look it was read in, neither of which makes anything, so a host that goes
between looks keeps them (Studio's object pictures keep eight a definition). A
definition's shadow is cached by its placement's key, so each look has a key of
its own.

A definition of that load can also be a model (`hlmt`, in its first variant)
or a render model (`mode`, each region in its first permutation) that no
object need have. It has no object's exports or change colours, and shadows as
a piece of scenery does (`ShadowTags::ALONE`).

### Functions at rest

A shader's animated property with an input reads the object's function
value of that name, which the game's lighting callback (`0x000be8b0`)
answers from `bab40`. A host's record carries those values
(`Lighting::functions`) for each name the definition's shaders read
(`shader_function_names`). `HostObjects::functions_of` gives what each name
has for an object that stands: new, whole, with nobody in it, held by nobody
and asked for nothing (`AtRest::value`, `host/at_rest.rs`).

| The name | Its value |
|---|---|
| 0, the range input of a property that has none | 1: `bab40` takes it to `0x000bac8e`, which gives the 1.0 at `[0x0045dbc0]`, and the draw asks for it (`0x0001b272`). A ranged curve with no range input is at its far end. An object given no light, no colours and no other value has no record, so it does not get this |
| one a level of the object's type answers (`Stands::import`) | what that level's handler computes over a new body: a vehicle's speeds and its seats are 0, a unit's `body_vitality` is 1 when its model gives it health, a weapon's counter shows its full magazine, `compass` is 0.5 |
| `variant` | the place of the model's default variant among its variants, the last at 1 (`variant_value`) |
| one the definition exports (`obje +0x64`) | its curve over its input, scaled and gated by the names it says, as `ba8c0` works it out. A periodic one runs by the material clock |
| one nobody has | 0 |
| an emblem's | what the base level's emblem callout (`bc970`) answers for a new profile's emblem, when the host gives a `HostEmblem` read from the executable (`HostObjects::set_emblem`) |
| one only a running game has: the time of day, `flashlights_allowed`, how far a projectile has gone, a weapon's `power`, an export by another game's own formula | not given |

So a parked Warthog's dashboard draws dark, and the Banshee's
`change_to_heretic` picks its paint. A name that is not given has its draws
refused by name. The scenario type the emblem callout tests is read from the
scenario tag (`+0x10`). The World viewport gives no emblem.

## Draw

`HostObjects::stage` places the objects, then plans and draws them with the
game's own planner, the one `display.rs` and `model_view.rs` call:

```text
 place --> push_object_plan --> object_plan --> plan::opaque --> held_objects --> issue
                                                                                   |
                                               ObjectsPass (OpaqueBase) <---------+
```

The frame's scene hands back the instances' plan (`object_plan`), the
planner builds the parts' pipelines against the host's target (`opaque`
takes the target as a closure, so the game's `pipeline_target` and a host's
device both feed it), and the result is an `ObjectsPass` stage, the one the
game's frame draws after the world. `ObjectsDraw` carries the stage, whether
pipelines are still compiling (`warming`: the host draws again next frame)
and what placement left out. A pipeline is visible from the frame after it
compiles, on the frame clock `LevelFrame::build` ticks once a sealed frame
as the game's Swap does
([the sky with no guest](native-objects-sky-host.md)).

## The sorted layer

Studio's World view (`viewport::level`) and Pose page (`app::pose_stage`)
use `HostObjects::stage_sorted`. Each placement takes the following passes.

| Layer | When | What | Ops |
|---|---|---|---|
| 1 | before layer 3 | the depth and the texture accumulation target | `ObjectsDraw.before` (Opaque) |
| 3 | | the opaque parts | `ObjectsDraw.stage` (Opaque) |
| 5 | over layer 3 | the precomputed light, of a model with no PRT block | `ObjectsDraw.over` (Opaque) |
| 8 | after 5 | the environment map | the same |
| 20 | after 8 | no shader of the disc has a pass here | the same |
| 7 | after 20 | the self-illumination: what a material shines with by itself | the same |
| 2 | after the lights | parts whose shader has a layer-2 pass, one with no layer 3 too (Chief's emblem, `mc_emblem`) | `ObjectsDraw.after` (AfterLights) |
| 15 | last | the sorted parts (glass, a shield's sheen), as the sorted list (`0x00040f60`) and the sky's walk (`sky::plan`) draw them; over the sky and the screen fog | `ObjectsDraw.sorted` (Transparents) |

Layer 1 writes the scene's depth and fills the texture accumulation target
(`Game(1)`). Layer 3's passes test that depth `Equal`, write none, and read
the target. A frame with no layer 1 draws none of layer 3.

The stage clears `Game(1)` to zero first, as the game's frame does before
layer 1 (`native_layers_glue::frame`). Layer 3 samples it even where
layer 1 drew nothing, and the renderer's targets outlive a frame. Without
the clear, layer 1 draws over what the last frame left there.

The layers over layer 3 are `host::OVER`, the game's own between its layer 3
and its lights. Two of the game's are left to it. Layer 5 of a model with a
PRT block reads the object's light transfer, which the game makes for each
object, so those parts are named in `left_out`. Layer 17 marks what the game's
bloom reads, and a host's look has none.

The game's frame issues these layers from `frame.rs`'s candidates
(`plan.rs`, `layered`). The stage issues the same ops
(`level_objects::layers::object_layer_ops`): for layer 1 the accumulation
target bound over the scene's depth, the layer's pass, then the scene's
colour bound again; for every other the pass alone.

```text
 place_parts --> layer-3 parts with a layer-1 pass (Items.first)
      |            --> plan_items (1, implementation 2, texaccum)
      |            --> ObjectsDraw.before: Clear { Game(1) },
      |                Bind { Game(1), SceneDepth }, LayerViewPass,
      |                Bind { SceneColour, SceneDepth }                  (Opaque)
      +--> (opaque) stage_from --> ObjectsDraw.stage                      (Opaque)
      +--> parts with a pass in 5, 8, 20 or 7 (Items.over)
      |            --> plan_layer, issue --> ObjectsDraw.over: LayerViewPass (Opaque)
      +--> parts with a layer-2 pass (Items.overlay, ModelCoverage::part_shaders)
      |            --> plan_items (2) --> ObjectsDraw.after: LayerViewPass (AfterLights)
      +--> sorted parts (Items.sorted), farthest placement first
             --> plan_items (15): push_layer + push_layer_item per part and pass
             --> plan_layer_item (opaque_states, the pass's own over them)
             --> ObjectsPass (ViewSlot::Late) --> ObjectsDraw.sorted (Transparents)
```

A scene layer hands the frame its ops in order through
`SceneLayer::build_ops` (level-frame). Placements sort back to front by
their distance from the eye. A placement's parts keep their order
(section, then part).

The item layers are given the time, the defaults and the way the camera looks
(vector input 0, `0x00485624`, which the reflections of layer 8 read), and
`c[21..25]` as zeros: what the device holds where no structure has uploaded a
parameter block (`host::item_inputs`, `host::item_constants`). A level whose
structure has one draws its objects with zeros here too, where the game has
that block's rows. A pass that reads any other value of the running game is
refused.

A part pass the planner refuses is named in `left_out`. A pipeline still
compiling in layer 1 holds the object's layer 3 too. One in a layer over
layer 3 holds its own draw, one in layer 2 that layer's draws, and one in
layer 15 the sorted run (`warming`). An object layer 3 holds draws nothing in
the layers over it (`ObjectsDraw::held`). Each item
carries its object's lighting record, as its layer-3 parts' instance does.

`Placed::sections` names each drawn section's parts by layer (3, 1, 2, 15, the
ones over layer 3 it has, neither), which shows where a part such as an emblem lies. A part in
neither is named with its material, shader, template, part kind and the
layers its material has passes in, or why its material did not load
(`ModelCoverage::unlayered`).

With no guest there is no material bank: layer 1's entry holds `c[18]` at
zero on the device and in the bank, with no upload pending. Layer 1
refuses an item whose entry has an upload pending
(`MaterialConstant18::apply`). Each layer takes the row the one before it
leaves, layer 3's parts included, as the game's plan carries it.

### What moves with time

An animated property with no input follows the clock (`0x0001b27b`): its `x`
is the time over its period, `property +8`. The stage samples it at the `time`
it is given. Tartarus's gravity hammer is one: its glow swings between two
blues in layer 7, over 8 seconds.

`HostObjects::swing` gives the longest such period among the materials of a
definition, or none when nothing in them follows the clock. A property of an
object's function is not in it: at rest it holds still, or is refused by name.

Both views use `ObjectsDraw::into_ops` to preserve the target switches
and the order within each slot. The World view supplies a level light
from the BSP floor under each placement or the sky sun when available
([World lighting](../../../apps/studio/frame-world.md)).

## The light over a floor

`HostObjects::light_over` gives an object the light the game's build
(`0x000d4080`) makes of the floor under it (`object_light.rs`):

```text
 scnr +0x338, else matg +0x180 --> gldf --> the last variable of the kind
 page texel, base texel, lighting vector -----------+--> HostLight
```

The point sampled is the middle of the bounding sphere its tag gives
(`obje +0x8`, from the root node; body `+0x30`): `HostObjects::light_point`.
A floor with no lighting vector is lit from straight up.

A `gldf` is a block of `0x90`-byte variables. A variable names the kinds of
object it is for by bit `kind + 1`, and bit 0 is every kind.

| Field | Offset | Retail, all but bipeds and creatures |
|---|---|---|
| kinds | `+0` | `0x1ffc` |
| added to the texel | `+4` | 0 |
| first light: least and most, degrees off upright, share by the vector's length `l` | `+0x8`, `+0x20`, `+0x24` | 0 to 1, 0, 0.57 to 0.62 |
| second light: least and most | `+0x2c` | 0 to 1 |
| the floor's own colour: least and most | `+0x44` | 0.25 to 0.75 |
| second light: degrees turned, share by `l` | `+0x5c`, `+0x60` | 5, 0.55 to 0.50 |
| around it: least and most, share by the texel's brightness | `+0x68`, `+0x80` | 0.06 to 1, 1.0 to 0.3 |
| the shadow's strength by twice the texel's grey | `+0x88` | 0 to 0.6 |

The light around the object is also scaled by `1.4 (0.4 - 0.1 l)`. Every
retail map's globals name `globals\global_lighting_default`, so this is what
retail's objects are lit by. Its least of 0.06 keeps an object in the shade
from going black.

A map that names none has the built-in rule (`0x000d41cf`), and a converted
Halo 1 level Halo 1's (`light::halo1`). The arithmetic is the game's, not its
registers' last bit. Not built: the five-ray average some objects ask for
(`obje` flags) and the ray's length.

## Shadows

The placed objects cast through the game's own shadow list and its sun
cascades:

```text
 HostObjects::casters --> nearby_casters::host_casters --> add_nearby_casters
 (a root per placement)    (eligibility, ranking, threshold)        |
                                                                    v
 sun_casters::set_models <-- offer_casters        Stage::set_casters (world)
                                                                    |
                                    GameWorldDraw.casters --> sun_world::caster_meshes
```

Each placement is a root as the list reads a live object
(`nearby_casters::HostRoot`): its sphere and its nodes (at rest or posed), its tags'
type, shadow policy (`obje +0x18`) and last LOD distance (`ShadowTags`),
and its light's sample (`shadow_sample`). The list's own code admits,
ranks across frames and thresholds them (`host_casters`, the code
`extract` runs on the pool's objects), so a scenery object whose policy
allows bipeds and vehicles only casts nothing, as in the game. The caster
models are offered for the scene's map epoch (`offer_casters`), and the
world's sun frame skins the scene's casters into the cascades under
Dynamic (`GameWorldDraw::casters`). The objects receive the cascades
through their own programs (`LitObjects::set_sun_live`).

In the other lightings the frame graph draws the game's object shadows onto
the ground the map offers (`sun_casters::set_world`). A host with a level
gives its BSPs with `HostObjects::stand_on` (`ShadowGround`), and
`offer_casters` offers them beside the models. A picture of one object gives
`ShadowGround::flat`, a square at its foot. The offer is the process's one slot,
so `offer_casters` sets the ground of its own frame each time, and takes away
the last one's when it has none.

| Input | Game | Host |
|---|---|---|
| roots | the pool's objects in the view's reach | the placements in the view's reach |
| policy, type | the definition in memory, the object header | the same words of the tags |
| detail | the camera's distance, scaled; the model's LOD distances | the camera's distance; the same LOD distances from the tags |
| sample | the object's lighting copy, `+0x10 + 0xc` and `+0x1c` | the placement's light and its shadow (`HostLight::cast`); with none, the light build's own (down, strength 1) |
| depth row, pixel scale | the view globals | the camera's forward row and its vertical pixels per projection unit |
