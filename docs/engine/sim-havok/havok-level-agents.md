# The Havok level-mesh agents

Status: Partly built. The three reversed process calls, the child-list update `0x002e96a0` and the BV-tree agent `0x002ea410` are typed entries, and the pair pass runs the BV-tree agent inline. The sphere welding agent `0x002fb150` is lifted.
Code: `crates/engine/engine/src/havok_level_agents/` (`reversed.rs`, `children.rs`, `tree.rs`), `crates/engine/engine/src/havok_passes/collide.rs` (`Work::TreeChildren`), `crates/engine/sim-bridge/src/sim_physics.rs` (`install_level_agents`). Tests: the unit tests in `reversed.rs`, `children/tests.rs`, `tree.rs` and `havok_passes/collide.rs`.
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

## Interfaces

| Point | Address | Entry |
|---|---|---|
| `HAVOK_TREE_REVERSED` | `0x002eb990` | `reversed::tree_entry` |
| `HAVOK_WELD_REVERSED` | `0x002faa60` | `reversed::weld_entry` |
| `HAVOK_SPHERE_WELD_REVERSED` | `0x002fb910` | `reversed::sphere_weld_entry` |
| `HAVOK_TREE_CHILDREN` | `0x002e96a0` | `children::entry` |
| `HAVOK_TREE_PROCESS` | `0x002ea410` | `tree::entry` |

Guest calls kept in the lift: `0x002fa2f0`, `0x002fb150`.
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
- The timer stream on is a gap: its records carry `rdtsc`, which has no
  port, so none is written.
- A transform `0x002da4d0` cannot read (unmapped or not 16-aligned) is
  a fault, as `movaps` would raise.

## Evidence

- **Disassembly:** the three bodies are byte-identical except for the
  call's rel32 (`h2 disasm 0x2eb990 40`, `0x2faa60`, `0x2fb910`).

## Not verified

- No differential test runs the reversed entries, the child-list
  update or the BV-tree agent against the lifted bodies: only the unit tests check them,
  over scripted virtuals.

## Related

- [havok-step.md](havok-step.md): the agent registry.
- [havok-collide.md](havok-collide.md): the pair pass.
- [havok-structure.md](havok-structure.md): the polygon a level child is.
