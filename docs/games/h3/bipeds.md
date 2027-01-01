# Halo 3 bipeds

Status: Design; slice 1 (the XEX map), slice 2 (the Halo 3 layouts), slice 3 (the `bipd`, `hlmt` and `jpt!` extensions and their `sim-tags` readers), slice 4 (the converter), slice 5 (the system shell: `h3-sim`, the registered `MovementStep` and the engine's dispatch), slice 6 (the ground mode), slice 7 (the airborne mode, the jump, the landing classes, the dead mode's counters), slice 8 (collision: the ground rule over a move's contacts, the jump and leave transitions), slice 9 (shields and damage: Halo 2's own damage on Halo 3's numbers, and the hit's aftermath), slice 10 (stun and the lunge) and slice 11 (`probe.move`) are built. A marked biped runs the movement step under `halo3`: the engine host fills its motion and contacts and writes the result back ([The engine host](#the-engine-host)); any other marked biped logs a named gap and runs Halo 2's update, and the Spartan and the Elite convert over Halo 2's player bipeds with Halo 3's numbers in their retail fields and extension, run Halo 2's update on them (their hits and recharge run Halo 2's damage on Halo 3's numbers, [Shields and damage](#shields-and-damage)), and carry the `bipd·h3`, `hlmt·h3` and `jpt!·h3` markers ([animation.md](animation.md), "The Spartan"). The slices at the end are the build order.
Code: `crates/games/h3-sim/` (the system: `lookup.rs`, `state.rs`, `store.rs`, `seam.rs` with `register`, `biped.rs`, `ground.rs`, `air.rs`, `contact.rs`), `crates/engine/sim-objects/src/{movement,steps}.rs` (the model, the dispatch and the `MovementStep` seam it asks, [multi-game.md](../../dev/multi-game.md)), `crates/games/h3-sim/src/hit.rs` (the hit's aftermath), `crates/engine/sim-objects/src/damage_steps.rs` (its seam), `crates/engine/sim-objects/src/biped/update.rs` and `src/damage/instance.rs` (the branches), `crates/tools/workspace/src/sandbox_globals.rs` (`merge_damage_table`), `crates/formats/tag-defs-data/defs/unit.txt`, `hlmt.txt` and `jpt_.txt` (the extensions), `crates/engine/sim-tags/src/generated.rs` (their readers), `crates/games/h3-map/src/defs/bipd.txt`, `hlmt.txt`, `matg.txt` and `src/biped.rs` (Halo 3's layouts and their readers), `crates/games/h3-convert/src/characters.rs` (`spartan_biped`, `biped_numbers`, `damage_information`, the writers), `src/player_globals.rs` (the `matg` sheet), `src/arsenal.rs` (`damage`, the `jpt!` writer), `crates/formats/tag-defs-data/defs/matg.txt` (its extension). Tests: `crates/games/h3-sim/tests/`.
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
 damage instance ────────────────────────────────────────────────────────────► Halo 2's damage (d7b80)
                                                                                 └─ victim bipd·h3 ─► h3_sim::hit (aftermath)
```

The Rust simulation uses movement equations from the Xbox 360 `default.xex`.
Under Halo 3's rules a marked biped uses its own shield and damage values
on any map. Its movement step runs under Halo 3's
[physics](../h1/physics.md#one-physics-for-the-match): the level's own on a Halo 3 level, or Halo 3 picked by hand. Halo 2 handles damage calculations, input, seats, animation,
networking and the HUD.

## Which objects

The match and object format [select the movement step](../h1/physics.md#which-objects).

| Step | Rule |
|---|---|
| Movement model | the sandbox's `movement` field (`halo1`, `halo2`, `halo3`; Halo 2's when the file names none; a mix takes its physics axis's), carried in the image entry and read at each game start (`loaded_map::republish`, `tag_store::start_movement`) into the match's `MovementModel`; a rules capability may override it before the first tick (`movement::rules_override`; the first dispatch seals it) |
| Movement data | `Halo3Movement::globals` resolves the converter's `matg` fields by name. At map activation `tag_store::start_movement` snapshots the row for bot navigation (jump velocity and gravity scale) and the biped fallback (`BipedHost::step_match_movement`, `MovementTable::applied_to`). Edits apply to both on the next load. Separate player information stays live. |
| Dispatch | one, in `sim-objects`: a biped or vehicle resolves the model; with that game's data it runs that game's step every tick and Halo 2's update is skipped |
| Halo 3's data | the `bipd·h3` format marker and the `bipd` extension. With `bipeds=halo2` and `physics=halo3`, the Spartan keeps Halo 2’s appearance and collision shape and moves like a Halo 3 Spartan. |
| Without the data | a biped takes the match's numbers: the movement table the match's Halo 3 globals carry (`h3_biped_movement`, the Spartan's numbers), so Halo 2's Spartan moves by Halo 3's under `halo3` (below). With no table, `check.run` lists a gap once per definition and Halo 2’s update runs |
| Shields and damage | the match's rules (`movement::model`) and the victim's data pick Halo 3's maths; the weapon's `jpt!` extension supplies Halo 3's damage fields (choice 3) |
| Vehicles, weapons, projectiles, items from Halo 3 | Halo 2's update ([vehicles.md](vehicles.md)); not this system |

Under Halo 3's physics Halo 2's update moves a Halo 3 vehicle on the converted
fields, and the Hornet and the Chopper have their own behaviours on top
(`vehicle_behaviour`, [vehicles.md](vehicles.md)).

The converter marks the multiplayer Spartan (`mp_masterchief`) and Elite (`mp_elite`). Under `movement: halo2` they use Halo 2's update on their retail fields. Under `halo3` they use Halo 3's movement step.

## Campaign characters

`h3_convert::characters::ai::sierra` converts the opening allies from `010_jungle` into `char` tags. It reads an exported Halo 2 character at each exact unprefixed key and writes the corresponding `halo3\` key. It requires the converted bipeds and returns all characters together.

| Characters | Source biped under `objects\characters\` | Parent |
|---|---|---|
| `marine`, `marine_sgt`, `marine_johnson` | `marine\marine` | `ai\generic` for Marine, `marine` for the others |
| `marine_female` | `marine\marine_female\marine_female` | `marine` |
| `dervish` | `dervish\dervish_ai` | `elite` |
| `elite`, `elite_major` | `elite\elite` | `ai\generic` for Elite, `elite` for Major |
| `ai\generic`: also how each vehicle is driven (`+0x198`, 0xd0 a row, Halo 2's numbers by name), the style of a Halo 2 vehicle kept: the Chopper's is the Ghost's, the Mongoose's and Prowler's the Warthog's, the Hornet's the Banshee's | none | none |

The converter checks each parent and promotion link, including the Elite’s promotion back to `elite_major`. It checks variant names and indices against the biped’s source `hlmt` and carries a single voice designator when present. General, vitality, placement, perception, look and ready rows follow the source, including empty blocks that inherit from the parent. The surprise distance moves from `+0x28` to `+0x30`, while matching template rows keep the three Halo 2 perception times because Halo 3 only supplies one.

`characters/actor_colours.rs` copies named AI colour palettes from `bipd +0xd4` to Halo 2’s `unit.obje.change_colors` at `+0xac`. The [object shader](material-inputs.md#change-colours) receives the Brute’s two channels of twelve ranks and the Jackal’s three channels of minor and major colours. Each channel keeps its permutation order, names, weights and RGB bounds. Players and actors without named permutations keep their template channels.

`ai::warehouse_carrier` and `ai::lakebed` read Floodgate's carrier, combat forms and Stalker from `050_floodvoi`. The carrier has its own biped and inherits from `ai\generic`. Each graph requires the matching exported units from this mission. The carrier and lakebed graphs can succeed independently.

`ai::summit` reads the human, Brute and Elite Flood combat forms and the Stalker from `120_halo`. The shielded Elite shares the Elite biped and keeps its promotion link. The unitless Pure Form supplies the Flood actor class for the Stalker. The converter records the missing Stalker class and transformations as a loss.

`ai::control_room` reads Johnson, the Arbiter, the Elite promotion pair and both Monitor roles, including `monitor_combat` with its Monitor parent and model variant one. Johnson's boss biped uses the Marine model's `johnson_dead` variant at index 35 and inherits Johnson's style and vitality. The Monitor uses its own model, collision and animation graph, with a single rigid body and no joints for its one solid shell. Its Halo 3 Guilty team maps to the Halo 2 Monitor's Sentinel team, whose allegiance changes in the encounter.

The Jackal keeps its minor, shieldless, sniper and major variants in source order, with the authored shield permutations on minors and majors. Halo 2 cannot express the unshielded condition on the inactive permutation. The importer reports and omits that visual transition so it cannot hide a shield at spawn.

`ai::storm` reads both Marine models and the Jackal, Grunt and Brute promotion graphs from `040_voi`.
`ai::grunt_camp` extends the Grunt and Brute graphs from `ai::jungle_walk` with a captain that promotes to the existing major and with the Jackal, its major and its sniper variant. Path A reuses this graph and the Marine sergeant from Chief’s Crater. The importer uses major or captain behaviour tables for unmatched ranks, records the captain’s grenade restriction and retains the rank-specific Brute armour, variants and states.

Halo 2 supplies styles and the other behaviour tables, including combat. The conversion reports losses for unmapped settings, including hero and revival behaviour, multiple voice choices and activity objects. The character tags alone do not activate squads.

## Data read from Halo 3

The converter reads Halo 3 tags through `h3-map`. It writes compatible
values to Halo 2’s retail fields and keeps extra fields in the `bipd`
extension. See [the research note](notes/2026-12-06-h3-bipeds-research.md#halo-3-tag-fields).

| Halo 3 source | Fields the system reads | Lands in |
|---|---|---|
| `bipd +0x30` and `+0xd4` | default variant and [actor colours](material-inputs.md#change-colours) | retail `obje.default_variant` and `obje.change_colors` for actors with named colour permutations |
| `bipd` biped part `+0x30c..+0x37c` | turning speeds and threshold, `biped_flags`, jump velocity, soft and hard landing times and velocities, death landing velocity, stun duration, crouch transition time and velocity | retail `bipd +0x1ec..+0x250` |
| `bipd +0x338..+0x358` | standing and crouching eye heights (0.62 and 0.45 world units for both multiplayer bipeds), crouch transition time, camera interpolation angles, movement scales and exclusion distance | retail `+0x218..+0x238`. On foot, `0xcafc0` interpolates the heights by the crouch fraction at unit `+0x2c4` and applies the unit scale at `+0xa0` |
| `bipd` character physics `+0x38c..+0x3fc` | `biped_flags_2`, standing and crouching height, radius, mass, living and dead materials, slope angles with their cosines and sines, uphill and downhill scales | retail `+0x264..+0x2c8`; flag bits Halo 2 lacks to the extension |
| `bipd +0x400..+0x40c` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | extension |
| `bipd +0x410..+0x438` | bank, pitch ratio, maximum and sidestep velocity, acceleration, deceleration, angular velocity and acceleration, crouch velocity modifier | retail `+0x2cc..+0x2f4` |
| `bipd +0x43c` | `flying_flags` | extension |
| `unit` | stunned movement threshold, melee damage references (per hit, lunge, landing) | retail: Halo 2's `unit` has each (`stunned_movement_threshold` at `+0x128`) |
| `hlmt +0x88` `new_damage_info` | maximum body and shield vitality, minimum stun damage, stun and recharge times, recharge fraction, shield damaged threshold, damage sections, recharge velocities | retail: Halo 2's `new_damage_info` (`hlmt +0x60`) has each under the same name; the flag bits Halo 2 lacks go to the `hlmt` extension (choice 2) |
| `matg +0x158` `player_information` | stun movement penalty (`+0x34`), the jump's penalty (`+0x38`), stun time bounds; the walking, running and sneaking speeds are carried but not read on the player's path (root motion sets the speed) | the globals sheet's `matg` extension (choice 2) |
| `matg +0x158` `player_information` | first-person idle time bounds (`+0x48`) and skip fraction (`+0x50`) | the sheet and the level's Halo 2 `player_information` block at `+0x94` and `+0x9c` |
| `matg +0x104` `player_control` | the full-speed ramp (`seconds_to_start`, `seconds_to_full_speed`, `decay_rate`, `full_speed_multiplier`) | the globals sheet: Halo 2's `player_control` fields of the same names |
| `matg +0x170` `falling_damage` | the jumping, soft and hard landing and distance damage references, distances and velocities | the globals sheet: distances and the three fall speeds in Halo 2's `+0x140` block (`harmful_falling_distance`, `maximum_falling_distance`, the floats at `+0x5c`), the six damage effects in the `matg` extension |
| `matg +0xd4` `damage_table` | armour modifiers by damage group (two tables, the second for a game variant flag) | the globals sheet: Halo 2's `+0xd0` damage table (tables, groups, armour modifiers) |
| `jpt!` | the named `flags`, `stun`, `maximum_stun`, `custom_response_label`, spike radius and bump, forward and outward velocity | retail: `damage_flags` (the bits both games have), `stun` and `maximum_stun` (`+0x34`, `+0x38`), `forward_velocity` to `outward_exponent`; the `jpt!` extension for the rest (choice 3) |
| `weap +0x354..+0x35c` | magnetism angle, range, falloff: the aim assist's pull (its flag is `magnitizes_only_when_zoomed`) | the converted `weap`'s `aim_magnetism_angle` and `aim_magnetism_range` (`+0x210`, `+0x214`); Halo 2's melee `magnetism_*` (`+0x19c`) stays at its default, and the falloff has no field |
| `hlmt +0x94` `targets` | the aim-assist points of a unit or vehicle: marker, size, cone angle, damage section, relevance, lock-on flags and distance | Halo 2's `hlmt +0x68` `targets` (`characters::model_targets`): marker, radius, cone angle, weight and distance as they are; flag bits 0 to 4 (human tracking, plasma tracking, headshot, vulnerable, always plasma tracking; the same bits in both games); a damage section kept when the converted model has it; variant -1; a target whose marker the converted model lacks is left out and named |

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
| `0x360..0x39c` | `h3_water_flags` (bit 0 `buoyant`), `water_density`, `water_drag`, `water_box_min`, `water_box_max`, `water_center_of_mass`, `water_mass`: the biped's buoyancy values ([objects.md](objects.md), "Buoyancy"), read by `h3_sim::water` | `height_standing` |

The root is `0x39c` long. Angles are radians, shown as degrees. Halo 3's
melee damage references have Halo 2 fields of the same names
(`melee_damage`, `landing_melee_damage`, ...), so they take the retail
bytes and the extension has none.

A melee slot Halo 3 leaves empty (the multiplayer Spartan's `melee_damage`, `landing_melee_damage` and `flurry_melee_damage`) is written empty over the template's, named in the losses: Halo 2's hit test (`0xcf3d0`) falls back to the unit's `melee_damage` when the held weapon names no blow, so a Halo 2 melee would otherwise land from a Mongoose or Ghost seat, where Halo 3 lands none. The same holds for the stunned movement
threshold (Halo 3 `unit +0x194`, Halo 2's `unit +0x128`) and for
`biped_flags_2` bits 0 to 6 (Halo 2's `physics_flags`, `+0x264`).

Each damage section's `instant_responses` are Halo 2's block of the same name (`characters::instant_response`): response type, constraint damage type, damage threshold, region and new state, effect and delay marker names, response delay, constraint group, ejecting seat label, skip fraction, destroyed child marker and total damage threshold, and the flags bits Halo 2 names alike (0 to 17 and 19 to 24). The two damage reporting types are matched to Halo 2's by name (`characters::reporting_type`; Halo 3's magnum, spectre and warthog are Halo 2's magnum pistol and its two drivers); Halo 3's own number is always kept in the `hlmt` extension (`h3_collision_damage_reporting_type`, `h3_response_damage_reporting_type`, `0x104`, `0x105`), and a type with no Halo 2 name leaves Halo 2's field at its default, named. Not converted, named: the shield effects and an instant response's transition, damage and delay effects (a model's effects are not converted from here; a player takes Halo 2's shield effects, `apply_shield_looks`), a response's secondary region, destroy-instance group and custom response label, and flag bits 18 and 25 to 28. Test: `damage_information_lands_in_new_damage_info`, `reporting_types_match_by_name` (`characters_tests.rs`).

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

The `jpt!` Halo 3 extension (`0xc8..0x114`, `defs/jpt_.txt`): `h3_flags`
(Halo 3's `jpt!` flag bits that Halo 2's `damage_flags` at `+0x14` lacks:
bit 11, which Halo 2 keeps obsolete, and bits 16 to 22, kept from bit 0,
beside `category`), `h3_custom_response_label` (beside `specific_damage`),
`h3_area_of_effect_spike_radius` and `h3_area_of_effect_spike_damage_bump`
(beside `area_of_effect_core_radius`), and the directional flash of the
damage response the effect names (`h3_directional_flash_*`, beside
`player_responses`; [hud.md](hud.md), "Damage glow"). Halo 3's forward and outward
velocity, radius and exponent are Halo 2's own fields at `0xb0..0xc4`, and
its `stun` and `maximum_stun` are Halo 2's own `stun` and `maximum_stun` at
`+0x34` and `+0x38` (`h3-convert` copies them there). `damage_flags` bit 14
(`forces_hard_ping`) takes Halo 3's `forces_hard_ping_if_body_damage` as the
same flag. Halo 1's extension (`0x114..0x120`: `h1_damage_category`,
`h1_death_impulse`) follows it; a Halo 3 tag's root ends at `0x114` and its
reader never reads Halo 1's bytes
([source-formats.md](../../formats/tags/source-formats.md)).

The `matg` Halo 3 extension (`0x284..0x304`, `defs/matg.txt`) holds what
Halo 2's `matg` has no field for: Halo 3's `player_information` as fifteen
floats (`h3_walking_speed` to `h3_maximum_stun_time`, `0x288..0x2c4`, beside
`player_information`) and the six falling damage effects (`h3_falling_damage`,
`h3_jumping_damage`, `h3_soft_landing_damage`, `h3_hard_landing_damage`,
`h3_script_damage`, `h3_distance_damage`, `0x2c4..0x2f4`, beside
`falling_damage`), each a `jpt!` converted like a weapon's, and the Spartan's
movement numbers (`h3_biped_movement`, one element of sixteen floats named as
the `bipd` fields: jump velocity, the landing times and velocities, stun
duration, crouch transition velocity, the slope scales and angles, ground
adhesion, airborne reaction time, gravity scale; `0x2fc`, beside `player_information`;
`h3_convert::player_globals::movement`) for the match's table. It is the globals
sheet (`h3_convert::player_globals`, key `halo3\globals\globals.matg`), a
loose `matg` read through `defs`.

In a mixed sandbox, the gameplay axis supplies the movement extension.
The weapons axis supplies the first-person
graph, arms and idle timing. `workspace::sandbox_source::SandboxSource`
copies just the idle time bounds and skip fraction from that axis's
`player_globals` sheet into the level's existing player information row.
This applies even when the movement extension occupies a separate tag.

The [Xbox pose transition](../../extensions/game/notes/2026-12-03-first-person-rig-facts.md)
reads the level's row directly. A sandbox with no sheet keeps the level's
timing.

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
| A player's hit stun: the term gains `scale x stun` to `scale x maximum_stun` (at most 1), the ticks gain `stun_time` between the globals' bounds; the term clears when the ticks reach 0 | `h3_sim::stun::{hit, decay}`, `H3Store::hit_stun`, `hit::aftermath`, `biped::timers` | wired: the host's aftermath (below) applies a hit in a multiplayer match (game mode 2, **S** by consistency); the step sets `Motion::stun` and the penalty the first hit read from the globals |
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
| leaving the ground | `0x82385508` | `h3_sim::biped::ground_mode` switches to airborne and clears the retained normal on a successful launch. A walk off an edge keeps the normal until `air::leaves_ground` expires (five ticks at the default reaction time). [Slayer jump and gravity](notes/2026-12-06-h3-bipeds-air-and-dead.md#gravity) |
| ground from contacts | `0x820e7498` | ported (`h3_sim::contact`): the contacts reach the step through `StepHost::contacts` |
| level floor contact | Havok resolves penetration | `h3_sim::contact::fit_floor` limits the host's downward move to the gap beneath the feet. An overlap recovers through the swept move at up to one ground acceleration increment per tick. The fit requires a current flat, stationary contact and leaves moving supports, slopes and launches to the usual solve. |
| integration and contacts | Havok's world step on the `bipd` `pill_shapes` | built: `sim_collision::pill` (a pill swept and slid over the convex hulls, its contacts); the engine host calls it and fills `StepHost::contacts` ([The engine host](#the-engine-host)) |
| about-to-land ray | `0x8209d600` in `0x82386188` | a `sim-collision` ray |
| moving ground | `0x8225a478`, `0x8209fcb8` | the ground object's velocity from Halo 2's support velocity (`109e00`, `BipedHost::step_ground_velocity`); the ground tick solves against the velocity relative to it and adds it back (`h3_sim::ground::tick`); the carry cap `0x820e81e4`/`0x820e83c0` is `h3_sim::ground::carry_cap`, applied by the tick when the host fills `Motion::ground_carry` (it does, see the gaps table) |

### Shields and damage

A Halo 3 biped takes shields and damage by Halo 2's own damage, run on
Halo 3's numbers. The converter writes them into the Halo 2 fields of the
same meaning; the build merges Halo 3's damage table into the globals; one
step, the hit's aftermath, is Halo 3's because Halo 2 has no code for it.

```text
 halo3.iso                 converter / build                       Halo 2's damage (both models)
 hlmt damage info ──► hlmt new_damage_info (+0x60): vitality,  ──► d7b80 instance
                      stun, recharge times and velocities,           ├─ d9110 shield
                      shield / indirect material + index             ├─ d8cb0 body
 jpt! (weapons)   ──► jpt! retail fields + h3 extension         ──►  └─ d5bc0 damage table lookup
 matg damage_table ─► sandbox `damage` sheet ─► matg +0xd0, merged    d5de0 update: stun, recharge
                      (sort_damage_table: string-ID order)
                                                              movement halo3, bipd·h3:
                                                                d7b80 ─► Halo3Hit::aftermath
                                                                         (movement stun, EMP stun)
```

| Halo 3 (**E**) | Halo 2 entry that runs it | Halo 3's numbers in |
|---|---|---|
| amount `0x8233a1f0` | `d9b60`, the scale (`sim_objects::damage::scale`) | the `jpt!`'s retail fields (`h3_convert::arsenal::damage`) |
| shield `0x823396b8`, body `0x82339060` | `d7b80`, the instance (`sim_objects::damage::instance`): shield `d9110`, body `d8cb0` | `hlmt +0x60` (`h3_convert::characters::damage_information`): vitality, minimum stun damage, stun times |
| armour table `0x820f5778` | `d5bc0`, the lookup: the globals' `damage_table` element 0, a binary search over damage groups by the `jpt!`'s general and specific damage names, then over armour modifiers by the material's armour names, the two multiplied | the information's shield and indirect material (`+0xdc`/`+0xde` in Halo 3, Halo 2's `shield_global_material_index`, `indirect_global_material_index`, `DamageMaterials::of`); the table from the sandbox's `damage` sheet ([`workspace::sandbox_globals::merge_damage_table`](../../../crates/tools/workspace/src/sandbox_globals.rs)), sorted by string ID at build (`tag_repo_build::build`, `sort_damage_table`) |
| recharge `0x820dd9f0` | `d5de0`, the update (`sim_objects::damage_update`): stun countdowns, then `shield_recharge_velocity` and `health_recharge_velocity` a tick, the overshield's charge at `1 / ticks` | the same velocities and times; the curve is the same linear one |
| section pass `0x8233b630` | `d82e0` (`sim_objects::damage::apply`), unchanged | the converted sections; Halo 3's section responses are not carried |
| report, kill credit | `d9640`, `15ce70`, unchanged | |

Halo 2's lookup and Halo 3's are the same routine: two binary searches
over string IDs and a product. Only the element differs: Halo 3 reads
element 1 when the variant's bit 7 is set, Halo 2 always element 0. The
merge writes element 0 and only for a sandbox whose `damage` sheet is
named (Halo 3's), so how damage reads armour follows the gameplay axis,
as the health model does; under Gameplay = Halo 2 the table is Halo 2's.

The one step kept, registered through `sim_objects::damage_steps`
(`DamageStep`, `DamageSteps`, `branch`; keyed by the `MovementModel`,
serving a biped, claiming its definition by format):

| Step | Why Halo 2 has none | Where |
|---|---|---|
| `h3_sim::hit::Halo3Hit`, the aftermath: a player's movement stun (`0x82326710..0x82326840`) and the `biped_stun` count an EMP starts on a `stunned_by_emp_damage` biped | Halo 2's damage has no movement stun or stun task; both feed Halo 3's movement step ([Stun, impulse and the lunge](#stun-impulse-and-the-lunge)) | `damage::instance` calls `InstanceHost::strike_aftermath` after Halo 2's shield and body damage, when the match is `halo3`, the victim a claimed biped, and the hit reached the shield or the body |

What Halo 2's damage does differently on Halo 3's numbers (close to Halo 3,
not exact; owner, 2026-12-07):

| Difference | Effect |
|---|---|
| The spike bump (`jpt! h3_area_of_effect_spike_damage_bump`) | not added: Halo 2's `d9b60` has no spike term. The field is written and unread |
| `h3_damage_flags` (`shield_depletion_is_permanent`, `health_regrows_while_dead`, `shield_recharge_plays_only_when_empty`, `ignore_force_minimum_transfer`, `ai_do_not_damage_without_player`) | written to the `hlmt` extension, unread: Halo 2's update has no such gates |
| The damage table's element 1 (variant bit 7) | not merged; Halo 2 reads element 0 only |
| Halo 2's own rules | Halo 2's split of a hit between shield and body, its headshot handling of the `jpt!`'s flags, and its overshield and body rules apply as Halo 2 has them |
| Precision | Halo 2's x87 arithmetic, not Halo 3's fused single precision |
| Player traits | the game variant's damage, health and shield options scale Halo 2's damage as for any player (`sim_objects::player_traits` carries speed and gravity only, for the movement step) |
| The shield impact and overshield look | Halo 2's: the `hlmt` row's shaders (`apply_shield_looks`) draw as variant overlay records while the shield's running sum (`+0xf4`) is above 0, over a model whose parts are Halo 3 materials: `first_person_items::record_loop` takes a family part in a main-walk record with a shader override as a Halo 2 item with the override's shader (`override_sections` compiles every drawn part). Halo 3's own `shit` impact (`has_shield_impact_effect`) has no Halo 2 pass: not converted |

The numbers behind the table above are in [the damage maths
note](notes/2026-12-06-h3-damage-maths.md), the research record of
Halo 3's routines.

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

A biped in Halo 2's limp movement state (body `+0x3dc` == 3, dying or dead) is not given to the registered step: `biped::update` runs Halo 2's update for it, a named gap listed once, because Halo 2's state 3 step (`0xe0ef0`) and state 3 move are what put the body set on the physics model's ragdoll. Handing it to the step left a Spartan killed in the air (his own grenade) frozen in his launch pose (`a_limp_biped_runs_halo_2s_update_so_its_state_3_step_reaches_the_ragdoll`). The same holds for a Halo 1 biped: Halo 1 has no rigid-body ragdoll, but a dying unit plays its graph's kill animation (`s_kill`, `h_kill` of the unit damage table) and then lies limp, its nodes laid over the ground by the limp pass (`0x4a9f0`, `0x4dec0`). A converted Halo 1 biped's graph keeps that table where Halo 2 looks its death animation up ([models-animation.md](../h1/objects/models-animation.md)) and its physics model a ragdoll joined over Halo 1's collision nodes ([rebuild.md](../h1/objects/rebuild.md)), so Halo 2's state 3 plays Halo 1's death animation and its ragdoll stands in for the limp pass the Halo 1 step does not hand the host (`h1_sim::host::Action::Ragdoll`).

Code: `crates/engine/sim-objects/src/biped/step_host.rs` (game-neutral), `crates/engine/sim-bridge/src/{sim_biped,tag_store,world}.rs` and `src/sim_damage_appliers/`, `src/sim_damage_update.rs` (the live hosts).

```text
dd360 (Halo 2 update)
  facing: Halo 2's unless the step owns it (MovementStep::owns_facing)
  look, animation: Halo 2's, always
  registered step under halo3, outside a phantom force?
    crouch request follows the crouch control (head room to stand up)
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
| [Phantom forces](../../formats/tags/collision.md#phantom-types) | The force loop marks a biped at body `+0x348` bit 7. With an active component (`+0xc0` bit 6), `step_host::finish` keeps the step's facing, crouch and actions and leaves translation to Havok. The post update checks the mark again in case the force ran after the biped. It keeps the position and velocity copied by `bc5e0` and discards the prior step's floor, landing speed and motion history. The usual `dd990` exit clears the mark. The next unmarked tick resumes the registered move with the launch velocity. |
| map load and reload | `steps::reset_stores` calls `step_host::clear_history` before the first movement tick. A reused object handle starts without the last map’s velocity, position, pending post-update motion or slide record. |
| the step's velocity across the tick | `step_host::run` marks the object with the velocity `finish` left (`take_stepped` answers it once); the post update (`dd990`, `biped::post::update`) writes it back to the object core's `+88` first, puts the object and the component back at the position the step placed (`step_host::take_stepped_at`, `put_back`, within 0.25: Havok depenetrates the component, a shape of its own that can rest in the floor, as a velocity along the ground normal and `bc5e0` copies that move over the object, a hop of centimetres every other tick; whatever the frame's order, the next tick's step also takes a biped lifted up to 0.05 since its last step back to where it left it, `undo_lift`), and skips the crouch height's velocity change (`dd8e0`, `b7740`, `1c4b00`), the jump update (`e4680`: the step jumps the biped itself, and Halo 2's launch would hand the component a velocity) and the physics input and step |
| Ground contact for navigation | A grounded step keeps its own normal and velocity. `biped::post::update::stepped_support` matches an upward contact near the feet in the physics component and publishes its point and surface. AI resolves the sector on demand. A jump clears the contact. |
| what a step asks of the host's systems | `StepHost::request` with a `steps::Request`: the biped host carries each out once, in the order asked, after `finish` has placed the move, through `BipedHost::step_request` (awaited; a step that answers unported has none carried out). The default names the request's kind once. The live host (`sim_bridge::sim_biped::BipedCalls`) runs Halo 2's own routine for each, in [the table below](#what-the-live-host-does-for-a-request) |
| a step that moves the biped itself | `Motion::placed` (Halo 1's biped move collides with the structure through the lent `StructureView`, `BipedHost::step_structure`): `finish` writes `position` and `velocity` and slides no pill; `MovementStep::owns_facing` skips Halo 2's facing update before the step |
| gravity | the world's gravity `[[0x51e9c4]]` (wu/s squared), times the step's scale |
| the pill | `sim_collision::pill` from the `bipd` radius and standing/crouching heights, feet at the origin |
| Static contacts | `sim_bridge::sim_biped::movement_flags` clears bit 18 so instances without a walkable sector still block the pill. Navigation retains the sector filter. `sim_biped/surface.rs` checks oblique contacts with a perpendicular ray, preserving real edges and using the floor normal across coplanar triangles. A ray along the floor checks for a wall in the direction of travel. |
| sphere search radius | `BipedCalls::step_surface_near` lists the faces round the sphere once (`0x16a440`, the volume query) and takes the nearest point on them for every later sphere and round that stays inside (`sim_biped/faces.rs`). Of the faces a move runs into it takes the nearest. An edge level with a face under the sphere is part of that ground, so the seams of a flat floor stop nobody. Where the query lists 256 of a kind it may have left some out, and the sphere contact query below answers Each sweep looks ahead by at most the remaining travel plus twice `TOUCH`, capped at `LOOK`. This keeps the margin for grazing a corner at the endpoint while excluding distant surfaces from the contact query on short steps. The reverse ray keeps its full `radius + LOOK` reach so a diagonal between floor and wall can reach either plane. |
| contacts and the slide | the step's ray and sphere queries (`1697c0`, `16a8e0`) ignore the biped and its first attached child (`BipedCalls::held_child`: the weapon in its hand keeps its collision model, and a move into it was stopped every tick); a move's contacts take only the part of the velocity that runs into them (`finish`), so a pressed biped keeps its walk; the ground probe looks `step_host::GROUND_MARGIN` (0.02) under the feet, past where a sweep rests a pill (`TOUCH`, `pill::SKIN`); a move with no ground and none kept is airborne under the step (`h3_sim::biped::step_mode`), not an unported answer that hands the tick to Halo 2's physics; exact `step_hulls` when the host has them, and against the level's structure and objects a sphere sweep (`step_host::sweep_sphere`: each pill sphere advanced by its gap to the nearest surface, from `BipedHost::step_surface_near`, the guest sphere contact query `0x16a8e0`: an edge or a corner stops it); the ray (`0x1697c0`) from each sphere's centre along the move runs as well, because `0x16a8e0` does not see the level's instanced geometry (Guardian's floors and walls are instances: a biped spawned on one fell 70 units to the structure BSP's floor, only under the `halo3` sandbox, since Halo 2's Havok owns the biped otherwise). A host with no sweep (`step_sweeps` false) is on those rays alone. Between two faces that turn a move back into each other it goes on along their crease (`step_host::past`). A pill caught between steep faces that sinks no further stands on them (`held`), so it can walk and jump out |
| the `H3` store | `h3_sim::register` registers the store with `sim_objects::steps`. The biped host borrows it on demand. `BipedCalls::flush` returns it before each callout and at entry end, even when the object table is clean. Nested fall damage (`d7b80`) can then update the same biped’s stun state. The world saves and hashes the store through a proxy. |
| player information | `BipedHost::step_player_info`: `tag_store::globals` finds the Halo 3 `matg` (cached for the map), and the host reads `run_forward`, `airborne_acceleration`, `stun_movement_penalty` and `stun_jumping_penalty` from its extension area (`matg.txt` `0x28c`, `0x2ac`, `0x2b0`, `0x2b8`). `step_host::prepare` carries them into `Motion::{air_acceleration, stun_penalty, jump_penalty}` (the penalties for a player only) and uses `run_forward` as the speed of a biped no animation drives. The same read takes Halo 2's `player_control` block (`matg +0xf0`, first element's `full_speed_multiplier` at `+0x2c`, retail 1) into `Motion::full_speed_multiplier` |
| player traits | `sim_objects::player_traits`, the one copy for the movement step: speed is the player record's `+0x19c` (`BipedHost::step_player_traits`, which the variant's speed already scales) as `Motion::full_speed`; gravity is the world's (the variant already scales it) and `Motion::player_gravity` (1) replaces the biped's own scale for a player. The variant's damage, health and shield options act on Halo 2's damage as for any player |
| damage | Halo 2's own (`sim_objects::damage`, `damage_update`) on the converted numbers; the aftermath reads the victim's `bipd` and the hit's `jpt!` through `CxTags`, a `TagBytes` over the entry's memory |

Named gaps (each logs once, never silently neutral):

| Gap | Effect |
|---|---|
| root motion: primary and secondary channels, blended | `step_host::animation_root_motion` samples the animation block's primary and secondary channels that play through `1c6d00` (the clip's movement data at the channel's frame, `20aa70`'s dx dy at the record's flag-set, static and animated sizes on; the host takes the channel's rate and the 30 out, so the answer is a displacement over an animation frame and walk, run and sneak speeds are the converted animations'). `1cbfd0`, the pose's root node difference, is not the root motion: a converted clip keeps its walk in the movement data and its root node in place, so it sampled the node's bob (thousandths a frame) and blends them by the manager's secondary weight (`+0x80`, the one the manager's blend flags read): the primary `1 - w`, the secondary `w`; a lone playing channel carries all of it, and a NaN weight reads as 0. The third channel (the override) is not sampled. A biped with no channel playing is driven at `WALK_SPEED` (3 world units a second) times the unit's throttle. A biped whose playing clips sample to no motion under a held stick does not move when its step moves it by its root motion, as retail's would not; `step_host::run` asks the registered step (`MovementStep::moves_by_root_motion`, with whether a player drives it) and logs it once a definition, named. Halo 1's step answers no for a player's biped, a biped whose tag has player physics (the cyborg) and a flier, which it moves by speeds of its own (`h1_sim::biped::drive::moves_by_root_motion`): their clips' motion is not read, so they are never named. No new callout (`1c6d00`, once a channel). The weight's meaning is read from the manager's blend flags, not yet checked against a live converted biped |
| the move clip's request | Halo 2 picks the clip a biped plays from a record `e24f0` fills (`e2e90` turns the character physics block's movement kind, words `+4` and `+8` of the `1e55d0` block, into the record's names); a biped the Halo 3 step moves would stay on its idle clip, with no root motion and so no speed. After the step, `update` runs `movement_input`, `move_vectors` and `movement_step::animation_request` (`1e55d0` over the out block, then `e2e90` on the record), so the clip is chosen from the same input as Halo 2's, and the block's vectors are not handed to the body: nothing moves twice. Every registered biped step shares this request. The character physics counters and contact bookkeeping during the request still need a live check |
| the airborne animation's trigger | `step_host::finish` sets the unit's airborne bit (the biped part's flag bit 2, which [`Motion::unit_airborne`] reads back) when the step leaves no ground and clears it otherwise; that Halo 2's animation state selects its airborne clip from that bit is not yet checked on a running game |
| the full-speed ramp's timing | the ramp is taken as reached (`Motion::full_speed_ramp` 1; logged once, and only for a full-speed multiplier other than 1, where the timing would change the speed: `sim_biped::ramp_timing_matters`), so the factor is `h3_sim::ground::full_speed(multiplier, 1, speed trait)` with the globals' multiplier (retail 1, so the speed trait alone); the globals' seconds to start, seconds to full speed and decay rate are not read. A player's jump cooldown is kept: the host asks for one (`Motion::jump_cooldown` `Some(0)` for a player), the `H3` record keeps the count (`H3Object::jump_cooldown`, down one a tick in `timers`, 9 on a launch) and the gate reads the larger. The game's difficulty is read (`BipedHost::step_difficulty`, the game globals' short `+0x132`, into `Motion::difficulty`); a step that does not read it takes normal (1, `sim_objects::player_traits::DIFFICULTY`) |
| a `matg` with no player information | the `halo3` sandbox's `player_globals` row names the globals sheet, and every build for it copies the sheet's extension into the level's globals and gives them the sheet's format (`workspace::sandbox_globals::copy_extension`, `SandboxSource::player_numbers`), so a Halo 1 or retail Halo 2 level has the Halo 3 `matg` too. A retail Halo 2 level's globals keep their place and size (Halo 2 finds them first in the metadata, and their `0x284`-byte root cannot grow to the extension's `0x304` in place), so its build puts the numbers in a tag of their own, `globals\halo3_player_numbers` (a copy of the level's swapped globals with the extension, in the sheet's format: `SandboxSource::player_numbers_apart`, `workspace::level_sandbox`), which `tag_store::globals` finds by its format; a store without the sheet does not offer the sandbox, and a sheet of an older conversion (its root ends before the movement table at `0x2fc`, so the game would read the table past the globals) is refused by name: import Halo 3 again. A grenade slot of the extension (slots 2 and 3) whose tags the store cannot build whole (a model naming a shader the import never stored) is emptied and logged by name (`SandboxSource::drop_unbuilt_grenades`), not an error of the level. A map built under another sandbox, or served from its own file, has no Halo 3 `matg` (`tag_store::globals`) and leaves the air acceleration, the stun and jump penalties at 0 and the no-animation walk at `WALK_SPEED`; logged once, by `BipedHost::step_player_info`, only when the `matg` is absent and the match's movement model is Halo 3's (another game's registered step reads no player information, so a Halo 1 match names no gap) |
| moving ground: the ground object is Halo 2's support velocity | a biped is carried by the ground's velocity (`step_host::prepare` fills `Motion::ground_velocity`; `h3_sim::ground::tick` adds it), but the object it reads is Halo 2's support contact, which the character physics component fills; not yet checked on a vehicle roof or a lift in a running game. The carry cap (`h3_sim::ground::carry_cap`, from `0x820e81e4` and `0x820e83c0`) is fed: the host fills `Motion::ground_carry` with the position the move starts from and where the ground carries the biped in the tick (position plus the ground's velocity over a tick, since the step runs before the pill's slide, so the pill's own move is not in it), and the tick number (`BipedHost::step_tick`, the game time's `+8`). `h3_sim::biped::ground_mode` adds the anchor (the animation velocity, the input's `+0x154`) and the previous tick's (kept in `H3Object::{carry_anchor_bits, carry_tick, carry_kept}`) and caps only when the kept tick is the previous one; the flag conditions (the object's first flag word bit 2, the input's bit 2) are not read, and a host with no clock never caps |
| the sphere sweep reads `0x16a8e0` unchecked | the query's distance word is not read (the sweep takes the nearest point and measures it); the flags come from `movement_flags`. Advancement is by gap, so a graze is stopped after 32 rounds at most; a host with no sweep is on rays, which miss edges and corners. The query ignores the biped and its first child only, so the biped's other attachments sit in its pill's head: a surface above a sphere's centre that the sphere is more than `DEEP` (3 cm) inside, or a centre the query puts on a surface, does not stop the sweep (`step_host::sweep_sphere`); a floor or wall the pill is deep in still holds it. Halo 2's physics component rests at the zero velocity the step syncs it to, and Havok's world step copies that (or a depenetration pop straight up) over the object between ticks; `step_host::keep_velocity` gives the biped back the velocity its last step left when the world left it with no horizontal speed, so a walk builds and a jump leaves the ground, and a push with a horizontal part stands |
| the aftermath: the globals' stun penalty is learned from the first stunning hit; a hit on a biped not yet in the `H3` store is dropped | `damage_steps::DamageStep::aftermath` (`h3_sim::hit::Halo3Hit`) runs from `damage::instance` after Halo 2's shield and body damage, through `InstanceHost::strike_aftermath` (sim-bridge `InstanceCalls`), with the `H3` store and the random word |

### What the live host does for a request

`BipedCalls::step_request` in `crates/engine/sim-bridge/src/sim_biped.rs` uses the game globals' falling damage element
`[[matg] + 0x144]` (block `+0x140`; its references at `+0x10` and `+0x24`,
`tag-defs-data/defs/matg.txt`). Network mode 4 is `[game globals + 0xc]`.

| Request | Halo 2's routine | Notes |
|---|---|---|
| `ContactEffect { effect, contact }` | `e4d90` (`sim_objects::biped::impact`) with marker slot `contact`, kind `effect`, weight 1 | the definition's material effects (`obje +0x54`) at kind `effect`; Halo 1's foot kinds 0 to 5 keep their index in the converted `foot` (`h1_objects::rebuild::FOOT_KINDS`). `e4d90` acts only for a biped whose state byte (`+0x3dc`) is 1; a slot past the definition's marker list (`+0x2f8`) plays at the object's position |
| `ExitSeat`, `Eject` | action `1e` through `e68c0` (`biped::state::action`), the exit the biped update's seat timer raises | not in network mode 4. Halo 2 has no separate ejection here: both take the plain exit |
| `Remove` | `object_delete` `b8540` | marks the object deleted and unlinks it; the slot stays live for the rest of the update, as when `e3700` deletes a fallen biped. Not in network mode 4 |
| `FallingDamage { scale }` | the falling effect at `+0x14` in an unowned packet (`d6660`, `d7b80`), with share `+0x54` set to `scale` and forced depletion clear | `d9b60` weighs the damage's range against its lower bound by the share (`d6660` leaves 1). Not in network mode 4, nor when the element names no effect |
| `CheckTerminalFall` | `e3700` after the host places the biped | A descending Halo 3 airborne step requests the host's check. It uses the final velocity, the active falling element's `+0x5c` limit and the unit's immunities. Network mode 4 skips it. |
| `TerminalDamage` | the distance effect at `+0x28`, full share, owner set by `d66d0` and forced depletion set (packet `+4` bit 2) | the effect and packet `dd990` and `e3700` send. Not in network mode 4 |

## Tests

There is no Halo 3 oracle: the recompiler runs x86, not PowerPC. The port
is checked by formulas and by runs.

| Tier | What | Where |
|---|---|---|
| Formula | each mode's maths against the closed form of its tag numbers: ground speed is the root motion × 30 × the slope scale; the change per tick is at most `dt × 4.8` plus the braking boost; the adhesion push within its bounds; the slope scale curve between the falloff and cutoff angles; jump height on tick n at 30 Hz in `collision_tests` is `n × (v − (n − 1) × g / 60) / 30` until touchdown, with launch speed v and [world gravity g](notes/2026-12-06-h3-bipeds-air-and-dead.md#gravity); landing class and landing ticks by the soft and hard velocities; the hit's movement stun and its bounds; the converted damage information, materials and damage table in Halo 2's fields | `h3-sim/tests/`, synthetic numbers; a disc tier reads the numbers from `disc/halo3.iso` at test time and commits none |
| Layout | `h3-map` reads every `bipd` of the multiplayer maps byte for byte through `bipd.txt`; the converted `bipd` keeps every retail byte of the template outside the written fields; a retail Halo 2 `bipd` round trips at `0x314` | `h3-map` and `h3-convert` tests |
| Branch | an unmarked biped's update, and a marked one's under `movement: halo2`, is byte-equal to today's over a recorded tick series; under `halo3` a marked one never calls `dc5c0`, `e24f0` or `1e55d0`; a marked one without the extension logs its gap once and runs Halo 2's update | `sim-objects` tests |
| Save | save, load, run 600 ticks: `sim.hashes` equal | `h3-sim` tests |
| Run | on Guardian under the `halo3` sandbox, headless: `sim.spawn` the Spartan; `input.pad` forward for 90 ticks with `session.step`, `world.object` per tick: speed curve against the formula; jump: apex and air time; crouch; a slope; `probe.hit` with a known projectile: body and shield before and after, then 300 ticks of `world.object` for the recharge; the same script on a Halo 2 player: unchanged | `h2 agent`, a script under `scripts/` |

A run that steps input and reads the object per tick is wanted again
(Halo 1 parity has the same need), so slice 11 adds `probe.move` to the
agent API: a control series in, the trajectory and ground state out.

### Footsteps and landings

The Spartan's and the Elite's `material_effects` (`foot`) convert as a Halo 2 `foot` (`arsenal::Cx::foot`, through `convert_refs`; `characters::convert_player_with` takes the sound sink) and the `bipd` names it in `unit.obje.material_effects` in place of the template's (`BipedSource.foot`, `characters::spartan_biped`). Each element of Halo 3's `effects` (a kind: footstep, landing and so on) becomes the Halo 2 kind of the same index; its `sounds` entries (a `snd!`, resolved by `exported_sound`) and `effects` entries (an `effe`, with its secondary) are written by Halo 2 global material, name and index. The kinds are matched by index: Halo 2's are 0 walk, 1 run, 3 shuffle, 4 jump, and Halo 3's order is assumed the same, so a Halo 3 kind Halo 2's code never asks for is silent. A material with no Halo 2 name, a sound that is not stored, an effect with no part Halo 2 plays and a tag of another group are named losses; a `foot` with nothing Halo 2 plays is not written and the template's stand.

## Rules and limits

- Under `movement: halo3`, a biped with Halo 3's data never runs Halo 2's movement maths; its shields and damage are Halo 2's on its own numbers. One without it runs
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
- That Halo 2's damage on Halo 3's numbers plays close to Halo 3's in a
  match (the differences are listed under [Shields and
  damage](#shields-and-damage)); not yet run on Guardian.
- That the merged damage table reads as Halo 3's: Halo 2's lookup `d5bc0`
  reads `damage_table` (`matg +0xd0`), `damage_groups` and
  `armor_modifiers` at `0x0` and `0x4`, as Assembly's retail Halo 2 plugin
  (`Plugins/Halo2/matg.xml`) names them; no retail byte read of a Halo 3
  `matg` has been made, and the XEX reads its table at `+0xd8` of the
  loaded globals where Halo 3's plugin has `0xd4`.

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
| 8 | Collision | built: `h3_sim::contact` (`ground_from_contacts` `0x820e7498`: a point below `radius + origin.z - 0.001` with the most aligned normal above cos 30°, the skip flag, strict compares, three fused sites), `biped::step_contacts` (the ground normal from the contacts or the kept one; the ground mode's transitions in `0x82385508`'s order: landing, `air::jump_gate` and `air::launch`, then `air::leaves_ground` only if the jump did not launch), the state's `since_jump` and `no_ground_ticks` (the `H3` section is version 2), `sim_objects::steps::{Contact, Contacts, StepHost::contacts}` and the `Motion` fields the transitions read (`jump_held`, `jump_cooldown`, `up`, `jump_penalty`, `jump_hook`, `jump_assist`, `fixed_velocity`, `physics_ground`), `sim_collision::pill` (a pill's sweep, slide and contacts over `hulls`; faces exact, edges and corners not); formula tests and pill sweeps over a synthetic floor, slope and step in `collision_tests` and `pill`, [the note](notes/2026-12-06-h3-bipeds-collision.md). Not ported, each a named `Unported` or a stated gap: the steep case (`ground::STEEP`), a ground biped with no normal kept (`biped::NO_CONTACT`), the writer of the input's `+0x90` (the port keeps the picked contact's normal there; unsettled). The engine host builds the `Pill` from the `bipd`, slides it and fills `contacts` and `Motion` ([The engine host](#the-engine-host)) | 7 | ~1200 |
| 9 | Shields and damage | built: Halo 2's own damage on Halo 3's numbers. The converter writes the `hlmt` damage information with its shield and indirect materials (`damage_information`, `DamageMaterials`), the `jpt!` retail fields; the halo3 sandbox's `damage` sheet merges Halo 3's damage table (`merge_damage_table`), sorted at build (`sort_damage_table`). One step stays: `h3_sim::hit::Halo3Hit`, the aftermath, through `sim_objects::damage_steps`; dispatch tests with a fake step (`instance/tests.rs`), converter and merge tests (`characters_tests.rs`, `sandbox_globals_tests.rs`). Open: the `probe.hit` run, the differences listed under [Shields and damage](#shields-and-damage) | 1, 4, 5 | ~300 |
| 10 | Stun, impulse, lunge | built, each from the XEX ([the note](notes/2026-12-06-h3-bipeds-stun-impulse-dash.md)): `h3_sim::stun` (the `biped_stun` count and jitter, its countdown and damping of the ground change in `biped::step_mode`, a player's hit stun, `H3Store::start_stun`), `h3_sim::dash` (the dash speed, the speed cap and the lunge; the start, tick budget, delay, end test and end limit formulas nothing called are deleted, as is the impulse's); the `jpt!` effect carries `stun_time`; formula tests in `stun_tests`, `dash_tests`. Wired through the aftermath seam: the hit stun and its decay; the impulse is Halo 2's and the lunge is Halo 2's strike with Halo 3's dash velocity on a landed strike (`dash::lunge`, `dash_tests`, `melee_tests`, `sim_melee` tests; owner, 2026-12-07). Not done, each named: Halo 3's tracker, steering and Havok half (not ported), the task's trigger, the dead mode's exit | 7 | ~450 |
| 11 | Agent API `probe.move` | built: `probe.move` (a pad script in, a trajectory out, `crates/extensions/agent/src/probe/mod.rs`) now also returns the movement model, per-row `store` (the `H3` state through `sim_objects::steps::{register_report, store_reports}`, registered by `h3_sim::report`; a new field of `H3Object` is added at the end of `report::fields`) and `gaps` (`movement::gaps()` and the new `sim_objects::steps::unported()`, which `ran` fills and a game start empties); tests: `report` (`h3-sim`), `steps` (`a_registered_report_...`, `an_unported_answer_...`), `probe` (`store_fields_...`, `move_result_...`); [agent-api.md](../../extensions/agent/agent-api.md). Slice 10 adds its stun and impulse fields to `report::fields`. Open: the host-level gaps in [The engine host](#the-engine-host) log once but are not in `gaps.unported` | - | ~300 |
| 12 | Runs and docs | the run tier script on Guardian; [animation.md](animation.md) and [sandbox-audit.md](sandbox-audit.md) lose the "Halo 2's player's" losses | 8, 9, 11 | ~150 |
