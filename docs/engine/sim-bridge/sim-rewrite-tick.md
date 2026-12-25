# The tick driver

Status: Built. There is no switch.
Code: `crates/engine/engine/src/sim_tick.rs` (`engine::sim_tick::run`), `crates/engine/sim-bridge/src/tick.rs` (`TickDriver`, `LEDGER`). Tests: `crates/engine/engine/tests/sim_tick_differential.rs`, `crates/engine/sim-bridge/src/tick.rs`.

The [game session](../native-architecture.md) advances the world in the order
defined by `sim_game::schedule::TICK`. The 27 phases and their local view
policy live in `crates/engine/sim-game/src/schedule.rs`. The default tick
rate and the conversion from ticks to seconds live in the same package in
`src/time.rs`.

`crates/engine/engine/src/sim_tick/bindings.rs` binds each phase to its
implementation, store access, timing label and guest entry point. The
driver inserts the two frame services before the first-person phase.
The diagram under "The tick driver" in [sim-rewrite.md](../sim-rewrite.md)
shows how the driver fits into the simulation.

`GAME_TICK` (`0x00137fe0`) runs from Rust: `engine::sim_tick::run`, installed
by `sim_bridge::tick::TickDriver` as the body of the point with
`implement_async`. There is no switch. It does what the original does, in the
original's order:

0. the events row: `damage::tick_starts` empties the last tick's event buffer
   (what a hook on `GAME_TICK`'s entry did);
1. the x87 control word through the CRT (`0x003212d6`, `_controlfp` with new
   word `0x9001f` and mask `0xfffff`);
2. the `0x4048`-byte update record on the guest stack below the entry `ESP`,
   built by `0x000682e0` and applied by `0x000683a0`: the open of the
   `envelope` `World` row (`engine::sim_tick::ENVELOPE`, outside `SYSTEMS`),
   whose callouts are the build, the apply and the close. The record stays
   guest bytes; after the apply the open builds `TickInput` from it
   (`players_seam::tick_input`), which rows 1 and 2 read; `GUEST_RESERVE` is the stack every guest call keeps clear;
3. the run flag, the byte at record `+4` (`RUN_FLAG`). When it is clear the
   phases and the clock step are skipped;
4. the 27 phases (retail's 29, less the two frame services) of [the sim review](../../reviews/2026-11-20-sim.md) section 2.1
   (`engine::sim_tick::SYSTEMS`, the bindings in schedule order). Phase 1 (`0x0014d3a0`) takes the record as
   its one stack argument (`ret 4`) with `ECX` = record; phases 2-29 take no
   argument and see `EBX` = record (`Form`; `0x00138db0` reads it);
5. the clock step (`0x001380b4`), inside the run branch: `[*TICK_CLOCK + 0x14]`
   falls by one to zero and `[*TICK_CLOCK + 4]` gains the f32 tick length
   `[*GAME_TIME + 4]`;
6. the record's close `0x000684e0` (`ESI` = record), the envelope's third
   callout, which runs whether or not the flag was set;
7. the tick count at game time `+8`, which advances only if the flag is still
   set after the close.

**Names.** The 14 rows that had only an address are named from the lifted
code (`input_random` `0x138db0` steps the shared seed per action axis;
`periodic_sound_walk` `0x20b660` runs the `snd!` group every N ticks;
`game_over_check` `0x138e40`; `game_save_update` `0x2268e0` and
`game_save_policy` `0x226050` (the save module); `screen_shake_players`
`0x153950`; `net_flag_decay` `0x225730`; the rest carry the global they
walk: `pool_walk_4f5724`, `state_4f55ec_update`, `time_clock_13c680`,
`object_list_update`, `script_globals_step`, `cluster_visibility`,
`stats_update`). `the_rows_are_retail_order` pins the names in order.

**The rate.** `TICK_RATE_HZ` is 30 and `tick_length(rate)` is the one place
a rate becomes a step; no row holds a literal 30.

All 27 scheduled phases have Rust bodies. Twenty-one use world rows and
six use `tick_phases::MemoryPhase`. The latter read guest data directly
for recorded animations, sound history, match rules, scripts, cluster
visibility and physics activity.

The driver selects a Rust handler by name.
Only the comparison tests request the original entry for a memory phase.

A world row can still call the guest, and the object walks still need
memory synchronisation. `tick-ledger.toml` counts whole guest phases.
The per-store counts in `seam-ledger.toml` track memory access separately.

The smaller systems own their [typed records](../sim-world/sim-world.md)
in the corresponding simulation package. The adapters under
`engine/src/tick_phases/` import and write back the retail layout.
Each adapter lists the guest functions it can call in `GUEST_CALLS`.

| Phase | Rust body | What it still calls in the guest |
|---|---|---|
| 1 `players_before` `0x14d3a0` | `crates/engine/sim-players/src/system/before.rs`, a `World` row (`engine/src/players_seam/`) | the callees in [sim-world.md](../sim-world/sim-world.md), "Systems": the prologue `14d2a0`, the spawn gate, the spawn `14f2e0`, the respawn `14f0f0`, the co-op walk `14cdd0`, the display test `163b60`, the record replies `14f820`, `1505f0` and the spectate mark `162d00` and the inline network transport `b5a70` |
| 2 `input_random` `0x138db0` | `engine/src/players_seam/random.rs` | nothing |
| 3 `ai` `0x1c83c0` | `engine/src/ai_update.rs` | 28 helper entries in `ai_update::GUEST_CALLS`; all six system bodies and teardown run in Rust |
| 4 `pool_walk_4f5724` `0x1fb510` | `engine/src/tick_phases/recording_playback.rs` | the recording reader and the unit and end-step functions named in the module's `GUEST_CALLS` |
| 5 `periodic_sound_walk` `0x20b660` | `engine/src/tick_phases/sound_history.rs` | nothing; a zero period (the guest's divide fault) panics by name |
| 6 `game_engine` `0x15c150` | `game_shared::update` | The rules host owns the rules. `game_shared` handles the shared steps, including netgame items, announcer, player traits and fade. A retail engine index stops the update. |
| 7 `stats_update` `0x195ed0` | `sim_game::rows::results_*` under `game_seam::rows::RESULTS`, a `World` row; seam in `engine/src/game_seam/results.rs` | the CRT `time` `0x321aae` when the block opens; the engine's standings `0x23f3e0` (the game engine's sort), read back from the frame |
| 8 `script_scheduler` `0x209310` | `engine/src/hs_update.rs` | the evaluators of engine-facing builtins, parked by the Rust VM (`engine/src/hs_runtime.rs`); its tail call, the object-list sweep `0x1deed0`, is `engine/src/hs_object_lists.rs` |
| 9 `cluster_visibility` `0x138c10` | `engine/src/tick_phases/cluster_visibility.rs` | the cluster listeners (68 rows at `0x440df4`) and the BSP row reads, named seams |
| 14 `game_save_update` `0x2268e0` | `engine/src/tick_phases/physics_activity.rs` | the pool refresh `0x226ce0` and merge pass `0x226f80` (they build Havok records), the update `0x228770` and the release `0x2266a0` (in and out of the physics world); a nearest-player kind past its four-entry jump table panics by name |
| 15 `effects` `0x176e40` | `engine/src/effects_seam/` (a `World` row) | the walk's 17 callouts |
| 17 `post_game` `0x15ca10` | `sim_game::rounds` under `game_seam::rounds::POST_GAME`, a `World` row; seam in `engine/src/game_seam/rounds.rs` | the round leaves in `game_seam::rounds::GUEST_CALLS` (the round reset, the score, the request post, the quiet and loud steps) and the engine's state virtual `+0x90`, a dynamic callee. The state change `0x15fe50`, the last round's end `0x15ba00`, the entity queue `0xb58c0` with the game's end `0xa7810`, the player iterator `0x19f240`, the finish `0x15dd10` with its banking `0x1e97b0` and the results flag `0x162030` are Rust (`sim_game::rounds`, `sim_game::over`, `game_seam::leaves`, the players store) |
| 18 `players_after` `0x14d8b0` | `crates/engine/sim-players/src/system/after.rs`, a `World` row (`engine/src/players_seam/`) | the callees in [sim-world.md](../sim-world/sim-world.md), "Systems": the controls, the hold test, the inline network transport, the death event queue, damage reply send, the BSP switch, and the per-player pickup and training steps |
| 19 `state_4f55ec_update` `0x1df500` | `sim_game::rows::timer_step` under `game_seam::rows::TIMERS`, a `World` row; seam in `engine/src/game_seam/timers.rs` | the AI's notice `0x1c9830(a, b, 0, 0)`, the row's callee (`game_seam::rows::AI_NOTICE`), called after each timer that fires |
| 20 `game_over_check` `0x138e40` | `sim_game::rows::game_over_check` under `game_seam::rows::CHECK`, a `World` row; seam in `engine/src/game_seam/check.rs` | nothing |
| 21 `script_globals_step` `0x138eb0` | `sim_game::rows::game_over_fade` under `game_seam::rows::FADE`, a `World` row; seam in `engine/src/game_seam/fade.rs` | none: the end fade `0x188cd0` is Rust over the sound class rows (`tick_phases::sound_classes::end_fade`, run by the body) |
| 22 `game_save_policy` `0x226050` | `sim_game::rows::save_*` under `game_seam::policy::SAVE`, a `World` row; seam in `engine/src/game_seam/save.rs` | the save `0x12b790`, the AI's blocker query `0x1ca2d0(0)` and three of the eight subsystem safety queries (`0x14df40`, `0xf7a60`, `0xf7ca0`); the other five are Rust: four (`0xfa9a0`, `0x10ca00`, `0xcc170`, `0x14deb0`) over the World's objects and players (`engine/src/game_seam/queries.rs`, checked against the lifted bodies by `tests/safe_queries_differential.rs`), and the effects' `0x1778d0` as `sim_effects::safety::effect_near_unit` over the effects, objects and players stores (no callout) |
| 23 `time_clock_13c680` `0x13c680` | `sim_game::rows::time_clock` under `game_seam::rows::CLOCK`, a `World` row; seam in `engine/src/game_seam/clock.rs` | nothing |
| 24 `object_list_update` `0x123430` | `engine/src/frame_services/resource_cache.rs`, a frame service, not a row | the cache's placement `0x123550` and its I/O read `0x1235b0`, the allocator's and the loader's |
| 25 `net_flag_decay` `0x225730` | `engine/src/frame_services/net_levels.rs`, a frame service, not a row | the player's net record update `0x18fe9e` (`EDI` = net index), the network's |
| 26 `first_person` `0x165dc1` | `engine::players_phases` and `sim_players::seats::first_person` | `players_phases::row::CALLEES` declares 19 callouts for transition installation, graph clip lookup, clip remapping, element resolution, event dispatch, four slot and state events and the pose's ten animation evaluators and matrix builders (the pose `0x16760c` itself is `players_phases::pose`); the CRT `fmod` `0x373b6a` is Rust. Event dispatch also receives two callback addresses. |
| 27 `screen_shake_players` `0x153950` | `engine/src/tick_phases/screen_shake.rs`, a `World` row (`screen_shake::ROW`) | nothing; a zero fade divisor (the guest's divide error) panics by name |
| 28 `hud` `0x1917b2` | `engine/src/players_phases/hud.rs`, a `World` row (`hud::ROW`) | the shared update `0x1a22b4`, the message queues `0x1391ed`, each user's state `0x24d8d3` (`ret 4`, `esi` the user) and, when the gate byte is set, its overlay `0x24cdd8` (`eax` and `esi` the user); `ebx` is the record at every call. The callouts read the players and the objects and write the players and the seats |
| 29 `countdown_requests` `0x16f200` | `engine/src/countdown_requests.rs`, a `World` row (`countdown_requests::ROW`) | nothing |

The first-person tick reads its local-player input from `PlayersState`.
The blend track `0x166c39` and weapon model selection use
`sim_players::seats::first_person`. The animation manager captures the
outgoing pose `0x1cb5f0`, applies blend flags `0x1cb680` and scans frame
events `0x1c69b0`.

Seat callouts preserve live slot writes in the arena. The row captures its
final state for later scatters.

### The phase stores

Rows 19, 20, 21 and 23 are `World` rows (`sim_game::rows`): they read the
game store and `Env` (the inputs the world does not hold yet) and no guest
memory. Their retail layout is `engine::game_seam`: `import` (a tick's first
seam and after a row that writes the game or players store) and `scatter`
(before every seam row, and before a callout whose callee declares the game
store, for the records a row marked `Dirty`; a leave sends what a callout left); a fault in either ends the tick. The AI's notice is
row 19's callee (`engine::game_seam::rows`); the end fade is Rust.

`engine::frame_services::step` runs rows 24 and 25 inside
`sim_tick::run_table`, before row 26 `first_person` and only in a tick whose run
flag is set, as `game_tick` calls them (the frame's services, docs/engine/sim-world/sim-world-design.md,
"Outside the World"). The other rows of this table still import their record at
each run, as below.

The envelope's open reads `TICK_ENTRY` (the objects, the players and the game
records) from the guest in whole (`world::import_tick_entry`), and the close, run as
its own row (`sim_tick::ENVELOPE_CLOSE_ROW`, entry `RECORD_AFTER`), reads it again
(`world::import_tick_close`) for what the guest wrote since. The objects' read is
watched either way.

The players and the game records are read again only when the
guest wrote some of the pages they were read from: the open notes the spans its
imports read (`envelope_watch::Reads`) and arms a write watch over them after its
last import, and the close drains it (`envelope_watch::vouches`), keeping the world's
copy when the previous drain was the open's and none of those pages was written. A
memory with no watch, an open that armed nothing and a nested open import as before.
The run flag is read after the phases and after the close as it always was.

Each phase's state is a typed record in its owning crate, with `Record`
write and read, a section `VERSION`, a process static and a `Store` the World
attaches (`sim_bridge::world::with_all_stores`). The glue imports the record
from the guest at every run (the guest's other writers remain), steps the
system, and scatters the fields the phase owns back; nothing runs a body over
a byte view of guest memory.

| Phase | Store | Crate and module | Kind |
|---|---|---|---|
| 2 `input_random` | the shared seed word: `Rng::step` and `draw_sticks` | `sim-world` `rng.rs` | `RNG` |
| 4 `pool_walk_4f5724` | `Playbacks`, a `Pool` of recording playbacks | `sim-players` `screen.rs` | `SCREEN` |
| 5 `periodic_sound_walk` | `History`, the snd! history bit cells | `sim-sound` `history.rs` | `SOUND_HISTORY` |
| 7 `stats_update` | `results::State`, the post-game results block | `sim-game` `results.rs` | `GAME` |
| 9 `cluster_visibility` | `clusters::State`, the three cluster sets | `sim-game` `clusters.rs` | `GAME` |
| 14 `game_save_update` | `Activity`, the activity `Pool` and rank list | `sim-havok` `activity.rs` | `ACTIVITY` |
| 19 `state_4f55ec_update` | `timers::State`, the timers and the pair tables | `sim-game` `timers.rs` | `GAME` |
| 20, 21 | `over::State`, the game-over flag, countdown and fade | `sim-game` `over.rs` | `GAME` |
| the tick and rate | `time::Clock` | `sim-game` `time.rs` | `GAME` |
| 6 `game_engine`, 17 `post_game` | `engine::State`, the engine globals and the rounds | `sim-game` `engine.rs`, `rounds.rs` | `GAME` |
| 22 `game_save_policy` | `save_policy::State` | `sim-game` `save_policy.rs` | `GAME` |
| 23 `time_clock_13c680` | `clock::State`, the timed block | `sim-game` `clock.rs` | `GAME` |
| 24 `object_list_update` | `Cache`, three `Pool`s of cache entries, placements and requests | `sim-world` `cache.rs` | `CACHE` |
| 25 `net_flag_decay` | `Net`, the two timed levels | `sim-world` `net.rs` | `NET` |
| 27 `screen_shake_players` | `Shake`, the block and four user records | `sim-players` `screen.rs` | `SCREEN` |

`ai_update_matches_lifted`, `hs_update_matches_lifted` and
`post_game_matches_lifted`,
`tick_phases_differential.rs` (one test per `tick_phases` module)
`hud_matches_lifted` and `first_person_slot_refresh_matches_lifted`
(`engine/tests/sim_tick_differential.rs`) hold
the bodies to the lifted functions with the guest callees stubbed. The in-place
call that avoids the unwind per phase is a later speed-up, not a
prerequisite.

**Presentation phases.** `Phase::is_local` selects the three phases that need a local view. Screen shake still advances on a host without a view.

Phases 26 (first person `0x165dc1`, in Rust: `engine/src/players_phases.rs`, a `World` row, `players_phases::row::ROW`), 28 (HUD
`0x1917b2`, in Rust: `engine/src/players_phases/hud.rs`) and 29 (the countdown requests `0x16f200`, in Rust: `engine/src/countdown_requests.rs`) are the seats'
views (`impl.sim.present`, on; `Present::LocalOnly`). Rows 26 to 29 are `World` rows: they declare the seats' store (`StoreId::Seats`, which the World does not hold yet) and reach its guest memory through the row's callout handle; the HUD's four callees and first person's 15 are declared callouts:

| Local users mapped | The three phases | Their random draws |
|---|---|---|
| none (phantoms, hosts) | not called; 0 calls and 0 ns in the ledger | none |
| one or more | called in retail order | from `PRESENT_SEEDS`, the presentation's own copy of both shared seeds `[0x4e7408]` `+0` and `+4`, swapped in before each phase and the sim's put back after |

So the sim's draws, and the hash, are the same with 0 and 4 views
(`hash_equal_with_0_and_4_views`, `sim-bridge/src/present.rs`). The stream
starts as the sim's seeds, lives for the process and is not saved. If the
initial seed words are unavailable, the phase runs on the sim's seeds and
increments `sim_tick::unisolated`.

A failed swap stops the tick before the phase runs and attempts to undo
any write that succeeded. After the phase, `PresentSeeds` attempts both
restores even on a row error. A failed row keeps its original error and
logs any additional restore fault. The stream advances only after the row,
seed readback and both restores succeed.

The remaining hooks on `GAME_TICK` run as before (the events row above is the
one that moved into the table): the driver takes the original's place
in the chain, so each `before`, `after` and
`observe_after` hook (lockstep's hash, telemetry, the agent's queued calls,
actor-net, cheats, skulls, co-op, firefight) fires at the same point around
it, and a `before` that returns skips the body. `existing_tick_hooks_still_fire`
(`sim-bridge/src/tick.rs`) pins the order in the plan text.

**The ledger.** `sim_bridge::tick::LEDGER` counts each guest call per phase
(`engine::sim_tick::Ledger`) and times it: nanoseconds per phase as a
running total and for the last tick, the tick body's, and the loop's (tick
entry to the next entry, which holds the sound that runs outside the 29
phases).

The clock is `Instant`, read once after each phase and three times per tick;
the phases' times are consecutive spans, so they sum to at most the tick's.
`sim.ledger` ([the agent API](../../extensions/agent/agent-api.md)) reads
it, `profile.counters` carries it as `sim_tick_phase_<n>_ns`, and the sim
report's `tick_phases` block holds the per-match means. Wave benches read
the phases there. The ratchet is
`crates/engine/sim-bridge/tick-ledger.toml`: the number of guest phases per
map kind, which only falls. `ledger_ratchet_does_not_grow` fails when the
phase table owns more guest phases than the file allows, and a slice that
moves a phase to Rust lowers the number in the same commit. The goal is 0:
only our own simulation.

**Row seams.** A `SYSTEMS` row carries the stores it `reads` and `writes`
(`sim_world::StoreSet`) and a `Run`: `World` (Rust over typed stores, no
guest memory), `Port` (Rust that still addresses guest memory) or `Guest`
(the lifted body). Every `Port` and `Guest` row is a seam, and no row is a
`World` row yet ([sim-world-design.md](../sim-world/sim-world-design.md), "The
schedule"). The driver (`sim_tick::run_rows`) calls `Rows::seam` around each
such row: `sim_bridge::tick::WorldSeam` scatters the dirty slots
(`Pool::dirty_slots`) of the stores in `reads` and `writes` before it, and
imports the stores in `writes` after it
(`sim_bridge::world::scatter_dirty`, `import_stores`; the object table and
the effects array over the world's write watches, so only what the guest
wrote since the last read).

The stores the bridge
holds are the objects (with the lights and effects arrays), the players and
the Havok heap; a store the world does not hold yet has nothing to copy. The
tick's first row also imports the objects and players in whole, for what the
loader, the frame loop and the hooks wrote since the last tick, and the tick
no longer imports at its exit. A row that leaves its sets unmapped declares
every store, so its seam copies all of them; rows 10 and 12 also write
physics, because their guest bodies move Havok bodies in the heap.

`crates/engine/sim-bridge/seam-ledger.toml` is the ratchet: per store, the
`Port` rows and the `Guest` rows whose sets name it, which only fall.
`seam_ratchet_does_not_grow` fails when a count is above its line;
`every_port_and_guest_row_has_a_seam` runs a tick and checks that the seam
is called before and after each such row, in table order. A store at 0 in
both tables has no import, no scatter and no memory view.

**Proof.** `sim-bridge/src/tick/differential.rs` runs the
lifted body on the IR interpreter: `phases_run_in_retail_order` compares its
calls with `SYSTEMS` (the odd entries `0x00165dc1` and `0x001917b2` are the
targets the body reaches), and `tick_matches_lifted` compares the
control word arguments, the registers passed to the remaining guest
calls and the game-time page, which
holds the clock step's writes. Both runs set the run flag at the before step.
`sim-bridge/src/tick.rs` covers a clear flag (no phases, the close still
runs, the tick holds) and a close that clears it.
`tests/tick_phases_differential.rs` runs each `engine::tick_phases` module
against its lifted phase from the image's RAM, with only the module's
`GUEST_CALLS` stubbed, so every ported callee runs lifted on the other
side; the stubbed calls and all RAM but the dead stack must agree.
