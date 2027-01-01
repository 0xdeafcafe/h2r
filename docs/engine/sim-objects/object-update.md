# Object update: entries, conventions and liveness

Status: Partly built. Slices 1, 3, 4, 5, 6a, 6b, 6c, 7a, 7b, 8, 9, 10 and 11 are Rust: the walks are tick rows and every function below them a typed entry (table below); the other slices of [sim-rewrite-objects.md](sim-rewrite-objects.md) add the rest.
Code: `crates/engine/sim-objects` (kernels and typed views, no `runtime` dependency: `src/object_walks.rs` the walks and the type update, `src/object_update.rs` the per-object updates and dispatchers, `src/post_pose/` the post-update shell, `src/wake.rs` the wake leaves, `src/wake/early_mover.rs` the early-mover wake, `src/object_getters.rs` the getters and node-mask leaves, `src/events.rs` the tick's events, `src/damage.rs` the damage and kill event reads, `src/damage_update.rs` the damage update kernel, `src/bounds.rs` the bounds kernel, `src/functions/curve.rs` the tag-function curve evaluator, `src/base_import.rs`, `src/unit_import.rs` and `src/biped_import.rs` the `obje`, `unit` and `bipd` function imports, `src/functions/values.rs` the import dispatcher, export evaluator and change colours kernels, `src/phase.rs` the walks' working set), `crates/engine/engine/src/tick_phases/object_walks` (the tick's object rows, and the walks' ABI entries the lifted differential drives), `crates/engine/engine/src/sim_objects` (`functions/parity.rs` the curve evaluator's arm, `functions/library.rs` the map's function library, `damage.rs` the event recorders, `sse.rs`, `alu.rs` and `frame.rs` the instruction and frame helpers other ports use, and the `Table`/`drive` dispatcher the cache flush and particle tables run on), `crates/engine/sim-bridge/src/sim_objects.rs` (the installer: the typed rows, the event observers, the curve arm), `crates/engine/sim-bridge/src/typed_entries.rs` (the rows), `crates/engine/sim-bridge/src/callouts.rs` and each kind's module (the typed entries), `crates/engine/engine/src/lights_seam` (the lights' `World` row). Tests: each typed entry's module `tests` against the lifted function it replaces (`sim_bridge::lifted_diff`; the walks in `sim_walks/tests.rs`, the per-object updates and dispatchers in `sim_object_update/tests.rs`, the function values in `sim_function_values/tests.rs`, the imports in `sim_type_imports_a/tests.rs`), `crates/engine/engine/tests/sim_objects_differential.rs` (the vehicle update with its pose channels, the weapon update, and the lights' row against the lifted originals), `crates/engine/engine/src/tick_phases/object_walks/rows.rs` (the rows), `crates/engine/sim-objects/src/phase.rs` (the working set), `crates/engine/engine/src/sim_objects/tests.rs` (the dispatcher on synthetic bodies), `crates/engine/engine/src/sim_objects/functions/curve_tests.rs` (the curve kernel against the `function_eval` oracle, and the arm's counters), `crates/engine/engine/src/sim_objects/damage/tests.rs` (the recorders), `crates/engine/engine/src/lights_seam/tests.rs` (the lights row's callees, callouts and stores on a synthetic light array), `crates/engine/sim-bridge/src/sim_objects.rs` (the installer and the event observers), `crates/engine/sim-objects/src/wake/tests.rs` (the wake kernels), `crates/engine/sim-objects/src/damage/tests.rs` (the event reads), `crates/engine/sim-objects/src/bounds/tests.rs` (the bounds kernel), and the views in `crates/engine/sim-objects` and `crates/engine/sim-state`.
Native only, no switch.

[sim-rewrite-objects.md](sim-rewrite-objects.md) describes phase 3 of the
simulation rewrite. At every callout and return the object update must
match retail's `esp`, frame slots read later and eight integer registers.

## Ports by slice

Each function below is a typed entry or a kernel a typed entry runs.

| Slice | Ported | Left as callouts |
|---|---|---|
| 1 | the three walks, the per-object pre- and post-update, the four type dispatchers, the wake leaves, the early-mover wake | |
| 3 | function values, the export evaluator, the import dispatcher, every type level's import handler, change colours | |
| 4 | the post-update shell (component transform, node matrices, bounds, attachment refresh, node-matrix notify), the transform setters and getters | |
| 5 | the light walk, the light record update and its phase step, the light-list link, unlink and expire | |
| 8 | the damage update `d5de0` (a typed entry), with the tick's `Damage` and `Kill` events | |
| 11 | the item, scenery, device, machine, crate, creature and projectile updates, the projectile step `f8eb0` | |
| 6a | the unit update's shell `c6b30`, the movement `c60c0`, the direction clamp `cba50`, the idle test `c85c0`, the aim update `c7840` | |
| 6b | control `c49b0`, state `c58f0`, powered seats `c5eb0`, control refresh `ce0c0` | |
| 6c | timers `c6740`, dialogue update `114c60`, team `c6990` with seat iterator `d0620` and `d0690`, active camouflage `c6810`, integrated light `c50a0`, the unit animation state `111650` | |
| 9 | the weapon update `fdfb0` | |
| 10 | the vehicle update `efde0` with its gate `f1320` and contact reset `f06c0` | the type physics and the rest of its tree |
| 7a | the biped update `dd360` (typed, `sim_objects::biped::update`) with the carrier `baf40`, timer update `e2d80`, `1469f0`, action request `e68c0`, animation kind `dd300`, landing test `e4050`, fall update `e45e0`, animation state update `e4c50`, look update `de190` | the movement and animation steps, the seat updates |
| 7b | the biped post-physics update `dd990` with crouch step `dd7d0`, crouch height `dd8e0` and its forced test `e0dc0`, ground probe `e30c0` and its surface test `ddf60`, jump update `e4680`, physics input `dd0d0`, landing update `e4330`, contact update `e2fa0` | the AI hooks, the damage packet, the physics step |

The tag-function curve evaluator `13b390` is answered by the idiomatic kernel `sim-objects/src/functions/curve.rs`. What it does not carry (curve kinds 9 and 10, a float environment or operand off its exact path) the register-level port `engine::function_eval` answers; a fault or an exception the port does not model panics (`objects curve:`). Counted in `engine::sim_objects::functions::parity`.

## The walks in Rust

Every function the object update reaches is Rust with no register-level body between: the three walks are the tick's object rows ([The tick's object rows](#the-ticks-object-rows)), and every per-object update, dispatcher, leaf and callout below them is a typed entry over a `sim_objects` kernel, one row per module in `sim_bridge::typed_entries::ALL` ([Typed guest callouts](#typed-guest-callouts)). No switch runs the guest's walks, and no hook answers the walks' entries `b6f10`, `b7060` and `b7150` or the per-object updates `bc470` and `bc820`: no guest code calls them but `GAME_TICK`, whose rows replace them, so the tick driver marks the walk entries replaced and the lift leaves all five out ([lift-pruning.md](../../recompiler/emit/lift-pruning.md#the-replaced-list)).

| Piece | Rust | Its typed entry or row |
|---|---|---|
| the walks `b6f10`, `b7060`, `b7150` | `sim_objects::object_walks` | tick rows 10, 12, 13 (`engine::tick_phases::object_walks::rows`) |
| the per-object updates `bc470`, `bc820` | `sim_objects::object_update::{pre, post}` | run by the rows; no entry is installed |
| the type update `108c60` | `sim_objects::object_walks::type_update` | `sim_bridge::sim_walks` |
| the dispatchers `108cd0`, `109050`, `1090d0` | `sim_objects::object_update` | `sim_bridge::sim_object_update` |
| the post-update shell `bc5e0`, `bd090`, `bef30`, `be1d0` | `sim_objects::post_pose` | `sim_bridge::sim_post_pose` |
| the wake leaves, the early-mover wake, the getters and node-mask leaves | `sim_objects::wake`, `sim_objects::object_getters` | `sim_bridge::sim_wake_getters` |
| the walks' callouts ("Walk callouts") | `sim_objects::object_callouts` and the delete group | `sim_bridge::sim_object_callouts`, `sim_object_new`, `sim_object_delete` |
| function values, the import dispatcher, change colours | `sim_objects::functions::values` | `sim_bridge::sim_function_values` |
| the type levels' import handlers | `sim_objects::{base_import, unit_import, biped_import}`, `weapon::import`, `machine::import`, `projectile::import`, `device::import`, `vehicle::import` | `sim_bridge::sim_type_imports_a`, `sim_type_imports_b`, `sim_vehicle_import` |
| the type callbacks (unit, biped, weapon, item, vehicle, projectile, crate, creature, scenery, device, machine updates) | each kind's kernel | each kind's module (`sim_units`, `sim_biped`, `sim_weapon`, `sim_item`, `sim_vehicle`, `sim_projectile`, `sim_poses_crate`, `sim_creature`, `sim_scenery`, `sim_device`, `sim_machine`) |
| the aim update `c7840` | `engine::sim_anim::segments::unit_aim` | the animation subsystem (`sim_bridge::sim_native`) |

Units, bipeds and weapons came first because a multiplayer game is mostly
them: each player is a biped (a unit) with two weapons, and the dropped
and spawned weapons are on the map besides. Then what else a multiplayer
map holds: equipment, vehicles, projectiles and scenery, and finalize,
which runs both updates of every new object (a spawned weapon, a thrown
grenade). In the Waterworks attribution
([sim-10x.md](../../live/sim-bench/notes/sim-10x.md), "the Lockout budget model")
units are 6.66% of the thread, bipeds 2.74%, vehicles 2.85% and weapons
1.46%.

A biped's update is its unit level `c6b30` then `dd360`, and a
vehicle's its unit level then `efde0`, all Rust. A machine's update is its
device level `106790` then `1152e0`; a control's and a light fixture's is
the device level alone. Crates and creatures close the type table: every
slot `+40` and `+44` callback is Rust.

- **Proof:** each typed entry is checked against the lifted function it replaces (`sim_bridge::lifted_diff`, in each module's `tests`); the walks and the per-object updates through their ABI entries, which nothing installs and the tests drive (`sim_walks/tests.rs`, `sim_object_update/tests.rs`); the rows by `rows::tests` and the tick differential.
- **The `bd090` leaves** (`sim_objects::object_getters`, entries in `sim_bridge::sim_wake_getters`): `bd090` calls up to 15 guest functions per object. Eight are small leaves that call nothing and make no float instruction, so each is a typed entry the guest's own callers reach through its hook, and the typed `bd090` runs its kernel in place (`sim_bridge::sim_post_pose`). Each makes the memory stores retail makes.

| Entry | Point | In | Out |
|---|---|---|---|
| `b8bd0` | `OBJECT_NODE_MATRIX` | `eax` object, stack 0 node (i16); `ret 4` | `eax` the node's matrix in the render model's node block |
| `bf5a0` | `OBJECT_HAS_ANIMATION` | `eax` object | `al` 1 when body word `+12a` is not `ffff` |
| `bfc90` | `OBJECT_ATTACHED` | `ecx` object | `al` 1 when the object is not none and body `+b3` is not 0 |
| `bff10` | `NODE_MASK_EMPTY` | `ecx` mask | `al` 1 when all eight words are 0 |
| `bfe80` | `NODE_MASK_INVERT` | `eax` mask | words inverted, the last masked to its low byte |
| `bfed0` | `NODE_MASK_TRIM` | `eax` bit count, `esi` mask | words past the count cleared, the partial word masked |
| `bfe20` | `NODE_MASK_SET` | `eax` word, `cl` bit, `dl` set | the bit set or cleared |
| `b6780` | `ANIMATION_VALID` | `eax` record | `eax` 1 when dword `+68`, dword `+0` and word `+6` are all not none |
| `badc0` | `OBJECT_GET_TYPED` | `eax` object, stack 0 type bits; `ret 4` | `eax` the body when the handle is not none, its index is below the high-water mark `+38` (signed), its salt is not 0 and equals the handle's high half, and bit `[datum+3]` of the type bits is set; else 0 |

  `badc0` is not a `bd090` callee: the item, weapon, projectile, biped post-update and after-root kernels call it, and so do guest callers and the effect and sound ports, which reach it through its hook.

  The other seven are larger. Six have leaf ports ([pose-callees.md](../engine/pose-callees.md)): `e1670` (with the fade `1ec640`), `1d3920` (component nodes), `16d940` (the orientation seed), `1c6440` (calls `1daea0`), `a98b0` and `a9940` (the motion position and basis); a port declines where its callee reaches guest code. The animate `bdb60` is a typed entry with a kernel (`sim_objects::post_pose::animate`) that the typed `bd090` runs in place: its count trim `13e530` and type pose `109050` are Rust, and its element `1daea0`, base pose `1cd590`, layers `bd970` and blend `1d9470` are guest calls ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md#post-update-shell-and-node-matrices)).
- **Shared points:** a hook another feature adds at a typed entry (the opt-in creature probe `game::actor_net::creature` on `118700` and `118b80`, which skips a replica's update) runs around the entry by the chain. The Assassins skull gate at `c683f`, inside `c6810`, is read by the kernel itself (`engine::skull_gate`).
- **Events:** finalize appends an `ObjectDeleted` before each `b83b0` ("Slice 8 body"); the tick driver's first row empties the buffer. The `Damage`, `Kill` and `ActorKilled` observers are always recorded.

## The tick's object rows

Rows 10, 12 and 13 of the tick (`objects_before_physics` `b6f10`,
`objects_after_physics` `b7060`, `objects_final` `b7150`) are `World` rows
(`engine::tick_phases::object_walks::rows`). Each runs its walk and, per
object, `sim_objects::object_update::pre` or `post` as Rust: the tick reaches
the per-object update with no guest call and no register-level body between.

```
tick row 10/12/13 (World row, bracketed)
  └─ sim_objects::object_walks::{pre_physics, post_physics, finalize}   RowWalk
       ├─ walk leaves 109580 109660 fd910 b83b0 b8460 bf380            callouts
       └─ object_update::{pre, post}  E = entry ESP - (reserve + 4) - 8, handle at E+4
            ├─ their 13 callees (bba20 ... be1d0)                     callouts
            ├─ slot +44 with retail's dd990 / 118b80                   Rust (UNIT_POSTS)
            └─ any other slot +44 (a weapon's, a mod's)                callout "object type slot"
```

| Row | Callees (each with the row's sets) |
|---|---|
| 10 | `pre`'s seven, `109580` |
| 12 | `post`'s six, a type slot, `109660`, `fd910` |
| 13 | `pre`'s seven, `post`'s six, a type slot, `fd910`, `b83b0`, `b8460`, `bf380` |

- **Seam:** the driver brackets each row as a `Port` row's seam does
  (`Seam::bracket_before` and `bracket_after`; the bridge's scatters the
  row's stores from the lent world and imports its writes), and the callouts
  between have no seam of their own. The ledger counts each callout under its
  row (`sim-bridge/seam-ledger.toml`, `[callout_rows]`).
- **Registers:** a walk leaf inherits the tick's `EBX` (the record), `ESI` and
  `EDI` below the tick's reserve and the walk's frame word; the pre update
  takes the walk's `EBX` (the list, the slot's bit or the slot) with `EDX`
  unknown, the post update `EBX` = record.
- **Unit posts:** the biped's `dd990` and the creature's `118b80` hosts are the
  bridge's (`sim_bridge::sim_object_update::register_unit_posts`, set by the
  tick driver and the typed entries). With none registered, a biped's or a
  creature's post update is a gap, logged once.
- **Tests:** `rows::tests` runs the three rows over a biped, a vehicle and a
  weapon and holds every guest call to the callees above; the tick
  differential (`tick_matches_lifted`) checks the rows' callouts sit where the
  lifted tick calls the walks.

## Evidence labels

This page uses the sim-rewrite scheme: **C** confirmed (read from the
retail image with `h2 disasm`, at the address given, or encoded in a
differential-tested port), **L** likely, **O** open. Addresses are guest
virtual addresses; bare numbers in tables are hex. Names are ours.

## Code paths

- `sim_bridge::typed_entries::ALL` lists every typed entry: its point,
  its entry, the guest calls it declares. `sim_bridge::sim_objects::install`
  installs the object update's rows under the `objects` label; the tick
  driver marks the three walks replaced (`replaces_guest_at`), so the lift
  prunes them and the per-object updates `bc470` and `bc820` they alone
  call.
- `engine::sim_objects::drive` is a small local dispatcher over
  register-level bodies, kept for the tables that still use it (the cache
  flush, the particle tables): a call or return between two enabled
  bodies stays in Rust; anything else returns a `TransferAbi` to the
  runtime. No object update function runs on it.
- The register-level ports the typed entries replaced (the walks, the
  per-object updates, change colours, the unit update's shell `c6b30`, the
  light record update `c0c80`) are in `engine::sim_physics::ORACLES`: never
  installed, kept as test oracles. The unit aim update `c7840` is the
  animation subsystem's hook (`engine::sim_anim::segments::unit_aim`), which runs
  `sim_physics::unit_aim`. `tests/sim_native_differential.rs` uses the function value,
  import and base import ports as oracles. The `differential` feature
  includes `sim_native::object`. Neither it nor `sim_native::object_base`
  installs a hook.
- The typed unit update (`sim_bridge::sim_units`) runs the dialogue update
  `114c60` and the integrated light `c50a0` as Rust kernels, so the lift
  prunes their guest bodies. A feature that hooks one calls
  `sim_units::keep_guest_body` in its `build`: the lift keeps the body
  (`calls_guest`) and the unit update runs it through the hook chain
  (`UnitHost::dialogue_guest`, `UnitHost::light_guest`) instead of the
  kernel. The Halo 1 search dialogue (`UNIT_DIALOGUE_UPDATE`) and the
  flashlight and scope (`UNIT_LIGHT_UPDATE`) do.
- `sim_bridge::sim_objects` also installs the event observers: the buffer is
  emptied at `GAME_TICK`'s entry. `DAMAGE_REPORT` appends `Damage` and
  appends `ActorKilled` when the report depletes an actor unit's body.
  `PLAYER_KILLED` appends `Kill` ("Slice 8 body").

## Typed guest callouts

A typed entry is an `async` Rust kernel over the sim crates' types,
generic over a host trait whose `async` methods are the guest functions
it still calls. The point gets an async entry
(`Builder::implement_async`), and a guest caller of the point reaches
the typed entry through the runtime.

```
guest caller ──call──▶ point ──▶ async entry (Cx)
                                   │ kernel(host).await
                                   ├─▶ host.method().await ──▶ GuestCall ──▶ guest callee
                                   │                      ◀── Regs ◀──────┘
                                   └─▶ Ret { eax, pop }
```

| Typed entry | Kernel (pure) | Live host (`sim-bridge`) | Tests and notes |
|---|---|---|---|
| `f8de0` `PROJECTILE_UPDATE` | `sim_objects::projectile::update` | `sim_projectile::ProjectileCalls` | the entry runs against the lifted `f8de0`, and its step against the lifted `f8eb0`, in `sim-bridge/src/sim_projectile/step_tests.rs` |
| `b9b90`, `1c4b00` (replica settle, component sync); `fc030` (collision); `17c0e0` (contrail point spawn); `f87f0` (target point); `fc330` (detonation), `fcbc0` (effect spawn), `fcea0` (sound spawn); `faa60` (hit) | `sim_objects::{projectile_sync, projectile_collide, trail_spawn, projectile_target, projectile_detonate, projectile_hit}` | `sim_projectile_tree` (over `sim_damage_appliers::callees::Rt`) | (`sim_projectile_tree/tests.rs` and its `tests/spawn.rs`, `tests/target.rs`, `tests/ends.rs` and `tests/hit.rs` run each entry against it through `lifted_diff`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Projectile tree") |
| `b6f10`, `b7060`, `b7150` `OBJECTS_PRE_PHYSICS`, `OBJECTS_POST_PHYSICS`, `OBJECTS_FINALIZE`; `108c60` `OBJECT_TYPE_UPDATE` | `sim_objects::object_walks::{pre_physics, post_physics, finalize, type_update}` | `engine::tick_phases::object_walks` | Only `108c60` is installed (`replaces_guest`); the tick runs the walks as its `World` rows ([The tick's object rows](#the-ticks-object-rows)) and marks `b6f10`, `b7060` and `b7150` replaced, so the lift prunes them. `sim-bridge/src/sim_walks/tests.rs` owns the three test-only ABI drivers and compares them and the installed `108c60` entry against the lifted bodies through `lifted_diff`. The type update uses `TypeHost` to read descriptors and call slots independently of `WalkHost`. The walks read the objects array, the list and the headers through the host at retail's points (the high-water mark and the bitmap once per scan, never cached across a callout) and call `109580`, `109660`, `fd910`, `b83b0`, `b8460`, `bf380` and each type slot as guest calls; finalize records its `ObjectDeleted` event before each delete. The rows run `bc470` and `bc820` as Rust; the ABI entries call them as guest calls and return retail's `eax` |
| `b7360`, `baf80`, `bba20`, `bc7b0` (wake leaves), `109580` `OBJECT_EARLY_MOVER_WAKE`; `b6780`, `b8bd0`, `badc0`, `bf5a0`, `bfc90`, `bfe20`, `bfe80`, `bfed0`, `bff10` (getters and node-mask leaves) | `sim_objects::wake::{wake, root, wake_for_post, wake_children, early_mover}`, `sim_objects::object_getters` | `sim_wake_getters` (`Live` for `109580`'s `bb050`; the rest call nothing) | `sim-bridge/src/sim_wake_getters/tests.rs` runs each entry against its lifted body through `lifted_diff` |
| `10a2f0` `SCENERY_UPDATE` | `sim_objects::scenery::update` | `sim_scenery::SceneryCalls` | `sim-bridge/src/sim_scenery/tests.rs` runs the entry against the lifted body through `lifted_diff` |
| `106790` `DEVICE_UPDATE` | `sim_objects::device::update` | `sim_device::DeviceCalls` | `sim-bridge/src/sim_device/tests.rs` runs the entry against the lifted body through `lifted_diff` |
| `1152e0` `MACHINE_UPDATE` | `sim_objects::machine::update` | `sim_machine::MachineCalls` | `sim-bridge/src/sim_machine/tests.rs` runs the entry against the lifted body through `lifted_diff`. The entry is `replaces_guest`; its x87 sums (the cycling rate, the door's `fistp` word) run on the `x87` crate under control word `0x027f`, and the callouts that fill a block use retail's frame addresses under the entry's `ESP`. `115a40` (slot `+48`) is the lifted body's |
| `109660` `OBJECT_EARLY_MOVER_RECORD` | `sim_objects::mover_record::update` | `sim_mover_record::MoverCalls` | `sim-bridge/src/sim_mover_record/tests.rs` runs the entry against the lifted body through `lifted_diff`. The entry is `replaces_guest`; its record is stored before each callout and reloaded after, and the callees use retail's `0x58`-byte frame under the entry's `ESP` (the inverse's output at `+24`) |
| `d5de0` `OBJECT_DAMAGE_UPDATE` | `sim_objects::damage_update::update` | `sim_damage_update::DamageCalls` | `sim-bridge/src/sim_damage_update/tests.rs` runs the entry against the lifted body through `lifted_diff`. The entry is `replaces_guest`; the Halo 1 health model's `before` and `after` run around it by the point's chain. The body is stored before each callout and reloaded after, the callees that take pointers get retail's `0x80`-byte frame under the entry's `ESP` (the damage owner at `+34` and `+40`, the origin block at `+28`, `da110`'s result block at `+4c`; `d9f70` and `da110` run as the Rust `damage::section` kernels, entered under the frame), and the dword `d8b50` is passed is built over the frame slot at `+24` as retail leaves it |
| `f0f50` `VEHICLE_POSE`, `107000` `DEVICE_POSE`, `10a390` `SCENERY_AFTER_ROOT`, `11bce0` `CRATE_UPDATE`; `112070` `SIM_UNIT_POSE`, `112dc0` `UNIT_AFTER_ROOT` | `sim_objects::poses_crate::{vehicle_pose, device_pose, scenery_after_root, crate_update}` over `SlotHost`; `sim_objects::unit_slots::{unit_pose, unit_after_root}` | `sim_poses_crate::Host` | `sim-bridge/src/sim_poses_crate/tests.rs` runs each entry against the lifted body through `lifted_diff`. The entries are `replaces_guest` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Pose slots, scenery after-root and crate") |
| `bc470` `OBJECT_PRE_UPDATE`, `bc820` `OBJECT_POST_UPDATE`, `108cd0` `OBJECT_TYPE_POST_UPDATE`, `109050` `OBJECT_TYPE_POSE`, `1090d0` `OBJECT_TYPE_AFTER_ROOT` | `sim_objects::object_update::{pre, post, type_post_update, type_pose, type_after_root}` over `UpdateHost` | `sim_object_update::Host` | `sim-bridge/src/sim_object_update/tests.rs` runs each entry against the lifted body through `lifted_diff`. `108cd0`, `109050` and `1090d0` are installed (`replaces_guest`); `bc470` and `bc820` are the tick rows' Rust, and their ABI entries are test drivers only. Each callee is a guest call with retail's registers at retail's `ESP`, a type slot the indirect call through the level's descriptor, or the slot's typed kernel run as Rust where the object's `Kind` level and the retail address say so (`f0f50`, `107000`, `10a390`, `118b80`, `dd990`, `112070`, `112dc0`; `object_update::rust_slot`; `dd990` through `UpdateHost::biped_post_update` over `sim_biped::BipedCalls::nested`); the two updates recurse into the children as Rust at the child's retail `ESP`, and `bc820` runs `108cd0` as Rust ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Per-object updates and type dispatchers") |
| `a9570` `OBJECT_REPLICATED_TRANSFORM`, `108a90` `OBJECT_TYPE_NEW`, `fd910` `WEAPONS_DEFERRED_FIRE`, `bf380` `OBJECTS_COLLECT`, `bb050` `OBJECT_SPATIAL_VISIT` | `sim_objects::object_callouts::{replicated_transform, type_new, deferred_fire, collect, spatial_visit}` over `Callout` | `sim_object_callouts::Host` | `sim-bridge/src/sim_object_callouts/tests.rs` runs each entry against the lifted body through `lifted_diff`. The entries are `replaces_guest`; each guest call reserves retail's frame below the entry's `ESP` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Walk callouts") |
| `179730` `EFFECT_CULLED` | `sim_effects::bodies::culled` | `sim_effect_bodies::CullCalls` | row 15's host (`engine::effects_seam::host`) |
| `1774f0` `EFFECT_DELETE` | `sim_effects::bodies::delete` | `sim_effect_bodies::DeleteCalls` | row 15's host (`engine::effects_seam::host`) |

`VehicleCalls::record` reads the header and body under one guard.
`flush` skips clean bodies and compares 32-byte blocks, writing only
contiguous runs of changed bytes, including runs crossing block boundaries.
No guard crosses a guest call.

The tick calls the three walk kernels directly after publishing the phase's inputs to the arena. The phase ends with a read of the writes made during the walk. The registered guest entries use the same kernels for calls from outside the tick.

`object_walks::visit_next` scans skipped slots and the next eligible slot in one memory borrow. It releases the borrow before writing a header or calling back. A callback can allocate, delete or relink objects, so the next scan reads the array shape and bitmap again, even within the same bitmap word.

Leaf queries with no callee of their own, or with a callee that is itself
Rust, are typed entries too, one kernel per leaf and one differential case
set per entry in `sim-bridge/src/{sim_weapon_leaves,sim_damage_leaves}/tests.rs`
(`lifted_diff`, no stubs for the leaves that call each other):

| Typed entries | Kernels | Host |
|---|---|---|
| weapon definition flag and field getters, the holder and its slot, the barrel effect, the heat test (`0x100f00` to `0x1029d0`, 16 entries), and the game-state test `0x159d40` the mode flags ask | `sim_objects::weapon::leaves` | `sim_weapon_leaves` (no guest call) |
| the barrel fire's callees: the holder test `0x101f20`, owner `0x101fb0`, in-hands `0x101690`, entry shape `0x106400`, seat test `0x106320`, effect starters `0x1039a0` and `0x103a60`, state setter `0x1058b0`, spread rotation `0x1055b0`, shot record `0x15cca0`, barrel projectile step `0xfa100`, support velocity `0x109e00` and charge fraction `0xd1490` | `sim_objects::weapon_fire::{leaves, effects, state, spread, shots, support}` | `sim_weapon_fire` (guest callees: `badc0`, `cd660`, `cbd50`, `17b160`, `176780`, `1766b0`, `189060`, `b7360`, `1cd070`, `c9d00`, `196ef0`, `196e60`; typed callees such as `101ec0`, `101f20`, `f8eb0`, `b9dd0` are reached through their hooks); the differentials are `sim-bridge/src/sim_weapon_fire/tests/` (`lifted_diff` with stubs). The barrel fire `0x104150` itself is the one body left in this tree |
| the damage section queries (`0xd5260` to `0xd5b60`, `0xd74b0`, 8 entries) | `sim_objects::damage::leaves` | `sim_damage_leaves` (no guest call; `sim_damage_update` and `sim_damage_appliers` run `d5b60` as `info_of`, a function) |
| the placement re-create pass `0xd5640` (`OBJECT_PLACEMENTS_RESPAWN`): its placed-object mask laid out by `map::limits::Limits::RETAIL` and the scenario's block counts ([scenario-editor.md](../../tools/scenario-edit/scenario-editor.md), "Object placement limits") | `sim_objects::placement_respawn` | `sim_placement_respawn` (guest callees `bf380`, `18e470`, `bf0f0`; `d58a0`, `d5990` and `d59f0` run as functions); the differential is `sim-bridge/src/sim_placement_respawn/tests.rs` (`lifted_diff` with the three callees stubbed) |

The weapon's barrel and magazine writers are typed entries over
`sim_objects::weapon::writers`, which writes the body through the typed
`sim_objects::weapon::part::WeaponPart` (the body is the host's working
copy, written out before and read back after each callout), and the damage
appliers over `sim_objects::damage::{shield, destroyed}`; each has its
differential in `sim-bridge/src/{sim_weapon_writers,sim_damage_appliers}/tests.rs`:

| Typed entries | Kernels | Callouts (guest, until ported) |
|---|---|---|
| `0x100390`, `0x1003e0` (mark a barrel's flag bit 2, bit 5) | `weapon::writers::mark_barrel` | none |
| `0x102a80` magazine start, `0x102b90` magazine fill, `0x102cc0` magazine begin (the definition's `+2c4` records, body `+224`, `0x10` apiece) | `weapon::writers::{magazine_start, magazine_fill, magazine_begin}` | `0x1008f0`, `0x105a80`, `0x100b80`, `0xa7cd0` (`0x1058b0` and `0x1039a0` are typed entries, `sim_weapon_fire`) |
| `0xd6a70` shield depleted | `damage::shield::shield_depleted` | `0x176780`, `0xba7f0` |
| `0xd9640` damage report applied (report in `edi`) | `damage::report::report` (`ReportTuning::RETAIL` holds the retail floats read from the image's data: `1.0`, `1e-4`, `0.001`, `0.5`, `2.0`, `0.15`, `0.3`) | `0xbadc0`, `0xcbd50`, `0x101c80`, `0x30bf0`, `0xde620`, `0xb7880`, `0x10cf80`, `0xfa820`, `0x119020`, `0x162030`, `0x1e9fa0`, `0x16bae0`, `0x1e8fa0`, `0xca0b0`, `0xa80f0` and `0xd6bc0` (the Rust entry); the frame is retail's `0x48` bytes, so the impulse vectors lie where the callees read them, and `edi` and `ebp` are set on every callout. The differential stubs `30bf0` to leave the vector alone, compares the one vector a case's route reads in the forced sweep |
| `0xd7b80` damage instance (record, object and four words on the stack; `eax` undefined) | `damage::instance::instance` (`InstanceTuning::RETAIL` holds `0.0`, `1e-4`, `1.0` from the image's data; `InstanceLimits` holds the chain's capacity, retail `0x23` links; every guest read and write goes through the host, so the kernel holds only Rust locals) | `0x15cd90`, `0x1df560`, `0xcc010`, `0xd6a70` and `0xd6800` (Rust entries), `0xd9110` and `0xd8cb0` (Rust entries), `0xb7360`, `0xdbc80`, `0xd9640` (the Rust entry) and `0xb8540`; `0xd9b60`, `0xdc230`, `0xdb210`, `0xd82e0` and `0xd9490` run as Rust kernels directly, and `d9b60`'s owner chain `0xd7ae0` as `damage::owner_chain` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Damage instance callees"); the frame is retail's `0x104` bytes below `ESP`, so the byte `d9b60` sets (`+14`), the `0x34`-byte frame (`+34`) and the report (`+b0`) lie where the callees saw them. The differential (`entry_guest`) calls the five guest bodies as stubs, with effects that write the frame's floats and flags |
| `0xd6c80` area damage victim pass | `damage::area::area` (`AreaLimits` holds the list capacity, retail `0x40`; the frame is retail's, so the list lies where `bb050` saw it) | `0xbb050`, `0xbadc0`, `0x184250`; `0xd74e0` runs as the Rust `damage::area_object` directly, and its area tests `0xd72e0`, `0xd73c0` and `0xd6f90` as `damage::area_test` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Section states" and "Area object tests"). The differential stubs `bb050` to write two list words and gives every object a header byte `+2` with bit 4, so `d74e0`'s area test answers no hit and the list's tail and the proximity ring are compared through the callouts' arguments and the frame |
| `0xd6800` object depleted (its `0xd6a70` is the Rust entry above, run as a function) | `damage::deplete::deplete` (typed `Datum` handles; mode, flag and section constants named in the module) | `0xb8b70`, `0xb58c0`, `0xdbfb0`, `0xd0620`, `0xd0690`, `0xb7360`, `0xdbc80`, `0xb8540`; frame `0x5c` below `ESP` holds the iterator (`ESP - 0x4c`) and the record (`ESP - 0x34`) at retail's addresses. The differential stubs `0xd0690` to no entry, so the iterator loop is the kernel tests' |
| `0xd6bc0` object destroyed | `damage::destroyed::destroyed` | `0xd6800` (now the Rust entry), `0xb8540`; `0xdae60` runs as the Rust `damage::section::effect`, entered under the frame and `push ebx`, `0x5c` below `ESP` (its `0xe6460` and `0xd6b60` are the Rust entries below, run as functions) |
| `0xd6b60` children walked, `0xe6460` unit destroyed | `damage::cleanup::{detach_children, unit_destroyed}` | `0x108fd0`; `0xb9dd0`, `0x1e0fe0` |

Each answers the whole `eax` retail leaves: `al` over the bytes the last
instruction that wrote the register left, so the differential compares the
register, not its low byte.

The rules, in `crates/engine/sim-bridge/src/callouts.rs`:

- **Registers.** A callout states every register its callee reads (the
  lifted C at `/Volumes/Builds/h2recomp/image/src/shard_*.c` shows which,
  hidden `ebx`/`xmm` arguments included). `GuestCall` sets `EAX`, `ECX`,
  `EDX`, `EBX`, `ESI`, `EDI`, `XMM0` to `XMM7` and the stack arguments;
  the result is read from the returned `Regs`. Each host module's header
  tables its callees' registers in and out. A debug build panics at a
  callout that leaves a register unset the callee reads, by its label
  ([Live-in check](../../recompiler/locate/locate.md#live-in-check)).
- **State.** The kernel keeps its state in Rust; nothing but the
  arguments goes in and the result comes out. A callee that reads a pool
  the kernel holds (the lights' link and list removal) gets it written
  back first and re-imported after.
- **Scratch.** A callee that takes a pointer gets a block below the
  entry's `ESP` (`callouts::Scratch`), each call reserving it.
- **x87 and MXCSR.** The x87 stack is empty at a callout but for the
  callee's operands, which `GuestCall::st` loads in order (the last is
  `st(0)`); a result in `st(0)` comes back in `Regs::st0`, 80-bit, and
  the driver pops it (`hooks::entry`). The kernels compute `f32` in
  round-to-nearest with no flush.
- **Faults.** A failed callout panics with the callee named
  (`callouts::failed`).
- **Tests.** Each typed entry runs against the lifted function it
  replaces (`sim_bridge::lifted_diff`), on one image with one set of fake
  callees, comparing the callout log and memory: `sim_effect_bodies/tests.rs`
  and each kind's module `tests`; the vehicle update with its pose
  channels, the weapon update and the lights' row in
  `engine/tests/sim_objects_differential.rs`.

## Object limits

`sim_objects::limits::ObjectLimits` holds the object pool's two sizes,
the collector's six thresholds and its scratch size. Each threshold is a
fixed share of a size, rounded down; `ObjectLimits::scaled(slots,
heap_bytes)` derives them, and `RETAIL` is `scaled(0x800, 0x100000)`,
which gives retail's immediates exactly. The kernels `collect`
(`bf380`), `collect_gate` (`bf1c0`) and `collect_gather` (`bf240`) take
an `ObjectLimits`; the typed entries pass `limits::LIMITS`, which is
`RETAIL`.

| Field | Share | Retail | Read by | Retail's immediate |
|---|---|---|---|---|
| `slots` | | `800` | `bf380`; `bf240`: the most handles gathered | `b67c0`: `mov eax, 0x800` at `0xb67e1`; `bf380`: `mov edx, 0x800` at `0xbf3ee`; `bf240`: `cmp edi, 0x800` at `0xbf272` |
| `heap_bytes` | | `100000` | (the shares) | `b67c0`: `mov eax, 0x100000` at `0xb67f5` |
| `collect_heap_free` | 1/20 heap | `cccc` | `bf380`: mode 3 at or below | `cmp ecx, 0xcccc` at `0xbf3de` |
| `collect_slots_free` | 1/20 slots | `66` | `bf380`: mode 3 at or below | `cmp edx, 0x66` at `0xbf3f5` |
| `pass_heap_free` | 1/10 heap | `19999` | `bf1c0` mode 3: another pass below | `cmp ecx, 0x19999` at `0xbf1fa` |
| `pass_slots_free` | 1/10 slots | `cc` | `bf1c0` mode 3: another pass below | `cmp edx, 0xcc` at `0xbf203` |
| `gated_heap_free` | 1/40 heap | `6666` | `bf1c0` mode 3: done byte below | `cmp ecx, 0x6666` at `0xbf211` |
| `gated_slots_free` | 1/40 slots | `33` | `bf1c0` mode 3: done byte below | `cmp edx, 0x33` at `0xbf219` |
| `collect_scratch` | `4 + 4 * slots`, at least `2800`, 16-aligned | `2800` | `bf380`: scratch at `S+214`, the size passed to each pass; frame `214 + collect_scratch` | `bf380`: the probe's `mov eax, 0x2a04` and `push 0x2800` |

The two kernels count free slots differently, as retail does: `bf380`
takes `slots` less the array's active count (`+3c`); `bf1c0` takes the
array header's maximum (`+20`) less its high water (`+38`). The phase
state word floors (`32` at `0xbf3fa`, `1e` at `0xbf22d`) are no share of
the pool and stay constants in `sim_objects::object_callouts`.

At `RETAIL` the three kernels match their lifted bodies
(`sim_object_callouts` tests `the_typed_collect_matches_bf380`, which
runs the lifted `bf1c0` under the lifted `bf380`,
`the_typed_collect_gate_matches_bf1c0`, and
`the_typed_collect_gather_matches_bf240` with
`the_typed_collect_gather_stops_at_retails_800`). The unit tests in
`object_callouts` run them at `scaled(4096, 0x200000)`: the gather takes
all 4,096 roots into a `4010`-byte scratch in a `4224`-byte frame.

The other lifted sites that hold the pool's size, and whether a pool of
4,096 breaks them, are in the
[slot-count census](notes/2026-12-15-slot-count-census.md), "Limit
sites" (`cargo xtask census-slots --limit-sites`).

`collect` counts what it does in `object_callouts::collect_counts`: the
runs by mode (mode 3 split by its trigger, heap or slots), the runs that
pick no mode, the gate's no answers that end a run, and the passes'
`main` calls. A map load clears them (`sim_bridge::sim_objects`, the
`CACHE_TAGS_LOAD` observer). The agent API reads them with the pool's
fill in [`sim.pools`](../../extensions/agent/agent-api-world.md#simpools).

The pool's storage is sized from `LIMITS` too ("Object storage").

## Object storage

`b67c0` (`objects_initialize`) is a typed entry marked `replaces_guest`
(`sim_bridge::sim_object_callouts`, point `OBJECTS_INITIALIZE`). It is two
layers. `sim_objects::object_storage::initialize` is the plan: the order,
the sizes (`arena_bytes`, one size function for the room check and every
take), the stores and the clears, over `Operations`, which takes an
`ObjectLimits`; the entry passes `limits::running()`, which is `LIMITS`
with this build's object names.
`sim_bridge::sim_object_callouts::storage` is the ABI: `b67c0`'s frame
(`push ecx` at `E-4`, the return addresses), the registers of each guest
call and every fallback. Everything comes from the game-state block
(`[0x4e6080]`, cursor `[0x4e6084]`, top `[0x4e6088]`):

| Piece | Retail | Sized by |
|---|---|---|
| the object state `[0x4e0320]` | `d4830`: `0x354` bytes from the allocator's slot 0, `16b5f0`, flag 4 | fixed |
| the subsystems' arrays `[0x4e0334]`, `[0x4e0338]`, `[0x4e031c]` | `d4830`'s loop over the three rows at `0x4674a0` (stride `0x38`): `115d10`, `116a10`, `c3a40`, each the same allocate, `16b5f0` and store | fixed |
| objects array `[0x4e0300]` | `data_new(0x800, 0xc)` (`16b570`) | `slots` |
| body heap `[0x4de2ec]` | `game_state_pool_new(0x100000)` (`123dd0`) | `heap_bytes` |
| phase state `[0x4de2f4]` | `0x84` bytes, cleared | fixed |
| marks' words `0x4de2f8..0x4e0300` | cleared | fixed (retail's array) |
| handle table `[0x4de2d0]` | `0xa00` bytes (640 words) | `names` ("Object names") |
| cluster tables `[0x4de2e0]`, `[0x4de2d4]` | `1cabc0`: `0x800` bytes of heads, `cluster <name>` and `<name> cluster` arrays of `0x800` | heads fixed; both arrays `slots` |
| a raised pool's marks | none | `4 * slots`, the block's last take |

`d4830` and its three table callbacks are one function four times (an
`allocation_size` of `count * element`, the game-state allocator, `16b5f0`,
the contiguous flag, a store that is kept even when the allocator answers
none), so the plan makes them as `StateArray`s with `Operations::array`,
the same call the objects array uses. The `sim_object_callouts` installer
marks the three `STATE_ARRAYS` initialisers as replaced.

This loop reads the initialisation column. Map, update and draw callbacks
use separate slots. Any other nonzero initialiser goes to the host as a
guest call at `d4830`'s depth with `eax` the target,
`esi` the row and `edi` the rows left. Only `1088e0` (the types' list and
their `+0x10` callbacks) and `bffa0` (the lights) remain guest calls on the
normal path, two instead of the four the object state and its callbacks
took.

`1cabc0` is `guest_layout::game_state::cluster::partition_new` over
`cluster::Table { out, name, element, count }` for the objects (the lights'
table is the same function), its callees `163ba0`, `11c9c0`, `296270`,
`16b570` and `123dd0` as `guest_layout::game_state`
([game-state.md](../../hooking/guest-layout/game-state.md)): a guest call
only for an allocator whose slot 0 is not `124700` or a format the module
does not model. Its `mov ebx, 0x800` sizes both the heads and the arrays,
but the heads are one word per structure cluster (`bb430` indexes them by
cluster), so only the arrays scale.

Past retail's size the entry first checks the block
(`object_storage::check_room`, after the state arrays and the two
initialisers have taken theirs): the pool's bytes
(`object_storage::arena_bytes`, with `data_new`'s and
`game_state_pool_new`'s rounding) against `0x3fe000 - used - top`, and
a raised pool's marks at the cursor against `marks::check`. A refusal logs
one gap and the storage is made at `RETAIL`. A raised pool's marks are installed
(`marks::install`); at `RETAIL` the entry resets them to retail's array.
`LIMITS` is `RETAIL`, so only the tests raise the pool; the game raises
`names`.

At `RETAIL` the entry matches the lifted body, which runs `d4830`, its
callbacks and both `1cabc0` calls (`the_typed_objects_initialize_matches_b67c0`:
the block's image, its cursor, the globals, the cleared marks). The unit
tests in `object_storage::tests` run the plan over a fake host, with
`scaled(4096, 0x200000)`: the array's count, the 2 MiB heap, the marks'
place, a block without room, the state arrays' order and sizes (`0x354`,
`0x2120`, `0x9310`, `0x4454`), an unknown or empty table row, and another
allocator.

## Object names

A scenario names its objects by index, and `[0x4de2d0]` holds each name's
object or -1. `sim_objects::object_names::limit()` is the table's length:
2,048, and 640 (the original's) under `H2_POOLS=original`. Both numbers are
`map::limits::Limits::object_names`, which the editors, the converters and
the Xbox export read too. Halo 3's `120_halo` names 1,352 objects.

| Guest | What it does with a name | Here |
|---|---|---|
| `b67c0` | takes the table from the game-state block | `object_storage::initialize` |
| `b69d0` | fills it with -1 for a new map | `table::lifecycle::new_map` |
| `bf050` | claims a name, with no bound of its own | `boot::object_queries`; past the table nothing is written, the object stays unnamed and the log says so |
| `bf090` | gives a name back: a walk over the scenario's count | `boot::object_state_methods`; stops at the table's end |
| `bb760` | the object of a name | `boot::object_state_methods`; for scripts `engine::hs_runtime` |
| `bb670`, `bf0f0` | create a named placement | `boot::object_lifecycle_methods` |
| `20a130`, `29fd80`, `29fdd0` | an object list of a name; create anew; destroy | `boot::script_runtime_methods` |
| `c38e0` | the light of a name | `boot::render_submission_methods`; for menus `render_bridge::native_hud` |
| `11c380` | the object a trigger volume is attached to | `sim_collision_bridge::clusters::locations`, `engine::hs_runtime`, `engine::players_seam` |

An image with the whole game in it (`H2_LIFT_PRUNE=0`, the device packages)
holds the originals of the `boot` rows, which stop at 640. Boot installs
ours over them (`install_object_name_methods`), except under
`H2_POOLS=original`.

The table takes `0x1600` bytes more of the block than the original's, which
has [room for it](../pool-sizes/notes/2027-01-01-game-state-block-room.md).
Without room, `b67c0` makes 640 and `object_names::keep_retail` stops every
reader there. A test against a lifted body holds
`object_names::at(ObjectLimits::RETAIL.names)` while it runs.

## Visit marks

A walk that must reach each object once bumps a generation and stamps
each object it reaches with it. Retail's layout (`b67c0` clears all
`0x802` words from `0x4de2f8`):

```text
0x4de2f8  u8   in-use byte, 1 while a walk marks   OBJECT_MARKS_ACTIVE
0x4de2fc  u32  generation, bumped per walk          OBJECT_MARKS_GENERATION
0x4de300  u32  mark of slot n at +4n, 2,048 slots   OBJECT_MARKS
0x4e0300       [OBJECTS], then the structure globals to 0x4e0340
```

Retail's readers do not check the index: it is the handle's low 16 bits,
so in retail's array a slot at 2,048 or above would overwrite
`[0x4e0300]`. `sim_objects::marks` owns
where the marks are:

| Item | What it is |
|---|---|
| `Marks { active, generation, base, slots }` | one placement; `at(handle)` is `base + 4 * (handle & 0xffff)`, `None` past `slots` |
| `Marks::RETAIL` | `0x4de300`, 2,048 slots: retail's array |
| `Marks::sized(base, &limits)` | `limits.slots` marks at `base`; the in-use byte and the generation stay at retail's addresses |
| `install(m)`, `current()`, `reset()` | the placement the entries hand the kernels; `install` refuses (`marks::Refusal`) more than `0x7fff` slots, more than 2,048 in retail's array, an unaligned or wrapping array, or one that overlaps `0x4de2f8..0x4e0340` |
| `at_or_gap(m, handle, walk)` | a reader's mark address; past the array a gap (logged once per walk) and `None`, which the walk treats as marked |

The `b67c0` entry allocates and clears a larger pool's array, then calls
`install` ("Object storage"). The Rust readers take every mark from the installed
placement:

| Reader | Retail | Code |
|---|---|---|
| object spatial visit | `bb050` | `object_callouts::spatial_visit` (`Query::marks`); the register model `engine::sim_physics::visit` |
| visit kernel H, query J | `bb050`, `1697c0` | `sim_collision_bridge::clusters` (`VisitQuery::object_marks`, `slots`), `queries::query::clusters`, the prediction spans in `queries::query::native` |
| volume query | `16a440` | `sim_collision_bridge::queries::volume_query::object` |
| view object rows | `1320f0` | `render_bridge::native_scene_lists::object_rows` |
| AI clump marks | `263210`, `269250`..`26a740` | `sim_ai::clumps::{upkeep::mark, membership::visit}` |
| entry J's render sample | | `engine::sim_lightmap::VisitMarks` |
| cluster objects, mark object, marker children, aim candidates, players' BSP pass | `bb430`, `bec70`, `13c5a0`, `1a54a0`, `14b6a0` | `sim_objects::mark_walks` (typed entries in `sim_bridge::sim_object_callouts`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Marks readers") |

No lifted code reads or writes the marks array. The aim candidates' object list (`1a54a0`, `push 0x800` at `0x1a5595`)
holds `mark_walks::aim_object_capacity(marks)` handles: retail's `0x800`,
or one per slot of a larger pool, in a frame of `0x410 + 4 * capacity`
(`aim_frame`), so `bb430` lists every object a cone reaches and the
players' roots fit after them.

`sim_collision::layout::OBJECT_MARKS` and `OBJECT_MARK_SLOTS` name
retail's array for the kernels' tests; the kernels take the array and the
slot count as arguments. `sim_collision::wide_level::MAX_HELD_HITS` (one
held hit per item) is the handle ceiling `0x7fff`, not the pool size.

## Entries

[Object update entry contracts](object-update-entries.md) lists arguments, return values, register use
and stack cleanup by slice. [Register liveness](object-update-liveness.md) covers the registers
a caller can still read on return.

### The item follow

[The item follow](object-update-entries.md#the-item-follow) covers item motion, contacts and the
conditions that wake a resting item.

## Bodies

| Page | Holds |
|---|---|
| [object-update-bodies-core.md](object-update-bodies-core.md) | Slice 0 resolutions and the bodies of slices 1, 3 and 4: the walks and dispatchers, function values and change colours, and the post-update shell. |
| [object-update-bodies-types.md](object-update-bodies-types.md) | The bodies of slices 8, 11, 5 and 6b: the damage update, the item, scenery, device, machine, crate, creature and projectile updates, and the lights. |
| [object-update-bodies-units.md](object-update-bodies-units.md) | The bodies of slices 6a, 9, 10, 6c, 7a and 7b: the unit update, the weapon, the vehicle and the biped. |
| [object-update-liveness.md](object-update-liveness.md) | The register liveness scan over every entry and call site of the object update bodies. |

## Resolved in slice 0

In [object-update-bodies-core.md](object-update-bodies-core.md).

- **Who reads it, and when.** Early-mover record readers: in [object-update-bodies-core.md](object-update-bodies-core.md).
- **Node matrices `bd090`.** In [object-update-bodies-core.md](object-update-bodies-core.md).
- **Phase `c0b00`.** In [object-update-bodies-types.md](object-update-bodies-types.md).

## Slice 1 bodies

In [object-update-bodies-core.md](object-update-bodies-core.md).

## Slice 3 bodies

In [object-update-bodies-core.md](object-update-bodies-core.md).

## Slice 4 bodies

In [object-update-bodies-core.md](object-update-bodies-core.md).

## Slice 8 body

In [object-update-bodies-types.md](object-update-bodies-types.md).

## Slice 11 bodies

In [object-update-bodies-types.md](object-update-bodies-types.md).

## Slice 5 bodies

In [object-update-bodies-types.md](object-update-bodies-types.md).

## Slice 6a bodies

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Slice 6b bodies

In [object-update-bodies-types.md](object-update-bodies-types.md).

## Slice 9 body

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Slice 10 body

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Slice 6c bodies

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Slice 7a bodies

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Slice 7b bodies

In [object-update-bodies-units.md](object-update-bodies-units.md).

## Register liveness

In [object-update-liveness.md](object-update-liveness.md).

## Not verified

- That the `Damage` and `Kill` events equal the Live telemetry's hits and
  kills over a recorded match. Both read the same two entries; no match
  has been compared.
- Nodes posed per tick on Waterworks and in co-op campaign (slice 12,
  step 0: a count at `bd090` through the agent API).
- That no other DEFER setter exists outside the `or` forms scanned (a flags
  byte copied whole from another header, or a computed store, would not
  match). A differential run of the walks with DEFER watched would show it.
- The purpose of the definition flags bit 6 and of body `+d8` bit 0 (L),
  and whether the replicated transform `a9570` applies ever runs outside
  distributed modes.
- Whether the type callbacks behind slots `+70`, `+74`, `+78` and `+7c`
  draw from the RNG (not followed here; slices 4 and 6 read them).
- Liveness through the indirect jumps listed above, and of `xmm0` and x87
  state at every site.
- Whether charging Rust bodies to the logical clock changes thread
  interleaving in a film (film runs compared with `impl.sim.arena-hash`).

## Related

- [sim-rewrite-objects.md](sim-rewrite-objects.md): the design, decisions
  and slices this page serves.
- [sim-rewrite.md](../sim-rewrite.md): the plan.
- [collision-queries.md](../sim-collision/collision-queries.md): the phase 2 contract page
  (`bb050`, `b8600`, `b87b0` move there).
- [anim-sampling.md](../sim-anim/anim-sampling.md): phase 1, which shares `bd090`.
- [live-gamestate.md](../../retail/live-gamestate.md): unit and weapon offsets.
- [bots.md](../../live/bots/bots.md): the network mode byte.
- [README.md](../engine/README.md): the engine contract format and fault behaviour.

## Table writers

The object table is a Rust pool ([sim-world.md](../sim-world/sim-world.md)), the table the World holds as its objects store (`sim_bridge::world::objects`), kept level with the guest's objects array by the row seams (`sim_bridge::tick::WorldSeam`). The writers on it are `sim_objects::writers`, each installed over its guest function (`sim_bridge::sim_object_writers`, `replaces_guest`) as `alloc_synced`, `free_synced` and `detach_synced`: the table's allocation state is checked against the array (`ObjectTable::agrees_with`; a table that disagrees is imported whole), the objects the writer reads are re-read (`ObjectTable::refresh`), the writer runs, and the slots it changed are written to the arena (`ObjectTable::scatter_slots`, the table's dirty slots). The object memory pool's header (`[4de2ec]`) and block headers are store state too (`sim_objects::heap::BlockPool`, saved in the objects section): the writers allocate, free and compact blocks on the store and touch no guest memory, and the changed block headers are scattered with the slots. `18e470` is every pool's compaction: for the objects' pool the table is read in whole, the blocks slide down on the store and the moved bodies and headers are written (`writers::compact_synced`); another pool is compacted in guest memory (`pool::compact`). `pool::alloc` and `pool::compact` stay as the guest-memory form the store's allocator is tested against (`heap/tests.rs`):

| Function | Point | Writer |
|---|---|---|
| `b9890` | `OBJECT_DETACH` | `detach_from_parent`: cuts the object out of its parent's child list (`be650`), clears header flag bit 7, parent `+14` and byte `+18` |
| `bc300` | `OBJECT_BODY_FREE` | `free_object`: clears the header flags, cuts the body's block out of the object memory pool (`BlockPool::free_body`; in the guest `[4de2ec]`: free bytes `+30`, lowest `+34`, highest `+38`; block links `-8`, `-4` before the body) and deletes the datum |
| `bc280` | `OBJECT_BODY_ALLOC` | `alloc_object`: `datum_new` with the body size in the header, then `BlockPool::alloc` (`18e2b0`) for a block the size of the body plus its `0x10` byte header (and `0x10` more of stamp when pool byte `+3f` is set), rounded up to 16: a gap between two blocks (`18e690`, `18e4f0`) when byte `+3d` is set, else below the lowest (`18e600`), else above the highest (`18e560`); the block keeps the datum's body pointer address as its owner (`+4`, unless byte `+3c` fixes the pool) and the body is zeroed. A full pool deletes the datum again and answers none |
| `18e470` | `OBJECT_POOL_COMPACT` | `ObjectTable::compact_pool` over `BlockPool::compact` (`pool` in `edi`; the collector's pass `bf360` and the finalize tail call it): each block, lowest first, slides down to the region's base (`+28`) when it is above it, and its owner's body pointer is rewritten; the links, the lowest (`+34`) and the highest (`+38`) are rewritten. A fixed pool is left alone |

The array is `data_new("object", 2048, 12)` (`b67c0`), so its first salt is `0x626f | 0x8000`. The typed object creation (`b7b40`) calls `bc280` as a guest call, so the hook answers it. Not yet in Rust: the pool's resize (`18e340`) and the collector's driver `bf380`, which stays a segment body over the passes' guest calls.
