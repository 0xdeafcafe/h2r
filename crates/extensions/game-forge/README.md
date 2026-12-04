# game-forge

The Forge's side of our additions to the game: the monitor's controls, glue, HUD and readout, the Forge map and its screens, the placement and spawn-weight hooks and the monitor's model. It sits above `game-core` and `game-rules` and below the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` core path resolves through a private glob at the root), on `game-rules` (the same, for `crate::rules`, `crate::firefight` and `crate::actor_net`) and on the platform and rewrite crates below them. It does not depend on `game`. Used by `game` and `game-theater`.

## Layout

- The monitor: `src/forge_controls.rs`, `forge_glue.rs` (and `forge_glue/`), `forge_hud.rs`, `forge_readout.rs`, `monitor_model.rs`.
- The map and its screens: `src/forge_map.rs`, `forge_screens.rs` (and `forge_screens/`).
- Hooks on the sim: `src/forge_place_at_start.rs`, `forge_record.rs`, `forge_spare_clips.rs`, `forge_spawn_weight.rs`.
- Tests: `src/forge_hud_tests.rs`, `forge_readout_tests.rs`.

## Features

- `desktop-runtime`, `gpu`: the same features of `game-core` and `game-rules`; `gpu` also turns on the native renderer and wgpu for the monitor's model.

## Tests

`cargo xtask test -p game-forge`. The tests use `game-core`'s `testing` feature.

## Docs

- [forge-map-variants.md](../../../docs/extensions/forge/forge-map-variants.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
