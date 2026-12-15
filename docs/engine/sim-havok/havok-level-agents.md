# The Havok level-mesh agents

Status: Partly built. The three reversed process calls are typed entries. The BV-tree agent `0x002ea410`, its child-list update `0x002e96a0` and the sphere welding agent `0x002fb150` are lifted.
Code: `crates/engine/engine/src/havok_level_agents/` (`reversed.rs`), `crates/engine/sim-bridge/src/sim_physics.rs` (`install_level_agents`). Tests: the unit tests in `reversed.rs`.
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

## Interfaces

| Point | Address | Entry |
|---|---|---|
| `HAVOK_TREE_REVERSED` | `0x002eb990` | `reversed::tree_entry` |
| `HAVOK_WELD_REVERSED` | `0x002faa60` | `reversed::weld_entry` |
| `HAVOK_SPHERE_WELD_REVERSED` | `0x002fb910` | `reversed::sphere_weld_entry` |

Guest calls kept in the lift: `0x002ea410`, `0x002fa2f0`, `0x002fb150`.
The vtables are listed in [havok-step.md](havok-step.md), "Collision agents".

## Rules and limits

- A fault on a guest read or write ends the entry with the fault, as the
  guest's own access would.
- The mask is read from the guest, so a patched mask is followed.

## Evidence

- **Disassembly:** the three bodies are byte-identical except for the
  call's rel32 (`h2 disasm 0x2eb990 40`, `0x2faa60`, `0x2fb910`).

## Not verified

- No differential test runs the reversed entries against the lifted
  bodies: only the unit tests check them.

## Related

- [havok-step.md](havok-step.md): the agent registry.
- [havok-collide.md](havok-collide.md): the pair pass.
- [havok-structure.md](havok-structure.md): the polygon a level child is.
