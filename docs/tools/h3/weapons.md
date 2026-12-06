# Halo 3 weapons and equipment as Halo 2 items

Status: Partly built (slice 13 of [import.md](import.md)). Weapons, grenades and the red and blue powerups convert with their projectiles, damage effects and world models, tuned from the Halo 3 tags, and name the Spartan's first-person graphs and their HUDs at the keys the biped and HUD steps store; effects and sounds are left out by name. The `halo3` sandbox is not offered until the store holds its player biped. Disc tier not run.
Code: `crates/tools/h3convert/src/arsenal.rs` (`convert_item`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`item_step`, `item_kind`), `crates/tools/workspace/src/sandbox.rs` (`resolve`), `content/halo3/sandboxes/halo3.sandbox.yaml`, `content/halo3/package.toml`. Tests: `h3convert/src/arsenal_tests.rs`, `workspace/src/sandbox_tests.rs`, `h3map/src/tag_tests.rs`, `cmd-h1/src/h3_store_import_tests.rs`.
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
  weap --> store[store: halo3 keys]
  proj --> store
  jpt --> store
  model --> store
  store --> build[build for the halo3 sandbox: placed items swapped by role]
```

## How it works

`item_step` walks the Halo 3 file's `roles`. For each `weap` or `eqip` row it picks the kind (`item_kind`), finds the tag in the map by its path less `halo3\`, and calls `arsenal::convert_item`. A row the map lacks is counted as absent; a row whose kind Halo 2 has no counterpart for, or whose chain fails, is an error under the row's key, so the sandbox drops the row and names it. The tags are put once each, sharing the object step's written keys; the render models' material keys join the level's shaders: a stored Halo 3 shader where a native family covers the render method, a placeholder otherwise ([materials.md](materials.md), "Object materials").

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `weap` | `weap` | type 2, bounding sphere, `hlmt`, the render model as its predicted resource; the item layer (flags 0 to 2, message index, sort order, ground scales); the weapon fields of `WEAPON_FIELDS` (heat, zoom, autoaim, magnetism, deviation, movement penalties, age, power and movement rates, first-person offset and scope); `weapon_flags` bits both games share; secondary trigger mode; class and name; weapon type and multiplayer weapon type; the melee damage slots of `MELEE_DAMAGE`; `first_person` ([First person and HUD](#first-person-and-hud)); `hud` |
| `weap` magazines | magazines | flags, rounds recharged, initial, maximum, loaded, inventory, reload and chamber times, rounds reloaded |
| `weap` `new_triggers` | triggers | flags, input, behaviour (`trigger_behavior`), barrel indices, prediction, autofire, actions, charging times, illumination, spew time |
| `weap` barrels | barrels | flags 0 to 13, rate of fire, spin, shots per fire, recovery, magazine, rounds per shot, tracers, marker, prediction, noise; error and the second (dual wield) error profile ([Barrel slots](#barrel-slots)); dual wield damage scale; distribution; projectile, damage effect; ejection, illumination, heat, age, overload, angle change; the rates Halo 2 caches; firing effects' shot counts and damages |
| `eqip` | `eqip` | type 3, the same header and item layer; powerup type, grenade type and time ([Equipment](#equipment)) |
| `proj` | `proj` | type 5, its model when it has one; flags 0 to 9; the flight of `PROJECTILE_FIELDS` (radii, arming, timer, velocities, guidance, gravity and damage ranges); velocity change distance and its inverse; every damage slot; material responses mapped to Halo 2's global materials |
| `jpt!` | `jpt!` | radius, cutoff, side effect, category, effect flags 0 to 1, damage flags but bit 11, area core, damage bounds, cone angles, stun time, acceleration, rider scales, damage labels, AI stun, shake and EMP radii, camera impulse and shake (`DAMAGE_FIELDS`), player responses' scalars |
| `hlmt`, `mode`, `coll` | the same | as [objects.md](objects.md): the world model as a rigid model; the collision with a BSP physics slot per BSP, as a Halo 2 item has no `phmo` |

### Barrel slots

Halo 2's barrel is Halo 3's less the look-pitch error, the campaign age and the secondary and crate projectiles.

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
| `first_person` element `animations` | each Halo 3 `first_person` element whose graph is under `objects\characters\masterchief\fp\weapons\` (`FIRST_PERSON_GRAPHS`): the graph's own key, `halo3\<path>.jmad`, which the biped step stores (`characters::first_person_graph`) |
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

A Halo 3 `eqip` has no grenade field (Halo 3's globals list its grenades), so the role decides the grenade type. Halo 3 keeps a powerup's time in the game variant, so the time is retail Halo 2's.

## Interfaces

- `h3convert::arsenal::convert_item(set, id, prefix, halo2_globals, kind)` returns an `objects::Object`: the item first, its chain, the material keys and the losses.
- `h3_store_level::item_step` reads `Rows::halo3`, writes `LevelStep::items`, `items_converted`, `items_failed`, `items_absent`, and returns the losses, recorded under `items_key` (`halo3\<scenario>\items`) when the key was written, else under the item's key.
- `workspace::sandbox::resolve` offers `halo3` when the store has `halo3\` tags and both player bipeds; `checkout_dirs` reads `content/halo3/sandboxes`. The `halo3` package (`content/halo3/package.toml`) carries the sandbox item.

## Rules and limits

- The tables are `(Halo 2 path, Halo 3 name)` pairs of the two typed definitions (`tags::defs` `item.txt`, `proj.txt`, `jpt_.txt`; `h3map` `defs/weap.txt`, `eqip.txt`, `proj.txt`, `jpt!.txt`). `put` writes a value in the kind the Halo 2 field holds; an unknown span takes its little-endian bytes.
- A weapon or equipment with no model, a barrel projectile that does not convert, a grenade type other than 0 or 1, and a powerup of another flavour refuse the item, named. A damage slot that does not convert is left null, named.
- Named losses, each under the tag's key: effects and sounds (firing, detonation, impact, ready, overheated, power, reload, pickup, zoom, flyby); a first-person weapon model that does not read as rigid (the hands animate with no weapon drawn); a first-person element of another character (the Elite's); the world model's `jmad` and physics model; flag bits and enum values Halo 2 has none for (support weapon, spew-charge and sword-charge triggers, the energy blade, Spartan laser, shield and Scarab gun weapon types, turn-physical responses); Halo 3's empty and clang melee; the look-pitch error; the secondary and crate projectiles; stun and maximum stun; player responses' functions; damage responses (`drdf`); the projectile's brute grenade, fire bomb and conical spread blocks; a magazine's ammunition equipment.
- Thrown grenades stay Halo 2's: the globals' grenades are not swapped, so a converted frag grenade picks up as Halo 2's frag.
- Weapon class and name are Halo 3's: a unit holds a weapon only when its graph has the pair, so Halo 2's bipeds hold them only once the biped slice gives a graph with Halo 3's classes.
- Equipment with no Halo 2 kind is not converted, named: the spike and firebomb grenades, the custom powerup, and the deployable equipment (bubble shield, trip mine, power drain, instant cover, grav lift, flare).
- Roles Halo 2 or Halo 1 have and Halo 3 lacks are aliases or `none` in `halo3.sandbox.yaml`: the fuel rod and plasma cannon are the rocket launcher, the beam rifle the sniper, the brute plasma rifle and sentinel beam the plasma rifle; ammunition, health, speed and vision are dropped. Vehicles have rows of their own ([vehicles.md](vehicles.md)). Its characters are all `none`: Halo 3's are not converted, so a level's AI spawns are dropped under `halo3`.
- Halo 3's own roles are aliases in `halo2.sandbox.yaml` and `halo1.sandbox.yaml`, the nearest of their own: the mauler the shotgun, the spiker the plasma rifle, the gravity hammer the energy sword, the Spartan laser the rocket launcher, the spike and firebomb grenades the plasma grenade, the custom powerup the overshield; the deployable equipment is `none` ([scenario.md](scenario.md)).

## Evidence

- Field names, offsets and enum values: Assembly's retail Halo 3 plugins `weap.xml`, `eqip.xml`, `proj.xml`, `jpt!.xml`, carried into `h3map/src/defs/`; the four layouts round-trip byte for byte on every Guardian tag of their group (`h3map` `tag_tests`, disc tier).
- Shared bits and values (plugin names, both games): barrel flags 0 to 13; projectile flags 0 to 9; magazine flags 0 to 1; weapon types 0 to 5; material responses 0 to 6; detonation timer starts; damage flags 0 to 15 but 11; damage categories 0 to 12; trigger behaviours 0 to 5; weapon flags 0 to 12, 14 to 17, 19, 22 to 27 (dual wield 22, 23), 29.
- Halo 2's powerup and grenade values: retail `frag_grenade` (6, 0), `over_shield` (2, 60 s), `active_camouflage` (3, 45 s), read from the extracted store.
- Halo 2's barrel `+0x38..+0x54` and `+0x70..+0x78` as error times, rates and the second error: the Halo 1 conversion's barrel words (`h1objects::arsenal`, [objects-build-weapons.md](../h1/objects/objects-build-weapons.md)).

## Not verified

- The disc tier: `disc_guardian_s_rifles_and_magnum_convert_with_halo_3_tuning` and `disc_guardian_s_frag_grenade_converts_as_a_halo_2_grenade` (`H3_ISO=... H2_DISC=... cargo xtask test -p h3convert --disc`).
- That Halo 2 fires a converted weapon with Halo 3's rate, spread and projectile: a game run under the `halo3` sandbox, once the biped is in the store.
- Whether Halo 3's angle and gravity units match Halo 2's in every copied field (both plugins name them alike).

## Related

- [import.md](import.md) (slice 13), [objects.md](objects.md), [scenario.md](scenario.md), [tags.md](tags.md)
- [asset-store.md](../h1/asset-store.md), "The sandbox table"
- [objects-build-weapons.md](../h1/objects/objects-build-weapons.md): the Halo 1 precedent
