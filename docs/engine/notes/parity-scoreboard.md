# Parity scoreboard

Each entry is one run of the whole-tick parity harness
([sim-rewrite.md](../sim-rewrite.md), "Verification ladder", rung 2b) over
every captured trace. The Rust tick is compared with retail's `GAME_TICK`, which the
oracle runs lifted from the same entry state. A fix counts when its
scenario's first divergence moves later or the scenario goes clean.

Reproduce:

```sh
# a game on the map, H2_AGENT set; one capture per scenario
h2 agent input.pad '{"steps":[...]}' && h2 agent sim.parity.capture '{"name":"walk-lockout","scenario":"walk","ticks":90,"replace":true}'
# every trace in the cache's sim-parity directory; H2_SIM_PARITY_DUMP=1 lists the differing bytes
# (lifted, Rust and entry values), H2_SIM_PARITY_WATCH=<hex address> lists the lifted steps that write one
cargo xtask test -p engine --disc -E 'test(sim_parity_over_traces)'
```

## 2026-12-01, master after `3963c45a6a`

Traces captured on Lockout (fast tier) from a scripted pad
(`input.pad`), in trace format v3.

| Scenario | Ticks | Clean for | First divergence | Owner |
|---|---|---|---|---|
| walk | 90 | 74 | tick +74 `0x7fc5238e`, the lifted `havok_step` row writes 0, Rust writes another value | mapping `0x7fc52000` (unnamed) |
| jump | 90 | 6 | tick +6 `0x7fc537a8`, `havok_step` | mapping `0x7fc53000` (unnamed) |
| melee | 60 | 0 | tick +0 game-state arena `+0x1b3bb0`: the lifted `effects` row writes 6, Rust leaves 7 | game-state arena |
| grenade | 120 | 6 | the oracle stops at tick +6: the lifted code faults reading `0x1a14` at `0x3fdb65` in `objects_before_physics` (calls `0x3fdb20` from `0x1d30f`, `0x1d2f0` from `0xd3171`) | the harness |

The harness changes in this run:

- Two missing exclusions are added. Before them, every trace stopped at
  tick +0 on the DirectSound arena.
  - The anim family's other scratch (`DEAD_SCRATCH`, from
    [anim-sampling.md](../sim-anim/anim-sampling.md#writes)) left the walk
    diverging at tick +33 on `0x55ebd4`, the codec scratch of `0x28c5d0`.
  - The emulated DirectSound arena (`OTHER_THREADS`) is written by the
    sound streaming thread during the tick.
- With no traces the run fails, where it used to pass skipped.
- The one older trace, cyclotron-walk, is format v2, which this build
  does not read.

## 2026-12-01, jump and walk on Lockout: stale stack, not the sim

Both `havok_step` divergences are one cause in the harness.

The weld agent `0x2fa2f0` (a register-level Rust replay, `sim_physics/weld.rs`)
pushes a candidate with `0x2f9e80`, which copies an uninitialised 128-byte
local (`esp+0x10`) into the array slot through `0x2f9b40`. A candidate the agent
rejects keeps those bytes. The array's regrowth (`0x2d8db0`, `rep movsd`)
copies them into the Havok heap.

They are the residue of retail's earlier frames (`0x22 0x1f 0x1a`, handles,
stack pointers), which the Rust frames do not leave. The harness treats such
bytes as stale and does not compare them: dead-stack bytes whose last writer
was not the call holding the address, stores of registers loaded from one, and
`rep movs` of one.

| Scenario | Before | After |
|---|---|---|
| jump | tick +6 `0x7fc537a8`, 91 bytes, 74 of 90 ticks differ | clean, 90 ticks |
| walk | tick +74 `0x7fc5238e`, 692 bytes, 16 of 90 ticks differ | clean, 90 ticks |
| melee | tick +0 game-state arena `+0x1b3bb0` | unchanged |
| grenade | the oracle faults at `0x3fdb65` at tick +6 | unchanged |

## 2026-12-01, master after `3199eff807`

Every trace recaptured with this build: the capture scatters every dirty
Rust store before the exit is recorded (`parity::flush_world`), so the
earlier melee row, an effect the walk had deleted still live in the arena,
was the capture's. The harness skips stale dead-stack bytes copied into
live memory, which were the walk and jump rows (`havok_step` weld
candidates holding an uninitialised local).

| Scenario | Ticks | Clean for | First divergence | Owner |
|---|---|---|---|---|
| walk | 90 | 90 | clean | |
| jump | 90 | 90 | clean | |
| melee | 60 | 4 | tick +4 arena `+0x28e0`: the lifted `players_before` row writes `0x6c`, Rust leaves `0x01`; 30 of 60 ticks differ | game-state arena |
| grenade | 120 | 5 | tick +5 `0x0050245c` (image .data `+0xa12dc`): the lifted `objects_after_physics` row writes `0x60`, Rust leaves 0; 38 of 51 ticks differ | image .data |
