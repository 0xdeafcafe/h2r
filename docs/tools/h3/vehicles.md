# Halo 3 vehicles as Halo 2 vehicles

Status: Partly built (slice 13 of [import.md](import.md)). Riverworld's warthog (chaingun, gauss and troop turrets), Mongoose, Ghost, Banshee, Scorpion, Wraith and machine-gun turret, Guardian's Shade and plasma cannon, and Sandtrap's Prowler and Elephant, convert over Halo 2's vehicle of their kind, with Halo 3's own unit weapons, effects and sounds; the Hornet and Chopper do not. Unit and disc tiers written, not yet run; no vehicle has been driven.
Code: `crates/tools/h3convert/src/vehicles.rs` (`convert_vehicle`, `vehicle_tag`, `vehicle_physics`), `crates/tools/h3convert/src/objects.rs` (`hlmt_variants`, `hlmt_root_variants`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`item_step`, `vehicle_item`), `crates/tools/h3map/src/defs/vehi.txt`, `content/halo3/sandboxes/halo3.sandbox.yaml`. Tests: `h3convert/src/vehicles_tests.rs`, `h3map/src/tag_tests.rs`, `cmd-h1/src/h3_store_level_tests.rs`.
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
5. Unit weapons convert through `arsenal::convert_item_with` as `ItemKind::UnitWeapon`: a vehicle's gun may have no model (retail Halo 2's `ghost_gun` names none), and its effects and sounds are Halo 3's, stored through the import's sound sink ([weapons.md](weapons.md), "Effects and sounds"). A weapon two vehicles share is written once.
6. `vehicle_tag` writes the `vehi` over the template (the table below), then `vehicle_item` puts every tag once, sharing the object step's written keys. Each `vehi` is put as a `Built` whose templates are the Halo 2 references it keeps.

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `vehi` header | the template's | the Halo 3 `hlmt`, bounding sphere and default variant; the render model as predicted resource; attachments only at markers the Halo 3 model has; no widgets |
| unit fields | `UNIT_FIELDS` | camera marker, hand and gun nodes, acceleration, look ranges, field of view, boarding and seat fields of the same meaning |
| `seats` | `seats` | each over the template seat of its label, else of its kind (`template_seat`): `SEAT_FIELDS`, flags bits 0 to 18 (`SEAT_FLAGS_KEPT`), the invisible region by name; the template seat's HUD stays |
| `powered_seats` | `powered_seats` | `POWERED_FIELDS` |
| `weapons` | unit weapons | Halo 3's, converted; one that does not convert keeps the template's of its index |
| the type block | the drive | `DRIVE_FIELDS` of that block; angles in degrees (`Unit::Degrees`) |
| type block `gears` | `gears` | `GEAR_FIELDS` (jeep and tank) |
| ground laws | ground fields | `GROUND_FIELDS`: friction, depth, damp, slopes; `radius` as `vehicle_physics_radius` |
| `friction_points` | `friction_points` | `FRICTION_FIELDS`; the global material and region by name |
| `anti_gravity_points` | `anti_gravity_points` | `HOVER_FIELDS`; the damage region by name |

The Halo 2 template of each Halo 3 vehicle (`VEHICLES`):

| Halo 3 | Halo 2 template | Type |
|---|---|---|
| warthog, Mongoose | `warthog` | jeep (1) |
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

### Physics

`vehicle_physics` builds one rigid body on the object (node -1), one enclosing convex piece per collision node of each region's first permutation, placed by the render model's default pose, as the Halo 1 import builds a vehicle's (`h1objects::rebuild`). The friction points' regions (the wheels) are left out: Halo 2 holds a vehicle up on its friction points. The mass is the sum of the Halo 3 rigid bodies' (`physics_mass`); with none, the pieces' volume at the import's density.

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
| `vehicle.chopper` | Chopper (does not convert: dropped) | alias: Ghost | alias: Ghost |
| `vehicle.hornet` | Hornet (does not convert: dropped) | alias: Banshee | alias: Banshee |

## Interfaces

- `h3convert::vehicles::convert_vehicle(set, id, prefix, halo2_globals, templates)` (`convert_vehicle_with(.., sounds)` with the sound store) returns `Converted`: an `objects::Object` (the chain of every vehicle converted, material keys, losses) and each `vehi`, the row's first. `templates` reads a Halo 2 `vehi` by key, or says why not.
- `h3_store_level::vehicle_item` takes the item step's `ItemSounds`, reads the templates with `TagSource::read` on `store.repo()`, writes `LevelStep::items`, and adds its losses to the item step's, recorded under `items_key`.
- `Rows::halo2` and `Rows::halo1` send a placed Halo 3 vehicle to the other sandboxes by its role ([scenario.md](scenario.md), "Items: the sandbox rows").

## Rules and limits

- A store without the template refuses the vehicle, named (`h2 tags extract` first).
- A Halo 3 vehicle with no template (`template_of`), a type block Halo 2 has no type for (`UNSUPPORTED_TYPES`: plane, VTOL (the Hornet), chopper (the Chopper), mantis, guardian) or more than one filled block refuses the vehicle, named. How the Hornet and Chopper could run, with their Halo 3 code: [notes/2026-12-06-hornet-chopper-research.md](notes/2026-12-06-hornet-chopper-research.md). A variant's object that does not convert is left off its variant, named.
- Seat flag bits past 18 are dropped, named per seat. The unit weapon fallback, camera markers the model lacks, dropped attachments and widgets are named.
- Kept from the template, named once per vehicle: the HUD, camera tracks, phantom shapes, `vehicle_flags`, speeds Halo 3's type block lacks, damage and the vehicle's own sounds (engine and impact; its weapons' are Halo 3's).
- The automated turrets (Last Resort's security camera, Sandtrap's `shrine_defender`, Snowbound's `cov_defender`) and the Hornet's and Chopper's types have no Halo 2 counterpart and no row: named, not converted ([sandbox-audit.md](sandbox-audit.md)).
- The graph is converted as any `jmad`: a graph whose one animation is over the animation cache (3 MiB, `animation::ANIMATION_CACHE_MIN`) refuses, and the vehicle is stored without animation, named. Resources are packed to `0x8000` bytes (`RESOURCE_TARGET`).
- A vehicle is placed through the one Halo 2 collection holding its Halo 2 tag alone; the warthog is held by two (`single_vehicles\warthog`, `warthog_gauss`), so a placed warthog is a named error ([scenario.md](scenario.md)).
- Under `halo1`, the owner's pick sends the Banshee to the Ghost; Halo 1's sandbox has a Banshee row of its own, which an alias may not override, so it stays the Halo 1 Banshee.

## Evidence

- Field names, offsets and enum values: Assembly's retail Halo 3 `vehi.xml`, carried into `h3map/src/defs/vehi.txt` (`scripts/h3-plugin-to-def.py`); it round-trips byte for byte on Guardian's and Riverworld's vehicles (`tag_tests`, disc tier). Halo 2's: `tags::defs` `unit.txt`.
- Units, read from both games' retail tags ([notes/2026-12-06-vehicles-evidence.md](notes/2026-12-06-vehicles-evidence.md)): Halo 3 keeps the drive's turn angles in radians and Halo 2 in degrees (the Banshee's 9.4248 against 540); speeds, seat, friction and hover layouts agree by name.
- The `hlmt` variant layouts of both games and Halo 3's `phmo` masses: the same note.

## Not verified

- Every test of this page: `cargo xtask test -p h3convert` (unit), `H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso cargo xtask test -p h3convert --disc` (`disc_riverworld_vehicles_convert_over_their_halo_2_kinds`, `disc_elephant_prowler_and_plasma_cannon_convert`), `cargo xtask test -p h3map --disc`, `cargo xtask test -p cmd-h1`.
- That Halo 2 drives a converted vehicle as Halo 3 does: a game run under the `halo3` sandbox. The Prowler on the Ghost's drive and the Elephant on the Scorpion's are the nearest kinds, not checked against Halo 3's handling.
- That Halo 3's seat animations play through Halo 2's unit code under the template's seat flags.

## Related

- [import.md](import.md) (slice 13), [sandbox-audit.md](sandbox-audit.md), [weapons.md](weapons.md), [animation.md](animation.md), [objects.md](objects.md), [scenario.md](scenario.md), [tags.md](tags.md)
- [notes/2026-12-06-vehicles-evidence.md](notes/2026-12-06-vehicles-evidence.md), [notes/2026-12-06-hornet-chopper-research.md](notes/2026-12-06-hornet-chopper-research.md)
