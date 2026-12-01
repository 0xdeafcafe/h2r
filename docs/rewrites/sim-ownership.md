# Sim state ownership: designated blocks

Status: Design. Nothing here is built; the first slice is the map, not the fence.
Code: none yet. It would extend `crates/apps/cli/src/graph/` and `crates/recompiler/lowering/src/fastmem.rs`'s helper path. Tests: per slice, below.
Switch: one per block once built, proposed `impl.sim.own.<block>` (default off), to join [switches.md](../runtime/switches.md) with its slice.

A designated block is a range of the guest arena that has one owner. The
owner is a Rust subsystem, the renderer's snapshot, or the lifted code. The
page table that every tier's access recipe already checks is the fence: a
block's pages have their permission bits clear, so a lifted access to them
takes the helper, and the helper gives the access to the owner. The rule
that must hold: with every switch on, each tick's arena hash equals the
lifted build's (bar E of [sim-rewrite.md](sim-rewrite.md), for every block,
with no sign-off exceptions).

| | Today (rule (c) of [sim-rewrite.md](sim-rewrite.md)) | A designated block |
|---|---|---|
| Truth | the arena, always | the owner's live form; the arena form is written when someone outside asks |
| A Rust pass | gathers fields with `GuestMemory::read`, scatters them back | works on its own layout; no gather or scatter for its block |
| A lifted reader | reads in place | takes the helper; the owner writes the block out, then the read runs |
| A lifted writer | writes in place | takes the helper; the owner takes the write or gives the block back |
| The renderer | reads the arena through the bridge each frame | reads the owner's published snapshot of the last tick |
| Checkpoint, revert, hash, film | the arena as it is | the owner writes out before; reads back after a revert |
| Who owns it | nobody | one name per block, in a registry the tools read |

## Why

The browser's title screen spends 23% of its game-thread time in the native
sim layer and 11% in the particle walk
([note](notes/2026-12-01-browser-title-profile.md)). Most of the
sim layer's share is copying across the arena boundary (`read_slots`,
`scatter_slots_at`, `write_body`, `import_callout`, `WorldSeam` enter and
after), one page-table lookup per field. [sim-10x.md](../live/sim-bench/sim-10x.md)
("Why the native subsystems save nothing as wired") found the same for native
sims: the first run with the subsystems on was no faster than with them off.

Rule (c) puts that copy in every tick because nothing may own state while
any lifted code can read it. Option (a) of the plan, Rust as the truth, is
allowed per structure only "once every reader of it is Rust". Designated
blocks let one owner hold the truth while lifted readers remain, and charge
only those readers.

Three goals, in the owner's order:

1. **Separation.** The sim and the renderer stop meeting in guest memory.
   Each block names its owner, its readers and its writers.
2. **Speed.** A pass over a block it owns copies nothing at the boundary.
3. **Exactness kept.** Bar E for every block (above).

## The map comes first

No block is chosen by hand. `h2 graph` ([graph.md](../apps/cli/graph.md))
already records every function's static reads and writes per region, the
side of each function (lifted, rust, dropped) and how often lifted code runs
(the coverage ledger). It lacks time, traffic and a verdict. The first slice
adds them, and a new command prints the figures every later choice rests on.

```text
h2 graph weigh [<region>|--all] [--profile FILE]... [--touch LEDGER] [--json]

region          bytes  pages  co-tenants  owner?  readers L/R/X  writers L/R/X
                lifted hits/tick  slow cost/tick  boundary bytes/tick  pass ms/tick
                render reads  callouts/tick  verdict
```

| Figure | Means | Source |
|---|---|---|
| bytes, pages | the region's extent and the 4 KiB pages it spans | `regions`, extents added where `guest_layout` knows the struct size |
| co-tenants | other regions sharing those pages; they would pay the fence too | `regions` |
| readers, writers L/R/X | functions by side: lifted, Rust (a port or a subsystem), render or host | `accesses` and the overlay, plus the Rust readers declared by each subsystem (below) |
| lifted hits/tick | lifted accesses to the region's pages per tick, measured | the touch ledger (below) |
| slow cost/tick | hits times the helper's measured cost per access | touch ledger and a microbenchmark of the helper per tier |
| boundary bytes/tick | bytes Rust gathers from and scatters to the region per tick | counters on the `GuestMemory` impl, per calling crate |
| pass ms/tick | time in the region's Rust pass and its lifted readers | imported profiles |
| render reads | whether the render bridge reads it, and how many bytes per frame | `render_bridge` declarations and the boundary counters |
| callouts/tick | Rust-to-lifted calls the region's pass makes | runner counters (`sim.ledger` exists for the tick's phases) |
| verdict | `own` when boundary and pass cost exceed the slow cost by a margin, `share` otherwise, `split` when a co-tenant decides it | arithmetic on the rows above |

**Imported time.** `--profile` takes either form, and the figures say which
runs they came from:

- a native folded profile from `h2 profile` (guest-aware stacks; the
  classifier in [sim-attribution.md](../live/sim-bench/sim-attribution.md));
- a Chrome trace from the browser game, with `wasm-function[N]` named
  through the lifted module's owner list (owner `N - imports - 5`,
  `wasmgen` `build`) and Rust frames by crate.

Both are stored per function as self and inclusive time per tick, in a new
`profile` table keyed by the run, so native and browser figures sit side by
side.

**The touch ledger.** Static accesses say who can touch a region, not how
often. A measurement run designates candidate pages with no owner: their
permission bits are clear, the helper counts each hit by page and by the
lifted function that made it, then makes the access as usual. The guest's
clock is charged the same either way (the helper charges one access, as the
in-place path does), so the run plays the same match. It writes a ledger
beside the coverage ledger, read by `weigh --touch`.

**Rust readers.** A subsystem declares the regions it reads and writes, the
way ports declare their guest callees (`Builder::calls_guest`). The graph
stores them as access rows of side `rust`, so `weigh` and `cut` see both
sides of every boundary.

## How it works

```mermaid
sequenceDiagram
  participant L as lifted code
  participant H as access helper
  participant O as block owner
  participant A as arena form
  L->>H: read [block page] (bit clear)
  H->>O: materialise(block)
  O->>A: write retail layout
  H->>A: read, charge one access
  Note over O: arena form valid until the owner next writes
  L->>H: write [block page]
  H->>O: take_write(addr, bytes)
  O-->>H: taken, or give back
```

1. **Registry.** `Blocks` maps each designated block (start, length, retail
   layout id) to its owner and its state: `owned` (the live form is newer
   than the arena), `clean` (both agree) or `given back` (the arena is the
   truth until the owner reads it in again).
2. **Fence.** When a block goes `owned`, the owner clears the permission
   bits of its pages (`lowering::fastmem` check 5). Every tier then routes
   lifted accesses there to `h2abi_v1_read` and `h2abi_v1_write`; nothing in
   the recipes changes.
3. **Lifted read.** The helper asks the registry for the page's block. The
   owner writes the block out in retail layout (`materialise`), the block
   goes `clean`, the bits are set again, and the read runs. The next owner
   write clears them.
4. **Lifted write.** The owner either takes it (`take_write`, for fields it
   decodes byte-exactly) or gives the block back: it materialises, the
   write runs on the arena, and the owner reads the block in at its next
   pass. Per block, the default is give back.
5. **Tick boundaries.** Before a checkpoint (`0x123e20`), a hash, a
   snapshot or a film keyframe, every owner materialises. After a revert
   (`0x123f60`) or a full restore (`0x124380`), every block is given back,
   the same epoch bump derived state already takes.
6. **The renderer.** At the end of each tick the owner publishes a
   read-only snapshot of what the renderer needs. The render bridge reads
   the snapshot, never the arena, so drawing a frame does not wait for the
   sim and the sim does not wait for a draw.

The owner's interface, as a sketch:

```rust
trait BlockOwner {
    fn materialise(&mut self, block: BlockId, mem: &mut dyn GuestMemory);
    fn take_write(&mut self, block: BlockId, addr: u32, bytes: &[u8]) -> Taken;
    fn read_in(&mut self, block: BlockId, mem: &dyn GuestMemory);
    fn publish(&self, block: BlockId, out: &mut RenderSnapshot);
}
```

## Exactness

| Concern | How bar E holds |
|---|---|
| Arena state | every lifted reader sees the retail bytes, written by `materialise`; the hash is taken after every owner materialises |
| Field order and padding | `materialise` writes the whole block in retail layout, padding and dead fields included, so an untouched byte stays what the lifted build left |
| The guest clock | a lifted access to a block charges one access in the helper, as in place |
| Rust's own accesses | a Rust pass makes fewer guest accesses than the code it replaces, so slice ends move ([sim-rewrite.md](sim-rewrite.md), end of section 2). The ports already live with this; whether it ever moves an arena hash is an open item (below) |
| Revert | the epoch bump gives every block back; the next pass reads in from the arena the guest restored |
| Proof | `h2 sim diff` against the lifted build over the seed set, per tick, with each block's switch on alone, then all together |

## Slices

| # | Slice | Done when |
|---|---|---|
| M1 | `h2 graph` imports profiles (native folded, Chrome trace) into a `profile` table | `weigh` prints time per region for the title screen and a Lockout sim |
| M2 | Rust readers declared; boundary byte counters per crate | `weigh` prints readers L/R/X and boundary bytes per tick |
| M3 | The touch ledger: candidate pages through the helper, counted per page and function | `weigh --touch` prints lifted hits per tick; the run's hash series equals an unmeasured run's |
| M4 | `weigh` verdicts over every region; a dated note with the table | the first three blocks chosen from the table, not by hand |
| F1 | `Blocks`, the fence and `materialise` in the runtime, with a synthetic block in tests | tests: a lifted read after an owner write sees retail bytes; revert gives back |
| F2 | The first block, from M4, behind its switch | `h2 sim diff` equal per tick; browser and native ms per tick before and after in a note |
| F3 | The render snapshot for that block | the bridge reads no arena bytes of it; frame time before and after |

## Rules and limits

- **Pages are 4 KiB.** A block shares the fence with every other region on
  its pages. `weigh` shows co-tenants; a block that would slow a hot
  co-tenant is `split` or stays shared.
- **One owner per block.** Two Rust subsystems that both write a region
  share it through the arena, as today, until one of them owns it.
- **No owner reads its own block through `GuestMemory`.** That would
  materialise on every pass and cost more than today.
- **Every tier.** The wasm and Cranelift tiers run the shared recipe, so
  the fence needs nothing from them. The C tier's inline access must test
  the same permission bit (below).
- **Not a replacement for the sim tier.** Lifted code that stays lifted
  runs at today's speed ([sim-10x-tier.md](../recompiler/emit/sim-10x-tier.md)
  is that lever).

## Evidence

- The permission bit routes an access to the helper on the wasm and
  Cranelift tiers (**Code**, `lowering::fastmem::access`, check 5;
  [lowering.md](../recompiler/lowering/lowering.md) "Guest memory").
- The helper charges one access, the same as in place (**Code**,
  [lowering.md](../recompiler/lowering/lowering.md) "Guest memory").
- The browser title screen's shares (**Run**,
  [note](notes/2026-12-01-browser-title-profile.md)).
- `h2 graph` has static accesses per region and sides, no time
  (**Code**, `crates/apps/cli/src/graph/`).

## Not verified

- Whether the C tier's inline access tests the page permission bit, or
  needs the shared recipe first.
- Whether moved slice ends change any arena hash on the tick thread.
- The helper's cost per access on each tier (sets the `weigh` verdicts).
- Whether retail structures that Rust wants to own sit on their own pages
  or share them with hot lifted data.
- Whether any lifted writer writes fields an owner cannot take
  byte-exactly often enough to make give-back the common case.

## Related

[sim-rewrite.md](sim-rewrite.md) (rule (c) and option (a)),
[graph.md](../apps/cli/graph.md), [lowering.md](../recompiler/lowering/lowering.md),
[sim-10x.md](../live/sim-bench/sim-10x.md),
[sim-attribution.md](../live/sim-bench/sim-attribution.md),
[2026-12-01-browser-title-profile.md](notes/2026-12-01-browser-title-profile.md).
