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

## Particle store, update and stepper

`crates/rewrites/sim-effects/src/particle` holds the particle phase on
Rust-owned data, so Theater steps particles with no guest running.

| Module | Retail | What it does |
|---|---|---|
| `records.rs` | `[0x51ec84]` particles (`0x40`), `[0x51ec88]` emitters (`0x4c`), `[0x510c74]` systems (`0x54`) | each layout as a record that round-trips its retail bytes |
| `table.rs` | the three datum arrays | `ParticleTable`: three pools with retail's salted handles, `import` and `scatter` for the guest's arrays, and `ParticleStore`, the world's `kind::PARTICLES` section |
| `update.rs` | `PARTICLE_SYSTEM_UPDATE` `247140` | one emitter's particles a tick: age, wrap or expire, rest test, motion, death, unlink and bounds, in retail's order |
| `birth.rs` | `PARTICLE_BIRTH` `247950` (data half), `247470`'s accumulator loop | slot, head link, flags, variant and four 16-bit draws; lifespan and spin; whole births owed |
| `stepper.rs` | | `Stepper::start(env, effect, place, seed)`, `tick(env)` at the fixed 30 Hz and `read()` for the native particle stage |

Every float in the update is one SSE scalar op on the `simd` model under
MXCSR `0x1f80`, destination operand first, so results and NaN payloads are
retail's. A comparison is the ordered `comiss` the branch reads. The update's
callbacks (the rest query, the death callback `248340`, the movement stage
`2ba3a0`) go through `update::Env` and see a copy of the particle, so they
cannot move the pool under the walk. A chain word that reaches a free slot
panics by name.

The birth stream is the start's own: `start` seeds it from the film's
recorded seed, so a seek that replays the starts gets the particles a
straight run made. The draws are retail's LCG, `seed * 0x19660d +
0x3c6ef35f`, `seed >> 16` each, five a particle in program order.

What the tags decide is the stepper's `Env`: the systems of an effect, each
emitter's rate, lifespan and spin, and `finish_birth`, which stands for the
shape stage `249170` and the rest of `247950` (properties `173ba0`,
placement, attachments, birth event). Those, and the emitter step `247470`,
are not ported as typed code; an effect tag the `Env` does not answer is a
named gap (`Stepper::gaps`) and starts nothing. The guest-backed world does
not attach `ParticleStore`: the guest particle ports still read the guest's
arrays, and `ParticleTable::import` and `scatter` are the bridge for when
they read the table instead.

`engine/tests/particle_update_differential.rs` runs the lifted `247140` on
the IR interpreter against the typed update from the same seeded bytes
(bounds, particles, emitter head, system flags, deaths, freed slots, rest
queries and the movement call). Theater's playback uses the stepper through
`theater_state::particles` ([theater-design.md](../game/theater-design.md)).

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
