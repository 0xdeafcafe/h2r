# Halo 1 objects: building Halo 2 tags, reference

Reference for [objects-build](../objects-build.md). Commit 6cfb99a77e.

Evidence labels as on [objects.md](../objects.md). Moved from the design page on 2026-12-05: Halo 2 offsets, engine addresses, per-map figures and test names. Reproduce with the tests named in each section (`crates/games/h1-objects/tests/`).

## Building Halo 2 tags (Design)

### Vehicles

**Where a vehicle meets the ground** (`vehicle_ground_disc.rs`):

| Item | Fact | Rule |
|---|---|---|
| Bounding sphere | H1 centres every sphere on its origin (`obje +0x08` zero) and its origin is where wheels or hull touch the floor (Blood Gulch placements sit 1 mm above). H2 lights from the centre (`0x000d1850` passes `obj +0x30` to `0x000d2a50`: a ray from 0.01 above it, 10 units down, `0x004406e4`, `0x0045dc70`) and finds the cluster from it, then from the origin (`0x000b8600`: `obj +0x40`, then `obj +0x64`). With neither in a cluster the object is outside the map (`obj +4` bit 18) and the player's action search (`0x00151110`) never offers it. Retail has no general rule: the warthog's centre is 0.29 above its origin, the ghost, banshee, scorpion keep theirs on it, the wraith's is 3 cm under its model | a rebuilt sphere is the model's: the middle of the box round every vertex, reaching the farthest (`rebuild::model_sphere`) |
| Entry facing | `0x000c9040` admits a rider only when the entry marker's forward points back at the rider's eye within the seat's `+0x9c`. Retail markers face out of their door (warthog `driver_enter` (0.15, 0.85, 0.5)); H1's `driver enter` faces the vehicle's forward, so a rider square beside the door was refused | rebuilt seats hold pi (`rebuild::SEAT_ENTRY_FACING`), as retail turrets do |
| Spawn height | the ghost's hull reaches 0.143 below its origin: H1's hover points lifted it from inside the floor, H2 left it there | the sandbox raises each vehicle spawn by how far its model reaches below the origin (`h1_convert::convert::halo1::vehicle_depth`) |

**The Blood Gulch ghost.** The converted `mode` keeps `__base` and
`~damaged` permutations in that order; the `hlmt` has no variants and no
damage sections (`hlmt +0x60` empty). With no variant, `object_new`'s
region setup draws among every `hlmt` permutation whose flags bit 0 is
clear (E: `0x0016d280`, candidates at `0x0016d575`, the draw
`0x0016dce0`; [objects.md](../../../../formats/tags/objects.md)), so the
converter sets bit 0 on each permutation Halo 1 keeps out of its random
pick: flags bit 0 or a name beginning `~` (`convert::not_random`). Without
it about half the ghosts spawned showing `~damaged`. The permutation
update `0x0016d660` gathers candidates only from the object's variant
(`0x0016dad0` through `hlmt +0x54`), so it never changes them.

At rest the ghost lies on its hull as in Halo 1: its `phmo`
is Halo 1's collision with Halo 1's `phys` mass, and neither shape hovers
without a driver. Driven, a hover point whose marker is on any node but the
root lifts nothing, and every friction and hover marker of every retail
vehicle is on node 0, so every powered point's marker is
(`vehicle_rebuild_disc::every_powered_point_rides_the_root_node`). Hover
points match the retail ghost's within 0.06. Game-run figures:
[notes/objects.md](../../notes/objects.md).

**Lifepod engine audio.** The a30 entry pod attaches the Halo 1
`sound\sfx\vehicles\lifeboat` loop. Its marker is empty and its primary
scale zero; the rebuilt attachment names that level's converted loop, whose
track plays `lifeboat_entry`. Other lifepods have no source engine
attachment. The campaign disc test compares the ordered loop attachments of
converted vehicles with their source and checks a30's pod
([sounds.md](../../assets/sounds.md#campaign-loops-and-cache-slots-built)).

### Native pickups and scripted props

`h1_objects::convert_powerups` builds Halo 1's overshield, active camouflage
and health pack as fresh `eqip` and model chains from the source's bounding
sphere, pickup time, model, collision, pickup sound and effects. The paired
retail `eqip`s on `shared` and `single_player_shared` give the item sort
word and powerup fields (V). Overshield is type 2, 60 s; camouflage type 3,
45 s; health type 5 with a positive time. Halo 2's pickup routine reads
them at `0x00151eff`, `0x00151f3e` and dispatches shield `0x00151f4b`,
health `0x00151f6a`, camouflage `0x00151f85` (E). The multiplayer
conversion rebuilds the collections in both settings
([multiplayer.md](../../multiplayer/multiplayer.md#what-isnt-placed-and-why)).

`h1_objects::scripted_props` and the campaign placement writer:

| Prop | Build |
|---|---|
| b30's seven boxes | dynamic `bloc`s with the H1 storage crate's model and collision; bounds from the model, shape and inertia from the collision hull (H1's vehicle `phys` gives mass; radius is zero). H2's `crate_space` on 05a is a dynamic `bloc` with one object-space body (V) |
| a10's Halo ring | a `scen`, as in H2's 00a; ring and boxes keep scenario names, transforms and script-controlled creation |
| a10's cryotube and chairs | stationary vehicle type 6 and seats (scripts call `unit_enter_vehicle` or `vehicle_load_magic`, V); collision bodies follow the model's nodes, including the cryotube door |
| a10's fighter-bomber | type 3 aircraft for `recording_play`; its `phys` has 18 mass-point spheres forming one native compound body, mass, centre and inertia from H1 |
| lifepods | flying pods use H1's type 5, model, collision, seats, flight rates; where H1 supplies `phys` (plain pod, a30 entry pod) the collision-derived body keeps its mass, centre and inertia; the flight hook applies H1's positive-radius controller (`0x37760`) when the source has two powered groups. The docked pod keeps its stationary body and lights. a30's entry pod attaches its `lifeboat` loop with the source track samples (`h1_assets::sounds::looping`) and its reentry fire through the native `effe` on `burn`; plain and docked pods carry no engine loop (V). Checks: `vehicle_rebuild_disc`, `h1-campaign/tests/disc.rs` |

### Functions and what they scale

| Case | Halo 1 | Halo 2 | Test or state |
|---|---|---|---|
| Weapon source 6 (ready) | constant 1.0 (`0x000becae`, `0x001f0a78`), table `0x000bef24` | `one`; H2's `ready` (`0x000ff7e8`) tests a flag (`0x0010cf50`) and is 0 when not ready | `weapon_sources_6_15_and_16_import_the_names_that_compute_the_same_number` |
| Weapon sources 15, 16 (primary, secondary firing) | barrel value at `+0x220 + 0x24*barrel` if game tick minus `+0x278` is at most 1, else 0 (`0x000bee8a`) | `primary_firing`, `secondary_firing` (`0x000ff9c8`, same on `+0x1b4 + 0x34*barrel` and `+0x248`; ticks stored in the fire routines `0x000c0747`, `0x00103537`); bounded 0 to 1 (`0x000ffc16`), H1 leaves bounds to the function | names checked by `weapon_import_names` |
| Weapon sources 17, 18 (Halo PC's primary, secondary firing on; the flamethrower's stream and `fire_ft` loop) | not in the Xbox table (it ends at 16). `haloce.exe` is not at hand; a public Halo CE reimplementation reads its export switch (`0x004c5577`) as the trigger's rate of fire while the magazine has rounds and the weapon is neither overheated nor reloading, else 0. Names from the MCC CE weapon layout | `primary_rate_of_fire`, `secondary_rate_of_fire` (barrel `+0x1b4 + 0x34*barrel`, `0x000ffafd`, `0x000ffb36`). H2's handler has no gated name: `primary_firing` is 0 on ticks without a shot (the flamethrower fires 12 a second, so one tick in five, and a looping sound at 0 is off) and `primary_trigger_down` (`+0x16e` bit 1, set from the controls at `0x00100472`) is the held button. Not carried: the out-of-rounds, overheat and reload gate | `halo_pc_weapon_sources_17_and_18_import_the_rate_of_fire` |
| Weapon source 9 (overheated) | | no proven H2 name | stays an error |
| Object source 0 | not read by the evaluators (`0x0008b630`, `0x0008b686`, weapon `0x000bec8a`): the slot keeps its value, 0, because the datum is zero-filled at creation (`0x0008b880`, `0x0008b8df`) and H1's XBE has no script call setting a function variable | `zero` (`0x000babb5`); the hunter's two lights and the Monitor's and Sentinel's loops stay at 0 (`functions::input_import`) | `a_source_0_input_imports_zero` |
| Wave of two steps | `floor(steps * v) * step_scale` (`0x0008bed2..0x0008beff`; `0x00019e7b` floors; step scale `+0x140` is 1 on every retail two-step function) | a periodic blob set rising by 2 over one ulp of `w` below 0.5 (`min = -2^25 + 2`, `max = 2^25 + 4`): 0 below `w = 0.5`, 1 from there; carries a30's holo control indicator and c10's eight jitter lights | `a_wave_of_two_steps_is_a_square_wave_on_the_same_wave`; two steps of another step scale or bounds are carried (`functions::carry`) |
| Wave of three or more steps, not scaled by an input | the same floor: level `V_j = clip(j * step_scale)` from the first f32 `w` with `steps * w >= j` (the product exact). a10's command display output A: a slide of period 2 s in eleven steps of 0.1, clip 0 to 1 | a chain of one-step periodic exports (`functions::stepped_wave`): each a periodic set rising from at most 0 to at least 1 between the two floats at its edge (`step_set`, `max - min` a power of two), mapped onto `[a_r, 1]`, its `scale_by` (`obje +0x64` element `+0x1c`, `0x000baa37`) naming the next (`step_link_name`: `a_out_step_1`, ...). `0x000ba8c0` multiplies each by the next's value, innermost first, so below edge `r` the value is `a_r * a_(r+1) * ...`; `chain_factors` picks each `a` so the f32 products are the levels exactly. Only clip to 0 to 1 with no result scale and a top level of 1; at most `MAX_STEP_CHAIN` (12) exports, inside the native evaluator's depth of 16 | `a_wave_of_many_steps_is_a_chain_of_one_step_exports`, `a_step_chain_is_exact_at_its_edges`; steps of a wave scaled by an input (a50's holo sphere: six of 0.2 on a wave times power, so the edges move with the power; the sniper's 9), of a non-wave, a sawtooth count (small doors) and add (`0x0008bf29`) are carried (`functions::carry`) |
| Function nothing moves | the evaluator (`0x0008bdb9..0x0008c06b`) on constants: input source 0 reads 0, an earlier output that is itself constant is read by `add` and scale-result-by, a sawtooth wrap of 0 is 0, a map-to table maps 0 to 0 and 1 to 1 (`0x00173c10`). a50's mustering door output C (add output B, scale to fit 0.35 to 1, both inputs 0) is 0.35 every tick | the identity of `zero` onto the range 0.35 to 0.35 (`functions::folded`) | `a_function_nothing_moves_converts_as_its_constant` |
| Sawtooth, steps and adds on a live input | a50 and d20 small door output B: input C (the delay, `0x00117dbc`: ticks over the delay) wrapped by 1/3 (`0x8bf03`, `0x180ada`), then map-to table 1; their output C: input A (position) plus output B, scaled to fit 0.35 to 1; holo sphere output C: a wave scaled by power, then six steps of 0.2 | no blob wraps an import, floors steps of a wave times an import, or sums two values: an export is one blob of its import or of time, times its import, times another export (`0x000ba8c0`), so products chain and sums do not. Each is carried: an export with flag bit 31 whose data is Halo 1's records, evaluated by `h1_sim::functions` with Halo 1's formulas ([native object functions](../../../../engine/sim-objects/object-functions-native.md)) | `small_door_and_holo_sphere_carry_halo_1s_records`; `h1_sim::functions` tests |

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
any other scaled wave is carried for Halo 1's evaluator, as are a scaled period, a wobble,
an invert (H2's time path skips it, `0x000ba95e`), a map-to or threshold on a
wave, and kind 1 (`functions::periodic`). Tests:
`halo1_periodic_functions_match_halo1_through_halo2s_evaluator`,
`periodic_and_input_objects_convert_or_name_their_reason` (needler, crashed
lifepod, burning flame, monitor). H1's wave tables are built at boot:
waves 3, 5, 7, 9 and 11 differ from H2's throughout and are carried
(`functions::HALO2_WAVES`); the others convert at frequency `0.7 / period`,
since H1 reads its table at 25.6 entries a unit of phase and H2 at 1024 / 28
(`functions::PHASE_RATE`). H1 also offsets each object's time by its handle
(`0x0008bd50`), which H2's periodic blob does not (record flag bit 3
clear) ([note](2026-12-07-h1-function-evaluator.md)).

### Model chain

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
  [collision.md](../../../../formats/tags/collision.md)). `convert::region_map`
  sets the `coll` region of the same name (string ID form), else the same
  index, else -1; permutations likewise, then the region's first. Physics
  bytes stay 0 (retail never holds -1 there on an object with no `phmo`). A
  `coll` region no render region selects is listed in the report.

### `coll`

Built from scratch: materials and names as string IDs (lower case, spaces to
underscores), each region permutation holding the BSP of every node of that
region for that permutation, each BSP the same narrowing copy as the
structure's (`h1_convert::collision::convert`) with the node index in the
BSP's leading word (V: a node index in range on retail objects, `0, 2, 3` on
a five-node weapon; the engine's use is not established). Pathfinding
spheres and nodes copy across. Halo 1 and Halo 2 hold the same tree; the
element strides differ (H1 `12, 16, 8, 8, 20, 12, 24, 16` per element of the
eight blocks, H2 `8, 16, 4, 4, 16, 8, 12, 16`: 32-bit indices narrowed to
24-bit 3D children and 16-bit flagged indices) and H2's `0x44`-byte element
puts a word before the eight blocks. Proof:
`campaign_collision_converts_and_answers_as_halo1`
([objects-tests.md](../objects-tests.md)).

### Collision for Havok (BSP physics)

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
  [collision.md](../../../../formats/tags/collision.md)), so neither slots nor
  a built `phmo` make scenery solid: a player put inside `boulder_doublewide`
  drops through it ([tag-definitions.md](../../../../formats/tags/tag-definitions.md),
  "Scenery from definitions"). Retail Blood Gulch keeps its rocks in the
  structure and its one solid prop as a crate with a fixed body. So scenery
  has no `phmo`, its `coll` keeps the slots, and every scenery placement whose
  object has a collision model has that collision moved to its place and
  merged into the level's collision BSP (`h1_convert::scenery_collision`,
  [multiplayer.md](../../multiplayer/multiplayer.md), "Collision"); the object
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
| magazine | `0c` | most rounds held in reserve: total maximum less loaded maximum | E (`0x101a10` caps the reserve with it, [skulls.md](../../../../extensions/game/skulls.md)); V (all seven retail magazines on Coagulation). Written 0 it leaves no reserve and the HUD count 0; written, Blood Gulch's assault rifle spawns with 180 in reserve and reloading an emptied magazine leaves 120 (Run) |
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
| `eqip` | `12c`, `130` | powerup type, powerup time | [health.md](../../../h1-runtime/health.md) |

Halo 1 speeds are multiplied by 30 (per tick to per second).

## Firing a rebuilt weapon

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
