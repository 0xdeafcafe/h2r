# Engine map: Physics/Havok

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Physics/Havok`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 1,856 functions, 405 KB; 1,813 lifted, 16 Rust, 27 dropped (**Graph**) |
| Windows | Havok library `0x2d8000` to `0x320560` (H); glue: shape wrappers `0x9b000`, world set-up and step `0x1c25a0`, object bodies `0x1ce000`, biped physics `0x1e5500`, Halo shapes `0x1edd00`, character `0x1f0000`, helpers `0x180000`, per-tick `0x2266a0`, raycast `0x244000`, `0x278000` (H to L) |
| Lifecycle slot | 59: `0x1c25a0` init, `0x1c2600` dispose, `0x1c2670` new map, `0x1c2690` new BSP, `0x1c27a0` old BSP (**Confirmed** table row) |
| Tick | `WORLD_PHYSICS` `0x1c3d30` between the object pre-physics and post-physics walks; `0x2268e0` (glue window) after the object finalise walk ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 1,291: 910 unresolved, 378 vtable, 3 variable. Every agent, shape and motion is a vtable |

## Calls in and out

| Other group | Into Physics/Havok | Out of Physics/Havok |
|---|---:|---:|
| Maths/CRT/XDK | 419 | 161 |
| Objects/units/weapons/vehicles | 224 | 127 |
| Animation | 11 | 62 |
| Game engine | 8 | 61 |
| Network | 19 | 48 |
| Cache/tags/IO/pools/shell | 36 | 39 |
| UI/HUD | 38 | 24 |
| Render front-end | 15 | 25 |
| AI | 22 | 6 |
| Others (Collision, Effects, Players, HaloScript, Sound) | 48 | 44 |

**Graph.** The 419 calls in from Maths/CRT/XDK are thunks above `0x374000`
(21-byte adjustor stubs) landing in Havok's virtual methods, not CRT code
calling physics. Table edges (vtable, `ref`, `indirect`) dwarf the direct
ones: 646 to XDK thunks, 631 from UI-window tables (**Guess**: Havok vtables
in the `0x2b0000` UI window, owner map L).

## Entry points

286 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---|---|
| `0x1c3d30` | `WORLD_PHYSICS` | the game tick | **Confirmed** wrapper |
| `0x3203e0` | | 88 (shell 23, network 15, UI 13, HaloScript 11) | **Graph**; a CRT-like helper below the CRT window start `0x320560`: its group is a **Guess** |
| `0x1c4b00` | `PROJECTILE_COMPONENT_SYNC` | 14 (objects 11) | **Graph** |
| `0x1c3770` | | 9 (objects 7) | **Graph** |
| `0x1efb40` | | 7 (collision 5) | **Graph** |
| `0x1e6980`, `0x1d1c10` | | 5 each (objects) | **Graph** |
| `0x2e6380`, `0x318970`, `0x3192b0`, `0x2d9750` | | 46 to 52 each, all thunks | **Graph** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| Havok world setup `0x001c2d40` → `0x003101c0` | Confirmed | Publishes world pointer `0x0051e9a4`; constructor has Havok version-mismatch diagnostic and hkWorld source-file xref `0x00413978`. Presence of Havok is established; exact product/version is not inferred from the numeric compatibility token. |
| Havok BSP integration `0x001c2910` | Confirmed | Diagnostic at `0x004558f0` describes building BSP physics; reads active BSP and creates collision representation. |
| Physics step `0x001c3d30` → `0x00311100` | Confirmed wrapper; likely inner step identity | Called between object phases; reads tick delta and world pointer, manages x87/MXCSR, invokes Havok and collision callbacks. |
| `0x001c2b10` `HAVOK_CHECKPOINT_BRACKET` | Likely | Brackets the step for saves. |
| `0x0031c940` `HAVOK_SOLVER`, `0x002eeb40` `HAVOK_CONVEX_PROCESS`, `0x002e0350` `HAVOK_BROADPHASE_BATCH` | Likely | Library stages named by [havok-runtime.md](../../rewrites/sim-havok/havok-runtime.md). |
| `0x002ff8b0`, `0x003009e0` MOPP box and ray walks | Likely | Called by collision. |

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x51e9a4` `HAVOK_WORLD` | the Havok world | physics 2 | objects 3 | **Confirmed** role, **Graph** counts |
| `0x51e9b8` `PHYSICS_COMPONENTS` | per-object physics components | physics 3 | objects 48, UI 7, AI 6, animation 5, game engine 3 | **Graph** |
| `0x480118` | read by 264 Havok functions | one XDK-window function | | **Graph**; a library singleton is a **Guess** |
| `0x51ebfc`, `0x51ec00` | | physics 2, shell 2 | objects 5 | **Graph** |

Inputs only others write: `OBJECTS` 87, `TAG_ENTRIES` 41, `GAME_TIME` 27,
active BSP 13, `GAME_ENGINE` 9, `SCENARIO` 9 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Objects | integrated transforms and contacts through the component array `0x51e9b8` and the step's callbacks | **Likely** |
| Animation | 62 pairs out: pose reads for ragdoll and character bodies (`0x279740` alone has 44 physics callers) | **Graph** |
| Network | 48 pairs out | **Graph**; meaning not traced |

## Not verified

- The glue windows marked L, and whether `0x3203e0` and its neighbours are CRT.
- Which Havok classes the maps construct.
