# Engine map: AI

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `AI`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 1,435 functions, 454 KB; 1,392 lifted, 21 Rust, 22 dropped (**Graph**) |
| Windows | behaviours `0x1a6f70`; top and notices `0x1c7450`; actors `0x1df5d0`; look, aim, fire, recorded animation, squads `0x1f2fe0` to `0x205400`; dialogue and path refs `0x20afb0`; command scripts, perception, targeting, clumps, firing positions, orders, swarms, flocks, movement `0x255b10` to `0x29ed00`; path search `0x2c0bf0`. All owner-map confidence M (**Guess** at the edges) |
| Lifecycle slots | 55 (`0x1fb2f0`); 58 (`0x1c7790` init, `0x1c79c0` dispose, `0x1c79e0` new map, `0x1c7b20` old map, `0x1c7bb0` new BSP, `0x1c7f60` old BSP) (**Confirmed** table rows) |
| Tick | `AI_UPDATE` `0x1c83c0` is the game tick's fifth call, after the players-before row and before the pool walk `0x1fb510` ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 62: 45 unresolved, 16 vtable, 1 table (the behaviour descriptor table, owner map) |

## Calls in and out

Distinct direct caller to callee pairs crossing the group's edge (**Graph**).

| Other group | Into AI | Out of AI |
|---|---:|---:|
| Objects/units/weapons/vehicles | 74 | 510 |
| Maths/CRT/XDK | 2 | 189 |
| Cache/tags/IO/pools/shell | 7 | 105 |
| HaloScript | 117 | 7 |
| Game engine | 1 | 56 |
| UI/HUD | 47 | 11 |
| Collision | 12 | 45 |
| Render front-end | 0 | 31 |
| Physics/Havok | 6 | 22 |
| Network | 1 | 14 |
| Sound | 5 | 13 |
| Others (Animation, Effects, Players) | 13 | 5 |

AI is a heavy consumer: 1,008 pairs out, 285 in. Half of what it calls is
object code (position, typed get, markers, delete, biped actions), and
HaloScript builtins are its largest caller.

## Entry points

219 AI functions have a caller outside the group (**Graph**).

| Address | Assigned name | Outside callers | From | Label |
|---|---|---:|---|---|
| `0x1c83c0` | `AI_UPDATE` | 1 | the game tick | **Confirmed**: gates on `0x4f55d0`, runs actor, squad and behaviour work |
| `0x1e54d0` | | 12 | objects | **Graph** |
| `0x273f30`, `0x274a50`, `0x2958a0`, `0x291b40`, `0x276860`, `0x2760a0`, `0x1fb360` | | 3 to 5 each | HaloScript builtins | **Graph** |
| `0x20b3c0` | | 5 | sound 4, objects 1 | **Graph**; in the dialogue window |
| `0x2053c0` | vehicle slide | 5 | objects | **Graph**; a vehicle helper inside the squads window ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)) |
| `0x1e4a10` | | 4 | objects 3, UI 1 | **Graph** |
| `0x26c180`, `0x26c590` | | 2 each | UI | **Graph** |

Most-called named functions (all callers, **Graph**): `AI_ACTOR_VOCALIZE`
`0x1fb7e0` (39), `AI_DIALOGUE_STIMULUS` `0x20ba60` (19),
`AI_CHARACTER_FLAGS` `0x1e4990` (18), `AI_TARGET_SCORE` `0x265d30` (9),
`AI_SQUAD_PLACE` `0x201520` (5), `AI_COMMAND_REMOVE` `0x258540` (4).

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x001c7790` / `0x001c79e0` `ai_initialize` / `ai_initialize_for_new_map` | Likely | Lifecycle-table slot 58 columns 0 and 2. |
| `0x001c83c0` `ai_update` | Confirmed | Called per tick, gates on AI globals `0x004f55d0`, invokes actor/squad/behaviour work. Its six systems are `0x1c81c0`, `0x201c80`, `0x268510`, `0x1e2f50`, `0x20fb30`, `0x293830` ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x001a7cc0` `AI_UPDATE_BEHAVIORS` | Likely | Behaviour update; descriptors through the table at `0x46eeb8` (owner map). |
| `0x001e3b60` actor update, `0x001e2f50` scheduler | Likely | Owner-map anchors in the actors window. |
| `0x001e4390` `AI_SUBMIT_UNIT_CONTROL` | Likely | Where an actor's decision becomes unit control for the objects group. |
| `0x00257d00` `ai_command_scripts_initialize` | Confirmed | Allocates command-script and joint-command-script arrays; diagnostic-name xrefs `0x0045a690`/`0x0045a678`. |
| `0x0029dd50` `AI_LINE_OF_SIGHT` | Likely | Calls into collision. |
| `0x001c95d0` / `0x001c9c80` kill and injury notices | Likely | Called from object damage. |

## Globals and pools

| Global | Role | Writers | Readers outside AI | Label |
|---|---|---|---|---|
| `0x4f55d0` `AI_GLOBALS` | AI state; the update's gate | AI 15, HaloScript 4, shell 2 | HaloScript 5, objects 2, shell 2 | **Graph**; role **Confirmed** |
| `0x4f55f0` `ACTORS` | actor data array | AI 3 | UI 10, objects 8, shell 1, HaloScript 1 (AI itself: 762 readers) | **Graph** |
| `0x4f55dc` `SKULLS` | 15-byte skull array, written by the skull stock `0x1df3e0` (game engine window) | none recorded | objects 2 | **Confirmed** ([skulls.md](../../extensions/game/skulls.md)) |
| `0x502408`, `0x502410`, `0x50240c` | written by AI | AI 1 to 3 | HaloScript 44, 49, 5 | **Graph**; command-script state is a **Guess** |
| `0x5044c0` and neighbours | written by both | AI 8, Animation 71 | Animation 32 | **Graph** |
| `0x4e7408` `RANDOM_SEEDS` | shared random seed | AI 43 of 175 writers | every group | **Graph** |

What AI reads that only others write (**Graph**, readers in AI): `OBJECTS`
364, `GAME_TIME` 227, `TAG_ENTRIES` 118, `SCENARIO` 88, `GAME_GLOBALS` 49,
active BSP `0x4e0348` 47, `PLAYERS` 28, `GLOBALS_TAG` 25.

## Data handed over

| To | What | Label |
|---|---|---|
| Objects/units/weapons/vehicles | unit control from actors (`0x1e4390`), object creation for squads, deletes | **Likely** |
| HaloScript | command-script and AI state the builtins read (`0x502408`, `0x502410`) | **Graph** |
| Sound | dialogue and vocalisation requests (`0x20b3c0`, `0x1fb7e0`) | **Likely** |
| Animation | the shared block at `0x5044c0` | **Graph**; meaning not traced |

## Not verified

- The window edges: every AI window is owner-map confidence M.
- What the `0x502408` and `0x5044c0` blocks hold.
- Which of the 45 unresolved indirect sites are behaviour dispatch.
