# Runtime performance: guest memory access and the runner

Status: Built.
Code: `crates/recompiler/emit/c/h2fastmem.h` and `h2gen.h` (the generated side), `crates/recompiler/emit/src/c.rs` (register homes), `crates/runtime/runtime/src/ffi/memory.rs`, `exec.rs`, `direct.rs`, `perf.rs` (the runtime side). Tests: `crates/recompiler/emit/tests/{direct,exits,homes,fast_copy,perf}.rs`.
Switch: `H2_FASTMEM` (on), `H2_DIRECT_CALLS` (on), `H2_ACCESS_COUNT` (on, the block clock), `H2_PERF` (off); listed in [switches.md](../../runtime/switches.md).

Generated code reaches guest RAM, calls other generated handlers and
leaves to the runtime through the paths below. Each exists to keep a
guest access, a guest call and a handler exit cheap while the runtime
still sees exactly the state the checked Rust path would leave: the same
registers, memory, dirty pages, access count and slice boundary. The rule
that holds for all of them: with the switch off, the result is identical
(the tests below run each path against the reference path).

The ABI
between a module and the runtime is in
[RUNTIME-CONTRACT.md](../../../crates/recompiler/emit/RUNTIME-CONTRACT.md); the profiling
tools are in [profiling.md](../../tools/perf/profiling.md). The measurements for every path
are in [notes/guest-memory.md](notes/guest-memory.md).

## How it works

### The inline RAM path

With `H2_FASTMEM`, `h2abi_v1_fast_acquire(ctx)` hands a handler a view of
RAM: a page table, the RAM pointer and the watch flag (`H2MemoryData` in
`crates/recompiler/emit/c/h2fastmem.h`), behind an atomic gate (`H2MemoryShared.gate`).
A Rust memory guard excludes the gate. The runtime side is
`crates/runtime/runtime/src/ffi/memory.rs` (`fast_shared`).

The other two code generators take the same view and run one shared
access recipe on it ([lowering.md](../lowering/lowering.md), "Guest
memory"): the Cranelift fast tier asks for the view once per handler and
takes and releases the gate around each access
([cranelift-tier.md](../clif/cranelift-tier.md) section 3.5); the wasm
tier's handlers find it in their frame and, the browser running one
thread, take no gate ([wasm-tier.md](../wasmgen/wasm-tier.md), "Guest
memory"). The layout all three read is `lowering::fastmem::Layout`, which
`runtime::ffi::fast_layout` asserts equal to the runtime's structures.

A clang handler keeps the gate across consecutive accesses (`H2Gate`). With the
gate held, an access that lies in one page, has the page's permission bit
and a physical page inside RAM is one load or store of constant width at the
host address (`H2_HELD_TRY` in `h2fastmem.h`; `H2_LD` and `H2_ST` in `h2gen.h`). Anything else (gate not
held, a page-crossing span, no permission, MMIO, an atomic) is one call to
`h2_access_cold`, which is out of line, cold and `preserve_most`: it takes
the gate and retries, or releases it and runs the Rust helper.

The hold is
dropped before anything that takes the context, on every exit, and after
`H2_GATE_TRIPS` (32) loop headers or REP trips. A Rust guard that finds the
gate held marks it wanted; the handler gives way at its next loop header.
Stores set physical dirty bits (`dirty_lo`, `dirty_hi`) so write watches
see them, and the hold remembers the last page it marked.

In the paged model, `c/span.rs` groups three or more straight-line
accesses whose addresses are one register's value at the group's first
instruction plus a constant. It follows every register through the run
as an entry register plus a constant, so the base may move inside the
group:

| Inside a group | Base |
|---|---|
| `push`, `pop`, `add`/`sub esp, imm`, `leave` | follows ESP |
| `add esi, 4`, `inc`, `lea esi, [esi+8]` | follows the register |
| `mov ebp, esp` | EBP is entry ESP plus a constant |
| SSE arithmetic (`Intrinsic::Sse`) | unchanged; no store member after it |
| a register loaded, masked (`and esp, -16`) or partly written | unknown: a site through it ends the group |

SSE arithmetic is inline on CpuAbi and leaves the handler when it
raises; a store may not follow it in the group because the check marks
a watched page dirty up front, which is exact only while every store
member after the check runs. Helpers, branches, atomics, REP, x87 and
MMX statements, selectors and a range over 4096 bytes end the group.
`H2_SPAN` in `h2gen.h` inlines one range and permissions check under
the gate, so Clang can use the group's constant size and access rights.
A watched group with a store marks the physical page once.
Tests: `c::span::tests` (the shapes) and
`generated_c_matches_the_interpreter_for_moving_span_bases` in
`crates/recompiler/emit/tests/differential.rs`.

Each instruction still executes and charges its own access. A page
crossing or failed check retries each site in order through
`h2_span_retry`, so earlier writes and the faulting PC are preserved.
The per-site diagnostic builds keep individual checks. The flat span
model also groups pairs.

`REP MOVS` that the emitter recognises, flat and without segment override,
copies in page-bounded `memmove` chunks under the same gate
(`h2_fast_movs` in `crates/recompiler/emit/c/h2fastmem.h`; `crates/recompiler/emit/tests/fast_copy.rs`). Both spans
stay inside their current RAM page; overlap in the propagating direction
falls back to element-by-element execution, and each element still charges
two accesses.

### Access accounting and the exit call

With accounting (`H2_ACCOUNTING` in `h2gen.h`, on unless
`H2_ACCESS_COUNT=0`), a handler counts its work in a local and the runtime
charges it to logical guest time: the plan's block costs under the default
block clock, its accesses under `H2_ACCESS_COUNT=access`
([block-clock-imprecise-faults.md](../../runtime/block-clock-imprecise-faults.md)). With a view
the handler spends the count inline in the RAM view
(`h2_view_spend`, `h2_view_left`) instead of calling `h2abi_v1_charge`,
`h2abi_v1_budget` and `h2abi_v1_exit`; the runtime settles the view after
every native handler (`call_native`) and before every helper, so the slice
ends at the same access.

The shared epilogue calls `h2abi_v1_exit(ctx, n)` once, after the register
spill (`crates/runtime/runtime/src/ffi.rs`): the runtime settles the view's count,
then spends the handler's `n`. Without `H2_FASTMEM` the charge alone stays.
The boot bridge table has an `exit` slot installed by `h2boot_install_v3`;
a module built before it is installed through `h2boot_install_v2`
(`crates/runtime/recomp/src/lib.rs`, `install_bridge`). `H2_EXIT_CALL=0` and `H2_DIRECT_VIEW=0` are C
defines the equivalence tests set to build the older exit and entries; they
are not part of `cflags_for`.

### Direct calls

With `H2_DIRECT_CALLS` (module feature 2), a guest `call` to a function entry
of the same module, whose continuation is one of the caller's own selectors,
calls the callee's `h2fn_` as a C function; a tail jump to one does the same.
A `RETURN` to exactly the continuation, with ESP above the return slot,
continues inline. Everything else goes to the runner.

The direct path runs only where the runner would have done nothing else:
the whole preempt word is 0 (its `IRQ_QUEUED` bit stands for the interrupt
queue), `max_transfers` has a transfer left, the nesting is under the
context's cap (`DEFAULT_DEPTH` 32, at most `MAX_DEPTH` 64,
`crates/runtime/runtime/src/direct.rs`), and the runtime's entry table
holds this handler for the callee's entry index. A static call names the
index as a constant; an indirect one reads it from the module's `pcmap`.
The table (`direct::Live`) holds a handler only for a function entry with
no enabled override (`edit_dispatch` rewrites it before returning) whose
address is guarded lifted code with the execute bit, checked when the
guest's code identity moves, so no call reads the page. The runtime
counters keep `transfers` as every guest transfer and `direct_transfers`
as the part made in C.

A direct callee runs on its caller's view. The caller lends it through the
last word of the direct-call block (`H2Direct.view`); the callee takes and
clears it and skips `h2abi_v1_fast_acquire`. Module feature 4
(`FEATURE_DIRECT_VIEW`, `crates/runtime/runtime/src/generated.rs`) marks a module that
lends; a runtime whose block ends before `view` refuses it. The runtime
clears `view` before it invokes any native handler itself, so a handler
entered through the runner always acquires.

The caller's hold on the RAM gate goes with the view (`H2Direct.gate`,
`H2_LEND_` and `H2_TAKE_BACK_` in `crates/recompiler/emit/c/h2gen.h`). The
call counts as one trip of the hold (`h2_gate_tick`), so a waiting Rust
guard ends it there and a hold still lasts at most `H2_GATE_TRIPS` loop
headers and calls. The callee adopts the hold, and its way out hands back
what it still holds (`H2_GATE_OUT_`), so neither the callee's first access
nor the caller's first after the call is cold.

A hand-up passes the hold up
to the next direct caller, or drops it in the handler the runner invoked.
The host-call thunk releases a hold lent to it before its Rust code runs
(`direct_take_lent`, `crates/runtime/runtime/src/direct.rs`). At the main
menu this removed nine cold accesses in ten
([notes/guest-memory.md](notes/guest-memory.md), "Cold accesses at the main
menu").

The contract's rules are in `crates/recompiler/emit/RUNTIME-CONTRACT.md` section 4,
"Direct calls".

### Register homes

A handler keeps in C locals only the registers it can write (a partial write
such as `AL` counts; EFLAGS with its mask when any flag is read or written, a
REP runs or an atomic runs; ESP always). It reads every other register from
`CpuAbi` where it is used and never loads, spills or reloads it
(`emit::c::homes`, `crates/recompiler/emit/src/c.rs`). A direct call or tail jump spills
only the homed locals that may differ from `CpuAbi`
(`emit::c::dirty_at_exits`); the shared epilogue stores every homed local.
What the runtime sees at every exit is unchanged
(RUNTIME-CONTRACT.md section 4, "Register homes").

### Runner transfers

Every transfer that leaves generated code goes through the runner
(`crates/runtime/runtime/src/runner.rs`). The pieces that make one cheap:

- The per-context resolve cache has `RESOLVE_WAYS` (4,096) entries indexed by
  a multiplicative hash of the target (`crates/runtime/runtime/src/exec.rs`).
- The execute check is remembered per cache entry against the guest's layout
  identity (`Guest::layout_id`, `ExecCtx::check_execute_cached`). A layout
  identity is taken afresh at every mapping or permission change and never
  reused, so an unchanged value means the answer cannot have changed; a
  fault is never remembered.
- The interrupt check tests the queue's pending count inline first
  (`crates/runtime/runtime/src/interrupt.rs`).
- `timeline::now_ns` reads the clock directly on Apple platforms
  (`crates/runtime/timeline/src/lib.rs`), which frame stats call at every phase
  switch.

### Counters

`ExecCtx::enable_profiling(true)` turns on per-context counters
(`crates/runtime/runtime/src/perf.rs`); `take_profile` drains them and
`Profile::merge` aggregates threads and slices. They cover runner
transfers, runner and generated-loop safe points, memory accessor calls
(`memory_accessors` includes successful inline accesses; subtract
`fast_memory_accesses` for Rust accessor calls) and x87 helper calls.
`H2_PERF=1` at build time adds the generated loop and x87 counters; they
flush on every exit through the optional `h2abi_v1_profile(ctx, loop_polls,
x87_calls)` symbol (`crates/runtime/runtime/src/ffi.rs`), which a dylib bridge must
forward. `H2_COLD_STATS=1` counts cold accesses by cause. No hot-path counter
reads the clock. Timers are inclusive host durations: nested Runner, Kernel,
D3d, Gfx and Fallback times overlap and are not summed.

## Interfaces

- The module imports `h2abi_v1_fast_acquire`, `h2abi_v1_exit`,
  `h2abi_v1_read` and `h2abi_v1_write` and the other symbols in
  RUNTIME-CONTRACT.md section 1; the boot bridge installs them
  (`crates/runtime/recomp/c/boot_bridge.c`).
- Every compiler switch is a `-D` define chosen in
  `emit::compile::cflags_for` (`crates/recompiler/emit/src/compile.rs`). They are in the
  object cache key and the boot stamp: set them identically for `h2 build`
  and `h2 run`.

## Rules and limits

- `H2_FLAT_RAM` is off by default and listed in
  [switches.md](../../runtime/switches.md), "Waiting for a measurement". The
  gate-at-entry, inline dirty test, lent count, RAM page cache and
  per-call charge variants were removed; their results are in
  [notes/not-adopted.md](../../tools/notes/not-adopted.md).
- `H2_FASTMEM=0`, `H2_DIRECT_CALLS=0` and `H2_ACCESS_COUNT=0` build the
  reference paths for bisecting a divergence.
- A direct callee that is entered through the runner always acquires its own
  view.
- Counters exist only in builds with `H2_PERF=1`; ordinary builds have no
  generated profiling instructions.

## Evidence

- **Test.** `held_gate_matches_the_helper_path_at_every_stop_and_fault`
  (`crates/recompiler/emit/tests/perf.rs`) runs a synthetic handler against the helper
  path at seven slice lengths with and without accounting. `inline_accesses_match_the_helper_path_at_every_width_and_edge` and
  `a_new_hold_marks_the_page_the_last_hold_dirtied` cover the inline path.
- **Test.** `crates/recompiler/emit/tests/direct.rs` builds one module with direct calls
  off and on and requires identical transfer, CPU, memory, events,
  backtrace and counts across nested and stdcall calls, recursion past the
  cap, faults, rewritten return addresses, every transfer limit, a slice
  ending at every access, and pending interrupts;
  `a_direct_callee_borrows_its_callers_view` counts the acquires and exits.
- **Test.** `crates/recompiler/emit/tests/exits.rs` checks the epilogue, lend, borrow
  and hand-up for every accounting and fast-memory combination;
  `exit_settles_as_charge_then_release` is in `crates/runtime/runtime/src/ffi/memory.rs`;
  `crates/apps/boot/tests/bridge.rs` loads an old-style bridge through v2.
- **Test.** `crates/recompiler/emit/tests/homes.rs` and the differential suite
  (`crates/recompiler/emit/tests/differential.rs`) cover register homes.
- **Test.** `exec::tests::a_remembered_execute_check_never_outlives_a_layout_change`
  and `the_resolve_cache_answers_each_target_with_its_own_handler` cover the
  runner caches; `timeline`'s `now_ns_is_monotonic_and_keeps_time_with_instant`
  the clock.
- **Run.** The numbers, dates and commits for each path are in
  [notes/guest-memory.md](notes/guest-memory.md). Experiments that lost are in
  [notes/not-adopted.md](../../tools/notes/not-adopted.md).

## Not verified

- The whole-frame effect of each path in a level on a quiet machine: the
  notes record synthetic and contended-machine results only.
- `H2_FLAT_RAM` in the game.

## Related

- [profiling.md](../../tools/perf/profiling.md): `h2 profile`, `h2 bench`, the timeline.
- [sim-budget.md](../../live/sim-bench/sim-budget.md), [sim-attribution.md](../../live/sim-bench/sim-attribution.md): where a sim's time goes.
- [notes/gameplay-budget.md](../../live/sim-bench/notes/gameplay-budget.md), [notes/menu-budget.md](../../live/sim-bench/notes/menu-budget.md): frame budgets.
- [../lifter/sse-native.md](sse-native.md), [../lifter/x87-native.md](x87-native.md): native floating point.
