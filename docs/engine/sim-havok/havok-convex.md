# The Havok convex agent

Status: Partly built. Four answering arms: the convex agent's process call `0x002eeb40`, the separated pairs and the closest-feature path whole; the closest-feature query `0x003048a0` whole, its shapes' virtuals (capsule, biped wrapper, convex polygon), its triangle case `0x00303dd0` and the penetration call `0x0030a6b0` all in Rust; the add-point call `0x00302c70` in every way it ends; and the contact commit `0x00318c10`, which drives `commit::Commit` step by step with Halo's contact callback and the manager's removal in Rust, every effect call inside Halo's listener, every call out inside the removal (a listener it does not transcribe, a constraint's destructor, a contact release's effect code) and every other listener or removal a guest call at retail's esp. The process call also removes a manifold's points through the manager. The add-point call's model answers every way it ends (`contact_point::answer_all`): moved, taken, refused by the manager (a full manager included) and cut back by `0x00302a10`, eax and memory as the lifted call leaves them; the arm answers all four. The manifold refresh `0x00302eb0` is ported and compared with the lifted code; the commit's array growth (`commit::grow_array`, the memory system's dispatcher and its overflow pool) and a constraint's first point of each constraint class (`commit::WorldAdd`) are answered in the commit arm. `commit::Commit` walks the whole commit and stops at each listener or removal that is guest code, and at each effect call inside Halo's listener and each call out inside the removal (`commit::Step::Guest`), both of which the arm answers as resumable and makes as guest calls. What stays guest code: a call whose query meets a shape virtual with no port, whose manager add or removal the ports do not transcribe, or whose point removal needs the manager's registers outside the game's manager; a commit whose kernel declines before its first guest call (a constraint class outside the three, `grow`, `float` on NaN data); the listeners the commit calls that have no port (Halo's activation listener `0x00278b60`, any constraint listener) and a contact listener or removal whose port declines before its first guest call (the CRT `pow`'s error paths in the curve types `9` and `10`, an effect call outside the `_at` chain), each as a guest call inside the answered commit; the effect code under the holds and the listeners and destructors the removal calls, each call a guest call at retail's stack.
Code: `crates/engine/sim-havok/src/convex.rs` (`process`, `process_full`, `closest_path`), `crates/engine/sim-havok/src/gjk.rs` (the query, its leaves and the triangle case), `crates/engine/sim-havok/src/shape_support.rs` (the support and vertex virtuals), `crates/engine/sim-havok/src/manifold.rs` (the refresh, the add-point call and its cut), `crates/engine/sim-havok/src/penetration.rs` (the penetration call), `crates/engine/sim-havok/src/closest.rs` (the query with every call out in Rust), `crates/engine/sim-havok/src/contact_point.rs` (the add-point arm's model), `crates/engine/sim-havok/src/commit.rs` (the contact commit); `crates/engine/engine/src/sim_physics/convex_agent.rs`, `convex_query.rs`, `contact_point.rs` and `contact_commit.rs` (the captures), `crates/engine/engine/src/sim_physics/parity.rs` (`physics.agent.convex`, `physics.agent.query`, `physics.agent.point`, `physics.contact.commit`), `crates/engine/sim-bridge/src/sim_physics.rs` (the hooks). Tests: `crates/engine/engine/tests/sim_havok_differential.rs` (seeded pairs, the arms, the declines), `crates/engine/engine/tests/sim_havok_point_differential.rs` (the add-point call's refusals and cuts) and the unit tests in `convex.rs`, `gjk.rs`, `shape_support.rs`, `manifold.rs`, `penetration.rs`, `closest.rs`, `contact_point.rs` and `commit.rs`.
Always installed: the physics entries have no switch.

A convex pair's agent keeps a separating axis and a bound on the
distance along it ([havok-runtime.md](havok-runtime.md), "Convex child
state"). While the bound stays positive after both bodies' motion is
projected onto the axis, the pair is still apart and the call does no
query. Slice 5 of [sim-rewrite-havok.md](sim-rewrite-havok.md) ports
that path, the query and the contact work behind it, bit-exact.

Evidence: read with `h2 disasm` (**E**), **S** supposed.

## Who calls it

| Caller | How |
|---|---|
| the convex agent `0x00412c48` | its `vt[+0x10]`, from the island's pair pass, which runs `process_full` itself ([havok-collide.md](havok-collide.md#the-pair-passes)) and calls the entry only on a decline |
| the biped wrapper's agent `0x00412290` (`0x002db2b0`) | a direct call at `0x002db5e0`, after its sweep and feature reseed |

Thiscall on the agent, then collidable A, collidable B, the collision
input and the result collector; `ret 0x10`. **E**

## The call

```mermaid
flowchart TD
    B0{bound > 0?} -- no --> Q[closest-feature query 0x003048a0, 0x003032c0; manifold 0x00302c70, 0x00302eb0]
    B0 -- yes --> P[bound -= allowance B + allowance A + axis . motion]
    P --> S[store the bound]
    S --> B1{still > 0?}
    B1 -- no --> Q
    B1 -- yes --> R[remove the manifold's points 0x003029d0]
    Q --> R2[return]
    R --> R2
```

| Read | Where |
|---|---|
| the bound | agent `+0x2c`, x87, compared with `0.0` at `0x0045dbd8`; `test ah,0x41` continues only when ordered and above |
| the axis | agent `+0x20`, `movaps` |
| each body's motion | collidable `+0x08`; positions at `+0x00` and `+0x10`, the allowance at `+0x0c` (**S**: the step's two positions and a rotation allowance) |
| the point count, the manager | agent `+0x18`, `+0x08` |

- The projection is packed SSE: `(B.to - B.from) - (A.to - A.from)`,
  times the axis, summed `y + x` then `z + that` (`0x002eebe4`). The `w`
  lanes are computed and dropped.
- The x87 chain is `(allowance B + allowance A) + t`, then `bound -` that
  (`fsubr`), in binary64 under the control word. The store rounds to
  binary32; the second test compares the register value, not the stored
  one (`0x002eec1b`, `0x002eec1e`).
- The bound is stored before the second test, so a pair that comes within
  reach leaves the reduced bound for the query path.
- With no points the removal call returns at once; with points it calls
  the manager's `vt[+0x08]` for each, last first.

**The port.** `sim_havok::convex::process_full` on a journal (`process` is its separated path alone), the engine's
`sim_physics/convex_agent.rs` capture, and `parity`'s
`physics.agent.convex` arm answering every call it captures from the first (sim-rewrite-havok.md
§9.5). The answer is the bound's store with eax the point-count address,
ecx the monitor head, edx the manager word, ebx, ebp, esi and edi, and
esp past the four arguments. The x87 condition codes, the sticky
exception flags and the XMM registers are not modelled. Declines,
counted by reason (`convex::fallbacks`, `havok.islands`'s `convex`):

| Reason | When |
|---|---|
| `memory` | a word is unmapped or unaligned, a vector not 16-byte aligned, a store unwritable |
| `closest` | the closest-feature path's query meets a shape virtual with no port |
| `points` | a manager call the ports do not transcribe: the add, or a removal (a manifold's points, a dropped point) |
| `float` | an unmasked exception, an x87 stack not empty, a non-finite x87 load or projection |
| `monitor` | the monitor stream is on |
| `unobserved` | kept on the wire; no call is audited, so it reads 0 |

## The query path

When the bound does not hold, the call builds B's transform in A's
frame and runs the closest-feature query. **E**

| Function | Does | Ported |
|---|---|---|
| `0x002da4d0` (thiscall out; A, B; `ret 8`) | B's four columns by A's transposed rotation, then A's translation taken off | `gjk::relative` |
| `0x003048a0` (thiscall state; shape A, shape B, transform, feature cache, out; `ret 0x14`) | the query: seeds the simplex from the cached feature IDs through each shape's `vt[+0x34]`, then a case per simplex size pair (`(nA << 3 \| nB) - 9`, a 25-entry table at `0x0030567c`), new support points through `vt[+0x30]` ("The query" below) | `gjk::query` |
| `0x003037a0` (thiscall state; segment, triangle, segment count, triangle count, fresh, feature; `ret 0x18`) | the edge case, a segment against a triangle: fresh, the triangle's own normal, else the state's normal and sides; a crossing inside answers 1; the nearer end (fresh) or the second vertex inside drops the segment to it, 0; else `t2` overwrites the vertex off the nearer edge (by `gjk::segments` fresh, by the edge mask and the old sides otherwise), 2 | `gjk::edge` |
| `0x00303dd0` (thiscall state; shape A, shape B, transform, cache; `ret 0x10`; the cache is not read), with `0x00303b80` (thiscall state; `ret`) | the query's triangle case, for a stalled query with the state's `+0x0c` byte clear ("The triangle case" below) | `gjk::triangle_case`; its call `0x0030a6b0` through `gjk::Penetration`, answered by `penetration::Port` ("The penetration call" below) |
| `0x00303540` (eax the four vertices, ebx the point, one stack word `s`; `ret`), with `0x00303110` (edi the vertices; point, tests) | the tetrahedron face the point lies beyond: each face's `n . s (p - v3)` signed-squared over `\|n\|^2`; `-1` below `1e-6`, the largest past `1.1` times the next, else `0x00303110` strikes edges by projection | `gjk::tetrahedron` |
| `0x00303360` (thiscall state; point, triangle, orient; `ret 0xc`) | the triangle's normal and the point's three edge signs (mask in eax); with `orient`, the normal faces the support difference, swapping the first two vertices to do it | `gjk::triangle` |
| `0x00308590` (cdecl; p1, d1, p2, d2, out) | the closest points of two segments, x87 solve, flags for each clamp | `gjk::segments` |
| `0x003032c0` (thiscall state; cache, separation, out; `ret 0xc`; the cache is not read) | the contact: the negated direction, the distance, and A's support point (A's simplex one vertex, weight 1.0), B's moved back by the distance (B's one vertex, 0.0) or the state's midpoint `+0x130` (0.5) | `gjk::contact` |
| `0x002da6e0` (thiscall out; transform, vector; `ret 8`) | the separating direction back into the world | `gjk::rotate` |
| `0x00302c70` (cdecl; A, B, input, contact, manager, slots, count) | add a point: a slot within the match radius takes it in place, else a new slot and an ID from the manager's `vt[+0x04]` (then Halo's contact callback); past four slots `0x00302a10` cuts back to four ("The add-point call" below) | `manifold::add_point`, `manifold::cut` |
| `0x00302eb0` (cdecl; A, B, input, floor, slots, count, collector, manager) | refresh: each point kept as a contact in the collector's array or dropped through the manager's `vt[+0x08]` ("The manifold" below) | `manifold::refresh` |

The ported functions are compared with the lifted ones in
`sim_havok_differential.rs`. The process call's arm declines the query
path in Rust too ("The closest-feature path"); the query, the add-point call
and the commit also answer from their own arms when a guest caller reaches them
outside it ("The query arm", "The add-point arm", "The commit arm").

## The closest-feature path

`convex::closest_path` runs the call from `0x002eec35` when the bound is not
above zero, before or after the projection (the bound's store, if any, is
already on the journal). The frame is the guest's: `F` is esp after the
prologue (`((esp - 4) & -16) - 0x230`), and the stores below the entry esp are
dead at the return. **E**

| Step | At | Does |
|---|---|---|
| relative | `0x002eec6e` | B's transform in A's frame at `F+0x80` (`gjk::relative`) |
| query | `0x002eec9d` | state at `F+0xc0` with `+0x0c` cleared, output `F+0x70`, cache the agent's `+0x0c` (`closest::query`); eax not 0 goes to the removal |
| contact | `0x002eecbf`, `0x002eecd4` | `gjk::contact` at `F+0x20`, `gjk::rotate` of its normal by A's transform to `F+0x60` |
| distance | `0x002eecd9` | `d` = contact distance - radius A - radius B (shape `+0x0c`), rounded to binary32 |
| keep | `0x002eecfe` | only an ordered `d < input +0x08` adds the point |
| add | `0x002eed0c` | the contact point moved by `-radius A` and `-d` along the normal into `F+0x30`, taken into B's frame by the relative transform's columns to `F+0x50`, `d` to `F+0x40`; `manifold::add_point` on `F+0x20` (its registers are not read) |
| refresh | `0x002eede9` | floor `d - [0x0045dc70]` rounded at the store; `manifold::refresh`; its eax, ecx, edx end the call (ecx is the monitor head) |
| axis | `0x002eee1c` | not kept, no points and the tolerances' byte set: the world normal is the axis, `d - keep [0x0045dc80]` the bound |
| removal | `0x002eee44` | the points' removal, as on the separated path |

The manager's add is the commit arm's model, the collector array's growth
(`0x002d9160`) the allocator model (`commit::grow_array`), both through `Halo`.
`convex_agent::capture` holds every store outside the dead stack
(`DEAD_STACK`). `the_closest_path_matches_the_lifted_process_call` compares the
model with the lifted call over seeded capsules, polygons, boxes, spheres,
triangles and biped wrappers, the manager's add and removal answered by stubs,
the add-and-refresh and the axis paths included; a call whose removal needs the
stub's registers declines.

## The query

`gjk::query` runs `0x003048a0` on a journal. The calls it makes out,
each shape's `vt[+0x34]` and `vt[+0x30]` and the triangle case, go
through the caller's `gjk::Calls`. **E**

```mermaid
flowchart TD
    S[sizes from the cache; vertices via vt+0x34; B's placed in A's frame] --> P[pass: tolerance x2]
    P --> C[case for the sizes, until one leaves the loop]
    C --> T{left with 1, or the gap stalled?}
    T -- yes --> X[stall]
    T -- no --> G{new support point of A or B?}
    G -- yes --> P
    G -- no --> F[unit normal, distance, cache]
    X --> F
```

| Sizes (A, B) | At | Case |
|---|---|---|
| (1, 1) | `0x003051c3` | the normal is `B0 - A0`; out with 0 |
| (1, 2), (2, 1) | `0x00304fd6`, `0x003050e5` | ends either side: the segment's perpendicular toward the point; else the segment drops to an end |
| (1, 3), (3, 1) | `0x00304ae6`, `0x00304c43` | `gjk::triangle` (orient 1 and -1): inside, out with 0; past one edge, a vertex drops and (1, 2) runs; past a vertex, the triangle drops to an edge or the vertex |
| (1, 4), (4, 1) | `0x00304aa1`, `0x00304c12` | `gjk::tetrahedron` (`s` -1 and 1): no face, out with 1; else that face and (1, 3) |
| (2, 2) | `0x003049fe` | `gjk::segments` into `+0x130`: unclamped, the edges' cross product toward B; else each clamped segment drops to its end |
| (2, 3), (3, 2) | `0x003049ae`, `0x003049cc` | `gjk::edge` (feature 1 and -1, fresh when `+0x08` is 2): 1 out with 1, 2 the (2, 2) case, 0 out with 0 |
| any other | | out with 1 |

- Out with 0 also stores B's size at `+0x08`.
- The cache holds four 16-bit IDs before its sizes at `+0x08`, so the
  sizes it hands over sum to four at most; a fifth ID would be read from
  the sizes (for a capsule, an unaligned end, which declines `memory`).
- The tolerance starts at `0x2edbe6ff` (about `1e-10`) and doubles on
  every pass (x87, stored to binary32). `FLT_EPSILON` is at `0x0041359c`.
- Odd passes try A's support point first, even ones B's. A's direction
  is the normal; B's is the normal into B's frame, negated. A point
  joins its simplex when `|d| d` beats `|n|^2` times the tolerance, `d`
  its offset from vertex 0 along the direction, and does not fall below
  it against vertex 1 (a simplex of two) or vertices 2 and 1 (three). A side at its cached limit (`+0x0a`,
  `+0x0b`) or the feature word `+0x10` (1 for A, -1 for B) is skipped.
- The gap stalls when its cube is not below the tolerance times
  `FLT_EPSILON` times `|n|^2` (x87, `fcompp`).
- A stall with the `+0x0c` byte clear calls the triangle case, whose
  eax the query returns. Set, sizes over four become (3, 1) or (1, 3)
  and eax is 3.
- The end: the normal scaled by one Newton step on `rsqrtss`, the
  distance in `w`, the sizes and each vertex's ID (its `w`, low 16 bits)
  back in the cache. ecx is B's size and edx how many IDs B wrote.

| State word | Holds |
|---|---|
| `+0x00`, `+0x04` | the sizes |
| `+0x08`, `+0x0c` | B's size at the last case exit, the stall byte |
| `+0x10` | the feature word `gjk::edge` sets |
| `+0x20`, `+0x60` | A's vertices, a parallel array |
| `+0xa0`, `+0xe0` | B's vertices in A's frame and in B's |
| `+0x120`, `+0x130`, `+0x160` | the normal, the closest points, the edge tests |

## The manifold

`manifold::refresh` runs `0x00302eb0` on a journal. Its two calls out go
through the caller's `manifold::Calls`. **E**

| Step | Does |
|---|---|
| reserve | the array's size plus the count past its capacity (top bit masked): `0x002d9160` to the larger of twice the capacity and the need |
| size | raised by the count before the loop |
| place | each slot's A and B points through their motions' transforms (`+0x20` columns, `+0x50` translation), `(c0 x + c1 y) + (c2 z + t)` |
| test | `d = (A - B) . n`; kept when `d` is below the input's `+0x08`, above the floor, and `\|A - (B + d n)\|^2` below the drift radius squared (input `+0x0c` then `+0x08`, squared on the x87 and stored) |
| keep | `w A + (1 - w) B` with `d` in `w`, the normal, the 16-bit ID at `+0x20`; the element's other bytes are not written |
| drop | the manager's `vt[+0x08]` with the ID, the count down one, the last slot copied over this one (which is tested next), the array's size down one |

- Every compare is ordered (`fcomp`, `test ah,5` or `0x41`): a NaN
  drops. The port declines a non-finite x87 load (`float`).
- At the return, eax is the last kept point's weight (or the array after
  a drop, the count with no points), ecx and edx the kept count (edx the
  slots after a drop; the array and its data with no points).
- `sim_havok_differential.rs` compares it with the lifted function, 1024
  seeds of zero to four points, the removals answered by a stub. The
  seeds leave the array room; the lifted reserve calls the system
  allocator.

## The add-point call

`manifold::add_point` runs `0x00302c70` on a journal. Its calls out, the
manager's add (`vt[+0x04]`, thiscall `(A, B, input, contact)`, `ret 0x10`)
and removal (`vt[+0x08]`), go through the caller's
`manifold::PointCalls`. **E**

| Step | Does |
|---|---|
| radius | the tolerances' `+0x04` squared on the x87 and kept on the stack, unrounded |
| match | each slot: `\|slot A - point A\|^2` (stored to binary32) below the best so far, and `\|slot n - point n\|^2` below `0.01` (`0x0045e02c`); both strict and ordered, a NaN never matches; the best becomes that slot's distance |
| moved | the last match takes the point's A, B and normal, the distance at `+0x2c`, the weight at `+0x0c`; its ID word `+0x1c` goes through an x87 load and store (an SNaN comes back quiet); eax the slot, ecx and edx the distance and weight words |
| new slot | the slot past the count, or a frame slot with four or more, takes the same words; both points placed by `0x002da610` (`(c0 x + c1 y) + (c2 z + t)`), `w A + (1 - w) B` with the distance in `w` and the normal go to the manager's add |
| ID | `0xffff` returns the add's eax, the slot written, the count not; else the ID with `0x3f000000` to `+0x1c` and the count up one (eax and ecx the count, edx the ID word) |
| cut | past four, `0x00302a10` with the four slots and the new one; the count is its eax |

The cut (`0x00302a10`, cdecl `(slots, A, B, manager)`, five slot
pointers) marks four, each search strictly above a best starting at
`0.0` (`test ah, 0x41`) over the unmarked slots:

1. the farthest from slot 0, skipping the slot it holds as best (slot 0 to begin with);
2. the farthest from the first;
3. the widest `\|(s2 - s) x (s1 - s2)\|^2`, starting from the second;
4. the farthest from the third.

A search that finds nothing above `0.0` marks its start again, so fewer
than four can be marked. Each unmarked slot, first to last, goes to the
removal and the last pointer's three vectors take its place; eax is the
count left.

`contact_point::answer_all` runs the call in every way it ends, the
manager's add and removal in Rust (`halo::calls::Halo`), and
`contact_point::answer_with` with any `PointCalls`. eax is
`Added::eax`: the slot, the count, or the add's whole eax on a refusal.
ecx and edx are known where the call sets them (`Added::ecx_edx`: moved,
taken); after a refusal or a cut they are what the add or the cut left,
and both callers write them before they read them.

| Refusal | eax |
|---|---|
| the add's ID is `0xffff` | the add's eax |
| the manager's add is the commit (`0x00318c10`) and holds more than 250 properties (`+0xa4`, signed) | `B \| 0xffff`: the commit's first exit (`0x00318de5`) sets the low half of the eax it was entered with, B (`0x00302e1f`) |

`sim_havok_differential.rs` compares the call with the lifted one, 1024
seeds of zero to five slots under every rounding mode: moved, taken,
refused (`0xffff`) and cut, the manager's add and removal answered by
stubs that log their arguments and the contact.
`sim_havok_point_differential.rs` runs `answer_with` against the lifted
call on 1024 seeds that end only in a refusal or a cut: the add's eax
with any high half, IDs with any high half, and positions all on one
point, two slots on one, or a NaN in a slot, so the cut marks fewer than
four. A second test gives the manager the lifted commit as its add, past
250 properties, and runs `answer_all`. eax, ebx, ebp, esi, edi, esp and
every byte outside the frame agree.

## The contact commit

`commit::Commit` runs the manager's add `0x00318c10` (thiscall on the
manager; A, B, input, contact; `ret 0x10`) as a walk over journals that
stops at each guest call it does not answer (`commit::Step`): the
activation listeners (world `+0x78` `vt[+0x04](island)`, a body's `+0x70`
`vt[+0x08](body)`) and constraint listeners (world `+0x60`
`vt[+0x08](constraint)`) of a first point's world add, a contact listener
`commit::Calls::answers` refuses, and a removal
`commit::Calls::answers_removal` refuses. Each stop is a `commit::Callout`
(target, `ecx`, the argument and return address stored at its `esp`); the
next advance reads memory as the guest call left it. A contact listener
answered in Rust may stop inside itself at a call it does not port
(`commit::Calls::listener_resumable`), and so may the removal at a
listener, destructor or effect call it does not port
(`commit::Calls::remove_resumable`): the stop is `commit::Step::Guest`
with a `commit::GuestCall` (target, `esp`, return address, the bytes it
pops and the registers its convention reads, its stack stored), the arm
hands back its eax with `commit::Commit::returned`, and the next advance
runs the same listener or removal again, replaying it to that call
(`commit::Resume`, "Halo's contact callback" below). `commit::add` runs
it on one journal, a stop being `first`. The array growth `0x002d9160`
and `0x002d91d0` (`commit::grow_array`) runs the memory system's
dispatcher `0x001472c0` and free `0x00147320` on the journal: the class
pool, the borrowed pool and the overflow pool `[0x004798a0]` once built.
**E**

| Call out | `esp` (`F` the frame) | Return |
|---|---|---|
| world activation listener | `F - 0x50` | `0x00318562` |
| body activation listener | `F - 0x50` | `0x003185d5` |
| constraint listener | `F - 0x38` | `0x00318261` |
| world contact listener | `F - 0x20` | `0x00318352` |
| body contact listener | `F - 0x20` | `0x00315d43` |
| manager removal | `F - 0x08` | `0x00318de5` |

| Step | Does |
|---|---|
| frame | `push ebp`, `and esp,-16`, `sub esp,0x74`, three pushes: `F` is 16-aligned |
| limit | more than 250 properties (`+0xa4`, signed): eax `\| 0xffff`, return |
| bodies | each collidable's `+0x0c` to its root, the root's `+0x20` the entity |
| first | no property yet: `0x0030d2b0` (`commit::WorldAdd`) adds the constraint (`+0x10`) to the world: it goes to the second body's island when the first body's is the fixed island (`world+0x2c`), else to the first's, the two bodies queued as a pair (`world+0x20`, `0x0030d160`) unless the second's island is the fixed one or the same; the island appends it (`0x00316cf0`: array `+0x58`, the class's sizes `vt[+0x28]` added through `0x00315f60`, reference half-word `+6`, island `+0x14`); an inactive island (`+0x29` clear) is activated (`0x0030ccd0`, `commit::Activation`: appended to the active list `+0x08`, swapped out of the inactive list `+0x14`, timers `+0x34`, `+0x38` cleared, then `0x00318540`'s listener walks, then `+0x30` cleared); then `0x00318240`'s constraint listener walk. Each walk runs last to first, the count read once, then drops null entries |
| class | `vt[+0x28]`: the contact constraint's `0x0031bd90` (`0x004153c8`), Halo's event constraint's `0x00315720` (`0x00414d0c`, `+0x88` to the third size) or scaled constraint's `0x003155f0` (`0x00414ce0`, `+0x28`): `commit::CLASS_SIZES` |
| point | `0x0031be80`: the island's `vt[+0x08]` (`0x00315f60`) gets `(0x30 n + 0xb0, 0x30, 4, 1)`, or `(0x30 n + 0xb0, 0x50, 8, 2)` with one property; flags `+0x50 \| 6`; a point appended (`+0x34`, `0x20` bytes); a property inserted at the old point count (`+0x90`, `0x1c` bytes; those past it move up, last first), `+0x00` and `+0x04` zero, half-word `+0x18` one when the one before it is zero; the ID from `0x0031be20` (the last `0xff` byte of `+0x20`, else appended) |
| speed | each motion's `vt[+0x58]` (`0x003198b0`: `w x (p - c) + v`, the cross product stored first) at the contact; `(vB - vA) . n` by `subps`, `mulps`, `y + x`, `z + that` |
| combine | friction `sqrt(fB fA)` and restitution `sqrt(rB rA)` on the x87 to `+0x08`, `+0x0c` |
| copy | the contact's two vectors to the point, its `w` through an x87 load and store |
| event | `F+0x5c`: the ID (16 bits), manager, A, B, owner, point, property, speed, reject `0` |
| walks | the world's listeners (`+0xb4`, `0x00318320`), then each entity's with any (`+0x60`, `0x00315d20`): owner to the event, last to first, then null entries dropped |
| reject | the event's `+0x20` is 1: the removal, eax `\| 0xffff` |
| seed | `+0x04` `= r k v 1.3` (`k` the input's `+0x30`), `+0x14` `= that + d`, `+0x00` `= (1 / (mB + mA + ε)) (1 + r) v 0.2`; eax the property's high half and the ID |

`sim_havok_differential.rs` compares it with the lifted call, 1024 seeds
added, rejected and past the limit under every rounding mode, the
listeners and the removal answered by stubs (a listener can reject,
clear its own entry or change the restitution).
`sim_havok_commit_total.rs` compares a first point of each class with
every listener walk and the removal as guest calls: the stub's log of
`ecx`, argument, `esp` and return address, the registers and memory
equal the lifted call's.

## The commit arm

`physics.contact.commit` at `0x00318c10`, answering from the first call: the hook drives `commit::Commit` step by step (`contact_commit::Drive`, `parity::commit_begin` and `commit_resume`, the hook in `sim-bridge/src/sim_physics.rs`). Each advance runs on a fresh journal over guest memory and is stored before the step it ends at:

| Step | What the arm does |
|---|---|
| `Step::Call` | a guest call to the listener (an activation or constraint listener of a first point's world add, a contact listener other than Halo's `0x00277a00`): esp at retail's (`Callout::esp`), ecx the listener, the argument at `esp + 4`, the runtime's return token where retail has its return site; the callee's return resumes the kernel |
| `Step::Remove` | the same for the manager's `vt[+0x08]` when it is not the removal `0x00318e60`; its eax goes to `Commit::removed` |
| `Step::Guest` | a call out inside a contact listener or the removal answered in Rust (Halo's `0x00277a00`, `0x00318e60`, `halo::resume`): an effect call, or a listener or destructor the removal calls (thiscall, one argument, `ret 4`): its return address and arguments stored at `GuestCall::esp`, esp at `esp + 4`, eax, ecx, edx, ebx, esi, edi and xmm0's low lane as `commit::GuestCall` names them, the runtime's return token where retail has its return site; the callee's eax goes to `Commit::returned` and the next advance replays the listener or removal past the call |
| `Step::Done` | the return: eax (and ecx and edx where the exit sets them), ebx, ebp, esi and edi as at the entry, esp past the return and the four arguments |

The manager's removal runs in Rust (`halo::calls::Halo`, "Halo's contact callback" below). Halo's contact listener `0x00277a00` is a guest call (`Step::Call`) in play (`contact_commit::Ports::answers`): its port leaves a biped's component contact array (`+0x88`, `+0x8c`) empty, so the ground test `0x001f19c0` never lands the biped. `callback::listener` stays the model the differentials compare.

A listener or removal whose port declines (a callee the ports do not transcribe, `Fallback::Virtual`) is made as a guest call instead: the advance is made again from where it began with that one handed to the guest, its journal discarded. The arm answers Halo's listener and the removal as resumable (`commit::Calls::listener_resumable`, `commit::Calls::remove_resumable`), so each effect call under their holds, and each listener or destructor the removal calls, is a `Step::Guest`.

Only a listener or removal whose port declines before its first guest call is handed to the guest whole; once a guest call has run it cannot be made again, and a decline is the kernel's (a stranded call, below). The lifted `0x00318e60` runs only on such a hand-over. `contact_commit::Drive::begin_with` takes one more Rust listener, resumable the same way; the tests' stand-in uses it.

```mermaid
flowchart LR
    E[0x318c10 hook] -->|begin| A[Commit::advance on a journal] -->|Call / Remove / Guest| G[guest call at retail esp] -->|return| A
    A -->|Done| R[return]
    E -->|kernel declines first| L[lifted call]
```

Before its first guest call the arm runs the call ahead to its end on one journal with each guest listener and removal skipped, so a decline the kernel would report later (`grow`, `motion`, `island`, `float` in the seed) is reported while the lifted body can still take the call. The run ahead stops, taking the call, at the first `Step::Guest`: it runs no guest code, and the rest of the listener or removal reads what the call returns and stores, so nothing past it can be checked ahead. A decline after a guest call has run (a guest listener or an effect call changed what a later step reads, a replay meets a word its recorded stretch did not read) cannot go to the lifted body: it is counted by reason and on the arm, logged once as a gap, and the call returns as a full manager's does (eax the entry's with `0xffff` in the low half), its later stores not made. `parity::commit_counts` gives the guest calls made (effect calls included) and those stranded calls (`havok.islands`'s `commit_guest_calls` and `commit_stranded`).

- The commit and add-point arms accept all four x87 rounding modes.
  `contact_commit::entry` and `contact_point::capture` check the environment
  with `det::x87_soft_env`. The manifold and commit use the guest control
  word for x87 arithmetic and stores, independently of MXCSR.
- The x87 stack is empty at the entry, at each guest call and at the
  return. The model omits x87 condition codes, sticky exception flags and
  XMM registers except for xmm0's low lane at an effect call that reads it
  (`0x0017b030`'s level).
- `contact_commit::capture` and `parity::commit_enter` model the call
  to its walk, the entry the differential tests pin the head with.

Declines (`commit::fallbacks`, `havok.islands`'s `commit`); each but a stranded one runs the lifted call with nothing written:

| Reason | When |
|---|---|
| `memory` | a word is unmapped or unaligned, a store unwritable, a listener array or collidable chain longer than the game builds; not on valid state |
| `full` | more than 250 properties, counted only by the head model (`contact_commit::capture`); the arm and `Halo`'s add-point answer the entry's own exit, eax `\| 0xffff` (the caller's B, which `0x00302c70` leaves in eax) |
| `first` | a constraint class outside `commit::CLASS_SIZES` on a first point; `commit::add` on one journal also counts a guest call it would stop at |
| `grow` | the memory system is not the dispatcher transcribed, every pool answers null, or the overflow pool is not built yet (`0x00146e30` builds it with `rdtsc` and the kernel's allocator) |
| `motion` | a motion's `vt[+0x58]` is not `0x003198b0`; every motion class in the image has it, so not on valid state |
| `island` | the island's `vt[+0x08]` is not `0x00315f60`; the image has one island class, so not on valid state |
| `float` | an unmasked exception, a pending x87 exception, reserved precision, a nonempty x87 stack at entry, or non-finite friction, restitution, distance or mass |
| `unobserved` | kept on the wire; no call is audited, so it reads 0 |

`sim_havok_differential.rs` checks the head model against the lifted
call at its walk; `sim_havok_commit_total.rs` drives the arm on guest
memory with every listener and the removal a guest call and compares the
stubs' log, the registers and memory with the lifted call's; it also runs a
stand-in Rust listener that makes one or two effect calls through the arm
(each a `Next::Guest` with the callee's registers and stack argument)
against the lifted call with that listener run in place, and a listener
that declines after its first effect call, which strands the call; with
the manager's removal the image's, it runs the removal in Rust through
the arm, each stub listener it calls a `Next::Guest`, against the lifted
`0x00318e60`, and a removal that declines after its first call out,
which strands the call; `sim_havok_halo_callback_differential.rs` runs
the callback and the removal against the lifted code, the resumed
removal (`halo::resume::removal`) with stub listeners in every walk and
the constraint's destructor among them.

## Halo's contact callback

The world's contact listener array (`+0xb4`) holds one listener, Halo's
object built by `0x00277840`: its `+4` is the sub-object with vtable
`0x0045a74c` (`[0]` the contact `0x00277a00`, `[1]` the removal
`0x00278030`). The code is `sim_havok::halo`:

| Guest | Rust | What |
|---|---|---|
| `0x00277a00` | `callback::listener` | the contact listener: the two entities' motion classes and masses scale the response, then the callback |
| `0x00277b80` | `callback::callback` | the contact appended to the component's array, its response, the activity record and its hold |
| `0x001d0400`, `0x001cf400`, `0x001d06c0`, `0x001d87b0` | `object_contacts` | the component's contact array: append, fill, remove, respond |
| `0x001cf520`, `0x001d8ec0`, `0x002055f0`, `0x00205680` | `contact_effects` | the response, the impulse, the activity record, the list append |
| `0x002264a0`, `0x001d5500`, `0x0022a560`, `0x002266a0` | `activity_pool` | the activity entry's create, room, nearest player distance, release |
| `0x001d5460`, `0x002277b0`, `0x002294a0`, `0x002274f0`, `0x002276d0` | `activity_hold` | the holds: first, release, update, match |
| `0x00318e60`, `0x003183b0`, `0x00315d90`, `0x0031bc90`, `0x00316060`, `0x00278030`, `0x001d05d0` | `removal` | the manager's removal: the walks, the point, the island, Halo's removal listener |
| `0x00318f30`, `0x00318f10` | `calls::Manager` | the manager's property and point of an ID, the response's virtuals |

The effect code under the holds (`0x00177260`, `0x0018a6c0`, `0x00175fa0`,
`0x00189650`, `0x0017b030`, `0x002284c0`, `0x00227af0`) is not ported: each
is a guest call at retail's stack. The `_at` entries (`callback::listener_with`
down to `activity_hold::update_hold_at`) pass the guest's `esp` down the
chain, `0x002294a0`'s frame sits at retail's address
(`activity_hold::Frame::entered_at`), and each call out names its entry
and return address first (`activity_hold::Calls::site`). `halo::resume`
runs the listener, or the removal (`halo::resume::removal`), toward its
next call: the first new call has its frame
locals, return address and arguments stored and ends the run
(`commit::Step::Guest`); the next run replays from the listener's start,
serving each finished stretch's reads as recorded, answering each
finished call with its eax and dropping that stretch's writes, which the
guest already holds.

| Callee | Entered at | Returns to | Reads (prologue), pops |
|---|---|---|---|
| `0x002284c0` | `B - 0x2c` | `0x0022969e`, `0x00229b9f` | ecx, ten arguments, `ret 0x28` |
| `0x00189650` | `B - 0x08` | `0x002296da`, `0x0022971a`, `0x00229757` | eax, one argument, `ret 4` |
| `0x00175fa0` | `B - 0x08` | `0x002297f5`, `0x0022988d`, `0x00229925`, `0x00229cc2`, `0x00229d56` | one argument, `ret 4` |
| `0x0018a6c0` | `B - 0x08` | `0x00229bec`, `0x00229c12` | esi (`or eax, -1` first; the port sets eax too), one argument, `ret 4` |
| `0x00177260` (in `0x0022a060`, entered at `B - 0x08`) | `B - 0x18` | `0x0022a0c1`, `0x0022a0d2` | edi (from its callers; its body is not in the lifted source), one argument, `ret 4` |
| `0x00227af0` | `B - 0x24` | `0x00229e5a` | eax, edi, eight arguments, `ret 0x20` |
| `0x0017b030` | `B - 0x10` | `0x00229f86`, `0x00229fb2`, `0x0022a007`, `0x0022a046` | ecx, eax, xmm0's low lane, three arguments, `ret 0xc` |
| `0x00177260` (in `0x002266a0`, entered at `R`) | `R - 0x24` | `0x00226744`, `0x0022675a` | edi, one argument, `ret 4` |

The last column is what the callee reads before it writes, from its
prologue in the lifted code, and what its `ret` pops: the registers and
stack the arm sets for a `Step::Guest` (`commit::GuestCall`, built in
`halo::resume`). `sim_havok_commit_total.rs` makes every convention
through the arm, xmm0 and the frame pointers included.

`B` is `0x002294a0`'s frame base, its entry `esp` less 4, rounded down to
8, less `0xd8`. It is entered from `0x002277b0` at that call's `esp -
0x1c` and from `0x002266a0`'s record path at `esp - 0x2c`; `0x002277b0`
from `0x001d06c0` at `esp - 0x14`, `0x002266a0` at `esp - 0x20` and
`0x002264a0` at `esp - 0x14`; the callback `0x00277b80` enters
`0x001d0400` at `esp - 0xb0`, `0x001d5500` at `esp - 0x80` and
`0x002264a0` at `esp - 0x84`.

The removal names retail's stack the same way (`removal::remove_with`;
`E` the entry `esp` of `0x00318e60`): its walks and `0x0030ca30` are
entered at `E - 0x30`, so a contact listener runs at `E - 0x44` (return
`0x003183e3` from the world's walk, `0x00315db4` from an entity's),
Halo's removal listener enters `0x001d05d0` at `E - 0x60`, which
tail-jumps to `0x001d06c0` with the same `esp` (a contact's release at
`E - 0x74`), a constraint listener runs at `E - 0x58` (return
`0x003182d1`), and a constraint's destructor at `E - 0x64` (return
`0x003160fb`, thiscall, argument `1`). Every call out other than Halo's
removal listener goes through `activity_hold::Calls::object_call`.

What stays a `halo::Fallback::Virtual` with its address: the effect code
reached outside the `_at` chain (`removal::remove` with no calls out,
which the convex agent's removal uses), the CRT `pow` `0x00372d48`'s error paths in the curve types `9` and `10` of
`0x0013b390` (a NaN or infinite operand, a zero base with a negative
exponent, a negative base with a fractional exponent, a result out of the
double's range; `object_contacts::ci_pow` ports the rest, `fyl2x` and
`0x00327f84` on the x87 model, and type `10` remaps its input through the
control points `0x0013bec0`), a constraint's destructor (`vt[0]` on its
last reference) in `removal::remove`, and a constraint class outside `commit::CLASS_SIZES`
(`removal::class_rows`: the contact constraint, the event constraint
`0x00315720` and the scaled one `0x003155f0` give back their rows). The
last three are named gaps, kept once each in `halo::gaps()` for the
caller to log. The commit arm makes a listener or removal that refuses before its first guest call whole as a guest call (the lifted `0x00277a00` or `0x00318e60`); one that refuses after a guest call strands the commit. `commit::add` on one journal counts a refusal as `first`.

The [pair pass](havok-collide.md#the-pair-passes) can suspend an impulse
while the shell runs an island's activation listeners. A standalone
journal handles the body's pending reference and the island move, declining
when a destructor or activation listener must run.

## The triangle case

`gjk::triangle_case` runs `0x00303dd0` on a journal. Its one call out,
the penetration call `0x0030a6b0` (cdecl; shape A, shape B, transform,
simplex, differences, direction; a profiled wrapper of `0x00309b50`),
goes through the caller's `gjk::Penetration`. **E**

```mermaid
flowchart TD
    S[up to four vertex pairs to the frame] --> P[penetration call 0x0030a6b0]
    P --> O{one pair left?}
    O -- yes --> X[normal 1,0,0,0; sizes 1, 1]
    O -- no --> D[sizes 3, 3 less duplicates; B's placed in A's frame]
    D --> R{over four vertices?}
    R -- yes --> C[cut to four 0x00303b80]
    R -- no --> Q[the query's cases, until one leaves the loop]
    C --> Q
    Q --> N[normal = -direction]
```

| Sizes at entry | Pairs handed over (A's vertex, B's) |
|---|---|
| B three or more | `(A0, Bi)` for B's first three, then `(A0, B3)` (B four) or `(A1, B0)` (A two or more) |
| A three or more | `(Ai, B0)` for A's first three, then `(A3, B0)` (A four) or `(A0, B1)` (B two or more) |
| otherwise | `(A0, B0)` |

- The frame holds A's four vertices at `+0x20`, B's four in B's frame
  at `+0x60`, the count at `+0xa0`, `A - B` (B's in A's frame) at
  `+0xd0` and the direction at `+0x110` (`gjk::tri_frame`).
- After the call A's and B's first three vertices come back from the
  frame; A's parallel array and B's placed vertices do not.
- Duplicates: two vertices are one when `cmpltps` finds no lane of `x`,
  `y`, `z` of their difference's magnitude past the vector at
  `0x004801e0`. A's third against its second, else its first, drops it;
  then its first against its second gives the first the last vertex's
  place. B's the same in B's frame, the last test only with two left.
- The cut (`0x00303b80`, more than four vertices): a vertex inside the
  other side's triangle (`gjk::triangle`, not oriented, A's first) is
  that side's only vertex. Otherwise every pair of edges, one of each
  side, goes to `gjk::segments`; the nearest pair (strictly, first on a
  tie) keeps its triangle edges and each triangle's third vertex takes
  its last's place. B's arrays both follow.
- The cases are the query's table (the jump table at `0x0030484c` by the
  bytes at `0x00304878`), with the feature word cleared once before the
  first. Out with 0 stores B's size at `+0x08`, as in the query.
- Every exit but the one-pair one stores the direction, negated, as the
  normal. eax is the penetration call's.

`sim_havok_differential.rs` compares it with the lifted function, 512
seeds of capsules and polygons over every pair of sizes up to four, the
penetration call run lifted for both sides.

## The penetration call

`penetration::penetration` runs `0x0030a6b0` on a journal. With the
monitor stream off (else `monitor`) it builds the solver's state on its
frame and calls the solver `0x00309b50` (thiscall state; out; `ret 4`),
`penetration::solve`. The shapes' `vt[+0x30]` go through the caller's
`penetration::Calls`. **E**

| State | Holds |
|---|---|
| `+0x00` to `+0x30` | B's transform in A's frame, copied |
| `+0x40`, `+0x44` | shape A, shape B |
| `+0x48`, `+0x50` | the simplex (A's four, B's four in B's frame, the count at `+0x80`), the differences `A - B` |
| `+0x4c` | the polytope's retry count, 0 |

The solver's jump table (`0x0030a698`) picks a case by the simplex
count. Each case either grows the simplex by a support point or, when
its simplex is flat, drops the count and falls to the case below. `edi`
remembers how far the simplex has grown.

| Count | Flat when | Not flat |
|---|---|---|
| 4 | `\|(D3 - D0) . n\|` not above `0x0045dc70` | the expanding polytope `0x00309e2e` ("The expanding polytope" below) |
| 3 | `\|n\|^2` is 0, `n = (D0 - D1) x (D1 - D2)` | `0x003093e0` along `n`: below `0x0045dc70` over the plane, the plane exit; else the point joins, count 4 |
| 2 | `\|D0 - D1\|^2` not above `1e-6` | `0x00309700`: count 3 |
| 1 | `\|D0\|^2` not above `1e-6` | `0x00309610`: count 2 |
| 0 | | `0x003094d0`, which can end the call with 0 |

| Function | Does | Ported |
|---|---|---|
| `0x00309300` (thiscall state; direction, out; `ret 8`) | A's support along the direction, B's against it (rotated into B's frame), B's placed in A's frame | `Solver::support` |
| `0x00309200` (thiscall state; triple; `ret 4`) | a triple joins: `A - B` to the differences, A's and B's own to the simplex, count up one | `Solver::append` |
| `0x003093e0` (thiscall state; direction, triangle, out; `ret 0xc`) | the supports along and against the direction; the higher over the triangle's first difference stays, its height at `+0x30` | `Solver::tri_support` |
| `0x00309610` (thiscall state; `ret`) | the supports along and against `D0`; the farther from `D0` joins | `Solver::grow_point` |
| `0x00309700` (thiscall state; `ret`) | the edge's perpendicular (the smallest of `\|u\|`'s lanes zeroed, the other two swapped, one negated) and `u` crossed with it, both unit; the higher `0x003093e0` joins | `Solver::grow_segment` |
| `0x003094d0` (thiscall state; flag, out; `ret 8`) | the support along the translation negated (`+y` when tiny) joins; a tiny `D0` ends the call: `out` gets the direction, A's point, `\|D0\|`, weight 0.5 | `Solver::first` |
| `0x00308260` (cdecl; p, a, b, c, out) | `p`'s weights on the triangle: the plane solve on the x87 when the determinant is above 0, else the longest edge's projection | `penetration::barycentric` |

- Flat after growing past its size, a simplex returns 2. A flat
  triangle after a grown segment takes the line exit `0x0030a162`:
  normal the edge's unit perpendicular, point between A's first two
  vertices at `a / ((a + a) + c)`, `a` the taxicab length of `D0` and
  `c` the word at `0x004136c4`.
- The plane exit `0x0030a2f3`: normal the triangle's unit normal, point
  A's vertices by `0x00308260`'s weights of the vector at `0x004801e0`
  on the differences' triangle.
- Both exits store distance 0 and weight 0.5 and return 0.
- The units are one Newton step on `rsqrtss`. The perpendicular's `w` is
  a frame word the guest never stores; only stack words see it.
A count over four also goes to the polytope (`ja 0x00309e2e`).

### The expanding polytope

`Solver::polytope` runs `0x00309e2e` to `0x0030a150` and `0x0030a440`
to `0x0030a694`. The polytope object (`0x00309a50`, at `esp+0x820`),
its faces, vertices and free list, and the two point arrays are the
solver's frame objects, dead at its return, so they are Rust values;
only the support call's direction (the face's normal, at the face's own
slot) and the stack words the guest reads back go through the journal.
**E**

```mermaid
flowchart TD
    T[tetrahedron on D0..D3, 0x0030ad20] --> N[nearest face 0x00309120]
    N --> S[support along its normal 0x00309300]
    S --> C{point below 0.001 over a face vertex? 0x002da730}
    C -- yes --> A[answer 0x0030a440]
    C -- no --> V[visible faces go, horizon 0x0030abe0]
    V -- 2 --> R[retry]
    V -- 0 --> F{room for a vertex and the faces?}
    F -- no --> A1[answer, eax 1]
    F -- yes --> X[new faces round the horizon 0x0030ae70]
    X -- 0 --> N
    X -- 2 --> R
    R --> D{retry count}
    D -- 1 --> K[keep one vertex, rerun the cases]
    D -- 2 to 19 --> J[empty simplex, jittered translation, rerun the cases]
    D -- 20 --> A2[answer, eax 2]
```

| Object | Holds |
|---|---|
| polytope `+0x00`, `+0x04` | the visibility margin (`1e-5` each round) and the nearest visible height (`FLT_MAX`) |
| `+0x08` | the free list of face slots, 100 inline |
| `+0x1b0` | the faces, 100 inline, `0x50` bytes: unit normal, distance at `+0x10`, three edges of (start vertex, next edge, twin edge, face) from `+0x14`, flag byte `+0x44` |
| `+0x2100` | the vertices, 55 inline, `0x20` bytes: the difference, the horizon edge starting there at `+0x10` |
| `esp+0x4a0`, `esp+0x120` | A's points and B's in B's frame, one per vertex, 55 inline |

| Function | Does | Ported |
|---|---|---|
| `0x0030ad20` | four faces from the table at `0x00413700`; vertices 0 and 1 swap when vertex 0 is above face 3 | `Solver::tetrahedron` |
| `0x0030a9d0` (thiscall face) | normal `(V0 - V1) x (V1 - V2)`, one Newton step on `rsqrtss`; distance `n . V0` | `Solver::face_plane` |
| `0x00309120` (thiscall polytope) | the least distance, the first on a tie, freed faces (`FLT_MAX`) included | `Solver::nearest_face` |
| `0x0030a770` (thiscall face; point, margin, nearest; `ret 0xc`) | height above the margin: 1, the nearest lowered to it; else 2, the margin raised to the height plus `1e-5` (x87) when that is above it; 4 when the margin is not below the nearest | `Solver::visible` |
| `0x0030abe0`, `0x0030a880` (thiscall polytope; count, last, face, point; `ret 0x10`) | from the nearest face, each untested twin tested and a visible one recursed into; a twin not visible gives a horizon edge (counted, the last kept, stored at its start vertex); a 4 stops with 2; each visible face is freed | `Solver::expand_from`, `Solver::horizon` |
| `0x0030ae70`, `0x0030a950`, `0x0030ac50` (thiscall polytope; count, last, point; `ret 0xc`) | the point joins as a vertex; face slots from the free list's end, then new; round the horizon from the last edge, each slot the face (edge end, edge start, new vertex) with its twins and plane; 0 when the ring closes | `Solver::add_vertex` |
| `0x0030a810` (thiscall polytope) | every face flag and vertex horizon cleared | `Solver::clear` |
| `0x0030aac0` (thiscall polytope; face; `ret 4`) | across the first edge whose `(e x n) . V` is below `-1e-4` when the starting face's distance is not above 0, or its `0.9` share is not above the twin's; a face walked before ends it | `Solver::walk` |
| `0x00309270` (cdecl; seed, lo, hi, out) | `x`, `y`, `z` of `(0x3039 - s * 0x3e39b193) & 0x7fffffff` times `2^-31`, plus `lo`, times `hi - lo` (x87); `w` not written | `Solver::jitter` |
| `0x002da730` (thiscall out; rows, v; `ret 8`) | the three rows dotted with `v`, `w` the third's | inline in `Solver::polytope` |

- Converged: any of `(P - Vk) . n` below the vector at `0x00461f20`
  (`cmpltps`, `0.001`).
- The answer: the face's vertices to the first three differences, then
  `0x00308260`'s weights of the vector at `0x004801e0` on them. A weight
  below 0 walks the face, ten walks at most; the tenth face keeps the
  ninth's differences and weights. A's and B's points of the face's
  vertices become the simplex of three. `out` gets the normal negated,
  the point `(w0 A0 + w1 A1) + w2 A2` and the distance negated; its
  weight stands. eax 0, 1 (an array would fill: 55 vertices, or fewer
  free face slots than horizon edges) or 2 (twenty retries).
- A retry adds one to the state's `+0x4c`: the first keeps the simplex's
  first vertex, the next eighteen empty it and add `0x00309270`'s
  jitter (seeded by the count, `-1e-4` to `1e-4`) to the translation,
  `w` included from the frame word the jitter leaves.
- The arrays are inline and never grow: the guest checks the vertex and
  face room before a round, so the allocator's `vt[+0x14]` frees never
  run. A face array or slot list past 100 declines (`memory`).

`sim_havok_differential.rs` compares the call with the lifted one, 1024
seeds of capsules and polygons, one to four pairs, some repeated, some
pairs apart; the only decline is `monitor`.

## Support virtuals

The query takes new support points through each shape's `vt[+0x30]`
(thiscall shape; direction, out; `ret 8`). A shape's type is its
`vt[+0x14]`, a `mov eax, type; ret`. **E**

| Type | Vtable, support | Does | Leaves | Ported |
|---|---|---|---|---|
| 7, capsule | `0x00455500` (Halo's), `0x00455458` (Havok's); `0x002ddd30` | `(B - A) . d` (packed, `y + x` then `z +`), spilled and compared with `0.0` on the x87 (`fcomp`); end A `+0x10` only when below, else end B `+0x20` (equal and unordered too); the end to `out`, `w` the ID `0x3f000000` (A) or `0x3f000010` (B) | eax the ID, ecx `out` | `shape_support::capsule` |
| `0x17`, biped wrapper | `0x004122f0`; `0x002dbd40` | the pill at `+0x30` answers through its own `vt[+0x30]`; then when `offset . d` is above zero (`test ah, 0x41`), the offset `+0x10` is added to `out`, all four lanes, and `out.w` goes back through `fld`, `fstp` as the child left it | ax the x87 status word over the child's eax, ecx the aligned frame word, the child's edx | `shape_support::biped` |
| 4, sphere | `0x004554c0`, `0x00455418`; `0x002decf0` | the zero vector to `out`, all four lanes | eax `out`, ecx the shape | `shape_support::sphere` |
| 5, triangle | `0x00456048`, `0x00455e78`; `0x002fcfd0` | the three vertices (`+0x10`, `+0x20`, `+0x30`) dotted with `d` packed (`x`, `y`, then `z` terms); the x87 takes vertex 1 when `d2 <= d1` (`fcomp`, `test ah, 0x41`: unordered too), else vertex 2, then vertex 0 only when `d0` is above that; the vertex to `out`, `w` its byte offset from `+0x10` with `0x3f000000` | eax `out`, ecx the shape, edx `w` | `shape_support::triangle` |
| 6, box | `0x00455ef0`, `0x00455d88`; `0x002fe450` | the half extents (`+0x10`) xor `d` and the sign mask `0x004124a0`; the vector to `out`, `w` its three sign bits (`movmskps`) with `0x3f000000` | eax `out`, ecx `d`, edx `w` | `shape_support::box_support` |
| 8, convex vertices | `0x00456008`, `0x00455d48`; `0x002fd260` | blocks of four vertices (`0x30` bytes: four x, four y, four z; pointer `+0x30`, block count `+0x34`, shifted left two and read signed); the four dots packed, `cmpltps` against the best (starting `-FLT_MAX`); a lane above picks the winner on the x87 (a lone lane, or a `fld`/`fcomp` chain over lanes 0 to 3 from `0x002fd320`, `0x002fd32f` or `0x002fd356` by the mask, the later lane on ties), its value through `fld`, `fstp` the new best; the vertex to `out`, `w` the index with `0x3f000000` | eax `w`, ecx the z word, edx the index and 3 | `shape_support::convex` |
| `0x18`, convex polygon | `0x004560b8`; `0x001ee350` | over the signed count `+0x14`, the vertex at `+0x20 + 16 i` whose `v . d` `comiss`es above the best so far, starting at `-FLT_MAX` (`0x004409d4`): the first on ties, none for NaN; no vertices reads vertex 0 | eax `out`, ecx the shape, edx the count | `shape_support::polygon` |

The query seeds its simplex through `vt[+0x34]` (thiscall shape; IDs,
count, out; `ret 0xc`), a vertex per 16-bit ID. **E**

| Type | `vt[+0x34]` | Does | Ported |
|---|---|---|---|
| 7, capsule | `0x002dddb0` | the end at `+0x10 + id`, `w` the ID with `0x3f000000` | `shape_support::capsule_vertices` |
| `0x17`, biped wrapper | `0x002dbdb0` | the child's, whatever the count; then for each of `count` vertices (none when `count - 1` is below zero) the offset added, all four lanes, `w` through the x87 as the child left it | `shape_support::biped_vertices` |
| `0x18`, convex polygon | `0x001ee3d0` | vertex `id` whole, last ID first | `shape_support::polygon_vertices` |
| 4, sphere | `0x002ded10` | `count` zero vectors | `shape_support::sphere_vertices` |
| 5, triangle | `0x002dddb0` | the capsule's: the vertex at `+0x10 + id` (the IDs are byte offsets) | `shape_support::capsule_vertices` |
| 6, box | `0x002fe490` | the half extents times the corner `0x00413460 + 16 id`, `w` the ID with `0x3f000000` | `shape_support::box_vertices` |
| 8, convex vertices | `0x002fd430` | the vertex `id` (block `id >> 2`, lane `id & 3`) word by word, `w` the ID with `0x3f000000` | `shape_support::convex_vertices` |

- The biped wrapper takes its child as a callback; the port answers for
  whichever child the caller dispatches, and the differential test gives
  it a capsule.
- The x87 work runs through the `x87::abi` helpers on the guest's state,
  so the status word, the tags and the popped registers match. A
  polygon count over 256 declines.

The support virtuals and the biped wrapper's `vt[+0x34]` are compared
with the lifted functions in `sim_havok_differential.rs`, 1024 seeds
each; the vertex virtuals also run inside the query's comparisons. The
query arm calls them all.

## The query arm

`physics.agent.query` at `0x003048a0` (thiscall on the state; shape A,
shape B, transform, cache, out; `ret 0x14`), answering from the first call as the process call does (sim-rewrite-havok.md §9.5). Six call sites
reach it, `0x002ee47a` to `0x002ef02a`. `closest::query` runs
`gjk::query` with every call out in Rust (`closest::Ported`):

| Call | Answered by |
|---|---|
| a shape's `vt[+0x30]`, `vt[+0x34]` | the port of the function its vtable holds, picked by address: capsule, biped wrapper (its child the same way, four deep at most), convex polygon, sphere, triangle, box, convex vertices |
| the triangle case `0x00303dd0` | `gjk::triangle_case` |
| its penetration call `0x0030a6b0` | `penetration::Port`, the support virtuals as above |

- Each support or vertex virtual runs on a fresh x87 state under the
  entry's control word and the entry's MXCSR: the query reads no
  register, flag or x87 state a call leaves.
- The answer: every store above the entry's esp, with eax, ecx and edx
  the query's, ebx, ebp, esi, edi, and esp past the five arguments. The
  frames below esp (`0x10000` bytes: the solver's `_alloca` alone takes
  `0x3004`) are left out. The x87 condition codes, the sticky exception
  flags and the XMM registers are not modelled.
- `replaces_guest`: the query and the 24-function region only it reaches (`0x00303dd0`, `0x0030a6b0`) leave the lift; a refused call stops by name (`parity::query_refusal`). Declines, counted by reason (`closest::fallbacks`, `havok.islands`'s `query`):

| Reason | When |
|---|---|
| `memory` | a word is unmapped or unaligned, a store unwritable, an array past the port's bounds (256 simplex vertices, the polytope's 100 face slots) |
| `shape` | a shape's `vt[+0x30]` or `vt[+0x34]` has no port: multi-sphere (`0x00455e44`, `0x00456088`), transform (`0x004553f0`, `0x00455498`), and the non-convex classes (collection, BV tree, list, MOPP, welding and bounding-volume wrappers, phantom callback, `0x00456134`), whose slots hold stubs or tree walks the query does not take |
| `float` | an unmasked exception, an x87 stack not empty at the entry |
| `monitor` | the monitor stream is on |
| `unobserved` | kept on the wire; no call is audited, so it reads 0 |

`sim_havok_differential.rs` runs the arm against the lifted query with
every callee lifted, 1024 seeds of capsules, polygons, biped wrappers,
spheres, triangles, boxes and convex vertices shapes over every pair, the stall byte clear in one of four.

## The add-point arm

`physics.agent.point` at `0x00302c70` (cdecl, seven arguments), answering from the first call. `contact_point::answer` runs
`contact_point::answer_all`, every way the call ends, the manager's add (the commit) and removal in Rust:

| End | eax | ecx, edx |
|---|---|---|
| moved | the slot | the distance and weight words |
| taken | the count | the count, the ID word |
| refused (the add's ID `0xffff`, or a full manager: `B \| 0xffff`) | the add's eax | not set: scratch |
| cut back to four | the count left | not set: scratch |

ebx, ebp, esi and edi are kept, and esp is past the return. The two
callers (`0x002eede4`, `0x002fa965`) write eax, ecx and edx before they
read them. Declines (`contact_point::fallbacks`, `havok.islands`'s
`point`) run the lifted call:

| Reason | When |
|---|---|
| `memory` | a word is unmapped or unaligned, a store unwritable, a count past 256 |
| `commit` | the manager's add is not the commit or its removal not `0x00318e60`, or the commit needs a guest call (a listener no port answers); the lifted call's add then goes through the commit arm |
| `float` | an unmasked exception, a pending x87 exception, reserved precision or a nonempty x87 stack at entry. All four rounding modes are supported as in [the commit arm](#the-commit-arm) |
| `unobserved` | kept on the wire; no call is audited, so it reads 0 |

The add-point call writes no monitor entry, so the monitor stream does
not decline it.

`sim_havok_point_differential.rs` runs the arm on a full manager whose
add is the lifted commit: eax, the kept registers and memory equal the
lifted call's.

## Not verified

- How many of a match's convex calls the arm answers; `answered` and the
  declines on `havok.islands` give it.
- What the motion's two positions and allowance are (**S**).
- The penetration call's retries add a frame word the jitter leaves to
  the translation's `w`; the port reads that word from its own frame
  writes, the guest from whatever its calls left there. The penetration
  comparison did not tell the two apart; a comparison of the query arm would.
- The event constraint's `vt[+0x28]` (`[0x00480770]`), which the
  removal of a constraint after `0x00315340` needs.
- How many guest calls a match's commits make, and whether any commit
  is stranded by a decline after one (`parity::commit_counts`, not on
  `havok.islands`).
- That a commit whose Halo listener or removal port declines before its
  first guest call runs the lifted `0x00277a00` or `0x00318e60` as a
  guest call: no test makes such a call.
- That a contact release on the removal path (`0x001d06c0` under
  `0x001d05d0`) makes its effect calls through the arm at `E - 0x74`: the
  tests' contacts hold no activity entry.
- How many query and add-point calls a match's shapes let answer:
  `shape` and `commit` on `havok.islands` give it. The classes the `shape`
  row names have no port.

## Related

- [havok-runtime.md](havok-runtime.md): the agents and the convex child state.
- [havok-step.md](havok-step.md): the agent census.
- [sim-rewrite-havok.md](sim-rewrite-havok.md): slice 5 and §9.5.
