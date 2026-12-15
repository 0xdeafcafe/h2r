# Pose callees (`bd090`'s animation leaves)

Status: Partly built. Six of `bd090`'s animation callees are Rust leaf
ports. In the typed entry the small flag leaves (`b8bd0`, `bf5a0`,
`bfc90`, `bff10`, `bfe80`, `bfed0`, `bfe20`, `b6780`) and the after-root
dispatcher `1090d0` are Rust too, and so is the animate `bdb60` (its kernel
`sim_objects::post_pose::animate`; its element, base pose, layers and
blend are guest calls).
Code: `crates/engine/engine/src/sim_native/pose_callees.rs`, called from
`crates/engine/sim-bridge/src/sim_post_pose.rs` (`Calls::rust`, the typed
entry in play) and `crates/engine/engine/src/sim_physics/node_matrices.rs`
(`direct`, `callee!`, the oracle body). Tests: `crates/engine/engine/src/sim_native/pose_callees/tests.rs`,
`crates/engine/engine/tests/sim_native_differential/pose_callees.rs`.
Switch: `impl.sim.pose-callees` (on), listed in [switches.md](../../runtime/switches.md).

The node matrices `bd090` (the typed entry
`sim_bridge::sim_post_pose::node_matrices_entry`, and the oracle body
`sim_objects::pose`, which [skeleton-walk.md](skeleton-walk.md)
describes) runs each of these callees as a Rust function at its call site
instead of a guest call.
Each port leaves every register, flag, MXCSR bit and byte the guest
function leaves, its dead stack included, so the code after the site
cannot tell which ran. A port whose callee reaches code that is still
guest declines before writing anything, and the site makes the guest
call.

## How it works

At a call site, `direct` pushes the return address the call pushes, runs
the port and resumes at the site. A decline restores the CPU, and the
guest call pushes the same word to the same address.

| Callee | Port | Runs natively | Declines |
|---|---|---|---|
| `16d940(definition, out)` | `seed_orientations` | always: each node's rotation `+0x18` and translation `+0xc` into its record, scale 1.0 | never |
| `e1670(eax handle)` | `root_scale` | always: zero unless body `+0x34b` is 1 and `+0x3dc` is 3, else the fade `1ec640` of the record at `+0x3ec`, times `[45ded8]` | never |
| `a98b0`, `a9940(ecx handle)` | `motion_position`, `motion_basis` | false for an attached object, one without motion (`+0xd8` bit 0), a mode `[[4cf77c] + 8]` other than 4 or 5, no motion `+0xd4`, or a dead record (byte `+0x20b2`) | a live record: `a9820` makes a virtual call (the typed `bd090` then runs the motion kernel, `sim_objects::post_pose::motion`, the record class's `+88` a guest call) |
| `1c6440(ecx channel)` | `animation_graph` | the clip's element in the graph or the slot's parent graph (`1daea0`), with the preload `1dd9d0` closed | both preload gates `[510c20]` and `[510c21]` set (the typed `bd090` then runs the element and preload in Rust, below) |
| `1d3920(component, mask, scale)` | `component_nodes` | flags `+4` bit 9 set, or node count `+0x74` at or below 0 | the node loop, which makes virtual calls (the typed `bd090` then runs `1d3920`'s kernel, `sim_objects::post_pose::component_nodes`, its virtual calls guest calls) |

The fade `1ec640` is `1 - (now - start) · seconds · rate` with
`now = [[510c54] + 8]`, `seconds = [[510c54] + 4]`, `rate = [45de04]`,
clamped to `[0, 1]`; a start tick of `-1` is zero. It runs on the `simd`
crate's SSE model (`cvtsi2ss`, `mulss`, `subss`, `comiss`), which rounds
and raises flags as the MXCSR says. A NaN takes the lower bound's branch
and comes out NaN, as in the guest.

The ports that can decline run in a dry pass (`Dry`): their stores go to
a list of at most 16 words, and their reads see that list byte by byte
before guest memory, as the guest's reads see its own stores. Only a pass
that reaches the function's return writes its stores, in order.

## Interfaces

- Called from the typed entry's host (`sim_post_pose::Calls::rust`,
  which hands it the guest call's registers, `esp`, the guest's MXCSR at the entry and
  arguments, the return address written at `esp`; a decline makes the guest
  call) and from `node_matrices::update`, at `bd18c` (`e1670`), `bd1a7`
  (`1d3920`), `bd2a1` (`16d940`), `bd37d` (`1c6440`), `bd432` (`a98b0`)
  and `bd462` (`a9940`). Other callers of these functions still reach
  the guest, but for `e1670` (a typed entry, `sim_bridge::sim_biped::callees`,
  kernel `sim_objects::biped::queries::root_scale`) and `1d3920`, `a98b0`
  and `a9940` (typed entries, `sim_bridge::sim_post_pose`, kernels
  `sim_objects::post_pose::{component_nodes, motion}`): a guest call to
  one, and its port with the switch off, run its kernel.
- `pose_callees::stats()` counts, per callee, the calls a port ran and
  the ones it declined.
- The switch is read in `sim_bridge::sim_native`'s build.

## Rules and limits

- The ports assume a masked MXCSR (`sim_physics::supported` for the body;
  for the typed entry, `sim_post_pose::Calls::pose_under`, which keeps
  every callee a guest call, a gap, under one that unmasks an exception).
- A fault in `16d940` or `e1670` leaves the stores before it, as the
  guest's would, and is reported by the body. A fault in a declining
  port's dry pass declines, and the guest call faults itself.
- The dry pass compares virtual addresses. A store into a page that
  another virtual address aliases is not seen through the alias.
- `1c6440` declines whenever the preload is on. The typed `bd090`'s host
  then runs `sim_post_pose::Calls::graph_element`: a dry pass reads the
  element, the gates and the variant chain (`1daea0`, `1dafc0`, `1dd9d0`,
  `1dd840`), and each streamed element whose resource byte `+10` is set
  is one guest call of the cache request `1236f0` at retail's `ESP`. A
  fault in the dry pass, or a chain past 4096 variants, is a gap and the
  guest call. The oracle body (`sim_physics::node_matrices`) makes the
  guest call.

## Evidence

- `pose_callees/tests.rs` (no image): each port's values against the
  disassembly on synthetic memory (records, fades inside and past both
  bounds, every false answer of the motion queries, the graph's own
  element and a slot's parent's, the component's early returns); every
  decline leaves the CPU and all memory unchanged.
- `sim_native_differential::pose_*` (`H2_XBE`): each port against the
  lifted original on the interpreter, every store in order and the whole
  architectural state, under six MXCSR modes; records over the nodes
  they copy, NaN and infinite seconds, a slot past the count, an element
  that sums to zero, the component's frame at four alignments.
- `sim_post_pose::tests::the_installed_hosts_graph_element_matches_1c6440`
  (`H2_XBE`): `Calls::graph_element` against the lifted `1c6440` over
  seeded graphs (own and parent graph, aliases, variant chains, streamed
  flags, resource bytes, gates on and off), each `1236f0` a stub.
- `sim_physics_differential::object_node_matrices` and the
  `sim_objects_differential` shells run `bd090` with the switch off: their
  fixtures answer these callees as guest calls.

## Not verified

- How often each port declines in a headless 2v2 sim (`stats()`), and the
  time saved per tick.
- Run parity: `h2 sim diff` with `impl.sim.pose-callees` on against off,
  identical gameplay hashes.

## Related

- [skeleton-walk.md](skeleton-walk.md): `bd090`'s node loop.
- [object-update.md](../sim-objects/object-update.md): `bd090`'s body.
- [sim-render-split.md](../sim-bridge/sim-render-split.md#2-node-matrices): the tick-end builds that call it.
