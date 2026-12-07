# tags-material

Materials resolved from `shad` tags: a shader instance turned into the
ordered passes the engine draws, each with its texture stages, constants
and render state (`ShaderLibrary`, `Material`, `EngineInputs`).

## Where it sits

Domain `formats`; it depends on `tags` (the `shader` decoder, `bytes`,
`Error`) and `map`. Its own crate so an edit to it rebuilds only the
renderers and tools that resolve materials, not every crate that reads
tags: `native-render`, `render-bridge`, `game-render`, `hud-kit-core`,
`scenario-edit`, `h1-convert`, `h1-render`, `cmd-live`, `h2-tools` and
`studio`.

## Layout

- `src/lib.rs`: the resolve, engine inputs, animation targets and the
  Halo 1 and Halo 3 group switch (`ShaderLibrary::drawn`).
- `src/shader_tests.rs`: the shader decoder's and the resolve's tests, on
  invented bytes.

## Tests

`cargo xtask test -p tags-material`.

## Docs

- [docs/formats/tags/shader-instances.md](../../../docs/formats/tags/shader-instances.md)
