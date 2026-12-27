# Differential tests for native ports

Code: `crates/runtime/lifted/src/image.rs`, `code.rs`, `cpu.rs`, `memory.rs` and `map_load.rs`.
Tests: `crates/engine/engine/tests/` and `crates/engine/sim-bridge/src/lifted_diff.rs`.

A differential test runs a Rust port and the original guest code from the
same fixture. The original runs on the IR interpreter. Tests compare
transfers, registers and relevant memory at callouts and returns.

For a fixture with a contiguous scratch area above the XBE, use
`Image::fixture_ram(start..end)`. It checks the scratch boundary against
the image extent and copies RAM through `end`. Map the same range in
the native guest so both paths fault at the same boundary.

Boot’s `callback_abi::image`, the screen bridge’s `harness::image` and the simulation bridge’s
`lifted_diff::original_image` share raw instruction discovery across test
processes through the [boot cache](../boot.md). Each test runs the original
instructions against its own copy of memory. Render-specific entry points
from the emission plan stay out of the oracle.

A test can lift the original directly from the XBE even when the game's build
prunes it. See [lift pruning](../../recompiler/emit/lift-pruning.md#differential-tests).

| Module | What it provides |
|---|---|
| `image` | Loads, verifies and analyses the retail XBE once per test binary. The tests use `H2_XBE` or `disc/default.xbe` and skip without an image. `Rng` supplies seeded fixtures. |
| `code` | `Original` lifts functions on demand. `Assembled` lowers x86 for synthetic tests. `step`, `segment` and `run_until` drive the interpreter. `segment_with_tails` also stops at jumps to callees selected by the fixture. |
| `cpu` | Converts between the runtime and interpreter register files and reports register differences. |
| `memory` | Captures guest regions at call boundaries and compares them with the original writes. |
| `map_load` | Puts a map file through retail's own header check, build check, sum, tag loader, BSP loader and tag lookup, in the console's tag arena, and says which refuses it. No port is compared: it is the check of a map written for the original ([xbox-export.md](../../apps/studio/xbox-export.md#tried-on-the-originals-loader)). |
