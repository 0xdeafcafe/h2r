# HaloScript runtime and builtins

Status: Partly built. The runtime schedules scripts in Rust. Some builtins still depend on guest callees.
Code: `crates/engine/engine/src/hs_runtime/builtins.rs` and `crates/engine/sim-script/src/runtime.rs`.
Tests: `crates/engine/sim-bridge/src/sim_native/hs_differential/builtins.rs`.
Switch: see [runtime switches](../../runtime/switches.md).

The [HaloScript VM](hs_vm.md) evaluates each argument before dispatching a builtin. These tables connect the
script catalogue to the Rust methods, guest calls and memory changes checked against the executable.

## The runtime in the game

`engine::hs_runtime` holds the one runtime of the loaded map: a
`sim_script::ScriptRuntime` (`crates/engine/sim-script/src/runtime.rs`),
which wraps the `hs::vm::Vm`, owns the scripts section the world saves and
restores, and derefs to the VM for the host-control calls (threads, globals,
command threads, strings). Its `initialize`, `update` and `resume` commit
the section when a pass completes; the hooks in `hs_runtime.rs` (guest
mirror, string and global sync, console and command-thread entries) are the
adapters around it. The game's
`hs-runtime` feature (`extensions/game/src/hs_runtime.rs`) replaces the
new-map initialiser `0x002090a0`, so the guest never creates a thread:

| Event | What happens |
|---|---|
| Map load (`0x002090a0`, reached by `0x0020a750` after the string fixup) | The guest's thread records and cells sized for the map (`hs_pool::prepare`); the guest's own early outs and state (threads cleared, `[0x4f9388]` 1, `[0x4f938c]` -1); `Scenario::read_memory`, `Catalog::from_memory` and `VmImage::from_memory` read the loaded map's scripts, the builtin table and the evaluator shapes from guest memory; the limits are the guest arrays' ([Limits](hs_vm.md#what-pins-each-limit-in-the-game)); a cell is created for each scenario global; `Vm::initialize`. A map whose scripts do not read or do not fit is refused by name (below). |
| Tick phase 8 | `hs_update::run`: scripts off returns; else the scheduler pass, then the object-list sweep. |
| Console evaluation with scripts off | The map's scripts load through the guest's new-map entry (so every hook on `0x002090a0` runs), the expression runs on a transient thread, and `hs_runtime::dispose` (`0x00209290`: thread flag cleared, global cells past the externals deleted, scripts off) ends it. |
| Each parked call | A hooked or rebound evaluator only (below): the VM's thread pool and scenario globals are written into the guest pools, the call frame is laid out, the guest evaluator runs, its answer is read back (above). |
| Segment end | The guest's thread records and global cells mirror the VM. |
| Segment start | Scenario globals are read back from the guest cells, so a store hook that changes a cell is seen. |
| Machine snapshot | The VM's `VmState` is a snapshot section; a load rebuilds the VM on the restored map's tables. |
| Checkpoint save | After each script step the VM's encoded state is the world's `hs` extension record (`sim_world::ext::HS`, `engine::hs_runtime::on_state`). `sim_bridge::sim_ext` copies the records into the slot the guest writes, `World::save` and film keyframes carry the record, and `lockstep::hash_sim` folds it into the arena hash. |
| Checkpoint revert | The extension records of the reverted slot come back, then the VM is rebuilt from the `hs` record on the restored map's tables (`game::hs_runtime`, after `sim-ext`'s observer). The guest's own pools hold the mirror the checkpoint copied. |
| [Paired campaign checkpoint](../../runtime/checkpoints.md#paired-campaign-checkpoints) | On a complete full restore the campaign hook checks the loaded arena against the supplied records, then imports the saved VM on the loaded map's tables. A standalone native save has no `hs` record. |

The VM's world queries run inside one `Cx::write` segment over guest memory
(`hs_runtime::GuestEngine`): game time, tick rate, the `+0x1120` gate,
the random seed `[[0x4e7408]]`, object type and name, new object lists
(`0x001ded60`, `0x001dedb0`) and their reference counts, external globals
(`0x0020a2e0`, `0x0020a490` by width through the variable table at
`0x00473468`), and the object marking a stored object global does. Retail
hooks on `0x0020a490` (`HS_GLOBAL_STORED`) run from the VM's write-back
through `hs_runtime::on_global_stored`.

A store hook can set a scalar result that the next expression reads in
the same tick. `GuestEngine::global_written` gives hooks a `StoreMemory`
view that mirrors writes to scenario value cells into the VM immediately.
A byte or short write keeps the high bits of the cell. This lets an AI
command query read its result before the segment ends.

`object_list_from_ai`
(`0x00272ea0`) walks the AI squad, squad-group, actor and member tables in
Rust (`hs_runtime/ai.rs`) and puts each actor's unit and linked object chain
in a new list. A string external global is the guest pointer
(`Engine::external_text`, `Engine::text_address`).

Custom-argument builtins (descriptor flag 2) evaluate their own arguments
and stay `UnsupportedCustom`.

## Builtins in Rust

The evaluators with a body are replaced, so the lift keeps their guest
callees only through `sim_script::natives::GUEST_CALLS`: every `SoundCall`
entry, `ThenIfZero` entry and pushed callback. The `hs-runtime` feature
declares them (`engine::hs_runtime::guest_calls`), and
`natives::tests::guest_calls` holds the lists to the bodies.

`GuestEngine::call` runs `hs_runtime::builtins::run` on the call's evaluator
address. A hit runs the body over guest memory inside the segment: no parked
pass, no mirror, no guest call. A body that needs the object delete
(`0xb8540`), which makes guest calls, stops at it (`Outcome::Delete`): the
adapter parks the pass, `hs_runtime::finish` runs `sim_objects::object_delete`
over the segment's `Cx`, forwarding the driver's entry `ebx` to the attachment
report (`0xbef30`), then runs the body again until it ends. Such a body
is a loop whose passes repeat idempotently up to the delete
(`cinematic_start`'s sweep).

A miss on a hooked or rebound evaluator
(`builtins::runs_in_guest`: the list under the ported table, and any
evaluator outside `0x0029ed00..0x002ae000`) parks and runs it in the guest.
Any other miss is a named gap (`builtins::gap`, `logging::gap!`): it logs
``hs builtin gap: `name` (index, evaluator) has no Rust body`` once, target
`gap`, and answers none for an object type and zero for any other, so the
script runs on. It never runs the lifted evaluator. `H2_GAPS=panic` (set by
`cargo xtask test`) makes it a panic. The gaps a map logs are the next ports.

The host builtins (`sun_set`, `sun_sweep`, `sun_strength`, `sun_reset`,
`time_of_day_set`, `time_of_day_speed`, `time_of_day_fade`, `time_of_day_get`, `cloud_cover_set`,
`cloud_cover_fade`;
[haloscript.md](haloscript.md#host-builtins)) have no evaluator. The runtime
binds them as `sim_script::Native`s by builtin name
(`engine::hs_runtime::render_calls::natives`); `Vm::binding` answers
`Override` for a bound host builtin and `Null` for an unbound one.

A body answers the value the evaluator hands to its return cast, at the
descriptor's return type, and the VM casts it as the guest does. The key is
the evaluator address, so builtins that share one (`object_get_health` and
`unit_get_health`) share a body.

The scenario interpolators and commands over engine state are
in `crates/engine/engine/src/hs_runtime/builtins/evaluator_methods.rs`.
`builtins::run` asks it first. Each follows its evaluator and that evaluator's
leaves over guest memory, makes no guest call and always ends the call
(`Outcome::Done`). Its float arithmetic is the guest's SSE under MXCSR
`0x1f80` and x87 under control word `0x027f`, so a NaN keeps the bits retail
gives it.

An interpolator is one of the scenario's functions (`[0x4e0350] + 0x3c0`,
`0x18` bytes each, the name's string id first), with `0x20` bytes of state at
`[0x4e6740] + 4 + 32 * index`. A name no function has answers -1 for a `long`
and 0.0 for a `real`.

| Evaluators | Builtins | Returns |
|---|---|---|
| `0x2aba10`, `0x2aba60`, `0x2abac0`, `0x2abb50` | `hs_interpolator_start_smooth`, `_stop`, `_restart`, `_set_current_value` | `long` index |
| `0x2abb00` | `hs_interpolator_is_active` and `_is_finished` share a lookup that records the last matching name and always clears AL | `boolean` false |
| `0x2abbc0`, `0x2abc10`, `0x2abca0`, `0x2abe70` | `hs_interpolator_get_current_value`, `_get_start_value`, `_get_final_value`, `_evaluate_at` (through the function when asked) | `real` |
| `0x2abd30`, `0x2abd80`, `0x2abdd0`, `0x2abe20` | `hs_interpolator_get_current_phase`, `_current_time_fraction`, `_start_time`, `_final_time` | `real` |
| `0x2abf00`, `0x2abf60`, `0x2abfc0` | `hs_interpolator_evaluate_at_time_fraction`, `_at_time`, `_at_time_delta` | `real` |
| `0x2ac020`, `0x2ac040`, `0x2ac060` | `hs_interpolator_stop_all`, `_restart_all`, `_flip_last_interpolator` | `void` |
| `0x2a2ad0` | `physics_constants_reset` | `void` |
| `0x2ab520`, `0x2ab600`, `0x2ab670` | `rasterizer_reset_cinematic_environment_map_bitmap`, `_tint`, `rasterizer_dynamic_reflect_set_state` | `void` |
| `0x2ab880`, `0x2ac1f0` | `input_feedback_suppress`, `vehicle_enable_ghost_effects` | `void` |
| `0x2ac660`, `0x2ac6b0`, `0x2ac7a0`, `0x2ac7f0`, `0x2ac840`, `0x2ac890`, `0x2ac8e0`, `0x2ac930`, `0x2ac980` | the `rasterizer_bloom_override_*` fields (`[0x5093e4]`) | `void` |

The same table dispatches these commands to `evaluator_methods/controls.rs`.

| Evaluators | Builtins | Returns |
|---|---|---|
| `0x2a68d0` | `cs_number_queued` counts pending scripts for one actor or squad member | `short` |
| `0x2a95f0` | `game_time_set_rate_scale` rounds the tick rate with x87 before computing tick length and rate scale | `void` |
| `0x2aa430` | `scripted_game_sound_player_effects_set_global_effect_scale` for the named active effect | `void` |
| `0x2aa6a0` | `scripted_show_hud_messages` stores and returns the input byte | `boolean` |
| `0x2aa8b0` | `player_training_activate_crouch` for each local player with a screen | `void` |
| `0x2ab140`, `0x2ab2f0`, `0x2ab450`, `0x2ab540`, `0x2ac450` | screen effect slot, crossfade with explicit window, environment map attenuation and tint, cinematic gamma power | `void` |

Seven object and unit commands are in
`crates/engine/engine/src/hs_runtime/builtins/unit_commands.rs`, on the same
terms. They cover `0x2a1660` `object_set_shadowless`, `0x2a16b0`
`scripted_object_function_set` (four clamped floats at `[0x4de2f4] + 0x70`),
`0x2a2010` `object_vitality_pinned`, `0x2a3bd0` `unit_set_emotion_animation`
(a one-second blend by string ID), `0x2a4440` and `0x2a4490` `unit_lower_weapon` and
`unit_raise_weapon` (the blend's duration is in thirtieths of a second), and
`0x2a60f0` `ai_vehicle_overturned`. Their cases
(`hs_differential/builtins/command_cases.rs`) run in the same test.

The six cache predictions in `natives::calls` are
`0x2a23c0` `objects_predict_low`, `0x2a2470` `object_type_predict_low`,
`0x2a28c0` `position_predict`, `0x2a2910` `shader_predict`, `0x2a2970`
`bitmap_predict` and `0x2ac550` `predict_lightmap_bucket`. Each makes at most one
streaming request.

The differential in `hs_differential/builtins/prediction_cases.rs` captures the target, register
arguments and stack words at the call in the lifted evaluator. It checks the
Rust request against that trace and returns from the leaf without running the
streaming system. The object-definition and shader predictions skip the call
for a missing tag.

In `natives::object`, `game_engine_get_game_object_list` (`0x2a29b0`) and
`object_list_children_by_definition` (`0x2ab980`) allocate a list before
reading the first object and prepend each matching handle. The differential in
`hs_differential/builtins/list_cases.rs` compares the resulting lists.

No script on the retail disc calls these eight evaluators. The names above
describe their behaviour. The map-derived `Catalog` has no names for them,
so scripts cannot refer to them by these names.

Every other body is in `sim_script::natives::{object, unit, ai, camera, campaign,
cinematic, sound, game, player, volume}`, one function per evaluator in a
`SPECS` table, reaching the world through the area's host trait (`GameHost`,
`ObjectHost`, ...), which `engine::hs_runtime::host::GuestHost` implements
over guest memory. The guest-pool walks no store has a typed API for yet
sit beside the host: `hs_runtime/ai.rs` (the squad, group and actor walks)
and `hs_runtime/builtins.rs` (the trigger-volume test and object positions).

Ported evaluators (each read against `h2 disasm`):

| Area | Evaluators | Builtins |
|---|---|---|
| `object` | `0x2a1010`, `0x2a1060` | `list_get`, `list_count` |
| | `0x2a1a20`, `0x2a1a90` | `object_get_health`, `unit_get_health`, `object_get_shield`, `unit_get_shield` |
| | `0x2a4850`, `0x2a4910` | `device_get_position`, `device_group_get` |
| | `0x2a1bd0`, `0x2a1850`, `0x2a1f90`, `0x2a1e20` | `object_get_parent`, `object_set_phantom_power`, `object_cannot_die`, `object_set_deleted_when_deactivated` |
| | `0x2a2580`, `0x2a2660` | `object_set_shield` (the fraction clamped to 0..1, a NaN kept, times the body's full shield), `object_set_shield_stun_infinite` |
| | `0x2a2140`, `0x2a21e0`, `0x2a2230` | object flag bits 19, 21, 24 (`+4`) set from a boolean (callees `0xbbf40`, `0xbc150`, `0xbbf80`) |
| | `0x2a1920`, `0x2a19a0`, `0x2a1b50` | the byte `+0x19` bits 1 and 0, the byte `+0xc0` bit 7 (which a true argument clears) |
| | `0x2a1610` | `object_hide` (`0xb9c60`: body flag bit 0, the attachment refresh `0xbef30`, the light unlink `0xc3220`, the object lights `0xc1720` and the prediction record `0xb8b70` in Rust (`hs_runtime/host/unit_lists.rs`); the light link `0xc2d00` is the typed kernel `sim_objects::light_link`, its callees guest calls; an unhide that links lights parks the pass and the driver links them in walk order, then records the prediction (`hs_runtime/light_link.rs`, `Outcome::Relink`)) |
| | `0x2a20c0`, `0x2a2100` | `object_cannot_take_damage`, `object_can_take_damage` (`0xd87e0`: bit 7 of the word `+0x10a` over the list, then the children with flag bit 26) |
| | `0x2a2610` | `object_set_shield_stun` (the tick rate times the real, `fistp`, clamped to 0..0x7ffe) |
| | `0x2a1b00` | `object_scripting_set_shield_effect` (callee `0x10ad90`: an amount and seconds both equal to 0 clear the effect, bit 3 of `+0x10b`, the reals `+0xf4` and `+0xfc`, the ticks byte `+0x108` back to `0xff`; otherwise the seconds become ticks, `fistp` capped at 0x7f and stored as a byte, the step is the stored start to the amount over the ticks as a signed byte, or with no ticks the start is the amount) |
| | `0x2a1770`, `0x2a17c0` | `object_clear_function_variable`, `object_clear_all_function_variables` (leaves `0x10aca0`, `0x10ace0`: typed over `function_variables::FunctionVariableHost::free_function_variables`, one host call that frees an owner's slots (those of a name for the single clear) in the 32-slot table at `[0x5107f4]`, whose layout `host/function_variables.rs` writes once for these and for the start leaf `0x10ab80`; a slot freed to `u32::MAX`; the all form tests bit 1 of byte `+0xc1` first and clears it) |
| | `0x2a1e80` | `object_model_target_destroyed` (leaf `0xd88f0` counted as a signed short, true above 0; `0x2a1ee0` is the same leaf as a generated shell) |
| | `0x2a4780`, `0x2a46b0`, `0x2a4a20` | the device float `+0x134`, device word `+0x1cc` bits 4 and 2 (checked, type mask `0x80`) |
| | `0x2a2820` | `objects_distance_to_object` (`0x29fad0` over the position `0xb9dd0`) |
| `unit` | `0x2a3ce0` | `unit_in_vehicle` |
| | `0x2a41a0` | `unit_set_seat` (unless none: the string id stored at `+0x2c` past the signed offset the unchecked body's `+0x33e` short holds) |
| | `0x2a3ca0` | `unit_enable_eye_tracking` (callee `0x1130a0`: bit 24 of `+0x134`, cleared whatever the byte when either eye bone byte `+0x1f6`, `+0x1f7` is `0xff`; no none test) |
| | `0x2aa4c0` | `vehicle_count_bipeds_killed` (the long at `+0x3ac`, 0 for none) |
| | `0x2a58a0` | `ai_scripting_is_attacking` (retail answers false without reading the AI) |
| | `0x2a3970`, `0x2a39c0`, `0x2a3a80`, `0x2a3890`, `0x2a3e10` | unit flag bits 11, 12 (cleared by a true argument), 31, 1 and (checked, mask 3) 17 of `+0x134` |
| | `0x2a3910`, `0x2a4270`, `0x2a42c0` | checked unit reads of `+0x138` (short), `+0x248`, `+0x24c`; -1 for none |
| | `0x2a4380`, `0x2a43e0` | whether a unit holds an item of a definition (`0x0cd5c0`, the four words at `+0x218`; `0x11a4d0`, the two hand slots) |
| | `0x2a9040`..`0x2a93d0` (eleven) | held-bit tests of the action block (`+4`): bits 1, 7..13, 18, 19, and `0x2a91c0` which also asks bit 0 |
| | `0x2a8e90`, `0x2a8f80`, `0x2a8fa0` | the action block's four player slots reset; whether any player's unit holds 1.0 at `+0x264` or `+0x2b0` |
| | `0x2a8ee0`, `0x2a8f30`, `0x2a8fc0` | `player_enable_input`, `player_disable_movement`, `player_camera_control` |
| | `0x2a9020`..`0x2a9550` | the `player_action_test_*` family: reset, the held-bit tests, accept and cancel (which also ask), the look begins and end |
| | `0x2aa7a0`, `0x2aa840` | `hud_show_training_text`, `hud_enable_training` |
| `ai` | `0x2a4dc0` | `ai_dialogue_enable` |
| | `0x2a4e10` | `ai_get_object`, `ai_get_unit` (`0x00272d90` and `0x00272e20`) |
| | `0x2a5940`, `0x2a5ad0`, `0x2a5a10` | `ai_living_count`, `ai_nonswarm_count`, `ai_strength` (`0x00273f30`, `AiHost::ai_counts`) |
| | `0x2a5b30` | `ai_actors` (`0x00272ea0`'s walk, then `ObjectHost::new_list`) |
| | `0x2a5d70`, `0x2a5db0` | `ai_vehicle_get`, `ai_vehicle_get_from_starting_location` (`0x00275e20`, `0x00272c90`) |
| | `0x2a5cb0` | the reference to a biped's or vehicle's actor (`0x00272ff0`) |
| `player` | `0x2a0d10` | `players` (the units, then `0x001ded60` and `0x001dedb0`) |
| `volume` | `0x2a0e40`, `0x2a0ec0`, `0x2a0f20` | `volume_test_object`, `volume_test_objects`, `volume_test_objects_all` (`0x11c470` over the volume's world matrix `0x11c380`: the axes `0x1420f0`, the marker node `0x16da90`, the composition `0x142a60`; the list walk `0x29f6c0`) |
| `hud_timer` | `0x2aaee0`..`0x2ab0a0` | `hud_set_timer_time`, `hud_set_timer_warning_time`, `hud_set_timer_position`, `show_hud_timer`, `pause_hud_timer`, `hud_get_timer_ticks` share the HUD countdown at `[0x5023f4] + 0x1398`. The clock stores simulation ticks. Scripts read a signed short at 30 Hz, zero when hidden. |
| `camera` | `0x2a8b80` | `camera_set_first_person` enables mode 4 for the full unit datum. A missing unit leaves the view unchanged. |
| `camera` | `0x2a8bd0` | `camera_time` (the clock times the tick length times 30, `fistp`, low short) |
| | `0x2a8dc0`, `0x2a8e70`, `0x2a2f50` | `pvs_set_object`, `pvs_clear`, `texture_camera_off` |
| | `0x2ab400`, `0x2ab3b0`, `0x2ac620` | `cinematic_set_far_clip_distance` (settings `+0x194`), `cinematic_set_near_clip_distance` (`+0x190`; both skipped without settings), `rasterizer_bloom_override` |
| `cinematic` | `0x2a9740`, `0x2a9760`, `0x2a9780`, `0x2a97a0`, `0x2a9810`, `0x2ac3e0` | `cinematic_start` (`0x13bff0`: scene, input, dialogue and cinematic bytes, the projectile sweep `0xf8190`, render and game bytes, ambience on, shadows off; the sweep's delete `0xb8540` is `sim_objects::object_delete`, run between segments: the body stops at it, `engine::hs_runtime::finish` deletes the object over the segment's `Cx` (`hs_runtime/delete.rs`) and resumes the scan at the following slot, even if the deleted object remains allocated until the tick ends), `cinematic_stop` (`0x13ca80`: the reverse, with the camera settings reset and the camera clock words zeroed), `cinematic_skip_start_internal`, `cinematic_skip_stop_internal`, `cinematic_show_letterbox_immediate`, `cinematic_outro_start` |
| | `0x2aa590` | `hud_cinematic_fade` (`0x13b306`: the HUD fade block `[0x510c4c]`, the step over the seconds in ticks) |
| | `0x2a2e00` | `recording_kill` uses `engine::tick_phases::recording_playback::kill` to scan the live slots at `[0x4f5724]` in the order of `0x1fb760`. The first full unit match gets bits 0 and 1 set in byte `+0xa`. The playback phase owns cleanup. |
| `calls` | `0x2a1170`, `0x2a1340`..`0x2a1590` (the object creates and destroys), `0x2a12f0`, `0x2a26c0`, `0x2a2400`, `0x2ac4b0`, `0x2ac500`, `0x2a8c20`, `0x2a3c30`, `0x2a3070`, `0x2a3110`, `0x2a54f0` | `object_create` (`0xbb670(name, 0)`, none skipped), `object_set_permutation` (`0xba410`), `object_type_predict` (`0x16e5e0` over the tag data `+0xb4`, `edi` 2), `predict_model_section` (`0x16e330`), `predict_structure_section` (`0x16e510`, `cx` the BSP short), `camera_set_field_of_view` (`0x16c740`), `unit_set_emotional_state` (`0x10e9a0`, the ticks times `[0x45dc6c]`), `scenery_animation_start_relative` and `scenery_animation_start_at_frame` (`0x10a660`, the latter with an unsigned 16-bit frame and no relative object), `ai_allegiance` (`0x2742f0`, `ax` the second team and `cx` the first, both short; it appends to the allegiance list at `[0x4f55ec]` and `ai_allegiance_remove` and `ai_allegiance_broken` stay on the guest, hooked), `effect_new_on_object_marker` (`0x2a0650`), the object creates and destroys (`0xbb670`, `0x29fd80`, `0x29fe10`, `object_destroy` as `0xbeb30` then `0xb8540` when its `al` is 0, the `*_containing` ones `0x29ff60`, which is retail's own loop over the scenario's object names): each is one guest call, a `SoundCall` run between segments (`hs_runtime/sound.rs`) |
| `calls` | `0x2a12f0`, `0x2a26c0`, `0x2a2400`, `0x2ac4b0`, `0x2ac500`, `0x2a8c20`, `0x2a3c30`, `0x2a3070`, `0x2a3110`, `0x2a54f0` | `object_create` (`0xbb670(name, 0)`, none skipped), `object_set_permutation` (`0xba410`), `object_type_predict` (`0x16e5e0` over the tag data `+0xb4`, `edi` 2), `predict_model_section` (`0x16e330`), `predict_structure_section` (`0x16e510`, `cx` the BSP short), `camera_set_field_of_view` (`0x16c740`), `unit_set_emotional_state` (`0x10e9a0`, the ticks times `[0x45dc6c]`), `scenery_animation_start_relative` and `scenery_animation_start_at_frame` (`0x10a660`, the latter with an unsigned 16-bit frame and no relative object), `ai_allegiance` (`0x2742f0`, `ax` the second team and `cx` the first, both short; it appends to the allegiance list at `[0x4f55ec]` and `ai_allegiance_remove` and `ai_allegiance_broken` stay on the guest, hooked): each is one guest call, a `SoundCall` run between segments (`hs_runtime/sound.rs`) |
| `cinematic_calls` | `0x2a9870`, `0x2a98c0` | `cinematic_set_title` and `cinematic_set_title_delayed` use `cinematic::queue_title`. The first free slot of four receives the title and the negated delay in ticks. A full queue stays unchanged. |
| | `0x2ab210` | `cinematic_screen_effect_set_depth_of_field` uses `cinematic::set_depth_of_field` to set the focus and schedule independent near and far blends through `CinematicHost`. |
| | `0x2ab4e0` | `rasterizer_set_cinematic_environment_map_bitmap` uses `cinematic::select_environment_map`. Only a nonempty cube map replaces the current bitmap. |
| | `0x2a8a00`, `0x2a8a50`, `0x2a8aa0`, `0x2a8af0`, `0x2a8b40`, `0x2a8c70`, `0x2a8cc0`, `0x2a9640`, `0x2a9960`, `0x2a99b0`, `0x2a99d0`, `0x2ab620` | The camera setters, animation and resource prediction calls, `fade_in`, `cinematic_subtitle`, `game_won`, `game_lost` and `rasterizer_set_cinematic_layer` each issue a `SoundCall`. The Halo 1 campaign hooks the shared stubs `0x2ab130` and `0x2ab6c0`, so the lift keeps both in the guest. |
| `hand_calls` | `0x2a4230`, `0x2a2f80` | `vehicle_riders` allocates an object list and prepends each seated unit child. `render_lights_enable_cinematic_shadow` updates the 16-entry table and fills a removed slot with the last row. Both run through typed host functions and have [original-image differential tests](../../../crates/engine/engine/src/hs_runtime/host/hand_calls/tests.rs). |
| `hand_calls` | `0x2a1120`, `0x2a1cc0`, `0x2a1f40`, `0x2a2530`, `0x2a2870`, `0x2a3320`, `0x2a3390`, `0x2a3450`, `0x2a3740`, `0x2a3b70`, `0x2a3f60`, `0x2a4570`, `0x2a5080`, `0x2a54a0`, `0x2a5cf0`, `0x2a5f10`, `0x2a5f60`, `0x2a63e0`, `0x2a6440`, `0x2a64a0`, `0x2a6530`, `0x2a65a0`, `0x2a8e30`, `0x2aa520`, `0x2aae20`, `0x2ab8c0`, `0x2ac2f0` | the one-call builtins the generator refuses, each a `SoundCall` with its branch in Rust: `object_set_facing` (`object_teleport`'s leaf `0x29ffb0` with the words 0 and 1), `unit_set_emotion` (`0x10e9f0`, none skipped, 1.0 on the stack and in `xmm0`), `unit_suspended` (`0x11a770`: the unit in `eax`, the boolean byte on the stack), `object_pvs_set_camera` (`0x138a40`, the word in `ax`), `hud_clear_messages` (`0x24cdaf`), `effect_new`, `objects_detach` (the child's parent word `+0x14` must be the first handle), `object_damage_damage_section`, `objects_distance_to_flag` (answers the leaf's `xmm0`, `SoundThen::Xmm0`), `unit_kill` and `unit_kill_silent` (the body byte `+0x10a` bit `0x20` or `0x40`, then the wake `0xb7360`), `unit_get_custom_animation_time` (`max(fistp(xmm0 * [0x45dcfc]) - 2, 0)` as a short, `AnimationFrames`), `unit_custom_animation_at_frame` (`0x11b4a0`: the graph and frame word on the stack, the unit in `edx`, the name in `ecx`, the boolean's byte over the graph's `al`; answers `al`), `unit_set_maximum_vitality` (skipped when the body byte `+0x10a` has bit 2; the leaf `0xd5c90` takes pointers to two reals, which the call keeps as `locals` and `refs`), `ai_place_in_vehicle`, `ai_migrate` (skipped when the second cell has a top bit), `ai_trigger_test`, `ai_vehicle_enter(_immediate)`, `ai_play_line*` (the leaf's short as a real, `ShortReal`; `0x2a64a0` reads the seconds the leaf wrote to a local, `LineTime`), both `ai_scene`s (`0x291b40`, a none first cell answers 0), `biped_ragdoll` (a live biped: bytes `+0x10a` bit `0x40`, long `+0x134` bit `0x8000000`, then `0xb7360`), `play_credits` (`0x223aa8` over a `0x100`-byte local, then `0x156090` when its `al` is set, `ThenIfSet`), `set_global_sound_environment` (six cells to the sound globals `+0x228`, then `0x220fd0(eax block)`) |
| `world` | `0x2ab270` | `cinematic_screen_effect_set_crossfade` (the screen effect block `[0x5093e0]`: `+0x170` 1, `+0x174` the real `[0x45dbc0]`, `+0x178` the double `[0x4858a0]` as a single, `+0x17c` that double plus the argument as a single; the sum is a double, where the x87 sums at its precision control) |
| `guest_calls` | 85 evaluators, the table `guest_calls::EVALUATORS` | generated (see "The generator"): the one-call builtins whose leaf has no Rust port, each a `SoundCall` into the retail leaf: `object_teleport`, `objects_attach`, `object_set_scale`, `damage_new`, `unit_set_current_vitality`, `ai_kill`, `ai_vehicle_exit`, `cs_run_command_script`, `cs_aim_object`, `objectives_show_up_to`, `interpolator_start`, the recordings (`recording_play`, `_and_delete`, `_and_hover` into `0x1fb360` with the flag 0, 8 or `0x10`; `recording_time` into `0x1fb4c0`), `unit_enter_vehicle` (`0x11ade0`), `unit_close` (`0x11a910`), `vehicle_hover` (`0xf0fd0`), `object_beautify` (`0xbc100`), `scenery_animation_start` (`0x10a660`), `game_all_quiet` (`0x225fe0`), `hud_set_help_text` and `hud_set_objective_text` (`0x24c831`, `0x24c878`) and the rest |
| `sound` | `0x2ac9f0` | `sound_suppress_ambience_update_on_revert` |
| `game` | `0x2a8d30`, `0x2a8d70` | `game_difficulty_get`, `game_difficulty_get_real` |
| | `0x2a9580` | `switch_bsp_by_name` (`0x12b850`: the request word `0x547f78` and pending byte `0x547f73`; the campaign's player notice follows in `hs_runtime/host/bsp_notice.rs`: `0x24cdaf` frees the HUD messages, `0x1a0180`/`0x1a0350`/`0x140440` look up string `0xf0006a3` (cancel) or `0x110006a2` (request) in the HUD `unic`, `0x24ccdb`/`0x24cbee` insert it for the first local user; a language not yet chosen is a named gap) |
| | `0x2a95c0`, `0x2a9a30`, `0x2a9a70` | `structure_bsp_index`, `game_is_cooperative`, `game_is_playtest` |
| | `0x2a9a10`, `0x2a9aa0` | `game_revert`, `game_can_use_flashlights` |
| | `0x2a2060`, `0x2a2080`, `0x2a37f0`, `0x2a3840`, `0x2a4660`, `0x2a2ea0` | the scene block bytes (`[0x4de2f4]` `+1`/`+2`, `+0x80`, `+0x81`, `+0x82` set when the argument is 0) and the flashlight mode byte |
| | `0x2a9c30`, `0x2a9c90`, `0x2a9cd0`, `0x2ac3a0`, `0x2a9c70` | `game_save`, `game_save_no_timeout`, `game_save_immediate`, `game_save_cinematic_skip` (each taken only when the level word is below its level), `game_save_cancel` |
| | `0x2a9d10`, `0x2a9d40` | `game_saving`, `game_reverted` |
| | `0x2ab7a0`, `0x2ab810` | `objectives_clear`, `objectives_finish_up_to` |
| `world` | `0x2a2c70`, `0x2a2cb0`, `0x2a9910`, `0x2a9bd0`, `0x2aa700`, `0x2aa770` | `breakable_surfaces_enable` (the byte at `[0x4ed280]`), `breakable_surfaces_reset` (`0x1080` words and one byte of -1 over it), `cinematic_suppress_bsp_object_creation` (cinematic block byte `+7`), `game_safe_to_speak` (false while a projectile lives, the object walk `0xfa9a0` over mask `1 << 5`, or while the player-control byte `+5` is set), `enable_hud_help_flash` (the flash block `[0x5023f4]`: byte `+0x1384`, the start tick `+0x1380` stamped when it turns on from off), `hud_help_flash_restart` (stamped again while on) |
| `world` | `0x2a0d70`, `0x2a2320`, `0x2a2b30`, `0x2a2b80`, `0x2a2be0` | `kill_volume_disable` (the kill index's bit in the set at `[0x51e9c8]`), `cinematic_lighting_set_ambient_light`, `physics_set_gravity` (times `0x40857af5`), `physics_set_velocity_frame`, `physics_disable_character_ground_adhesion_forces` (seconds clamped to 0..5, a NaN kept, times the rate, `fistp`, plus the tick) |
| | `0x2a9690`, `0x2a97c0`, `0x2aa7f0` | `fade_out` (the count short times 1/30 times the rate, `fistp`, low word, over the fade block `[0x510c5c]`), `cinematic_show_letterbox`, `hud_set_training_text` |
| | `0x2aa5e0`, `0x2aa640` | `show_hud` (the byte at `[0x510c4c] + 0x1d2`), `show_hud_help_text` (the byte at `[0x510c98] + 1`); each answers its boolean |
| | `0x2aac10`, `0x2aac70`, `0x2aace0`, `0x2aad30`, `0x2aadb0` | `player_effect_set_max_translation` (three reals at `[0x510c5c] + 8`), `player_effect_set_max_rotation` (times pi/180), `player_effect_set_max_rumble`, `player_effect_start`, `player_effect_stop` |
| | `0x2ab1a0`, `0x2ab370` | `cinematic_screen_effect_start` (the `0xac`-byte clear when reset or `+0xad` is clear), `cinematic_screen_effect_stop` (`0x3fc` bytes cleared) |
| | `0x2ac270`, `0x2ac400`, `0x2ac700`, `0x2ac750`, `0x2ac9d0`, `0x2aca10`, `0x2aca30` | `ice_cream_flavor_available`, `cinematic_enable_ambience_details`, `rasterizer_bloom_override_threshold`, `rasterizer_bloom_override_brightness`, `cache_block_for_one_frame`, `cinematic_lightmap_shadow_disable`, `cinematic_lightmap_shadow_enable` |
| `cs` | `0x2a7240` | `cs_moving` (the actor record's byte `+0x50c` and word `+0x504`) |
| | `0x2a7ee0`, `0x2a8830` | `cs_crouch2` (the crouch byte `+0x5c`, and for seconds above 1e-4 the rate `+0x60` as one over them), `cs_set_style` (the style handle `+0x88` and its set byte `+0x86`) |
| | `0x2a7e80`, `0x2a83b0`, `0x2a8410`, `0x2a84c0`, `0x2a8520`, `0x2a8580`, `0x2a85e0`, `0x2a8640`, `0x2a86b0`, `0x2a8710`, `0x2a8770`, `0x2a87d0`, `0x2a88a0`, `0x2a8910` | the `cs_` flag setters: one field of the current command script's record (index `[0x502410]`, `0xd4` bytes in `[0x502408]`'s data), skipped with none current (`cs_crouch`, `cs_ignore_obstacles`, `cs_turn_sharpness`, `cs_vehicle_boost`, `cs_abort_on_alert`, `cs_abort_on_damage`, `cs_abort_on_combat_status`, `cs_enable_targeting`, `cs_enable_looking`, `cs_enable_moving`, `cs_enable_dialogue`, `cs_suppress_dialogue_global`, `cs_force_combat_status`, `cs_enable_pathfinding_failsafe`) |
| `cs_commands` | 41 evaluators, `0x2a6920`..`0x2a8370` (the table `TABLE` of `natives/tests/cs_commands.rs`) | the `cs_` builtins that give the running command script its next command, in three shapes. Atom: the record's kind word `+4` then its cells (`+0x28`, `+0x2c`, a real at `+8`, `+0xc`, a word at `+6`) for `cs_go_to` (kind 1, `0x2a6e90` and `0x2a6f20` with the real), `cs_go_by` (2, `0x2a6fb0`, and `0x2a7040` with the real), `cs_go_to_and_face` (3), `cs_go_to_vehicle` (6), `cs_jump` (7), `cs_jump_to_point` (8), `cs_vocalize` (kind `0xb`), `cs_formation` (`0x12`, formation 0 through 5, actor and two points, byte `+0x5c` set), `cs_die` (kind `0xd`, evaluator `0x2a7d70`, the low word of its argument at `+6`), `cs_set_behavior` (`0xe`), `cs_fly_to` (`0xf`), `cs_fly_by` (`0x10`), `cs_fly_to_and_face` (`0x11`), `cs_start_to` (`0x13`), `cs_grenade` (5) and `cs_deploy_turret` (`0x15`), each skipped with none current, and `0x2a7f60` (builtins 420 and 424, whose names exist only in map tokens), which stores nothing and only parks. Guest call: the AI's entry as a `SoundCall` (`cs_switch` `0x2768d0`, `cs_go_to_nearest` `0x2769d0`, `cs_custom_animation` `0x2772b0`, `cs_play_line` `0x291ea0` over the actor and script words, `cs_teleport` `0x2773d0`, `cs_approach` and `cs_start_approach` `0x276b40`/`0x276c00`, the player forms `0x276cc0`/`0x276d50`, `cs_approach_stop` `0x259e70`, and the faces `cs_face`, `cs_face_player`, `cs_face_object` `0x276f80`/`0x276fd0`/`0x277060`, which set the flag bytes `+0x50`, `+0x51` after the call when the boolean is on, `SoundThen::ScriptBytes`). Field: `cs_look`, `cs_look_object` (the flag byte `+0x46`, and when on the kind word `+0x48` and handle `+0x4c`), `cs_shoot` (`+0x45`), `cs_move_in_direction` and `cs_pause` (their records filled by `sim_script::natives::cs_motion`), `cs_vehicle_speed` (the flag `+0x64` and real `+0x68`, set when the speed is above `[0x45dbd8]`). All but the look, shoot and speed fields, `cs_teleport` and the faces then park the calling thread: `[[0x4f9384] + 0x44] + 0x418 * thread + 8 = -3` after the answer, even with no script current (`CommandScriptHost::park_thread`; the adapter keeps the thread in `builtins::PARKED` and the VM stores the wake after the call returns, `Engine::thread_wake`, `Vm::apply_wake`). The context words `[0x50240c]` (actor) and `[0x502410]` (script) are set by the command script update `0x258880` around its run of the script's thread (`0x209580`) and cleared after, so they hold on that thread only |
| `campaign` | `0x2aa890`, `0x2aa8d0` | `player_training_activate_flashlight`, `player_training_activate_stealth` (`0x1e7800`, `0x1e7960`: each local player slot that holds a player whose profile word is not -1 gets bit 0 or 2 set in its profile's byte `+0x194`) |
| | `0x2a9400`, `0x2a9430` | `player0_looking_up`, `player0_looking_down` (the pitch `0x187f30`, `fpatan(z, fsqrt(x*x + y*y))` over the first player's unit body `+0x18c`, against the threshold global `[0x54e880]` (15 degrees, 0.2618 rad: `0x3777d0` copies `[0x45dcdc]` at start-up); down compares `0 - pitch`) |
| | `0x2a6200`, `0x2a6270` | `flock_start`, `flock_stop` (`0x2958a0` finds the used flock whose definition name matches; its byte `+0xe` is set or cleared; answers whether one was found) |
| | `0x2a36e0` | `custom_animation_list` (`0x11a9a0`) submits one chain to the animation driver. It checks each handle immediately before use, skips stale handles and non-units, and stops on the first failed start. Empty lists succeed. |
| | `0x2a37a0` | `unit_is_playing_custom_animation` checks the live unit channel through `0x11b930`. A missing unit, graph or animation returns false. |
| | `0x2a3600`, `0x2a3670`, `0x2a3db0` | `custom_animation_relative`, `custom_animation_relative_loop` (the leaf `0x11b520` with the relative object as its `all` word), `vehicle_test_seat` (`0x11ab60`: the unit's parent and seat word against the vehicle's seats, `0xc8a40`) |

An evaluator a feature hooks or the Halo 1 campaign rebinds to its own
meaning has no body, and stays on the guest (it parks) (`0x2a3200`, `0x2a3a10`, `0x2a4310`, `0x2a4d00`,
`0x2a4d40`, `0x2a4d70`, `0x2a4f20`, `0x2a4fd0`, `0x2a5010`, `0x2a53b0`,
`0x2a5540`, `0x2a55f0`, `0x2a5760`, `0x2a57b0`, `0x2a5850`, `0x2a59a0`,
`0x2a5b70`, `0x2a5d50`, `0x2a5ec0`, `0x2a9340`, `0x2a9370`, `0x2ab130`,
`0x2ab760`, `0x2ac600` and the entries in `points.rs`'s `HS_*`; `0x2a5210`,
`0x2a5850`, `0x2a5c10` and `0x2ab6c0` among them), and `0x2a8370` (`cs_approach_stop`, which
after its call stores -3 in the calling thread's wait word, out of a body's reach). A Rust
body there would bypass the hook, because the VM reaches the body before the evaluator.

The evaluators with a Rust body are marked `replaces_guest` by the
`hs-runtime` feature (`extensions/game/src/hs_runtime.rs`), so the lift may
leave them out (docs/recompiler/emit/lift-pruning.md).

The following groups contain calls that still depend on a guest leaf or lack a typed engine entry.
The VM reports a gap for a missing builtin.

| Builtins | Callee they make | Waits for |
|---|---|---|
| `object_create*`, `object_destroy*` (`0xbb670`, `0x29fd80`, `0x29ff60`, `0xbeb30` and `0xb8540`, `0x29fe10`), `object_hide`, `object_set_function_variable`, `object_dynamic_simulation_disable`, `objects_attach`, `objects_detach`, `object_at_marker`, `object_set_scale`, `object_set_velocity`, `object_teleport`, `object_set_permutation`, `object_set_region_state`, `object_model_targets_destroyed`, `object_damage_damage_section`, `object_can_take_damage`, `object_cannot_take_damage`, `objects_predict*`, `object_type_predict*`, `objects_can_see_*`, `objects_distance_to_flag`, `list_count_not_dead`, `volume_return_objects*`, `volume_teleport_players_not_inside`, `kill_volume_enable` | the object system's create, delete, attach, marker and damage entries | `sim-objects`' typed create, delete and edit API (its tables hold records; the entries are still called as guest functions) |
| `unit_kill*`, `biped_ragdoll`, `unit_set_active_camo`, `unit_is_emitting`, `unit_set_emotional_state`, `unit_exit_vehicle`, `unit_*_vitality`, `units_set_*_vitality`, `unit_doesnt_drop_items`, `unit_impervious`, `unit_add_equipment`, `weapon_hold_trigger`, `custom_animation*`, `unit_*custom_animation*`, `vehicle_test_seat*`, `vehicle_load_magic`, `vehicle_unload`, `scenery_animation_start_*`, `scenery_get_animation_time`, `device_set_*`, `device_group_set*`, `device_operates_automatically_set`, `device_closes_automatically_set`, `device_animate_*`, `device_group_change_only_once_more_set` | the unit, vehicle, device and animation entries (`0xb7360`, `0x11a220`..`0x11b2b0`, `0x107140`..`0x108670`, `0x10a460`) | `sim-objects` unit and device kinds, `sim-anim` |
| `ai_*` (the placement, kill, erase, orders, allegiance, vehicle, scene and play-line entries `0x2730c0`..`0x276160`, `0x291b40`..`0x292080`), `flock_*`, `cs_run_command_script`, `cs_queue_command_script`, `cs_stack_command_script`, `cs_command_script_*`, `cs_aim*`, `cs_shoot*`, `cs_movement_mode` | actors, squads, orders and command scripts | `sim-ai` entry points (the crate holds the records, not these entries) |
| `sound_impulse_*`, `sound_looping_*`, `sound_class_*` (the evaluators `0x2a9d70`..`0x2aa3f0`) | Rust bodies in `sim_script::natives::sound`: one `SoundCall` each into the script-line functions `0x189a50`, `0x189b20`, `0x189cd0`, `0x18a1c0`..`0x18a530`, `0x18d1c0`, `0x221a20`, `0x225ef0`, run between segments (`engine::hs_runtime::sound`; those functions are still guest code that calls the sound table's Rust entries); the class gain targets `0x221980` and `0x2197f0` are Rust (`tick_phases::sound_classes`) | `sim-sound` start and class entries |
| `set_global_sound_environment` (the body is `hand_calls`; its leaf stays lifted) | `0x220fd0` | `sim-sound` environment entry |
| `cinematic_set_title`, `cinematic_subtitle`, `cinematic_clone_players_weapon`, `cinematic_lighting_set_primary_light`, `cinematic_lighting_set_secondary_light`, `cinematic_screen_effect_set_depth_of_field`, `cinematic_screen_effect_set_crossfade` (an x87 double constant), `hud_cinematic_fade`, `camera_control`, `camera_set*`, `camera_predict_*`, `camera_set_field_of_view`, `fade_in`, `switch_bsp*`, `game_won`, `game_safe_to_save`, `bink_time`, `weather_*`, `damage_new`, `damage_object`, `damage_players`, `controller_*_look_invert`, `player0_looking_*`, `player_training_activate_*`, `*_team_nav_point_*`, `objectives_show_up_to`, `ice_cream_flavor_stock`, `predict_*_section`, `texture_camera_set_object_marker`, `physics_*` not above other than `physics_constants_reset` | the cinematic, camera, effect, HUD and cache systems | their typed entry points |

The console, debug-print and debug-draw builtins are not ported
(docs/engine/sim-bridge/lifted-to-rust-map.md, "HaloScript").

`sim_bridge::sim_native::hs_differential::builtins` runs each body against
its lifted evaluator on two copies of one populated world and compares the
value at its width and every byte of the object, list, node, player and
world pools, the blocks the ported bodies reach through pointer globals
(seeded with a pattern so a store or a cleared bit shows), the game and AI
globals blocks and the image globals the save, revert and texture-camera
bodies write. Stateful builtins run in the order that takes and refuses each
branch. `sim_script::natives` has its own unit tests over an in-memory host
(`natives/tests.rs`).

The same harness runs the `evaluator_methods` bodies in a test of their own
(`evaluator_methods_match_the_lifted_evaluators`), on x87 control word
`0x027f`, over a scenario with four interpolator functions
(`hs_differential/builtins/evaluator_cases.rs`). It compares the dynamic
reflection, input feedback and ghost effect bytes too. A `void` builtin has no
value to compare, so its cases rest on the bytes.

## The generator

`cargo xtask gen hs-gen` reads each gap evaluator's disassembly, the parameter
and return types from `FUNCTION_TABLE`, and the builtin names from the maps.
It distinguishes a single leaf call after unpacking from stores, branches,
SSE comparisons and multiple calls.

The call target selects a port in `engine/src/hs_runtime/host/leaves.rs`.
For example, the doc block immediately above `pub fn leaf_device_set_power`
starts with `` /// HS leaf `0x00107190(value, device)` ``. The key is the
eight-digit lowercase retail address. The generator rejects missing or malformed declarations,
duplicate addresses and duplicate Rust names.

Evaluators that call the same
address share a host method. For example, `custom_animation` and
`custom_animation_loop` pass different loop flags to
`leaf_unit_start_user_animation_private` (`0x0011b520`).

For each ported evaluator, `--emit` writes the `Spec` and body
(`sim_script::natives::generated`), the `GeneratedHost` impl over guest memory
(`hs_runtime/host/generated.rs`) and the argument sets of the differential
(`hs_differential/builtins/generated_cases.rs`: none, valid and stale
handles, extreme reals, both booleans). A generated body that does not match
its lifted evaluator in `hs_builtin` can be excluded with `--drop 0xADDR`.
`cargo xtask gen hs-gen --emit --eval 0xADDR=name` adds evaluators the census does
not reach. It needs `h2` on `PATH`, `$H2_XBE` (the disc's `default.xbe`) and the
gap list from `cargo xtask gen crash-census` (`crates/tools/xtask/src/generators/`).

An evaluator that branches on the current command script, stores several fields or parks its thread is hand-ported (`sim_script::natives::cs_commands`, the `cs_` commands above); the generator lists it under `hand-port:` and leaves it.

A one-call evaluator whose leaf has no port is a guest call
(`sim_script::natives::guest_calls`): the body loads the cells into the
registers and stack words the evaluator loads and names the leaf as a
`SoundCall`, which the driver runs between segments like the hand-written
`calls` bodies. The generator emits one only when nothing is guessed:

| Check | Else |
|---|---|
| every stack word and register input is a cell (`long`, `word`, `sword`, `byte`, at a 4-byte cell offset) or a constant | hand-port |
| the leaf reads no register before writing it (its fallthrough path, past `jcc` and calls, to the first `jmp`/`ret`) that the evaluator does not load | hand-port |
| a void builtin answers `xor eax,eax`; any other the leaf's `eax`, or its `al`/`ax` (`SoundThen::EaxMask`) | hand-port |
| no real answer | hand-port |

| Width | Load | Rust |
|---|---|---|
| dword (a real's bits too) | `mov r32,[eax+n]`, `movss xmmN,[eax+n]` | `long(a[i])` |
| word | `movzx`, `mov r16` | `word(a[i])` (zero-extended) |
| signed word | `movsx r32, word` | `sword(a[i])` |
| byte | `mov r8`, `movzx` | `byte(a[i])` |

`guest_calls::EVALUATORS` keeps each evaluator's bytes from the unpack's
return to the leaf call. The table test
(`natives/tests/guest_calls.rs`) runs those bytes over probe cells with
a small x86 reader and checks each body makes the same call: entry,
registers, stack words, xmm singles. Every other evaluator (a branch on its
arguments, several calls, a store, a real answer) is listed under
`hand-port:` with the reason.

The AI leaves (`0x2732e0` `ai_vitality_pinned`, `0x273f30` `ai_swarm_count`,
`0x274090` `ai_fighting_count`, `0x275d70` `ai_spawn_count`, `0x275eb0`
`ai_vehicle_reserve_seat`, `0x275fc0` `ai_vehicle_reserve`, `0x274470`
`ai_enter_squad_vehicles`, `0x276050` `ai_combat_status`, `0x2766f0` `cs_command_script_running`, `0x276770`
`cs_command_script_queued`, `0x277380` `cs_stop_custom_animation`) walk the
AI reference through `hs_runtime/ai.rs` (`Walk`, `Tree`) over guest memory.
`0x1a6fe0` (the first behaviour layer of a kind) is ported in `leaves.rs`
(`behaviour_layer`); `ai_fighting_count` of an actor ends on it for kind
`0x38` (`0x1e1de0`).

`0x274470` (`ai_enter_squad_vehicles`) lists the seats of the
squad's vehicles (`0xc8a40`, at most `0x140`), marks the taken ones
(`0xc8f60`, the reservation words), scores each free seat by its marker flags
(`0x274400` finds the driver seat of the top unit) and sends the nearest free
actor (`0x1a6fe0` layer `0x4c`, positions through `0xb9dd0`, single-precision
distances) to the best one. The push of the behaviour layer (`0x1a80e0`) is a
named gap, so no actor is sent and the answer is 0 until it is ported.

A leaf's inputs are its stack arguments (the last push first), then the
registers `ecx`, `edx`, `eax`, `esi`, `edi`, `ebx` and `xmm0`..`xmm7` that an
evaluator loads from the unpacked cells (one input when a register is copied
from another). Two evaluators that share a leaf (`custom_animation` and its
loop) pass the leaf's constant stack words as parameters too, which tell them
apart. The object, device, vehicle and unit leaves are a submodule of
`leaves.rs`; a callee in them that is not ported is a `logging::gap!` naming
it. `object_model_targets_destroyed` finds markers (`0xb8d30`: `0xb8ca0`,
`0x10cf50`, `0x1d8f00`, the filter of `0x1d8f50`) and `device_group_set`
sets the effect flag (`0xb58c0`). The eight device setters (`device_set_power`,
`device_set_position_immediate`, `device_group_set_immediate`,
`device_operates_automatically_set`, `device_closes_automatically_set`,
`device_group_change_only_once_more_set`, `device_animate_position`,
`device_animate_overlay`; leaves `0x107190`, `0x107370`, `0x107430`,
`0x107590`, `0x1075e0`, `0x107630`, `0x108600`, `0x108670`) and the per-device
trigger `0x107980` of `device_group_set`, `device_set_position` and
`device_set_power` are Rust (docs/engine/sim-objects/devices.md, slice 2).

A group walk that reaches a trigger of an effect or a sound makes guest
calls (`0x176780`, `0x189060`), so the leaf records the rest of the walk
(`engine::hs_runtime::device_steps`) and stops the body like the custom
animation; the driver runs it and resumes the pass with the builtin's
answer. `vehicle_load_magic` (`0x11b0c0`) and `vehicle_unload` (`0x11b2b0`) have no
port: they are generated guest calls (`natives::guest_calls`), so the seat
collector `0x2116f0`, the compatibility test `0xc8200`, the unit action request
`0xe6900` with its handlers over the table at `0x4677c8` (the seat entry
`0xea830`, the exit `0xeab80`, the leave `0xeaea0`, the permission walk
`0xc92c0`) all run in retail. The hidden-bit setter
`set_hidden` (`0xb9c60`, with the refresh `0xbef30`) stays in
`hs_runtime/host/unit_actions.rs`. The gaps left:

| Builtin | Callee not ported |
|---|---|
| `objects_can_see_object`, `objects_can_see_flag` | the marker frame of `0xb8d30` (`0x142a60` node matrices) and the angle test `0xcc2b0`; both run in Rust (`hs_runtime/host/eye.rs`: the eye position is `sim_native::marker::world_position`, the x87 vector math and cosine compare are the guest's), tested against the lifted `0xcc2b0` in `tests/eye_differential.rs` |
| `device_set_position_track` | `0x1420f0`, `0x1cbf50`, `0x1cbde0`, `0xb8bd0`, `0x142a60` |
| `device_set_overlay_track` | `0x1087c0` (`0x1cb4c0`, `0x1dbc80`, `0x1c6470`) |

`custom_animation`, `custom_animation_loop` (leaf `0x11b520`, with the start
`0x1101e0`) and `cs_stop_custom_animation` (leaf `0x277380`, with the stop
`0x11b710`) run in `hs_runtime/animation.rs`. They make guest calls, so they
run between segments like the object delete: the leaf records an `Animation`
(`animation::request`) and stops the body, `builtins::run` answers
`Outcome::Animate`, and the driver (`finish`, `animate_and_resume`) runs the
async kernel and resumes the pass with its value.

The channel set `0x1c6470`
and the rest of the `sim_anim` manager stay the one port each: the kernel
calls `0x1cb0d0`, `0x1cb490`, `0x1ccae0`, `0x1daea0`, `0x1dd0b0`, `0x1c63f0`
as guest calls. The other callees (`0x10f1e0`, `0x10f260`, `0x10f430`,
`0x10fd40`, `0xb7290`, `0xb7360`, `0xb75a0`, `0xb77d0`, `0xb8600`, `0xb8840`,
`0xb8890`, `0xb8bd0`, `0xb9a50`, `0xb9b90`, `0xba350`, `0xba3d0`, `0xbd020`,
`0x114330`, `0x142a60`) are guest calls too. The differential
answers an `Animate` outcome with the lifted evaluator on the Rust world.

`camera_control` (`0x2a8970`, leaf `0x155a30`) and `camera_set` (`0x2a89b0`,
leaf `0x16c2f0`) are ported leaves. `camera_control off` classifies each
player's unit with `classify_seat` (`0x155810`, with `0xbadc0`, `0x10f5f0`,
`0xc7070`; over guest memory in `leaves.rs`): answer 1 installs the following
camera `0x23cbb0`, any other the first-person one. `camera_set` queues the
immediate director `0x1554b0(0)` and observer `0x16f280(1e-4)` updates
(`sim_seats::camera::frame::queue_immediate`): the next director and observer
entries run them first, before the frame reads the camera. Retail runs them at
the call; the two entries are async and cannot run inside a sync leaf.
