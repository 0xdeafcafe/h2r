# sim-collision

The collision world decodes BSPs, MOPP programs and portal graphs for segment, point, box, ray and object queries. The ABI layer selects exact native exits and compares the other candidate results against lifted returns; every collision entry the game's other groups call is answered by one of its hooks.

## Where it sits

`rewrites` domain. The kernels depend on `sim-core` and `mopp` (the opcode helpers, and `mopp::boxvm` as the box query's test oracle). The ABI layer (`runtime-glue`) adds `runtime`, `sim-havok` (the allocator model and structure shapes) and `guest-layout` (the named points); the hooks install it from `sim-bridge`.

## Layout

- `src/bsp/`: the decoded BSP and its tree walks, and `abi/` — entries A to D (point-to-leaf, location, vector test and context, with the crossing and straight exits and the parity predictions).
- `src/mopp/`: MOPP programs decoded into flat trees, and `abi/` — entry F (the integer box query), entry I (the float ray and its callbacks) and the standalone walks `walk_box` (`0x2ff8b0`) and `walk_ray` (`0x3009e0`).
- `src/queries/`: object model rays and placement transforms, ordered visit batches, and `abi/` — entry E (the instance trace), entry J (the whole query), the sphere pretest and the query family's wrappers (placement, point test, volume query, sphere contact, object flags and selection).
- `src/clusters/`: the portal graph, the sphere cluster flood, the object visit and the structure's leaf table, and `abi/` — entries G and H, `bsp_switch` (`0x11c1b0`) and the structure, list, thunk and post-process bodies the census holds against the group.
- `src/glue.rs`, `src/preflight.rs`, `src/sources.rs`, `src/source_audit.rs`, `src/layout.rs`: the memory traits, flag helpers, preflight aliasing checks, source versions and guest addresses the ABI bodies share (`runtime-glue`).
- `src/world.rs`: decoded BSPs, map invalidation, memory accounting, entry counters, and the `EPOCH`/`WORLD` statics.
- `src/store.rs`: shared backing for immutable decoded columns.
- `src/mem.rs`: the `GuestRead` boundary.
- `src/synth.rs`: synthetic BSPs in guest form and random MOPP programs (`synth`).

## Features

- `synth`: synthetic collision BSPs laid out in guest form and random MOPP programs, for tests here and in `engine`. No game data.
- `runtime-glue`: the ABI bodies the hooks install. The kernels build without it.
- `differential`: the exact-exit arms the engine differential tests drive.

## Tests

`cargo nextest run -p sim-collision`. No disc needed; the differential test is `engine`'s `sim_collision_differential`.

## Docs

- [engine/sim-rewrite-collision.md](../../../docs/rewrites/sim-collision/sim-rewrite-collision.md)
- [engine/collision-queries.md](../../../docs/rewrites/sim-collision/collision-queries.md)
- [engine/sim-rewrite.md](../../../docs/rewrites/sim-rewrite.md)
