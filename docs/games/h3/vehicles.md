# Halo 3 vehicles as Halo 2 vehicles

Status: Partly built (slice 13 of [import.md](import.md)). Riverworld's warthog (chaingun, gauss and troop turrets), Mongoose, Ghost, Banshee, Scorpion, Wraith and machine-gun turret, Guardian's Shade and plasma cannon, and Sandtrap's Prowler and Elephant, convert over Halo 2's vehicle of their kind, with Halo 3's own unit weapons, effects and sounds. Riverworld's Hornet converts over the Pelican and its Chopper over the warthog, each with the `vehi` engine extension. Unit and disc tiers written, not yet run; no vehicle has been driven.
Code: `crates/games/h3-convert/src/vehicles.rs` (`convert_vehicle`, `vehicle_tag`, `vehicle_physics`), `crates/games/h3-convert/src/objects.rs` (`hlmt_variants`, `hlmt_root_variants`), `crates/games/h3-import/src/h3_store_level.rs` (`item_step`, `vehicle_item`), `crates/games/h3-map/src/defs/vehi.txt`, `crates/games/h3-map/src/defs/trak.txt`, `content/halo3/sandboxes/halo3.sandbox.yaml`. Tests: `h3-convert/src/vehicles_tests.rs`, `h3-map/src/tag_tests.rs`, `h3-import/src/h3_store_level_tests.rs`.
Switch: none. A level takes the `halo3` sandbox through the `game.sandbox` setting ([asset-store.md](../h1/asset-store.md)).

The level step of `h2 import halo3` converts each `vehi` row of `halo3.sandbox.yaml` that the map holds, as it converts weapons ([weapons.md](weapons.md)). A Halo 3 vehicle is written over the Halo 2 vehicle of its kind, read from the store, the way the Spartan's biped is written over Halo 2's player ([animation.md](animation.md), "The Spartan"): the Halo 2 tag keeps what Halo 3's has no checked counterpart for, and takes Halo 3's model chain, seats, weapons, drive and contact points. A turret on a warthog is its own `vehi`, attached by the model's variants in both games, so it converts the same way.

```mermaid
flowchart LR
  row[halo3.sandbox.yaml vehi row] --> step[h3_store_level::vehicle_item]
  step --> conv[vehicles::convert_vehicle]
  tmpl[Halo 2 vehi from the store] --> conv
  conv --> vehi[vehi per vehicle and turret]
  conv --> chain[hlmt with variants, mode, coll, phmo, jmad]
  conv --> weap[unit weapons: arsenal::convert_item]
  vehi --> store[store: halo3 keys]
  chain --> store
  weap --> store
```

## How it works

1. `item_step` sends each `vehi` row to `vehicle_item`, which finds the tag in the map by its path less `halo3\` and calls `convert_vehicle` with a reader of Halo 2 templates from the store.
2. `convert_vehicle` reads the Halo 3 `vehi` through its typed definition. Exactly one type block must be filled; `TYPE_BLOCKS` gives Halo 2's vehicle type for it, and the template's `vehicle_type` must match.
3. The model chain: the render model as a `mode`, skinned or rigid (`model::to_halo1_skinned`); the collision as an object's, its materials through the `hlmt`'s table (`characters::hlmt_materials`, `collision_globals`); the graph (`characters::graph_out`, [animation.md](animation.md)); a physics model built from the collision (`vehicle_physics`).
4. The `hlmt` variants (`read_variants`, `variant_regions`): each Halo 3 variant becomes a Halo 2 variant with the region permutations it lists that the model has, else each region's first, and its attached objects. Each attached object is converted as a vehicle (`Cx::vehicle`, memoised, at most three levels deep) and named by the variant (`objects::hlmt_variants`).

   Damage states: Halo 3's permutation `states` (`H3State`, `0x20` each at the permutation's `+0xc`) are Halo 2's own block (variant permutation `+0xc`, `0x18` each; `objects::HlmtState`). `variant_states` puts each on the permutation it names (on every permutation the variant lists for the region when that permutation's `copy_states_to_all_permutations` is set), writes the drawn permutation's name and index, `property_flags` bits 0 and 1 (`blurred`, `hella_blurred`), `state` (default to destroyed), the marker and `initial_probability`; the looping effect converts once per effect (`arsenal::convert_refs`, `Cx::state_effects`) and is named by the permutation. Named losses: a state on or drawing a permutation the model lacks, and the flags `unshielded` and `battery_depleted`, which Halo 2's state has no bit for. Whether the game plays a Halo 2 state is the engine's own.
5. Unit weapons convert through `arsenal::convert_item_with` as `ItemKind::UnitWeapon`: a vehicle's gun may have no model (retail Halo 2's `ghost_gun` names none), and its effects and sounds are Halo 3's, stored through the import's sound sink ([weapons.md](weapons.md), "Effects and sounds"). A weapon two vehicles share is written once.
6. `vehicle_tag` writes the `vehi` over the template (the table below), then `vehicle_item` puts every tag once, sharing the object step's written keys. Each `vehi` is put as a `Built` whose templates are the Halo 2 references it keeps.

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `vehi` header | the template's | the Halo 3 `hlmt`, bounding sphere and default variant; the render model as predicted resource; attachments only at markers the Halo 3 model has; no widgets |
| unit fields | `UNIT_FIELDS` | camera marker, hand and gun nodes, acceleration, look ranges, field of view, boarding and seat fields of the same meaning |
| `seats` | `seats` | each over the template seat of its label, else of its kind (`template_seat`): `SEAT_FIELDS`, flags bits 0 to 19 (`SEAT_FLAGS_KEPT`: driver, gunner, allow AI noncombatants, boarding, player gunner, invisible under major damage) with the boarding bit also set on a seat that names a boarding target (`seat_flags`), the invisible region by name; the template seat's HUD stays. A seat or entry marker the model lacks takes the template seat's when the model has it, else is empty, the object's origin that Halo 2's enter-seat search accepts (`seat_marker`). A label the vehicle's converted graph has no mode for takes the template seat's, so Halo 2's rider graph animates the entry (`seat_label`) |
| `powered_seats` | `powered_seats` | `POWERED_FIELDS` |
| `attachments` (`lsnd`) | the template's looping-sound attachments | the engine loop: each Halo 3 looping sound, exported by `h3_assets::sounds::looping_to_store`, replaces the sound of the template's looping-sound attachment of the same index (`VehicleSource::engine_sounds`); the attachment keeps its marker, even one the Halo 3 model lacks, and its primary and secondary scale functions, so pitch and gain follow speed as the template's do; a Halo 3 loop past the template's attachments rides a copy of its last looping attachment (same marker and functions) |
| `water_density` class, `phmo` water physics, material water drag | the extension's water fields | [Buoyancy](#buoyancy) |
| `weapons` | unit weapons | Halo 3's, converted; one that does not convert keeps the template's of its index |
| the type block | the drive | `DRIVE_FIELDS` of that block; angles in degrees (`Unit::Degrees`) |
| type block `gears` | `gears` | `GEAR_FIELDS` (jeep and tank) |
| ground laws | ground fields | `GROUND_FIELDS`: friction, depth, damp, slopes; `radius` as `vehicle_physics_radius` |
| `friction_points` | `friction_points` | `FRICTION_FIELDS`; the global material and region by name |
| `anti_gravity_points` | `anti_gravity_points` | `HOVER_FIELDS`; the damage region by name |
| `vtol_type`, `chopper_type` past Halo 2's fields | the `vehi` engine extension | `VTOL_EXTENSION`, `CHOPPER_EXTENSION`; `h3_behaviours` names which ([the Hornet and the Chopper](#the-hornet-and-the-chopper)) |
| `camera_tracks` (unit and each seat; `trak`) | `unit.camera_tracks`, each seat's `camera_tracks` | each `trak` written as Halo 2's (`track_root`, `Cx::track`; the layouts agree, `h3-map/src/defs/trak.txt`), once each, under its Halo 3 path |
| `hud_interfaces`, each seat's `unit_hud_interface` (`chdt`) | `unit.hud_interfaces`, each seat's `unit_hud_interface` | the HUD step's `nhdt` for that `chdt` (`arsenal::hud_key`), when the step draws its shape (`Chud::is_drawn`: a shield collection, weapon stats or a crosshair) |
| `melee_damage`, `boarding_melee_damage`, `landing_melee_damage`, `flurry_melee_damage`, `obstacle_smash_damage` (`jpt!`) | the same `unit` slots | converted as a weapon's damage effects are (`arsenal::convert_refs`); a slot Halo 3 leaves empty is empty |
| `suspension_sound`, `special_effect` | the same slots | the sound stored through the sound sink, the effect converted as an item's; empty when Halo 3 names none |
| `phantom_shapes[0]` | `phantom_shapes[0]` | flags bits 0 and 1, the box `x0..z1`, `multisphere_count` and all four sphere sets, the later ones from `sphere_representation_<n>_number_of_spheres` and `four_vectors_<n>_[w_]sphere_<k>` to `multisphere_<n>`'s `number_of_spheres`, `sphere_<k>` and `sphere_radius_<k>` (`write_phantom`) |
| `vehicle_flags` | `vehicle_flags` | Halo 3 bits 3, 5, 6, 7 on Halo 2 bits 8, 11, 12, 13 (`FLAG_BITS`, `vehicle_flags`); every other bit is the template's |

The Halo 2 template of each Halo 3 vehicle (`VEHICLES`):

| Halo 3 | Halo 2 template | Type |
|---|---|---|
| warthog, Last Resort’s separate `warthog_gauss` vehicle, Mongoose | `warthog` | jeep (1) |
| warthog chaingun, troop; Scorpion machine gun | warthog `chaingun` | turret (6) |
| warthog gauss | warthog `gauss` | turret |
| Ghost, Wraith | `ghost`, `wraith` | scout (4) |
| Banshee | `banshee` | fighter (5) |
| Scorpion | `scorpion` | tank (0) |
| Scorpion cannon | scorpion `cannon_mp` | turret |
| Wraith mortar, anti-air | wraith `mortar_mp` | turret |
| Wraith anti-infantry | wraith `minigun` | turret |
| machine-gun turret | `h_turret_ap` | turret |
| Shade, plasma cannon | `c_turret_ap` | turret |
| Prowler (`mauler`) | `ghost` | scout |
| Prowler gunner's turret | wraith `minigun` | turret |
| Elephant (`shrine\behemoth`) | `scorpion` | tank |
| Elephant turret | warthog `chaingun` | turret |
| Hornet | `pelican` | dropship (3) |
| Chopper (`brute_chopper`) | `warthog` | jeep (1) |

### Sierra 117 aircraft

The Phantom, Pelican and their attached turrets use matching Halo 2 vehicle tags from the store. The aircraft transfer eleven movement fields from `human_plane_type` into the Halo 2 plane block. Unsupported rise and roll controls are import losses. Vehicle conversion is separate from flight scripting.

### The Hornet and the Chopper

These behaviours run on top of Halo 2's update under Halo 3's physics
([physics.md](../h1/physics.md#one-physics-for-the-match)). Under Halo 2's
the Hornet and the Chopper move by Halo 2's update alone.

Each runs on the Halo 2 type nearest its handling, and what that type
has no field for goes in the engine extension past the retail root
([objects.md](../../formats/tags/objects.md), "Engine extension: vehi").
The native vehicle update applies part of it on top of the type (the
Hornet's self-righting, rotor damping and hover on the lift input; the
Chopper's boost push, gyroscope, magic turning and bank; the Hornet's yaw
is Halo 2's: type 3 steers toward the aim at the tag's `turn_rate`, which
the converter writes from the Hornet's `turn_rate`); the Hornet's rise target is kept between ticks, so a released stick settles on
the height it was heading for; its drag is run as type 3's terminal speeds
(running it again would count it twice) and its lift arms and propellers
drive the model's function values only
([object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md),
"Halo 3 behaviours").

**The Hornet** (`vtol_type`) is type 3, `f2360`, the Pelican's:

| Halo 3 `vtol_type` | Halo 2 | How |
|---|---|---|
| `maximum_left_turn`, `maximum_right_turn_negative`, `turn_rate` | `+0x204`, `+0x208`, `+0x210` | degrees |
| `maximum_forward_acceleration` | `speed_acceleration` `+0x1fc` | as it is |
| `maximum_left_acceleration` | `slide_acceleration` `+0x234` | as it is |
| `constant_deceleration` | `speed_deceleration` `+0x200` | as it is |
| thrust against drag (`drag_coeficient`, `constant_deceleration`) | `maximum_forward_speed`, `maximum_reverse_speed` (forward thrust); `maximum_left_slide`, `maximum_right_slide` (left thrust) | the terminal speed (`vtol_speeds`): where `v ((drag v)^2 + clamp(constant - (drag v)^2, 0, 30 v))` meets the thrust; Riverworld's 9 and 6 |
| `up_acceleration` | extension `vtol_up_acceleration` | type 3 lifts on `+0x22c..+0x238` (`f2360` drives its vertical cell toward the lift input times `+0x1f4` up or `+0x1f8` down at the slide rates), and `+0x234` holds the left thrust |
| `rise_target_lag`, `rotor_damping`, `magic_angular_acceleration_*`, lift markers, angles and arm, propeller speeds, turn gains, drag | extension `vtol_*` | angles in radians |

The mass is the Hornet's own `phmo`'s ([Physics](#physics)).

**The Prowler** (`mauler`, `alien_scout_type`, `specific_type` 4 hovercraft) is type 4, `f3010`, the Ghost's. Its block, read from Sandtrap's, Deadlock's and Snowbound's disc tags (V, the same on all three): the speeds and slides are all zero, `speed_acceleration` 10, `speed_deceleration` 5, `drag_coeficient` 0.45, `constant_deceleration` 2.5, `torque_scale` 1.7, `maximum_vehicle_speed` 4 (the Ghost's: speeds 5, 2.5, slides 2.5, accelerations 6 and 8, drag 0.0333, no constant, torque 1.5). Halo 3's scout update (`0x823714e8`, read in the `h3` Ghidra project) gives the hovercraft its own branch: thrust is `speed_acceleration` (forward) or `speed_deceleration` (reverse) times the throttle, no slide thrust, and the speed fields are not read; the drag then takes `(drag v)^2 + clamp(constant - (drag v)^2, 0, 30 v)` off along the velocity (`0x8209b308` normalises it), so the speed is where thrust meets that drag.

| Halo 3 `alien_scout_type` | Halo 2 | How |
|---|---|---|
| `speed_acceleration`, `speed_deceleration` | `+0x1fc`, `+0x200` | as they are (thrust 10, reverse thrust 5) |
| thrust against drag (`drag_coeficient`, `constant_deceleration`) | `maximum_forward_speed`, `maximum_reverse_speed`; `maximum_left_slide`, `maximum_right_slide` | the terminal speed (`hover_speeds`, `scout_drag`): 7.03 forward, 4.97 reverse, no slide; the Ghost template's 5, 2.5 and 2.5 are replaced |
| `overdampen_cusp_angle`, `overdampen_exponent`, slide and speed fields | as the Ghost's (`DRIVE_FIELDS`) | a Ghost or Wraith (specific type 1, 3) copies its own speeds |
| `torque_scale`, `anti_gravity_engine_speed`, `engine_speed_acceleration`, `maximum_vehicle_speed`, the contrail and gear function ranges | none | named per vehicle (`dropped_drive`): Halo 2 has no turn field from Halo 3's yaw torque, and the ranges are model-function values |

The mass is the Prowler's own `phmo`'s. Its turning stays the Ghost template's.

**The Elephant** (`shrine\behemoth`, `human_tank_type`) is type 0, the Scorpion's. Read from Sandtrap: engine moment 150000 (the Scorpion's 10000), maximum angular velocity 3 (5), wheel 2, gravity adjust 0 (0.45), forward arc 100 degrees, turn scales 0.4 and 0.4 (0.4 and 1.0), differentials 0.4 both ways with accelerations 2.5 and 3 (0.75, 4 and 4). The engine, gears and wheel carry (`DRIVE_FIELDS`, `GEAR_FIELDS`), the mass is the `phmo`'s, and the four forward differentials land in Halo 2's slide fields (maximum left and right slide `unit +0x22c`/`+0x230`, slide acceleration and deceleration), which its differential-controller steering reads: the stick scaled by `steering_scale` is limited by the slide and the tread update normalises by it. The forward arc, turn scales, reverse differentials and gravity adjust have no Halo 2 field: they are named per vehicle (`dropped_drive`). The mapping is from the retail numbers; the turn it gives, against the Scorpion's `steering_scale`, wants a drive to confirm.

**The Chopper** (`chopper_type`) is type 1, `f1f80`, the warthog's. In
Halo 2's `default.xbe` every type routine in the table at `f069c` (0
`f1cd0`, 1 `f1f80`, 3 `f2360`, 4 `f3010`, 5 `f4800`, 6 `2056e0`) ends in
`2056e0` and its tail `206090`, which reads the anti-gravity points
(`+0x2e8`), `anti_gravity_bank_lift` (`+0x2d8`),
`steering_bank_reaction_scale` (`+0x2dc`) and the friction points
(`+0x2f0`) for every type. The engine and gears (`+0x260`, `+0x268`) are
read by `f14f0..f1c80`, which only the tank and the jeep call. The jeep
is the one type that runs both the Chopper's front wheel and its rear
hover points.

| Halo 3 | Halo 2 | How |
|---|---|---|
| overdampen, turns, `engine_moment`, `engine_maximum_angular_velocity`, `wheel_circumferance` | as the jeep's (`DRIVE_FIELDS`) | angles in degrees |
| `gears` | `gears` `+0x268` | `GEAR_FIELDS` |
| tires, rear hover | `friction_points`, `anti_gravity_points` | as every vehicle's |
| `boost_peak_power`, `_rise_power`, `_peak_time`, `_fall_power`, `_dead_time` | `boost_peak`, `boost_rise_power`, `boost_peak_duration`, `boost_fall_power`, `boost_recovery_time` (`BOOST_FIELDS`) | as they are |
| magic turning, bank, wheel acceleration, gyroscope, the boost's push (`boost_peak_power` again) | extension `chopper_*` | as they are |

### The Banshee's trick and every vehicle's boost

**Boost.** Halo 2 boosts its Ghost and Banshee itself (the `vehi` boost
words `boost_peak`, `boost_rise_power`, `boost_peak_duration`,
`boost_fall_power`, `boost_recovery_time`, driven by the boost bit of the
body state). Every vehicle whose Halo 3 root has the numbers (`boost_peak_power`,
`_rise_power`, `_peak_time`, `_fall_power`, `_dead_time`: Ghost, Banshee,
Mongoose, Chopper, ...) writes them there (`BOOST_FIELDS`), so Halo 2's
boost runs on Halo 3's speed and recharge.

A type Halo 2 gives no boost
(the Mongoose's jeep type) runs it through the extension: a jeep-type vehicle
whose root has a boost peak time above zero (the Warthog's is zero) carries
bit 3 of `h3_behaviours` (`BEHAVIOUR_BOOST`), and `h3_sim::vehicle::jeep_boost`
runs through the vehicle behaviour seam on the boost bit of the body state, the
Ghost's input.

It reads Halo 2's words (`boost_peak` `+0x1d0`,
`maximum_forward_speed` `+0x1f4`): the speed limit is `maximum_forward_speed *
(fraction * (boost_peak - 1) + 1)`, the scale `f2360` and `f3010` apply, and
the forward speed is brought toward it along the heading, at `maximum_forward_speed *
(boost_peak - 1) * fraction` a second (S: the rate, and the fraction, which is 1
while boosting, not Halo 2's rise, peak and fall cycle; V for the limit).
Nothing runs while reversing, at the limit or with a peak of 1 or less. The
Chopper's extra push is its own ([The Hornet and the Chopper](#the-hornet-and-the-chopper)).

**Trick.** Halo 2's type 5 (the Banshee's `f4800`) already rolls and loops:
`f4360` starts a trick (mode byte `+350`, tick counter `+351`), `f44a0` with
its fraction `f4250` runs it, and `f42f0` holds the mode against two
constants (`0x4678c0` for modes 1 and 2, `0x4678bc` for mode 3;
`sim_objects::vehicle_leaves::trick_running`). The Banshee runs that code,
so there is no Halo 3 trick: the converter does not carry
`maximum_trick_frequency`, `loop_trick_duration` and `roll_trick_duration`
(named as a loss) and the vehicle has no engine-extension behaviour bit. The
trick's times are Halo 2's constants, close enough to Halo 3's per-tag times.
The Banshee's boost goes in Halo 2's boost words.

Tests: `h3_convert::vehicles_tests`
(`the_banshee_carries_its_boost_and_runs_halo_2_s_tricks`,
`the_ghost_boosts_on_halo_3_s_numbers`, `a_boosting_jeep_carries_the_boost_bit`) and
`h3_sim::vehicle_tests` (`a_boosting_jeep_climbs_to_its_boosted_limit`).

### Moving parts

Halo 3 and Halo 2 move a wheel, tread, rotor, flap or barrel the same way: an object overlay of the graph plays an animation at an object function's value, and the function reads an import name of the vehicle's handlers (`left_tread_position`, `front_left_tire_velocity`, `engine_rpm`, `thrust`, `hover`, `barrel_spin`, `aiming_change`, `engine_power`, `speed_absolute`, `ground_speed_rear`). V: Halo 3's string table and Derelict's both hold every one of these names, so an import carries as its name. A suspension entry plays an overlay at the compression of the mass point at its marker.

| Halo 3 | Halo 2 | Written |
|---|---|---|
| graph `vehicle_suspension` (`0x28`) | graph `+0x3c` (`0x28`) | as it is ([animation.md](animation.md), "Vehicle overlays") |
| graph `object_overlays` (`0x14`) | graph `+0x44` (`0x14`) | as it is: label, animation, controls (frame or scale), the function's name |
| mode-tree overlays | type `+0xc` | already carried |
| `vehi` `functions` (`0x2c`) | `obje +0x64` (`0x20`) | the ones the overlays name, and what they scale by or turn off with, after the template's (`vehicle_functions::records`) |

A function Halo 3 names that the template already exports keeps the template's, named. A function's mapping bytes are Halo 3's (big-endian: a `0x20` header whose `+0x1c` states the length of the one or two sets after it) converted to Halo 2's blob (a `0x14` header and two sets of per-type data) by `vehicle_functions::blob`, which reads identity, constant, transition, periodic and a one-piece linear multi-spline; bytes of another kind or length become an identity over 0 to 1, named. Flag bits past the first four have no Halo 2 bit and are named. Tests: `halo_3_mapping_bytes_convert_to_a_halo_2_blob`, `a_vehicle_carries_the_functions_its_overlays_name_after_the_templates`, `a_vehicle_tag_writes_the_overlay_functions`.

### Physics

`vehicle_physics` builds one rigid body on the object (node -1), one enclosing convex piece per collision node of each region's first permutation, placed by the render model's default pose, as the Halo 1 import builds a vehicle's (`h1_objects::rebuild`). The friction points' regions (the wheels) are left out: Halo 2 holds a vehicle up on its friction points. The mass is the sum of the Halo 3 rigid bodies' (`physics_mass`); with none, the pieces' volume at the import's density.

### Sandbox rows

| Role | `halo3` | `halo2` | `halo1` |
|---|---|---|---|
| `vehicle.warthog` | warthog | warthog | warthog |
| `vehicle.warthog.rocket` | warthog, variant `gauss`; also `warthog_gauss` | warthog `gauss` | rocket warthog |
| `vehicle.warthog.troop` | warthog, variant `troop` | alias: warthog | alias: warthog |
| `vehicle.mongoose` | Mongoose | alias: Ghost | alias: Ghost |
| `vehicle.ghost`, `.scorpion`, `.banshee`, `.wraith` | Halo 3's | Halo 2's | Halo 1's |
| `vehicle.turret.shade` | Shade | `c_turret_ap` | `c gun turret` |
| `vehicle.turret.machinegun` | machine-gun turret | alias: Shade | alias: Shade |
| `vehicle.turret.plasma` | plasma cannon | alias: Shade | alias: Shade |
| `vehicle.prowler` | Prowler | alias: Ghost | alias: Ghost |
| `vehicle.elephant` | Elephant | `none` | `none` |
| `vehicle.turret.defender` | Snowbound's Covenant defender | alias: Shade | alias: Shade |
| `vehicle.turret.shrine` | Shrine's Covenant defender | alias: Shade | alias: Shade |
| `vehicle.camera.security` | Cyberdyne's security camera | `none` | `none` |
| `vehicle.chopper` | Chopper | alias: Ghost | alias: Ghost |
| `vehicle.hornet` | Hornet; also `hornet_lite` | alias: Banshee | alias: Banshee |
| `weapon.turret.machinegun`, `weapon.turret.plasma` | the detached turret weapons ([Detaching a turret](#detaching-a-turret)) | `none` | `none` |

Avalanche (`sidewinder`) places `warthog_snow`, `mongoose_snow`, `ghost_snow`
and `scorpion_snow`. Each converts on its plain one's template and has its role
(`also`), so a `halo3` build of the level places the plain one.

### Under Halo 1's physics

A Halo 3 vehicle kept under a sandbox whose physics is Halo 1's gets an
`h1mv` record made from its own points by its Halo 2 type, and Halo 1's
step moves it, as a Halo 2 vehicle does (`vehicle.drive`,
[cross-game-data.md](../../dev/cross-game-data.md)). A role or alias of
another type is skipped for the type's donor row.

| Halo 3 | Type | Under `halo1` |
|---|---|---|
| warthog (all three), Mongoose, Chopper | jeep (1) | made from Halo 1's Warthog (`donors.vehicle.type1`); the Chopper's extension behaviours (boost, bank) are not run by Halo 1's step |
| Ghost, Prowler, Wraith | scout (4) | made from Halo 1's Ghost |
| Banshee | fighter (5) | made from Halo 1's Banshee; with no contact points of its own it takes the donor's mass point layout (`OwnDrive::bodies`) |
| Scorpion, Elephant | tank (0) | made from Halo 1's Scorpion |
| the turrets (vehicle and weapon turrets, Shade, plasma cannon, defenders) | turret (6) | a named claim, no drive (`vehicle_drive::TURRET`) |
| Hornet | dropship (3) | a named gap: Halo 1's sandbox has no plane donor (`donors.vehicle.type3: none`, `vehicle_drive::NO_TYPE_DONOR`); it keeps its own record and Halo 2's update |

### Detaching a turret

Halo 3's machine-gun turret and plasma cannon are tags in two groups at one path: the `vehi` a map places (`vehicle.turret.*`) and the `weap` a player carries after tearing it off its mount (`weapon.turret.*`, rows of their own). The `weap` converts as any weapon does ([weapons.md](weapons.md)), with Halo 3's tuning and its `support_weapon` flag in the engine extension's whole flag word; its movement penalty fields are Halo 2's own and slow the carrier. No map places the weapon, so a row converts it only for the detach.

The rule is `h3_sim::detach`, given to the engine through the `DetachRule` seam (`sim_objects::detach_rules`, registered by `h3_sim::register`; the engine names no game). The trigger is the native unit update's last step (`sim_objects::unit_update::detach`, called from `update`). Each tick it reads the action button from the unit's own control flags (`detach::ACTION`, bit 21 of `UnitPart::control_flags`: the control update `185be0` sets one held button's bits 11, 14, 17 and 21 together and bit 21 is the one no other unit code reads; the button's index is not confirmed as X), which every player's input writes on the machine running the sim, so a remote player detaches as a local one does) and counts the held ticks in the unit's record (`UnitPart::detach_ticks`, body `+0x2ec`, a word Halo 2 leaves unused), so a save, a restore and the world hash carry the count; the count restarts on a release, when the unit is not a player's, is not seated in a parent, or when the shared router (`sim_objects::bridge`, `vehicle.detach`) gives the parent's definition no rule by its model word (Halo 2 and Halo 1 answer off, so their turrets write nothing and the held action stays the seat's own). At the rule's `hold_ticks` (`HOLD_TICKS`, 30) the host is asked for the parent's path (`sim_bridge::tag_names`, installed from the map's tag index when a game starts) and its first weapon's rounds, and the rule answers.

A placed turret vehicle whose definition is under `halo3\` and in `detach::TURRETS` detaches: `UnitHost::detach_apply` (`sim_bridge::sim_units`) leaves the seat (`e3700`), deletes the turret (`object_delete`, `b8540`) and gives the player the `weap` of the same path (`placement_data_new`, `object_new`, `unit_add_weapon` in mode 2: the calls `sim.give` makes), then writes the turret's rounds (`Detach::ammo`) into the weapon's first magazine. A map with no `weap` of that path leaves the player in the turret, named as a gap. The detach adds no guest function to the lift: the calls are the ones the unit update and `sim.give` already declare. A Halo 2 or Halo 1 turret (what the other sandboxes alias the vehicle to) does not detach: Halo 2 has no detach, and their rows for the weapon are `none`.

Halo 2 leaves a seat on the press: the entry's reply to the unit (`14f820`, called through `players_seam::seams::reply_c`) takes bits 1 and 2 of the entry's action byte (`+0x1c`) as the exit request (`e68c0`, action `0x1e`). On a seat a rule detaches (`unit_update::detach::suppress_exit`: a player's unit seated in a turret whose format a rule claims and whose path it names) the seam clears those bits and starts the held count at 1, so the press does not leave.

The unit update's trigger then counts the held ticks; a release before `hold_ticks` is a tap and the host makes the exit the press would have (`UnitHost::exit_request`, the same `e68c0` call). A seat without Halo 3's `allows exit and detach` ([Rules and limits](#rules-and-limits)) does not detach: the held-back exit runs on the next tick as a tap. A count of 1 with no action seen on the next tick is also a tap, so a wrong action bit cannot trap a player in the turret. The held count includes the press tick, so the turret comes off at `hold_ticks - 1` ticks after the press.

## Interfaces

- `h3_convert::vehicles::convert_vehicle(set, id, prefix, halo2_globals, templates)` (`convert_vehicle_with(.., sounds)` with the sound store) returns `Converted`: an `objects::Object` (the chain of every vehicle converted, material keys, losses) and each `vehi`, the row's first. `templates` reads a Halo 2 `vehi` by key, or says why not.
- `h3_store_level::vehicle_item` looks up exported sounds, reads the templates with `TagSource::read` on `store.repo()`, writes `LevelStep::items`, and returns losses under the affected tag keys for `losses.txt`.
- `Rows::halo2` and `Rows::halo1` send a placed Halo 3 vehicle to the other sandboxes by its role ([scenario.md](scenario.md), "Items: the sandbox rows").

## Buoyancy

A vehicle floats on Halo 3's waves ([water.md](../../engine/native-render/water.md), "Waves as simulation state"). The converter writes what the step needs into the `vehi` engine extension (`0x3a0..0x3d8`, with `h3_behaviours` bit 4 set); the step is the engine's (`sim_objects::buoyancy`), given the values by `h3_sim` (`Extension::floater`, `Halo3Vehicle::floater`) through the vehicle behaviour seam, and run by the host (`sim_bridge::sim_vehicle`) each tick after the type's physics.

| Extension | Halo 3 field | Used as |
|---|---|---|
| `water_density` | the object's `water_density` class (`vehi +0x1b`: default, super floater, floater, neutral, sinker, super sinker, none) picks one of the five values at `+0x10..+0x20` of the water's drag element (`matg` materials `+0x24` of `liquid_thin_water`, the first global material that has one); a vehicle's `default` is super sinker | the body's density against water's: the lift is `mass / density * frac * gravity`, so 0.5 floats half under |
| `water_drag` | the same element's `drag_k`, `drag_q`, `drag_e` (`+0x0`, `+0x4`, `+0x8`) | `k` and `q` the linear and squared drag on a point's speed; `e` is carried and not applied |
| `water_box_min`, `water_box_max` | the heaviest `phmo` rigid body's shape, each side moved by its `water_physics_x0, y0, z0` and `x1, y1, z1` (`+0x38..+0x4c`) | the box whose eight corners are the floating points, object space |
| `water_center_of_mass`, `water_mass` | the same body's `center_of_mass` (`+0x60`) and `mass` (`+0x5c`) | the arm of each point and the mass its eighth carries |

`h3_convert::vehicles::water_of` builds the values (`physics_water` reads the body, `Cx::water` the material); a vehicle with no physics model, no body with a mass, a class of `none` or a box with no height gets no bit and a loss line ("no buoyancy: ..."), and the engine gives it no lift (`Source::Unlifted`), not the half-under neutral default. A Halo 2 definition, which has no water field, floats on the density its own physics model gives (`sim_objects::phmo_floats`, [the table](../../engine/notes/2026-12-10-halo-2-phmo-densities.md)); every source gives a body's density against water's 1. Each tick, for each corner under the wave surface (`sim_core::water::bodies().sample`, at the game tick) the push is along the wave's normal and the share submerged is `min(depth / box height, 1)`, the rule of Halo 1's point physics (`h1_sim::physics::forces`); the forces sum to a push on the centre of mass and a torque about it over a box's inertia. With no body of water registered the step returns the motion as it came, and the step is the engine's water phase (`sim_bridge::sim_vehicle::water`, [water.md](../../engine/native-render/water.md)), which asks the Halo 3 floater source (`h3_sim::seam::Halo3Floats`, the extension) for a vehicle of a Halo 3 definition under any sandbox, and a level with no registered body is untouched.

Read as interpretation, not traced in Halo 3's code: that the five class values are densities against water's, that a body's box is in the object's space, and the drag's use of `k` and `q`. Traced (`0x820ef198`): what `default` is, that `none` is left out of the water step, and that the water physics values are added to the shape's box. A biped or crate carries the same values in its own extension area ([objects.md](objects.md), "Buoyancy"); one with none (class `none`) has no lift (`Source::Unlifted`): it takes drag and stands on the bottom, wading and swimming are not Halo 2 and only a tag that says it floats lifts it.

## Material effects

A vehicle's `material_effects` (`foot`: impact, scrape and tire sounds and effects by surface) convert as a Halo 2 `foot` (`arsenal::Cx::foot`, by kind index and Halo 2 global material, [bipeds.md](bipeds.md), "Footsteps and landings") and `vehicle_tag` names it in `unit.obje.material_effects` (`VehicleSource.foot`). The sounds are stored through the same sink as the engine loops. A `foot` that does not convert leaves the template's, named.

## Rules and limits

- A store without the template refuses the vehicle, named (`h2 tags extract` first).
- A Halo 3 vehicle with no template (`template_of`), a type block Halo 2 has no type for (`UNSUPPORTED_TYPES`: plane, mantis, guardian) or more than one filled block refuses the vehicle, named. The Hornet's and Chopper's Halo 3 code: [notes/2026-12-06-hornet-chopper-research.md](notes/2026-12-06-hornet-chopper-research.md). A variant's object that does not convert is left off its variant, named.
- Seat flag bits 0 to 19 are Halo 2's own (bit 19 is its `invisible under major damage`). Bits 20 to 30 have no Halo 2 bit: they ride in the same seat flags word (`SEAT_FLAGS_CARRIED`) and `sim_objects::seat_ext` names them and reads them from the word a host's `seat_flags` answers. Each seat names in the losses the carried flags the sim does not run, each with its reason (`seat_flag_unrun`); a flag the sim runs has no loss line. What each does:

  | Flag (bit) | In the sim | Where |
  |---|---|---|
  | melee instant killable (20) | a melee blow that lands on a rider in such a seat kills it: the rider's damage body takes a pending kill (`damage_update::flags::PENDING_KILL`) and its next damage update depletes it. A blow on the vehicle, or on a rider in another seat, is Halo 2's hit. The blow's own damage still lands, so the kill is the shooter's | `sim_bridge::sim_seat::kill_on_melee`, called from the melee hook (`sim_melee`) once the strike is known to land |
  | blocks headshots (23) | a hit on a headshotable section (`hlmt` section flag bit 7) of such a rider lands on the first body section the hit's links name, else the first section of the damage information that is not a head and has a size; the amount is divided by that section's size. With no body section the hit lands on the head and the gap is logged once | `damage::apply` (`ApplyHost::blocks_headshots`, answered by `sim_damage_appliers`) |
  | allows exit and detach (22) | gates the turret detach: the held action tears the turret off only from a seat with the bit; a seat without it exits as a tap and never detaches. It does not gate a plain exit (named in the loss) | `unit_update::detach::hold` |
  | disallow AI shooting (27) | an AI (a unit with an actor) in such a seat does not pull its weapon's trigger; for a vehicle's own weapons, an AI rider in a driver's or gunner's such seat holds them (a passenger's seat has no say over them). A player in the seat is not held | `weapon::triggers` (`WeaponHost::ai_fire_held`, answered by `sim_weapon` through `sim_seat::ai_fire_held`) |
  | prevents weapon stowing (30) | kept in full: a passenger seat gets Halo 2's `allows weapons` (bit 5), so the Warthog passenger keeps its weapon out; a driver's or gunner's weapon is the vehicle's own. A by-design line | the converter |
  | leader preference (21) | not run: the AI picks a seat in Halo 2's guest code (the vehicle entry `0x274a50`) with no seam to rank seats | none |
  | exits to ground (24) | not run: the rider's landing is placed by Halo 2's exit action `e68c0` and fall test `e3700` (`sim_objects::biped::seat`), which have no seam to pick the ground | none |
  | closes early/late, opens early/late (25, 28, 29) | not run: Halo 2's seat has no door timing; the entry and exit animations decide it | none |
  | forward from attachment (26) | not run: Halo 2's seat aim is its own unit aim code with no seam to turn the seat's forward | none |

  The one seat flag with a Halo 2 counterpart is `prevents weapon stowing` on a passenger seat. Retail's Mongoose and Ghost seats do not set `melee instant killable` (only the Elephant driver's does). A rider with no weapon blow melees through the unit's `melee_damage` (Halo 2's hit test `0xcf3d0`), which the Spartan biped leaves empty as Halo 3's is ([bipeds.md](bipeds.md)).

  The importer reports a seat marker the model lacks and a label aliased to the template's. The unit weapon fallback, camera markers the model lacks, dropped attachments and widgets are named.
- What stays Halo 2's, piece by piece (each is named in the vehicle's losses only when it applies):
  - **Camera tracks, HUDs**: Halo 3's when it names one that converts. A vehicle, or a seat, that names none (or none the HUD step draws) keeps the template's, because Halo 2's camera needs a track and a seat shows its HUD from the template's `nhdt`; that is a named loss per seat.
  - **Phantom**: Halo 3's box and its four sphere sets. Halo 2 builds the hover box from the box (`0x205510`, [rebuild-vehicles.md](../h1/objects/rebuild-vehicles.md)) and the wheel phantom from the sets, the friction loop reading point `i`'s contact from sphere `i` (`sim_objects::vehicle_body`), so a vehicle of more than eight friction points needs the second set; the set headers and shape indices are the loader's (`0x205550`). A vehicle Halo 3 gives none keeps the template's box, named, since Halo 2's hover lift casts against it. Halo 3's `phmo` phantoms (push volumes) are the object path's, not a vehicle's (`phantoms::phantoms_from_physics`).
  - **Vehicle flags**: the four AI bits Halo 2's AI reads (8, 11, 12, 13) are Halo 3's. Halo 3's other bits (no friction with driver, door opening, autoaim, does not require driver, hovering, noncombat, causes collision damage, huge physics group, wheelie hack, auto turret) have no Halo 2 bit proven to mean the same and are named when set; Halo 2's low bits (the physics wakes) and its own high bits stay the template's, since Halo 2's type code reads them.
  - **Speeds**: a jeep, tank or Chopper block has no speed numbers (those vehicles drive on Halo 3's engine, gears and wheel, `DRIVE_FIELDS`), so Halo 2's cap and rates are the template's, each named with its value.
  - **Damage**: the vehicle's body and section damage is Halo 3's ([above](#how-it-works)); its melee and obstacle-smash effects are Halo 3's. Halo 3's `collision_damage`, `boost_collision_damage`, `exit_and_detach_damage`, the boost responses, `eviction_melee_*`, `boarding_melee_response` and `melee_sound` have no Halo 2 slot and are named when set.
  - **Sounds**: the engine loop, the suspension sound, the material effects and the weapons' sounds are Halo 3's. The engine loop's pitch and gain curves are the template's functions. The crash sound stays the template's (Halo 3's vehicle has no such slot; its impacts are the material effects'), and the gear shift sound is left out.
- Damage is the vehicle's own: its Halo 3 `hlmt` damage information (body and shield vitality, stun and recharge, each damage section's name, health, stun and recharge) is written into the `hlmt`'s `new_damage_info` by the biped path (`characters::damage_information`, [bipeds.md](bipeds.md) "Shields and damage"), read by `vehicles::model_damage`. Halo 2's section effects machinery runs on those sections; each section's instant responses, the two damage reporting types and the materials are carried as for a biped ([bipeds.md](bipeds.md), "Shields and damage"), and what Halo 2 has no field for is a named loss. A vehicle whose `hlmt` has no damage information is named.
- The automated turrets (Last Resort's security camera, Sandtrap's `shrine_defender`, Snowbound's `cov_defender`) have no Halo 2 counterpart and no row: named, not converted ([sandbox-audit.md](sandbox-audit.md)).
- The Hornet's speeds are derived, not copied: Halo 3 has none. Its drag is the terminal speed (`vtol_speeds`), so the native update does not run it again; its lift arms and propellers are the graph's object overlays driven by the functions above (the Pelican template's handlers answer `thrust`, `hover` and `engine_rpm`); the lift arms' angles are not run by the physics. The Chopper's bank also costs its leaning side friction, run as a drift toward the lean (`h3_sim::vehicle::bank_slip`), not per friction point.
- Root fields both games name alike carry when Halo 3 has them (`VEHICLE_FIELDS`: flipping angular velocities, crouch time, seat accelerations, blur speed). A type block number Halo 2 divides or stands still on (`DRIVE_MUST_BE_POSITIVE`: engine, wheel, forward speed, acceleration) that Halo 3 holds at zero keeps the template's, named; so does a jeep or tank with no gears. The Prowler (scout block) carries zero speeds, so its are derived from its thrust and drag instead of kept; the Elephant (tank block: engine and gears, no speeds) is held to the same check. A scout or tank block's numbers no Halo 2 field takes are named per vehicle.
- The graph is converted as any `jmad`: a graph whose one animation is over `animation::ANIMATION_BLOB_MAX` (the map arena less the larger mode store) refuses, and the vehicle is stored without animation, named. Resources are packed to `0x8000` bytes (`RESOURCE_TARGET`).
- A vehicle is placed through the Halo 2 collection holding its Halo 2 tag alone with the row's variant: the warthog is held by two (`single_vehicles\warthog`, `warthog_gauss` with variant `gauss`), so the chaingun and troop warthogs take the first and the gauss warthog the second ([scenario.md](scenario.md)).
- Under `halo1`, the owner's pick sends the Banshee to the Ghost; Halo 1's sandbox has a Banshee row of its own, which an alias may not override, so it stays the Halo 1 Banshee.

## Evidence

- `trak` (`h3-map/src/defs/trak.txt`) is Halo 2's layout with Halo 3's twelve-byte block header (root `0x10`, point `0x1c`), written from the layout, not yet read from a retail map: `disc_every_typed_tag_of_guardian_reads_and_writes_back_to_its_bytes` round-trips it where a Guardian tag exists, and `disc_riverworld_vehicles_convert_over_their_halo_2_kinds` reads the warthog's track.
- Field names, offsets and enum values: Assembly's retail Halo 3 `vehi.xml`, carried into `h3-map/src/defs/vehi.txt` (`cargo xtask gen h3-def`); it round-trips byte for byte on Guardian's and Riverworld's vehicles (`tag_tests`, disc tier). Halo 2's: `tags::defs` `unit.txt`.
- Units, read from both games' retail tags ([notes/2026-12-06-vehicles-evidence.md](notes/2026-12-06-vehicles-evidence.md)): Halo 3 keeps the drive's turn angles in radians and Halo 2 in degrees (the Banshee's 9.4248 against 540); speeds, seat, friction and hover layouts agree by name.
- The `hlmt` variant layouts of both games and Halo 3's `phmo` masses: the same note.

## Not verified

- The moving parts are not played yet: that the Halo 2 handlers' values for a name sit in the range a Halo 3 function maps, and that each template vehicle's handlers answer the names its Halo 3 vehicle uses (a Hornet propeller, a Banshee flap, the Warthog chaingun's `barrel_spin`, a Scorpion tread). Run each vehicle and watch the overlays; a name no handler answers reads 0 and the part stays still.

- Every test of this page: `cargo xtask test -p h3-convert` (unit), `H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3-convert --disc` (`disc_riverworld_vehicles_convert_over_their_halo_2_kinds`, `disc_elephant_prowler_and_plasma_cannon_convert`, `disc_riverworld_hornet_and_chopper_convert_with_the_extension`), `cargo xtask test -p h3-map --disc`, `cargo xtask test -p cmd-h1`.
- Buoyancy in a running game: the step and the water phase are tested on plain values and on the converter's output, not yet run on a level with waves or on a biped or crate (writing a biped's drag through `b77d0` is unwatched) (the interpretations under [Buoyancy](#buoyancy) stand until read from Halo 3's code and watched on Riverworld's river).
- That Halo 2 drives a converted vehicle as Halo 3 does: a game run under the `halo3` sandbox. The Prowler on the Ghost's drive (speeds derived, turning the Ghost's) and the Elephant on the Scorpion's (engine, gears and mass Halo 3's, turning the Scorpion's) are the nearest kinds, not checked against Halo 3's handling; the Hornet's drag formula (`vtol_drag`, with a factor of the speed the scout's drag lacks) is unchecked against `0x82375b18`. Nor are the Hornet on type 3 (a player-flown type 3 is new: retail's are AI-flown) and the Chopper on the jeep.
- The action's bit in the control flags (`detach::ACTION`, bit 3): the entry's action word reaches the flags through guest code (`1505f0`, `c6de0`), and the bit is a guess until read from a running unit while X is held. Nor is it known that body `+0x2ec` is free of Halo 2's own writes (a differential run of the unit update would show it).
- Halo 2's tap-to-exit in a turret seat: the retail reply to the entry (`14f820`) tests the action pressed or held (`0x14fae1`) for the seat exit, so it likely fires on the press and the hold never completes. It is not suppressed: that needs the entry's action bits cleared in `players_before` before `14f820` for a player seated in a detachable turret, which in turn hides the button from the flags; the cut is undecided.
- The detach in a running game: the rule and its seam are tested, but no game-layer glue polls a player's held action on a turret (the interaction record's kind and target, `HOLD_TICKS` held) and submits the delete and give (the agent API's `Call::ObjectDelete` and `Call::Give` are the calls to submit, the turret's rounds read from its gun's magazine). Until it does, a placed turret is only the seat prompt. Whether the converted `weap` has a model to carry, and Halo 3's real hold time, are unchecked.
- That Halo 3's seat animations play through Halo 2's unit code under the template's seat flags, and that every seat enters, drives, rides and boards in a running game (Mongoose passenger, Warthog gunner and passenger, Hornet side seats, Chopper, Elephant and Prowler seats): the flags, markers and labels are tested, the play is not. Whether the rider's graph has a mode for an aliased label, and whether a Halo 3 graph's mode names are seat labels, are unchecked.

## Related

- [import.md](import.md) (slice 13), [sandbox-audit.md](sandbox-audit.md), [weapons.md](weapons.md), [animation.md](animation.md), [objects.md](objects.md), [scenario.md](scenario.md), [tags.md](tags.md)
- [notes/2026-12-06-vehicles-evidence.md](notes/2026-12-06-vehicles-evidence.md), [notes/2026-12-06-hornet-chopper-research.md](notes/2026-12-06-hornet-chopper-research.md)
