# Engine map: Animation

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Animation`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 233 functions, 111 KB; 66 lifted, 98 Rust, 69 dropped (**Graph**) |
| Windows | manager and channels `0x1c6000`; object animation state `0x1cb000`; graph `0x1da000`; sampling and codecs `0x279000` to `0x28d000` (all owner map H) |
| Lifecycle | no slot of its own; the animation cache is set up by bootstrap `0x123180` (shell group) |
| Tick | no direct game-tick call: reached from the object walks, first person and physics |
| Indirect sites | 280: 276 variable (the codec table), 3 unresolved, 1 table |
| Data layouts | [formats.md](formats.md#animation-graphs-jmad-and-animation-decompression) |

## Calls in and out

| Other group | Into Animation | Out of Animation |
|---|---:|---:|
| Objects/units/weapons/vehicles | 182 | 16 |
| Physics/Havok | 62 | 11 |
| Players/input/camera/FP | 38 | 0 |
| Maths/CRT/XDK | 17 | 12 |
| Cache/tags/IO/pools/shell | 4 | 9 |
| AI | 2 | 5 |
| Others (UI, Collision, HaloScript) | 7 | 5 |

**Graph.** A service group: 312 pairs in, 58 out. It is called for poses
and clips; it calls back only for cache, allocation and event consumers.

## Entry points

101 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---|---|
| `0x279740` | | 60 (physics 44, XDK thunks 8, objects 6) | **Graph**; sampling window |
| `0x1daea0` | graph clip lookup | 15 (objects 13) | **Graph** |
| `0x1cb0d0`, `0x1cb0a0` | | 11 and 7 | **Graph** |
| `0x1cd070` | `ANIMATION_INSTALL` (transition install) | 9 (objects 8, players 1) | **Likely** |
| `0x1c6560`, `0x1c6470`, `0x1c6440` | manager | 7 to 9 (objects) | **Graph** |
| `0x1dbc80`, `0x1dd560` | action and overlay search | 6 and more | **Likely** |
| `0x1dd9d0` | `SIM_GRAPH_RESOLVE` (clip preload) | 15 callers in all | **Likely** |
| `0x1237e0` | `ANIMATION_RESOURCE_GET` (shell window) | | **Likely** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x001dd1c0` `ANIM_GRAPH_MATRICES` | Likely | Node matrices from the graph ([animation-manager.md](../../rewrites/sim-anim/animation-manager.md)). |
| `0x002798a0` `SIM_ANIMATION_STREAM` | Likely | Sampling entry. |
| `0x0028c470`, `0x0028c530`, `0x0028c790`, `0x0028c960`, `0x0028cb70` | Confirmed | Codec bodies reached through the codec table ([formats.md](formats.md#evaluation-and-the-codec-table)). |
| `0x00280ac0` `ANIM_ADDITIVE_NODES` | Likely | Additive overlays. |
| `0x001c7450` event dispatch | Likely | Calls object, sound, effect and first-person event consumers. |

## Globals and pools

Animation writes 73 globals; 7 are read outside, all by AI: the block
`0x504464` to `0x5044c0` (Animation up to 71 writers, AI 3 to 10 readers;
**Graph**, meaning not traced). Inputs only others write: `TAG_ENTRIES` 64,
`OBJECTS` 10, `PHYSICS_COMPONENTS` 5, `GAME_TIME` 5 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Objects, first person | node matrices and pose for a channel | **Likely** |
| Physics/Havok | sampled poses for physics bodies (`0x279740`) | **Graph** |
| Sound, effects, objects | animation events through the dispatcher | **Likely** |

## Not verified

- What the `0x504464` block holds and why AI reads it.
