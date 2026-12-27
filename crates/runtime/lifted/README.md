# lifted

The lifted original: the image's own code, lifted and run on the IR
interpreter. Differential tests use it as the reference for Rust ports.

## Where it sits

Domain `runtime`; it depends on `analyze`, `ir`, `lift`, `runtime` and
`xbe`. The differential tests in `engine` and `sim-bridge` use it.

## Layout

- `src/image.rs`: `Image` loads the user's XBE once per test binary (pinned
  by hash, skipped without it).
- `src/code.rs`: `Original`, `Code`, `Assembled`: lift a function and step it.
- `src/cpu.rs`: the interpreter's CPU state.
- `src/map_load.rs`: `Loader` puts a map file through retail's own loader.

## Tests

`cargo nextest run -p lifted`. Tests that need the retail binary read
`H2_XBE` (your `default.xbe`) and skip without it.

## Docs

- [docs/runtime/lifted/shadow-exec.md](../../../docs/runtime/lifted/shadow-exec.md)
