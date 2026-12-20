# The Havok structure polygon: the level's child shapes

Status: Partly built. The polygon builder `0x001edd00`, which every child-shape getter of the structure's containers calls, is Rust whole: its lifted body is pruned and every call is answered. The per-structure polygon cache (`StructureGeo`) and the MOPP through phase 2's decode wait for the narrowphase slices that read them.
Code: `crates/engine/sim-havok/src/structure.rs` (`build_in`, `Refusal`), `crates/engine/engine/src/sim_physics/structure_polygon.rs` (the entry: `capture`, `answer`, `entry`), `crates/engine/sim-bridge/src/sim_physics.rs` (its install). Tests: `crates/engine/engine/tests/sim_havok_differential.rs` (seeded surfaces, the entry, the cases retail defines, the cases it does not, the disc sweep) and the unit tests in `structure.rs`.
Always installed: the physics entries have no switch.

A level's collision is a MOPP tree whose keys of type 1 name collision
BSP surfaces. A pair's child agent asks the container for the key's
shape, and the container builds a convex polygon from the surface's
edge ring into a buffer the caller owns. Slice 4 of
[sim-rewrite-havok.md](sim-rewrite-havok.md) ports that builder
bit-exact; the agents that call it stay guest until slices 5 and 6.

Evidence: as [havok-step.md](havok-step.md) (**E** read with `h2 disasm`
and a scan of the XBE, **Code**, **S** supposed).

## Who builds a polygon

| Caller | Container | Builder arguments |
|---|---|---|
| `0x001ee4d0`, `vt[+0x34]` (get child shape: key, buffer; `ret 8`) of the collection vtable `0x00456194` | `[this+0x0c]` the BSP, `[this+0x30]` the owner | transform none, flag 0, the key as the surface, tail 0 |
| `0x001ee500` (eax the container, ecx the buffer, edx the tail, edi the transform; `ret 4`), from `0x001efa79` | as above | flag 0 |
| `0x001ef99b` | `[0x004e0340]`, the structure BSP | flag from edx, owner `-1`, tail from esi, transform none |

The collection's other virtuals are the child count `0x001ee470`
(`vt[+0x28]`) and the key walk `0x001ee490`/`0x001ee4a0`. A null buffer
returns 0 without a build. **E**

These three are the builder's only callers in the XBE (a scan for
`call`/`jmp rel32` to `0x001edd00`; no data word holds it). All three are
lifted: `0x001ee4d0` is reached through the collection vtable's word at
`0x004561c8`, `0x001ee500` from the level getter's type 5 path, and the
level getter `0x001ef950` (`vt[+0x34]` of the level vtable, word at
`0x0045612c`) runs its lifted body on a retail map for keys other than
type 6 (`HAVOK_LEVEL_CHILD`, below). Each returns the builder's eax to its
own caller. The Rust callers are the ray's level callbacks
(`sim_collision_bridge::mopp::ray::callbacks`, `structure::build` on a
journal). **E**

## The builder

`0x001edd00`: ecx the shape buffer, edi the transform or 0, five stack
words (BSP, flag byte, owner, surface, tail), `ret 0x14`; eax is the
shape. ebx, ebp and esi are saved; edx is the tail at the return. **E**

```mermaid
flowchart LR
    H[header: vtable 0x004560b8, refs 1, radius, surface, owner, flag] --> R[record = BSP+0x2c block + 8 surface]
    R --> E[edge = record half +2]
    E --> S{edge's right surface == surface?}
    S -- yes --> B[end vertex, reverse edge]
    S -- no --> A[start vertex, forward edge]
    A --> V[vertex at +0x20 + 16 count, w = 0x3f000000 or count]
    B --> V
    V --> N{next == first edge?}
    N -- no --> S
    N -- yes --> T[material half +6, flags byte +4, tail]
```

| Shape field | Value |
|---|---|
| `+0x00` | `0x004560b8`, the convex polygon vtable (type `0x18`) |
| `+0x06` (half) | 1 |
| `+0x08` | 0, then the tail at the end |
| `+0x0c` | the word at `0x0047f068` |
| `+0x10` | the surface argument |
| `+0x14` | the vertex count |
| `+0x18` (half), `+0x1a`, `+0x1b` | the surface record's half `+6`, its byte `+4`, the flag argument |
| `+0x1c` | the owner argument |
| `+0x20 + 16 i` | vertex `i`: `x, y, z` as stored (or transformed), `w` the feature ID `0x3f000000 or i` |

- The edge's right surface (`+0x0a`) is sign-extended before it is
  compared with the 32-bit surface argument; a match takes the end vertex
  (`+0x02`) and the reverse edge (`+0x06`), else the start (`+0x00`) and
  the forward edge (`+0x04`). The ring ends when the next edge is the
  record's first edge.
- With a transform, each vertex is scaled unless `ucomiss` finds the scale
  equal to `1.0` (`0x0045dbc0`), then rotated by the basis at `+0x04`
  (by input axis, `z` term first) and translated by `+0x28`, all scalar
  SSE under the MXCSR. Without one the words are copied, NaN payloads
  included.
- The builder bounds nothing: a ring longer than the buffer overruns it.

## The builder's entry

`HAVOK_STRUCTURE_POLYGON` is one `replaces_guest` implement
(`sim-bridge/src/sim_physics.rs`), so the lifted body leaves the lift and
every call, from the three lifted callers above, is answered by
`engine::sim_physics::structure_polygon::entry`:

```
entry ──► capture: build_in on a journal (reads see its own stores)
            │ ok, stores plain RAM, no aliasing ──► apply: shape, eax ecx edx, esp, MXCSR flags
            │ ok, two stores share physical bytes ──► build_in again straight on the guest, in order
            └ refused (below) ──► empty shape at ecx, eax = ecx, esp popped, gap logged once
```

`sim_havok::structure::build_in` makes every access at retail's address
and width, so an unaligned shape or record is written as retail's
unaligned stores write it, and a ring longer than the caller's buffer
overwrites what follows it. A transform runs under the call's MXCSR,
which collects the flags its arithmetic raises; an exception that is
unmasked but not raised changes nothing.

Retail has no defined answer in five cases. Each refuses before anything
is written (`structure::Refusal`), and the entry answers the empty shape
(vtable `0x00456134`, one reference, `+0x08` 0: what the level getter
gives a rejected key, which every caller hands on through eax):

| Refusal | When | Retail |
|---|---|---|
| `fault` | a word the builder reads is unmapped, or a stack argument is | its load page-faults |
| `ring` | the ring does not close within 65,536 edges (the next edge is a function of the edge, and an edge index is a half-word) | the loop never ends, storing up through memory until a store faults |
| `float` | a transform raises an exception the MXCSR leaves unmasked | `#XM` |
| `unwritable` | a store lands outside plain writable memory | its store page-faults |
| `frame` | a store lands in the builder's frame (`esp - 0x18` to the end of its arguments: saved registers, return address, the arguments it reads back each edge) | it returns through, or walks on, the words the shape overwrote |

An unreadable return address is the guest's own fault (`GuestFault`), as
retail's `ret` would be. Nothing goes back to lifted code.

The disc sweep `every_disc_surface_polygon_matches_the_lifted_builder`
(`#[ignore]`, `H2_DISC` and `H2_XBE`) builds every surface of every
collision BSP of every map, structure and object tags, as `0x001ee4d0`
does, and compares the shape with the lifted builder's.

## Live hull faces

The live instances' hulls ([collision-queries.md](../sim-collision/collision-queries.md#extra-hulls))
stand under Havok bodies as well: a biped or a vehicle rests on a hull
face as it rests on a level surface. Nothing is added to the level's MOPP.
Two of the level shape's entries answer for the faces, and only while one
is held (`sim_collision::live_faces::any`).

```
 body's box ──► 0x1eea50 box query ──► MOPP walk ──► keys (types 1 to 5)
                                                        │
                        0x1eece0 filter pass  ◄─────────┘
                        keeps what 0x1ef3e0 keeps, then appends
                        the keys of the faces the box meets (type 6)
                                                        │
 agent ──► 0x1ef950 child(key) ──► type 6: the face's polygon
                                   other:  the lifted getter
```

| Entry | Point | With a face held | Code |
|---|---|---|---|
| The key filter pass `0x001eece0` | `HAVOK_LEVEL_KEYS` | Keeps the keys retail's filter `0x001ef3e0` keeps, in order (`ray::callbacks::level_key`), then, called from the box query (return `0x001eea78`), appends `live_faces::overlapping`'s keys for the query box: hull faces, then the patch triangles under it | `sim_collision_bridge::mopp::live_keys` |
| The child getter `0x001ef950` | `HAVOK_LEVEL_CHILD` | A type 6 key that names a held face or a live patch triangle is written as the polygon `0x001edd00` writes (`structure::build_live`: flag 1, owner -1, the key as the surface word, no tail); a stale one is the empty shape; any other key runs the lifted getter | `sim_collision_bridge::mopp::live_child` |

On a wide map (a level installed with its collidables,
[wide-geometry.md](../wide-geometry.md#physics-keys)) both entries answer
every key whatever is held, and neither runs its lifted body: the pass
keeps type 7 keys that name a collidable and live faces, dropping any
other key as a gap; the getter writes a type 7 key's polygon as
`structure::build_live_bits` writes it, with the collidable's ring and
material (`sim_collision_bridge::mopp::wide_keys`).

A hull face's key is `6 << 29 | generation << 18 | slot` (generation 10
bits, slot 18, bit 28 clear). A terrain patch's triangle ([terrain
patches](../sim-collision/terrain-patches.md)) is a type 6 key with bit 28
set, `6 << 29 | 1 << 28 | slot << 20 | generation << 13 | cell << 1 |
triangle` (slot 8 bits, generation 7, cell `row * 64 + column` 12,
triangle 1), and is computed, not stored: `live_faces::overlapping`, `along`
and `face` answer it from `sim_collision::patches`. A planar cell is one key,
triangle 0, a quad of four corners; a bent cell has two keys of three
corners. A patch edited in place keeps its slot and bumps its generation, so
a key from before the edit answers as stale. A query writes at most
`live_faces::MAX_QUERY_KEYS` (2,048) keys: every hull face, then patch keys
in ascending order up to the limit; the rest count in `Stats::clipped`,
and `Stats::patch_keys` counts the patch keys written.
Retail's filter has a
jump table of five entries (`0x001ef4ec`, types 1 to 5), so a type 6 key
never goes through it: the pass appends after filtering. The oriented
query `0x001ee820` (return `0x001ee852`) gets the filtering and no face
keys, its volume being a transform and half extents.

The polygon's material word (`+0x18`) is a row of the active structure's
material table, the first with a valid global id
(`live_child::material_row`); its flags (`+0x1a`) are 0. With no valid row
the key is answered as stale.

What Halo's code reads of a face's polygon, and what the polygon gives it
([the retail readers](../../retail/engine-map/physics.md#readers-of-a-level-key)):

| Reader | Reads | A live face gives | So |
|---|---|---|---|
| The cast collector `0x001822f0` (a vehicle's wheels) | the tail `+0x08`: 0 is no surface; type 1 a structure surface; any other type an instance `tail & 0xffff` and its definition's surface `tail >> 16 & 0x1fff`, whose plane it fetches (`0x0014a300`) through tables it does not bound | tail 0 (`structure::LIVE_TAIL`), where retail's level child has the key | no table is read: the contact's own normal is the ground normal, and the material is `0x001ee410`'s from `+0x18` and `+0x1c` |
| `0x001ee410`, from the collector and from `0x00182b90` (the contact callback's surface read) | the material row `+0x18` under the owner `+0x1c` | owner -1 and `material_row`'s row | the id of a valid row of the structure's table |
| `0x001da550`, for a contact whose flags have `0x08` (breakable) | the contact's key (the body's key, `0x001c55b0`), decoded as the collector decodes a tail | flags 0 | never run for a live face |
| `0x001d87b0`, for a contact whose flags have `0x20` | the contact's surface word (the polygon's `+0x10`) as a structure surface | flags 0 | never run for a live face |

The tail is what differs from retail's type 1 child. A type 6 key as the
tail reads as type 5: a hull face's slot as the instance and its generation
as the surface (another surface's plane, and the wheel's hit is dropped
when the wheel's centre is behind it); a patch triangle's key has bit 28 in
the surface number, so the surface is at or past row `0x1000` of the
definition of whatever instance row its low half lands on (an unmapped
read). With tail 0 the collector does what it does for a polygon a
collision model's own collection builds (`0x001ee4d0`, tail 0, above): it
skips the surface plane's side test and keeps a contact whose normal `z` is
above its limit.

The pass hands the whole call back to the guest, writing nothing, on a key
the filter port does not answer, an array it cannot write or a grow off the
allocator model; `live_faces::Stats::declined` counts those, and
`world.instances` shows it as `body.declined` beside `faces`, `queries`,
`keys`, `children` and `stale`. With no face held both entries decline
before any read.

Rays. The level's Havok ray (entry I, `0x301800`) walks the tree's keys
and then, for a collection whose `vt[+0x34]` is the level's getter, yields
each live face key along the ray segment (`live_faces::along`: hull faces
by the segment's box grown by the polygon radius, patch cells by the grid
walk of the segment, a row at a time), once per cast and only when
`live_faces::bodies` is set. Each key takes the path a tree key takes: the
filter if the VM has one, then the child, then the child's ray.
`ray::callbacks::level_key` keeps a type 6 key that names a held face, and
`level_child` writes the polygon `live_child::write_face` writes for a box
query, tail 0 included. A ray's hit carries the fraction and the child
cast's normal to the collector (the phantom collector `0x001829b0` reads no
key and no tail), so the normal a ray reports on a live face is the face's
own.

Casts. The collector a vehicle runs for its wheels, `0x001822f0`, takes
no ray hit: each hit is a contact point between two shapes, the wheel's and
the level's child polygon. Its live keys are the box query's appended ones
(**S**: the ray is the only other source of a live key), its children the
getter's. The rule for both paths: a live face
shows the guest a polygon with a valid material row, no surface flags and
no tail, and the guest takes the hit's normal from Havok, never from a
surface the key would name. `world.instances` and `world.patches` count the
cast's keys and children in `body`; `collision.stats`' `live` counts rays
only.

With no face held the call sequence is the tree's alone.

Installed by `sim_native::install_live_keys` and `install_live_child`;
`live_faces::register_bodies` is what `world.instance.*` answers
`bodies: true` from. Tests: `live_faces::tests`, the unit tests of
`live_keys.rs` and `live_child.rs`, `structure.rs` (`build_live`) and
`crates/engine/engine/tests/sim_collision_differential/level_keys.rs`
(`level_keys_filter_matches_the_guest`: the pass's filtering against the
lifted pass).

## Waking

A sleeping island skips collide, so a body resting on a live face that is
removed floats, and one resting under a face that is added ignores it. An
awake island asks the level's collection for its keys every step (the
agent's reuse byte, `0x461f08`, is always 0), so waking the bodies near a
change is enough. Retail's wake is `0x1ed340`: `OBJECT_WAKE` (`0xb7360`,
eax the object's handle, sets AWAKE up the parents) and the component
wake-all `HAVOK_COMPONENT_WAKE` (`0x1d1c60`, esi the component, calling
`0x30bc60` on each body row). `Call::WakeNear`
(`crates/extensions/agent/src/sim/calls/wake.rs`) makes both for each live
object whose sphere, grown by one world unit, touches a changed hull's box;
`world.instance.*` queues it ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md),
"Live instances").

## Not verified

- A biped or a vehicle resting on a face in a running game.
- Whether a biped's capsule asks through the oriented query `0x001ee820`,
  which gets no face keys.
- A vehicle's wheels holding it on a hull face and on a patch triangle in a
  running game, with the tail 0.
- The cast collector's normal limit (`[this+0x0c]`), and so whether it
  refuses a wheel whose centre is under a face, which the surface plane's
  side test refuses for a level surface.
- Readers of a polygon's tail or of a contact's key that do not decode the
  type with a shift by 29 or a mask of `0xe0000000`: the search that found
  the readers above looked for those.
- The offset of the structure's material count (`STRUCTURE_MATERIAL_COUNT`
  in `sim_collision::layout`).
- That nothing keeps a pointer to a built polygon past the agent call
  that asked for it (sim-rewrite-havok.md §12, "The polygon builder's output").
- How often a match calls the builder with a transform (`0x001ee500`).
- The meaning of the owner word and the tail.

## Related

- [havok-runtime.md](havok-runtime.md): the BV-tree agents and the keys.
- [sim-rewrite-havok.md](sim-rewrite-havok.md): slice 4 and §9.5.
- [MOPP keys](../../formats/mopp/mopp.md#keys).
