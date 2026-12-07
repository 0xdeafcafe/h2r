# game-render

The render side of our additions to the game: the glue that hands the guest's frame to the native renderer (`render_glue`, `scene_glue`, the `native_*_glue` modules), the HUD and overlay draws, the loading screen, relighting, the live instances' draws, the VR grip and tuning packages, the sky clouds package, the flare store, the cinematic screen pass and reflection tint seam (`cinematic_pass`) and the debug views. It sits above `game-core` and below `h1-runtime` and the `game` façade, which re-exports it (docs/dev/crate-structure.md).

## Where it sits

`extensions`. Depends on `game-core` (every `crate::x` path of core's resolves through a private glob at the root) and on the platform and rewrite crates below it: `render-bridge`, `native-render`, `frame-scene`, `scene-extract`, `gfx`, `shaders`, and on `agent` and `agent-proto-render` for the `render.*` methods. It does not depend on `game` or another leaf. Used by `h1-runtime` (its cinematic effect fills `cinematic_pass`) and `game`.

## Layout

- `src/render_glue.rs`, `src/scene_glue.rs`: the render thread and the frame's scene.
- `src/native_*`: one module per native draw (world, objects, particles, decals, fog, water, shadows, lights, post, HUD, first person).
- `src/render_*`: census, effects, flares, lights, objects, particles, picks, probes, scratch and targets.
- The `render.*` and `profile.gpu` handlers: `src/render_agent.rs` and `src/render_agent/` (capture, clip, parity, private camera), `render_gpu_profile.rs`, `agent_spawn_view.rs`, `agent_flycam.rs`, `render_core_methods.rs`; tests in `tests/render_agent.rs`.
- `src/*_package.rs`: the VR grip, VR tuning and sky clouds packages, read from `content/`.

## Features

- `desktop-runtime`, `gpu`, `movie-player`, `rules`: the same features of `game-core`; `gpu` (the default) also turns on wgpu, the native renderer, the shaders and the HUD editor's draw.

## Tests

`cargo xtask test -p game-render`. The tests use `game-core`'s `testing` feature.

## Docs

- [crate-structure.md](../../../docs/dev/crate-structure.md)
- [native-renderer.md](../../../docs/engine/native-render/native-renderer.md)
