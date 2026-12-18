# The Havok integrate phase: deactivation and the island integrate

Status: Partly built. The integrate phase `0x0030fef0` and its two listener walks are Rust stages in the Havok shell (`engine::havok_shell`, `Stage::Int*`), with the island bookkeeping below and the split pass `0x0030e720` (`engine::havok_split`) inline. The deactivation test `0x00316b30` is `sim_havok::deactivation::test` run in the shell (`deactivation_test`), and the island integrate `0x00316a20` is a shell stage running the solver `0x0031c100` (`island_solve`) or `motion_solve`'s `forces` and `pose` by motion class (`integrate_motion`), with no callout for either. A deactivator, motion class or float state the kernels do not cover is a named gap that leaves that island awake or that body unstepped, and an island's actions are a named gap; none falls back to the lifted code. The runs and lanes across islands and the worker solves are not built. The phase has no arm and no hook: `sim_havok::integrate_phase` is the model the shell's stages are checked against. The shell does not reach the arms `physics.island.deactivation` and `physics.island.integrate`; they stay installed over the lifted entries until those go.
Code: `crates/engine/sim-havok/src/{integrate_phase,deactivation,island_integrate,motion_solve}.rs` (the models), `crates/engine/engine/src/havok_shell.rs` (the shell's stages), `crates/engine/engine/src/sim_physics/{deactivation,island_integrate,answer}.rs` (the arms' captures), `crates/engine/engine/src/sim_physics/parity.rs` (the arms). Tests: `crates/engine/engine/tests/sim_havok_differential.rs` and the models' unit tests. The bookkeeping is `crates/engine/sim-havok/src/island_ops.rs`.
Always installed: the physics entries have no switch.

Phase 5's integrate phase, entry by entry: what each reads and writes,
the path its Rust model covers and what it declines. The models are
bit-exact with retail on the paths they cover; everything else goes to
the guest, counted by reason. The step tree and the censuses are
[havok-step.md](havok-step.md)'s; the arms are
[sim-rewrite-havok.md](sim-rewrite-havok.md) §9.5.

Evidence: as havok-step.md (**E** read with `h2 disasm`, **Code**, **S**
supposed).

## The integrate phase

```mermaid
flowchart TD
    E[0x0030fef0 world; step] --> T[step copy and terms W+0x150..+0x1a4]
    T --> P{W+0x24 > 0?}
    P -- yes --> G[merges 0x0030f030: guest]
    P -- no --> DF[W+0x10c: deactivate first, 0x0030ce20]
    DF --> L[islands last to first]
    L --> D{W+0x23d?}
    D -- yes --> X[0x00316b30 test]
    X -- out 1 --> C[0x0030cc60 deactivate]
    C --> A
    X -- out 0 --> I
    D -- no --> I[0x00316a20 integrate, I+0x30 = 0]
    I --> A{W+0xa0?}
    A -- yes --> G2[0x00318830: null slots dropped]
    A -- no --> L
    G2 --> L
    L -- done --> S{W+0x23c?}
    S -- yes --> SP[0x0030e720 split pass]
    S -- no --> Q
    SP --> Q[W+0x12c = 0; removals: guest; releases; 0x00318700 listeners]
```

`0x0030fef0`, thiscall on the world, one stack argument (the step
`{dt, 1/dt}`), `ret 4`, in order (**E**):

1. `W+0x150`/`+0x154` = the step. `W+0x170` = `W+0x180` dt and `W+0x174`
   = `W+0x17c` (an integer) 1/dt, each x87 then stored as binary32;
   `W+0x198`/`+0x19c` copy them; `W+0x1a0` = `W+0x17c` `W+0x170`,
   `W+0x1a4` = `W+0x180` `W+0x174`.
2. `0x00175f40` (a bare `ret`); `0x0030f6b0` while `W+0x24 > 0`;
   `0x0030ce20` when `W+0x10c != 0`. Then `W+0x10c = 0` and the lock
   byte `W+0x12c = 1`.
3. The count `W+0xc` once, then each island `[W+8][i]` from the last: the
   deactivation test when `W+0x23d` is set (out 1 calls `0x0030cc60`
   instead of the integrate), else the island integrate and
   `I+0x30 = 0`; `0x00318830` per island while `W+0xa0 != 0`.
4. `0x0030e720` when `W+0x23c` is set. It leaves an island alone when
   `I+0x40 != 0` and the byte `I+0x28` is clear; otherwise it removes
   the island or splits it. Its frame links `fs:[0]` and restores it.
5. `W+0x12c = 0`; `0x0030fc30` when `W+0xf4 != 0`; `0x0030cda0` when
   `W+0x100 != 0`; `0x0030d400` and a release over `W+0x114` while
   `W+0x118 > 0`, then `W+0x118 = 0`.
6. `0x00318700`: the step listeners `W+0x84` (count `W+0x88`), each
   `vt[+0x04]`, from the last, then the array compacted; then
   `0x0030c180` returns `W+0xc0`, and a non-zero one is called through
   `vt[+0x04]`.

On return eax and ecx are the monitor words `[0x00480158]` and
`[0x00480154]`, edx is `[W+0x88] - 1`, ebx, ebp, esi and edi are as on
entry, and the flags are those of `cmp ecx, eax`. Its one caller, the
world step's resume `0x00311116`, pops and returns. **E**

**The port.** `sim_havok::integrate_phase::phase` runs the entry on one
journal, the deactivation test and the island integrate of every island
in the phase's order, so each island reads what the one before it left,
the solver buffer included. No arm answers the entry: the shell runs the
phase as stages (`havok_shell`), and the model is their oracle
(`integrate_phases_match_the_lifted_phase`,
`the_integrate_phase_corpus_holds_for_600_steps`, `sim_havok_differential.rs`).
The out byte of each test lands in the phase's own argument slot, dead at
the return, and is not stored. A call the model does not cover is refused,
counted by reason (`integrate_phase::fallbacks`):

| Reason | When |
|---|---|
| `memory` | a word is unreadable or unaligned, more than 65,536 islands, a store unwritable, or two stores share physical bytes |
| `pending` | `W+0x24 > 0` (merges, `0x0030f030`), `W+0xf4` or `W+0x100` non-zero (removals, `0x0030f800`, `0x0030ca30`), or a released object whose reference count reaches zero (`0x00279740`, its virtual destructor) |
| `deactivate` | a deactivating island's listeners hold a listener to call (`0x00318620`) |
| `listener` | `W+0x9c`, `W+0x84` or the entities' arrays hold a listener, or `W+0xc0` is set |
| `split` | the split pass would split an island with entities |
| `island` | the test or the integrate declines an island; the guest's own call to it counts the reason in that arm |
| `float` | an unmasked exception, a non-empty x87 stack, or a non-finite float the x87 code loads |
| `monitor` | the monitor stream is on |
| `unobserved` | kept on the wire; no call is audited, so it reads 0 |

The shell's stages run the test and the integrate's kernels themselves,
with no callout; an island the test or a motion the kernels decline is a
named gap, not a decline to the guest.

## Island bookkeeping

`sim_havok::island_ops` models the calls the phase makes around its island
loop, on the phase's journal. The shell runs the islands to deactivate first
`0x0030ce20`, the deactivation `0x0030cc60` with its listener walk
`0x00318620`, and the release `0x0030d400` with `0x0030d320` and
`0x0030d390` as stages (`Stage::Deact*`, `Stage::PackArray`), over the
LIFO's virtuals (the array growth `0x002d91d0` of a full array and the regrowth
`0x002d9160` of a packed array whose kept count passes its capacity are
`ArrayOp`s, see "The split pass"), `Listener1` (a deactivation listener's
virtual), `Special` and `Destroy`;
nothing is declined to the lifted entries. Halo's own call of `0x0030cc60`
(`0x001c50c0`) is Rust too (`engine::havok_rebuild`, which runs the same
stage through `Shell::deactivation`), so the lifted function is pruned.
Arrays are Havok's (data,
count, capacity). `havok_shell_matches_lifted` runs the lifted entries beside
the stages with those callouts stubbed; the motions' and deactivators'
virtuals run lifted on the lifted side. **E**

| Call | Does |
|---|---|
| `0x0030ce20` (`W+0x10c`) | per pending object `o`: when `[o+0x44]` is an island with `+0x29` set, `0x0030cc60`; then `o`'s reference count (word `+6`) down |
| `0x0030cc60(W, I)` | `I` appended to the inactive array `W+0x14`; the last active island (`W+8`, count `W+0xc`) takes `I`'s slot and its `+0x24` index; the count down; `I+0x24` the inactive count less one, `I+0x29` = 0; `0x00318620` |
| `0x00318620(W, I)` | the listeners `W+0x78` (count `W+0x7c`), last first, `vt[+8](../I)`, null slots dropped; then each of `I`'s entities (`I+0x3c`, count `I+0x40`): its `+0x70` listeners (count `+0x74`), last first, `vt[+4](../entity)`, null slots dropped |
| `0x00318830`, `0x00318700` | the same walk over `W+0x9c` (count `W+0xa0`) and `W+0x84` (count `W+0x88`), `vt[+4]`; `0x00318700` then calls `W+0xc0` when set |
| `0x0030e720`, no entity | `[W+8][i]` takes the last island, whose `+0x24` becomes `i`; `W+0xc` down; `vt[0](../1)` (`0x00317fe0`): `0x00317280` frees the owned arrays of `I` (`+0x94`, `+0x88`, `+0x7c`, `+0x70`, `+0x60`, `+0x54`, `+0x44`, class `0x12`), then `I` itself (size word `+4`, class `0x2d`) |
| `0x0030d400(e)`, `W+0x114` | `e`'s arrays at `+0x7c`, `+0x88` and `+0x94` packed to the front, nulls dropped, counts down (an array whose kept count passes its capacity first calls `0x002d9160(array, max(2 * capacity, kept), 4)`); then the phase lowers `e`'s reference count |

The walks drop null slots from the last (a null entry shifts those above it
down and lowers the count). In the model a walk that finds a listener
declines the phase (`listener`, or `deactivate` inside `0x0030cc60`), and a
reference count that reaches zero declines it (`pending`); the stages call
the listener and the destructor instead.

The pending merges are a stage (`Stage::Merge`, `0x0030f030(world; a, b)`). With `a == b` it does nothing. Each asleep island (byte `+0x29` clear) is woken first (`0x0030ccd0`: it joins the active array, grown by 4 when full, and the last inactive island takes its slot; the world's listeners (`W+0x78`, slot 1) and then each entity's own (`+0x70`, slot 2) hear of it, the walks of `0x00318540`), then the pair records merge (`0x0030ed40`, inline: `a`'s sixteen-byte records `{first, second, agent, word}` at `+0x68` (count `+0x6c`, capacity `+0x70`) are copied into a stack array made for its count (`0x30d9a0`), `a` is reserved for both counts, and the two sorted lists merge into `a` by the keys (the word at `+4`, unsigned) of the two objects of each record, `first` then `second`; what is left of either follows, and the stack array is freed (`0x30da30`); `engine::havok_array::merge_records`; a `b` record equal to one of `a`'s (the same two keys) is dropped: its agent's `vt[+0x14]` then its manager's `vt[+0x10]` run inline (`engine::havok_agent`), and the record is not copied, so `a`'s count is `a`'s plus `b`'s less the dropped records. The agent's destroy is one of fourteen functions across the thirty-nine agent tables (`havok_agent`'s table lists them): child agents, arrays of children, or contact halves leaving the manager through its `vt[+8]` `0x318e60` (`sim_havok::halo::removal::remove`, a journal over the guest's words with Halo's removal listener inline), each ending in the agent's deleting destructor (the array and the block go back to the heap). The manager's `vt[+0x10]` `0x318a80` is its deleting destructor `0x319190`: `0x30ca30` when it holds contacts, the three arrays of `0x315510`, the two bodies' lists and counts of `0x31b9e0` (`0x30bcc0` queues a body on the world's deferred array `+0x114`, `0x30cd50`), then the manager's block. The guest calls these make are the heap's `vt[+0x14]` (`Callee::LifoGrow`, one per block, in retail's order) and the deferred array's regrowth (`ArrayOp::grow`); both run after the merge loop (`Shell::chain`), before the stack array goes back. Another destroy function or table, a body whose count reaches 0 (its destructor runs Halo callbacks) and a removal listener other than `0x278030` are named stops). Then `b`'s entities, constraints, pairs and eight-byte records are appended to `a`'s arrays (`+0x3c`, `+0x4c`, `+0x58`, `+0x74`, each reserved through `0x002d9160` to the larger of twice its capacity and the total): the entities and constraints and pairs point at `a` (`+0x44` and `+0x58`, `+0x10`, `+0x14`), `a+8` takes the larger, `+0x0c`, `+0x10`, `+0x14` and `+0x18` the sums. `b` leaves the world's array (`W+8`, count `W+0x0c`, the last takes its slot), `a+0x28` is the or of the two bytes, `+0xae` carries over, and `b` is destroyed through its table. The entity and constraint removals
`0x0030f800` and `0x0030ca30` are stages (`Stage::Remove`): locked
(`W+0x12c` is 1) the object joins the deferred list (`+0xf0` or `+0xfc`, grown
by 4 when full), its reference count rises and the byte is 0.

With the lock clear, an
entity runs the pending merges when `W+0x24 > 0`, then `0x0030e140` (an array made, the broadphase's `vt[+0x0c]` fills it with the proxies of the entity's key `+0x1c` when its `+0xc` is set, then the agent pass `0x003173f0` of the entity's island hears them as removed, or, with the byte `+0x40` set, the pair manager's update collects islands into a collector on the stack and the pass runs for each, clearing its `+0x90`; the array is freed),
the world's walk `0x003180f0` (`W+0x48`, slot 2, `(entity)`), the entity's own
`0x00315c90` (lists `+0x7c`, `+0x88`, `+0x94`, the last two through the
subobject at `+8`), `0x0030e2c0` (the entity leaves its island's array through `0x00316000`, the island's amount falls by the body's bytes (the body's `vt[+0x14]`, then the island's `vt[+0x10]`, `0x00315fe0`, which is inline and stops the row by name when the island's table names another function), an island left with no entity and a slot is closed over and destroyed, then the world's releases run) and a count fall that keeps the
entity at 1 or runs its destructor. A constraint takes the island of its
first entity (the second's when the first's `+0x24` is -1), runs the world's
walk `0x003182b0` (`W+0x60`, slot 3) and the island's virtual `[+4]` (`0x00316060`, inline: the pair leaves the island's array `+0x58` and the later ones slide down, its scratch words come off the island by `vt[+0x0c]` (`0x00315fb0`), the island's byte `+0x28` is set, the pair's count `+6` falls and its island `+0x14` is cleared, then the kept test and the destructor as for a released object; `engine::havok_array::island_constraint_leave`; the one island class's table `0x00414fd0` is the only table, and another function in the slot is a named gap: it logs and the amounts are left). Both
end with the byte 1.

## The split pass

`0x0030e720(W)` runs when `W+0x23c` is set, after the island loop, with the
lock byte still held. `engine::havok_split::Split` is its stage machine
(`Stage::IntSplitting`): per island from the last, an island with no entity is
removed (the last takes its slot and index, `vt[0](../1)` destroys it); an island
with the split byte `+0x28` set gets its pairs collected (`0x00317d90`, inline: a ten-slot stack array `T`, each action's entities by `vt[+0x18]` (an island's `+0x4c` array holds actions, of which no class exists, [havok-step.md](havok-step.md) "Actions": a held action is a named stop, `engine::havok_array::action_entities`), the first entity with `+0x40` clear paired by its `+0x58` with each later one, then the pairs and the records whose two entities have `+0x40` clear, `A` reserved through `0x002d9160` to `max(2 * capacity, size)` when full), a
union-find over them (`0x00372200`, `0x00372390`, `0x00372300`, inline: `B` entries are -size at a root and a parent index elsewhere, a pair (low, high) is united by `0x003720c0` with the path compressed and the lower index the root, `0x00372180` points every entry of `B` and `C` at its root, a root of `B` opens a twelve-byte group record whose members are taken from the LIFO and filled in index order) and, when there is more than
one component, a new island per extra component (the constructor `0x003171a0`
is inline), the entities, constraints, pairs and records that belong to another
component moved, and the byte cleared. The stack arrays `0x002e1ab0` and
`0x002e1b40` and the pair store `0x003720a0` are inline; `0x00175f40` is a bare
`ret` and is not called. The body's `vt[+0x14]` is inline (`havok_array::entity_bytes`: the six body tables
`0x4143bc`, `0x41443c`, `0x415144`, `0x4151c4`, `0x415244` and `0x4152c4` all name `0x0031aac0`,
`mov eax, 0x80`, and a body whose slot names another function is a named gap: it logs and counts as `0x80`). The pair's `vt[+0x28]` is inline (`engine::havok_array::pair_scratch`: the constraint classes `0x4153c8`, `0x41498c`, `0x41490c`, `0x414b4c`, `0x414860`, `0x414ca4`, `0x4146fc`, `0x414d0c` and `0x414ce0` name `0x0031bd90` (the contact's `{48n + 0x80, 48(n + 2), 4n + 0x2c, n + 2}` from its count `+0x94`, the last three grown by `0x20`, 4 and 1 from `n >= 2`), `0x003141f0`, `0x00313c90`, `0x003149b0`, `0x00313520`, `0x00314dd0` (constant words) `0x00312b30` (the ragdoll's words by an equal compare of `+0x94` with the float at `0x45dbd8`), `0x00315720` and `0x003155f0` (the contact's words, its `+8` grown by `0x88` and `0x28`); another function is a named gap: the constraint adds nothing). The callouts are the LIFO's virtuals (`vt[0]`, `+4`, `+0x10`, `+0x14`, `+0x24`,
`+0x28`). The islands' join `0x00315f60` (`vt[+8]`: `+8` the signed maximum with the scratch's first two words, `+0x0c`, `+0x10`, `+0x18` the scratch's `+4`, `+8`, `+0x0c` added) and leave `0x00315fb0` (`vt[+0x0c]`: the same three subtracted) are inline, and an island whose table names other functions is a named gap: it logs and its amounts are left. The pair array `A` is a stack array of eight-byte elements
(`0x0030d870`, `0x0030d900`: the same block, cursor and return as `0x002e1ab0` and
`0x002e1b40`), and the regrowths `0x002d9160` and `0x002d91d0`
(`engine::havok_array::ArrayOp`) are inline: the LIFO's take (`vt[+0x10](capacity *
element, 0x12)`), the elements copied front to back (`0x002d8db0`), the old storage
returned (`vt[+0x14]`) unless it was borrowed, the words stored. The shell, the
broadphase pass and the split run the same `ArrayOp`s (`ArrayOp::init`, `free`,
`reserve`, `grow`): none of the four array functions is a callout.
`havok_split_matches_lifted` runs the lifted function beside the machine (the
collector, the union-find, the array constructors, destructors and regrowths are the
machine's own: their LIFO calls are compared, and the RAM they leave); the LIFO's and
the classes' virtuals are answered by the harness; `havok_shell_matches_lifted` runs
it with islands that have no entity. **E**

## The deactivation test

`0x00316b30`, thiscall on the island, two stack arguments (the out byte's
address, the step), `ret 8`; eax is the out pointer, which the caller
reads (`0x0030ffee`). ecx and edx are scratch: the caller writes both
before reading them. **E**

| Step | Reads | Writes |
|---|---|---|
| Timers | dt, `I+0x34`, `I+0x38` | `I+0x34 += dt`, `I+0x38 += dt` (x87, stored binary32) |
| First period fires: `I+0x34 > W+0x30` (ordered) | | `I+0x34 -= W+0x30`; every entity's deactivator slot `+0x14`; all at rest: the signed byte `I+0x2c` below 5 counts up and out is 0, else `I+0x2c = 0` and out is 1 |
| Else second period: `I+0x38 > W+0x34` | | `I+0x38 -= W+0x34`; slot `+0x18`; out is 1 when all are at rest |
| Neither | | out 0 |

Every entity runs, none skipped; a null deactivator `entity+0x54` counts
as awake. The count `I+0x40` is read again after each call. The step's
argument slot holds the second timer and the deactivators' out bytes, and
is dead at the return. **E**

**The shell's stage.** `Stage::IntTest` in `engine::havok_shell` runs `deactivation_test`: `sim_havok::deactivation::test` on a journal over the guest's words, under the step's float state (`STEP_FPU`: every exception masked, `X87_CONTROL`), the journal stored and its result choosing `Stage::Deactivate` or `Stage::IntIntegrate`. The out byte is not stored (the slot is dead). The deactivators run inside the kernel by class (the table below), so the test makes no callout. Infinities and NaNs are not declines: under the masked state they load, compute and compare as on the machine. A decline is a named gap (`physics.deactivation`, logged once per reason and counted in `deactivation::fallbacks`): the journal is dropped, the island stays awake and integrates this step, and no lifted deactivator runs in its place. The kernel raises its SSE flags in its own MXCSR copy, so the guest's sticky flags hold fewer bits than the lifted test's until the step's `_clearfp` `0x003212c5`; `havok_shell_matches_lifted` checks the shell's flags are a subset of the lifted run's up to that call.

**The port.** `sim_havok::deactivation::test` on a journal; the engine's
`sim_physics/deactivation.rs` captures it with eax, ebx, ebp, esi, edi
and esp, and `physics.island.deactivation` answers with it from the first call.
Declines (`deactivation::fallbacks`, `havok.islands`'s `deactivation`):
`memory`, `deactivator` (a slot target the table below does not list; the
image installs none), `object` (always zero: `0x000e4050` is ported),
`float` (an unmasked exception or, at the arm, a non-empty x87 stack;
a non-finite operand computes as on the machine), `monitor`, `unobserved`.

## Deactivators

| Slot target | Vtable | Test |
|---|---|---|
| `0x003192a0` (both slots) | `0x00415100`, always active | out 0 |
| `0x003144b0` / `0x00314580` | `0x00414abc` | Havok's: the centre and orientation against reference A (`+0x10`, `+0x20`, radius `+0x50`, angle `+0x54`) or B (`+0x30`, `+0x40`, `+0x58`, `+0x5c`) |
| `0x001d1870` / `0x001d18c0` | `0x00455950`, Halo's | Halo's object check `0x001d1910`; awake gives out 0, else Havok's test |

Havok's test, for motion `m = entity+0x3c` (**E**):

1. `d²` = the SSE horizontal sum `z + (y + x)` of (reference centre
   - `m+0xb0`)², stored binary32; `r²` the x87 square of the radius.
2. When `d² < r²` (strict, ordered): `q` = the four-lane sum of
   (reference orientation - `m+0x30`)² in the `0x4e`, `0xb1` shuffle
   order; at rest when the x87 `angle²` is above `q` times the scale
   `+0x08` (ordered).
3. Otherwise the reference orientation becomes `m+0x30` and the centre
   `m+0xb0`, read again after that store, and out is 0.

The constructor `0x00314710` sets both reference centres to `FLT_MAX`
(`0x7f7fffff`) in every lane, both orientations to `(0, 0, 0, 1)`, the
radii and angles `+0x50..+0x5c` to 0.01, 0.005, 0.1 and 0.2. A
deactivator's first check of a period therefore squares to an infinite
`d²` (the overflow masked), which is not below `r²`: the entity is awake
and step 3 moves that reference to the motion. A NaN on either side of a
compare is unordered: no period fires and no entity rests. **E**

Halo's check `0x001d1910` reads the object of the deactivator's handle
`+0x60` through `[[0x004e0300]+0x44]` (12-byte entries) and a pinned byte
through the object's definition (`[[0x0051e9b8]+0x44]`, `+0xa0` each,
`+0x70`) at node `+0x64` (`0x60` each, `+0x44`). By the entry's type byte
`+3`: type 0 is not awake when the object's byte `+0x34b` is 1, awake when
pinned, else `0x000e5240` (awake never, unless the byte `+0x3dc` is 1,
which tail-calls `0x000e4050`, `deactivation::object_check`: awake when
the object's byte `+0xc1` bit 0 is clear, byte `+0x348` bit 0 set, the
signed byte `+0x399` not below the game-time half-word (`[[0x00510c54]+2]`)
times `[0x0045df20]` (`mulss`, then `fistp` under the control word), the
byte `+0x3dc` is 1 or 3, and the word `+0x14` is `-1`); type 1 is awake when pinned or when
`0x000efb60` finds a tag-flagged speed not zero (`ucomiss`, unordered
counting as not zero; DAZ ignored, as on the Pentium III); any other type
is awake when pinned. **E**

## The island integrate

`0x00316a20`, thiscall on the island, one stack argument (the step input
`W+0x140`), `ret 4`; ecx is pushed and popped, so ebx, ebp, esi, edi and
ecx are as on entry. Its one caller `0x0030fef0` stores `I+0x30 = 0` and
loads eax from `W+0xa0` right after (`0x0031000b..0x0031000f`), and ecx
and edx are written before any read on every path out of it, so eax, edx
and the flags it leaves are dead. **E**

In order (**E**):

1. The actions `I+0x4c` (count `I+0x50`), each `vt[+0x14]` with
   `W+0x150`. None exist ([havok-step.md](havok-step.md), "Actions").
2. With constraints (`I+0x5c != 0`): `0x0031c100` with step `input+0x10`,
   parameters `input+0x20`, pair words `input+0x50`, gravity
   `[I+0x20]+0xe0`, the island, `I+0x3c`, `I+0x40`, `I+0x58`, `I+0x5c`.
3. Without: a timer record (monitor on only), then for each entity from
   `I+0x40 - 1` down to 0, the array, the motion and the world read again,
   `vt[+0x08]` (step, gravity) then `vt[+0x04]` (step), then a timer
   record.

The two unconstrained virtuals of each type, instruction for instruction
(**E**):

| Types | Forces `vt[+0x08]` | Pose `vt[+0x04]` |
|---|---|---|
| 2, 3 | `0x00319cd0`: the first half of `0x00319df0` (force `+0xc0`, torque `+0xd0`, both zeroed) | `0x00319f70`: velocities saved to `+0xe0`, `+0xf0`, then the pose step, the local centre taken off through the new basis |
| 4, 5 | `0x0031b1c0`: the first half of `0x0031b300` (force `+0xf0`, torque `+0x100` while its `w` is nonzero) | `0x0031b060`: velocities saved to `+0xc0`, `+0xd0`, then the same pose step |
| 6 | none | `0x003195d0`: the pose step, the local centre taken off through the quaternion (`0x002db7a0`) |
| 7 | none | none |

The pose step is the exports' ([havok-step.md](havok-step.md), "Solve and export"): the previous
centre with the swept radius, the centre, the orientation by its rate and
one Newton step, the basis, the translation, and `w` of the centre set
to 1. So types 2 and 3 take the translation through the basis here, where
type 3's export takes it through the quaternion.

**The shell's stage.** `Stage::Integrate*` in `engine::havok_shell` is the entry itself. The actions at `I+0x4c` come first: the image builds no action class, so an island holding any is a named gap (`physics.integrate`, counted as `action`) and integrates without them. Then `0x0031c100` when `I+0x5c` is nonzero (`solve_island`: `sim_havok::island_solve::solve` over a journal on the guest's words, the journal stored; no callout, and an island the model declines is a named stop with its reason, never the lifted entry), else the entities from the last, each motion `entity+0x3c` stepped by `integrate_motion`: its `vt[+0x08]` and `vt[+0x04]` name a `motion_solve::FreeClass`, and `motion_solve::forces` then `pose` run on one journal, stored when both finish. A pair of slots no class has, or a motion the kernels decline, is a named gap (`physics.integrate`, counted as `motion`, `float` or `memory`): that body's step is left out and no lifted virtual runs. With the timer stream open the sites write retail's records, the solve's included ([havok-step.md](havok-step.md#timer-stream)). The caller's `I+0x30 = 0` follows in `Stage::IntListeners`. In `havok_shell_matches_lifted` the lifted `0x0030fef0` runs the motions' and deactivators' real virtuals over seeded motions of every class and the Havok and Halo deactivators; its islands hold no actions and no pairs (random words would stop the solve); the solve has its own differential over islands the model reads (`island_solve`, below).

**The port.** `sim_havok::island_integrate::integrate` runs the entry on
a write journal: the solve stage of `island_solve`, or `motion_solve`'s
`forces` and `pose` per entity, which share their float code with
`accumulate` and `export`. The engine's
`sim_physics/island_integrate.rs` captures the journal, the callee-saved
registers, ecx and esp, and `parity`'s `physics.island.integrate` arm
answers with it from the first call (sim-rewrite-havok.md §9.5). A call declines
to the guest, counted by reason (`island_integrate::fallbacks`, read with
`havok.islands`), when the island holds actions (`action`), a motion's
unconstrained slots are not one of the four pairs above (`motion`), the
x87 stack is not empty, rounding is not nearest or a float would trap
or load non-finite (`float`), the solve declines (`solve`, its own
reason counted by the solve when the guest calls it), the monitor stream
is on (`monitor`), a word is unreadable or a store unwritable or two
stores share physical bytes (`memory`), or (`unobserved`, kept on the wire and 0).

## Not verified

- That the guest's MXCSR never holds flush-to-zero or denormals-are-zero
  during the step: the shell runs the deactivation and motion kernels at
  `STEP_FPU` (`0x1f80`), so a denormal result would differ from the lifted
  virtuals' under those bits.
- How often a match takes each phase decline: `havok.islands`'s `phase`
  in a run. The step listeners `W+0x84` have no census row
  ([havok-step.md](havok-step.md), "Listeners").
- That Halo's check never reaches `0x000e4050` in a match (`object`).
- Worker solves and lanes across islands: each island's solve reads the
  buffer bytes the island before it left (the fixed accumulators' flags),
  so islands of a run are not independent without a read check.

## Related

- [havok-step.md](havok-step.md): the step tree, the censuses, the island solve.
- [sim-rewrite-havok.md](sim-rewrite-havok.md): §7.5, §9.5 and slice 3.
- [agent-api.md](../../extensions/agent/agent-api-world.md#havok-the-physics-world): `havok.islands`.
