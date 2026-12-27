# level-picture

One frame of an open level, drawn by the renderer with no game: the level's stages, how it looks and what the picture lacks.

## Where it sits

`tools`. Uses `scenario-edit`, `level-frame` and `native-render`. Used by `level-view`, by `studio`'s viewport, and by the browser editor: it has no socket, no process and no game crate, and builds for wasm32.

## Layout

- `src/lib.rs`: `LevelPicture::draw`, from a `Level` and a `LevelLook` to a `HostedFrame`.
- `src/look.rs`: `LevelLook`, the eleven values of a look, which are also `level.look`'s params.
- `src/layers.rs`: the stages of the worlds, the objects and the collision.
- `src/air.rs`, `src/mist.wgsl`: a map's own fog, and mist as Retail has it.
- `src/mist.rs`: a map's mists as the renderer's volumes, under Evolve.

The sky model and the lit objects are in `level-objects`, which does not build for wasm32. A caller that has it adds them as `Level::scene` layers.

## Tests

`cargo xtask test -p level-picture`. The frame itself is drawn in `level-view`'s and `studio`'s tests.

## Docs

- [level-view.md](../../../docs/apps/studio/level-view.md)
- [viewport-desk.md](../../../docs/apps/studio-web/viewport-desk.md)
