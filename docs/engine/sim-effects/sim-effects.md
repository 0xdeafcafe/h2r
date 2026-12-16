# Simulation rewrite, phase 6: effects, particles and contrails

Status: ports written, native only; run
parity and timing not yet recorded.

Design for the phase is in [sim-rewrite.md](../sim-rewrite.md) ("Effects
(phase 6)"). This page states what runs.

## What runs

`crates/engine/engine/src/sim_effects` holds one port per retail
function. Its Rust body works from the registers and the retail stack
frame. Each guest callee returns to a Rust continuation that finishes
the body or makes the next call. The effect clock, particle step and
contrail clock are values gathered from the datums for one step and
written back before the next call.

| Module | Retail | What it does |
|---|---|---|
| `events.rs` | `effect_step_events` `1792b0` | one effect's event clock: a tick can cross an event's delay, run its parts, cross its duration and start its successor in one call. Each callout sees the clock in the effect datum |
| `particles.rs` | `PARTICLE_SYSTEM_UPDATE` `247140` | the emitter's particle advance: age, wrap or expire, rest test, motion and bounds. Rest queries, on-death effects and the allocator run as guest calls on the original frame |
| `particle_birth.rs` | `PARTICLE_BIRTH` `247950` | slot allocation, linking and five local RNG draws, followed by shape initialisation, placement, attachments and the birth event |
| `contrails.rs` | `17c040`, `17c880` | the point emission clock; the release of a trail's four point chains |

Not ported here: the contrail point update `17c540`, the particle view
update (`docs/engine/native-render/objects/native-particles.md`) and the render side of decals.
They stay guest code and see the same datums. The decal store, its tick
and its builder are `sim_bridge::sim_decal_build`'s entries
([decal-builder-port.md](decal-builder-port.md), "The entry and its hooks"). The phase's effect walk
`176e40` and the part creation `17a8a0` are
[effects-parts.md](effects-parts.md)'s. So is a second body of `1792b0`
there; `events.rs` keeps the point and that body is
left out.

RNG draws keep retail order: birth draws from the local effects stream in
program order, and the shared stream `[0x4e7408]` is only touched by the
guest callees.

## Particle store, update and stepper

`crates/engine/sim-effects/src/particle` holds the particle phase on
Rust-owned data, so Theater steps particles with no guest running.

| Module | Retail | What it does |
|---|---|---|
| `records.rs` | `[0x51ec84]` particles (`0x40`), `[0x51ec88]` emitters (`0x4c`), `[0x510c74]` systems (`0x54`) | each layout as a record that round-trips its retail bytes |
| `table.rs` | the four datum arrays | `ParticleTable`: four pools (particles, emitters, systems and the locations `[0x51ec8c]`) with retail's salted handles, sized by `ParticleLimits` (`RETAIL` 1,024, 256, 128, 256; an import takes each guest header's count; [effects-parts.md](effects-parts.md#pool-limits)), `import` and `scatter` for the guest's arrays, and `ParticleStore`, the world's `kind::PARTICLES` section |
| `update.rs` | `PARTICLE_SYSTEM_UPDATE` `247140` | one emitter's particles a tick: age, wrap or expire, rest test, motion, death, unlink and bounds, in retail's order |
| `emitter.rs`, `place.rs` | `247470`, `247950`'s tail, `173fd0`, `143070`, `2ba3e0` and kin | the emitter step, the birth tail and the placement leaves ([below](#emitter-step-and-birth-tail)) |
| `birth.rs` | `PARTICLE_BIRTH` `247950` (data half), `247470`'s accumulator loop | slot, head link, flags, variant and four 16-bit draws; lifespan and spin; whole births owed |
| `shape.rs` | `PARTICLE_BIRTH`'s shape stage `249170`, the property sampler `246cd0` | rate, spin, position and direction of a newborn from one of ten shapes, over a `Retail` address space |
| `inputs.rs` | `173ba0`, `248df0` | the values a property reads (age, draws, place, colour, clock, effect datum, fraction, alpha byte), for each bit of a mask |
| `clock.rs` | `175270`, `248620`, `248d90`, `248970` | a system's tick, its location and the emission fade ([below](#system-clock-and-emission-fade)) |
| `stepper.rs` | | `Stepper::start(env, retail, effect, place, seed)` (`start_at` with a `Mount`), `tick(env, retail)` at the fixed 30 Hz and `read()` for the native particle stage, on a table of `ParticleLimits::RAISED` (32,768 particles, 4,096 of the rest) |

Every float in the update is one SSE scalar op on the `simd` model under
MXCSR `0x1f80`, destination operand first, so results and NaN payloads are
retail's. A comparison is the ordered `comiss` the branch reads. The update's
callbacks (the rest query, the death callback `248340`, the movement stage
`2ba3a0`) go through `update::Env` and see a copy of the particle, so they
cannot move the pool under the walk. A system or emitter that is not live skips
the update, and a chain word that reaches a free slot cuts the list there: gaps
(`Slab::live`, `live_mut`, `chain`), since retail only touches the freed slot's
bytes.

The birth stream is the start's own: `start` seeds it from the film's
recorded seed, so a seek that replays the starts gets the particles a
straight run made. The draws are retail's LCG, `seed * 0x19660d +
0x3c6ef35f`, `seed >> 16` each, five a particle in program order.

What the tags decide is the stepper's `Env`: the systems of an effect
(`SystemSpec`: its definition entry and emitter blocks in the `Retail`
space), the child entries, the particle tags' interface objects, the ground
query and the birth events. Each tick runs `Props::refresh` (the system's
inputs), `emitter::step` per emitter and then `update::update`. An effect tag
the `Env` does not answer is a named gap (`Stepper::gaps`) and starts
nothing. The guest-backed world does not attach `ParticleStore`: the guest
particle ports still read the guest's arrays, and `ParticleTable::import` and
`scatter` are the bridge for when they read the table instead.

### Emitter step and birth tail

`emitter::step` is `247470` and `born` is `247950`, over the typed table;
each leaf has a lifted differential (`engine/tests/particle_emitter_differential.rs`,
`particle_place_differential.rs`, `H2_XBE`).

| Port | Retail | Notes |
|---|---|---|
| `place::mat3_vec`, `mat3_mul`, `euler` | `143070`, `142eb0`, `142da0` | `euler` takes sin and cos through the x87 model |
| `place::normalise`, `placement` | `1201a0`, `2ba3e0` | placement of a newborn: position, forward, up |
| `inputs::unit` | `4efb0` | the x87 unit scale |
| `emitter::create`, `attach` | `173fd0`, `175070` and the lines after it | a child system for a particle tag's child entry, linked to the parent's list |
| `Tail::interface`, `ground`, `event` | `137bd0`, `1697c0`, `246e60` | answered by the `Env`: the interface object's group, birth event and children; the first level surface (shape 8); the birth event by group (`effe`, `foot`, `snd!`) |

Inputs 12 and 13 read the view's position, forward and up through
`inputs::Source`; the stepper's `Scene` carries them from the frame scene's
`RenderCamera`. The effect's location walk and the owner pairs are in
"Effect location walk and owner pairs" below.

### System clock and emission fade

`clock.rs` is one system's tick over one location.

| Port | Retail | Notes |
|---|---|---|
| `clock::system_tick` | `175270` | flags `\|= 0x101`; no location at the cursor makes one; age `(b + a) * rate`; inputs refreshed; fade; each emitter block stepped; the cursor moves to the location's next |
| `clock::new_location`, `link_location` | `248620`, `248d90` | a location at the origin vector with a colour byte from the effects stream, linked at the end of the system's list (`+0x30`, `+0x34`) |
| `clock::fade` | `248970` up to its emitter loop | emission one when the owner asks, else the largest of the observers' ramps (zero, up across the entry's `+0x1c`, one, down across `+0x28`) and never below one for a system with flag bit 10; stored in the location and as input 7 |
| emitter loop | `248970` | the location's emitters in order, each made and linked when the list runs out, then `emitter::step` |

The distance is the x87's sum of squares (z, y, x) and root at binary64,
times the observer's `+0x50`. The observers are the stepper `Env::lod`'s: the
default has none (emission stays 0); Theater passes its camera at scale 1.
A director that is not set (`[0x4686c4]` is -1) is a logged gap (`logging::gap!`)
that takes one observer at zero with scale zero, where retail reads page zero.
Differential: `engine/tests/particle_clock_differential.rs`
(`0x248620` with `0x248d90`, and `0x248970` with no emitter blocks).

### Effect location walk and owner pairs

`walk.rs` is `178c80`, the call that ticks one system over its effect's
locations; `owner.rs` is the effect's 16 `(key, system)` pairs.

```text
Stepper::start                          the event begins              0x1782a0, 0x17add0
  duration = event_duration(span, stream)               fixed, or drawn once from the stream
  begin_system: active, age 0, rate 1 / duration
Stepper::tick, per start system         event time (Clock)            0x1792b0
  step = min(dt, duration - time); a = time before     the tick that reaches the duration ends the event
  walk::run(a, step)                                    0x178c80
    node copy to the system and its children            0x175180
    system colour from the interface's two slots        0x175a80
    each location the filter takes (mode = entry +0x12)  0x17ae50
      entry +0xe: 0 tick, 1 not below, 2 below, 3 skip   surface test over [0x4e0348]
      clock::system_tick(always = location flagged)      0x175270
```

| Port | Retail | Notes |
|---|---|---|
| `walk::run` | `178c80` | the loop and its four-way jump table at `178e98`; an index past it is a logged gap that skips the location |
| `walk::accepts`, `flagged` | `17ae50` | mode 1 the flagged locations (node word not `ffff`, bit 15), 3 every one, else the unflagged |
| `walk::below_surface` | `178d3b`, `178db7` | the effect's node picks a `b0`-byte record, its byte `+70` a `18`-byte plane (bit 7 to use it); below is `dot - d < 0` |
| `walk::place_record` | `178bc0` | a location with no node, or an effect with no object, keeps its own place; else the object's node matrix (`17af30`, the `17aec0` table copy at `node & 7fff`) composed with the location's place (`place::compose`, `142a60`). Each location of a `Mount` is placed with it |
| `colour::system_colour`, `unpack`, `pack` | `175a80`, `131bb0`, `131ed0` | slots `+44`, `+48` of the tag interface: neither keeps the colour, `+48` alone takes effect colour B times `[45dbbc]`, `+44` alone colour A, both A times B channel by channel |
| `walk::copy_node` | `175180` | the effect's `+1c` and `+20` words to the system and its children |
| `owner::Pairs::has_free`, `add`, `forget` | `178af0`, `178b30`, `178b80` | 16 pairs, free is system -1 with key 0; the stepper's `Owners` holds one per start and `emitter::create` and `Stepper::make` test and take a pair |
| `stepper::event_duration`, `begin_system`, `Clock` | `1782a0`, `17add0`, the time step of `1792b0` | the duration is the event's `+8` when it equals `+c`, else a draw; the system's age is 0 and its rate `1 / duration` (1 for none) |

A start's systems share one event, so one duration, drawn when the effect
starts (`Stepper::start`), before any tick. Retail draws it from the world's
effect stream (`177c20` picks word 0 or `+4`); playback has no world stream,
so the start's own birth stream stands for it. A child lives with its
particle and is ticked with its age as it was.

A `Mount` (the object's node matrices and the effect's locations) gives a
start its locations: the walk then filters them and places each with
`place_record`. A start with none has the one location at its `Place`.

The live game does not run `place_record`: nothing binds `0x178bc0`, `0x178c80`,
`0x179020`, `0x17af30` or `0x17aec0` (the event clock `0x1792b0` is a port whose
location walk and emitters are guest calls), so the lifted image places every
location, including the first-person branch (`0x179020` sets its first-person
flag when the effect has a view-model and `0x155760` answers 0; `0x17aec0` then
takes a flagged node from `0x1664da`: the block's `+0x2060` frame, which the
render-time `0x165f16` writes from the render camera `0x4b9da0`, composed with
the slot's node at `+0x314`). `place_record` is the theater playback's.

Named gaps, each logged once and carried on: the view-model's hand matrices
a flagged node reads (`1664a5`, `1664da`) and the visible-cluster shift
(`3eb20`, `3ebd0`) of `178bc0`, which only the live game's views answer (the
object's own node and the unshifted place are taken); the interface's colour
slots, which an `Env` answers with `Env::tint` (the default keeps the
system's colour); and a mode-1 system with no flagged location (a start with
no `Mount` has the one location, so it takes it).
Differential: `particle_clock_differential.rs` runs the pairs, the node
copy, the filter, the colour, the place record (with `3eb20` answering no)
and the event start against the lifted leaves; the surface test and the loop
are the typed code's.

Gaps in this crate that name a missing piece (an interface vtable not seen,
an input the typed evaluator does not hold, a curve kind the typed curve
declines) are `logging::gap!` with a carry-on value, and panic under
`H2_GAPS=panic`. So are the faults on guest state: a handle or chain word that
names a free slot (`particle::table::Slab::live`, `live_mut`, `chain`: retail
reads and writes the freed slot's bytes, nothing live reads them, so the step is
skipped), a decal handle past the array (a blank record answers), an effect
slot or location chain a system names that is not there, and an x87 refusal.
A handle the walk itself made stays a panic: that is a host bug.

### Birth: the shape stage

`shape::shape(retail, particle, params, inputs, stream)` is `249170`: the
particle's rate and spin from the properties at `params + 0x18` and `+ 0x38`,
then one of ten shapes (`[params + 0x78]`) writes its position and direction
from draws of the birth stream; the direction is scaled to unit length by
`rsqrtss` and then by the speed property (`+ 0x28`). The x87 steps (the draw
scaling, `fsin`, `fcos`, the products) go through `x87::abi` under the game's
control word; the SSE steps keep retail's operand order. Properties are sampled
by `shape::sample` (`246cd0`): a tag function through
`sim_objects::functions::curve::evaluate`, the min and max range, and the add
or multiply of another input. A function of kind 9 or 10, or an operand off
the curve kernel's fast path, is a gap that reads 0.

`Retail` is the address space the stage reads: the unit-vector table
(`0x4417f0`), the curve tables and constants of the image, the property
records and their function blobs. The caller maps it, so Rust-owned tag data
and the retail image answer through one trait. Shapes 6 and 7 take two floats
(`Inputs::basis`) from the effect datum or the default pair; the caller
resolves them.

`inputs::evaluate(retail, mask, records, out)` is `173ba0`: each set bit
computes `inputs::input` (`248df0`) into `out[bit]`. Inputs 12 and 13 read the
renderer's view and are a named panic until the view is an input.

`engine/tests/particle_shape_differential.rs` and
`engine/tests/particle_inputs_differential.rs` compare the lifted `249170` and
`173ba0` on the IR interpreter with the typed code from the same seeded bytes,
over every shape and every input; the lifted `246cd0`, `13b390`, `1462e0` and
`259d0` execute inside the first.

`engine/tests/particle_update_differential.rs` runs the lifted `247140` on
the IR interpreter against the typed update from the same seeded bytes
(bounds, particles, emitter head, system flags, deaths, freed slots, rest
queries and the movement call). Theater's playback uses the stepper through
`theater_state::particles` ([theater-design.md](../../live/theater-state/theater-design.md)).

## Installation and tests

Every port installs through `sim_bridge::sim_effects`. Each hook marks
its entry `replaces_guest` and declares its callees through the module's
`GUEST_CALLS`. Calls outside a port's `supported` check are counted
and still run in Rust.

- `engine::sim_effects::tests` checks the contrail clock and the
  disjoint entries and selectors.
- `engine/tests/sim_effects_differential.rs` compares entries and return
  segments against the original with the `differential` feature and the XBE.
- `sim_bridge::sim_effects` checks replacement registration and calls
  out through the runner on synthetic guest memory.

The remaining ladder steps (sim-rewrite.md section 3: run parity on
Lockout and Waterworks with arena hashes, the cache-cold arm, the
cross-architecture run) are the coordinator's.
