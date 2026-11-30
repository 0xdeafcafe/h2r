# Engine map: Game engine

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Game engine` (the multiplayer game engine, modes, scoring, results, skulls).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 294 functions, 81 KB; 261 lifted, 6 Rust, 27 dropped (**Graph**) |
| Windows | game engine `0x157450` (H); results and statistics `0x195000` (L); skulls, allegiance `0x1df000` (M); `0x1eb550` (L); `0x20aee0` (L). The per-mode code (Slayer, CTF, Oddball, KotH, Territories, Juggernaut, Assault) sits mostly outside these windows and is counted in Effects, UI/HUD and Players (see Globals) |
| Lifecycle slots | 18 (`0x1df460`); 22 game engine (`0x157450` init, `0x1574c0` new map, `0x157bb0` old map); 25 (`0x1eb550`); 30 (`0x1ec420`); 45 (`0x20aee0`) (**Confirmed** table rows) |
| Tick | `ENGINE_UPDATE` `0x15c150` after AI's pool walks and before the stats phase `0x195ed0`; post-game `0x15ca10` after the lights; state update `0x1df500` after players-after; game-over check `0x138e40` is shell code ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 41, all unresolved (the engine's vtable slots are reached through `ENGINE_TABLE`) |

## Calls in and out

| Other group | Into Game engine | Out of Game engine |
|---|---:|---:|
| Network | 294 | 45 |
| UI/HUD | 178 | 61 |
| Physics/Havok | 61 | 8 |
| AI | 56 | 1 |
| Effects | 53 | 16 |
| Players/input/camera/FP | 48 | 40 |
| Objects/units/weapons/vehicles | 43 | 50 |
| Maths/CRT/XDK | 42 | 48 |
| Cache/tags/IO/pools/shell | 26 | 39 |
| Render front-end | 22 | 31 |
| Others (Sound, HaloScript, Collision) | 12 | 4 |

**Graph.** 835 pairs in, 343 out. Most of the network's calls in go to
five helpers in the results window (below), so the window's L ownership is
the weak point of this group's count.

## Entry points

180 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x195720`, `0x1959c0`, `0x1955d0`, `0x195820`, `0x1957d0` | | 106, 102, 52, 47, 44 (network about 70%, physics, XDK thunks) | **Graph**; shared encode and decode helpers rather than results code is a **Guess** |
| `0x163ba0` | `GAME_STATE_SIZE_CRC` | 56 (shell 12, render 8, network 7, players 7) | **Graph** |
| `0x1df560` | | 44 (AI 29, objects 7) | **Graph**; allegiance window |
| `0x1630e0` | | 29 (UI) | **Graph** |
| `0x15e020` | | 21 (AI 20) | **Graph** |
| `0x15e410`, `0x15eaf0` | | 20, 13 (UI, effects) | **Graph** |
| `0x15b7c0` | `SCORE_ADD` | 6 | **Likely** |
| `0x15e050`, `0x15e130` | objective register and unregister | 5 each | **Likely** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x0015c150` `ENGINE_UPDATE` | Likely | The engine's per-tick update: items, announcer, traits, speeds ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x0015b980` `ROUND_END`, `0x0015ce70` `PLAYER_KILLED`, `0x0015aad0` `NETGAME_ITEM_SPAWN` | Likely | Named points. |
| `0x001970a0` `GAME_MEDAL`, `0x0019eb90` `GAME_EVENT_POST` | Likely | Medals and game events (the event post sits at an unaligned address, so it counts as UI). |
| `0x001df3e0` skull stock / `0x004f55dc` skull array | Confirmed | `ice_cream_flavor_stock` (`0x2ac230`) passes the index in ESI; sets byte `n` of the 15-byte array once. The array is never cleared. See [skulls.md](../../extensions/game/skulls.md). |
| Mode ticks `0x240d70`, `0x2bcbb0`, `0x2bd680`, `0x2c0230`, `0x192530` | Likely | Named points; counted in other groups by window. |

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e9ae8` `GAME_ENGINE` | game engine globals | game engine 16, UI 8, network 2, effects 2, players 1 | UI 42, effects 22, players 21, network 18 (game engine: 111) | **Graph** |
| `0x55e4d0` `ENGINE_TABLE` | the per-mode engine vtable table | none recorded | game engine 96, UI 32, players 20, network 18, effects 18 | **Graph** |
| `0x510548` `SIM_NETWORK_TIME_OVERRIDE`, `0x51054c` | | network 3, shell 2, game engine 1 | network 132 | **Graph** |
| `0x4f55ec` | | game engine 1, AI 1 | AI 27 | **Graph** |
| `0x51e9c4` | | game engine 3, HaloScript 4 | objects 12 | **Graph** |
| Mode globals: `CTF_ASSAULT_GLOBALS` `0x51ec80`, `ODDBALL_GLOBALS` `0x51ecc4`, `KOTH_GLOBALS` `0x51ecc8`, `TERRITORIES_GLOBALS` `0x51eccc`, `JUGGERNAUT_GLOBALS` `0x510c9c` | per-mode state | effects, UI and players windows | | **Graph**: the writers' windows show where the mode code lies |

Inputs only others write: `GAME_GLOBALS` 88, `PLAYERS` 68, `GAME_TIME` 39,
`OBJECTS` 31, `TAG_ENTRIES` 23 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| UI/HUD | scores, objectives, events to show (`GAME_ENGINE`, `GAME_EVENT_POST`) | **Likely** |
| Network | engine state and game events to send (`GAME_EVENT_SEND` `0xa7c50`) | **Likely** |
| Players | spawn and respawn rules, player speeds | **Likely** |

## Not verified

- The mode windows: the lifted map's three windows around the mode anchors are not applied here.
- What the five `0x1955d0` to `0x1959c0` helpers are.
