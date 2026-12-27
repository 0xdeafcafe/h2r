# World teardown and rebuild in Rust

Status: Partly built. The four lifecycle drivers walk `engine::lifecycle::TABLE`. Rows 25 and 27, the kill volume row and row 57's new-map callback run in Rust and the other populated slots use the guest dispatcher. The pool reset, `Lifecycle`, map epoch and `drop_derived` are built (L2). `havok_teardown::Teardown` and `Rebuild` are the physics teardown's and rebuild's stage machines. The pressure loop still makes three guest calls. `sim_havok::mem` holds the memory system's init and quit (T6).
Code: `crates/engine/engine/src/havok_pressure.rs` (`Check`, the caller that exists), `crates/engine/engine/src/havok_teardown.rs` (`Teardown` and `Rebuild` built), `crates/engine/engine/src/lifecycle.rs` (new). Tests: `crates/engine/engine/tests/sim_havok_differential.rs`, `crates/engine/engine/tests/lifecycle_differential.rs` (new).
Switch: none.

```text
retail                                         end state
------                                         ---------
lifecycle table 0x440dd8, 68 rows x 9 words    engine::lifecycle::TABLE, 68 rows of Slot
  0x137ca0  new map        col 2, first..last    lifecycle::new_map(&mut World)
  0x137d00  dispose map    col 3, last..first    lifecycle::dispose_map(&mut World)
  0x137d40  activate BSP   col 4, first..last    lifecycle::activate_bsp(&mut World)
  0x137da0  deactivate BSP col 5, last..first    lifecycle::deactivate_bsp(&mut World)
pressure loop 0x146bf0                         havok_pressure::Check, three callouts
  0x1c27a0 physics' col 5   teardown             havok_teardown::Teardown (built)
  0x1c2690 physics' col 4   rebuild              havok_teardown::Rebuild (built)
  0x1c4040 one eviction                          havok_evict::Evict
  0x1c4590 level 3 report                        nothing (it writes no state)
```

Retail tears the world down in two places. A map change or a BSP switch walks
a table of per-system callbacks; the Havok memory-pressure loop calls
physics' own pair from that table, and nothing else in it. This page gives
both call trees, what each step needs from a Rust store, and the lanes that
turn each guest call into a Rust sequence. The rule that must hold: a step
runs in retail's order over the store that owns the state, and a step with
no port is a named callout, never a skipped one.

## How it works

### The drivers

```mermaid
flowchart TD
  T[0x18e810 pending transition] --> D[0x18eb80 game teardown]
  D --> B1["0x11c1b0 BSP_SWITCH(-1)"] --> X5[0x137da0 col 5, rows 67..0]
  D --> X3[0x137d00 col 3, rows 67..0]
  T --> L[0x18eaa0 cache load] --> A[0x18f000 GAME_ACTIVATE]
  A --> X2[0x137ca0 col 2, rows 0..67]
  A --> B2[0x11c1b0 BSP_SWITCH] --> X5
  B2 --> X4[0x137d40 col 4, rows 0..67]
  P[0x146bf0 pressure loop] --> E[0x1c4040 evict]
  P --> PT[0x1c27a0 physics col 5]
  P --> PR[0x1c2690 physics col 4]
```

| Driver | Column | Order | Around the walk | Evidence |
|---|---|---|---|---|
| `0x137c20` initialise | 0 | rows 0 to 67 | allocates the game globals `[0x4e6948]` first | **E** |
| `0x137ca0` new map (`ret 4`) | 2 | rows 0 to 67 | `_controlfp`; globals byte `+0` = 1; `0x137dd0` copies the options; after: `+0` = 0, `+1` = 1 | **E** |
| `0x137d00` dispose map | 3 | rows 67 to 0 | globals byte `+0x1120` = 0 first; after: `+1` = 0 | **E** |
| `0x137d40` activate BSP | 4 | rows 0 to 67 | three `0x40`-byte tables of the globals cleared (`+0x1138`, `+0x1178`, `+0x11b8`); active BSP `+2` = `[0x4686c4]` | **E** |
| `0x137da0` deactivate BSP | 5 | rows 67 to 0 | after: active BSP `+2` = -1 | **E** |
| `0x18eb80` game teardown | | | `0x693a0`, `BSP_SWITCH`, `0x137d00`, `0x18edb0`, `0x11be50`, in that order | **E** |
| `0x11c1b0` `BSP_SWITCH` (`ret 8`) | | | a function pointer, `0x137da0`, `0x122bc0`, `0x122b40` (tag data), `0x16e2c0`, `0x137d40` | **E** |

A null slot is skipped in columns 2 to 5; column 0 calls every row. The
shared no-op is `0x175f40`; `TABLE` holds it as `Slot::None`, so the Rust
drivers make no call for it (it is a bare `ret`). The four drivers replace
their guest bodies in every boot profile. `sim-bridge/src/lifecycle.rs`
declares the 89 guest slots in these columns, the options copy and
`_controlfp` through `engine::lifecycle::guest_call_slice()`.

The four `Slot::Native` entries in row 27 run through `engine::lifecycle_objects`
on the driver's `Cx`. Their sole pointer words are `0x4411ac` through
`0x4411b8`. The lift omits the four original callbacks and their private
widget helpers (`0xd4890`, `0xd48d0`).

Row 57's new-map slot is also `Slot::Native`. It stores
`sim_objects::placement_state::PlacementState::for_new_map` through
`[0x4e0324]`, so `0xd4e60` does not skip the next structure. The original
at `0xd4e20` has one pointer word, `0x4415e4`; a lifted driver reaches the
same owner through `sim-bridge/src/boundary/mixed07.rs`.

Row 25's new-map slot (`0x1eb5f0`) and both kill volume slots (`0x1ec480`,
`0x1ec4b0`) are `Slot::Native` too, over `sim_game::physics_constants` and
`sim_game::kill_volumes`. Their pointer words are `0x441164`, `0x441218` and
`0x44121c`; a lifted driver reaches the same owners through
`sim-bridge/src/boundary/mixed24.rs`.

The nested calls listed in
`sim_objects::table::lifecycle::GUEST_CALLS` and the callbacks read from
the widget table and the object system list still use the dispatcher.
Columns 0, 1 and 6 through 8 have separate drivers.

### The table

Rows with a callback other than the no-op in columns 2 to 5. Names come from
the globals a row's callbacks touch and the pages that name those globals;
a name marked **S** is verified by reading the row's initialiser.

| Row | System | New map (2) | Dispose map (3) | Activate BSP (4) | Deactivate BSP (5) |
|---:|---|---|---|---|---|
| 2 | cache state `[0x5107fc]` **S** | `0x11cc10` | | | |
| 9 | `[0x55c158]` **S** | | `0x215720` | | |
| 13 | campaign state `[0x4ee4e4]` **S** | `0x19c190` | `0x19c1d0` | | |
| 16 | game state arena | `0x123c20` | | `0x123d20` | |
| 17 | game time `[0x510c54]` | `0x1465b0` | `0x146610` | | |
| 18 | timers `[0x4f55ec]` | `0x1df4b0` | | | |
| 19 | players `[0x4e8c24]`, `[0x4e8c20]` | `0x14b580` | `0x14b600` | | |
| 20 | `[0x4ed284]` **S** | `0x185b00` | | | |
| 21 | `[0x51e9c0]` **S** | `0x1e6a80` | `0x1e6ae0` | | |
| 22 | game engine `[0x4e9ae8]` | `0x1574c0` | `0x157bb0` | | |
| 23 | simulation, network `0x4cf770` | `0x67ee0` | `0x67f60` | | |
| 24 | `[0x4f93b8]` **S** | `0x11be20` | `0x11be40` | | |
| 25 | `[0x51e9c4]` **S** | `0x1eb5f0` | | | |
| 27 | objects `[0x4e0300]` | `0xb69d0` | `0xb6ab0` | `0xb6bb0` | `0xb6c50` |
| 28, 29 | object globals `[0x5107f0]`, `[0x5107f4]` | `0x109360`, `0x10a9e0` | `0x109380`, `0x10aab0` | | |
| 30 | kill volumes `[0x51e9c8]` | `0x1ec480` | `0x1ec4b0` | | |
| 31 | rasteriser | `0x22590` | `0x226c0` | `0x226a0` | `0x226b0` |
| 32 | object render cache `[0x509434]` | `0x2b540` | `0x2b5a0` | | |
| 34 | `[0x4ed280]` **S** | `0x183ec0` | | `0x183ee0` | `0x183f00` |
| 35 | cluster visibility `[0x4e8c34]` | `0x155380` | `0x155490` | | |
| 36 | camera `[0x4ea934]` | `0x16f0e0` | | `0x16f120` | |
| 37 | decals `[0x4ea94c]`, `[0x4ea950]` | `0x17d2e0` | `0x17d330` | `0x17d350` | `0x17d440` |
| 39 | contrails `[0x4ea940]`, `[0x4ea944]` | `0x17b870` | `0x17b8a0` | `0x17b940` | |
| 40 | effects `[0x4ea93c]`, particles `[0x51ec84]`, `[0x51ec88]`, `[0x510c74]` | `0x175c10` | `0x175c70` | `0x175d70` | |
| 41 | decorators `[0x509438]` | | | `0x3f2b0` | |
| 42 | `[0x4f93ac]` **S** | `0x211030` | | | |
| 43 | `[0x50211c]` **S** | `0x2218a0` | `0x2218e0` | | |
| 44 | sound `[0x4e6380]` | `0x125690` | `0x1257b0` | `0x125920` | |
| 45 | sound history `[0x51e9ec]` | `0x20af90` | | | |
| 46 | dialogue `[0x4ed288]`, `[0x4ed28c]` | `0x188870` | `0x188940` | `0x188980` | |
| 47 | `[0x51ebf4]` **S** | `0x225a80` | | | |
| 48 | controller feedback `[0x502120]` | `0x222a10` | `0x222a60` | | |
| 49 | screen records `[0x510c5c]` | `0x1538b0` | | | |
| 50 | UI `0x54d5a8` | `0x14784e` | `0x147920` | | |
| 51 | `[0x502248]` **S** | `0x13e5d6` | `0x13e610` | | |
| 53 | timed block `[0x510c50]` | `0x13bf60` | `0x13bfc0` | | |
| 54 | script nodes `[0x4f9394]` | `0x20a750` | `0x20a7d0` | | |
| 55 | AI row 4 `[0x4f5724]` | `0x1fb330` | `0x1fb350` | | |
| 57 | `[0x4e0324]` **S** | `0xd4e20` | | `0xd4e30` | |
| 58 | AI `[0x4f55d0]` | `0x1c79e0` | `0x1c7b20` | `0x1c7bb0` | `0x1c7f60` |
| 59 | physics | `0x1c2670` | | `0x1c2690` | `0x1c27a0` |
| 60 | players' BSP pass | | | `0x14b6a0` | |
| 63 | visibility `[0x4f93a4]` | | | `0x210df0` | `0x210e10` |
| 64 | screen effects `[0x4e6740]` | `0x134de0` | | | |
| 66 | save policy `[0x51ebf8]` | `0x225fc0` | | | |

A deactivate therefore runs visibility, physics, AI, decals, row 34, the
rasteriser, then objects. An activate runs the game state arena, objects,
rasteriser, row 34, camera, decals, contrails, effects, decorators, sound,
dialogue, row 57, AI, physics, players, visibility.

### Physics teardown `0x1c27a0`

Every step, in retail's order (**E**, `h2 disasm 0x1c27a0 60`). `havok_teardown::Teardown` runs them; its callees are `havok_teardown::Callee`.

| # | Retail | Disposes | Rust today |
|---:|---|---|---|
| 1 | the pressure byte `[0x47f05b]` saved; set to 1 if clear | nested pressure checks return at once | `Teardown`, over `havok_pressure::ACTIVE` |
| 2 | `0x1c2b10` | every object's body leaves the world; one step | `engine::havok_bracket::Bracket`, inline in `Teardown` |
| 3 | `[0x510c58]` clear: allocator mode `[0x479890]` = 1 | | `Teardown` |
| 4 | `0x30bd50(level body [0x47f048], listener [0x51ecac])` | the listener's slot in the body's array `+0x60` zeroed, or the word before the array when it is not there | `Teardown`, inline |
| 5 | `[0x47f050]` down one; `0x30f800(world, &flag, level body)` | the level body leaves the world (queued when the world's byte `+0x12c` is 1); `&flag` is a stack byte it writes | `Callee::Leave`; cited by `sim_havok::integrate_phase`, no port |
| 6 | `0x278f00` | overflow handling | `Callee::Overflow` |
| 7 | `0x1c34a0` | the world listener `[0x51e9a8]` (`0x30c3e0`, then its `vt[0](../1)`); the world `[0x51e9a4]` and the object `[0x51e9ac]` each lose one reference (`+6`; `[0x51e9a4]` is cleared after the object's decrement); at zero `0x279740` asks whether Halo keeps it (then `+6` = 1) and else `vt[0](../1)` runs | `Teardown`, inline; `Callee::Detach`, `Release`, `Destroy` |
| 8 | `0x1c2890` | the level shape `[0x4f55b0]` (when set) and the level body `[0x47f048]`, the same reference drop, each cleared after | `Teardown`, inline |
| 9 | `[0x47f058]` = 0; `0x1cec80` | every live component released (`0x1cf9f0`, `esi` the record, `edi` the first pool); the component pool's valid byte `+0x29` = 0 | `Teardown`, inline; `Callee::Component` |
| 10 | the activity pools `[0x51ebfc]`, `[0x51ec00]`: `+0x29` = 0; `[0x47f04c]` = -1 | | `Teardown` writes the guest words; `sim_havok::activity` holds the pool |
| 11 | `0x321379([0x51ecac])`; `[0x51ecac]` = 0; the step record `[0x51eca8]`: `vt[0](../1)`, then 0 | the listener and the step record | `Callee::Free`, `Destroy` |
| 12 | `[0x461df4]` = `0x2d7f00` | Havok's base system quits | `Callee::BaseQuit` |
| 13 | `0x146ac0` | the memory system: the borrowed pool (`0x146de0`), the overflow pool (`vt[+0x20]`, `0x12d520`), the directory and class pools (`vt[+0x20]`, always `0x1470f0`, which with flags 0 stores the base pool vtable `0x453760` in the object). Zeroed: `[0x47988c]`, `[0x479890]`, `[0x479894]`, `[0x479898]`, `[0x47989c]`, `[0x4798a0]`, the byte `[0x479880]` and (borrowed pool) the byte `[0x510c48]`. The base `[0x479888]`, `[0x479884]` and the init count `[0x4798b4]` stay | `Callee::MemoryQuit` in `Teardown`; `sim_havok::mem::quit` and `quit_borrowed` (an overflow pool `0x12d520` or a null directory or class pool declines) |
| 14 | the overflow mark `[0x55e4fc]` = 0; the pressure byte restored only if it was clear at the entry | | `Teardown`; `sim_havok::overflow` |

### Physics rebuild `0x1c2690`

| # | Retail | Creates | Rust today |
|---:|---|---|---|
| 1 | `0x146a20` | the memory system: last-rebuild tick `[0x479884]` = -1, mode 1, the directory pool, the class pool (`0x22c3e0`) | `Rebuild`, inline over `sim_havok::mem::init` |
| 2 | `[0x461df0]` = `0x2d8780` | Havok's base system | `RebuildCallee::BaseInit` |
| 3 | `[0x47f04c]` = 0; `0x3202bb(0x28)` then `0x277840` into `[0x51eca8]`; `0x3202bb(4)` with vtable `0x45a72c` into `[0x51ecac]` | the step record and the listener | `RebuildCallee::Alloc`, `Record`; the listener's two stores inline |
| 4 | pools `[0x51ebfc]`, `[0x51ec00]`, `[0x51e9b8]`: `+0x29` = 1, `0x16b7a0`; `[0x502138]` = -1 | empty activity and component pools | `Rebuild`, inline over `guest_layout::datum::DatumArray::make_valid` |
| 5 | `[0x47f058]` = 1; `0x1c2910` | the profile section `0x4558f0` (`0x1e95d0`, `0x1e9650`); the object-record handle table `[0x51e9cc]` (`0x1edc10`, skipped when `[0x47f05a]` is set); the level body `[0x47f048]` from the active BSP's collision (`0x1c3b70`, wrapper `0x1c3b20`); the level shape `[0x4f55b0]` (`0x2df760`) when `[bsp + 0x204]` is above 0 | `engine::havok_level_body::LevelBody`, inline in `Rebuild::new`; `RebuildCallee::Level` under `with_callouts` |
| 6 | `0x1c2d40` | the world, its broadphase, listeners and agent table | `engine::havok_world_build::Build` (below), inline in `Rebuild::new`; `RebuildCallee::Build` under `with_callouts` |
| 7 | `[0x510c58]` clear: mode `[0x479890]` = 2 | | `Rebuild` |
| 8 | `[0x47989c]` is 0: `0x146b80` | the borrowed pool | `Rebuild`, over `havok_pressure::rebuild_pool` |
| 9 | `0x1c39c0(level body, 0)` | the level body enters the world (`0x30f2d0`), `[0x47f050]` up one | `Rebuild`; `RebuildCallee::Shrink` (`0x1c51c0`, when the count is at least `0x352`), `Enter`, `Notify`, `Overflow` |
| 10 | `0x30be40(level body, listener)` | the listener appended to the body's array `+0x60` (growth `0x2d91d0`) | `Rebuild`, over `engine::havok_array::ArrayOp::grow` (`RebuildStep::Array`) |
| 11 | `0x1c2a10` | every object's body handle `+0xb4` set to -1, then each object rebuilt (`0x146bf0`, `0x1c35f0`, `0x278f00`, `0x146bf0`); `0x1c50c0`; `[0x47f054]` = the tick | `Rebuild`: `RebuildCallee::Next`, `Object`, `Overflow`; `0x1c50c0` is `engine::havok_rebuild::Rebuild` (`RebuildStep::Pass`, or `RebuildCallee::Deactivate`); `0x146bf0` is `Check`, its eviction, teardown and rebuild `RebuildCallee` calls |
| 12 | `[0x5021c0]` = `[0x51e9b8]`; `[0x5021c4]`, `[0x5021c8]` = -1 | | `Rebuild` |

`havok_world_rebuild_matches_lifted` runs the lifted `0x1c2690` against
`Rebuild::with_callouts`; the level body, the world builder and the
deactivation pass are stubbed whole on both sides, as each has its own
differential, and the listener array has room, so its regrowth is not run.

Inside the pressure loop the pressure byte is 1 for both calls, so step 11's
checks return at once. From `BSP_SWITCH` the byte is clear after step 14 of
the teardown, so a rebuild can itself enter the loop.

### The world builder `0x1c2d40`

`engine::havok_world_build::Build`, a stage machine with the locals' addresses
retail's prologues give (`frame_base`, `listener_base`), so the config and
shape-info pointers it hands the constructors equal retail's (**E**,
`h2 disasm 0x1c2d40 400`).

| # | Retail | Writes |
|---:|---|---|
| 1 | the allocator `[0x480118]`, `vt[+0x10](0x9c, 0x22)`; `0x2dfbf0`; five vtable words | the agent table object |
| 2 | `0x3111d0` over the config at locals `+0x30`; then the scene `[0x4e0348]` box (`+0x1ec..+0x200`) less and plus the padding `[0x45dc90]` at `+0x50`, `+0x60`; the image's tolerance, one, limit and speed words; `+0x98`, `+0x9c` times `[0x45e1e4]`; `+0x7c` = 8; `+0xa4` | the config |
| 3 | `vt[+0x10](0x260, 0x2a)`; `0x3101c0(config, 0x4f4c)`; world `[0x51e9a4]` | the world |
| 4 | the arrays `[w + 0xc4] + 0x40` (0x400 of 16) and `+0x4c`, `+0x58`, `+0x64` (0x800 of 4) grown by `0x2d9160` when smaller | broadphase |
| 5 | `0x30c170`; key `0x2001` found: `0x3123a0`; `0x312530(0x2001, -1)` | the carrier's properties |
| 6 | `vt[+0x10](0x14, 0x10)`; `0x2784c0` (below); `[0x51e9ac]` | the listener |
| 7 | `[0x47f06e]`: `0x30c1a0(record + 0x1c)`, `0x30cb70(1)`; else `0x30c500` | step listener |
| 8 | `0x2df950(-1, -1)`; 47 `0x2df990` pairs (`REGISTRATIONS`); `0x310900(table, 0)`; the table's count `+6` down one, at zero `0x279740` picks set to 1 or `vt[0](../1)` | agent table |
| 9 | `0x1c3a40` (`Groups`, `GROUP_OPS`): the head, 22 group functions, four flag calls; `[0x47f06f]`: `0x2daf00`, `0x2dadb0` | agent groups |
| 10 | `[0x47f07d]`: `0x3202bb(4)`, vtable `0x45a7a4` into `[0x51e9a8]`, `0x30cab0` | notifier |

`0x2784c0` (`Listener`) sets the object's counts and vtables, registers it
(`0x30cb30`), builds the shape info (`0x312310`) and six box shapes (`0x90`
bytes each: `0x30b480`, `0x315910`, `0x30e4b0`, the reference dropped), then
frees the info's storage through `vt[+0x14]`. Its boxes' floats are
`BOXES`: halves from `[0x45e12c]` and `[0x45e128]`, one world float
(`+0x210..+0x228`) each.

The differential is `havok_world_build_matches_lifted`
(`engine/tests/sim_havok_differential.rs`).

In a boot, `0x1c3a40` is an async entry,
`engine::sim_physics::havok_registration` (`HAVOK_AGENT_REGISTRATION`,
installed by `sim_bridge::sim_physics`). It takes the agent table in `esi`
and runs the registrars and the dispatcher's register, table fill, alternate
and mask functions in Rust, with the array growth `0x2d91d0` its one guest
call. The agent functions it stores are called from guest code, so
`stored_addresses` declares each one to stay lifted. Its differential is
`the_registrations_match_retail_byte_for_byte`
(`engine/src/sim_physics/havok_registration/tests.rs`).

### One eviction `0x1c4040`

Thiscall, `ecx` the round, `al` the last tier, stack `(step, recent, -1)`,
`ret 0xc`, `al` whether an object went (**E**).

| # | Retail | Touches |
|---:|---|---|
| 1 | `al` clear: the fixed island `[w + 0x2c]`'s entities; then every island of the active array `w + 8` (`al` set) or the inactive array `w + 0x14` | the entity's word `+0x8c`; the largest wins |
| 2 | `0x1c3f30(round, step, recent)` per better candidate: the object handle, or -1 for an entity that may not go (`0xa7670`) | components, objects |
| 3 | none found: return the flag byte (0) | |
| 4 | the game globals' byte `+0xc` is 4 and the object's word `+0xd4` is not -1: flag `0x20` of `+0xc0` set, `0x1c3770(object, 0)`, return 1 | the object keeps its datum and loses its body |
| 5 | else the globals tag's effect (`[[0x4e034c] + 0xb4] + 4`) at the object when it is not -1: `0x1765e0` | effects |
| 6 | a body handle other than -1: `0x1d1260(component)`; bit 6 of `+0xc0` cleared; if it was set, `0x146bf0` | the world |
| 7 | `0x1c37f0(object)`; if bit 6 was set, `0x278f00`, `0x146bf0` | the physics mark and counter `[[0x51e9a0]]` |
| 8 | `0xb8540(object)`; return 1 | the object is deleted |

### The report `0x1c4590`

It counts bodies with the iterator `0x2797a0` (the walk depth `[0x51ecb0]`
goes up one and back), reads the pools' statistics (`0x22cbd0`, `0x22cc30`,
`0x22cb00`, `0x22c390`, the component sizes `0x1d3880`, each writing only the
caller's stack buffer) and formats lines into a stack buffer through
`0x1c4560` (`0x321980`), which nothing reads (**E**). The one virtual it
calls, `vt[+0x1c]` of `[0x480118]`, is `0x72c70`, `ret 4`. The Rust loop
makes no call for it: `Check` goes from the level test to the level read.
`pressure_report_writes_nothing` runs the lifted report over seeded worlds
with the iterator and the formatter stubbed and finds no byte changed
outside the stack.

## Stores

What each store needs so its row is a Rust call. "Reset" is retail's
`0x16b7a0` (`DatumArray::delete_all`): every slot free, the scan start and
count cleared, the salt seeded again from the array's name.

| Store | Holds | Has | Needs |
|---|---|---|---|
| `sim_world::Pool<T>` | every typed pool | `alloc`, `free`, `from_parts`, `reset(name)` (`delete_all`'s result: no slots, scan start and count zero, salt seeded from `name`, every old slot dirty), `set_valid(bool)` and `is_valid` (byte `+0x29`, not saved or hashed) | tested against `DatumArray::delete_all` on the same slots (`pool_reset_matches_delete_all`) |
| `sim_world::World` | all stores, the RNG | `save`, `restore`, `get::<S>()`, `map_epoch()`, `trait Lifecycle { new_map, dispose_map, activate_bsp, deactivate_bsp }` with empty defaults | one `Lifecycle` impl per store, as each lane ports its rows. The epoch is a process counter (`sim_world::map_epoch`, `bump_map_epoch`), not a saved field: the caches it guards are process-wide. `run` in `engine::lifecycle` bumps it when a dispose-map or deactivate-BSP walk ends |
| derived caches | `engine::sim_anim`, `sim_collision`, `engine::sim_lightmap`, `sim_ai::guest::TAGS` | `lifecycle::drop_derived(epoch)`, once per epoch; the AI's tag views key on the epoch, not on the scenario, BSP, globals and tag-index words, and `ai_update::row` does not call `forget_tags` | `engine::light_frusta`, `engine::shadow_arm` and `sim_bridge::tag_store` still reset from their own hooks (`new_map()`, `reset()`); a lane moves them into `drop_derived` |
| `sim_havok::heap::Heap` (kind 3) | the heap's bytes and seven globals (`0x479888..0x4798a4`) | `import`, `scatter`, `mem`'s four allocator entries, `mem::init` (`0x146a20`, with `class_construct` `0x22c3e0`), `mem::quit` (`0x146ac0`) and `quit_borrowed` (`0x146de0`) over `Journal` | the overflow pool's teardown (`0x12d520`, its own `vt[+0x20]`), when a game has built one |
| `sim_havok::activity::Activity` (kind 13) | the activity pool and rank list | `step`, `rank`, `encode` | `reset()` and the valid byte, for teardown step 10 and rebuild step 4 |
| components `[0x51e9b8]` | `0xa0`-byte records, not in the arena (`0x1cec30`) | read in place by the bracket | `Pool<Component>` (HV11); until then `havok_teardown` walks it in guest memory |
| `sim_objects::ObjectTable` (kind 2) | headers and bodies | import, scatter, the heap `sim_objects::heap` | `dispose_map` (`0xb6ab0`), `new_map` (`0xb69d0`), `deactivate_bsp` (`0xb6c50`), `activate_bsp` (`0xb6bb0`) |
| `sim_ai::store::Ai` (kind 8) | the AI's arrays and blocks | import, scatter, `actors::teardown` (`0x1e3240`) | the four slots of row 58 and row 55's pair |
| `sim_effects::EffectTable` (kind 7), particle stepper | effects, particles, emitters, systems | `systems::clear`, `particle::stepper::clear` | row 40's three slots; rows 37 and 39 (decals, contrails) have no store and get one each |
| `sim_players::PlayersState` (kind 5), `ScreenState` (kind 15) | players, globals, first person, screen records | by value in the `World` | rows 19, 49 and 60 |
| `sim_script::ScriptTable` (kind 9) | threads, globals, strings | `engine::hs_runtime::dispose` (`0x209290`) | row 54's pair as `Lifecycle`, over `engine::hs_syntax` |
| `sim_sound::Sounds` (kind 6), `History` (kind 14) | instances, loops, history | `sim_bridge::sim_sound::entries::map_state` (`0x1257b0`, `0x125920`) | rows 44 to 46 called from the driver, not from hooks |
| `sim_game::GameState` (kind 12) | clock, timers, timed block, save policy, engine globals | typed records | rows 17, 18, 22, 53 and 66 |
| render front end | rows 31, 32, 41, 63, 64 | `render_bridge::front_end` (`RENDER_MAP_DISPOSE`, `RENDER_BSP_DISPOSE`, `OBJECT_CACHE_BSP_DISPOSE`) | the driver calls them; no sim store |

Headroom ([sim-rewrite.md](../sim-rewrite.md) §1): the table is a slice whose
length comes from `TABLE.len()`, a pool's `reset` takes its capacity from the
pool, and the BSP index is a handle read from the map. No row count, pool
size or mask is written as a number in a driver.

## Interfaces

`engine::lifecycle` walks columns 2 through 5 in retail order.

```rust
pub enum Slot {
    None,
    Guest(u32),
    Rust(for<'a> fn(&'a mut Access<'_>) -> RowFuture<'a>),
    Native { entry: u32, run: fn(Cx) -> NativeFuture },
}
pub struct Row { pub name: &'static str, pub new_map: Slot, pub dispose_map: Slot, pub activate_bsp: Slot, pub deactivate_bsp: Slot }
pub const TABLE: &[Row];
```

| Entry | Replaces | Calls |
|---|---|---|
| `lifecycle::new_map` | `0x137ca0` | `TABLE` forward, `Slot::Guest` as a callout with the store seams of `engine::sim_tick` |
| `lifecycle::dispose_map` | `0x137d00` | `TABLE` backward, then `drop_derived` |
| `lifecycle::activate_bsp` | `0x137d40` | `TABLE` forward |
| `lifecycle::deactivate_bsp` | `0x137da0` | `TABLE` backward, then `drop_derived` |
| `havok_teardown::Teardown`, `Rebuild` | `0x1c27a0`, `0x1c2690` | stage machines in the shape of `havok_bracket::Bracket`: `advance(m, eax) -> Step` |
| `havok_evict::Evict` | `0x1c4040` | the same shape |

`STRUCTURE_BSP_DEACTIVATE` and `STRUCTURE_BSP_ACTIVATE`
(`guest_layout::points`) keep their signatures, so the agent's
`sim::calls::Call::ReactivateStructure` runs the Rust drivers unchanged.

## What still lives only in guest memory

| Blocker | Why it blocks | The cut |
|---|---|---|
| The Havok heap is guest-held until HV12 ([havok-world-design.md](../havok-world-design.md), "Data ownership") | teardown and rebuild write a megabyte the `World` only copies | the stage machines take `&mut dyn Words`; over guest memory first, over `Space` at HV12, with no change to them |
| Virtual destructors: `vt[0](../1)` on the world, the broadphase, the level shape and body, the step record and the listener | each is a Havok class destructor in the library band `0x2d7000..0x320560` | callouts by vtable address, as the shell's `Destroy`; they leave with HV11's entity and world API lane |
| The world builder `0x1c2d40` (over 400 instructions, 47 registrations through `0x2df990`) | one frame over the world constructor `0x3111d0`, `0x3101c0` and the agent table | `engine::havok_world_build` is the frame; constructors stay callouts until HV11 |
| Object body builders `0x1c35f0` and `0x1ce000..0x1d8000` | rebuild step 11 runs one per object | callout from the Rust loop; HV11 owns the band |
| The component pool is not a `Pool` | steps 9 and 4 walk and reset it | guest walk through `DatumArray` until `Pool<Component>` |
| `0xb8540` object delete is a guest call from every Rust caller | the eviction ends in it | `Evict` calls it as the damage and projectile ports do; it goes when the object kinds port it |
| The base system `0x2d8780`, `0x2d7f00` and the general allocator `0x12d520`, `0x3202bb`, `0x321379` | process-wide, outside the heap | callouts; no store |
| Rows with no sim state: UI (50), rasteriser (31), sound driver `0x191270` | device and UI state | `Slot::Guest` for good, or the native renderer's own entry |

## Rules and limits

- A `Slot::Guest` is declared with its reads and writes, so the driver
  scatters the stores it names before the call and imports them after, as a
  `World` row's callout does ([sim-world.md](../sim-world/sim-world.md), "World rows and
  callouts").
- A slot with no port is `Slot::Guest`, never `Slot::None`. `Slot::None` is
  only for a null or `0x175f40` word.
- An unhandled case inside a ported slot is `logging::gap!` by name with a
  carry-on value; a fault or a broken invariant panics.
- The pressure loop calls `Teardown` and `Rebuild` directly, not through
  `lifecycle`, as retail does.
- Row order is the table's. A store that needs another's state reads it
  from the `World`, never from a callback run early.

## Comparison strategy

| Level | Compares | How | Covers |
|---|---|---|---|
| Frame | callout log, `eax`, popped bytes, watched memory | `lifted::Original` on the IR interpreter beside the model, callees stubbed and logged, as `havok_bracket_matches_lifted` (`engine/tests/sim_havok_differential.rs`) and `sim_bridge::lifted_diff::Case` | every stage machine and driver |
| Slot | the store's bytes after the slot | the lifted slot over an imported fixture; the Rust slot over the store; `scatter` of the store equals the lifted side's memory at the store's addresses | each `Lifecycle` impl |
| Round trip | `havok.digest` and the heap's bytes after teardown then rebuild | the lifted pair and the Rust pair over one fixture world built by the lifted constructors ([sim-rewrite-havok.md](../sim-havok/sim-rewrite-havok.md) §9.1); the allocator is exact, so addresses match | T2 to T9 together |
| World hash | `World::hash` per section after a driver | lifted driver (all `Slot::Guest`) against the mixed table, on a saved `World` | a slot's order and seams |
| Live | `havok.digest`, `status`, object count before and after | the agent API: `ReactivateStructure` runs deactivate then activate on the fast tier; `havok.rebuild` (new, a queued guest call like it) runs teardown then rebuild at a tick's start | the whole path in a running game |
| Lockstep | two `H2_LOCKSTEP` traces across a BSP switch and a map change | `h2 lockstep` between the build before a lane and after | films stay exact |

`havok.rebuild` is an agent API expansion: every physics lane after this one
needs a way to force a rebuild, and the pressure thresholds cannot be
reached on demand.

## Lanes

Each lane is one group of files, written from `h2 disasm` and the lifted
body, with its differential written beside it. T lanes are the pressure
loop; L lanes are the table. Order within a letter is the order to run
them; T and L run in parallel.

| Lane | Guest entries | Files | Done when |
|---|---|---|---|
| **T3** rebuild frame | `0x1c2690`, inline `0x1c39c0`, `0x30be40`, `0x1c2a10` | `engine/src/havok_teardown.rs` (`Rebuild`), the test file | `havok_world_rebuild_matches_lifted`; callouts: `0x146a20`, `0x2d8780`, `0x3202bb`, `0x277840`, `0x1c2910`, `0x1c2d40`, `0x1c51c0`, `0x30f2d0`, `0x30bc90`, `0x278f00`, `0xbaeb0`, `0x1c35f0`; `Check` and `havok_rebuild::Rebuild` inline |
| **T4** wire in | the slots of row 59 | `engine/src/havok_pressure.rs` (`Out::Teardown`, `Out::Rebuild` become stages), `havok_bracket.rs`, `havok_shell.rs`, `sim-bridge/src/sim_physics.rs` (entries at `0x1c27a0`, `0x1c2690`), `seam-ledger.toml`, [havok-step.md](../sim-havok/havok-step.md) | the pressure differential runs with two stubs fewer; the entries have no lifted caller |
| **T5** eviction | `0x1c4040`, `0x1c3f30` | `engine/src/havok_evict.rs` (new), the test file, `havok_pressure.rs` (`Out::Evict` becomes a stage) | `havok_evict_matches_lifted`; callouts: `0xa7670`, `0x1c3770`, `0x1765e0`, `0x1d1260`, `0x1c37f0`, `0x278f00`, `0xb8540` |
| **T6** memory system | `0x146a20`, `0x22c3e0`, `0x146ac0`, `0x146de0` | `sim-havok/src/mem.rs`, `heap.rs` (the seventh global), `sim-havok` tests | `mem_init_and_quit_match_lifted` (in `engine/tests/sim_havok_differential.rs`, where the lifted image runs); T2 and T3 lose two callouts, except a quit that finds an overflow pool |
| **T7** world builder | `0x1c2d40`, `0x1c3a40`, `0x2784c0` | `engine/src/havok_world_build.rs` (new) | frame differential; the constructors `0x3111d0`, `0x3101c0`, `0x30c170`, `0x3123a0`, `0x312530`, `0x310900` and the registration `0x2df990` are callouts |
| **T8** level body | `0x1c2910`, `0x1c3b70`, `0x1c3b20`, `0x1edc10`, `0x1e95d0`, `0x1e9650` | `engine/src/havok_level_body.rs`, the test file | `havok_level_body_matches_lifted`; callouts: `0x1eed40`, `0x2df760`, `0x311340`, `0x311ba0`, `0x1cf2b0`, `0xd5910`, `0x3203e0`, `0x279740`, the allocator's virtuals and the profiler's hooks |
| **T9** live check | | `crates/extensions/agent/src/sim/calls.rs` (`Call::RebuildPhysics`), `docs/extensions/agent/agent-api.md` | `havok.rebuild` answers `{digest_before, digest_after}`; the coordinator compares a build before T2 with one after T8 |
| **L1** drivers | `0x137ca0`, `0x137d00`, `0x137d40`, `0x137da0` | `engine/src/lifecycle.rs`, `engine/tests/lifecycle_differential.rs`, `sim-bridge` install | `lifecycle_drivers_match_lifted` checks callout order and globals for all four |
| **L2** stores' base | | `sim-world/src/pool.rs` (`reset`, `set_valid`), `sim-world/src/lib.rs` (`Lifecycle`, `map_epoch`), `engine/src/lifecycle.rs` (`drop_derived`), `engine/src/ai_update/row.rs` | `pool_reset_matches_delete_all`; `forget_tags` has one caller |
| **L3** objects | `0xb69d0`, `0xb6ab0`, `0xb6bb0`, `0xb6c50` | `sim-objects/src/table/lifecycle.rs`, `sim-bridge/src/lifecycle_objects_tests.rs` | slot differential for the four and their nested calls, retail graph audit in `boot/src/registration/prune_check.rs` |
| **L4** AI, map | `0x1c79e0`, `0x1c7b20`, `0x1fb330`, `0x1fb350` | `sim-ai/src/lifecycle.rs` (new), `sim-ai/tests/differential` | `sim_ai::case!` rows; callouts `0x28d9d0`, `0x292e00` |
| **L5** AI, BSP | `0x1c7bb0`, `0x1c7f60` | `sim-ai/src/lifecycle.rs` | `sim_ai::case!` rows; callouts `0x204390`, `0x1e1500`, `0x203ed0`, `0x1e22d0`, `0x203cc0`, `0x1e13f0`, `0x203fb0`, `0x203d70`, `0x295e60`, `0x210280`, `0x292f10`, `0x292f60` |
| **L6** effects | `0x175c10`, `0x175c70`, `0x175d70` | `sim-effects/src/lifecycle.rs` (new) | slot differential; `0x175d70`'s callees `0x1774f0`, `0x175180`, `0x1789f0` are Rust already where `sim_effects` has them |
| **L7** decals, contrails | `0x17d2e0`, `0x17d330`, `0x17d350`, `0x17d440`, `0x17b870`, `0x17b8a0`, `0x17b940` | `sim-effects/src/decals.rs`, `contrails.rs` (new stores) | slot differential; callouts `0x14a280`, `0x17ce00`, `0x23aa70`, `0x17d5f0` |
| **L8** players | `0x14b580`, `0x14b600`, `0x14b6a0`, `0x1538b0` | `sim-players/src/lifecycle.rs` (new) | slot differential; `0x14b6a0` (274 instructions) may be its own lane |
| **L9** game and scripts | `0x1465b0`, `0x146610`, `0x1df4b0`, `0x13bf60`, `0x13bfc0`, `0x225fc0`, `0x20a750`, `0x20a7d0`, `0x20af90` | `sim-game/src/lifecycle.rs` (new), `engine/src/hs_syntax.rs`, `hs_runtime.rs` | slot differential; `0x2090a0` stays the `HS_NEW_MAP` entry |
| **L10** sound, render | rows 31, 32, 41, 44 to 46, 63, 64 | `engine/src/lifecycle.rs` only: `Slot::Rust` over `sim_bridge::sim_sound::entries::map_state` and `render_bridge::front_end` | `TABLE` names no guest address for those rows; their hooks are deleted |
| **L11** game teardown | `0x18eb80`, `0x11c1b0` | `engine/src/lifecycle.rs` (`teardown_game`, `switch_bsp`) | frame differential; `0x693a0`, `0x18edb0`, `0x11be50`, `0x122bc0`, `0x122b40`, `0x16e2c0` are callouts |

Rows not in a lane (2, 9, 13, 20, 21, 23 to 25, 28 to 30, 34 to 36, 42, 43,
47, 48, 51, 57) stay `Slot::Guest` after L11. Each is under 70 instructions
and joins the lane of the store that ports its tick code.

## Evidence

- **E** The table is 68 rows of `0x24` bytes at `0x440dd8`; the loop bounds
  are `0x990` (forward) and `0x441750`, `0x441758` (backward):
  `h2 disasm 0x137c20 150`.
- **E** Physics is row 59: its words at `0x441624` are `0x1c25a0`,
  `0x1c2600`, `0x1c2670`, the no-op, `0x1c2690`, `0x1c27a0`.
- **E** Every step of the teardown, rebuild and eviction tables:
  `h2 disasm` at the entry named in the row.
- **Code** The pressure loop's stages and its three callouts:
  `engine::havok_pressure::Check::advance`.
- **Code** The slots that are Rust: `sim_bridge::sim_sound::entries::map_state`,
  `render_bridge::front_end`, `engine::hs_runtime::dispose`.
- **S** System names marked **S** in the table: the row's initialiser
  (column 0) names its allocation.

## Not verified

- Columns 6 to 8 have three callbacks (`0xd4e60` in row 57, `0x17d5e0` in
  row 37, `0xb6df0` in row 27); their drivers are not found.
- The callbacks' bodies past their first `ret` were not read for the rows in
  L4 to L9; a lane reads its own entries in full before writing.
- That a rebuild from `BSP_SWITCH` enters the pressure loop in any retail
  level.
- That teardown then rebuild gives equal heap bytes on both sides when the
  overflow pool exists.

## Related

- [havok-step.md](../sim-havok/havok-step.md): the step, the allocator, "Save, revert and rebuild".
- [havok-world-design.md](../havok-world-design.md): slices HV10 and HV11, which these lanes cut into.
- [sim-rewrite-havok.md](../sim-havok/sim-rewrite-havok.md): the pressure check, the fixtures and the digest.
- [sim-world.md](../sim-world/sim-world.md): the stores, the pools and the callout seams.
- [ai-port-plan.md](../sim-ai/ai-port-plan.md): the AI's lifecycle roots.
- [../editor/realtime-edits.md](../../apps/studio/realtime-edits.md): the deactivate and activate pair from the agent API.
