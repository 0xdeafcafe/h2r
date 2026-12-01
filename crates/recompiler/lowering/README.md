# lowering

The lowering decisions the code generators share, written once as recipes each one translates: whether a guest load or store is made in place and what it then counts and marks (`fastmem`), which calls and jumps go direct and when one may enter its callee and go on after it (`direct`), when an SSE operation's common case is done in host floats instead of the helper (`sse`), and the runtime structures' layout those recipes read. A recipe is straight-line host steps on integers and floats (`steps`); `model` evaluates one over a byte memory, the reference the backends are tested against.

## Where it sits

`recompiler` domain. No dependencies without its default `ir` feature, so `runtime`, `emit` and `wasmgen-abi` use it with `default-features = false`. Used by `clif` and `wasmgen`, which translate the recipes, and by `runtime`, which asserts its structures equal to the layout.

## Tests

`cargo xtask test -p lowering`. The cross-tier test is `crates/recompiler/clif/tests/tiers.rs`.

## Docs

- [lowering.md](../../../docs/recompiler/lowering/lowering.md)
