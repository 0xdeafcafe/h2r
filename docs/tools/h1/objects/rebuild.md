# Halo 1 objects rebuilt from definitions (`h1objects::rebuild`)

Status: built; run on converted Blood Gulch ([notes/rebuild.md](../notes/rebuild.md)).
The Halo 1 converter writes scenery, vehicles, bipeds, devices, physics
models, effects, weapons and particles from the typed definitions of
[tag-definitions.md](../../../formats/tags/tag-definitions.md), never by patching a
Halo 2 template. Evidence labels as in [map-format.md](../../../formats/map/map-format.md):
**E** engine code, **V** checked on the owner's disc, **D** a naming or
interpretation choice.

| Page | Covers |
|---|---|
| this page | scenery, vehicles with no Halo 2 counterpart, devices, physics models, the path table |
| [rebuild-vehicles.md](rebuild-vehicles.md) | every vehicle, bipeds |
| [rebuild-effects.md](rebuild-effects.md) | effects, lights, decals, `udlg`, `foot`, lens flares, weapons, particles |

## Scenery from definitions (`h1objects::rebuild::scenery`)

Each Halo 1 scenery object becomes three tags (`rebuild::scenery`,
`Converter::scenery`), no template read:

| Tag | Written |
|---|---|
| `scen` | `default_record`; type 6; Halo 1's bounding radius and offset; the model; predicted resources (the converted `mode` as kind 2 index -1, then each converted bitmap its shaders draw as kind 0); change colours; attachments and creation effect ([objects.md](objects.md#object-attachments)) |
| `hlmt` | render, collision and animation models; no physics model; nodes (`h1_assets::models::mode::hlmt_nodes`); regions with collision and physics region and permutation (`region_map`) |
| `mode` | converted by `h1_assets::models::mode`; material list rewritten: one material per Halo 1 shader, shader set or null, rest default |

**Physics.** Scenery has no `phmo`. Its `coll` keeps one BSP physics slot
per BSP, as retail scenery without a `phmo` does, and each placement's
collision merges into the level's instead (`h1convert::scenery_collision`,
[multiplayer.md](../multiplayer/multiplayer.md), "Collision"). Retail has both forms
(V: 05a 11 scenery with collision and no `phmo`, 5 with one; beavercreek 6
and 3; coagulation 0 and 6).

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
through ([notes](../notes/rebuild.md), "Scenery has no Havok body").

Retail does not use scenery for solid props either (V, coagulation): its
rocks are structure, its scenery are bases, bushes and trees, and its one
solid placed prop, the `powerhaus`, is a crate (`bloc`) whose `phmo` body
holds motion 5 (Havok motion 7, fixed), flags 0, node 0. A converted
scenery object with solid collision is solid as structure (instanced
geometry merged into the level's collision); a fixed-body crate is not built.

Proof (V, `tests/rebuild_disc.rs`):

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso \
  cargo test --release -p h1objects --test it -- rebuild_disc:: --skip unit_rebuild_disc:: --ignored --nocapture
```

- `every_scenery_rebuilds_from_its_definition`: every scenery object (ten
  levels on 05a, multiplayer maps on coagulation and beavercreek) converts;
  the three tags round-trip, pin nothing, name only converted tags; type,
  bounds, model chain and region count are Halo 1's; every `coll` has a BSP
  physics slot per BSP; a model is predicted first, its bitmaps after.
- `retail_scenery_has_bsp_physics_and_predicts_its_model`: the retail facts above.

## Vehicles with no template (`h1objects::rebuild::vehicle`)

Every vehicle is written from its `vehi`, whether or not a Halo 2 vehicle
resembles it; [rebuild-vehicles.md](rebuild-vehicles.md) has the full field
rules. a10 has five with no Halo 2 counterpart: the cryotube, the pilot and
pod chairs, the fighterbomber and the Halo ring. The scripts seat the
player in the cryotube and open it as the opening cinematic ends
(`unit_open cryotube_1`); an unplaced name would fault there, which
`h1campaign::scripts::compile::NONE_UNSAFE` guards for any unplaced name.

| Part | Rule |
|---|---|
| Object header | type 1; Halo 1's bounds and model; predicted `mode` (`+0` kind 2, `+2` -1) then bitmaps (kind 0, index 0). V: every retail vehicle lists some, `mode` first |
| `hlmt`, `mode` | as scenery; Halo 1's converted `coll` and `antr` |
| Physics model | required: `vehicle_new` (`0x000eeb80`) fails when `hlmt +0x24` is -1 (`cmp` at `0x000eebcb`) and `object_new` deletes the vehicle. One body on the object (node -1) with one convex piece per collision node (solid cells enclosed, below), default pose, Halo 1's `phys` mass. With no solid collision (a10 fighterbomber, Halo ring) `rebuild::sphere_physics`: one 0.05-unit 1000 kg sphere at the origin, one material, one region |
| Vehicle type `vehi +0x1f0` | Halo 1's own. `ROLE_VEHICLE_TYPE` (turret, Halo 2's stationary vehicle) for a unit with none. Turrets hold no wheels, treads, hover points or engine raw (`+0x268`, `+0x2e8`, `+0x2f0` empty); their one physics element (`+0x2f8`) is zero but four `-1` halves (`TURRET_PHYSICS_ROLE`, written with no powered mass points) |
| Seats `+0x1c8` | one per Halo 1 seat (unit `+0x2e4`, `0x11c` each: label `+4`, marker `+0x24`, camera marker `+0x84`, 32 characters; V on a10, b30, c10). Label becomes the rider's animation mode (`names::mode_name`: a10 `CT-driver` is `c_turret_ap_d`; `h1campaign::scripts::seats` maps the scripts' text to the same mode); marker at `+8`, camera marker at `+0x60` (D: retail holds marker names there: `driver`, `gunner`, `camera_rider`) |
| Entry words (`TURRET_SEAT_ROLE`) | Halo 1 seats have no entry distance or angle and the engine admits no rider at zero (`0x000c9040`), so every seat takes the entry radius, cone angle, facing angle and maximum relative velocity retail's turret seats hold, and `-1` for the invisible seat region. `turret_role_is_the_retail_turrets_majority` recomputes the table from every distinct retail turret |
| Everything else | definition default. Left empty though some retail vehicles fill them: camera tracks and HUD of the unit, seat HUD, damage. A vehicle with no seats (a10 Halo ring, b30 falling box) has none in Halo 2; three retail vehicles on 06a_sentinelwalls have none, so the sweep accepts an empty `vehi +0x1c8` |

Fields named for this (V; the disc proof round-trips all 71 retail
vehicles byte-identical with no pinned values):

| Field | Evidence |
|---|---|
| `vehi +0x1f0` `vehicle_type` (`enum16`: tank, jeep, type_2, dropship, hover, flier, turret) | E: [objects.md](objects.md) (vehicle type). V: 0 scorpion, 1 warthog, 3 pelican, phantom, gravity throne, 4 ghost, wraith, spectre, creep, 5 banshee, 6 turrets; none holds 2 |
| `vehi +0x1c8` seat `label` | V: the scenario's seat-mapping masks select seats by it (`h1campaign::scripts::seats`, on 05a) |
| `vehi +0x284` `suspension_sound`, `+0x294` `foot_ref_294` | V: objects.md lists `snd!` and `foot` here; the group word is `snd!`/none and `foot` with a null datum on every retail vehicle, so the schema could not see them. A fresh tag's zero span names tag 0 |

Proof:

```sh
cargo test --release -p h1objects --test it unit_rebuild_disc:: -- --ignored --nocapture
cargo test --release -p h1campaign --test cutscenes a10_cryotube -- --ignored --nocapture
```

- `a10_vehicles_without_templates_are_rebuilt`: the five a10 vehicles
  convert, read back, write the same tree, pin nothing; predicted resources
  are `mode` then bitmaps; the model chain is in the tree; one seat per Halo 1
  seat with its label and marker; one physics element; the two null references null.

Check in game: the player seated in the cryotube during a10's opening and
getting out when the scripts open it. Suspects if it fails: the physics model
(a dynamic body not on a floor may drop or drift) and the rider's pose (the
player's graph may have no mode for the cryotube's seat label, D).

## Every vehicle from definitions (`h1objects::rebuild::vehicle`)

Moved to [Rebuilt Halo 1 objects: vehicles and bipeds](rebuild-vehicles.md#every-vehicle-from-definitions-h1objectsrebuildvehicle).

## Bipeds from definitions (`h1objects::rebuild::biped`)

Moved to [Rebuilt Halo 1 objects: vehicles and bipeds](rebuild-vehicles.md#bipeds-from-definitions-h1objectsrebuildbiped).

## Devices (`mach`, `ctrl`; `h1objects::rebuild::device`)

`crates/formats/tags/src/defs/devi.txt`: `struct devi` (`0..0x11c`, object
header plus device layer) and the `mach` (`0x134`) and `ctrl` (`0x140`)
roots. All 135 retail machines and 14 controls round-trip byte-identical.
The disc has no `lifi` tags, so no `lifi` definition. Fields the
conversion writes:

| Field | Evidence |
|---|---|
| `devi +0xbc` `device_flags` | E: `object_new` reads it for device types; bit 0 set on retail devices whose position wraps |
| `devi +0xc0..+0xd4` six rates: power, power acceleration, position, position acceleration, depowered position, depowered position acceleration | E `0x00115431`/`0x00115437`: the position step blends `position_rate` and `depowered_position_rate` by power, times seconds per tick, so rates per second. V: no retail device holds 0 in an acceleration slot; 900 means "at once" |
| `devi +0x10c` `delay_time`, `+0x118` `activation_radius` | V: set on retail doors only, seconds and world units |
| `mach +0x11c` `machine_type` (door, platform, gear) | E `0x001153ee`: type 2 wraps the position at 1.0; `0x0011557e`: type 0 runs the door timer. V: doors 0, lifts and rails 1, flywheels and hinges 2 |
| `mach +0x11e` `machine_flags`, `+0x120` `door_open_time`, `+0x12c` `collision_response`, `+0x12e` `elevator_node` | E reads ([objects.md](objects.md)); V: Halo 1's doors and lifts hold the same values at `mach +0x292`, `+0x294`, `+0x2e8`, `+0x2ea` |
| `ctrl +0x11c` `control_type`, `+0x11e` `control_trigger`, `+0x120` `control_value`, `+0x124` `action_string` | E reads (objects.md) |

Halo 1's device (`h1objects::h1::Device`, V across the ten levels):

```
0x17c..0x290  device layer: flags +0x17c; six times in seconds +0x180..+0x198
              (Halo 2's rate order); delay +0x200; activation radius +0x21c
0x290..       machine: type +0x290, flags +0x292, door open time +0x294,
              collision response +0x2e8, elevator node +0x2ea
              control: type, trigger, value at +0x290..+0x298
```

A time `t` becomes rate `1/t`; zero time is zero rate, or 900 in an
acceleration slot. A light fixture (`lifi`) is written as a platform
machine with its lights as attachments ([rebuild-effects.md](rebuild-effects.md),
"Lens flares, debris and light fixtures"). The open, close, opened,
closed, depowered, repowered and delay transitions are carried when they
name an `effe` or `snd!` (`Converter::device`); any other group is a named
conversion error.

Havok moves the player through a physics model only, and Halo 1's devices
have none, so a closed door would show, animate and stop bullets (`coll`)
but not block the player. A device with solid collision therefore gets a
built `phmo` (below): one body per collision node on the model node of the
same name, so each part moves with its node (V: `high_small_door`, a body
on each of its three moving nodes). Counted per level, 86 of the ten
levels' 156 device tags get one; the rest have no solid collision (mostly
light fixtures).

Placement (`h1campaign::scenario`): Halo 1's machines (`+0x294`, `0x40`
each), controls (`+0x2ac`, `0x40`) and light fixtures (`+0x2c4`, `0x58`)
land in Halo 2's machine (`+0xa8`, `0x48`) and control (`+0xb8`, `0x44`)
blocks, fixtures after the machines. After the object fields both games
hold the power group, position group (`i16` indices into the device
groups, -1 none), device flags and the machine's or control's flags (Halo
1 `+0x28`, Halo 2 `+0x34`). Device groups are `h1campaign::scripts::level`'s
(`+0xa0`, Halo 1's order); a conversion that leaves out level data writes
every group index as -1.

```sh
H2_DISC=... H2_DEFS_GROUPS=mach,ctrl cargo test --release -p tags --test tag_defs -- --ignored --nocapture
```

## Physics models from Halo 1 (`h1objects::physics`, `rebuild::physics_model`)

A Halo 1 collision BSP's 3D tree ends in leaves (open space) and missing
children (solid; `h1objects::query`). Each root-to-missing path is a set of
half-spaces; clipped to the BSP's vertex box, their intersection is a
convex cell, and the cells together are exactly the solid space.
`physics::solid_cells` walks the tree and returns each non-empty cell:
corners, face planes, volume, centroid, inertia.

```mermaid
flowchart LR
  A[coll BSP 3D tree] -->|solid_cells| B[convex cells]
  B -->|rebuild::physics_model| C[phmo: polyhedra, bodies, list shapes]
  C --> D[vehicle / device / biped body per node]
```

V (`collision_disc.rs`, `halo1_solid_space_becomes_physics_pieces`, all
16,189 cells of the ten levels): just outside a surface Halo 1's tree finds
open space 51,729 times and solid 179; just inside, solid 50,591 and open
1,317 (parts thinner than the probe step, open meshes); at 142,528 points
the tree and cells agree on all but 117 (points on a face).

`rebuild::physics_model` writes the `phmo`: each cell a polyhedron, a body
with several a list of them, then bodies, one material, one region and
permutation naming every body, and the model's nodes (parent, next sibling,
first child) when a body names one. Layout follows the disc's polyhedron
physics models (V: `high_small_door`, `ghost`, `pelican`):

| Part | Rule |
|---|---|
| Polyhedron | up to 12 corners inline at `+0x60` in up to three groups of four transposed points (capacity `0x80000003`); more take groups from the root `four_vectors` block in polyhedron order (capacity `0x80000000 \| groups`). Planes come from root `plane_equations`, in order, for every polyhedron; `+0xfc` is the plane count with bit 31 set |
| List | up to four children inline (capacity `0x80000004`); longer takes them from `list_children` (`0x80000000 \| n`). Retail bodies name a list directly 125 times, so no MOPP is written |
| Shape header | `+8` 1.0, `+0xc` 0.9, `+0x10` 0.6, `+0x14` piece volume, `+0x18` piece mass |
| Rigid body | `+0x1a` 2, `+0x1e` 5 (retail holds 1 to 6, 5 on most doors and vehicles; meaning not established), `+0x20` 1.0, `+0x28` 0.05; mass, centre of mass and inertia are the pieces' at the body's density |
| Material | `hard_metal_thick_cov`, header `+6` 76, the pair `high_small_door` holds (D: `+6` reads as an index into a global material table not named here). Halo 1's collision materials are not carried |
| Havok headers, pointers | zero; the engine writes them at load (`0x001ea9c0`) |
| Sharing | no block of a `phmo` is shared with another tag (`tags::repo::build::IN_PLACE`) |

Why no sharing: the loader turns each rigid body's and list child's
`{type, index}` reference into a pointer in the block itself. A block two
tags share is resolved twice and the second pass reads a pointer as a
reference: the resolver (`0x001eaf30`) returns null and the list's bounding
box faults reading its first child (`0x002fc139`). A fresh map shares equal
blocks by content, so equal list children (a10's cryotube vehicle and
machine) or equal rigid bodies (three a10 doors) would share.

Mass is cell volume at 1000 kg per cubic metre (`convert::DENSITY`, per cubic
world unit). A body of more than 64 cells (`physics::MAX_PIECES`; the most
built on the ten levels is b30's falling box, 62) keeps one enclosing piece
per node (`physics::enclosed`): the intersection of the cells' own faces
holding every corner and of 26 axis, edge and corner planes moved out to
the farthest corner.

A vehicle's body always holds one enclosing piece per collision node. Every
piece resting on the level is its own convex agent with up to four manifold
points (`0x00302c70`), all on the one contact constraint of the body and the
level. A hull of dozens of cells passes the 251 points a contact constraint
holds in retail (the add refuses past 250 properties, `0x00318c22`) and
grows its island's solver block past what the step's allocator gives; the
island is then left unsolved and the vehicle neither rests nor drives.
Retail vehicles hold a handful of shapes (coagulation: the scorpion a hull
and two treads, the warthog a hull and a bumper box;
[rebuild-vehicles.md](rebuild-vehicles.md)).

## Effects from definitions (`h1objects::rebuild::effect`)

Moved to [Rebuilt Halo 1 objects: effects, weapons and particles](rebuild-effects.md#effects-from-definitions-h1objectsrebuildeffect).

## Weapons, equipment, projectiles and damage (`h1objects::arsenal`)

Moved to [Rebuilt Halo 1 objects: effects, weapons and particles](rebuild-effects.md#weapons-equipment-projectiles-and-damage-h1objectsarsenal).

## Particles and contrails (`prt3`, `cont`)

Moved to [Rebuilt Halo 1 objects: effects, weapons and particles](rebuild-effects.md#particles-and-contrails-prt3-cont).

## Which converted objects use the definitions

Every row is definitions only; there is no template path for any of them.

| Groups | Written from | Why |
|---|---|---|
| `vehi`, `scen`, `mach`, `ctrl`, `lifi` (as `mach`) | definitions | no template path |
| `phmo` of a vehicle or device | Halo 1's collision as polyhedra; stand-in sphere with no solid collision | `vehicle_new` refuses a model with none; Havok sees a device only through one |
| `bipd` | Halo 1's values; shield shader, damage sections and Halo 2 HUD view from the Halo 2 counterpart | |
| `phmo` of a biped | Halo 1's collision as polyhedra, a body per node, joined as a ragdoll | Halo 1 gives no ragdoll |
| `weap`, `eqip`, `proj`, `jpt!` the projectiles deal | Halo 1's values | |
| `effe` (parts, vehicle attachments, creation effects), `ligh`, `deca`, `lens`, `garb` | definitions | sound, light, decal, damage, object and particle-system parts |

## What's left

| Item | State | Where |
|---|---|---|
| Island solve falls back with "the LIFO block does not fit" for a large island | open: the allocator model does not cover the route, so the island runs lifted; a vehicle hull of many cells can hit it | `crates/rewrites/sim-havok/src/island_solve.rs` (`Fallback::Overflow`), [havok-integrate.md](../../../rewrites/sim-havok/havok-integrate.md) |
| `block_30` pairs retail doors hold (adjacent bodies' nodes), constraints, Halo 1's `phys` mass points | not built (D) | `rebuild::physics_model` |
| Rigid body `+0x1e` meaning (5 on most doors and vehicles) and material header `+6` | written as majority values; unexplained | this page, physics table |
| Device placement colour, intensity and cone of a light fixture | not carried | [rebuild-effects.md](rebuild-effects.md) |
| Vehicle-specific gaps (view-angle draw, Ghost entry) | see [rebuild-vehicles.md](rebuild-vehicles.md#whats-left) | |
