# The Havok world in Rust: end state and slices

Status: Design. Slices HV1 (the physics address space and the overflow marks) and HV2 (row 11's shell) are built; HV3 is built for its first eight frames (the step wrapper, the collide phase, the island collide, the two listener walks, the pending pass and the two removal passes), and the checkpoint bracket `0x1c2b10` (HV11's first piece) is Rust, so those two have no hook and no lifted caller; the island broadphase, the two pair passes and the agent pass run inside the shell. The slice table and row 11 describe the remaining calls.
Code: `crates/engine/sim-havok/src/space.rs` (`Space`), `crates/engine/sim-havok/src/overflow.rs` (`used`, `open`, `close`), `crates/engine/engine/src/havok_shell.rs` (`Shell`, `ROW`), `crates/engine/engine/src/havok_bracket.rs` (`Bracket`, `entry`). Tests: `the_overflow_marks_match_the_lifted_hooks`, `havok_shell_matches_lifted`, `havok_bracket_matches_lifted` (`crates/engine/engine/tests/sim_havok_differential.rs`), the unit tests in `havok_shell.rs`.
Switch: none.

```text
today                                    end state
-----                                    ---------
row 11  World, shell in Rust (HV2)        row 11  World  sim_havok::step(&mut Space, ..)
  12 callees: 0x311100, glue, walk
  0x311100, 0x30fcb0  Rust in the shell    step -> collide -> islands -> pairs -> agents
  bracket 0x1c2b10   async entry, Rust     plain Rust calls, no guest frame, no hook
  ...  7 frame ports, 39 resume sites     shapes, agents, motions: enums, not vtables
  9 answering arms, 3 compare arms         a case with no port panics by name
heap bytes: watched guest pages          heap bytes: the World's Space, never copied
  refreshed after port rows               lifted Havok and glue: not in the image
```

Phase 5 of [sim-rewrite.md](sim-rewrite.md) ends with the Havok step, its
library and Halo's glue as Rust that the `World`'s row 11 calls directly,
over bytes the `World` owns. The port stays bit for bit with retail at
30 Hz (decision 8.1), so the bytes keep retail's layout at retail's
addresses. [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md) specifies the
kernels and their float rules; this page is the route from its hooks and
arms to a call tree the lifter can drop. The rule that must hold: code
ownership moves slice by slice, data ownership moves once, at the end.

## Decisions this page implements

| Decision | Where it lands |
|---|---|
| Physics is bit-exact with retail; superbounces survive; `dt` stays 1/30 s ([sim-rewrite.md](sim-rewrite.md) §8.1, §8.6) | "Float rules"; every slice's oracle is the lifted body |
| Films and co-op lockstep agree across arm64 and x86-64 (§8.2) | "Float rules"; the cross-architecture run in "Oracles" |
| The Havok heap is a byte store for good ([sim-world-design.md](sim-world/sim-world-design.md), "Stores") | "Data ownership" |
| Native only: no switch, no fallback arm, a gap in sim or memory panics by name | "What must go" |
| The lifted image holds no Havok code | HV12, "What must go" |

## Starting point

Sizes are address spans between function starts (**E**,
`h2 analyze --functions`). The library is `0x2d7000..0x320560` (1,391 functions,
289 KB); the glue is 462 functions, 125 KB
([lifted-to-rust-map.md](sim-bridge/lifted-to-rust-map.md), "Physics glue and Havok").

| Piece | Shape today | Code |
|---|---|---|
| Row 11 | a `World` row: the shell `0x1c3d30` is Rust (`Shell`), with the step wrapper, the collide phase (island passes, pending and removal passes included), the integrate phase and all four listener walks inside it; the removal, array, LIFO, agent, listener, broadphase, solver-key and split-pass calls, the glue and the walk's leaves are its 25 declared callouts, fourteen of them virtuals; the two [pair passes](sim-havok/havok-collide.md#the-pair-passes) own list dispatch, reversed agents, BV-tree agents, sphere pairs, the convex agent's whole call, adaptive retries with motion retiming and the manager process with its listeners. The record merge `0x30ed40` (with the destroy of a record both islands hold: the agent's `vt[+0x14]`, fourteen functions over the thirty-nine agent tables, and the contact manager's `vt[+0x10]`, `engine::havok_agent`, over the heap's free and the deferred array's growth), the island's constraint leave `vt[+4]` `0x316060`, the pair's scratch `vt[+0x28]` (the nine constraint classes' functions), the action entities `vt[+0x18]` (no class exists: a stop), the motions' `vt[+8]` and `vt[+4]` (`motion_solve::forces` and `pose` by class) and the deactivators' `vt[+0x14]` and `vt[+0x18]` (`sim_havok::deactivation::test`) are inline, another motion or deactivator class or a held action a named gap; the island amount's `vt[+0x10]` `0x315fe0` (inline in the entity removal); the islands' join `0x315f60` and leave `0x315fb0` (inline in the split pass); the pair collector `0x317d90` and the union-find `0x372200`, `0x372390`, `0x372300` (inline in the split pass); the overflow marks (`0x278e60`, `0x278e80`, `0x278eb0`, `0x278ed0`, over the use sum `0x147090`), the pending flag `0x30bc40`, the kept test `0x279740`, the pending list's tail `0x278300`, the island integrate `0x316a20`, the deactivation test `0x316b30`, the island merge `0x30f030` with the wake `0x30ccd0`, the removals `0x30f800` and `0x30ca30` with the listener walks `0x3180f0`, `0x3182b0` and `0x315c90`, the island deactivation and release bookkeeping and the split pass `0x30e720` (`engine::havok_split`) are inline | `engine::havok_shell`, `engine::sim_tick::SYSTEMS` |
| Checkpoint bracket | an async entry at `0x1c2b10` (`Bracket`): the save, revert and rebuild bracket, with the step as the shell's `Shell::step_only`; its six callees are guest calls, with no seam | `engine::havok_bracket`, `sim-bridge/src/sim_physics.rs` |
| Rebuild deactivation | an async entry at `0x1c50c0` (`Rebuild`): Halo's own call of the island deactivation after a revert, over the shell's `Shell::deactivation`, so the lifted `0x30cc60` has no caller | `engine::havok_rebuild`, `sim-bridge/src/sim_physics.rs` |
| Three world passes (Rust in the shell) | 3 frame ports with no caller left, each replaying retail's frame and returning into lifted callees at 9 resume sites | `engine/src/sim_physics/{world,world_passes}.rs` |
| Island integrate | the shell runs it (row 11), so nothing reaches the answering arm or its frame replay (4 sites) for a decline; both stay installed until a later lane deletes them | `sim_physics::ISLAND_INTEGRATE`, `parity::integrate_enter` |
| Deactivation test, broadphase batch, convex agent, closest-feature query, add-point | answering arms: capture a prediction on a `Journal`, apply its spans, decline by reason to the lifted entry | `engine/src/sim_physics/parity.rs`, `sim-bridge/src/sim_physics.rs` |
| Structure polygon builder `0x1edd00` | one `replaces_guest` implement, its lifted body pruned: every call answered in Rust, the empty shape and a gap where retail has no defined answer ([havok-structure.md](sim-havok/havok-structure.md#the-builders-entry)) | `engine/src/sim_physics/structure_polygon.rs` |
| Contact commit | an answering arm that drives the `Commit` kernel step by step (`parity::commit_begin`, `commit_resume`): Halo's contact callback and the manager's removal in Rust, each other listener or removal a guest call at retail's esp that resumes the kernel; a decline before the first guest call runs the lifted entry; no hook names the tail `0x318d9b` | `sim_physics::contact_commit` |
| Motion pose, motion forces, MOPP box | compare-only arms | `parity::{MOTION_POSE, MOTION_FORCES, MOPP_BOX}` |
| Island solve, allocator (4 entries) | ports with no guest call inside; an uncovered island or route runs lifted | `sim_physics::{island_solve,alloc}` |
| Kernels | `Journal` over `Words`, 14.0k lines | `crates/engine/sim-havok/src` |
| Heap | `Heap` held by value in the `World`, refreshed from written guest pages after port rows that write physics | `sim_bridge::world::PhysicsStore::import` |

Still lifted with no port: pending operations, island merge,
split and deactivation, agent creation, the BV-tree, welding and type
`0x17` agents, the shapes' AABB virtuals, the broadphase outside its batch
update, the contact listeners and every glue function.

## Data ownership

The physics store is every byte the step reads or writes that is not an
object, a tag or the stack. **Design** unless labelled.

| State | Where retail keeps it | In `Space` as | Evidence |
|---|---|---|---|
| The heap: pools, world, islands, bodies, motions, agents, contacts | `[base - 8, base + 0x105470)`, base at `[0x479888]`, its own virtual allocation | region `heap`, the block `Heap` holds | **E** `0x146b30`; **Code** `sim_havok::heap` |
| Memory-system globals | `0x479888..0x4798a4`: base, mode, directory, class, borrowed and overflow pool pointers | region `globals`; `Heap::globals` holds all seven words | **E**: `0x147090` reads `[0x47989c]` and `[0x4798a0]` |
| The borrowed block | `0x452e8` bytes at `[0x510c44]`, lent flag `[0x510c48]`; its pool object sits in the heap at `base + 0x105410`, its directory at the block's end | region `borrowed`, present while lent | **E** `0x146b80` |
| The overflow block | `0x800000` bytes from the general allocator `0x12d2f0`, built on first use by `0x146e30` | region `overflow`, absent until used | **E** `0x146e30` |
| Havok statics | memory system `[0x480118]` and its dispatcher `0x4798b0`, solver buffer object `[0x484b38]` and its bytes, solver tables `0x480c60`, monitor head and end `0x480154`, `0x480158` | region `statics`, a typed record | **E** [havok-step.md](sim-havok/havok-step.md) |
| Halo's physics globals | world `[0x51e9a4]`, components `[0x51e9b8]`, activity pool `[0x51ebfc]`, the step record `[0x51eca8]`, the walk depth `[0x51ecb0]`, the overflow marks `0x55e4fc..0x55e510` | `statics` fields; components and activity are typed pools | **E** `0x1c3d30`, `0x278e60` |
| Class records, vtables, constants | image `.data` and `.rdata` | not stored: a vtable address is an enum tag (`sim_havok::layout`) | **E** |
| Shapes built from tags, MOPP code | tag data | read through the tag store; `StructureGeo` is the static decode | **S**: a write census of the step over tag addresses would show none |

`sim_havok::space::Space` is that table as code: an ordered list of
regions, each a guest address range over owned bytes. It implements
`sim_havok::mem::Words`, so every kernel's `Journal` runs over it unchanged,
and `Space::apply` stores a finished journal. An address outside every
region is `None` to a kernel and a named panic in the row
(`physics.space: 0x...`).

| Stage | Holder of the bytes | A kernel's `Words` | Copy per tick |
|---|---|---|---|
| HV1 to HV11 (guest-held) | guest memory; `Heap` is a copy for save and hash | the guest (`engine::sim_physics`' adapters) | one import at the tick's exit and before a save; a seam marks the store stale instead of importing |
| HV12 (World-held) | `Space` in the `World` | `Space` | none; a remaining lifted reader gets dirty pages scattered at its callout |

The heap is 1 MB, so it moves once. While any lifted function writes it, an
import after every row and callout costs a megabyte each, and row 11 alone
makes hundreds of calls. HV2 makes the import lazy; HV12 deletes it.

Save and hash follow the store. `World::save`'s physics section is
`regions | per region: base, len, bytes`, and `havok.digest`'s walk
([havok-step.md](sim-havok/havok-step.md), "The digest") reads `Space`. The solver
buffer and LIFO contents are saved, since the next island's fixed
accumulators read what the last solve left (sim-rewrite-havok.md §1).

## How it works

Row 11 is a `World` row. Its body drives one stage machine, and guest code
runs only as a counted callout ([sim-world.md](sim-world/sim-world.md), "World rows
and callouts").

```rust
// sim-havok/src/step.rs
pub enum Stage { Done, Call { callee: Callee, args: Args, then: Resume } }
pub fn advance(space: &mut impl Words, st: &mut StepState, back: Option<Regs>) -> Stage;
```

```mermaid
flowchart TD
  R[row 11 body] -->|advance| S[sim_havok::step]
  S --> C[collide: pending ops, islands forward]
  C --> B[island broadphase: AABBs, batch update, agents made and freed]
  C --> P[pair pass: agent per pair]
  P --> A[agents: convex, BV-tree, welding, type 0x17]
  A --> M[manifold, contact commit, Halo's contact callback]
  S --> I[integrate: islands in reverse]
  I --> D[deactivation test, deactivate, split]
  I --> V[island solve, motions]
  R --> G[glue: overflow marks, pressure check, bodies to objects]
  S -.->|Stage::Call, until its slice| L[(lifted callee)]
```

A Rust frame is not a guest frame, so a lifted callee returns to the
driver and no resume site exists. Each slice turns one level of
`Stage::Call` into a Rust call; the lifted callees one level down become
that slice's callouts. A hook stays installed at an entry only while
lifted code still calls it, and is deleted with its last lifted caller.

Kernels keep [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md) §1's rule:
compute on a `Journal`, commit at retail's position. A decline has no
lifted body to run after its slice, so it is a panic naming the entry and
the reason (`physics.agent.convex: shape 0x...`).

## Slices

"Ported" is kernel code in `sim-havok` that a differential test already
holds to the lifted body. Lanes follow the map's rule of 25 KB of guest
code per lane, less where ports exist (**S**).

| Slice | Scope (entries) | Guest code | Ported | Lanes |
|---|---|---:|---|---:|
| **HV1** space and overflow marks | `Space`; overflow use `0x147090`; the marks `0x278e60`, `0x278e80`, `0x278eb0`, `0x278ed0` | 0.25 KB, 5 fns | built | 0 |
| **HV2** row 11's shell | `0x1c3d30` as a `World` row: 20 call sites, 12 callees (one a virtual); the MXCSR edit on a call (`GuestCall::mxcsr`); the x87 control word set by the lifted `_controlfp` the shell calls; the heap imported once when the row leaves (`import_callout` skips `Physics`) | 0.5 KB, 1 fn | built | 0 |
| **HV3** step frames (built: `0x311100`, `0x30fcb0`, `0x317d30`, `0x3188c0` and `0x3187a0`, in `engine::havok_shell`, and `0x3175e0`, `0x3173f0`, `0x317950`, `0x317c00` in `engine::havok_passes`, with no hook, no frame replay and no lifted caller since the checkpoint bracket `0x1c2b10` is Rust, `engine::havok_bracket`; both leave the lift. Also built there: the pending pass `0x30f6b0` and the removal passes `0x30fc30` and `0x30cda0` are stages of the shell; their hooks and 9 resume sites stay installed, reachable from no Rust or lifted caller, until a later lane deletes them) | `0x311100`, `0x30fcb0`, `0x317d30`, `0x3175e0`, `0x317950`, `0x317c00`, `0x3173f0`, `0x30f6b0`, `0x30fc30`, `0x30cda0`, `0x3187a0`, `0x3188c0` as plain functions under `advance` | 3.7 KB, 12 fns | as register-level frame replays | 1 |
| **HV4** integrate and solve, direct (built: `0x30fef0` and the listener walks `0x318830`, `0x318700` as shell stages; the deactivation test `0x316b30` is `sim_havok::deactivation::test` and the island integrate `0x316a20` runs `island_solve::solve` or `motion_solve::forces` and `pose` by class, in the shell with no callout; an unported deactivator or motion class or a held action is a named gap, never the lifted code; the solver key `0x31c7d0` stays a callout; the phase's arm is deleted. The frame replays at `0x316a20`, `0x30f6b0`, `0x30fc30` and `0x30cda0`, with their hooks and the arms over the test and the integrate, stay installed and dead until a later lane deletes them; see [havok-integrate.md](sim-havok/havok-integrate.md)) | `0x316b30`, `0x316a20`; the solver `0x31c100..0x320560`; motions `0x319430..0x31b9e0`; the constraint base | 30 KB, 121 fns | yes, behind arms | 1 |
| **HV5** island bookkeeping (built: the islands to deactivate first `0x30ce20`, the deactivation `0x30cc60` with its listener walk `0x318620`, and the release `0x30d400` with `0x30d320` and `0x30d390` are shell stages, over the LIFO callouts and `Listener1`; the split `0x30e720` is a stage machine too, `engine::havok_split`, over nine callouts, and Halo's own `0x1c50c0` is Rust, `engine::havok_rebuild`) | pending operations, merge, split `0x30e720`, entity and constraint removal, agent creation and release, activation, in `0x30a000..0x30fcb0` and `0x316a20..0x319110` | 15 KB in the step (**S**) of 31 KB | no | 2 |
| **HV6** broadphase (built: the batch update `0x2e0350` is `sim_havok::broadphase::capture`, a kernel over the `Memory` trait that returns its decline reason; `engine::sim_physics::broadphase` is the adapter that folds the answer into the register file and spans and counts the declines, `parity::broadphase_fallbacks`) | `0x2e0000..0x2e6600`: add, remove, the batch update `0x2e0350`, pair lists, phantom overlaps | 25.5 KB, 61 fns | batch update (3.1 KB) | 1 |
| **HV7** shapes and the MOPP box | Havok shapes `0x2dc800..0x2e0000`; Halo's shapes and structure containers `0x1ea000..0x1f0400`; the integer MOPP box `0x2ff800..0x3009b0` | 40 KB, 186 fns | support virtuals, polygon builder (whole, no lifted body), MOPP box | 2 |
| **HV8a** convex agent, direct | `0x2eeb40`, the query `0x3048a0`, add-point `0x302c70`, its cut `0x302a10`, the refresh `0x302eb0`, GJK, penetration and manifold in `0x301a00..0x30a000` | 35.6 KB, 79 fns | yes, behind arms | 1 |
| **HV8b** level agents | BV-tree `0x2ea400..0x2ebc80`, welding `0x2f9000..0x2fc000`, type `0x17` `0x2d9a00..0x2dc800` | 29.4 KB, 183 fns | weld selection | 2 |
| **HV8c** remaining live agents | the classes `havok.agents` reports in a match and a co-op level, from `0x2e6600..0x2f9000` and `0x2fc000..0x2ff800` | up to 80 KB; live part **S** | no | 1 to 3 |
| **HV9** contacts and listeners | contact manager `0x319110..0x319430`, commit `0x318c10` and its tail, the listener walk `0x318320`, first point `0x30d2b0`, Halo's listeners and contact callback `0x277000..0x279800` | 11.6 KB, 62 fns | the whole commit as a kernel that stops at each guest call (`commit::Commit`: the first point of each constraint class with its activation and constraint listener walks, the contact walks, the removal, the growth through the overflow pool); Halo's callback but its seven effect calls and the two `pow` curve types | 1 |
| **HV10** glue in the tick | overflow handling `0x278f00`, bodies to objects `0x1c4260` and `0x1c4a20`, the pressure check `0x146bf0`, `0x146fd0`, the rebuild `0x1c27a0`, `0x1c2690`, the body iterator `0x2797a0` | 3.2 KB, 8 fns | no | 1 |
| **HV11** glue outside the tick row | world build and teardown `0x1c25a0..0x1c5c00`; body builders and components `0x1ce000..0x1d8000`; biped and character `0x1e5500..0x1ea000`; entity and world API `0x311940..0x316a20`; base library `0x2d7000..0x2d9a00`; phantoms; the save and revert bracket `0x1c2b10`; `Pool<Component>`; row 14 as a `World` row | 103 KB, 528 fns | activity pool, allocator | 4 |
| **HV12** the flip and the cut | `Space` is the truth; `PhysicsStore::import` and the adapters' guest `Words` go; the lifter's band cut | 0 | n/a | 1 |

```mermaid
flowchart LR
  HV1 --> HV2 --> HV3
  HV3 --> HV4 & HV5 & HV6 & HV7
  HV7 --> HV8a --> HV8b --> HV8c
  HV8a --> HV9
  HV4 & HV5 & HV6 & HV8c & HV9 --> HV10 --> HV11 --> HV12
```

HV4 to HV7 run as parallel lanes: each owns its own band and its own
`sim-havok` modules. HV11 waits on the object kinds
([sim-world-design.md](sim-world/sim-world-design.md), K): 93 glue entries are
called from object code, and each stays a hook until its caller is Rust.
HV11 is that page's H1 and the rest are its H2.

## Oracles

Every slice has two: a differential test against the lifted body on
`ir::interp`, and a run compared with the build before it. Both are exact;
no tolerance exists.

| Slice | Differential test (`engine/tests/sim_havok_differential.rs`, `differential` feature) | Compares |
|---|---|---|
| HV1 | `the_overflow_marks_match_the_lifted_hooks` | lifted `0x278e60` to `0x278ed0` stepping into `0x147090`, over seeded directories: all RAM, `eax` |
| HV11 bracket | `havok_bracket_matches_lifted` | lifted `0x1c2b10` with its six callees below the step stubbed and the lifted `0x311100`, `0x30fcb0` running: callee order, registers, operands, MXCSR at each call, RAM |
| HV2 | `havok_shell_matches_lifted` | lifted `0x1c3d30` with callees stubbed and logged: callee order, operands, x87 control word and MXCSR at each call, RAM |
| HV3 | `havok_shell_matches_lifted` (the wrapper, the collide phase, the island collide and both listener walks run lifted beside the model, their callees and the listener virtual stubbed); the pending and removal passes run lifted beside the model too, their callees stubbed; one per remaining frame, `step_frames_match_lifted` | lifted entry with the next level stubbed and logged; then the 12 frame replays as a second oracle before they are deleted |
| HV4 | the existing `integrate_phases_match_the_lifted_phase`, `contact_islands_match_the_lifted_integrate`, `joint_islands_match_the_lifted_entry`, `the_integrate_phase_corpus_holds_for_600_steps`, called through `advance`; `havok_shell_matches_lifted` with the lifted phase running the motions' and deactivators' real virtuals over seeded motions of every class (the shell's SSE sticky flags a subset of the lifted run's until `_clearfp`) | all RAM outside the dead stack, solver buffer included |
| HV5 | `havok_shell_matches_lifted` (the deactivation, its listener walk and the release run lifted beside the stages, their growth and listener calls stubbed); then `island_edits_match_lifted` | seeded worlds through merge, split, removal and deactivation with the lifted allocator live: all RAM, so heap addresses and free-list order; `havok_split_matches_lifted` (the lifted split with its union-find, collector and array constructors run lifted on both sides, the allocator and the virtuals answered by the harness); `havok_rebuild_matches_lifted` (the lifted `0x1c50c0` with the lifted `0x30cc60` and its listener walk) |
| HV6 | `broadphase_matches_lifted` | seeded add, move and remove sequences: new-pair and deleted-pair order, all RAM |
| HV7 | `shape_bounds_match_lifted`, the existing `every_disc_surface_polygon_matches_the_lifted_builder`, `mopp_box_matches_lifted` | each shape class's virtuals; every disc structure surface; the box query's emission order |
| HV8a to HV8c | the existing convex suites; `level_agents_match_lifted` on disc structures with seeded bodies | the agent's inline cache, the manifold, commit calls in order |
| HV9 | `contact_commits_match_lifted` with Halo's callback live | constraint arrays, id map, component contact lists |
| HV10, HV11 | `physics_glue_matches_lifted`, per entry | all RAM and the object stores |
| HV12 | `the_space_runs_a_recorded_step` | a recorded tick's guest-held bytes loaded into `Space`: the step over `Space` equals the same step over guest memory |

| Run check (every slice) | Bar |
|---|---|
| `havok.digest` and `state_hashes_v1` per tick, Lockout and Waterworks, seed 7, 1,800 ticks, against the previous build's trace (`h2 sim diff`) | no difference |
| The same on a co-op campaign level with vehicles and ragdolls | no difference |
| Superbounce regression ([high-framerate.md](../extensions/game/high-framerate.md) §4, [superbounce.md](../live/superbounce/superbounce.md)) | the recorded bounces land on the same tick with the same velocity bits |
| arm64 against x86-64 Linux host, same film | identical hash series |
| Golden films from before the phase | replay hash-clean |

The lifted bodies are the oracle until HV12 drops them from the game
image. The tests keep them: `lifted::Image` lifts from the owner's XBE on
demand and does not depend on the pruned image.

## Float rules

The kernels follow [sim-rewrite.md](sim-rewrite.md) §3 ("Float rules for
every Rust sim kernel") and [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md)
§6. What this phase adds or pins:

| Rule | Why | Enforced by |
|---|---|---|
| IEEE `f32` and `f64` add, sub, mul, div, sqrt only; no `mul_add` | correctly rounded and identical on NEON and SSE2 | `sim-havok/tests/no_mul_add.rs`, `clippy::disallowed_methods` |
| An x87 chain is `f64` operations in retail's order with an `f32` rounding at each store | the game pins PC=53, round to nearest (sim-rewrite-havok.md §3.4) | `sim_havok::fp` |
| `rsqrtss` (24 sites) is `simd::rsqrtss`, an integer table model; never a host estimate | host estimates differ by vendor | `sim_havok::fp`; [havok-step.md](sim-havok/havok-step.md), "Floats" |
| Float order F1 to F9 is retail's: within an expression, rows in a constraint, constraints in an island, pairs, islands, allocations | Gauss-Seidel and contact order feed every later bit | sim-rewrite-havok.md §6.1 |
| Row 11 owns the float environment: the MXCSR edits the shell makes (`divss` flags, `\|= 0x1f80`, `&= !0x3f`) ride the calls after them (`GuestCall::mxcsr`), and `_controlfp` is the lifted call the shell makes; it asserts round to nearest and no flush to zero on the host once | the shell masks every exception before the step and clears the sticky flags after it (`0x1c3dc6`, `0x1c3deb`) | `havok_shell_matches_lifted` |
| Sticky flags raised inside the step are not modelled once the step has no lifted callee | the shell clears MXCSR's flags and calls `0x3212c5` straight after the step (**S**: `0x3212c5` is `_clearfp`) | HV12 |
| `dt` is the tick's `1/30` s from `[0x510c54] + 4`; no slice reads the frame rate | superbounces depend on the step length (decision 8.6) | `Tick::dt` |
| No worker threads, no reordering across islands | the solver buffer carries bytes from one island to the next | this page |
| No `HashMap` iteration, no host pointer value and no host time reaches a result | determinism across runs and machines | review |

`Fast` and `Exact` (`sim_havok::fp`) stay: a kernel runs on host floats,
and a guard miss reruns that kernel call on the `x87` and `simd` models.
Both give the same bits on every host, so the choice is not state.

## What must go

The lifter keeps a function while a hook names a resume site in it, an arm
can decline to it, a Rust module declares a call to it, or a data word
points at it ([lift-pruning.md](../recompiler/emit/lift-pruning.md)). Each row
below is one of those holds.

| Hold | Count | Where | Goes in |
|---|---:|---|---|
| Frame-port resume sites (installed, no caller) | 9 | `MERGE_SITES` 3, the two release lists 3 each | a lane after HV4 |
| Island integrate's frame replay (installed, no caller) | 4 sites | `world::INTEGRATE_SITES`, `sim_physics::ISLAND_INTEGRATE` | a lane after HV4 |
| Answering arms that decline to the lifted entry | 7 | `parity::{BROADPHASE, ISLAND_INTEGRATE, DEACTIVATION, CONVEX_AGENT, CONVEX_QUERY, CONTACT_POINT, CONTACT_COMMIT}`; the shell reaches neither `ISLAND_INTEGRATE` nor `DEACTIVATION` | a lane after HV4, HV6, HV7, HV8a, HV9 |
| Compare-only arms | 3 | `parity::{MOTION_POSE, MOTION_FORCES, MOPP_BOX}` and their six observers; `MOTION_POSE` and `MOTION_FORCES` observe only the lifted island integrate, which the shell does not reach | a lane after HV4, HV7 |
| Ports that run lifted for an uncovered case | 5 | island solve (the shell's own solve stops by name on a decline, never running it), the four allocator entries (`Controls::{Island, Memory}`) | a lane after HV4, HV11 |
| Shadow registrations and the audit sample (one call in 64) | all | `shadow::register(.., SIM_PHYSICS, ..)`, `sim.arms`' physics rows | HV12 |
| Declared guest calls | 10 lists | `sim_physics::GUEST_CALL_LISTS` physics entries, `tick_phases::physics_activity::GUEST_CALLS`, `havok_shell::CALLEES` (25: the deactivators' and motions' virtuals and the actions' step are kernels or named gaps) | each slice trims its own |
| Oracle ports at register level | 2 | `sim_physics/{havok,support}.rs` with `SOLVER_SITES` 8, support 12 (tests only); the weld pass is a structural port (`sim_physics/weld.rs`, no resume sites) | HV4, HV8a, HV8b |
| Vtable words in `.rdata` | 1,079 indirect sites' targets | every Havok and Halo shape, agent, motion, constraint and listener vtable | HV12 |

The last row needs a lifter rule, since a data pointer is always a root. HV12
adds a band cut to `analyze::prune`, as `keep_libraries` does for a
library section: the bands `0x2d7000..0x320560` and the glue ranges are a
replaced owner once every entry called from kept code is answered by a
`replaces_guest()` hook or is gone, and words pointing into a cut band stop
being roots. `h2 analyze --prune-report` is the proof; boot's pruned table
stops by name on any transfer into the band.

Deleted with them: `engine/src/sim_physics/{world, world_passes, parity,
answer, alloc, island_solve, broadphase, motion, contact_commit,
contact_point, convex_agent, convex_query, deactivation, island_integrate,
structure_polygon}.rs`, `sim-bridge/src/sim_physics.rs`'s `install_physics`,
`PhysicsStore::import`, the `sim.native.physics` label and the physics
lines of `seam-ledger.toml`.

## Perf target

| Measure | Target | Source of the figure |
|---|---|---|
| Waterworks, four bots, ms per tick | at least 1.0 ms less than before the phase; 1.5 ms is the design aim | the roadmap's phase 5 exit; sim-rewrite-havok.md §4 puts the family at 2.0 ms of 14.12 ms |
| Row 11 in `sim.ledger` | under 0.6 ms median on Waterworks (**S**: derived from the 2.0 ms ceiling less the aim) | lab Mac, `h2 lab`, three unprofiled medians |
| Heap copies per tick | 0 after HV12; 1 from HV2 | `sim.ledger` callouts and the import counter |
| Callouts under row 11 | 0 after HV10 | `Ledger::callouts(11)` |
| Co-op campaign level, physics share | reported with the same method; no target until the census has a baseline | [sim-attribution.md](../live/sim-bench/sim-attribution.md) |

The time comes from four places: no guest dispatch at 1,079 indirect
sites, no prediction capture and span apply around a kernel, no megabyte
import, and the structure geometry decoded once per map. No float
operation is saved. A slice reports its own delta; HV2 and HV3 may cost
time (callouts replace in-guest calls) and are judged with HV4 to HV6.

## Rules and limits

- One writer. From HV12 only `sim-havok` writes `Space`; a glue function
  still lifted is a callout with dirty pages scattered before it and its
  writes imported after it.
- Allocation order and sizes are retail's, LIFO pushes included, because
  heap addresses are state and overflow use is behaviour (`0x278e80` flags
  an island when the use changes).
- The monitor stream may be open: the ports write retail's records
  ([havok-step.md](sim-havok/havok-step.md#timer-stream)). With the timer
  object `[0x47f044]` live the shell makes retail's three monitor calls as
  guest calls: `0x2d8910(0x1e8480)` (the buffer reserved) and `0x2d8890`
  (rewound) before the step, `0x2d8ab0` (the records read into the timer,
  `ecx` the timer) after it.
- A class with no port is a panic naming its vtable, never a guess. The
  HV8c census decides which classes get ports.
- The step runs outside the tick too: `0x1c2b10` steps once per save,
  revert and rebuild ([havok-step.md](sim-havok/havok-step.md), "Save, revert and
  rebuild"). HV11 calls `sim_havok::step` from the same Rust.
- The overflow block's builder `0x146e30` times its retries with `rdtsc`.
  The port takes the block from the host at once and keeps retail's
  bookkeeping writes (**S**: the retry count writes nothing that persists).

## Risks

| Risk | Effect | Guard |
|---|---|---|
| A rare agent or shape class appears only in campaign | a named panic mid-level | HV8c's census over every campaign level through `havok.agents`, headless |
| The solver buffer or LIFO bytes differ while the digest agrees | a later island's accumulator flag differs many ticks on | differential tests compare all RAM; `Space` saves scratch |
| Heap addresses drift after one mis-sized allocation | pointers in state change; the pressure rebuild moves | HV5's test runs the lifted allocator beside `sim_havok::mem`; `heap_used` is in the digest |
| The host float environment is not the pinned one on a new platform | bits differ across machines | the row's entry assert; the cross-architecture run |
| The borrowed block is lent and returned around rendering | physics state depends on a render call | `Space` holds the block; the lend and return become sim events in HV11 (**S**: the render split already orders them) |
| Glue callers in object code keep hooks alive | the cut waits on the object kinds | HV11 is ordered after K; the band cut reports each inbound entry |
| HV2 to HV3 add callouts and slow the tick for a while | a perf regression on master | lanes land HV3 to HV6 within one wave; the ledger shows callouts under row 11 |
| Superbounce path (type `0x17` agent, welding) is exact in tests and wrong in play | the game's signature physics changes | the superbounce regression is a gate for HV8b and HV12 |

## Evidence

| Fact | Label |
|---|---|
| `0x1c3d30`: 512 bytes; reads `dt` at `[0x510c54] + 4`; calls `0x146bf0`, `_controlfp(0x9001f, 0x8001f)`, sets MXCSR `\|= 0x1f80`, calls `0x311100`, clears MXCSR's low six bits, calls `0x3212c5`, `_controlfp(0x9001f, 0xfffff)`, `0x278f00`, `0x1c4260`, `0x146bf0`, then walks bodies through `0x2797a0` and `0x1c4a20` and the pending list at `[0x51eca8]` | **E** `h2 disasm 0x1c3d30 150` |
| `0x147090` sums the byte count of every directory entry of the pools at `[0x47989c]` and `[0x4798a0]`: `count` at `+0x20`, entries of 8 bytes down from `base + bytes - 4` | **E** `h2 disasm 0x147090 40` |
| `0x278e60` and `0x278eb0` store their argument and the use; `0x278e80` and `0x278ed0` clear the argument word and, when the use changed, set byte `+0xae` of their argument and `[0x55e4fc]` | **E** `h2 disasm 0x278e60 60` |
| `0x146b80` builds the borrowed pool object at `base + 0x105410` over the block at `[0x510c44]` | **E** |
| `0x146e30` requests `0x800000` bytes from `0x12d2f0` in a retry loop that reads `rdtsc` | **E** |
| Resume-site and arm counts | **Code**, the files named in "What must go" |
| Band sizes and function counts | **E** `h2 analyze --functions`, spans between starts |

## Not verified

- The step writes no tag address (the shapes a tag holds are read-only in
  the step).
- `0x3212c5` is `_clearfp`, and no reader between the step and it sees the
  sticky flags.
- Which agent, shape and motion classes a campaign level builds (HV8c).
- The in-step share of HV5's bands (15 KB of 31 KB).
- The perf targets: no slice past HV1 has run.
- That HV1 and HV2 compile and their tests pass: the lanes that wrote
  them did not build; the coordinator's next build is the check.
- That the pending and removal stages (`Stage::Pending`, `Stage::Release`) compile
  and the extended `havok_shell_matches_lifted` passes: the lane that wrote
  them did not build.
- That the bracket entry, the island collide stages and the listener walks
  compile and `havok_bracket_matches_lifted` and `havok_shell_matches_lifted`
  pass: the lane that wrote them did not build.
- That nothing needs the `Physics` store imported after the bracket: it has
  no seam, as the lifted bracket had none, and the heap is imported before a
  save.
- That a `GuestCall::mxcsr` edit (`hooks::entry::transfer` writes
  `CpuAbi::mxcsr`) is the MXCSR the next guest call runs under on every tier.
- That no lifted function other than the tick's table calls `0x1c3d30`: it is
  pruned with the row (`declare_guest`).
- The callouts' cost: the entity sync `0x1c4a20` is a callout per body and
  declares `Objects`, so each imports the object table.

## Related

- [sim-rewrite-havok.md](sim-havok/sim-rewrite-havok.md): the kernels, float trait,
  fixed orders and fallbacks this page ends.
- [havok-step.md](sim-havok/havok-step.md), [havok-collide.md](sim-havok/havok-collide.md),
  [havok-integrate.md](sim-havok/havok-integrate.md),
  [havok-convex.md](sim-havok/havok-convex.md),
  [havok-structure.md](sim-havok/havok-structure.md),
  [havok-runtime.md](sim-havok/havok-runtime.md): the entry contracts and layouts.
- [sim-world-design.md](sim-world/sim-world-design.md), [sim-world.md](sim-world/sim-world.md):
  the `World`, its rows, callouts and stores.
- [lift-pruning.md](../recompiler/emit/lift-pruning.md): what keeps a function
  lifted.
- [superbounce.md](../live/superbounce/superbounce.md): the behaviour the phase must
  keep.
