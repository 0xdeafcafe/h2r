# The native sim's guest calls

2026-11-28, base `5c0c88684`. Every `GuestCall::new`, `call_guest` and
`calls_guest` in `crates/rewrites/sim-bridge`, `crates/rewrites/engine`
and `crates/rewrites/sim-*`, read with
`git grep -n 'call_guest\|GuestCall::new\|calls_guest'` (88 lines) and
`h2 disasm`. The plan is [sim-rewrite.md](../../sim-rewrite.md).

A guest call goes to a guest address. It lands on lifted code unless a
Rust body owns that address (`sim_objects::BODIES`, `sim_physics::PORTS`,
`sim_physics::PHYSICS_PORTS`, `sim_seats`); the **Lands on** column says
which.

A ported small phase keeps its state in a typed World store in its owning
crate and runs as a system over it; `engine::tick_phases` is its import,
scatter and seams ([sim-world.md](../../sim-world/sim-world.md), "The phase stores").

## Per tick, by how often a frame hits them

| Site | Target | What it does | Lands on |
|---|---|---|---|
| `eng/sim_tick.rs:417` | `3212d6` | CRT `_controlfp(0x9001f, 0xfffff)`, the x87 control word | lifted |
| `eng/sim_tick.rs:417` | `682e0` | the update record: zero `0x4048` bytes, gather it (`69260`), flag a mismatch at `[4cf77c]+0x2c` | lifted |
| `eng/sim_tick.rs:417` | `683a0` | `SIM_UPDATE_APPLY`: the record's actions (theater and co-op hook it) | lifted |
| `eng/sim_tick.rs:417` | `684e0` | the record's close; may clear the run flag | lifted |
| `eng/sim_tick.rs:417` | `14d3a0` | phase 1, `players_before` | a system, `sim_players::system::before` (the pure leaves in Rust, the other callees as seams called through `sim_bridge::sim_players`; [players note](../../sim-players/notes/2026-11-28-players-phases-map.md)) |
| `eng/sim_tick.rs:417` | `138db0` | phase 2, `input_random`: in mode 1 with the game running, each of the record's 16 slots whose bit is set in `R+8` steps the shared seed `[[0x4e7408]]` once per its stick code (4 to 10 draws) | **ported**: `engine::players_seam::random` |
| `eng/sim_tick.rs:417` | `1fb510` | phase 4, `pool_walk_4f5724`: the unit recording playbacks, pool `[4f5724]`; a playing entry decodes its next control frame and applies it to its unit, a finished one restores the unit's flags, runs its end steps and is freed | **ported**: `engine::tick_phases::recording_playback` over `sim_players::screen::Playbacks` |
| `eng/sim_tick.rs:417` | `20b660` | phase 5, `periodic_sound_walk`: on a local game, every `round((i16) [T+2] * [0x45e028])` ticks, each `snd!` tag whose class keeps a history counts its 5-bit history counter in `[0x51e9ec]` down by one (the tag iterator `122c70` and the history lookup `219430` ported) | **ported**: `engine::tick_phases::sound_history` |
| `eng/sim_tick.rs:417` | `195ed0` | phase 7, `stats_update`: with the post-game results shown (`0x510ca0` set, `0x510cb1` clear), the results block `0x510cb0` takes the tick's team and player rows, standings and machine rows (`199460`, `161e60`, `1587f0`, `199310`, `83b80`, `75d30` ported with it) | **ported**: `engine::tick_phases::game_results` |
| `eng/sim_tick.rs:417` | `138c10` | phase 9, `cluster_visibility`: the tick's cluster sets (players', second, active) and the listeners told when one changes | **ported**: `engine::tick_phases::cluster_visibility` over `sim_game::clusters` |
| `eng/sim_tick.rs:417` | `15c150` | phase 6, `ENGINE_UPDATE`, the game engine | lifted |
| `eng/sim_tick.rs:417` | `b6f10` | phase 10, objects before physics | Rust (`sim_objects::walks::pre`) |
| `eng/sim_tick.rs:417` | `1c3d30` | phase 11, `WORLD_PHYSICS` | lifted shell; the Havok step, collide, solve and allocator are Rust ports |
| `eng/sim_tick.rs:417` | `b7060` | phase 12, objects after physics: every object's update | Rust (`walks::post`; unit, weapon, vehicle, item and damage bodies under it) |
| `eng/sim_tick.rs:417` | `b7150` | phase 13, objects final | Rust (`walks::finalize`) |
| `eng/sim_tick.rs:417` | `2268e0` | phase 14, `game_save_update`: the physics activity pool `[0x51ebfc]` (not the save): each entry over a physics component updates when its body is awake, or counts idle time and is released after `[0x45dc5c]` s; it keeps its squared distance to the nearest player view; the live entries are ranked nearest first into `0x50213c` (`1d1c10`, `30bc40`, `22a560`, `227280`, the quicksort `13de30` with `13e0e0` and `227350` ported) | **ported**: `engine::tick_phases::physics_activity` |
| `eng/sim_tick.rs:417` | `c1400` | phase 16, the light walk | Rust (`lights::walk`) |
| `eng/sim_tick.rs:417` | `14d8b0` | phase 18, `players_after` | a system, `sim_players::system::after` (every callee a seam; [players note](../../sim-players/notes/2026-11-28-players-phases-map.md)) |
| `eng/sim_tick.rs:417` | `1df500` | phase 19, `state_4f55ec_update`: the repeating timers in `[0x4f55ec]` count down; on a timer's last repeat `1df9c0` (ported, with `1dfaa0`) sets the pair's bits in both 16x16 tables and tells the AI | **ported**: `engine::tick_phases::state_4f55ec` |
| `eng/sim_tick.rs:417` | `138e40` | phase 20, `game_over_check`: on a host or single machine the game-over flag `E+0x1121` follows the players' globals byte (`+4`, or `+5` late in a round); when it first sets, the after-game countdown `E+0x1124` starts and the save-gate counter steps (`1388a0`, `138960`, `123ed0` ported with it); at 0 the byte `0x547f6f` is set | **ported**: `engine::tick_phases::game_over_check` |
| `eng/sim_tick.rs:417` | `138eb0` | phase 21, `script_globals_step`: once the game is over, the after-game countdown falls; at `[0x45dc0c]` seconds left the sound classes fade once (`188cd0`, `221980`, `strstr`, `2197f0`) | **ported**: `engine::tick_phases::game_over_fade`, callees in `tick_phases::sound_classes` |
| `eng/sim_tick.rs:417` | `226050` | phase 22, `game_save_policy`: decides when the checkpoint request in `0x4701ec` saves: after three safe checks in a row (one every `[0x45e1f4]` s), at once for a request of 3 or more, or on the load-time request 4; a request lapses after `[0x45dc18]` s; a save tops every player's unit up first, then stamps its tick (`226190`, `226270`, `2262d0` ported) | **ported**: `engine::tick_phases::game_save_policy` |
| `eng/sim_tick.rs:417` | `13c680` | phase 23, `time_clock_13c680`: the block at `[0x510c50]` steps by the tick length: its countdown `+0x1c` runs out, its level `+0` ramps to 1 or 0 by `+4`, and each of four timed slots goes back to -1 once its ticks reach its row's length | **ported**: `engine::tick_phases::time_clock` |
| `eng/sim_tick.rs:417` | `123430` | phase 24, `object_list_update`: the resource cache's tick (not an object list): with the cache on, its frame counter steps (ages renormalised at `0x7fffffff`, `13d230`), its eight age bounds reset, up to eight pending requests start (`1239d0`, `123970`, the datum walk and free ported), then `[0x55e720]` steps | **ported**: `engine::tick_phases::object_list_update` |
| `eng/sim_tick.rs:417` | `225730` | phase 25, `net_flag_decay`: for the first local user whose player has a net index, two levels fall on `KeTickCount` (`3314b0`): the f32 at `0x510a0c` (under `[0x4cf754]` the player's net byte clears and `18fe9e` runs) and the count at `0x510a10` | **ported**: `engine::tick_phases::net_flag_decay` |
| `eng/sim_tick.rs:417` | `153950` | phase 27, `screen_shake_players`: the per-user screen records step: the block's hold and countdown at `[0x510c5c]`, then each mapped user's record fades its bytes and runs four timers down, and an unmapped user's record and row reset | **ported**: `engine::tick_phases::screen_shake` |
| `eng/sim_tick.rs:417` | `165dc1`, `1917b2` | phases 26 and 28, first person and HUD (presentation) | lifted; the first-person pose and filters are Rust ports |
| `eng/ai_update.rs:111` | `1c81c0`, `201c80`, `268510`, `1e2f50`, `20fb30`, `293830` | the six AI systems | lifted ([AI function list](../../sim-ai/notes/2026-11-28-ai-function-list.md)) |
| `eng/post_game.rs:165` | `15c550` | the round-state step: returns unless `G+0xc04` differs from the state `G+0x6c` | **ported**: `engine::round_state::run`; a change still calls the leaves below |
| `eng/hs_update.rs:106` | `1deed0` | the object-list sweep: frees unreferenced lists and their node chains | **ported**: `engine::hs_object_lists::sweep` |
| `eng/hs_update.rs:103` | `209850` | `HS_THREAD_EXECUTE`, once per runnable script thread | lifted (the Rust VM in `crates/formats/hs` is differential-only) |
| `eng/tick_poses.rs:130` | `bd090` | `OBJECT_NODE_MATRICES`, once per object still dirty at the tick's end | Rust (`sim_objects::pose::node_matrices`) |
| `sb/sim_frame.rs:427` | kernel `NtYieldExecution` (238) | the skipped frame's wait gives up its slice | the HLE kernel, not game code |

## Rare: state changes and game end

| Site | Target | What it does | Lands on |
|---|---|---|---|
| `eng/ai_update.rs:111` | `1e3240` | the AI teardown, once after AI goes off | lifted |
| `eng/post_game.rs:165` | `15fe50` | round state change (`edx` 1 or 3) | lifted |
| `eng/post_game.rs:165` | `15ba00` | the last round's end | lifted |
| `eng/post_game.rs:165` | `a7810` | the game's end (`4`) | lifted |
| `eng/post_game.rs:165` | `15b330`, `15b3a0` | the score at the end, then its post | lifted |
| `eng/post_game.rs:165` | `15dd10` | the end's finish | lifted |
| `eng/post_game.rs:165` | `19eb90` | `GAME_EVENT_POST`, the `0x22`-byte end event | Rust (`sim_seats::event`) |
| `eng/post_game.rs:165` | `162030`, `15c6f0`, `196430`, `196390` | the post-game screen's flags and its quiet and loud steps | lifted |
| `eng/round_state.rs` | `a7810`, `162030`, `157ae0`, `19f240`, `b58c0`, the engine vtable `+0x90` | a round state change: the round's end, the screen flag, the round reset, the player iterator, the object flags, the engine's state virtual | lifted |

## Other lanes and not the sim

| Site | Lines | Owner |
|---|---|---|
| `eng/effects_phase.rs:72` (`1794e0`, `179730`, `1774f0`, `1792b0`) | 1 | lane n-sim-seats-fx |
| `sb/sim_effects_parts.rs` | 9 | lane n-sim-seats-fx |
| `sb/sim_sound.rs`, `sim_sound/entries.rs`, `start_layer.rs`, `voice_arm.rs` | 9 | lane n-sim-sound |
| `eng/sim_collision/mopp_ray/collector.rs`, its tests | 6 | lane n-sim-collision-b |
| `eng/render/light_gather/` (`frame.rs` 14, `object_shadows/caster.rs` 11, `passes.rs` 9, `first_person.rs` 6, `items.rs` 5, `object_shadows.rs` 4, `object_shadows/rows.rs` 3, `first_person_effects.rs` 2) | 54 | the renderer: draw-list gathering, not the tick |

## The frame wait's yield

`sb/sim_frame.rs:427` calls a kernel function token, not a game address.
The wait runs on a guest thread; the kernel switches threads only at a
transfer, so a yield from Rust has to leave through one. It goes when the
skipped frame stops waiting on the vblank counter, which is the frame
owner's design, not this table's.

## What a port needs

| Target | Size | Notes |
|---|---|---|
| `19f240` | the player iterator, `0x19f240..` | the players pool walk with the `+2 & 2` filter; `sim_seats::event` calls it too |
| `682e0`, `683a0`, `684e0` | the record build calls `69260`, the input and network gather | theater and co-op hook `683a0`; one port with them |
| `3212d6` | the CRT | the lifted CPU's x87 state; no `Cx` access to it |
| the lifted phases | whole subsystems | each needs its own map, as the AI and players notes give |
