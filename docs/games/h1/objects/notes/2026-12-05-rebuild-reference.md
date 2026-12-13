# Halo 1 objects rebuilt from definitions: reference

Reference for [rebuild](../rebuild.md). Commit 6cfb99a77e.

## Scenery from definitions (`h1_objects::rebuild::scenery`)

The engine never gives scenery a Havok body, so a `phmo` would be inert
(E): `0x001c35f0` is the only place an object gets a physics component
(`0x001cf0b0` at `0x001c3667`, then `0x001cf120`), and it returns at
`0x001c361c` unless the object type (table entry `+3`) is in mask
`0x1883`: biped 0, vehicle 1, machine 7, crate 11, creature 12.
`0x001cf120` switches on type (bytes `0x001cf20c`, jumps `0x001cf1f4`) with
cases for exactly those five; any other type indexes 5, a zero entry.
Rigid bodies are built in two places: the level's (`0x001c3c32`) and an
object component's (`0x001d72c2`). Run: a converted Blood Gulch lists no
Havok body for any scenery placement and a player put in a boulder drops
through ([notes](../../notes/rebuild.md), "Scenery has no Havok body").

Retail does not use scenery for solid props either (V, coagulation): its
rocks are structure, its scenery are bases, bushes and trees, and its one
solid placed prop, the `powerhaus`, is a crate (`bloc`) whose `phmo` body
holds motion 5 (Havok motion 7, fixed), flags 0, node 0. A converted
scenery object with solid collision is solid as structure (instanced
geometry merged into the level's collision); a fixed-body crate is not built.

### Scenery proof

- `every_scenery_rebuilds_from_its_definition`: every scenery object (ten
  levels on 05a, multiplayer maps on coagulation and beavercreek) converts;
  the three tags round-trip, pin nothing, name only converted tags; type,
  bounds, model chain and region count are Halo 1's; every `coll` has a BSP
  physics slot per BSP; a model is predicted first, its bitmaps after.
- `retail_scenery_has_bsp_physics_and_predicts_its_model`: the retail facts above.

## Vehicles with no template (`h1_objects::rebuild::vehicle`)

| Part | Rule |
|---|---|
| Object header | type 1; Halo 1's bounds and model; predicted `mode` (`+0` kind 2, `+2` -1) then bitmaps (kind 0, index 0). V: every retail vehicle lists some, `mode` first |
| `hlmt`, `mode` | as scenery; Halo 1's converted `coll` and `antr` |
| Physics model | required: `vehicle_new` (`0x000eeb80`) fails when `hlmt +0x24` is -1 (`cmp` at `0x000eebcb`) and `object_new` deletes the vehicle. One body on the object (node -1) with one convex piece per collision node (solid cells enclosed, below), default pose, Halo 1's `phys` mass. With no solid collision (a10 fighterbomber, Halo ring) `rebuild::sphere_physics`: one 0.05-unit 1000 kg sphere at the origin, one material, one region |
| Vehicle type `vehi +0x1f0` | Halo 1's own. `ROLE_VEHICLE_TYPE` (turret, Halo 2's stationary vehicle) for a unit with none. Turrets hold no wheels, treads, hover points or engine raw (`+0x268`, `+0x2e8`, `+0x2f0` empty); their one physics element (`+0x2f8`) holds four unused child pointers (`0xffff0000`) and zeros elsewhere (`TURRET_PHYSICS_ROLE`, written with no powered mass points) |
| Seats `+0x1c8` | one per Halo 1 seat (unit `+0x2e4`, `0x11c` each: label `+4`, marker `+0x24`, camera marker `+0x84`, 32 characters; V on a10, b30, c10). Label becomes the rider's animation mode (`names::mode_name`: a10 `CT-driver` is `c_turret_ap_d`; `h1_campaign::scripts::seats` maps the scripts' text to the same mode); marker at `+8`, camera marker at `+0x60` (D: retail holds marker names there: `driver`, `gunner`, `camera_rider`) |
| Entry words (`TURRET_SEAT_ROLE`) | Halo 1 seats have no entry distance or angle and the engine admits no rider at zero (`0x000c9040`), so a seat with no counterpart takes the maximum relative velocity retail's turret seats hold, and `-1` for the invisible seat region; every seat's reach, cone and facing are Halo 1's rule ([rebuild-vehicles reference](2026-12-05-rebuild-vehicles-reference.md#boarding)). `turret_role_is_the_retail_turrets_majority` recomputes the table from every distinct retail turret |
| Everything else | definition default. Left empty though some retail vehicles fill them: camera tracks and HUD of the unit, seat HUD, damage. A vehicle with no seats (a10 Halo ring, b30 falling box) has none in Halo 2; three retail vehicles on 06a_sentinelwalls have none, so the sweep accepts an empty `vehi +0x1c8` |

Fields named for this (V; the disc proof round-trips all 71 retail
vehicles byte-identical with no pinned values):

| Field | Evidence |
|---|---|
| `vehi +0x1f0` `vehicle_type` (`enum16`: tank, jeep, type_2, dropship, hover, flier, turret) | E: [objects.md](../objects.md) (vehicle type). V: 0 scorpion, 1 warthog, 3 pelican, phantom, gravity throne, 4 ghost, wraith, spectre, creep, 5 banshee, 6 turrets; none holds 2 |
| `vehi +0x1c8` seat `label` | V: the scenario's seat-mapping masks select seats by it (`h1_campaign::scripts::seats`, on 05a) |
| `vehi +0x284` `suspension_sound`, `+0x294` `vehicle_material_effects` | V: objects.md lists `snd!` and `foot` here; the group word is `snd!`/none and `foot` with a null datum on every retail vehicle, so the schema could not see them. A fresh tag's zero span names tag 0 |

### Vehicles with no template proof

- `a10_vehicles_without_templates_are_rebuilt`: the five a10 vehicles
  convert, read back, write the same tree, pin nothing; predicted resources
  are `mode` then bitmaps; the model chain is in the tree; one seat per Halo 1
  seat with its label and marker; one physics element; the two null references null.

Check in game: the player seated in the cryotube during a10's opening and
getting out when the scripts open it. Suspects if it fails: the physics model
(a dynamic body not on a floor may drop or drift) and the rider's pose (the
player's graph may have no mode for the cryotube's seat label, D).

## Devices (`mach`, `ctrl`; `h1_objects::rebuild::device`)

| Field | Evidence |
|---|---|
| `devi +0xbc` `device_flags` | E: `object_new` reads it for device types; bit 0 set on retail devices whose position wraps |
| `devi +0xc0..+0xd4` six rates: power, power acceleration, position, position acceleration, depowered position, depowered position acceleration | E `0x00115431`/`0x00115437`: the position step blends `position_rate` and `depowered_position_rate` by power, times seconds per tick, so rates per second. V: no retail device holds 0 in an acceleration slot; 900 means "at once" |
| `devi +0x10c` `delay_time`, `+0x118` `activation_radius` | V: set on retail doors only, seconds and world units |
| `mach +0x11c` `machine_type` (door, platform, gear) | E `0x001153ee`: type 2 wraps the position at 1.0; `0x0011557e`: type 0 runs the door timer. V: doors 0, lifts and rails 1, flywheels and hinges 2 |
| `mach +0x11e` `machine_flags`, `+0x120` `door_open_time`, `+0x12c` `collision_response`, `+0x12e` `elevator_node` | E reads ([objects.md](../objects.md)); V: Halo 1's doors and lifts hold the same values at `mach +0x292`, `+0x294`, `+0x2e8`, `+0x2ea` |
| `ctrl +0x11c` `control_type`, `+0x11e` `control_trigger`, `+0x120` `control_value`, `+0x124` `action_string` | E reads (objects.md) |

Halo 1's device (`h1_objects::h1::Device`, V across the ten levels):

```
0x17c..0x290  device layer: flags +0x17c; six times in seconds +0x180..+0x198
              (Halo 2's rate order); delay +0x200; activation radius +0x21c
0x290..       machine: type +0x290, flags +0x292, door open time +0x294,
              collision response +0x2e8, elevator node +0x2ea
              control: type, trigger, value at +0x290..+0x298
```

### Device physics

Havok moves the player through a physics model only, and Halo 1's devices
have none, so a closed door would show, animate and stop bullets (`coll`)
but not block the player. A device with solid collision therefore gets a
built `phmo` (below): one body per collision node on the model node of the
same name, so each part moves with its node (V: `high_small_door`, a body
on each of its three moving nodes). Counted per level, 86 of the ten
levels' 156 device tags get one; the rest have no solid collision (mostly
light fixtures).

### Device placement

Placement (`h1_campaign::scenario`): Halo 1's machines (`+0x294`, `0x40`
each), controls (`+0x2ac`, `0x40`) and light fixtures (`+0x2c4`, `0x58`)
land in Halo 2's machine (`+0xa8`, `0x48`) and control (`+0xb8`, `0x44`)
blocks, fixtures after the machines. After the object fields both games
hold the power group, position group (`i16` indices into the device
groups, -1 none), device flags and the machine's or control's flags (Halo
1 `+0x28`, Halo 2 `+0x34`). Device groups are `h1_campaign::scripts::level`'s
(`+0xa0`, Halo 1's order); a conversion that leaves out level data writes
every group index as -1.

## Physics models from Halo 1 (`h1_objects::physics`, `rebuild::physics_model`)

### Solid-cell check

V (`collision_disc.rs`, `halo1_solid_space_becomes_physics_pieces`, all
16,189 cells of the ten levels): just outside a surface Halo 1's tree finds
open space 51,729 times and solid 179; just inside, solid 50,591 and open
1,317 (parts thinner than the probe step, open meshes); at 142,528 points
the tree and cells agree on all but 117 (points on a face).

### Physics model layout

| Part | Rule |
|---|---|
| Polyhedron | up to 12 corners inline at `+0x60` in up to three groups of four transposed points (capacity `0x80000003`); more take groups from the root `four_vectors` block in polyhedron order (capacity `0x80000000 \| groups`). Planes come from root `plane_equations`, in order, for every polyhedron; `+0xfc` is the plane count with bit 31 set |
| List | up to four children inline (capacity `0x80000004`); longer takes them from `list_children` (`0x80000000 \| n`). Retail bodies name a list directly 125 times, so no MOPP is written |
| Shape header | `+8` 1.0, `+0xc` 0.9, `+0x10` 0.6, `+0x14` piece volume, `+0x18` piece mass |
| Rigid body | `+0x1a` 2, `+0x1e` 5 (retail holds 1 to 6, 5 on most doors and vehicles; meaning not established), `+0x20` 1.0, `+0x28` 0.05; mass, centre of mass and inertia are the pieces' at the body's density |
| Material | `hard_metal_thick_cov`, header `+6` 76, the pair `high_small_door` holds (D: `+6` reads as an index into a global material table not named here). Halo 1's collision materials are not carried |
| Havok headers, pointers | zero; the engine writes them at load (`0x001ea9c0`) |
| Sharing | no block of a `phmo` is shared with another tag (`tag_repo_build::build::IN_PLACE`) |

Why no sharing: the loader turns each rigid body's and list child's
`{type, index}` reference into a pointer in the block itself. A block two
tags share is resolved twice and the second pass reads a pointer as a
reference: the resolver (`0x001eaf30`) returns null and the list's bounding
box faults reading its first child (`0x002fc139`). A fresh map shares equal
blocks by content, so equal list children (a10's cryotube vehicle and
machine) or equal rigid bodies (three a10 doors) would share.

### Vehicle bodies

A vehicle's body always holds one enclosing piece per collision node. Every
piece resting on the level is its own convex agent with up to four manifold
points (`0x00302c70`), all on the one contact constraint of the body and the
level. A hull of dozens of cells passes the 251 points a contact constraint
holds in retail (the add refuses past 250 properties, `0x00318c22`) and
grows its island's solver block past what the step's allocator gives; the
island is then left unsolved and the vehicle neither rests nor drives.
Retail vehicles hold a handful of shapes (coagulation: the scorpion a hull
and two treads, the warthog a hull and a bumper box;
[rebuild-vehicles.md](../rebuild-vehicles.md)).

