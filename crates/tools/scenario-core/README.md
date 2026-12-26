# scenario-core

A Halo 2 scenario as data: typed `scnr` placement blocks, undoable edits written as patched `.map` files, and the structure, markers and art a picture of the map is made from.

## Where it sits

`tools` domain. Depends on `map`, `tags`, `assets`, `content`, `level-geo` and `xiso`; no session, no recipes and no renderer. `scenario-edit` adds those and re-exports this crate. `h1-convert`, `content-kit`, `hud-kit`, `hud-edit`, `forge-nav`, `firefight-kit`, `structure-import`, `geometry-edit` and `studio-director` take it under the name `scenario-edit`, so an edit to `native-render` leaves them built.

## Layout

- `src/layout.rs`: the shared `map::scenario_layout` placement schema.
- `src/scenario.rs`, `src/edit.rs`: typed get/set, the minimal patches and undo.
- `src/save.rs`: writing the patched `.map` through `map::writer::MapEditor`.
- `src/geometry.rs`, `src/scene.rs`: the structure, markers, camera, picking and art.
- `src/encounters.rs`, `src/volumes.rs`, `src/spawn_zones.rs`: the editor's own blocks.
- `src/collision_view.rs`, `src/object_collision.rs`, `src/nav_view.rs`: collision and pathfinding.
- `src/fixture.rs`: the invented caches the tests read.

## Tests

`cargo nextest run -p scenario-core`. Tests that need a session or the renderer are in `scenario-edit`.
