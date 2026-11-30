# Engine map: Sound

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Sound` (sound manager, game sounds, loops, dialogue playback, the sound cache, streaming; DirectSound and the WMA decoder are in [Maths/CRT/XDK](xdk.md)).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 370 functions, 94 KB; 223 lifted, 27 Rust, 120 dropped (**Graph**) |
| Windows | sound manager `0x1251e0` (H); game sound, object and looping sounds `0x1887d0` (M); sound scenery `0x207b00` (M); sound cache, low-level, environment `0x2185d0` (H); cluster distances `0x249d60` (L); streaming `0x2ae000` (M) |
| Lifecycle slots | 43 (`0x221850`); 44 sound manager (`0x1253d0` init, `0x125600` dispose, `0x125690` new map, `0x1257b0` old map, `0x125920` new BSP); 46 game sound (`0x1887d0`) (**Confirmed** table rows) |
| Frame | `SOUND_UPDATE` `0x125b40` after render; `0x12b070` `VBLANK_INSTALL` before the systems start ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Tick | the periodic sound walk `0x20b660` (dialogue window, counted in AI) after the AI pool walk ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 63: 59 unresolved |

## Calls in and out

| Other group | Into Sound | Out of Sound |
|---|---:|---:|
| Maths/CRT/XDK | 0 | 146 |
| Cache/tags/IO/pools/shell | 32 | 66 |
| Players/input/camera/FP | 18 | 37 |
| Objects/units/weapons/vehicles | 27 | 35 |
| UI/HUD | 37 | 5 |
| HaloScript | 25 | 6 |
| AI | 13 | 5 |
| Collision | 0 | 10 |
| Effects | 9 | 5 |
| Others (Render, Game engine, Physics, Network) | 15 | 11 |

**Graph.** 176 pairs in, 326 out. Out is DirectSound and CRT (146), the
cache and datum services, and players (listeners).

## Entry points

71 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x125d60` | `SOUND_LOAD_PUMP` | 15 (players 9, shell 6) | **Graph** |
| `0x188dd0`, `0x1896c0` | | 15, 13 (objects, UI, effects) | **Graph** |
| `0x1895f0` | `SOUND_START_AT_POINT` | 8 | **Graph** |
| `0x189060` | `SOUND_START_ON_OBJECT` | 8 (objects 6) | **Graph** |
| `0x219430` | `SOUND_HISTORY_LAST` | 6 (AI) | **Graph** |
| `0x2afd10`, `0x2afd70` | `MP_LEVEL_NAME` at the second | 6, 4 (UI) | **Graph**; streaming window |
| `0x125a90` | `SOUND_SET_PAUSED` | 3 (UI) | **Graph** |

## Key functions

| Subsystem / anchors | Label | Evidence |
|---|---|---|
| Sound initialisation `0x001253d0` → `0x0021e4b0` → `0x0037d797` | Confirmed | Named source/cache/controller arrays; DirectSoundCreate match, capabilities, distance/rolloff/doppler settings, buffer creation/play. |
| Sound frame service `0x00125b40`; looping `0x0021a0c0`; effects `0x0021d490` | Confirmed | Allocation names, shared sound globals, cache/listener helpers. `snd!` expected-group constant at `0x00188c03` is in an object-related sound path. |
| `0x00128ca0` channel update, `0x00127400` listeners update, `0x0021a250` loop update, `0x00220e00` submix update | Likely | Named points ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x002185d0` `sound_cache_initialize` | Confirmed | Allocation-name xref at `0x004570b0`; common cache constructor `0x0013d170`. |

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e6378` `SOUND_CHANNELS`, `0x4e637c` `SOUND_INSTANCES` | channel and instance arrays | sound 2 each | none (sound: 25, 46) | **Graph** |
| `0x4e6380` `SOUND_GLOBALS` | | sound 11 | network 1 (sound: 68) | **Graph** |
| `0x51ebe4` `SOUND_DRIVER` | | sound 11 | players 2, UI 1 | **Graph** |
| `0x502110` `LOOPING_SOUNDS` | | sound 2 | none | **Graph** |
| `0x51ebd4` | | sound 2 | AI 6, players 5 | **Graph** |
| `0x4ed28c`, `0x4ed288` | dialogue and lines | sound, HaloScript, shell | effects 3, HaloScript 2, objects 2 | **Graph** |

Sound keeps its state to itself: the arrays above have no outside readers.
Inputs only others write: `TAG_ENTRIES` 88, `GLOBALS_TAG` 21, active BSP
12, `GAME_TIME` 10, `PLAYER_GLOBALS` 9, `OBJECTS` 9 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| DirectSound (XDK group) | voices, buffers, 3D parameters | **Confirmed** |
| AI | sound history for perception (`0x219430`) | **Graph** |

## Not verified

- Which dropped sound ranges still have a lifted caller.
