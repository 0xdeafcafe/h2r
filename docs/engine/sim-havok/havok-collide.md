# The Havok collide phase

Status: The phase, the island collide, the island's broadphase pass, the agent pass, both pair passes, the two listener walks, the pending pass and the two removal passes are Rust inside the shell (`engine::havok_shell`, `engine::havok_passes`); the integrate phase, the world passes' one lifted caller, is Rust too. The pair manager's update, new sphere contact commits, the convex calls the model declines and several agent classes still call the guest. The three world passes' frame replays (`sim_physics/world_passes.rs`) have no caller left.
Code: `crates/engine/engine/src/havok_passes.rs` (the four island passes), `crates/engine/engine/src/sim_physics/weld.rs` and `weld_leaves.rs` (the weld pass and its leaves), `crates/engine/engine/src/sim_physics/world_passes.rs`, `crates/engine/engine/src/havok_shell.rs` (the phase), `crates/hooking/guest-layout/src/points.rs` (the points below). Tests: `havok_shell_matches_lifted` (the phase, against the lifted `0x30fcb0`); `weld_differential.rs`, `weld_leaves_differential.rs` (the weld pass and its leaves); `havok_world_passes` (`crates/engine/engine/tests/sim_physics_differential.rs`).
Always installed: the physics entries have no switch.

The first of the world step's two phases. The step tree, the censuses
and the persistent writes are [havok-step.md](havok-step.md)'s.

## The phase

`0x0030fcb0` (thiscall world, `&{dt, 1/dt}`, `ret 4`) is Rust inside the
Havok shell: `Shell` in `crates/engine/engine/src/havok_shell.rs` runs it
after `_controlfp`, as stages of row 11 and of the checkpoint bracket
(`havok_bracket::Bracket`). It has no hook and no lifted caller. Every call
under it is a guest call of the row or the bracket, returning to the
driver, so the scheduler can stop in any of them. **E**

| Order | Does | Resume |
|---|---|---|
| 1 | step copy `W+0x150`, the 16 bytes at `[W+0xcc]` to `W+0x140`, the four terms below | |
| 2 | `W+0x12c = 1`; `0x0030f6b0` when `W+0x24 > 0` (signed) | `0x0030fd8b` |
| 3 | `W+0x12d = 1`; for `i` while `i < W+0x0c` (read again after each island): `0x00317d30(island[i], W+0xc4, W+0x140)` | `0x0030fdb3` |
| 4 | when `W+0xac != 0`: `W+0x12d = 0`, cdecl `0x003188c0(W, island[i], step)`, `W+0x12d = 1` | `0x0030fdfc` |
| 5 | `W+0x12d = 0`, `W+0x12c = 0`; `0x0030f6b0` when `W+0x24 > 0` | `0x0030fe59` |
| 6 | `0x0030fc30` when `W+0xf4 != 0`; `0x0030cda0` when `W+0x100 != 0` | `0x0030fe6a`, `0x0030fe7b` |
| 7 | `0x0030f6b0` when `W+0x24 > 0`; cdecl `0x003187a0(W, step)` | `0x0030fe89`, `0x0030feba` |

The terms are x87 under the caller's control word, through the `x87`
crate's ABI with the status word, tags and last-instruction pointers kept
as retail leaves them: `W+0x170 = dt * W+0x180`, `W+0x174 = fild(W+0x17c) *
1/dt`, the copies `W+0x198`/`+0x19c`, `W+0x1a0 = fild(W+0x17c) * W+0x170`,
`W+0x1a4 = W+0x180 * W+0x174`, each `fstp dword`. The iteration count is a
32-bit integer, so its product can round twice under a 64-bit precision
control; the crate models that.

Registers at the return: ebx, ebp, esi and edi as on entry, ecx the slot
the entry pushed (the world), eax `[0x00480158]`, the flags from the last
monitor compare. With the monitor stream open the port writes retail's
timer records ([havok-step.md](havok-step.md#timer-stream)). Test: `havok_shell_matches_lifted`
(`sim_havok_differential.rs`, against the lifted phase with seeded callees
that change the island count, the pending count and the removal counts).

## The island's broadphase pass

`0x003175e0` (thiscall island, `(broadphase, input)`, `ret 8`), which the
island collide `0x00317d30` calls first, is `havok_passes::Broadphase`, a
stage machine the shell drives. Rust runs the LIFO blocks, the tolerance
(x87), the AABB loop and the queued-pair copy; the calls left are the
LIFO's virtuals, the broadphase's, the shapes' and the agents' (callouts of
row 11). The added and removed arrays sit in the shell's block
(`havok_passes::frame`); retail's exception record is not kept. **E**

| Order | Does | Guest call |
|---|---|---|
| 1 | the added and removed pair arrays at `S+0x28`, `S+0x3c` | `0x0030d870(W+0x238)` each, inline (`ArrayOp::init`) |
| 2 | LIFO blocks from `[0x00480118]`: 32 bytes an entity (AABBs), 4 (handles), 16-aligned; inline when they fit in `+0x0c`, else `vt[+0x24](../bytes)` | |
| 3 | tolerance `input[+8] * [0x0045dbbc]`, x87 under the caller's control word | |
| 4 | per entity `e`: handle `e+0x1c` (0 when `e+0x0c` is 0), AABB | `shape vt[+0x18](motion+0x20, tolerance, out)` |
| 5 | broadphase update | `vt[+0x14](handles, aabbs, n, &added, &removed)` |
| 6 | the island's queued pairs `I+0x74`, count `I+0x78`, appended to the added array, the count cleared | `0x002d9160` when the array must grow |
| 7 | both blocks back to the LIFO: inline, unless the block is the cursor's (`+0x14`) or `+0x14` is 0 | `vt[+0x28](block, bytes)` |
| 8 | the agent pass, then `I+0x30 = 1` | `0x003173f0(added, n, removed, n)` |
| 9 | both arrays destroyed, the exception record restored | `0x0030d900` each |

Registers at the return are retail's: eax and edx as the last destructor
leaves them, ecx the saved exception record, the flags from `add esp,
0x4c`. With the monitor stream open the stage writes retail's records
([havok-step.md](havok-step.md#timer-stream)). Test: `havok_shell_matches_lifted` (`sim_havok_differential.rs`): the
lifted pass runs for real with its callees stubbed, and the stage makes the
same calls, with the same registers and arguments, and leaves the same RAM.

## The agent pass

`0x003173f0` (thiscall island, `(added, n, removed, m)`, `ret 16`), the
broadphase pass's last call, is `havok_passes::Agents`, nested in the
broadphase machine. It returns at once when both counts are 0. **E**

| Order | Does | Guest call |
|---|---|---|
| 1 | sort the added, then the removed pairs | cdecl `0x00372b50(pairs, n)` each, inline (`havok_array::sort_pairs`) |
| 2 | scratch array for `I+0x6c + n` pairs | `0x0030d9a0`, inline (`ArrayOp::init`, 16 bytes an element) |
| 3 | the collector: `I+0x9c`/`+0xa0` the old pairs' cursor and end, `I+0xa4` the scratch cursor, `I+0x98 = W+0xcc`; the manager's `+0x24 = I+0x1c` | |
| 4 | the update, which creates and destroys agents through the collector | `[W+0x138].0x003728c0(added, n, removed, m, W+0xd0 ? W+0xd0 + 8 : 0)` |
| 5 | manager `+0x24` back to its own `+0x100`; the old pairs left after the cursor copied on, 16 bytes each | |
| 6 | when the new count passes `I+0x70 & 0x7fffffff`: free the owned storage (sign bit clear), allocate `count * 16` | LIFO `vt[+0x14](storage, bytes, 0x12)`, `vt[+0x10](bytes, 0x12)` |
| 7 | the scratch pairs into `I+0x68`, the count to `I+0x6c`, the scratch array destroyed | `0x0030da30`, inline (`ArrayOp::free`) |

## The pair passes

The island collide calls one of two passes on the island's pairs
(`I+0x68`, count `I+0x6c`, 16 bytes each: the two collidables' `+0x10`,
the agent, the pair's step state). Both are stages in
`havok_passes::Pairs`: `0x00317950` when the
world's byte `+0x23e` is set, else `0x00317c00`;
thiscall island, `(input)`, `ret 4`. A point array (`0x00317060`, 64
points of 48 bytes; `0x00317100` destroys it; both inline, `ArrayOp`)
collects each pair's points. **E**

Per pair with an agent, the point count is cleared, the agent's
`vt[+0x10](a, b, input, &points)` collides, and the agent's manager
(`agent+8`) `vt[+0x0c](a, b, input, &points)` processes the points. The
plain pass skips the process call when no point came back.

`engine::havok_passes::collide` dispatches by the target in the agent's
table. A stack of pending children and normal reversals carries a nested
collision across calls.

| Target | Work inside the pass |
|---|---|
| `0x002eda30` | Capture the list's count and child pointers array once. Read each shape through A's current shape array at stride 8, then collide the child with A's motion, its index and a link to A. |
| `0x002e6690` | Unwrap A's shape at `+0x0c`, preserving the key and motion in a child linked to A. |
| Reversed methods in [the agent table](havok-step.md#collision-agents) | Exchange A and B. After the direct agent finishes, XOR the sign bits of all four normal lanes of the points it appended. Read the collector again in case it grew. |
| `0x002ed7f0` | The phantom and empty methods return immediately. |
| `0x002eeb40` | `engine::havok_agent::convex_pair` runs the whole call, `sim_havok::convex::process_full`, on a journal at the call's own stack pointer: the separated path, the closest-feature query, the manifold's add and refresh, and the manager's add (`0x00318c10`) and removal (`0x00318e60`) through `halo::calls::Halo`. Stores below that stack pointer are dropped, as the arm drops them. A decline writes nothing and makes the guest call, whose arm runs the same model and counts the reason. |
| `0x002efe60` | `sim_havok::sphere` compares the squared distance to the squared sum of the tolerance and both radii. It appends the contact, reuses its cached ID or asks the manager's slot 1 for a new ID. A refusal decrements the array count. Separation retires the ID through `halo::removal`. |
| `0x002ea410` | The BV-tree agent ([havok-level-agents.md](havok-level-agents.md#the-bv-tree-agent)): its child-list update `0x002e96a0` is a `havok_agent_collide` call (its own entry answers it), then each child: the container's `vt[+0x34](key, buffer)` as a `havok_shape_aabb` call, whose eax is the shape, then the child's agent dispatched as any, on the collidable `{shape, key, B's motion, B}` in a frame below the tree's. |

The welded trees, biped agent, other shape methods and a
declined convex call run through `havok_agent_collide`. The tick holds a single store seam
around successive child calls through that slot. Each child keeps its own
count and time.

A sphere's `havok_contact_add` has its own seam. The
manager can activate an island and create new agents on its first contact.

`sim_havok::halo::process` handles the manager's `0x00318fb0` in the pass.
It copies the two vectors of every point to its slot through the manager's
ID map, then decrements the callback timer. At zero, it reloads one plus
the smaller unsigned interval at `entity+0x5c`.

It walks the world
(`0x00318440`), then entities A and B (`0x00315e00`) in that order.
Each walk visits the listeners in reverse and compacts null slots.
Halo's `0x00278100` follows both root collidables, selects the component
and matches its contacts by ID, other component and signed body indices
(`0x001d0770`). Each match reaches `halo::contact_effects::response`.

An impulse on a sleeping body suspends the walk. `contact_effects::Wake`
removes the pending reference (`0x0030c560`), yielding a destructor call
if needed. The shell's `Stage::Wake` activates the island (`0x0030ccd0`)
and runs its listeners before the impulse reads the motion again.
Other contact listeners take the five-word event through `havok_listener`.

`contact_process_matches_lifted`, `sphere_agent_matches_lifted`, `convex_pair_pass_matches_lifted` and
`list_pair_pass_matches_lifted` in `engine/tests/sim_havok_differential.rs`
compare the stores against retail.

The adaptive pass sets the collide input `[W+0x254]`: `+0x0c = 2`, and
`+0x10` the pair's time of impact, `state * W+0x248 + W+0x244` (x87, `fild`
of the state). After the collide, with `+0x0c` still set:

| Pair state | Points | Then |
|---|---|---|
| ≥ 0 | one nearer (a point's `+0x0c` below the time of impact, ordered) | state + 1, `0x00316460(input, pair, &points, toi + W+0x248)` |
| ≥ 0 | none nearer | when state > 0 and the earliest point (`0x003163c0`, inline, `havok_passes::earliest`: the least time from `[0x00414fb4]`, a point replacing it only when it is above that point's, ordered) is above `(state - 1) * W+0x248 + W+0x244`: state - 1 |
| < 0 | | time of impact -1000; when the state is -2 and no point is below `[0x0045dbd8]`, state 0 |

Clearing `+0x0c` also starts a substep. `havok_passes::substep` owns
`0x00316460`. If the motion fractions differ, it moves the later body back
to the earlier time and collides again. Separation starts a binary search
between the two times. Penetration or equal starting times start a search
over the shared sweep.

Each sample clears the points and runs the same
agent dispatcher as the initial collide. A contact inside tolerance ends
the search. The manager processes the final points once.

The search stops at the interval width in `W+0x24c`. Persistent penetration
sets the pair state to −3 and retries with time of impact −1000. The
single-body exit puts that motion at the earlier time and sets mode 2.
The shared exit restores both original times and keeps the agent's mode.

`sim_havok::motion_solve::retime` implements motion slot `+0x74`.
`0x0031a2b0` and `0x0031b700` undo the previous fraction and integrate the
new fraction with the saved velocities. Each pass computes the swept radius
with the x87 time product and advances the pose with its binary32 value.
The fixed and keyframed slot `0x0024dc50` returns immediately.
`adaptive_substeps_match_lifted` compares sample order, motion writes and
the final contact data against the lifted pass.

## The world passes

The collide phase and the integrate phase run the three passes as stages
of the shell (`Stage::Pending`, `Stage::Release`); the island merge, the
removals, `0x00279740` and the destructor are its guest calls. No lifted
code calls the three entries, which stay frame replays in `world_passes.rs`
with every call inside a guest call. **E**

| Pass | Point | Does |
|---|---|---|
| `0x0030f6b0` (thiscall W) | `HAVOK_PENDING_MERGES` | per pending pair at `W+0x20` (count `W+0x24`, read again each pair) whose islands (`entity+0x44`) differ: `0x00278eb0(a)` (inline in the shell), `W.0x0030f030(a, b)`, `0x00278ed0(a)` (inline); then the count is 0 |
| `0x0030fc30` (thiscall W) | `HAVOK_ENTITY_REMOVALS` | per entity at `W+0xf0` (count `W+0xf4`): in an island, `W.0x0030f800(&scratch, e)`; reference count `+6` down; at 0, `0x00279740(e)` keeps it (count 1) or `vt[0](../1)` destroys it; then the count is 0 |
| `0x0030cda0` (thiscall W) | `HAVOK_CONSTRAINT_REMOVALS` | as above over `W+0xfc`/`+0x100`, the island read through `+0x0c` (the first entity), removal `W.0x0030ca30` |
| `0x003188c0` (cdecl W, island, step) | `HAVOK_ISLAND_LISTENERS` | listeners at `W+0xa8` (count `W+0xac`), last first: `vt[+4](island, step)` |
| `0x003187a0` (cdecl W, step) | `HAVOK_STEP_LISTENERS` | listeners at `W+0x90` (count `W+0x94`), last first: `vt[+4](W, step)` |

After either listener walk the null slots a listener left are dropped,
last first, the rest shifted down and the count reduced.

## The weld pass

The welding agents' process call `0x002fa2f0` collects one candidate
record per child of the tree, sorts them by distance, removes the ones a
closer welded candidate hides, and hands the rest to the add-point call or
the manifold refresh. The pass is a structural port (`sim_physics/weld.rs`,
the typed entry `HAVOK_WELD_CONTACTS`) and its leaves are Rust kernels with
typed entries (`sim_physics/weld_leaves.rs`); all their lifted bodies are
pruned. **E**

| Step | Retail | In the port |
|---|---|---|
| Child list update | `0x002e96a0(a, &T, input, 0x002e90f0)` | guest call |
| Candidate array | `0x002f9c10` on `S+0x6c`, one `0x100`-byte key buffer per child | guest call (a typed entry) |
| Per child with a live agent | shape `[vt+0x34]`, two types `[vt+0x14]`, accept byte `[0x00461f0c]`, then `[vt+0x10]` (rejected) or `[vt+0x20]` and `0x002f9e80` | guest calls; the record filled and the normal rotated (`0x002da730`) in Rust |
| Sort and weld | selection by distance; an accepted record welds the later ones (`0x002fa0d0`) | Rust |
| Existing points | each candidate's child points (`+0x18`, from `+0x40`) weld the candidates | Rust |
| Emit | add-point `0x00302c70` for an accepted record in the welded count; refresh `0x00302eb0` for each | guest calls |
| Release | `0x002f9ca0`, then `[vt+0x14]` for an owned buffer | guest calls |

`S` is esp after the prologue, `((entry − 4) & ~15) − 0x330`. The port
writes retail's frame: every local, saved register, the SEH record and
the return address of each inline call (`0x00301a40`, `0x002da730`,
`0x002fa0d0`), and leaves every register, flag, x87 and XMM value retail
has at each guest call. While the monitor stream is on it appends
retail's two records, the counter read outside the memory lock. The
manifold refresh stays a guest call: `sim_havok::manifold::refresh`
declines a non-finite floor, which a candidate's stale distance can give.
`weld_differential.rs` compares the pass with the lifted call at every
guest call and the return, all RAM included.

| Leaf | Point | Does | Guest calls |
|---|---|---|---|
| `0x002da730` | `HAVOK_ROTATE` | `out = M0·v.x + M1·v.y + M2·v.z`, packed, lane 3 carried | none |
| `0x002f97e0` | `HAVOK_WELD_TEST` | out of reach: distance `+0x0c` not below `[0x00412f58]`, normal dot not below `T+0x10`, or offset along the query's normal past `T+0x0c` | none |
| `0x002f9b40` | `HAVOK_WELD_ASSIGN` | one `0x80`-byte record copied field by field | none |
| `0x002f9c10` | `HAVOK_WELD_ARRAY_NEW` | array header over a LIFO block of `n·0x100` bytes | `[vt+0x24]` when the LIFO is short |
| `0x002f9ca0` | `HAVOK_WELD_ARRAY_FREE` | the block back, then an owned buffer | `[vt+0x28]`, `[vt+0x14]` |
| `0x002f9e80` | `HAVOK_WELD_PUSH` | one record appended, copied from an uninitialised local | `0x002d91d0` when full |
| `0x002fa0d0` | `HAVOK_WELD` | each later candidate with flag `+0x7c` = 1 that the test keeps in reach swapped with the last and dropped | none |

The candidate record, `0x80` bytes: `+0x00` and `+0x10` two vectors of
the closest-feature result, `+0x20` the distance, `+0x24` a second
float, `+0x30` the contact point, `+0x40` its normal in the child's frame,
`+0x50` the point again with the distance in lane 3, `+0x60` the normal
rotated by B's transform,
`+0x70` the child agent, `+0x74` the shape, `+0x78` the key, `+0x7c` 1
for a vertex or edge feature, `+0x7d` 1 for an accepted candidate.

Each kernel leaves what the function leaves: registers, arithmetic flags,
the x87 state with its last instruction and operand, MXCSR, the XMM
registers, and every store, its frame and SEH record included. A guest call
is made at retail's esp with retail's ecx and arguments, the return token
where retail has its return address. `weld_leaves_differential.rs`
compares each leaf with its lifted body at every guest call and at the
return, all RAM included.

### Stale candidate bytes

`0x002f9e80` copies a local record into the new slot. Retail writes only
its two flag bytes (`+0x7c`, `+0x7d`, zeroed); the other `0x7e` bytes are
the stack below the caller, `[A − 0x80, A)` for `A = (esp − 4) & ~15` at
the push's entry. They hold whatever the frames that ran there left. The
kernel copies the same guest bytes, so the slot is retail's for the same
stack. The caller overwrites every field of an accepted candidate (flag
`+0x7d` 1) but `+0x28..+0x2f` and `+0x7e..+0x7f`, which nothing reads.
A rejected candidate keeps its stale `+0x00..+0x6f`: its stale distance
`+0x20` takes part in the sort, so it moves accepted candidates, and the
manifold refresh reads it. The bytes depend on what ran below, which is
why the frames the Rust callers write matter: a Rust frame writes no
retail locals, and a guest call's return token sits where retail's return
address was. The pass's own guest calls leave none of their return slots
in the bytes a record keeps: only the closest-feature call's, at the
record's `+0x78`, falls inside, and the key overwrites it.

## Related

- [havok-step.md](havok-step.md): the step tree and its contracts.
- [havok-integrate.md](havok-integrate.md): the phase after this one.
- [sim-rewrite-havok.md](sim-rewrite-havok.md): the phase 5 plan.
