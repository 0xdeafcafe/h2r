# Halo 1 objects rebuilt from definitions (`h1_objects::rebuild`)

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

## Scenery from definitions (`h1_objects::rebuild::scenery`)

Each Halo 1 scenery object becomes three tags (`rebuild::scenery`,
`Converter::scenery`), no template read:

| Tag | Written |
|---|---|
| `scen` | `default_record`; type 6; Halo 1's bounding radius and offset; the model; predicted resources (the converted `mode` as kind 2 index -1, then each converted bitmap its shaders draw as kind 0); change colours; attachments and creation effect ([objects.md](objects.md#object-attachments)) |
| `hlmt` | render, collision and animation models; no physics model; nodes (`h1_assets::models::mode::hlmt_nodes`); regions with collision and physics region and permutation (`region_map`) |
| `mode` | converted by `h1_assets::models::mode`; material list rewritten: one material per Halo 1 shader, shader set or null, rest default |

**Physics.** Scenery has no `phmo`. Its `coll` keeps one BSP physics slot
per BSP, as retail scenery without a `phmo` does. Campaign builds
[collision instances](../campaign/campaign-levels.md#solid-scenery) for
permanent scenery and uses named model variants for different physical
shapes. Multiplayer merges placement collision into the level
(`h1_convert::scenery_collision`, [multiplayer.md](../multiplayer/multiplayer.md),
"Collision"). Retail has both forms
(V: 05a 11 scenery with collision and no `phmo`, 5 with one; beavercreek 6
and 3; coagulation 0 and 6).

The engine never gives scenery a Havok body (only biped, vehicle, machine,
crate and creature objects get a physics component), so a `phmo` would be
inert. Retail's solid props are structure or crates; a converted scenery
object with solid collision is solid as structure, and a fixed-body crate is
not built. Engine addresses, the run and the retail census:
[reference](notes/2026-12-05-rebuild-reference.md#scenery-from-definitions-h1_objectsrebuildscenery).

Proof (V, `tests/rebuild_disc.rs`):

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso \
  cargo test --release -p h1-objects --test it -- rebuild_disc:: --skip unit_rebuild_disc:: --ignored --nocapture
```

Test names and what each checks: [reference](notes/2026-12-05-rebuild-reference.md#scenery-proof).

## Vehicles with no template (`h1_objects::rebuild::vehicle`)

Every vehicle is written from its `vehi`, whether or not a Halo 2 vehicle
resembles it; [rebuild-vehicles.md](rebuild-vehicles.md) has the full field
rules. a10 has five with no Halo 2 counterpart: the cryotube, the pilot and
pod chairs, the fighterbomber and the Halo ring. The scripts seat the
player in the cryotube and open it as the opening cinematic ends
(`unit_open cryotube_1`); an unplaced name would fault there, which
`h1_campaign::scripts::compile::NONE_UNSAFE` guards for any unplaced name.

The tutorial seats the player in a vehicle while the other cryotubes are
machines. Both forms use the same source frame and lid. Each collision
body follows its own node with keyframed motion
(`scripted_props::SEAT_BODY`, tag motion 4, Havok 6). The frame stays at the
scenario placement while the lid follows the hinge over all 154 frames.

The source model has an occupied high-detail section and an empty section.
The vehicle uses `cryotube_player` for its model and render model so every
detail level draws the empty section. The seated player supplies the body.
Background machines retain their original detail choices.

The pilot chair, pod chair and docked lifepod use the same stationary seat
rule. Flying lifepods retain their flight physics.

A rebuilt vehicle is Halo 1's header, bounds and model, an `hlmt` and
`mode` as for scenery, and a required physics model (`vehicle_new` fails when
`hlmt +0x24` is -1 and `object_new` deletes the vehicle). The vehicle type is
Halo 1's, the turret role for a unit with none. There is one seat per Halo 1
seat, and every other field keeps the definition default. The part rules
and the fields named for this: [reference](notes/2026-12-05-rebuild-reference.md#vehicles-with-no-template-h1_objectsrebuildvehicle).

Proof:

```sh
cargo test --release -p h1-objects --test it unit_rebuild_disc:: -- --ignored --nocapture
cargo test --release -p h1-campaign --test cutscenes a10_cryotube -- --ignored --nocapture
```

Test `a10_vehicles_without_templates_are_rebuilt` and the in-game check
(the player seated in the cryotube during a10's opening): [reference](notes/2026-12-05-rebuild-reference.md#vehicles-with-no-template-proof).

## Every vehicle from definitions (`h1_objects::rebuild::vehicle`)

Moved to [Rebuilt Halo 1 objects: vehicles and bipeds](rebuild-vehicles.md#every-vehicle-from-definitions-h1_objectsrebuildvehicle).

## Bipeds from definitions (`h1_objects::rebuild::biped`)

Moved to [Rebuilt Halo 1 objects: vehicles and bipeds](rebuild-vehicles.md#bipeds-from-definitions-h1_objectsrebuildbiped).

## Devices (`mach`, `ctrl`; `h1_objects::rebuild::device`)

`crates/formats/tag-defs-data/defs/devi.txt`: `struct devi` (`0..0x11c`, object
header plus device layer) and the `mach` (`0x134`) and `ctrl` (`0x140`)
roots. All 135 retail machines and 14 controls round-trip byte-identical.
The disc has no `lifi` tags, so no `lifi` definition. Fields the
conversion writes:

Fields written, with their engine reads, and Halo 1's device layout:
[reference](notes/2026-12-05-rebuild-reference.md#devices-mach-ctrl-h1_objectsrebuilddevice).

A time `t` becomes rate `1/t`; zero time is zero rate, or 900 in an
acceleration slot. A light fixture (`lifi`) is written as a platform
machine with its lights as attachments ([rebuild-effects.md](rebuild-effects.md),
"Lens flares, debris and light fixtures"). The open, close, opened,
closed, depowered, repowered and delay transitions are carried when they
name an `effe` or `snd!` (`Converter::device`); any other group is a named
conversion error.

Havok moves the player through a physics model only and Halo 1's devices
have none, so a device with solid collision gets a built `phmo`: one body per
collision node, on the model node of the same name (86 of the ten levels' 156
device tags; the rest have no solid collision). Evidence:
[reference](notes/2026-12-05-rebuild-reference.md#device-physics).

Placement lands Halo 1's machines, controls and light fixtures in Halo 2's
machine and control blocks, fixtures after the machines; device groups are
`h1_campaign::scripts::level`'s. Offsets: [reference](notes/2026-12-05-rebuild-reference.md#device-placement).

```sh
H2_DISC=... H2_DEFS_GROUPS=mach,ctrl cargo test --release -p tags --test tag_defs -- --ignored --nocapture
```

## Physics models from Halo 1 (`h1_objects::physics`, `rebuild::physics_model`)

A Halo 1 collision BSP's 3D tree ends in leaves (open space) and missing
children (solid; `h1_objects::query`). Each root-to-missing path is a set of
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

The solid cells agree with Halo 1's tree at all but 117 of 142,528 probe
points (test `halo1_solid_space_becomes_physics_pieces`). Figures:
[reference](notes/2026-12-05-rebuild-reference.md#solid-cell-check).

`rebuild::physics_model` writes the `phmo`: each cell a polyhedron, a body
with several a list of them, then bodies, one material, one region and
permutation naming every body, and the model's nodes (parent, next sibling,
first child) when a body names one. Layout follows the disc's polyhedron
physics models (V: `high_small_door`, `ghost`, `pelican`):

A `phmo` holds polyhedron shapes (up to 12 corners inline) and lists (up to
four children inline), shape headers, rigid bodies, one material and zero
Havok headers; the engine fills those at load. No block is shared with
another tag (`tag_repo_build::build::IN_PLACE`): the loader turns each reference
into a pointer inside the block, so a shared block resolves twice and faults.
Values and addresses: [reference](notes/2026-12-05-rebuild-reference.md#physics-model-layout).

Mass is cell volume at 1000 kg per cubic metre (`convert::DENSITY`, per cubic
world unit). A body of more than 64 cells (`physics::MAX_PIECES`; the most
built on the ten levels is b30's falling box, 62) keeps one enclosing piece
per node (`physics::enclosed`): the intersection of the cells' own faces
holding every corner and of 26 axis, edge and corner planes moved out to
the farthest corner.

A vehicle's body holds one enclosing piece per collision node. A hull of
dozens of cells passes the contact constraint's 251-point limit and leaves
its island unsolved, so the vehicle neither rests nor drives. Retail vehicles
hold a handful of shapes. Addresses: [reference](notes/2026-12-05-rebuild-reference.md#vehicle-bodies).

## Effects from definitions (`h1_objects::rebuild::effect`)

Moved to [Rebuilt Halo 1 objects: effects, weapons and particles](rebuild-effects.md#effects-from-definitions-h1_objectsrebuildeffect).

## Weapons, equipment, projectiles and damage (`h1_objects::arsenal`)

Moved to [Rebuilt Halo 1 objects: effects, weapons and particles](rebuild-effects.md#weapons-equipment-projectiles-and-damage-h1_objectsarsenal).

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
| Island solve falls back with "the LIFO block does not fit" for a large island | open: the allocator model does not cover the route, so the island runs lifted; a vehicle hull of many cells can hit it | `crates/engine/sim-havok/src/island_solve.rs` (`Fallback::Overflow`), [havok-integrate.md](../../../engine/sim-havok/havok-integrate.md) |
| `block_30` pairs retail doors hold (adjacent bodies' nodes), constraints, Halo 1's `phys` mass points | not built (D) | `rebuild::physics_model` |
| Rigid body `+0x1e` meaning (5 on most doors and vehicles) and material header `+6` | written as majority values; unexplained | this page, physics table |
| Device placement colour, intensity and cone of a light fixture | not carried | [rebuild-effects.md](rebuild-effects.md) |
| Vehicle-specific gaps (view-angle draw, Ghost entry) | see [rebuild-vehicles.md](rebuild-vehicles.md#whats-left) | |
