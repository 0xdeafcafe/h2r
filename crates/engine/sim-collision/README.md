# sim-collision

The collision world decodes BSPs, MOPP programs and portal graphs for segment, point, box, ray and object queries.

## Where it sits

The kernels read through `GuestRead` and return plain results. They depend on `sim-core` for arithmetic and `mopp` for opcode helpers and the box query oracle. [sim-collision-bridge](../sim-collision-bridge/README.md) adapts them to the runtime.

## Layout

- `src/bsp/` holds the decoded BSP and its tree walks; `src/bsp/wide.rs` writes and reads it as a `wgeo` collision block.
- `src/mopp/` decodes the programs into flat trees and runs box and ray queries.
- `src/queries/` contains object model rays, placement transforms and ordered visit batches.
- `src/clusters/` holds the portal graph, sphere cluster flood, object visit and leaf table.
- `src/mem.rs` defines the read boundary and `src/layout.rs` names addresses and record fields.
- `src/world.rs` owns decoded BSPs, invalidation, memory accounting, counters and the `EPOCH` and `WORLD` statics.
- `src/store.rs` provides shared backing for immutable decoded columns.

## Features

The `synth` feature exposes synthetic BSPs and random MOPP programs from `src/synth.rs` to other crates' tests.

## Tests

`cargo xtask test -p sim-collision` runs the kernel tests without a disc.

## Docs

- [Collision design](../../../docs/engine/sim-collision/sim-rewrite-collision.md)
- [Collision contract](../../../docs/engine/sim-collision/collision-queries.md)
