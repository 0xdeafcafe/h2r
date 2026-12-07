# Placed objects with no guest

Status: Partial. Loading, placement and the draw are built; shadows are not.
Code: `crates/extensions/game-render/src/native_objects_glue/host.rs` (`HostObjects`, `RestModel`), `crates/extensions/game-render/src/native_objects_glue.rs` (`load_definition`, `CasterSet`), `crates/extensions/game-render/src/native_objects_glue/plan.rs` (`opaque`, `held_objects`, `issue`). Tests: `native_objects_glue::host::tests`, `object_lighting::tests::the_defaults_read_from_the_executables_image`.
Switch: none.

A host with no game (Studio's Edit view) draws a scenario's placed objects
with the game's own object code. `native_objects_glue::host::HostObjects`
loads each placed definition through the map load's own step
(`load_definition`, which `load_objects` calls for every definition of the
map): the render model once per model (`preload_model`: its programs,
textures and coverage) and the definition's sun caster model
(`CasterSet::add`).

```text
 game:  load_objects  --+
                        +--> load_definition --> preload_model, CasterSet::add
 host:  HostObjects::load
```

The host keeps one thing the game's load does not: each definition's rest
model (`RestModel`), made beside its caster model from the same default
variant (`native_render::model_load::default_model`). It holds the sections
the variant picks at their highest detail, each with its rigid node, and the
pose their node rows are made from (`sky_rows::TagPose`: each node's rest
matrix the inverse of its inverse bind, the drawn level's blend rows), which
the game reads from the object's records instead.

| Input | Game | Host |
|---|---|---|
| definitions | the scenario's palettes, then every object tag | the placed definitions |
| render model, programs, textures | `preload_model` | the same |
| caster model | `CasterSet::add` | the same |
| sections drawn | the object's render records | the default variant's, highest detail (`RestModel`) |
| nodes, rows | the object's node matrices, its records' node blocks | the placement after each rest matrix; `TagPose::rows` under the placement |
| implementation | the record's light class (`records::light_class`) | 2: no lightmap placement under an active lightmap |
| lighting | the record's copy after the sample (`0x0003dfe0`, `0x000d4080`) | a level light (`level_lighting`, `object_lighting::light::level_words`) or none |
| input defaults | `[0x004686d4] + 4`, `[0x00468710]` in memory | the same reads over `default.xbe` (`object_lighting::defaults_from_image`) |

A definition that does not load is a named gap (`HostObjects::gaps`); the
others draw.

## Placement

`HostObjects::place` pushes each placement into the open view as the
game's frame step pushes its objects (`frame.rs`): an instance with its
nodes, sphere, lighting and the inputs' defaults, then each layer-3 part of
its drawn sections (`ModelCoverage::view_sections`) with the section's
rows. At rest every row is the placement's: a node's matrix is the
placement after its rest matrix, and its rows are that under its inverse
bind (`0x001376c0`). A part with no layer-3 program and the sorted layer's
parts are left out and named (`Placed::left_out`).

The game samples the lightmap under each object to light it; that sample
runs on guest memory. A host gives a level's light (`HostPlacement::light`,
the level-light seam's `ObjectLight`), which lands where the light build
leaves its fields, or none: the object then draws with the game's default
lighting, the inputs' defaults, as an object with no lighting record does.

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
and what placement left out.

