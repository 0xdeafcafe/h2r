# Engine map: HaloScript

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `HaloScript`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 709 functions, 66 KB; 492 lifted, 208 Rust, 9 dropped (**Graph**) |
| Windows | interpreter core `0x208000` to `0x20aee0` (owner map H); builtins `0x29ed00` to `0x2ae000` (owner map L), about 93 bytes each |
| Lifecycle slot | 54: `0x20a700` init, `0x20a810` dispose, `0x20a750` new map, `0x20a7d0` old map (**Confirmed** table row) |
| Tick | `SCRIPT_UPDATE` `0x209310`, after the engine update `0x15c150` and the stats phase `0x195ed0`, before the cluster-visibility phase and the object walks ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 11: 5 unresolved, 3 table (the builtin table), 3 vtable |

## Calls in and out

| Other group | Into HaloScript | Out of HaloScript |
|---|---:|---:|
| Objects/units/weapons/vehicles | 6 | 156 |
| AI | 7 | 117 |
| Maths/CRT/XDK | 0 | 63 |
| Cache/tags/IO/pools/shell | 3 | 55 |
| Render front-end | 0 | 40 |
| Sound | 6 | 25 |
| Players/input/camera/FP | 6 | 24 |
| UI/HUD | 1 | 23 |
| Collision | 0 | 22 |
| Physics/Havok | 3 | 11 |
| Others (Animation, Game engine, Effects) | 4 | 8 |

**Graph.** 544 pairs out and 36 in: the scripts reach almost every system
and almost nothing calls back. A builtin is an argument unpack and one
engine call, which is why `HS_EVALUATE_ARGUMENTS` `0x209d50` has 481
callers.

## Entry points

21 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---|---|
| `0x209310` | `SCRIPT_UPDATE` (`hs_update`) | the game tick | **Confirmed** |
| `0x2099f0` | `HS_EVALUATE` | sound 3 | **Graph** |
| `0x20a9a0` | | objects 4, physics 3 | **Graph** |
| `0x209520`, `0x209580` | `HS_COMMAND_THREAD_NEW`, `_RUN` | AI | **Graph**: AI command scripts start script threads |
| `0x2093d0`, `0x209490` | `HS_EVALUATE_CONSOLE`, `_IMMEDIATE` | AI | **Graph** |
| `0x2ada70`, `0x2adec0` | checkpoint queue read and write | players | **Graph** |
| `0x20aa70`, `0x20ab60`, `0x20ad40` | | animation | **Graph** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x0020a700` / `0x00208ff0` `hs_initialize` / `hs_runtime_initialize` | Confirmed | Script-node array has stride `0x14`; runtime creates named thread/global arrays and publishes pointers. |
| `0x00209310` `hs_update` | Confirmed | Walks script-thread datums, compares wake tick with `game_time +8`, executes ready threads via `0x00209850`. |
| `0x00209850` `hs_thread_execute` | Confirmed | Uses scenario scripts, node array, thread stack frames; dispatches builtins through table `0x004744e0` or expression handling `0x00209bf0`. |
| `0x002090a0` `HS_NEW_MAP` | Likely | Map attach of the script tables. |
| `0x00209bc0` `HS_GLOBAL_READ` | Likely | Global read for builtins and the HUD. |
| `0x002a9740` `CINEMATIC_START` | Likely | Cinematic builtin entry ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |

HaloScript globals are `0x004f9394` nodes, `0x004f9384` threads,
`0x004f9380` globals (**Confirmed**). The scheduler uses `0x418`-byte thread
records and script nodes with `0x14` stride. Runtime execution is not a
console text parser.

## Globals and pools

| Global | Written by HaloScript, read outside | Label |
|---|---|---|
| `0x510c50` `CINEMATIC_GLOBALS` | 6 writers (shell 5 more); read by shell 15, render 9, players 7 | **Graph** |
| `0x4f55d0` `AI_GLOBALS` | 4 writers; AI reads it 111 times | **Graph** |
| `0x4de2f4` | 7 writers; objects 29 readers | **Graph** |
| `0x510c4c` | 1 writer; UI 27 | **Graph** |
| `0x4ed284` | 8 writers; players 21 | **Graph** |
| `0x4e6948` `GAME_GLOBALS`, `0x4e8c20` `PLAYER_GLOBALS` | 1 and 2 writers; read everywhere | **Graph** |

Inputs only others write: AI's `0x502410` (49 readers) and `0x502408` (44),
`OBJECTS` 36, `GAME_TIME` 22, `SCENARIO` 20 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Objects, AI, sound, players, render | one engine call per builtin, with unpacked arguments | **Confirmed** dispatch, **Graph** fan-out |
| Render front-end and shell | cinematic state in `0x510c50` | **Graph** |
| AI | AI globals writes (`0x4f55d0`) | **Graph** |

## Not verified

- Ownership of the builtin window (owner map L): 646 functions are counted here by window only.
- Which builtins run before the first menu frame.
