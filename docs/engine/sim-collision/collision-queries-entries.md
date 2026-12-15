# Collision queries: entry contracts

Status: Built.
Part of [collision-queries.md](collision-queries.md): the per-entry contracts for E, F, G, H, I and J and the object-reference sphere pretest.

### Entry E - instance trace of one cluster

Entry E answers both paths in Rust (`instance::trace`). The signed count
≤ 0 exit replays the saved frame, scratch registers and final compare
flags without reading any query argument. A positive count runs the
cluster's MOPP ray and the terminals below (`instance::populated`) and
writes the marks in visit order, the nearest hit's fields and `al`; the
callee-saved registers, the code's reference count and `fs:[0]` keep
their entry values. The ABI at `0x244980` is a cluster index in `eax`, a
start pointer in `esi`, a delta pointer in `edi`, and three stack words
at entry ESP +4, +8 and +12 (query flags, BSP filter bits, result pointer).
`al` returns whether any terminal hit. Both exits pop the three arguments.
The cluster record is at `[[0x4e0348] + 0xa0] + 0xb0 * cluster`. The signed
count is at cluster +0xa8.

J's planner follows the same positive path through the cluster MOPP,
live breakable words, inverse placement transform and definition BSP,
and carries terminal marks and fraction changes across clusters in
visit order.

With a positive count, E uses the code object at cluster +0xac. It sets
the ray endpoints to start and start + delta (one binary32 add per axis),
and initialises the collector's limit from result +4. The collector path
in `0x301800` uses the stack-local collection, child and collector methods
`0x244bb0`, `0x244be0` and `0x244c10`. The early-out fraction feeds back
into the walk after each terminal.

1. At `0x244c21`, the mark index is the **signed low 16 bits** of the
   terminal key. Compare the word at `0x4e7c20 + 4 * index` with the epoch
   at `0x4e7c1c`. A duplicate returns immediately. Otherwise store the
   epoch *before* testing the placement. Within a query, a later terminal
   sees all earlier marks, including marks for misses.
2. `0x1691a0` uses the **full 32-bit key** for placement addressing
   (stride 0x58) and the result's instance field. The definition index
   is the signed word at placement +0x34 (definition stride 0xc8).
   A native implementation must validate both indices before using them.
   `0x1689b0` consults definition data and, under query flag 0x40000,
   can also consult the active structure's table at +0xc4/+0xc8. Next
   come the sphere test at `0x11e5e0`, the inverse at `0x141590`, the
   start and delta transforms and the live breakable mask at `0x183fc0`.
3. Entry C tests the definition's BSP (+0x70) with breakable count 8
   and the limit read again from result +4. A miss leaves the result
   alone. On a hit, `0x1693d4` sets type 3, stores the mapped material
   as a word at +0x24, sets +0x38 and +0x40 to −1 and writes the key at
   +0x3c. `0x168b40` copies the fraction to +4, transforms the hit plane
   into +0x28..+0x37 and copies R's +8..+0x17 to +0x4c..+0x5b.
   Other result bytes, including padding and the hit position, retain
   their entry values. The caller computes the hit position.
4. A hit sets the collector's hit byte. Under flag 0x10000000 the new
   collector limit is positive zero. Otherwise the new fraction replaces
   the old limit only on a strict ordered decrease (`0x244c72`).

**Large structures.** The guest mark table ends before player globals at
`0x4e8c20` and has 1,024 slots. Entry J tracks additional 16-bit
placement indices in a set shared by all clusters of that query.
Every first visit still checks the index against the placement block.

Only guest slots participate in epoch reads and writes. The breakable
table has the same limit, so extended placements keep their surfaces
intact. A standalone E call lacks a query-wide set and declines an
out-of-range mark.

**Transient writes.** The shape constructor and destructor temporarily
change the exception-handler link at `fs:[0]`, the stack-local child
reference count, and the dword at code object +0x24. At `0x3009c0` a
decrement to zero calls the guest allocator. The native path elides the
increment and decrement: it needs a nonzero entry count and these words
apart from the result, marks and inputs, and declines (`data`, `alias`)
before any mark or result write otherwise.

**Caller and frame.** A relative-call and jump scan of the executable
sections finds one direct call, at `0x169c71` in `0x1697c0`. Its return
at `0x169c76` immediately tests `al`. The caller resets `xmm3` on both
the first-hit exit and the continue path. It addresses its own locals
above the consumed arguments. E preserves the callee-saved integer
registers. The taken path can write the other integer registers, arithmetic
flags, XMM0–7 and x87 status. Some volatile values can survive the caller's
return. This call site alone does not establish their liveness outside J. The
native path leaves them at their entry values.

If S is entry ESP and A is S−4 rounded down to 16 bytes, E's local base
after saving EBX is A−0x110. On the supported callback path the first
`0x3009e0` enters at A−0x230. Each nested ray call enters 0x1c0 bytes
below its parent. With d active ray frames (d ≥ 1), entry C in the
terminal callback enters at A−0x710−0x1c0·d. C's dead-window bound applies
below that address. The native E's alias check spans that whole window
(`0x710 + 0x1c0·MAX_FRAMES` plus C's bound) and both walks' sources. E's
three argument words are read-only. The status-save sites are catalogued below. The precision controls reached in a running match require an entry histogram.

### Entry F - MOPP box query

The only direct caller is the MOPP shape's slot `+0x30` (`0x2df640`,
call at `0x2df659`), which passes its code pointer, the AABB and the
`hkArray` of keys, with the VM on its own stack. F writes the array
pointer at VM `+0`, the code pointer at `+0x30`, then for x, y, z
converts the minimum and the maximum coordinate. Each conversion is
`fld p; fsub origin; fmul scale; fstp m32; fld m32; fistp; dec`, with the
origin at code `+0x00` and the scale at `+0x0c`. The minimum corner goes
to VM `+0x20..+0x28` and the maximum to `+0x10..+0x18`; the fourth lanes
are not written. F then builds the interpreter's root state on its stack
(`H = (hi >> 16) + 1`, `L = lo >> 16`, zero offsets, key offset,
bits and property) and calls `0x2ff8b0` on the bytecode at code `+0x30`.

The kernel is `sim_collision::mopp`. `CollisionWorld::mopp` decodes a
program once, by code pointer, into a tree of splits, diagonals, bounds,
terminals and traps with the interpreter state folded into full-precision
thresholds (the table in [the design](sim-rewrite-collision.md#43-mopp-tree)).
`Tree::query_box` walks it low side first and returns the keys in the
interpreter's order with the deepest nesting of its self-calls. The
adapter (`sim_collision_bridge::mopp::mopp_box`) appends the keys at
`data + 4 * size` and stores the new size when there is at least one key.
The interpreter appends one key at a time and calls the array's grow
routine `0x2d91d0` when `size == capacity & 0x7fffffff`. The adapter does
the same on a journal: twice the size (one when empty) from the memory
system `[0x480118]` through `sim_havok::mem`, the old keys copied, the old
block freed when owned, then the header. A route the allocator model does
not cover bails with `grow` before any write. The key
write span must also be physically disjoint from the VM, array descriptor,
return slot and guest frame.

Two conditions keep the folded thresholds exact and are checked per call.
Every full-precision corner lies in `[-2^28, 2^28)`, so no 32-bit frame
value or diagonal sum the interpreter forms can wrap. Every axis has
`lo <= hi`, because the one-plane split takes its low side whenever
`H <= S` without looking at `L`. A box outside either is `data`. A
reached opcode the interpreter faults or asserts on (outside its table, a
property slot past its state, an operand past the program's size, a
rescale past shift 0) is a trap node and bails `data`. Property 0 writes
(`60`, `64`, `68`) land in the stack state and never reach a key, so
they fold away. A program that unfolds past 16 nodes per bytecode byte is
held as `guest_only` and every query on it bails `data`.

The world keys each tree by code pointer and compares the origin, scale
and size words on every call; the reference count at `+0x24` is not part
of it. The runtime adapter watches the pages under each program with its
own subscription (`collision-mopp-sources`). The reference count shares
those pages and moves whenever the engine wraps the code in a shape, so a
dirty page does not drop the trees: it moves a generation, and a held
tree compares its bytes with the guest's before its next use. A changed
program decodes again.

### Entry I - general MOPP ray

The tree shape's ray slot (`0x2df720`) builds the ray VM on its stack and
calls I with the shape's collection and code and its own three arguments.
I fills the VM (sim-rewrite-collision.md, "Ray VM at entry I"), computes
the root frame and segment, and calls the float interpreter `0x3009e0`
with `ecx` the VM and the stack holding the frame, the bytecode pointer
(`code + 0x30 + pc`) and the segment; `ret 0xc`. Each terminal calls the
optional filter (input `+0x24`), the collection's child method (vtable
slot `+0x34`, `key` and a buffer, `ret 8`) and the child's ray method
(slot `+0x24`, `ret 0xc`), then reloads the fraction from the collector.

The kernel is `sim_collision::mopp::ray`. `Ray::root` is the setup:
`one / scale` stored, the root scale `scale * [0x45dcac]` stored, and both
ends as `(p - origin) * root_scale` in packed binary32. `RayWalk` walks the
bytecode the world holds for the code pointer (the same `Tree` and
revision as F) and yields each interpreter call (`Event::Enter`: pc, frame,
segment) and each terminal key; the caller passes the fraction the VM
holds before each step. It replays the original's float sequences for
any operand: the x87 ones on `det::X87` under the guest's control word
(single, double or extended), the packed SSE ones on `Fp::guest`.
`RayWalk::raised` holds the MXCSR and x87 flags they raised; the bridge
writes them back after each step.

I runs in Rust (`sim_collision_bridge::mopp::CollectorCast`, driven
by `sim_bridge::sim_native::mopp_ray`):

1. Check MXCSR, the x87 environment (three free registers) and the
   precision, read the arguments, the code's tree, the constants, the
   ray and the collector's fraction, and write the 0x68-byte VM as the
   setup does.
2. Walk to the next terminal. Its stack address is the root
   interpreter's (entry ESP − 4, rounded down to 16, − 0x210) less 0x1c0
   per open interpreter level.
3. Run the filter (input `+0x24`) when there is one, then, if its byte
   accepts the key, the collection's child method into the buffer at
   terminal `+0xa0`, then the child's ray method with the temporary body
   at terminal `+0x60`. Each runs in Rust
   (`sim_collision_bridge::mopp::ray::callbacks`), chosen by the address
   its vtable slot holds (table below). Reload the VM's fraction from the
   collector and continue the walk.
4. When the walk ends, return with `ret 0x14` and the caller's EBX, ESI,
   EDI, EBP.

After each callback the walk checks what it decoded against the guest.
The code's bytes (`mopp::Source`) must be unchanged, as must the VM's code
and inverse scale, both ray ends and the float constants. The write watch's
revision is page-granular and only says when to compare: the code shares
its page with data the callbacks write on every ray, so a moved revision
with the same bytes carries on (`Setup::check_code`). A callback that
rewrites the code itself declines (`data`, "collector walk inputs").

No callback runs in the guest. A slot that resolves anywhere else is a
named gap (`logging::gap!`, [switches](../../runtime/switches.md)
`H2_GAPS`): a child ray, convex cast or collector with no port is a miss
for that shape, and the walk goes on; any other slot is a `data` bail,
which I's hook logs as a gap and answers with no hit. The targets
(**E**, `h2 disasm` and the XBE's vtables):

| Slot | Address | Object | Port |
|---|---|---|---|
| filter `vt[0]` | `0x2df8f0` | the group filter's ray interface (filter `+0x10`, vtables `0x41258c`, `0x4555d8`) | bit `info & 31` of row `[ray input +0x20] & 31` at `+0x0c`; the info is the collection's `vt[+0x38]`, `0x11ca70`, always 0, or a list collection's (`0x2fc1e0`) `[[coll+0x0c] + key * 8 + 4]` |
| collection `vt[+0x34]` | `0x1ef950` | the level (`0x4560f8`, tree `0x456160`) | key filter `0x1ef3e0` (types 1 to 5); a rejected key gets the empty shape `0x456134`; type 1 the surface polygon (`0x1edd00`, flag 1, owner -1, tail the key); type 2 the transform shape `0x4553f0` (`0x2de890`) over the instance definition's tree (collection `[def+0xb4]`, tree at `+0x40`) with the placement as its transform (`0x181f80`, no scale); type 5 (`0x1ee500`) the definition surface's polygon under the placement (flag 0, the collection's owner, tail the key); types 3 and 4 `0x1ef070`, below (0, 6 and 7 index past `0x1ef3e0`'s jump table and refuse, `data`) |
| | `0x2fc1d0` | a list collection (`0x455e00`, `0x455fc0`; an array of eight-byte elements at `+0x0c`) | returns `[[coll+0x0c] + key * 8]`, the element's shape; the buffer is untouched |
| | `0x1ee4d0` | an object BSP (`0x456194`, tree `0x455f58`) | the surface polygon, owner `+0x30` |
| | `0x244bb0` | instanced geometry (`0x459e0c`, entry E's tree) | the shape `0x459de4` naming `+0x0c` and the key |
| child `vt[+0x24]` | `0x2fbe90` | a shape collection as a child (`hkShapeCollection`'s ray: the list `0x455e00`/`0x455fc0`, e.g. a `phmo` list body; the object BSP `0x456194`; the level `0x4560f8`) | every key from `vt[+0x2c]` by `vt[+0x30]` (below); with the input's filter `+0x24` set, its `vt[0]` verdict at `S+0x1f` gates the key; the child (`vt[+0x34]`) built at `S+0x30`; a body at `S+0x20` (child, key, `[body+8]`, body) carries the child's ray; `S` is ESP after the aligned 0x124 bytes and three registers; EAX -1. A live monitor stream (`[0x480154]` below `[0x480158]`, an `rdtsc` entry) refuses (`data`) |
| collection keys | `0x2fc1a0`, `0x99810`, `0x2fc1b0` | the list's count (`+0x10`), first key (0, even when empty), next key (`key + 1` while below the count, signed) | as retail |
| | `0x1ee470`, `0x1ee490`, `0x1ee4a0` | the object BSP's count (`[bsp+0x28]`, less one when the last surface's flags byte has bit 4), first key (0, or -1 for no surfaces), next key (`key + 1` while below count - 1, unsigned; -1 after -1) | as retail; the level's first key `0x1edf40` is `int3` padding, a `data` refusal |
| child `vt[+0x24]` | `0x2df110` | a convex shape: the polygon `0x4560b8`, the convex vertices shape, the sphere, capsule, box and triangle, the sweep shape | its `vt[+0x20]` casts at the collector's fraction (rows below); a hit's normal is turned by `[body+8] + 0x20` |
| | `0x2dae30` | the empty shape | returns |
| | `0x244be0` | an instance key's shape | a hit at fraction one to the collector |
| | `0x2deb20` | the transform shape `0x4553f0` | both ray ends into the child's space (`R^T (p - t)`, packed); a body for the child whose motion composes the body's with the shape's (`0x2da450`); the child's ray with the same collector |
| | `0x2fc0a0` | a shape over one child (`+0x0c`) | the child's ray with a body naming the child |
| | `0x2fe1c0` | the same over a child at `+0x10` (`0x455f30`) | as `0x2fc0a0` |
| | `0x2df720` | a MOPP tree shape | entry I again, below this frame, with the shape's collection and code and no filter (`0x2df670`) |
| convex `vt[+0x20]` | `0x1edf50` | the polygon `0x4560b8` | the polygon cast (below) |
| | `0x2fd5c0` | the convex vertices shape: Havok's `0x455d48` and Halo's `0x456008`, a `phmo` polyhedron (shape type 4, built by `0x1ea9c0`) | the vertices cast (below) |
| | `0x2deda0` | the sphere: Havok's `0x455418` and Halo's `0x4554c0`, a `phmo` sphere (type 0); radius `+0x0c` | the sphere cast (below) |
| | `0x2de1b0` | the capsule: Havok's `0x455458` and Halo's `0x455500`, a `phmo` pill (type 1); radius `+0x0c`, axis `+0x10` to `+0x20` | the capsule cast (below) |
| | `0x2fe550` | the box: Havok's `0x455d88` and Halo's `0x455ef0`, a `phmo` box (type 2); half extents `+0x10` | the box cast (below) |
| | `0x2fcc80` | the triangle: Havok's `0x455e78` and Halo's `0x456048`, a `phmo` triangle (type 3); vertices `+0x10`, `+0x20`, `+0x30` | the triangle cast (below) |
| | `0x2dbe90` | `hkConvexSweepShape` (`0x4122f0`, child `+0x30`) | the child's `vt[+0x20]` with the same arguments |
| | `0x32131e` | `_purecall`: the abstract `hkConvexShape` (`0x455388`), a shape mid-construction or destruction | refused (`data`); retail ends with R6025 |
| collector `vt[0]` | `0x1829b0` | Halo's phantom ray collector (`0x453b88`, from `0x182800`) | keeps a facing hit below one and its result's fraction, not on the ignored object |
| | `0x244c10` | entry E's instance collector (`0x459e48`) | marks the key, then the placement test `0x1691a0` (the same code as E's native trace, `instance::placement`) and the fraction update (steps 1 to 4 under [entry E](#entry-e---instance-trace-of-one-cluster)) |

The polygon cast `0x1edf50` takes the plane from the first three
vertices, `(v1 - v0) x (v2 - v0)`, normalised unless its x87 length is
below `[0x45dbdc]`; a ray parallel to it has fraction 0. The fraction must
be below the hit's and in `[0, 1]`, and the hit point, projected by the
normal's major axis and sign (`0x440b94`), inside the ring (`0x23a220`,
no edge with the point on its right). Retail's projected ring sits 0x40 below
its entry ESP, eight vertices; the port casts a longer ring whole, up to
`structure::MAX_RING`, and declines one past that (`data`).

The vertices cast `0x2fd5c0` clips the ray by each plane `(n, d)` of the
array at `+0xd4` (count `+0xd8`, signed), last first. Both ends' distances
`n.p + d` are packed SSE (`mulps`, then `(y + x) + (z + d)`), and the x87
tests each against `[0x45dbd8]` (zero): both ends outside a plane miss,
both inside go on. Otherwise `t = start / (start - end)` in the x87's
precision.

An entering plane whose `t` is at or past the entry fraction
(from -1) stores it and becomes the normal; a leaving one whose `t` is not
below the exit fraction (from the hit's) stores that; an exit below the
entry misses. A hit is an entry at or past zero, written as the whole plane
(its `d` in lane 3), key -1 and the entry fraction. The port
(`callbacks::vertices_cast`) runs the x87 on `det::X87` under the guest's
control word for any operand and puts its exception flags in the status
word. The casts below do the same (`callbacks::convex_cast` dispatches
them), with the SSE lane-exact on `Fp::guest`, packed operations over all
four lanes.

The sphere cast `0x2deda0` (about the origin) takes `d = to - from` and
`b = d.from`; a ray not heading in (`b` not below zero) misses. When
`|d|^2 r^2 * [0x412430] (100) < b^2` it centres the root on the ray's
closest point (at `-b / |d|^2`; a ray shorter than the radius misses),
otherwise on `from`. The root must be below one and not negative. A hit is
the point at it over the radius (all four lanes), key -1 and the root; the
hit's earlier fraction is not read.

The capsule cast `0x2de1b0` misses when the start is within the radius of
its closest point on the axis (`0x2ddfc0`) or the ray's line passes
farther than the radius from the axis's (`0x2dddf0`). The cylinder entry
`s - sqrt(r^2 - dist^2) / |d_perp|` (the unit axis and `1/|d_perp|` by
`rsqrtss` and one Newton step) over one misses.

An entry not below zero whose point projects strictly inside the axis is
a side hit: the point's offset from the axis, normalised, key -1 and the
entry. Otherwise, unless the start lies outside the radius of its axis
point and the entry is below zero, the ray relative to an end (`+0x20`
when the entry point's height along the axis is above zero or unordered,
else `+0x10`) goes to the sphere cast on a sphere on the stack. That
sphere's destructor (`0xdc370`) looks its stack address up in the property
map at `[0x48011c]` when its unwritten `+4` word has bit 15 set; the port
refuses (`data`) if the map holds it, as retail would free the entry.

The box cast `0x2fe550` sorts both ends against `h` and `-h` with
`cmpleps`: both beyond one face, or `from` inside, miss. Per crossed face,
`+` faces first, z to x, the x87 takes `t = a / (a - b)` from the ends'
heights above it. From outside it raises the entry (from 0) to `t` when
not below it and takes that axis's sign as the normal; from inside it
lowers the exit (the hit's fraction) unless it is already below.

An exit below the entry misses. A hit is the axis normal, key -1 and the
entry. A NaN crossing never enters; retail then hands on the normal its
stack held, which the port refuses (`data`).

The triangle cast `0x2fcc80` takes `n = (v1 - v0) x (v2 - v0)`; the ends'
heights `s`, `e` above the plane must straddle it, or `s` be zero and `e`
not. `t = s / (s - e)` must be below the hit's fraction, and the point at
it inside each edge by `|n|^2 * [0x45ddfc]` (`-1e-4`). A hit is `n`,
negated unless `s > 0`, scaled by `rsqrtss` and one Newton step, key -1
and `t`.

The engine differentials (`sim_collision_differential::convex_casts`,
`capsule_cast` and `vertices_cast`) run each cast against the lifted
original on 6000 random cases (NaN, infinite, subnormal, huge and tiny
operands, every precision control, several MXCSRs) and compare the out
byte, the hit record, the MXCSR and the x87 flags.

The nesting rays (`0x2deb20`, `0x2fc0a0`, `0x2fe1c0`, `0x2df720`) keep their locals
at retail's stack addresses below the callee's ESP, because the nested
walk reads its ray, body and motion from guest memory. A type-2, 3 or 4
key whose child's reference count drops to zero outside the tag cache
(`0x279740`) would run the shape's destructor, which is not ported.

The level's object keys, types 3 and 4, go to `0x1ef070` (`object_child`).
The key's low half indexes the object table `[0x51e9cc]`; its part (bits
16 to 28) names the object's `hlmt` region `part & 31` and that region's
permutation `(part >> 5) & 0xff`. Both build the transform shape
`0x4553f0` (`0x2de890`) with the key at `+8`:

| Type | Child | Its transform (no scale) |
|---|---|---|
| 4, collision | the `coll` (`hlmt+0x0c`) region the model region's byte `+4` names, its permutation the model permutation's byte `+5` names; the permutation's collection `+0x10`, tree at `+0x40` | the object's node 0 (`[obj+0x116]`) |
| 3, physics | `0x20a9a0` resolves the `phmo` (`hlmt+0x24`); its region the model region's byte `+5` names, permutation byte `+6`, that permutation's first rigid-body index; the body's shape `+0x38` (bodies 0x90 bytes at `phmo+0x3c`) | the body's node, or for node -1 the object's world matrix `0xba160`: `0x1420f0` from position `+0x64`, forward `+0x70`, up `+0x7c`, composed (`0x142a60`, `sim_anim::skeleton::compose`) under the parent's node `+0x18` when `+0x14` names a parent. The SSE flags it raises reach the MXCSR |

An object with no model or no `phmo` makes `0x20a9a0` fill nothing, and
type 3 then reads its uninitialised frame: a `data` refusal.

Not ported, each a named gap when reached: the reference-dropping
destructor (the shape is kept), the child ray `0x2fc980` (vtables
`0x455e44` and `0x456088`: the 0xb0-byte `phmo` shape, type 5, which no
retail map holds; its ray casts through its own `vt[+0x20]` `0x2fc670`
and turns the normal by the body's motion), any other convex cast (every
`vt[+0x20]` the XBE's convex vtables hold is in the table) or collector.

### The float interpreter, standalone

`SIM_MOPP_RAY` `0x3009e0` is answered for every caller, not only I's own
walk: the wrapper `0x301720` (the tree shape's ray slot `0x2df6e0`) and
its nested calls reach it through the guest. The port is
`sim_collision_bridge::mopp::walk_ray`, installed by
`sim_bridge::collision_ray_walk` with the body replaced. It replays the
instructions: `ebx` the frame, `esi` the program counter, `edi` the
segment, the 0x1c0-byte level (locals at `+0x14..+0x3c`, the local frame
at `+0x40`, the property at `+0x5c`, the child's body at `+0x60`, the
clipped segment at `+0x80`, the collection's buffer at `+0xa0`), EFLAGS,
the x87 stack with its instruction and data pointers, and `xmm0..xmm4`.
The class byte (`0x3016a8`) and handler table (`0x301628`) are read from
the guest.

Each call the body makes is a call transfer resumed at its retail site:

| Site | After |
|---|---|
| `0x300e9d`, `0x300ff2` | the nested interpreter (this port again) on the low or high child of a two-sided split |
| `0x301587` | the optional filter (VM `+0x44`, slot 0) |
| `0x3015a7` | the collection's child method (slot `+0x34`) |
| `0x3015c3` | the child's ray method with an output record (VM `+0x58`, slot `+0x20`) |
| `0x301609` | the child's ray method with the collector (slot `+0x24`) |

The filter, the child method and the ray methods are guest code reached
through the vtables the VM names; their addresses are data, so no
declared guest call covers them. An opcode the original reports and
faults on is `unimplemented!` naming it.

A callback can change the bytecode, the VM's endpoints or the walk's
constants; the next step then declines `data`. Queries nest (a child
shape's ray can call I again) on the guest stack below the callback.
A decline after a callback has run cannot be handed back to the lifted
interpreter, and panics like any other.

### Entries G and H - cluster flood and object visit

G floods from a cluster through the portals a sphere reaches, depth first.
The cluster record is `[[0x4e0348]+0xa0] + 0xb0c·i`: `+0x8c` portal
count, `+0x90` the `i16` portal indices. A portal is 36 bytes at
`[sbsp+0x60]`: `+0` and `+2` its two clusters, `+4` its plane index,
`+8` a bounding sphere, `+0x1c` the vertex count, `+0x20` the vertices.
The far cluster is the second when the first is the current one, else the
first. G marks each cluster it enters with the current flood epoch
(`[0x4e7418 + 4·cluster] = [0x4e7414]`), writes it to `out[k]` while the
low half of `capacity − k` is positive, and counts it even when the
output is full. A far cluster already marked is skipped. Otherwise the
portal test `0x14a370` decides:

1. The plane distance on x87, `((ny·cy + nz·cz) + cx·nx) − d`, the plane
   taken from the structure's plane block; the comparison is
   `r > |dist|` on the unrounded value.
2. The bounding sphere on SSE, `((dz² + dx²) + dy²) < (r_p + r)²`.
3. Only then the projection: the normal's dominant axis (`0x120850`: z
   when `|z| ≥ |y|` and `|z| ≥ |x|`, else y when `|y| ≥ |x|`, else x),
   the projection row `2·axis + (n[axis] > 0)`, the foot
   `n·(0 − dist) + c` and the cross radius `sqrt(r·r − d·d)` on x87,
   stored single.
4. The polygon test `0x23a160` over the vertices copied into a
   128-entry frame array: per edge `len2 = ex² + ey²`, skipped when 0,
   `cross = x0·ey − y0·ex`; outside when `cross > 0` and
   `cross² > len2·rr`. A count of 0 or less passes.

G returns the count in EAX and restores the active structure pointer in ECX. Its
flags come from `test ecx, ecx` when that count is 0 or less, and
otherwise from the loop's last compare of the count with itself.

H reads the location's cluster word (`+4`). When it is not `0xffff` and
the radius is above the guest's zero (`0x45dbd8`), H bumps the flood
epoch, sets `[0x4e7411]`, floods with capacity 512 into a local array and
clears the byte. Otherwise it visits the location's one cluster, or none.
It bumps the visit generation `[0x4de2fc]` and holds `[0x4de2f8]` at 1
for the walk. Zero list bits or type mask means all. Per cluster the
collideable list (heads `[0x4de2e0]`, array `[0x4de2e4]`) runs before the
second list (`[0x4de2d4]`, `[0x4de2d8]`). A record is
`data(+0x44) + (datum & 0xffff)·size(+0x24)`: `+4` handle, `+8` next,
`+0xc` type byte, `+0x10` centre, `+0x1c` radius. A reference passes the
type mask `1 << (type & 31)`, then its object is tested and marked at
`0x4de300 + 4·(handle & 0xffff)` before the overlap test, so a missed
object is not tested again through another reference. The Rust visit
takes the array and its slot count from the installed object marks
(`sim_objects::marks::current()`, `VisitQuery::object_marks` and
`slots`); retail's is `0x4de300` with 2,048 slots, and a larger pool's
lives elsewhere ([object-update.md](../sim-objects/object-update.md),
"Visit marks"). A slot past the array is a `Bail::Data`. The overlap is
`(r_ref + r)² ≥ sum`, the collideable list summing `(zz + yy) + xx` and
the second `(zz + xx) + yy`. A full output stops the walk and returns
`(handle & 0xffff0000) | count`; otherwise H returns the count. A next
record whose handle is −1 ends a list. The flags come from
`add esp, 0x420`.

The kernel (`sim_collision::clusters::flood`, `sim_collision::clusters::objects`) decodes the
portal graph once per structure and version, and reads the reference
lists live on every call. It bounds clusters below 512 and object slots
below 0x800, so the marks it writes cannot reach other globals.

G and H answer every admitted call (`sim_collision_bridge::clusters::spatial::dispatch`).
A flood with no portal test (a cluster with no portals, or one whose far
neighbours are all marked) and a visit of location cluster −1 replay
registers, scratch stack words, flags and output writes. Every other
call writes the list, the marks, the generations and active bytes, the
return register and the flags the walk raised in the MXCSR and the x87
status word (`cluster_flood_guest`, `object_visit_guest`). Any operand
runs, a NaN centre or radius branching as the guest's unordered compares
do, so a flood needs no PE on entry.

### Entry J - whole segment query

`sim_collision_bridge::queries::query` follows the structure BSP, liquid boundaries,
instance terminals and live object references in guest order. In
`sim_collision::queries::model`, `169510` visits an accepted object’s children
before its next sibling. Its model ray (`1eff40`) selects the live damage
permutation and transforms the ray into each part’s node space. A nearer
part supplies the material and world-space plane. J then computes the
position and applies the requested relocation.

J is answered in Rust (`query::query`): it plans the whole query, then
writes all 0x5c result bytes, the flags argument (the BSP sides and
object bits J sets in place), and the epoch, marks and cleared active
byte of each flood, instance trace and object visit it ran, sets AL to
the hit and returns `ret 0x18`. None of E, G, H or the sphere pretest
runs below it. `collision.trace` runs the same planner read-only and
returns the ordered mark lists.

The plan's float work runs on one
`query::Env` (`Fp::guest` under the caller's MXCSR, `det::X87` under its
x87 control word) for any operand: the liquid test's `fabs; fcomip`, the
relocation's `fdivr` and every SSE step, with the sub-entries' flags
folded in. The commit writes the MXCSR and ORs the x87 flags into the
status word. Both decline on unsupported data. See the
[query order](sim-rewrite-collision.md#54-the-collision-query-entry-j-e) and the
[agent methods](../../extensions/agent/agent-api-checks.md#collision-the-native-collision-world).

### Object-reference sphere pretest

The call at `0x169d3a` in J passes the sphere centre in EAX, the segment
start in ECX, the delta in EDX and the radius at ESP+4. The result is AL
and the function pops the radius. The adapter in
`crates/engine/sim-collision-bridge/src/queries/sphere.rs` answers all
callers of `0x11e5e0`, including the volume surface's edge tests. It
returns to the word at ESP.

`crates/engine/sim-collision/src/queries/sphere.rs` computes the relative start
and the squared distance from the sphere, with products summed in Z, Y, X
order. A start strictly inside accepts without reading the delta. From
outside, the projection, discriminant and endpoint comparisons keep the
guest's rounding order and reject tangency and first contact exactly at
the endpoint.

The adapter restores the scratch registers and epilogue
flags and replays the three direction spills when the delta is read.
All four MXCSR rounding modes run. An unmasked SSE exception, unreadable
arguments or unsafe spill frames cause a decline before any writes.

Synthetic unit tests cover the strict boundaries and rounding order. The
engine tests compare the transfer, CPU and memory with the per-function
port and check that declined calls leave both CPU and memory intact.


## Related

- [collision-queries.md](collision-queries.md): the page this was split from.
