# scenario-edit

A Sapien-style scenario placement editor for Halo 2 cache files: typed `scnr` placement blocks, undoable edits written as patched `.map` files, a UI-free session and an offscreen wgpu viewport.

## Where it sits

`tools` domain. Depends on `scenario-core`, which holds the scenario, its geometry and its art and is re-exported here, on `rules` and `forge-doc` for the names a list of events uses, and with `native-preview` on `native-render` and `level-light`. Used by `studio`, `cli`, `boot`, `forge-build`, `forge-doc` and `starter-map`.

## Layout

- `src/session/`, `src/session.rs`: the UI-free editor session.
- `src/script.rs`, `src/recipe/`: JSON edit scripts and test-map recipes.
- `src/event_names.rs`: what a list of events may name on the open level.
- `src/render.rs`, `src/native_view.rs`: the offscreen viewport.

## Tests

`cargo nextest run -p scenario-edit`. Six tests are `#[ignore]`d and need the disc (`H2_DISC`).

## Docs

- [editor/scenario-editor.md](../../../docs/tools/scenario-edit/scenario-editor.md)
- [editor/editor.md](../../../docs/apps/studio/editor.md)
- [game/test-maps.md](../../../docs/tools/scenario-edit/test-maps.md)
