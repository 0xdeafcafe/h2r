# Halo 1 objects: building Halo 2 tags

How the converted object tags are built (Design), from the readers in
[objects.md](objects.md). Weapon class, materials, change colours, zoom and
hit registration are in [objects-build-weapons.md](objects-build-weapons.md).
Halo 2 offsets, addresses and per-map figures: [reference](notes/2026-12-05-objects-build-reference.md).

| Kind | Source of the Halo 2 tag |
|---|---|
| Scenery, weapons, equipment, projectiles, damage | typed definitions, Halo 1's values, no template bytes ([tag-definitions.md](../../../formats/tags/tag-definitions.md): "Scenery from definitions", "Weapons, equipment, projectiles and damage") |
| Vehicles | `vehi` definition, Halo 1 model, collision, seats, markers, powered mass points; no template row |
| Bipeds, grenade projectiles | a retail Halo 2 tag that plays the same role (below) |

## Building Halo 2 tags (Design)

**Templates** (`convert::TEMPLATES`, first match; `template_candidates`
lists every match and the converter takes the first the base holds). A
template only names the counterpart whose references (HUD, effects, sounds,
melee damage) fill slots Halo 1 has nothing converted for.

| Halo 1 | Template |
|---|---|
| assault rifle, pistol | SMG, magnum |
| plasma rifle, needler, grenades | Halo 2's own |
| health pack | overshield |
| cyborg | `masterchief_mp` |
| campaign (05a): elites, grunts, jackals, engineers | Halo 2's elite, grunt, jackal, drone (`bugger`) |
| campaign: every other biped (marines, Keyes, the pilot) | `masterchief` |
| vehicles (pelican, dropship, wraith, turrets, lifepods), scenery, devices | none |

A lifepod is Halo 1's escape pod, a small flying craft, not Halo 2's
`insertion_pod`: scripts fly it with recordings, load units into it, open,
close, attach and animate it, and never hand it to a player (a30's
`lifepod_entry` in `recording_play`, `unit_enter_vehicle`, `object_teleport`,
`objects_attach`, `custom_animation`: `h1-campaign` survey `lifepod_use`).
Template child blocks not rebuilt keep their retail addresses (aliasing, as
retail does 13,099 times), so tags must go into a `TagSet` made from that
base map.

### Vehicles

**Movement.** A vehicle moves by Halo 1's step from its `h1mv` entry
([physics.md](../physics.md)), and its `vehi` holds no drive
([rebuild-vehicles.md](rebuild-vehicles.md#movement)).

**Counterpart.** Each vehicle's seats take their prompts, HUD, AI role,
built-in gunner and entry speed from a Halo 2 counterpart's seats
(`rebuild::SEAT_COUNTERPARTS`): warthog and rocket warthog on the warthog,
ghost on the ghost, scorpion on the scorpion, banshee on the banshee, wraith
on the wraith, matched by words in its path. A vehicle no path row names
(a protected map's made-up path, a custom vehicle) is matched by what it is
(`rebuild::seat_counterpart_by_data`): its type and flags against Halo 1's
retail vehicles (`rebuild::RETAIL_VEHICLES`: scorpion type 0 `0x8d1`, warthog
type 1 `0xcd1`, ghost type 4 `0x29c5`, wraith type 4 `0x28c5`, banshee type
5 `0x1984`). Other flags fit by type when one retail vehicle has it (jeep,
tank, fighter); a type 4 with other flags names the ghost and the wraith in
its error.

The report says which match it took. A vehicle with no counterpart is a
named error, except a prop a cutscene or recording moves, a scripted set
piece, a dropship and a turret ([role-audit.md](role-audit.md#native-engine-fields)).

**Seats.** A Halo 1 seat pairs with a counterpart seat by kind (driver,
gunner, passenger, from the seat flags), then order within the kind; extra
seats take the last of their kind, a missing kind takes the first seat
(`rebuild::PAIR_SEATS`, `counterpart_seat`).

| From the counterpart | From Halo 1 |
|---|---|
| entry prompt, HUD interface, AI role, built-in gunner (`SEAT_PROMPT_FIELDS`); relative-velocity limit (`SEAT_ENTRY_FIELDS`) | look turn rates, as both ends of `yaw_rate_bounds` and `pitch_rate_bounds` (`h1::Seat::rates`, `+0x7c`, `+0x80`; `rebuild::seat_rate_bounds`, [rebuild-vehicles.md](rebuild-vehicles.md#look-rates-0x440x5c)) |

Every seat boards as Halo 1's do: reach 1.0, no facing or look test, and
an entry marker at Halo 1's entry point where the model has none
([rebuild-vehicles.md](rebuild-vehicles.md#boarding-0xc-0x980xa4)). Only a
turret, a vehicle with no counterpart, takes its relative speed from
`TURRET_SEAT_ROLE`; every seat holds no hidden region.

Ground contact (bounding sphere, entry facing, spawn height), the Blood Gulch ghost's model and hover facts and the a30 lifepod engine audio: [reference](notes/2026-12-05-objects-build-reference.md#vehicles).

### Native pickups and scripted props

`h1_objects::convert_powerups` builds Halo 1's overshield, active camouflage and health pack as fresh `eqip` and model chains; `scripted_props` builds b30's boxes, a10's ring, cryotube and fighter-bomber and the lifepods as typed objects. Engine addresses, powerup types and the per-prop build: [reference](notes/2026-12-05-objects-build-reference.md#native-pickups-and-scripted-props).

### Functions and what they scale

H1 scales an attachment (a looping engine sound, a headlight) by one of the
object's four outputs (attachment `+0x30`: 1 to 4, A to D); output *k* is
function *k*, on every H1 vehicle "one" scaled by a bounded input. The input
is the vehicle's source where it names one (`vehi +0x31c`), else the unit's
(`unit +0x198`): the warthog's headlights the driver's seat power, taillights
the jump, engine the engine hack; the pelican's three sounds engine hack,
hover, thrust.

Halo 2 names it instead: the attachment's `+0x10` is evaluated
(`0x000bab40`) as `one`/`zero`, then an import name of the object type's
handlers (`0x00108d90`: vehicle `0x000f6d10`, unit `0x000c6b90`, object
`0x000bcc20`), then a function's export (`obje +0x64`, `+8`); an unknown
name is 0, and a looping sound at 0 is off. So each Halo 1 function becomes
a Halo 2 function (`h1_objects::functions`): its input's Halo 2 import name
(Halo 2 keeps Halo 1's names; the retail warthog's taillights scale by
`jump`), export `a_out`..`d_out`, Halo 1's invert and always-active flags,
data an identity or linear function over Halo 1's bounds. Each attachment
names its output's export. Tests: `object_functions_disc.rs`.

A turn-off is the import of the function it names, never an export
(`functions::turn_off_import`). Halo 1 (`0x8c050..0x8c06b`) clears a
function's active bit unless function *i*'s is set, and attachments are on
only while the bit is (`0x8aeb0`, `0x1102d5`). Halo 2
(`0x000baaa4..0x000baaf9`) looks the turn-off name up in the handlers alone
(`0x00108d90`), so an export there is never found and holds the function
at 0.

| Function *i* | Turn-off name |
|---|---|
| always active (flag bit 2), no turn-off of its own | none |
| "one" scaled by a unit or weapon input, bounds mode 0 or 1 from 0, nothing past the bounds | the input's import (the unit handler `0x000c6b90` answers active when the value is above 0, `0x000c6c80`, the weapon handler `0x000ff5f0` at `0x000ffc28`; Halo 1 when above 1e-4). Not `one` (weapon source 6), which no handler answers |
| anything else | not converted, with the reason |

The Ghost's, Warthog's and Scorpion's engine loops turn off with the
driver's seat power (`driver_seat_power`).

A function Halo 2's shapes cannot express (a sawtooth, an add, steps of a
wave times an input, an accumulator, a turn-off by such a function) is
carried instead (`functions::carry`): its export has flag bit 31 and Halo
1's own records as data, and `h1_sim::functions` evaluates it each tick
with Halo 1's formulas and tables
([native object functions](../../../engine/sim-objects/object-functions-native.md)).
a50's and d20's small doors (outputs B and C) and a50's holo control sphere
(output C) convert this way, as does every wave whose Halo 1 table Halo 2
lacks (3, 5, 7, 9, 11). The other waves are Halo 2 periodic blobs at
frequency `0.7 / period`, Halo 1's phase rate (`functions::frequency`).

The case table (weapon sources 6, 9, 15 to 18, object source 0, two-step waves), the periodic-function mapping and their tests: [reference](notes/2026-12-05-objects-build-reference.md#functions-and-what-they-scale).

### Model chain

`hlmt` is the template's root with: render model -> converted `mode`
(`h1_assets::models`), collision -> converted `coll`, animation ->
converted `jmad` (null when H1 has none, as on weapons), **physics model:
the template's `phmo`, borrowed** (warthog's for the warthog, ghost's for
the ghost, `masterchief`'s for the cyborg; Coagulation's weapons and
equipment have none). Variants are emptied, regions are rebuilt from the
converted model's region and permutation names, `obje default_variant` is 0.

- A borrowed `phmo` is dropped (null) when its rigid bodies (`phmo +0x38`,
  `0x90` each, node i16 first) name a node past the converted model's count,
  since the physics model writes a matrix per body's node into the object's
  `hlmt`-sized array. Humans therefore take the Chief, whose `phmo` stays
  inside a Halo 1 human's 20 nodes, not the marine (node 36); grunts,
  monitors, flood forms and small devices get none.
- A vehicle left with none gets one built from its H1 collision and `phys`
  mass (`h1_objects::physics`; [tag-definitions.md](../../../formats/tags/tag-definitions.md),
  "Every vehicle from definitions"), since `vehicle_new` refuses a model
  without one. The body holds every collision node, wheels and treads
  included: Halo 1's step holds the vehicle on the ground, and the body is
  only for object contacts ([physics.md](../physics.md#havok-interplay)).

Node arrays (`hlmt +0x78`) and region bytes (`convert::region_map`) with their evidence: [reference](notes/2026-12-05-objects-build-reference.md#model-chain).

### `coll`

Built from scratch: string-ID materials and names, one BSP per node of each region permutation (the structure's narrowing copy, `h1_convert::collision::convert`), pathfinding spheres and nodes copied. Element strides, the leading word and the proof: [reference](notes/2026-12-05-objects-build-reference.md#coll).

### Collision for Havok (BSP physics)

Havok moves the player's biped, vehicles and loose items, and sees an
object through the `hlmt`'s `phmo` or, with none, the `coll` permutation's
BSP physics slots: one `0x70`-byte slot per BSP, a Havok shape over the BSP
inside a MOPP tree keyed by surface index
([collision.md](../../../formats/tags/collision.md), "BSP physics"). Retail
writes slots for the `coll`s of scenery with no `phmo` (V, every disc map:
a Delta Halo statue, trees; not weapons, equipment, devices, bipeds or
crates).

- A scenery object (no `phmo`) gets its `coll` with one slot per BSP: the
  box of the BSP's vertices at `+0x10`/`+0x20`, the `coll`'s own datum at
  `+0x30`, MOPP code from `crates/formats/mopp` over the surfaces keyed
  `0..n` (`coll::bsp_mopp`) at `+0x64`.
- Every other object gets its `coll` without slots, as retail. A `coll`
  both kinds use is built twice (the second named `_bsp_physics` or
  `_phmo`).

Scenery has no Havok body. Campaign writes [collision instances](../campaign/campaign-levels.md#solid-scenery)
for permanent scenery, and multiplayer merges its collision into the level
BSP (`h1_convert::scenery_collision`). See the [reference](notes/2026-12-05-objects-build-reference.md#collision-for-havok-bsp-physics).

### Halo 2 offsets written

Every Halo 2 offset written for `obje`, `weap`, magazines, triggers, barrels, `proj` and `eqip`, with evidence: [reference](notes/2026-12-05-objects-build-reference.md#halo-2-offsets-written).

## Firing a rebuilt weapon

The H1 disc has 316 weapon occurrences across 24 maps (23 distinct paths).
Blood Gulch's shotgun and assault rifle both have zero H1 trigger flags. The
shotgun's weapon type is 1 at H1 `weap +4e2`, the type both engines check
for shell reloads (H1 `0xbf70f`, H2 `0x10271d`).

The rebuild carries it to H2
`+292` and emits one shot per press for the primary barrel. H1 flag 3
selects this mode on the sniper, rocket launcher and Scorpion cannon. A
charged trigger taps barrel 0 and discharges the last barrel, including the
single-barrel fuel rods; H2 checks its charging action at `0xfe955`, and the
charging effect comes from H1 trigger `+5c`.

A held trigger slower than 15 rounds a second takes the period of its
faster rate as the barrel's fire recovery (`arsenal::held_recovery`). Halo 1
holds a trigger to its rate whether held or pressed again; Halo 2 fires a
held barrel on each new press once its recovery has run, so the pistol
(3.5 rounds/s) needs it. A press and release takes two ticks, so a faster
trigger needs none.

`h1_sim::seam` registers `register_release_cancels_repeat` for the source
format under every gameplay model. After a shot, releasing an automatic
trigger clears the pending repeat before the barrel checks its next firing
period. Holding the input keeps the source cadence. Charge and single-shot
arms retain their own release rules.


An energy weapon's barrels name no magazine. H1's plasma pistol has one
magazine holding nothing (initial, maximum and loaded maximum 0), and both
triggers name it with 0 rounds a shot; heat and battery age limit the
weapon instead. H2's barrel start (`1023d0`) reads a named magazine with no
rounds as out of ammunition and clears every trigger's state on each idle
tick, so a charging trigger never reached its barrel and the pistol never
fired. A trigger that names such a magazine and takes no rounds
(`arsenal::energy_barrel`) converts to a barrel with magazine -1, as H2's own
plasma pistol (V, Coagulation); a magazine with rounds, or a shot that takes
one, stays H1's.

| Blood Gulch | AR | Shotgun |
|---|---|---|
| Input and cadence | held, 15 rounds/s | one press, one shell/s |
| Ammunition, projectiles | 1 round, 1 bullet | 1 shell, 15 pellets |
| Spread | 2 to 6.5 degrees, rises in 0.6 s, recovers in 1 s | 10 degrees at both error bounds |
| Magazine, reload | 60 rounds, 3.4 s | 12 shells, 0.4 s per shell |
| Projectile | 324 world units/s, 40 units maximum | 140 to 100 units/s, air slowdown from 1.5 to 3 units |

Barrel and trigger fields H2 reads, spread profiles, barrel flag mapping and variable-speed projectiles, with addresses: [reference](notes/2026-12-05-objects-build-reference.md#firing-a-rebuilt-weapon).

`weapon_rebuild_disc` compares firing fields, feedback and projectile
targets against each original weapon on the campaign and multiplayer maps
and checks Coagulation's trigger and barrel layouts.

## What's left

| Item | State | Where |
|---|---|---|
| Weapon source 9 (overheated) | no proven H2 import name, stays an error | `functions::input_import` |
| Weapon sources 17, 18 (Halo PC's firing on) | import the rate of fire; `haloce.exe`'s gate (rounds, overheat, reload) not carried and its code not checked here | `functions::weapon_import` |
| Carried functions (small doors, holo sphere) in a game run | needs a game run | `functions::carry`, `h1_sim::functions` |
| H1's waves 2, 4, 6, 8, 10 against H2's tables | close; 4, 6 and 10 differ in a few bytes, and H1 offsets each object's time by its handle, which a Halo 2 blob does not ([note](notes/2026-12-07-h1-function-evaluator.md)) | `functions::HALO2_WAVES`, `h1-sim` `h1_wave_tables_disc` |
| `coll` BSP leading word | node index, engine use unknown | `coll::convert_collision` |
| Rebuilt shotgun and assault rifle firing in play | needs a game run | `weapon_rebuild_disc` |
