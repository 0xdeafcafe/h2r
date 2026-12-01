# The WebAssembly tier

Status: Partly built. The backend, its import contract and the wasm32-clean lift pipeline are built and pass the differential fixtures; the runtime side is written against the same contract ([web-runtime.md](../../runtime/web-runtime/web-runtime.md)); a run of the retail image has not been made.
Code: `crates/recompiler/wasmgen/src/lib.rs` (`build`, `lift_xbe`), `crates/recompiler/wasmgen/src/lower.rs` (`function`), `crates/recompiler/wasmgen/src/x87.rs`, `crates/recompiler/wasmgen-abi/src/lib.rs` (the contract). Tests: `crates/recompiler/wasmgen/tests/differential.rs`, `crates/recompiler/wasmgen/tests/image.rs` (ignored, needs the disc), `crates/runtime/web-runtime/tests/retail_boot.rs` (ignored, needs the disc).
Switch: none.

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
| Guest memory, atomics | `h2abi_v1_read`/`write` and the three atomic imports, through the frame's scratch |
| x87, SSE | the `h2x87_v1_*` imports with a shared failure case (#MF as event 14, else stop 12), and `h2w_sse_v1` (`ir::interp::sse_helper`) |
| `Unsupported` | `h2w_unsupported_v1` with an id into the `h2w.strings` section |

An owner the backend cannot lower fails the build, or with
`Options::lenient` becomes `lower::stub`, a handler that stops with
`H2SHIM_UNMODELLED`, listed in `Output::stubbed`. What is unsupported is
clif's list plus 128-bit multiply, rotate, ctz and clz.

## Interfaces

The contract is `crates/recompiler/wasmgen-abi/src/lib.rs`, version
`wasmgen_abi::VERSION` (2); the runtime port builds against the same crate.

| Part | Contract |
|---|---|
| Memory | imported `h2.memory`, 32-bit, unshared by default (`Options::shared_memory` for a `SharedArrayBuffer` runtime); every pointer is an offset into it |
| Imports | `wasmgen_abi::IMPORTS`, 44 functions in import-index order from module `h2`: the `h2abi.h`/`h2gen.h` prototypes in the wasm32 C ABI, so a runtime built for `wasm32-unknown-unknown` exports its `extern "C"` functions as they are |
| Handler | `(cpu, ctx, start) -> kind`; the whole `TransferAbi` is at `cpu + frame::TRANSFER` |
| Frame | `cpu` points at 448 bytes, 16-aligned: `CpuAbi` (288), the `TransferAbi` at 288, 128 bytes of helper scratch at 320 |
| Context | opaque but for its first two words: the address of the `u32` preempt word, and of the direct-call block or 0 (`wasmgen_abi::ctx`) |
| Direct-call block | `H2Direct` as the wasm32 runtime lays it out (`wasmgen_abi::direct`): the entry table, the thunk, the budget, the nesting and the live frames |
| Exports | `h2w_table` (handler `i` is owner `i` in entry order), `h2w_call(index, cpu, ctx, start)`, `h2w_abi_version` |
| Sections | `h2w.registry`: features, owners, entries and resumes in table indices (`Registry::encode`); `h2w.strings` (`encode_strings`); `custom_section` finds either in a module's bytes, for a host without `WebAssembly.Module.customSections` |

Guest memory is the runtime's: handlers reach it only through the read,
write and atomic imports, as the Cranelift tier does, so where it sits in
the linear memory and how guest addresses map are the runtime's choice. A
handler never addresses it directly (**Design**).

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
(`lib.rs`):

- `direct_enter(ctx, index, kind, target, resume, slot)`: the block is
  there and has an entry table, the nesting is under `cap` and
  `MAX_DEPTH`, `live[index]` is neither 0 nor the thunk, the budget is not
  0 and the whole preempt word is 0. Then it records the frame, takes a
  level and a transfer, and the exit calls the callee's handler on the same
  frame with the target as `start` (`call_indirect` into the module's own
  table).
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
one up: `direct_lookup(target)` (`lib.rs`), a binary search compiled
over the module's function entries, gives the callee's entry index and
owning handler, or nothing for a target that is no function entry, which
leaves for the runner. A found callee goes through `direct_enter` as a
static one does. Host calls in place are not built: a call to a kernel
import and a call to an overridden entry leave for the runner.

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
- **Test**: `a_set_preempt_word_leaves_at_the_loop_header_and_resumes`.
- **Test**: `tests/direct.rs`: a run with direct calls ends with the same
  transfer, CPU and memory as the run through the runner, in 1 handler
  call instead of 10, the budget short by the 9 transfers it made itself;
  an overridden or dead callee, a set preempt word (with `IRQ_QUEUED` alone
  the loop polls do not leave), no budget and no room each keep the call
  with the runner; a callee that leaves is handed up with its frame;
  calls and a tail jump through a register run in 1 handler call instead
  of 6, and a register call into the middle of a function stays with the
  runner (`indirect_calls_and_jumps_find_their_target_among_the_entries`).
- **Test**: the runtime's `direct::tests::entry_rows_keep_a_live_table_without_a_pcmap`
  and `the_original_adapter_runs_the_generated_handler_at_its_start`;
  `web-runtime`'s `rows_register_as_originals_and_malformed_ones_are_refused`
  (the rows make the entry table) and
  `the_cpu_and_transfer_layouts_are_the_contracts` (`IRQ_QUEUED`,
  `MAX_DEPTH`). The block's wasm32 offsets are asserted at compile time in
  `crates/runtime/runtime/src/direct.rs` for a 32-bit target.
- **Test**: `a_stubbed_owner_still_makes_a_valid_module`; every module the
  tests build passes `wasmgen::validate` (wasmparser).
- **Test**: the runtime's side pins its `CpuAbi` and `TransferAbi` offsets,
  the transfer constants and the import order to this contract
  (`web-runtime`'s `the_cpu_and_transfer_layouts_are_the_contracts`,
  `the_import_table_is_the_contracts_order`).
- **Harness**: `retail_boot` lifts the retail image, runs it through wasmi
  on `WebMachine` and reports how far the boot gets
  ([web-runtime.md](../../runtime/web-runtime/web-runtime.md)); not yet run.

## Not verified

- The retail image: `tests/image.rs` reports module size, stage times and
  stubbed owners; it has not been run, so there are no numbers.
- The wasm32 build of `wasmgen`, `wasmgen-abi` and their dependencies is
  read, not compiled on the machine the backend was written on; CI's wasm32
  check builds them.
- A browser run: V8, SpiderMonkey and JavaScriptCore compile times for a
  module of the image's size, and the dispatch loop's nesting depth in the
  largest owners.
- The runtime half of the contract on wasm32 and in a browser: the host
  harness drives it through wasmi only.
- Direct calls in a browser: how many runner transfers they remove from a
  frame, and the wasm stack the nesting cap (32 levels of handler frames)
  takes in V8.

## Related

- [cranelift-tier.md](../clif/cranelift-tier.md): the backend this one mirrors.
- [web-play.md](../../apps/h2-web/web-play.md) and [wasm32-port.md](../../runtime/web-runtime/wasm32-port.md): the browser build.
- [RUNTIME-CONTRACT.md](../../../crates/recompiler/emit/RUNTIME-CONTRACT.md): transfers, resumes and loop safe points.
