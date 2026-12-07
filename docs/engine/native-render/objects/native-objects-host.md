# Placed objects with no guest

Status: Partial. Loading is built; placement, the draw and shadows are not.
Code: `crates/extensions/game-render/src/native_objects_glue/host.rs` (`HostObjects`, `RestModel`), `crates/extensions/game-render/src/native_objects_glue.rs` (`load_definition`, `CasterSet`). Tests: none yet.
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

A definition that does not load is a named gap (`HostObjects::gaps`); the
others draw.
