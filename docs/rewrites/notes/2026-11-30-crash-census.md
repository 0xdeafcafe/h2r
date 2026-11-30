# Crash census: the named crashes a normal game can reach

Supports [hs_vm.md](../../formats/hs/hs_vm.md), [lifted-to-rust-map.md](../sim-bridge/lifted-to-rust-map.md) and [sim-world.md](../sim-world/sim-world.md).

## 2026-11-30: ranked census at `62e4dee60`

Run by `scripts/crash-census.py` on 2026-11-30 against the disc the repo
tests with (`$H2_DISC`), read from source and from `h2 hs MAP --builtins`.
Nothing was run in a game: every row is a site that stops by name when
reached, ranked by how early a normal game reaches it.

How to reproduce:

```text
export H2_DISC=<ISO path>            # only for the per-map hs reach
python3 scripts/crash-census.py      # markdown report; --json for the findings
```

Without `$H2_DISC` the static part still prints (counts, callouts, panic
sites). The pruned table comes from `$H2_IMAGE_LIB` (default
`/Volumes/Builds/h2recomp/image/fast/libh2game.dylib`); without it the
callouts are unchecked.

### What each source gave

| Source | Method | Result |
|---|---|---|
| hs builtin gaps | retail evaluators `0x29ed00..0x2ae000` with no `sim_script::natives` body (147), not HOOKED (27), not a VM native (`not`, `pin`, `random_range`, `real_random_range`) and not a discarded stub (its shape read from the XBE, as `hs::vm::image` does); then `h2 hs MAP --builtins` on mainmenu, the 15 campaign maps and the 12 multiplayer maps | 48 gap evaluators are reached by some map's scripts; waterworks and zanzibar reach 2 each, colossus reaches 9 builtins and no gap, the other 9 multiplayer maps reach none |
| Guest callouts | 271 callees declared by the AI, Havok shell and bracket, players, first-person, effects, lights and game rows, each looked up in the lift's pruned table (936 roots, 2652 left-out ranges) | 0 stop by name: 244 land on lifted code, 26 are Rust-owned entries, 1 sits in left-out code that `ADDRESSES` keeps for the next lift |
| `panic!`, `unimplemented!`, `todo!`, `gap!` | every site outside tests in the 19 rewrites crates (682) | 20 named gaps, 17 declined cases, 645 invariant guards |

A declared callout cannot stop: the lift keeps every address a row declares
(`calls_guest_at`, `calls_guest_slice`), and the table check confirms it. What
does stop is a Rust call to a guest address no row declares (`Callouts::call`
panics by name). That was the AI's `268840` fault, fixed by the callee table in
`795fcae18`. The census does not look for the same class in the other rows,
because their targets are named constants at call sites, not a table
("Not covered").

### Ranked

Tier order: boot and menu, multiplayer, campaign tick path, per-map script
call (campaign order, 01a first), rare event. Inside the per-map tier a row
sorts by the earliest campaign map that reaches it, then by how many maps do.
The hs reach is static: it follows both branches of every `if`, so a row is a
map that may call the builtin, not one that does on a normal route.

The tier of a panic site is a judgment from its message (the census cannot
measure frequency). `net_world.rs:184` fires when a network entity type has no
store writer. The island solve declines for a class the Rust solver lacks. The
AI rows fire when a perception kind or pairing outside the ported nine appears.
A campaign run and a match on the shipped build promote or demote a row.

| rank | site | kind | owner | fires when |
|---|---|---|---|---|
| 1 | `0x2a9740 cinematic_start` | hs builtin gap | Scripts | boot/menu: mainmenu.map scripts; also 15 of 15 campaign maps, first 01a_tutorial |
| 2 | `sim-bridge/src/net_world.rs:184` | named gap panic | Network | multiplayer: a network entity type with no store writer (MP, join or co-op) |
| 3 | `engine/src/havok_shell.rs:2528` | named gap panic | Physics | multiplayer: an island's solve declines (a constraint the Rust solver lacks); a match with rolling bodies; frequency not measured |
| 4 | `0x2a9760 cinematic_stop` | hs builtin gap | Scripts | multiplayer: waterworks and zanzibar scripts; also 15 of 15 campaign maps, first 01a_tutorial |
| 5 | `sim-ai/src/actors.rs:1240` | named gap panic | AI | campaign tick: a perception kind beyond the nine-row table: AI sees an unusual target |
| 6 | `sim-ai/src/actors.rs:1382` | named gap panic | AI | campaign tick: a perception kind beyond the nine-row table: AI sees an unusual target |
| 7 | `sim-ai/src/perception.rs:1864` | named gap panic | AI | campaign tick: an AI perception pairing the port does not do (0x25d020) |
| 8 | `sim-ai/src/perception.rs:1868` | named gap panic | AI | campaign tick: an AI perception pairing the port does not do (0x25d020) |
| 9 | `sim-ai/src/x/unit.rs:109` | named gap panic | AI | campaign tick: an AI unit read before the object body (0x10f8f0) |
| 10 | `sim-ai/src/l2.rs:136` | named gap panic | AI | campaign tick: a perception kind beyond the nine-row table: AI sees an unusual target |
| 11 | `sim-ai/src/l2.rs:148` | named gap panic | AI | campaign tick: a perception kind beyond the nine-row table: AI sees an unusual target |
| 12 | `0x2a99b0 game_won` | hs builtin gap | Scripts | per-map script call: 15 of 15 campaign maps, first 01a_tutorial |
| 13 | `0x2a47f0 device_set_position` | hs builtin gap | Scripts | per-map script call: 14 of 15 campaign maps, first 01a_tutorial |
| 14 | `0x2a2760 objects_can_see_object` | hs builtin gap | Scripts | per-map script call: 11 of 15 campaign maps, first 01a_tutorial |
| 15 | `0x2a9bb0 game_safe_to_save` | hs builtin gap | Scripts | per-map script call: 11 of 15 campaign maps, first 01a_tutorial |
| 16 | `0x2a3590 custom_animation_loop` | hs builtin gap | Scripts | per-map script call: 9 of 15 campaign maps, first 01a_tutorial |
| 17 | `0x2a3520 custom_animation` | hs builtin gap | Scripts | per-map script call: 8 of 15 campaign maps, first 01a_tutorial |
| 18 | `0x2a6810 cs_command_script_running` | hs builtin gap | Scripts | per-map script call: 3 of 15 campaign maps, first 01a_tutorial |
| 19 | `0x2a9400 player0_looking_up` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 01a_tutorial |
| 20 | `0x2a9430 player0_looking_down` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 01a_tutorial |
| 21 | `0x2ab740 controller_get_look_invert` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 01a_tutorial |
| 22 | `0x2a3600 custom_animation_relative` | hs builtin gap | Scripts | per-map script call: 14 of 15 campaign maps, first 01b_spacestation |
| 23 | `0x2a4b90 device_set_position_track` | hs builtin gap | Scripts | per-map script call: 9 of 15 campaign maps, first 01b_spacestation |
| 24 | `0x2a27c0 objects_can_see_flag` | hs builtin gap | Scripts | per-map script call: 7 of 15 campaign maps, first 01b_spacestation |
| 25 | `0x2a3450 unit_get_custom_animation_time` | hs builtin gap | Scripts | per-map script call: 6 of 15 campaign maps, first 01b_spacestation |
| 26 | `0x2a58f0 ai_fighting_count` | hs builtin gap | Scripts | per-map script call: 3 of 15 campaign maps, first 01b_spacestation |
| 27 | `0x2a31b0 scenery_get_animation_time` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 01b_spacestation |
| 28 | `0x2a5e60 ai_vehicle_reserve` | hs builtin gap | Scripts | per-map script call: 11 of 15 campaign maps, first 03a_oldmombasa |
| 29 | `0x2a61b0 ai_combat_status` | hs builtin gap | Scripts | per-map script call: 11 of 15 campaign maps, first 03a_oldmombasa |
| 30 | `0x2a5c60 ai_spawn_count` | hs builtin gap | Scripts | per-map script call: 10 of 15 campaign maps, first 03a_oldmombasa |
| 31 | `0x2a5cf0 ai_trigger_test` | hs builtin gap | Scripts | per-map script call: 10 of 15 campaign maps, first 03a_oldmombasa |
| 32 | `0x2a6530 ai_scene` | hs builtin gap | Scripts | per-map script call: 10 of 15 campaign maps, first 03a_oldmombasa |
| 33 | `0x2a4140 vehicle_unload` | hs builtin gap | Scripts | per-map script call: 9 of 15 campaign maps, first 03a_oldmombasa |
| 34 | `0x2a40e0 vehicle_load_magic` | hs builtin gap | Scripts | per-map script call: 8 of 15 campaign maps, first 03a_oldmombasa |
| 35 | `0x2a3d50 vehicle_test_seat_list` | hs builtin gap | Scripts | per-map script call: 7 of 15 campaign maps, first 03a_oldmombasa |
| 36 | `0x2a5e00 ai_vehicle_reserve_seat` | hs builtin gap | Scripts | per-map script call: 5 of 15 campaign maps, first 03a_oldmombasa |
| 37 | `0x2a1ee0 object_model_targets_destroyed` | hs builtin gap | Scripts | per-map script call: 4 of 15 campaign maps, first 03a_oldmombasa |
| 38 | `0x2a6870 cs_command_script_queued` | hs builtin gap | Scripts | per-map script call: 3 of 15 campaign maps, first 03a_oldmombasa |
| 39 | `0x2aa890 player_training_activate_flashlight` | hs builtin gap | Scripts | per-map script call: 2 of 15 campaign maps, first 03a_oldmombasa |
| 40 | `0x2a4bf0 device_set_overlay_track` | hs builtin gap | Scripts | per-map script call: 4 of 15 campaign maps, first 03b_newmombasa |
| 41 | `0x2a3670 custom_animation_relative_loop` | hs builtin gap | Scripts | per-map script call: 2 of 15 campaign maps, first 03b_newmombasa |
| 42 | `0x2a5250 ai_erase_all` | hs builtin gap | Scripts | per-map script call: 8 of 15 campaign maps, first 04a_gasgiant |
| 43 | `0x2a6000 ai_enter_squad_vehicles` | hs builtin gap | Scripts | per-map script call: 4 of 15 campaign maps, first 04a_gasgiant |
| 44 | `0x2a3db0 vehicle_test_seat` | hs builtin gap | Scripts | per-map script call: 3 of 15 campaign maps, first 04a_gasgiant |
| 45 | `0x2a8370 cs_approach_stop` | hs builtin gap | Scripts | per-map script call: 2 of 15 campaign maps, first 04a_gasgiant |
| 46 | `0x2aa8d0 player_training_activate_stealth` | hs builtin gap | Scripts | per-map script call: 2 of 15 campaign maps, first 04a_gasgiant |
| 47 | `0x2a10d0 list_count_not_dead` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 04a_gasgiant |
| 48 | `0x2a5a70 ai_swarm_count` | hs builtin gap | Scripts | per-map script call: 3 of 15 campaign maps, first 04b_floodlab |
| 49 | `0x2a65a0 ai_scene` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 04b_floodlab |
| 50 | `0x2a5120 ai_vitality_pinned` | hs builtin gap | Scripts | per-map script call: 2 of 15 campaign maps, first 05b_deltatowers |
| 51 | `0x2a3400 unit_is_emitting` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 06a_sentinelwalls |
| 52 | `0x2a6200 flock_start` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 06b_floodzone |
| 53 | `0x2a6270 flock_stop` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 06b_floodzone |
| 54 | `0x2a4970 device_group_set` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 07a_highcharity |
| 55 | `0x2a7cd0 cs_stop_custom_animation` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 07a_highcharity |
| 56 | `0x2ab8c0 play_credits` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 08b_deltacontrol |
| 57 | `0x2ab910 bink_time` | hs builtin gap | Scripts | per-map script call: 1 of 15 campaign maps, first 08b_deltacontrol |
| 58 | `engine/src/havok_array.rs:233` | named gap panic | Physics | rare event: an island holds an action class the image does not have |
| 59 | `engine/src/havok_array.rs:282` | named gap panic | Physics | rare event: a constraint class outside the seven |
| 60 | `engine/src/havok_agent.rs:198` | named gap panic | Physics | rare event: a type 0x16 agent detaches from its shapes: a body destroyed mid-contact |
| 61 | `engine/src/havok_agent.rs:283` | named gap panic | Physics | rare event: an agent class outside the fourteen tables: a new body pair kind |
| 62 | `engine/src/havok_agent.rs:311` | named gap panic | Physics | rare event: the contact manager's constraint removal declines |
| 63 | `engine/src/havok_agent.rs:339` | named gap panic | Physics | rare event: an agent class outside the eleven tables |
| 64 | `engine/src/havok_agent.rs:380` | named gap panic | Physics | rare event: the world's constraint removal declines |
| 65 | `engine/src/havok_agent.rs:418` | named gap panic | Physics | rare event: a body drops its last reference to a contact constraint (Halo callbacks) |
| 66 | `engine/src/havok_agent.rs:428` | named gap panic | Physics | rare event: a contact constraint with the heap flag set |
| 67 | `sim-ai/src/cx.rs:131` | named gap panic | AI | rare event: a case the port declines |

### Per-map hs gaps, by first campaign map

The per-map rows in the order a player meets them. The number is how many of
the 15 campaign maps may call the builtin.

| First map | New gap evaluators |
|---|---|
| 01a_tutorial | `game_won` 15, `device_set_position` 14, `objects_can_see_object` 11, `game_safe_to_save` 11, `custom_animation_loop` 9, `custom_animation` 8, `cs_command_script_running` 3, `player0_looking_up` 1, `player0_looking_down` 1, `controller_get_look_invert` 1 |
| 01b_spacestation | `custom_animation_relative` 14, `device_set_position_track` 9, `objects_can_see_flag` 7, `unit_get_custom_animation_time` 6, `ai_fighting_count` 3, `scenery_get_animation_time` 1 |
| 03a_oldmombasa | `ai_vehicle_reserve` 11, `ai_combat_status` 11, `ai_spawn_count` 10, `ai_trigger_test` 10, `ai_scene` 10, `vehicle_unload` 9, `vehicle_load_magic` 8, `vehicle_test_seat_list` 7, `ai_vehicle_reserve_seat` 5, `object_model_targets_destroyed` 4, `cs_command_script_queued` 3, `player_training_activate_flashlight` 2 |
| later maps | one to six each; see the ranked table |

Every campaign map reaches 4 to 30 gap evaluators: `08b_deltacontrol` the most
(30), `00a_introduction` the fewest (4). Porting the 01a and 01b rows (16
evaluators) clears the first two levels; the 03a row (12) is the largest single
step after that.

### Declined cases, not ranked

17 `unimplemented!` sites name a refusal, not a missing port. Twelve are render
ports (`water_end`, `native_fog_fans`, `native_fog_quad`, `native_post`,
`native_targets`, `native_flare_query`, `effect_materials`, `native_hud/fade`,
`gap.rs`), which the render policy (log once, draw nothing) mostly turns into a
log line. The rest are `sim_seats` aim and device reads, `present.rs`, the
animation filter and the lightmap's tick-record sample
(`sim_lightmap/mod.rs:536`, Effects: a lit object whose record declines).

The 645 invariant guards by owner: unknown 213, Objects 87, Render 83, AI 79,
Physics 77, Effects 49, Network 30, Players 20, Scripts 7. They are
`entered at {pc}`, ABI and memory-shape checks, not gaps.

### Not covered

- A Rust call to an undeclared guest address in the players, effects, lights and
  game rows. The AI row has a test that keeps its wrappers and its table level;
  the other rows would need the same test, or a lint over `call_guest` targets.
- Frequency. No row was reached in a game for this note. The pruned table was
  read from the fast module built 2026-11-29 23:50, before `795fcae18`; the one
  stop it showed (`0x1b9190`, inside `AI_TARGET_SCORE`'s range) is listed in
  `callees::ADDRESSES`, which the next lift keeps. Rebuild the image and rerun to
  confirm 0.
- The Halo 1 campaign's rebound evaluators (`HOOKED` runs them in the guest) and
  `MemFault` reads that stop a body.
- Networked (Live and co-op) paths beyond `net_world.rs`.
