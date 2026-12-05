# Halo 1 objects: building Halo 2 tags

How the converted object tags are built (Design), from the readers in
[objects.md](objects.md). Weapon class, materials, change colours, zoom and
hit registration are in [objects-build-weapons.md](objects-build-weapons.md).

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
`objects_attach`, `custom_animation`: `h1campaign` survey `lifepod_use`).
Template child blocks not rebuilt keep their retail addresses (aliasing, as
retail does 13,099 times), so tags must go into a `TagSet` made from that
base map.

### Vehicles

**Drive.** Each vehicle takes the drive tuning of a Halo 2 counterpart
(`rebuild::DRIVE_COUNTERPARTS`): warthog and rocket warthog on the warthog,
ghost on the ghost, scorpion on the scorpion, banshee on the banshee. Gears,
engine, steering, ground and hover laws and point tuning are copied from the
base map; the powered mass points name and place the points. A vehicle with
no counterpart is a named error, except a prop a cutscene or recording
moves, a scripted set piece, a dropship and a turret, which keep Halo 1's
speeds and turn limits ([role-audit.md](role-audit.md#native-engine-fields)).

**Seats.** A Halo 1 seat pairs with a counterpart seat by kind (driver,
gunner, passenger, from the seat flags), then order within the kind; extra
seats take the last of their kind, a missing kind takes the first seat
(`rebuild::PAIR_SEATS`, `counterpart_seat`).

| From the counterpart | From Halo 1 |
|---|---|
| entry prompt, HUD interface, AI role, built-in gunner (`SEAT_PROMPT_FIELDS`); entry radius, facing angle, relative-velocity limit (`SEAT_ENTRY_FIELDS`) | turn rates, as the upper bounds of `yaw_rate_bounds` and `pitch_rate_bounds` (`h1::Seat::rates`, `+0x7c`, `+0x80`, inferred from the camera marker at `+0x84`) |

The entry cone stays pi on every seat (`SEAT_ENTRY_FACING`, `ANY_FACING`).
Only a turret, a vehicle with no counterpart, holds `TURRET_SEAT_ROLE`;
every seat holds no hidden region. A seat with no Halo 1 entry marker has
nothing to enter from except the vehicle origin (see "What's left").

**Where a vehicle meets the ground** (`vehicle_ground_disc.rs`):

| Item | Fact | Rule |
|---|---|---|
| Bounding sphere | H1 centres every sphere on its origin (`obje +0x08` zero) and its origin is where wheels or hull touch the floor (Blood Gulch placements sit 1 mm above). H2 lights from the centre (`0x000d1850` passes `obj +0x30` to `0x000d2a50`: a ray from 0.01 above it, 10 units down, `0x004406e4`, `0x0045dc70`) and finds the cluster from it, then from the origin (`0x000b8600`: `obj +0x40`, then `obj +0x64`). With neither in a cluster the object is outside the map (`obj +4` bit 18) and the player's action search (`0x00151110`) never offers it. Retail has no general rule: the warthog's centre is 0.29 above its origin, the ghost, banshee, scorpion keep theirs on it, the wraith's is 3 cm under its model | a rebuilt sphere is the model's: the middle of the box round every vertex, reaching the farthest (`rebuild::model_sphere`) |
| Entry facing | `0x000c9040` admits a rider only when the entry marker's forward points back at the rider's eye within the seat's `+0x9c`. Retail markers face out of their door (warthog `driver_enter` (0.15, 0.85, 0.5)); H1's `driver enter` faces the vehicle's forward, so a rider square beside the door was refused | rebuilt seats hold pi (`rebuild::SEAT_ENTRY_FACING`), as retail turrets do |
| Spawn height | the ghost's hull reaches 0.143 below its origin: H1's hover points lifted it from inside the floor, H2 left it there | the sandbox raises each vehicle spawn by how far its model reaches below the origin (`h1convert::convert::halo1::vehicle_depth`) |

**The Blood Gulch ghost.** The converted `mode` keeps `__base` and
`~damaged` permutations in that order; the `hlmt` has no variants and no
damage sections (`hlmt +0x60` empty), so nothing selects the damaged model
(E: the permutation update `0x0016d660` gathers candidates only from the
object's variant, `0x0016dad0` through `hlmt +0x54`; the region keeps
permutation 0). At rest the ghost lies on its hull as in Halo 1: its `phmo`
is Halo 1's collision with Halo 1's `phys` mass, and neither shape hovers
without a driver. Driven, a hover point whose marker is on any node but the
root lifts nothing, and every friction and hover marker of every retail
vehicle is on node 0, so every powered point's marker is
(`vehicle_rebuild_disc::every_powered_point_rides_the_root_node`). Hover
points match the retail ghost's within 0.06. Game-run figures:
[notes/objects.md](../notes/objects.md).

**Lifepod engine audio.** The a30 entry pod attaches the Halo 1
`sound\sfx\vehicles\lifeboat` loop. Its marker is empty and its primary
scale zero; the rebuilt attachment names that level's converted loop, whose
track plays `lifeboat_entry`. Other lifepods have no source engine
attachment. The campaign disc test compares the ordered loop attachments of
converted vehicles with their source and checks a30's pod
([sounds.md](../assets/sounds.md#campaign-loops-and-cache-slots-built)).

### Native pickups and scripted props

`h1objects::convert_powerups` builds Halo 1's overshield, active camouflage
and health pack as fresh `eqip` and model chains from the source's bounding
sphere, pickup time, model, collision, pickup sound and effects. The paired
retail `eqip`s on `shared` and `single_player_shared` give the item sort
word and powerup fields (V). Overshield is type 2, 60 s; camouflage type 3,
45 s; health type 5 with a positive time. Halo 2's pickup routine reads
them at `0x00151eff`, `0x00151f3e` and dispatches shield `0x00151f4b`,
health `0x00151f6a`, camouflage `0x00151f85` (E). The multiplayer
conversion rebuilds the collections in both settings
([multiplayer.md](../multiplayer/multiplayer.md#what-isnt-placed-and-why)).

`h1objects::scripted_props` and the campaign placement writer:

| Prop | Build |
|---|---|
| b30's seven boxes | dynamic `bloc`s with the H1 storage crate's model and collision; bounds from the model, shape and inertia from the collision hull (H1's vehicle `phys` gives mass; radius is zero). H2's `crate_space` on 05a is a dynamic `bloc` with one object-space body (V) |
| a10's Halo ring | a `scen`, as in H2's 00a; ring and boxes keep scenario names, transforms and script-controlled creation |
| a10's cryotube and chairs | stationary vehicle type 6 and seats (scripts call `unit_enter_vehicle` or `vehicle_load_magic`, V); collision bodies follow the model's nodes, including the cryotube door |
| a10's fighter-bomber | type 3 aircraft for `recording_play`; its `phys` has 18 mass-point spheres forming one native compound body, mass, centre and inertia from H1 |
| lifepods | flying pods use H1's type 5, model, collision, seats, flight rates; where H1 supplies `phys` (plain pod, a30 entry pod) the collision-derived body keeps its mass, centre and inertia; the flight hook applies H1's positive-radius controller (`0x37760`) when the source has two powered groups. The docked pod keeps its stationary body and lights. a30's entry pod attaches its `lifeboat` loop with the source track samples (`h1_assets::sounds::looping`) and its reentry fire through the native `effe` on `burn`; plain and docked pods carry no engine loop (V). Checks: `vehicle_rebuild_disc`, `h1campaign/tests/disc.rs` |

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
a Halo 2 function (`h1objects::functions`): its input's Halo 2 import name
(Halo 2 keeps Halo 1's names; the retail warthog's taillights scale by
`jump`), export `a_out`..`d_out`, Halo 1's invert and always-active flags,
turn-off by the named function's export, data an identity or linear function
over Halo 1's bounds. Each attachment names its output's export. Tests:
`object_functions_disc.rs`.

| Case | Halo 1 | Halo 2 | Test or state |
|---|---|---|---|
| Weapon source 6 (ready) | constant 1.0 (`0x000becae`, `0x001f0a78`), table `0x000bef24` | `one`; H2's `ready` (`0x000ff7e8`) tests a flag (`0x0010cf50`) and is 0 when not ready | `weapon_sources_6_15_and_16_import_the_names_that_compute_the_same_number` |
| Weapon sources 15, 16 (primary, secondary firing) | barrel value at `+0x220 + 0x24*barrel` if game tick minus `+0x278` is at most 1, else 0 (`0x000bee8a`) | `primary_firing`, `secondary_firing` (`0x000ff9c8`, same on `+0x1b4 + 0x34*barrel` and `+0x248`; ticks stored in the fire routines `0x000c0747`, `0x00103537`); bounded 0 to 1 (`0x000ffc16`), H1 leaves bounds to the function | names checked by `weapon_import_names` |
| Weapon source 9 (overheated) | | no proven H2 name | stays an error |
| Object source 0 | not read by the evaluators (`0x0008b630`, `0x0008b686`, weapon `0x000bec8a`): the slot keeps its value, 0, because the datum is zero-filled at creation (`0x0008b880`, `0x0008b8df`) and H1's XBE has no script call setting a function variable | `zero` (`0x000babb5`); the hunter's two lights and the Monitor's and Sentinel's loops stay at 0 (`functions::input_import`) | `a_source_0_input_imports_zero` |
| Wave of two steps | `floor(steps * v) * step_scale` (`0x0008bed2..0x0008beff`; `0x00019e7b` floors; step scale `+0x140` is 1 on every retail two-step function) | a periodic blob set rising by 2 over one ulp of `w` below 0.5 (`min = -2^25 + 2`, `max = 2^25 + 4`): 0 below `w = 0.5`, 1 from there; carries a30's holo control indicator and c10's eight jitter lights | `a_wave_of_two_steps_is_a_square_wave_on_the_same_wave`; three or more steps, other step scale or bounds, a non-wave, a stepped wave scaled by an input, sawtooth count (small doors) and add (`0x0008bf29`) stay named refusals (`functions::two_steps`; a10's command display 11 steps, sniper 9, a50's holo sphere 6) |

**Periodic functions.** H1 kinds 2 to 11 (cosine, diagonal wave and slide,
each with a variable-period form, then noise, jitter, wander, spark) convert
to their own slot of Halo 2's twelve-slot periodic blob (`0x00468d48`).

| Step | Halo 1 | Halo 2 (`0x000ba8c0`) |
|---|---|---|
| Argument | game seconds over the period | game seconds (`0x000ba9cb`), frequency `1 / period` |
| Wave | table *k* | wave *k*, set 0, unranged |
| Scale by an input | times the input, then bounded | bounded, then times the import (`0x000baa27`) |
| Bounds, result scale | clip, normalise or scale to fit | set 0's minimum and maximum, the header range |

The orders agree when bounds start at 0 and the scaled wave never clips;
any other scaled wave is refused by name, as are a scaled period, a wobble,
an invert (H2's time path skips it, `0x000ba95e`), a map-to or threshold on a
wave, and kind 1 (`functions::periodic`). Tests:
`halo1_periodic_functions_match_halo1_through_halo2s_evaluator`,
`periodic_and_input_objects_convert_or_name_their_reason` (needler, crashed
lifepod, burning flame, monitor). Unverified: that H1's wave table bytes
equal H2's (`halo1_wave_table_is_halo2s` searches H1's executable for H2's
slots 1 to 11) and that H1 gives a wave no per-object phase (H2 adds none,
record flag bit 3 clear).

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
  mass (`h1objects::physics`; [tag-definitions.md](../../../formats/tags/tag-definitions.md),
  "Every vehicle from definitions"), since `vehicle_new` refuses a model
  without one. A vehicle's wheels and treads sit above the hull's lowest
  point where its retail role's physics models have wheel shapes (scorpion
  treads, not the warthog's tires; `convert::held_wheels`), so a walking
  biped cannot enter the treads ([notes/objects.md](../notes/objects.md)).
- **Nodes** (`hlmt +0x78`, `0x5c` each) are the `mode`'s one for one
  (`h1_assets::models::mode::hlmt_nodes`): name, parent, first child, next
  sibling, `+0xa` zero, default translation and rotation, scale 1, inverse
  model-space basis and position. V (05a SMG, warthog, banshee, Chief):
  a retail node is its `mode` node's first `0x5c` bytes with `+0xa` zero.
  E: `object_new` reserves `0x34` bytes of node matrices per `hlmt` node,
  at least one (`0x000b7ef3`, `0x000b800b`, object `+0x114`); model, graph
  and physics write one per *their* node. With nodes emptied, a multi-node
  object writes past its body into the next pool object and faults on its
  clobbered header (`0x0010b96e`, definition pointer null).
- **Region bytes.** Each `hlmt` region (`0x10`) holds its `coll` region
  (i8 `+4`) and physics region (`+5`); each permutation (`8`) its `coll`
  permutation (`+5`) and physics permutation (`+6`); -1 is none (V, retail;
  [collision.md](../../../formats/tags/collision.md)). `convert::region_map`
  sets the `coll` region of the same name (string ID form), else the same
  index, else -1; permutations likewise, then the region's first. Physics
  bytes stay 0 (retail never holds -1 there on an object with no `phmo`). A
  `coll` region no render region selects is listed in the report.

### `coll`

Built from scratch: materials and names as string IDs (lower case, spaces to
underscores), each region permutation holding the BSP of every node of that
region for that permutation, each BSP the same narrowing copy as the
structure's (`h1convert::collision::convert`) with the node index in the
BSP's leading word (V: a node index in range on retail objects, `0, 2, 3` on
a five-node weapon; the engine's use is not established). Pathfinding
spheres and nodes copy across. Halo 1 and Halo 2 hold the same tree; the
element strides differ (H1 `12, 16, 8, 8, 20, 12, 24, 16` per element of the
eight blocks, H2 `8, 16, 4, 4, 16, 8, 12, 16`: 32-bit indices narrowed to
24-bit 3D children and 16-bit flagged indices) and H2's `0x44`-byte element
puts a word before the eight blocks. Proof:
`campaign_collision_converts_and_answers_as_halo1`
([objects-tests.md](objects-tests.md)).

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
- **Shared blocks.** A BSP's eight child blocks and a slot's MOPP code are
  shared by content (`Block::shared`, a hash of the bytes), since Halo 1
  levels repeat collision under several names (b40's three granite
  boulders). Slots alone add 37,280 bytes on b40 (38 slots; a10 13,152 for
  15), which would put b40 0x8000 over the tag memory bound; shared, b40
  converts at lean 1 (empty squads dropped) with tag memory `0xc22000` of
  `0xc24000`. A shared block can lie outside its tag's payload, so
  `tags::collision::Collision::read` decodes against the whole metadata
  then (`Collision::decode_at`).
- **Scenery has no body; placed scenery is structure.** The engine gives
  scenery no Havok body from a `phmo` or otherwise (only bipeds, vehicles,
  machines, crates and creatures get rigid bodies,
  [collision.md](../../../formats/tags/collision.md)), so neither slots nor
  a built `phmo` make scenery solid: a player put inside `boulder_doublewide`
  drops through it ([tag-definitions.md](../../../formats/tags/tag-definitions.md),
  "Scenery from definitions"). Retail Blood Gulch keeps its rocks in the
  structure and its one solid prop as a crate with a fixed body. So scenery
  has no `phmo`, its `coll` keeps the slots, and every scenery placement whose
  object has a collision model has that collision moved to its place and
  merged into the level's collision BSP (`h1convert::scenery_collision`,
  [multiplayer.md](../multiplayer/multiplayer.md), "Collision"); the object
  still draws as scenery. Havok meets rocks and trees through the structure's
  MOPP code, the engine's BSP tests (bullets, projectiles, ground checks)
  through its 3D tree. The `coll` decides which objects, not the name. Proof:
  `scenery_collision_disc.rs` (inside `boulder_doublewide` is solid in
  converted Blood Gulch; a ray from above stops on its top).

### Halo 2 offsets written

| Tag | Offset | Field | Evidence |
|---|---|---|---|
| `obje` | `04`, `08` / `30`, `34` | bounding radius, offset / default variant, model | E |
| `weap` | `150`..`164` | heat recovery, overheated, detonation threshold, detonation fraction, heat loss per second, illumination (overheated effect follows at `16c`) | S, V2 (plasma rifle set, SMG zero) |
| `weap` | `208`..`218` | `cone_angle`, `cone_range`, `pull_angle`, `pull_range`, `bend_angle` | E |
| `weap` | `2c0` | magazines, `0x5c` | V2 (magazine objects start `0x5c` after) |
| magazine | `04` `06` `08` `0a` `10` `14` | rounds recharged, total initial, total maximum, loaded maximum, reload time, rounds reloaded | S, V2 |
| magazine | `0c` | most rounds held in reserve: total maximum less loaded maximum | E (`0x101a10` caps the reserve with it, [skulls.md](../../../extensions/game/skulls.md)); V (all seven retail magazines on Coagulation). Written 0 it leaves no reserve and the HUD count 0; written, Blood Gulch's assault rifle spawns with 180 in reserve and reloading an emptied magazine leaves 120 (Run) |
| `weap` | `2c8` | triggers, stride `0x40`: input and behaviour `04/06`, primary and secondary barrels `08/0a`, charging action `18`, charge times, action and illumination `1c..2c`, charging effect `30` | V (Coagulation, Blood Gulch) |
| `weap` | `2d0` | barrels, `0xec` | E |
| barrel | `04` `0c` `10` | rounds per second (2), acceleration, deceleration time | S, V2 |
| barrel | `28` `2a` `2c` `2e` | magazine, rounds per shot, minimum rounds loaded, rounds between tracers | S, V2 |
| barrel | `38` `3c` | error acceleration, deceleration time | S |
| barrel | `68` `6a` `6c` | distribution function, projectiles per shot, distribution angle | S, V2 |
| barrel | `70` `74` | minimum error, error angle (2), radians | S, V2 |
| barrel | `7c` `8c` `a4` | first-person offset, projectile (`proj` reference), heat per round | S, V2 |
| `proj` | `c0`..`e4` | detonation timer starts, impact noise, AI perception radius, collision radius, arming time, danger radius, timer (2), minimum velocity, maximum range, detonation noise | S, V2 |
| `proj` | `164`..`184` | air gravity scale, air damage range, water gravity scale, water damage range, initial, final, guided angular velocity | S, V2 |
| `eqip` | `12c`, `130` | powerup type, powerup time | [health.md](../../../extensions/h1-runtime/health.md) |

Halo 1 speeds are multiplied by 30 (per tick to per second).

## Firing a rebuilt weapon

The H1 disc has 316 weapon occurrences across 24 maps (23 distinct paths).
Blood Gulch's shotgun and assault rifle both have zero H1 trigger flags. The
shotgun's weapon type is 1 at H1 `weap +4e2`, the type both engines check
for shell reloads (H1 `0xbf70f`, H2 `0x10271d`). The rebuild carries it to H2
`+292` and emits one shot per press for the primary barrel. H1 flag 3
selects this mode on the sniper, rocket launcher and Scorpion cannon. A
charged trigger taps barrel 0 and discharges the last barrel, including the
single-barrel fuel rods; H2 checks its charging action at `0xfe955`, and the
charging effect comes from H1 trigger `+5c`.

| Blood Gulch | AR | Shotgun |
|---|---|---|
| Input and cadence | held, 15 rounds/s | one press, one shell/s |
| Ammunition, projectiles | 1 round, 1 bullet | 1 shell, 15 pellets |
| Spread | 2 to 6.5 degrees, rises in 0.6 s, recovers in 1 s | 10 degrees at both error bounds |
| Magazine, reload | 60 rounds, 3.4 s | 12 shells, 0.4 s per shell |
| Projectile | 324 world units/s, 40 units maximum | 140 to 100 units/s, air slowdown from 1.5 to 3 units |

- H2 reads minimum and maximum shots per fire at barrel `+1c/1e`, recovery
  at `+20`, multiplayer prediction at `+34` (`0x10224f`, `0x103ec7`,
  `0x10429b`). Coagulation's shotgun has one shot per fire and ten pellets;
  its SMG and shotgun use continuous and discrete prediction. Converted
  barrels keep H1's magazine cost and projectile count independently.
- H2 blends two spread profiles (`0xff474`, `0x104dd1`); both carry H1's
  bounds, acceleration and decay times and reciprocal rates. The AR's camera
  shake comes from its firing damage effect (0.05 s, 0.5 degrees). H1 spin
  crossover, per-shot battery cost, age-dependent cadence, cooling and
  misfire fields survive.
- Barrel flags for partial ammunition, muzzle origins, zoom error, aiming
  direction and shared projectile direction move from H1 bits 2/5/10/11/12 to
  H2 bits 2/3/5/6/7. Custom Edition's bit 13 (`projectile is client side
  only`, a netcode hint with no H2 flag; 139 of 148 triggers on the seven CE
  maps) is dropped (`H1_TRIGGER_CLIENT_SIDE_ONLY`); any other bit is a named
  error (`check_trigger_flags`). The direct barrel damage reference at `+94`
  has a null datum; H2 checks `-1` after the projectile loop (`0x1053f6`).

**Variable-speed projectiles.** H1 computes constant acceleration from the
two speeds and the medium's distance bounds (`0xc1a60`, `0xc1ac0`) and
normalises the measured speed between them at impact (`0xc2de1`); H2
interpolates speed linearly with distance. The converter keeps the native
air-distance bounds and reciprocal for effect inputs and marks the zero
guidance scalar at `proj +198` with the negative-zero bit pattern (H2
compares it numerically at `0xf88df`; none of 725 H2-disc projectiles holds
it). At the velocity-length call returning to `0xf966a` the simulation
integrates H1's curve over the collision substep, supplying its mean
velocity for the sweep and end velocity for the next step; at the damage
initializer returning to `0xfad79` it scales direct impact damage by impact
speed, retaining material attenuation. Both guided angular velocity bounds
take H1's single value.

`weapon_rebuild_disc` compares firing fields, feedback and projectile
targets against each original weapon on the campaign and multiplayer maps
and checks Coagulation's trigger and barrel layouts.

## What's left

| Item | State | Where |
|---|---|---|
| Ghost seat has no entry marker | entry is the vehicle origin with H2's 60 degree / 1.25 m limits; H1 boards from the side | `rebuild::counterpart_seat`, `SEAT_ENTRY_FIELDS` |
| Weapon source 9 (overheated) | no proven H2 import name, stays an error | `functions::input_import` |
| Wave functions beyond two steps, scaled periods, wobble, invert, map-to, threshold | named refusals | `functions::two_steps`, `functions::periodic` |
| H1's wave table equal to H2's, per-object phase | unverified | `halo1_wave_table_is_halo2s` |
| `coll` BSP leading word | node index, engine use unknown | `coll::convert_collision` |
| Rebuilt shotgun and assault rifle firing in play | needs a game run | `weapon_rebuild_disc` |
