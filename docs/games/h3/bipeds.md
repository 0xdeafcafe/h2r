# Halo 3 bipeds

Status: Design; slice 1 (the XEX map), slice 2 (the Halo 3 layouts), slice 3 (the `bipd`, `hlmt` and `jpt!` extensions and their `sim-tags` readers), slice 4 (the converter), slice 5 (the system shell: `h3-sim`, the registered `MovementStep` and the engine's dispatch), slice 6 (the ground mode), slice 7 (the airborne mode, the jump, the landing classes, the dead mode's counters), slice 8 (collision: the ground rule over a move's contacts, the jump and leave transitions) and slice 9 (shields and damage: `h3_sim::damage` and the damage seam) are built. A marked biped runs the movement step under `halo3`: the engine host fills its motion and contacts and writes the result back ([The engine host](#the-engine-host)); any other marked biped logs a named gap and runs Halo 2's update, and the Spartan and the Elite convert over Halo 2's player bipeds with Halo 3's numbers in their retail fields and extension, run Halo 2's update on them (their hits and recharge run Halo 3's maths through the live damage host, [Shields and damage](#shields-and-damage)), and carry the `bipd·h3`, `hlmt·h3` and `jpt!·h3` markers ([animation.md](animation.md), "The Spartan"). The slices at the end are the build order.
Code: `crates/games/h3-sim/` (the system: `lookup.rs`, `state.rs`, `store.rs`, `seam.rs` with `register`, `biped.rs`, `ground.rs`, `air.rs`, `contact.rs`), `crates/engine/sim-objects/src/{movement,steps}.rs` (the model, the dispatch and the `MovementStep` seam it asks, [multi-game.md](../../dev/multi-game.md)), `crates/games/h3-sim/src/damage/` (the shield and body maths), `crates/engine/sim-objects/src/damage_steps.rs` (the damage seam), `crates/engine/sim-objects/src/biped/update.rs` and `src/damage/instance.rs`, `src/damage_update.rs` (the branches), `crates/formats/tag-defs-data/defs/unit.txt`, `hlmt.txt` and `jpt_.txt` (the extensions), `crates/engine/sim-tags/src/generated.rs` (their readers), `crates/games/h3-map/src/defs/bipd.txt`, `hlmt.txt`, `matg.txt` and `src/biped.rs` (Halo 3's layouts and their readers), `crates/games/h3-convert/src/characters.rs` (`spartan_biped`, `biped_numbers`, `damage_information`, the writers), `src/player_globals.rs` (the `matg` sheet), `src/arsenal.rs` (`damage`, the `jpt!` writer), `crates/formats/tag-defs-data/defs/matg.txt` (its extension). Tests: `crates/games/h3-sim/tests/`.
Switch: the sandbox field `movement` (`halo1`, `halo2`, `halo3`), read once at game start; see [Which objects](#which-objects).
Research: [notes/2026-12-06-h3-bipeds-research.md](notes/2026-12-06-h3-bipeds-research.md).

```text
 halo3.iso                        tag store                                 sim tick, 30 Hz
 ─────────                        ─────────                                 ───────────────
 bipd (H3)  ──┐                   halo3\...\mp_masterchief.bipd
 hlmt damage ─┼─ h3-convert ──►    retail bytes: H3 numbers of the same    ──► sim_objects::biped::update
 matg player ─┘                     meaning (speeds, slopes, jump, ...)          │ halo3, bipd·h3?
                                  extension past 0x314: H3-only numbers         ├─ no ──► Halo 2's update
                                  header: format marker bipd·h3                 └─ yes ─► h3_sim::biped::step
 unit control (player, AI) ──────────────────────────────────────────────────►     (Halo 3's motor maths)
 damage instance ────────────────────────────────────────────────────────────► sim_objects::damage::apply
                                                                                 └─ victim bipd·h3 ─► h3_sim::damage
```

Halo 3 bipeds move, take shields and take damage by Halo 3's own maths,
ported by hand to Rust from Halo 3's Xbox 360 `default.xex` and run as a
system of the native sim. No Halo 3 code is lifted or recompiled. The one
rule: a biped whose `bipd` carries the Halo 3 marker reads only Halo 3's
numbers for movement, shields and damage, on any map, whenever the match's
movement model is `halo3`. Everything else about it (input, seats, animation, network, HUD) is
Halo 2's.

## Which objects

The match picks one movement model; each biped and vehicle then runs that
game's step when its definition carries that game's data. The rule is
shared with Halo 1 ([h1-physics.md](../h1/physics.md), "Which objects").

| Step | Rule |
|---|---|
| Movement model | the sandbox's `movement` field (`halo1`, `halo2`, `halo3`; Halo 2's when the file names none; a mix takes its gameplay axis's), carried in the image entry and read at each game start (`loaded_map::republish`, `tag_store::start_movement`) into the match's `MovementModel`; a rules capability may override it before the first tick (`movement::rules_override`; the first dispatch seals it) |
| Dispatch | one, in `sim-objects`: a biped or vehicle resolves the model; with that game's data it runs that game's step every tick and Halo 2's update is skipped |
| Halo 3's data | the `bipd·h3` format marker and the `bipd` extension |
| Without the data | a biped takes the match's numbers: the movement table the match's Halo 3 globals carry (`h3_biped_movement`, the Spartan's numbers), so Halo 2's Spartan moves by Halo 3's under `halo3` (below). With no table in the globals: a named gap, logged once per definition and listed by `check.run`; Halo 2's update runs |
| Shields and damage | the same `MovementModel` and the victim's data pick Halo 3's maths; the weapon's `jpt!` extension supplies Halo 3's damage fields (choice 3) |
| Vehicles, weapons, projectiles, items from Halo 3 | Halo 2's update ([vehicles.md](vehicles.md)); not this system |

The step reads "the object's numbers, else the match's": a biped whose
`bipd` lacks Halo 3's data runs the step on its own record with the match's
movement table laid over it (`sim_objects::steps::MovementTable::applied_to`;
the object keeps its shape, look and everything the step does not read), so
`bipeds=halo2` with `gameplay=halo3` moves Halo 2's Spartan with Halo 3's
movement. The engine seam knows only the table and the claim of the model's
step (`BipedHost::step_match_movement`, `movement::Data::globals`); the host
reads the table from the globals tag the step claims. Vehicles keep their
own numbers: the table is a biped's. A Halo 3 vehicle's behaviours run under
`gameplay=halo3`, or under the level's own Gameplay by its format
(`movement::vehicle_game`, `vehicle_behaviour`, [vehicles.md](vehicles.md));
under `halo2` or `halo1` it runs Halo 2's update on its converted fields.

The marked bipeds are the multiplayer Spartan (`mp_masterchief`) and
Elite (`mp_elite`); the converter sets the marker (another lane). Under
`movement: halo2` they run Halo 2's update on their retail fields, the
Halo 2 feel; under `halo3`, Halo 3's step.

## Data read from Halo 3

The converter reads Halo 3's tags through `h3-map`'s definitions and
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
| `unit` | stunned movement threshold, melee damage references (per hit, lunge, landing) | retail: Halo 2's `unit` has each (`stunned_movement_threshold` at `+0x128`) |
| `hlmt +0x88` `new_damage_info` | maximum body and shield vitality, minimum stun damage, stun and recharge times, recharge fraction, shield damaged threshold, damage sections, recharge velocities | retail: Halo 2's `new_damage_info` (`hlmt +0x60`) has each under the same name; the flag bits Halo 2 lacks go to the `hlmt` extension (choice 2) |
| `matg +0x158` `player_information` | stun movement penalty (`+0x34`), the jump's penalty (`+0x38`), stun time bounds; the walking, running and sneaking speeds are carried but not read on the player's path (root motion sets the speed) | the globals sheet's `matg` extension (choice 2) |
| `matg +0x104` `player_control` | the full-speed ramp (`seconds_to_start`, `seconds_to_full_speed`, `decay_rate`, `full_speed_multiplier`) | the globals sheet: Halo 2's `player_control` fields of the same names |
| `matg +0x170` `falling_damage` | the jumping, soft and hard landing and distance damage references, distances and velocities | the globals sheet: distances and the three fall speeds in Halo 2's `+0x140` block (`harmful_falling_distance`, `maximum_falling_distance`, the floats at `+0x5c`), the six damage effects in the `matg` extension |
| `matg +0xd4` `damage_table` | armour modifiers by damage group (two tables, the second for a game variant flag) | the globals sheet: Halo 2's `+0xd0` damage table (tables, groups, armour modifiers) |
| `jpt!` | the named `flags`, `stun`, `maximum_stun`, `custom_response_label`, spike radius and bump, forward and outward velocity | retail: `damage_flags` (the bits both games have), `stun` and `maximum_stun` (`+0x34`, `+0x38`), `forward_velocity` to `outward_exponent`; the `jpt!` extension for the rest (choice 3) |
| `weap +0x354..+0x35c` | melee magnetism angle, range, falloff | the converted `weap` (the weapons lane) |

Not read: the leap block and the foot, root offset and pivot fields
(`bipd +0x480..+0x4dc`: AI leaping and animation IK), reanimation, death
spawn. Angles: Halo 3 stores the `bipd` angles in radians (retail
`maximum_slope_angle` `0.8727`, [retail data](notes/2026-12-06-h3-bipeds-research.md#retail-data)),
as it does vehicles' turn rates ([vehicles evidence](notes/2026-12-06-vehicles-evidence.md));
the converter converts each to the retail field's unit.

## The extension bytes

New fields sit past every retail byte of Halo 2's `bipd` root (`0x314`),
in an engine extension opened by the signature `h2ex`, the scheme the
`vehi` extension uses (`retail=` on the group line, `beside=` per field,
`defs::check_extension`; a retail `bipd` keeps its `0x314` root and round
trips byte for byte). A reader goes by the tag's format marker (`bipd·h3`)
before it trusts a byte past `0x314` (`sim_tags::read::extended`); a retail
tag's bytes after its root are another block's and are never read.

| Bytes | Field | Shown beside |
|---|---|---|
| `0x314` | `extension_signature` | (hidden) |
| `0x318` | `h3_flags_2`: `suppress_ground_planes_on_bipeds`, the one `biped_flags_2` bit (bit 7) Halo 2's `physics_flags` at `+0x264` lacks, kept from bit 0 | `height_standing` |
| `0x31c..0x328` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | `sine_uphill_cutoff_angle` (Halo 3's order) |
| `0x32c` | `flying_flags` | `crouch_velocity_modifier` |
| `0x330..0x35c` | `ground_normal_dampening`, `root_offset_maximum_scale`, `root_offset_dampening`, `following_camera_scale`, `root_leaning_scale`, `foot_roll_maximum`, `foot_pitch_maximum`, `pivot_on_foot_scale`, `pivot_minimum_foot_delta`, `pivot_stride_length_scale`, `pivot_throttle_scale`, `pivot_offset_dampening` (`bipd +0x4b0..+0x4dc`, choice 9) | `crouch_velocity_modifier` |

The root is `0x360` long. Angles are radians, shown as degrees. Halo 3's
melee damage references have Halo 2 fields of the same names
(`melee_damage`, `landing_melee_damage`, ...), so they take the retail
bytes and the extension has none. A melee slot Halo 3 leaves empty (the multiplayer Spartan's `melee_damage`, `landing_melee_damage` and `flurry_melee_damage`) is written empty over the template's, named in the losses: Halo 2's hit test (`0xcf3d0`) falls back to the unit's `melee_damage` when the held weapon names no blow, so a Halo 2 melee would otherwise land from a Mongoose or Ghost seat, where Halo 3 lands none. The same holds for the stunned movement
threshold (Halo 3 `unit +0x194`, Halo 2's `unit +0x128`) and for
`biped_flags_2` bits 0 to 6 (Halo 2's `physics_flags`, `+0x264`).

The `hlmt` damage information is Halo 2's own block, `new_damage_info`
(`hlmt +0x60`, `0xf8` long, at most one element), and every Halo 3
number the port reads is a field of it under the same name and unit:
`maximum_vitality`, `minimum_stun_damage`, `stun_time`, `recharge_time`,
`recharge_fraction`, `maximum_shield_vitality`, `shield_minimum_stun_damage`,
`shield_stun_time`, `shield_recharge_time`, `shield_damaged_threshold`,
`shield_recharge_velocity`, `health_recharge_velocity`, `flags` (bits 0 to 8)
and the block `damage_sections` (`name`, `flags`, `vitality_percentage`,
`stun_time`, `recharge_time`, `runtime_recharge_velocity`). The reader is
`Hlmt::new_damage_info`. The `hlmt` extension (`0xfc..0x104`,
`defs/hlmt.txt`) keeps only `h3_damage_flags`, beside `physics_model`: Halo 3's
`new_damage_info` flag bits 9 to 14 (`shield_depletion_is_permanent`,
`shield_depletion_force_hard_ping`, `ai_do_not_damage_without_player`,
`health_regrows_while_dead`, `shield_recharge_plays_only_when_empty`,
`ignore_force_minimum_transfer`), kept from bit 0.

The `jpt!` Halo 3 extension (`0xc8..0xdc`, `defs/jpt_.txt`): `h3_flags`
(Halo 3's `jpt!` flag bits that Halo 2's `damage_flags` at `+0x14` lacks:
bit 11, which Halo 2 keeps obsolete, and bits 16 to 22, kept from bit 0,
beside `category`), `h3_custom_response_label` (beside `specific_damage`),
and `h3_area_of_effect_spike_radius` and `h3_area_of_effect_spike_damage_bump`
(beside `area_of_effect_core_radius`). Halo 3's forward and outward
velocity, radius and exponent are Halo 2's own fields at `0xb0..0xc4`, and
its `stun` and `maximum_stun` are Halo 2's own `stun` and `maximum_stun` at
`+0x34` and `+0x38` (`h3-convert` copies them there). `damage_flags` bit 14
(`forces_hard_ping`) takes Halo 3's `forces_hard_ping_if_body_damage` as the
same flag. Halo 1's extension (`0xdc..0xe8`: `h1_damage_category`,
`h1_death_impulse`) follows it; a Halo 3 tag's root ends at `0xdc` and its
reader never reads Halo 1's bytes
([source-formats.md](../../formats/tags/source-formats.md)).

The `matg` Halo 3 extension (`0x284..0x304`, `defs/matg.txt`) holds what
Halo 2's `matg` has no field for: Halo 3's `player_information` as fifteen
floats (`h3_walking_speed` to `h3_maximum_stun_time`, `0x288..0x2c4`, beside
`block_158`) and the six falling damage effects (`h3_falling_damage`,
`h3_jumping_damage`, `h3_soft_landing_damage`, `h3_hard_landing_damage`,
`h3_script_damage`, `h3_distance_damage`, `0x2c4..0x2f4`, beside
`block_140`), each a `jpt!` converted like a weapon's, and the Spartan's
movement numbers (`h3_biped_movement`, one element of sixteen floats named as
the `bipd` fields: jump velocity, the landing times and velocities, stun
duration, crouch transition velocity, the slope scales and angles, ground
adhesion, airborne reaction time, gravity scale; `0x2fc`, beside `block_158`;
`h3_convert::player_globals::movement`) for the match's table. It is the globals
sheet (`h3_convert::player_globals`, key `halo3\globals\globals.matg`), a
loose `matg` holding only the player numbers; the `matg` has no generated
reader yet, the system reads the sheet through `defs` until slice 9 asks.

The converter writes each tag in Halo 3's format, which is the marker
(`bipd·h3`, `hlmt·h3`, `jpt!·h3`, `matg·h3`). Flags are mapped by name:
Halo 3's `biped_flags` bits `turns_without_animating`,
`immune_to_falling_damage`, `spawn_death_children_on_destroy`,
`stunned_by_emp_damage` and `dead_physics_when_stunned` (bits 0, 2, 8, 9, 10)
are Halo 2's bits 0, 2, 9, 10, 11; Halo 2's `passes_through_other_bipeds`
and `uses_limp_body_physics` keep the template's value, and Halo 3's other
bits (`random_speed_increase`, `always_ragdoll_when_dead`, `snaps_turns`,
the unnamed ones) have no field and are named losses.

The readers are `sim_tags::generated::{Bipd, Hlmt, Jpt}`. `hlmt` and `jpt!`
are in `tags::rustgen::LAZY_GROUPS`: a record on request, never decoded by
`load_all`. The `matg` numbers are not here: they live in the globals
sheet (choice 2).

## How it works

```mermaid
flowchart TD
  A[apply_input: unit control record] --> B[biped::update, dd360]
  B --> C{MovementModel halo3 and bipd·h3 data?}
  C -- no --> D[Halo 2: movement input dc5c0, step e24f0, character physics 1e55d0, post dd990]
  C -- yes --> E[facing, look, seat test: Halo 2's]
  E --> F[h3_sim::biped::step]
  F --> G[mode: ground, airborne or dead]
  G --> H[mode update: root motion to velocity, slopes, adhesion, gravity, jump, landing, crouch, dash]
  H --> I[move and collide: see Collision]
  I --> J[publish airborne, landing, crouch, speed to Halo 2's animation state]
  J --> K[Halo 2's animation state update, actions, entity event]
```

The step is a branch of `sim_objects::biped::update`, not a new row of
`SYSTEMS` (`crates/engine/engine/src/sim_tick.rs`), as for Halo 1
([h1-physics.md](../h1/physics.md), "How it works"). The branch takes the
place of Halo 2's movement input, movement step, airborne and walking
moves, and of the post-update's crouch, jump and landing parts (`dc5c0`,
`e24f0`, `e40d0`, `dd7d0`, `dd8e0`, `e4680`, `e4770`, `e4330`;
[object-update.md](../../engine/sim-objects/object-update.md), "Slice 7a: biped" and
"Slice 7b: biped post-physics"). The walk adds the `H3` store to its
declared write set.

### Modes

Halo 3 runs a biped through a motor: a mode byte and the tasks that mode
allows, each mode with its own update ([the research note](notes/2026-12-06-h3-bipeds-research.md#the-motor-system)).
The port keeps the mode and the rules that move between modes, and ports
each mode's movement maths. The tasks that only pick animations are not
ported: Halo 2's animation code drives the converted graph.

| Halo 3 mode | Update (**E**) | Ported in |
|---|---|---|
| ground | `0x82384920` | slice 6 (built: `h3_sim::ground`) |
| airborne | `0x82385fa0` | slice 7 |
| dead | `0x82388e48` | slice 7 (falling body until the ragdoll takes it) |
| seated, vehicle | `0x8238a308`, `0x82390550` | not ported: seats are Halo 2's |
| flying, perch, bunker, climbing, leap, posture, custom animation | see the note | not ported (AI and campaign bipeds) |

| Halo 3 task | Ported as |
|---|---|
| `biped_ground_jump` (`0x82382248`, `0x82382348`, `0x820e63c0`) | the jump launch `0x82384e48` |
| `biped_ground_dash`, `biped_airborne_dash` (`0x82385610`) | the melee dash `0x82346220`, physics mode 6 (choice 6): the strike's dash is `h3_sim::dash::lunge`, one velocity at the landed strike (Halo 3's speed formula, not the steered mode 6); the strike and the facing stay Halo 2's ([Stun, impulse and the lunge](#stun-impulse-and-the-lunge)) |
| `biped_stun` (`0x82395740`) | `h3_sim::stun::start` and `H3Store::start_stun` (the count and its jitter); the step counts it down and damps the ground change by it |
| `biped_accelerate` (`0x82396160`) | the impulse is Halo 2's damage impulse on the engine's physics; Halo 3's gates, scale and vector are not ported |
| `melee` (`0x82396a78`) | when the lunge starts; the damage stays the weapon's |

### Stun, impulse and the lunge

[The slice 10 note](notes/2026-12-06-h3-bipeds-stun-impulse-dash.md) holds
the readings. Two stuns share a word: the biped's task count (`object
+0x492`, `H3Object::stun_ticks`) and a player's movement stun (the term
`+0x390` the speed scale and the jump penalty read, its ticks `+0x394`).

| Piece | Port | Wired |
|---|---|---|
| The count: set by the task, down one a tick before the motor, its share of `stun_duration` damping the horizontal ground change (`Motion::lateral_damping`) | `h3_sim::stun::{start, count_down, fraction, damping}`, `H3Store::start_stun`, `biped::timers` | the step runs the countdown and the damping; the aftermath starts it for an EMP on a `stunned_by_emp_damage` biped (**S**: the task's real trigger is not traced) |
| A player's hit stun: the term gains `scale x stun` to `scale x maximum_stun` (at most 1), the ticks gain `stun_time` between the globals' bounds; the term clears when the ticks reach 0 | `h3_sim::stun::{hit, decay}`, `H3Store::hit_stun`, `damage::aftermath`, `biped::timers` | wired: the host's aftermath (below) applies a hit in a multiplayer match (game mode 2, **S** by consistency); the step sets `Motion::stun` and the penalty the first hit read from the globals |
| The impulse | Halo 2's damage impulse (the victim's acceleration from the damage definition) on the engine's physics, with Halo 3's numbers in the converted tags | Halo 2's, unchanged |
| The lunge and the dash | Halo 2's melee strike, facing and animation root motion, with Halo 3's dash on a landed strike: `h3_sim::dash::lunge` sets the striker's horizontal velocity toward the target at `dash::speed` (the unforced start, no delay: 1.5 times the distance a tick, at most 12 a second) when the target is within `END_DISTANCE` (5, the retail dash's end distance; the converted `weap` has no lunge range, so the range is **D**); a plain strike does not dash when `h3_secondary_flags` has `non_lunge_melee_dash_disabled` (bit 2) | wired: `WeaponStep::lunge` (`weapon_steps.rs`, `LungeIn`; the default answers no dash) through `melee_hook::lunge`, called from `sim_bridge::sim_melee` at the hit test's target point (a strike that lands, not a clang or a prevented melee), which writes the velocity to the striker's body (`+0x88`) for the next biped step; the step does not enter physics mode 6, and the steering, tracker and delay are not ported. **S**: the dash starts at the strike frame, not the wind-up, so it reads as a nudge into the target; not run in the game |

Decision (owner, 2026-12-07): close to Halo 3, not exact; Halo 2's
systems run where they exist, with Halo 3's numbers on top. Halo 2's:
the lunge's strike and the impulse (the dash on a landed strike is Halo 3's). Halo 3's: the movement stun's term, ticks,
countdown and speed scale, and the EMP's task count. Named gaps: the
task's real trigger, the dead mode (`stun::leaves_dead` is the retail
exit, unwired because our dead mode has no velocity), the Halo 3 tracker,
steering and Havok half (not ported), and the dash's real callers (the dash starts at the strike here).

### Collision

Halo 3 has no move-and-collide routine of its own (**E**). Its character
physics (`0x820e6c18`) solves a wanted velocity, hands it to the biped's
Havok rigid bodies (`0x820e8c70`), and reads the ground back from the
contact points Havok left (`0x820e7498`): a point below the feet whose
normal is within 30° of up. The speed is the playing animations' root
motion ([the research note](notes/2026-12-06-h3-bipeds-research.md#character-physics)).
Halo 2 moves a biped through its character physics (`0x001e55d0`, a guest
callout of `e24f0`) against Havok phantoms.

The port (choice 1, decided: B) keeps Halo 3's maths and puts a
`sim-collision` move where Havok's integration was, behind one trait,
`h3_sim::world::World`, as `h1_sim::world::World` does. The feel is the
match's `movement` model: `halo2` runs Halo 2's character physics,
`halo3` runs this.

| Piece | Halo 3 | Port |
|---|---|---|
| velocity solve: root motion, slope scale, acceleration limit, adhesion push | `0x820e7a38`, `0x822b19f8` | ported |
| ground from contacts | `0x820e7498` | ported (`h3_sim::contact`): the contacts reach the step through `StepHost::contacts` |
| integration and contacts | Havok's world step on the `bipd` `pill_shapes` | built: `sim_collision::pill` (a pill swept and slid over the convex hulls, its contacts); the engine host calls it and fills `StepHost::contacts` ([The engine host](#the-engine-host)) |
| about-to-land ray | `0x8209d600` in `0x82386188` | a `sim-collision` ray |
| moving ground | `0x8225a478`, `0x8209fcb8` | the ground object's velocity from Halo 2's support velocity (`109e00`, `BipedHost::step_ground_velocity`); the ground tick solves against the velocity relative to it and adds it back (`h3_sim::ground::tick`); the carry cap `0x820e81e4`/`0x820e83c0` is `h3_sim::ground::carry_cap`, applied by the tick when the host fills `Motion::ground_carry` (it does, see the gaps table) |

### Shields and damage

| Halo 2 entry | Branch for a marked victim | Halo 3 (**E**) |
|---|---|---|
| `d7b80`, the damage instance (`sim_objects::damage::instance`): its shield damage `d9110` and body damage `d8cb0` | `h3_sim::damage::apply` through `DamageStep::apply`: amount, how one hit divides between shield and body, stun, armour modifiers; one call after the notice and the section pass, for both | `0x820f43c8`: amount `0x8233a1f0`, shield `0x823396b8`, body `0x82339060`, table `0x820f5778` |
| `d82e0`, the section pass (`sim_objects::damage::apply`) | unchanged: Halo 2's section effects run on the converted information; Halo 3's section responses (`0x8233b630`) are not ported | `0x8233b630` |
| `d5de0`, the damage update (`sim_objects::damage_update`), its shield and body recharge (steps 7 to 9) | `h3_sim::damage::update` through `DamageStep::recharge`: shield and body stun countdowns and recharge; the flags, effects and replication Halo 2 keeps around them stay | `0x820dd9f0` |
| `d9640`, the report; `15ce70`, the kill credit | unchanged: the events (`sim_objects::damage`) feed medals, stats, Theater and the HUD | |
| `d6800`, depletion; `d6a70`, shield depleted | unchanged effects, called when Halo 3's maths says so (`d6a70` when the shield empties; the pending-kill flag for the update's `d6800`) | `0x823367c0` |

The seam is `sim_objects::damage_steps` (`DamageStep`, `DamageSteps`,
`branch`), built as `steps.rs` is: a game registers one step, keyed by the
`MovementModel` word, which serves a kind and claims a definition by its
format; `h3_sim::register` registers it with the movement step. Only a
biped is routed. The engine names no game: a hit crosses as a `Strike` (the
victim's fractions and stun ticks in Halo 2's body fields, the `jpt!` and
information addresses, the amount the instance carries, which of the shield
and body the instance's gates let take it, the object's flag bits the
maths reads, the hit material, the section, and `Scales`: the traits and
difficulty the engine computes), a recharge as a `Tick`, and the amount of a
record as `AmountIn` (`DamageStep::amount`, reached through
`ScaleHost::blend` in `d9b60`'s scale). The step reads its numbers from the
tag bytes the host holds (`InstanceHost::strike_tags`,
`DamageHost::recharge_tags`); a host that holds none, or a read that fails,
is a named gap and Halo 2's maths runs.

What the XEX says (the full pseudo-code is [the damage maths
note](notes/2026-12-06-h3-damage-maths.md)):

| Question | Answer (**E**) |
|---|---|
| Fused sites | five: the amount's draw `0x8233a278` and blend `0x8233a2a0`, the shield's overflow `0x82339ab8`, the two stun ticks `0x82339c4c` and `0x823393ec` (double precision); the update has one more, the section level `0x820de594`; `0x820f43c8` has none |
| Does a stopping shield pass damage to the body? | no: the body is left `amount - spill`, which is nothing when the shield holds; only a record whose byte `+0x69` is set hands the whole amount on, and a depleted shield hands on its overflow `(-shield * M0) / k` |
| Body material | the record's `+0x80`, else the information's indirect material `+0xde`; the shield's is the information's `+0xdc`; each is a `matg` material whose `general_armor` and `specific_armor` pair with the `jpt!`'s `general_damage` and `specific_damage` in the table |
| Amount versus `d9b60` | the draw, the blend and the record's multiplier are single precision and fused (Halo 2's are x87 and unfused), the spike bump `jpt +0x74` is added when the record's `+0x68` is set, and the clear-on-zero byte is `+0x69`; the owner modifier, relation or difficulty scale and the `0x820a15c0` zero come after, as in Halo 2 |
| Traits | only game mode 2 with a player: damage resistance divides (`1 / trait` between 0.0001 and 1000, zero from 1000, none when the `jpt!` ignores it), the recharge trait scales the recharge and divides the shield's stun time, the shield vitality trait is the shield's ceiling (the overshield is twice it, plus one), and the player's trait block replaces the stun times and recharge numbers |
| Difficulty | `0x820ca4e0` for units: kind 2 scales the shield's maximum, 1 the body's (neither for falling damage) and 3 the recharge; the engine computes them into `Scales` |
| `h3_damage_flags` | bit 0 `shield_depletion_is_permanent`: `0x823367c0` locks the recharge; bit 2 `ai_do_not_damage_without_player`: `0x820f4f78`, the host's owner modifier; bit 3 `health_regrows_while_dead` and bit 4 `shield_recharge_plays_only_when_empty`: the update; bit 5 `ignore_force_minimum_transfer`: `0x8233c260`; bit 1 `shield_depletion_force_hard_ping` is read by none of the routines traced |

A Halo 3 biped's instance leaves the frame's floats as the retail routines
do (`+20` what the shield took, `+24` what the hit asked of the body, `+28`
what the body lost, `+1c` what is left of the amount) and the pending-kill
flag (`+10a` bit 13) as Halo 2's body damage does for the update to deplete.

The step writes the object's body and shield fields Halo 2 keeps, so the
HUD, the network codecs and the kill credit read them as for any biped.
Halo 3's own state (stun timers, recharge phase) lives in the `H3` store.
The damage information comes from the converted `hlmt`
(`h3_convert::characters::damage_information`, written through
`objects::hlmt_root_edited`); the materials and the damage table come from
the globals sheet (`Table::read` over `matg +0x150` and `damage_table`
`+0xd0`, installed on a hit's first read by `table_in` and forgotten by
`reset_table` at a map load).

## What stays Halo 2's

| Part | Why |
|---|---|
| Control input: `UnitPart.throttle`, `desired_facing`, `desired_aim`, `control_flags` (`crates/engine/sim-objects/src/unit_part.rs`), written by `sim_players::apply` and `crates/engine/sim-ai/src/x/unit.rs` | Halo 3's input runs through its motor tasks and mixing board, tied to its animation system, which is not ported; the step reads the unit control record and nothing above it |
| Facing, aim and look (`facing_update`, `look`) | the camera, aim assist and HUD read Halo 2's fields; Halo 3's look limits are the `unit` fields the converter already copies |
| Seats: boarding, entry, exit, riding | the vehicles are Halo 2 vehicles ([vehicles.md](vehicles.md)); Halo 3's seated and vehicle modes are not ported |
| Animation | the converted `jmad` plays through Halo 2's unit animation code; the step publishes speed, airborne, landing and crouch for it |
| Network | object and unit codecs (`sim-net`) carry pose, velocity, body and shield; the `H3` store's state is replicated from the host (choice 8). Halo 3's own encoder (`0x8240cb38`) is not ported |
| Weapons, grenades, equipment | the weapons lane's conversions, run by Halo 2's code |
| Ragdoll and death | Halo 2's, on the converted physics model |

## Saves, networking and determinism

| Concern | Design |
|---|---|
| State | a `Store` of `sim-world` (the next free `kind`): per object handle the mode, ground contact, airborne and landing timers, crouch, lunge, stun and recharge state |
| `World::save` | one section, fixed little-endian layout, versioned (`h3_sim::store::VERSION`); a save without it starts Halo 3 bipeds standing with full shields. A biped's record also keeps the ground carry cap's anchor, tick and flag and a player's jump cooldown (`H3Object::{carry_anchor_bits, carry_tick, carry_kept, jump_cooldown}`) |
| `sim_hash` | covers the section |
| Arithmetic | Xenon's FPU rounds each single-precision op to f32, so the port is f32 per op; where the XEX fuses (`fmadds`, `fnmsubs`) the port uses `f32::mul_add`, which is exactly rounded on every host; square roots and reciprocal estimates through `sim-core`'s tables |
| Prediction | the step runs wherever Halo 2 runs a biped's update, a client's prediction of its own biped included |
| Clients | the `H3` store's state (mode, timers, stun, recharge) is replicated from the host, as the Halo 1 step's is (choice 8) |

## The engine host

Code: `crates/engine/sim-objects/src/biped/step_host.rs` (game-neutral), `crates/engine/sim-bridge/src/{sim_biped,tag_store,world}.rs` and `src/sim_damage_appliers/`, `src/sim_damage_update.rs` (the live hosts).

```text
dd360 (Halo 2 update)
  facing: Halo 2's unless the step owns it (MovementStep::owns_facing)
  look, animation: Halo 2's, always
  registered step under halo3?
    prepare: bipd, pill, ground contacts (hulls + rays)
    motion:  body fields -> Motion
    step:    MovementStep::step(kind, object, StepHost)
    finish:  Motion -> body, slide the pill, write position
             (Motion::placed: the step moved it; position as given, no slide)
             physics component left at rest (1c4b00, zero velocity)
  Havok world step: the component does not move
  bc5e0 (component transform): copies the component's zero velocity over +88
  dd990 (post update): the step's velocity back at +88; no crouch height, no crouch
             step, no jump update, no character physics once stepped
```

| Piece | Source |
|---|---|
| `Motion` | the object core (position, velocity, forward, up), the unit part (crouch flag bit 23, control flags bit 1 jump, crouch fraction, player, desired and current aim), the biped part (kept contact normal), the landing speed in the body tail, the unit's melee action (action `1b` of the action record at body `+0x346`: its bitmap bit at `+4`, its count, strike tick and length at `+0x32`, `+0x33`, `+0x35`, which `ea090` counts on) |
| the crouch | the step moves the crouch fraction itself and `finish` writes it; `dd990` adds Halo 2's crouch step (`dd7d0`) only for a biped no step moved this tick (`take_stepped`) |
| the melee | Halo 2's melee action strikes (`cf3d0` from `ea090`); a step that times the melee itself writes back the action's strike tick and length (`Motion::melee` out, `finish`), so the action's one strike lands on the step's tick. The Halo 1 step does ([h1 physics](../h1/physics.md), "Biped step") |
| the physics component | `step_host::finish` moves Halo 2's component to the body's new position by `object_set_position` (`b75a0`, `BipedHost::step_place`, a guest callout) after the pill's move, and hands it a zero velocity through the component sync (`1c4b00`, `BipedHost::clamp_velocity`, as the jump `e4770` hands it a launch). Havok's world step runs between the biped update and the post update, and the component transform `bc5e0` copies the component's move and velocity over the object's (`b7430`, `b7740`): a component left with the last velocity Halo 2's character physics gave it carries the biped on by it every tick (nothing pulls it down while that physics does not run), and the step reads that velocity back instead of its own |
| the step's velocity across the tick | `step_host::run` marks the object with the velocity `finish` left (`take_stepped` answers it once); the post update (`dd990`, `biped::post::update`) writes it back to the object core's `+88` first, and skips the crouch height's velocity change (`dd8e0`, `b7740`, `1c4b00`), the jump update (`e4680`: the step jumps the biped itself, and Halo 2's launch would hand the component a velocity) and the physics input and step |
| what a step asks of the host's systems | `StepHost::request` with a `steps::Request`: the biped host carries each out once, in the order asked, after `finish` has placed the move, through `BipedHost::step_request` (awaited; a step that answers unported has none carried out). The default names the request's kind once. The live host (`sim_bridge::sim_biped::BipedCalls`) runs Halo 2's own routine for each, in [the table below](#what-the-live-host-does-for-a-request) |
| a step that moves the biped itself | `Motion::placed` (Halo 1's biped move collides with the structure through the lent `StructureView`, `BipedHost::step_structure`): `finish` writes `position` and `velocity` and slides no pill; `MovementStep::owns_facing` skips Halo 2's facing update before the step |
| gravity | the world's gravity `[[0x51e9c4]]` (wu/s squared), times the step's scale |
| the pill | `sim_collision::pill` from the `bipd` radius and standing/crouching heights, feet at the origin |
| contacts and the slide | exact `step_hulls` when the host has them, and against the level's structure and objects a sphere sweep (`step_host::sweep_sphere`: each pill sphere advanced by its gap to the nearest surface, from `BipedHost::step_surface_near`, the guest sphere contact query `0x16a8e0`: an edge or a corner stops it). A host with no sweep (`step_sweeps` false) falls back to the guest `collision_query` (`0x1697c0`) rays from the sphere centres |
| the `H3` store | `sim_objects::steps::register_store` (called by `h3_sim::register`); the process holds it, an entry takes it for its ticks, and `sim-bridge`'s world attaches a proxy so save and hash see it |
| player information | `BipedHost::step_player_info`: `tag_store::h3_globals` finds the Halo 3 `matg` (cached for the map), and the host reads `run_forward`, `airborne_acceleration`, `stun_movement_penalty` and `stun_jumping_penalty` from its extension area (`matg.txt` `0x28c`, `0x2ac`, `0x2b0`, `0x2b8`). `step_host::prepare` carries them into `Motion::{air_acceleration, stun_penalty, jump_penalty}` (the penalties for a player only) and uses `run_forward` as the speed of a biped no animation drives. The same read takes Halo 2's `player_control` block (`matg +0xf0`, first element's `full_speed_multiplier` at `+0x2c`, retail 1) into `Motion::full_speed_multiplier` |
| player traits | `sim_objects::player_traits`, the one copy: Halo 2's game variant options (`variants::ext::Ext`) reach a registered step through the source `game_core::variant_ext::variant_traits` registers. Speed is the player record's `+0x19c` (`BipedHost::step_player_traits`, which the variant's speed already scales) as `Motion::full_speed`; gravity is the world's (the variant already scales it) and `Motion::player_gravity` (1) replaces the biped's own scale for a player; damage and health become the damage resistance trait (`health / damage`), shield strength the shield ceiling, through `InstanceHost::strike_scales` and `DamageHost::recharge_scales` for a victim with a player. The recharge rate trait is carried (`PlayerTraits::recharge_rate` into `Scales::recharge_rate`) but no source sets it: Halo 2's game variant has no such option, so it stays 1. The trait block's stun times (`Scales::block`) stay the definition's: Halo 2 has no per-player stun time either, and a block that repeats the definition's times is no block. Close enough to Halo 3's trait block |
| damage | `CxTags` is a `TagBytes` over the entry's memory; `strike_h3_flags` reads the model's `h3_damage_flags`; the section comes from the model's damage sections; the amount is `scale::registered_amount` |

Named gaps (each logs once, never silently neutral):

| Gap | Effect |
|---|---|
| root motion: primary and secondary channels, blended | `step_host::animation_root_motion` samples the animation block's primary and secondary channels that play through `1cbfd0` (the clip's displacement over the last animation frame, so walk, run and sneak speeds are the converted animations') and blends them by the manager's secondary weight (`+0x80`, the one the manager's blend flags read): the primary `1 - w`, the secondary `w`; a lone playing channel carries all of it, and a NaN weight reads as 0. The third channel (the override) is not sampled. A biped with no channel playing is driven at `WALK_SPEED` (3 world units a second) times the unit's throttle. No new callout (the same `1cbfd0`, once a channel). The weight's meaning is read from the manager's blend flags, not yet checked against a live converted biped |
| the airborne animation's trigger | `step_host::finish` sets the unit's airborne bit (the biped part's flag bit 2, which [`Motion::unit_airborne`] reads back) when the step leaves no ground and clears it otherwise; that Halo 2's animation state selects its airborne clip from that bit is not yet checked on a running game |
| the full-speed ramp's timing | the ramp is taken as reached (`Motion::full_speed_ramp` 1), so the factor is `h3_sim::ground::full_speed(multiplier, 1, speed trait)` with the globals' multiplier (retail 1, so the speed trait alone); the globals' seconds to start, seconds to full speed and decay rate are not read. A player's jump cooldown is kept: the host asks for one (`Motion::jump_cooldown` `Some(0)` for a player), the `H3` record keeps the count (`H3Object::jump_cooldown`, down one a tick in `timers`, 9 on a launch) and the gate reads the larger. The game's difficulty is read (`BipedHost::step_difficulty`, the game globals' short `+0x132`, into `Motion::difficulty`); a step that does not read it takes normal (1, `sim_objects::player_traits::DIFFICULTY`) |
| a `matg` with no player information | a map with no Halo 3 `matg` (`tag_store::h3_globals`) leaves the air acceleration, the stun and jump penalties at 0 and the no-animation walk at `WALK_SPEED`; logged once |
| moving ground: the ground object is Halo 2's support velocity | a biped is carried by the ground's velocity (`step_host::prepare` fills `Motion::ground_velocity`; `h3_sim::ground::tick` adds it), but the object it reads is Halo 2's support contact, which the character physics component fills; not yet checked on a vehicle roof or a lift in a running game. The carry cap (`h3_sim::ground::carry_cap`, from `0x820e81e4` and `0x820e83c0`) is fed: the host fills `Motion::ground_carry` with the position the move starts from and where the ground carries the biped in the tick (position plus the ground's velocity over a tick, since the step runs before the pill's slide, so the pill's own move is not in it), and the tick number (`BipedHost::step_tick`, the game time's `+8`). `h3_sim::biped::ground_mode` adds the anchor (the animation velocity, the input's `+0x154`) and the previous tick's (kept in `H3Object::{carry_anchor_bits, carry_tick, carry_kept}`) and caps only when the kept tick is the previous one; the flag conditions (the object's first flag word bit 2, the input's bit 2) are not read, and a host with no clock never caps |
| the sphere sweep reads `0x16a8e0` unchecked | the query's distance word is not read (the sweep takes the nearest point and measures it); the flags are the ground probe's, not checked against the query's own. Advancement is by gap, so a graze is stopped after 32 rounds at most; a host with no sweep is on rays, which miss edges and corners |
| the damage record's flags | the hit material (the record's word `+7c`, which the chain loop sets from the section's or the marker's material word) and the shield-down state (Halo 2's shield-effect flag) reach the step; the shield lock a depletion asks for is written to the shield stun timer as `0x7fff` (`instance::SHIELD_LOCK`), which neither the step's countdown nor a new stun changes. Halo 3's record flags `0x100` (skip the table) and `0x8000` (no kill) and its pass-through byte `+0x69` have no Halo 2 counterpart (Halo 2 reads its record's bit 8 as the section apply and its `+0x68` as the spike), so they stay clear; the body's object flags beyond the shield-down state (shield locked, invulnerable) stay clear |
| the aftermath: the globals' stun penalty is learned from the first stunning hit; a hit on a biped not yet in the `H3` store is dropped | `damage_steps::DamageStep::aftermath` runs from `damage::instance` through `InstanceHost::strike_aftermath` (sim-bridge `InstanceCalls`), with the `H3` store and the random word |

### What the live host does for a request

`BipedCalls::step_request` (`crates/engine/sim-bridge/src/sim_biped.rs`).
"Falling element" is the game globals' falling damage element,
`[[matg] + 0x144]` (block `+0x140`; its references at `+0x10` and `+0x24`,
`tag-defs-data/defs/matg.txt`). Network mode 4 is `[game globals + 0xc]`.

| Request | Halo 2's routine | Notes |
|---|---|---|
| `ContactEffect { effect, contact }` | `e4d90` (`sim_objects::biped::impact`) with marker slot `contact`, kind `effect`, weight 1 | the definition's material effects (`obje +0x54`) at kind `effect`; Halo 1's foot kinds 0 to 5 keep their index in the converted `foot` (`h1_objects::rebuild::FOOT_KINDS`). `e4d90` acts only for a biped whose state byte (`+0x3dc`) is 1; a slot past the definition's marker list (`+0x2f8`) plays at the object's position |
| `ExitSeat`, `Eject` | action `1e` through `e68c0` (`biped::state::action`), the exit the biped update's seat timer raises | not in network mode 4. Halo 2 has no separate ejection here: both take the plain exit |
| `Remove` | `object_delete` `b8540` | marks the object deleted and unlinks it; the slot stays live for the rest of the update, as when `e3700` deletes a fallen biped. Not in network mode 4 |
| `FallingDamage { scale }` | the damage packet (`d6660`, `d66d0`, `d7b80`) of the falling element's falling damage (`+0x14`, the effect `dbfb0` sends), with the packet's share `+0x54` set to `scale` | `d9b60` weighs the damage's range against its lower bound by the share (`d6660` leaves 1). Not in network mode 4, nor when the element names no effect |
| `TerminalDamage` | the same packet of the falling element's distance damage (`+0x28`), whole | the effect and packet `dd990` and `e3700` send. Not in network mode 4 |

## Tests

There is no Halo 3 oracle: the recompiler runs x86, not PowerPC. The port
is checked by formulas and by runs.

| Tier | What | Where |
|---|---|---|
| Formula | each mode's maths against the closed form of its tag numbers: ground speed is the root motion × 30 × the slope scale; the change per tick is at most `dt × 4.8` plus the braking boost; the adhesion push within its bounds; the slope scale curve between the falloff and cutoff angles; jump apex `v² / (2 g)` and air time `2 v / g` with `jump_velocity` v and Halo 3's gravity g (`3.2087`); landing class and landing ticks by the soft and hard velocities; shield and body stun then recharge reaching full in their recharge times; a hit split between shield and body by Halo 3's rule | `h3-sim/tests/`, synthetic numbers; a disc tier reads the numbers from `disc/halo3.iso` at test time and commits none |
| Layout | `h3-map` reads every `bipd` of the multiplayer maps byte for byte through `bipd.txt`; the converted `bipd` keeps every retail byte of the template outside the written fields; a retail Halo 2 `bipd` round trips at `0x314` | `h3-map` and `h3-convert` tests |
| Branch | an unmarked biped's update, and a marked one's under `movement: halo2`, is byte-equal to today's over a recorded tick series; under `halo3` a marked one never calls `dc5c0`, `e24f0` or `1e55d0`; a marked one without the extension logs its gap once and runs Halo 2's update | `sim-objects` tests |
| Save | save, load, run 600 ticks: `sim.hashes` equal | `h3-sim` tests |
| Run | on Guardian under the `halo3` sandbox, headless: `sim.spawn` the Spartan; `input.pad` forward for 90 ticks with `session.step`, `world.object` per tick: speed curve against the formula; jump: apex and air time; crouch; a slope; `probe.hit` with a known projectile: body and shield before and after, then 300 ticks of `world.object` for the recharge; the same script on a Halo 2 player: unchanged | `h2 agent`, a script under `scripts/` |

A run that steps input and reads the object per tick is wanted again
(Halo 1 parity has the same need), so slice 11 adds `probe.move` to the
agent API: a control series in, the trajectory and ground state out.

### Footsteps and landings

The Spartan's and the Elite's `material_effects` (`foot`) convert as a Halo 2 `foot` (`arsenal::Cx::foot`, through `convert_refs`; `characters::convert_player_with` takes the sound sink) and the `bipd` names it in `unit.obje.material_effects` in place of the template's (`BipedSource.foot`, `characters::spartan_biped`). Each element of Halo 3's `effects` (a kind: footstep, landing and so on) becomes the Halo 2 kind of the same index; its `sounds` entries (a `snd!`, stored through `ItemSounds`) and `effects` entries (an `effe`, with its secondary) are written by Halo 2 global material, name and index. The kinds are matched by index: Halo 2's are 0 walk, 1 run, 3 shuffle, 4 jump, and Halo 3's order is assumed the same, so a Halo 3 kind Halo 2's code never asks for is silent. A material with no Halo 2 name, a sound that is not stored, an effect with no part Halo 2 plays and a tag of another group are named losses; a `foot` with nothing Halo 2 plays is not written and the template's stand.

## Rules and limits

- Under `movement: halo3`, a biped with Halo 3's data never runs Halo 2's
  movement maths or Halo 2's shield and damage split. One without it runs
  Halo 2's update after a named gap, logged once per definition and listed
  by `check.run` (**Design**).
- The step runs at the 30 Hz tick; Halo 3's tag values are per second and
  its tick is 30 Hz (**S**).
- No executable constant is typed in beyond the named constants the port
  needs; reference numbers stay on the owner's disc.
- Player traits come from rules scripts and apply on top of the Halo 3
  numbers, at the points Halo 3's maths reads its own traits (choice 7).

## Risks

| Risk | Guard |
|---|---|
| A routine is read as the wrong role | slice 1 confirmed each mode update by its build and commit calls; the walk from the object update to the slot is not traced ([the note](notes/2026-12-06-h3-bipeds-research.md#not-traced)) |
| Halo 3's ground rule reads Havok's contact points; a `sim-collision` move reports different contacts | the run tier on slopes, steps and walls; formula tests on the ground rule |
| The speed is the converted animations' root motion: a conversion that loses it stops the biped | the run tier's speed curve against the root motion of the converted `jmad` |
| Reciprocal square root estimates (`frsqrte`) differ from any host's | `sim-core` tables; formula tests with a tolerance where the XEX uses an estimate |
| The converted graph's state machine expects Halo 2's movement cadence | the step publishes Halo 2's state fields; the run tier watches landing and crouch transitions |

## Open choices

All decided by the owner (2026-12-06).

| # | Choice | Options | Decided |
|---|---|---|---|
| - | Which step a biped runs | the definition alone; or the match's movement model | the sandbox's `movement` field ([Which objects](#which-objects)) |
| 1 | Who moves and collides | A: Halo 3 maths into Halo 2's character physics. B: port Halo 3's over `sim-collision` | B, with the `movement` field choosing Halo 2's or Halo 3's feel |
| 2 | Where Halo 3's global numbers live (`matg` player information, player control, falling damage, damage table; damage information goes in Halo 2's `hlmt +0x60`, which has it) | where Halo 3 keeps them: the sandbox's globals sheet and an `hlmt` extension for the flag bits Halo 2 lacks; or the `bipd` extension (per biped) | a: the globals sheet and the `hlmt` extension |
| 3 | Damage maths for mixed fights | the victim's format alone; or the weapon's damage effect too, with a `jpt!` extension for Halo 3 fields | b: the weapon's `jpt!` counts, through the `jpt!` extension |
| 4 | Fused multiply-adds | follow the XEX (`mul_add` where it fuses); or plain f32 ops | a: `mul_add` where Halo 3 fuses |
| 5 | Modes in scope | ground, airborne, dead (the multiplayer bipeds); or also climbing, flying, perch and leap for later AI bipeds | a: ground, airborne, dead |
| 6 | Melee lunge | port Halo 3's dash; or keep Halo 2's lunge | a: port Halo 3's dash |
| 7 | Player traits and variant options on Halo 3 bipeds | applied on top; or ignored | traits from rules scripts, on top |
| 8 | Halo 3-only state on clients | derived locally; or replicated from the host, as the Halo 1 step's is | replicated from the host |
| 9 | Animation fields (`bipd +0x4b0..+0x4dc`: ground normal damping, root offset, foot roll, pivot) | carried in the extension now; or left out until the animation port needs them | a: carried |

## Not verified

From [the research note](notes/2026-12-06-h3-bipeds-research.md#not-traced):

- The walk from the object update to each mode's slot.
- The writer of the air acceleration and of the gravity the build passes;
  that `gravity_scale` 0 means 1.
- Death by landing speed and falling damage maths.
- The slope scale's compare order, and the hard landing's `x = v`, against
  the disassembly.
- Slice 6: the steep case and the moving-ground cap; the pivot and
  no-animation turn of `0x82383248`. The animation velocity's ×30 is
  `0x822faf30` (`rate × 30`), read ([slice 7 note](notes/2026-12-06-h3-bipeds-air-and-dead.md#findings-that-change-earlier-pages)); the same note
  finds the speed scale applied twice (`h3_sim::ground` and `h3_sim::air` do so).
- Slice 7: the dead mode's velocity (the physics model's), the airborne
  facing `0x823857a8` and the about-to-land ray `0x82386188`, the player
  jump hook's inputs, the writer of `object +0x491`'s decrement, the
  damage responses of jump and landing.
- Slice 8: the writer of the input's `+0x90` (the ground normal the solve
  reads, which the contact choice measures against: the chosen contact's
  normal is not stored by `0x820e7498`); the ground-loss count's site
  (`+0x1d`, `+0x4c0` bit 1); the steep case.
- That `biped_flags_2` and Halo 2's `bipd +0x264` share bits.
- That Halo 2's animation code plays the converted graph well from the
  step's outputs.
- That Halo 2's `+0x140` falling block and `+0xd0` damage table mean what
  Halo 3's `falling_damage` distances, speeds and `damage_table` do (their
  numbers match on `shared.map`; the field names are Halo 1's).
- That Halo 2's `bipd` flag bits 9 to 11 are Halo 3's 8 to 10 by name only.
- The live host's requests ([the table](#what-the-live-host-does-for-a-request)),
  none run in a game: that a stepped Halo 1 biped's state byte `+0x3dc` is
  1 so `e4d90` plays its contact effects; that Halo 1's falling damage
  `scale` means what Halo 2's packet share `+0x54` does; that action
  `1f`, whose handler takes the unit out with `ea8e0`'s byte 1, is not
  Halo 2's ejection.
- The damage routines not ported: the shield-damaged and depleted effects
  (`0x823367c0`, `0x82233e08`), the shield vampirism trait (`+0x2d2`), the
  section responses (`0x8233b630`) and the owner's modifier (`0x820f4f78`);
  the impulse is Halo 2's; the sections' regrowth is `update::section_decay`,
  which the host's section step does not yet call.
- That the `matg` table of a converted map reads as the XEX's: the strides
  (`0xc`, `0x10`, `0x8`) and the search are the XEX's, and Assembly's retail
  Halo 2 plugin (`Plugins/Halo2/matg.xml`) names `damage_table`,
  `damage_groups` and `armor_modifiers` at `0xd0`, `0x0` and `0x4`; no
  retail byte read of a Halo 3 `matg` has been made, and the XEX reads the
  table at `+0xd8` of the loaded globals where Halo 3's plugin has `0xd4`.

## Related

- [h1-physics.md](../h1/physics.md) (the same route for Halo 1), [sim-rewrite.md](../../engine/sim-rewrite.md), [sim-world-design.md](../../engine/sim-world/sim-world-design.md)
- [object-update.md](../../engine/sim-objects/object-update.md), [object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md) (the Halo 2 updates this branches from)
- [animation.md](animation.md), [vehicles.md](vehicles.md), [sandbox-audit.md](sandbox-audit.md), [import.md](import.md)
- [tag-definitions.md](../../formats/tags/tag-definitions.md), [havok-runtime.md](../../engine/sim-havok/havok-runtime.md) (Halo 2's biped shape)
- [notes/2026-12-06-h3-bipeds-research.md](notes/2026-12-06-h3-bipeds-research.md)

## Slices

Each slice is one lane. Accept is the test named, plus `cargo xtask test
-p <crates>`. Sizes are Rust lines with tests.

| # | Slice | Ports and accept | Needs | Size |
|---|---|---|---|---|
| 0 | Format marker | the `bipd·h3` header marker (another lane) | - | - |
| 1 | XEX map | done: [the research note](notes/2026-12-06-h3-bipeds-research.md#mode-updates) (mode updates, character physics, jump, landing, crouch, dash, damage, `jpt!` fields, fused operations, retail data) | - | research |
| 2 | Halo 3 layouts | done: `h3-map` `bipd.txt`, `hlmt.txt` and the `matg` player blocks from the retail plugins; `h3_map::biped` (`Biped`, `DamageInformation`, `Globals`); round trips on Guardian and the retail values read on every multiplayer map (`biped_tests`, disc tier) | - | ~300 |
| 3 | `bipd` extension | done: `bipd` `retail=0x314`, `hlmt` `retail=0xfc` and `jpt!` `retail=0xc8` with `beside=`; `sim-tags` records `Bipd`, `Hlmt`, `Jpt`; tests: a retail tag round trips, an extended one reads its extension, an unmarked one never reads past retail (`tags` `defs/tests.rs`, `sim-tags` `tests.rs`) | 2 | ~250 |
| 4 | Converter | done: `spartan_biped` writes Halo 3's numbers to the retail fields and the extension (`biped_numbers`), the `hlmt` damage information (`damage_information`), the melee `jpt!` and body materials, in Halo 3's format; `jpt!` conversion carries stun, flags 11 and 16 to 22, custom response label and area spike; the `matg` sheet (`player_globals`) and its extension; `CONVERTER` 66; tests in `characters_tests`, `player_globals_tests`, `arsenal_tests`, `defs/tests.rs`, disc test `disc_both_bipeds_carry_the_retail_numbers` | 0, 3 | ~450 |
| 5 | System shell | built: `h3-sim` crate, the `MovementModel` at game start (`sim_objects::movement`, the sandbox `movement` field), marker lookup at creation (`h3_sim::lookup`, which the registered step claims by), the gap log, the `H3` store (`h3_sim::store::KIND`, save and hash), the branch (`sim_objects::steps::MovementSteps`, filled by `h3_sim::register` at startup) calling an empty step that answers `Unported`; an unmarked biped is byte-equal under every model (`biped/update.rs` tests). The `H3` store is held by the engine host ([The engine host](#the-engine-host)). Open: the rules capability that calls `movement::rules_override`, the gap list in `check.run` | 0 | ~350 |
| 6 | Ground mode | built: `h3_sim::ground` (the ground solve `0x820e7a38` on the flat-ground path with the acceleration limit, the normaliser, the slope scale, the adhesion push, the speed scale and the crouch step, each fused operation placed by the disassembly, [the note](notes/2026-12-06-h3-bipeds-ground-solve.md)) and `h3_sim::biped::step_with`; the seam widened to `MovementStep::step(kind, object, &mut dyn StepHost)` with `sim_objects::steps::{Motion, StepHost}` (the host's world store, the object's motion record and `bipd`; `BipedHost::step_*` default to none); formula tests in `ground_tests`. Not ported, each a named `Unported`: the steep-ground case (normal's vertical part at or below `0.001`, with `climb_inflection_angle`), a ground biped with no contact (slice 8); the moving-ground carry cap is ported (`ground::carry_cap`) and waits for the host's vectors. Turning stays Halo 2's facing: `0x82383248` picks pivot animations and turns a biped with `turns_without_animating`. The host fills `Motion` and the `H3` store ([The engine host](#the-engine-host)); root motion is the playing animations' blend (`step_host::animation_root_motion`), with the constant walk as the fallback. | 1, 5 | ~700 |
| 7 | Airborne, jump, landing, dead | built: `h3_sim::air` (the airborne branch of `0x820e7a38`, the jump gate `0x82385110` and launch `0x82384e48`, the landing classes `0x82385230`, leaving the ground `0x82385420` with `airborne_reaction_time_scale`, `gravity_scale` `0x823463c0`, the dead counters and falling test `0x82388e48`, `0x82389ea0`), `biped::{enter_ground, enter_airborne}` and the airborne and landing branches of `step_with`; the seam's `Motion` gains `air_acceleration`, `unit_airborne`, `landing_speed`, `landing_forced`; the state gains `landing_kind`; formula tests in `air_tests`, [the note](notes/2026-12-06-h3-bipeds-air-and-dead.md). Not ported, each a named `Unported` or a stated gap: the dead mode's velocity (`biped::DEAD_VELOCITY`), an airborne tick with no gravity from the host (`air::NO_GRAVITY`), the airborne facing, the about-to-land ray. The host fills `air_acceleration`, `gravity` (world gravity times the scale, `air::gravity`) and the landing speed from the move, and the ground tick calls the mode changes ([The engine host](#the-engine-host)) | 6 | ~600 |
| 8 | Collision | built: `h3_sim::contact` (`ground_from_contacts` `0x820e7498`: a point below `radius + origin.z - 0.001` with the most aligned normal above cos 30°, the skip flag, strict compares, three fused sites), `biped::step_contacts` (the ground normal from the contacts or the kept one; the ground mode's transitions in `0x82385508`'s order: landing, `air::jump_gate` and `air::launch`, `air::leaves_ground`), the state's `since_jump` and `no_ground_ticks` (the `H3` section is version 2), `sim_objects::steps::{Contact, Contacts, StepHost::contacts}` and the `Motion` fields the transitions read (`jump_held`, `jump_cooldown`, `up`, `jump_penalty`, `jump_hook`, `jump_assist`, `fixed_velocity`, `physics_ground`), `sim_collision::pill` (a pill's sweep, slide and contacts over `hulls`; faces exact, edges and corners not); formula tests and pill sweeps over a synthetic floor, slope and step in `collision_tests` and `pill`, [the note](notes/2026-12-06-h3-bipeds-collision.md). Not ported, each a named `Unported` or a stated gap: the steep case (`ground::STEEP`), a ground biped with no normal kept (`biped::NO_CONTACT`), the writer of the input's `+0x90` (the port keeps the picked contact's normal there; unsettled). The engine host builds the `Pill` from the `bipd`, slides it and fills `contacts` and `Motion` ([The engine host](#the-engine-host)) | 7 | ~1200 |
| 9 | Shields and damage | built, each number from the XEX ([damage maths note](notes/2026-12-06-h3-damage-maths.md)): `h3_sim::damage::{amount, apply, update}` (`numbers.rs` reads `Info`, `Effect`, the materials and the `Table`, with its reader over `matg`; `Halo3Damage` is the registered `DamageStep`), the seam `sim_objects::damage_steps` and the branches (`damage::instance`, `damage_update::update`, the amount through `ScaleHost::blend`); formula tests against hand-worked values (`h3-sim` `damage/tests.rs`), dispatch tests with a fake registered step (`instance/tests.rs`, `damage_update/tests.rs`). `sim-bridge`'s live hosts answer `strike_tags`, `recharge_tags`, `recharge_definition` and `blend` from the guest tag index and fill `Strike` (the model's damage flags, the section) and the amount ([The engine host](#the-engine-host)). Open: the record flags (neutral, named gap; the hit material and the shield lock are read and written, the traits filled, difficulty 1, [The engine host](#the-engine-host)), the effects and responses listed under Not verified, the `probe.hit` run | 1, 4, 5 | ~700 |
| 10 | Stun, impulse, lunge | built, each from the XEX ([the note](notes/2026-12-06-h3-bipeds-stun-impulse-dash.md)): `h3_sim::stun` (the `biped_stun` count and jitter, its countdown and damping of the ground change in `biped::step_mode`, a player's hit stun, `H3Store::start_stun`), `h3_sim::dash` (the dash speed, the speed cap and the lunge; the start, tick budget, delay, end test and end limit formulas nothing called are deleted, as is the impulse's); the `jpt!` effect carries `stun_time`; formula tests in `stun_tests`, `dash_tests`. Wired through the aftermath seam: the hit stun and its decay; the impulse is Halo 2's and the lunge is Halo 2's strike with Halo 3's dash velocity on a landed strike (`dash::lunge`, `dash_tests`, `melee_tests`, `sim_melee` tests; owner, 2026-12-07). Not done, each named: Halo 3's tracker, steering and Havok half (not ported), the task's trigger, the dead mode's exit | 7 | ~450 |
| 11 | Agent API `probe.move` | built: `probe.move` (a pad script in, a trajectory out, `crates/extensions/agent/src/probe/mod.rs`) now also returns the movement model, per-row `store` (the `H3` state through `sim_objects::steps::{register_report, store_reports}`, registered by `h3_sim::report`; a new field of `H3Object` is added at the end of `report::fields`) and `gaps` (`movement::gaps()` and the new `sim_objects::steps::unported()`, which `ran` fills and a game start empties); tests: `report` (`h3-sim`), `steps` (`a_registered_report_...`, `an_unported_answer_...`), `probe` (`store_fields_...`, `move_result_...`); [agent-api.md](../../extensions/agent/agent-api.md). Slice 10 adds its stun and impulse fields to `report::fields`. Open: the host-level gaps in [The engine host](#the-engine-host) log once but are not in `gaps.unported` | - | ~300 |
| 12 | Runs and docs | the run tier script on Guardian; [animation.md](animation.md) and [sandbox-audit.md](sandbox-audit.md) lose the "Halo 2's player's" losses | 8, 9, 11 | ~150 |
