# Halo 3 bipeds

Status: Design. Nothing is built: the Spartan and the Elite convert over Halo 2's player bipeds and run Halo 2's update with Halo 2's numbers ([animation.md](../tools/h3/animation.md), "The Spartan"). The slices at the end are the build order.
Code: `crates/rewrites/sim-h3/` (new: the system), `crates/rewrites/sim-objects/src/biped/update.rs` and `src/damage/apply.rs`, `src/damage_update.rs` (the branches), `crates/formats/tags/src/defs/unit.txt` (the `bipd` extension), `crates/tools/h3map/src/defs/bipd.txt` (new: Halo 3's layout), `crates/tools/h3convert/src/characters.rs` (`spartan_biped`, the writer). Tests: `crates/rewrites/sim-h3/tests/`.
Switch: none. A biped runs this system when its `bipd` carries the Halo 3 format marker.
Research: [notes/2026-12-06-h3-bipeds-research.md](notes/2026-12-06-h3-bipeds-research.md).

```text
 halo3.iso                        tag store                                 sim tick, 30 Hz
 ─────────                        ─────────                                 ───────────────
 bipd (H3)  ──┐                   halo3\...\mp_masterchief.bipd
 hlmt damage ─┼─ h3convert ──►    retail bytes: H3 numbers of the same    ──► sim_objects::biped::update
 matg player ─┘                     meaning (speeds, slopes, jump, ...)          │ marker bipd·h3?
                                  extension past 0x314: H3-only numbers         ├─ no ──► Halo 2's update
                                  header: format marker bipd·h3                 └─ yes ─► sim_h3::biped::step
 unit control (player, AI) ──────────────────────────────────────────────────►     (Halo 3's motor maths)
 damage instance ────────────────────────────────────────────────────────────► sim_objects::damage::apply
                                                                                 └─ victim bipd·h3 ─► sim_h3::damage
```

Halo 3 bipeds move, take shields and take damage by Halo 3's own maths,
ported by hand to Rust from Halo 3's Xbox 360 `default.xex` and run as a
system of the native sim. No Halo 3 code is lifted or recompiled. The one
rule: a biped whose `bipd` carries the Halo 3 marker reads only Halo 3's
numbers for movement, shields and damage, on any map and in any sandbox.
Everything else about it (input, seats, animation, network, HUD) is
Halo 2's.

## Which objects

| Object | Runs | Decided by |
|---|---|---|
| A biped whose `bipd` header carries the marker `bipd·h3` | `sim_h3::biped::step` for movement; `sim_h3::damage` for shields and damage taken | the definition, read once at object creation |
| Any other biped | Halo 2's update (`sim_objects::biped::update`) and damage | unchanged |
| A vehicle, weapon, projectile or item from Halo 3 | Halo 2's update ([vehicles.md](../tools/h3/vehicles.md)) | not this system |

Today the marked bipeds are the multiplayer Spartan (`mp_masterchief`)
and Elite (`mp_elite`) of the `halo3` sandbox. The marker is data in the
tag header, set by the converter; another lane builds it. Neither
`game.sandbox` nor the level is read. The damage branch follows the
victim: a Halo 2 biped hit by a converted Halo 3 weapon takes Halo 2's
maths, a marked biped hit by a Halo 2 weapon takes Halo 3's.

## Data read from Halo 3

The converter reads Halo 3's tags through `h3map`'s definitions and
writes each number to the converted tags. A Halo 3 field with a Halo 2
field of the same name and meaning goes to that retail byte; a field
Halo 2 has no byte for goes to the `bipd` engine extension. Field by field:
[the research note](notes/2026-12-06-h3-bipeds-research.md#halo-3-tag-fields).

| Halo 3 source | Fields the system reads | Lands in |
|---|---|---|
| `bipd` biped part `+0x30c..+0x37c` | turning speeds and threshold, `biped_flags`, jump velocity, soft and hard landing times and velocities, death landing velocity, stun duration, crouch transition time and velocity | retail `bipd +0x1ec..+0x250` |
| `bipd` character physics `+0x38c..+0x3fc` | `biped_flags_2`, standing and crouching height, radius, mass, living and dead materials, slope angles with their cosines and sines, uphill and downhill scales | retail `+0x264..+0x2c8`; flag bits Halo 2 lacks to the extension |
| `bipd +0x400..+0x40c` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | extension |
| `bipd +0x410..+0x438` | bank, pitch ratio, maximum and sidestep velocity, acceleration, deceleration, angular velocity and acceleration, crouch velocity modifier | retail `+0x2cc..+0x2f4` |
| `bipd +0x43c` | `flying_flags` | extension |
| `unit` | stunned movement threshold, melee damage references (per hit, lunge, landing) | retail where Halo 2's `unit` has the field; extension otherwise |
| `hlmt +0x88` `new_damage_info` | maximum body and shield vitality, minimum stun damage, stun and recharge times, recharge fraction, shield damaged threshold, damage sections, recharge velocities | see [Shields and damage](#shields-and-damage) |
| `matg +0x158` `player_information` | walking, running and sneaking speeds and acceleration, airborne acceleration, stun penalties and time bounds | extension (one choice; see [Open choices](#open-choices)) |
| `matg +0xd4` `damage_table` | armour modifiers by damage group | extension (same) |
| `weap +0x354..+0x35c` | melee magnetism angle, range, falloff | the converted `weap` (the weapons lane) |

Not read: the leap block and the foot, root offset and pivot fields
(`bipd +0x480..+0x4dc`: AI leaping and animation IK), reanimation, death
spawn. Angles: Halo 3 stores radians where Halo 2 stores degrees for the
turn rates of vehicles ([vehicles evidence](../tools/h3/notes/2026-12-06-vehicles-evidence.md));
the `bipd` angles are checked the same way before the converter writes
them, and each is converted to the retail field's unit.

## The extension bytes

New fields sit past every retail byte of Halo 2's `bipd` root (`0x314`),
in an engine extension opened by the signature `h2ex`, the scheme the
`vehi` extension uses (`retail=` on the group line, `beside=` per field,
`defs::check_extension`; a retail `bipd` keeps its `0x314` root and round
trips byte for byte). A reader tests the signature before it trusts a byte
past `0x314`.

| Bytes (**Design**) | Field | Shown beside |
|---|---|---|
| `0x314` | `extension_signature` | (hidden) |
| `0x318` | `h3_flags_2`: the `biped_flags_2` bits Halo 2's `+0x264` lacks | the physics flags word `+0x264` |
| `0x31c..0x328` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | `sine_uphill_cutoff_angle` (Halo 3's order) |
| `0x32c` | `flying_flags` | `crouch_velocity_modifier` |
| `0x330..` | `player_information` numbers, if kept here | `maximum_velocity` |
| next | damage information Halo 2's `hlmt +0x60` lacks, and armour modifiers, if kept here | `area_damage_effect` |
| next | unit fields Halo 2 lacks (stunned movement threshold, landing melee) | `stun_duration` |

Byte order is the reading order of the definition; Studio and `h2 object`
list each field beside the one named. The exact offsets are fixed in the
layout slice, after the open choices on where the globals' numbers live.

## How it works

```mermaid
flowchart TD
  A[apply_input: unit control record] --> B[biped::update, dd360]
  B --> C{definition marked bipd·h3?}
  C -- no --> D[Halo 2: movement input dc5c0, step e24f0, character physics 1e55d0, post dd990]
  C -- yes --> E[facing, look, seat test: Halo 2's]
  E --> F[sim_h3::biped::step]
  F --> G[mode: ground, airborne or dead]
  G --> H[mode update: throttle to velocity, slopes, gravity scale, jump, landing, crouch, lunge]
  H --> I[move and collide: see Collision]
  I --> J[publish airborne, landing, crouch, speed to Halo 2's animation state]
  J --> K[Halo 2's animation state update, actions, entity event]
```

The step is a branch of `sim_objects::biped::update`, not a new row of
`SYSTEMS` (`crates/rewrites/engine/src/sim_tick.rs`), as for Halo 1
([h1-physics.md](h1-physics.md), "How it works"). The branch takes the
place of Halo 2's movement input, movement step, airborne and walking
moves, and of the post-update's crouch, jump and landing parts (`dc5c0`,
`e24f0`, `e40d0`, `dd7d0`, `dd8e0`, `e4680`, `e4770`, `e4330`;
[object-update.md](sim-objects/object-update.md), "Slice 7a: biped" and
"Slice 7b: biped post-physics"). The walk adds the `H3` store to its
declared write set.

### Modes

Halo 3 runs a biped through a motor: a mode byte and the tasks that mode
allows, each mode with its own update ([the research note](notes/2026-12-06-h3-bipeds-research.md#the-motor-system)).
The port keeps the mode and the rules that move between modes, and ports
each mode's movement maths. The tasks that only pick animations are not
ported: Halo 2's animation code drives the converted graph.

| Halo 3 mode | Update (**S** role) | Ported in |
|---|---|---|
| ground | `0x82384920` | slice 6 |
| airborne | `0x82385fa0` | slice 7 |
| dead | `0x82388e48` | slice 7 (falling body until the ragdoll takes it) |
| seated, vehicle | `0x8238a308`, `0x82390550` | not ported: seats are Halo 2's |
| flying, perch, bunker, climbing, leap, posture, custom animation | see the note | not ported (AI and campaign bipeds) |

| Halo 3 task | Ported as |
|---|---|
| `biped_ground_jump` (`0x82382248`, `0x82382348`, `0x820e63c0`) | the jump launch |
| `biped_ground_dash`, `biped_airborne_dash` (`0x82385610`) | the melee lunge (**S**) |
| `biped_stun` (`0x82395740`) | stunned movement |
| `biped_accelerate` (`0x82396160`) | an impulse from an explosion or a vehicle |
| `melee` (`0x82396a78`) | when the lunge starts; the damage stays the weapon's |

### Collision

Halo 2 moves a biped through its character physics (`0x001e55d0`, a
guest callout of `e24f0`) against Havok phantoms. Halo 3 has its own
character physics behind `0x820e6c18` and `0x820e8c70`. Which one moves a
Halo 3 biped is an open choice; the step is written so either sits behind
one trait, `sim_h3::world::World`, as `sim_h1::world::World` does:

| Choice | Moves and collides | Size |
|---|---|---|
| A | Halo 3 computes the wanted velocity; Halo 2's character physics moves the biped and reports ground and walls | small; ground contact by Halo 2's rules |
| B | Halo 3's character physics, ported, over `sim-collision` with objects asked of Havok | large; Halo 3's step, snag and slide |

### Shields and damage

| Halo 2 entry | Branch for a marked victim |
|---|---|
| `d82e0`, the section pass (`sim_objects::damage::apply`) | `sim_h3::damage::apply`: how one hit divides between shield and body, stun, the damage sections, armour modifiers |
| `d5de0`, the damage update (`sim_objects::damage_update`) | `sim_h3::damage::update`: shield and body stun countdowns and recharge |
| `d9640`, the report; `15ce70`, the kill credit | unchanged: the events (`sim_objects::damage`) feed medals, stats, Theater and the HUD |
| `d6800`, depletion; `d6a70`, shield depleted | unchanged effects, called when Halo 3's maths says so |

The step writes the object's body and shield fields Halo 2 keeps, so the
HUD, the network codecs and the kill credit read them as for any biped.
Halo 3's own state (stun timers, recharge phase) lives in the `H3` store.
The damage information comes from the converted `hlmt`; today
`h3convert::objects::hlmt_root_variants` writes none, so the layout slice
writes Halo 3's numbers into Halo 2's `hlmt +0x60` block (fields of the
same meaning) and the rest where the open choice puts it.

## What stays Halo 2's

| Part | Why |
|---|---|
| Control input: `UnitPart.throttle`, `desired_facing`, `desired_aim`, `control_flags` (`crates/rewrites/sim-objects/src/unit_part.rs`), written by `sim_players::apply` and `crates/rewrites/sim-ai/src/x/unit.rs` | Halo 3's input runs through its motor tasks and mixing board, tied to its animation system, which is not ported; the step reads the unit control record and nothing above it |
| Facing, aim and look (`facing_update`, `look`) | the camera, aim assist and HUD read Halo 2's fields; Halo 3's look limits are the `unit` fields the converter already copies |
| Seats: boarding, entry, exit, riding | the vehicles are Halo 2 vehicles ([vehicles.md](../tools/h3/vehicles.md)); Halo 3's seated and vehicle modes are not ported |
| Animation | the converted `jmad` plays through Halo 2's unit animation code; the step publishes speed, airborne, landing and crouch for it |
| Network | object and unit codecs (`sim-net`) carry pose, velocity, body and shield; Halo 3 has its own encoder (`0x8240cb38`) that nothing here needs |
| Weapons, grenades, equipment | the weapons lane's conversions, run by Halo 2's code |
| Ragdoll and death | Halo 2's, on the converted physics model |

## Saves, networking and determinism

| Concern | Design |
|---|---|
| State | a `Store` of `sim-world` (the next free `kind`): per object handle the mode, ground contact, airborne and landing timers, crouch, lunge, stun and recharge state |
| `World::save` | one section, fixed little-endian layout, versioned; a save without it starts Halo 3 bipeds standing with full shields |
| `sim_hash` | covers the section |
| Arithmetic | Xenon's FPU rounds each single-precision op to f32, so the port is f32 per op; where the XEX fuses (`fmadds`, `fnmsubs`) the port uses `f32::mul_add`, which is exactly rounded on every host; square roots and reciprocal estimates through `sim-core`'s tables |
| Prediction | the step runs wherever Halo 2 runs a biped's update, a client's prediction of its own biped included |

## Tests

There is no Halo 3 oracle: the recompiler runs x86, not PowerPC. The port
is checked by formulas and by runs.

| Tier | What | Where |
|---|---|---|
| Formula | each mode's maths against the closed form of its tag numbers: top speed is `maximum_velocity`, sidestep `maximum_sidestep_velocity`, crouched speed scaled by `crouch_velocity_modifier`; time to top speed from `acceleration`, to rest from `deceleration`; the slope scale curve between the falloff and cutoff angles; jump apex `v² / (2 g s)` and air time `2 v / (g s)` with `jump_velocity` v and `gravity_scale` s; landing class by the soft, hard and death velocities; shield and body stun then recharge reaching full in their recharge times; a hit split between shield and body by Halo 3's rule | `sim-h3/tests/`, synthetic numbers; a disc tier reads the numbers from `disc/halo3.iso` at test time and commits none |
| Layout | `h3map` reads every `bipd` of the multiplayer maps byte for byte through `bipd.txt`; the converted `bipd` keeps every retail byte of the template outside the written fields; a retail Halo 2 `bipd` round trips at `0x314` | `h3map` and `h3convert` tests |
| Branch | an unmarked biped's update is byte-equal to today's over a recorded tick series; a marked one never calls `dc5c0`, `e24f0` or `1e55d0` (choice B) | `sim-objects` tests |
| Save | save, load, run 600 ticks: `sim.hashes` equal | `sim-h3` tests |
| Run | on Guardian under the `halo3` sandbox, headless: `sim.spawn` the Spartan; `input.pad` forward for 90 ticks with `session.step`, `world.object` per tick: speed curve against the formula; jump: apex and air time; crouch; a slope; `probe.hit` with a known projectile: body and shield before and after, then 300 ticks of `world.object` for the recharge; the same script on a Halo 2 player: unchanged | `h2 agent`, a script under `scripts/` |

A run that steps input and reads the object per tick is wanted again
(Halo 1 parity has the same need), so slice 11 adds `probe.move` to the
agent API: a control series in, the trajectory and ground state out.

## Rules and limits

- A marked biped never runs Halo 2's movement maths or Halo 2's shield
  and damage split, and never falls back to them. A marked `bipd` without
  the extension is refused by `check.run`; in a game it logs once by name
  and stands still (**Design**).
- The step runs at the 30 Hz tick; Halo 3's tag values are per second and
  its tick is 30 Hz (**S**).
- No executable constant is typed in beyond the named constants the port
  needs; reference numbers stay on the owner's disc.
- Halo 2's player traits and variant options (speed, shields, damage
  resistance) apply on top of the Halo 3 numbers or not, by the open
  choice below.

## Risks

| Risk | Guard |
|---|---|
| A mode update is read as the wrong role (the update slots are **S**) | slice 1 traces each mode update from the object walk before any port |
| Halo 3's ground step leans on its own collision (choice A) and feels wrong on Halo 2 surfaces | the run tier on slopes, steps and walls; choice B ports Halo 3's |
| Reciprocal square root estimates (`frsqrte`) differ from any host's | `sim-core` tables; formula tests with a tolerance where the XEX uses an estimate |
| The converted graph's state machine expects Halo 2's movement cadence | the step publishes Halo 2's state fields; the run tier watches landing and crouch transitions |

## Open choices

| # | Choice | Options |
|---|---|---|
| 1 | Who moves and collides | A: Halo 3 maths into Halo 2's character physics. B: port Halo 3's character physics over `sim-collision` |
| 2 | Where Halo 3's global numbers live (`matg` player information, damage table, damage information Halo 2's `hlmt +0x60` lacks) | the `bipd` extension (per biped); an `hlmt` root extension; the sandbox's globals sheet |
| 3 | Damage maths for mixed fights | the victim's format decides (this page's design); or the weapon's damage effect too, with a `jpt!` extension for Halo 3 fields |
| 4 | Fused multiply-adds | follow the XEX (`mul_add` where it fuses); or plain f32 ops |
| 5 | Modes in scope | ground, airborne, dead (the multiplayer bipeds); or also climbing, flying, perch and leap for later AI bipeds |
| 6 | Melee lunge | port Halo 3's dash; or keep Halo 2's lunge |
| 7 | Player traits and Halo 2 variant options on Halo 3 bipeds | applied on top; or ignored |
| 8 | Halo 3-only state on clients | derived locally; or replicated, as the Halo 1 step's is |
| 9 | Animation fields (`bipd +0x4b0..+0x4dc`: ground normal damping, root offset, foot roll, pivot) | carried in the extension now; or left out until the animation port needs them |

## Not verified

- Every **S** role of [the research note](notes/2026-12-06-h3-bipeds-research.md): the update slots, the movement build and commit, the dash as the lunge.
- Halo 3's character physics, jump launch, landing, damage apply and shield recharge routines (not located).
- The Halo 3 `bipd`, `hlmt` and `matg` layouts on retail data.
- That `biped_flags_2` and Halo 2's `bipd +0x264` share bits.
- The world gravity Halo 3 scales by `gravity_scale`, against Halo 2's.
- Whether Halo 3 stores the `bipd` angles in radians.
- That Halo 2's animation code plays the converted graph well from the step's outputs.

## Related

- [h1-physics.md](h1-physics.md) (the same route for Halo 1), [sim-rewrite.md](sim-rewrite.md), [sim-world-design.md](sim-world/sim-world-design.md)
- [object-update.md](sim-objects/object-update.md), [object-update-bodies-units.md](sim-objects/object-update-bodies-units.md) (the Halo 2 updates this branches from)
- [animation.md](../tools/h3/animation.md), [vehicles.md](../tools/h3/vehicles.md), [sandbox-audit.md](../tools/h3/sandbox-audit.md), [import.md](../tools/h3/import.md)
- [tag-definitions.md](../formats/tags/tag-definitions.md), [havok-runtime.md](sim-havok/havok-runtime.md) (Halo 2's biped shape)
- [notes/2026-12-06-h3-bipeds-research.md](notes/2026-12-06-h3-bipeds-research.md)

## Slices

Each slice is one lane. Accept is the test named, plus `cargo xtask test
-p <crates>`. Sizes are Rust lines with tests.

| # | Slice | Ports and accept | Needs | Size |
|---|---|---|---|---|
| 0 | Format marker | the `bipd·h3` header marker (another lane) | - | - |
| 1 | XEX map | each mode update traced from the object walk; the character physics, jump, landing, lunge, damage apply and recharge routines located; a dated note confirming each **S** | - | research |
| 2 | Halo 3 layouts | `h3map` `bipd.txt` from the retail plugin; `hlmt` damage information and `matg` player information read; disc round trip on every multiplayer map | - | ~300 |
| 3 | `bipd` extension | `retail=0x314`, the extension fields with `beside=`, the `sim-tags` reader; a retail `bipd` round trips (needs the `vehi` extension scheme) | 2 | ~250 |
| 4 | Converter | `spartan_biped` writes Halo 3's numbers to the retail fields and the extension, the `hlmt` damage information, the marker; `CONVERTER` bump; disc test on both bipeds | 0, 3 | ~450 |
| 5 | System shell | `sim-h3` crate, marker lookup at creation, the `H3` store, save and hash, the branch calling an empty step; unmarked bipeds byte-equal | 0 | ~350 |
| 6 | Ground mode | `0x82384920` and its callees: throttle to velocity, slopes, crouch, turning; formula tests | 1, 5 | ~700 |
| 7 | Airborne, jump, landing, dead | `0x82385fa0`, the jump task, landing classes, `gravity_scale`, `airborne_reaction_time_scale`; formula tests | 6 | ~600 |
| 8 | Collision | choice A: the hand-off to `1e55d0` (~200); choice B: Halo 3's move and slide over `sim-collision` (~1500) | 7 | 200 to 1500 |
| 9 | Shields and damage | `sim_h3::damage::{apply, update}` and the two branches; formula tests; `probe.hit` run | 1, 4, 5 | ~700 |
| 10 | Stun, impulse, lunge | `biped_stun`, `biped_accelerate`, the dash; formula tests | 7 | ~450 |
| 11 | Agent API `probe.move` | method, params, result, tests, [agent-api.md](../extensions/agent/agent-api.md) | - | ~300 |
| 12 | Runs and docs | the run tier script on Guardian; [animation.md](../tools/h3/animation.md) and [sandbox-audit.md](../tools/h3/sandbox-audit.md) lose the "Halo 2's player's" losses | 8, 9, 11 | ~150 |
