# Object update entry contracts

Status: Partly built. The tables cover the update walks and their callees.
Code: `crates/engine/sim-objects/src/object_walks.rs`, `crates/engine/sim-bridge/src/sim_object_callouts.rs`.
Tests: `crates/engine/engine/tests/sim_parity.rs`.
Switch: none.

See [Object update](object-update.md) for the execution order, storage and [evidence labels](object-update.md#evidence-labels).

## Entries

"ABI" is the convention at entry and exit: argument registers, stack
arguments (`stack n` is `[esp + 4 + 4n]` at entry), the result, and the
bytes `ret` pops. All are **C**, read at the entry address and its `ret`
instructions, and cross-checked by the [liveness scan](object-update-liveness.md), unless marked.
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
| Move | velocity `+88` to the frame; `109a00` with `ebx` the frame's copy (`+38`), which it rewrites when the item rides a mover; gravity off the vertical unless definition `+bc` bit 2 |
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

`c49b0` and `c58f0` are typed (`sim_objects::unit_update::{control, state}`), compared with the lifted originals in `sim-bridge/src/sim_units/tests.rs`; `c5eb0` and `ce0c0` are typed in `unit_update::{seats, refresh}`. How `c5eb0` keeps the contract is in "Slice 6b bodies" below.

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
| `df380` | `BIPED_SEAT_AIM` | `(object: eax; point, from, arg: stack)`; `ret 0xc`. Called from the seat aim (`movement_input`, a guest call), the weapon fire's eye and lifted code | typed entry (`biped::seat_aim`); the axis test `a74c0` and the curve `17ca10` are Rust (`seat_aim::axes`, `seat_aim::curve`), `322bd8` and `de080` its guest calls |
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

Slot `+6c`, called by the pose dispatcher `109050` as `(object, s0, s1, s2)`. Both slots are typed entries (`sim_objects::poses_crate::{vehicle_pose, device_pose}`, installed by `sim_bridge::sim_poses_crate`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Pose slots, scenery after-root and crate"). The vehicle pose's channels and callback are typed entries (`sim_objects::vehicle_pose` over `PoseHost` and `SampleHost`, installed by `sim_bridge::sim_vehicle::pose`).

| Entry | Point | ABI | Kind |
|---|---|---|---|
| `f0f50` | `VEHICLE_POSE` | `(object, s0, s1, s2: stack)`; `ret 10`. Slot `+6c` of `vehi`: frames `{s1, s2, s0}` in the 12 bytes below its entry `ESP` and calls `f0760(object, f06e0, &frame)` (`ret c`) | typed entry |
| `107000` | `DEVICE_POSE` | `(object, s0, s1, s2: stack)`; `ret 10`. Slot `+6c` of `devi`; machines, controls and light fixtures inherit it. With a model (definition `+38`) and its graph (model `+4`), stores the graph's definition over `object`; with an animation block (`+12a`) too, calls `1c6f60(1.0, s0, s1, s2)` (`ebx` the channel, `ret 10`) for each live channel at body `+18c` and `+1ac` | typed entry |
| `f0760` | `VEHICLE_POSE_CHANNELS` | `(object, callback, frame: stack)`; `ret c`. Reads the definition (frame `+14`), its model and graph definition (`ebx`; none returns) and the root velocity (`ba1d0` into frame `+18`); with an animation block (`+12a`) it initialises the record at frame `+4c` (`1c62f0`). When the block's animation `+68` differs from body `+400` and its `+74` and `+78` are set, it stores it at `+400` and finds six named channels (`1cb9d0`) into `+404`..`+418` and three indexed ones (`1cc1a0`) into `+41c`..`+424`. Each named channel whose word is not none binds (`1c6470`, manager graph datum in `ecx`, `ret 14`) and calls `callback(object, graph, &record, weight, 0, 1.0, frame)` (`ret 1c`); the weights are body `+35c`, the root velocity projected on the basis `+70`..`+84` over definition `+1f4` (SSE gives `0xffc00000` for zero over zero), the speed `+354` and the forward speed over `+1f4` or `+1f8` clamped to 0..1, and `+360`, `+364` over `+20c`. The graph's channel list (`1dceb0`) and the three entries at body `+288` (word `+196`, weight `+0`, animation `+194`) bind and call back the same way | typed entry |
| `f06e0` | `VEHICLE_POSE_CALLBACK` | `(object, graph, record, weight, a, scale, frame: stack)`; `ret 1c`. With record word `+6` not none, the animation `1daea0(record +4)`; its byte `+12` (or `[0x12]` when none) picks `1c7100(weight, a, scale, frame[2], frame[0], frame[1])` (`esi` the record; `ret 18`) or, for `ff`, `1c7200` (`ebx` the record, `edx` `frame[2]`; `ret 10`) | typed entry |

### Walk callouts

The callouts the walks, the per-object updates and the type callbacks make that are functions of their own. Each is a typed entry ("Typed guest callouts"): `109660` (`sim_bridge::sim_mover_record`); `a9570`, `108a90`, `fd910`, `bf380`, its gate `bf1c0`, its root gather `bf240` and `bb050` (`sim_bridge::sim_object_callouts` over `sim_objects::object_callouts`); `b7b40` (`sim_bridge::sim_object_new` over `sim_objects::object_new`); and the object delete group `b8540`, `b83b0` and `b8460` (`sim_bridge::sim_object_delete` over `sim_objects::object_delete::{delete, delete_tree, free_tree}`). All are `replaces_guest`.

The delete and free trees recurse in Rust at the original stack depth. Object deletion clears script variables in Rust, and the free tree releases widgets in Rust. The remaining calls from the delete group use the guest stack at the original depth. `b7b40` makes all 35 of its callees guest calls, including `108a90` and `b8540`.

| Entry | Point | ABI | What it does |
|---|---|---|---|
| `a9570` | `OBJECT_REPLICATED_TRANSFORM` | `(object: eax)`; `ret` | Nothing unless body `+d8` bit 0. Attached (`+14`): `a9640`. Else a zeroed 40-byte record filled by `a9820(record)` (`ecx` object); bit 0 runs `a9a70`, bit 1 `a9b40(record)`, either `a99f0(record)`; a zero first word, or neither bit, clears `+d8` bit 0. Typed entry |
| `108a90` | `OBJECT_TYPE_NEW` | `(object: ebx, a: stack 0, b: stack 1) -> al`; `ret 8` | Each ancestor at descriptor `+84` with a slot `+2c`, while the result is 1: `slot(object, a, b)` (`ret 0c`). `al` 1 for an empty list. Typed entry |
| `fd910` | `WEAPONS_DEFERRED_FIRE` | no arguments; `ret` | An object iterator (types 4) stepped by `baeb0`; each weapon with body `+16c` bit 0 goes to `fd980(handle)`. Typed entry |
| `b8540` | `OBJECT_DELETE` | `(object: stack 0)`; `ret 4` | Typed entry. When `b9ce0` says no and `b9d20` yes, `bef30(handle, 1, 0, 0, 0)` receives the entry `ebx` unchanged. In the delete tree this is the current object's body pointer. DELETE on the header; `b8b70`; `10a250` for type 6; `bf090`; body `+a4`, `+a8`, `+ab` none; `15b220(+af)` when set; `109400`, `bb950(0, none)`, `a7a60`. The Rust function `function_variables::clear_all` (`10ace0`) frees every slot with the matching salted handle when body `+c1` bit 1 is set, then clears that bit. |
| `b83b0` | `OBJECT_DELETE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | Typed entry. `b8540`, the eight callbacks at `468664`, then each child (`+10` along `+0c`): in network mode 4 a child with an owner (`+d4`) is kept, through `cc590` for a biped or vehicle and `b9a90` for the rest when attached (`+14`), and left alone when not; every other is `b83b0(child, 0)`. `top` is never read; `eax` is none |
| `b8460` | `OBJECT_FREE_TREE` | `(object: stack 0, top: stack 1)`; `ret 8` | Typed entry. With `top` (its low byte): `b9890` when attached, `b7300`, `b87b0` when in the world. The Rust function `widgets_delete` (`d4a60`) releases each payload and list node, then clears the head at body `+dc`. Next come `bee60`, `b8460(child, 0)` per child, `146bf0` around `1c37f0` and `278f00` when `+c0` bit 6, `108bf0`, `bc300(handle)`, whose `eax` it returns |
| `bf380` | `OBJECTS_COLLECT` | no arguments; `ret`; frame `2a04` from the probe `320560` | The mode from phase state `+1`/`+2` (asked: 1 or 0), else 3 when the heap's free space is at most `collect_heap_free` (retail `cccc`) or at most `collect_slots_free` (`66`) of `slots` (`800`) are free, else none (the end) when the state's word `+4` is below `32`, else 2 (["Object limits"](object-update.md#object-limits)). Each pass of `440578` whose type bits hold the mode runs while the gate `bf1c0` says yes: `pre(mode, scratch, size)` once, `main(mode, scratch, size, &done, buffer, 200)`, again while it sets `done`; the scratch and `size` are `collect_scratch` (`2800`). Typed entry; the probe and the gate are no guest calls there |
| `bf1c0` | `OBJECTS_COLLECT_GATE` | `(mode: eax, done: esi) -> al`; `ret` | Mode 1 or below: yes, done 0. Mode 2: yes while the phase state's word `+4` is above `1e`, done 0. Mode 3: yes while the heap's free space is below `pass_heap_free` (`19999`) or the slots above the high water (`[objects+20] - [objects+38]`) below `pass_slots_free` (`cc`); done set below `gated_heap_free` (`6666`) or `gated_slots_free` (`33`). Typed entry (`collect_gate`); `bf380` is its one lifted caller, and `collect` runs it as Rust |
| `bf240` | `OBJECTS_COLLECT_GATHER` | `(mode, scratch, size)`; `ret c` | The root pass's `pre`: the phase state's root list (`+8`, next at body `+1c`) into the scratch, a count then handles, each root with no parent (`+14`) and, on a client, no `+d4`; at most `slots` (retail `cmp edi, 0x800` at `0xbf272`). Typed entry (`collect_gather`); `bf380` calls it as a guest call through its pass table |
| `bb050` | `OBJECT_SPATIAL_VISIT` | seven stack arguments; `ret 1c` | The cluster flood `14a5b0` (or the location's one cluster), then each cluster's collideable list (`b8940`) and other list (`b8a10`): each reference whose type is asked, not yet marked this generation and whose bounds sphere reaches the query's goes to `out`, at most `capacity`. Typed entry (`object_callouts::spatial_visit`); `sim_native` has no hook here |
| `109660` | `OBJECT_EARLY_MOVER_RECORD` | `(index: ecx, mover: eax)`; `ret` | The early-mover record ("What `109660` writes", [object-update-bodies-core.md](object-update-bodies-core.md)): a typed entry; `1d08e0`, `141590`, `142a60` and `30bf0` are guest calls |
| `b7b40` | `CREATURE_PROBE_OBJECT_NEW` | `(placement: stack 0) -> eax`; `ret 4` | A typed entry over `sim_objects::object_new` (`sim_bridge::sim_object_new`; [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md), "Object creation"): -1 for a placement whose tag is none, a failed allocation `bc280`, block sizing `bc380` or tag check `1c3930`, or a refusing type new `108a90`; else the new handle, through the setup callees and, when `b8820` says so, `b8540` |

Each runs against its lifted function through `lifted_diff`, in `sim-bridge/src/sim_object_callouts/tests.rs`, `sim_object_delete/tests.rs`, `sim_object_new/tests.rs` and `sim_mover_record/tests.rs`.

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
