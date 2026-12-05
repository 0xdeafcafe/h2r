# Halo 1 physics

Status: Design, with the oracle rig (slice 1) built. The system is not built: `crates/rewrites/sim-h1/src/lib.rs` is empty beyond its doc comment, and the converter still writes the donor drive (`crates/tools/h1objects/src/rebuild.rs`). The slices at the end are the build order.
Code: `crates/rewrites/sim-h1/` (the system; today `tests/oracle/` and `tests/h1_oracle.rs`), `crates/formats/h1-contract/src/physics/` (new, the tag layouts), `crates/tools/h1objects/src/to_store.rs` (the store entry). Tests: `crates/rewrites/sim-h1/tests/`.
Switch: none. An object runs this physics when its definition carries Halo 1 movement data.

```text
 halo1.iso                         tag store                              sim tick, 30 Hz
 ─────────                         ─────────                              ───────────────
 vehi / bipd / unit words ─┐
 phys (mass points)        ├ as-is ─► halo1\<path>.h1mv ───────────────► sim-h1
 matg material rows       ─┘          (named by the converted            │  vehicle step, biped step
                                       vehi / bipd)                      │  (Halo 1's own arithmetic)
 converted vehi / bipd / hlmt / phmo ─► seats, model, Havok shapes ────► │
                                                                         ├─► sim-collision: structure only
 unit control (player, AI) ────────────────────────────────────────────► │
                                                                         └─► Havok: object contacts only
```

Halo 1 vehicles and bipeds move by Halo 1's own physics, ported by hand to
Rust from Halo 1's Xbox executable and run as a system of the native sim.
No Halo 1 code is lifted or recompiled into the game. Havok keeps
object-to-object contacts and nothing else for these objects. The one rule:
a Halo 1 object's movement reads only Halo 1's numbers, on any map and in
any sandbox ([asset-store.md](../tools/h1/asset-store.md), "The sandbox table").

## Which objects

| Object | Runs | Decided by |
|---|---|---|
| A vehicle whose `vehi` names an `h1mv` entry | the Halo 1 vehicle step | the definition, at object creation |
| A biped whose `bipd` names an `h1mv` entry | the Halo 1 biped step | the same |
| Any other vehicle or biped | Halo 2's update (`sim_objects::vehicle`, `sim_objects::biped`) | unchanged |
| A Halo 1 weapon, item, projectile, scenery | Halo 2's update, with Halo 1 gravity (see "Gravity") | the `halo1\` key of its definition |

The mark is data in the definition, not the map or a setting. A Halo 1
vehicle placed on a Halo 2 map, or spawned by a Halo 2 sandbox role, runs
the Halo 1 step. `game.sandbox` and `model_for_map`
(`crates/extensions/game-core/src/health.rs`) are not read.

## Data kept from Halo 1

The converter copies these as they are, in Halo 1's units (per tick, world
units) and byte layout. `h1-contract` holds one typed reader per part,
shared by the converter, the system and Studio.

| Part of `h1mv` | Halo 1 source | Fields the step reads |
|---|---|---|
| `phys` | the vehicle's `phys` tag, whole | radius word (its sign picks the solver), mass, centre of mass, density, gravity scale, ground, water and air friction words, the moments and inertia matrices, every mass point (node, powered index, flags, masses, densities, position, forward, up, friction type and words, radius), every powered mass point |
| `vehicle` | the type words of `vehi` (`+0x2f0` to the end of the block) | flags, type, speeds, accelerations, turn and slide limits, wheel circumference, turn rate, blur, the flipping words |
| `biped` | the type words of `bipd` | turning speeds, flags, jump velocity, the landing and falling words, slope angles, air and ground movement words, standing and crouching heights, collision radius, autoaim width |
| `unit` | the movement words of the unit block | acceleration words, aiming and looking limits and rates, the seat list's order (pairs a rider with its seat) |
| `materials` | Halo 1's `matg` rows | ground friction, normal, depth and damping scales per material type |
| `nodes` | the model's node names in Halo 1's order | pairs a mass point's node with the converted model's node |

The converted `vehi` or `bipd` names its `h1mv` entry in a spare word pair,
a four-character mark and a tag reference (the route `H1PC` and `H1PP` take,
`crates/formats/tags/src/effects/h1_attachment.rs`). The entry is keyed
`halo1\<path>.h1mv`; a conversion never reads its level or sandbox, so one
entry serves every map.

Converted, not kept: the model and animation (`antr` to `jmad`), seats,
weapons, camera, the Havok shapes built from Halo 1's collision model,
effects and sounds. The gravity constant is in the executable (`0x001fb648`,
**E**), so it is a named constant of `sim-h1`, not tag data.

## How it works

```mermaid
flowchart TD
  A[apply_input: unit control] --> B[objects_before_physics walk]
  B --> C{definition has h1mv?}
  C -- no --> D[Halo 2 vehicle / biped update]
  C -- vehicle --> E[H1 vehicle step: type control, mass points, integrate, structure collide]
  C -- biped --> F[H1 biped step: movement, jump, move and slide on structure]
  E --> G[hand pose target to the Havok body as velocity]
  F --> G
  G --> H[havok_step: object contacts]
  H --> I[objects_after_physics: reconcile]
  I --> J[function values, suspension, aim to animation]
```

The step is a branch of the object walk, not a new row of `SYSTEMS`
(`crates/rewrites/engine/src/sim_tick.rs`): every row there carries a
retail entry. The vehicle and biped updates in `sim-objects` test the
definition's `h1mv` mark first and call `sim_h1::vehicle::step` or
`sim_h1::biped::step`; the reconcile runs after physics. Both walks add the
`H1` store to their declared write sets.

### Vehicle step

Order is Halo 1's vehicle update (`0x00039450`, **E**), the update slot of
the vehicle type definition at `0x001fc2d0`.

| # | Stage | Halo 1 routine |
|---|---|---|
| 1 | Driver input to steering and throttle state | head of `0x39450` |
| 2 | Type control: the powered mass point inputs (table below) | by type |
| 3 | Physics entry | `0x84d40` |
| 3a | Body frame from the object | `0x81900` |
| 3b | Forces per mass point: gravity, ground spring and friction, water, air, antigravity | `0x83970`, ground probe `0x82380`, water depth `0x58020` |
| 3c | Add the queued external force and torque (object `+0x460` to `+0x474`), then clear them | `0x84d40` |
| 3d | Integrate velocities through the inertia matrices | `0x81b90` |
| 3e | Move and collide with the structure | `0x84c00`, `0x81160`, `0x846e0` |
| 4 | Common tail: suspension and wheel state, engine and blur values, flipped and stuck timers | `0x37330`, `0x369f0`, `0x37520`, `0x35630` |
| 5 | Flight ceiling for the two flying types | tail of `0x39450` |

Type control is selected by the `vehicle` type word through the jump table
at `0x39cf8` (**E**). The names are the tag definition's order (**S**: a
disc census of type word against vehicle confirms it).

| Type | Kind | Routine | Slice |
|---|---|---|---|
| 0 | tread (tank) | `0x392e0` | 10 |
| 1 | wheeled (jeep) | `0x391c0` | 9 |
| 2 | boat | `0x38e90` | 12, only if the census finds one |
| 3 | plane | `0x38ac0` | 12 |
| 4 | hover (scout) | `0x37ff0` | 11 |
| 5 | flying (fighter) | `0x37f80`, with `0x37760` and `0x37ab0` | 12 |
| 6 | turret | none: `0x84d40` with no powered points | 8 |

The physics entry branches on the sign of `phys +0x00` (**E**, `0x84d40`):
positive runs one large routine (`0x824b0`), otherwise the staged path 3a to
3e. The port covers the staged path; the converter refuses a positive-radius
tag by name until the census finds one on a vehicle.

### Biped step

Order is Halo 1's biped update (`0x0004c980`, **E**), the update slot of the
biped type definition at `0x001fc228`. Roles marked **S** are read from call
shape and constants; the oracle slice confirms them.

| # | Stage | Halo 1 routine |
|---|---|---|
| 1 | Airborne and landing timers, hard and soft landing (reads gravity) | `0x4b580` (**S**) |
| 2 | Seat and parent handling: a seated biped takes its seat's pose and skips 4 to 6 | `0x428f0`, `0x425d0` (**S**) |
| 3 | Facing and aim from control | `0x478d0` (**S**) |
| 4 | Movement: throttle, crouch and slope to a wanted velocity; air control | `0x48090` (**S**) |
| 5 | Physics: picks ground, air or limp handling | `0x4b9d0`, `0x4bc90` |
| 6 | Move and slide on collision features (reads gravity) | `0x49600`, calls `0x171f10`, `0x864c0` |
| 7 | Ground fit and the feet-on-surface state | `0x4a9f0`, `0x4dec0`, `0x4d6c0` (**S**) |
| 8 | Jump; sets the launch velocity from `biped` jump velocity | `0x4b170` (**E**: the only reader of the super jump cheat byte) |
| 9 | Crouch, landing and stun animation requests, handed to the converted graph | `0x4b000`, `0x4b3a0`, `0x4b410` (**S**) |

Being thrown is not a separate path: an impulse (a blast, a Havok vehicle
contact) changes the object's velocity, and stages 5 and 6 carry it as
airborne movement. Flying bipeds use the branch of stage 5 that Halo 1 uses.

## Collision queries

Halo 1's routines test the structure and the objects together. The structure
side goes to `sim-collision` and the object side stays with Havok, so every
query is asked with objects excluded.

| Halo 1 query | Halo 1 routine | Used by | Ours |
|---|---|---|---|
| Ray, with material | `0x1721b0` | biped ground and step checks, vehicle stuck checks | `sim_collision::queries::abi::query::trace` with structure-only flags; `QueryResult.material` |
| Collision features in a sphere | `0x171f10`, with `0x88110`, `0x868f0` | biped slide, mass point ground probe | new `sim_collision::queries::features::in_sphere` |
| Test a sphere or segment against gathered features | `0x86720`, `0x864c0` (**S** on which is which) | ground probe, vehicle and biped moves | new, in `sim_h1::world`, pure arithmetic |
| Depth of a point below the cluster's water plane | `0x58020` | mass point buoyancy, hover over water | new public `sim_collision::queries::liquid::depth`, from the private `liquid()` in `queries/abi/query/clusters.rs` |
| World bounds | scenario cell read in `0x39450` | flying ceiling | the structure's world bounds |

`sim_h1::world::World` is the trait these sit behind. The game implements it
over `sim-collision`; the oracle and the unit tests implement it over an
analytic world (plane, slope, wall, step, water plane), so the port and the
reference see the same answers.

Halo 1 scales ground friction by the surface's material type through the
`materials` rows. A Halo 1 structure keeps the type per collision surface; a
Halo 2 structure maps its material to one through a table in `h1-contract`
(**Design**, a data table in the sandbox content).

## Havok interplay

| Concern | Owner |
|---|---|
| Vehicle against structure (ground, walls, ceilings) | the Halo 1 step, stage 3 |
| Biped against structure | the Halo 1 step, stages 5 and 6 |
| Vehicle against vehicle, crate, scenery, biped | Havok contacts on the converted `phmo` body |
| Biped against vehicle, crate, biped | Havok, the character shape Halo 2 bipeds use |
| Gravity on the body | the Halo 1 step; the body's gravity factor is 0 |

A Halo 1 vehicle's Havok body is dynamic and its collision filter excludes
the structure. Before `havok_step` the step writes the body's linear and
angular velocity so the solver's integration lands on the step's pose target
(`OBJECT_SET_VELOCITY`, [object-update.md](sim-objects/object-update.md)).
After it, `sim_h1::reconcile` reads the contact list
(`sim_havok::halo::object_contacts`):

| The body this tick | Pose and velocity taken |
|---|---|
| had no object contact | the Halo 1 target, written exactly (`OBJECT_SET_TRANSFORM`) |
| had an object contact | Havok's; the Halo 1 structure collide runs on it next tick |

The body's mass and inertia are Halo 1's (`phys`). It holds the hull and the
tyres or treads, and nothing of it touches the ground. Friction points, hover
points and phantom spheres are not written to the converted `vehi`.

## Control input

| Input | Read from | Written by |
|---|---|---|
| Throttle (forward, left, up) | `UnitPart.throttle` (`crates/rewrites/sim-objects/src/unit_part.rs`) | player: `sim_players::apply::unit_control`; AI: `crates/rewrites/sim-ai/src/x/unit.rs` |
| Facing and aim | `UnitPart.desired_facing`, `desired_aim` | the same |
| Jump, crouch, action bits | `UnitPart.control_flags`, `crouch` | the same |
| A vehicle's driver | the driver seat's unit | seat entry |

The step reads the unit control record and nothing above it. Halo 2 inputs
with no Halo 1 meaning (boost, the hand brake) are ignored.

## Outputs to animation and effects

| Output | Halo 1 source | Consumer |
|---|---|---|
| Suspension compression per mass point | stage 3b contact state | the converted graph's suspension overlays, one per friction point in Halo 1's order |
| Wheel and tread spin | stage 4 (`0x37330`) | the wheel nodes |
| Steering, hover and engine values, slide, blur | the vehicle's function export (`0x35a70`) | object functions that drive effects, sounds and node overlays |
| Aim and look angles, airborne and landing state | biped stages 3, 1 and 9 | the converted `jmad` aim overlays and state requests |

Animation stays converted: the step publishes these values and does not
sample or blend.

## Gravity

Halo 1 gravity is weaker than Halo 2's. The vehicle and biped steps apply
Halo 1's constant themselves. Other `halo1\` objects (projectiles, items,
dropped weapons) take a per-object gravity factor that `sim-h1` sets at
creation, in place of the converter's `GRAVITY_RATIO` patches
(`crates/tools/h1objects/src/arsenal.rs`, `rebuild.rs`).

## Saves and networking

| Concern | Design |
|---|---|
| State | a `Store` of `sim-world` (the next free `kind`): per object handle, the control state, per mass point contact and spin state, the queued force and torque, the biped's airborne and landing state |
| `World::save` | one section, fixed little-endian layout, versioned; `restore_into` installs it; a save without it starts Halo 1 objects at rest |
| `sim_hash` | covers the section, so a film or a lockstep trace catches a divergence |
| Determinism | values stored as f32; between a load and a store the executable's x87 chain runs at 53 bits, in the executable's order, through `sim-core`'s `det::guest87` (`crates/rewrites/sim-core/src/det/guest87.rs`) or f64 locals that mirror the register stack; no `mul_add`; square root and trigonometry through `sim-core`'s tables |
| Net | pose and velocity ride the existing object and unit codecs (`sim-net`); clients predict the Halo 1 state too, so a driver's own vehicle responds at once, and the per-object state is replicated (owner's decision) |

## Oracle

An ignored, disc-only test runs Halo 1's own routines on the recompiler's
interpreter (`ir::interp`) and compares the port tick by tick. Nothing from
it ships and no trajectory is committed. It follows the differential rigs
(`crates/rewrites/sim-bridge/src/lifted_diff.rs`,
`crates/rewrites/native-render/tests/model_rows_differential.rs`) and the
combiner oracle of [h1-shaders.md](native-render/h1-shaders.md).

```sh
cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle)'
```

`H1_ISO` comes from `disc/halo1.iso`; each case also prints to
`$H1_ORACLE_LOG` (default `$TMPDIR/h1x/oracle.log`), since a passing test's
output is hidden. Without a disc the tests pass with a notice. The cases are
`h1_oracle_turret_falls_onto_a_plane` (a Covenant gun turret `vehi`, type 6,
falling for 120 ticks; two runs are bit-identical) and
`h1_oracle_precision_changes_the_trajectory`.

| Piece | Where and how |
|---|---|
| Image | Halo 1's `default.xbe` from `H1_ISO` through `xiso`, analysed and lifted as reached (`lifted::code::Original`); `lifted::image::Image` is pinned to the Halo 2 image, so the rig loads its own (`tests/oracle/rig.rs`) |
| Memory | the image's RAM, one map's tag data (`a50`) at its `metadata_base` (`tests/oracle/tags.rs`), the first 64 KiB unmapped so a null pointer faults; the rig records every offset the routines touch in the object's block |
| Game state | a hand-built object table with one vehicle: table `0x2fc6ac` (data array, element block at `+0x34`, 12 bytes an element, the object at `+8`), tag index `0x39ce24` (**E**). The object's links (`+0xb4` to `+0xd0`) are -1; position, velocity, forward, up, angular velocity are `+0x0c`, `+0x18`, `+0x24`, `+0x30`, `+0x3c` (**E**) |
| Collision | answered from the analytic `World` (one plane); the port gets the same plane |
| Compare | pose, velocity and per mass point state (`0x130` bytes each) every tick, bit for bit |

Routines intercepted at entry (`Hook::Answer`, in `tests/oracle/mod.rs`):

| Routine | Stands for |
|---|---|
| `0x171f10` | features in a sphere: 1 when the plane is within the radius |
| `0x86720` | test the point against the gathered features: depth, the plane, no owner, no material |
| `0x1721b0` | ray with material: the first front-to-back crossing of the plane |
| `0x17a8b0` | BSP leaf at a point: -1, so `0x58020` takes its no-liquid answer |
| `0x8ddf0`, `0x8e970` | cluster bookkeeping at the end of `0x8eb90`: the object is listed nowhere |
| `0x8d320` | objects near a box (Havok's job): none |

`0x8eb90` writes the pose and is not intercepted; the oracle reads the pose
after each tick.

The tick's x87 control word is `0x027f` (53-bit precision, round to nearest,
exceptions masked) (**S**: the game thread is not observed). The image's only
`fldcw` sites are in the C runtime and none of the tick's routines writes the
word, so a run is under the word it enters with. A trajectory is
bit-identical between `0x027f` and `0x037f` over 120 ticks and differs from
tick 0 under `0x007f` (24-bit). The compare is therefore bit for bit, and
the port reproduces the 53-bit register chains rather than one f32 rounding
per operation.

| Level | Entry run on the interpreter | Checks |
|---|---|---|
| 1 | `0x83970`, `0x81b90`, `0x81160` | the mass point kernels, one call each |
| 2 | `0x84d40` | a body falling, resting, floating |
| 3 | `0x39450` | a driven vehicle of each type, scripted control |
| 4 | `0x48090`, `0x4b9d0`, `0x4b170` | a biped walking, jumping, falling |

## Parity cases

Each case is an oracle test on the analytic world and, where a level exists,
an `h2 parity` check on a converted level through the agent API
([parity.md](../extensions/h1-runtime/parity.md)). Reference numbers come
from the oracle run on the owner's disc, never from this page.

| Case | Object | Measured |
|---|---|---|
| Top speed, forward and reverse | each vehicle type | steady speed on a flat plane |
| Acceleration and braking | each vehicle type | ticks to top speed, stop distance |
| Turning circle | wheeled, tread (turn in place), hover | radius at full lock, yaw rate |
| Hover height | hover, flying at rest | rest height on a plane and over a step |
| Slope | wheeled, tread, biped | steepest slope climbed, slide angle |
| Water | each vehicle type, biped | float depth or sink, speed in water |
| Flip and land | wheeled, hover | settle pose and ticks after a drop upright, on a side, inverted |
| Flight | plane, fighter | climb rate, ceiling, cruise speed, bank |
| Jump arc, fall | biped | apex, air time, fall time, landing thresholds |
| Walk and crouch | biped | top speed, acceleration, strafe and backward speed |
| Thrown | biped, vehicle | path after a fixed impulse |
| Riding | biped in each seat | the rider stays on its seat marker through a turn and a jump |

## What is deleted

The slice that switches the converter removes the donor route. Each fault of
[rebuild.md](../tools/h1/notes/rebuild.md) goes with it: friction and hover
markers unrotated, hover points off node 0, phantom order, the guessed control
field, sinking tyres and spread point tuning all become Halo 1's own mass
points and type routine, kept as-is in `h1mv`.

| Deleted | Where |
|---|---|
| `DRIVE_COUNTERPARTS`, `drive_counterpart`, `DRIVE_EXEMPT`, `DRIVE_SPANS`, `copy_drive`, `copy_point_tuning`, `drive_from_halo_1`, the donor branches of `vehicle_with_tuning`, `VEHI_FRICTION`, `VEHI_HOVER`, `VEHI_GEARS`, `VEHI_CONTROL`, `PHANTOM_*`, `write_vehicle_phantom`, `member_wheel_shapes`, `marker_nodes` | `crates/tools/h1objects/src/rebuild.rs` |
| `GRAVITY_RATIO`, `SOURCE_GRAVITY`, `gravity_speed_factor`, the scaled `BIPED_LANDING` and jump words | `rebuild.rs`, `arsenal.rs` |
| `powered_points`, `wheel_nodes`, the root-node forcing | `crates/tools/h1objects/src/convert.rs` |
| The tests that pin the above | `crates/tools/h1objects/src/tests.rs`, `tests/vehicle_rebuild_disc.rs`, `tests/unit_rebuild_disc.rs` |
| The drive, friction point, hover point and control sections | [rebuild-vehicles.md](../tools/h1/objects/rebuild-vehicles.md), the vehicle tuning paragraph of [objects.md](../tools/h1/objects/objects.md) |

## Rules and limits

- The step never calls Halo 2's vehicle type physics, contact solver or
  biped movement for a Halo 1 object, and never falls back to them. A tag it
  cannot run (a positive `phys` radius, an unknown type word) is a named
  converter error for that key.
- The step runs at the 30 Hz sim tick; Halo 1's words are per tick and are
  not rescaled.
- Object contacts are Havok's: a Halo 1 vehicle hitting a Halo 1 vehicle does
  not reproduce Halo 1's own object collision response. Ramming damage is
  Halo 1's own, from the same physics code (inside `0x846e0`).
- No executable constant is typed into the repository beyond the named
  constants the port needs; reference trajectories stay on the owner's
  machine.

## Risks

| Risk | Guard |
|---|---|
| x87 precision: a chain between a load and a store is not one f32 rounding per operation, so an f32 port drifts from the oracle | bit-for-bit compare; each chain in f64 or `det::guest87` as the executable's register stack does |
| The velocity hand-off to Havok and the reconcile disagree by an integrator step (jitter at rest, drift on contact) | the no-contact case writes the Halo 1 pose exactly; a rest test over 600 ticks |
| The features query on a Halo 2 structure answers differently from Halo 1's (bipeds snag or slip) | the query is tested against `trace` on disc structures |
| The Halo 2 material mapping is a judgement (wrong grip on Halo 2 maps) | one data table; Halo 1 maps are exact |
| AI drives with throttle and facing tuned for Halo 2 vehicles | a parity case with an AI driver on a converted level |
| A role marked **S** is wrong | the oracle slice confirms each role before its port slice starts |
| A client seeding the store from pose settles visibly on first sight | replicate the state (decided); measure on a system link pair |

## Evidence

All **E** are read with `h2 disasm` and `h2 graph` on Halo 1's `default.xbe`
(`h2 extract-xbe disc/halo1.iso <out>`; `h2 analyze --functions`).

| Point | Address | Label |
|---|---|---|
| Object type definitions: object, unit, biped, vehicle | `0x1fc0d8`, `0x1fc180`, `0x1fc228`, `0x1fc2d0` | **E** |
| Vehicle update; type switch and table | `0x39450`; `0x399a3`, `0x39cf8` | **E** |
| Type control routines | `0x392e0`, `0x391c0`, `0x38e90`, `0x38ac0`, `0x37ff0`, `0x37f80` | **E** (table targets), names **S** |
| Fighter helpers | `0x37760`, `0x37ab0`, `0x36d20` | **E** (callees of `0x37f80`) |
| Vehicle common tail; function export | `0x37330`, `0x369f0`, `0x37520`, `0x35630`, `0x36870`; `0x35a70` | **E** (call order), roles **S** |
| Physics entry and its branch on `phys +0x00`; single-routine path | `0x84d40`; `0x824b0` | **E** |
| Staged path | `0x81900`, `0x83970`, `0x81b90`, `0x84c00`, `0x81160`, `0x846e0` | **E** (call order), roles **S** |
| Mass point ground probe | `0x82380` | **E** (calls `0x171f10` then `0x86720`) |
| Queued force and torque on the object | `+0x460` to `+0x474` | **E** (`0x84d40`) |
| Gravity cell and readers | `0x1fb648`; `0x35fb0`, `0x37760`, `0x38ac0`, `0x492f0`, `0x49600`, `0x4b580`, `0x80720`, `0x81160`, `0x824b0`, `0x83970` | **E** |
| Water depth of a point | `0x58020` | **E** (cluster, its plane, a flag of the fog tag) |
| Ray test; collision result layout (type `+0`, `t` `+0x14`, point `+0x18`, plane `+0x24`/`+0x30`, material `+0x34`, owner `+0x44`) | `0x1721b0` | **E** (38 callers), role **S** |
| Features in a sphere; feature tests | `0x171f10`; `0x86720`, `0x864c0`, `0x172940`, `0x172bf0` | **S** |
| BSP leaf at a point | `0x17a8b0` | **E** (ecx the BSP, edx the point) |
| Unit update; biped update | `0x44ad0`; `0x4c980` | **E** |
| Biped movement, physics, move and slide; jump | `0x48090`, `0x4b9d0`, `0x4bc90`, `0x49600`; `0x4b170` | **E** (call graph), roles **S** |
| Biped placement test (seat exit, teleport) | `0x4aa90` | **S** |
| Turret call: `0x84d40` takes `(handle, 0, mass point state array, 0, 0)`, each state `0x130` bytes, cleared by `0x83970` | `0x39b92` | **E** |
| Physics frame: handle, `phys` pointer (`vehi +0x8c`), mass point count at `phys +0x74` | `0x81900`, `0x83970` | **E** |
| Placement: `0x8eb90` writes the pose, then `0x8ddf0`, `0x8e970` list the object in clusters | `0x81b90` | **E** |
| Cells: object table, tag index, game globals, scenario | `0x2fc6ac`, `0x39ce24`, `0x39be4c`, `0x39be58` | **E** |

## Not verified

- That the game thread runs the tick at `0x027f`: the rig sets it and the
  image gives no other value.
- Which `phys` path each disc vehicle takes (the radius sign) and whether any
  has type 2.
- Every role marked **S**.
- Where a blast or a melee writes velocity to a biped, and whether through
  the queued force cells.
- How the Halo 2 biped path reads Havok contacts for its character shape, and
  so what the Halo 1 biped step takes from it.
- Whether a converted model keeps Halo 1's node order (the `nodes` part
  assumes it may not).
- Which motion type makes a Havok body dynamic with the structure filtered
  out ([havok-runtime.md](sim-havok/havok-runtime.md)).
- Whether ramming damage in `0x846e0` ports cleanly beside Halo 2's contact
  response.

## Related

- [sim-rewrite.md](sim-rewrite.md), [sim-world-design.md](sim-world/sim-world-design.md) (the schedule, stores, `World::save`)
- [object-update-bodies-units.md](sim-objects/object-update-bodies-units.md) (the Halo 2 updates this branches from)
- [collision-queries.md](sim-collision/collision-queries.md), [havok-world-design.md](../engine/havok-world-design.md)
- [rebuild-vehicles.md](../tools/h1/objects/rebuild-vehicles.md), [rebuild.md](../tools/h1/notes/rebuild.md), [asset-store.md](../tools/h1/asset-store.md)
- [h1-shaders.md](native-render/h1-shaders.md) (the same as-is route and oracle, for shaders)

## Slices

Each slice is one lane. A port slice starts only when the oracle level it
names passes on the owner's disc for the routine it ports. Accept is the
oracle level or test named, plus `cargo xtask test -p <crates>`.

| # | Slice | Ports and accept | Needs | State |
|---|---|---|---|---|
| 1 | Oracle rig | `tests/oracle/`, the turret drop twice bit-identical | - | built |
| 2 | Oracle cases and census | scripted control per type and biped entry; a census of every disc `vehi` (type, radius sign, point counts) and `bipd` flags; a dated note confirming each **S** role | 1 | open |
| 3 | Layouts and store entry | `h1-contract` readers; the `h1mv` entry beside the converted vehicle or biped (`to_store.rs`); round trip keeps every byte, a positive radius and an unknown type are named errors | - | open |
| 4 | System shell and state | `h1mv` lookup at creation, per-object state, `Store`, `World` trait, two branches calling an empty step; save round trip byte-equal, Halo 2 objects unchanged | - | open |
| 5 | Collision adapter | `queries/{features,liquid}.rs`, the game `World`, the Halo 2 material table; agrees with `trace` on sampled disc points | 4 | open |
| 6 | Mass point forces | `0x81900`, `0x83970`, `0x82380`; oracle level 1 on three disc vehicles | 1, 3, 4 | open |
| 7 | Integrate, move and collide | `0x81b90`, `0x84c00`, `0x81160`, `0x846e0` (structure side), queued force cells; oracle level 2 | 5, 6 | open |
| 8 | Vehicle shell, turret, Havok hand-off | head and tail of `0x39450`, type 6, velocity hand-off, reconcile; oracle level 3 turret, and a headless `h2 serve` with a Halo 1 turret and a Halo 2 crate resting on it for 600 ticks (`h2 agent object`) | 7 | open |
| 9 | Wheeled | `0x391c0`; top speed, acceleration, braking, turning circle, slope, flip and land | 8 | open |
| 10 | Tread | `0x392e0`; top speed, turn in place, slope, braking | 8 | open |
| 11 | Hover | `0x37ff0`; hover height on plane, step and water, top speed, strafe, turning circle, flip and land | 8 | open |
| 12 | Flying | `0x38ac0`, `0x37f80`, `0x37760`, `0x37ab0`, ceiling, `0x38e90` if type 2 exists; climb rate, ceiling, cruise, bank, landing | 8 | open |
| 13 | Biped movement and jump | `0x478d0`, `0x48090`, `0x4b170`; oracle level 4, move stubbed to a free plane | 2, 3, 4 | open |
| 14 | Biped move and slide | `0x4b9d0`, `0x4bc90`, `0x49600`; jump arc, step, slope, wall slide, slope limit | 13, 5 | open |
| 15 | Biped fall, thrown, riding, ground fit | `0x4b580`, seat branch, `0x4a9f0`, `0x4b000`, `0x4b3a0`, `0x4b410`, Havok character contact intake; a biped in each seat of a wheeled vehicle through a turn | 14 | open |
| 16 | Converter switch and gravity | `rebuild.rs`, `convert.rs`, `arsenal.rs`, `sim-h1/src/gravity.rs`; headless boot of a converted level with each vehicle type logs no fault | 8, 14 | open |
| 17 | Animation outputs | suspension, wheel spin, function values, aim; `model.render` of a wheeled vehicle at rest and compressed | 9 to 12, 15 | open |
| 18 | Parity checks | the "Parity cases" rows as `h2 parity` checks (`crates/apps/cmd-dev/src/parity/`, `crates/tools/h1objects/src/parity.rs`, `scripts/h1-parity.sh`) | 16 | open |
| 19 | Deletions and docs | everything in "What is deleted"; `git grep -n 'DRIVE_COUNTERPARTS\|GRAVITY_RATIO' -- crates` empty | 16, 18 | open |

## What's left

The system is unbuilt, so Halo 1 vehicles and bipeds run the Halo 2 update
with the converter's donor drive. The live faults below come from the
Blood Gulch play test and sit on that route.

| Item | State | Where |
|---|---|---|
| Slices 2 to 19 | open | "Slices" |
| Scorpion and Ghost draw partly depending on view angle | being fixed | the vehicle render path |
| Ghost seat has no entry marker, so entry is the vehicle origin with Halo 2's 60 degree and 1.25 m limits (Halo 1 boards from the side) | open | the converted `vehi` seats, `crates/tools/h1objects/src/rebuild.rs`; Halo 2 entry test in `sim-objects` |
| Weapons lie detached in the world while their unit is seated | open | `sim-objects` unit and seat update |
| Island solve falls back to the lifted entry when "the LIFO block does not fit" | open | `Fallback::Overflow` in `crates/rewrites/sim-havok/src/island_solve.rs` |
| Halo 2 material to Halo 1 surface type table | open | slice 5, `h1-contract` |
| Every **S** role and the x87 control word of the running game | unverified | "Not verified" |
