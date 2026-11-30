# Engine map: Objects/units/weapons/vehicles

Status: Reference. Static analysis of the retail XBE; labels and grouping rule in [the index](README.md#evidence-labels).
Group: `Objects/units/weapons/vehicles`.
Measured at: graph database built 2026-11-30 07:19 (`60d64ce0b1`), owner map at `47a6f42a8a` ([the note](../notes/2026-11-30-engine-map-graph.md)).

| | |
|---|---|
| Size | 1,261 functions, 428 KB; 1,027 lifted, 166 Rust, 68 dropped (**Graph**) |
| Windows | object core `0xb6000`; lights `0xc0b00`; units `0xc4000`, `0xe7000`, `0x10dc70`; damage `0xd4de0`; bipeds `0xdc400`; vehicles `0xee900`, vehicle physics `0x205400`; equipment and projectiles `0xf8000`; weapons `0xfda00`; type dispatch `0x108a00`; scenery, items, devices `0x109300`; machines, creatures, crates `0x115000`; models and markers `0x1d5000` (owner map H, M at the unit and model edges) |
| Lifecycle slots | 27 objects (`0xb67c0` init to `0xb6c50`, plus column 8 `0xb6df0`); 28 (`0x109300`); 29 (`0x10a980`); 57 damage (`0xd4de0`, with column 6 `0xd4e60`) (**Confirmed** table rows) |
| Tick | pre-physics walk `0xb6f10`, post-physics `0xb7060`, finalise `0xb7150`, then `LIGHTS_UPDATE` `0xc1400` after the effects phase ([tick order](README.md#inside-one-tick)) |
| Indirect sites | 139: 110 unresolved, 29 vtable (type descriptors) |
| Data layouts | [formats.md](formats.md#object-definitions-and-models) |

## Calls in and out

| Other group | Into Objects | Out of Objects |
|---|---:|---:|
| AI | 510 | 74 |
| Players/input/camera/FP | 209 | 51 |
| HaloScript | 156 | 6 |
| UI/HUD | 130 | 37 |
| Physics/Havok | 127 | 224 |
| Network | 126 | 53 |
| Render front-end | 97 | 84 |
| Maths/CRT/XDK | 64 | 264 |
| Game engine | 50 | 43 |
| Effects | 48 | 53 |
| Sound | 35 | 27 |
| Cache/tags/IO/pools/shell | 30 | 97 |
| Animation | 16 | 182 |
| Collision | 13 | 80 |

**Graph.** The hub: 1,611 pairs in, the most of any game group, from all 14
other groups. Out, it leans on physics (224), animation (182), shell
services and collision.

## Entry points

449 functions have an outside caller (**Graph**).

| Address | Assigned name | Outside callers | Label |
|---|---|---:|---|
| `0xb9dd0` | `OBJECT_WORLD_POSITION` | 101 (AI 63, UI 10, players 7) | **Graph** |
| `0xbadc0` | `OBJECT_GET_TYPED` | 98 (AI 20, players 18, HaloScript 16) | **Likely**: used with allowed-type masks; verify failure and salt checks before overriding |
| `0xb66f0` | | 98 (network 66, physics 13) | **Graph** |
| `0xb8d30` | `SIM_MARKER_TRANSFORMS` | 47 (AI 20) | **Graph** |
| `0xe6900` | | 45 (AI 30) | **Graph**; biped window |
| `0xb8540` | `OBJECT_DELETE` | 39 (AI 17, HaloScript 5) | **Graph** |
| `0xbaf80` | `OBJECT_ROOT` | 37 | **Graph** |
| `0xe68c0` | `BIPED_ACTION` | 27 (AI 17) | **Graph** |
| `0x110ab0` | | 27 (AI 26) | **Graph**; unit seats window |
| `0xb7b40` | `object_new` | 21 | **Confirmed** (below) |
| `0x131ed0`, `0x131e50` | | 19 and 15 (render) | **Graph**; light window `0x131c20` |
| `0xb7360` | `OBJECT_WAKE` | 16 | **Graph** |

## Key functions

| Address / assigned name | Label | Evidence |
|---|---|---|
| `0x000b67c0` `objects_initialize` | Confirmed | Allocates 2,048 twelve-byte object headers and a one-MiB object pool; name references at `0x0045322c`/`0x00453224`; stores `0x004e0300` and `0x004de2ec`. |
| `0x000b7b40` `object_new` | Confirmed | Resolves definition tag, chooses type descriptor at `0x00468630`, allocates datum/body, initialises transform/attachments/vitality/physics, invokes type initialisation, rolls back on failure. Returns salted object ID. |
| `0x000bc280` `object_header_and_body_allocate` | Confirmed | Calls datum allocator and memory-pool allocator, stores body pointer at object-header `+8`, zeros body; rollback deletes header. |
| `0x000badc0` `object_get_with_type_mask` | Likely | Used by player-from-unit and camera/object helpers with allowed-type masks. |
| `0x00108a90` `object_type_new_dispatch` | Confirmed | Called from object_new after common allocation; walks the descriptor ancestry list at `+0x84` and invokes callback `+0x2c`. |
| `0x00108c60` / `0x00108cd0` `object_type_update` / `object_type_post_physics` | Confirmed | Walk the same descriptor ancestry, invoking `+0x40` / `+0x44`; reached through `0x000bc470` / `0x000bc820`. |
| `0x000c4410` / `0x000c6b30` `unit_new` / `unit_update` | Confirmed callback roles | The `unit` descriptor at `0x004679b0` supplies these at `+0x2c` / `+0x40`; biped ancestry includes it. Full behaviours are not audited. |
| `0x000dc540` / `0x000dd360` / `0x000dd990` `biped_new` / `biped_update` / `biped_post_physics` | Confirmed callback roles | The `bipd` descriptor at `0x00467a78` supplies `+0x2c` / `+0x40` / `+0x44`; biped_new calls `0x000de4c0`. |
| `0x000efde0`, `0x000fdfb0`, `0x00104150`, `0x000f8de0` vehicle update, weapon update, weapon fire, projectile update | Likely | Named points ([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md)). |
| `0x000d5de0` damage update, `0x000d7b80` damage instance | Likely | Damage window; slot 57. |

Object headers and variable-size object bodies are separate (**Confirmed**):

- The local common body initialises type at `+0xaa`; type descriptors fan
  out to biped, vehicle, weapon and other behaviours.
- Type slot zero at `0x00468630` points to the biped descriptor. Its
  ancestry list is object (`0x004678e8`, `obje`), unit (`0x004679b0`,
  `unit`), biped (`0x00467a78`, `bipd`), then null.
- The FourCC at descriptor `+4`, short diagnostic name, and actual
  dispatcher offsets establish the callback roles above.
- The unit's player datum is read at `+0x13c` by the Xbox helper.

## Globals and pools

| Global | Role | Writers | Readers outside | Label |
|---|---|---|---|---|
| `0x4e0300` `OBJECTS` | object header array | objects 3 | 1,780 functions in all 15 groups: AI 364, players 92, physics 87, network 66, UI 46, render 38, HaloScript 36 | **Confirmed** role, **Graph** counts |
| `0x4de2ec` | the object memory pool | objects | | **Confirmed** (`objects_initialize`) |
| `0x4e030c` `LIGHTS` | light datums | objects 3 | render 9 | **Graph** |
| `0x4e0328` `DEVICE_GROUPS` | device groups | objects 4 | XDK window 2, HaloScript 1 | **Graph** |
| `0x4e6948` `GAME_GLOBALS` | shared game globals | shell 12, objects 3, network 2, HaloScript 1 | 540 functions | **Graph** |
| `0x4de2f4` | | objects 16, HaloScript 7 | HaloScript 8 | **Graph** |

Writes into an object body go through a pointer the code got from a call
(`object_get`), which the graph does not follow ([graph.md](../../apps/cli/graph.md)),
so these counts are the header array's, not the bodies'. Inputs only others
write: `TAG_ENTRIES` 410, `GAME_TIME` 163, `PHYSICS_COMPONENTS` 48,
`PLAYERS` 34, `GLOBALS_TAG` 30, `SCENARIO` 20 (**Graph**).

## Data handed over

| To | What | Label |
|---|---|---|
| Everyone | object identity, position, basis, markers, through `OBJECTS` and the getters above | **Graph** |
| Physics/Havok | bodies to step, through the component array | **Likely** |
| Animation | channels to sample (182 pairs out) | **Graph** |
| AI | kill, injury and dismount notices (`0x1c95d0`, `0x1c9c80`, `0x1bba20`) | **Likely** |
| Network | entities to replicate (`0xa7870` `SIM_ENROLL_OBJECT`, 53 pairs out) | **Likely** |
| Render front-end | lights in `LIGHTS`, object render state | **Graph** |

## Not verified

- The unit/biped callback behaviours.
- What `0xb66f0` is: 66 network callers suggest a replication-side object accessor (**Guess**).
