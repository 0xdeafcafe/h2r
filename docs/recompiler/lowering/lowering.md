# Shared lowering recipes

Status: Partly built. Guest memory in place is shared by the Cranelift and wasm tiers; the C tier keeps its own `h2fastmem.h` path (below, "Rules and limits").
Code: `crates/recompiler/lowering/src/` (`steps`, `fastmem`, `model`). Tests: `crates/recompiler/lowering/tests/fastmem.rs`, `crates/recompiler/clif/tests/tiers.rs`.
Switch: none of its own; `H2_FASTMEM` decides whether the Cranelift tier uses the access recipe, listed in [switches.md](../../runtime/switches.md).

| Decision | Recipe | Layout | Translated by |
|---|---|---|---|
| May a guest load or store be made in place, and what does it count and mark | `lowering::fastmem::access` | `lowering::fastmem::Layout` (`WASM32`, `NATIVE64`) | `clif::recipe` (inline at each site), `wasmgen::recipe` (the module's `fast_access` function) |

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
```

### Recipes

A recipe (`lowering::steps::Recipe`) is a list of steps over values that
are each defined once and typed `I32` or `I64`; a pointer is the layout's
pointer type, fixed when the recipe is built.

| Step | Meaning |
|---|---|
| `Let(v, op)` | `op` is a parameter, a constant, a host load at a pointer plus an offset, an arithmetic or comparison, or a zero-extension |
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

`lowering::fastmem::access(layout, need, span)` is the access recipe. An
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
while the write watch is on (the bit, `dirty_lo = min(lo, word)`,
`dirty_hi = max(hi, word + 1)`), and answers `ram + physical + (addr &
4095)`. The caller makes the access there in the pieces
`lowering::fastmem::pieces` gives (an 80-bit value is 8 bytes then 2), then
runs the after-steps. The helper is `h2abi_v1_read` or `h2abi_v1_write`,
which charges, checks and faults.

`need` and `span` are constants or parameters. The Cranelift tier builds
one recipe per width and direction (`clif::recipe::access`, cached per
process) and inlines it at every site, with a cold block for the helper.
The wasm tier builds one recipe with both as parameters and translates it
into one module function, `fast_access(view, addr, need, 4096 - n)`, which
answers the host address or 0; `tests/fastmem.rs` checks the parameterised
recipe does what the constant ones do.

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
- **The C tier keeps its own path.** Its inline RAM path
  ([guest-memory.md](../emit/guest-memory.md), "The inline RAM path") holds
  the gate across consecutive accesses and up to `H2_GATE_TRIPS` loop
  headers, batches its count (`H2_ACC_ONE`), lends its view and gate down
  direct calls, has the flat window with fault fixups and the span groups,
  all in macros clang optimises as a whole. Rewriting it onto the recipe
  would change the code clang sees in every handler, and the rule for
  sharing it is that it measures no worse; that needs a clang build and a
  frame-time run on `h2 lab`, which were not made. It reads the same
  runtime structures, checks the same six conditions per access, and
  `crates/recompiler/clif/tests/tiers.rs` holds it to the same results.

## Evidence

- **Test**: `lowering/tests/fastmem.rs` checks the recipe on both layouts
  through the model: every failed check changes nothing, the answer,
  count, slice bit and dirty marking of a passing access, the gate taken
  only entirely clear and only when gated, and the parameterised recipe
  equal to the constant ones; the layouts equal the runtime's offsets.
- **Test**: `clif/tests/tiers.rs`,
  `every_tier_in_place_agrees_with_the_interpreter_and_each_other`: every
  fixture of emit's differential test from the same random states through
  the interpreter, C and Cranelift with the paged view, and wasm with its
  view, ending alike with the same CPU state, memory and accesses charged;
  the Cranelift and wasm tiers make exactly the same accesses in place.
- **Test**: the per-tier tests stay as they are: `clif/tests/fastmem.rs`,
  `wasmgen/tests/fastmem.rs`, both differential tests.

## Not verified

- Frame time of either tier on the recipe against the hand-written
  sequences it replaces (the Cranelift tier's sequence differs by one
  branch and counts before the access instead of after; the wasm tier's
  marks `dirty_lo`/`dirty_hi` even when the bit was already set).

## Related

- [guest-memory.md](../emit/guest-memory.md): the runtime's view and the C tier's path.
- [cranelift-tier.md](../clif/cranelift-tier.md), section 3.5.
- [wasm-tier.md](../wasmgen/wasm-tier.md), "Guest memory".
