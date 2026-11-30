# sim-bridge

The guest side of the native simulation: adapters from hook entries to the sim crates, the installs under `impl.sim.native` and the tick driver.

## Where it sits

`rewrites` domain. Depends on `hooks`, `runtime`, `engine` and `sim-world`. Used by `game`, `agent` and `boot`. Differential tests use `lifted`.

## Layout

- `src/lib.rs`: the install entry point.
- `src/sim_native.rs`, `src/sim_objects.rs`, `src/sim_seats.rs`, `src/sim_physics.rs`, `src/sim_sound.rs`: the installs per subsystem.
- `src/sim_frame.rs`: the tick driver.
- `src/sim_ext.rs`: the `SimExt` records moved with checkpoint save, revert and full restore, (the records are the world's `kind::EXT` section).
- `src/sim_status_poll.rs`: a smaller port.

## Tests

`cargo nextest run -p sim-bridge`.

## Docs

- [engine/sim-rewrite.md](../../../docs/rewrites/sim-rewrite.md)
- [engine/sim-rewrite-objects.md](../../../docs/rewrites/sim-objects/sim-rewrite-objects.md)
- [engine/sim-rewrite-collision.md](../../../docs/rewrites/sim-collision/sim-rewrite-collision.md)
- [engine/object-update.md](../../../docs/rewrites/sim-objects/object-update.md)
