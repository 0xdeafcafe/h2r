# Shared lowering recipes

Status: Partly built. Guest memory in place and the SSE operations' common case are shared by the Cranelift and wasm tiers; direct calls are shared by the wasm tier alone, the Cranelift tier having none yet; the C tier keeps its own `h2fastmem.h` and `h2gen.h` paths (below, "Rules and limits").
Code: `crates/recompiler/lowering/src/` (`steps`, `fastmem`, `direct`, `sse`, `model`). Tests: `crates/recompiler/lowering/tests/fastmem.rs`, `crates/recompiler/lowering/tests/direct.rs`, `crates/recompiler/lowering/tests/sse.rs`, `crates/recompiler/clif/tests/tiers.rs`.
Switch: none of its own; `H2_FASTMEM` decides whether the Cranelift tier uses the access recipe and `H2_SSE_NATIVE` whether it uses the SSE recipes, listed in [switches.md](../../runtime/switches.md). The wasm tier's are `wasmgen::Options::fast_memory` and `fast_sse`.

| Decision | Recipe | Layout | Translated by |
|---|---|---|---|
| May a guest load or store be made in place, and what does it count and mark | `lowering::fastmem::access` | `lowering::fastmem::Layout` (`WASM32`, `NATIVE64`) | `clif::recipe` (inline at each site), `wasmgen::recipe` (the module's `fast_access` functions) |
| Which calls and jumps may go direct, to which callees | `lowering::direct::site`, `tail`, `Callees`, `search` (plain data, not recipes) | none | `wasmgen::lower` (the sites), `wasmgen` (`direct_lookup`) |
| May a direct call enter its callee, and go on after it returns | `lowering::direct::enter`, `back` | `lowering::direct::Layout` (`WASM32`, `NATIVE64`) | `wasmgen::recipe` (the module's `direct_enter` and `direct_back` functions) |
| May an SSE operation be done in host floats, and what does it write | `lowering::sse::recipe`, one per `Form` | the helper's arguments (pointer type only) | `clif::recipe` (inline at each site), `wasmgen::recipe` (the module's `sse_fast` functions) |

The three code generators build from the same lifted program. A decision
that is not about the target is written once, in `crates/recompiler/lowering`,
as a recipe: straight-line host operations on the runtime's structures,
whose offsets come from one layout. Each backend translates the recipe's
primitive steps into its own instructions and does nothing else of the
policy, so the tiers cannot drift apart on it.

## How it works

```mermaid
flowchart LR
    L[fastmem::Layout] --> A[fastmem::access]
    A -->|steps| C[clif::recipe::Clif]
    A -->|steps| W[wasmgen::recipe]
    A -->|steps| M[model: byte memory]
    R[runtime::ffi::fast_layout] -.asserts equal.-> L
    D[direct::Layout] --> E[direct::enter / back]
    E -->|steps| W
    E -->|steps| M
    S[runtime::direct::DirectState] -.asserts equal.-> D
```

### Recipes

A recipe (`lowering::steps::Recipe`) is a list of steps over values that
are each defined once and typed `I32`, `I64`, `F32` or `F64`; a pointer is
the layout's pointer type, fixed when the recipe is built.

| Step | Meaning |
|---|---|
| `Let(v, op)` | `op` is a parameter, a constant, a host load at a pointer plus an offset, an integer arithmetic or comparison, a zero-extension, a reinterpretation of bits between an integer and a float type, a float add, sub, mul, div or square root, a promotion of `F32` to `F64`, a signed `I32` to float, an ordered float compare (`Eq`, `Lt`) or a select |
| `Store(base, off, v)` | a host store |
| `Require(c)` | go on only when `c` is not 0; else leave for the fallback, having changed nothing it can see |
| `TakeGate(base, off)` | compare-and-swap the gate from 0 to held; a `Require` of that. From here a failed check lets the gate go first |
| `ReleaseGate(base, off)` | clear the gate's held bit alone |
| `AtomicOr(addr, v)` | OR into a `u32` |
| `When(c, steps)` | a block the fast path rarely takes |

`Recipe::after` holds what the caller runs after using the result (on a
gated layout, letting the gate go after the access). A backend implements
`lowering::steps::Target`, one method per kind of step, and calls
`lowering::steps::walk`; `walk_after` translates the after-steps. A code
generator emits each step and always goes on; `lowering::model` evaluates
the same walk over a sparse byte memory and stops at a failed check, which
is how the recipes are tested without a code generator.

A float step is IEEE 754 binary32 or binary64, rounded to nearest even
with subnormals kept: what wasm defines, and what Cranelift's
instructions do in a Rust process, whose floating-point environment is the
default. A recipe uses one only where no NaN can come out, since which NaN
a host makes is its own; the model refuses a NaN result.

**Why a recipe and not IR statements.** The lifted IR is architectural:
guest registers, flags and guest memory, with no host pointers, so the
reference interpreter and every IR pass can run it. Fast memory is about
the runtime's host structures (the view, the page table, the gate), which
the IR has no way to name and the interpreter no way to run. A recipe sits
one level down: it is what a guest `Load` or `Store` becomes once a backend
decides to make it in place, and both backends already lower each IR
statement to host instructions at that level. Building it as data rather
than as a trait each backend reimplements gives one definition the model,
both backends and the tests share. **Design**

### Guest memory

`lowering::fastmem::access(layout, need, n)` is the access recipe. An
access of `n` bytes at guest `addr` needing `READ` or `WRITE` is made in
place when, in order:

| # | Check | Else |
|---|---|---|
| 1 | the view is not 0 | helper |
| 2 | `addr & 4095` is at most `4096 - n` (one page) | helper |
| 3 | on a gated layout, the gate is entirely clear and is taken | helper |
| 4 | there is a page table | helper (gate let go) |
| 5 | the page's entry has the permission bit | helper (gate let go) |
| 6 | its physical page is at most `RAM_SIZE - 4096` | helper (gate let go) |

Then it counts one access in the view (the count that reaches the budget
sets the preempt word's `SLICE` bit), marks a written physical page dirty
while the write watch is on and the page's bit is clear (the bit,
`dirty_lo = min(lo, word)`, `dirty_hi = max(hi, word + 1)`; a set bit
already lies in `lo..hi`, as the drain clears both together), and answers
`ram + physical + (addr & 4095)`. The caller makes the access there in the
pieces `lowering::fastmem::pieces` gives (an 80-bit value is 8 bytes then
2), then runs the after-steps. The helper is `h2abi_v1_read` or
`h2abi_v1_write`, which charges, checks and faults.

The count is the guest's clock, so it is exact on every tier and every
access: the runtime settles it into the context's slice
(`ExecCtx::spend_accesses`, `runtime/src/preempt.rs`), the kernel charges
what a slice spent to logical time (`kernel::threads::ACCESSES_PER_TICK`)
and preempts the thread when the slice's budget is reached.

`need` and `n` are constants: `lowering::fastmem::all` builds one recipe
per width in `WIDTHS` and direction, and `recipe_index` finds one. The
Cranelift tier caches them per process (`clif::recipe::access`) and
inlines one at every site, with a cold block for the helper. The wasm tier
translates each into a module function `(view, addr) -> host or 0`
(`wasmgen::lower::fast_access`), which each site calls.

### SSE

`lowering::sse::recipe(form, ptr)` does the common case of an SSE
operation in host floats, exactly as the helper (`ir::interp::sse_helper`,
the `simd` crate's integer reference) does it. It takes the helper's
arguments `(mxcsr, args, out)`: operand `k` at `args + 16 * k` at its
width, the result at `out`. It answers done having written the result
(and MXCSR when the operation sets a flag); a failed check leaves
everything to the helper call with the same arguments. Lanes 1 to 3 of a
scalar form's result are the first operand's, copied as integers.

| Forms | Taken when | Then |
|---|---|---|
| `addss`/`ps`, `subss`/`ps`, `mulss`/`ps`, `divss`/`ps`, `sqrtss`/`ps` | MXCSR bits 7-14 are `0x1f80` (every exception masked, round to nearest); every operand lane a signed zero or a normal with biased exponent 67 to 187; a divisor not zero; a square root's operand not negative (-0 is) | one rounding in host floats; PE ORed into MXCSR when the operation was inexact, worked out only while PE is clear |
| `comiss`, `ucomiss` | neither operand a NaN or a denormal | the ordered compare as EFLAGS bits (less 0x01, equal 0x40, greater 0); no flag, whatever MXCSR holds |
| `cvtsi2ss` | the integer within `-2^24..=2^24` | its exact float; no flag, whatever the rounding |

The arithmetic range is the C tier's native path's, whose proof is in
[sse-native.md](../emit/sse-native.md): within it no result is tiny,
infinite or NaN, FTZ cannot matter, and PE is the only flag possible.
Inexactness is found without host flags: add and sub by FastTwoSum
(`r - big == small` with `|big| >= |small|`), mul by comparing the widened
result with the exact binary64 product, div by the exact binary64 product
of quotient and divisor against the dividend, sqrt by the root's square
against its operand.

Every other case and every other `SseOp` (min and max, the reciprocal
approximations, `cmpss`/`cmpps`, the float-to-integer and MMX
conversions) calls the helper. The C tier keeps its own native path
(`h2sse_native.h`), which takes the same arithmetic range.

The Cranelift tier caches the recipes per process (`clif::recipe::sse`)
and inlines one at each site, with a cold block for the helper call. The
wasm tier translates each into a module function `(mxcsr, args, out) ->
1 done or 0` (`wasmgen::lower::sse_fast`), which each site calls before
the `h2w_sse_v1` import.

### The layout

`lowering::fastmem::Layout::for_pointer(pointer, gated)` gives every offset
of the runtime's `FastAccess`, `MemoryShared` (gate, page table, RAM base,
dirty bitmap, `dirty_lo`, `dirty_hi`, watch flag) and `FastPage` from the
`#[repr(C)]` rules for that pointer size.

| Layout | Pointer | Gated | Used by |
|---|---|---|---|
| `WASM32` | 4 | no: the browser runtime runs a context on one thread and owns its view | `wasmgen_abi::fastmem`, the wasm tier |
| `NATIVE64` | 8 | yes: Rust guards and other threads change memory | `clif::abi::FAST_LAYOUT`, the Cranelift tier |
| `HOST` | the build's | on 64-bit | `runtime::ffi::fast_layout` asserts the runtime's own structures equal to it at compile time; `emit::host::paged` likewise |

So a change to a runtime structure fails the runtime's build until the
layout follows it, and every tier reading the layout follows with it.

### Direct calls

A direct call is a handler invoking the callee's handler itself where the
runner would have done exactly that (RUNTIME-CONTRACT.md §4, "Direct
calls"). `lowering::direct` decides it once.

**Sites.** `site(control, selectors)` classifies an instruction's control
transfer: a call whose continuation is one of the handler's own
selectors is a call site (a return there enters the handler again at that
start); a jump leaving the handler, static or dynamic, is a jump site;
`tail(dest)` does the same for a tail destination of a branch. A static
site names its target, a dynamic one is looked up at run time.

**Callees.** `Callees::new` takes the registry's entry rows in order; a
function entry is a callee, named by its entry index (row plus one) and
its owner. `search` builds the binary search over their addresses (leaves
of up to `LEAF` tests) that a dynamic site looks its target up with.

**Enter.** `enter(layout, thunk)`, with parameters `(ctx, index, kind,
target, resume, slot)`, answers the depth taken when, in order:

| # | Check |
|---|---|
| 1 | the context's direct-call block is not 0 |
| 2 | it has an entry table (`live`) |
| 3 | `depth` is under `cap` and under `MAX_DEPTH` |
| 4 | `live[index]` is not 0, nor the thunk unless `Thunk::Callee` (a tier that invokes host calls in place) |
| 5 | `budget` is not 0 |
| 6 | the whole preempt word is 0 (`IRQ_QUEUED` included) |

Then it writes the frame (kind, target, resume, slot) at `depth`, adds one
to `depth` and takes one from `budget`. Any failed check changes nothing.

**Host calls.** `enter_host(layout)`, with parameters `(ctx, kind, target,
resume, slot)`, is `enter` without check 4, for a callee that is no
function entry of the module: its pass leads to the host-call thunk.
`is_host(layout)`, with parameters `(ctx, index)`, answers 1 when
`live[index]` is the thunk, so a tier calls the thunk instead of the
entry's handler (an override or a watched entry). Both read the same
block (`Layout`) and share `enter`'s body.

**Back.** `back(layout, transfer_at)`, with parameters `(cpu, ctx, cont,
slot, depth)`, goes on when the callee's transfer is a `RETURN` with route
`RETURN_TARGET` to `cont`, no event, ESP above `slot`, the block is there,
`budget` is not 0 and the preempt word is 0; then it takes a transfer and
sets `depth` back. The transfer's and `CpuAbi`'s offsets are in
`lowering::direct::abi`, which `wasmgen-abi` asserts equal to its own.

**Layout.** `Layout::for_pointer(pointer)` gives the context's two words
(`ctx_preempt`, `ctx_direct`) and every offset of `H2Direct` from the
`#[repr(C)]` rules: `WASM32` for the wasm tier (`wasmgen_abi::direct`),
`NATIVE64` for h2gen.h's 64-bit block, `HOST` for the build, which
`runtime::direct` asserts its `DirectState` equal to.

## Interfaces

- `lowering` depends on `ir` only for its default feature; `runtime`,
  `emit` and `wasmgen-abi` use it with `default-features = false`.
- The recipes' sources are hashed into the Cranelift tier's stamps and
  shard cache keys (`crates/runtime/recomp/build.rs`,
  `FAST_TIER_SOURCE_HASH` and `CLIF_CODEGEN_SOURCE_HASH`), so a recipe
  change rebuilds fast-tier objects.

## Rules and limits

- A recipe has no loops and no calls. A `Require` inside a `When` is not
  allowed, and values defined in a `When` are not used after it.
- The wasm translation refuses a gated recipe (`wasmgen::recipe` panics):
  `WASM32` is ungated.
- The wasm tier builds `enter` with `Thunk::Callee` and runs host calls
  in place through its thunk import
  ([wasm-tier.md](../wasmgen/wasm-tier.md), "Host calls in place"); the C
  tier calls whatever `live` holds. `Thunk::Refused` is for a tier with
  no thunk: an overridden entry leaves for the runner.
- **The Cranelift tier has no direct calls.** Translating `enter` and
  `back` is the small part; it also needs the entry table and pcmap in
  its module, a handler entering itself again at the continuation, and
  lending its view and gate down the call where each handler takes its
  own ([cranelift-tier.md](../clif/cranelift-tier.md), section 3.6).
  When it has them, host calls in place are `enter_host`, `is_host` and
  the thunk as the wasm tier uses them.
- **The C tier keeps its own path.** Its inline RAM path
  ([guest-memory.md](../emit/guest-memory.md), "The inline RAM path") holds
  the gate across consecutive accesses and up to `H2_GATE_TRIPS` loop
  headers, batches its count (`H2_ACC_ONE`), lends its view and gate down
  direct calls, has the flat window with fault fixups and the span groups,
  all in macros clang optimises as a whole. Its direct calls
  (`H2_DCALL`, `H2_DJUMP`, `h2_direct_enter`, `h2_direct_back` in h2gen.h)
  make the same checks as `enter` and `back` but also lend the view and
  gate, call host thunks in place (`H2_HCALL` for a static call to a
  target that is no function entry, as `enter_host`) and cover branch
  tails through its
  parts; they stay with it for the same reason. Rewriting it onto the recipe
  would change the code clang sees in every handler, and the rule for
  sharing it is that it measures no worse; that needs a clang build and a
  frame-time run on `h2 lab`, which were not made. It reads the same
  runtime structures, checks the same six conditions per access, and
  `crates/recompiler/clif/tests/tiers.rs` holds it to the same results.

## Evidence

- **Test**: `lowering/tests/fastmem.rs` checks the recipe on both layouts
  through the model: every failed check changes nothing, the answer,
  count, slice bit and dirty marking of a passing access, the gate taken
  only entirely clear and only when gated, a write to a page already
  marked writing nothing, and `all` holding each width and direction at
  its `recipe_index`; the layouts equal the runtime's offsets.
- **Test**: `clif/tests/tiers.rs`,
  `every_tier_in_place_agrees_with_the_interpreter_and_each_other`: every
  fixture of emit's differential test from the same random states through
  the interpreter, C and Cranelift with the paged view, and wasm with its
  view, ending alike with the same CPU state, memory and accesses charged;
  the Cranelift and wasm tiers make exactly the same accesses in place.
- **Test**: `lowering/tests/direct.rs` checks the sites, the callees and
  that the lookup finds exactly them, and `enter` and `back` on both
  layouts through the model: each refusal changes nothing, a passing
  enter records the frame and takes a level and a transfer, a passing
  back takes a transfer and restores the depth; the layouts equal the
  runtime's offsets. `enter_host_makes_enters_tests_but_the_elements`
  and `is_host_tells_the_thunk_from_a_handler` check the host-call
  recipes the same way.
- **Test**: `lowering/tests/sse.rs` runs every SSE recipe through the
  model against `ir::interp::sse_op` over every pair of edge lanes (signed
  zeros, denormals, the exponent edges 66 to 68 and 186 to 188,
  infinities, quiet and signalling NaNs of both signs, the exact-integer
  bounds) and random and in-range lanes under every rounding mode, FTZ,
  sticky flags and unmasked exceptions: a recipe that answers done wrote
  exactly the helper's result and MXCSR, one that falls back changed
  nothing, and each form takes its recipe for some records.
- **Test**: `clif/tests/tiers.rs`,
  `the_sse_recipes_match_the_interpreter_on_every_tier`: each form as a
  lifted owner through the interpreter, Cranelift and wasm over the same
  edge and in-range records, ending alike with the same CPU (EFLAGS and
  MXCSR included) and memory; the wasm tier's recipes take at least a
  fifth of them. `every_tier_in_place_agrees_with_the_interpreter_and_each_other`
  also runs the wasm tier without the recipes and requires the same ends
  with fewer helper calls.
- **Test**: `wasmgen/tests/direct.rs` runs the translated recipes against
  the runner: a direct run ends as the runner's in fewer handler calls,
  and host calls in place end and stop at every slice end as the runner's
  do.
- **Test**: the per-tier tests stay as they are: `clif/tests/fastmem.rs`,
  `wasmgen/tests/fastmem.rs`, both differential tests.

## Not verified

- Frame time of either tier on the recipe against the hand-written
  sequences it replaces (the Cranelift tier's sequence differs by one
  branch and counts before the access instead of after).
- The wasm tier's size on the retail image with one access function per
  width and direction, read from the call sites of a lift with the single
  `(view, addr, need, 4096 - n)` function: 709,373 sites, each 5 bytes
  shorter without the two constants, about 3.5 MB of the 153 MB module.
  Not measured on a new lift.

- The SSE recipes' effect on frame time in the browser and in the
  Cranelift tier, and how many of the game's operations their guards
  take.

## Related

- [guest-memory.md](../emit/guest-memory.md): the runtime's view and the C tier's path.
- [cranelift-tier.md](../clif/cranelift-tier.md), section 3.5.
- [wasm-tier.md](../wasmgen/wasm-tier.md), "Guest memory".
