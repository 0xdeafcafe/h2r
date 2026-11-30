# Engine map: Players/input/camera/FP

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Players/input/camera/FP`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 538 functions, 148 KB; 491 lifted, 17 Rust, 30 dropped (**Graph**) |
| Windows | input `0x124800`; players `0x14a900`, `0x153870` (L); director `0x1552e0`; first person `0x165000`; observer `0x16eb00`; player control `0x185ab0`; controller and profile `0x18f700` (L); player iterator `0x19f000` (M); aim assist `0x1a1000` (M); input abstraction `0x215690` (M); rumble `0x2229d0` (M); cameras `0x23a000` (H) |
| Lifecycle slots | 9 input abstraction (`0x215690`); 10 (`0x217bc0`); 19 players (`0x14b4b0`); 20 player control (`0x185ab0`); 35 director (`0x1552e0`); 36 observer (`0x16efb0`); 48 rumble (`0x2229d0`); 49 (`0x153870`) (**Confirmed** table rows) |
| Frame | input `0x124950`, `0x217c40`, `0x2164c0` early in the frame; player-control preparation `0x1870a0` before the ticks; director `0x1554b0` and observer `0x16f280` after them; controller feedback `0x222a70` before render ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Tick | `PLAYER_UPDATE` `0x14d3a0` third, players-after `0x14d8b0` late, then first person `0x165dc1`, screen shake `0x153950` and countdown requests `0x16f200` near the end ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 17 |

## Calls in and out

| Other group | Into Players | Out of Players |
|---|---:|---:|
| UI/HUD | 189 | 43 |
| Network | 115 | 38 |
| Objects/units/weapons/vehicles | 51 | 209 |
| Maths/CRT/XDK | 13 | 187 |
| Cache/tags/IO/pools/shell | 59 | 54 |
| Game engine | 40 | 48 |
| Render front-end | 27 | 50 |
| Animation | 0 | 38 |
| Sound | 37 | 18 |
| Effects | 36 | 16 |
| HaloScript | 24 | 6 |
| Collision | 9 | 24 |
| Others (Physics, AI) | 15 | 18 |

**Graph.** 615 pairs in, 749 out. The menus (UI 189) and the network (115)
are its main callers; it drives units through the object group (209).

## Entry points

256 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x19f240`, `0x19f300`, `0x19f3c0` | player iterator | 31, 14, 14 (game engine, UI, effects) | **Graph** |
| `0x14de70` | `local_player_get_player_index` | 27 (UI 26) | **Confirmed** role |
| `0x192e60`, `0x194710`, `0x1934f0`, `0x194fa0` | | 19, 11, 5, 5 (network) | **Graph**; controller and profile window (L), which also holds hopper and variant code (`HOPPER_BLOCK_READ` `0x1943d0`) |
| `0x155760` | | 16 (render, effects, UI, sound) | **Graph**; director window |
| `0x14ddc0` | user leaf | 12 (UI 11) | **Graph** |
| `0x14dde0` | | 7 | **Graph** |
| `0x215900` | `VARIANTS_ENUMERATE` | 6 (UI 4) | **Graph** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| Input `0x00124950` → `0x00124c00` → `0x00409b6c` | Confirmed | XInputGetState match, four controller handles, dead-zone/remapping arithmetic. |
| `0x0014b4b0` `players_initialize` | Confirmed | Allocates 16 entries of stride `0x21c`; players-name xref `0x00453984`, published pointer `0x004e8c24`. |
| `0x0014de70` / `0x0014de90` `local_player_get_player_index` / `player_index_from_unit_index` | Confirmed | Local-player mapping and unit-to-player access. The latter reads unit `+0x13c` here. |
| `0x0014f2e0` `PLAYER_SPAWN`, `0x00185be0` `PLAYER_CONTROL_UPDATE`, `0x00186ab0` `PLAYER_ACTION_BUILD`, `0x001508e0` `PLAYER_PICKUP_SCAN`, `0x001a4900` `AIM_TARGET_UPDATE` | Likely | Named points ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x001554b0` `director_update` | Confirmed | Dispatches camera callbacks per local player; explicitly recognises scripted and first-person callback addresses. |
| `0x0016c840` / `0x0023c110` `scripted_camera_update` / `first_person_camera_update` | Confirmed | Local director references. Following/dead cameras at `0x0023cbb0`/`0x0023de50` are unverified (not inspected). |
| `0x00187130` `player_control_get_field_of_view` | Confirmed | Observer default `[0x54e854]`, else the unit definition's camera FOV (`+0xcc`) divided by the zoom magnification (`0xc8880`). Only caller `0x23c202`; hooked for the FOV setting ([settings-menu.md](../../formats/settings/settings-menu.md) "Field of view"). |
| `0x0023bd70` | Likely | Following (vehicle) camera: sets its FOV from `[0x54e854]`. |
| `0x00171d90` | Likely | Observer camera result: vertical FOV `+0x4c` from horizontal `+0x38` and aspect, scale `+0x50`. |
| `0x0016f280` `observer_update` | Likely | Called after director with frame delta; observer/camera state feeds view records. |
| `0x00222a70` controller feedback | Likely | Walks local players/controller state, accumulates timers, updates feedback values. |
| `0x0016760c` `FIRST_PERSON_POSE_UPDATE`, `0x00165dc1` first-person tick | Likely | First-person window. |

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e8c24` `PLAYERS` | the 16-entry player array | players 4 | UI 98, game engine 68, objects 34, AI 28, effects 25, network 22 | **Confirmed** role |
| `0x4e8c20` `PLAYER_GLOBALS` | | players 22, shell 2, HaloScript 2 | UI 21, shell 14, game engine 13 | **Graph** |
| `0x4e9bc8` `FIRST_PERSON` | first-person block | players 1 | UI 1 (players: 26) | **Graph** |
| `0x510c9c` `JUGGERNAUT_GLOBALS` | | players 4 | game engine 4, objects 1 | **Graph**; Juggernaut code sits in the controller window |
| `0x54e854` | observer default FOV | one XDK-window writer | players 12 | **Confirmed** read role |
| `0x54e8e0` `PLAYER_SLOTS` | | none recorded | network 1, UI 1 | **Graph** |

Inputs only others write: `OBJECTS` 92, `TAG_ENTRIES` 63, `GAME_GLOBALS`
50, `GAME_TIME` 31, `GLOBALS_TAG` 29 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Objects | unit control from player actions (`PLAYER_ACTION_BUILD` then the unit's control) | **Likely** |
| Network | the per-tick update record built from player input (`0x682e0`, network window) | **Likely** |
| Render front-end | camera and observer results that become view records | **Likely** |
| UI/HUD, game engine | the player array | **Graph** |

## Not verified

- The controller and profile window (`0x18f700`, L): it holds hopper, variant and Juggernaut code as well.
- The following and dead cameras.
