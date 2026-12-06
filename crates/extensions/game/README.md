# game

The façade over `game-core` and the leaf crates: `pub use game_core::*`, plus registration, the plan and the agent's methods, which name every feature. Its modules are the ones not in `game-core`; a new feature that no leaf crate shares goes here until it has a leaf.

## Where it sits

`extensions`. Uses most domains below it: `hooks`, `engine`, `runtime`, `kernel`, `d3d`, `dsound`, `sim-bridge`, `render-bridge`, `coop`, `bots`, `live-hle`, `agent` and others. Used by `boot`, which re-exports it.

## Layout

- `src/lib.rs`: `pub use` of `game-core` and every leaf crate (`game-vr`, `game-render`, `h1-runtime`, `game-superbounce`, `game-rules`, `game-forge`, `game-theater`), so `game::x` names any of their modules.
- `src/registration.rs` and `src/registration/`: the feature registration boot and the browser share; `src/plan.rs`: the browser's plan over it.
- `src/agent_methods.rs`, `src/agent_route.rs`: the agent's method dispatch.
- `src/guest_calls.rs`, `src/snapshot_probe.rs`, `src/mixer_meter.rs`: the modules that enumerate every leaf.
- `src/core_whole_game_tests/`, `src/medal_announcer_tests.rs`: core tests that need the leaves registered.

## Features

- `default` = `gpu`, `movie-playback`, `local-io`, `test-maps`.
- `desktop-runtime`: the desktop pieces of `recomp` and `render-bridge`.
- `gpu`: wgpu back ends and the native renderer glue (`game-render`'s `gpu`).
- `movie-playback`: Bink movie playback.
- `local-io`: host audio and voice.
- `perf`: the sampling profiler.
- `test-maps`: `maps.test.*`; the recipes come from the caller (`test_maps::Recipes`, which `boot` implements over the scenario editor and the Firefight kit).

## Tests

`cargo nextest run -p game`. Tests marked `#[ignore]` (campaign cards, the level boot, variant pages) read the disc through `H2_DISC`.

## Docs

- [settings-menu.md](../../../docs/formats/settings/settings-menu.md)
- [feature-engine.md](../../../docs/hooking/hooks/feature-engine.md)
- [crate-structure.md](../../../docs/dev/crate-structure.md)
- [test-maps.md](../../../docs/tools/scenario-edit/test-maps.md)
