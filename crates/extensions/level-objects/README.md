# level-objects

A level's placed objects and its sky model drawn by the renderer: the models read from the map, their programs, the plans and the stages that draw them. The game runs it over the guest's records, and a process with no game runs it over a document.

## Where it sits

`extensions`. Uses `native-render`, `scene-extract`, `engine`, `h1-render` and `h3-render`. Used by `game-render`, by `studio` through it, and by `level-view`. It never depends on a game crate: what the running game answers comes in as `Seams`.

## Layout

- `src/loading.rs`, `src/models.rs`, `src/casters.rs`: a definition read, uploaded and kept.
- `src/plan.rs`, `src/pass.rs`, `src/layers.rs`: the draws of a view and the stages that record them.
- `src/host.rs`: `HostSky` and `HostObjects`, for a process with no game.
- `src/sky.rs`, `src/far.rs`: the sky model's parts and the 3D sky's far models.
- `src/hologram.rs`, `src/hologram_material.rs`: Forge's holograms.
- `src/seams.rs`: `Seams`, and `Seams::ALONE` for a process with no game.

## Tests

`cargo xtask test -p level-objects`. The tests that need a disc or a running game's types are in `game-render` and `studio`.

## Docs

- [native-objects-host.md](../../../docs/engine/native-render/objects/native-objects-host.md)
- [native-objects-sky-host.md](../../../docs/engine/native-render/objects/native-objects-sky-host.md)
- [level-view.md](../../../docs/apps/studio/level-view.md)
