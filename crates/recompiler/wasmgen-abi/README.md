# wasmgen-abi

The contract between the WebAssembly modules `wasmgen` makes and the browser runtime that runs them: the memory import, every function import's name and signature, the frame (`CpuAbi`, `TransferAbi`, scratch) and context layout, the exports, and the registry and strings custom sections with their encoders and decoders.

## Where it sits

`recompiler` domain. Its one dependency is `lowering` without the IR (the fast-memory layout every tier shares), so the runtime's wasm32 build uses it as it is. Used by `wasmgen`.

## Tests

`cargo xtask test -p wasmgen-abi`.

## Docs

- [lifter/wasm-tier.md](../../../docs/recompiler/wasmgen/wasm-tier.md)
