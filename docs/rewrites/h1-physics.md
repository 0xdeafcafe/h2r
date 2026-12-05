# Halo 1 physics

Status: Design, with the oracle rig (slice 1) built. The system is not; the slices at the end are the build order.
Code: `crates/rewrites/sim-h1/` (the system), `crates/formats/h1-contract/src/physics/` (the tag layouts), `crates/tools/h1objects/src/h1_movement.rs` (the store entry). Tests: `crates/rewrites/sim-h1/tests/`.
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
the Halo 1 step. The `game.sandbox` setting and `model_for_map`
(`crates/extensions/game-core/src/health.rs`) are not read.

## Data kept from Halo 1

The converter copies these as they are, in Halo 1's units (per tick, world
units) and Halo 1's byte layout. `h1-contract` holds one typed reader per
part, shared by the converter, the system and Studio.

| Part of `h1mv` | Halo 1 source | Fields the step reads |
|---|---|---|
| `phys` | the vehicle's `phys` tag, whole | radius word (its sign picks the solver), moment scale, mass, centre of mass, density, gravity scale, ground friction, depth, damping and the two normal words, water friction, depth and density, air friction, the three moments, the inertia matrices, every powered mass point (flags, antigravity words), every mass point (node, powered index, flags, relative mass, mass, relative density, density, position, forward, up, friction type, the two friction words, radius) |
| `vehicle` | the type words of `vehi` (`+0x2f0` to the end of the block) | flags, type, speeds, accelerations, turn and slide limits, wheel circumference, turn rate, blur, the flipping words, the sound and effect references are left to the converted tag |
| `biped` | the type words of `bipd` | moving turning speed, flags, the stationary turning threshold, jump velocity, the landing and falling words, the slope angles, air and ground movement words, the standing and crouching heights, the collision radius, the autoaim width |
| `unit` | the movement words of the unit block | acceleration words, aiming and looking limits and rates, the seat list's order (to pair a rider with its seat) |
| `materials` | Halo 1's `matg` material rows | the ground friction, normal, depth and damping scales per material type |
| `nodes` | the model's node names in Halo 1's order | pairs a mass point's node with the converted model's node |

The converted `vehi` or `bipd` names its `h1mv` entry in a spare word pair,
a four-character mark and a tag reference, the route `H1PC` and `H1PP` take
(`crates/formats/tags/src/effects/h1_attachment.rs`). The entry is keyed
`halo1\<path>.h1mv`. A conversion never reads its level or sandbox, so one
entry serves every map.

Still converted, not kept: the model and animation (`antr` to `jmad`), the
seats, weapons and camera, the Havok shapes built from Halo 1's collision
model, effects and sounds. The gravity constant is in the executable
(`0x001fb648`, **E**), so it is a named constant of `sim-h1`, not tag data.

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
retail entry. `sim_objects::object_walks::pre_physics` dispatches by type;
the vehicle and biped updates each test the definition's `h1mv` mark first
and call `sim_h1::vehicle::step` or `sim_h1::biped::step`. The reconcile
runs in `post_physics`. Both walks add the `H1` store to their declared
write sets.

### Vehicle step

Order is Halo 1's vehicle update (`0x00039450`, **E**), the update slot of
the vehicle type definition at `0x001fc2d0`.

| # | Stage | Halo 1 routine | Reads | Writes |
|---|---|---|---|---|
| 1 | Driver input to steering and throttle state | head of `0x39450` | unit control of the driver seat | per-vehicle control state |
| 2 | Type control: builds the powered mass point inputs | by type, table below | control state, `vehicle` words | powered point thrusts, extra force and torque |
| 3 | Physics entry | `0x84d40` | `phys`, node matrices | below |
| 3a | Body frame from the object | `0x81900` | pose | frame |
| 3b | Forces per mass point: gravity, ground spring and friction, water, air, antigravity | `0x83970`, ground probe `0x82380`, water depth `0x58020` | mass points, materials, collision | force, torque, per-point contact state |
| 3c | Add the queued external force and torque (object `+0x460` to `+0x474`), then clear them | `0x84d40` | damage and script impulses | force, torque |
| 3d | Integrate velocities through the inertia matrices | `0x81b90` | force, torque | linear and angular velocity |
| 3e | Move and collide with the structure | `0x84c00`, `0x81160`, `0x846e0` | velocities, collision | pose, velocities |
| 4 | Common tail: suspension and wheel state, engine and blur values, flipped and stuck timers | `0x37330`, `0x369f0`, `0x37520`, `0x35630` | contact state | function values, timers |
| 5 | Flight ceiling for the two flying types | tail of `0x39450` | world bounds | vertical velocity |

Type control, selected by the `vehicle` type word through the jump table at
`0x39cf8` (**E**). The names are the tag definition's order (**S**: a disc
census of type word against vehicle confirms it).

| Type | Kind | Routine | Slice |
|---|---|---|---|
| 0 | tread (tank) | `0x392e0` | tread |
| 1 | wheeled (jeep) | `0x391c0` | wheeled |
| 2 | boat | `0x38e90` | flying slice, only if the census finds one |
| 3 | plane | `0x38ac0` | flying |
| 4 | hover (scout) | `0x37ff0` | hover |
| 5 | flying (fighter) | `0x37f80`, with `0x37760` and `0x37ab0` | flying |
| 6 | turret | none: `0x84d40` with no powered points | foundation |

The physics entry branches on the sign of `phys +0x00` (**E**, `0x84d40`):
positive runs one large routine (`0x824b0`), otherwise the staged path
3a to 3e. The port covers the staged path. The other is ported only if the
census finds a positive radius on a vehicle; until then the converter
refuses such a tag by name.

### Biped step

Order is Halo 1's biped update (`0x0004c980`, **E**), the update slot of
the biped type definition at `0x001fc228`. Roles marked **S** are read from
call shape and constants, and are confirmed by the oracle slice.

| # | Stage | Halo 1 routine | Notes |
|---|---|---|---|
| 1 | Airborne and landing timers, hard and soft landing | `0x4b580` (**S**) | reads gravity |
| 2 | Seat and parent handling: a seated biped takes its seat's pose and skips 4 to 6 | `0x428f0`, `0x425d0` (**S**) | vehicle riding |
| 3 | Facing and aim from control | `0x478d0` (**S**) | feeds animation aim |
| 4 | Movement: throttle, crouch and slope to a wanted velocity; air control | `0x48090` (**S**) | acceleration words of `unit` |
| 5 | Physics: picks ground, air or limp handling | `0x4b9d0`, `0x4bc90` | calls the ray test |
| 6 | Move and slide on collision features | `0x49600` | reads gravity; calls `0x171f10`, `0x864c0` |
| 7 | Ground fit and the feet-on-surface state | `0x4a9f0`, `0x4dec0`, `0x4d6c0` (**S**) | |
| 8 | Jump | `0x4b170` (**E**: the only reader of the super jump cheat byte) | sets the launch velocity from `biped` jump velocity |
| 9 | Crouch, landing and stun animation requests | `0x4b000`, `0x4b3a0`, `0x4b410` (**S**) | handed to the converted graph |

Being thrown is not a separate path: an impulse (a blast, a vehicle
contact from Havok) changes the object's velocity, and stages 5 and 6
carry it as airborne movement. Flying bipeds (the `biped` flag) use the
branch of stage 5 that Halo 1 uses; the biped slices port it with the rest.

## Collision queries

Halo 1's routines test the structure and the objects together. Here the
structure side goes to `sim-collision` and the object side is left to
Havok, so every query below is asked with objects excluded.

| Halo 1 query | Halo 1 routine | Used by | Ours |
|---|---|---|---|
| Ray, with material | `0x1721b0` | biped ground and step checks, vehicle stuck checks | `sim_collision::queries::abi::query::trace` with structure-only flags; `QueryResult.material` |
| Collision features in a sphere | `0x171f10`, with `0x88110` and `0x868f0` | biped slide (stage 6), the mass point ground probe | new `sim_collision::queries::features::in_sphere` (structure surfaces, edges and vertices near a sphere) |
| Test a sphere or segment against gathered features | `0x86720`, `0x864c0` (**S** on which is which) | the ground probe, vehicle and biped moves | new, in `sim_h1::world`, pure arithmetic over the gathered features |
| Depth of a point below the cluster's water plane | `0x58020` | mass point buoyancy, hover over water | new public `sim_collision::queries::liquid::depth`, from the private `liquid()` of `query/clusters.rs` |
| World bounds for the flight ceiling | scenario cell read in `0x39450` | flying types | the structure's world bounds |

`sim_h1::world::World` is the trait these sit behind. The game implements
it over `sim-collision`; the oracle and the unit tests implement it over
an analytic world (plane, slope, wall, step, water plane). The port and the
reference then see the same answers.

Surface material: Halo 1 scales ground friction by the surface's material
type through the `materials` rows. A Halo 1 structure keeps its material
type per collision surface. A Halo 2 structure maps its material to a
Halo 1 type through one table in `h1-contract` (**Design**; open, see
"Not verified").

## Havok interplay

| Concern | Owner |
|---|---|
| Vehicle against structure (ground, walls, ceilings) | the Halo 1 step, stage 3 |
| Biped against structure | the Halo 1 step, stages 5 and 6 |
| Vehicle against vehicle, crate, scenery, biped | Havok contacts on the converted `phmo` body |
| Biped against vehicle, crate, biped | Havok, the character shape Halo 2 bipeds use |
| Gravity on the body | the Halo 1 step; the body's gravity factor is 0 |

A Halo 1 vehicle's Havok body is dynamic and its collision filter excludes
the structure. Before `havok_step` the step has its own pose target for the
tick; it writes the body's linear and angular velocity so that the solver's
integration lands on that target (`OBJECT_SET_VELOCITY`, object-update.md).
After the step, `sim_h1::reconcile` reads the contact list
(`sim_havok::halo::object_contacts`):

| The body this tick | Pose and velocity taken |
|---|---|
| had no object contact | the Halo 1 target, written exactly (`OBJECT_SET_TRANSFORM`) |
| had an object contact | Havok's, and the Halo 1 structure collide runs on it next tick |

The body's mass and inertia are Halo 1's (`phys` mass and inertia matrix),
so a contact pushes it as Halo 1's mass would. The body holds the hull and
the tyres or treads: nothing of it touches the ground, so tyres do not sink
and a player cannot walk through a tread. Friction points, hover points and
phantom spheres are not written to the converted `vehi`.

## Control input

| Input | Read from | Written by |
|---|---|---|
| Throttle (forward, left, up) | `UnitPart.throttle` (`crates/rewrites/sim-objects/src/unit_part.rs`) | player: `sim_players::apply::unit_control`; AI: `sim-ai/src/x/unit.rs` |
| Facing and aim | `UnitPart.desired_facing`, `desired_aim` | the same |
| Jump, crouch, action bits | `UnitPart.control_flags`, `crouch` | the same |
| A vehicle's driver | the driver seat's unit, as `sim_objects::vehicle_steer` finds it | seat entry |

The step reads the unit control record and nothing above it. It has no
knowledge of pads, players or AI. Halo 2 inputs with no Halo 1 meaning
(boost, the hand brake) are ignored by a Halo 1 vehicle.

## Outputs to animation and effects

| Output | Halo 1 source | Consumer |
|---|---|---|
| Suspension compression per mass point | stage 3b contact state | the converted graph's suspension overlays, one per friction point in Halo 1's order |
| Wheel and tread spin | stage 4 (`0x37330`) | the wheel nodes |
| Steering, hover and engine values, slide, blur | the vehicle's function export (`0x35a70`) | object functions that drive effects, sounds and node overlays |
| Aim and look angles, airborne and landing state | biped stages 3, 1 and 9 | the converted `jmad` aim overlays and state requests |

Animation stays converted. The step publishes these values; it does not
sample or blend.

## Gravity

Halo 1 gravity is weaker than Halo 2's. The vehicle and biped steps apply
Halo 1's constant themselves. Other `halo1\` objects (projectiles, items,
dropped weapons) take it as a per-object gravity factor that `sim-h1` sets
at creation, in place of the converter's `GRAVITY_RATIO` patches.

## Saves and networking

| Concern | Design |
|---|---|
| State | a `Store` of `sim-world` (`pub trait Store`, the next free `kind`): per object handle, the control state, per mass point contact and spin state, the queued force and torque, the biped's airborne and landing state |
| `World::save` | the store encodes as one section, fixed little-endian layout, versioned; `restore_into` installs it; a save from before the store has no section and Halo 1 objects start at rest |
| `sim_hash` | covers the section, so a film or a lockstep trace catches a divergence |
| Determinism | values stored as f32; between a load and a store the executable's x87 chain runs at 53 bits (the tick's control word, see "Oracle"), in the executable's order, through `sim-core`'s `det::guest87` or f64 locals that mirror the register stack; no `mul_add`; square root and trigonometry through `sim-core`'s tables |
| Net | pose and velocity ride the existing object and unit codecs (`sim-net`); the store is not replicated; a client that first sees a Halo 1 object seeds the store from pose and velocity |

## Oracle

An ignored, disc-only test runs Halo 1's own routines on the recompiler's
interpreter (`ir::interp`) and compares the port tick by tick. Nothing from
it ships and no trajectory is committed. It follows the differential rigs
(`crates/rewrites/sim-bridge/src/lifted_diff.rs`,
`crates/rewrites/native-render/tests/model_rows_differential.rs`) and the
combiner oracle of [h1-shaders.md](native-render/h1-shaders.md).

The rig is `crates/rewrites/sim-h1/tests/oracle/` (`rig.rs` the image,
memory and machine; `tags.rs` the map; `world.rs` the analytic plane;
`mod.rs` the object table and the answers) and the cases are in
`tests/h1_oracle.rs`. `cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle)'`
runs them with `H1_ISO` set from `disc/halo1.iso`; each prints to
`$H1_ORACLE_LOG` (`$TMPDIR/h1x/oracle.log`) as well, since a passing test's
output is hidden.

| Piece | How |
|---|---|
| Image | Halo 1's `default.xbe` from `H1_ISO` through `xiso`, analysed and lifted as reached (`lifted::code::Original`); `lifted::image::Image` is pinned to the Halo 2 image, so the rig loads its own |
| Memory | the image's RAM, the map's tag data at its load base (`0x803a6000`, `H1Map::metadata_base`) and the first 64 KiB unmapped: a null pointer faults. The rig records every offset the routines read and write in the object's block |
| Tags | one map's tag data (`a50`, the Covenant gun turret `vehi` and its `phys`) placed at its base, so the routines read the real tags through their own pointers |
| Game state | a hand-built object table with one vehicle and the cells the routines read: object table `0x2fc6ac` (a data array, its element block at `+0x34`, 12 bytes an element, the object at `+8`), tag index `0x39ce24` (**E**). The object's links to other objects, clusters and a parent (`+0xb4` to `+0xd0`) are -1; its position, velocity, forward, up and angular velocity are `+0x0c`, `+0x18`, `+0x24`, `+0x30`, `+0x3c` (**E**) |
| Collision | answered from the analytic `World` (one plane), the port is given the same plane; the routines intercepted are in the table below |
| Compare | pose, velocity and per mass point state (`0x130` bytes each) every tick, bit for bit |
| Without a disc | the test passes with a notice |

Intercepted at entry (`Hook::Answer`: `eax`, the bytes `ret` pops, `st(0)`):

| Routine | Answer | World query it stands for |
|---|---|---|
| `0x171f10` (flags, point, radius, 0, radius, ignored object, feature buffer; pops `0x1c`) | 1 when the plane is within the radius of the point | features in a sphere |
| `0x86720` (feature buffer, point, result; pops `0x0c`) | depth `radius - height` at `+0`, the plane at `+0x10`, no owner (`-1` at `+0x20`), no material (`0xffff` at `+0x2a`) | test the point against the gathered features |
| `0x1721b0` (flags, origin, displacement, ignored object, result; pops `0x14`) | the first front-to-back crossing of the plane; the result holds type 2, `t` at `+0x14`, the point at `+0x18`, the plane at `+0x24` and `+0x30`, no material (`0xffff` at `+0x34`), no owner (`-1` at `+0x44`) | ray with material |
| `0x17a8b0` (`ecx` the BSP, `edx` a point) | -1: no leaf, so no cluster and `0x58020` runs its own no-liquid answer | structure BSP leaf at a point |
| `0x8ddf0`, `0x8e970` | nothing: the object is not listed in any cluster | the cluster bookkeeping at the end of `0x8eb90`, which writes the pose |
| `0x8d320` | no object | objects near a box (Havok's, not the step's) |

The object placement `0x8eb90` is not intercepted: it is what writes the
pose, so the oracle reads the pose from the object after each tick.

The x87 control word of the tick is `0x027f` (53-bit precision, round to
nearest, all exceptions masked). **S**: the game thread is not observed.
The image's only `fldcw` sites are in the C runtime (the float wrappers at
`0x222b2`, `0x2235e`, `0x223ed` skip the reload when the word already equals
`0x27f`; the error paths at `0x220ba` and `0x22121` load `0x133f` and put the
caller's word back), and the rig watches every change of the word: no routine
of the tick writes it, so a run is under the word it enters with. A trajectory
is bit-identical between two runs and between `0x027f` and `0x037f` (64-bit)
over 120 ticks; under `0x007f` (24-bit) it differs from tick 0. The compare is
therefore bit-for-bit, and the port reproduces the 53-bit register chains
(see "Saves and networking", Determinism), not one f32 rounding per operation.

| Level | Entry run on the interpreter | Checks |
|---|---|---|
| 1 | `0x83970`, `0x81b90`, `0x81160` | the mass point kernels, one call each |
| 2 | `0x84d40` | a body falling, resting, floating |
| 3 | `0x39450` | a driven vehicle of each type, scripted control |
| 4 | `0x48090`, `0x4b9d0`, `0x4b170` | a biped walking, jumping, falling |

## Parity cases

Each case is an oracle test on the analytic world and, where a level
exists, an `h2 parity` check on a converted level through the agent API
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
| Flight | plane, fighter | climb rate, ceiling, cruise speed, bank in a turn |
| Jump arc | biped | apex height, air time, distance at a run |
| Fall | biped | fall time from a height, the soft and hard landing thresholds |
| Walk and crouch | biped | top speed, acceleration, strafe and backward speed |
| Thrown | biped, vehicle | path after a fixed impulse |
| Riding | biped in each seat | the rider stays on its seat marker through a turn and a jump |

## What is deleted

| Deleted | Where |
|---|---|
| `DRIVE_COUNTERPARTS`, `drive_counterpart`, `DRIVE_EXEMPT`, `DRIVE_SPANS`, `copy_drive`, `copy_point_tuning`, `drive_from_halo_1`, the donor branches of `vehicle_with_tuning` | `crates/tools/h1objects/src/rebuild.rs` |
| `GRAVITY_RATIO`, `SOURCE_GRAVITY`, `gravity_speed_factor`, the scaled `BIPED_LANDING` and jump words | `rebuild.rs`, `crates/tools/h1objects/src/arsenal.rs` |
| `VEHI_FRICTION`, `VEHI_HOVER`, `VEHI_GEARS`, `VEHI_CONTROL`, `PHANTOM_*`, `write_vehicle_phantom`, `member_wheel_shapes`, `marker_nodes` | `rebuild.rs` |
| `powered_points`, `wheel_nodes`, the root-node forcing | `crates/tools/h1objects/src/convert.rs` |
| The tests that pin the above (the counterpart drive tests, `jump_reaches_halo1s_apex_under_halo2_gravity`, `landing_thresholds_keep_halo1s_fall_heights`, `projectile_gravity_keeps_halo1s_arc`, `every_powered_point_rides_the_root_node`, `control_follows_vehicle_type`, the gravity factor check of `bipeds_rebuilt_from_the_source_unit`) | `crates/tools/h1objects/src/tests.rs`, `tests/vehicle_rebuild_disc.rs`, `tests/unit_rebuild_disc.rs` |
| The drive, friction point, hover point and control sections | [rebuild-vehicles.md](../tools/h1/objects/rebuild-vehicles.md), the vehicle tuning paragraph of [objects.md](../tools/h1/objects/objects.md) |

What each known fault becomes:

| Fault today ([rebuild.md](../tools/h1/notes/rebuild.md)) | After |
|---|---|
| Friction and hover markers are not rotated along the axle | no markers: a mass point carries Halo 1's own forward and up |
| A hover point off node 0 gives no lift | mass points ride their Halo 1 node |
| Friction point order must match phantom sphere order | no phantoms; one list, Halo 1's |
| The control field is guessed from the type | the type word selects Halo 1's own control routine |
| Tyres in the body sink, tyres out of it are not solid | the body holds them, and never touches the ground |
| Point tuning is the donor's, spread by fraction | Halo 1's mass points, one to one |
| Unit and vehicle tuning has no Halo 2 home | kept as-is in `h1mv` |

## Rules and limits

- The step never calls Halo 2's vehicle type physics, contact solver or
  biped movement for a Halo 1 object, and never falls back to them. A
  Halo 1 tag the step cannot run (a positive `phys` radius, an unknown
  type word) is a named converter error for that key.
- The step runs at the 30 Hz sim tick. Halo 1's words are per tick and are
  not rescaled.
- No constant from the executable is typed into this repository beyond
  the named constants the port needs to run; reference trajectories stay
  on the owner's machine.
- Object contacts are Havok's. A Halo 1 vehicle hitting a Halo 1 vehicle
  does not reproduce Halo 1's own object collision response.

## Risks

| Risk | Effect | Guard |
|---|---|---|
| x87 precision: the executable is x87 throughout (`h2 fpstats`); the tick runs at 53 bits (`0x027f`, **S**), so a chain of operations between a load and a store is not one f32 rounding per operation | a port that rounds to f32 after every operation drifts from the oracle | the compare is bit-for-bit; the port keeps each chain in f64 or `det::guest87` exactly as the executable's register stack does (see "Oracle") |
| The velocity hand-off to Havok and the reconcile disagree by an integrator step | jitter at rest, drift on contact | the no-contact case writes the Halo 1 pose exactly; a rest test over 600 ticks |
| The features query on a Halo 2 structure answers differently from Halo 1's | bipeds snag or slip on Halo 2 maps | the query is tested against `trace` on disc structures |
| Material mapping for Halo 2 surfaces is a judgement | wrong grip on Halo 2 maps | one table, reviewed by the owner; Halo 1 maps are exact |
| AI drives through throttle and facing tuned for Halo 2 vehicles | AI over-steers Halo 1 vehicles | a parity case with an AI driver on a converted level |
| Stage roles marked **S** are wrong | a slice ports the wrong routine | the oracle slice confirms each role before its port slice starts |
| A client seeding the store from pose | a visible settle on first sight | measure on a system link pair before deciding to replicate |

## Evidence

All **E** are read with `h2 disasm` and `h2 graph` on Halo 1's `default.xbe`
(`h2 extract-xbe disc/halo1.iso <out>`; `h2 analyze --functions`).

| Point | Address | Label |
|---|---|---|
| Object type definitions: object, unit, biped, vehicle | `0x1fc0d8`, `0x1fc180`, `0x1fc228`, `0x1fc2d0` | **E** |
| Vehicle update | `0x39450` | **E** (update slot of the vehicle definition) |
| Vehicle type switch and its table | `0x399a3`, `0x39cf8` | **E** |
| Type control routines | `0x392e0`, `0x391c0`, `0x38e90`, `0x38ac0`, `0x37ff0`, `0x37f80` | **E** (table targets), names **S** |
| Fighter helpers | `0x37760`, `0x37ab0`, `0x36d20` | **E** (callees of `0x37f80`) |
| Vehicle common tail | `0x37330`, `0x369f0`, `0x37520`, `0x35630`, `0x36870` | **E** (call order), roles **S** |
| Vehicle function export | `0x35a70` | **S** (slot of the definition) |
| Physics entry and its branch on `phys +0x00` | `0x84d40` | **E** |
| Staged path | `0x81900`, `0x83970`, `0x81b90`, `0x84c00`, `0x81160`, `0x846e0` | **E** (call order), roles **S** |
| Single-routine path | `0x824b0` | **E** |
| Mass point ground probe | `0x82380` | **E** (calls `0x171f10` then `0x86720`) |
| Queued force and torque on the object | `+0x460` to `+0x474` | **E** (`0x84d40`) |
| Gravity cell and its readers | `0x1fb648`; `0x35fb0`, `0x37760`, `0x38ac0`, `0x492f0`, `0x49600`, `0x4b580`, `0x80720`, `0x81160`, `0x824b0`, `0x83970` | **E** |
| Water depth of a point | `0x58020` | **E** (cluster, its plane, a flag of the fog tag) |
| Ray test | `0x1721b0` | **E** (38 callers), role **S** |
| Features in a sphere | `0x171f10` | **S** |
| Feature tests | `0x86720`, `0x864c0`, `0x172940`, `0x172bf0` | **S** |
| Unit update | `0x44ad0` | **E** (update slot of the unit definition) |
| Biped update and its call order | `0x4c980` | **E** |
| Biped movement, physics, move and slide | `0x48090`, `0x4b9d0`, `0x4bc90`, `0x49600` | **E** (call graph), roles **S** |
| Biped jump | `0x4b170` | **E** |
| Biped placement test (seat exit, teleport) | `0x4aa90` | **S** |
| Turret call: `0x84d40` is `(handle, 0, mass point state array, 0, 0)`, each state `0x130` bytes, cleared by `0x83970` | `0x39b92` | **E** |
| Physics frame `0x81900` writes: handle, `phys` pointer (`vehi +0x8c`), mass point count at `phys +0x74` | `0x81900`, `0x83970` | **E** |
| Object fields read by the staged path: tag, flags, position, velocity, forward, up, angular velocity, parent `+0xcc`, links `+0xb4` to `+0xd0`, queued force `+0x460` to `+0x474` | `0x84d40`, `0x81b90` | **E** (the rig's read set) |
| Placement: `0x8eb90` writes the pose, then `0x8ddf0` and `0x8e970` list the object in clusters | `0x81b90` | **E** |
| Collision result layout: type word `+0`, `t` `+0x14`, point `+0x18`, plane `+0x24` and `+0x30`, material word `+0x34`, owner `+0x44` | `0x1721b0` | **E** |
| BSP leaf at a point | `0x17a8b0` | **E** (ecx the BSP, edx the point, eax the node) |
| Cells: object table, tag index, game globals, scenario | `0x2fc6ac`, `0x39ce24`, `0x39be4c`, `0x39be58` | **E** |

## Not verified

- That the game thread runs the tick at `0x027f`: the rig sets it, the image
  gives no other value (see "Oracle"), and the running game has not been read.
- Which `phys` path each disc vehicle takes (the sign of the radius word)
  and whether any disc vehicle has type 2.
- Every role marked **S** above.
- Where a blast or a melee writes velocity to a biped, and whether it
  goes through the queued force cells.
- How the Halo 2 biped path reads Havok contacts for its character shape,
  and so exactly what the Halo 1 biped step takes from it.
- Whether a converted model keeps Halo 1's node order (the `nodes` part
  assumes it may not).
- Whether a Halo 2 surface material maps cleanly to a Halo 1 material type.
- Which motion type makes a Havok body dynamic with the structure filtered
  out ([havok-runtime.md](sim-havok/havok-runtime.md)).
- Ramming damage: whether Halo 1's own collision damage in `0x846e0` is
  ported or Halo 2's contact response supplies it.

## Owner's decisions

| Topic | Decision |
|---|---|
| Surface friction on Halo 2 maps | a data table in the sandbox content maps each Halo 2 material to the nearest Halo 1 surface type; tunable without code |
| Ramming damage | Halo 1's own, from the same physics code (inside `0x846e0`) |
| Online play | clients predict Halo 1 physics state too, so a driver's own vehicle responds at once; the per-object state is replicated, not only seeded from pose |

## Related

- [sim-rewrite.md](sim-rewrite.md), [sim-world-design.md](sim-world/sim-world-design.md) (the schedule, stores, `World::save`)
- [object-update-bodies-units.md](sim-objects/object-update-bodies-units.md) (the Halo 2 vehicle and biped updates this branches from)
- [collision-queries.md](sim-collision/collision-queries.md), [havok-world-design.md](../engine/havok-world-design.md)
- [rebuild-vehicles.md](../tools/h1/objects/rebuild-vehicles.md), [rebuild.md](../tools/h1/notes/rebuild.md), [asset-store.md](../tools/h1/asset-store.md)
- [h1-shaders.md](native-render/h1-shaders.md) (the same as-is route and oracle, for shaders)

## Slices

Each slice is one lane. A port slice starts only when the oracle level it
names passes on the owner's disc for the routine it ports.

| # | Slice | Needs | Parallel with |
|---|---|---|---|
| 1 | Oracle rig | - | 3, 4 |
| 2 | Oracle cases and census | 1 | 3, 4, 5 |
| 3 | Layouts and store entry | - | 1, 4 |
| 4 | System shell and state | - | 1, 3 |
| 5 | Collision adapter | 4 | 2, 6 |
| 6 | Mass point forces | 1, 3, 4 | 5 |
| 7 | Integrate, move and collide | 6, 5 | - |
| 8 | Vehicle shell, turret, Havok hand-off | 7 | - |
| 9 | Wheeled | 8 | 10, 11, 12 |
| 10 | Tread | 8 | 9, 11, 12 |
| 11 | Hover | 8 | 9, 10, 12 |
| 12 | Flying | 8 | 9, 10, 11 |
| 13 | Biped movement and jump | 2, 3, 4 | 9 to 12 |
| 14 | Biped move and slide | 13, 5 | 9 to 12 |
| 15 | Biped fall, thrown, riding, ground fit | 14 | - |
| 16 | Converter switch and gravity | 8, 14 | - |
| 17 | Animation outputs | 9 to 12, 15 | 16 |
| 18 | Parity checks | 16 | 17 |
| 19 | Deletions and docs | 16, 18 | - |

### 1. Oracle rig

Built.

- **Files:** `crates/rewrites/sim-h1/tests/oracle/{mod,rig,world,tags}.rs`,
  `crates/rewrites/sim-h1/tests/h1_oracle.rs`, `crates/rewrites/sim-h1/Cargo.toml`
  (and a `[profile.dev.package.sim-h1]` entry in the root `Cargo.toml`, so
  the interpreter steps over the rig's memory optimised).
- **Does:** loads Halo 1's XBE from `H1_ISO`, places a map's tag data at
  its base, builds the object table and cells, intercepts the collision
  routines and answers them from the analytic `World`, runs the physics
  entry for N ticks and returns pose, velocity and per-point state per tick.
  Records every change of the x87 control word the tick makes (none) and
  runs under `0x027f`.
- **Accept:** `cargo xtask test -p sim-h1 --disc -E 'test(h1_oracle)'` on the
  owner's disc runs `0x84d40` on the Covenant gun turret (type word 6)
  falling onto a plane for 120 ticks and logs the trajectory; two runs are
  bit-identical. A second case runs the same drop under `0x037f` and
  `0x007f`. Without the disc each passes with a notice.

### 2. Oracle cases and census

- **Files:** `tests/oracle/{vehicle,biped,script}.rs`, `tests/h1_census.rs`,
  `docs/rewrites/notes/` (one dated note: the census and the confirmed roles).
- **Does:** scripted control for `0x39450` per type and for the biped
  entries; the census of every disc `vehi` (type word, `phys` radius sign,
  mass point and powered point counts) and `bipd` (flags); confirms or
  corrects each **S** role on this page.
- **Accept:** a trajectory for every row of "Parity cases" that names a
  vehicle type or a biped; the note lists each role with its evidence; this
  page's **S** labels are updated.

### 3. Layouts and store entry

- **Files:** `crates/formats/h1-contract/src/physics/{mod,phys,vehicle,biped,unit,materials,tests}.rs`,
  `crates/tools/h1objects/src/h1_movement.rs` (`to_store`),
  `crates/formats/tags/src/schema/` (the `h1mv` group and the mark in
  `vehi` and `bipd`), `docs/tools/h1/asset-store.md`.
- **Does:** typed readers over Halo 1's bytes; the `h1mv` entry written
  beside the converted vehicle or biped, which still takes its donor drive.
- **Accept:** `cargo xtask test -p h1-contract -p h1objects h1_movement` on
  invented tags: a round trip keeps every byte, a positive radius and an
  unknown type are named errors. The ignored disc test reads every `vehi`,
  `bipd` and `phys` of the disc with no refusal beyond the named ones.

### 4. System shell and state

- **Files:** `crates/rewrites/sim-h1/src/{lib,state,store,origin,world}.rs`,
  `crates/rewrites/sim-world/src/lib.rs` (the store kind),
  `crates/rewrites/sim-objects/src/{vehicle.rs,biped/update.rs}` (the two
  branches), `crates/rewrites/engine/src/sim_tick.rs` (write sets).
- **Does:** the `h1mv` lookup at object creation, the per-object state, the
  `Store` (encode, decode, install, hash), the `World` trait, the two
  branches calling an empty step that holds the object still.
- **Accept:** `cargo xtask test -p sim-h1 -p sim-world -p sim-objects`: a
  save and restore round trip keeps the state byte-equal, `sim_hash`
  changes with it, a Halo 2 object takes the Halo 2 path (the existing
  update tests pass unchanged).

### 5. Collision adapter

- **Files:** `crates/rewrites/sim-collision/src/queries/{features.rs,liquid.rs}`,
  `crates/rewrites/sim-h1/src/world_game.rs`, [collision-queries.md](sim-collision/collision-queries.md).
- **Does:** features in a sphere and water depth over the structure; the
  game's `World` over them and `trace`, objects excluded; the Halo 2
  material table.
- **Accept:** `cargo xtask test -p sim-collision features liquid` on an
  invented structure (floor, wall, edge, water cluster); an ignored disc
  test agrees with `trace` on sampled points of a Halo 1 and a Halo 2
  structure.

### 6. Mass point forces

- **Files:** `crates/rewrites/sim-h1/src/mass_points/{mod,frame,forces,ground,water}.rs`,
  `tests/mass_points.rs`.
- **Does:** ports `0x81900`, `0x83970`, `0x82380` and the water depth use.
- **Accept:** oracle level 1 for `0x83970` on three disc vehicles over the
  plane, slope and water worlds; unit tests on invented `phys` data.

### 7. Integrate, move and collide

- **Files:** `crates/rewrites/sim-h1/src/mass_points/{integrate,collide}.rs`,
  `src/physics.rs` (the entry, `0x84d40`).
- **Does:** ports `0x81b90`, `0x84c00`, `0x81160`, `0x846e0` (structure
  side only) and the queued force cells.
- **Accept:** oracle level 2: fall, rest for 600 ticks, float, a drop
  inverted, against a wall.

### 8. Vehicle shell, turret, Havok hand-off

- **Files:** `crates/rewrites/sim-h1/src/vehicle/{mod,control,tail,functions}.rs`,
  `src/reconcile.rs`, `crates/rewrites/sim-objects/src/object_walks.rs`.
- **Does:** ports the head and tail of `0x39450` and the common tail
  routines; type 6; the velocity hand-off, the body's filter and gravity
  factor, the reconcile.
- **Accept:** oracle level 3 for a turret-type vehicle; a headless
  `h2 serve` of a test map with a Halo 1 turret and a Halo 2 crate dropped
  on it: `h2 agent object` shows the turret at rest and the crate resting
  on it over 600 ticks.

### 9 to 11. Wheeled, tread, hover

One lane each, in `crates/rewrites/sim-h1/src/vehicle/` with a test file
of the same name. Accept is oracle level 3 for the cases listed.

| # | File | Ports | Cases |
|---|---|---|---|
| 9 | `wheeled.rs` | `0x391c0` | top speed, acceleration, braking, turning circle, slope, flip and land |
| 10 | `tread.rs` | `0x392e0` | top speed, turn in place, slope, braking |
| 11 | `hover.rs` | `0x37ff0` | hover height on a plane, over a step and over water, top speed, strafe, turning circle, flip and land |

### 12. Flying

- **Files:** `src/vehicle/{plane,fighter}.rs`, `tests/flying.rs`.
- **Does:** ports `0x38ac0`, `0x37f80`, `0x37760`, `0x37ab0`, the flight
  ceiling, and `0x38e90` if the census found a type 2 vehicle.
- **Accept:** oracle level 3: climb rate, ceiling, cruise speed, bank,
  landing at rest.

### 13. Biped movement and jump

- **Files:** `crates/rewrites/sim-h1/src/biped/{mod,control,movement,jump}.rs`,
  `tests/biped_movement.rs`.
- **Does:** ports `0x478d0`, `0x48090`, `0x4b170`.
- **Accept:** oracle level 4 with the move stubbed to a free plane: top
  speed, acceleration, strafe, crouch speed, launch velocity.

### 14. Biped move and slide

- **Files:** `src/biped/{physics,slide}.rs`, `tests/biped_slide.rs`.
- **Does:** ports `0x4b9d0`, `0x4bc90`, `0x49600`.
- **Accept:** oracle level 4: jump arc, walking up a step and a slope,
  sliding along a wall, the slope limit.

### 15. Biped fall, thrown, riding, ground fit

- **Files:** `src/biped/{airborne,seated,ground_fit,requests}.rs`.
- **Does:** ports `0x4b580`, the seat branch, `0x4a9f0` and its callees,
  `0x4b000`, `0x4b3a0`, `0x4b410`; the Havok character contact intake.
- **Accept:** oracle level 4: fall time, landing thresholds, path after an
  impulse; a headless run with a biped in each seat of a wheeled vehicle
  through a turn (`h2 agent object`: the rider stays on its marker).

### 16. Converter switch and gravity

- **Files:** `crates/tools/h1objects/src/{rebuild.rs,convert.rs,arsenal.rs}`,
  `crates/rewrites/sim-h1/src/gravity.rs`.
- **Does:** the converted `vehi` and `bipd` carry the mark and no donor
  drive, friction or hover points, or phantoms; the `phmo` body holds
  tyres and treads; the per-object gravity factor for `halo1\` objects.
- **Accept:** `cargo xtask test -p h1objects`; a headless boot of a
  converted level with each vehicle type and a walking biped logs no
  fault; a projectile's arc matches its test without `GRAVITY_RATIO`.

### 17. Animation outputs

- **Files:** `crates/rewrites/sim-h1/src/outputs.rs`,
  `crates/rewrites/sim-objects/src/vehicle_pose.rs`, the `sim-anim` overlay
  input it feeds.
- **Does:** suspension per point, wheel and tread spin, the vehicle
  function values, biped aim and state requests.
- **Accept:** a test on invented state for each output; a `model.render`
  of a wheeled vehicle at rest and compressed in Studio; a headless run
  where `h2 agent object` shows wheel spin following speed.

### 18. Parity checks

- **Files:** `crates/apps/cmd-dev/src/parity/{vehicle.rs,movement.rs}`,
  `crates/tools/h1objects/src/parity.rs`, `scripts/h1-parity.sh`,
  [parity.md](../extensions/h1-runtime/parity.md).
- **Does:** the "Parity cases" rows as `h2 parity` checks on a converted
  level and on a Halo 2 map with Halo 1 vehicles, references from the
  oracle run.
- **Accept:** `scripts/h1-parity.sh` passes every vehicle and movement row
  on the owner's disc.

### 19. Deletions and docs

- **Files:** everything in "What is deleted"; `docs/tools/h1/objects/{rebuild-vehicles.md,objects.md}`,
  [object-update-bodies-units.md](sim-objects/object-update-bodies-units.md)
  (the Halo 1 drive hook line).
- **Does:** removes the donor drive, the gravity ratio, the point and
  phantom writers and their tests; the docs state the as-is route.
- **Accept:** `git grep -n 'DRIVE_COUNTERPARTS\|GRAVITY_RATIO' -- crates`
  is empty; `cargo xtask test -p h1objects`; `python3 scripts/docs-check.py`
  on the touched pages.
