# A second executor

Status: Built as a building block, tested on synthetic code; the
phantoms' action build runs on its alias; the scene thread is built and
tested, and no frame runs on it in play yet.
Code: `crates/runtime/runtime/src/executor.rs` (`SecondExecutor`, `Alias`), `crates/engine/render-bridge/src/scene_executor.rs` (`SceneThread`), `crates/runtime/runtime/src/cow.rs`, `crates/runtime/runtime/src/guest/journal.rs`, `crates/runtime/runtime/src/guest/trial.rs`. Tests: `crates/recompiler/emit/tests/second_executor.rs`, `executor.rs`, `crates/engine/render-bridge/tests/scene_executor.rs`.
Switch: `impl.sim.phantom-alias` (on), listed in [switches.md](switches.md).

It runs guest code on a second host thread, at the same time as the game
thread, against a copy-on-write snapshot of guest RAM. A render front-end
one frame behind the simulation was built on it and removed
([notes/pipelined-render.md](../engine/render-bridge/notes/pipelined-render.md)).

Today one host thread runs every guest thread. A guest thread is a CPU
state and an `ExecCtx`, and the kernel's cooperative scheduler
(`crates/runtime/kernel` `threads.rs`) hands the one host thread from one to the
next (docs/runtime/snapshot/snapshots.md, "How guest threads run"). Nothing in the
runtime assumed a second host thread would run guest code; this page is
the inventory of what that takes, then what was built.

## 1. Inventory

Every piece of state generated code or the runner touches, and what it
is to a second executor:

- **per-executor**: each executor has its own; nothing to do but make
  one;
- **shared read-only**: one copy, both read it, nobody writes it while
  both run;
- **shared mutable**: one copy that both would write; it needs a lock,
  or splitting into one per executor.

Headline: **almost everything the hot path touches is already per
`ExecCtx` or per `Runtime`.** The guest RAM, its gate and its fast page
table belong to a `Runtime` (one `Memory`); the resolve cache, direct-call
slots, slice and events belong to an `ExecCtx`. So a second executor is a
**second `Runtime` over a COW copy of the `Guest`, sharing only the
generated code (function pointers) and a copy of the dispatch tables**,
with its own `ExecCtx`. The shared mutable state that is left is the
kernel (refused), the HLE overrides (refused unless allowed), the
time-stamp counter (split, frozen), and process-wide diagnostics that are
already atomic.

### Runtime (`crates/runtime/runtime`), per `Runtime`

| State | Where | What it is to a second executor |
|---|---|---|
| Guest RAM, 64 MB | `Guest::ram` | shared mutable: **split** by a COW copy (section 2) |
| Mappings, reservations, claims, code guards | `Guest` | shared read-only while both run (the copy has its own) |
| Fast page table (1M entries) | `Guest::fast_pages` | per executor: the copy builds its own from the same mappings |
| Mapping hints | `Guest::mapping_hints` | per Guest (atomics) |
| Layout identity | `Guest::layout`, global `NEXT_LAYOUT` | per Guest; the counter is a global atomic, already thread-safe |
| Write watch, dirty bits | `Guest::watch` | per Guest: the copy's own watch is how its writes are collected |
| Access trap (`render-census`) | `Guest::trap` | per Guest; the copy has none |
| Guest mutex + contention counters | `Memory::guest`, `LockContention` | per Runtime |
| C gate, C RAM view, C dirty bits | `MemoryShared` (`h2fastmem.h` `H2MemoryShared`) | per Runtime: two runtimes, two gates; nothing serialises the threads |
| `ready`, `enabled`, `layout` epoch | `Memory` | per Runtime |
| Dispatch tables | `Runtime::dispatch` (`RwLock<Dispatch>`) | generated handlers and resumes: shared read-only (fn pointers), **copied** into the executor's own `Dispatch` once; overrides: shared mutable HLE, refused unless allowed (below) |
| Dispatch generation | `Runtime::dispatch_gen` | per Runtime |
| Entry table (`live`) | `Runtime::live` (`direct::Live`); rows from `Dispatch::entry_table` | per Runtime: the rows are shared read-only (copied with the dispatch); `live` follows that runtime's overrides and guest code identity |
| Stop recovery hook | `Dispatch::stop_recovery` | copied (an `Arc`'d closure; it must be thread-safe, it is `Send + Sync`) |
| Interrupt queue | `Runtime::interrupts` | per Runtime: nothing raises on the executor's |
| Time-stamp counter (`rdtsc`) | `Runtime::tsc` (`Tsc { clock, last }`) | shared mutable in meaning (the Xbox has one counter): **split**; the executor's starts at the main counter's `last` and follows a frozen clock (the guest time at the snapshot) |
| Preempt word registry | `Runtime::words` | per Runtime; `request_preempt` on the executor's runtime cancels its run |

### Runtime, per `ExecCtx` (one per guest thread today)

| State | Where | What it is |
|---|---|---|
| Preempt word (first field) | `ExecCtx::preempt`, `word` | per executor |
| Direct-call block (second field) | `ExecCtx::direct_ptr`, `direct` (`DirectState`) | per executor: depth, budget, frames, lent view; points at its runtime's entry table |
| Resolve cache (4096 ways) | `ExecCtx::resolved` | per executor; keyed on its runtime's dispatch generation and layout |
| Slice: accesses spent, budget, expiry | `ExecCtx::slice` | per executor. This is the logical clock's input: generated code charges it (`h2abi_v1_charge`, `h2abi_v1_exit`, the inline count in `FastAccess`) and reads it (`h2abi_v1_budget`); only the kernel scheduler turns it into guest time (`take_slice_spent`). An executor with no scheduler never touches the main thread's budget |
| Inline RAM view handle | `ExecCtx::fast_memory` (`FastAccess`: gate pointer, count, budget, preempt pointer) | per executor, pointing at its own runtime's gate |
| Events, pending fault | `ExecCtx::events` | per executor |
| Continuations (Rust callbacks) | `ExecCtx::continuations` | per executor |
| Shadow call stack | `ExecCtx::frames` | per executor |
| Interrupt mask and token, preempted transfer | `ExecCtx` | per executor |
| Profile | `ExecCtx::profile` | per executor |

### Guest CPU and stack

`CpuAbi` (registers, flags, x87, SSE) is a value the runner borrows; the
executor has its own. The guest stack is guest RAM: in a COW copy the
executor may keep the game thread's stack addresses (its pushes land in
its private pages), or use any other mapped RW range.

### Process-wide (Rust)

| State | Where | What it is |
|---|---|---|
| `H2_ENTRY_STATS` counters | `entry_stats` `COUNTS` (atomics), `SITES` (mutex) | shared mutable, already thread-safe; diagnostics, off by default |
| Timeline host thread id, phase accounting | `timeline` thread-locals `HOST_TID`, `phase::LOCAL` | per host thread: the executor's thread gets its own track and its own phase totals (render-timing would have to add them in) |
| Timeline event buffer | `timeline` global state behind a mutex | shared mutable, already locked |
| D3D texture-descriptor memo | `d3d::texdesc` thread-locals | per host thread, a cache |

### Generated C (`crates/recompiler/emit/c`, the emitted module)

| State | Where | What it is |
|---|---|---|
| Callback table | `bridge.c` `static H2Bridge bridge`, `bridge_x87.c` `h2x87_bridge` | process-wide, written once at module load: shared read-only |
| Gate, page table, RAM pointer, dirty bits | `H2MemoryShared` (through `FastAccess::memory`) | per Runtime (above) |
| Gate hold (`H2Gate`: held, dirtied page) | handler locals | per call, on the host stack |
| Access count and budget | `H2FastAccess` | per ExecCtx |
| Direct-call slots | `ExecCtx` second field | per ExecCtx |
| x87/SSE native paths | `h2x87_native.h`, `h2sse_native.h` | stateless; they read the host FPCR/MXCSR, which is per host thread and defaults to round-to-nearest with traps off: a fresh thread passes the check; nothing sets it |
| PGO counters (`-fprofile-instr-generate` builds only) | LLVM profile runtime | shared mutable and racy (non-atomic increments): counts from two threads may lose increments; harmless for a profile, never in a play build |
| `h2pgo_path` | `pgo.rs` shim | written once at load |

No `_Thread_local`/`__thread` exists in the runtime C or the emitted
module.

### Outside the runtime

| State | What it is to a second executor |
|---|---|
| Kernel (`crates/runtime/kernel`): scheduler, objects, clock, memory manager, files | shared mutable and single-threaded by design (one lock, cooperative). **Refused**: every kernel import token in the executor's dispatch is a refusal that ends the call with `ExecutorError::Refused` (section 3) |
| Kernel logical clock | advanced from `take_slice_spent` on the game thread; the executor's accesses are returned to the caller (`CallOutcome::accesses`) to charge at the join |
| HLE overrides (D3D, XAPI, feature hooks) | shared mutable, each with its own state and locking story. **Refused** unless the caller allows that override address; an allowed one runs on the executor's thread with the executor's `ExecCtx` and memory |
| D3D device | its own lock; reachable only through allowed D3D overrides |

## 2. Guest memory view

`Guest::cow_snapshot` (and `Guest::cow_refresh`, which reuses a view's
page table) gives a `Guest` with the same mappings and permissions over a
copy-on-write copy of physical RAM. Writes to either side stay on that
side; the view reads the bytes as they were at the snapshot.

**How.** Guest RAM is one 64 MB heap allocation (`vec![0; 64 MB]`). On
macOS a block that size is its own VM region, page-aligned, so
`mach_vm_remap(copy = TRUE)` of it gives a second mapping with copy
semantics: the kernel shares the physical pages, write-protects both
sides and copies a host page (16 KB on Apple silicon) on the first write
to it from either side. Setup is a VM map operation, not a 64 MB copy.
The view's RAM is then a mapping the runtime owns (`cow::Ram`, freed with
`mach_vm_deallocate`); the live Guest's stays the heap block it was, so
nothing on the live path changed. If the block is not page-aligned, or
off macOS, the copy falls back to a plain 64 MB `memcpy`
(`CopyKind::Copied`), correct but slower.

Why not the alternatives: RAM is not file-backed (no memfd/shm), so
`mmap(MAP_PRIVATE)` of a shared object would mean moving the live RAM to
one first, which changes the live path for every build. `vm_copy` would
work too but needs a destination allocated first; remap does both.
Software COW through the fast page table races a
sim write against a second executor's read of the same page; host COW has no race.

**With a flat-RAM image** (module feature 16,
[contract-thin-transfers-flat-ram.md](contract-thin-transfers-flat-ram.md)
slice F5) the executor's runtime is flat too, and every refresh aliases
the view's copy into the executor's own window, so its generated code
runs natively there. On macOS the window aliases the remap itself; on
Linux the copy goes into a memfd (`Ram::cow_copy_for`), while the frozen
base stays a plain copy. The view's stores
mark the window's cards, which its write watch folds.

**The page table.** A view has its own fast page table, built from the
same mappings (8 MB, a pass over the mapped pages). `cow_refresh` keeps
it when the source's layout has not changed since the last refresh, so a
per-frame refresh is the RAM remap alone.

**Written pages and lines.** The view's write watch watches all of RAM, so
every store (Rust, or C's inline dirty bits, published at the next memory
guard) marks its physical page. A second COW copy, `base`, keeps the
bytes as they were at the snapshot and is never written. At the join,
`SecondExecutor::written` compares each marked page of the view with
`base` 64 bytes at a time: a `WrittenPage { physical, lines }` per marked
page, `lines` the 64-bit mask of 64-byte lines whose bytes changed. A
page stored to with the bytes it already held is listed with
`lines == 0`. `hand_back` then merges into the live Guest byte by byte
over those lines: a byte the view changed takes the view's value; a byte
it did not keeps whatever the live side has (so a sim write to another
byte of the same line survives); a byte both changed differently is a
conflict, counted, view wins.

## 3. The executor

`runtime::executor::SecondExecutor` is its own `Runtime` (own gate, own
page table, own TSC, own interrupt queue) over a view Guest, with its own
`ExecCtx` and a `Dispatch` copied once from the main runtime:

- generated handlers and resumes: copied (function pointers into the
  same loaded module);
- every override the caller's `allow` list does not name, and every
  kernel import token: a refusal handler, which records what was called
  and ends the run (`ExecutorError::Refused { target, name, ordinal,
  return_pc }`), never runs the main thread's HLE;
- allowed overrides: the main runtime's handler, run on the executor's
  thread.

A run is one guest call: `snapshot(&main)` (it reads the main runtime's
guest time first, which takes the kernel lock, then takes the main
runtime's memory guard, so no store is in flight while RAM is copied),
then `call(cpu, entry, args)`
pushes the arguments and a return to `HARNESS_EXIT` on the executor's
stack and runs the runner to completion on the calling thread (any
thread: `SecondExecutor` is `Send`). No kernel scheduler, no interrupts,
no slice expiry: the context is armed for host requests only, which
counts its accesses (`CallOutcome::accesses`, for the caller to charge to
the game thread's clock at the join) and lets `cancel_handle()` stop it at
the next safe point from another thread.

## The alias and its journal

A caller that wants a private world for a moment, and nothing of it
afterwards, does not need a copy: `SecondExecutor::alias(main)` runs the
executor on the main runtime's live RAM itself and puts back every byte
when it closes. The phantoms' action build uses it
([sim-phantom-build.md](../live/sim-bench/sim-phantom-build.md)).

- **Live RAM in place.** `Guest::alias_ram` (`guest/view.rs`) exchanges
  the two Guests' RAM blocks: no mapping call, no copy. The executor's
  Guest keeps its own mappings (copied from the live Guest's when its
  layout moved since the last copy, as `cow_refresh` does), page table,
  dispatch and context. `Alias::close`, or the alias's drop, gives the
  block back (`Guest::end_alias`).
- **The journal** (`guest/journal.rs`). Every fast page table entry that
  allows writes has its write bit cleared, the way `crate::trap` arms a
  page, so the first store to a page, from generated C or from Rust,
  takes the checked slow path (`Guest::write_bytes_from`). There the
  journal saves the physical page's 4 KB before the store lands and gives
  the entry its write bit back; later stores to the page are inline. Pages
  are keyed by physical page, so two virtual aliases of one page save it
  once. A table rebuilt while the journal is on (a layout copy, the table
  built at the first generated call) is armed as it is built
  (`refresh_fast_range`), so no entry reaches C with its write bit set and
  its page unsaved. Without a fast page table every store takes the slow
  path, and the journal sees it there.
- **Undo.** `SecondExecutor::undo` copies every saved page back, without
  telling any write watch, and clears the reopened entries' write bits, so
  the next round journals the same pages afresh. The armed state stays
  across rounds; a full arm pass happens only when the layout is copied.
  The alias undoes as it closes, on every path out: a returned call, a
  faulted or refused one, a panic's unwinding.
- **Isolation.** The alias holds the main runtime's memory guard from
  `alias` to the end of the undo: no other host thread reads the bound
  state and no guest code runs on the live side. The live Guest's write
  watch sees nothing, because nothing is left changed. The alias does not
  borrow the executor; `snapshot` takes the main guard, so it waits for
  the alias to close.
- **Snapshot tracking.** `SecondExecutor::for_alias` leaves the executor's
  whole-RAM snapshot watch empty until the first `snapshot`. The journal
  restores every changed page and native callees keep their own watches.
  The phantom builder compares readable full stack pages in place through
  `Guest::fast_physical`, with a checked read for every other page.
- **Clock.** `alias` starts the executor's time-stamp counter and guest
  clock as `snapshot` does (the counter from the main runtime's, the
  clock at its guest time); `alias_continued` runs them on from the last
  run, as later calls on one snapshot do.
- **Paged RAM only.** A flat-RAM module's stores are host instructions in
  the window, which the journal cannot see: `alias` returns
  `AliasError::FlatRam` and the caller keeps the snapshot path.

The journal covers stores. A mapping change during an alias (fresh storage
that `map_zeroed` zeroes) is not journaled; the executor makes none, since
every kernel call is refused. A snapshot taken after an alias ends the
journal (`cow_refresh`), so a view's stores are never journaled.

`Guest::journal_layout` identifies the source mappings a journaled
executor copied. A local mapping or permission change breaks that identity.
Write watches remain private. A cache using the shared mapping identity
must compare its source bytes again whenever `write_watch_epoch` changes.

### Trial stores

`Guest::trial` (`guest/trial.rs`) gives a Rust prediction on the game
thread the live state for a moment, with no alias:

- **Saved:** every store through `Guest`, fast path and slow, saves the
  bytes under it; the write watch and an HLE capture see none of them.
- **Undone:** on every path out, a panic included, newest first. The
  call returns each stored byte's final value by virtual address
  (`TrialStores`).
- **Rust only:** generated code's inline stores bypass `Guest`, so it
  must not run inside a trial.

The per-effect bodies' arm predicts each segment this way
([effects-parts.md](../engine/sim-effects/effects-parts.md)).

## The scene thread

`render_bridge::scene_executor::SceneThread` runs the frame step on a
`SecondExecutor` on its own host thread, `scene`, at user-interactive QoS
(`background::raise_current`). The serial frame on the game thread is the
default: nothing launches frames from the tick yet (the overlap loop, its
barriers and the carry of render-owned lines between views are not built).

```text
game  | tick k |launch: idle? snapshot, send| tick k+1 ............ |poll/join|
scene |        ......................|call views on view k|send back| idle
```

| Step | Thread | What |
|---|---|---|
| `launch` | game | `Busy` if a frame is in flight (counted, never a wait); `Serial(reason)` if overlap is off; else `snapshot(&main)` and the executor and CPU go to the thread |
| run | scene | one `call(cpu, entry, args)` on the view; a panic is caught and is a failed frame |
| `poll` / `join` | game | the executor comes back (`executor()`: its view and `written()`), the outcome settles the policy |

What runs on the view: generated code, chains made only of context-only
hooks (`SecondExecutor::new` keeps them), and the chains `ALLOWED` names
by override name (`hooks::plan::Chain::override_name`,
`plan:<point>[<features>]`). The list holds the frame step's views
(`RENDER_GAME_VIEWS`, `RENDER_SIDE_VIEW`, feature `render-frame`). A
feature that hooks one of them renames the chain, so it is refused until
the list names it. No kernel import is ever allowed.

The refusal policy (`Policy`):

| Event | Result |
|---|---|
| a refusal | a `gap` line once per name; the frame is not published; `scene_refused` and `scene_refused:<name>` |
| the third in a session | overlap off for the session, one error line; each later `launch` is `Serial("overlap off: 3 refusals, the last <name>")`, counted under `serial_reasons:<reason>` |
| `new_session` | overlap on, count 0 |
| a fault, cancel or panic | `scene_failed`, an error line, not published |

The scene thread abandons a failed frame and drops its parked continuations
before handing the executor back. Other callers can keep the continuations
after a refusal and continue with `SecondExecutor::resume`.

Counters (`SceneThread::counters`): `scene_launched`, `scene_published`,
`scene_refused`, `scene_failed`, `scene_busy_skips`, `scene_fork_ns`,
`scene_ns`, `scene_refused:<name>`, `serial_reasons:<reason>`. Nothing
is serial without a reason row.

## 4. Tests and measurements

Unit tests in `crates/runtime/runtime` (Rust stores only): `cow` (a copy keeps
the bytes of its moment and each side its own writes, repeated copies),
`guest::view` (a view reads the snapshot with the source's permissions;
refresh keeps the page table until the layout moves; the written-line
set is exactly the changed lines, a same-value store is a page with no
lines, and the byte merge keeps the live side's other bytes and counts
conflicts), `executor` (private writes and hand-back; kernel calls,
registered on the main runtime or not, and disallowed HLE refused by
name; an allowed override runs; cancel).

`crates/recompiler/emit/tests/second_executor.rs`, on synthetic x86 lifted, emitted
with the inline RAM path (`H2_FASTMEM`) and access accounting, compiled
and run through the real runtime:

- `the_executor_runs_generated_code_on_a_frozen_snapshot_while_main_mutates_live_ram`:
  each round, snapshot; the executor sums a 16 KB array 32 times on its
  own thread while the main context, on the test thread, adds 1 to every
  word of it one to four times. Every round: the executor's sum is the
  frozen array's; its stores never reach live RAM before the hand-back;
  `written()` is exactly the three lines it stored plus its stack line;
  the hand-back merges three lines with no conflict and keeps the main
  side's store to another line of the same page; the main context is
  charged exactly what a lone run charges. 200 rounds by default
  (`H2_EXECUTOR_ROUNDS`); the test asserts the two actually overlapped
  (179 of 200 and 1,896 of 2,000 rounds did, debug build).
- `a_kernel_call_from_generated_code_is_refused`: an indirect call to a
  kernel import token from generated code ends the run with
  `Refused { ordinal: 128, name: "KeQuerySystemTime", return_pc }`.

- `an_alias_runs_generated_stores_on_live_ram_and_undo_puts_every_byte_back`:
  four rounds of a lifted function that stores to two data pages (one
  store across them) and four more, run twice per round (the second run's
  stores inline), then once more refused at a kernel call after its
  stores; an undo in the middle of every other round. Every round
  journals the same seven pages, live RAM is byte for byte as it was, and
  the live Guest's write watch reports nothing.

`crates/engine/render-bridge/tests/scene_executor.rs`, on a real runtime
with a Rust frame step under the `render-frame` id:

- `the_scene_thread_reads_a_frozen_view_and_never_writes_live_ram`: 120
  rounds; each, the frame reads a 16 KB array, waits on
  the `scene` thread while the test thread adds 1 to every word and writes
  another page, then reads it again. Both reads are the frozen sum, its
  stores are in `written()` and not in live RAM, and the live Guest's write
  watch holds only the tick's pages. A second launch in flight is `Busy`.
- `a_refusal_is_named_unpublished_and_counted_and_three_turn_overlap_off`:
  an override off the list and `KeQuerySystemTime` are refused by name; the
  third refusal turns overlap off and the next launch is serial with the
  reason counted.
- `a_chain_another_feature_joined_is_refused_by_its_name`: an observer
  beside the views refuses the chain as
  `plan:RENDER_GAME_VIEWS[render-frame,zz-joiner]` before anything in it
  runs.

The alias's unit tests in `executor.rs`
(`an_alias_stores_to_live_ram_in_place_and_undo_puts_every_byte_back`,
`an_alias_undoes_on_a_panic`, `a_snapshot_after_an_alias_does_not_journal`)
do the same with Rust stores, random in place and length, across a page
boundary and through a second virtual mapping of one page, with and
without a fast page table.

No loom or TSAN: the two executors share no mutable runtime state by
construction (section 1); the stress test is the evidence.

**Costs** (`cargo test -p runtime --release --lib cow_copy_cost -- --ignored --nocapture`,
Apple silicon, loaded machine): a COW copy of the 64 MB RAM block with
16 MB resident is 0.43-0.60 ms; afterwards the first write to each 16 KB
host page from the live side faults, about 2.8 us a host page (0.7 us
per 4 KB guest page written at a 4 KB stride); dropping the copy 0.06
ms. A snapshot takes two copies (view and base), so about 1 ms a frame,
plus 2.8 us for every host page the sim writes while a render runs.

The live path: the only change on it is `Guest`'s RAM field, a
`cow::Ram` (pointer and length, `Deref` to `[u8]`) instead of a
`Box<[u8]>`; the runner and C paths are unchanged.
`runner_transfer_benchmark` after the change, minimum of 9 trials, ns per
transfer: 41.1 (16 callees), 41.7 (256), 45.0 (1,024), 53.8 (4,096; median
92.9, the machine was busy), against 39.2, 40.4, 42.2, 45.4 in
docs/recompiler/emit/guest-memory.md, within the noise of a shared machine.
