# gfx

The wgpu layer under the native renderer: retail texture decoding and
layout, pass state and pipelines, upload rings and the presenter. The
renderer's stages live in `native-render`; this crate is what they and the
app shell share.

## Where it sits

Domain `platform`; it depends only on `timeline`. `assets`, `viewer`,
`native-render`, `perf`, `h1-assets`, `boot`, `app` and `game` use it.

## Layout

- `src/format.rs`, `src/swizzle.rs`, `src/dxt.rs`, `src/convert.rs`,
  `src/texture.rs`: the CPU-only retail data handling.
- `src/vertex.rs`, `src/state.rs`, `src/xdk.rs`, `src/translate.rs`: pass
  state, vertex declarations and their wgpu descriptors.
- `src/pipeline.rs`, `src/compile.rs`, `src/pipeline_store.rs`,
  `src/program.rs`, `src/guest_program.rs`: pipeline keys, the background
  compiler, the persisted key list and the translated Xbox shader programs.
- `src/renderer.rs`, `src/ring.rs`, `src/external.rs`: recorded draws and
  their encoder, the upload rings, the stage interface.
- `src/presenter.rs`, `src/readback.rs`, `src/blit.rs`: presenting and
  readback.

## Features

- `gpu` (default): wgpu and the renderer. Without it only the CPU data
  handling builds.

## Tests

`cargo nextest run -p gfx`. The timing tests (`tests/staging_cost.rs`,
`tests/pass_cost.rs`) are `#[ignore]`d.

## Docs

- [docs/platform/gfx/graphics.md](../../../docs/platform/gfx/graphics.md)
- [docs/formats/shaders/shaders.md](../../../docs/formats/shaders/shaders.md)
- [docs/rewrites/native-render/post/high-resolution.md](../../../docs/rewrites/native-render/post/high-resolution.md)
