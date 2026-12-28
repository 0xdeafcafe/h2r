# Halo 1 physics

Status: Design, with slices 1 to 16 and 19 built and slice 17 built but its `model.render` check: the oracle rig and its cases, the disc census, the `h1-contract` readers, the `h1mv` entry beside every converted unit Halo 1's step can run, the `h1-sim` shell (lookup, state, store, `World` trait, the registered `MovementStep`), the collision adapter's structure walk, features and game `World`, the vehicle physics (`h1_sim::physics`: the staged path's frame, mass point forces, integrate and sweep, the single routine of a positive `phys` radius, the physics entry) with its oracle level 1 and level 2 cases, the vehicle step's shell (`h1_sim::vehicle`: the head and tail of `0x39450`, the turret, the hand-off to the host's body) its wheeled control (`h1_sim::vehicle::wheeled`, `0x391c0`), its tread control (`h1_sim::vehicle::tread`, `0x392e0`), its hover control (`h1_sim::vehicle::hover`, `0x37ff0`) and its flying controls (`h1_sim::vehicle::plane`, `0x38ac0`; `h1_sim::vehicle::flying`, `0x37f80`), with the `H1` store registered and reached through the seam, the vehicle step's tail, thrusters, pose words, function export and outputs table (slice 17), the biped step whole (`h1_sim::biped`: orientation, facing with the flying head, jump, the physics `0x4b9d0` and the move `0x49600` with its collide, the writeback and its landing, bump and fall, the after stages and the seat branch) with its oracle level 4 cases, the biped host intake (`h1_sim::host`), and Halo 1's unit grenade release (`h1_sim::grenade`). The live vehicle host lends the active structure (`VehicleHost::step_structure`, `sim_bridge::step_structure`), so a marked turret, warthog, scorpion, ghost, banshee, pelican, dropship, fighterbomber or lifepod runs Halo 1's step and the boat type, which no disc vehicle has, logs its named gap and runs Halo 2's update. A biped with an `h1mv` entry runs Halo 1's step through the biped host's registered route (`h1_sim::seam`), and a Halo 1 thrower's grenade leaves as Halo 1's release places it (Halo 2's release `e7900` asks `h1_sim::grenade::Halo1Launch`). The converter writes no drive: every converted `vehi` and `bipd` carries its `h1mv` entry, and Halo 1 gravity reaches the other `halo1\` objects through `sim_objects::gravity` (`h1_sim::gravity`). The slices at the end are the build order.
Code: `crates/games/h1-sim/` (the system: `lookup.rs`, `state.rs`, `store.rs`, `world.rs`, `features.rs`, `structure.rs`, `physics/` (frame, forces, ground probe, the mass point record, integrate and sweep, the single routine `single.rs`, the physics entry), `vehicle/` (the vehicle step `0x39450`, its ramps, the wheeled control `wheeled.rs`, the tread control `tread.rs`, the hover control `hover.rs`, the flying controls `plane.rs`, `flying.rs` and `flight.rs`, the tail `tail.rs`, the thrusters `thrusters.rs`, the function export `export.rs`), `outputs.rs` (the outputs table), `biped/` (the biped step: `orient.rs` `0x478d0`, `facing.rs` `0x48090`, `jump.rs` `0x4b170`, `drive.rs` the head of `0x4b9d0`, `walk.rs` `0x49600`, `collide.rs` `0x172bf0` and `0x170c10`, `land.rs` the writeback's callees, `after.rs` the after stages, `seated.rs` the seat branch, `vector.rs`, the test stages `plane.rs`), `grenade.rs` (the unit grenade release `0x40320`), `host.rs` (the `Frame` from the host's `Motion`), `reconcile.rs` (the hand-off to the host's body), `seam.rs` (the `MovementStep` and the `H1` store registered); `tests/oracle/` and its cases), `crates/engine/sim-collision/src/queries/{features,liquid}.rs`, `crates/games/h1-contract/src/physics/h2_materials.rs`, `crates/engine/sim-objects/src/steps.rs` (`StepHost`, `Motion`, `StructureView`, `register_map_strings`) and the tops of `vehicle::update` (`registered`, the vehicle's `StepHost`) and `biped::update::update` (the registered route), `crates/engine/sim-bridge/src/sim_vehicle.rs` (`step_tags`, `step_structure`, `step_velocity`), `crates/engine/sim-bridge/src/step_structure.rs` (the structure view), `crates/games/h1-contract/src/physics/` (the parts and the `h1mv` entry), `crates/games/h1-objects/src/convert.rs` (`Converter::movement_entry`, `Converter::unit`) and `to_store.rs` (the store entry), `crates/engine/sim-objects/src/gravity.rs` (the gravity seam) and `crates/games/h1-sim/src/gravity.rs`. Tests: `crates/games/h1-sim/tests/`, `crates/games/h1-sim/src/tests.rs`, `crates/games/h1-sim/src/gravity.rs`, `crates/engine/sim-objects/src/gravity.rs`, `crates/engine/sim-bridge/src/step_structure_tests.rs`, `crates/games/h1-contract/src/physics/tests.rs`, `crates/games/h1-contract/tests/physics_disc.rs`, `crates/games/h1-objects/tests/to_store_disc.rs`; the live check `scripts/agent-drive h1-turret-crate-check`.
Switch: the sandbox's `movement` field (`halo1`, `halo2`, `halo3`), which a game type script may override through a rules capability. Under `halo1` every biped and vehicle with Halo 1 movement data runs this physics.

```text
 halo1.iso                         tag store                              sim tick, 30 Hz
 ─────────                         ─────────                              ───────────────
 vehi / bipd / unit words ─┐
 phys (mass points)        ├ as-is ─► halo1\<path>.h1mv ───────────────► h1-sim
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
object-to-object contacts for these objects.

The match picks one movement model, and an object running Halo 1's model
reads only Halo 1's numbers ([asset-store.md](asset-store.md),
"The sandbox table"). Halo 3's bipeds use the same setting and dispatch
([h3-bipeds.md](../h3/bipeds.md)).

## Which objects

The match has one movement model. At game start the sandbox's `movement`
field sets it (`halo1.sandbox.yaml` names `halo1`, Halo 2's `halo2`, Halo
3's `halo3`); a game type script may replace it through a rules capability
before the first tick. Movement, shields and damage taken follow it. At
object creation each biped and vehicle looks for that model's data:

| Model | Data an object needs | Has it | Lacks it |
|---|---|---|---|
| `halo1` | an `h1mv` entry named by `vehi` or `bipd`, including the shared player record | the Halo 1 vehicle or biped step | a missing required record is a build fault. The host dispatch gap is described below |
| `halo2` | a vehicle: a Halo 2 drive; a biped: none | a vehicle: Halo 2's step, its update (`sim_objects::vehicle::Halo2Step`, run in place); a biped: Halo 2's update (`sim_objects::biped`); a converted Halo 1 vehicle runs the Halo 1 step (below) | a vehicle: a named gap, then Halo 2's update |
| `halo3` | the `bipd·h3` extension ([h3-bipeds.md](../h3/bipeds.md)), else the match's table in the Halo 3 globals (a biped only); a vehicle in Halo 3's format | `h3_sim::biped::step`, on the object's numbers or the match's; a vehicle: Halo 2's step (its update) with Halo 3's behaviours ([vehicles.md](../h3/vehicles.md)); a converted Halo 1 vehicle runs the Halo 1 step (below) | a biped as `halo1`; a vehicle: Halo 3's step moves bipeds only, so Halo 2's step drives it, as under `halo2` |

With the Halo 1 import present the build prepares records on every
reachable level unit, including campaign, multiplayer and Studio units.
This happens before the game type can override movement. The build has
the tag graph, marker transforms and donor store available. The runtime
only needs a datum lookup. Rebuild cached levels to use these bindings.

| Body under `halo1` | Record | Host requirement |
|---|---|---|
| Converted biped | Its own `h1mv` | The format claim selects the step |
| Foreign player including Chief, Arbiter, Elite and Brute | The Halo 1 campaign or multiplayer cyborg entry shared by the definition | Feed `lookup::player_record` into `movement::Data::globals` for players. The host match table reader alone only finds Halo 3 tables |
| Driven vehicle, including scripted placement | Its own or the build's `h1mv` | Give the selected model priority over native and scripted selection, also in the contact filter |
| Turret | No drive | Keep its ordinary update |

The host integration is open. Without the required-record dispatch,
foreign players can report a gap and native or scripted vehicles can
select their source game. The required path must stop on an unreadable
record or refused step. Seat attachment and the dead body's ragdoll
still own placement. Discard the walking state on attachment and death
so ejection and respawn take the new velocity and pose. The port carries
the previous crouch request, including blocked headroom, in the save.
No separate ladder control is established by these checks.

A vehicle's game is `MovementSteps::vehicle_model`'s. A sole registered
step that pins its format's vehicles (`MovementStep::pins_vehicles`)
keeps those whose definition has no complete Halo 2 body under every
gameplay model. Halo 1's step pins Halo 1's format. Under `halo2` and
`halo3` the level build refits a Halo 2 drive into a converted Halo 1
vehicle ([cross-game-data.md](../../dev/cross-game-data.md#vehicledrive)):
the donor's drive on its own points, the wheel phantom's spheres, the
lift box and the donor's powered seats. That is the body Halo 2's update
needs (`sim_objects::vehicle_body::Halo2Body::complete`;
[object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md),
"The vehicle body a definition needs"), so the gameplay's game runs it:
Halo 2's update, with Havok's structure contacts (`Halo1Vehicles` asks
the same rule). A converted vehicle with no refit (under `halo1`, or a
level built without the step) and a turret (no drive) stay pinned to the
Halo 1 step. `world.object`'s `drive.body` shows which a vehicle has.
A vehicle a package takes from a converted level has the same two ends: no
refit, unless its take names a Halo 2 vehicle
([tag-workspace.md](../../tools/workspace/tag-workspace.md#physics-of-a-taken-vehicle)).
Any other vehicle's game is
`movement::vehicle_game`'s: the match's model, or its definition's game
when Gameplay is set to Native (`movement::own_game`) or scripted motion
is active. That game's registered step claims the vehicle by the data its
definition carries, never by its format (`MovementSteps::vehicle_claim`,
`MovementStep::claims_vehicle`): Halo 1's step
(`h1_sim::seam::Halo1Movement`) claims a vehicle whose definition names a
readable `h1mv` entry, the mark a converter or the level build's
`vehicle.drive` maker writes. So under `halo1` a Halo 2 Warthog with a
made record runs the Halo 1 step.

Halo 2's update needs the definition's Halo 2 drive. A tread, wheeled or
hover vehicle (types 0, 1, 4) on it with no friction and no hover points
whose definition another game's step claims (it carries that game's
record and no Halo 2 drive) is a named `halo2` gap
(`sim_objects::vehicle::update`).

During recorded control or scripted hover, `sim_objects::vehicle::scripted_motion`
selects the vehicle definition's game. Playback sets unit flag 22 at
`0x1fb48d` and clears it at `0x1fb696`. The hover hold uses vehicle state
bit 2 and can continue after playback. Clearing both returns to the ordinary
vehicle selection on the next update.

A vehicle reads crouch and jump from bits 0 and 1 of the unit control
word at `+0x148`. The recording player writes that word through
`0xc6de0`. Crouch lowers a plane's lift during the recorded approach.
The biped crouch state at `+0x134` bit 23 stays clear on the vehicle.

A Halo 1 biped moves at the globals' run and sneak speeds (player physics, `bipd` flag bit 1) when its tag has the bit or a player drives it (`h1_sim::biped::drive`). Halo 1 lets a player drive only the cyborg, which has the bit, so retail is unchanged; the Halo 1 sandbox's multiplayer Elite is the campaign Elite biped, which has not, and a player in it runs at the cyborg's speeds ([multiplayer-sandbox.md](multiplayer/multiplayer-sandbox.md), "The Elite").

A Halo 1 weapon, item, projectile or scenery object runs Halo 2's update
with Halo 1 gravity under `halo1` (see "Gravity").

The dispatch is one place in `sim-objects` (`movement::route`, with
`MovementModel`, `Data` and `Route`): the biped update asks it with the
match's model, the vehicle update with the vehicle's game, and both with the
data the definition has.

The first dispatch seals the sandbox’s movement model. A biped takes its
own data first, then the selected model’s match table when available
(`movement::Data::globals`). Halo 1 reads the object’s movement entry through
`h1_sim::seam`. Halo 3 supplies `h3_biped_movement` in its globals.

When the selected step lacks both sources, a unit with an actor and no
player uses the sole registered biped step claiming its definition’s format.
Sierra 117 can therefore keep the Arbiter’s Halo 3 movement alongside a Halo 1
player. Damage still follows the match model.

A missing match step or unresolved biped reports a gap once per definition
and runs Halo 2’s update. Players and unattended bipeds never switch to an
actor’s movement step. Vehicles keep their own numbers under every model.

A converted tag's identity is the
source-format marker in its `H2TG` header (`vehi·h1`,
[source-formats.md](../../formats/tags/source-formats.md)); the `h1mv` tag
reference stays as the data it names.

## Data kept from Halo 1

The converter copies these as they are, in Halo 1's units (per tick, world
units) and byte layout. `h1-contract` holds one typed reader per part,
shared by the converter, the system and Studio.

| Part of `h1mv` | Halo 1 source |
|---|---|
| `phys` | the vehicle's `phys` tag, whole (none for a vehicle that names none) |
| `vehicle`, `biped`, `unit` | the type and movement words of `vehi` (`+0x2f0..+0x3b0`), `bipd` (`+0x2f0..+0x4f4` and the contact points) and the unit block (`+0x17c..+0x2f0`) |
| `materials` | the vehicle terrain words of Halo 1's 32 `matg` material rows |
| `tail` | what the vehicle step's tail reads beyond the movement words: the `vehi` effect, sound and graph flags (`+0x3bc`, `+0x3cc`, `+0x3dc`, `+0x3ec`, `+0x44`), the graph's suspension animations and the globals' falling damage element (riders, crash, terminal velocity) |
| `nodes` | the model's node names in Halo 1's order |
| `player` | the head of `matg`'s player information element (`+0x170`), the words a player's biped and grenade read, then a word of which rows it holds, the first `matg` difficulty element's speed variance row (`+0x11c`, element `+0x80`, one `f32` per difficulty) and the first falling damage element's terminal and harmful landing speeds (`+0x188`, element `+0x8c..+0x98`, read by `0x4b820`), each zero when its block is empty |

A part keeps every byte of its span but the map's own words: a block's address (its count stays) and a reference's name and id (its group stays). The converted `vehi` or `bipd` names its `h1mv` entry in the spare word pair at `obje +0xa4` (an always-empty block on the Halo 2 disc): the four characters `H1MV` and the entry's datum, the route `H1PC` and `H1PP` take (`crates/formats/tags/src/effects/h1_attachment.rs`). A unit the step cannot run is not converted: `Converter::unit` fails it with the step's error (`h1_convert::Error::NoRebuild`), so no unit runs without its entry.

The entry is keyed `halo1\<path>.h1mv`; a conversion never reads its level or sandbox, so one entry serves every map. Converted, not kept: the model and animation, seats, weapons, camera, the Havok shapes, effects and sounds. The gravity constant is in the executable (`0x001fb648`, **E**), so it is a named constant of `h1-sim`, not tag data.

The fields each part carries: [Data kept from Halo 1](notes/2026-12-05-h1-physics-reference.md#data-kept-from-halo-1). Type words, radius signs, point counts and biped flags of every disc tag: [census](notes/2026-12-06-h1-physics-census.md).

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
(`crates/engine/engine/src/sim_tick.rs`): every row there carries a
retail entry. The vehicle and biped updates in `sim-objects` ask the
registered `MovementStep` of the model (`h1_sim::seam::Halo1Movement`),
which calls `h1_sim::vehicle::step` or, through `h1_sim::host`, `h1_sim::biped::step`.
The reconcile runs at the head of the object's next step ("Havok
interplay"). Both walks add the `H1` store to their declared write sets.

A vehicle's tick through the seam (`h1_sim::seam`, `StepHost` in
`crates/engine/sim-objects/src/steps.rs`):

| Step | `StepHost` call | `h1-sim` |
|---|---|---|
| store | `store(h1_sim::store::KIND)` | `H1Store`, registered by `h1_sim::register` (`steps::register_store`); the live `definition` selects its marked entry through `with_tags` once per map epoch. A new object or a handle reused for another entry after a rewind starts at rest. A matching restored object keeps its state |
| body | `body`, `control` | the host's origin, axes and velocities; the driver's unit control, and each seat's power for Halo 1's power words (object `+0x2e8`, `+0x2ec`): Halo 2's ramped seat power (unit part `+0x130`) for a seat the definition has a powered seat for, else 1 while the seat is held and 0 while it is empty (`sim_objects::vehicle::seat_power`), so an empty hover vehicle or flier has no lift, thrust or torque and rests on its points as Halo 1's does |
| reconcile | | `h1_sim::reconcile::reconcile` |
| step | `with_structure` | `h1_sim::vehicle::step` over `h1_sim::structure::Structure` built on the host's `StructureView`; the materials' Halo 1 types are mapped once per view generation (`h1_sim::seam::material_types`) |
| hand-off | `set_body` | `h1_sim::reconcile::hand_off`; the vehicle host writes the pose to the object and the velocities through `b77d0` (`VehicleHost::step_velocity`) |
| markers | `markers` | the `hover thrusters` and `jet thrusters` markers (`h1_sim::seam::THRUSTERS`, `JET_THRUSTERS`), asked only when the definition has a thrusters effect |
| events | `event` | each `StepEvent` the tick emitted, in order ("Outputs to animation and effects") |
| outputs | | the function export and the suspension, travel and blur, published by handle (`h1_sim::outputs`) |
| gaps | `note_gap` | a refusal or an unported type control, logged once |

A refusal at any step is a named gap (`h1_sim::seam::NO_STORE`,
`NO_TAGS`, `NO_ENTRY`, `NO_BODY`, `NO_STRUCTURE`, a type control's slice)
and Halo 2's update carries the object that tick. When the step runs,
Halo 2's update does not.

The live vehicle host's structure view (`sim_bridge::step_structure`,
`StructureView` in `steps.rs`) is the active structure's tables, read once
per structure and borrowed by the step each tick:

| Part | Read from |
|---|---|
| BSP | `[sbsp + 0x18]`, the structure's collision BSP, decoded by `Bsp::decode` |
| leaf clusters | `sbsp + 0x2c`, `+0x30`: 8-byte leaves, the cluster an `i16` at `+0` |
| material names | each collision material's global material (`sbsp + 0x10` rows of 20 bytes, `i16` at `+8`), named by the globals' material row's string ID (`matg + 0x150` rows of `0xb4`, `+0`) through the loaded map's strings, which the composition root registers (`steps::register_map_strings`, `boot` with `game::native_map`); a host without them names none and each material's type is a named gap |
| world bounds | `sbsp + 0x34`: x, y and z (min, max) |
| vehicle floor and ceiling | `sbsp + 0x1c`, `+0x20`, where the converter writes Halo 1's `sbsp + 0x10`, `+0x14` (`h1_convert::structure::Structure::vehicle_limits`) |
| breakable mask | `[0x4ed280] + 32 * [0x4686c4] + 1`, read every call |

The tables are kept under the collision and map epochs, the structure,
its BSP's address and header; a key whose BSP does not decode is kept as
a refusal. The view's `generation` moves with them. The BSP is decoded
apart from `sim_collision::WORLD`, whose decodes are keyed to the runtime
bus's memory revision.

### Vehicle step

Order is Halo 1's vehicle update (`0x00039450`, **E**): driver input, type control for the powered mass points, the physics entry (`0x84d40`: body frame, forces per mass point, queued force and torque, integrate through the inertia matrices and sweep every mass point against the structure (`0x81b90`), then object against object (`0x84c00`)), the common tail (the material effects of sliding points, the suspension, the crash, the air and ground counters), the at-rest coast, the rider damage, the flight ceiling and the animation. The type word picks the control routine (0 tread, 1 wheeled, 2 boat, 3 plane, 4 hover, 5 flying, 6 turret; names **S**).

`h1_sim::vehicle::step` runs the update's head (the control bits, the turn angle, righting a flipped vehicle, speed, slide and turn through the ramps `0x80e10` and `0x80e80`, the wake) and its tail (the rest timer, the floor and ceiling of types 3 and 5, the blur bit). The type control is a function of `vehicle::control`: the turret, the wheeled, tread, hover, plane and flying controls are ported, the boat type answers its gap before anything changes, and a slice adds its routine there. The common tail is `h1_sim::vehicle::tail`: the material effects (`0x37330`), the suspension (`0x369f0`, the bytes `+0x44c`), the crash when the suspension answers 0 (`0x37520`), the air and ground counters (`0x35630`, `+0x428`, `+0x42b`) and, at rest, the coast (`0x36870`) and the suspension again.

Each of Halo 1's service calls in the tail is a `StepEvent` the step returns and the seam hands the host in order: a sound, the collision damage, a material effect, the rider damage (vehi flag bit 6 and a fall past the globals' terminal velocity), the pose words and the animation (when the definition names a graph; "Outputs to animation and effects") and a blur change. The function export (`0x35a70`, `h1_sim::vehicle::export`) runs after each tick the step ran, from the seam ("Outputs to animation and effects").

The wheeled control (`0x391c0`, `h1_sim::vehicle::wheeled`, the warthog) moves the wheels' travel (`+0x438`) on by the speed within the wheel circumference, then runs the physics entry with two powered inputs: each one's ground friction scale is the speed, and its orientation the turn about up, the second point the other way (the warthog steers both axles). Top speed, acceleration and braking are the head's ramps of the speed toward the throttle (`vehi +0x2f8..+0x304`), the turning circle its ramp of the turn (`+0x308`, `+0x30c`, `+0x314`); the ground friction of the two points carries them, and slope, flip and land are the physics entry's and the head's righting. Routine table: [Vehicle step](notes/2026-12-05-h1-physics-reference.md#vehicle-step).

The tread control (`0x392e0`, `h1_sim::vehicle::tread`, the scorpion) splits the speed between the treads: the left runs at the speed less the turn, the right at the turn plus the speed. Each tread's travel (`+0x43c`, `+0x440`) moves on by its speed within the wheel circumference, then the physics entry runs with two powered inputs, each one's ground friction scale its tread's speed and its orientation the identity. Top speed and braking are the head's ramp of the speed toward the throttle, as for the wheeled control; the turn ramps by the same speed words at twice the rate toward the facing angle's share of a right angle (at most 1) times the top speed, and toward 0 while the speed is exactly 0 (`0x3987d`). Turning in place is a small speed under a large turn, the treads running opposite ways; slope is the physics entry's.

The hover control (`0x37ff0`, `h1_sim::vehicle::hover`, the ghost) drives the local velocity toward the throttle times the top speed, yaws toward the head's turn angle, pitches and rolls by the throttle while it is not fully held up, lifts its nose braking, and keeps the hover word (object `+0x444`: the share of its powered mass points whose antigravity ray hit) that scales each of those; its thrusters (`0x36d20`, `h1_sim::vehicle::thrusters`) cast a ray from each `hover thrusters` marker (at most 15) in a direction drawn about the marker's forward (`0xb5350`, from the 1026 unit vectors of `0xb8840`), and each hit plays the definition's effect there, scaled by the hit's nearness and the power.

The plane control (`0x38ac0`, `h1_sim::vehicle::plane`: the pelican, the Covenant dropship, the fighterbomber) does nothing while `+0x424` bit 1 is set (`plane::HELD`, **S**: no writer in `0x39450`) but answer default inputs and skip the physics. The seam sets the bit from Halo 2's hover hold each tick (`steps::Control::hover`, vehicle `+0x348` bit 2, which `vehicle_hover` and the end of a `recording_play_and_hover` set through `0xf0fd0`), so a Pelican stops where its recording ends. Otherwise it eases the lift word (`+0x444`) toward a quarter crouched, one braking, three quarters else, by at most 0.05 a tick, and keeps the thrust word (`+0x448`: the squared share of the top speed times the power); its force pushes along forward by the speed it lacks and lifts by the speed's share and the lift word against gravity, and its torque turns the frame toward the driver's facing, banked by pi/2 times the facing's lateral share (`0xb68b0`, `0xb6210`, `0xb5b40`, `0xb6620`, `0xb42c0`). Its thrusters (`0x37080`, `thrusters::run_plane`) play the definition's effect on the `jet thrusters` markers.

The flying control (`0x37f80`, `h1_sim::vehicle::flying`) branches on the `phys` radius. A positive one (the lifepods, banshee_oldplayback) runs the single fighter `0x37760`: the plane's thrust, lift and turn without the words, on both powered inputs, or the physics entry with no input when the `phys` has not exactly two powered points (the lifepod falls). A radius of 0 or less (the banshee) runs the staged fighter `0x37ab0`: the velocity chases the speed along forward (`0x35fb0`, the acceleration toward and the deceleration against), the facing is pitched up by `vehi +0x364` unless an AI flies it (`Control::ai`: `0x3a580` reads the driver's, else the vehicle's, actor `+0x1a4`), banked by the lateral share times the left turn limit, and the torque turns the frame toward it by the turn rate; the turn word (`+0x448`) rises toward the spin's share and falls back.

Both branches call the hover thrusters (`thrusters::run`, `0x36d20`); the plane control calls its own (`thrusters::run_plane`, `0x37080`), on the `jet thrusters` markers. Type 2 (boat, `0x38e90`) has no disc vehicle and keeps the gap `vehicle::BOAT`. Routines and constants: `crates/games/h1-sim/src/vehicle/flight.rs`.

A positive `phys` radius (every type 3 vehicle, the lifepods, banshee_oldplayback) runs Halo 1's single routine `0x824b0` in place of the staged path: the frame at the centre of mass, the mass point forces with the `phys` ground words and no terrain rows, one scalar inertia about the torque's axis, a move placed unswept, the queued force cells untouched. The port covers both paths (`h1_sim::physics::single`). Stage and type tables with routine addresses: [Vehicle step](notes/2026-12-05-h1-physics-reference.md#vehicle-step).

### Biped step

Order is Halo 1's biped update (`0x0004c980`, **E**): a seated biped takes the parent branch and nothing else; otherwise the orientation (`0x478d0`), the head (desired facing, turn mode, throttle dead zone, counters), the facing (`0x48090`), the physics with the throttle to a velocity and the move and slide (`0x4b9d0`, `0x4bc90`, `0x49600`), the ground fit or landing stage, the requests, and the unit animation update (`0x41b40`) whose answer launches the jump (`0x4b170`). The update answers 1 on both exits.

`h1_sim::biped::step` runs this order on the biped's words: the host's (`Frame`: pose, unit control, animation bytes) and its own (`BipedState`, saved in the store). The ported stages and the host's own systems are a `Stages` the caller hands in: live, `h1_sim::biped::Walk` (every ported stage) in front of `h1_sim::host::Live` (the host's systems); the unit tests' `Gaps` answers each stage with a named gap (`SEATED`, `PHYSICS`, `AFTER`, `ANIMATION`), and a step that meets one changes nothing and answers `Unported`.

For a grounded AI with an explicit facing request, `step_host::motion`
passes control bit 3 as `Motion::precise_facing`. The Halo 1 host sets
control bit 5 and uses the biped's moving turn rate even at zero throttle.
A stationary turn would otherwise wait for animation yaw that the host
does not supply.

This lets a command that checks body alignment complete
when the actor faces its target. The player's turn and ordinary idle
requests keep their own controls.

The physics stage is `h1_sim::biped::Walk`, a `Stages` that runs the head of `0x4b9d0` (`drive::block`: the pill `0x487e0`, the slope words, the speed variance, the move request, the root motion, the flying and player speeds, the crouch) and the target part of `0x49600` (`walk::target`: the set target, the air change held to the air acceleration, the walk projected on the ground plane with the slope falloff and cutoff and the climber's frame, the acceleration limit, the push into the ground, gravity) and the rest of `0x49600` (`walk::step`): the collide part (`collide::collide`, `0x172bf0`, which gathers with `0x171f10` and slides in `0x170c10`), the edge walk over the ground surface's ring, the ground pick, the riding part (`walk::riding`: the record owner underfoot and the machine that lets the biped ride, read through `World::object`, which the structure world answers with none), the out part with a player's head probe. Then `0x4b9d0`'s writeback (`drive::writeback`, `0x4c4b0` to `0x4c96d`): the riding unit's 60-tick timer, position, velocity, ground surface and plane, the flags, then `biped::land`: the landing `0x47520` (the action word and its length from the `bipd`'s landing times and speeds), the stand `0x4b330` (the landing counter, a held jump), the ride through `+0x44c` in unit mode 3 (`Stages::ride`), the object underfoot `0x4b720` (`Stages::bumped`, `Stages::actor_bumps`, the bump possession cheat's `Stages::possess`) and the fall `0x4b820` (`Stages::falling_damage`, `Stages::terminal_damage`, the removal below the world), and the rest bits. A root motion turn that passes the desired facing takes it and calls `Stages::root_snap` (`0x40880`). `0x4bc90` is a branch inside `0x4b9d0`'s request part, not a routine. `H1Store::step_walk` builds `Walk` from the biped's `bipd` and unit words (`drive::Tag`); `h1_sim::host::frame` fills the `Frame` from the host's `Motion` (position, velocity times a tick, forward, up, throttle, desired facing, the unit's aim, crouch, jump and melee requests, the animation state, stun, player and its speed, the animation's root motion, the game time) and `h1_sim::host::motion` writes back position (`Motion::placed`: the step moved the biped itself), velocity, forward, up, crouch, the ground normal and the melee action's timing when the step ran.

For a hard landing, `0x4b820` clears the damage packet at `0x4b8d1`,
leaves its owner unset and writes the clamped share at `0x4b8ff` through
`0x4b92b`. `h1_sim::biped::land::fall` sends that share to
`sim_bridge::sim_biped::BipedCalls::prepare_damage`. The host writes
it to packet `+0x54`. Only a terminal fall sets bit 2 at `+4`, which
depletes shields and health before the damage calculation in `d7b80`.

On the ground a non-player biped takes its speed from the playing
animation. After the registered step moves and turns it,
`sim_objects::biped::update` builds the movement input and vectors.
`movement_step::animation_request` asks for the next clip through
`0x1e55d0` and `0xe2e90`. The host uses the resulting animation names
and leaves the step's position, facing and velocity in place. Compare
the throttle, clip and velocity at one tick with
[`world.ai` with movement enabled](../../extensions/agent/agent-api-world.md#worldai).

| Host word | Halo 1 word | From |
|---|---|---|
| the unit's aim (`UnitPart::aim`, `Motion::aim`) | `+0x1ec`, the aim the flying move's up reads | Halo 2's unit update (`c60c0`) turns it toward the desired aim, as Halo 1's unit update does (`0x452c9` on); the biped update `0x4c980` writes no aim or look (**E**: no store to `+0x1e0..+0x21c` in `0x478d0..0x4ea00`). The step's forward and up are the unit's frame that turn and the look update (`de190`) read, and Halo 2's animation reads the aim words |
| the crouch request (unit flags bit 23) | the animation state `+0x257` | `host::base_state` (`0x41bb5..0x41c22`) of the combat stance (`+0x256` 3, **S** for a live biped): 3 crouching, else 2 standing. `0x4c34c` moves the crouch by the `bipd`'s transition toward 1 in state 3, else toward 0; Halo 2's crouch step in `dd990` is not added for a stepped biped. Halo 1 sets the state at the end of a tick (`0x41c55`, when `0x3ad80` lets the animation change) for the next tick to read; the host's request is this tick's, so the crouch starts a tick sooner |
| Halo 2's melee action (`0x1b`, `Motion::melee`) | the melee press (`+0x1b8` bit 7) | the press is the action's first tick (its count `+0x32` 0) |

The jump: a player's is the stand's held jump (`0x4b330`, the jump bit held after five ticks on the ground), which the step runs. The unit animation update `0x41b40` launches one only while the unit's animation byte `+0x253` is `0x27` and the base animation's advance (`0xa3130`) passes its key frame (`0x41d75`); only an actor's leap starts state `0x27` (`0x40d40`, called from the AI at `0x15ba6f`), and a live biped's AI is Halo 2's, so `host::Live::animation` answers 0.

The melee: Halo 2's melee action is the one strike (`cf3d0` from its update `ea090`, at the tick its count `+0x32` reaches its strike tick `+0x33`; it ends at its length `+0x35`). On the action's first tick the press starts Halo 1's timer (`0x4cc28..0x4ccbd`, `host::melee_timer`), taking the action's length and strike tick as the melee animation's frame count and key frame (`0xbdf10` on the weapon's animation 13): the timer is the frames less a quarter, the strike `key` ticks after the press. The action is written back with the timer's length (`Motion::melee` out, `step_host::finish`), so it ends when Halo 1's timer does, and strikes on the timer's strike tick; the timer's strike (`0x43af0`) asks the host for nothing, so one hit lands. While Halo 1's timer runs a new action keeps Halo 2's timing. The strike's reach is the weapon's: Halo 2's hit test casts the weapon's damage pyramid, which the converter sets to Halo 1's grid ([objects.md](objects/objects.md), the melee reach).

The after stages (`biped::after`, `0x4cba9` to `0x4cce8`) run for a biped with no parent: the limp pass `0x4a9f0`, the airborne `0x48e10`, the action `0x4b410`, the settle `0x4b3a0`, the melee timer, the footsteps `0x4b000`, the actor's fall probe `0x49280` and the removal below the world `0x493e0`. The seat branch (`biped::seated`, `0x4c9cf` to `0x4ca52`) reacts to the seat; the host's seat update places a seated biped and does not call the step. What the stages ask of the host's own systems (`h1_sim::host::Action`: the contact effects `0x4af60`, leaving or being thrown from the seat, removal, falling and terminal damage) the seam hands the biped host as `sim_objects::steps::Request`s after the step (`StepHost::request`, `BipedHost::step_request`). An actor's and a limp biped's actions (the AI's fall probe and call-out, the ragdoll) are asked of no live biped: the AI and the ragdoll are Halo 2's.

The step keeps the biped words no other system reads in `BipedState` (`state::Kept`: the action ticks `+0x428`, `+0x429`, the probe time `+0x450`, the settle ticks `+0x45b`, the melee timer `+0x45d`, `+0x45e`, the ragdoll pass `+0x47c`, `+0x47d`, the ride timer and unit `+0x42b`, `+0x42c`, the ground object `+0x434`, the last position `+0x438`, the ground plane's distance `+0x478`, the ridden object `+0x44c`, the bump object and counter `+0x454`, `+0x458`) and the game's local random seed (`0x2e3648`, which `0x11000` moves) in the `H1` store. The globals come from the entry's `player` part (`h1_sim::host::globals`): the player information, the difficulty's speed variance row, and the falling damage words; the cheat bytes are clear; the difficulty (`[[0x27629c] +0x0e]`, which picks the speed variance's column) is the game's, `Motion::difficulty` (Halo 2's game globals `+0x132`, the same order easy to legendary), normal (1) when the host reads none. The unit byte `+0x239` (`Frame::unit_mode`) is 0: Halo 2's unit holds no Halo 1 unit mode, and a riding biped is seated, which the step does not see. The structure world holds no objects (they are Havok's), so a biped neither rides nor bumps an object; `Structure::object` names the gap `structure::NO_OBJECTS` if a record ever names an owner.

The step owns the biped's motion. The host (`sim_objects::biped::step_host`) leaves Halo 2's physics component at rest where the step placed the biped and puts the step's velocity back after the component transform copied the component's over it, and Halo 2's jump and crouch height do not run on a stepped biped ([bipeds.md](../h3/bipeds.md#the-engine-host), "the physics component"). Without that, the component kept the velocity Halo 2's physics last gave it and Havok moved the biped by it each tick, and the step read it back each tick: a jump never fell (Halo 2's jump launched the component too, with no gravity on it), walking reached only the run acceleration (0.32 a second, each tick from rest) and a standing biped crept up at the component's 0.072 a second. `h1_sim::host`'s tests run the cyborg's Halo 1 words through `frame`, the step and `motion` on a ground plane: a jump comes down after 2 v / g ticks at v^2 / 2g high, full stick reaches the globals' run speed (2.25 a second), and a standing biped stays put.

A flying biped's facing is `facing::flying` (`0x480e0` to `0x483cf`: the still or threshold target, the bank ease on `+0x468`, the turn, then `0x478d0`) with `facing::steer` (`0x3d320`: the acceleration profiles `0x3c230`, `0x3c0e0`, `0x3b1b0`); its move target is `walk::frame` (`0x47e60`: left and up about forward; the change from the start velocity held to the acceleration, no gravity). Being thrown is not a separate path: an impulse changes the object's velocity and the physics stage carries it as airborne movement. Stage table and the three ported routines: [Biped step](notes/2026-12-05-h1-physics-reference.md#biped-step).

### Grenade throw

Halo 1's release (`0x00040320`, **E**) runs on the throw animation's key frame: the unit update (`0x41b40`) calls it at `0x41d25` while the unit's throw state (`+0x23d`) is 2. It takes the grenade off the hand (`0x8f330`), places a player's grenade, sets its velocity (`0xc1ea0`) and puts the throw state at 3. `h1_sim::grenade` ports the kinematics; the grenade object, its count and its projectile are Halo 2's.

| Part | Routine | Port |
|---|---|---|
| the count byte | `0x44870` (`dec byte [eax+ebx+0x2ce]` at `0x448f8`): none falls for a player's unit with infinite grenades or an actor's | `takes_count` |
| the head | `0x3e480`, a biped with no parent, not limp: the origin raised by `((1 - c) hs + c hc)`, the crouch blending `bipd +0x400`, `+0x404` | `head` |
| a player's grenade placed | `0x403b6..0x40506`: from the head along the aim, the side (`UP x aim`, `UP` when zero) and the up (`aim x side`), by `matg` player information `+0x68..+0x70` | `player_position` |
| the velocity | `0x4050f`: unit `+0x2c0` times the tick, along the aim (`+0x1ec`) | `velocity` |
| a dropped grenade | `0x40541..0x40607`: at frame `+0x23e` of `+0x240`, under a full share, `f v + (1 - f) r aim`, `r` from `0x11000` between 0.02 and 0.0467 | `dropped` |
| the velocity applied | `0x4060b`: the grenade's velocity plus the stored difference | `applied` |

The release reaches the host through `sim-objects`' launch seam: `h1_sim::grenade::Halo1Launch` is a `LaunchStep` the shared router gives a unit whose definition is a converted Halo 1 tag under Halo 1's gameplay (`grenade_steps::launch_for`, `sim_objects::bridge`). Halo 2's release `e7900` (`sim-bridge` `sim_grenade::release`, docs/games/h3/weapon-sim.md, "Grenade slots") asks it for a unit with no actor at the converted animation's release event: it fills a `Throwing` (origin, aim, crouch, player, actor, standing, the held grenade's velocity a second, and for a throw cut short its `DropShare`: the share and a draw from 0 to 1) and gets back a `Launch`, the position (a player's only, placed with `b75a0`) and the velocity a second, which `fa820` applies.

The drop scales the draw into `0.02..0.0467` as `0x11000` does (`grenade::random_speed`) and blends it (`grenade::blend`). Halo 2's support velocity (`109e00`) is not added: Halo 1's release has none. The words come from the unit's `h1mv` entry in the `H1` store: `unit` `+0x2c0`, `biped` `+0x400`, `+0x404`, `player` `+0x68`.

Not ported:

- An actor's throw: its aim is the AI's (`0x162060`), and the live AI is Halo 2's. The step answers `None` and the host's release stands.
- A player's grenade from a seated or limp unit: `0x3e480` takes the head from a marker (`0x3e515` on). The step answers `grenade::NOT_STANDING`.
- The spin `0xc1ea0` gives the grenade from its random table (`0x277698`).
- The draw: the host's is Halo 2's random stream (`259d0`), not `0x11000`'s seed.

The oracle `tests/h1_oracle_grenade.rs` runs `0x40320` on a disc `bipd` and compares the position `0x8eb40` gets and the velocity difference `0xc1ea0` gets with the port's, bit for bit.

## Collision queries

Halo 1's routines test the structure and the objects together. The structure
side goes to `sim-collision` and the object side stays with Havok, so every
query is asked with objects excluded.

Halo 1 fits the biped to the ground in its own structure walk.
`Halo1Movement::needs_biped_ground` opts out of the host's extra standing
contacts and support velocity queries. The host still builds the biped's
pill and clips the placed move against solid objects in
`sim-objects/src/biped/step_host.rs`. For that second pass,
`sim-bridge/src/sim_biped.rs` queries the cluster object lists without
adding the structure and its static instances to the contact set. The
first pass already resolved both against the Halo 1 geometry.

`Halo1Movement::moves_by_root_motion` tells the host which bipeds the
step moves by their animation's root motion: an actor's walking biped
(`0x4c2ef`, the root motion is its ground velocity), not the cyborg (its
tag's player physics), a biped a player drives or a flier, which `0x4b9d0`
moves by the globals' run and sneak speeds or the tag's velocities
(`biped::drive::moves_by_root_motion`). The host names a biped whose clip
carries no root motion under a held stick only when the step says it moves
by it (`step_host::run`), so a player's cyborg, which runs at full speed
whatever its clip carries, is never named.

Halo 1's ray (`0x1721b0`), features-in-a-sphere (`0x171f10`), feature tests (`0x86720`, `0x864c0`) and water depth (`0x58020`) queries map to the structure BSP's vector test (`Bsp::vector_test`, front-facing surfaces), `sim_collision::queries::features::in_sphere` (Halo 1's structure walk `0x88110`: `0x87ea0`, `0x87e10`, `0x86f50`, `0xb0cb0`), `h1_sim::features` (the features `0x868f0` builds from it and the tests `0x86720`, `0x84f50`, `0x85fe0`, `0x85ea0`) and `sim_collision::queries::liquid::depth`; `h1_sim::structure::Structure` is the game's `World` over them. The world bounds come from the structure. Routine-by-routine table: [Collision queries](notes/2026-12-05-h1-physics-reference.md#collision-queries).

Imported planes and placement matrices can contain finite components
smaller than the collision fast path's nonzero minimum, 2⁻⁶³.
`h1-sim/src/structure.rs` retries point and segment walks that return
`Bail::Float` on finite inputs under the guest arithmetic model.
`instances.rs` uses the same model for local rays and world planes.

The queries use nearest-even rounding and masked exceptions. They consume
only the values, so the SSE precision flag starts sticky to keep ordinary
operands on the fast path. For both bipeds and vehicles, `seam.rs` reports
the collision rejection reason and reserves read failures for memory faults.

For mixed maps the structure includes static instanced geometry. The movement
seam caches the placements per structure generation and decodes each nearby
definition once. Rays and the sphere walk enter definition space, then the
points and planes return to world space before the vertical biped shape
grows the features.

The upper half of a surface id holds the placement
index plus one (zero for the main BSP), so step and edge queries follow
the same placed floor. See `h1-sim/src/instances.rs` and `structure.rs`.

`h1_sim::world::World` is the trait these sit behind. The game implements it
over `sim-collision`; the oracle and the unit tests implement it over an
analytic world (plane, slope, wall, step, water plane), so the port and the
reference see the same answers.

Halo 1 scales ground friction by the surface's material type through the
`materials` rows. `h1_sim::structure::Structure` resolves a collision
palette index through the types mapped by `h1-contract`. A surface with
index `0xffff`, such as the c10 sky boundary, still blocks movement and rays
but has no material (`None`, mass point record `-1`). An index outside the
palette or a referenced row without a mapped type raises a named gap.

## Havok interplay

| Concern | Owner |
|---|---|
| Vehicle with `phys` against structure (ground, walls, ceilings) | the Halo 1 step, stage 3 |
| Scripted seat or prop without `phys` | Havok keeps structure contacts. `h1_sim::seam::tick` reads the host pose and runs animation without writing a pose or corrective velocity. Stationary seats have keyframed bodies. The cryotube lid follows `unit_open` while the base stays anchored. |
| Biped against structure | the Halo 1 step, stages 5 and 6 |
| Two Halo 1 vehicles with positive `phys` radii | `Halo1Vehicles` rejects the contact. Neither vehicle runs the object pair pass. |
| Other vehicle pairs, vehicle against crate, scenery or biped | Havok contacts on the converted `phmo` body |
| Havok contact of a vehicle with `phys` against the structure (a body with no owner, the fixed island) | refused: `h1_sim::contact_filter::Halo1Vehicles` on `sim-havok`'s contact filter seam, which the contact listener answers by rejecting the contact before the solver ([havok-runtime.md](../../engine/sim-havok/havok-runtime.md), "Keeping a body off the structure"); the body stays dynamic, on its own layer |
| Biped against vehicle, crate, scenery, biped | the host: Halo 2's character physics does not run for a biped the step placed, so after the step's own move the host slides the biped's pill from where it was to where the step put it over the level's rays and sweeps with the objects made solid (the ground probe's query rejects an object whose body state bit 22 is clear, and a vehicle or a crate has none, as retail's: the host drops that test and names biped, vehicle, scenery, crate and creature, `BipedHost::step_solid_objects`), and when a hit's surface is an object's (`sim_objects::biped::step_host::object_clip`) the biped is placed where the slide ended and the velocity into the object is lost; a hit on the structure is the step's, which already answered it |
| Gravity on a vehicle with `phys` | the Halo 1 step applies gravity and reconciles the body's motion with the host on the next tick |

The filter uses the same selection as `vehicle::update`: the vehicle's game
(`MovementSteps::vehicle_model`, Halo 1's format pinned unless the definition carries a complete Halo 2 body, scripted motion included) and the `h1mv` entry its
definition names, native or made. Each vehicle is checked separately, even
when both use the same definition. A missing or unreadable `phys` keeps
Havok contacts.

**Vehicle pairs.** For a positive `phys` radius the entry calls
`0x824b0` and returns at `0x84dbb`, before the pair pass at `0x84f22`.
The move at `0x83653` places the vehicle directly.

Its ground probe
(`0x823f8`) and hover ray (`0x83120`) use `0xc0a0`. Both test
`1 << (8 + object type)` (`0x171793`, `0x171b42`), which excludes
vehicles (type 1, bit `0x200`). This lets b30's two Pelicans pass.

A vehicle on the staged path can still pair with one on the single
path (`0x84ce0` to `0x84cf7`). The filter checks the `h1mv` entry for a readable
`phys` on structure contacts and reads the radius of each vehicle in a pair.
Havok keeps the contact when a required entry is absent or unreadable.

Halo 1 keeps its own pose (the centre of mass, velocities a tick); the host
keeps the model's origin and velocities a second. The origin is the centre
of mass moved by the centre of mass negated through the body's frame, as
`0x81900` places the model. At the end of a step the object gets the step's
pose as its origin and axes, and the body the velocities that carry it from
where it is to that pose in one tick.

Linear velocity is the displacement
of the centre of mass times 30. Havok advances that centre, then subtracts
the rotated local offset to recover the origin (`sim_havok::motion_solve`).
Using the displacement of the origin would count that rotation twice.

Angular velocity is the small-angle rotation from the body's axes to the target's
(half the sum of the axes' cross products) times 30 (`h1_sim::reconcile::hand_off`;
written through `b77d0`, `VehicleHost::step_velocity`). At the head of the
next step `h1_sim::reconcile::reconcile` compares the body with that target:

| The body at the head of the tick | Pose taken |
|---|---|
| within 1/64 of the target's origin on each axis, forward and up within a dot of 0.9998 | the Halo 1 pose, exact (a tick of the host's gravity is inside it) |
| further | the host's, converted; the rest bit is cleared and the Halo 1 structure collide runs on it |
| a first tick | the host's, converted |

The `h1` report of the agent API (`sim.object` stores) shows how the reconcile
fared for a vehicle: `reconcile_kept` and `reconcile_adopted` count the ticks
the Halo 1 pose stood and the host's was adopted, and `reconcile_gap_x`, `_y`
and `_z` are the host's origin less the target's at the head of the last tick
(`h1_sim::reconcile::noted`). A body that follows the step keeps a gap under
`POSITION` and adopts nothing; one that fights it (a contact of its hull) adopts
tick after tick.

A vehicle on a parent is the parent's to place: the step zeroes its
velocities and hands the host nothing.

The body's mass and inertia are Halo 1's (`phys`). It holds the hull and the
tyres or treads, and nothing of it touches the ground. Friction points, hover
points and phantom spheres are not written to the converted `vehi`.

## Control input

| Input | Read from | Written by |
|---|---|---|
| Throttle (forward, left, up) | `UnitPart.throttle` (`crates/engine/sim-objects/src/unit_part.rs`) | player: `sim_players::apply::unit_control`; AI: `crates/engine/sim-ai/src/x/unit.rs` |
| Facing and aim | `UnitPart.desired_facing`, `desired_aim` | the same |
| Jump, crouch, action bits | `UnitPart.control_flags`, `crouch` | the same |
| A vehicle's driver | the driver seat's unit | seat entry |

The step reads the unit control record and nothing above it. Halo 2 inputs
with no Halo 1 meaning (boost, the hand brake) are ignored.

## Outputs to animation and effects

A registered step skips Halo 2's vehicle update (`0xefde0`). What its
tick did comes back as `sim_objects::steps::StepEvent`s (`StepHost::event`),
which the native update applies in the order emitted through Halo 2's own
services once the body is placed (`sim_objects::vehicle::step_events`):

| Event | Halo 2 service | Where |
|---|---|---|
| `Sound { Suspension \| Crash, scale }` | the definition's suspension (`vehi +0x288`) or crash (`+0x290`) sound on the object, `0x189060` | `VehicleHost::step_sound` |
| `RiderDamage` | each rider (child type 0, damage bit 7 clear) takes the globals' falling damage (`matg +0x144` block `+0x28`), `0xd6660` then `0xd7b80`, as the update's children loop does | `vehicle::riders` |
| `CollisionDamage { scale }` | the globals' vehicle collision damage (block `+0x30`, Halo 1's `+0x48`) on the vehicle, its scale at record `+0x54` | `VehicleHost::step_collision_damage` |
| `MaterialEffect { point, material, position, direction, scale, wheel, slip, speed, metallic }` | Halo 1's `0x37330` asks for one each tick for every grounded point moving along the ground faster than 0.03, rolling tyres included. `wheel` is the point's ordinal among the points riding a powered mass point with ground friction and no antigravity (the wheels and treads; a hull point's or a hover vehicle's lifting point's is none, so a hover vehicle asks for no tyre hold), `slip` its motion across its forward and `speed` the vehicle's, both per second (this is the skid measure; the state's `slide` is the driver's sideways throttle), `metallic` the mass point's metallic bit (`+0x24` bit 0). A point the definition gives no friction point (a hull point, or every wheel of a converted Halo 1 vehicle, whose definition has none until a refit) plays as Halo 1 plays every sliding point: the definition's vehicle material effects (`unit +0x294`, Halo 1's `vehi +0x3d0`; null on every retail Halo 2 vehicle, which then plays nothing for a hull point) of kind 11, a metallic point's 12 (Halo 1's 9 and 10 as the conversion keeps them, `h1_objects::rebuild::FOOT_KINDS`), on the ground's global material at the step's scale; the point's own hold makes its sounds and effects (`sim_vehicle::point_contact`, `step_foot_contact`). Halo 1 asks `0x1746f0` each tick; the hold starts on the third, as a friction point's. The host plays a wheel as Halo 2 plays a friction point (`0x2078f0` from the friction loop, `0x228f30`, `0x2294a0`): the definition's friction point at the wheel's ordinal gives the tyre's global material (`+0x40`) and slip velocity difference (`+0x18`); the point rolls (kind 14) moving past 0.05 with its slip past the difference under 0.001 or under an eighth of the speed, at the speed's share of 0.05 to 7, else skids (kind 13) slipping past 0.05, at the slip's share of 0.05 to 4, else neither. Each point keeps a hold for its effects and each pair of tyre and ground materials one for its sounds, which skids when as many of the pair's points skid as roll, at their mean level. Once a kind has held 3 ticks (the entry's `+0x91`) the hold asks `0x1883e0` with no object material effects (`ebx` -1, as `0x2285d0` for an entry with a point) for the tyre material's effects on the ground's global material (Halo 2's lookup `0x11c120` under the point; the step's material by name through `step_structure::global_material_index` when that finds none), size class `obje +0x1a`; a pair starts the two sounds as loops owned by the vehicle (`0x188f90`, flag bit 0 with the level at `+8`; a skidding pair's flag bit 4, the alternate, as `0x229bbe`), a point spawns the two effects at itself (`0x175fa0`, `0x2294a0`'s request); each further tick the loops take the level and the effects move to the point (`0x17b030`). The first tick a point or pair is asked for nothing, or a vehicle that has not stepped for two ticks, the loops stop (flag bit 1) and the effects go (`0x177260`), as `0x22a060`. A wheel past the definition's friction points whose definition names no vehicle material effects, or a name the loaded globals lack, plays nothing and logs a gap; each new kind and material pair logs its sounds and effects once (target `vehicle`) | `VehicleHost::step_material_effect`, `VehicleHost::step_contacts_end` |
| `Effect { position, forward, normal, scale }` | the definition's effect (`vehi +0x2a0`) at a ray hit. `0x1763a0` reads the position in ECX, the incident direction in EDX and the surface normal through its stack argument. `0x175fa0` spawns the effect. | `VehicleHost::step_effect` |
| `Blur { on }` | the state bits and `0xba7f0` of `0xf04e0` past its speed test | `vehicle::set_state` |
| `Pose { steering, speed, slide, thrust, brake, treads, hover, flight, engine, gear, suspension }` | the part words `0xf0760` and the function imports (`f6d10`) read: the turn `+0x35c`, the speed `+0x354`, the slide `+0x358`, the front and back tyres' travel `+0x360`, `+0x364`, the left and right treads' `+0x368`, `+0x36c`, the hover word `+0x370`, the flight (thrust) word `+0x374`, the engine's angular velocity `+0x378` (the share times the definition's `+0x264`) and the gear `+0x38b`; one suspension byte per graph entry (`+0x398`, at most 8, 255 full). A hover vehicle keeps no speed or turn of Halo 1's own, so its speed and slide are its velocity along its forward and left a second and its turn the head's turn angle within the turn limits; Halo 2's hover update writes no thrust (`+0x374` is the flier's, `0xf5b85`), so a ghost's thrust is 0 on either update; a flier's flight word is Halo 1's turn word `+0x448`, which freezes while the vehicle rests (the type control does not run), times the driver's seat power, as Halo 2's flier writes its thrust by it (`0xf51cf`), so an empty flier's thrust is 0 (`h1_sim::vehicle::pose`) | `vehicle::pose` |
| `Animate` | the update's tail `0xf05c7..0xf0663`: post state `0x113e40`, wake `0xbba20`, `0xe6830`, `0x111650`, `0xb9ef0`, run once after every other event | `vehicle::tail` |

A step finds its points with `StepHost::markers` (`0xb8d30` in Rust,
`engine::sim_native::marker::lookup`, at most 16), naming a marker by its
string in the loaded map.

| Output | Halo 1 source | Consumer |
|---|---|---|
| Suspension compression per suspension animation | the tail's `0x369f0` (`+0x44c`, a byte each, at most 8), published as `h1_sim::outputs::read(handle).suspension` | the converted graph's suspension, through `StepEvent::Pose` |
| Wheel and tread spin | the controls' travel (`+0x438`, `+0x43c`, `+0x440`), published as `outputs.travel`; the wheels' travel is `StepEvent::Pose`'s `thrust` and `brake` (Halo 1 has one travel for all wheels), the treads' its `treads` | the converted graph's `ground_speed` and `ground_speed_rear` overlays and the tyre and tread function imports |
| Blur | the tail's blur bit, published as `outputs.blur` and emitted as `StepEvent::Blur` on a change | the blur permutation |
| Function inputs A to D (steering, hover, engine, slide) | the vehicle's function export (`0x35a70`), published as `h1_sim::outputs::read(handle).inputs` | the vehicle input exports `a_in`..`d_in` (`h1_sim::functions::VehicleInput`), which the carried functions read ([object-functions-native.md](../../engine/sim-objects/object-functions-native.md), "Halo 1") |
| Aim and look | Halo 1's unit update, not the biped step; on the host Halo 2's unit update (`c60c0`) over the step's forward and up ([Biped step](#biped-step)) | the converted `jmad` aim overlays, through the unit's aim and look words |
| Airborne and landing state | biped stages 1 and 9 | the unit's airborne bit (`step_host::finish`) and the landing the move leaves |

The pose words follow Halo 1's vehicle pose `0x36500` (**E**), which
weighs the graph's vehicle slots and suspension each frame. The step
emits them as `StepEvent::Pose` before `Animate` when the definition
names a graph (`h1_sim::vehicle::pose`), and Halo 2's `f0760` weighs the
converted graph's overlays by them:

| Halo 1 slot (`0x36500`) | Halo 1 weight | `Pose` word | Halo 2 channel (`f0760`) |
|---|---|---|---|
| 0 steering (`0x36587`, screen `0xa39b0`) | the turn `+0x434` | `steering` | `steering`, the word as is |
| 1 roll (`0x365c6`) | the velocity across the body over `vehi +0x2f8` | none | `roll`, from the host's velocity over `+1f4` |
| 2 throttle (`0x3664d`) | the speed `+0x42c` over `+0x2f8` (forward) or `+0x2fc` | `speed` | `throttle`, over `+1f4` or `+1f8` |
| 3 velocity (`0x366d5`) | the forward velocity over `+0x2f8`, clamped | none | `velocity`, from the host's velocity |
| 4 braking | not read | none | not looked up |
| 5 ground speed (`0x3678e`) | the travel `+0x438` over `+0x310`, 0 when that is not above 0 | `thrust` | `ground_speed`, over `+20c` |
| 5 ground speed, again | the same travel (Halo 1 has no rear travel) | `brake` | `ground_speed_rear`, over `+20c` |
| suspension `i` (`0x367f0`) | the byte `+0x44c + i`, `ff` full | `suspension` | the list entries, byte `+398 + i` |

The converter writes the three divisors from Halo 1's `vehi`
(`h1_objects::rebuild::VEHI_POSE_WORDS`): the forward and reverse speeds
times 30 (Halo 1's are a tick's) as `maximum_forward_speed` and
`maximum_reverse_speed`, the wheel circumference as is (a record made for another game's vehicle carries that vehicle's own circumference, so the travel wraps where the divisor does); `speed` is the
tick's speed times 30 to match. The suspension bytes follow the converted
graph's suspension block, which keeps Halo 1's entries in order but those
with no animation and those whose mass point is not powered (the
converter refuses such a vehicle, `Converter::unit`). A made record's
suspension follows the vehicle's own graph's `vehicle_suspension` block
in order ([cross-game-data.md](../../dev/cross-game-data.md#vehicledrive)),
its depths negated: Halo 1's `0x369f0` casts from the centre of mass
plus the point over `2(e - c)` below `c - com_z - (e - c)` and weighs
`(hit - start) / length`, which with `e`, `c` the negated Halo 2 depths
is Halo 2's `1 - (d - c) / (e - c)` (`entry::halo1_depths`).

Two weights differ from Halo 1's. Reversing, Halo 1's throttle is
`0.5 - speed / reverse * 0.5` and Halo 2's `0.5 + speed / reverse * 0.5`
(mirrored about the half). Halo 1's velocity weight clamps the forward
velocity to 0..1 before it divides by `|+0x2f8|`; Halo 2's is the ratio
of the forward speed over `+1f4` or `+1f8`. No disc graph
names a throttle or velocity slot (the warthog's slots are steering and
ground speed, the ghost's steering), so neither shows.

The same event fills the words Halo 2's vehicle function imports
(`f6d10`, `sim_objects::functions::evaluator::types::vehicle`) read, so
an object function of the vehicle's own (an engine loop, a tyre, a hover
glow) follows the step:

| Body word (`f6d10` reads) | Halo 2 writes it in | `Pose` word, Halo 1 source |
|---|---|---|
| `+0x354` speed (over `+1f4`, `+1f8`) | the type physics | `speed`, `+0x42c` times 30 |
| `+0x358` slide (over `+22c`, `+230`) | the type physics, the trick | `slide`, `+0x430` times 30 |
| `+0x35c` turn | the steering `ef070` | `steering`, `+0x434` |
| `+0x360`, `+0x364`, `+0x368`, `+0x36c` tyres, treads (over `+20c`) | `f1f80`, `f1cd0` | `thrust`, `brake`, `treads`, `+0x438..+0x440` |
| `+0x370` hover, as is | the hover type `f4800` | `hover`, `+0x444` |
| `+0x374` thrust, as is and times the speed | the flier type (`0xf5b85`) | `flight`, `+0x448` |
| `+0x378` engine angular velocity (over `+264`) | the engine `f1950`, through the gears | `engine`: Halo 1 has no engine; the speed over the larger speed limit (export source 1, which Halo 1's engine sounds read), times `+264` |
| `+0x38b` gear (`fe`, `ff` none) | `f1950` | `gear` 0: Halo 1 drives in one gear |
| `+0x3fc` contact mean | the update's contact records | none: a named gap |
| `+0x88` velocity, `+0x70` forward | the physics | the host's, from the step's placement |

Animation stays converted: the step publishes these values and does not
sample or blend.

## Water

What floats in Halo 1 is what has a `phys`. Water enters Halo 1's data in
two places: the `phys` water words (`water_friction`, `water_depth`,
`water_density`, the mass points' `mass` and `density`) and a projectile's
water gravity scale and water damage range (a grenade falls slower in
water; nothing lifts it). No `obje`, `item`, `weap`, `eqip`, `garb`,
`scen`, `bipd` or `vehi` field names a density, buoyancy or drag in water.
The `phys` is kept whole in the `h1mv` entry, so no conversion drops
anything the floater needs; the bounding radius is the converted `obje`'s.

A point under water lifts by `mass / density * water_density * frac *
gravity` with `frac = min(depth / water_depth, 1)` (`0x83970`, depth
`0x58020`; `h1_sim::physics::forces`). The engine's step
(`sim_objects::buoyancy`) has the same rule over one density, so
`h1_sim::floats` answers each object like this:

| Halo 1 object | In water | Source in `h1_sim::floats` |
|---|---|---|
| vehicle with `phys` (warthog, ghost, banshee, scorpion, pelican, ...) | lift and drag per point; floats when its points' mean density is under `water_density` | `of_phys`: density `sum(mass) / sum(mass / density)` over `water_density`, box height `water_depth`, drag `water_friction` |
| vehicle with no `phys`, or no `h1mv` entry | Halo 1 runs no physics for it | none: `Source::Unlifted` |
| biped, live or dead | the walk step reads no water depth: no lift, no drag, it wades at full speed | `inert` |
| weapon, equipment, garbage | Halo 2's update with Halo 1's gravity: it falls through and rests on the bottom | `inert` |
| scenery, crate | no motion in water | `inert` |
| projectile (grenade, bolt) | its water gravity scale; not a lift | not a floater |

`inert` is the box in the bounding sphere at density `INERT_DENSITY`
(1e9) with no drag: the lift is under a billionth of gravity and the step
adds nothing to the object's own motion. The source lists items and
scenery (`FloaterSource::kinds`) so that they reach this answer and not
another game's rule (the Halo 2 default is for formats no source claims).
The rows for biped, item, scenery and crate are **S**: read from the data
and the biped step's port, not from a run of the retail executable. Unit
tests: `h1_sim::floats::tests` (stand-in values, not retail).

## Gravity

Halo 1's gravity is the cell `0x1fb648` (`h1_sim::physics::GRAVITY`,
0.0035651792 a tick squared, 3.208661 a second squared at 30 Hz). Halo 2's
standard gravity is `[0x004455d8]` (4.1712594), the first float of the
physics constants `0x1eb584` stores and `0x1eb5b9` publishes at
`[0x51e9c4]`. The vehicle and biped steps apply Halo 1's cell themselves.
Every other Halo 1 object runs Halo 2's update with the world's gravity
times a factor (`h1_sim::gravity::factor`, 0.7692308):

| Where Halo 2's update applies gravity | The scaled value |
|---|---|
| A projectile's step (`sim_objects::projectile_step`, `host.gravity()`) | the world's gravity, before the projectile's own gravity scale; Halo 1 multiplies the same cell by `proj +0x1cc` (`0xc1d20`, `0x161a38`) |
| An item's fall (`sim_objects::item`, `Constants::fall_scale`, `[[0x51e9c4]]`) | the fall scale; Halo 1's item fall reads the cell at `0xc5347` (**S**) |
| A biped's character physics (`0x1e55d0` reaches `0x1ec690`, which reads `[[0x51e9c4]]` at `0x1ece19`) | the record's gravity for that one call (`sim_objects::biped::movement_step`) |

The seam is `sim_objects::gravity` (`GravityScale`, `register`, `factor`,
`scaled`). A scale claims a source format under one movement model; `h1-sim`
registers `Halo1Gravity` (format `Halo1`, model `halo1`) from
`h1_sim::register`. A Halo 2 definition, another model or no registered
scale takes the world's gravity bit for bit. The converter copies every
gravity word, jump speed and landing threshold as Halo 1 holds it.

Not reached: a Havok body (a dropped weapon, a crate) falls under Havok's
world gravity; the biped's probe and carry (`biped/post/probe.rs`,
`carry.rs`) read the world's gravity unscaled.

## Saves and networking

| Concern | Design |
|---|---|
| State | `H1Store`, a `Store` of `sim-world` (`h1_sim::store::KIND`), registered with `sim_objects::steps::register_store` so the world saves it through a `SharedStore`: per object handle, the flag word (`+0x04`), the Halo 1 pose, the vehicle words (`+0x424..+0x454`: flags, rest timer, the air and ground ticks, flip kind and ticks, speed, slide, turn, the wheels' travel and the two treads', the hover or lift word `+0x444`, the flight word `+0x448`, the suspension bytes `+0x44c`), the thrusters' generator seed, per mass point contact and spin state, the queued force and torque, the biped's airborne and landing state and its kept words (`state::Kept`), and the game's local random seed (`crates/games/h1-sim/src/state.rs`, `store.rs`; section version 9, including the previous crouch request) |
| `World::save` | one section, fixed little-endian layout, versioned; `restore_into` installs it; a save without it starts Halo 1 objects at rest |
| `sim_hash` | covers the section, so a film or a lockstep trace catches a divergence |
| Determinism | values stored as f32; between a load and a store the executable's x87 chain runs at 53 bits, in the executable's order, through `sim-core`'s `det::guest87` (`crates/engine/sim-core/src/det/guest87.rs`) or f64 locals that mirror the register stack; no `mul_add`; square root and trigonometry through `sim-core`'s tables |
| Net | pose and velocity ride the existing object and unit codecs (`sim-net`); clients predict the Halo 1 state too, so a driver's own vehicle responds at once, and the per-object state is replicated (owner's decision) |

## Oracle

An ignored, disc-only test runs Halo 1's own routines on the recompiler's
interpreter (`ir::interp`) and compares the port tick by tick. Nothing from
it ships and no trajectory is committed. It follows the differential rigs
(`crates/engine/sim-bridge/src/lifted_diff.rs`,
`crates/engine/native-render/tests/model_rows_differential.rs`) and the
combiner oracle of [h1-shaders.md](../../engine/native-render/h1-shaders.md).

```sh
cargo xtask test -p h1-sim --disc -E 'test(h1_oracle)'
```

`H1_ISO` comes from `disc/halo1.iso`; each case also prints to
`$H1_ORACLE_LOG` (default `$TMPDIR/h1x/oracle.log`), since a passing test's
output is hidden. Without a disc the tests pass with a notice. The cases are
`h1_oracle_turret_falls_onto_a_plane` (a Covenant gun turret `vehi`, type 6,
falling for 120 ticks; two runs are bit-identical),
`h1_oracle_precision_changes_the_trajectory`, the level 1 kernels
(`tests/h1_oracle_kernels.rs`) and the level 2 physics entry
(`tests/h1_oracle_entry.rs`: a turret, a warthog and a scorpion dropped,
tumbling and pushed through the queued cells and the entry's own force and
torque arguments, a warthog and a ghost with scripted powered inputs, and
the single routine `0x824b0`: a pelican dropped and pushed through the
entry's arguments, a Covenant dropship settling, a lifepod landing), the
level 3 vehicle update (`tests/h1_oracle_vehicle.rs`: the turret dropped to
rest and righted from its side through the whole update; the warthog
through the whole update with its wheeled control, at rest, at full
throttle, braking, turning both ways and righted from its side
(`h1_oracle_vehicle_warthog_*`); and the head alone on a driven warthog
and scorpion, re-seeded from the interpreter each tick; the scorpion
through the whole update with its tread control, at rest, at full
throttle, turning nearly in place, braking and climbing a slope
(`tests/h1_oracle_vehicle_tread.rs`, `h1_oracle_vehicle_scorpion_*`);
and the ghost through the whole
update with its hover control, at rest, at full throttle and braking,
turning, strafing and dropped upside down
(`tests/h1_oracle_vehicle_hover.rs`); and the tail with only Halo 1's
services stubbed (`tests/h1_oracle_vehicle_tail.rs`: a warthog driven and
at rest, the vehicle words `+0x424..+0x454` and each tick's service calls
against the port's events, the function export `0x35a70` against
`h1_sim::vehicle::export`, and the sphere `0xb8840` against the port's
table)), and the
level 4 biped routines (`tests/h1_oracle_biped.rs`: the cyborg turning
by request and by speed and jumping, a player's jump under stun and the
super jump cheat, a limp cyborg settling onto moving normals, a flood
infection form climbing a floor, a wall and a ceiling, a sentinel banking;
the move between the routines is the port's free plane, written to both
sides), and the target part of the biped move (`tests/h1_oracle_walk.rs`:
`0x49600` called on a written move block and stopped at `0x172bf0`, the
block's `+0xb8` velocity and `+0xa0` flags compared; named moves for the
set target, a jump arc, a fall, the walk, the slope falloff, cutoff and
limit, a climber on a wall and a ceiling, flying bipeds, and 2000 swept
moves), and the whole move (`tests/h1_oracle_move.rs`: `0x49600` run to
its end with `0x171f10` and `0x864c0` answered from the port's ground
plane (`tests/oracle/moves.rs`), every word it writes from `+0x80` to
`+0xc8` compared with `walk::step`'s; named moves and 500 swept ones, on
no structure surface and not crouched).

The rig loads Halo 1's `default.xbe` from `H1_ISO` (`tests/oracle/rig.rs`), maps one map's tag data (`a50`) at its `metadata_base`, hand-builds an object table with one vehicle and answers collision from the analytic `World`. It compares pose, velocity and per mass point state (`0x130` bytes each) bit for bit every tick, and intercepts the collision and cluster routines at entry (`Hook::Answer`, `tests/oracle/mod.rs`). The tick's x87 control word is taken as `0x027f` (**S**); a trajectory is bit-identical between `0x027f` and `0x037f` and differs under `0x007f`, so the port reproduces the 53-bit register chains.

Four levels run entry routines on the interpreter: mass point kernels, the physics entry, the vehicle update, the biped entries. Memory cells, the intercept table, the precision evidence and the levels: [Oracle (rig)](notes/2026-12-05-h1-physics-reference.md#oracle-rig).

## Parity cases

The [movement curves](../h1-runtime/parity.md#movement-curves) use local
disc data and a running level prepared by the runner. The analytic world
contains one plane at a time. Contacts with other moving objects, water,
thrown players and riding need separate checks. The original measurements
are listed in the [reference](notes/2026-12-05-h1-physics-reference.md#parity-cases).

## What is deleted

The converter has no donor route. Each fault of [rebuild.md](notes/rebuild.md)
goes with it: friction and hover markers unrotated, hover points off node 0,
phantom order, the guessed control field, sinking tyres and spread point
tuning are Halo 1's own mass points and type routine, kept as-is in `h1mv`.
A converted `vehi` holds the definition's default drive (but Halo 1's speeds and wheel circumference, for the pose), no friction or hover
points, no powered seats and one physics element (the turret's role).

Under a sandbox whose gameplay is not Halo 1's, the level build writes
Halo 2 drive data into the image's copy of a converted vehicle of
every type but the turret (a turret has no drive: a named claim, never an
error) (a tread one with no turning points, a hover,
flying or plane one anti-gravity points from its own lift points)
(`vehicle.drive`, [cross-game-data.md](../../dev/cross-game-data.md#vehicledrive)),
avoiding each fault in turn: the drive and gears are one span from one
donor (the control field included); one friction point per mass point
that rides a powered mass point (the wheels and treads; the body points
are the Havok hull's), at its place, as a marker on node 0 rotated from
the point's forward and up, written left and right alternating front to
back; each point's tuning from the donor's matching point; a wheel
phantom sphere per friction point, in the same order, and the lift box;
the donor's powered seats; the converter's own bodies, wheels and treads
held above the hull's lowest point, with Halo 1's `phys` mass. The mass
points are read from `h1mv` (`h1_sim::drive_facets::vehicle_points`),
which stays as converted. That body is complete, so at play Halo 2's
update drives the vehicle ("Which objects").

The level build makes an `h1mv` record for each foreign vehicle with a
drive whenever Halo 1 is available. The Pelican supplies plane control
(`0x38ac0`). Its positive radius selects single-body integration and
its forces and torques need no powered wheel points. If that donor is
absent the Banshee supplies flying control. Type 2 has a dispatch to
`0x38e90`, but no disc boat supplies tuning. The Ghost supplies hover
control (`0x37ff0`) for surface travel. A chassis without usable points
shares a complete donor record and the build records that choice.
For a fitted chassis the friction and anti-gravity points at their markers become
the `phys` mass points (one with the powered bit rides a powered mass
point, an anti-gravity one an antigravity powered point; a flier with
no contact points, Halo 2's Banshee, takes the donor's mass points laid out about its physics bodies' middle as they lie about the donor's centre of mass, since one lifting point per body is a ball it tips over on with no driver's power); a made vehicle's antigravity powered points' strengths are scaled by the donor's lifting points over its own, since Halo 1 lifts every point by the whole mass, and with every point lifting its centre of mass sits across the ground at the lifting points' middle weighed by strength, so it hovers level (`entry::balance_lift`) with its physics model's mass, and the role donor's record (Halo
1's vehicle of its role and type, else `donors.vehicle.type<N>`) gives the `vehicle`, `unit`,
materials and player words whole and each point's tuning
(`h1_contract::physics::entry::from_halo2_points`,
`h1_sim::drive_facets::make_entry`). The vehicle carries the mark and the
datum as a converted one does. `h1_sim::register` and
`boot::install_tag_definitions` register both halves, so every build
assembles the level alike.

| Gone | Where |
|---|---|
| The counterpart's drive, gears beyond two, friction and hover points, control, the phantom box and spheres, wheel shapes and point nodes (`DRIVE_SPANS`, `copy_drive`, `copy_point_tuning`, `drive_from_halo_1`, `write_vehicle_phantom`, `member_wheel_shapes`, `marker_nodes`); the level build's refit writes the drive, points, phantom and powered seats from the vehicle's own points instead | `crates/games/h1-objects/src/rebuild.rs` |
| The gravity patches (a ratio, a source constant, a speed factor, the scaled landing, jump and projectile words) | `rebuild.rs`, `arsenal.rs` |
| The powered points and the root-node forcing of points | `crates/games/h1-objects/src/convert.rs` |

| Kept | Why |
|---|---|
| The seat counterpart (`SEAT_COUNTERPARTS`, `seat_counterpart`, `RETAIL_VEHICLES`) | a seat's prompt, HUD, AI role, built-in gunner and entry speed come from the counterpart's seat; nothing else of it is copied |
| Two coasting gears for a wheeled or tread vehicle (`VEHI_GEARS`) | Halo 2's update reads gear 0 or 1 (`0xef40d`, `0xf152c`) when the type control is a named gap |
| A marker per powered mass point, on node 0 (`powered_markers`) | the converted graph's suspension names it (`GraphOptions::mass_point_markers`) |
| Scripted flight tuning (`scripted_flight`) | recorded controls of a scripted flier play through Halo 2's flying update until slice 12 |
| Every collision node in the Havok body, wheel and tread nodes cut at the hull's lowest point (`convert::wheel_nodes`, `held_wheels`) | object contacts are Havok's ("Havok interplay"), and on Halo 2's update the springs hold the hull clear of the ground: a whole wheel would spawn in the ground and Havok would throw the vehicle |

## Rules and limits

- The step never calls Halo 2's vehicle type physics, contact solver or
  biped movement for a Halo 1 object, and never falls back to them. A unit
  it cannot run (an unknown type word) is a named converter error for that
  unit.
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

All **E** are read with `h2 disasm` and `h2 graph` on Halo 1's `default.xbe` (`h2 extract-xbe disc/halo1.iso <out>`; `h2 analyze --functions`). The address table (type definitions, vehicle and biped routines, physics entry, collision queries, cells): [reference](notes/2026-12-05-h1-physics-reference.md#evidence).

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
- Whether the converted body's wheels and hull stop touching the structure
  with the contact filter in place (needs a run on b30's Pelican landing;
  the `havok.contacts` against a fixed body should be empty).
- Whether a pair-level filter (no agent, no per-tick re-add) is worth
  having over the listener's reject
  ([havok-runtime.md](../../engine/sim-havok/havok-runtime.md), "Keeping a
  body off the structure").
- Whether ramming damage in `0x846e0` ports cleanly beside Halo 2's contact
  response.

## Related

- [sim-rewrite.md](../../engine/sim-rewrite.md), [sim-world-design.md](../../engine/sim-world/sim-world-design.md) (the schedule, stores, `World::save`)
- [object-update-bodies-units.md](../../engine/sim-objects/object-update-bodies-units.md) (the Halo 2 updates this branches from)
- [collision-queries.md](../../engine/sim-collision/collision-queries.md), [havok-world-design.md](../../engine/havok-world-design.md)
- [rebuild-vehicles.md](objects/rebuild-vehicles.md), [rebuild.md](notes/rebuild.md), [asset-store.md](asset-store.md)
- [h1-shaders.md](../../engine/native-render/h1-shaders.md) (the same as-is route and oracle, for shaders)

## Slices

Each slice is one lane. A port slice starts only when the oracle level it
names passes on the owner's disc for the routine it ports. Accept is the
oracle level or test named, plus `cargo xtask test -p <crates>`.

| # | Slice | Ports and accept | Needs | State |
|---|---|---|---|---|
| 1 | Oracle rig | `tests/oracle/`, the turret drop twice bit-identical | - | built |
| 2 | Oracle cases and census | scripted control per type and biped entry; a census of every disc `vehi` (type, radius sign, point counts) and `bipd` flags; a dated note confirming each **S** role | 1 | built: census and one control case per vehicle type (`tests/h1_census.rs`, `tests/h1_oracle_control.rs`), type names confirmed ([census](notes/2026-12-06-h1-physics-census.md)); the biped cases and the stage roles are open |
| 3 | Layouts and store entry | `h1-contract` readers; the `h1mv` entry beside the converted vehicle or biped (`to_store.rs`); round trip keeps every byte, an unknown type is a named error | - | built |
| 4 | System shell and state | `h1mv` lookup at creation, per-object state, `Store`, `World` trait, two branches calling an empty step; save round trip byte-equal, Halo 2 objects unchanged | - | built: `H1Store` (section kind `h1_sim::store::KIND`), the lookup and the registered step |
| 4b | Movement model | built: the sandbox `movement` field, the per-match `MovementModel` and the one dispatch in `sim-objects` (`movement.rs`, the registered `MovementStep` of `h3-sim` takes the Halo 3 route, `steps.rs`; `h1-sim` registers the Halo 1 one, `h1_sim::seam`), the gap (logged once per definition, listed by `movement::gaps`); open: the rules capability binding, the gap's `check.run` row, identity from the `H2TG` source-format marker (the `obje +0xa4`/`+0xa8` mark stays until the Halo 1 coordinator removes it) | 4 | built in part |
| 5 | Collision adapter | `queries/{features,liquid}.rs`, the game `World`, the Halo 2 material table; agrees with `trace` on sampled disc points | 4 | built: walk, features, tests, the sweep (`0x864c0` over `0x85d10`, `0x85a00`, `0x85720`; `World::sweep`), the height half of `0x851e0`, `World` and table (`sim-collision/src/queries/{features,liquid}.rs`, `h1-sim/src/{features,structure}.rs`, `h1-contract/src/physics/h2_materials.rs`); disc checks `tests/h1_structure_disc.rs` (features against the BSP vector test on three maps) and h1-convert `tests/h2_materials_disc.rs` (every disc global material maps or is a named no-type) pass |
| 6 | Mass point forces | `0x81900`, `0x83970`, `0x82380`; oracle level 1 on three disc vehicles | 1, 3, 4 | built: `h1_sim::physics` (`frame.rs` `0x81900`, `forces.rs` `0x83970` with `0x80f80`, `0xb1050`, `0x12360`, `ground.rs` `0x82380`, `matrix.rs` `0xb5ea0`, `0xb5b40`, `0xb5f60`, `record.rs` the `0x130`-byte record); level 1 cases in `tests/h1_oracle_kernels.rs` (turret, warthog, ghost) pass bit for bit on the disc |
| 7 | Integrate and sweep | `0x81b90` (integrate through the inertia matrices, `0x81070`, `0xb64a0`, `0xb5780`, `0xb5aa0`, `0xb5710`; up to four passes of a ray per mass point, `0x1721b0` flags `0xc0a1`; place, `0x8eb90`), the queued force cells of `0x84d40`, `0x84c00` with no other object; oracle level 2 | 5, 6 | built: `h1_sim::physics` (`integrate.rs` `0x81b90` with `0x81070`, `0x11120`, `0xb6090`, `0xb5e40`; `matrix.rs` `0xb64a0`, `0xb5780`, `0xb5aa0`, `0xb5710`; `entry.rs` `0x84d40` with the queued cells and `0x84c00` changing nothing with no other object); level 2 cases in `tests/h1_oracle_entry.rs` |
| 7b | Single routine | `0x824b0` for a positive `phys` radius (with `0xb68b0`, `0xb11a0`); the converter takes those vehicles; oracle level 2 on the pelican, the dropship and the lifepod | 6, 7 | built: `h1_sim::physics::single`, unit cases in `src/physics/tests.rs`, level 2 cases in `tests/h1_oracle_entry.rs` (`h1_oracle_entry_single_*`), not yet run on the disc |
| 8 | Vehicle shell, turret, Havok hand-off | head and tail of `0x39450`, type 6, velocity hand-off, reconcile; oracle level 3 turret, and a headless `h2 serve` with a Halo 1 turret and a Halo 2 crate resting on it for 600 ticks (`h2 agent` `world.object`) | 7 | built: `h1_sim::vehicle` (head, tail, `vehicle::ramp` `0x80c10`, `0x80e10`, `0x80bb0`, `0x80d00`, `0x80e80`, the turret), `h1_sim::reconcile`, the seam's store and host calls (`StepHost` `definition`, `with_tags`, `body`, `set_body`, `control`, `with_structure`, `note_gap`; `VehicleHost` `step_tags`, `step_structure`, `step_velocity`); level 3 cases in `tests/h1_oracle_vehicle.rs`, not yet run on the disc; the live structure view (`sim_bridge::step_structure`); the 600-tick serve check `scripts/agent-drive h1-turret-crate-check`, not yet run |
| 9 | Wheeled | `0x391c0`; top speed, acceleration, braking, turning circle, slope, flip and land | 8 | built: `h1_sim::vehicle::wheeled` (`0x391c0`: the travel `+0x438` with `fmod` `0x180ada`, the two powered inputs, the physics entry), the travel in `VehicleState::travel`; unit cases in `src/vehicle/tests.rs`, level 3 cases `h1_oracle_vehicle_warthog_*` in `tests/h1_oracle_vehicle.rs`, not yet run on the disc. The Xbox disc's only wheeled vehicle is the warthog (and `b30_falling_box` on its `phys`); the rocket warthog is not on it. Slope has no level 3 case: the cases drive on level ground (the rig's plane takes any normal) |
| 10 | Tread | `0x392e0`; top speed, turn in place, slope, braking | 8 | built: `h1_sim::vehicle::tread` (`0x392e0`: the two treads' speeds, their travel `+0x43c`, `+0x440` with `fmod` `0x180ada`, the two powered inputs, the physics entry), the travel in `VehicleState::travel` (store section version 8); unit cases in `src/vehicle/tread/tests.rs`, level 3 cases `h1_oracle_vehicle_scorpion_*` in `tests/h1_oracle_vehicle_tread.rs` (at rest, full throttle, turning nearly in place, braking, a slope), not yet run on the disc. The head's turn for a tank (`0x3987d`) is slice 8's |
| 11 | Hover | `0x37ff0`; hover height on plane, step and water, top speed, strafe, turning circle, flip and land | 8 | built: `h1_sim::vehicle::hover` (`0x37ff0` with `0xb5cf0`, `0x119f0`; the hover word `+0x444` saved in `VehicleState::hover`; the thrusters `0x36d20` in `h1_sim::vehicle::thrusters`); unit cases in `src/vehicle/hover/tests.rs`, level 3 cases in `tests/h1_oracle_vehicle_hover.rs` (`h1_oracle_vehicle_ghost_*`: at rest, full throttle and brake, turns, strafes, upside down), not yet run on the disc; the hover height over a step and on water are parity cases (slice 18) |
| 12 | Flying | `0x38ac0`, `0x37f80`, `0x37760`, `0x37ab0`, ceiling, `0x38e90` if type 2 exists; climb rate, ceiling, cruise, bank, landing | 8 | built: `h1_sim::vehicle::plane` (`0x38ac0`), `h1_sim::vehicle::flying` (`0x37f80`, `0x37760`, `0x37ab0`), the plane's thrusters `0x37080` and the flier's `0x36d20` in `h1_sim::vehicle::thrusters`, and their shared routines `h1_sim::vehicle::flight`; the flight word `+0x448` in `VehicleState::flight`, `Control::ai` from the unit's actor; the ceiling is the step's tail (slice 8); no disc vehicle has type 2, so `0x38e90` is not ported. Unit cases in `src/vehicle/flight/tests.rs` and `src/vehicle/flying/tests.rs`, the type cases of `tests/h1_oracle_control.rs` compared against the port, level 3 cases in `tests/h1_oracle_vehicle_flying.rs` (`h1_oracle_vehicle_flying_*`: the banshee at rest, climbing, banking, landing and AI-flown; the lifepod, lifepod_entry and banshee_oldplayback; the pelican hovering, cruising and held; the dropship and the fighterbomber), not yet run on the disc |
| 13 | Biped movement and jump | `0x478d0`, `0x48090`, `0x4b170`; oracle level 4, move stubbed to a free plane | 2, 3, 4 | built: `h1_sim::biped` (`orient.rs` `0x478d0`, `facing.rs` `0x48090` with its flying head `0x480e0` and `0x3d320`, `jump.rs` `0x4b170`, the head of `0x4c980`, `step` with the `Stages` of slices 14 and 15, `H1Store::step_biped`); unit cases in `src/biped/tests.rs`, level 4 cases in `tests/h1_oracle_biped.rs` (`h1_oracle_biped_flying_sentinel_turns_and_banks` the flying facing), not yet run on the disc |
| 14 | Biped move and slide | `0x4b9d0` (with its throttle to a velocity, the branch at `0x4bc90`), `0x49600`, as `Stages::physics`; jump arc, step, slope, wall slide, slope limit | 13, 5 | built: `drive.rs` the head of `0x4b9d0`, `walk.rs` the target of `0x49600`, `Walk` as `Stages::physics`, `host.rs` the host's `Frame`; unit cases in `src/biped/tests.rs`, `collide.rs` `0x172bf0` and `0x170c10`, the rest of `0x49600` in `walk.rs` (edge walk, ground pick, riding, out, the flying target `0x47e60`), the writeback in `drive.rs` and its callees in `land.rs`; the target's oracle cases in `tests/h1_oracle_walk.rs` and the whole move's in `tests/h1_oracle_move.rs`, not yet run on the disc |
| 15 | Biped fall, thrown, riding, ground fit | `0x4b580`, seat branch (`Stages::seated`), `0x4a9f0`, `0x48e10`, `0x4b000`, `0x4b3a0`, `0x4b410` (`Stages::after`), the host's unit words (`Frame`) and animation answer (`Stages::animation`), Havok character contact intake; a biped in each seat of a wheeled vehicle through a turn | 14 | built: `after.rs` (the after stages), `seated.rs` (the seat branch), `land.rs` (`0x47520`, `0x4b330`, `0x4b720`, `0x4b820`), the host intake (`host.rs`, `seam.rs`: `Frame`, `Live`, the requests, the kept words), the grenade release (`grenade.rs`, `0x40320`, through `sim_grenade::release`); unit cases in `src/biped/after/tests.rs`, `src/biped/land.rs`, `src/grenade/tests.rs`, `src/tests.rs`, oracle cases `tests/h1_oracle_after.rs`, `tests/h1_oracle_grenade.rs`, not yet run on the disc; the seat-through-a-turn check is a live one |
| 16 | Converter switch and gravity | `rebuild.rs`, `convert.rs`, `arsenal.rs`, `h1-sim/src/gravity.rs`; headless boot of a converted level with each vehicle type logs no fault | 8, 14 | built: `sim_objects::gravity` and `h1_sim::gravity`, no drive in the converted `vehi`, a unit the step cannot run fails (`Converter::unit`); the headless boot has not run |
| 17 | Animation outputs | suspension, wheel spin, function values, aim; `model.render` of a wheeled vehicle at rest and compressed | 9 to 12, 15 | built for vehicles: the tail `h1_sim::vehicle::tail` (`0x37330`, `0x369f0`, `0x37520`, `0x35630`, `0x36870`), the thrusters `h1_sim::vehicle::thrusters` (`0x36d20`, `0xb5350`, `0xb8840`), the export `h1_sim::vehicle::export` (`0x35a70`), the plane's thrusters `0x37080`, the pose words `h1_sim::vehicle::pose` (`0x36500`) as `StepEvent::Pose` with the converter's divisors (`rebuild::VEHI_POSE_WORDS`), the outputs table `h1_sim::outputs`; unit cases in `src/vehicle/{tail,export,thrusters}/tests.rs` and `pose_words_follow_halo_1s_vehicle_pose`, level 3 cases `h1_oracle_vehicle_tail_*` in `tests/h1_oracle_vehicle_tail.rs`, not yet run on the disc; the biped's aim is the unit's (`Motion::aim`, Halo 2's unit update over the step's facing; `host::tests::the_frame_takes_the_units_aim_not_the_desired_one`); open: the `model.render` check |
| 18 | Parity checks | [Capture, oracle replay and curve comparison](../h1-runtime/parity.md#movement-curves) | 16 | tooling, live comparisons open |
| 19 | Deletions and docs | everything in "What is deleted"; `git grep -n 'DRIVE_COUNTERPARTS\|GRAVITY_RATIO' -- crates` empty | 16, 18 | built with slice 16 |

## What's left

Every type control but the boat's is ported (no disc vehicle has type 2), and the biped step
runs through the seam (`crates/games/h1-sim/src/seam.rs`). The live faults below come from the
Blood Gulch play test, where every biped ran the Halo 2 update.

| Item | State | Where |
|---|---|---|
| Slice 5's sweep test `0x864c0` (earliest `t` over the features facing the motion; per feature `0x85d10`, `0x85a00`, `0x85720`), a cylinder feature with a height (`0x851e0` from `0x8527d`, a named gap), the disc check against the BSP's vector test, and the Halo 2 material keywords checked against a disc `matg` | open | `crates/games/h1-sim/src/features.rs`, `crates/games/h1-contract/src/physics/h2_materials.rs` |
| Oracle level 2 run on the disc: `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_entry)'` | open | slice 7 |
| Oracle level 3 run on the disc: `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle)'` | open | slices 8 to 11 |
| The wheeled and tread controls write only the ground friction scale of their two inputs; the other six (`+0x04..+0x18`) are the vehicle update's stack. The warthog's and scorpion's powered points read only the ground friction (flags `0x1`), so the port's 0 changes nothing on the disc; a converted wheeled or tread `phys` with another powered flag would read Halo 1's stack | open | `crates/games/h1-sim/src/vehicle/wheeled.rs`, `tread.rs` |
| The 600-tick serve check of slice 8 (a Halo 1 turret with a Halo 2 crate on it): `scripts/agent-drive h1-turret-crate-check` with `H2_DISC`, `H2_IMAGE`, `H2_DATA` (a level with the turret, `--level a50` by default) after `h2 import halo1`; not run yet. It also answers whether the reconcile's tolerance (1/64, a dot of 0.9998) holds a body at rest against the host's gravity and contacts. A level imported before `LEVEL_CONVERTER` 22 reads no vehicle floor or ceiling until `h2 import halo1` converts it again | open | `scripts/agentdrive/turret.go`, `crates/games/h1-sim/src/reconcile.rs` |
| The thruster ray and surface normal give the effect its incident, normal and reflected directions. The effect has no separate midpoint location. | open | `crates/games/h1-sim/src/vehicle/thrusters.rs` |
| The thrusters' generator seed is kept per vehicle in the store; Halo 1's is one global (`0x2e364c`) seeded from the clock and drawn by every caller, so no two runs agree on the directions | open: by design | `crates/games/h1-sim/src/vehicle/thrusters.rs` |
| A stepped vehicle's contact holds sit at the point Halo 1's step names, not at a friction point's contact (`0x227af0`); its loops sound at the vehicle (owner type 1, no node), where Halo 2's sound at the hold's entry. An effect whose vehicle is deleted mid-contact is destroyed only when another stepped vehicle's step finds it stale. The function exports' contact mean (`+0x3fc`, the mean of Halo 2's contact records) stays at rest: Halo 1's step has no contact records of that kind | open | `sim_vehicle::step_material_effect`, `vehicle::pose` |
| The suspension writes at most 8 bytes (`+0x44c..+0x454`); Halo 1 bounds its index by nothing and a graph with more entries writes past them | open | `crates/games/h1-sim/src/vehicle/tail.rs` |
| `Control::ai` (no fixed gun pitch on the staged fighter) is set from Halo 2's unit actor (`UnitPart::ACTOR`); that Halo 2 fills it for an AI-driven vehicle as Halo 1's `+0x1a4` is **S** | unverified | `crates/engine/sim-objects/src/vehicle.rs` |
| Oracle level 3 for the flying types run on the disc: `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_vehicle_flying)'` | open | slice 12 |
| Driver and gunner power come from `vehicle::seat_power` and occupancy. The oracle curve assumes a settled driver at full power or an empty flipped vehicle | live check open | `h1_sim::seam::tick` |
| The pose's suspension bytes drop the entries the converter drops by animation and mass point; one whose animation index passes the graph's count is dropped by the converter but kept by the step, which cannot see the count (**S**: no disc graph has one) | unverified | `h1_sim::vehicle::pose` |
| The throttle weight reversing and the velocity weight are Halo 2's, not Halo 1's ("Outputs to animation and effects"); no disc graph names either slot | open: by design | `h1_sim::vehicle::pose` |
| Oracle level 3 for the tail and the slice 17 `model.render` of a wheeled vehicle at rest and compressed | open | slice 17 |
| `MovementLifetime` drains `ObjectDeleted` at tick end by full handle. `H1Store::remove` clears motion, landing, exports and reconcile notes. Killing a unit alone leaves its body alive | runtime check open | `h1-runtime/src/h1_registration.rs`, `h1-sim/src/store.rs` |
| Halo 1 gravity on a Havok body (a dropped weapon, a crate) and in the biped's probe and carry | open | "Gravity", `crates/engine/sim-objects/src/gravity.rs` |
| Slice 18 | live curves, independent landing reference and renderer check open | "Parity cases" |
| `0x81b90` skips the sweep and places the object at its moved pose when the byte `0x2e360c` is set; the byte is in the image's zeroed data and no instruction names it but the read at `0x81d19` (a debug global, **S**), so the port has no such branch | unverified | `crates/games/h1-sim/src/physics/integrate.rs` |
| The object flag bits `0x81b90` writes (`+0x04` bits 1 to 5: ground, water twice, submerged, rest) are returned as `Motion::flags` and kept in `H1Object::flags`; the vehicle step reads the rest bit (`0x39a49`, `0x3997d`); `0x84c00`'s rest test of another vehicle is Havok's, and the names are **S** | open: names | `crates/games/h1-sim/src/physics/integrate.rs` |
| `0x171f10` takes the feature radius and height as its own arguments 4 and 5; `World::gather` has one radius (the ground probe passes the point's radius for both) | open | `crates/games/h1-sim/src/world.rs`, slice 7 (`0x846e0`, `0x172940`) |
| Halo 1's water depth adds the fog tag's `+0x74` (no Halo 2 counterpart) and answers +FLT_MAX for water with no plane; `World::water_depth` answers `None` for both no water and no plane | open | `crates/engine/sim-collision/src/queries/liquid.rs` |
| Halo 1's object-against-object routines: `0x84c00` gathers nearby objects (`0x8d320`) and pairs the vehicle's mass points with another vehicle's (`0x81160`) or with a biped (`0x846e0`, the ramming damage); these contacts are Havok's, so the port runs `0x84c00` with no other object, and ramming damage needs its own slice | open | "Havok interplay" |
| Object creation (`engine::sim_objects::object_new`, a register-level port) has no native seam to call `H1Store::create` from: the step binds the live definition on use (`bind_object`, `H1Store::bind_cached`, `bind_definition`) | open | `crates/games/h1-sim/src/seam.rs` |
| What Halo 1's updates return: a step that runs answers `true` for the Halo 2 caller. The vehicle update `0x39450` answers 1 on every path: each exit of its tail sets `al` to 1 (`0x39cca`, `0x39cec`), and the parent and no-`phys` exits jump to that tail (`0x394b9`); the biped update `0x4c980` answers 1 on both exits (`0x4cd19`, `0x4cd29`) | built | `crates/games/h1-sim/src/biped/mod.rs` |
| The biped host intake: the registered step (`h1_sim::seam`, `biped_tick`) reads the store and the entry, the host's `Motion` as the `Frame` (`h1_sim::host::frame`: pose, velocity a tick, throttle, desired facing, the unit's aim, crouch, jump and melee requests as control bits 0, 1 and 7, the animation state, crouch, stun, player and its speed, the animation's root motion), the globals from the entry's `player` part (`h1_sim::host::globals`), steps over the structure the biped host lends (`BipedHost::step_structure`) and writes back position (`Motion::placed`), velocity, forward, up, crouch and the ground normal; Halo 2's facing update does not run (`MovementStep::owns_facing`). The host's stages are `h1_sim::host::Live`: `0x41b40` answers no launch (a player's jump is the stand's held jump; only an actor's leap launches there), the melee press starts Halo 1's timer on Halo 2's melee action and retimes the action; the animation state `+0x257` is the combat stance's by the crouch request; a seated biped is placed by the host's seat update, which does not call the step; the unit's Halo 1 flag words, the animation byte `+0x253`, the actors and limp take `Frame`'s defaults | built | `crates/games/h1-sim/src/host.rs`, `crates/games/h1-sim/src/seam.rs`, `crates/engine/sim-objects/src/biped/step_host.rs` |
| The biped move after its target: the collide part `0x172bf0` (`0x171f10`, then `0x170c10` with `0x864c0`, `0xb1680`, `0x1709d0`, `0xb2d80`, `0x170980`), the ground pick, the riding part, the out part with a player's head probe, and `0x4b9d0`'s writeback (`0x47520`, `0x4b330`, `0x4b720`, `0x4b820` ported; the cluster reconnect `0x8c9d0`, `0x8e970` and the ride's attach `0x40ef0` are the host's). The record owners are Havok's objects, so the structure world answers `World::object` with none and the riding words stay -1; the writeback's words are kept in `state::Kept` | built | `crates/games/h1-sim/src/biped/walk.rs`, `collide.rs`, `drive.rs`, `land.rs` |
| `0x4b9d0`'s refusals on the way to the move: a biped with no readable `bipd` (`drive::NO_TAG`, an entry `h2 import halo1` did not write), an actor's fall test (`drive::ACTOR`: a live Halo 1 biped has no Halo 1 actor) | by design | `crates/games/h1-sim/src/biped/drive.rs` |
| A flying biped's facing: the head of `0x48090` (`0x480e0` to `0x483cf`) and `0x3d320`; the sentinel, monitor, engineer and the dropship's gun; oracle case not yet run on the disc | built | `crates/games/h1-sim/src/biped/facing.rs` |
| Oracle level 4 run on the disc: `cargo xtask test -p h1-sim --disc -E 'test(h1_oracle_biped)'`; its `acos` (`0x1d05c`) is `sim-core`'s model of Halo 2's CRT routine, the same shape in Halo 1's (**S** until the limp case passes) | open | slice 13 |
| The `materials` terrain words are zero on 31 of the 32 rows (ice holds 0.125): `0x83970` applies a row's scale only when it is positive (`0x83d0c` to `0x83dc5`), so a zero leaves the `phys` word unscaled, and the friction scale only for a body of at most 7500 mass (`0x1f1054`) | built | `crates/games/h1-sim/src/physics/forces.rs` |
| "A save without it starts Halo 1 objects at rest": `World::restore_into` refuses a save that lacks a held store's section (`MissingSection`), so a world holding `H1Store` takes no older save | open | `crates/engine/sim-world/src/lib.rs`, `crates/games/h1-sim/src/store.rs` |
| Seven vehicles have a positive `phys` radius (every type 3: pelican, c_dropship, fighterbomber; lifepod, lifepod_entry, banshee_oldplayback): `0x824b0` is ported and they get their `h1mv` entry; its oracle cases and those of their type controls (`0x38ac0`, `0x37760`) have not run on the disc | open: oracle run | [census](notes/2026-12-06-h1-physics-census.md), `crates/games/h1-sim/src/physics/single.rs` |
| The mark's pair at `obje +0xa4`: no Halo 2 reader of it is known (the block is empty on every disc object), but none is ruled out by the executable either. Our object decoder (`tags::object`, which the native renderer's preload uses) reads the pair as the mark and the entry datum, not a block, and refuses a datum with no mark or a mark naming no tag ([objects.md](../../formats/tags/objects.md)) | unverified | `crates/games/h1-contract/src/physics/entry.rs`; a boot of a converted level with marked units |
| An `h1mv` entry's inputs hash does not count `matg` (it is not a tag the unit references); the terrain words are identical on every disc map | open | `inputs_for`, `crates/games/h1-objects/src/to_store.rs` |
| Scorpion and Ghost draw partly depending on view angle | being fixed | the vehicle render path |
| Ghost seat has no entry marker, so entry is the vehicle origin with Halo 2's 60 degree and 1.25 m limits (Halo 1 boards from the side) | open | the converted `vehi` seats, `crates/games/h1-objects/src/rebuild.rs`; Halo 2 entry test in `sim-objects` |
| Weapons lie detached in the world while their unit is seated | open | `sim-objects` unit and seat update |
| Island solve falls back to the lifted entry when "the LIFO block does not fit" | open | `Fallback::Overflow` in `crates/engine/sim-havok/src/island_solve.rs` |
| Every **S** role and the x87 control word of the running game | unverified | "Not verified" |
