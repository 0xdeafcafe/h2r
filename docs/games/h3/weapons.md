# Halo 3 weapons and equipment as Halo 2 items

Status: Partly built (slice 13 of [import.md](import.md)). Weapons, grenades and the red and blue powerups convert with their projectiles, damage effects, world models, and Halo 3's own effects and sounds (the parts Halo 2 plays: sounds and damage), tuned from the Halo 3 tags, and name the Spartan's or the Elite's first-person graphs and their HUDs at the keys the biped and HUD steps store. Decals, particles and lights of an effect convert close to Halo 3's; its other parts are left out by name. The Halo 3 kinds Halo 2 lacks (the Spartan laser's weapon type and charge trigger, the sword charge, lock-on times, the empty and clang melee, the spike and firebomb projectile blocks, the four-slot grenade table) are written into the engine extension of the converted tags, in Halo 3's format ([Halo 3 fields](#halo-3-fields)). The `halo3` sandbox is not offered until the store holds its player bipeds. Disc tier not run. What every multiplayer map holds and what becomes of it: [sandbox-audit.md](sandbox-audit.md).
Code: `crates/games/h3-convert/src/arsenal.rs` (`convert_item`, `convert_item_with`), `crates/games/h3-convert/src/effects.rs` (`convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`item_step`, `item_kind`, `ItemSounds`), `crates/tools/workspace/src/sandbox.rs` (`resolve`), `content/halo3/sandboxes/halo3.sandbox.yaml`, `content/halo3/package.toml`. Tests: `h3-convert/src/arsenal_tests.rs`, `h3-convert/src/effects_tests.rs`, `workspace/src/sandbox_tests.rs`, `h3-map/src/tag_tests.rs`, `cmd-h1/src/h3_store_import_tests.rs`.
Switch: none. A level takes the `halo3` sandbox through the `game.sandbox` setting ([asset-store.md](../h1/asset-store.md)).

The level step of `h2 import halo3` converts each weapon and equipment row of `halo3.sandbox.yaml` that the map holds into Halo 2 tags under `halo3\`, at the row's path. A Halo 3 level still places Halo 2's items (its native sandbox is `halo2`, [scenario.md](scenario.md)); a build for the `halo3` sandbox swaps each placed item by role to the converted Halo 3 tag. Every value is copied from the Halo 3 tag's field of the same meaning, named in our typed definitions; what has no Halo 2 home is a named loss.

```mermaid
flowchart LR
  rows[halo3.sandbox.yaml rows] --> step[h3_store_level::item_step]
  step --> conv[arsenal::convert_item]
  conv --> weap[weap or eqip]
  conv --> proj[proj per barrel]
  conv --> jpt[jpt! per damage slot]
  conv --> model[hlmt, mode, coll]
  conv --> effe[effe per effect slot]
  effe --> snd[snd! through ItemSounds]
  weap --> store[store: halo3 keys]
  proj --> store
  jpt --> store
  model --> store
  effe --> store
  snd --> store
  store --> build[build for the halo3 sandbox: placed items swapped by role]
```

## How it works

`item_step` walks the Halo 3 file's `roles`. For each `weap` or `eqip` row it picks the kind (`item_kind`), finds the tag in the map by its path less `halo3\`, and calls `arsenal::convert_item`. A row the map lacks is counted as absent; a row whose kind Halo 2 has no counterpart for, or whose chain fails, is an error under the row's key, so the sandbox drops the row and names it. The tags are put once each, sharing the object step's written keys; the render models' material keys join the level's shaders: a stored Halo 3 shader where a native family covers the render method, a placeholder otherwise ([materials.md](materials.md), "Object materials").

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `weap` | `weap` | type 2, bounding sphere, `hlmt`, the render model as its predicted resource; the item layer (flags 0 to 2, message index, sort order, ground scales); the weapon fields of `WEAPON_FIELDS` (heat, zoom, autoaim, magnetism, deviation, movement penalties, age, power and movement rates, first-person offset and scope); `weapon_flags` bits both games share (the whole word goes in the extension); secondary trigger mode; class and name; weapon type (0 to 5) and multiplayer weapon type; the melee damage slots of `MELEE_DAMAGE` (the three combo hits and the lunge are Halo 2's slots); the extension ([Halo 3 fields](#halo-3-fields)); `first_person` ([First person and HUD](#first-person-and-hud)); `hud` |
| `weap` magazines | magazines | flags, rounds recharged, initial, maximum, loaded, inventory, reload and chamber times, rounds reloaded |
| `weap` `new_triggers` | triggers | flags, input, behaviour (`trigger_behavior`: 6 and 7 keep spew and latch), barrel indices, prediction, autofire, actions, charging times (charging, charged, overcharged action, cancelled throw), illumination, spew time; the sidecar `h3_triggers` element ([Halo 3 fields](#halo-3-fields)) |
| `weap` barrels | barrels | flags 0 to 13, rate of fire, spin, shots per fire, recovery, magazine, rounds per shot, tracers, marker, prediction, noise; error and the second (dual wield) error profile ([Barrel slots](#barrel-slots)); dual wield damage scale; distribution; projectile, damage effect; ejection, illumination, heat, age, overload, angle change; the rates Halo 2 caches; firing effects' shot counts and damages; the sidecar `h3_barrels` element |
| `eqip` | `eqip` | type 3, the same header and item layer; powerup type, grenade type and time ([Equipment](#equipment)) |
| `proj` | `proj` | type 5, its model when it has one; flags 0 to 9; the flight of `PROJECTILE_FIELDS` (radii, arming, timer, velocities, guidance, gravity and damage ranges); velocity change distance and its inverse; every damage slot; material responses mapped to Halo 2's global materials; the `brute_grenade`, `fire_bomb_grenade` and `conical_spread` blocks in the extension |
| `jpt!` | `jpt!` | radius, cutoff, side effect, category, effect flags 0 to 1, damage flags but bit 11, area core, damage bounds, cone angles, stun time, acceleration, rider scales, damage labels, AI stun, shake and EMP radii, camera impulse and shake (`DAMAGE_FIELDS`), player responses' scalars |
| `hlmt`, `mode`, `coll` | the same | as [objects.md](objects.md): the world model; the collision with a BSP physics slot per BSP, as a Halo 2 item has no `phmo`. A weapon or equipment whose `hlmt` names a `phmo` and no `coll` gets a `coll` built from the `phmo`'s solid shapes ([objects.md](objects.md), "Collision from the physics model"); a projectile does not (Halo 2 flies it as a point) |
| `jmad` | `jmad` | the world model's graph (reload, fire and ammunition counters on the world model), as a vehicle's (`characters::graph_out`, [animation.md](animation.md)); the `hlmt` names it |
| `effe`, `snd!` | the same | each effect or sound slot below ([Effects and sounds](#effects-and-sounds)) |

### Effects and sounds

Every slot that names an effect or a sound takes Halo 3's own: an `effe` is converted (`effects::convert`) and written once at its Halo 3 path under `halo3\`; a `snd!` is stored once through the import's sound sink (`ItemSounds`, the same XMA2 to Xbox ADPCM path as the level's sounds, [sound.md](sound.md)). A slot whose effect has no part Halo 2 plays stays empty, named. An effect's particle systems become Halo 2's ([Particles](#particles)). Keeping Halo 3's own particle runtime and decals is designed in [h3-particles.md](../../engine/native-render/h3-particles.md).

| Slots (Halo 2, from Halo 3's of the same name) | Table |
|---|---|
| weapon: creation, collision sound, detonating, detonation, ready, overheated (`overheated`), detonation (`detonation`), pickup, zoom in, zoom out | `WEAPON_EFFECTS` |
| weapon damage: item detonation, ready, overheated, detonation (`detonation_damage_effect_230`) | `WEAPON_EFFECT_DAMAGE` |
| magazine: reloading, chambering | `MAGAZINE_EFFECTS` |
| trigger: charging; its charging damage effect | `TRIGGER_EFFECTS` |
| barrel firing effect: firing, misfire, empty; their damages | `FIRING_EFFECTS` |
| projectile: creation, detonation started, airborne and ground detonation, super detonation, detonation sound, flyby sound, impact (`object_impact_effect`) | `PROJECTILE_EFFECTS` |
| damage effect: its sound | `damage` |
| an effect part naming a `proj` (a firebomb's sibling projectiles) | a part of type `obje` naming the converted `proj` (`effects::type_group`); the projectile converts with its own effects (`Cx::projectile`, a projectile that spawns itself names the tag being written) |
| projectile material effects (`foot`, first element's `effects`: an effect per global material) | the `effect` of the `proj` material response of that material; a material with no response gets an impact response (chance 1, any angle and speed), `Cx::material_effects` |
| a biped's or vehicle's material effects (`foot`, every kind) | a Halo 2 `foot` at the Halo 3 path, by `Cx::foot` ([bipeds.md](bipeds.md), "Footsteps and landings"; [vehicles.md](vehicles.md)) |

| Halo 3 `effe` | Halo 2 `effe` |
|---|---|
| loop start event, locations (marker names) | the same |
| events: skip fraction, delay and duration bounds | the same |
| a part naming a `ligh` | a part of type `ligh` naming the converted light (`effects::light`, `Cx::light`): `type` sphere or frustum (Halo 2's projected cone), `maximum_distance` as radius, specular radius and a frustum's cutoff, the colour function's first colour word as the diffuse and specular colours (a warm white when unreadable), `destroy_light_after` as the duration, brightness 1; the gel, the lens flare and the intensity function are named losses |
| a part naming a `snd!` or `jpt!` | a part of that type naming the stored sound or converted damage effect, with its environment, location, velocity, cone, angular velocity, radius modifier and scale bits |
| a part naming a `decs` | a part of type `deca` naming the converted decal (`effects::decal`, `Cx::decal`): the first `decal_system` element's radius, lifespan and decay ranges as the radius, lifetime and decay bounds (30 s when no lifespan), `maximum_overlapping` as the overlap (4 when 0), white tint, and the render method's `base_map` (else `alpha_map`) as the `halo3\<path>.bitm` the bitmap step stored, as a `prt3`'s; the render method's blend and parameters, the clamp and cull angles, the distance fade and further elements are named losses |
| parts of other kinds (contrails, light volumes, beams, screen effects, shield impacts, ripples, lens flares), accelerations, looping sound, conical distribution | not written, named |
| `particle_systems` (one emitter each) | a Halo 2 particle system with one emitter, its `prt3` converted ([Particles](#particles)); one that does not convert is named |

### Particles

A Halo 3 particle system (`effe` `particle_systems`, `prt3`) is converted by `particles::convert_prt3` and `particles::spec` (`crates/games/h3-convert/src/particles.rs`) into the values the Halo 1 conversion's builders take (`h1_objects::particles`: `particle`, `particle_system`), so a muzzle flash, an impact or an explosion plays through Halo 2's particle renderer. The conversion is close to Halo 3's, not exact.

| Halo 3 | Halo 2 |
|---|---|
| `prt3` render method `alpha_map` (else `base_map`) | the `prt3` bitmap parameter: the `halo3\<path>.bitm` the bitmap step stored; its size sets `lod_offset` |
| render method `blend_mode` | the stem: `additive`, `add_src_times_srcalpha`, `add_src_times_dstalpha`, `multiply_add`, `maximum` on `particle_additive`; every other option on `particle_alpha_blend` (Halo 2's retail stems, from the Halo 2 disc's `beavercreek.map`) |
| `prt3` `palette` texture (a gradient bitmap) | the emitter tint: the average colour of the gradient's far half, scaled to full strength (`particles::palette_tint`); white without a palette |
| `prt3` `frames`, a sheet of several, whose bitmap has a sprite sequence of two or more | the bitmap's sprites (the converted `bitm` carries them), the `frame` property a ramp 0 to 1 over the particle's life, `prt3` flag `0x8` (the last sprite is the end), so the sprites play in order |
| `prt3` `frames`, a sheet whose bitmap has no sprites | the first frame as the static `uv_window` |
| emitter angles (`ending_interpolant_function_2`, `_3`, degrees; the larger maximum) | the emission cone, the emitter's `velocity_input` in degrees; a globe with no angle is 180 |
| emitter physics (`particle_movement_flags` bit 0, the `movements` stage of type physics) parameters 0, 1, 2 | a `pmov` tag `halo3\particle_physics\g<0>_d<1>_t<2>` (hundredths, `n` for minus) of one kind 0 stage, the three as constant parameters 0, 1, 2, the emitter's `movement` |
| emitter starting count (`ending_interpolant_function_4`), emission rate (`_6`) | count: `starting + rate x event duration`, the event given one tick at least |
| emitter lifespan (`_7`), initial velocity, alpha | lifespan, initial speed, emitter alpha |
| emitter size times its two scale multiples (maximum) | the size (half the sprite's width) |
| scale multiples and alpha that are curves of the particle's age (type 8 functions, input `particle_age`, no output modifier) | the size and alpha over the particle's life: the `prt3` copy's `size` and `alpha` properties, input 0, a linear key function through the curve at 0, 1/3, 2/3 and 1 of the life, as a fraction of the largest value (`particles::age_samples`, `with_curves`; the copy's key adds the samples, `curve_key`) |
| `location_index` | the system's location |

Each function's output range is the two big-endian floats at `+4` and `+8` of its bytes (the emission rate's, when those are zero, at `+0x10` and `+0x14`); a range is taken at its middle, a scale or alpha curve at its maximum. Physics parameter 0 reads as the gravity scale (1 on sparks and casings, 0 on a plain particle, -0.1 to -0.4 on smoke and fire, which rise), 1 as the drag (1 to 10, most 3 and 4) and 2 as a third value (0 to 5, most 0) (Halo 3 weapon effects, [note](notes/2026-12-07-h3-particles-emitter-mapping.md#second-reading)); the values are written as they are, on the reading that Halo 2's kind 0 stage has the same ids and stage words (**S**, until a game run shows sparks fall and smoke rise). Left out, named (`particles::LOSSES`): the palette's colour over a particle's age (one colour for its life), the emission shape (every system is Halo 2's point emitter), the collider, wind and swarm movements, rotation, curves of another input or with an output modifier, curves with a `0xa` piece, curve shapes finer than four keys, the `prt3` attachments and its collision and death effects. A `prt3` or a system that does not convert (no stem, no bitmap in the map, no particles, no size) is named under its key and leaves that system out; the rest of the effect converts. A caller with no Halo 2 stems (`arsenal::convert_item_with`) leaves every system out, counted.

A unit weapon (`ItemKind::UnitWeapon`, one a vehicle holds) converts the same way and may have no model, as retail Halo 2's `ghost_gun` names none ([vehicles.md](vehicles.md)).

### Halo 3 fields

A `weap` and a `proj` are written in Halo 3's format (`built` in `arsenal.rs`: the `h2ex` signature and the whole root, the `·h3` marker, [tag-definitions.md](../../formats/tags/tag-definitions.md), "Engine extensions"). A Halo 3 field with a Halo 2 field of the same meaning is in Halo 2's field and nowhere else; the rest is in the extension, with the layouts and the reading side in [h3-weapons.md](weapon-sim.md), "The extension bytes".

| Halo 3 | Where | Written by |
|---|---|---|
| weapon flags (whole word), secondary flags, weapon type (0 to 9; 7 the Spartan laser), melee damage reporting type | `weap` `h3_weapon_flags`, `h3_secondary_flags`, `h3_weapon_type`, `h3_melee_damage_reporting_type`; Halo 2's `weapon_flags` and `weapon_type` keep the shared bits and 0 to 5 | `weapon_extension` |
| empty and clang melee damage and response, the clang effect | `weap` `empty_melee_*`, `clang_melee_*`, `clang_effect`, each converted as any damage or effect slot | `Cx::weapon` |
| a trigger's behaviour (0 to 7), charged drain rate, lock-on hold, acquire and grace times; charging continuous damage response, discharge effect and damage effect | `h3_triggers`, one element per trigger; the charging, charged, overcharged and spew fields are Halo 2's | `trigger_extension` |
| a barrel's flag word, look-pitch error rates and power, damage reporting type | `h3_barrels`, one element per barrel; heat and age per round are Halo 2's | `barrel_extension` |
| `brute_grenade` (the spike's spin, drag and attach numbers), `fire_bomb_grenade` (projection offset), `conical_spread` (counts, exponent, angle) | `proj` `brute_grenade_*`, `fire_bomb_projection_offset`, `conical_spread_*`; `h3_blocks` says which blocks the source had | `projectile_extension` |
| the `matg` grenade table: four slots (fragmentation, plasma, spike, firebomb) of maximum count, throwing effect, pickup `eqip` and projectile | slots 0 and 1 fill Halo 2's `grenades` block (count, throwing effect, pickup, projectile); `matg` `h3_grenades` holds only slots 2 and 3 | `player_globals::sheet_record` |

`arsenal::convert_grenades` converts what the four slots name, as dependencies of the globals sheet: the throwing effect as an effect, the pickup as an `eqip` of grenade type 0 to 3 (the same value in `grenade_type`; powerup type 6), the projectile as a `proj` with its chain. The sheet's tags and losses carry them into the store ([player_globals.rs](../../../crates/games/h3-convert/src/player_globals.rs)). The sheet converts without a sound store, as its falling damage effects do, so the effects of the spike and firebomb play no sound until it is given one (a named loss per sound).

### Barrel slots

Halo 2's barrel is Halo 3's less the look-pitch error, the campaign age and the secondary and crate projectiles; the look-pitch error is in the sidecar, the age per round is Halo 2's `+0xa8`.

| Halo 2 | Halo 3 |
|---|---|
| `+0x38`, `+0x3c` | error acceleration and deceleration time (`+0x38`, `+0x3c`) |
| `+0x48`, `+0x4c` | the second error profile's times (`+0x54`, `+0x58`) |
| `+0x50`, `+0x54` | their inverses |
| `+0x58`, `+0x5c` | minimum error, error angle (`+0x64`, `+0x68`) |
| `+0x70`, `+0x74`, `+0x78` | the second minimum error and error angle (`+0x7c`, `+0x80`) |
| `+0xc4` to `+0xe0` | the inverse of each time (`BARREL_RATES`); a zero time is 1000 per second |

### First person and HUD

| Halo 2 | From |
|---|---|
| `first_person` element `animations` | each Halo 3 `first_person` element whose graph is under `objects\characters\masterchief\fp\weapons\` (`FIRST_PERSON_GRAPHS`, the Spartan's) or `objects\characters\dervish\fp\weapons\` (`ELITE_FIRST_PERSON_GRAPHS`, the Elite's): the graph's own key, `halo3\<path>.jmad`, which the biped step stores (`characters::first_person_graph`) |
| `first_person` element `model` | the element's first-person weapon model, converted here as a `mode`, skinned or rigid (`model::to_halo1_skinned`, [animation.md](animation.md)) |
| `hud` (`+0x2b0`) | `halo3\<chdt path>_h3_hud.nhdt`, the HUD step's `nhdt` for the weapon's `hud_interface` (`hud_key`) |

The keys are named, not checked: a build for `halo3` that reaches one the store lacks fails naming it. The import stores them in its biped and HUD steps.

### Equipment

| Role | Halo 2 |
|---|---|
| `equipment.grenade.frag` | powerup type 6, grenade type 0 |
| `equipment.grenade.plasma` | powerup type 6, grenade type 1 |
| a red powerup (`multiplayer_powerup` flavour 0) | over shield: type 2, 60 seconds |
| a blue powerup (flavour 1) | active camouflage: type 3, 45 seconds |

A Halo 3 `eqip` has no grenade field (Halo 3's globals list its grenades), so the role decides the grenade type; the globals' table converts its four pickups by their slot (0 to 3). Halo 3 keeps a powerup's time in the game variant, so the time is retail Halo 2's.

## Interfaces

- `h3_convert::arsenal::convert_item(set, id, prefix, halo2_globals, kind)` returns an `objects::Object`: the item first, its chain, the material keys and the losses. `convert_item_with(.., sounds)` takes the sound store (`Sounds`: a Halo 3 `snd!` to its stored key, or why not); without one every sound slot is empty, named.
- `h3_store_level::item_step` reads `Rows::halo3`, writes `LevelStep::items`, `items_converted`, `items_failed`, `items_absent`, and returns the losses, recorded under `items_key` (`halo3\<scenario>\items`) when the key was written, else under the item's key.
- `workspace::sandbox::resolve` offers `halo3` when the store has `halo3\` tags and both player bipeds; `checkout_dirs` reads `content/halo3/sandboxes`. The `halo3` package (`content/halo3/package.toml`) carries the sandbox item.

## Rules and limits

- The tables are `(Halo 2 path, Halo 3 name)` pairs of the two typed definitions (`tags::defs` `item.txt`, `proj.txt`, `jpt_.txt`; `h3-map` `defs/weap.txt`, `eqip.txt`, `proj.txt`, `jpt!.txt`). `put` writes a value in the kind the Halo 2 field holds; an unknown span takes its little-endian bytes.
- A weapon (other than a unit weapon) or equipment with no model, a barrel projectile that does not convert, a grenade type other than 0 to 3, and a powerup of another flavour refuse the item, named. A damage slot that does not convert is left null, named.
- Named losses, each under the tag's key: an effect's decals and other parts Halo 2 does not play, and what a converted particle does not carry ([Particles](#particles)) ([Effects and sounds](#effects-and-sounds)); the projectile's material effects beyond the first `foot` element and for materials Halo 2 has no name for, and flyby damage response; a magazine's reloading and chambering damage effects (no Halo 2 slot); a barrel's optional secondary firing effect; the power-on, power-off and age effects, the deployed vehicle, the tossed and aged weapons and the weapon's material effects (a weapon has none in the multiplayer set); a first-person weapon model that does not read as rigid (the hands animate with no weapon drawn); a first-person element of a character other than the Spartan and the Elite; a world model graph that does not convert ([animation.md](animation.md), "Rules and limits"), the physics model of an item that has a collision model (Halo 2 items have none), a projectile's physics model; damage flag bits and enum values Halo 2 has none for (turn-physical responses); the secondary and crate projectiles; player responses' functions; damage responses (`drdf`); a magazine's ammunition equipment. Halo 3's weapon and barrel flag bits, weapon types, trigger behaviours, melee kinds, lock-on times and projectile blocks are not losses: they ride in the extension ([Halo 3 fields](#halo-3-fields)); whether the game runs them is [h3-weapons.md](weapon-sim.md)'s later slices.
- Thrown grenades are Halo 3's table: the globals sheet names each slot's projectile, pickup and throwing effect; a build that reads the sheet throws them, and a converted frag grenade picks up as slot 0.
- Weapon class and name are Halo 3's: a unit holds a weapon only when its graph has the pair, so Halo 2's bipeds hold them only once the biped slice gives a graph with Halo 3's classes.
- Equipment with no Halo 2 kind is not converted by its role, named: the custom powerup, and the deployable equipment (bubble shield, trip mine, power drain, regenerator, radar jammer, instant cover, grav lift, flare, each with a role row; halo2 and halo1 rows are `none`).
- Halo 3 has its own beam rifle, fuel rod (`flak_cannon`) and sentinel beam (`sentinel_gun`), each a row. Roles Halo 2 or Halo 1 have and Halo 3 lacks are aliases or `none` in `halo3.sandbox.yaml`: Halo 1's plasma cannon is the fuel rod, the brute plasma rifle the plasma rifle; the SMG is `weapon.smg`, its own weapon (Halo 2 and Halo 1 alias it to their automatic rifle), and the detached machine-gun turret and plasma cannon are `weapon.turret.machinegun` and `.plasma` (heavy weapons by Halo 3's own flags and movement penalty; `none` under Halo 2 and Halo 1; [vehicles.md](vehicles.md), "Detaching a turret"); ammunition, health, speed and vision are dropped. Vehicles have rows of their own ([vehicles.md](vehicles.md)). Its characters are all `none`: Halo 3's are not converted, so a level's AI spawns are dropped under `halo3`.
- Halo 3's own roles are aliases in `halo2.sandbox.yaml` and `halo1.sandbox.yaml`, the nearest of their own: the mauler the shotgun, the spiker the plasma rifle, the gravity hammer the energy sword, the Spartan laser the rocket launcher, the spike and firebomb grenades the plasma grenade (the converter's own table, in the extension, has four slots), the custom powerup the overshield, the missile pod the rocket launcher; the deployable equipment is `none` ([scenario.md](scenario.md)).

## Evidence

- Field names, offsets and enum values: Assembly's retail Halo 3 plugins `weap.xml`, `eqip.xml`, `proj.xml`, `jpt!.xml`, carried into `h3-map/src/defs/`; the four layouts round-trip byte for byte on every Guardian tag of their group (`h3-map` `tag_tests`, disc tier).
- Shared bits and values (plugin names, both games): barrel flags 0 to 13; projectile flags 0 to 9; magazine flags 0 to 1; weapon types 0 to 5; material responses 0 to 6; detonation timer starts; damage flags 0 to 15 but 11; damage categories 0 to 12; trigger behaviours 0 to 5; weapon flags 0 to 12, 14 to 17, 19, 22 to 27 (dual wield 22, 23), 29.
- Halo 2's powerup and grenade values: retail `frag_grenade` (6, 0), `over_shield` (2, 60 s), `active_camouflage` (3, 45 s), read from the extracted store.
- Halo 2's barrel `+0x38..+0x54` and `+0x70..+0x78` as error times, rates and the second error: the Halo 1 conversion's barrel words (`h1_objects::arsenal`, [objects-build-weapons.md](../h1/objects/objects-build-weapons.md)).

## Not verified

- The light colour: Halo 3's colour function bytes are read as a colour word at `+4` (alpha, red, green, blue), not checked against a retail light; that Halo 2 plays a converted light and a material effect (the muzzle flash, the plasma impact on metal), that `foot` element 0 is the one a projectile uses, and the new impact response's defaults: a game run. The `ligh` and `foot` round trip (`h3-map` `tag_tests`, disc tier).
- The disc tier: `disc_the_spartan_laser_carries_its_halo_3_kinds`, `disc_the_plasma_pistol_charges_in_halo_2_s_fields`, `disc_the_missile_pod_carries_its_lock_on_times`, `disc_the_grenade_table_converts_on_guardian_and_valhalla`, `disc_guardian_s_rifles_and_magnum_convert_with_halo_3_tuning`, `disc_guardian_s_frag_grenade_converts_as_a_halo_2_grenade`, `disc_guardian_s_assault_rifle_fires_halo_3_s_effects_and_sounds` and `disc_guardian_s_new_rows_and_a_unit_weapon_convert` (`H3_ISO=... H2_DISC=... cargo xtask test -p h3-convert --disc`); the `effe` round trip (`h3-map` `tag_tests`).
- That Halo 2 plays a converted effect's sounds at Halo 3's markers and timings: a game run.
- That Halo 2 fires a converted weapon with Halo 3's rate, spread and projectile: a game run under the `halo3` sandbox, once the biped is in the store.
- Whether Halo 3's angle and gravity units match Halo 2's in every copied field (both plugins name them alike).
- The particle mapping: that the emitter's `ending_interpolant_function_4`, `_6` and `_7` are the starting count, emission rate and lifespan (read off Guardian's assault rifle `fx\firing`: 1, 14.7 to 15, 0.1 to 0.115 s on the flash; 2 to 1, 0.5 to 0.35 s on the smoke), the size and the scale of a Halo 3 particle against Halo 2's, and how the flash, impact and explosion look in a game run. The `prt3` layout (`h3-map` `defs/prt3.txt`) is read off the same tags; the disc tier round trip (`tag_tests`) covers it.

## Related

- [import.md](import.md) (slice 13), [sandbox-audit.md](sandbox-audit.md), [objects.md](objects.md), [scenario.md](scenario.md), [tags.md](tags.md)
- [asset-store.md](../h1/asset-store.md), "The sandbox table"
- [objects-build-weapons.md](../h1/objects/objects-build-weapons.md): the Halo 1 precedent
