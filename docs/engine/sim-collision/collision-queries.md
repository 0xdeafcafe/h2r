# Collision queries

The native collision world is always installed (`sim_native::install_collision`)
and answers every call of entries A to J in Rust. No entry runs the lifted
function to compare at its return. A call no kernel can answer is a gap (`H2_GAPS`): it logs
`collision: <entry>: <cause>` once and answers the entry's neutral result (no hit, no leaf, no keys), and panics under `H2_GAPS=panic` (`env` names the MXCSR and the x87 words).
No hook runs its lifted body: every collision hook is `replaces_guest()`, so
the lift drops the bodies. An installed access trap does not change that: the
bodies answer, and their reads are the trap's like any `Guest` access.

| Entry | Exits |
|---|---|
| C, D | straight walk and [crossing exits](#crossing-exits) replay their frame; the matcher path commits R, D's context, AL and PE |
| E | an empty cluster replays its frame; a populated one commits the marks, the hit and AL |
| G | the flood with no portal test replays its frame; a contested flood commits the list, the marks and both PE flags |
| I | the walk and each terminal's callbacks run in Rust; a callback with no port panics by address |
| J | commits the result, the flags argument and the mark state |

`crates/engine/sim-collision` owns the kernels and decoded world.
`crates/engine/sim-collision-bridge` owns the guest adapters in `bsp`,
`mopp`, `queries` and `clusters`. The installer lives in
`crates/engine/sim-bridge/src/sim_native.rs`.
[Switch table](../../runtime/switches.md) · [Phase 2 design](sim-rewrite-collision.md)

An answering adapter gathers the inputs and checks the writable ranges
before committing. A decline writes nothing before the panic.

A BSP pointer the installed wide level names
([wide-geometry.md](../wide-geometry.md#the-entries-on-a-wide-bsp)) is
answered from that level's BSP, never from guest bytes
(`CollisionWorld::bsp`). C and D then write no id into guest BSP memory
and take no crossing exit; J writes a wide hit as an
[extra hull's](#extra-hulls) and keeps its ids in a `WideHit`; the volume
search runs on the wide BSP's own arrays and its records are written in
Rust ([On a wide BSP](#on-a-wide-bsp)).

## Entries

| | Entry | Point | ABI | Writes |
|---|---|---|---|---|
| A | `0x14a280` point to leaf | `COLLISION_POINT_TO_LEAF` | `ecx` BSP, `eax` node, `edx` point; leaf in `eax`, `ret` | leaf, scratch registers and two saved words (below) |
| B | `0x11bed0` location | `COLLISION_LOCATION` | `edx` point, `esi` the 8-byte location; `ret` | `[esi]` leaf `u32`, `+4` cluster `i16`, `+6` BSP index `i16` |
| C | `0x1de630` vector test | `COLLISION_VECTOR_TEST` | `eax` R, `ecx` query bits, `edx` BSP, `xmm0` limit; stack: breakable count (`u16`), breakable mask, start, delta; `ret 0x10`; hit in `al` | R, `al`, x87 PE |
| D | `0x1de6d0` vector walk | `COLLISION_BSP_SEGMENT` | stack: context, node, `t0`, `t1`; `ret 0x10`; hit in `al` | R, the context's `+0x1c`, `+0x20`, `+0x24`, `al`, x87 PE |
| E | `0x244980` instance trace | `COLLISION_INSTANCE_TRACE` | `eax` cluster, `esi` start, `edi` delta, three stack arguments, `ret 0xc` | `al`, terminal marks and hit-result fields described below |
| F | `0x300150` MOPP box query | `COLLISION_MOPP_BOX` | `ecx` box VM; stack: code, AABB, key array; `ret 0xc` | the VM's `+0`, `+0x10..+0x28`, `+0x30`; keys at `data[size..]` and `size` (below) |
| G | `0x14a5b0` cluster flood | `COLLISION_CLUSTER_FLOOD` | stack: cluster (`i16`), centre, radius, capacity, out; `ret 0x14`; count in `ax` | the `u16` cluster list, the cluster marks |
| H | `0xbb050` object spatial visit | `OBJECT_SPATIAL_VISIT` | stack: list bits, type mask, location, centre, radius, out, capacity; `ret 0x1c`; count in `ax` | the handle list, the epochs, active bytes and marks described below |
| I | `0x301800` MOPP ray | `COLLISION_MOPP_RAY` | `ecx` ray VM; stack: collection, code, ray input, parent body, collector; `ret 0x14` | the VM; what the ported callbacks write (the child shape, the collector's hit) |
| J | `0x1697c0` whole query | `SIM_COLLISION_QUERY` | stack: flags, start, delta, ignore A, ignore B, result; `ret 0x18`; hit in `al` | result, flags argument, generations, active bytes and visit marks |

The per-function point, sphere, BSP segment, whole query, ray, visit and
portal ports serve as differential oracles. The subsystem owns runtime
dispatch. The hooks that update world caches, subscriptions and
counters run on the owning executor.

### Register-level ports

These bodies replay the retail function register for register (final flag
producer per exit, every push and spill) and make each guest call as a
runner continuation resumed at the retail site after it
(`sim-bridge/src/collision_ports.rs`; the bodies are
`sim-collision-bridge/src/queries/`). A float environment off the fast path
is a named `unimplemented!`, not a quiet answer. The cases are in
`engine/tests/sim_collision_differential/wrappers.rs`.

| Entry | Point | ABI | Body |
|---|---|---|---|
| `0x16896f` | `WEAPON_SELECTION_MAP` | `eax` selection; `eax`, `ret` | `selection::map` |
| `0x16898b` | `WEAPON_SELECTION_INDEX` | `eax` selection; `eax`, `ret` | `selection::index` |
| `0x168896` | `WEAPON_SLOT_UPDATE` | `ebx` kind; stack: block, flag, slot; `ret 0xc` | `selection::slot` |
| `0x16b430` | `OBJECT_COLLISION_FLAGS` | `eax` object handle; flags in `eax`, `ret` | `object_flags` |
| `0x168f40` | `COLLISION_POINT_TEST` | stack: flags, point, ignore A, ignore B; `al`, `ret 0x10` | `point_test` |
| `0x1691a0` | `COLLISION_PLACEMENT_TEST` | `eax` key, `ebx` result; stack: flags, filter, start, delta; `al`, `ret 0x10` | `placement_test` |
| `0x169430` | `COLLISION_INSTANCE_QUERY` | `eax` flags, `edi` record; stack: key, start, delta; `al`, `ret 0xc` | `wrappers::instance_query` |
| `0x1696d0` | `COLLISION_OBJECT_QUERY` | `eax` flags, `edi` record; stack: object, start, delta, ignore A, ignore B; `al`, `ret 0x14` | `wrappers::object_query` |
| `0x16a040` | `COLLISION_SEGMENT_QUERY` | `eax` start, `ecx` end, `edx` ignore B; stack: flags, ignore A, result; `al`, `ret 0xc` | `wrappers::segment` |
| `0x16a440` | `COLLISION_VOLUME_QUERY` | stack: flags, centre, radius, three more, result block; `eax`, `ret 0x20` | `volume_query` |
| `0x16a7c0` | `COLLISION_SEGMENT_CLIP` | `esi` start, `edi` end, `edx` ignore A, `ecx` ignore B; stack: out; `al`, `ret 4` | `wrappers::clip` |
| `0x16a8e0` | `COLLISION_SPHERE_CONTACT` | stack: flags, point, radius, two more, point out, distance out; `al`, `ret 0x1c`; calls `0x16a440` | `sphere_contact` |
| `0x16a9de` | `COLLISION_SPHERE_RECORDS` | live query frame, `esi` record + 4, `edi` point, `xmm5` radius | `sphere_contact` |
| `0x2469b0` | `COLLISION_CONTACT_SWEEP` | stack: volume block, start, delta, result; `al`, `ret 0x10` | `sphere_contact::sweep` |
| `0x11e6f0` | `COLLISION_SPHERE_ROOT` | `eax` centre, `ecx` start, `edx` direction; stack: radius; the root on the x87 stack, `ret 4` | `sphere_root` |
| `0x11e800` | `COLLISION_RAY_TRIANGLE` | `esi` point, `eax`, `ecx`, `edx` vertices; stack: two weight pointers; `al`, `ret 8`; calls `0x120850` | `ray_triangle` |
| `0x14a300` | `COLLISION_PLANE_FETCH` | `eax` out, `edx` plane index (bit 15 flips); stack: BSP; `ret 4` | `plane` |
| `0x14a6d0` | `COLLISION_CONE_FLOOD` | `edx` cluster, `xmm5` scale; stack: point, direction, range, width, capacity, out, count; `ax`, `ret 0x1c` | `cone_flood` |
| `0x14a8e0` | `COLLISION_MODEL_HIT` | stack: record, render model, hit; `al`, `ret 0xc`; calls `0x12de70`, `0x142700`, `0x1efb40`, `0x1efd80`, `0x23ac30`, `0x11e800` | `model_hit` |
| `0x211060` | `SLIDE_SWEEP` | `eax` position; stack: ten words (flags, params, output position, velocity, normal and word outputs, two floats, step); `eax`, `ret 0x28`; calls `0x211b70`, `0x211b30`, `0x1697c0`, `0x11bed0`; the x87 `fmul`/`fst`/`fucomip` runs on the lifter's x87 model | `slide_sweep` |
| `0x212380` | `VARIANT_TEMPLATE` | `ecx` type; stack: unused, name; `eax` slot, `ret 8`; seven templates (types 1, 2, 5, 6, 9, 10, 11; others are named gaps); calls `0x215c00`, `0x1a0180`, `0x3207ed`, `0x19d650`, `0x212ec0`, `0x215e60` | `variant_template` |
| `0x2116f0` | `OBJECT_COLLECT` | `edx` query; stack: filter, mode, test, out, capacity; `eax`, `ret 0x14`; calls `0xc8a40`, `0x211830`, `0xc8f60` | `object_collect` |
| `0x2118c0` | `EFFECT_TABLE_UPDATE` | no arguments; the x87 `fpatan`, `fsqrt`, `fcos`, `fsin` run through `x87::abi` | `effect_update` |
| `0x211b70` | `EFFECT_OFFSET` | `ax` entry, `edi` out; stack: object, flags; `ret 8`; calls `0x211fd0` | `effect_offset` |
| `0x212100` | `CURVE_POINT` | `eax`, `edx`, `ecx`, `esi` control points; stack: out, three floats; `ret 0x10` | `curve_point` |
| `0x212c20` | `VARIANT_FIND` | stack: name, record, handle out; `al`, `ret 0xc`; calls the stack probe `0x320560`, `0x215900`, `0x215b50`, `0x320e4c`, `0x212bc0`, `0x1a0180`, `0x3207ed` | `variant_find` |
| `0x212f40` | `VARIANT_DEFAULTS` | `esi` record, `edi` kind (28-arm jump table at `0x213308`); calls `0x19d220`, `0x3207ed`, `0xbfe20` | `variant_defaults` |

`effect_update` takes its `fpatan`, `fsin`, `fcos` and `fsqrt` from the
lifter's x87 crate, which does not claim them correctly rounded
(`x87::TRANSCENDENTAL_IS_CORRECTLY_ROUNDED`); `sim_core::det::X87` has
`sqrt` only. The object, effect and variant bodies sit in this address
range but are not collision proper.

`0x1691a0` is the placement test the instance trace runs in Rust
(`instance::placement`); the port answers its guest entry. `0x168896`,
`0x16896f` and `0x16898b` are weapon-slot code that sits in this address
range; the first-person update reaches them as guest calls. `0x16a440`
replays the stack probe `0x320560` inline and widens its radius on the
x87 stack (`fld`, `fadd`, `fstp`) under the guest's control word.

### Sphere contact

The sphere contact query `0x16a8e0` (`sphere_contact`) replays its `0xb964`
byte frame behind the same probe, one read per page. It resumes after
the volume query at `0x16a994`. The alternate entry `0x16a9de` starts at
`mov edi,edi` and shares the record loop at `0x16a9e0` with that query.

SSE runs under the guest's MXCSR and the x87 sequences (`fabs`, `fcomip`, `fsqrt`, `fst`) on the guest's
x87 state. Its `idiv` leaves EFLAGS undefined, and every exit's last flag
producer is the epilogue's `add esp`.

All three probes inside the record loop call the same Rust sweep as
`0x2469b0`. The geometry lives in `sim-collision/src/queries/contact.rs`.
The adapter in `sim-collision-bridge/src/queries/sphere_contact/sweep.rs`
reads three signed counts from the volume block and walks each array in
order.

A candidate must be strictly earlier than the best accepted hit
and have a normal whose dot product with the delta is below the threshold
at `0x45ddfc`. The first accepted hit wins a tie.

| Test | Array offset | Stride | Calculation |
|---|---|---|---|
| Vertex `0x2461a0` | `0x8` | `0x20` | Sphere intersection, with the unrounded numerator compared to the squared segment length on x87 |
| Edge `0x246360` | `0x2008` | `0x2c` | Cylinder intersection clipped against both caps |
| Face `0x2466b0` | `0x4c08` | `0x6c` | Slab interval clipped against the projected polygon edges |

In the game a vertex, edge or face that the whole sweep surely stays clear
of is left out before any of that (`sphere_contact/apart.rs`). It is judged
in `f64` with room for the guest's rounding, and an edge nearly along the
sweep always goes the long way, so the answer is the same. A converted
Halo 1 or Halo 3 level has hundreds of records in a query. The lifted
comparisons run with nothing left out.

The adapter preserves the x87 state left by the two normalisations
at `0x30bf0`, the SSE registers, the saved registers and stack spills.
A hit writes the 16-byte source header, fraction, point and tangent
plane. A miss writes only the unit fraction and the segment endpoint.
`engine/tests/sim_collision_differential/sphere_contact.rs` checks the
sweep independently, the alternate entry on the query's live frame and
the query with synthetic volume records.

### Structure location helpers

The helpers beside `COLLISION_LOCATION` are register-exact bodies in
`sim-collision-bridge/src/clusters/locations.rs`, installed by
`sim-bridge/src/collision_locations.rs`; their cases are in
`engine/tests/sim_collision_differential/locations.rs`.

| Entry | Point | ABI | Body |
|---|---|---|---|
| `0x11be50` | `STRUCTURE_BSP_RESET` | `0x122af0`, then the published pointers clear | `structure_reset` |
| `0x11be90` | `COLLISION_LOCATION_FROM_LEAF` | `eax` out, `ecx` leaf | `location_from_leaf` |
| `0x11bf30` | `LOCATION_CLUSTER_TAG_BIT` | `eax` location; `al` | `cluster_tag_bit` |
| `0x11bf90` | `COLLISION_POINT_RAISE_TO_LEAF` | `edx` point; `al`; calls `0x14a280` | `point_raise` |
| `0x11bff0` | `COLLISION_LEAF_CLUSTER` | `eax` leaf; `eax` | `leaf_cluster` |
| `0x11c010` | `COLLISION_CLUSTER_MATRIX_BIT` | `ecx` column; stack: row; `al`, `ret 4` | `cluster_matrix_bit` |
| `0x11c050` | `LOCATION_CLUSTER_BIT_A` | `eax` location; `al` | `location_bit_a` |
| `0x11c080` | `LOCATION_CLUSTER_BIT_B` | `eax` location; `al` | `location_bit_b` |
| `0x11c0b0` | `COLLISION_NAME_INDEX` | `ecx` block; stack: name; `eax`, `ret 4` | `name_index` |
| `0x11c120` | `LOCATION_PLANE_TEST` | `ecx` location, `edi` point; stack: out; `al`, `ret 4` | `plane_test` |
| `0x11c380` | `STRUCTURE_PLACEMENT_APPLY` | `eax` index, `ebx` destination; `al`; calls `0x16da90`, `0x1420f0`, `0x142a60` | `placement_apply` |

### Light cluster lists and animation records

The lists that record which clusters a light touches, and the animation
manager's two block initialisers, are register-exact bodies in
`sim-collision-bridge/src/clusters/light_lists.rs` and `anim_records.rs`,
installed by `sim-bridge/src/collision_light_lists.rs`; their cases are in
`engine/tests/sim_collision_differential/light_lists.rs` and
`anim_records.rs`. A list record holds the cluster head table (`+0`), the
cell array (`+4`) and the reference array (`+8`).

The datum array's
allocate `0x16b840` and free `0x16ba40`, the cluster queries `0x14a550` and
`0x14a5b0` and the visitor `0x2962e0` run as guest code between the
segments. The two initialisers are not collision code; they sit here because
the register-level ABI layer does. The sphere flood branch of `0x1cac60`
has no differential case.

| Entry | Point | ABI | Body |
|---|---|---|---|
| `0x1cac60` | `LIGHT_LIST_ADD` | `eax` cluster set or null; nine stack words; `ret 36` | `light_lists::add` |
| `0x1cadf0` | `LIGHT_LIST_WALK` | `edi` lists, `eax` first; two stack words; `ret 8` | `light_lists::walk` |
| `0x1cae40` | `LIGHT_LIST_REMOVE` | `edi` lists; light, head cell; `ret 8` | `light_lists::remove`; the lights row calls `engine::lights_seam::lists::remove` |
| `0x1caed0` | `ANIMATION_RECORDS_INIT` | `eax` block; tail-calls `0x1cafc0` | `anim_records::records` |
| `0x1cafc0` | `ANIMATION_RECORD_INIT` | `eax` block | `anim_records::record` |

### Reference lists and the volume walk

The collision reference lists (`[0x4f55d8]` the heads' datum array,
`[0x4f55d4]` the node pool) and the plane-tree walk beside them are
register-exact bodies in `sim-collision-bridge/src/clusters/lists.rs` and
`volume_walk.rs`, installed by `sim-bridge/src/collision_lists.rs`; their
cases are in `engine/tests/sim_collision_differential/lists.rs`. The pool,
array and manager callees run as guest code between the segments; `0x1dee80`
runs inline from its two callers with the return address pushed and popped.

| Entry | Point | ABI | Body |
|---|---|---|---|
| `0x1de220` | `COLLISION_VOLUME_WALK` | stack: context, node, `ret 8`. Calls itself and owns surface `0x1de2c0` | `volume_walk` |
| `0x1ded00` | `COLLISION_LIST_INIT` | none; allocates through the manager's vtable | `lists::init` |
| `0x1ded60` | `COLLISION_LIST_RESET` | none; calls `0x16b840`, `0x1deed0` | `lists::reset` |
| `0x1dedb0` | `COLLISION_LIST_PUSH` | `eax` head; stack: value; `ret 4` | `lists::push_front` |
| `0x1dee00` | `COLLISION_LIST_REMOVE` | `eax` head, `ecx` value; `al` | `lists::remove` |
| `0x1dee50` | `COLLISION_LIST_FIRST` | `eax` out, `ecx` node; `eax` | `lists::first` |
| `0x1dee80` | `COLLISION_LIST_NEXT` | `ebx` cursor; `eax` | `lists::next` |
| `0x1deed0` | `COLLISION_LIST_PRUNE` | none | `lists::prune` |
| `0x1defb0` | `COLLISION_LIST_COUNT` | `eax` head; `ax` | `lists::count` |

### Volume search

For the private sphere-contact result at `0x16a994`, the volume query
can reject an out-of-reach instance before calling `0x16a0a0` and a distant
object before calling `0x16a280`. `queries/volume_query/bounds.rs` tests the
live sphere (placement `+0x3c`, body `+0x40`) against the widened search
sphere in the instruction order at `0x16a0f3` and `0x16a2cd`. Only a strict
separation with the MXCSR precision flag already set skips a call. A filter
(`0x1689b0`, `0x168a10`) can bypass the arithmetic that sets it.

Both loops still mark each visited key and follow the cluster's lists in
order. An unsupported float environment or an unreadable bound sends the
instance or object through the full call, as does a sibling at body `+0xc`.
The caller consumes the volume records and discards the rejected call's
volatile registers and stack scratch.

The volume query `0x16a440` finds the structure BSP's leaves, surfaces,
edges and vertices near a sphere with `0x1dde10`. Its full search and its
3D-tree walk `0x1ddea0` are register-exact bodies in
`sim-collision-bridge/src/bsp/volume_search.rs` and `volume_tree.rs`,
installed by `sim-bridge/src/collision_lists.rs`; their cases are in
`engine/tests/sim_collision_differential/volume_search.rs`. The randomized
3D cases substitute a stand-in for the plane walk. Surface cases run the
original plane walk and all edge tests against the native path, comparing
CPU state, stack bytes and all three result lists.

`volume_tree::Batch::advance_native` keeps recursive 3D calls and matched
2D walks on the guest stack. Each leaf scan reads the recorded planes
once, discarding its copy before any callback. Trapped reads use the
scalar scan.

The runner handles front-child recursion in the 2D walk,
3D recursion beyond 128 local calls or frames, and calls beyond 128
local plane walks or segment tests in a batch. The randomized plane-tree
differential exercises recursive calls with real oriented edge rings.

For a matched reference, `volume_tree::matched` keeps the plane normal,
centre and x87 spill values in locals when their physical inputs are
disjoint from the stack scratch space. It still writes the guest frame.
Aliased inputs, traps and uncertain mappings retain the scalar reads.

`clusters/volume_walk/surface.rs` handles `0x1de2c0` inside the walk.
It checks the breakable mask and follows each oriented edge ring in
order. It lists vertices within the radius, then edges intersecting the
sphere using the same `0x11e5e0` pretest as the object queries. If neither
pass hits, it tests the projected centre against the polygon.

All three lists keep the first 256 unique IDs. A duplicate or a full list still
counts as a hit. The surface runs inside the native walk.

Under a memory trap its checked loads include repeated ring and list
reads. A trapped segment
test yields to the registered sphere pretest at `0x11e5e0` and resumes
at `0x1de478` with the surface frame intact. The plane walk, surface and
pretest use `Fp::for_guest`, which selects the software SSE model when
host controls, rounding or exception masks preclude hardware arithmetic.

| Entry | Point | ABI | Body |
|---|---|---|---|
| `0x1dde10` | `COLLISION_VOLUME_SEARCH` | `eax` BSP, `cx` breakable count, `edx` breakable mask, `esi` result; stack: centre, radius; `eax`, `ret 8`; calls `0x1ddea0` | `volume_search` |
| `0x1ddea0` | `COLLISION_VOLUME_TREE` | stack: context, child word; `ret 8`; calls itself and `0x1de220` | `volume_tree` |

```
0x1dde10  context on its frame: +0 BSP, +4 count, +8 mask, +0xc centre,
          +0x10 radius, +0x14 result, +0x18 plane count, +0x21f leaf mode
          result counts +0, +0x404, +0x808 and +0xc0c (leaves) = 0
  0x1ddea0(context, 0)
    node, sphere on both sides: record plane | 0x8000, walk child +2;
                                record plane,          walk child +5
    node, one side:             walk that child
    leaf: list it (+0xc10, at most 256); if leaf-only, return; for each 2D reference
          first() .. first() + count whose plane word is recorded:
          axis, side, projected centre -> +0x21c..+0x227; 0x1de220
  eax = any of result +0, +0x404, +0x808 > 0
```

The lifted object locator `0xbf510` searches at the bounding radius when
the centre is in solid space. Its call at `0xbf55e` has a private stack
result. At `0xbf563` it reads the leaf count and uses only the first leaf,
or retries at the object's origin if the count is zero.

The search frame carries the leaf mode across batch boundaries.

| Mode | Caller | Work |
|---|---|---|
| 0 | General search | Collect leaves, surfaces, edges and vertices. |
| 1 | Object locator returning to `0xbf563` | Stop at the first open leaf. |
| 2 | Volume query returning to `0x16a4c3` with `ebx == 0` and `esi == esp + 0x24` at search entry | Collect the full bounded leaf list for instance and object clusters. |

Both leaf-only modes skip 2D references. At `0x16a4c3`, `ebx` holds bit 0
of the query flags. When clear, the caller ignores the surface result in
`eax` and consumes only the leaf count and IDs in its private stack
buffer. The first 256 open leaves retain their order and duplicates.
`sim_collision_bridge::bsp::volume_tests` compares those IDs with a full
search and counts calls to the plane walk.

The plane record (`+0x1c + 4 * count`) has no bound check, and the
context is the `0x228` bytes of `0x1dde10`'s frame: entry 128 lands on
`+0x21c` (axis, side, leaf mode), entry 131 on `0x1dde10`'s return
address. So a BSP must keep every path to 128 nodes or fewer. The walk
also keeps no record of where it has been: a node with two parents is
walked, with its leaves' references, once per path. Converted BSPs are
held to both (`h1_convert::collision::check_bounds`).

The walk reads a leaf's first 2D reference with `bsp::Leaf::first()`:
the `u16` at `+2` and bits 16 to 22 from the flags byte's bits 1 to 7
([collision.md](../../formats/tags/collision.md#bsp-element-0x44-bytes), "Wide leaves"). Retail
leaves keep those bits clear, so on retail data this is retail's `movzx
ebx, word [edi+2]`; a converted BSP past 65,535 references (Halo 3's
Valhalla) gets its whole reference. `sim_collision_bridge::bsp::volume_tests` runs the
search on a leaf whose reference is 70,000. SSE runs under the guest's
MXCSR and the `fld`/`fabs`/`fstp`/`fcomip` axis pick on the guest's x87
state (`replay::Fpu`); an environment off that model is a named
`unimplemented!`.

#### On a wide BSP

A BSP the installed wide level names has no guest blocks for the walk
to read. `volume_search`'s entry checks `wide_level::named_edges` first
and runs `Bsp::volume_search` (`sim-collision/src/bsp/volume.rs`) on the
BSP's own arrays and its edges and vertices (`WideEdges`): the same
walk, the same three passes per surface and the same `0x11e5e0` edge
test, operand for operand under `Fp::for_guest`, in the caller's mode.
It writes the four lists and `eax` as the walk would and returns
(`ret 8`); every listed word is a `u32` id, none an address. A search
that bails (`Bail::Float`, `Data`, `Depth`) is a named gap and lists
nothing. A pane is tested as the guest tests it, under the count (`cx`)
and mask (`edx`) the caller passes (`Bsp::volume_search_masked`,
`PaneMask`): a broken one lists nothing. A wide BSP takes a
2D child of none as nothing, where the guest walk reads `0xffff` as
surface `0x7fff`.

The records `0x245aa0` builds from the lists read guest blocks too
(vertex `0x245400`, edge `0x245540`, face `0x245850` through `0x1ddda0`,
`0x14a300` and the writers `0x244ca0`, `0x244de0`, `0x245270`).
`queries/volume_query/records.rs` writes them from the wide BSP:

| Record | Block | Fields |
|---|---|---|
| vertex | count `u16` `+0`; `+8 + 0x20 n` | `+0`, `+4` args 4 and 5; `+8` the left surface of the vertex's edge; `+0xc` flags, `+0xd` breakable, `+0xe` material of that surface; `+0x10` the point, placed; `+0x1c` arg 3 |
| edge | count `+2`; `+0x2008 + 0x2c n` | as a vertex's to `+0xe`, from the left surface; `+0x10` the start, placed; `+0x1c` end minus start, placed; `+0x28` arg 3. None when both surfaces have the same plane word, or their planes' crossing disagrees with the edge (`[0x45ddfc]` with equal flips, `[0x45dbdc]` with differing) |
| face | count `+4`; `+0x4c08 + 0x6c n` | `+8` the surface; `+0x10` its plane, flipped by `0 - word`, placed; `+0x20` arg 3; `+0x24` the plane's dominant axis, `+0x26` its sign; `+0x28` the point count; `+0x2c + 8 i` each ring point projected by row `2 * axis + sign` of the table at `0x440b94` |

A placement multiplies by the scale `m0` when it is not exactly 1.0,
then by the matrix's columns and adds `m10..m12`, each sum in the
lifted body's order. The volume query writes the structure BSP's records
in place of its call (no matrix); the search, called from the instance
test `0x16a0a0`, writes a definition BSP's with the test's matrix and
returns `eax` 0, which skips that test's call. A height above 0, a face
ring past eight points, an edge or vertex with no surface on a side and
an operand off the float model are named gaps with no record written.
See [wide-geometry.md](../wide-geometry.md#volume-search-and-records)
for the result fields and their readers.

### Entry B

The guest saves EDI, then reads the `u16` at `0x4686c4` (the active structure BSP index).
`0xffff` gives `{-1, 0xffff, 0xffff}` without a walk. Otherwise B runs
entry A from node 0 on the BSP at `[0x4e033c]` and stores the leaf at
`[esi]`. It then reads the cluster `i16` at
`[[0x4e0348] + 0x30] + 8 * leaf`, or uses `0xffff` for solid, stores it at
`+4`, and stores the index at `+6`. Because the leaf is stored before the
cluster is read, the adapter bails (`alias`) if `[esi]` overlaps any of the
three words the cluster read goes through.

B reads the current structure and leaf-table pointers on each active lookup.
A watched table is decoded into one signed cluster word per leaf.
The version covers its extent and the physical pages behind it. Dirty
pages (including stores through aliases), a remap, a RAM replacement or a
map epoch change require a fresh decode.

If the count, range or watch is
unusable, B reads the selected cluster word directly.

A journaled seat with BSP reuse enabled also reads just that word. Its short-lived watch
would evict the live table on every seat.

### Entry E - instance trace of one cluster

In [collision-queries-entries.md](collision-queries-entries.md).

### Entry F - MOPP box query

In [collision-queries-entries.md](collision-queries-entries.md).

### Entry I - general MOPP ray

In [collision-queries-entries.md](collision-queries-entries.md).

### Entries G and H - cluster flood and object visit

In [collision-queries-entries.md](collision-queries-entries.md).

### Entry J - whole segment query

In [collision-queries-entries.md](collision-queries-entries.md).

### Object-reference sphere pretest

In [collision-queries-entries.md](collision-queries-entries.md).

### Records

R, the result record (`layout::record`): `+0` fraction, `+4` the hit
plane's address, `+8` leaf, `+0xc` surface, `+0x10` the surface's plane
word sign-extended, `+0x14` flags `u8`, `+0x15` breakable `u8`, `+0x16`
material `i16`, `+0x18` leaves listed, `+0x1c` up to 256 leaf indices,
`+0x418` the last leaf once the list is full. 0x41c bytes.

The context (`layout::context`, 0x28 bytes): `+0` query bits, `+4` BSP,
`+8` breakable count `u16`, `+0xc` mask, `+0x10` start, `+0x14` delta,
`+0x18` R, `+0x1c` previous leaf, `+0x20` previous leaf state `u8`, `+0x24`
the last split's plane.

Entry C sets R's fraction to `max(limit, 0)` and the count to 0. It builds
a context in its own frame and walks from node 0 over `[0, t1]`. `t1` is 0
for a negative limit, the guest's one (`0x45dbc0`) for a limit above it,
and otherwise the limit. Entry D walks from the given node with the context
it is passed.

## Extra hulls

The whole query (entry J) consults a set of extra convex hulls after the
structure's walk and the objects' marks, before the position and the
relocation: the live instances ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md),
"Live instances"). `agent::hot::instances` publishes each hull's outward
planes after every change (`sim_collision::hulls::publish`); with none
published the query is untouched. `sim_collision_bridge::queries::query::extra_hit` clips
the segment (`flags & 1`, start to `min(limit, 1)`) against each hull in
`f32` and, when a hull is entered before the fraction the structure or an
object gave, writes a structure hit: type 1, that fraction, the entering
plane facing the start, the default material, no leaf, surface or breakable
word. A hull hit skips the relocation nudge. A segment that starts inside a
hull does not hit it, so a hull appearing around a body does not trap it.
This arm is not retail and not bit-exact. `sim_native::install_collision`
calls `sim_collision::hulls::register`, which is what `world.instance.*`
answers `collides: true` from. Tests: `hulls::tests`,
`agent::hot::instances::tests`.

The terrain patches ([`sim_collision::patches`](terrain-patches.md)) answer
in the same arm. `query::extra_hit` asks the hulls first, with the
structure's fraction as the limit, then asks `patches::segment` with the
hull's fraction as the limit when there is one, so the patch answers only
for a crossing nearer than everything before it. `extra_nearest` joins the
two answers through `nearest`: the lower fraction, the hull on a tie.
`Record::write_extra` writes the winner once, as a hull's hit is written
above: type 1, the fraction, the default material, the plane, `+0x4c` and
`+0x50` of -1, material word `0xffff`, and no liquid, instance or object
(`+0x38`, `+0x3c` and `+0x40` of -1, whatever an object farther along the
segment left there). A patch hit therefore has no leaf
run, the lighting's structure hit resolves nothing for it, and the
relocation nudge is skipped. Only a crossing from above hits, so a patch
that appears under a body does not catch it from below. With no hulls and
no patches published, both `current()` calls return `None` behind one
atomic load each and the query is untouched. Not retail and not bit-exact.
`sim_native::install_collision` calls `sim_collision::patches::register`
beside `hulls::register`; the patch methods read `registered()` for
`collides`. Tests: `query::extra_tests`.

A live hit of a pathfinding cast carries the level's sector keys. When the
query's flags have bit 18 (`query::PATHFINDING`, the AI's place casts:
`0x84000d` at `0xdf880`, `0xf1182` and `0x26d18c`), `query::beneath` asks
the level once more after the extra hit is written: from 1/64 world unit
above the hit straight down for 128 (`beneath_ray`), with the query's
flags less the liquids, the objects and the relocation, and this arm off.
A hit gives its instance placement and surface (`+0x3c`, `+0x50`) to the
record (`Record::carry_keys`); a miss or a declined cast leaves them -1.

The position, the plane and `+0x4c` stay the live hit's, so the lighting's
structure hit below still resolves nothing. The sector lookup `0x1fa3a0`
then names the sector under the live ground
([actors-on-live-ground.md](../sim-ai/actors-on-live-ground.md)). A cast
without the bit is as above. Tests: `query::extra_tests`
(`a_live_hit_takes_the_surface_and_the_placement_of_the_level_beneath`).

A biped's patch contact can name its supporting surface without a cast.
`live_floor::terrain_contact` decodes the exact cell and triangle in
the current BSP's published patch set. The point must lie in the face,
within 0.02 world units of its plane, with squared normal error at most
0.02. Only a floor binding on that face can supply the surface. Retired
keys, hull contacts and unbound ground supply none.

The level's Havok ray (entry I) also sees the hulls' faces, as extra keys after the tree's own ([havok-structure.md](../sim-havok/havok-structure.md), "Live hull faces"), so a vehicle's wheel rays find a live hull as ground.

`collision.stats` counts this path in its `live` block, per world and since
boot: `casts` (casts that reached the live keys with live bodies
registered), `not_level` (of those, casts over a collection that is not the
level's, which skip the live faces), `offered` (keys handed to the walk's
callbacks), `children` and `stale` (a live key's child answered with the
polygon or the empty shape), `hits` (a live face's cast that shortened the
fraction) and `bails` (a fault gathering the keys, a refused child). Each
counts where it happens: `CollectorCast::gather_live` and `live_key`,
`callbacks::level_child_counted` and the `Resume::Ray` step of
`CollectorCast::next`. See [agent-api-checks.md](../../extensions/agent/agent-api-checks.md#collision-the-native-collision-world).

A hull's hit has no leaf run (`+0x4c` is -1), and the lighting's structure
hit `0x0014ac60` indexes the structure's run table with that word. Both of
its callers get the same answer for such a hit, nothing resolved, as for a
section that is not resident:

| Caller | Answered by |
|---|---|
| The object lighting ray `0x0014af40` | its port, `engine::sim_lightmap::object::ray::structure_hit` |
| The decal builder's vertex shade `0x000d47d0`, and any other guest call | the entry `LIGHTING_STRUCTURE_HIT` (`sim_collision_bridge::queries::hull_light`): `[hit + 0x18]` 0, AL 0, `ret 8`; any other record runs the lifted routine |

So an object over a hull takes its light from its next ray or the sky, and
a decal on a hull takes its default shade.

The same publish hands the hulls to `sim_collision::live_faces`, which
turns every hull's planes into convex face polygons (`hulls::faces`: a
ring wound counter-clockwise seen from outside, at most 8 corners, a
larger face cut into fans) and gives each a key,
`6 << 29 | generation << 16 | slot` (12 generation bits and 16 slot bits).
Bit 28 distinguishes terrain triangles from hull faces.
A hull identical to one held, by its planes' bits, keeps its slots and
keys.

Each publication rebuilds the [bounds index](../../../crates/engine/sim-collision/src/live_faces/index.rs)
over blocks of eight slots and groups of sixteen blocks.
Box and swept queries skip groups outside the query bounds and test the
remaining faces in slot order. Terrain keys follow the hull keys.

A hull that went frees its slots and bumps their generation, so a
key still held for it answers stale, even when a new hull takes the slot.
At most 262,144 faces (`live_faces::MAX_FACES`, an 18-bit slot) are held; the rest are counted as dropped
([measurements](notes/2026-12-20-live-face-cap.md)).
`live_faces::stats` reports faces, queries, keys, children, stale and
dropped; `register_bodies` is what the collision world calls to say it reads
the faces, and `bodies()` is what `world.instance.*` answers `bodies` from.
Tests: `live_faces::tests`.

The same hulls take a pill (`sim_collision::pill`: `sweep`, `slide`,
`contacts`), the move of a Halo 3 biped's `pill_shapes`
([h3-bipeds.md](../../games/h3/bipeds.md), "Collision"). It plays no part in the
guest's query: a game's step calls it. It is float math over the faces, exact
for face contacts and early at edges and corners.

## Order of operations

The kernel follows retail's order in every float operation and every
compare:

- Point side: `((nz*pz + ny*py) + nx*px) - d`. A result of `>= 0` takes the
  front child.
- Split: the node's side at `t0` and at `t1`. The near child is walked
  first. The far child is walked only if the split fraction
  `-(plane_distance_at_start / dot(delta, normal))` is still below R's fraction. The context's
  plane word is set to the node's plane (sign-extended) before the far side.
- Leaf states: solid 3, leaf flag bit 0 gives 2, else 1. Query bit 0 with
  a previous state of 1 or 2 entering solid matches against the previous
  leaf. Bit 1 with a previous state of 3 entering 1 or 2 matches against
  this leaf. Without bit 2, a previous state of 2 entering 2 matches two-sided
  (against the previous leaf when bit 0 is set). Each non-solid leaf that completes without a hit is
  listed in R. After 256 entries, R's `+0x418` keeps the last one.
- Matcher: the leaf's references in order. A reference's plane must be the
  split plane, and its 2D tree is walked to a surface. Surfaces with flag 2
  under query bit 3, or with flag 8 under bit 4, are skipped. A one-sided
  match takes the first surface. A two-sided match needs the ring test, and
  the kernel bails if the surface is `-1`.
- Ring test: the projection row is `2*axis + ((n[axis] > zero) != flip)`.
  `axis` is z if `|nz| >= |ny|` and `|nz| >= |nx|`, then y if
  `|ny| >= |nx|`, else x. The `u`, `v` axes come from the guest's table at
  `0x440b94`, read at decode time. The breakable check is inside it:
  `mask != 0`, surface flag 8, and `(breakable as i16) < (count as i16)`,
  with bit `mask[b >> 5] & (1 << (b & 31))`. Short cached rings use
  four-edge groups with precomputed deltas and the reference's projection
  row. A packed range failure replays the scalar test in guest order to
  preserve early rejection. Long or uncached rings use the scalar test.

## Floats

Every entry runs its SSE arithmetic and compares in
`sim_core::det::Fp::guest(mxcsr)`, for any operand. An operation whose
operands are zero or of magnitude in `[2^-63, 2^63)` takes the host
result, which rounds once under nearest-even on both host architectures;
every other one (NaN, infinity, subnormal, huge) runs on the `simd`
crate's SSE model, which rounds and raises flags as the MXCSR says. Each
`comiss` goes through `Fp::comiss`: its operands raise IE or DE as the
instruction does, and an unordered result branches as ZF, PF and CF all
set do (`jb` and `jbe` taken, `ja` and `jae` not; `bsp::non_negative`,
`bsp::above`, the sphere's tests). The `sim-collision` tests
`the_walks_run_operands_off_the_fast_path_under_the_guest_state` and
`guest_state_runs_exceptional_inputs_as_the_compares_branch` cover a
plane component of `1e-30` and NaN inputs. A `ucomiss; lahf; test ah,
44h; jnp` (141590's scale tests, J's parallel test) goes through
`Fp::ucomiss`: only an ordered equal takes it, and only a signalling NaN
raises IE. `Fp::new` keeps the exact-or-decline rule (`float`) for the
read-only callers outside the entries.

x87 sequences run on `sim_core::det::X87` under the guest's control
word: a value the host holds exactly stays an `f64` on the host path,
with inexactness from an error-free transform; anything else (NaN,
infinity, subnormal, near overflow, extended precision, rounding other
than nearest) runs on the `x87` crate's model. `Chain` values in a
`det::checked_guest(mxcsr, control, ..)` region use it, so F, G and H
take any operand and every precision control. E, I and J call it
directly for their `fld; fabs; fcomip`, `fdivr` and `fistp` steps.

The matcher's projection row (`bsp::pick`, the same sequence as
`0x00120850`) is decided once per BSP for any normal: the absolute
values go through x87 `fld; fabs; fstp`, then `fcomip` and `comiss`,
unordered counting as below. A NaN or subnormal component raises IE or
DE each time the matcher runs; `Ref::flags` records which, and the
matcher raises them into the MXCSR and the x87 status word under the
guest's state (`Bsp::vector_test_under`). `Bsp::vector_test` declines
such a reference (`float`). The `sim-collision` tests
`nan_and_subnormal_normals_get_the_guest_row_and_its_flags` and
`the_matcher_raises_a_subnormal_normal_under_the_guest_state` cover it.
A packed ring test stands only when it raised no flag the walk had not;
otherwise the scalar test runs in guest order.

The split's divide, sign change and binary32 store can round.
`det::x87_neg_quotient_under(control, a, b)` takes operands off the
fast path to the `x87` crate's model under the guest's control word and
returns the stored bits and the flags raised; the adapter ORs them into
the x87 status word (`Outcome::x87_flags`). On the fast path
`det::x87_neg_quotient` computes it as a host f32 division. That gives the
same bits in all three precision controls: the quotient is rounded once to
24, 53 or 64 bits and then to 24, and since 53 >= 2*24 + 2 the double
rounding equals a single rounding. PE is set when the f32 quotient times the
divisor, computed exactly in f64, differs from the dividend. The adapter
then ORs bit 5 into the x87 status word. The `sim-core` test
`negated_quotient_matches_the_x87_in_every_precision` checks this against
the `x87` crate for controls `0x007f`, `0x027f` and `0x037f`.

The bridge first checks the MXCSR and x87 exception masks, the x87 error summary and the reserved precision setting for every native entry. The arithmetic has further requirements.

- MXCSR has every exception masked and rounds to nearest
  (`det::guest_env`); PE may be clear, as in the live game's `0x1f80`.
  The kernels' SSE arithmetic runs in `det::Fp::guest(mxcsr)` (FTZ and
  DAZ act as the MXCSR says); G and H run theirs in a
  `det::checked_guest` region, whose operations off the checked path
  take the `simd` model. An answer leaves the MXCSR with the flags
  retail's instructions raise.
- For E, F, G, H, I and J: the x87 control word masks every exception
  and rounds to nearest, in any precision (`det::x87_env`), and the
  registers the sequence pushes are free. PE may be clear. Their x87
  steps run on `det::X87`, and the commit ORs the exception flags they
  raised into the status word (`Raised`, `Prediction::x87`,
  `Plan::x87`), as retail does.
- For the C and D candidate adapters: the x87 control word masks every exception,
  rounds to nearest and does not use the reserved precision setting; the
  status word has no error summary; and at least two registers below the
  top of the stack are free in the tag word.

`det::checked` supplies scalar operations that execute inside a scoped
host status check. It restores the incoming status on return and unwind.
Invalid, divide-by-zero, overflow and underflow decline the result. The
operand guard accepts normals and signed zeros. The result guard also
declines the smallest normal to cover differences in tininess detection.
`det::Chain` keeps a single- or double-precision x87 working value
through arithmetic, comparison and conversion. Outside a guest region,
reserved and extended precision decline general chains. F runs its six
conversions as chains in one `checked_guest` region
(`Corners::convert_guest`): a value `fistp` cannot represent stores the
indefinite `0x80000000` and raises IE, as the guest does.

`collision.stats` reports the complete MXCSR and x87 control words
observed at A–E, including calls declined at dispatch. Differences between
two snapshots give counts for the intervening level. An active native B also counts the A entry it executes internally. Waterworks and
campaign distributions require the coordinator's runs.

## Clobbers and dead stack

A and B preserve or reproduce **every guest register and stack byte**.
A writes ECX (the selected node cursor), EAX (the leaf), XMM0–2
(zero, signed distance, x product) and the final logical flags. Its
pushes save ESI at entry ESP−4 and EDI at ESP−8. B saves EDI at ESP−4.
When it calls A it also leaves the return PC `0x11befb` at ESP−8, ESI at
ESP−12 and EDI with its low word replaced by the BSP index at ESP−16.
The no-structure, solid and leaf exits each reproduce the final flags.
On a leaf, B returns with EAX holding the sign-extended cluster index,
ECX the structure and EDX the leaf table.

C and D return the hit in AL. The candidate adapters reproduce the
callee-saved registers, return address, MXCSR, live x87 registers, tags,
TOP and x87 exception flags, including PE on an inexact divide or store.
Their last flag-producing instruction adds 0x28 (C) or 8 (D) to ESP.
The differential excludes ECX, EDX, the high 24 bits of EAX, XMM0–7,
x87 C0–C3, x87 bookkeeping pointers/opcode and the contents of empty x87
slots. The frame exclusions are bounded as follows.

| Entry | Below entry ESP | Argument slots used as scratch |
|---|---|---|
| C | 0x3c to D plus D's bound | first argument at ESP+4 |
| D | 0x28 per nested near-child call, plus 0x90 at the deepest matcher and ring test | within ESP+4 through ESP+0x13 |
| F | 4 for EBP, up to 15 of alignment, 0xa4 to the root interpreter's saved registers, 0x54 per self-call | none |
| G | 0x14, or 0x460 + 0x2c·k when a portal test ran at depth k | within ESP+4 through ESP+0x17 |
| H | 0x448, plus G's figure when it floods | within ESP+4 through ESP+0x1f |

A handled D call has at most 255 nested calls beneath its initial frame.
The deepest leaf has 0x30 bytes through entry to the matcher, another
0x48 through entry to the ring test and 0x18 in that test. The four-byte
return slot remains in the comparison for both entries.

F preserves EBX, EBP, ESI and EDI and returns with ESP 0x10 above its
entry value. Its epilogue (`pop esi; mov esp, ebp; pop ebp; ret 0xc`)
changes no flags, so EFLAGS are those of the root interpreter's
`add esp, 0x38` at `A − 0x94`, where A is the entry ESP − 4 rounded down
to 16. The adapter replays them. EAX, ECX, EDX and the x87 condition
codes hold the interpreter's last scratch values and are not replayed.
A native query nests at most 256 self-calls (`depth` beyond that). The adapter
checks the window for the nesting the query actually reaches.

`preflight::Outputs` checks the writable output ranges and the span used
by the lifted stack, and gathers the return address before commit. It
compares physical backing ranges so virtual aliases cannot hide overlap
with the BSP, point, segment, lookup tables or the mask words actually
read. On an alias decline the world invalidates cached BSPs before the
original can write into their sources.

### Call-site scan

Direct calls in the executable text, identified by instruction address:

| Entry | Direct call sites (hex) |
|---|---|
| A | 2b734, 86d6d, 86d81, 86de8, c093c, 11bef6, 11bf9e, 11bfcc, 125a2b, 168dfa, 168f5a, 169eb5, 169ede, 169f46, 16a01c, 16cf12, 16cf7a, 16f317, 173f78, 178a85, 17b9f8, 17c31c, 17d3b3, 1a5396, 1af6db, 1e16b4, 1eff02, 21de58, 261835, 26d901, 26da7b, 272b47 |
| B | 2c579, b863d, b864f, bf540, bf583, c309a, c30cd, fce26, fceca, fd12b, 1167b2, 11c72a, 1259b7, 127805, 132c74, 138a76, 14f165, 1694f7, 1697b0, 169f2c, 16a000, 16ee56, 16f052, 16f148, 171752, 171859, 17273c, 17c455, 189ca9, 18c54d, 18cca5, 18cce8, 1d5007, 1e15e7, 2022bd, 2115b4, 21a166, 21ce0c, 228651, 24704b, 24707b, 2a04a1, 2a070c, 2a081d, 2a08ff, 2c0f20 |
| C | 1693c0, 16987c, 1f52a7, 1f5358, 221ed9, 221f3d |
| D | 1de6b8, 1de7d8, 1f01e4 |
| E | 169c71 |
| F | 2df659 |
| G | bb0e4, 132dbc, 14a68b (itself), 17e4e9, 180bb8, 1cace3 |
| H | d6d09, 1095c2, 1155ff, 119cf3, 11c757, 150954, 1511b7, 1ac697, 2c0f4e |

All six direct C callers test AL immediately. The outer vector wrapper
at `0x1de6b8` forwards D's AL and restores its frame. The recursive
caller at `0x1de7d8` and the model trace at `0x1f01e4` test AL.
An immediate test of AL leaves the rest of the volatile state live.
For example, a C miss can forward ECX, EDX, upper EAX and XMM values
through `0x16942b` into the callback that returns at `0x244c9b`.
The audio path can forward XMM1–7 through `0x222146` and `0x221d99`.
D's model trace can forward EDX and XMM registers through `0x1f0228`.
A whitelist of these direct return addresses would still admit those
paths.

| Path | What the answer leaves |
|---|---|
| C or D unsplit walk, no surface lookup | every register and stack write replayed; a direct D leaf keeps the incoming XMM values |
| C or D crossing planes, no surface lookup | the [crossing exit](#crossing-exits) |
| C or D reaching the matcher | AL, R, D's context, PE and the epilogue's flags (`sim_collision_bridge::bsp::commit`); ECX, EDX and XMM0–7 keep their entry values, not the matcher's scratch the callers above could forward |
| G contested, E populated | their outputs the same way, without the scratch state |

A/B have no caller-liveness prerequisite.

F's direct caller `0x2df640` returns at once through `mov esp, ebp; pop
ebp; ret 8`, which reads none of F's scratch state. It is a virtual
method: the shape vtable slots at `0x455ee8` and `0x455f88` hold it, and
the structure shape's override `0x1eea50` (slot at `0x456190`) calls it
directly at `0x1eea6d` and next reads only EDI, which F preserves. Callers
through the vtable follow the thiscall convention of a method with no
result, under which EAX, ECX, EDX, EFLAGS and the x87 condition codes do
not survive the call. F is installed on that basis.

### Crossing exits

A crossing exit is a C or D walk that splits at one or more planes and
reaches every leaf without the reference matcher. Every such walk misses.
The kernel records the guest's steps in order
(`sim_collision::bsp::segment::Step`). The adapter
(`crates/engine/sim-collision-bridge/src/bsp/crossing.rs`) replays them over
the instruction sequence of `0x1de630` and `0x1de6d0` and rebuilds:

| State | Source in the replay |
|---|---|
| EAX, ECX, EDX | the last plane test, crossing, far step or leaf tail |
| XMM0–3 | the last plane test's four values, or the split a frame stopped on |
| EBX, EBP, ESI, EDI, XMM4–7, MXCSR | entry values (saved and restored, or untouched) |
| EFLAGS | the outer `add esp, 8` (D) or `add esp, 0x28` (C) |
| x87 | PE on an inexact split; TOP and tags unchanged |
| Stack | every frame's saved registers, locals, argument slots and return addresses, the wrapper's context, in guest order |

The exit answers every crossing call. The differential compares it with
the lifted entry over AL, R, D's context, all general registers and ESP,
EFLAGS on the defined bits, MXCSR, XMM0–7, the x87 control word, status
outside C0–C3, tags and occupied registers, and the stack from 0x40 below
the deepest frame write to the argument slots.

Contents of empty x87 registers and the condition codes are not replayed,
as for the other C and D exits. D under the wrapper (return `0x1de6bd`)
or its own recursion (`0x1de7dd`) takes the matcher path's commit, since
the frame it would replay is its caller's. `collision.stats` counts the
crossing exits under `vector.answered` and `context.answered`.

### Status-instruction census

The census counts instruction starts claimed by the static analyser
(`h2 fpstats --root 0x12190`). A linear decode also interprets embedded
data and unclaimed section bytes as instructions. For example, the apparent
x87 saves at `0x397565` and `0x39a8b0` in WMADEC have no instruction claim
in `h2 analyze --explain`.

All 23 `stmxcsr` sites save to a stack slot and reload a modified word.
Static disassembly gives three uses of the saved value:

| Effect on reload | Store instruction addresses |
|---|---|
| Mask all six exceptions | `0x535a2`, `0x53f60`, `0x182292`, `0x18294b`, `0x183983`, `0x1c2cc4`, `0x1c3dbd`, `0x1c5337`, `0x1d4926`, `0x1d5145` |
| Clear all six sticky exception flags | `0x535db`, `0x53f81`, `0x1822b7`, `0x182976`, `0x1838d4`, `0x183bce`, `0x1c2d0a`, `0x1c3de2`, `0x1c5374`, `0x1d50da`, `0x1d541c` |
| Set flush-to-zero, preserving the remaining bits | `0x339acf`, `0x339e9f` |

The saved bits reach guest memory at each store. Preserving MXCSR at A–D
keeps those writes exact. The FTZ sites establish that code can enable
flush-to-zero. Only a run can say which MXCSR reaches a collision query.

The analyser claims two `fnsave` and no `fnstenv` or `fxsave`. Both CRT
paths allocate a local record with an eight-byte result followed by a
108-byte save area. At `0x372e7c` and `0x373825` the preceding x87 stores
supply the last-instruction and operand addresses. The helper at `0x3738a8`
uses its two floating-point arguments and writes its result to the first
eight bytes. Its caller restores the save area at `0x372e88` or `0x373830`,
then loads the result. Neither path decodes the saved condition codes.
The saved words still exist in the local stack image.

Exception flags also have direct consumers. The CRT routine at `0x3212c5`
reads the x87 status, clears exceptions and maps bits 0–5 through `0x32128c`.
The status reader called at `0x3244ef` supplies the low exception bits;
the clear routine called at `0x3245f7` has its return value discarded.
The reads at `0x328040`, `0x328099` and `0x3734d7` test PE. Entries C and D
therefore reproduce PE even with all exceptions masked. This census covers
the claimed save instructions. It does not prove condition-code liveness
through every indirect caller or exception path.

## Bails and stats

A bail in any entry is a gap `collision: <entry>: <reason>` (neutral answer, `H2_GAPS=panic` panics) (`sim-bridge`
`collision_unhandled`; an `env` names the MXCSR and the x87 words); no
lifted body runs the call, including under a debugger trap. A bail in I after a callback has run is the same gap: the
walk cannot be handed back to the lifted interpreter mid-query. Each
bail is also the thread's last (`sim_collision::take_bail`), which the
hook reads for the panic.

| Reason | When |
|---|---|
| `env` | MXCSR or the x87 environment is outside the checks above |
| `float` | a read-only caller outside the entries (`Fp::new`, `Bsp::vector_test`) met an operand off the exact path |
| `fault` | an unreadable input, unwritable output or unusable stack range |
| `data` | invalid block sizes or indices, a ring that cannot be decoded, a walk exceeding the available node count, or an epoch change during decode; for F, a bad program size, an array size past its capacity, a reached trap, a `guest_only` program, or an inverted or far box |
| `depth` | the walk went deeper than 256 levels, or F's query nests more than 256 self-calls |
| `alias` | overlap, or a physically contiguous span cannot be established |
| `trap` | only the parity comparisons (`vector_parity`, `source_audit`, the agent's trace query) decline under a trap; no hook reports it |
| `budget` | the essential decoded BSP and its index entry exceed the remaining map budget, or the index is full; for F, the decoded tree does not fit or 16,384 programs are held |
| `grow` | F's array is full and the growth `0x2d91d0` would take a memory-system route `sim_havok::mem` does not model (another dispatcher, a null block, the overflow object) |
| `narrow` | an id does not fit the guest field a query writes it to (`sim_collision::bsp::boundary`) |

`CollisionWorld` decodes each BSP on first use and keys it by address. It
compares the 16 header words on every lookup. The runtime adapter watches
the physical pages backing those words, the eight blocks, ZERO and the
projection rows, and keeps a copy of those bytes
(`sim-collision-bridge/src/sources.rs`).

The watch is a page's, and ZERO and the
projection rows share `.data` pages the game writes every tick, so a
written page discards the previous generation only when it changed one
of the watched bytes. Writes through a virtual alias count. A changed
mapping discards the generation.

For alias checks, `sim-collision-bridge/src/preflight.rs` caches large
physical spans by layout, address and length. Each query compares those
spans with its own outputs and stack. A trap bypasses the cache.

With [BSP reuse](../../runtime/switches.md)
enabled, the live guest and its journaled views share a mapping identity.
On a write-watch epoch change the adapter compares every saved source byte
against RAM before retaining a generation and arms a separate watch when
switching guests. The comparison covers edits during a seat and changes
between seats, including undo, which clears dirty bits.

A new BSP generation drops the BSPs, the cluster table and the portal graph, not
the MOPP trees, which carry their own revision (below). The numbers are
in [the cache churn note](notes/2026-12-03-collision-cache-churn.md).

Expanding the source index beyond 1,024 distinct BSPs starts a fresh subscription. The cache also drops when
`EPOCH` advances (map load, structure switch, snapshot load). The index
remembers invalid headers and BSPs too large for an empty world. A change
in the header permits a fresh decode. The fixed-capacity charges are 96
bytes per allocated address record and 512 per retained BSP owner. Both
cover the host layout, including padding and Arc bookkeeping. The index
grows geometrically to at most 32,768 named BSP addresses per generation.

`Stats.bytes` adds these charges to the allocated array capacities, the
packed cluster table and the MOPP trees (nodes and the kept bytecode). The 32 MiB limit covers live map allocations
owned by the cache. Decode scratch, completed generations held by callers,
process-wide counters and runtime write-watch infrastructure are separate.
The first overflow drops expanded ring arrays across the active world.
Borrowers keep the same essential BSP arrays. The scalar matcher reads
edges and vertices in guest order and validates bounded closure. A
structure table that cannot fit uses the live cluster word. A BSP whose
essential storage cannot fit declines before writing guest state.
Admission runs again after concurrent decodes finish. The agent API serves
the byte totals, fallback counts and FP distributions through
[`collision.stats`](../../extensions/agent/agent-api-checks.md#collision-the-native-collision-world).

## Tests

```sh
cargo test -p sim-core
cargo test --release -p sim-core det::
cargo test -p sim-collision
cargo test -p sim-collision-bridge
cargo test -p sim-bridge sim_native
cargo test -p agent collision
cargo test -p guest-layout
H2_XBE=/path/to/default.xbe cargo test -p engine --features differential --test it sim_collision_differential::
H2_XBE=/path/to/default.xbe cargo test -p engine --features differential --test it sim_collision_differential::mopp_ray -- --nocapture
```

The G and H cases (`cluster_flood_matches_the_guest`,
`cluster_flood_ties_match_the_guest`, `object_visit_matches_the_guest`)
run the `sim_physics` spatial ports as a third arm, with the lifted entry
calling the port on a copy of the guest. Half the random floods and the
single-precision tie floods enter with the x87 PE clear, and the status
word's PE must match the guest's. `spatial::contested_spatial_calls_match_the_lifted_guest_from_pe_clear`
runs the installed dispatch on a contested flood and a flooding visit
from the live game's MXCSR `0x1f80` and a clear status word.

The synthetic differential runs each entry against the lifted instructions
on the IR interpreter, with a cold and a warm world and the earlier
per-function port where one exists. It verifies that a declined call
preserves the entire CPU and memory. Cases exercise plane ties, unusual
float inputs, all precision controls and a partially occupied x87 stack.
Every C and D case with a crossing exit also compares that exit with the
guest's return. `crossing::crossing_exits_match_every_register_and_stack_byte`
writes the exit ungated on plane chains up to six deep, both ways through
(far-child loops and nested near calls), with stopped frames, full leaf
lists and solid ends, and compares every register and stack byte.

F's cases are random programs over every opcode class
(`sim_collision::synth::random_mopp`) and `mopp::build` programs, boxes
on frame-cell edges, and each decline path: extended or directed
rounding, NaN, inverted and far boxes, a full array, and a key area over
the VM, the code or the dead stack. Half enter with the x87 PE clear;
`mopp_box::tests::pe_clear_is_admitted_and_set_only_by_a_rounding_conversion`
checks that the commit sets it exactly when a conversion rounds.

I's cases (`mopp_ray::check_cast`) run the setup and the interpreter
lifted with invented callbacks answered by the run loop: the instanced
collection method or another, a child ray method that lowers the
collector's fraction for some keys, and a filter that rejects some. The
same callbacks then answer the calls `CollectorCast::next` describes on
a copy of the fixture; the ported callbacks have unit tests of their own
(`mopp_ray::callbacks::tests`). Every callback's target, registers, arguments and temporary
body, the keys the collection got and every byte above the stack must
match. Programs are random and hand-written over every opcode family,
with rays on and across their thresholds, in single and double
precision, and some callbacks change the VM's inputs.

E's populated cases (`populated_instance_cluster_against_the_lifted_callbacks`)
run `instance::trace` beside the lifted entry and compare AL, the
callee-saved registers, the result, every instance mark slot, the code's
reference count and `fs:[0]`. J's cases
(`structure_liquid_and_reference_order_match_the_lifted_query`) run
`query::query` and compare AL, the callee-saved registers and every byte
the guest left outside its frames, the flags argument included.

The ignored BSP sweeps compare points and segments on structure and object
BSPs, and locations on structure BSPs. The segment sweep compares the C
record, samples D’s full context, and checks all registers and frame bytes
on a straight native exit and on each crossing exit. It reports per-map decoded storage and
bails and compares the largest active structure plus all local object BSPs against the map budget. Give the test the owner's disc and XBE. No disc payload is emitted.

```sh
H2_DISC=/path/to/halo2.iso H2_XBE=/path/to/default.xbe cargo test --release -p engine --features differential --test it sim_collision_differential::disc::every_disc_bsp_point_matches_the_guest -- --exact --ignored --nocapture
```

The MOPP sweep covers structure, cluster, `coll` and `phmo` programs. It compares 400 boxes per
program with `mopp::boxvm` (the mopp.md sampling) and runs one box in ten
through the adapter and the lifted entry. It prints each program's
bytecode and node counts and the bails by reason.

```sh
H2_DISC=/path/to/halo2.iso H2_XBE=/path/to/default.xbe cargo test --release -p engine --features differential --test it sim_collision_differential::mopp_box::every_disc_mopp_box_matches_the_guest -- --exact --ignored --nocapture
```

The owner-disc ray sweep compares 400 rays per cluster program. The
placement sweep checks each instance’s inverse against the lifted helper.
Run the ignored collision suite with the owner’s ISO and XBE.

```sh
cargo test --release -p engine --features differential --test it sim_collision_differential:: -- --ignored --nocapture
```

## Gaps

The matcher path, the contested flood, the populated cluster and J
return with the callers' volatile registers at their entry values, not
the lifted scratch some callers forward ([Call-site scan](#call-site-scan)).
E, I and J do not track their walks' PE. A crash names either.
