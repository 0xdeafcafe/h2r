# Engine map: UI/HUD

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `UI/HUD` (menus, screens, widgets, HUD drawing, game-event text; the Bink library is in [Maths/CRT/XDK](xdk.md)).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 2,533 functions, 360 KB; 2,463 lifted, 21 Rust, 49 dropped (**Graph**) |
| Windows | HUD state `0x139100` (H); `0x13e5c7` (L); user interface `0x1476c7` (H); movie service `0x155ea0` (M); `0x19bcd0` (L); `0x1c2130` (L); per-player weapon HUD `0x1e6a40` (M); HUD drawing `0x22a000` (M); `0x24a000`, `0x2b0000`, `0x2c4e10` (L). Also every function below `0x2d0000` at an address that is not a multiple of 16, outside first person: 2,074 functions, 262 KB (**S**, the lifted map's rule) |
| Ownership | the weakest of any group: 1,460 functions by L windows, 856 by M, 217 by H |
| Lifecycle slots | 11 movies (`0x155ea0`); 13 (`0x19bcd0`); 21 weapon HUD (`0x1e6a40`); 50 user interface (`0x1476c7`); 51 (`0x13e5c7`) (**Confirmed** table rows) |
| Frame | the iteration's first call `0x2237d4`; `UI_UPDATE` `0x1479c3` and `0x155f80` before the network pump; `UI_RENDER_LAYERS` `0x147af1` from inside render ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Tick | the HUD phase `0x1917b2` near the end of the tick ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 695: 669 unresolved (screen and widget classes), 15 vtable, 8 field |
| Data layouts | [formats.md](formats.md#ui-tag-walkers) |

## Calls in and out

| Other group | Into UI/HUD | Out of UI/HUD |
|---|---:|---:|
| Network | 34 | 608 |
| Cache/tags/IO/pools/shell | 61 | 416 |
| Maths/CRT/XDK | 22 | 288 |
| Render front-end | 14 | 251 |
| Players/input/camera/FP | 43 | 189 |
| Game engine | 61 | 178 |
| Objects/units/weapons/vehicles | 37 | 130 |
| AI | 11 | 47 |
| Effects | 29 | 45 |
| Physics/Havok | 24 | 38 |
| Sound | 5 | 37 |
| Collision | 5 | 21 |
| Others (HaloScript, Animation) | 23 | 5 |

**Graph.** The largest caller in the engine: 2,253 pairs out, 369 in. Its
calls into shell are mostly the datum primitives (`datum_new` 62 callers
here, `data_make_valid` 56, `datum_try_and_get` 40).

## Entry points

192 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x1479c3` | `UI_UPDATE` | the frame | **Likely** |
| `0x147af1` | `ui_render_layers` | render | **Confirmed** (below) |
| `0x19eb30` | `GAME_EVENT_SHOW` | 18 (game engine 8, effects 5, players 4) | **Graph** |
| `0x19eb90` | `GAME_EVENT_POST` | 12 (effects 6, game engine 5) | **Graph** |
| `0x1917b2` / `0x1917eb` | HUD tick and draw | the tick, render | **Likely** |
| `0x1e9700`, `0x1e9720`, `0x1e96a0` | | 8, 6, 6 (AI, objects) | **Graph**; weapon HUD window |
| `0x24cdaf`, `0x24cbee` | | 9 and 7 (shell) | **Graph** |
| `0x16898b` | `WEAPON_SELECTION_INDEX` | 6 (players) | **Graph** |

Most-called named functions (all callers, **Graph**): `UI_ALLOC` `0x1a47fd`
(127), `ITEM_TEXT` `0x22edb8` (119), `SCREEN_PUSH` `0x147f6d` (116),
`SCREEN_REQUEST` `0x149f49` (83), `TEXT_SET` `0x253b1a` (72), `UI_SOUND`
`0x236299` (40).

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x00147af1` `ui_render_layers` | Confirmed | Draws several UI object layers via virtual callbacks, screen overlays/fades; called by both world-view and fallback rendering. |
| `0x001a474c` `ui_memory_initialize` | Confirmed | UI-pool diagnostic at `0x00454a94`; configures shared memory-pool allocator. `0x001a480d` creates UI data arrays. |
| `0x00149f1e` `OPEN_SCREEN`, `0x0013a532` `HUD_WALK`, `0x00250b1e` `PREGAME_LOBBY_INPUT`, `0x002373be` `SETTING_SET`, `0x0018fb34` `PROFILE_SIGN_IN` | Likely | Named points ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| Profile-list constructor `0x00249f0d` | Likely | Diagnostic xref at `0x00459efc`; it is not the entire main-menu constructor. |

For the menu, `wgtz`/`wigl`/`wgit`, `unic`, bitmaps, fonts and scenario
background assets are the relevant public tag families, but the
constructors are not all assigned. The font initialisation at `0x00121fc0`
(shell), the localised resolver ([shell.md](shell.md#string-ids-and-localised-menu-text))
and the per-layer virtual calls are concrete entry points.

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x510c94` `HUD_GLOBALS_TAG` | HUD globals tag | UI 1 | shell 8, network 2 (UI: 29) | **Graph** |
| `0x54d5b8` `UI_CLOCK`, `0x54d5bc` `UI_LAST_INPUT`, `0x54e7e0` `UI_MUSIC_STATE`, `0x4701b8` `UI_MUSIC_GATE`, `0x51ebec` `UI_ATTRACT_RESET` | menu state | UI | shell 1 | **Graph** |
| `0x510c54` `GAME_TIME` | game time | shell 6, UI 5 | everyone | **Graph**; UI writes are likely pause and resume (**Guess**) |
| `0x4e9ae8` `GAME_ENGINE` | | UI 8 of 29 writers | | **Graph** |
| `0x51ecc4` `ODDBALL_GLOBALS`, `0x51ecc8` `KOTH_GLOBALS`, `0x51eccc` `TERRITORIES_GLOBALS` | mode state | UI windows only | UI | **Graph**: mode code sits in UI windows |

Inputs only others write: `PLAYERS` 98, `TAG_ENTRIES` 91, `GAME_GLOBALS`
78, `OBJECTS` 46, `SCENARIO` 38, `GLOBALS_TAG` 35 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Network | session, lobby and party commands from screens | **Graph** |
| Shell | game options and map transitions (`0x18f1c0` main menu request, 10 UI callers) | **Graph** |
| Render front-end | the UI and HUD layer draws, text and quads | **Likely** |
| Game engine, players | variant and player settings | **Graph** |

## Not verified

- Ownership of 1,460 functions counted by L windows and of the unaligned-address rule.
- Names of individual UI constructors.
