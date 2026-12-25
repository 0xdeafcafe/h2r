# Game simulation

`schedule::TICK` defines the order of work for one tick and which phases
need a local view. `time` defines the clock and the default tick rate.
The game systems own results, game over, timers, the timed block, save
policy and cluster sets as typed world records.

Run `cargo xtask test -p sim-game` to test these rules without a game image.
See the [session design](../../../docs/engine/native-architecture.md) and
[world stores](../../../docs/engine/sim-world/sim-world.md).
