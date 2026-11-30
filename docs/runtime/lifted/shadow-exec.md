# Differential tests for native ports

Code: `crates/runtime/lifted/src/image.rs`, `code.rs` and `cpu.rs`.
Tests: `crates/rewrites/engine/tests/` and `crates/rewrites/sim-bridge/src/lifted_diff.rs`.

A differential test runs a Rust port and the original guest code from the
same fixture. The original runs on the IR interpreter. Tests compare
transfers, registers and relevant memory at callouts and returns.

A test
can lift the original directly from the XBE even when the game's build
prunes it. See [lift pruning](../../recompiler/emit/lift-pruning.md#differential-tests).

| Module | What it provides |
|---|---|
| `image` | Loads, verifies and analyses the retail XBE once per test binary. The tests use `H2_XBE` or `disc/default.xbe` and skip without an image. `Rng` supplies seeded fixtures. |
| `code` | `Original` lifts functions on demand. `Assembled` lowers x86 for synthetic tests. `step`, `segment` and `run_until` drive the interpreter. |
| `cpu` | Converts between the runtime and interpreter register files and reports register differences. |
