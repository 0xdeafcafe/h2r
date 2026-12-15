# The Havok level-mesh agents

Status: Partly built. The three reversed process calls, the child-list update `0x002e96a0`, the BV-tree agent `0x002ea410` and the sphere welding agent `0x002fb150` are typed entries, and the pair pass runs the BV-tree agent inline. The welding agent `0x002fa2f0` is lifted, compared by its oracle (`sim_physics::weld`).
Code: `crates/engine/engine/src/havok_level_agents/` (`reversed.rs`, `children.rs`, `tree.rs`, `sphere_weld.rs`, `wide.rs`), `crates/engine/engine/src/havok_passes/collide.rs` (`Work::TreeChildren`), `crates/engine/sim-bridge/src/sim_physics.rs` (`install_level_agents`). Tests: the unit tests in `reversed.rs`, `children/tests.rs`, `tree.rs`, `sphere_weld/tests.rs`, `wide/tests.rs` and `havok_passes/collide.rs`.
Always installed: the physics entries have no switch.

A level-mesh agent pairs a body with a shape that holds many children:
a BV tree over the level's MOPP, or a welding wrapper over that tree. On
each step it asks the tree which children overlap the other body, keeps
one child agent per overlapping child, and calls each child agent. The
island pair pass (`havok_passes::collide`) reaches these agents first.
The entries here answer every other call, by address, with no lifted
body to fall back to.

## How it works

### Reversed agents

`0x002eb990` (BV tree), `0x002faa60` (welding) and `0x002fb910` (sphere
welding) are one 95-byte body that differs only in its direct call
(`h2 disasm 0x2eb990 40`). `engine::havok_level_agents::reversed` runs
these steps:

| # | Retail | Here |
|---|---|---|
| 1 | `esi = [[collector] + 4]`: the point count | `count` |
| 2 | the direct call (`0x002ea410`, `0x002fa2f0`, `0x002fb150`), ecx the agent, arguments `(B, A, input, collector)` | a guest call: the direct call's own entry answers it |
| 3 | for each point from `esi`, while `i < [[collector] + 4]` (signed, count read again each pass): the normal at `[[collector]] + 0x30 i + 0x10` `xorps` the mask at `0x004124a0` | `flip` |
| 4 | `ret 0x10`, eax the last `[collector]` read | `Ret` |

`havok_passes::collide` runs the same steps inline (`Work::Reverse`).

### Child-list update

`0x002e96a0` (thiscall on the agent, `(A, B, input, create)`, `ret 0x10`)
keeps the agent's twelve-byte child array (`+0x0c`, count `+0x10`,
capacity `+0x14`; each `{key, -, agent}`) in step with the tree's
overlapping keys. `engine::havok_level_agents::children::update` runs
it in retail's order (`h2 disasm 0x2e96a0 560`):

| # | Retail | Here |
|---|---|---|
| 1 | `0x002da4d0`: A's transform in B's space | `relative` (`sim_havok::gjk::relative`) |
| 2 | x87: `t = tolerance * [0x0045dbbc]`, then `t + tolerance`, each stored binary32 | `widen` (`sim_havok::fp::X87`) |
| 3 | `[A]->vt[+0x18](relative, t + tolerance, aabb)` | a guest call |
| 4 | byte `[0x00461f08]` set and no lane of `\|cached - new\|` above `t`, max then min: return (eax 1) | `within` |
| 5 | the AABB cached at `agent + 0x20`; `[B]->vt[+0x30](aabb, query)` into a frame array of 128 inline keys | a guest call |
| 6a | byte `[0x00480398]` set: stale children destroyed (`vt[+0x14]`) and removed in place, then each new key inserted at its query index (regrowth `0x002d9160` to `max(2 capacity, count + 1)`) | `linear` |
| 6b | clear: keys sorted (`0x002e9360`), children and keys merged into a LIFO array (`0x002e93e0`), the agent's array reallocated when short, overwritten, the LIFO array given back (`0x002e9480`) | `merge`, `sort` |
| 7 | a new key: `container->vt[+0x34](key, buffer)`, then `[input + 4]->vt[0](out, input, A, collidable, container, key)`; its byte set: `create(A, collidable, input, [agent + 8])`, else the empty agent `0x004805a4` (`0x00301a40`) | `child`, `create` |
| 8 | the query array's storage freed when the query grew it | `update` |

The create callback `0x002e90f0` is inline: the dispatcher `[input]`'s
function at `+0x18c + 4 (32 type(A) + type(B))`, each type a shape's
`vt[+0x14]`, called cdecl with the same four arguments. Every virtual,
the memory system's included (`[0x00480118]`: `vt[+0x10]` allocate,
`vt[+0x14]` free, `vt[+0x24]` and `vt[+0x28]` the LIFO's), is a guest
call.

### The BV-tree agent

`0x002ea410` (thiscall on the agent, `(A, B, input, collector)`,
`ret 0x10`), `engine::havok_level_agents::tree::entry`:

| # | Retail | Here |
|---|---|---|
| 1 | a timer record `0x00412ac8` while the stream `[0x00480154]` is below `[0x00480158]` | `marker` |
| 2 | the child-list update `0x002e96a0(A, B, input, 0x002e90f0)` | `children::update` |
| 3 | the child array and its end read once; a timer record `0x00412ab8`; the container `[[B] + 0xc]` | the same reads |
| 4 | each child: `container->vt[+0x34](key, buffer)`, then `child->vt[+0x10](A, {shape, key, [B + 8], B}, input, collector)` | guest calls |
| 5 | a timer record `0x004129fc` | `marker` |

The island pair pass runs the same steps inside its dispatch
(`havok_passes::collide`, `Work::TreeChildren`): the update is a guest
call its own entry answers, the shape call's eax comes back through
`Dispatch::complete`, and each child agent is dispatched as the pass
dispatches any agent, so a convex or sphere child runs in Rust
([havok-collide.md](havok-collide.md#the-pair-passes)).

### The sphere welding agent

`0x002fb150` (thiscall on the agent, `(A, B, input, collector)`,
`ret 0x10`), `engine::havok_level_agents::sphere_weld::entry`, for a
sphere against a welded tree:

| # | Retail | Here |
|---|---|---|
| 1 | the collidable `{[[B] + 0xc], [B + 4], [B + 8], B}`; the child-list update `0x002e96a0` on it | `children::update` |
| 2 | a LIFO array of `[agent + 0x10]` 48-byte candidates (`0x002faeb0`) | `children::local_new` |
| 3 | each child whose agent is not the empty agent: its shape (`[tree + 0xc]->vt[+0x34]`) and both types (`vt[+0x14]`); when the dispatcher's function is `0x002f0e70` (sphere against triangle: Havok types 4 and 5; a level polygon, type `0x18`, is an alternate of the convex type 1 and never meets it), a candidate `{position, FLT_MAX, normal, agent, shape, key, kind}` (regrowth `0x002d91d0`) and its kind from `0x002f0f70`; else the child's `vt[+0x10](A, collidable, input, collector)` | `point` |
| 4 | a selection sort on distance (`+0xc`, the first strictly smaller, x87 `fcom`); after each pick, every later kind-2 candidate not nearer than `[0x00412f58]` whose offset along the pick's normal is not above `[[input + 0xc] + 0xc]` gets kind 0 and swaps with the last active one | `order` |
| 5 | every candidate: kind set: copied to the collector (regrowth `0x002d91d0`); an agent with no id (`+0xc` word `0xffff`) gets one from the manager `[agent + 8]`'s `vt[+4](A, collidable, input, point)`, the id goes to the point's `+0x20`, no id drops the point; kind 0 with an id: the manager's `vt[+8](id)`, the id cleared | `emit` |
| 6 | the LIFO array given back (`0x002faf50`) | `children::local_free` |
| 7 | `ret 0x10`, eax `0x002faf50`'s: the candidates' capacity word when the array never grew (negative), else the memory system's free (`[0x00480118]->vt[+0x14]`) | `Ret` |

`0x002f0f70` moves the triangle's three vertices into B's space
(`vertices`, SSE under `sim_havok::fp::Exact`), calls the closest
feature `0x00308d90(A's centre, vertices, agent + 0x10, out)`, and
(`reach`) when the radii plus the tolerance pass the distance (x87,
53 bits) writes the position `centre + normal (polygon radius -
distance)`, the gap `distance - radii` in its fourth lane and the normal;
kind 1, or 2 for a non-zero answer, 0 out of reach. The manager's add
and remove are guest calls.

### On a wide map

A wide structure's guest collision is empty and its MOPP keys its
collidables as type 7 ([wide-geometry.md](../wide-geometry.md#physics-keys)).
With a level installed with its collidables, the child-list update and
the sphere welding agent answer the level shape's two entries themselves
(`havok_level_agents::wide`):

| Call | When | Here |
|---|---|---|
| `[tree]->vt[+0x30](aabb, query)` | the slot holds the level's box query `0x1eea50` | the program `[tree + 0x10]` decoded once per level (`Tree::query_box` under the game's x87 control, its flags to the status word); its keys appended as entry F appends them, the array grown by `0x2d91d0`; then the key pass `0x1eece0` in place (a type 7 key naming a polygon and no broken pane, and a published live face, kept; a broken pane's key dropped; any other a gap); then the live faces under the box |
| `[container]->vt[+0x34](key, buffer)` | a type 7 key, the slot the getter `0x1ef950` | `StructureGeo::polygon(key)` through `structure::build_live_bits`; a key naming nothing or a ring the builder refuses is the empty shape, a gap |

A type 6 key's child, any other shape and a retail map keep the guest
call. The box query's loop over type 2 keys has nothing to do: no type 2
key is kept.

## Interfaces

| Point | Address | Entry |
|---|---|---|
| `HAVOK_TREE_REVERSED` | `0x002eb990` | `reversed::tree_entry` |
| `HAVOK_WELD_REVERSED` | `0x002faa60` | `reversed::weld_entry` |
| `HAVOK_SPHERE_WELD_REVERSED` | `0x002fb910` | `reversed::sphere_weld_entry` |
| `HAVOK_TREE_CHILDREN` | `0x002e96a0` | `children::entry` |
| `HAVOK_TREE_PROCESS` | `0x002ea410` | `tree::entry` |
| `HAVOK_SPHERE_WELD_PROCESS` | `0x002fb150` | `sphere_weld::entry` |

Guest calls kept in the lift: `0x002fa2f0`, `0x00308d90`.
The vtables are listed in [havok-step.md](havok-step.md), "Collision agents".

## Rules and limits

- A fault on a guest read or write ends the entry with the fault, as the
  guest's own access would.
- The mask is read from the guest, so a patched mask is followed.
- The update's frame is its own, below the entry: the callees see
  other stack addresses than retail's for the transform, the AABB, the
  collidable and the arrays, and the same values in them.
- The x87 tolerance runs under the game's control word `0x027f`; a
  fault the helper reports is a gap, answered in host binary64.
- Each entry hands the float effects of its own SSE and x87 work to the
  CPU (`Cx::fp`): the MXCSR flags its arithmetic raised, and the x87
  status word as retail's instruction sequence leaves it, the compares'
  condition codes included (`sim_havok::fp::X87` runs retail's `fld`,
  `fadd`, `fcom`, `fstp` in order). The SSE arithmetic runs under the
  guest's MXCSR at entry.
- With the timer stream open the BV-tree agent writes its three records
  ([havok-step.md](havok-step.md#timer-stream)); its eax is then the
  last record's time word.
- A transform `0x002da4d0` cannot read (unmapped or not 16-aligned) is
  a fault, as `movaps` would raise.

## Evidence

- **Disassembly:** the three bodies are byte-identical except for the
  call's rel32 (`h2 disasm 0x2eb990 40`, `0x2faa60`, `0x2fb910`).
- **Differential:** `tests/level_agents_differential.rs` (feature
  `differential`) runs each entry and its lifted body over seeded worlds,
  every virtual a stub in a guest vtable and `0x308d90`, `0x2fa2f0` and the
  reversed agents' direct calls answered at their addresses. It compares
  the stubs' calls (stack addresses masked, the words they read
  included), eax, esp, the callee-saved registers, MXCSR, the x87
  control, status and tag words, and RAM outside the dead stack. Its
  seeds cover the cache test, the merge and the linear walk (the reserve
  when an insert finds the array full), more than 128 query keys, both
  create callbacks, the LIFO from the cursor and from `vt[+0x24]`, the
  timer stream open, and the sphere welding agent's candidates, hidden
  ones, ids added and removed and a full collector.

## Not verified

- The differential has not run against the image yet.
- The x87 data registers the balanced `fld`/`fstp` pairs leave in empty
  slots, and the x87 last-instruction pointers, are not modelled.
- On a wide map, the child agent's full call on a type 7 polygon: the
  closest-feature query, the convex agent `0x2eeb40` (contact, manifold,
  the manager's add and removal stubbed on both sides) and the weld pass
  are compared against the lifted code
  ([wide-geometry.md](../wide-geometry.md#verification)); the arm's
  manager add through the real manager (`commit::ADD`) on a polygon is
  not. A level polygon never reaches the sphere-triangle agent
  `0x2f0e70` (`a_level_polygon_never_meets_the_sphere_triangle_agent`,
  from the image's registration code), so the sphere welding agent's
  candidate path never runs for a level child and `0x308d90` stays lifted.
  The wide unit test computes its contact points itself.

## Related

- [havok-step.md](havok-step.md): the agent registry.
- [havok-collide.md](havok-collide.md): the pair pass.
- [havok-structure.md](havok-structure.md): the polygon a level child is.
