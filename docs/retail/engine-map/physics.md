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
| `0x0031c940` `HAVOK_SOLVER`, `0x002eeb40` `HAVOK_CONVEX_PROCESS`, `0x002e0350` `HAVOK_BROADPHASE_BATCH` | Likely | Library stages named by [havok-runtime.md](../../engine/sim-havok/havok-runtime.md). |
| `0x002ff8b0`, `0x003009e0` MOPP box and ray walks | Likely | Called by collision. |
| `0x001822f0` cast collector | Confirmed body; Likely a vehicle's wheels | [Below](#the-cast-collector-0x001822f0). |

## Readers of a level key

A child of the level's shape has a key whose type is `key >> 29`
([MOPP keys](../../formats/mopp/mopp.md#keys)). The getter `0x001ef950`
passes the key to the polygon builder as the tail, the shape's `+0x08`, for
type 1 (`0x001ef98e`) and type 5 (`0x001efa77`); a collision model's own
getter `0x001ee4d0` passes 0
([havok-structure.md](../../engine/sim-havok/havok-structure.md#who-builds-a-polygon)).
A contact keeps the other body's key at `+0x04` (`0x001c55b0`, stored by
`0x001cf400`). These are the sites that decode a key's type, found by
searching the image for a shift by 29 and a mask of `0xe0000000` and read
with `h2 disasm`. A reader that tells the type another way is not in the
table.

| Site | Key from | Decode | Label |
|---|---|---|---|
| `0x001ef3e8`, the filter `0x001ef3e0` | edx | a jump table for types 1 to 5 | **Confirmed** |
| `0x001ef972`, the getter `0x001ef950` | the stack | 1 a structure surface's polygon; 2 an instance's shape; 5 an instance surface's polygon; any other `0x001ef070` | **Confirmed** |
| `0x001ef701`, the key walk | the stack | 1 the next surface; 2 an instance | **Confirmed** for the type tests; the walk is not read |
| `0x001ee601`, in the level shape's code | a key array | a test for type 2 (`0x40000000`, `0x001ee607`) | **Confirmed** for the test |
| `0x001ef0fc`, in `0x001ef070` | the stack | a test for type 4 (`0x80000000`, `0x001ef102`) | **Confirmed** for the test |
| `0x001ee86c`, `0x001eea9c`, by their addresses in the oriented query `0x001ee820` and the box query `0x001eea50` | | a mask of the type bits | **Guess**: found by the search, not read |
| `0x001cf45c`, the contact fill `0x001cf400` | a stack word, the contact's `+0x04` | 3 and 4 index the table `[0x0051e9cc]` by the low half for the contact's body; any other type has none (-1) | **Confirmed** |
| `0x001824e9`, the cast collector `0x001822f0` | the polygon's tail | 0 none; 1 a structure surface; any other type an instance's surface | **Confirmed** |
| `0x001da5b2`, `0x001da550` | the contact's `+0x04` | 1 a structure surface; any other type an instance's surface; either way the surface's byte `+5` | **Confirmed** |

The two that decode "any other type" as an instance's surface read, with no
bound: the instance row `key & 0xffff` (`0x58` bytes, `[[0x004e0348]+0x144]`),
its definition (the half at `+0x34`, `0xc8` bytes, `[[0x004e0348]+0x13c]`),
the definition's surface table (`+0x9c`, 8 bytes a row) and the surface
`key >> 16 & 0x1fff`. Type 1 reads the row `key & 0xffff` of
`[[0x004e0340]+0x2c]`.

`0x001da550` (eax an object, ecx a contact's index, esi a `0x94`-byte record
out) has one direct call, from `0x001d9b9a` in `0x001d96d0`, for a contact
whose flags byte `+0x44` has `0x08` and whose float `+0x38` is above
`[0x0045dd30]` (**Confirmed**). The flags byte is the polygon's `+0x1a`, the
surface's flags, and the contact's `+0x0c` the polygon's surface word
`+0x10` (**Likely**: read from the contact callback's port,
`sim_havok::halo::callback`, which is tested against the lifted callback,
not from the instructions). `0x08` is the breakable flag (**Likely**: the
filter `0x001ef3e0` tests the same bit of a surface and reads its byte `+5`
as the breakable surface, `ray::callbacks::level_key`). The
first loop of `0x001d87b0` reads the contact's `+0x0c` as a row of
`[[0x004e0340]+0x2c]` for a contact whose flags have `0x20` (**Likely**: from
the port's `object_contacts::gather`).

## The cast collector `0x001822f0`

Thiscall, one stack word (a contact point between two bodies), `ret 4`.
Read with `h2 disasm`; every row is **Confirmed** unless it says otherwise.
The fault of lab job 0159 came from here at a Warthog's spawn, on record 3
of the collector, which makes it a vehicle's wheels (**Likely**).

| Thing | Fields |
|---|---|
| The event | `+0x00` the position, `+0x0c` a distance, `+0x10` the normal, `+0x20` body A, `+0x24` body B |
| A body | `+0x00` the shape, `+0x04` its key, `+0x08` the motion (translation at `+0x50`), `+0x0c` the parent body |
| The collector | `+0x08` the records, `+0x0c` the least normal `z`, `+0x10` the record count, `+0x14` an object to skip (-1 none) |
| A record (`0x3c` bytes) | `+0x00` hit byte, `+0x04` distance, `+0x08` material (half), `+0x0c` position, `+0x18` normal, `+0x24` and `+0x28` the hit object's properties `0x2001` and `0x2002` (-1 for a polygon), `+0x2c` and `+0x30` the surface's animated offset (`0x00181db0`) |

```mermaid
flowchart TD
    E[event] --> R{"B's root: type 1 with an owner?"}
    R -- no --> X[return]
    R -- yes --> A{"A's shape type 4, its record in range and farther than the hit?"}
    A -- no --> X
    A -- yes --> P{"B's shape type 0x18?"}
    P -- no --> O["0x182776: material by 0x182b90, the owner's properties"]
    P -- yes --> T{"the tail, +0x08"}
    T -- 0 --> M
    T -- type 1 --> S["0x182641: structure surface (low half): its plane, flag 0x20 and material half"]
    T -- other --> I["0x1824ff: instance (low half), surface (bits 16 to 28): its plane, turned by the instance"]
    S --> F{"A's translation in front of the plane?"}
    I --> F
    F -- yes --> M["0x1826d8: material by 0x1ee410"]
    F -- no --> D["material by 0x1ee410, then return"]
    O --> K
    M --> K{"the event's normal z above the least?"}
    K -- no --> X
    K -- yes --> W["0x182705: record the hit"]
```

| Step | Address | What |
|---|---|---|
| B's root | `0x00182311` to `0x0018232f` | Up the parents; the root's `+0x18` is 1 and its `+0x20` (the owner) is not null, or the call returns. The owner's property `0x2001` is the hit object (`0x00182335` to `0x00182427`). |
| B's shape | `0x00182367` to `0x001823a8` | With a hit object other than -1, a shape that is not type `0x18` and whose `+0x08` is neither 0 nor 1 to 16 has a pointer there; a byte other than `0xff` at its `+0x1e` returns. |
| A | `0x001823ae` to `0x00182436` | A's shape is type 4, and the hit object is not the collector's `+0x14`. The record index is A's key, plus `8 * (n - 1)` when A's parent's shape is type 9 with `n` at `+0x08` and B's shape's `+0x08` is 1 to 16. It is within the count. |
| Distance | `0x0018243c` to `0x001824ab` | The event's `+0x0c` plus A's shape's radius (`+0x0c`); the record's `+0x04` is greater, or the call returns. |
| The polygon's tail | `0x001824c5` to `0x001824f9` | B's shape of type `0x18`: the tail is 0 (`0x001826d8`), type 1 (`0x00182641`) or any other type (`0x001824ff`). |
| Type 1 | `0x00182641` to `0x001826d1` | The surface row `tail & 0xffff` of `[[0x004e0340]+0x2c]`; its plane (`0x0014a300`, the BSP `[0x004e0340]`, the row's half `+0` the plane); when the row's byte `+4` has `0x20`, `0x00181db0` (the row's half `+6`) fills the record's `+0x30` and its answer is the byte `+0x2c`. A's translation against the plane: above `[0x0045dbd8]` (zero) the plane's normal goes to the record's `+0x18`, else the hit is not kept. |
| Any other type | `0x001824ff` to `0x0018263c` | The instance and surface as [above](#readers-of-a-level-key); the plane (`0x0014a300`, the definition's `+0x70`, the surface row's half `+0`) turned by the instance's basis (`+0x04`), its distance scaled (`+0x00`) and moved (`+0x28`); the same test. No flag is read. |
| Material | `0x001826d8` to `0x001826e9` | `0x001ee410` (edx the polygon, eax the out) to the record's half `+0x08`, kept or not. Owner `+0x1c` of -1: the id half `+8` of row `+0x18` (20 bytes a row) of `[[0x004e0348]+0x10]`, or `[0x0054e898]` for row `0xffff`. Another owner: the id half `+0x10` of that row of the owner tag's table (`+0x5c`). |
| Not a polygon | `0x00182776` to `0x001827c6` | `0x00182b90` (the shape, eax the root's owner) writes the material; with an owner, its properties `0x2001` and `0x2002`. |
| Keep | `0x001826ee` to `0x00182768` | The hit is kept and the event's normal `z` (`+0x18`) is above the collector's `+0x0c`: hit byte 1, the event's position and normal (over the plane's), the distance and the two properties. |

So a polygon's tail gives the collector a side test against the surface's
plane and, for type 1, the animated offset. The ground normal of a kept hit
is the event's, and the material is the polygon's own. No leaf or cluster is
read.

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
