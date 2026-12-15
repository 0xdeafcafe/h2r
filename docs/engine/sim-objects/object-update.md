# Object update: entries, conventions and liveness

Status: Partly built. Slices 1, 3, 4, 5, 6a, 6b, 6c, 7a, 7b, 8, 9, 10 and 11 have bodies in the body table (table below); the other slices of [sim-rewrite-objects.md](sim-rewrite-objects.md) add the rest.
Code: `crates/engine/sim-objects` (kernels and typed views, no `runtime` dependency: `src/wake.rs` the wake leaves, `src/wake/early_mover.rs` the early-mover wake, `src/object_getters.rs` the getters and node-mask leaves, `src/events.rs` the tick's events, `src/damage.rs` the damage and kill event reads, `src/damage_update.rs` the damage update kernel, `src/bounds.rs` the bounds kernel, `src/functions/curve.rs` the tag-function curve evaluator, `src/base_import.rs`, `src/unit_import.rs` and `src/biped_import.rs` the `obje`, `unit` and `bipd` function imports, `src/functions/values.rs` the import dispatcher, export evaluator and change colours kernels, `src/phase.rs` the walks' working set), `crates/engine/engine/src/sim_objects` (the guest boundary: `BODIES`, `drive`, `supported`, retail frame helpers; `walks.rs`, `object.rs`, `wake.rs` the slice 1 bodies; `functions/` the slice 3 bodies, `functions/parity.rs` the curve evaluator's capture arm; `damage.rs` the event recorders; `item.rs`, `scenery.rs`, `device.rs`, `machine.rs`, `bloc.rs`, `creature.rs`, `projectile.rs`, `projectile_step.rs` the slice 11 bodies over `sse.rs` (scalar SSE on the guest registers) and `alu.rs` (shift and 16-bit flag idioms); `weapon/` the slice 9 body, one file per state group; `vehicle.rs` the slice 10 bodies; `biped/` the slice 7a bodies, `biped/post/` the slice 7b bodies; `post.rs`, `pose.rs`, `bounds.rs`, `transform.rs` the slice 4 bodies over `xform.rs` (the node-matrix rows); `unit.rs` the aim update `c7840` (`sim_physics::unit_aim::step`); `unit_state/` the slice 6b bodies; `unit_anim.rs` the slice 6c body; `native_walk.rs` the walk table and its counters), `crates/engine/sim-bridge/src/sim_objects.rs` (installer), `crates/engine/sim-bridge/src/sim_type_imports_a.rs` (the function imports' typed entries, differential in `sim_type_imports_a/tests.rs`), `crates/engine/sim-bridge/src/callouts.rs`, `sim_projectile.rs`, `sim_damage_update.rs` and `sim_function_values.rs` (the typed entries), `crates/engine/engine/src/lights_seam` (the lights' `World` row). Tests: `crates/engine/engine/src/sim_objects/native_walk/tests.rs` (the walk table, its float-free bodies and its counters), `crates/engine/sim-objects/src/phase.rs` (the working set), `crates/engine/engine/src/sim_objects/tests.rs` (the dispatcher, guarding, finalize and a leaf on a synthetic pool), `crates/engine/engine/src/sim_objects/functions/tests.rs` (the slice 3 helpers and the import dispatcher on synthetic memory), `crates/engine/engine/src/sim_objects/functions/curve_tests.rs` (the curve kernel against the `function_eval` oracle, and the arm's counters), `crates/engine/engine/src/sim_objects/damage/tests.rs` (the recorders), `crates/engine/engine/src/sim_objects/biped/tests.rs` (the slice 7a leaves, and the biped update's frame, callouts and stores), `crates/engine/engine/src/lights_seam/tests.rs` (the lights row's callees, callouts and stores on a synthetic light array), `crates/engine/sim-bridge/src/sim_objects.rs` (the installer, the guard, the event observers, and resumes at a body's sites on the unit shell), `crates/engine/sim-bridge/src/sim_function_values/tests.rs` (the import dispatcher, export evaluator and change colours entries against their lifted bodies), `crates/engine/engine/tests/sim_objects_differential.rs` (fused transcripts and mixed frames against the lifted original for every slice 1, slice 3, slice 4, slice 5, slice 6a, slice 6b, slice 6c, slice 7a, slice 7b, slice 8, slice 9, slice 10 and slice 11 root, comparing the integer registers, flags, memory, MXCSR, XMM registers and x87 state at every callout and return (`FLOAT_OPT_OUT` lists the roots that do not, each with its reason), feature `differential`), `crates/engine/sim-objects/src/wake/tests.rs` (the wake kernels), `crates/engine/sim-objects/src/damage/tests.rs` (the event reads), `crates/engine/sim-objects/src/bounds/tests.rs` (the bounds kernel), `crates/engine/engine/src/sim_objects/bounds/tests.rs` (`bdef0` against that kernel), and the views in `crates/engine/sim-objects` and `crates/engine/sim-state`.
Native only, no switch.

[sim-rewrite-objects.md](sim-rewrite-objects.md) describes phase 3 of the
simulation rewrite. At every callout and return the object update must
match retail's `esp`, frame slots read later and eight integer registers.

## Bodies by slice

| Slice | Bodies | Left as callouts |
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

The walk table installs with every body (`engine::sim_objects::native_walk::TABLE`, installer `sim_bridge::sim_objects::install_walk`), but the three walks and the type update `108c60`, which are typed entries ([Typed guest callouts](#typed-guest-callouts); `sim_bridge::sim_walks`). No switch runs the guest's walks: a call outside the float environment (a type callback) is counted as `float_env` and the Rust still answers. The post-update shell `bc5e0`, `bef30` and `be1d0` are typed entries (`sim_bridge::sim_post_pose`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Post-update shell and node matrices"), guest calls from the walk bodies, and so are the node matrices `bd090` (same module): its pose leaves and its skeleton walk run in Rust, and the installed table leaves its body out. The differential tests (`walk_table_roots`, `walk_table_types`) call the lifted walks directly as the reference.

The node-matrix lookup, four node-mask operations, animation and attachment checks, typed object lookup, the four wake leaves and the early-mover wake are typed entries (`sim_bridge::sim_wake_getters` over `sim_objects::object_getters` and `sim_objects::wake`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Wake leaves and getters"). The installer marks these entries as complete replacements, so the shared image leaves out their lifted bodies, and the body table leaves out their register-level bodies.

| In Rust | The guest's |
|---|---|
| walks (`native_walk::POINTS`): the per-object updates `bc470` and `bc820`, the node matrices `bd090` (the typed entry's oracle, left out of the installed table), the type dispatchers but `108c60`, the wake leaves, the early-mover wake `109580`, the eight leaves `bd090` calls (below), the walks' callouts ("Walk callouts"), the object delete group `b8540`, `b83b0` and `b8460` (typed entries) | change colours `be8e0` (a typed entry, `sim_bridge::sim_function_values`), the rest of the post-update shell (`bdef0`), functions, lights; finalize's `fd910` |
| type callbacks (`native_walk::TYPES`): the unit update `c6b30` (slot `+40` of `unit`, which bipeds and vehicles inherit) with every body of slices 6a, 6b and 6c, the aim update `c7840` among them; the biped post-physics update `dd990` (slot `+44`) with every body of slice 7b (the biped update `dd360` is the typed entry `sim_bridge::sim_biped::update`); the weapon update `fdfb0` (slot `+40`, slice 9); the item level `10b4d0` (slot `+40` of `item`, run first by weapons, equipment and garbage, which have no other slot); the vehicle update `efde0` with `f1320` and `f06c0` (slice 10); the projectile update `f8de0` with its step `f8eb0`, the crate update `11bce0` and the creature update `118700` (slot `+40`) and post-physics update `118b80` (slot `+44`) (slice 11); the vehicle and device pose slots `f0f50` and `107000` (slot `+6c`, "Slot pose callees"), the after-root slots `112dc0` (`unit`) and `10a390` (`scen`) | the unit tree's own guest callees ([object-update-bodies-units.md](object-update-bodies-units.md)), the creature's AI calls, the machine's slot `+48` query `115a40` (no dispatcher calls it), the unit pose `112070`, the pose slots' own callees `f0760` and `1c6f60` |

Units, bipeds and weapons first because a multiplayer game is mostly
them: each player is a biped (a unit) with two weapons, and the dropped
and spawned weapons are on the map besides. Then what else a multiplayer
map holds: equipment, vehicles, projectiles and scenery, and finalize,
which runs both updates of every new object (a spawned weapon, a thrown
grenade). In the Waterworks attribution
([sim-10x.md](../../live/sim-bench/notes/sim-10x.md), "the Lockout budget model")
units are 6.66% of the thread, bipeds 2.74%, vehicles 2.85% and weapons
1.46%. A biped's update is its unit level `c6b30` then `dd360`, and a
vehicle's its unit level then `efde0`, all Rust.

Then the device family, which multiplayer maps place as doors, lifts and
switches and the campaign everywhere. A machine's update is its device
level `106790` then `1152e0`; a control's and a light fixture's is the
device level alone. Crates and creatures close the type table: every
slot `+40` and `+44` callback is then Rust.

- **The aim hand-off:** the animation subsystem implements `c7840`, so the installer takes `native_walk::WITHOUT_AIM` (the table without it, built from `TABLE`; `sim_bridge::sim_objects::walk_table`), as `sim_bridge::sim_objects::table` does for the full table.
```
entry or site of a table body at pc
  float-free body (the walk bodies)             -> Rust, fused into each next table body
  a type callback, float env holds            -> Rust, fused the same way
  a type callback, float env fails            -> refused: float_env; the guest runs that call
                                                 (entry) or the rest of it (site), and the
                                                 caller's Rust frame resumes at its site
```

- **Answers:** the Rust runs every segment it is given. Nothing is predicted or compared; the disc differential harness is the proof, in `crates/engine/engine/tests/sim_objects_differential.rs`, at the default float environment and with flush to zero and denormals as zero: `walk_table_roots` (the five walk roots over the walk table, finalize over 24 cases with its deletion events counted) and `walk_table_types` (the roots `c6b30` over the slice 6a, 6b and 6c dressings, `c60c0` with and without `c7840`, `fdfb0`, `dd990`, `10b4d0`, `efde0`, `f8de0`, `f8eb0`, `cba50` and `111650` over their dressings, `11bce0`, `118700` and `118b80` over the slice 11 dressing, and the two dispatchers over a biped, a vehicle, every type, and every type with its machines, controls and light fixtures device-dressed, with every body outside the table a callout); `walk_table_getters` and `node_matrix_getters` run each `bd090` leaf as a root over the dressed pool, against the lifted original's registers, flags and memory.
- **Float-free bodies:** the walks (finalize too), the updates and the dispatchers make no float instruction, so `Table::float_free` marks them and `Table::supports_at` lets them run whatever MXCSR and the x87 hold. The type callbacks check `engine::sim_objects::supported`.
- **The `bd090` leaves** (`sim_objects::object_getters`, entries in `sim_bridge::sim_wake_getters`): `bd090` calls up to 15 guest functions per object. Eight are small leaves that call nothing and make no float instruction, so each is a typed entry the guest's own callers reach through its hook, and the typed `bd090` runs its kernel in place (`sim_bridge::sim_post_pose`). Each makes the memory stores retail does, the pushes below its entry `esp` included (`ebx` and `edi` for `bfed0`, `esi` and `edi` for `badc0`), and answers retail's `eax`, upper bytes included where retail sets only `al`; `ecx`, `edx` and the flags are not answered (no site in the [liveness scan](object-update-liveness.md) reads them). `bfed0`'s clear runs upwards: the direction flag is clear at every call, as the ABI has it.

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

  `badc0` is not a `bd090` callee: the item, weapon, projectile, biped post-update and after-root bodies call it, and so do guest callers and the effect and sound bodies, which reach it through its hook.

  The other seven are larger. Six have leaf ports ([pose-callees.md](../engine/pose-callees.md)): `e1670` (with the fade `1ec640`), `1d3920` (component nodes), `16d940` (the orientation seed), `1c6440` (calls `1daea0`), `a98b0` and `a9940` (the motion position and basis); a port declines where its callee reaches guest code. The animate `bdb60` is a typed entry with a kernel (`sim_objects::post_pose::animate`) that the typed `bd090` runs in place: its count trim `13e530` and type pose `109050` are Rust, and its element `1daea0`, base pose `1cd590`, layers `bd970` and blend `1d9470` are guest calls ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md#post-update-shell-and-node-matrices)).
- A float environment outside the body's assumptions is counted as `float_env`. The Rust body still answers the call.
- **Shared points:** a type callback another feature hooks too is guarded (`Table::guard`, through `HookRef::when_shared`), so the dispatcher's call goes through the chain and that feature's hooks run around the body. The opt-in creature probe's (`game::actor_net::creature`) on `118700` and `118b80`, which skip a replica's update. The Assassins skull gate at `c683f`, inside `c6810`, is read by the body itself (`engine::skull_gate`).
- The pre- and post-physics walks, node matrices, function value and direction clamp use runner continuations for their callouts. The continuations finish the retail frames in Rust. Their hooks carry `replaces_guest` and register no image resumes ([lift-pruning.md](../../recompiler/emit/lift-pruning.md#the-replaced-list)). Finalize and the per-object updates still register image resumes.
- **Events:** finalize appends an `ObjectDeleted` before each `b83b0` ("Slice 8 body"), so the walk table's installer empties the buffer at `GAME_TICK`'s entry (one extra chain beside the table's, `sim_objects::walk_chains`). The `Damage`, `Kill` and `ActorKilled` observers are always recorded.
- **Callouts:** a table body with image resumes calls the guest in place (`sim_bridge::sim_objects::drive_in_place`, `ExecCtx::call_inline`) and the Rust carries on at the site; the runtime leaves it to the runner, by a named fallback, when the runner would have work ([sim-10x-callouts.md](../../runtime/sim-10x-callouts.md)).
- **Counters:** `native_walk::stats`, per body: segments the Rust ran, calls refused by reason, callouts back in place (`inline`) and callouts left to the runner by fallback (`left`). `sim.arms` reports one arm per body, `objects.walk.<entry>` (`answered` the segments, `declined` the refusals).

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

- `engine::sim_objects::BODIES` lists every body: its point, its entry,
  its retail return sites. Lanes append one row block per slice.
- `engine::sim_objects::drive` is the one local dispatcher: a call or
  return between two enabled bodies stays in Rust; anything else returns a
  `TransferAbi` to the runtime.
- `sim_bridge::sim_objects` registers each body's entry and sites. A call outside
  the float environment is counted and the Rust still answers. A per-function port at a point a body
  owns (`sim_physics::PORTS`, `sim_native::ENTRIES`) stands down while the
  switch is on (`sim_bridge::sim_objects::owns`). The ports the slice 1
  bodies replaced (the two walks and the two per-object updates),
  change colours, the unit update's shell `c6b30` and the light record
  update `c0c80` that slice 5's body takes over, are in
  `sim_physics::ORACLES`: never installed, kept as test oracles. The
  unit aim body shares `sim_physics::unit_aim::step` with the animation
  subsystem. With both switches enabled, the object dispatcher hands
  calls to `c7840` to the animation hook. The individual aim port is
  available when both subsystems are off. The
  function value, import and base import ports
  (`sim_native::object`, `sim_native::object_base`) are not installed
  either; `tests/sim_native_differential.rs` keeps them as oracles. The
  node-matrix port `sim_physics::node_matrices` is the `bd090` body's
  code (`pose.rs` runs it), so the port
  `sim.port.pose_matrix` installs only where no body owns its point.
- A body whose point another feature hooks too is guarded
  (`Table::guard`, which each body's implementation registers with
  `HookRef::when_shared` and the plan installer calls through
  `hooks::install::guard_shared_bodies`): `drive` hands calls into it to the
  runtime, so the point's chain runs its hooks around the body. The Halo
  1 health model's `before` and `after` on `OBJECT_DAMAGE_UPDATE` make
  that body guarded whenever both are on.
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
it still calls. It replaces a register-level body: the point gets an
async entry (`Builder::implement_async`) instead of a segment, and the
body leaves the installed table, so a body that calls the point hands
the call to the runtime and the typed entry answers it.

```
guest caller ──call──▶ point ──▶ async entry (Cx)
                                   │ kernel(host).await
                                   ├─▶ host.method().await ──▶ GuestCall ──▶ guest callee
                                   │                      ◀── Regs ◀──────┘
                                   └─▶ Ret { eax, pop }
```

| Typed entry | Kernel (pure) | Live host (`sim-bridge`) | Replaces |
|---|---|---|---|
| `f8de0` `PROJECTILE_UPDATE` | `sim_objects::projectile::update` | `sim_projectile::ProjectileCalls` | `engine::sim_objects::projectile` |
| `b9b90`, `1c4b00` (replica settle, component sync); `fc030` (collision); `17c0e0` (contrail point spawn); `f87f0` (target point); `fc330` (detonation), `fcbc0` (effect spawn), `fcea0` (sound spawn); `faa60` (hit) | `sim_objects::{projectile_sync, projectile_collide, trail_spawn, projectile_target, projectile_detonate, projectile_hit}` | `sim_projectile_tree` (over `sim_damage_appliers::callees::Rt`) | (none: the lifted body stays only as the differential's original; `sim_projectile_tree/tests.rs` and its `tests/spawn.rs`, `tests/target.rs`, `tests/ends.rs` and `tests/hit.rs` run each entry against it through `lifted_diff`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Projectile tree") |
| `b6f10`, `b7060`, `b7150` `OBJECTS_PRE_PHYSICS`, `OBJECTS_POST_PHYSICS`, `OBJECTS_FINALIZE`; `108c60` `OBJECT_TYPE_UPDATE` | `sim_objects::object_walks::{pre_physics, post_physics, finalize, type_update}` | `engine::tick_phases::object_walks` | (none: the register-level bodies are gone from the installed table, `engine::sim_objects::{walks, object}` stay as test oracles; `sim-bridge/src/sim_walks/tests.rs` runs each entry against the lifted body through `lifted_diff`). The entries are `replaces_guest`. The walks read the objects array, the list and the headers through the host at retail's points (the high-water mark and the bitmap once per scan, never cached across a callout) and call `bc470`, `bc820`, `109580`, `109660`, `fd910`, `b83b0`, `b8460`, `bf380` and each type slot as guest calls; finalize records its `ObjectDeleted` event before each delete. Each guest entry returns retail's `eax`. These entries serve the guest's other callers; the tick runs the walks as its `World` rows ([The tick's object rows](#the-ticks-object-rows)) |
| `b7360`, `baf80`, `bba20`, `bc7b0` (wake leaves), `109580` `OBJECT_EARLY_MOVER_WAKE`; `b6780`, `b8bd0`, `badc0`, `bf5a0`, `bfc90`, `bfe20`, `bfe80`, `bfed0`, `bff10` (getters and node-mask leaves) | `sim_objects::wake::{wake, root, wake_for_post, wake_children, early_mover}`, `sim_objects::object_getters` | `sim_wake_getters` (`Live` for `109580`'s `bb050`; the rest call nothing) | `engine::sim_objects::{wake, getters}`, left out of the installed table; `sim-bridge/src/sim_wake_getters/tests.rs` runs each entry against its lifted body through `lifted_diff` |
| `10a2f0` `SCENERY_UPDATE` | `sim_objects::scenery::update` | `sim_scenery::SceneryCalls` | (none: the register-level body is gone; `sim-bridge/src/sim_scenery/tests.rs` runs the entry against the lifted body through `lifted_diff`) |
| `106790` `DEVICE_UPDATE` | `sim_objects::device::update` | `sim_device::DeviceCalls` | (none: the register-level body is gone; `sim-bridge/src/sim_device/tests.rs` runs the entry against the lifted body through `lifted_diff`) |
| `1152e0` `MACHINE_UPDATE` | `sim_objects::machine::update` | `sim_machine::MachineCalls` | (none: the register-level body is gone; `sim-bridge/src/sim_machine/tests.rs` runs the entry against the lifted body through `lifted_diff`). The entry is `replaces_guest`; its x87 sums (the cycling rate, the door's `fistp` word) run on the `x87` crate under control word `0x027f`, and the callouts that fill a block use retail's frame addresses under the entry's `ESP`. `115a40` (slot `+48`) is the lifted body's |
| `109660` `OBJECT_EARLY_MOVER_RECORD` | `sim_objects::mover_record::update` | `sim_mover_record::MoverCalls` | (none: the register-level body is gone; `sim-bridge/src/sim_mover_record/tests.rs` runs the entry against the lifted body through `lifted_diff`). The entry is `replaces_guest`; its record is stored before each callout and reloaded after, and the callees use retail's `0x58`-byte frame under the entry's `ESP` (the inverse's output at `+24`) |
| `d5de0` `OBJECT_DAMAGE_UPDATE` | `sim_objects::damage_update::update` | `sim_damage_update::DamageCalls` | (none: the register-level body is gone; `sim-bridge/src/sim_damage_update/tests.rs` runs the entry against the lifted body through `lifted_diff`). The entry is `replaces_guest`; the Halo 1 health model's `before` and `after` run around it by the point's chain. The body is stored before each callout and reloaded after, the callees that take pointers get retail's `0x80`-byte frame under the entry's `ESP` (the damage owner at `+34` and `+40`, the origin block at `+28`, `da110`'s result block at `+4c`; `d9f70` and `da110` run as the Rust `damage::section` kernels, entered under the frame), and the dword `d8b50` is passed is built over the frame slot at `+24` as retail leaves it |
| `f0f50` `VEHICLE_POSE`, `107000` `DEVICE_POSE`, `10a390` `SCENERY_AFTER_ROOT`, `11bce0` `CRATE_UPDATE`; `112070` `SIM_UNIT_POSE`, `112dc0` `UNIT_AFTER_ROOT` | `sim_objects::poses_crate::{vehicle_pose, device_pose, scenery_after_root, crate_update}` over `SlotHost`; `sim_objects::unit_slots::{unit_pose, unit_after_root}` | `sim_poses_crate::Host` | `engine::sim_objects::{slot_pose, after_root, bloc}`, which stay only for the native walk table; `sim-bridge/src/sim_poses_crate/tests.rs` runs each entry against the lifted body through `lifted_diff`. The entries are `replaces_guest` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Pose slots, scenery after-root and crate") |
| `bc470` `OBJECT_PRE_UPDATE`, `bc820` `OBJECT_POST_UPDATE`, `108cd0` `OBJECT_TYPE_POST_UPDATE`, `109050` `OBJECT_TYPE_POSE`, `1090d0` `OBJECT_TYPE_AFTER_ROOT` | `sim_objects::object_update::{pre, post, type_post_update, type_pose, type_after_root}` over `UpdateHost` | `sim_object_update::Host` | `engine::sim_objects::object`, which stays only for the native walk table; `sim-bridge/src/sim_object_update/tests.rs` runs each entry against the lifted body through `lifted_diff`. The entries are `replaces_guest`. Each callee is a guest call with retail's registers at retail's `ESP`, a type slot the indirect call through the level's descriptor, or the slot's typed kernel run as Rust where the object's `Kind` level and the retail address say so (`f0f50`, `107000`, `10a390`, `118b80`, `dd990`, `112070`, `112dc0`; `object_update::rust_slot`; `dd990` through `UpdateHost::biped_post_update` over `sim_biped::BipedCalls::nested`); the two updates recurse into the children as Rust at the child's retail `ESP`, and `bc820` runs `108cd0` as Rust ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Per-object updates and type dispatchers") |
| `a9570` `OBJECT_REPLICATED_TRANSFORM`, `108a90` `OBJECT_TYPE_NEW`, `fd910` `WEAPONS_DEFERRED_FIRE`, `bf380` `OBJECTS_COLLECT`, `bb050` `OBJECT_SPATIAL_VISIT` | `sim_objects::object_callouts::{replicated_transform, type_new, deferred_fire, collect, spatial_visit}` over `Callout` | `sim_object_callouts::Host` | `engine::sim_objects::callouts`, whose five bodies stay only for the native walk table; `sim-bridge/src/sim_object_callouts/tests.rs` runs each entry against the lifted body through `lifted_diff`. The entries are `replaces_guest`; each guest call reserves retail's frame below the entry's `ESP` ([lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Walk callouts") |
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
- **Tests.** Each typed entry runs against the register-level body it
  replaces, on one image with one set of fake callees, comparing the
  callout log and memory: `sim_effect_bodies/tests.rs`; the projectile kernel against its body in
  `engine::sim_objects::projectile_tests`.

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

The register-level `bf380` of the native walk table
(`engine::sim_objects::callouts::collect`) takes its probe size
(`collect_frame() - 0x10`), scratch size and mode thresholds from `LIMITS`
as well.

The pool's storage is sized from `LIMITS` too ("Object storage").

## Object storage

`b67c0` (`objects_initialize`) is a typed entry marked `replaces_guest`
(`sim_bridge::sim_object_callouts`, point `OBJECTS_INITIALIZE`) over
`sim_objects::object_storage::initialize`, which takes an
`ObjectLimits`; the entry passes `LIMITS`. Everything comes from the
game-state block (`[0x4e6080]`, cursor `[0x4e6084]`, top `[0x4e6088]`):

| Piece | Retail | Sized by |
|---|---|---|
| objects array `[0x4e0300]` | `data_new(0x800, 0xc)` (`16b570`) | `slots` |
| body heap `[0x4de2ec]` | `game_state_pool_new(0x100000)` (`123dd0`) | `heap_bytes` |
| phase state `[0x4de2f4]` | `0x84` bytes, cleared | fixed |
| marks' words `0x4de2f8..0x4e0300` | cleared | fixed (retail's array) |
| handle table `[0x4de2d0]` | `0xa00` bytes (640 words) | fixed |
| cluster tables `[0x4de2e0]`, `[0x4de2d4]` | `1cabc0`: `0x800` bytes of heads, `cluster <name>` and `<name> cluster` arrays of `0x800` | heads fixed; both arrays `slots` |
| a raised pool's marks | none | `4 * slots`, the block's last take |

`1cabc0` runs in Rust for the objects (its guest calls `163ba0`,
`11c9c0`, `296270`); the lights' table still calls it. Its
`mov ebx, 0x800` sizes both the heads and the arrays, but the heads are
one word per structure cluster (`bb430` indexes them by cluster), so only
the arrays scale.

Past retail's size the entry first checks the block
(`object_storage::check_room`): the pool's bytes
(`object_storage::arena_bytes`, with `data_new`'s and
`game_state_pool_new`'s rounding) against `0x3fe000 - used - top`, and
the marks at the cursor against `marks::check`. A refusal logs one gap
and the pool is made at `RETAIL`. A raised pool's marks are installed
(`marks::install`); at `RETAIL` the entry resets them to retail's array.
`LIMITS` is `RETAIL`, so only the tests reach the raised path.

At `RETAIL` the entry matches the lifted body, which runs both `1cabc0`
calls (`the_typed_objects_initialize_matches_b67c0`: the block's image,
its cursor, the globals, the cleared marks). The unit tests in
`object_storage` run `scaled(4096, 0x200000)`: the array's count, the
2 MiB heap, the marks' place, and a block without room.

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

"ABI" is the convention at entry and exit: argument registers, stack
arguments (`stack n` is `[esp + 4 + 4n]` at entry), the result, and the
bytes `ret` pops. All are **C**, read at the entry address and its `ret`
instructions, and cross-checked by the liveness scan below, unless marked.
A register a function leaves unwritten is still part of the contract
(rule 2): the "Reaches `ret` with unwritten" column of the liveness table
lists them.

### Slice 1: walks and dispatchers

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `b6f10` | `OBJECTS_PRE_PHYSICS` | no arguments; `ret` | segment |
| `b7060` | `OBJECTS_POST_PHYSICS` | no arguments; `ret` | segment |
| `b7150` | `OBJECTS_FINALIZE` | no arguments; restores its saved registers, then `jmp bf380` | segment |
| `bc470` | `OBJECT_PRE_UPDATE` | `(object: stack 0) -> al`; `ret 4` | segment |
| `bc820` | `OBJECT_POST_UPDATE` | `(object: stack 0)`; `ret 4` | segment |
| `108c60` | `OBJECT_TYPE_UPDATE` | `(object: stack 0) -> al`, the OR of every slot result; `ret 4`. Slot `+40`, called `(object)` stdcall | segment (indirect callout) |
| `108cd0` | `OBJECT_TYPE_POST_UPDATE` | `(object: edi)`; `ret`. Slot `+44`, called `(object)`. `eax` at return is the address of the last ancestry entry, not a result | segment (indirect callout) |
| `109050` | `OBJECT_TYPE_POSE` | `(object: ebx, stack 0, stack 1, stack 2)`; `ret 0c`. Slot `+6c`, called `(object, s0, s1, s2)` | segment (indirect callout) |
| `1090d0` | `OBJECT_TYPE_AFTER_ROOT` | `(object: ebx, matrix: stack 0)`; `ret 4`. Slot `+70`, called `(object, matrix)` | segment (indirect callout) |
| `112dc0` | `UNIT_AFTER_ROOT` | `(object: stack 0, matrix: stack 1)`; `ret 8`. Slot `+70` of `unit`, which bipeds and vehicles inherit; a typed entry (`sim_bridge::sim_poses_crate`, kernel `sim_objects::unit_slots::unit_after_root`) the type after-root dispatcher also runs as Rust | typed |
| `10a390` | `SCENERY_AFTER_ROOT` | `(object: stack 0, matrix: stack 1)`; `ret 8`. Slot `+70` of `scen`; a typed entry (`sim_bridge::sim_poses_crate`, kernel `sim_objects::poses_crate::scenery_after_root`) | typed |
| `b7360` | `OBJECT_WAKE` | `(object: eax)`; `ret` | typed leaf (`sim_bridge::sim_wake_getters`) |
| `baf80` | `OBJECT_ROOT` | `(object: ecx) -> eax` root ancestor (none in, none out); `ret`; clobbers `ecx`, `edx` | typed leaf |
| `bba20` | `OBJECT_WAKE_FOR_POST` | `(object: eax)`; `ret` | typed leaf |
| `bc7b0` | `OBJECT_WAKE_CHILDREN` | `(object: stack 0)`; `ret 4` | typed leaf |
| `109580` | `OBJECT_EARLY_MOVER_WAKE` | `(mover: stack 0)`; `ret 4`. A `1004`-byte frame made through the stack probe `320560` (`eax` = size), inline in the typed entry | typed; `bb050` a guest call |

How the slice 1 bodies keep the contract is in "Slice 1 bodies" below.

### Slice 3: functions and colours

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `bab40` | `OBJECT_FUNCTION_VALUE` | `(object: stack 0, name: stack 1, value: stack 2) -> al`; `ret 0c` | typed entry (`sim_bridge::sim_function_values`, kernel `sim_objects::functions::values::value`): the override `10aac0`, the import `108d90`, each export's `ba8c0` and the parent's `bab40` are guest calls at retail's `esp` and registers; a native export (flag bit 31) asks `engine::sim_objects::functions::library`; it stores the value and the frame's result byte and answers `al`, `xmm0`'s low lane where retail leaves the value there, and pops the frame; `ecx` is the entry's with the result byte on top, as retail pops it |
| `ba8c0` | `OBJECT_FUNCTION_EVALUATE` | `(record: eax, object: stack 0, value out: stack 1) -> al`; `ret 8`; stores the `f32` at `[stack 1]` on every path except a scripted override | typed entry (`sim_bridge::sim_function_values`, kernel `sim_objects::functions::values::evaluate`); `xmm0` the value stored |
| `108d90` | `OBJECT_FUNCTION_IMPORT` | `(object: stack 0, name: stack 1, value: ebx, active: edi) -> al`; `ret 8`. Stores 0 to `[ebx]` and `[edi]` first, then calls slot `+4c` per ancestry level as `(object, name, value, active)` until one returns non-zero. Clobbers `xmm0` | typed entry (`sim_bridge::sim_function_values`, kernel `sim_objects::functions::values::import`; the slot calls are guest calls); `xmm0` 0 when no level answers |
| `bcc20` | `BASE_OBJECT_IMPORT` | `(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al`; `ret 10` | typed entry (`sim_bridge::sim_type_imports_a::base_entry` over `sim_objects::base_import`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Function imports") |
| `c6b90`, `de3b0` | `UNIT_`, `BIPED_FUNCTION_IMPORT` | `(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al`; `ret 10` | typed entries (`sim_type_imports_a::{unit_entry, biped_entry}` over `sim_objects::{unit_import, biped_import}`) |
| `f6d10` | `VEHICLE_FUNCTION_IMPORT` | the slot `+4c` shape: `(object: stack 0, name: stack 1, value: stack 2, active: stack 3) -> al`; `ret 10`; no register arguments. Calls `d1210`, `f5d70`, `e6fe0`, `f78e0`, `f78b0`, `24590`, `f8070`, `11d580` | typed entry (`sim_bridge::sim_vehicle_import::vehicle_entry` over `sim_objects::vehicle::import`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Type function imports") |
| `ff5f0`, `fbe70`, `106d70`, `11bd60` | `WEAPON_`, `PROJECTILE_`, `DEVICE_`, `MACHINE_FUNCTION_IMPORT` | the slot `+4c` shape; `ff5f0` is also called directly by `c6b90` | typed entries (`sim_bridge::sim_type_imports_b`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Type function imports") |
| `d1210` | `UNIT_IMPORT_FRACTION` | `(unit: eax) -> xmm0`; `ret`. Called by `c6b90` and `f6d10` | typed entry (`sim_bridge::sim_units::leaves::import_fraction_entry`) |
| `d1410` | `UNIT_IMPORT_ANIMATION` | `(unit: eax) -> xmm0`; `ret`. Calls `1c6e30`; `c6b90` its only caller, which runs it inline | typed entry (`sim_type_imports_a::animation_entry` over `sim_objects::unit_import::unit_animation`) |
| `be8e0` | `OBJECT_CHANGE_COLORS` | `(object: stack 0) -> al`; `ret 4` | typed entry (`sim_bridge::sim_function_values`, kernel `sim_objects::functions::values::change_colors`) |
| `13bb90` | `TAG_FUNCTION_SOURCE` | `(function: eax, stack 0, stack 1)`, input in `xmm0` (clamped), result in `xmm0`; `ret 8`. Calls the evaluator `13b390` | callout |
| `13b390` | `FUNCTION_EVALUATE` | `(reference: edi, input: stack 0, range: stack 1) -> xmm0`; `ret 8`. The curve evaluator under every function value, light phase and screen effect ([engine-map.md](../../retail/engine-map/README.md), `function_evaluate`) | the kernel `functions/curve.rs` answers (`xmm0`, the popped frame; `eax`, `ecx`, `edx`, `edi` untouched, flags undefined; `functions/parity.rs` counts); curve kinds 9 and 10 and off-path floats go to the register-level port `function_eval` |

### Slice 4: post-update shell

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `bc5e0` | `OBJECT_COMPONENT_TRANSFORM` | `(object: stack 0)`; `ret 4` | typed entry (`sim_bridge::sim_post_pose`, kernel `sim_objects::post_pose::component_transform`) |
| `bd090` | `OBJECT_NODE_MATRICES` | `(object: stack 0)`; `ret 4`. Calls `1090d0` after the root node matrix (`bd507`) | typed entry (`sim_bridge::sim_post_pose`); the body is its oracle; shared with phase 1b |
| `bdef0` | `OBJECT_BOUNDS` | `(object: stack 0) -> al`; `ret 4` | typed entry (`sim_bridge::sim_transforms`) |
| `bef30` | `OBJECT_ATTACHMENTS` | `(object: stack 0, lights: stack 1, lists: stack 2, recurse: stack 3, keep: stack 4)`; `ret 14`. `bc820` passes `(object, 1, 1, 0, 0)` | typed entry (`sim_bridge::sim_post_pose`, kernel `sim_objects::post_pose::attachments`) |
| `be1d0` | `OBJECT_NODES_NOTIFY` | `(object: eax)`; `ret`. Calls `b8c00`, then `109140` (below) | typed entry (`sim_bridge::sim_post_pose`, kernel `sim_objects::post_pose::nodes_notify`) |
| `b7430` | `OBJECT_SET_TRANSFORM` | `(object, position, forward, up, connect, refresh, notify, value, keep: stack 0..8) -> al`; `ret 24` | typed entry (`sim_bridge::sim_transforms`) |
| `b7740` | `OBJECT_SET_VELOCITY` | `(object: eax, linear: ecx, angular: edi, quiet: stack 0)`; `ret 4` | typed entry (`sim_bridge::sim_transforms`) |
| `b9dd0` | `OBJECT_WORLD_POSITION` | `(object: eax, out: esi) -> eax` (`out`); `ret` | typed entry (`sim_bridge::sim_transforms`) |
| `b9fc0` | `OBJECT_WORLD_BASIS` | `(object: eax, forward: esi, up: edi)`; `ret` | typed entry (`sim_bridge::sim_transforms`) |
| `ba1d0` | `OBJECT_ROOT_VELOCITY` | `(object: eax, linear: ecx, angular: stack 0)`; `ret 4` | typed entry (`sim_bridge::sim_transforms`) |
| `b8c00` | none yet | `(object: eax, count out: stack 0) -> eax` the node matrices (`body + [body+116]`); stores the node count (`[body+114]` ÷ `34`) at `[stack 0]`; `ret 4` | callout |
| `109140` | none yet | `(object: ebx, count: stack 0, matrices: stack 1)`; `ret 8`. Slot `+74`, called `(object, count, matrices)` | callout (indirect) |

How the slice 4 bodies keep the contract is in "Slice 4 bodies" below.

### Slice 5: lights

The light array is a Rust pool, `sim_objects::lights::LightTable` (kind `LIGHTS`, held by the `World`; `import` and `scatter` convert to the guest array). The tick's walk `c1400` (`lights::walk`), the expiry `c3260` (`lights::expire`), the unlink `c3220` (`lights::unlink`) and the record update `c0c80` (`lights::record::update`) are Rust over that pool.

Row 16 is a `World` row (`engine::lights_seam::rows::WALK`): the walk runs over the world's light and object stores, and the guest functions it still needs are declared callees with their stores (the link `c2d00` writes the lights and reads the objects; the owner's function value `bab40` reads the objects). The list removal `1cae40` is `engine::lights_seam::lists::remove` over the lists in guest memory; the owner's root `baf80`, tests `b9ce0` and `b9d20` and colour source `bad50` are `sim_effects::tree` over the objects store; the tag function evaluator `13b390`, source function `13bb90`, packed colour `13bc00` and fade curve `17ca10` are `engine::lights_seam::leaves`; the colour curve `131d60`, blend `131c20` and HSV helpers `1318d0` and `131a00` are `sim_objects::lights::colour`. The guest's other callers of `c0c80` (the attachment walk) run the lifted original.

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `c1400` | `LIGHTS_UPDATE` | no arguments; `ret` | typed entry |
| `c0c80` | `LIGHT_RECORD_UPDATE` | `(light: stack 0)`; `ret 4` | typed entry |
| `c0b00` | `LIGHT_RECORD_PHASE` | `(colour: eax, block: ecx, light: stack 0, input: stack 1, brightness: stack 2, out: stack 3)`; `ret 10`. `c0c80` passes the light element's `+d4` colour triple in `eax` and the definition's `+c0` block in `ecx` | segment |
| `c2d00` | `LIGHT_LINK` | `(light: stack 0)`; `ret 4` | segment |
| `c3220` | `LIGHT_UNLINK` | `(light: eax)`, light array `[4e030c]`, stride `110`; `ret` | segment |
| `c3260` | `LIGHT_EXPIRE` | `(light: stack 0, notify: stack 1)`; `ret 8` | segment |

### Slice 8: damage

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `d5de0` | `OBJECT_DAMAGE_UPDATE` | `(object: stack 0) -> al`, whether anything changed; `ret 4` | typed entry |

How the body keeps the contract is in "Slice 8 body" below.

### Slice 11: small types

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `10b4d0` | `ITEM_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `item`; weapons, equipment and garbage inherit it | typed entry |
| `10b850` | `ITEM_FOLLOW` | `(object: stack 0) -> eax`; `ret 4`. Called by `10b4d0` ("The item follow") | typed entry (`sim_objects::item::follow`) |
| `10d5f0` | `ITEM_SPIN` | `(object: eax)`; `ret`. Called by `10b4d0`, `10b850`, `10cf80` | typed entry (`sim_objects::item::spin`) |
| `10d710` | `ITEM_ATTACHED_MOVE` | `(point: eax, axis: edi, object: stack 0, out: stack 1) -> eax`; `ret 8`. Called by `10b4d0`, `10b850` | typed entry (`sim_objects::item::attached`) |
| `10c880` | `ITEM_CONTACT` | `(velocity: ecx, record: esi, object: stack 0, next: stack 1) -> eax`; `ret 8`. Called by `10b850` | typed entry (`sim_objects::item::contact`) |
| `10a2f0` | `SCENERY_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `scen` | typed entry |
| `106790` | `DEVICE_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `devi`; machines, controls and light fixtures inherit it | segment |
| `1152e0` | `MACHINE_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `mach` | typed entry |
| `115a40` | `MACHINE_SLOT_48` | `(object: stack 0, bits: stack 1, out: stack 2) -> al`; `ret 0c`. Slot `+48` of `mach`; no dispatcher in slice 1 calls it | leaf |
| `f8de0` | `PROJECTILE_UPDATE` | `(object: stack 0) -> al`, always 1; `ret 4`. Slot `+40` of `proj` | typed entry |
| `11bce0` | `CRATE_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `bloc`; kernel `sim_objects::poses_crate::crate_update`, installed by `sim_bridge::sim_poses_crate` | typed entry |
| `118700` | `CREATURE_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `crea` | typed entry |
| `118b80` | `CREATURE_POST_UPDATE` | `(object: stack 0)`; `ret 4`. Slot `+44` of `crea` | typed entry |
| `119380` | `CREATURE_ATTACHMENTS` | `(object: stack 0, out: stack 1) -> al`; `ret 8`. Called by `118700` | typed entry (`sim_objects::creature::leaves::attachments`) |
| `1197b0` | `CREATURE_UNPARENTED` | `(object: stack 0) -> eax`; `ret 4`. Called by `118700` | typed entry (`sim_objects::creature::unparented`) |
| `119bc0` | `CREATURE_SETTLE` | `(object: eax) -> al` | typed entry (`leaves::settle`) |
| `119500` | `CREATURE_QUERY` | `(object: eax, block: edx, action: stack 0)`; `ret 4` | typed entry (`leaves::query`) |
| `1195c0` | `CREATURE_QUERY_AFTER` | `(object: edx, block: ebx) -> eax` | typed entry (`leaves::query_after`, with `119650`) |
| `11a140` | `CREATURE_COUNTDOWN_END` | `(object: ebx)` | typed entry (`leaves::countdown_end`) |
| `f8eb0` | `PROJECTILE_STEP` | `(object: stack 0, velocity: stack 1)`; `ret 8`. The projectile step; called by `f8de0` | segment |

### The item follow

The item update's last callee `10b850`, the spin `10d5f0`, the attached
move `10d710` and the contact `10c880` are Rust kernels
(`sim_objects::item::{follow, spin, attached, contact}`), each a typed
entry marked `replaces_guest` in `sim_bridge::sim_item`. Their Rust
callers call them directly, at the `ESP` the retail call gives them: the
update calls the follow and the spin at its entry's less `0xc0` and the
attached move at less `0xc8`; the follow calls the contact and the
attached move at its frame less `0xc`, and the spin at its frame less 4.
No caller reads the attached move's or the contact's `eax`.

| Entry | Point | ABI | Kernel |
|---|---|---|---|
| `10b850` | `ITEM_FOLLOW` | `(object: stack 0) -> eax`; `ret 4`. Frame `0x13c` | `item::follow::follow` (with `follow_hit`, `follow_turn`) |
| `10d5f0` | `ITEM_SPIN` | `(object: eax)`; `ret`. Frame `0x10` | `item::spin::spin` |
| `10d710` | `ITEM_ATTACHED_MOVE` | `(point: eax, axis: edi, object: stack 0, out: stack 1) -> eax`; `ret 8`. Frame `0xc0` | `item::attached::attached_move` |
| `10c880` | `ITEM_CONTACT` | `(velocity: ecx, record: esi, object: stack 0, next: stack 1) -> eax`; `ret 8`. Frame `0x48` | `item::contact::contact` |

```mermaid
flowchart LR
  F[10b850] --> S[10b360] --> M[109a00 move] --> Q[1697c0 query]
  Q -- hit --> H{kind, floor, slide}
  H -- bounce --> P[b75a0 place]
  H -- rest --> R[10d710, b9b90, rest record or b8bd0/142700]
  Q -- miss --> P
  P --> V[b7740, 1c4b00, spin, bb950]
  R --> V
  V --> T[turn: b8d30/b92d0 or body axes, 30bf0]
```

| Step | What it does |
|---|---|
| Move | velocity `+88` to the frame; `109a00`; gravity off the vertical unless definition `+bc` bit 2 |
| Query | `1697c0` from `+64` along velocity times the step; J's record at the frame's `+58` |
| Contact | every hit: `10c880` weighs the velocity (`1201a0`), plays the definition's effect `+58` (`188180`) and sound `+100` (`1895f0`) at a third of it, clamped to `0..1` |
| Bounce | velocity plus the normal times `-v.n * -1.4` or `-1.8` (cap 15 off ground); a structure surface with flag bit 5 adds its direction (`181db0`); the next position from `168f40` |
| Rest | `10d710` (the node marker turned onto the normal and placed at the point, `b8d30`, `1420f0`, `b92d0`), velocity zeroed, angular velocity along the normal; structure or instance: rest record `+12c` bit 5, `+130..+137`; object: `b8bd0`, `142700`, `+12c` bit 6, `+13b`, `+13c` |
| Spin | axis `+158`, `sin`/`cos` of length times step at `+164`/`+168`, `+12c` bit 4 |
| Turn | with `+12c` bit 4: Rodrigues about `+158` on the marker's matrix or forward `+70` and up `+7c`, then made orthonormal |

Every callee of the follow is a guest call (`item::follow::GUEST_CALLS`).
At the rest record's write it calls `sim_hit_readers::sites::rest_write`
with its frame and the body, where the `ITEM_REST_WRITE` hook sits in the
lifted body ([wide-geometry.md](../wide-geometry.md), "The readers of a
hit's surface"). The differentials are `sim_bridge::sim_item::tests`.


### Slice 6a: unit shell and movement

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `c6b30` | `UNIT_UPDATE` | `(unit: stack 0) -> al`; `ret 4`. Slot `+40` of `unit`; bipeds and vehicles inherit it | segment |
| `c60c0` | `UNIT_MOVEMENT` | `(unit: stack 0) -> al`, whether the aim or look moved; `ret 4` | segment |
| `cba50` | `UNIT_CLAMP_DIRECTION` | `(unit: eax, direction: stack 0, look: stack 1) -> al`, whether it clamped; `ret 8` | typed entry (`sim_bridge::sim_units::leaves::clamp_entry`) |
| `c85c0` | `UNIT_IDLE_TEST` | `(unit: eax) -> al`; `ret`. Called from `c58f0` (slice 6b) | typed entry (`sim_bridge::sim_units::leaves::idle_entry`) |
| `c7840` | `UNIT_AIM_UPDATE` | `eax`, `esi`, `edi` and five stack arguments; `ret 14` | segment |

### Slice 9: weapon

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `fdfb0` | `WEAPON_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `weap`; the item update runs before it | typed entry |

How the body keeps the contract is in "Slice 9 body" below.

Later slices add one block each here, in the same shape.

### Slice 10: vehicle

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `efde0` | `VEHICLE_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `vehi`. Retail's `1984`-byte frame is a `Scratch` below the entry's `ESP` | typed entry |
| `f1320` | `VEHICLE_UPDATE_GATE` | `(object: eax) -> al`; `ret` | typed entry |
| `f06c0` | `VEHICLE_CONTACTS_RESET` | `(buffer: eax)`; `ret` | typed entry |

How the bodies keep the contract is in "Slice 10 body" below.

### Slice 6b: unit state

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `c49b0` | `UNIT_UPDATE_CONTROL` | `(unit: stack 0) -> al`; `ret 4`. `c6b30`'s first call | typed entry (`sim_bridge::sim_units::control_update_entry`) |
| `c58f0` | `UNIT_UPDATE_STATE` | `(unit: stack 0) -> al`; `ret 4`. `c6b30`'s second call | typed entry (`sim_bridge::sim_units::state_update_entry`) |
| `c5eb0` | `UNIT_POWERED_SEATS` | `(unit: eax) -> al`; `ret`. `c6b30`'s fourth call. `ecx` returns with the result in its top byte | segment |
| `ce0c0` | `UNIT_CONTROL_REFRESH` | `(unit: edi)`; `ret`. Called from `c5eb0`; the Halo 1 drive model hooks it, so the body is guarded when that feature is on | segment |

`c49b0` and `c58f0` are typed (`sim_objects::unit_update::{control, state}`), compared with the lifted originals in `sim-bridge/src/sim_units/tests.rs`; `c5eb0` and `ce0c0` are typed in `unit_update::{seats, refresh}`. How the register-level bodies of `c5eb0` kept the contract is in "Slice 6b bodies" below.

### Slice 6c: the rest of the unit

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `c6740` | `UNIT_TIMERS` | `(unit: eax) -> al`, whether a timer was running; `ret` | segment |
| `114c60` | `UNIT_DIALOGUE_UPDATE` | `(unit: eax)`; `ret` | segment |
| `c6990` | `UNIT_TEAM_UPDATE` | `(unit: eax)`; `ret` | segment |
| `d0620` | `UNIT_SEATS_BEGIN` | `(unit: eax, iterator: ebx)`; `ret` | typed entry (`sim_bridge::sim_units::leaves::seats_begin_entry`) |
| `d0690` | `UNIT_SEATS_NEXT` | `(iterator: edx) -> al`; `ret` | typed entry (`sim_bridge::sim_units::leaves::seats_next_entry`) |
| `c6810` | `UNIT_CAMO_UPDATE` | `(unit: eax)`; `ret` | segment |
| `c50a0` | `UNIT_LIGHT_UPDATE` | `(unit: eax)`; `ret` | segment |
| `111650` | `UNIT_ANIMATION_STATE` | `(unit: stack 0, record: stack 1) -> al`; `ret 8`. Called by the vehicle update among others, not by `c6b30` | segment |
| `d0080` | `UNIT_SEAT_FACING` | `(unit: eax, facing: esi)`; `ret`. Called from `c49b0` | typed entry (`sim_bridge::sim_units::kernels::seat_facing_entry`) |
| `110ab0` | `UNIT_WEAPON_HOLD` | `(unit: stack 0) -> al`; `ret 4`. Called from `c58f0` and the AI | typed entry (`sim_bridge::sim_units::kernels::weapon_hold_entry`) |
| `cc010` | `UNIT_CONTACT_TEST` | `(object: stack 0, vector: stack 1) -> al`; `ret 8`. Called from the damage instance `d7b80` | typed entry (`sim_bridge::sim_units::kernels::contact_test_entry`) |
| `ca0b0` | `UNIT_DAMAGE_RESPONSE` | `(object: stack 0, report: stack 1)`; `ret 8`. Called from the damage report `d9640` | typed entry (`sim_bridge::sim_units::kernels::damage_response_entry`) |
| `10dc70`, `10eaf0`, `110fc0`, `113910` | `UNIT_ANIM_SCALES_STEP`, `UNIT_ANIM_WEIGHTS_BLEND`, `UNIT_CHANNEL_NAME_TEST`, `UNIT_ANIM_TIMERS_TICK` | `(unit: eax) -> al`; `ret`. Called from `111650` only | typed entries (`sim_bridge::sim_units::anim_leaves`); `111650` runs their kernels (`unit_update::anim_leaves`) directly |
| `10ee70`, `10eea0` | `ANIM_VECTOR_TAIL`, `ANIM_VECTOR_BIT` | `(vector: edx) -> eax`, `(bit: ecx, vector: edx) -> al`; `ret`. Called from `111650`'s seat chain only | typed entries, run directly the same way |
| `111010` | `UNIT_OVERLAY_ALLOWS` | `(unit: ecx) -> al`; `ret`. Called from `111650` only | typed entry, run directly; `c7070` its guest call |
| `10ee20` | `ANIM_BLOCK_DONE` | `(block: ecx) -> al`; `ret`. Called from `111650` and the biped's post state `113e40` | typed entry, run directly by `111650` and `113e40`; `e6800` inline |
| `10eef0` | `UNIT_DEFAULT_ANIM_NAME` | `(unit: eax, byte: dl, arg: stack 0) -> eax`; `ret 4`. Called from `111650` and the vehicle's `ea8e0` | typed entry, run directly by `111650`; `10f630` inline, `1ce180` its guest call |
| `1103a0` | `UNIT_ANIM_NAME_ALLOWED` | `(unit: stack 0, name: stack 1, byte: stack 2) -> al`; `ret 0xc`. Called from `111650` and `10ff40` | typed entry (`unit_update::anim_state`), run directly by `111650` and `10ff40`; `c7070` its guest call |
| `10ff40` | `UNIT_ANIM_SLOT_REQUEST` | `(slot: ecx; unit, a, b, out, c, d: stack) -> al`; `ret 0x18`. Called from the lifted `c98a0` | typed entry (`unit_update::anim_request`); `1103a0` and `10f430` run as their kernels under retail's call frames, six guest calls |
| `114330` | `UNIT_ANIM_CHANNEL_RESTART` | `(unit: eax)`; `ret`. Called from `111650` (a guest call), `hs_runtime`, the lifted `1101e0` and `113410` | typed entry (`unit_update::anim_request`); `1dbc80` and `1cb410` its guest calls |
| `cd0c0` | `UNIT_ADD_WEAPON` | `(unit, weapon, mode: stack) -> al`; `ret 0xc`. Called from the unit update's weapon refresh (a guest call), the grenade port, the AI spawn and lifted code | typed entry (`unit_update::weapon_add`, `sim_bridge::sim_units::requests`); `101640` as Rust, fourteen guest calls |
| `10f430` | `UNIT_ANIM_NOTICE` | `(flags: eax; object, a1..a6: stack) -> al`; `ret 0x1c`. Called from `111650` and `10ff40` (run directly), `hs_runtime`, the biped kernels (over the biped host, `biped::notice`) and lifted code | typed entry (`unit_update::anim_notice`); `1137b0` as Rust (`biped::notice::speed_of`), five guest calls |
| `c5740` | `UNIT_CAMO_SET` | `(unit: eax; on: stack 0)`; `ret 4`. Called from the light `c50a0` (a guest call from its port), the lifted `cfc90` and `d0e00` | typed entry (`unit_update::camo_switch`); `c5340` and `c5890` as Rust, `189210` its guest call |
| `c5890` | `UNIT_STATE_SOUND` | `(state: ax)`, `ebx` and `esi` passed on; `ret`. Called from `c50a0` (a guest call) and `c5740` | typed entry (`unit_update::camo_switch`); `189210` its guest call |
| `df5f0` | `BIPED_CLEARANCE` | `(object: eax, out: ecx; height, radius: stack)`; `ret 8`. Called from `e18d0` (run directly), the seat aim (`movement_input`, a guest call), the AI and lifted code | typed entry (`biped::clearance`); `b9dd0` its guest call |
| `e18d0` | `BIPED_STATE_FALLBACK` | `(object: eax; push: stack 0)`; `ret 4`. Called from the state 3 step (`state3_step`, a guest call) and lifted code | typed entry (`biped::fallback`); `10f430`, `df5f0`, `30bf0` as Rust under retail's call frames, seven guest calls |
| `e6f90` | `BIPED_STATE4_FINISH` | `(object: eax)`; `ret`. Called from the movement step (`movement_step`, a guest call) and lifted code | typed entry (`biped::state_steps`); `ec0d0` its guest call |
| `e5930` | `BIPED_STATE_TIMER` | `(object: eax)`; `ret`. Called from the movement step (a guest call) and lifted code | typed entry (`biped::state_steps`); `e5980`, `1e54d0`, `e5790` its guest calls, `e5750` its tail jump (`Ret::tail`) |
| `df380` | `BIPED_SEAT_AIM` | `(object: eax; point, from, arg: stack)`; `ret 0xc`. Called from the seat aim (`movement_input`, a guest call), the weapon fire's eye and lifted code | typed entry (`biped::seat_aim`); `a74c0`, `322bd8`, `17ca10`, `de080` its guest calls |
| `10b360` | `ITEM_UPRIGHT` | `(item: stack 0)`; `ret 4` | typed entry (`item::upright`); `30bf0` as Rust, `b75a0` its guest call |
| `10c850` | `ITEM_DROP_RESET` | `(item: ecx)`; `ret` | typed entry (`item::flags`); `b9b90` its guest call |
| `10cf50` | `ITEM_HELD` | `(item: ecx) -> al`; `ret` | typed entry (`item::flags`); no calls |
| `10ca00` | `ITEM_FIRST_COUNTED` | `(out: stack 0) -> al`; `ret 4` | typed entry (`item::flags`); `baeb0` its guest call |
| `10ccc0` | `ITEM_FLAGS_REFRESH` | `(item: eax)`; `ret` | typed entry (`item::flags`); `15e300` its guest call |
| `10b010` | `ITEM_PUSH` | `(item: esi, scale: xmm6; a, b: stack)`; `ret 8` | typed entry (`item::push`); five guest calls |
| `d8b50` | `DAMAGE_RECENT_DECAY` | `(rates: edx, count: esi, pending: ebx, sum: edi; flag: stack 0) -> al`; `ret 4`. Called from the damage update (`sim_damage_update`, a guest call) and lifted code | typed entry (`damage::recent`); no calls |
| `10ca80` | `ITEM_SET_UNIT` | `(item: eax; unit: stack 0)`; `ret 4`. The bots' pickup observer wraps it | typed entry (`item::set_unit`); `10ccc0` as Rust, twelve guest calls |

How the bodies keep the contract is in "Slice 6c bodies" below.

### Slice 7a: biped

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `dd360` | `BIPED_UPDATE` | `(object: stack 0) -> al`; `ret 4`. Slot `+40` of `bipd` | typed entry (`sim_bridge::sim_biped`) |
| `baf40` | `OBJECT_CARRIER` | `(object: eax) -> eax`; `ret` | leaf |
| `e2d80` | `BIPED_TIMER_UPDATE` | `(object: stack 0) -> al`; `ret 4` | segment |
| `1469f0` | `GAME_SECONDS_TO_TICKS` | `(seconds: stack 0) -> eax`, `ecx` the same; `ret 4` | leaf |
| `e68c0` | `BIPED_ACTION` | `(action: ecx, object: stack 0)`; `ret 4` | segment |
| `dd300` | `BIPED_ANIMATION_KIND` | `(name: ecx) -> al`; `ret` | leaf |
| `e4050` | `BIPED_AIRBORNE_TEST` | `(object: eax) -> eax`, 1 or 0; `ret` | leaf |
| `e45e0` | `BIPED_FALL_UPDATE` | `(object: esi)`; `ret` | segment |
| `e4c50` | `BIPED_ANIMATION_STATE_UPDATE` | `(object: edi)`; `ret` | segment |
| `de190` | `BIPED_LOOK_UPDATE` | `(object: eax)`; `ret` | segment |
| `e16b0` | `BIPED_ANIMATION_START` | `(object: stack 0) -> al`; `ret 4` | typed entry (`sim_bridge::sim_biped::callees`, kernel `biped::state1`) the state 3 step `e0ef0` runs |
| `e1a80`, `e0e00` | `BIPED_STATE1_PERIODIC`, `BIPED_STATE1_TICK` | `(object: eax)`; `ret` | typed entries, kernels `biped::state1` the state 3 step runs |
| `e1b60` | `BIPED_STATE1_PLACE` | `(object: edi, position: stack 0, weight: stack 1) -> eax`; `ret 8` | typed entry, kernel `biped::place` that `e16b0` and `e1a80` run |
| `dfa60` | `BIPED_CROUCH_GATE` | `(object: eax) -> xmm0`; `ret` | typed entry, kernel `biped::movement_callees` the movement input `dc5c0` runs |
| `e59e0` | `BIPED_MOVEMENT_VECTORS` | `(object: eax, look: ebx, position: esi)`; `ret` | typed entry, kernel `biped::movement_callees` the movement input runs |
| `e0c70` | `BIPED_CROUCH_WALK` | `(word: ecx, object: ebx)`; `ret` | typed entry, kernel `biped::movement_callees` the movement step `e24f0` runs |
| `e2e90` | `BIPED_STATE_RECORD` | `(object: eax, record: ebx, word: edi, kind, byte, out: stack)`; `ret 0c` | typed entry, kernel `biped::movement_callees` the movement step runs |

How the bodies keep the contract is in "Slice 7a bodies" below.

### Slice 7b: biped post-physics

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `dd990` | `BIPED_POST_UPDATE` | `(object: stack 0)`; `ret 4`. Slot `+44` of `bipd`; the type post update dispatcher runs its kernel as Rust (`UpdateHost::biped_post_update`) | segment |
| `dd7d0` | `BIPED_CROUCH_STEP` | `(object: eax) -> xmm0`; `ret` | segment |
| `dd8e0` | `BIPED_CROUCH_HEIGHT` | `(object: edi, out: stack 0) -> al`; `ret 4` | segment |
| `e0dc0` | `BIPED_CROUCH_FORCED` | `(object: eax) -> al`; `ret` | leaf |
| `e30c0` | `BIPED_GROUND_PROBE` | `(object: ebx)`; `ret` | segment |
| `ddf60` | `BIPED_GROUND_FLAG` | `(object: eax) -> al`; `ret` | leaf |
| `e4680` | `BIPED_JUMP_UPDATE` | `(object: edi) -> al`; `ret` | segment |
| `e4770` | `BIPED_JUMP` | `(object: stack 0) -> al`; `ret 4` | typed jump launch |
| `dd0d0` | `BIPED_PHYSICS_INPUT` | `(object: stack 0, record: stack 1, flag: stack 2)`; `ret c` | segment |
| `e4330` | `BIPED_LANDING_UPDATE` | `(object: eax)`, a speed in `xmm2`; `ret` | leaf |
| `e2fa0` | `BIPED_CONTACT_UPDATE` | `(object: eax, contact: ebx, stack 0 unread)`; `ret 4` | segment |

How the bodies keep the contract is in "Slice 7b bodies" below.

### Slot pose callees

Slot `+6c`, called by the pose dispatcher `109050` as `(object, s0, s1, s2)`. Both slots are typed entries (`sim_objects::poses_crate::{vehicle_pose, device_pose}`, installed by `sim_bridge::sim_poses_crate`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Pose slots, scenery after-root and crate"); their register-level bodies in `engine::sim_objects::slot_pose` serve the native walk table alone. The vehicle pose's channels and callback are typed entries (`sim_objects::vehicle_pose` over `PoseHost` and `SampleHost`, installed by `sim_bridge::sim_vehicle::pose`).

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `f0f50` | `VEHICLE_POSE` | `(object, s0, s1, s2: stack)`; `ret 10`. Slot `+6c` of `vehi`: frames `{s1, s2, s0}` in the 12 bytes below its entry `ESP` and calls `f0760(object, f06e0, &frame)` (`ret c`) | typed entry |
| `107000` | `DEVICE_POSE` | `(object, s0, s1, s2: stack)`; `ret 10`. Slot `+6c` of `devi`; machines, controls and light fixtures inherit it. With a model (definition `+38`) and its graph (model `+4`), stores the graph's definition over `object`; with an animation block (`+12a`) too, calls `1c6f60(1.0, s0, s1, s2)` (`ebx` the channel, `ret 10`) for each live channel at body `+18c` and `+1ac` | typed entry |
| `f0760` | `VEHICLE_POSE_CHANNELS` | `(object, callback, frame: stack)`; `ret c`. Reads the definition (frame `+14`), its model and graph definition (`ebx`; none returns) and the root velocity (`ba1d0` into frame `+18`); with an animation block (`+12a`) it initialises the record at frame `+4c` (`1c62f0`). When the block's animation `+68` differs from body `+400` and its `+74` and `+78` are set, it stores it at `+400` and finds six named channels (`1cb9d0`) into `+404`..`+418` and three indexed ones (`1cc1a0`) into `+41c`..`+424`. Each named channel whose word is not none binds (`1c6470`, manager graph datum in `ecx`, `ret 14`) and calls `callback(object, graph, &record, weight, 0, 1.0, frame)` (`ret 1c`); the weights are body `+35c`, the root velocity projected on the basis `+70`..`+84` over definition `+1f4`, the speed `+354` and the forward speed over `+1f4` or `+1f8` clamped to 0..1, and `+360`, `+364` over `+20c`. The graph's channel list (`1dceb0`) and the three entries at body `+288` (word `+196`, weight `+0`, animation `+194`) bind and call back the same way | typed entry |
| `f06e0` | `VEHICLE_POSE_CALLBACK` | `(object, graph, record, weight, a, scale, frame: stack)`; `ret 1c`. With record word `+6` not none, the animation `1daea0(record +4)`; its byte `+12` (or `[0x12]` when none) picks `1c7100(weight, a, scale, frame[2], frame[0], frame[1])` (`esi` the record; `ret 18`) or, for `ff`, `1c7200` (`ebx` the record, `edx` `frame[2]`; `ret 10`) | typed entry |

### Walk callouts

The callouts the walks, the per-object updates and the type callbacks make that are bodies of their own, in the walk table (`native_walk::POINTS`). Bodies in `sim_objects::callouts`; `109660` and `b7b40` are typed entries ("Typed guest callouts"), and so are `a9570`, `108a90`, `fd910`, `bf380`, its gate `bf1c0`, its root gather `bf240` and `bb050` (`sim_bridge::sim_object_callouts` over `sim_objects::object_callouts`; their bodies serve the native walk table alone; `b7b40` is `sim_bridge::sim_object_new`, its register-level body `sim_objects::object_new` left out of the body table), and the object delete group `b8540`, `b83b0` and `b8460` are typed entries marked `replaces_guest` (`sim_bridge::sim_object_delete`) over the kernels `sim_objects::object_delete::{delete, delete_tree, free_tree}`, so the table leaves their bodies out. The trees call the delete and themselves as Rust, at the `ESP` retail's call gives the callee; every other callee of theirs is a guest call at retail's `ESP` (differential `sim_object_delete::tests`). Every other callee is a guest call, but the two table writers below; `b7b40` makes all 35 of its callees guest calls, `108a90` and `b8540` among them. `bb050` uses SSE, so it is not `FLOAT_FREE`.

| Entry | Point | ABI | What it does |
|---|---|---|---|
| `a9570` | `OBJECT_REPLICATED_TRANSFORM` | `(object: eax)`; `ret` | Nothing unless body `+d8` bit 0. Attached (`+14`): `a9640`. Else a zeroed 40-byte record filled by `a9820(record)` (`ecx` object); bit 0 runs `a9a70`, bit 1 `a9b40(record)`, either `a99f0(record)`; a zero first word, or neither bit, clears `+d8` bit 0. Typed entry |
| `108a90` | `OBJECT_TYPE_NEW` | `(object: ebx, a: stack 0, b: stack 1) -> al`; `ret 8` | Each ancestor at descriptor `+84` with a slot `+2c`, while the result is 1: `slot(object, a, b)` (`ret 0c`). `al` 1 for an empty list. Typed entry |
| `fd910` | `WEAPONS_DEFERRED_FIRE` | no arguments; `ret` | An object iterator (types 4) stepped by `baeb0`; each weapon with body `+16c` bit 0 goes to `fd980(handle)`. Typed entry |
| `b8540` | `OBJECT_DELETE` | `(object: stack 0)`; `ret 4` | Typed entry. `bef30(handle, 1, 0, 0, 0)` when `b9ce0` says no and `b9d20` yes; DELETE on the header; `b8b70`; `10a250` for type 6; `bf090`; body `+a4`, `+a8`, `+ab` none; `15b220(+af)` when set; `109400`, `bb950(0, none)`, `a7a60`, `10ace0` |
| `b83b0` | `OBJECT_DELETE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | Typed entry. `b8540`, the eight callbacks at `468664`, then each child (`+10` along `+0c`): in network mode 4 a child with an owner (`+d4`) is kept, through `cc590` for a biped or vehicle and `b9a90` for the rest when attached (`+14`), and left alone when not; every other is `b83b0(child, 0)`. `top` is never read; `eax` is none |
| `b8460` | `OBJECT_FREE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | Typed entry. With `top` (its low byte): `b9890` when attached, `b7300`, `b87b0` when in the world. Then `d4a60`, `bee60`, `b8460(child, 0)` per child, `146bf0` around `1c37f0` and `278f00` when `+c0` bit 6, `108bf0`, `bc300(handle)`, whose `eax` it returns |
| `bf380` | `OBJECTS_COLLECT` | no arguments; `ret`; frame `2a04` from the probe `320560` | The mode from phase state `+1`/`+2` (asked: 1 or 0), else 3 when the heap's free space is at most `collect_heap_free` (retail `cccc`) or at most `collect_slots_free` (`66`) of `slots` (`800`) are free, else none (the end) when the state's word `+4` is below `32`, else 2 (["Object limits"](#object-limits)). Each pass of `440578` whose type bits hold the mode runs while the gate `bf1c0` says yes: `pre(mode, scratch, size)` once, `main(mode, scratch, size, &done, buffer, 200)`, again while it sets `done`; the scratch and `size` are `collect_scratch` (`2800`). Typed entry; the probe and the gate are no guest calls there |
| `bf1c0` | `OBJECTS_COLLECT_GATE` | `(mode: eax, done: esi) -> al`; `ret` | Mode 1 or below: yes, done 0. Mode 2: yes while the phase state's word `+4` is above `1e`, done 0. Mode 3: yes while the heap's free space is below `pass_heap_free` (`19999`) or the slots above the high water (`[objects+20] - [objects+38]`) below `pass_slots_free` (`cc`); done set below `gated_heap_free` (`6666`) or `gated_slots_free` (`33`). Typed entry (`collect_gate`); `bf380` is its one lifted caller, and `collect` runs it as Rust |
| `bf240` | `OBJECTS_COLLECT_GATHER` | `(mode, scratch, size)`; `ret c` | The root pass's `pre`: the phase state's root list (`+8`, next at body `+1c`) into the scratch, a count then handles, each root with no parent (`+14`) and, on a client, no `+d4`; at most `slots` (retail `cmp edi, 0x800` at `0xbf272`). Typed entry (`collect_gather`); `bf380` calls it as a guest call through its pass table |
| `bb050` | `OBJECT_SPATIAL_VISIT` | seven stack arguments; `ret 1c` | The cluster flood `14a5b0` (or the location's one cluster), then each cluster's collideable list (`b8940`) and other list (`b8a10`): each reference whose type is asked, not yet marked this generation and whose bounds sphere reaches the query's goes to `out`, at most `capacity`. Typed entry; the body is the register-level port `sim_physics::visit` taken into the table, as `bd090` takes `node_matrices`. `sim_native` has no hook here |
| `109660` | `OBJECT_EARLY_MOVER_RECORD` | `(index: ecx, mover: eax)`; `ret` | The early-mover record ("What `109660` writes", [object-update-bodies-core.md](object-update-bodies-core.md)): a typed entry; `1d08e0`, `141590`, `142a60` and `30bf0` are guest calls |
| `b7b40` | `CREATURE_PROBE_OBJECT_NEW` | `(placement: stack 0) -> eax`; `ret 4` | A typed entry over `sim_objects::object_new` (`sim_bridge::sim_object_new`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Object creation"): -1 for a placement whose tag is none, a failed allocation `bc280`, block sizing `bc380` or tag check `1c3930`, or a refusing type new `108a90`; else the new handle, through the setup callees and, when `b8820` says so, `b8540` |

The differential roots (`sim_objects_differential.rs`: `replicated_transform`, `type_new_dispatch`, `deferred_fire`, `object_delete`, `delete_tree`, `free_tree`, `objects_collect`, `spatial_visit`, `object_new`) run each over the dressed pool; finalize's deletion events are counted against the `b9ce0` calls of the shallowest `b8540`.

### Callouts that stay guest in this phase

| Callout | Point | ABI |
|---|---|---|
| `1cd4e0` | none yet | `(animation block: esi) -> al`; `ret` |
| `1ced00` | none yet | `(component record: edi)`; `ret` |
| `1d3920`, `1d44f0` | none yet | three stack arguments; `ret 0c` |
| `b87b0` | none yet | `(object: stack 0)`; `ret 4` |
| `b8600` | none yet | `(object: stack 0, stack 1)`; `ret 8` |
| `baeb0` | `OBJECT_ITERATOR_NEXT` | `(iterator: stack 0) -> eax` the next body or 0; `ret 4` |
| `fd980` | `WEAPON_DEFERRED_FIRE_ONE` | `(weapon: stack 0)`; `ret 4` |
| `320560` | none yet | stack probe: `(size: eax)` |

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
