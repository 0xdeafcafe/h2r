# h1-sim

Halo 1 vehicle and biped physics as a native sim system ([h1-physics.md](../../../docs/games/h1/physics.md)).

## Layout

- `src/lookup.rs`: the `h1mv` lookup a definition's mark (`obje +0xa4`) leads to.
- `src/state.rs`: the per-object state and its saved layout.
- `src/store.rs`: `H1Store`, the world's `H1` section.
- `src/world.rs`: the `World` trait the step asks the structure through, and an analytic plane.
- `src/features.rs`, `src/structure.rs`: Halo 1's collision features and tests, and the game's `World` over `sim-collision`.
- `src/physics/`: the staged physics path of `0x84d40` ported by hand: the frame (`0x81900`), the mass point forces (`0x83970`), the ground probe (`0x82380`).
- `src/vehicle/`: the vehicle step (`0x39450`: its head, tail and ramps, the turret, the wheeled control `wheeled.rs` `0x391c0`, the hover control `hover.rs` `0x37ff0`, the tail `tail.rs`, the thrusters `thrusters.rs` `0x36d20`, the function export `export.rs` `0x35a70`; the other type controls are named gaps until their slices).
- `src/biped/`: the biped step (`0x4c980`: orientation `0x478d0`, facing `0x48090`, jump `0x4b170`; the move and ground fit are named gaps until slices 14 and 15).
- `src/reconcile.rs`: the hand-off between the Halo 1 pose and the host's rigid body.
- `src/seam.rs`: the registered `MovementStep` and `H1` store, and a vehicle's tick through the host.
- `src/functions.rs`: Halo 1's object function evaluator (`0x0008bd50`) and its tables, behind `sim_objects::functions::native` ([object-functions-native.md](../../../docs/engine/sim-objects/object-functions-native.md)).
- `tests/h1_wave_tables_disc.rs`: the disc-only check of those tables against Halo 2's.
- `tests/h1_wave_tables_disc.rs`: the disc-only check of its wave and map tables against Halo 2's.
- `tests/h1_oracle.rs`, `tests/h1_oracle_control.rs`, `tests/h1_oracle_kernels.rs`, `tests/h1_oracle_entry.rs`, `tests/h1_oracle_vehicle.rs`, `tests/h1_oracle_vehicle_hover.rs`, `tests/h1_oracle_biped.rs`, `tests/h1_census.rs`, `tests/oracle/`: the disc-only oracle and census. They run Halo 1's routines on the IR interpreter and print reference trajectories. Nothing from them ships.

## Tests

`cargo xtask test -p h1-sim`. The oracle is ignored and needs the disc: `H1_ISO=disc/halo1.iso cargo xtask test -p h1-sim --disc h1_oracle`. Without the disc it passes with a notice.
