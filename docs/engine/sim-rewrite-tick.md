# The tick driver

Status: Built. There is no switch.
Code: `crates/rewrites/engine/src/sim_tick.rs` (`engine::sim_tick::run`), `crates/rewrites/sim-bridge/src/tick.rs` (`TickDriver`, `LEDGER`). Tests: `crates/rewrites/engine/tests/sim_tick_differential.rs`, `crates/rewrites/sim-bridge/src/tick.rs`.

The game tick runs from Rust, in the original's order. The flow is the diagram under "The tick driver" in [sim-rewrite.md](sim-rewrite.md).

`GAME_TICK` (`0x00137fe0`) runs from Rust: `engine::sim_tick::run`, installed
by `sim_bridge::tick::TickDriver` as the body of the point with
`implement_async`. There is no switch. It does what the original does, in the
original's order:

0. the events row: `damage::tick_starts` empties the last tick's event buffer
   (what a hook on `GAME_TICK`'s entry did);
1. the x87 control word through the CRT (`0x003212d6`, `_controlfp` with new
   word `0x9001f` and mask `0xfffff`);
2. the `0x4048`-byte update record on the guest stack below the entry `ESP`,
   built by `0x000682e0` and applied by `0x000683a0`;
3. the run flag, the byte at record `+4` (`RUN_FLAG`). When it is clear the
   phases and the clock step are skipped;
4. the 29 phases of [the sim review](../reviews/2026-11-20-sim.md) section 2.1
   (`engine::sim_tick::SYSTEMS`, one ordered table, every row named). Phase 1 (`0x0014d3a0`) takes the record as
   its one stack argument (`ret 4`) with `ECX` = record; phases 2-29 take no
   argument and see `EBX` = record (`Form`; `0x00138db0` reads it);
5. the clock step (`0x001380b4`), inside the run branch: `[*TICK_CLOCK + 0x14]`
   falls by one to zero and `[*TICK_CLOCK + 4]` gains the f32 tick length
   `[*GAME_TIME + 4]`;
6. the record's close `0x000684e0` (`ESI` = record), which runs whether or
   not the flag was set;
7. the tick count at game time `+8`, which advances only if the flag is still
   set after the close.

**Names.** The 14 rows that had only an address are named from the lifted
code (`input_random` `0x138db0` steps the shared seed per action axis;
`periodic_sound_walk` `0x20b660` runs the `snd!` group every N ticks;
`game_over_check` `0x138e40`; `game_save_update` `0x2268e0` and
`game_save_policy` `0x226050` (the save module); `screen_shake_players`
`0x153950`; `net_flag_decay` `0x225730`; the rest carry the global they
walk: `pool_walk_4f5724`, `state_4f55ec_update`, `time_clock_13c680`,
`object_list_update`, `script_globals_step`, `input_record_apply`,
`stats_update`). `the_rows_are_retail_order` pins the names in order.

**The rate.** `TICK_RATE_HZ` is 30 and `tick_length(rate)` is the one place
a rate becomes a step; no row holds a literal 30.

Each phase has an owner. A guest phase is a guest call (`GuestCall`, awaited,
with the record's bytes reserved below the call's stack); a Rust phase is a
body in the driver. Twenty phases are Rust; the other 9 are guest calls,
and `tick-ledger.toml` counts them. The phases ported whole from their
lifted bodies are one module each under `engine/src/tick_phases/`
(`tick_phases::owns`, `tick_phases::run`); a callee owned by another
subsystem stays a guest call, named in the module's `GUEST_CALLS`:

| Phase | Rust body | What it still calls in the guest |
|---|---|---|
| 1 `players_before` `0x14d3a0` | `engine/src/players_before.rs`, `players_before/leaves.rs`, `players_before/calls.rs` | the spawn gate, the spawn and its follow-up `15ed60`, the respawn `14f0f0`, the display test `163b60`, the record replies `14f820` and the seats `1505f0`, `150790`; under the Rust callees, the engine virtual `+0x18`, the co-op checks `cc170`, `1ca670` and placing `14e970`, the message `b5a70`, the event post and the peer drop |
| 2 `input_random` `0x138db0` | `engine/src/tick_phases/input_random.rs` | nothing |
| 3 `ai` `0x1c83c0` | `engine/src/ai_update.rs` | 28 helper entries in `ai_update::GUEST_CALLS`; all six system bodies and teardown run in Rust |
| 5 `periodic_sound_walk` `0x20b660` | `engine/src/tick_phases/sound_history.rs` | nothing; a zero period (the guest's divide fault) panics by name |
| 7 `stats_update` `0x195ed0` | `engine/src/tick_phases/game_results.rs` | the CRT `time` `0x321aae` when the block opens; the engine's standings `0x23f3e0` (the game engine's sort), read back from the frame |
| 8 `script_scheduler` `0x209310` | `engine/src/hs_update.rs` | the evaluators of engine-facing builtins, parked by the Rust VM (`engine/src/hs_runtime.rs`); its tail call, the object-list sweep `0x1deed0`, is `engine/src/hs_object_lists.rs` |
| 14 `game_save_update` `0x2268e0` | `engine/src/tick_phases/physics_activity.rs` | the pool refresh `0x226ce0` and merge pass `0x226f80` (they build Havok records), the update `0x228770` and the release `0x2266a0` (in and out of the physics world); a nearest-player kind past its four-entry jump table panics by name |
| 15 `effects` `0x176e40` | `engine/src/effects_phase.rs` | the walk's nine callees |
| 17 `post_game` `0x15ca10` | `engine/src/post_game.rs` | eleven functions; the round state machine `0x15c550` is `engine/src/round_state.rs`, whose state change still calls its leaves and the engine's state virtual |
| 18 `players_after` `0x14d8b0` | `engine/src/players_after.rs` | sixteen leaves: the controls, the hold test, the reply build and send, the fades and sounds, the record test and use, the per-player steps |
| 19 `state_4f55ec_update` `0x1df500` | `engine/src/tick_phases/state_4f55ec.rs` | the AI's notice `0x1c9830(a, b, 0, 0)`, the AI lane's |
| 20 `game_over_check` `0x138e40` | `engine/src/tick_phases/game_over_check.rs` | nothing |
| 21 `script_globals_step` `0x138eb0` | `engine/src/tick_phases/game_over_fade.rs`; the end fade `0x188cd0`, the class target `0x221980`, `strstr` `0x3217c0` and gain to dB `0x2197f0` in `tick_phases/sound_classes.rs` | nothing |
| 22 `game_save_policy` `0x226050` | `engine/src/tick_phases/game_save_policy.rs` | the save `0x12b790`, the AI's blocker query `0x1ca2d0(0)` and the eight subsystem safety queries (`0xfa9a0`, `0x10ca00`, `0x1778d0`, `0xcc170`, `0x14df40`, `0x14deb0`, `0xf7a60`, `0xf7ca0`) |
| 23 `time_clock_13c680` `0x13c680` | `engine/src/tick_phases/time_clock.rs` | nothing |
| 24 `object_list_update` `0x123430` | `engine/src/tick_phases/object_list_update.rs` | the cache's placement `0x123550` and its I/O read `0x1235b0`, the allocator's and the loader's |
| 25 `net_flag_decay` `0x225730` | `engine/src/tick_phases/net_flag_decay.rs` | the player's net record update `0x18fe9e` (`EDI` = net index), the network's |
| 26 `first_person` `0x165dc1` | `engine/src/players_phases.rs`, `players_phases/slot.rs`, `players_phases/finish.rs` | the finish `0x166d75` is Rust (`players_phases/finish.rs`) over 24 leaves, with the length `0x24590`, the range `0x259d0` and the CRT `fmod` `0x373b6a` answering in `st(0)`; the selection map `0x16896f`, the block refresh `0x1682bf`, the slot id `0xcbd50`, the slot clear `0x168311` and the slot refresh `0x167e86` (with the state step `0x16834a`, the channel reset `0x1c63f0` and the flag search `0x1dd490`) are Rust; the refresh's own selection index `0x16898b`, seat id `0x166561` and last step `0x16840e` are Rust too, and it still calls ten leaves (the unit test, the channel, state and tag events, the animation manager's initialiser, node lookup, transform query, graph, bind and track lookup) |
| 27 `screen_shake_players` `0x153950` | `engine/src/tick_phases/screen_shake.rs` | nothing; a zero fade divisor (the guest's divide error) panics by name |
| 29 `countdown_requests` `0x16f200` | `engine/src/countdown_requests.rs` | nothing |

`ai_update_matches_lifted`, `hs_update_matches_lifted` and
`post_game_matches_lifted`, `players_before_matches_lifted`,
`tick_phases_differential.rs` (one test per `tick_phases` module),
`players_after_matches_lifted` and `first_person_slot_refresh_matches_lifted`
(`engine/tests/sim_tick_differential.rs`) hold
the bodies to the lifted functions with the guest callees stubbed. The in-place
call that avoids the unwind per phase is a later speed-up, not a
prerequisite.

**Presentation phases.** Phases 26 (first person `0x165dc1`, in Rust: `engine/src/players_phases.rs`), 28 (HUD
`0x1917b2`) and 29 (the countdown requests `0x16f200`, in Rust: `engine/src/countdown_requests.rs`) are the seats'
views (`impl.sim.present`, on; `Present::LocalOnly`):

| Local users mapped | The three phases | Their random draws |
|---|---|---|
| none (phantoms, hosts) | not called; 0 calls and 0 ns in the ledger | none |
| one or more | called in retail order | from `PRESENT_SEEDS`, the presentation's own copy of both shared seeds `[0x4e7408]` `+0` and `+4`, swapped in before each phase and the sim's put back after |

So the sim's draws, and the hash, are the same with 0 and 4 views
(`hash_equal_with_0_and_4_views`, `sim-bridge/src/present.rs`). The stream
starts as the sim's seeds, lives for the process and is not saved. A phase
whose seed words do not read runs on the sim's seeds, counted by
`sim_tick::unisolated`.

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
`sim.ledger` ([the agent API](../runtime/agent-api.md)) reads
it, `profile.counters` carries it as `sim_tick_phase_<n>_ns`, and the sim
report's `tick_phases` block holds the per-match means. Wave benches read
the phases there. The ratchet is
`crates/rewrites/sim-bridge/tick-ledger.toml`: the number of guest phases per
map kind, which only falls. `ledger_ratchet_does_not_grow` fails when the
phase table owns more guest phases than the file allows, and a slice that
moves a phase to Rust lowers the number in the same commit. The goal is 0:
only our own simulation.

**Row seams.** A `SYSTEMS` row carries the stores it `reads` and `writes`
(`sim_world::StoreSet`) and a `Run`: `World` (Rust over typed stores, no
guest memory), `Port` (Rust that still addresses guest memory) or `Guest`
(the lifted body). Every `Port` and `Guest` row is a seam, and no row is a
`World` row yet ([sim-world-design.md](sim-world-design.md), "The
schedule"). The driver (`sim_tick::run_rows`) calls `Rows::seam` around each
such row: `sim_bridge::tick::WorldSeam` scatters the dirty slots
(`Pool::dirty_slots`) of the stores in `reads` and `writes` before it, and
imports the stores in `writes` after it
(`sim_bridge::world::scatter_dirty`, `import_stores`).

The stores the bridge
holds are the objects (with the lights and effects arrays), the players and
the Havok heap; a store the world does not hold yet has nothing to copy. The
tick's first row also imports the objects and players in whole, for what the
loader, the frame loop and the hooks wrote since the last tick, and the tick
no longer imports at its exit. A row that leaves its sets unmapped declares
every store, so its seam copies all of them; rows 10 and 12 also write
physics, because their guest bodies move Havok bodies in the heap.

`crates/rewrites/sim-bridge/seam-ledger.toml` is the ratchet: per store, the
`Port` rows and the `Guest` rows whose sets name it, which only fall.
`seam_ratchet_does_not_grow` fails when a count is above its line;
`every_port_and_guest_row_has_a_seam` runs a tick and checks that the seam
is called before and after each such row, in table order. A store at 0 in
both tables has no import, no scatter and no memory view.

**Proof.** `tests/sim_tick_differential.rs` (engine, `differential`) runs the
lifted body on the IR interpreter: `phases_run_in_retail_order` compares its
calls with `SYSTEMS` (the odd entries `0x00165dc1` and `0x001917b2` are the
targets the body reaches), and `tick_matches_lifted` compares the
envelope's registers and stack arguments (the control word's mask included),
the phases' `ECX`, `EBX` and stack argument, and the game-time page, which
holds the clock step's writes. Both runs set the run flag at the before step.
`sim-bridge/src/tick.rs` covers a clear flag (no phases, the close still
runs, the tick holds) and a close that clears it.
`tests/tick_phases_differential.rs` runs each `engine::tick_phases` module
against its lifted phase from the image's RAM, with only the module's
`GUEST_CALLS` stubbed, so every ported callee runs lifted on the other
side; the stubbed calls and all RAM but the dead stack must agree.
