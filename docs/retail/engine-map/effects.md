# Engine map: Effects

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Effects` (effects, particles, decals, contrails, the function evaluator).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 295 functions, 94 KB; 250 lifted, 28 Rust, 17 dropped (**Graph**) |
| Windows | function evaluator `0x13b390` (H); effects and particle inputs `0x173000` (H); attached looping effects `0x17b7b0` (L); periodic functions `0x17c900` (M); frame update `0x17cc60` (L); decals `0x17d220` (M); particle rendering `0x23e000` (M); particles `0x246000` (H) |
| Lifecycle slots | 37 decals (`0x17d220`, with column 7 `0x17d5e0`); 39 (`0x17b7b0`); 40 (`0x175b50`). The shared no-op `0x175f40`, which fills 20 init slots and 38 dispose slots, sits in this window (**Confirmed** table rows) |
| Tick | `0x176e40` (effects phase) after the save update `0x2268e0` and before `LIGHTS_UPDATE`; the frame update `0x137ed0` calls `0x17bc40`, `0x17d690`, `0x176f60` once per frame ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 50: 41 unresolved, 9 vtable |
| Data layouts | [formats.md](formats.md#effects-effects-events-parts-particle-systems) |

## Calls in and out

| Other group | Into Effects | Out of Effects |
|---|---:|---:|
| Objects/units/weapons/vehicles | 53 | 48 |
| UI/HUD | 45 | 29 |
| Maths/CRT/XDK | 44 | 47 |
| Render front-end | 42 | 42 |
| Cache/tags/IO/pools/shell | 9 | 77 |
| Game engine | 16 | 53 |
| Players/input/camera/FP | 16 | 36 |
| Collision | 2 | 19 |
| Network | 0 | 17 |
| Physics/Havok | 12 | 12 |
| Others (Sound, AI, HaloScript) | 9 | 10 |

**Graph.** The 53 calls out to game engine and its writes to
`GAME_ENGINE`, `CTF_ASSAULT_GLOBALS` and the announcer queue (below) mean the
`0x173000` window also holds game-engine code (**Guess**: the window's edges
are not traced).

## Entry points

87 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x175f40` | shared lifecycle no-op | 43 (XDK thunks 40) | **Confirmed** no-op role |
| `0x13b390` | `FUNCTION_EVALUATE` | 18 (render 7, UI 4) | **Likely** ([formats.md](formats.md#effects-function-evaluator)) |
| `0x176780` | | 13 (objects 11) | **Graph** |
| `0x175fa0` | | 11 | **Graph** |
| `0x17ca10`, `0x17c900` | periodic functions | 9 and 4 | **Graph** |
| `0x173ba0` | particle property evaluator | 8 (render 4, UI 4) | **Likely** |
| `0x13bc00`, `0x13bb90` | | 8 and 7 (render) | **Graph** |
| `0x246cd0` | particle property sampler | 6 | **Likely** |
| `0x177260` | `EFFECT_RESTART` | 4 | **Graph** |
| `0x17bbd0` | `ATTACHMENT_UPDATE` | 3 (objects) | **Graph** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x001792b0` `EFFECT_UPDATE` | Likely | Effect walk; steps emitters through `0x179020`. |
| `0x0017a8a0` `EFFECT_PART_CREATE` | Likely | Part spawner, hooked by name in `guest_layout::points`. |
| `0x0017e670` `DECAL_CREATE` | Likely | Decal window. |
| `0x00247140` `PARTICLE_SYSTEM_UPDATE` | Likely | Particle window. |
| `0x0023ed30` `PARTICLE_EMIT`, `0x00224550` `PARTICLE_EVALUATE` | Likely | Particle render-side entries. |

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e9ae8` `GAME_ENGINE` | game engine globals | game engine 16, UI 8, effects 2, network 2, players 1 | game engine 111, UI 42 | **Graph** |
| `0x51ec80` `CTF_ASSAULT_GLOBALS` | | effects 9 | physics 4, UI 1 | **Graph** |
| `0x502350` to `0x5023ec` announcer queue | | effects | effects | **Graph** |
| `0x4ea940` to `0x4ea950` | | effects 4 to 5 | render, UI, physics | **Graph** |
| `0x407488` | | render 25, XDK 6, effects 1 | XDK 103, render 74 | **Graph** |

Inputs only others write: `TAG_ENTRIES` 51, `GAME_GLOBALS` 43, `OBJECTS`
28, `PLAYERS` 25, `GAME_TIME` 17 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Render front-end | particles, decals and contrails to draw; function values for shaders | **Likely** |
| Objects | attached effects and function values | **Graph** |
| UI/HUD, game engine | announcer and mode state from the mixed window | **Graph** |

## Not verified

- Where the effects windows end and game-engine code starts inside `0x173000` to `0x17b7b0`.
