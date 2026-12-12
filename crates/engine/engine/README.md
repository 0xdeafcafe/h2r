# engine

Hand-written Rust replacements for Halo 2 engine functions, installed behind the runtime's override table one guest function at a time. Each type is a view over guest memory with the original layout.

## Where it sits

`engine` domain. Depends on `guest-layout`, `sim-core`, `sim-anim`, `sim-collision`, `simd`, `x87` and, with `runtime-glue`, `runtime` and `sim-collision-bridge`. Used by `render-bridge`, `sim-bridge`, `scene-extract`, `game`, `agent`, `bots`, `h1-campaign` and `boot`.

## Layout

- `src/lib.rs`: the ported functions (tag lookup, datum arrays, locale, hs, squads, screen effects, lights).
- `src/sim_native/`, `src/sim_objects/`, `src/sim_physics/`, `src/sim_anim.rs` (with `src/sim_anim/skeleton.rs`, `src/sim_anim/markers.rs`, `src/sim_anim/palette.rs` and `src/sim_anim/filter.rs`): the adapters that gather, call the sim crates and scatter. The first-person filter step on gathered state (`src/filter_step.rs`) and the director record layout (`src/camera_mode.rs`) are guest-free and build without `runtime-glue`.
- `src/render_loop/`, `src/render.rs`: the render-loop ports.
- `entry`, `abi`, `locale`, `point_shapes`, `runtime_glue`: async entries, the override adapters and hook shapes, re-exported from `guest-layout` (`crates/hooking/guest-layout/src`).

## Features

- `runtime-glue`: the adapters over the runtime's guest memory (`dep:runtime`, `dep:mopp`, `dep:sim-collision-bridge`).
- `differential`: differential tests against the lifted original (implies `runtime-glue`).

## Tests

`cargo nextest run -p engine`. The `differential` feature turns on seeded differential tests against the lifted original; they read the retail executable from `H2_XBE` (some also `H2_DISC`) and take `H2_DIFF_SEEDS` and `H2_DIFF_SCALE`.

## Docs

- [engine/README.md](../../../docs/engine/engine/README.md)
- [engine/feature-engine.md](../../../docs/hooking/hooks/feature-engine.md)
- [engine/guest-layout.md](../../../docs/hooking/guest-layout/guest-layout.md)
- [engine/sim-rewrite.md](../../../docs/engine/sim-rewrite.md)
