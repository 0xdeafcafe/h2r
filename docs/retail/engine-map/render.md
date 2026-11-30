# Engine map: Render front-end

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Render front-end` (the rasterizer, views, scene passes, geometry submission, present; the D3D8 library is in [Maths/CRT/XDK](xdk.md)).
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 769 functions, 300 KB; 452 lifted, 108 Rust, 209 dropped (**Graph**) |
| Windows | rasterizer, passes, scene `0x12000` to `0x52000` (H); below objects `0xa8000` (L); visibility and structure `0x12e900` (M); `0x131ff0` (M); `0x183e40` (L); the frame `0x223240` (H) |
| Lifecycle slots | 14 (`0x131ff0`); 31 rasterizer (`0x12560` init, `0x141c0` dispose, `0x22590` new map, `0x226c0` old map, `0x226a0` new BSP, `0x226b0` old BSP); 32 object render cache (`0x2b4a0`, `0x2b5c0`, `0x2b540`, `0x2b5a0`); 34 (`0x183e40`); 64 (`0x134d90`) (**Confirmed** table rows) |
| Frame | `RENDER_FRAME` `0x223240` after the cameras and controller feedback, before sound ([main loop](README.md#frame-phases-in-observed-call-order)) |
| Indirect sites | 62: 49 unresolved, 11 vtable |
| Data layouts | [formats.md](formats.md#shader-instance-setup) |

```mermaid
flowchart LR
  F[0x223240 render frame] --> N[0x68290 network]
  F --> GV[0x2234e0 game views] --> RV[0x2b5d0 render views] --> V[0x2b790 game view] --> P[0x2bcd0 scene passes]
  V --> UI[0x147af1 UI layers]
  F --> OV[0x2232a0 outside view] --> UI
  F --> C[0x12b2e0] --> PR[0x13f10 present] --> SW[0x3f9d00 D3D Swap]
```

## Calls in and out

| Other group | Into Render | Out of Render |
|---|---:|---:|
| Maths/CRT/XDK | 56 | 862 |
| UI/HUD | 251 | 14 |
| Network | 119 | 26 |
| Objects/units/weapons/vehicles | 84 | 97 |
| Cache/tags/IO/pools/shell | 48 | 104 |
| Effects | 42 | 42 |
| Players/input/camera/FP | 50 | 27 |
| HaloScript | 40 | 0 |
| Game engine | 31 | 22 |
| AI | 31 | 0 |
| Physics/Havok | 25 | 15 |
| Others (Sound, Collision) | 7 | 12 |

**Graph.** 862 pairs out to the XDK group are D3D: render state setters,
push-buffer space (`D3D_MakeRequestedSpace` `0x3faae0`), shader and constant
loads. At least 16 of the 119 calls in from the network land on network
entity code in this group's `0xb5270` to `0xb6000` window
([network.md](network.md#key-functions)); the rest reach shared helpers in
the render windows.

## Entry points

223 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x20670` | | 83 (UI 66) | **Graph**; text and screen drawing area (`STRING_DRAW` is `0x1f070`) |
| `0xb58c0` | entity update | 78 (objects 23, game engine 16, UI 14) | **Graph**; network code by role (**Guess**) |
| `0x318d0` | | 36 (UI 32) | **Graph** |
| `0xb5a70` | `SIM_EVENT_GENERATE` | 25 (network) | **Graph** |
| `0x259a0`, `0x259d0` | | 18, 16 (AI, objects) | **Graph**; maths helpers in the render window (**Guess**) |
| `0x137320`, `0x1373c0`, `0x136970` | | 16, 14, 11 (shell, players, network, HaloScript) | **Graph** |
| `0x131bb0` | | 14 (objects, UI, effects) | **Graph** |

Most-called named functions (all callers, **Graph**): `LIGHT_RESTORE_TARGET`
`0x14bc0` (53), `VERTEX_PROGRAM_COMMIT` `0x1c710` (49),
`STAGE_TEXTURES_COMMIT` `0x1cf50` (42), `VERTEX_PROGRAM_LOAD` `0x1c590`
(41), `LAYER_SETUP` `0x16b10` (28).

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x00012560` `rasterizer_initialize` | Confirmed | Creates normal device through `0x000128c0`, sets render states/palettes, creates resources and geometry/texture caches. |
| `0x00012490` / `0x000128c0` `boot_device_create` / `game_device_create` | Confirmed | Two direct calls into SDK creation, at `0x00012526` and `0x000129cd` respectively. |
| `0x00223240` `render_frame_and_present` | Confirmed | Chooses `0x002234e0` when game/BSP state is ready, otherwise `0x002232a0`; then presents when resource-cache counters allow. |
| `0x002234e0` `render_game_views` | Confirmed | Builds per-player/cinematic viewport and camera records; invokes `0x0002b5d0`. |
| `0x0002b5d0` `render_views` | Confirmed | Begin-frame setup, loops view records, selects game-view `0x0002b790` or alternate view, ends drawing. |
| `0x0002b790` / `0x0002ba10` `render_game_view` / `render_view_scene` | Likely | Camera/player preparation, render-state setup, scene passes, then UI composition `0x00147af1`. |
| `0x00013680` / `0x0002bcd0` `select_scene_passes` / `render_scene_passes` | Likely | Repeated scene-pass dispatch with render-target/state changes; exact pass taxonomy is not recovered. |
| `0x00041040` `submit_structure_or_model_geometry` | Likely | Branches between active BSP cluster/instance records and render-model tag geometry, then shader/material and vertex/index submission callbacks. Strong choke point for separating asset interpretation from D3D. |
| `0x0003d270` `object_render_cache_initialize` | Confirmed | Cached-object-render-state diagnostic xref at `0x004508c0`, data-array initialisation. |
| `0x0002f800` | Likely | Render camera from observer camera (FOV `+0x4c` to `+0x28`, split-screen factors). |
| `0x00013f10` `rasterizer_present` | Confirmed | Optional readback path, backbuffer scaling, SDK Swap at callsite `0x000140fc`, TV settings, frame counter. |

Structure rendering is distributed: `0x00041040` consumes active BSP fields
including cluster/instance metadata, while `0x0003c3c0` handles another
structure-specific block. Object rendering shares material/geometry
submission; there is no confirmed single `render_objects` wrapper. Follow
object-render cache pointer `0x00509434` and scene submissions instead of
calling every low-address renderer routine a BSP renderer. `mode`, `bitm`,
shader families, `sbsp` and `ltmp` are relevant asset classes; their role
does not prove a literal FourCC test exists in each path.

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x407488`, `0x407490`, `0x4076d4` | written by 25, 46 and 17 render functions | render, XDK | XDK 103, 23, 7 | **Graph**; D3D device state is a **Guess** |
| `0x408648` | | render 1, XDK 1 | XDK 83 | **Graph** |
| `0x4b9ed8` | | render 2 | UI 21, game engine 5 | **Graph** |
| `0x509434` | object render cache | render | | **Confirmed** role |
| `0x4b9ed0` `PIXEL_SCALE` | | none recorded | render 5 | **Graph** |

Render writes 780 globals, 95 read outside. Inputs only others write:
`TAG_ENTRIES` 123, active BSP 49, `OBJECTS` 38, `SCENARIO` 32,
`GAME_TIME` 9, `CINEMATIC_GLOBALS` 9, `LIGHTS` 9 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| D3D (XDK group) | render state, shaders, push-buffer commands, Swap | **Confirmed** |
| UI/HUD | the composition point `0x147af1` inside each view | **Confirmed** |

The D3D boundary is more than CreateDevice and Swap. State setters,
resource methods and GPU push-buffer work are linked/inlined into engine
code. The D3D section has 237 analyser starts and 57,105 decoded code
bytes; the section's virtual size is 78,948 bytes, including data/tails.
[LTCG and boundary design](../../recompiler/README.md)

## Not verified

- The names of individual render passes.
- Whether `0xb5270` to `0xb6000` and `0x259a0` belong here.
