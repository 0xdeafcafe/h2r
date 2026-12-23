# Halo 2 retail Xbox engine map

Status: Reference. Static analysis of the retail XBE, **not an observed frame trace**.
Code: `crates/tools/xtask/src/probe/engine_map.rs` (the graph numbers, `cargo xtask probe engine-map`), `crates/tools/xtask/src/probe/owner_map.rs` (who owns an address). Tests: `owner_map.rs` (`cargo xtask test -p xtask`).
Switch: none.

Measured at: graph database built 2026-11-30 07:19 (master `60d64ce0b1`), owner map at `47a6f42a8a`; method and figures in [the note](../notes/2026-11-30-engine-map-graph.md).

The whole executable by subsystem: what each group does, what talks to
what and how (calls, shared globals, tick order, data handed over), with
guest addresses and a confidence label on each claim. Read it before
touching a guest function; data layouts are in [formats.md](formats.md).

Names are assigned descriptions, not recovered Bungie symbols. No
executable bytes, disassembly listings, assets or string tables are
included.

## The groups

| Group | Page | Functions | KB | Lifted / Rust / dropped | Pairs out / in | What it does |
|---|---|---:|---:|---|---:|---|
| AI | [ai.md](ai.md) | 1,435 | 454 | 1,392 / 21 / 22 | 1,008 / 285 | actors, squads, behaviours, perception, targeting, paths, command scripts, dialogue |
| HaloScript | [haloscript.md](haloscript.md) | 709 | 66 | 492 / 208 / 9 | 544 / 36 | script scheduler, interpreter and the builtin table |
| Physics/Havok | [physics.md](physics.md) | 1,856 | 405 | 1,813 / 16 / 27 | 597 / 840 | the Havok library and Halo's glue: world, bodies, characters, shapes |
| Animation | [animation.md](animation.md) | 233 | 111 | 66 / 98 / 69 | 58 / 312 | graphs, channels, sampling and codecs, events |
| Objects/units/weapons/vehicles | [objects.md](objects.md) | 1,261 | 428 | 1,027 / 166 / 68 | 1,275 / 1,611 | object store, type dispatch, units, bipeds, vehicles, weapons, damage, lights |
| Collision | [collision.md](collision.md) | 94 | 30 | 24 / 66 / 4 | 95 / 267 | BSP queries, locations, clusters, BSP switch |
| Effects | [effects.md](effects.md) | 295 | 94 | 250 / 28 / 17 | 390 / 248 | effects, particles, decals, contrails, function evaluator |
| Players/input/camera/FP | [players.md](players.md) | 538 | 148 | 491 / 17 / 30 | 749 / 615 | players, control, input, cameras, observer, first person |
| Game engine | [game-engine.md](game-engine.md) | 294 | 81 | 261 / 6 / 27 | 343 / 835 | multiplayer engine, scoring, results, skulls |
| Network | [network.md](network.md) | 1,726 | 346 | 1,715 / 3 / 8 | 1,324 / 960 | sessions, transport, matchmaking, replication, the update record |
| UI/HUD | [ui.md](ui.md) | 2,533 | 360 | 2,463 / 21 / 49 | 2,253 / 369 | screens, widgets, menus, HUD drawing, game-event text |
| Render front-end | [render.md](render.md) | 769 | 300 | 452 / 108 / 209 | 1,221 / 784 | rasterizer, views, scene passes, geometry submission, present |
| Sound | [sound.md](sound.md) | 370 | 94 | 223 / 27 / 120 | 326 / 176 | sound manager, game sounds, loops, cache, streaming |
| Cache/tags/IO/pools/shell | [shell.md](shell.md) | 447 | 70 | 393 / 43 / 11 | 585 / 1,187 | cache and tags, async IO, arena, datums, pools, game time, main loop, transitions |
| Maths/CRT/XDK | [xdk.md](xdk.md) | 6,087 | 977 | 4,420 / 3 / 1,664 | 814 / 3,057 | maths, CRT, XAPI, thunks; D3D8, DirectSound, WMA, XNet, XOnline, XPP, Bink |
| **All** | | 18,647 | 3,963 | 15,482 / 831 / 2,334 | 11,582 | |

"Pairs" are distinct direct caller to callee pairs (`call`, `tail`,
`branch`) that cross a group's edge (**Graph**). Lifted, Rust and dropped
are the graph's `side` column: compiled from retail code, replaced by a
Rust entry, or out of the lift ([graph.md](../../apps/cli/graph.md#sides)).

### Who calls whom

Edges of 100 pairs or more between game groups, with Collision's and
Effects' largest (**Graph**). The XDK edges follow as a table.

```mermaid
flowchart LR
  UI[UI/HUD] -- 608 --> NET[Network]
  UI -- 416 --> SHL[Cache/tags/IO/pools/shell]
  UI -- 251 --> RND[Render front-end]
  UI -- 189 --> PLY[Players/input/camera/FP]
  UI -- 178 --> GE[Game engine]
  UI -- 130 --> OBJ[Objects/units/weapons/vehicles]
  NET -- 294 --> GE
  NET -- 126 --> OBJ
  NET -- 119 --> RND
  NET -- 115 --> PLY
  AI[AI] -- 510 --> OBJ
  AI -- 105 --> SHL
  HS[HaloScript] -- 156 --> OBJ
  HS -- 117 --> AI
  PLY -- 209 --> OBJ
  OBJ -- 224 --> PHY[Physics/Havok]
  PHY -- 127 --> OBJ
  OBJ -- 182 --> ANM[Animation]
  OBJ -- 80 --> COL[Collision]
  RND -- 104 --> SHL
  FX[Effects] -- 77 --> SHL
```

| Into Maths/CRT/XDK from | Pairs | Mostly (**Guess**, from the top callees) |
|---|---:|---|
| Render front-end | 862 | D3D state, push buffer, shaders |
| Network | 543 | XNet, XOnline, CRT |
| UI/HUD | 288 | CRT strings, Bink |
| Objects/units/weapons/vehicles | 264 | maths |
| Cache/tags/IO/pools/shell | 228 | XAPI files, threads, events |
| AI, Players, Physics, Sound | 189, 187, 161, 146 | maths; XInput; CRT; DirectSound |
| Out of XDK into Physics/Havok | 419 | thunks into Havok virtual methods |

| Shape | Evidence |
|---|---|
| Objects is the simulation's hub | 1,611 pairs in, from all 14 other groups |
| UI/HUD is the largest caller | 2,253 pairs out, straight into the network, the shell and the renderer |
| HaloScript and AI call out far more than they are called | 544 out / 36 in; 1,008 out / 285 in |

The full matrix is in [Size, coupling, and rewrite priority](#size-coupling-and-rewrite-priority).

### Groups and how a function gets one

A function's group is its owner-map window (`crates/tools/xtask/src/probe/owner_map.rs`,
confidence H, M or L per window), folded into the fifteen groups of
[lifted-to-rust-map.md](../../engine/sim-bridge/lifted-to-rust-map.md#the-target-tree),
with three rules: the library sections (`D3D`, `DSOUND`, `WMADEC`, `XNET`,
`XONLINE`, `XPP`, `BINK*`) are Maths/CRT/XDK; `0xa4000` to `0xb5270` is
Network; a function below `0x2d0000` at an address that is not a multiple
of 16 is UI/HUD unless its window is first person. The group names are
kept verbatim because the overlay of our changes keys on them.

| Owner-map confidence | Functions | Groups that lean on it |
|---|---:|---|
| H | 10,074 | Animation (all), Render, Objects, Shell, XDK |
| M | 5,350 | AI (all), Network (82%) |
| L | 3,223 | UI/HUD (58%), HaloScript builtins (91%) |

Windows are address ranges, so a helper in the wrong window counts in the
wrong group. Known cases are named on the group pages: CRT-like helpers
below `0x320560` count in Physics/Havok, network entity code at `0xb5270`
counts in Render, mode code counts in Effects, UI and Players, and the
startup bodies `0x12000` to `0x12200` count in Render.

## Evidence labels

**Confirmed** means the described operation is directly supported by inspected
instructions/data or a distinctive SDK match plus its call context. **Likely**
means strong structural/call-graph evidence but incomplete semantics.
**Guess** means a search lead or an estimated ownership boundary. **Graph**
means a count from the call and data graph under the grouping rule above:
exact for what the graph records, as uncertain as the owner-map window for
which group it lands in. Confidence applies to the narrow description in
each row, not every implication of its assigned name. All addresses are
guest virtual addresses, never host pointers.

The graph records direct calls, table and vtable edges, and absolute or
one-hop-pointer global accesses ([graph.md](../../apps/cli/graph.md#what-is-recorded)).
It does not follow a pointer a function got from a call, so writes into an
object body or a pool element are not counted; the shared-data numbers are
about the globals that hold those pointers.

## Identity, evidence, and limitations

- XBE SHA-256: `03215919bb7163259257d361f4c7bf802a7ab12aa85e2689436369b5c427935d`.
  Title ID `4D530064`, retail certificate version 3, entry `0x002d0aee`.
  The linked XDK library records report build 5849, including `D3D8LTCG`.
- `h2 analyze`: 18,735 discovered functions across executable sections;
  `.text` has 16,072 starts, 3,453,203 decoded code bytes out of 3,570,764 bytes.
  Its 99.90% *known* coverage includes data and padding. This is not proof of
  function boundaries or complete dynamic reachability. The graph database
  holds 18,647 of them.
- The existing Ghidra 12.1.4 project/export has 13,654 functions. It misses
  several table-referenced initialisation functions and truncates some switch
  bodies. For example, Ghidra shows only the dispatch prefix of `0x0018eaa0`;
  direct disassembly reveals its cache-load branch at `0x0018eade`.
- `h2 symbols --list --no-xcheck`: 315 matches at 311 distinct addresses.
  The signature database is pinned to
  [`20eced544726f5558c5a408458f38a086cc4e543`][xbsym]. A match is supporting
  evidence, not a recovered prototype. Shared/weak matches are not used to
  establish engine identities here.

Ghidra's inferred C signatures are particularly unreliable with LTCG:
EAX/EBX/EDI often carry arguments omitted from the displayed parameter list.

## Startup and the main loop

```text
0x002d0aee  mainCRTStartup                                   Maths/CRT/XDK
  -> 0x002d21c6 CreateThread -> kernel PsCreateSystemThreadEx
     -> 0x002d212e thread system routine
        -> 0x002d0a7a application-thread startup
           -> 0x002d1b4e XapiInitProcess, _rtinit, _cinit
           -> 0x00012190 game_main
              -> 0x00012420 boot display create/swap/release   Render
              -> 0x0012b400 physical arena setup              Shell
              -> 0x00012000 platform/game bootstrap
                   async IO, preferences, fonts, cache,       Shell
                   animation cache, game-state arena
                   rasterizer                                 Render
                   input                                      Players
                   sound                                      Sound
              -> 0x0012b690 main_loop_run                     Shell
                 -> 0x0012b070 vertical-blank install
                 -> 0x00137c20 initialise the 68-slot system table
                 -> repeat 0x0012b450 main_loop_iteration
                 -> 0x0018eb80 (after the loop)
```

| Address / assigned name | Confidence | Evidence and consequence |
|---|---|---|
| `0x002d0aee` `mainCRTStartup` | Confirmed | XAPI signature; computes TLS sizing and starts the application thread. It does not directly call game main. |
| `0x002d0a7a` `application_thread_start` | Confirmed | Start address passed by entry; calls process/CRT helpers and calls `0x00012190` at `0x002d0ad6`. Ghidra has no function at this entry; inspect with `h2 disasm`. |
| `0x00012190` `game_main` | Confirmed | Calls the boot-display path, arena setup, bootstrap, and loop runner in that order; shutdown follows if the runner returns. |
| `0x00012420` `boot_display_once` | Confirmed | Calls `0x00012490`, then matched D3D Swap, then releases the temporary device. Thus the first Swap is not evidence of a menu frame. |
| `0x0012b400` `physical_arena_initialize` | Confirmed | Calls XPhysicalAlloc for `0x30e4000` bytes with preferred address `0x61000`; establishes opposing arena cursors. Preserve physical/virtual alias semantics. Our `tag-arena` feature grows both by 8 MiB ([map-format.md](../../formats/map/map-format.md#the-tag-arena)). |
| `0x00012000` `platform_bootstrap` | Confirmed | Allocates a small arena, configures FP, then calls async I/O init, preferences, fonts, cache services, animation cache, game-state arena, rasterizer, input, and sound setup. Semantic names of some children remain likely. |
| `0x00137c20` `engine_systems_initialize` | Confirmed | Allocates/clears game globals, stores the pointer at `0x004e6948`, then calls 68 initialisation slots at `0x00440dd8 + n*0x24`. |
| `0x0012b690` `main_loop_run` | Confirmed | Initializes timing and systems, repeatedly calls `0x0012b450` until exit byte `0x00547f2b` changes, then walks disposal callbacks backwards. |
| `0x0012b450` `main_loop_iteration` | Confirmed | Reached from that back edge. |

The ordered bootstrap children in `0x00012000` are useful stopping points:
`0x00120a90` async I/O, `0x00121350` preferences, `0x00121fc0` fonts,
`0x002136c0` cache services, `0x00123180` animation cache,
`0x00123b30` game-state arena, `0x00012560` rasterizer,
`0x001248b0` input, `0x001253d0` sound. Fonts are identified by file-path
xrefs at `0x00453390`; the animation-cache diagnostic is at `0x00453454`.

### The system table

`0x440dd8` holds 68 rows of nine words (`0x24` bytes). `engine_systems_initialize`
runs column 0 of each row in order; `main_loop_run` runs column 1 backwards on
exit (**Confirmed**). The rasterizer row's assigned names fix the column
roles (**Likely** for the other rows).

| Column | Role | Rows with a real function | Shared no-op `0x175f40` |
|---|---|---:|---:|
| 0 | initialise | 48 | 20 |
| 1 | dispose | 30 | 38 |
| 2 | initialise for a new map | 42 (14 rows empty) | 12 |
| 3 | dispose from the old map | 28 (14 rows empty) | 26 |
| 4 | initialise for a new BSP | 16 | 5 |
| 5 | dispose from the old BSP | 7 | 14 |
| 6, 7, 8 | one row each: damage `0xd4e60`, decals `0x17d5e0`, objects `0xb6df0` | 3 | 0 |

| Group | Rows (initialiser address) |
|---|---|
| Network | 0 (`0x8d690`), 4 (`0x8d9f0`), 23 (`0x67e30`) |
| Cache/tags/IO/pools/shell | 3 (`0x146240`), 15 (`0x225700`), 16 (`0x123b30`), 17 (`0x146550`), 47 (`0x225a40`), 53 (`0x13bf00`), 66 (`0x225f80`) |
| Players/input/camera/FP | 9 (`0x215690`), 10 (`0x217bc0`), 19 (`0x14b4b0`), 20 (`0x185ab0`), 35 (`0x1552e0`), 36 (`0x16efb0`), 48 (`0x2229d0`), 49 (`0x153870`) |
| UI/HUD | 11 (`0x155ea0`), 13 (`0x19bcd0`), 21 (`0x1e6a40`), 50 (`0x1476c7`), 51 (`0x13e5c7`) |
| Render front-end | 14 (`0x131ff0`), 31 (`0x12560`), 32 (`0x2b4a0`), 34 (`0x183e40`), 64 (`0x134d90`) |
| Game engine | 18 (`0x1df460`), 22 (`0x157450`), 25 (`0x1eb550`), 30 (`0x1ec420`), 45 (`0x20aee0`) |
| Objects/units/weapons/vehicles | 27 (`0xb67c0`), 28 (`0x109300`), 29 (`0x10a980`), 57 (`0xd4de0`) |
| Effects | 37 (`0x17d220`), 39 (`0x17b7b0`), 40 (`0x175b50`) |
| Sound | 43 (`0x221850`), 44 (`0x1253d0`), 46 (`0x1887d0`) |
| HaloScript | 54 (`0x20a700`) |
| AI | 55 (`0x1fb2f0`), 58 (`0x1c7790`) |
| Physics/Havok | 59 (`0x1c25a0`) |
| Collision | 63 (`0x210db0`) |
| Map or BSP callbacks only | 2 (`0x11cc10`), 24 (`0x11be20`), 41 (`0x3f2b0`), 42 (`0x211030`), 60 (`0x14b6a0`) |
| All no-op | 1, 5 to 8, 12, 26, 33, 38, 52, 56, 61, 62, 65, 67 |

Shared no-op callbacks are common. The table is not a list of 68
independent rewrite modules.

### Frame phases, in observed call order

This is the normal branch of `0x0012b450`; gates also select loading/inactive
paths. Labels are semantic identifications, not claims of a strict single-thread
pipeline. Async I/O and SDK workers can run concurrently. The direct calls in
site order, with each callee's group, are from the graph (**Graph** order).

| Phase | Anchors | Groups | Confidence / evidence |
|---|---|---|---|
| Pending map/state changes | `0x2237d4` (UI, first call), `0x0018f1c0`, `0x0018e810`, then `0x12bad0` to `0x12bdf0` and `0x124380` (game-state restore) | UI, Shell | Confirmed: requests mainmenu when needed, processes pending transitions; also handles save/revert/reset flags before ordinary frame work. |
| Input | `0x00124950` → `0x00124c00` → `0x00409b6c`; then `0x00217c40`, `0x2164c0` | Players | Confirmed: XInputGetState match, four controller handles, dead-zone/remapping arithmetic. |
| Cache/background progress and UI time | `0x121120`, `0x120bf0`, `0x002141f0`, `0x00163820`, `0x0012b0e0`, `0x001479c3`, `0x155f80` | Shell, Game engine, UI | Likely phase labels: cache state and UI dispatch. `0x0012b0e0` produces frame timing; do not trust its missing decompiler return type. |
| Network pre-update | `0x92f80`, `0x0008df50`, `0x680f0`, `0x59940`, `0x68250` | Network | Likely receive/pump phase: calls link-status refresh `0x0008d7e0`, transport/session helpers; matched XNetGetEthernetLinkStatus below it. |
| Simulation timing | `0x00146660` → `0x001870a0` → `0x00137f70` | Shell, Players | Confirmed fixed-step budgeting and tick loop; likely player-control preparation at `0x001870a0`. |
| Simulation tick(s) | `0x00137fe0` | all simulation groups | Confirmed: [Inside one tick](#inside-one-tick). Can execute zero or multiple times per frame. |
| Network post-update | `0x0008dfc0` | Network | Likely send/session flush phase; called after ticks, and also on the inactive branch. Exact receive/send ownership below these two pumps needs packet traces. |
| Frame-time updates / camera | `0x00137ed0`, `0x001554b0`, `0x0016f280` | Shell, Players | Confirmed variable-delta work and camera callback dispatch; likely observer smoothing at the last address. `0x137ed0` calls effects (`0x17bc40`, `0x17d690`, `0x176f60`), objects, sound, collision, render and camera helpers once per frame. |
| Controller feedback | `0x00222a70` | Players | Likely: walks local players/controller state, accumulates timers, updates feedback values. |
| Render / present | `0x00223240` → world or fallback render → `0x00013f10` | Render | Confirmed: normal renderer calls Swap through the presentation wrapper. Swap is gated while resource-cache countdowns are active. |
| Sound service | `0x00125b40` | Sound | Confirmed sound-related frame service after rendering: voice/listener/cache helpers, sound state and DirectSound-dependent children. |
| Tail | `0x681e0`, `0x222d80` | Network, Players | **Graph** order only. |

### Inside one tick

The direct calls of `game_tick` `0x137fe0` in call-site order (**Graph**;
names on the `tick_phase_*` rows are assigned descriptions). Each phase
runs once per tick.

```text
 #  address    phase                              group
 1  0x320560   CRT helpers (with 0x3212d6)        Maths/CRT/XDK
 2  0x0682e0   update record: build               Network
 3  0x0683a0   update record: apply               Network
 4  0x14d3a0   players before                     Players/input/camera/FP
 5  0x138db0   input and random                   Cache/tags/IO/pools/shell
 6  0x1c83c0   AI update                          AI
 7  0x1fb510   AI pool walk                       AI
 8  0x20b660   periodic sound walk                AI (dialogue window)
 9  0x15c150   game engine update                 Game engine
10  0x195ed0   statistics                         Game engine
11  0x209310   script update                      HaloScript
12  0x138c10   cluster visibility                 Cache/tags/IO/pools/shell
13  0x0b6f10   objects: pre-physics walk          Objects/units/weapons/vehicles
14  0x1c3d30   world physics (Havok step)         Physics/Havok
15  0x0b7060   objects: post-physics walk         Objects/units/weapons/vehicles
16  0x0b7150   objects: finalise walk             Objects/units/weapons/vehicles
17  0x2268e0   physics-side per-tick, save update Physics/Havok
18  0x176e40   effects                            Effects
19  0x0c1400   lights                             Objects/units/weapons/vehicles
20  0x15ca10   post-game                          Game engine
21  0x14d8b0   players after                      Players/input/camera/FP
22  0x1df500   state 0x4f55ec update              Game engine
23  0x138e40   game-over check                    Cache/tags/IO/pools/shell
24  0x138eb0   script globals step                Cache/tags/IO/pools/shell
25  0x226050   save policy                        Cache/tags/IO/pools/shell
26  0x13c680   time clock                         Cache/tags/IO/pools/shell
27  0x123430   object list update                 Cache/tags/IO/pools/shell
28  0x225730   network flag decay                 Cache/tags/IO/pools/shell
29  0x165dc1   first person                       Players/input/camera/FP
30  0x153950   screen shake                       Players/input/camera/FP
31  0x1917b2   HUD                                UI/HUD
32  0x16f200   countdown requests                 Players/input/camera/FP
33  0x0684e0   update record: close               Network
```

The tick ends by incrementing `game_time +8` (**Confirmed**). Within the
order: input reaches players before AI decides; scripts run before the
objects move; the object walks bracket the Havok step; effects and lights
read the moved objects; first person, shake and the HUD read the finished
tick.

## Memory and data ownership

Who writes the engine's central globals and how many functions read them
(**Graph**; one writer group means no other group writes the global
itself). Game-state pools are bump-allocated from one arena (`0x4e6080`,
cursor `0x4e6084`) that `0x123b30` sets up (**Confirmed**); the cursor has
writers in 11 groups because each system's initialiser bumps it inline.

```text
 writer                         global                                 functions touching, groups
 Objects ─────────────────────▶ OBJECTS            0x4e0300  object headers    1,780   15
 Shell ───────────────────────▶ TAG_ENTRIES        0x4e3b44  tag metadata      1,146   15
 Shell (+UI pause) ───────────▶ GAME_TIME          0x510c54  ticks, rate         648   14
 Shell, Objects, Network, HS ─▶ GAME_GLOBALS       0x4e6948  game globals        540   13
 Players ─────────────────────▶ PLAYERS            0x4e8c24  16 players          414   13
 Shell, Collision ────────────▶ SCENARIO           0x4e0350                      287   14
 Shell, Collision ────────────▶ active BSP         0x4e0348                      207   15
 Shell, Collision ────────────▶ GLOBALS_TAG        0x4e034c                      187   14
 12 groups ───────────────────▶ RANDOM_SEEDS       0x4e7408  shared seed         175   15
 Game engine, UI, Effects ────▶ GAME_ENGINE        0x4e9ae8                      229 readers
 Physics ─────────────────────▶ PHYSICS_COMPONENTS 0x51e9b8                      143 readers
 AI ──────────────────────────▶ ACTORS             0x4f55f0                      782 readers, 5 groups
 Network ─────────────────────▶ SIM_GLOBALS        0x4cf77c                       66 readers
 Sound ───────────────────────▶ SOUND_* arrays     0x4e6378..                    sound only
 11 groups ───────────────────▶ arena cursor       0x4e6084                       45 writers
```

Of the 6,659 globals the graph records, 5,760 are touched by one group
only, 899 by two or more, and 7 by all fifteen (**Graph**). The matrix
below counts globals written by the row group and read by the column group.

|  | AI | HS | PHY | ANM | OBJ | COL | FX | PLY | GE | NET | UI | RND | SND | SHL | XDK |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **AI** | | 7 | 2 | 2 | 7 | 4 | 2 | 5 | 3 | 1 | 7 | 4 | 2 | 6 | 2 |
| **HS** | 8 | | 4 | 1 | 14 | 6 | 5 | 14 | 6 | 4 | 13 | 18 | 9 | 18 | 4 |
| **PHY** | 3 | 0 | | 1 | 9 | 3 | 2 | 2 | 2 | 0 | 5 | 5 | 2 | 7 | 1 |
| **ANM** | 7 | 0 | 0 | | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| **OBJ** | 6 | 8 | 8 | 3 | | 10 | 5 | 6 | 5 | 3 | 5 | 15 | 4 | 7 | 3 |
| **COL** | 11 | 6 | 9 | 3 | 14 | | 8 | 10 | 4 | 7 | 8 | 12 | 7 | 10 | 5 |
| **FX** | 2 | 1 | 6 | 1 | 6 | 3 | | 4 | 4 | 3 | 9 | 11 | 5 | 3 | 2 |
| **PLY** | 6 | 9 | 4 | 1 | 9 | 4 | 7 | | 9 | 8 | 18 | 11 | 8 | 24 | 5 |
| **GE** | 4 | 4 | 5 | 1 | 6 | 3 | 3 | 5 | | 10 | 16 | 4 | 4 | 5 | 2 |
| **NET** | 4 | 3 | 4 | 1 | 4 | 2 | 4 | 15 | 16 | | 21 | 16 | 5 | 21 | 13 |
| **UI** | 4 | 8 | 7 | 2 | 5 | 2 | 4 | 13 | 8 | 7 | | 18 | 6 | 20 | 7 |
| **RND** | 4 | 13 | 10 | 1 | 14 | 9 | 11 | 15 | 9 | 16 | 23 | | 10 | 24 | 28 |
| **SND** | 3 | 4 | 3 | 1 | 5 | 2 | 4 | 9 | 4 | 7 | 10 | 5 | | 16 | 4 |
| **SHL** | 19 | 23 | 21 | 9 | 24 | 15 | 16 | 28 | 17 | 21 | 30 | 40 | 25 | | 18 |
| **XDK** | 7 | 4 | 7 | 1 | 11 | 1 | 3 | 17 | 3 | 21 | 12 | 24 | 7 | 10 | |

The shell row is the source of the most shared data (tag roots, time,
globals, arena). Collision's row is wider than Objects' because the BSP
switch publishes the scenario roots. Render writes the most globals that
D3D code reads (XDK column).

## Size, coupling, and rewrite priority

Distinct direct call pairs from the row group to the column group
(**Graph**). Sizes per group are in [The groups](#the-groups); the order in
which subsystems are rewritten is in [sim-rewrite.md](../../engine/sim-rewrite.md)
and [lifted-to-rust-map.md](../../engine/sim-bridge/lifted-to-rust-map.md#the-order).

|  | AI | HS | PHY | ANM | OBJ | COL | FX | PLY | GE | NET | UI | RND | SND | SHL | XDK |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **AI** | | 7 | 22 | 2 | 510 | 45 | 2 | 1 | 56 | 14 | 11 | 31 | 13 | 105 | 189 |
| **HS** | 117 | | 11 | 1 | 156 | 22 | 2 | 24 | 5 | 0 | 23 | 40 | 25 | 55 | 63 |
| **PHY** | 6 | 3 | | 62 | 127 | 10 | 12 | 14 | 61 | 48 | 24 | 25 | 5 | 39 | 161 |
| **ANM** | 5 | 4 | 11 | | 16 | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 9 | 12 |
| **OBJ** | 74 | 6 | 224 | 182 | | 80 | 53 | 51 | 43 | 53 | 37 | 84 | 27 | 97 | 264 |
| **COL** | 12 | 0 | 14 | 2 | 13 | | 2 | 9 | 1 | 0 | 5 | 2 | 0 | 16 | 19 |
| **FX** | 1 | 0 | 12 | 0 | 48 | 19 | | 36 | 53 | 17 | 29 | 42 | 9 | 77 | 47 |
| **PLY** | 7 | 6 | 11 | 38 | 209 | 24 | 16 | | 48 | 38 | 43 | 50 | 18 | 54 | 187 |
| **GE** | 1 | 0 | 8 | 0 | 50 | 2 | 16 | 40 | | 45 | 61 | 31 | 2 | 39 | 48 |
| **NET** | 1 | 0 | 19 | 0 | 126 | 1 | 0 | 115 | 294 | | 34 | 119 | 2 | 70 | 543 |
| **UI** | 47 | 1 | 38 | 4 | 130 | 21 | 45 | 189 | 178 | 608 | | 251 | 37 | 416 | 288 |
| **RND** | 0 | 0 | 15 | 0 | 97 | 6 | 42 | 27 | 22 | 26 | 14 | | 6 | 104 | 862 |
| **SND** | 5 | 6 | 0 | 0 | 35 | 10 | 5 | 37 | 6 | 0 | 5 | 5 | | 66 | 146 |
| **SHL** | 7 | 3 | 36 | 4 | 30 | 14 | 9 | 59 | 26 | 28 | 61 | 48 | 32 | | 228 |
| **XDK** | 2 | 0 | 419 | 17 | 64 | 12 | 44 | 13 | 42 | 83 | 22 | 56 | 0 | 40 | |

Of 39,005 direct pairs, 27,423 stay inside a group and 11,582 cross one
(**Graph**). Coupling through data is as strong: 1,780 functions in all 15
groups touch `OBJECTS`, 1,146 touch `TAG_ENTRIES`, 648 touch `GAME_TIME`,
782 read `ACTORS` and 207 the active BSP. These are consumers, not
subsystem-owned function counts. They show how much outside code reads
each structure directly, which is what a rewrite of the structure's owner
has to keep valid.

## Top 20 functions to understand first

Ordered for the first menu frame. These are investigation priorities; the
smallest safe rewrite is not always the earliest function executed.

| # | Address / assigned name | Confidence | Why it comes first |
|---:|---|---|---|
| 1 | `0x002d0aee` `mainCRTStartup` | Confirmed | Establish TLS/thread handoff and the real entry contract. |
| 2 | `0x00012190` `game_main` | Confirmed | Separates boot display, memory/bootstrap, and persistent loop. |
| 3 | `0x00012000` `platform_bootstrap` | Confirmed | Exposes the earliest required file, font, renderer, input and audio services. |
| 4 | `0x00137c20` `engine_systems_initialize` | Confirmed | Recover the lifecycle registration model before bypassing any systems. |
| 5 | `0x0012b450` `main_loop_iteration` | Confirmed | Coordinates transitions, ticks, network, camera, render and sound. |
| 6 | `0x0018eaa0` `load_requested_scenario_cache` | Confirmed | Connects game options to cache loading; inspect the switch's full body. |
| 7 | `0x001228f0` `cache_tags_load` | Confirmed | Publishes the structures almost every engine system reads. |
| 8 | `0x00122c10` `tag_get_checked` | Confirmed | Small salt/group-aware Rust target and reference for inline accesses. |
| 9 | `0x0011c1b0` `scenario_switch_structure_bsp` | Confirmed | Owns BSP/lightmap residency and lifecycle transitions. |
| 10 | `0x0016b840` `datum_new` | Confirmed | Small shared foundation for objects, scripts and UI lists. |
| 11 | `0x001a02d0` `locale_string_id_find` | Confirmed | Small deterministic path from packed StringID to localised bytes. |
| 12 | `0x000128c0` `game_device_create` | Confirmed | Recover Halo's actual device parameters and output handle. |
| 13 | `0x003f5240` `Direct3D_CreateDevice` | Confirmed | First normal-renderer SDK replacement and custom ABI boundary. |
| 14 | `0x00223240` `render_frame_and_present` | Confirmed | Distinguishes active world rendering, fallback rendering, and skipped swaps. |
| 15 | `0x0002b5d0` `render_views` | Confirmed | Connects camera/view records to rendering. |
| 16 | `0x00041040` `submit_structure_or_model_geometry` | Likely | Promising native Rust geometry/material boundary after D3D works. |
| 17 | `0x00147af1` `ui_render_layers` | Confirmed | Menu composition and virtual widget draw calls. |
| 18 | `0x00013f10` `rasterizer_present` | Confirmed | Engine-level end-of-frame observables and readback. |
| 19 | `0x003f9d00` `D3DDevice_Swap` | Confirmed | Actual display boundary, needed by boot and normal renderer. |
| 20 | `0x00209310` `hs_update` | Confirmed | Follow menu script scheduling and identify the reached builtin subset. |

Next: `object_new` at `0x000b7b40`, tick budgeting `0x00146660`, async reader
`0x00213760`, and sound initialiser `0x0021e4b0`. They are central but larger or
more stateful than the first leaf overrides.

## Reproduce and extend

Run `h2 zword build` before the Zword queries. The CLI's explicit disc argument, when used,
comes **before** disassembly address/count, despite its abbreviated usage text.

```sh
target/release/h2 info disc/default.xbe
target/release/h2 analyze disc/default.xbe
target/release/h2 disasm disc/default.xbe 0x2d0a7a 35
target/release/h2 disasm disc/default.xbe 0x18eaa0 60
scripts/zword decompile 0x12b450
scripts/zword xrefs 0x4e3b44
target/release/h2 symbols disc/default.xbe --list --no-xcheck
h2 graph callers 0x1c83c0            # who calls a function, by edge kind
h2 graph touches 0x4e0300            # who reads and writes a global
cargo xtask probe engine-map group "AI"
cargo xtask probe engine-map order 0x12b450
```

The first survey joined Ghidra instruction references to function owners
and inspected selected decompilations, then used `h2 disasm` for absent
entries and switch arms. Raw pointer scans were only candidate generators;
relevant candidates were checked against instructions. The group counts,
matrices and orders come from the graph database through
`cargo xtask probe engine-map`; group membership is by window, not by transitive
reachability.

## Not verified

- The unit/biped callback behaviours.
- A general StringID-to-name resolver, if one exists.
- The names of individual render passes and UI constructors.
- Every register/stack ABI.
- Menu scripts, asynchronous resource completion and offline simulation conditions.
- Actual menu-frame reachability, and which tick phases run on the menu.
- Group membership where the owner map is L (3,223 functions) and the
  unaligned-address rule (2,074 functions below `0x2d0000`).
- What the graph cannot see: data handed through a pointer a function got
  from a call (object bodies, pool elements), argument registers and stack
  frames, the 2,826 unresolved indirect call sites, and code no edge reaches.

No confidence label here substitutes for those runtime checks.

## Pinned public references

- XbSymbolDatabase commit `20eced544726f5558c5a408458f38a086cc4e543`:
  [signature source][xbsym]. Signatures and their database are not reproduced
  here; the reported SDK identities were checked at the indicated call sites.

[xbsym]: https://github.com/Cxbx-Reloaded/XbSymbolDatabase/tree/20eced544726f5558c5a408458f38a086cc4e543

## Collision and physics model layouts

In [formats.md](formats.md#collision-and-physics-model-layouts).

## UI tag walkers

In [formats.md](formats.md#ui-tag-walkers).

## Animation graphs (`jmad`) and animation decompression

In [formats.md](formats.md#animation-graphs-jmad-and-animation-decompression).

## Bink player and movie wrapper

In [formats.md](formats.md#bink-player-and-movie-wrapper).

## Effects: damage, contrail, decal, light, lens flare

In [formats.md](formats.md#effects-damage-contrail-decal-light-lens-flare).

## Effects: function evaluator

In [formats.md](formats.md#effects-function-evaluator).

## Effects: particles and particle movement

In [formats.md](formats.md#effects-particles-and-particle-movement).

## Effects: effects, events, parts, particle systems

In [formats.md](formats.md#effects-effects-events-parts-particle-systems).

## Object definitions and models

In [formats.md](formats.md#object-definitions-and-models).

## Shader instance setup

In [formats.md](formats.md#shader-instance-setup).

What we have changed on top of this map, group by group: [overlay.md](../../engine/overlay.md).
