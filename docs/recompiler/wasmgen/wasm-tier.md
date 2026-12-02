# The WebAssembly tier

Status: Partly built. The backend, its import contract and the wasm32-clean lift pipeline are built and pass the differential fixtures; the runtime side is written against the same contract ([web-runtime.md](../../runtime/web-runtime/web-runtime.md)); a run of the retail image has not been made.
Code: `crates/recompiler/wasmgen/src/lib.rs` (`build`, `lift_xbe`), `crates/recompiler/wasmgen/src/lower.rs` (`function`, `fast_access`), `crates/recompiler/wasmgen/src/x87.rs`, `crates/recompiler/wasmgen-abi/src/lib.rs` (the contract, `fastmem`). Tests: `crates/recompiler/wasmgen/tests/differential.rs`, `crates/recompiler/wasmgen/tests/fastmem.rs`, `crates/recompiler/wasmgen/tests/image.rs` (ignored, needs the disc), `crates/runtime/web-runtime/tests/retail_boot.rs` (ignored, needs the disc).
Switch: `wasmgen::Options::fast_memory` (on) builds the in-place access path; the page's `fastmem` option (on) gives handlers the view ([web-runtime.md](../../runtime/web-runtime/web-runtime.md), "Interfaces").

The third backend after the C tier (`crates/recompiler/emit`) and the
[Cranelift tier](../clif/cranelift-tier.md): planned IR (`emit::Owner`) to one
WebAssembly module per image. It exists so a visitor's browser lifts their
own XBE and runs it: lifted code is derived from the disc, so it is made in
the browser and never hosted. The rule that must hold is the same as
clif's: every handler ends the way the IR interpreter ends, with the same
CPU state and memory.

```mermaid
flowchart LR
    xbe[XBE bytes from the visitor's disc] --> a[analyze] --> l[lift] --> p[emit::plan_with]
    p --> w[wasmgen::build]
    w --> m[module bytes + h2w.registry + h2w.strings]
    m --> rt[runtime's wasm32 module: imports, frame, dispatch]
```

## How it works

`wasmgen::lift_xbe` takes the XBE's bytes and runs the pipeline in one call:
`xbe::Xbe::parse`, `analyze::analyze` (plus any `LiftOptions::expose`
entries), `lift::Lifter`, `emit::plan_with` with `Passes::DEFAULT`, then
`build`. `LiftOptions::on_stage`, when set, is called as each of the four
stages starts (`LiftStage`: 1 analyse, 2 lift, 3 plan, 4 lower); the
browser lifter hands it to the page as `env.h2lift_stage`. On wasm32
`emit::par` runs on one thread and the stage clocks read
0. `LiftReport` also has discovery's round count and the peak memory after
each stage (`emit::usage`: the resident set on the host, the linear
memory's size on wasm32), and `Output::sizes` splits the module into its
code, registry, strings and other sections and names the largest handler
body; the browser lifter's report line carries both.

`build` lowers each owner with `lower::function`, construct by construct
after `crates/recompiler/clif/src/lower.rs`:

| Construct | Lowering |
|---|---|
| Registers, flags, EFLAGS rest | `i32` locals, loaded from `CpuAbi` on entry, spilled at the one exit |
| Blocks and interior selectors | cases of one dispatch loop: `block $exit (loop $top (block ... (br_table label)) case 0 ... case N-1))`; a local edge sets `label` and branches to `$top`, or falls into the next case |
| Entry selector | a binary search over the owner's selectors; no match is `H2SHIM_BAD_ENTRY` |
| Loop headers | a poll case per header: the context's preempt word; any bit but `IRQ_QUEUED` leaves `JUMP`/`RESUME` to the header |
| Exits | the six exit locals (kind, route, target, resume, event, EIP) and a branch to `$exit`, which spills, writes EIP and the `TransferAbi`, and returns the kind |
| Static calls and tail jumps | a call to a function entry of the module whose continuation is one of the caller's selectors, and a tail jump to one, also name the callee (`dx`, `ox`) for the exit, which may invoke it directly ("Direct calls") |
| `If`, `FaultIf`, `StopIf`, `Repeat` | wasm `if` and `loop`; an exit from a `Repeat` body restores the flags it began with |
| Integer IR | Cranelift's types: up to 32 bits an `i32` holding its type's bits zero-extended (W1 and W8 are 8-bit), W64 an `i64`, W80 and W128 a pair of `i64`s; division is total, as in clif |
| Guest memory | in place where the frame's fast-memory view allows it, else `h2abi_v1_read`/`write` through the frame's scratch ("Guest memory") |
| Atomics | the three atomic imports, through the frame's scratch |
| x87, SSE | the `h2x87_v1_*` imports with a shared failure case (#MF as event 14, else stop 12); SSE through the module's `sse_fast` function for its form when it has one (the shared `lowering::sse` recipes: arithmetic, `comiss`, `ucomiss`, `cvtsi2ss` in wasm floats, [lowering.md](../lowering/lowering.md), "SSE"), and `h2w_sse_v1` (`ir::interp::sse_helper`) when it has none or leaves the operation to it. `Options::fast_sse` off calls the import for every one |
| `Unsupported` | `h2w_unsupported_v1` with an id into the `h2w.strings` section |

An owner the backend cannot lower fails the build, or with
`Options::lenient` becomes `lower::stub`, a handler that stops with
`H2SHIM_UNMODELLED`, listed in `Output::stubbed`. What is unsupported is
clif's list plus 128-bit multiply, rotate, ctz and clz.

### Guest memory

The native tier's inline RAM path (`H2_HELD_TRY` in
`crates/recompiler/emit/c/h2fastmem.h`,
[guest-memory.md](../emit/guest-memory.md)) over the same runtime
structures. Guest RAM is a block in the runtime's linear memory, which the
module imports, so a handler can reach it directly; the runtime decides
which pages it may. Before each call the runtime puts its view of them at
`cpu + frame::VIEW`: the context's `FastAccess`, naming the page table (one
entry per 4 KiB virtual page: physical page and permission bits), the RAM
pointer, the dirty bitmap and the watch flag. A handler reads it once on
entry.

Each `Load` and `Store` calls the module's own access function for its
width and direction, `(view, addr) -> host` (`lower::fast_access`: twelve
functions at the end of the module, not imports, in
`lowering::fastmem::recipe_index` order). Each is the shared access recipe
for that width and direction (`lowering::fastmem::access` on the `WASM32`
layout, translated by `wasmgen::recipe`; the same recipes the Cranelift
tier inlines; [lowering.md](../lowering/lowering.md), "Guest memory"). It
answers the host address, having counted the access and marked a written
page dirty while watching, or 0, having changed nothing. The site makes
one load or store of the access's width there (`i64.load16_u` for an
80-bit value's top); an answer of 0 takes the helper call, which charges,
checks and faults.

The functions stay out of line: the retail image has about 709,000 access
sites, so even a 40-byte inline path would add some 28 MB to the module.

So the runtime keeps every page it wants to see on the helper path by
clearing the page's bit: the access trap's armed pages, an alias
executor's journal, MMIO (never mapped) and any partial page. Misaligned
accesses inside a page are in place, as x86 and wasm allow them. With
`Options::fast_memory` off the module has no access functions and every
access is a helper call; with no view (0 in the frame: an older runtime,
a host harness, `fastmem=off`) every access in a fast module is too.
The runtime runs on one thread and the view is the context's own, so
there is no gate.

A handler's direct callees ("Direct calls") run on its frame and read the
same view, so the runtime acquires it once per call from the runner and
settles it once when that call returns, as the C tier lends its view down
a direct call. A host call in place ("Host calls in place") runs Rust in
between: the thunk settles the view's counts before the host function runs
and charges them to the context, so the clock and the budget read the same
as at a runner trip. The access budget and the
direct calls meet in the preempt word: once an access in place sets the
slice bit, the next `direct_enter` or `direct_back` refuses and the chain
hands up to the runner.

## Interfaces

The contract is `crates/recompiler/wasmgen-abi/src/lib.rs`, version
`wasmgen_abi::VERSION` (4); the runtime port builds against the same crate.

| Part | Contract |
|---|---|
| Memory | imported `h2.memory`, 32-bit, unshared by default (`Options::shared_memory` for a `SharedArrayBuffer` runtime); every pointer is an offset into it |
| Imports | `wasmgen_abi::IMPORTS`, 45 functions in import-index order from module `h2`: the `h2abi.h`/`h2gen.h` prototypes in the wasm32 C ABI, so a runtime built for `wasm32-unknown-unknown` exports its `extern "C"` functions as they are, and last the host-call thunk `h2w_thunk_v1(cpu, ctx, target) -> kind` ("Host calls in place") |
| Functions | the imports, then the module's own: `h2w_abi_version`, `h2w_call`, `direct_enter`, `direct_back`, `direct_lookup`, `direct_enter_host`, `direct_is_host` (`lower::F_*`), then owner `i` at function index 52 + `i`, then the fast-memory and SSE functions |
| Handler | `(cpu, ctx, start) -> kind`; the whole `TransferAbi` is at `cpu + frame::TRANSFER` |
| Frame | `cpu` points at 448 bytes, 16-aligned: `CpuAbi` (288), the `TransferAbi` at 288, the fast-memory view at 316 (`i32`, 0 for none), 128 bytes of helper scratch at 320 |
| Fast memory | `wasmgen_abi::fastmem`: the offsets in the view (`FastAccess`), the `MemoryShared` it names (page table, RAM, dirty words, watch flag) and a page entry, which are `lowering::fastmem::Layout::WASM32`; the runtime asserts its structures equal to it in its wasm32 build (`runtime::ffi::fast_layout`) |
| Context | opaque but for its first two words: the address of the `u32` preempt word, and of the direct-call block or 0 (`wasmgen_abi::ctx`) |
| Direct-call block | `H2Direct` as the wasm32 runtime lays it out (`wasmgen_abi::direct`): the entry table, the thunk, the budget, the nesting and the live frames, at the offsets of `lowering::direct::Layout::WASM32`, which the runtime asserts its block equal to (`runtime::direct`) |
| Exports | `h2w_table` (handler `i` is owner `i` in entry order), `h2w_call(index, cpu, ctx, start)`, `h2w_abi_version` |
| Sections | `h2w.registry`: features, owners, entries and resumes in table indices (`Registry::encode`); `h2w.strings` (`encode_strings`); `custom_section` finds either in a module's bytes, for a host without `WebAssembly.Module.customSections` |

Guest memory is the runtime's: where it sits in the linear memory and how
guest addresses map are the runtime's choice, published through the view.
A handler addresses it directly only where the view's page table says so,
and through the read, write and atomic imports everywhere else (**Design**).

`emit` builds without its `host` feature (the test host, dylib loading,
`libc`, `hostfault`), which is how `wasmgen` depends on it; with the feature
on, its default, host behaviour is unchanged. On wasm32 the `host` module
and its dependencies are left out by `cfg(target_arch)` whatever the
feature says, so `emit` builds there with its default features.

### Direct calls

A handler invokes another handler of its module itself where the runner
would have done exactly that, as the C tier's `H2_DCALL` and `H2_DJUMP` do
(RUNTIME-CONTRACT.md §4, "Direct calls"), so a call and its return cost no
runner transfer. Every site shares the handler's one exit
(`lower::Lower::direct_exit`): after the exit has spilled the state and
written the transfer, a named callee is tried through two module functions
(`lib.rs`). Which sites name a callee (`lowering::direct::site` and
`tail`), which entries are callees (`lowering::direct::Callees`) and the
two tests are the shared direct-call decision
([lowering.md](../lowering/lowering.md), "Direct calls"); the two
functions are its `enter` and `back` recipes on the `WASM32` layout,
translated by `wasmgen::recipe` as the access functions are:

- `direct_enter(ctx, index, kind, target, resume, slot)`: the block is
  there and has an entry table, the nesting is under `cap` and
  `MAX_DEPTH`, `live[index]` is not 0, the budget is not 0 and the whole
  preempt word is 0 (`Thunk::Callee`). Then it records the frame, takes a
  level and a transfer, and the exit calls the callee: its handler on the
  same frame with the target as `start` (`call_indirect` into the module's
  own table), or the thunk when `direct_is_host(ctx, index)` says `live`
  holds it.
- `direct_enter_host(ctx, kind, target, resume, slot)`: the same tests but
  the entry's, for a target that is no function entry of the module; a
  pass always calls the thunk.
- `direct_back(cpu, ctx, cont, slot, depth)`: after a call, the callee's
  transfer is a plain return to the continuation with ESP above the slot,
  a transfer is left and the word is still 0. Then it takes the transfer,
  sets the nesting back, and the handler enters itself again at the
  continuation (`START` = continuation, a branch to the `$reenter` loop
  around the body), reloading the state the callee left.

Anything else returns the callee's kind with its `CpuAbi` and transfer
(a hand-up); the runner replays the frames left live. The runtime keeps
`live` from the registry's entry rows (`Dispatch::set_entry_rows`,
[web-runtime.md](../../runtime/web-runtime/web-runtime.md)): nonzero while
the entry resolves to its handler and is lifted executable code, the thunk
while an override or an entry watch takes it. A context whose second word
is 0 (direct calls off, the host test harnesses) makes every call through
the runner.

An indirect call (continuation a selector of the caller) and an indirect
tail jump name no callee at lowering. Their site marks the exit to look
one up: `direct_lookup(target)` (`lib.rs`), the shared binary search
(`lowering::direct::search`) compiled over the module's function entries, gives the callee's entry index and
owning handler, or nothing for a target that is no function entry, which
goes through the thunk ("Host calls in place"). A found callee goes
through `direct_enter` as a static one does.

### Host calls in place

A call or tail jump whose callee is no generated handler of the module,
a kernel import's thunk, an override or a watched entry (`live` holds the
thunk), a static target that is no function entry, a looked-up target the
search does not find, is run in place through the module's import
`h2w_thunk_v1` (`web_runtime::lifted::h2w_thunk_v1`, over
`runtime::direct::host_call_thunk`), as the C tier's `FEATURE_HOST_CALLS`
does (RUNTIME-CONTRACT.md §4, "Host calls"). The site has already left
the transfer, the enter test has passed and taken a transfer from the
budget, so the thunk is reached only where the runner would have routed
the same transfer.

The thunk is the runner's own `step` with the live
frames replayed into the shadow stack: it settles the view's counts
(`sync_accesses`), resolves the target, runs whatever the runner would
(a Rust handler, an import, a generated handler nested on a fresh frame,
or a fault for an unmapped target), and leaves its transfer in the frame.
A Rust handler that calls guest code through a continuation
(`ExecCtx::call_guest*`, the ports' callouts) hands back a CALL whose
return is the continuation's token: while the word is 0, no fault is
latched, no return observer is open and budget is left, the thunk routes
that call and the callee's return to the token itself (and a Rust
handler's tail jump to an entry), one `step` after
another, so the callee and then the continuation run inside it and only
the handler's last transfer leaves it
([runner-trips.md](../../runtime/runner-trips.md), "Callouts in place").
If that transfer is a plain return to the call's continuation, the word
still 0 and budget left, `direct_back` takes it and the caller goes on;
anything else, a blocking call, a stop, a set word, a fault, is handed
up the chain to the runner with its frames, which routes it exactly as if
no direct call had been made. A tail jump through the thunk hands its
transfer up the same way.

Every case a handler would have left for the runner still does when:
the context has no block, the word is set, the budget is spent or the
nesting is full. The C tier makes the same tests in `h2_direct_enter`
and calls the same thunk (`h2rt_thunk`).

## Rules and limits

- Lowering mirrors clif: a change to `clif/src/lower.rs` semantics needs the
  same change in `wasmgen/src/lower.rs`, and the differential test of each.
- `lift_xbe` caches nothing and analyses every time. The page keeps the
  whole lifted module instead, in OPFS, named by the SHA-256 of the XBE
  and of the lifter's module (`web/src/halo2/liftCache.ts`,
  [web-runtime.md](../../runtime/web-runtime/web-runtime.md), "In the page"), so a later
  visit lifts nothing.
- recomp exposes the retail render entries before lifting
  (`recomp::retail_entries`, registered by the composition root from
  `guest-layout`); a browser build passes the same list as
  `LiftOptions::expose`. They are named research points compiled into the
  runtime, not data from the disc.
- `lift_xbe` lifts every discovered function (no `H2_LIFT_PRUNE`).
- Every block transition goes round the dispatch loop unless it falls into
  the next case: correct, not fast.

## Evidence

- **Measurement**: the retail image lifts in 8.2 s to a 136 MB module and
  runs 569 handlers on the host before its first unanswered kernel call
  ([2026-11-29 note](notes/2026-11-29-wasm-retail-boot.md)).
- **Test**: `wasm_matches_the_interpreter` runs every fixture of emit's
  differential harness (integer, control flow, memory faults, traps,
  atomics, REP strings, x87, native SSE) from 48 random states each, through
  wasmi, against `ir::interp`; ends, CPU and memory match.
- **Test**: the same fixtures with a fast-memory view of the test memory
  (`wasm_with_a_fast_memory_view_matches_the_interpreter`, the test host
  copying RAM in and out around every call so the helpers and the
  in-place accesses see one memory) and built without fast memory
  (`wasm_without_fast_memory_matches_the_interpreter`).
- **Test**: `tests/fastmem.rs`: loads and stores of 1, 2, 4, 8, 10 and 16
  bytes at every edge of a page match the interpreter and the helper-only
  module with the same accesses charged, in place inside the page and
  through the helper across it; an unmapped address faults through the
  helper; a page without the permission bit (a watched or trapped page) and
  a physical page past RAM take the helper; the entry's physical page is
  where the access lands; a store while watching marks its page's bit and
  words and a load marks nothing; the access that reaches the budget sets
  the slice bit.
- **Test**: `a_set_preempt_word_leaves_at_the_loop_header_and_resumes`.
- **Test**: `tests/direct.rs`: a run with direct calls ends with the same
  transfer, CPU and memory as the run through the runner, in 1 handler
  call instead of 10, the budget short by the 9 transfers it made itself;
  an overridden callee runs in place through the thunk (10 runner trips
  to 3) and a dead one goes through the runner, a set preempt word (with
  `IRQ_QUEUED` alone the loop polls do not leave), no budget and no room
  each keep the call with the runner; a callee that leaves is handed up
  with its frame; a call to no entry goes through the thunk;
  calls and a tail jump through a register run in 1 handler call instead
  of 6, and a register call into the middle of a function stays with the
  runner (`indirect_calls_and_jumps_find_their_target_among_the_entries`).
- **Test**: host calls in place (`tests/direct.rs`, a test host whose
  thunk mirrors `runtime::direct::host_call`):
  `host_calls_run_in_place_and_end_as_the_runners` (16 runner trips to 1
  and 6 to 1, the same end, CPU and memory),
  `a_set_word_no_budget_or_no_room_keeps_host_calls_with_the_runner`,
  `a_host_call_that_stops_is_handed_up`, and
  `a_slice_ending_at_every_access_stops_where_the_runners_does`: for every
  access count up to the run's, a slice that ends there stops at the same
  guest points with the same CPU at each stop and ends with the same
  memory as the run through the runner alone.
- **Measurement**: `tests/image.rs` prints the module's size, stage
  times, stubbed owners and direct sites by kind (`wasmgen::Sites`);
  `retail_boot` prints the runner's trips by kind
  ([2026-12-01 note](../../runtime/notes/2026-12-01-runner-trips.md)).
- **Test**: `direct_callees_make_their_accesses_through_the_callers_view`
  (`tests/direct.rs`): a chain of direct calls whose callees load and store
  on a page in the view and on one without its permission bit ends as the
  runner-only run and the helper-only module do, in 1 handler call instead
  of 10, with the same accesses charged and the same dirty pages marked,
  the other page's 7 accesses through the helpers; a slice that runs out on
  an access in place hands the chain up and the run ends the same.
- **Test**: the runtime's `direct::tests::entry_rows_keep_a_live_table_without_a_pcmap`
  and `the_original_adapter_runs_the_generated_handler_at_its_start`;
  `web-runtime`'s `rows_register_as_originals_and_malformed_ones_are_refused`
  (the rows make the entry table) and
  `the_cpu_and_transfer_layouts_are_the_contracts` (`IRQ_QUEUED`,
  `MAX_DEPTH`). The block's offsets are asserted at compile time in
  `crates/runtime/runtime/src/direct.rs` equal to
  `lowering::direct::Layout::HOST`, so its wasm32 build to `WASM32`.
- **Test**: `lowering/tests/direct.rs`: the sites, the callees and the
  lookup, and the enter and back recipes on both layouts through the
  model ([lowering.md](../lowering/lowering.md), "Evidence").
- **Test**: `a_stubbed_owner_still_makes_a_valid_module`; every module the
  tests build passes `wasmgen::validate` (wasmparser).
- **Test**: the runtime's side pins its `CpuAbi` and `TransferAbi` offsets,
  the transfer constants and the import order to this contract
  (`web-runtime`'s `the_cpu_and_transfer_layouts_are_the_contracts`,
  `the_import_table_is_the_contracts_order`).
- **Harness**: `retail_boot` lifts the retail image, runs it through wasmi
  on `WebMachine` and reports how far the boot gets
  ([web-runtime.md](../../runtime/web-runtime/web-runtime.md)); its
  debug build needs `RUST_MIN_STACK=268435456`.

## Not verified

- The wasm32 build of `wasmgen`, `wasmgen-abi` and their dependencies is
  read, not compiled on the machine the backend was written on; CI's wasm32
  check builds them.
- A browser run: V8, SpiderMonkey and JavaScriptCore compile times for a
  module of the image's size, and the dispatch loop's nesting depth in the
  largest owners.
- The runtime half of the contract on wasm32 and in a browser: the host
  harness drives it through wasmi only. The fast-memory view's layout
  assertions compile only in the wasm32 build, and its speed in a browser
  (whether the engine inlines the access functions) is not measured.
- Direct calls and host calls in place in a browser: how many runner
  trips they remove from a frame (the page's `pace:` line counts them,
  [runner-trips.md](../../runtime/runner-trips.md)), and the wasm stack
  the nesting cap (32 levels of handler frames) takes in V8.

## Related

- [cranelift-tier.md](../clif/cranelift-tier.md): the backend this one mirrors.
- [web-play.md](../../apps/h2-web/web-play.md) and [wasm32-port.md](../../runtime/web-runtime/wasm32-port.md): the browser build.
- [RUNTIME-CONTRACT.md](../../../crates/recompiler/emit/RUNTIME-CONTRACT.md): transfers, resumes and loop safe points.
