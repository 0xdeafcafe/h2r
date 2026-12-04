# sim-h1

Halo 1 vehicle and biped physics as a native sim system ([h1-physics.md](../../../docs/rewrites/h1-physics.md)). Today the crate holds only the oracle rig.

## Layout

- `tests/h1_oracle.rs`, `tests/oracle/`: the disc-only oracle. It runs Halo 1's routines on the IR interpreter and prints reference trajectories. Nothing from it ships.

## Tests

`cargo xtask test -p sim-h1`. The oracle is ignored and needs the disc: `H1_ISO=disc/halo1.iso cargo xtask test -p sim-h1 --disc h1_oracle`. Without the disc it passes with a notice.
