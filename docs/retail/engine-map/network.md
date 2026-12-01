# Engine map: Network

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Network` (session, transport, matchmaking, simulation replication; the XNet and XOnline libraries are in [Maths/CRT/XDK](xdk.md)).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 1,726 functions, 346 KB; 1,715 lifted, 3 Rust, 8 dropped (**Graph**) |
| Windows | `0x52000` to `0x9b000` (owner map M); `0xa4000` to `0xb5270` replication (moved here from render by the lifted map's rule, **S**) |
| Lifecycle slots | 0 (`0x8d690`, `0x8d6d0`); 4 (`0x8d9f0`, `0x8dd70`); 23 simulation (`0x67e30` init, `0x67eb0`, `0x67ee0`, `0x67f60`) (**Confirmed** table rows) |
| Frame | `0x92f80`, `NETWORK_PRE_UPDATE` `0x8df50`, `0x680f0`, `0x59940`, the run gate `0x68250` before the tick budget; `NETWORK_POST_UPDATE` `0x8dfc0` after the ticks; `0x681e0` after sound (a Rust entry: the envelope's open and close, no phases); the render frame starts with `0x68290` ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Tick | the update record: build `0x682e0` and apply `SIM_UPDATE_APPLY` `0x683a0` open the tick, close `0x684e0` ends it ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 343: 335 unresolved, 6 vtable, 1 field, 1 variable |

## Calls in and out

| Other group | Into Network | Out of Network |
|---|---:|---:|
| UI/HUD | 608 | 34 |
| Maths/CRT/XDK | 83 | 543 |
| Game engine | 45 | 294 |
| Objects/units/weapons/vehicles | 53 | 126 |
| Render front-end | 26 | 119 |
| Players/input/camera/FP | 38 | 115 |
| Cache/tags/IO/pools/shell | 28 | 70 |
| Physics/Havok | 48 | 19 |
| Effects | 17 | 0 |
| AI | 14 | 1 |
| Others (Sound, Collision) | 0 | 3 |

**Graph.** UI to Network (608 pairs) is the single heaviest edge between two
game groups: lobby, party and browser screens call session code directly.
Out, the network leans on XNet/XOnline and CRT (543) and on game-engine
helpers (294).

## Entry points

349 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x8cc20`, `0x6c7e0`, `0x63d00`, `0x649c0`, `0x6b640`, `0x6b5d0`, `0x59670` | | 29, 27, 21, 19, 18, 14, 13 (UI) | **Graph**: session and lobby queries for screens |
| `0x592f0` | `LOBBY_ALL_READY` | 27 (UI) | **Graph** |
| `0xa7c50` | `GAME_EVENT_SEND` | 23 (UI, game engine, effects, players) | **Graph** |
| `0xa58d0`, `0xaa8e0`, `0xaa4d0` | | 22, 11, 9 (physics, XDK thunks) | **Graph** |
| `0x6b380` | | 19 (AI 9, UI 7) | **Graph** |
| `0xa7870` | `SIM_ENROLL_OBJECT` | 11 (objects, effects, UI) | **Graph** |
| `0x8df50` / `0x8dfc0` | network pumps | the frame | **Likely** |

## Key functions

| Subsystem / anchors | Label | Evidence |
|---|---|---|
| Transport `0x000b4d50`, `0x000b4fa0`, `0x000b5000`, `0x000b5060`, `0x000b5110` | Guess: create/read/write/read-from/write-to | SDK/XNet-linked neighbourhood; roles unverified, full socket ABI and error paths not audited. |
| Network pumps `0x0008df50` / `0x0008dfc0` | Likely semantic phases | Link polling via `0x0008d7e0` reaches matched XNetGetEthernetLinkStatus `0x0036c47d`; state/session operations surround ticks. Do not remove local simulation merely because Xbox Live is offline. |
| Simulation lifecycle `0x00067e30`, tick envelope `0x000683a0` / `0x000684e0` | Likely | Lifecycle slot plus calls enclosing game_tick. Multiplayer/session and local simulation boundaries still need a runtime trace. |
| `0x0006ec80` `SESSION_GAME_START`, `0x000706f0` `MATCHMAKING_UPDATE`, `0x0008a460` entity creation request, `0x000a5a60` replicated object create | Likely | Named points ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x0007cc50` / `0x0007d520` variant encode and decode | Likely | Named points. |

The window `0xb5270` to `0xb6000` (owner map: render, L) holds network
entity code: `0xb58c0` (78 outside callers), `SIM_EVENT_GENERATE` `0xb5a70`
(25, all network), `0xb5650` to `0xb5760`. They count in Render front-end
here (**Guess** that they belong to this group).

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4cf77c` `SIM_GLOBALS` | simulation globals | network 3 | render 7, players 6, game engine 6, UI 4 (network: 39) | **Graph** |
| `0x4cf772` `SIM_ENDED`, `0x4cf784` `SIM_REPLICATION_REGISTRY` | | network | players 2, AI 1 | **Graph** |
| `0x527330` `NETWORK_READY` | | network 2 | shell 4 | **Graph** |
| `0x527364` `SQUAD_SESSION` | | none recorded | network 46 | **Graph** |
| `0x4e6948` `GAME_GLOBALS`, `0x4e9ae8` `GAME_ENGINE` | shared | network 2 each | everyone | **Graph** |

The network writes 1,070 globals, the most of any game group; 56 are read
outside it. Inputs only others write: `OBJECTS` 66, `PLAYERS` 22,
`GAME_TIME` 15, `TAG_ENTRIES` 12 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Players, objects | the applied update record each tick (`0x683a0`) | **Likely** |
| Game engine | replicated engine state, through the `0x1955d0` helpers | **Graph** |
| UI/HUD | session, lobby and party state for screens | **Graph** |

## Not verified

- Receive and send ownership below the two pumps.
- The transport roles.
