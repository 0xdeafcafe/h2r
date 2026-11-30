# Engine map: Collision

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Collision`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 94 functions, 30 KB; 24 lifted, 66 Rust, 4 dropped (**Graph**) |
| Windows | scenario location and BSP switch `0x11be20`; geometry test `0x11e5e0`; point-to-leaf and cluster portals `0x14a280`; object and world queries `0x168800`; cluster partition `0x1cac00`; BSP `0x1de000`; location wrappers `0x210db0` (H, M, L) |
| Lifecycle slot | 63: `0x210db0` init, `0x210df0` new BSP, `0x210e10` old BSP (**Confirmed** table row) |
| Tick | none directly: every simulation group calls it |
| Indirect sites | 2 |
| Data layouts | [formats.md](formats.md#collision-and-physics-model-layouts) |

## Calls in and out

| Other group | Into Collision | Out of Collision |
|---|---:|---:|
| Objects/units/weapons/vehicles | 80 | 13 |
| AI | 45 | 12 |
| Players/input/camera/FP | 24 | 9 |
| HaloScript | 22 | 0 |
| UI/HUD | 21 | 5 |
| Effects | 19 | 2 |
| Cache/tags/IO/pools/shell | 14 | 16 |
| Maths/CRT/XDK | 12 | 19 |
| Physics/Havok | 10 | 14 |
| Sound | 10 | 0 |
| Others (Render, Game engine, Network, Animation) | 10 | 5 |

**Graph.** 267 pairs in, 95 out: a small leaf service. 66 of its 94
functions have an outside caller.

## Entry points

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0x1697c0` | `SIM_COLLISION_QUERY` | 49 (objects 23, AI 13, players 6) | **Graph** |
| `0x11bed0` | `COLLISION_LOCATION` | 37 (objects 7, sound 7, players 6) | **Graph** |
| `0x1dee80`, `0x1ded60`, `0x1dedb0` | collision list next, reset, push | 21, 8, 7 (HaloScript, objects, AI) | **Graph** |
| `0x14a280` | `COLLISION_POINT_TO_LEAF` | 21 (AI 6, effects 5) | **Graph** |
| `0x11c1b0` | `BSP_SWITCH` (`scenario_switch_structure_bsp`) | 7 (shell) | **Confirmed** (below) |
| `0x168f40` | `COLLISION_POINT_TEST` | 6 | **Graph** |
| `0x11e5e0` | `COLLISION_GEOMETRY_TEST` | 4 | **Graph** |
| `0x16a8e0` | sphere/world contact query | | **Likely** |

Some functions in these windows are not collision: `0x1caed0`
`ANIMATION_RECORDS_INIT`, `0x1cae40` `LIGHT_LIST_REMOVE`, `0x212bc0`
`VARIANT_CHECK` and `0x213380` `HANDLE_CLOSE` sit inside collision-owned
windows and are counted here (**Graph**; window ownership L or M).

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x0011c1b0` `scenario_switch_structure_bsp` | Confirmed | Reads scenario BSP block at `+0x210/+0x214`, stride `0x44`; invokes disposal/init callbacks and loads selected BSP/lightmap. |
| Collision query `0x0016a8e0` | Likely sphere/world contact query | Geometry/planes, radius and contact adjustment math, used by effects; exact API name and argument ABI are unresolved. Collision includes Halo geometry queries as well as Havok. |
| `0x001de6d0` `COLLISION_BSP_SEGMENT`, `0x001de630` `COLLISION_VECTOR_TEST` | Likely | BSP walks. |

## Globals and pools

The BSP switch publishes the scenario's resident roots, so collision is
the second writer (after the cache loader) of the most-read tag pointers.

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e0348` | active BSP | collision 2, shell 1 | render 49, AI 47, objects 14, players 14, physics 13 | **Confirmed** role |
| `0x4e0350` `SCENARIO` | scenario tag | shell 2, collision 1 | AI 88, UI 38, render 32 | **Confirmed** role |
| `0x4e034c` `GLOBALS_TAG` | globals tag | shell 2, collision 1 | UI 35, objects 30, players 29 | **Confirmed** role |
| `0x4e0344` | lightmap | collision 2, shell 1 | render 7, objects 7 | **Confirmed** role |
| `0x4686c4` | | collision 2, shell 1 | AI 20, objects 15, players 12 | **Graph** |
| `0x4f55d4`, `0x4f55d8` | | collision 1, HaloScript 2 | HaloScript 13 and 16 | **Graph** |

## Data handed over

| To | What | Label |
|---|---|---|
| Every simulation group | query results (hit, plane, leaf, cluster) | **Likely** |
| Render, AI, objects | the active BSP and lightmap pointers on a BSP switch | **Confirmed** |

## Not verified

- The exact query ABIs.
