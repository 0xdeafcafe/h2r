# native-render

The native GPU renderer: the static world and the objects, lights, shadows and effects that follow, drawn from a `FrameScene` with wgpu instead of through the lifted Direct3D calls.

## Where it sits

In the `engine` domain. `frame-scene` owns the shared draw records and transparent ordering. The remaining guest hooks use `scene-extract` with default features off. This keeps the simulation's frame step out of standalone renderer builds. `render-bridge` enables it for the game.

## Layout

- `src/lib.rs`: the stages and their re-exports.
- `src/world.rs`, `src/load.rs`, `src/cull.rs`, `src/camera.rs`: the static world, loaded once and culled.
- `src/model*.rs`, `src/object_*.rs`: object models and their programs.
- `src/*_gpu.rs`, `src/*.wgsl`: the wgpu passes and shaders (fog, decals, particles, shadows, water, UI).
- `src/light*.rs`, `src/look.rs`: lighting.

## Features

- `gpu` (default): the map loader and the wgpu passes. Without it only the pure parts (world, camera, cull, skip) build.
- `simulation-readers` enables the live game's tag, lighting and HUD input readers through `scene-extract`. The bridge selects it. A renderer drawing from owned data can leave it off.
- `differential` enables `simulation-readers` and `scene-extract/frame-step` for comparisons of object lighting, offscreen casters and model rows against the lifted original.

## Tests

`cargo nextest run -p native-render`. The GPU tests (`tests/*_gpu.rs`) need a wgpu adapter. With `differential`, `tests/model_rows_differential.rs` and `tests/object_lighting_differential.rs` read the retail executable from `H2_XBE` and take `H2_DIFF_SEEDS`.

## Docs

- [graphics/native-renderer.md](../../../docs/engine/native-render/native-renderer.md)
- [graphics/framescene.md](../../../docs/engine/frame-scene/frame-scene.md)
- [graphics/native-lights.md](../../../docs/engine/native-render/lighting/native-lights.md)
- [graphics/native-decorators.md](../../../docs/engine/native-render/objects/native-decorators.md)
