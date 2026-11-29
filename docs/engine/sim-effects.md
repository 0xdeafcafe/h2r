# Simulation rewrite, phase 6: effects, particles, contrails and decals

Status: ports written, native only; run
parity and timing not yet recorded.

Design for the phase is in [sim-rewrite.md](sim-rewrite.md) ("Effects
(phase 6)"). This page states what runs.

## What runs

`crates/rewrites/engine/src/sim_effects` holds one port per retail
function. Its Rust body works from the registers and the retail stack
frame. Each guest callee returns to a Rust continuation that finishes
the body or makes the next call. The effect clock, particle step,
contrail clock and decal clock are values gathered from the datums for
one step and written back before the next call.

| Module | Retail | What it does |
|---|---|---|
| `events.rs` | `effect_step_events` `1792b0` | one effect's event clock: a tick can cross an event's delay, run its parts, cross its duration and start its successor in one call. Each callout sees the clock in the effect datum |
| `particles.rs` | `PARTICLE_SYSTEM_UPDATE` `247140` | the emitter's particle advance: age, wrap or expire, rest test, motion and bounds. Rest queries, on-death effects and the allocator run as guest calls on the original frame |
| `particle_birth.rs` | `PARTICLE_BIRTH` `247950` | slot allocation, linking and five local RNG draws, followed by shape initialisation, placement, attachments and the birth event |
| `contrails.rs` | `17c040`, `17c880` | the point emission clock; the release of a trail's four point chains |
| `decals.rs` | `17cc60`, `17ccd0`, `17ce00`, `17d860` | the root clock and fade, bucket link and unlink |

Not ported here: the contrail point update `17c540`, the particle view
update (`docs/graphics/native-particles.md`) and the render side of decals.
They stay guest code and see the same datums. The phase's effect walk
`176e40` and the part creation `17a8a0` are
[effects-parts.md](effects-parts.md)'s. So is a second body of `1792b0`
there; `events.rs` keeps the point and that body is
left out.

RNG draws keep retail order: birth draws from the local effects stream in
program order, and the shared stream `[0x4e7408]` is only touched by the
guest callees.

## Installation and tests

Every port installs through `sim_bridge::sim_effects`. Each hook marks
its entry `replaces_guest` and declares its callees through the module's
`GUEST_CALLS`. Calls outside a port's `supported` check are counted
and still run in Rust.

- `engine::sim_effects::tests` checks the decal link and unlink, the
  contrail clock and the disjoint entries and selectors.
- `engine/tests/sim_effects_differential.rs` compares entries and return
  segments against the original with the `differential` feature and the XBE.
- `sim_bridge::sim_effects` checks replacement registration and calls
  out through the runner on synthetic guest memory.

The remaining ladder steps (sim-rewrite.md section 3: run parity on
Lockout and Waterworks with arena hashes, the cache-cold arm, the
cross-architecture run) are the coordinator's.
