# sim-collision-bridge

The guest adapters for [sim-collision](../sim-collision/README.md) gather arguments, check writable ranges and commit the completed result. A declined query leaves guest memory untouched.

## Where it sits

`sim-bridge` installs the hooks. `engine` uses the adapters with `runtime-glue`. The agent API and VR use the read-only query planner without installing hooks.

## Layout

| Path | Role |
|---|---|
| `src/bsp/` | Point to leaf, location, vector test and context, entries A to D |
| `src/mopp/` | Box and ray walks, callbacks, entries F and I |
| `src/queries/` | Instance trace, whole query, sphere pretest and wrappers, entries E and J |
| `src/clusters.rs`, `src/clusters/` | Flood, visit, lists, watches and BSP switch, entries G and H |
| `src/glue.rs`, `src/preflight.rs`, `src/replay.rs` | [Guest memory and flags](../../runtime/guest-callback/README.md), alias checks and floating-point replay |
| `src/sources.rs`, `src/source_audit.rs` | Source versions and fingerprints |

## Features

`differential` exposes the exact exits the engine compares with the lifted original.

## Tests

`cargo xtask test -p sim-collision-bridge` runs the guest adapter tests without a disc. See the [collision contract](../../../docs/engine/sim-collision/collision-queries.md#tests) for the engine differential suite.
