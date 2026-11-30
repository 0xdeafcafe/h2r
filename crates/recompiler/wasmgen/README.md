# wasmgen

The WebAssembly tier: it turns planned IR (`emit::Owner`) into one wasm module per image, so a visitor's browser lifts their own XBE and lifted code is never hosted.

## Where it sits

`recompiler` domain. Depends on `ir`, `emit` (without its `host` feature), `analyze`, `lift`, `xbe` and `wasmgen-abi`, the import contract the runtime's wasm32 port builds against. Builds for `wasm32-unknown-unknown`.

## Layout

- `src/lower.rs`: IR to wasm lowering, one handler per owner (`function`), after `clif/src/lower.rs`.
- `src/x87.rs`: x87 operations lowered to calls of the `h2x87_v1_*` imports.
- `src/lib.rs`: the module (`build`): imports, table, exports, `h2w.registry` and `h2w.strings`; `lift_xbe`, XBE bytes in, module bytes and entry table out; `validate` (wasmparser).

## Tests

`cargo xtask test -p wasmgen`. `tests/differential.rs` runs emit's differential fixtures through wasmi against `ir::interp`. `tests/image.rs` is ignored; it lifts the retail executable from `H2_XBE`, or `default.xbe` from `H2_ISO`.

## Docs

- [lifter/wasm-tier.md](../../../docs/recompiler/wasmgen/wasm-tier.md)
- [lifter/cranelift-tier.md](../../../docs/recompiler/clif/cranelift-tier.md)
