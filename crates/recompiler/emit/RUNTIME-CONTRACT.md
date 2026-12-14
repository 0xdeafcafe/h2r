# What generated modules need from the runtime

This is the contract between the C the emitter writes (`crates/recompiler/emit`) and
the runtime that loads it (`crates/runtime/runtime`). It covers what a generated
module imports, what it exports, and how the runtime has to register and
drive it. It uses `h2abi.h` ABI v4. The 96 MiB physical store fixes the
stride of a flat plane and the 384-word dirty bitmap in `H2MemoryData`.
The host checks the version before calling a handler because earlier
images use different offsets after the bitmap. The layouts there
(`CpuAbi`, `X87Abi`, `TransferAbi`) and the named version probes are used
as they are. The emitter's support header is `crates/recompiler/emit/c/h2gen.h`. It
is copied next to every generated module and declares everything below.

Items marked **new** were added to the runtime for generated modules (the
shims in `crates/runtime/runtime/src/generated.rs`, the registration adapter
`Dispatch::register_generated_module`). The others predate them and are
listed so the contract is complete.

## 1. Symbols a generated module imports

### 1.1 Memory: `h2abi_v1_read`, `h2abi_v1_write` (existing)

These are used exactly as `h2abi.h` documents them. Every guest load and
store uses these helpers unless `H2_FASTMEM` (on by default; `0` disables
it) completes it inline under the protocol below. `alignment` is always 1. The
16-byte alignment rule of the aligned SSE forms is checked by the
generated code before the access (`#GP`, code 7 below), so the runtime never
sees a misaligned aligned-SSE access. An access to an unmapped address
returns 0 unless `H2_GAPS=panic`: a read fills `out` with zeros, a write
stores nothing (docs/runtime/switches.md, `H2_GAPS`). A non-zero status is an event id. The
handler then returns `FAULT`/`ENTRY` with that `event_id` and `eip` = the
instruction's PC, and has made no other change for that instruction (the
IR orders faulting accesses before register and flag writes). The one
exception is a REP string instruction (section 4): iterations completed
before the faulting one keep their stores and their ESI/EDI/ECX progress.

#### Optional inline RAM view (`H2_FASTMEM`, on by default)

`h2abi_v1_fast_acquire(ctx)` returns an invocation-scoped `H2FastAccess *`,
or null to retain the Rust path. `h2fastmem.h` defines the extension layout;
its 64-bit host sizes are asserted in both C and Rust. The named extension
functions do not change ABI v4 layouts. A bridge must forward them explicitly;
use a versioned install symbol with an explicit size when extending its table.
The test bridge uses `h2bridge_install_v3(table, size)` and
`h2bridge_layout_v3`; installation rejects a wrong size before reading the
table. v3 added the `exit` slot (`h2abi_v1_exit`); `h2bridge_install_v2` and
`h2bridge_layout_v2` still take the table without it and make `exit` the
charge-then-release pair it replaces. The boot bridge does the same with
`h2boot_install_v3`; boot installs a module built before it through its
`h2boot_install_v2`, the table without `exit`. Its original eight-callback install/layout symbols remain compatible,
with profiling disabled and null fast views. Tooling using that legacy bridge
must adopt the v2 table and forward both fast callbacks to measure inline RAM.

The emitted ordinary-access helpers try the shared atomic gate with acquire
ordering. While holding it they validate the one-page span, access permission
and physical RAM bounds, then copy bytes. Stores mark physical dirty bits.

A handler keeps the gate across consecutive accesses (`H2Gate`) with the
view (`H2MemoryData`: page table, RAM pointer, watch flag) it took it with;
none of it can change while the gate is held. An emitted load or store is
inline (`H2_HELD_TRY` in `h2fastmem.h`): with the gate held, a span inside
one page, the page's permission bit and a physical page inside RAM, it is
one load or store of the constant width at the host address, with no call.
Anything else (gate not held, a crossing span, no permission, MMIO or
unmapped) is one call to the cold `h2_access_cold`, which takes the gate
and retries the inline check, or drops the gate and runs the ordinary
helper exactly as before; a failure leaves through the fault exit. So the
fast and helper paths decide nothing differently: fault order, whole-span
failure, MMIO diagnostics and the access count are the helper's, and the
count is one per attempted access either way (`H2_ACC_ONE`, or the inline
charge without accounting). An inline store marks its physical page dirty
when a watch is active, under the gate, before storing; a hold remembers
the page it marked last (`H2Gate.dirtied`) and skips re-marking it, which
is sound because Rust drains dirty bits only under the gate, and every
new hold forgets it. These are generated-code internals: the runtime ABI
and the `h2fastmem.h` layouts asserted in Rust are unchanged. It
drops the gate (`H2_GATE_DROP`) before every call that takes the context
(the slow accessors, atomics, `h2shim_v1_*`, `h2abi_v1_charge`), on every
way out, after `H2_GATE_TRIPS` (32) loop headers or REP trips, and at the
first loop header where a Rust guard is waiting. Helpers that take only
`CpuAbi` or `X87Abi` (x87, SSE, the other intrinsics) cannot reach guest
memory or block on it, and may run under the gate. A new helper that takes
the context must be preceded by `H2_GATE_DROP()`, or it deadlocks on its
first memory guard.

A direct call (section 4) is the one way the hold outlives a handler: the
caller counts the call as a trip of its hold (`h2_gate_tick`, so a waiting
Rust guard ends it there) and lends what is left with its view
(`H2Direct.gate`). The callee adopts it as its own, keeps every rule above,
and on its way out hands back what it still holds; the caller adopts that.
A hand-up passes it on up to the next direct caller, or drops it in the
handler the runner invoked, so the runner never sees the gate held. A hold
lent to the host-call thunk is released by the runtime before any Rust
code there runs (`release_lent_gate`, `crates/runtime/runtime/src/ffi/memory.rs`).

The gate word has two bits: 1, held (by C or by a Rust guard), and 2, a
Rust guard is waiting. C takes the gate only when the word is 0 and releases
by clearing the held bit alone (`fetch_and(~1)`). A guard that finds it
held sets the waiting bit, so C's next attempt fails, takes the slow helper
and blocks on the Guest mutex behind that guard: a handler that retakes the
gate at once cannot starve a host thread.
Only full virtual pages with aligned physical backing enter the fast table;
partial mappings and shifted physical backing retain the Rust path.
A failed fast check performs no access and falls back to the ordinary helper,
which preserves precise fault ordering and whole-span failure semantics.
Atomics always use their operation-wide Rust helper.

Rust memory guards use that same gate and publish pending C dirty pages before
HLE can inspect Guest. Page pointers and permissions may be read only while
the gate is held. The C view, RAM addresses and page-table pointers must never
be retained after the invocation or used as accessor buffers. There is no
unlocked C RAM access, and no gate is held across an invocation by the
runner or a callback that takes the context.

Each successful fast access increments its context-local count. The access
that reaches the supplied budget atomically raises SLICE on the existing
preempt word. Slow helpers settle pending fast accesses before charging their
own access, and the common epilogue settles them, including faults and
preemption, with `h2abi_v1_exit(ctx, n)`: the release (`h2abi_v1_fast_release`)
and the accounting charge of `n` (none when 0) in one call. Modules built
before it make the two calls, and both stay exported. Runtime invocation also settles as a backstop.
The two paths therefore charge identical access budgets and guest work.
`enable_fast_memory(false)` is a per-context comparison/diagnostic switch.

The header and `H2_FASTMEM` flag participate in C object cache keys. The flag
is on by default (boot provides the extension bridge); `H2_FASTMEM=0` builds
without it, for hosts that don't. The emitter's
mock host returns null; generated/runtime tests install the real view and
cover mapping changes, permissions, aliases, every width, fault transactions,
access budgets, host concurrency and replacement of the backing Guest.

#### Flat RAM (`H2_FLAT_RAM`, module feature 16)

Building with `H2_FLAT_RAM=1` (and without `H2_EMIT_FLAT_RAM`) selects the
flat model in `h2fastmem.h` (`H2_FLAT_`), on macOS and x86-64 Linux, arm64
or x86-64; any other target fails to compile. The design is
docs/runtime/contract-thin-transfers-flat-ram.md, section 4.1.

- **One instruction per access.** `H2_LD_`/`H2_ST_` load or store at
  `base + (uint64_t)addr` with one `asm goto` instruction, then a store
  writes zero to the page's card (`cards[addr >> 12]`) and its 4 MiB
  region's (`cards[(addr >> 22) - 1024]`). There is no gate, page table
  or permission test in generated code. A page crossing is one native
  access when both pages are in the window.
- **Fixups.** Each access instruction has a row in section `__h2_fix`
  (`__DATA_CONST` on Mach-O) or `h2_fix` (ELF): two 32-bit words, the
  instruction and its slow label, each relative to its own address
  (`hostfault::Format::Relative32`). A faulting access resumes at the
  label, which calls `h2abi_v1_read`/`write` (or the `_counted` pair with
  accounting) and so faults, logs or reaches MMIO exactly as the paged
  path's helper call. The rows may be in any order and may repeat (link
  order across shards, ld64 folding identical functions); registration
  sorts and deduplicates them and refuses two rows at one instruction
  with different landings (`RegistrationError::FixupTable`).
- **The block.** The context's third word (after `preempt` and the
  direct-call block) points at an `H2Mem`
  `{base, cards, accesses, budget, preempt}` (40 bytes). A handler loads
  `base` and `cards` once, at entry, and counts and charges in `accesses`
  and `budget` as a paged handler does in its view. The runtime fills it
  before each handler call (`ffi::call_native`, the window or, while the
  context's fast memory is off, the null window that maps nothing) and
  settles the count after (`sync_accesses`).
- **Bulk copies.** `h2_fast_movs` keeps its chunking and count, probes
  the first byte of the source (a load) and of the destination (a load
  and a store of the same byte), `memmove`s and marks the destination's
  card. A probe that faults rejects the chunk.
- **What the runtime does.** Registration needs the entry table
  (`FlatRamWithoutEntryTable`) and a host with a window
  (`FlatRamUnsupported`). Once dispatch has a flat module, the runtime
  catches window faults, parks generated code for memory guards
  (`Runtime::enable_parking`) and moves guest RAM into a backing the
  window can alias, copying what was there (`Guest::require_aliasable_ram`);
  a Guest put in its place and a copy-on-write restore are moved too. It
  lends no paged view (`h2abi_v1_fast_acquire` returns null), so a paged
  module registered beside the flat one takes the checked helpers and a
  memory guard never takes the gate or drains the paged dirty bitmap;
  the write watch reads the cards (`Guest::fold_cards`). A second
  executor's view is aliased into its own window at every refresh, and
  a copy-on-write restore into the runtime's (on macOS the file mapping
  itself, on Linux a memfd copy of it), so both run natively. A runtime
  without bit 16 in
  `FEATURES` refuses the module as unknown; a module without it runs the
  paged model unchanged.

#### Opt-in flat RAM and first-write faults

This is the span image (`H2_FLAT_SPAN` in `h2fastmem.h`), kept for the M0
measurement of docs/runtime/contract-thin-transfers-flat-ram.md. On macOS
or x86-64 Linux, set `H2_EMIT_FLAT_RAM=1` for the image build and leave it
set for both executions. Rebuild the generated image once. Select the
backend at execution with `H2_FLAT_RAM=0` (ordinary page table) or
`H2_FLAT_RAM=1` (flat). Both settings then produce the same image stamp.
With flat RAM enabled, `H2_FLAT_WRITE_WATCH=0` keeps every watched store
on the software dirty barrier.

Each Guest reserves a guarded 4 GiB virtual window on hosts with 4 KiB pages.
The OS picks a stable base per live RAM backing. macOS maps shared aliases
of that backing with Mach VM. Linux uses a memfd for the opted-in physical
allocation. Bit 31 of the legacy `watching` word advertises a view appended
after the 2080-byte v1 prefix on 64-bit hosts. Bit 0 retains its meaning.
A page in the original window has bit 3 in its page-table permissions.
The low three permission bits retain their ABI meaning. An image first
checks the capability under the gate before reading the suffix.

On a 16 KiB host, contiguous guest RAM mappings can have four different
4 KiB offsets between guest VA and physical RAM. The runtime reserves
four guarded 4 GiB windows (16 GiB of virtual address space plus guards,
all sharing the same physical RAM). A reservation failure falls back to
the original window. The byte address in each window is its fixed base
plus guest VA. Bits 4–5 of the page entry select a shifted base (1–3)
when bit 3 is clear. Old images fall back on these entries, and old
runtimes never set the new bits. On a protection change or remap each
overlapping host page is rebuilt, including its unchanged guest neighbors.
Two fragments needing different physical host pages in the same window
slot can compete. Only entries matching the installed backing use that VA. The emitter can check one span for multiple accesses derived
from the same unchanged register and constant displacements. That span must
fit in one guest page with all requested permissions. Each access executes
and charges in IR order. Selectors, changes to the base, calls, atomics,
conditionals, REP and faulting intrinsics end a group. A rejected group
executes each original access, including any MMIO and precise faults.
Compiler memory barriers order accesses through different aliases.

While a write watch is active, eligible generated stores use a protected
shared alias of **physical** RAM. Even a full, permitted guest page
without a VA window can use this mirror. On a 4 KiB host this takes one 64 MiB
virtual window. On a 16 KiB host it takes four. Physical page `p` is
written through window `p % 4`, so opening a 16 KiB host page admits
writes to exactly one guest subpage through that window. All guest VAs for
that physical page choose the same window. Only watched pages awaiting a
write need protection. Their first store faults, opens
the host page with `mprotect`, records the physical page, and retries.
Same-value writes count. If a physical page faults in two separate watch
epochs, it stays writable and subsequent stores use the ordinary physical
dirty bit until the mirror is retired. Every subscriber can continue to
drain independently. Bit 30 advertises a further descriptor containing
the cold-store mirror and a bitmap of software-tracked pages. Once any
page switches, the runtime clears the original store pointer so older
images also use the software barrier.

The opt-in runtime installs a process-wide SIGBUS handler on macOS or
SIGSEGV handler on Linux when it first creates a protected store view.
It inspects the saved data-write exception and the fault address, and
forwards unowned faults to the prior disposition. Darwin supplies the fault
address in SIGBUS signal info. [XNU signal delivery on arm64](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/dev/arm/unix_signal.c).
The handler stays
installed for the process lifetime. Hosts that manage these signals
can select the software dirty barrier. Mapping or watch setup failure
retains the existing generated accessors for affected accesses.

The next Rust memory guard publishes first writes before exposing Guest.
After a drain or a subscription change it re-protects open pages for
which an interested subscriber still needs a mark. Contiguous pages of
the same window share a protection call. Host writes, REP chunks and
atomics keep their existing physical write notifications. Installing a
census trap suspends flat accesses. Mapping changes refresh affected host
pages under the same gate. Guest replacement and COW refresh retire the
old window. A file-backed COW restore retires the store mirror as well.
Private file mappings and snapshot executor views use the canonical page-table
pointer for both loads and stores. Restores report all watched RAM dirty.

Set `H2_FLAT_STATS=1` at execution for process totals on stderr at normal
exit. `faults` counts owned protection faults, and `retries` counts those
successfully reopened for instruction retry. `pages-armed` counts host-page
slots protected, including initial arms. `re-protects` counts slots armed
again after a fault. A coalesced system call can arm several slots.
`software-pages` counts physical pages promoted across all mirror lifetimes.

To count accesses in one generated owner, set `H2_FLAT_STATS_OWNER` to
its hexadecimal entry address at image build. At module unload the image
prints attempted guest loads/stores, flat copies, bulk MOVS accesses, and
the remaining checked accesses. These are executions, including cold gate
retries; rejected span probes do not count. Each successful bulk MOVS
iteration counts one read and one write. Atomic helpers and HLE traffic
are outside this denominator. The counter is off by default. Use the
ordinary image for timing.

### 1.2 Atomics: `h2abi_v1_atomic_rmw`, `h2abi_v1_xchg`, `h2abi_v1_cmpxchg` (existing)

Every supported LOCK-prefixed instruction (all but `lock adc`/`lock sbb`,
which stop as unsupported, and `lock cmpxchg8b`, which is not lowered), and
every `xchg` with memory, is exactly one call to one of these. Nothing brackets them and no lock is held between
calls. A handler may return, fault or stop at any point without leaving
anything open. The generated sequence for one instruction is:

1. Compute the address and the operand in locals (pure code, no guest
   access).
2. Store the GPR locals, EFLAGS (`| 2`) and the defined mask into
   `CpuAbi` (`H2_SYNC_OUT`). A register the handler never writes has no
   local (its value is in `CpuAbi` already; §4, "Register homes").
3. Call the accessor with `out` pointing at a local `uint32_t` (never into
   `CpuAbi`, and never into the context).
4. If the status is non-zero, return `FAULT` with that event id and `eip` =
   the instruction's PC. The epilogue stores the locals again. They are
   unchanged, so `CpuAbi` is what it was before the call.
5. Otherwise reload the GPR locals, EFLAGS and the defined mask from
   `CpuAbi` (`H2_SYNC_IN`). For `xadd` and `xchg`, merge `out` into the source
   register's slice (AL..BH/AX../EAX..).

What the runtime must provide (all of it is in `h2abi.h` and `atomic.rs`
today):

| IR operation | call | tag | the runtime must |
|---|---|---|---|
| `lock add/sub/and/or/xor` | `atomic_rmw` | 1, 3, 5, 6, 7 | store the result and set the six status flags (logic ops: CF = OF = 0, AF undefined) |
| `lock inc/dec` | `atomic_rmw` | 8, 9 | as add/sub 1, with CF and its defined bit preserved |
| `lock neg/not` | `atomic_rmw` | 10, 11 | neg: flags of 0 - x, CF = (x != 0); not: no flag change |
| `lock bts/btr/btc` | `atomic_rmw` | 12, 13, 14 | width 2 or 4 bytes; bit `operand mod (width * 8)`; the address is already displaced for a register offset; CF = the old bit; OF/SF/AF/PF undefined; ZF preserved |
| `lock xadd` | `atomic_rmw` | 1 (ADD) | as add; `out` = the old value |
| `xchg mem, reg` (with or without `lock`) | `xchg` | none | store `value`; `out` = the old value; no flag change |
| `lock cmpxchg` | `cmpxchg` | none | compare AL/AX/EAX (by width) with memory; equal: store `replacement`; otherwise load the accumulator slice from memory; flags of `acc - mem` |

The generated code relies on these semantics:

- The whole span is validated before anything changes (write permission
  included), and memory and the `CpuAbi` changes are committed together
  under the runtime's memory lock, or not at all. `out` is written after the
  lock is released; that is safe because it is a local of the calling
  handler, disjoint from guest memory and from `CpuAbi`. On a fault,
  memory, `CpuAbi` and `out` are untouched.
- The accessor may read any GPR, EFLAGS and the defined mask, and change
  only what the table says. Undefined flags are stored as 0 with their
  defined bit cleared, the same rule as the IR ("undefined flags store 0").
- Widths are 1, 2 or 4 bytes. The bit operations are never emitted with
  width 1.
- The tags used are 1, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13 and 14. The lifter
  does not emit `lock adc` or `lock sbb` (tags 2 and 4). They are absent
  from the retail image, and the runtime's rule for them (all six status
  flags undefined when CF is undefined) is one the IR cannot express, so
  they stop as unsupported instead. `cmpxchg8b` is not lowered.
- A lock is required against other guest threads. A generated thread only
  ever holds it inside one accessor call, so it cannot deadlock against
  `h2abi_v1_read` and `h2abi_v1_write`.

The emitter's test host (`crates/recompiler/emit/src/host.rs`) emulates these three
accessors after this table and the runtime's `atomic.rs`. It reports an
unmapped operand as a read fault where the runtime reports a write-access
check. That affects only the event's detail.

### 1.3 `h2shim_v1_event` (**new**, runtime exports)

```c
uint32_t h2shim_v1_event(ExecCtxOpaque *ctx, uint32_t pc, uint32_t saved_eip,
                         uint32_t code, uint32_t arg);
```

This records a non-memory guest exception or a stop, and returns its event
id (non-zero). Generated code returns `FAULT`/`ENTRY` (exceptions) or
`STOP`/`ENTRY` (stops) with that id. `cpu->eip` is `pc` in both cases.
`saved_eip` is the EIP the exception reports to the guest: `pc` for
faults, and the next instruction for the trap-style ones.

| code | name | kind | `arg` | `saved_eip` |
|---:|---|---|---|---|
| 1 | `H2SHIM_DIVIDE_ERROR` | fault (#DE) | 0 | pc |
| 2 | `H2SHIM_BREAKPOINT` | trap (#BP: `int3`, `int 3`) | 0 | next |
| 3 | `H2SHIM_INVALID_OPCODE` | fault (#UD, `ud2`) | 0 | pc |
| 4 | `H2SHIM_INTERRUPT` | trap (`int n`, n != 3) | vector | next |
| 5 | `H2SHIM_OVERFLOW` | trap (`into`) | 0 | next |
| 6 | `H2SHIM_BOUND_RANGE` | fault (#BR) | 0 | pc |
| 7 | `H2SHIM_GENERAL_PROTECTION` | fault (#GP: misaligned 16-byte SSE, `ldmxcsr` with a reserved bit or DAZ) | 0 | pc |
| 8 | `H2SHIM_HALT` | stop (`hlt`) | 0 | pc |
| 9 | `H2SHIM_BAD_ENTRY` | stop: handler entered with a start selector it does not accept | the selector | the selector |
| 10 | `H2SHIM_UNKNOWN_TARGET` | stop: a switch loaded a target outside its validated cases | the target | pc |
| 11 | `H2SHIM_DESCENT_ERROR` | stop: analysis could not follow control past pc | 0 | pc |
| 12 | `H2SHIM_UNMODELLED` | stop: `popfd` would change TF/IF/IOPL/NT | 0 | pc |
| 13 | `H2SHIM_SIMD_EXCEPTION` | fault (#XM): an SSE floating-point exception whose MXCSR mask bit is clear | 0 | pc |
| 14 | `H2SHIM_FP_ERROR` | fault (#MF, vector 16): a waiting x87 instruction, an MMX instruction or `emms` found an unmasked x87 exception pending (status word ES) | the status word | pc |

Code 13 leaves MXCSR with the exception's flag bits set (the guest's
handler reads them) and the instruction's destination unwritten; every other
register is as before the instruction. Hardware raises `#XM` (vector 19)
when CR4.OSXMMEXCPT is set and `#UD` when it is clear; which one the guest
sees is the runtime's choice, as the kernel's CR4 setting is not modelled.

Code 14 changes nothing: the instruction at `pc` is the waiting one that
found the exception pending, not the one that raised it, whose address is
still in the x87 instruction pointer (FIP). `arg` is the status word, which
still holds the exception flags, ES and B; the runtime decodes an `arg`
above 0xFFFF as an unknown event. Every MMX instruction makes the check
first (`h2i_x87_wait`, before any access); `emms` makes it itself. See
docs/recompiler/x87/float-abi.md §2.2 for the x87 helpers' side.

The runtime may map these onto its own `Event` variants. A runtime that
injects guest exceptions (SEH dispatch, the debugger) needs `saved_eip`.

### 1.4 `h2shim_v1_unsupported` (**new**, runtime exports)

```c
uint32_t h2shim_v1_unsupported(ExecCtxOpaque *ctx, uint32_t pc,
                               const char *mnemonic, const char *detail);
```

An instruction the lifter does not implement. This records a diagnostic and
returns its event id. Generated code then returns `STOP`/`ENTRY` with
`cpu->eip = pc`. The strings are static, NUL-terminated ASCII owned by the
module. Copy them if they are kept beyond the call. `detail` starts with
the ISA class (`integer:`, `x87:`, `sse:`, `mmx:`).

### 1.5 `h2shim_v1_rdtsc` (**new**, runtime exports)

```c
uint64_t h2shim_v1_rdtsc(ExecCtxOpaque *ctx, uint32_t pc);
```

`rdtsc` at `pc`: the guest's time-stamp counter, which generated code splits
into EDX:EAX. It cannot fail and records no event. The runtime keeps one
counter for every thread (the Xbox has one CPU), in `crates/runtime/runtime/src/tsc.rs`:

- It counts at the Xbox CPU's clock, `runtime::tsc::TSC_HZ` = 733,333,333 Hz
  (a 733 MHz Pentium III: a 133⅓ MHz bus times 5.5). That constant is the only
  definition of the frequency.
- It follows guest time: an embedder installs a clock with
  `Runtime::set_guest_clock` (100 ns ticks; the kernel installs its logical
  clock, the one `KeQueryPerformanceCounter` reads), and the counter is that
  time in cycles.
- Every read is at least `TSC_MIN_STEP` (64) cycles past the one before, so
  a guest spinning on the counter while logical time stands still still gets
  out. With no clock installed the step is all it does.

The emitter's test host and the IR interpreter count reads instead (each read
returns the counter and adds one), so differential tests are exact.

#### Optional access accounting (`H2_ACCESS_COUNT`, module feature 1)

On in `h2 build`/`h2 emit` unless `H2_ACCESS_COUNT=0`; by default it carries the block clock (below), and `H2_ACCESS_COUNT=access` builds the access clock this section describes. With it, a handler counts its own guest accesses instead of
having each accessor charge one: a local `h2acc`, incremented before every
attempted load or store (the faulting one included), inline or not. The
accesses go through `h2abi_v1_read_counted` and `h2abi_v1_write_counted`,
which behave exactly as `h2abi_v1_read`/`write` but charge nothing, and the
inline RAM path skips its own count. `h2abi_v1_charge(ctx, n)` spends `n`
accesses as `n` charged accessors would have (SLICE on the preempt word when
the budget runs out), and `h2abi_v1_budget(ctx)` is the number left before
that happens (`UINT64_MAX` when unarmed). Both first settle any count the
inline RAM view holds. A handler charges its count:

- at the shared epilogue, so on every way out, faults and preemption included;
- before an atomic helper, which charges its own access, and before `rdtsc`.

A handler with polls reads the budget once on entry, and a poll also leaves
once `h2acc` reaches it, so a loop gives up its slice at the same safe point
as with charged accessors. With accounting a REP string instruction polls
too, after each iteration with more to come, leaving with `JUMP`/`RESUME` to
its own PC (already a resume, §4) and ESI/EDI/ECX as they are: an interrupted
string instruction. At least one iteration runs per handler call. This is
the only place accounting changes where a run can stop; totals, final state
and every other stop are the same.

Accounting is independent of lazy flags (crates/recompiler/opt). A poll, REP poll or
fault leaves through the shared epilogue, which materialises the pending
flags and then charges the count (`h2abi_v1_exit`, after the spill); neither step reads what the
other writes. Nothing is pending at a REP poll: a `Repeat` settles every flag
before its loop, and its body's flag writes are never lazy or removed.

Helpers called from generated code (atomics, HLE, x87) keep charging their
own accesses. The module declares the scheme in `H2GenModule.features`
(`H2GEN_FEATURE_ACCOUNTING`, §2); the runtime refuses unknown feature bits,
so a module is never run by a runtime that would charge twice or not at all.
A bridge forwards the four functions; the test bridge's legacy install fills
them with the charged accessors, a no-op charge and an unlimited budget.

#### The block clock (`H2_ACCESS_COUNT` unset or `block`, module feature 64)

The default. A module built with the block clock (it also has feature 1) uses all of
the above, but `h2acc` counts the plan's block costs instead of accesses
(`crates/recompiler/emit/src/clock.rs`): the guest instructions of the
function's entry block when the handler is entered with the entry as its
selector (nothing when the entry is a loop header, whose trip charge
covers it), and of a loop header's block on each trip that runs the
header, after its poll. An access, and a REP bulk copy, add nothing. The runtime
charges `preempt::HLE_COST` for each Rust handler it invokes. Atomics
charge as before. A handler cut into parts charges the entry only at the
function entry's selector, never at a cut-in. The runtime refuses the bit
without feature 1, and a module whose clock differs from one already registered
(docs/runtime/block-clock-imprecise-faults.md).

A counting module with `H2_FASTMEM` makes no call to charge when the handler has a view: a
charge adds the count to the view's own (`accesses`), raising SLICE on the
preempt word when the sum reaches the view's `budget`, exactly as the
inline RAM path's own count does without accounting; the budget is
`budget - accesses` (all ones when `budget` is all ones or reached); and the
exit spends the handler's count the same way and calls nothing. This relies
on what the runtime already guarantees: every Rust helper settles the
view's count before it charges or looks at the slice, acquire settles it,
and the runtime settles it after every native handler it invokes
(`ffi::call_native`), before the runner's safe point. Without a view each
step is the call it replaces. The one visible difference is diagnostic: the
profile's `fast_memory_accesses` then counts the handler's settled accesses
too.

### 1.6 Optional profiling extension

`H2_PERF=1` adds `void h2abi_v1_profile(ExecCtxOpaque *, uint64_t loop_polls,
uint64_t x87_helpers)`. Each handler accumulates local counters and sends them
once at its shared exit. A host bridge forwards this to `runtime::ffi`.
Without that build flag, generated objects require no extension symbol and
perform no profiling work. ABI layouts are unchanged. See
[performance](../../../docs/recompiler/emit/guest-memory.md).

### 1.7 Nothing else

Handlers call no other runtime symbol (but §1.1's accounting extension). The other things they read
through the context pointer are the preempt word (§4, "Loop safe points") and, in a module with
direct calls, the direct-call block (§4, "Direct calls"), which they also write. x87, MMX and MXCSR state are read
and written directly in `CpuAbi` by `static inline` helpers in `h2gen.h`,
and SSE floating point by the `h2s_*` functions of `h2simd.h` (copied next
to `h2gen.h`, which includes it). Those helpers mirror
`ir::interp::intrinsic` (all but `ReadTsc`, which is §1.5) and need no
runtime support. `cpuid` is constant IR (`lift::lower::XBOX_CPUID`), and
`cli`, `sti` and `wbinvd` lower to nothing. The flat segment model is constant
IR too: `mov r/m, cs` stores selector 8, a far `jmp 0008:target` is a direct
jump, and `sgdt` stores the model GDT limit and base
(`lift::lower::XBOX_GDT`; the base is the mapped, read-only synthetic kernel
PE header, so no GDT is backed. Only the XAPI GDT helper at 0x2d6434 would
notice, and both its callers are bypassed under the HLE: 0x2d1e62 because the
last section is .rdata rather than INIT, 0x2d610c because the saved descriptor
is zero). The 16-bit `sgdt` is not lowered. Port I/O (`in`/`out`) is not lowered: it stops as unsupported. The
three sites are the D3D GPIO guards in `docs/graphics/d3d.md`.

MMX registers live in `X87Abi.st`, in physical order: `mmN` is `st[N]`
bytes 0-7, and an MMX write sets bytes 8-9 to 0xFFFF. Every MMX instruction
sets TOP (status bits 11-13) to 0 and the tag word to 0 (all valid); `emms`
sets the tag word to 0xFFFF. The runtime needs nothing for this, but a
debugger or an x87 implementation reading `X87Abi` sees these values.

## 2. Symbols a generated module exports

| symbol | type | meaning |
|---|---|---|
| `h2fn_XXXXXXXX` | `TransferAbi (CpuAbi *, ExecCtxOpaque *, uint32_t start)` | one handler per owner function, named by its entry VA |
| `h2gen_abi_version_<stem>` | `uint32_t (void)` | one per object file (`H2_DEFINE_GENERATED_ABI_NAMED`); every `H2GenEntry` points at the probe of the object that defines its handler |
| `h2gen_module_abi_version` | `uint32_t (void)` | the registration object's own probe |
| `h2gen_module` | `const H2GenModule` | the tables below |

A long handler may be emitted as static parts behind its `h2fn_` symbol
(`emit::c::Split`, "Handler parts" in `h2gen.h`). The parts pass control
among themselves inside that symbol's call; the runtime sees one handler,
and the parts' internal transfer kind (`H2_PART`) never reaches it.

On Windows (`H2_EMIT_TARGET=windows`) the DLL exports only symbols marked `H2_EXPORT` (h2abi.h): `h2gen_module`, `h2gen_module_abi_version` and the bridges' install functions. A macOS dylib exports every global, and `H2_EXPORT` is empty there.

```c
typedef struct H2GenEntry  { uint32_t addr, kind; H2Handler fn; uint32_t (*abi_version)(void); } H2GenEntry;
typedef struct H2GenResume { uint32_t pc, owner, start; } H2GenResume;
typedef struct H2GenModule {
    uint32_t abi_version, entry_count, resume_count, features;
    const H2GenEntry *entries;    /* entry_count rows, then a zero row */
    const H2GenResume *resumes;   /* resume_count rows, then a zero row */
    /* H2GEN_FEATURE_ENTRY_TABLE only: */
    const uint16_t *pcmap;        /* text_hi - text_lo entry indices, or NULL */
    uint32_t text_lo, text_hi;
    /* H2GEN_FEATURE_FLAT_RAM only: */
    const void *fix_start, *fix_end; /* the fixup rows, or both NULL */
    uint32_t fix_format, fix_pad;    /* 0: Relative32; 0 */
} H2GenModule;
```

- `H2GenEntry.kind` 0 is a function entry. 1 is an address-taken interior
  label of the same handler (its own selector). Each `addr` appears once.
- `H2GenResume` says a return to `pc` resumes the handler of function
  `owner` (an `H2GenEntry` of kind 0) with selector `start` (today always
  `pc`). Each `pc` appears once. A `pc` can also be a function entry: a
  continuation that is another function's first instruction (A calls,
  and B starts right after the call). It is then registered as a resume of
  B, and B's entry row stays as it is.
- Every loop header is also a resume of its owner (§4, "Loop safe
  points"), with `start` = the header.
- `features` is a bit set of optional schemes the module's handlers use:
  `H2GEN_FEATURE_ACCOUNTING` (1, §1.1), `H2GEN_FEATURE_DIRECT_CALLS` (2,
  §4 "Direct calls"), `H2GEN_FEATURE_DIRECT_VIEW` (4, a lent view, same
  section), `H2GEN_FEATURE_ENTRY_TABLE` (8, below),
  `H2GEN_FEATURE_FLAT_RAM` (16, §1.1 "Flat RAM"; needs the entry table),
  `H2GEN_FEATURE_HOST_CALLS` (32, host calls in place, §4 "Direct calls";
  on every direct-call module), `H2GEN_FEATURE_BLOCK_CLOCK` (64, §1.5 "The
  block clock"), `H2GEN_FEATURE_IMPRECISE_FAULTS` (128: a memory fault's
  exit leaves EFLAGS and its defined mask inexact; registers and EIP stay
  exact; docs/runtime/block-clock-imprecise-faults.md),
  `H2GEN_FEATURE_SSE_FLAGS_UNREAD` (256: native SSE arithmetic does not
  compute MXCSR's PE, which no live guest code reads) and
  `H2GEN_FEATURE_X87_FLAGS_UNREAD` (512: native x87 arithmetic and `fsqrt`
  do not compute PE and C1; both docs/recompiler/emit/fp-unread-flags.md; one
  dispatch refuses modules that differ in them,
  `RegistrationError::MixedFpFlags`), or 0. It was `reserved`, always 0.
- **The entry table** (feature 8, on every module `h2gen.h` builds). The
  entry rows are sorted by address, and row `r` has entry index `r + 1`;
  0 is no entry, so a module has at most 65,535 rows. `pcmap` holds, for
  each byte of `[text_lo, text_hi)`, the index of the entry at exactly
  that address, or 0; the emitter writes it as designated initialisers of
  the entries alone (`h2gen_registry.c`). A static direct call names its
  callee's index as a constant; an indirect one looks it up in `pcmap`.
  The module's loop polls and `h2_fast_movs` mask the preempt word's
  `IRQ_QUEUED` bit (§4, "Loop safe points"). A struct without the feature
  ends at `resumes`; the runtime reads `pcmap`, `text_lo` and `text_hi`
  only with it, and the fixup fields only with feature 16.

## 3. Registration adapter (**new**)

`Dispatch::register_generated_module` reads a module's tables on top of
`register_generated_object` and `register_resume`:

```rust
unsafe fn Dispatch::register_generated_module(&mut self, module: &H2GenModule,
    module_version: GeneratedAbiVersion) -> Result<RegisteredModule, RegistrationError>;
```

Its semantics:

1. Call `module_version()` and check `module.abi_version` against
   `H2_ABI_VERSION`. Reject the module on mismatch, and on a `features`
   bit the runtime does not know (`RegistrationError::UnknownFeatures`).
2. For each entry row, in table order:
   `register_generated_object(row.addr, row.abi_version, row.fn)`. Per-row
   probes matter because a module's objects can be rebuilt separately.
   Kind 0 and kind 1 rows register the same way: entry dispatch calls the
   handler with `start = addr`, which the handler accepts.
3. Then, for each resume row, `register_resume(row.pc, row.owner,
   row.start)`. Every `owner` is a kind-0 row registered in step 2.
4. On error, report the row and register nothing from the module. The
   runtime's implementation is all-or-nothing. Duplicates are a generator
   bug. Every resume `owner` is a kind-0 row of the same module, and the
   emitter never produces anything else.
5. With `H2GEN_FEATURE_ENTRY_TABLE`: at most 65,535 rows, and `pcmap`
   non-zero exactly at the rows' addresses in its range, each holding its
   row's index (`RegistrationError::EntryTable` otherwise; a row outside
   the range is allowed, and calls to it take the runner). One such module
   per dispatch (`SecondEntryTable`). The rows become the dispatch's entry
   table, from which the runtime keeps `live` (§4, "Direct calls"), and the
   runtime turns `Runtime::enable_leave_word` on. A module with
   `H2GEN_FEATURE_DIRECT_CALLS` and no entry table, an image built before
   it, is refused (`DirectCallsWithoutEntryTable`): rebuild it.
6. A module with `H2GEN_FEATURE_DIRECT_CALLS` and without
   `H2GEN_FEATURE_HOST_CALLS` reads the direct-call block at other offsets
   and is refused (`DirectCallsWithoutHostCalls`): rebuild it.

## 4. How the runtime drives handlers

- **Entry.** `handler(cpu, ctx, start)`, where `start` is an entry address
  (dispatch) or a resume's `start` (return). Any other selector gives a
  `BAD_ENTRY` stop. The handler loads the GPRs and EFLAGS it keeps in
  locals from `CpuAbi` on entry. It does not trust `cpu->eip`.
- **Register homes.** A handler keeps in C locals only the registers it
  can write (`emit::c::homes`; EFLAGS with its defined mask counts as one,
  kept when any flag is read or written). Every other register is read
  from `CpuAbi` where it is used and is never loaded, spilled or reloaded:
  nothing in the handler assigns it, so `CpuAbi` holds its value at every
  point, including after a direct callee or an atomic changes it there. A
  direct call or tail jump spills only the locals that may differ from
  `CpuAbi` at that point (`emit::c::dirty_at_exits`: assigned since entry,
  the last inline return or the last atomic). Nothing outside the handler
  sees a difference: at every exit `CpuAbi` is as below.
- **Exit.** Every return leaves `CpuAbi` canonical: GPRs, `eflags | 2`, the
  defined mask, and `eip` = the transfer target (or the faulting PC). A
  handler that never touches EFLAGS still sets its bit 1.
  Transfers:
  - `CALL`/`ENTRY`: target = callee, `resume_pc` = continuation. The return
    address is already pushed.
  - `JUMP`/`ENTRY`: a computed jump, a tail jump, a branch side, a
    fall-through or a switch case that lands on another function's entry,
    and any `jmp [kernel slot]`.
  - `RETURN`/`RETURN_TARGET`: the target is the popped address. ESP already
    includes `ret n`.
  - `FAULT`/`ENTRY` or `STOP`/`ENTRY`: `event_id` is non-zero and was
    returned by an import above.
- **Returns resolve through resumes.** The generated module registers every
  continuation the guest can return to, including ones that are another
  function's entry (§2). A return must consult the resume table before
  entry dispatch, so an override of that function does not run in place of
  the caller's continuation. The runtime's current `RETURN_TARGET` order
  (resume, then entry) satisfies this. The emitter's test host has no entry
  fallback for returns at all, so its tests show every guest return in them
  lands on a registered resume.
- **REP string instructions.** A handler may run a whole `rep` loop in one
  call. If an iteration faults, ESI/EDI/ECX hold the completed iterations'
  progress, EFLAGS and the defined mask are as they were before the
  instruction, and `eip` is the instruction. Restarting at `eip` continues
  (next item). With access accounting a `rep` loop can also give up its
  slice part-way, the same way (§1.1).
- **Restarting after a fault.** Every REP-prefixed instruction's PC is
  registered as a resume of its owner (`H2GenResume`, `start` = the PC),
  even mid-block. To continue at a FAULT's `eip` (SEH
  `EXCEPTION_CONTINUE_EXECUTION`, a fixed-up access), the runtime resolves
  that PC through the resume table, then entry dispatch, as for a return.
  REP instructions are the only ones registered for restarting, because
  they are the only ones whose fault leaves architectural progress that
  must be continued. Any other faulting instruction can be restarted only
  if its PC happens to be a selector for another reason: a function entry,
  an interior entry or a call continuation (what `plan()` registers). A
  block start alone is not a selector. Otherwise the restart finds no
  selector and must be reported as a stop. The runtime does not restart
  on its own: its runner returns the FAULT to the caller, and continuing
  at the faulting PC (SEH `EXCEPTION_CONTINUE_EXECUTION`) is future work
  that would use this lookup. The Xbox has no demand paging of committed
  game memory, so the remaining case is an SEH handler that resumes at the
  faulting instruction. If that turns out to matter, the planned extension
  is on demand: a list of PCs (from a run's fault log) that the emitter
  registers as extra resumes, not a selector for every memory access.
- **Loop safe points** (**new**). A loop that calls nothing never returns
  to the runner, so the runner's own safe point (every transfer) cannot
  stop it, and a guest spin-wait on another thread would hang the
  cooperative scheduler. Generated code therefore polls at every loop
  header (`crates/recompiler/emit/src/backedge.rs` finds them: the targets of the
  retreating edges of a DFS over local edges, so every cycle has one):
  - The object behind `ExecCtxOpaque *` starts with a `const uint32_t *`,
    the preempt word, fixed for the context's lifetime. A handler that has
    loops reads it once on entry (`H2_PREEMPT_LOCALS`). Each arrival at a
    header is one relaxed load of the word and a branch (`H2_LOOP_POLL`;
    clang rotates it onto the back-edge).
  - While the word is non-zero, arriving at the header returns
    `JUMP`/`RESUME` with `target_pc` = `eip` = the header, state canonical
    as at the top of the header. Nothing of the header has run.
  - The header is registered as a resume of the owner. Entering with that
    selector skips the poll, so every handler call makes at least one trip
    round the loop whatever the word says: a word that stays set slows a
    loop down but cannot stop it.
  - The runtime sets the word and reads it back at its safe point
    (`crates/runtime/runtime/src/preempt.rs`): that is where it delivers pending
    interrupts and where a time-sliced thread gives way. Resuming the
    `JUMP`/`RESUME` it returned continues the loop. A runtime that never
    sets the word sees no change at all; the test host's `Ctx` has the
    pointer first too.
  - Bit 16 (`IRQ_QUEUED`, `H2_IRQ_QUEUED` in `h2fastmem.h`) is not a wake
    reason, and a poll masks it out: the header leaves while the word has
    any other bit. Once `Runtime::enable_leave_word` is called the runtime
    keeps it set on every word exactly while the interrupt queue is
    non-empty, so the whole word says whether the runner's safe point
    would do anything (a direct call's quiet test, below). The runtime
    calls it when dispatch first has a module with the entry table (§2),
    whose polls all mask the bit; a loop that polled with `word != 0`
    would leave on every trip while an interrupt for another thread
    waits. A runtime without such a module never sets it.
  - No shim event code is used for this: the exit is an ordinary
    resumable transfer, so it records no event.
- **Direct calls** (**new**, `H2_DIRECT_CALLS`, module feature 2). A
  module built with the flag (on in `h2 build`/`h2 emit` unless
  `H2_DIRECT_CALLS=0`; a C define, so it is in the object cache key and the
  dylib stamp) may invoke another of its handlers itself instead of
  leaving with the transfer, where the runner would have done nothing but
  invoke it:
  - The object behind `ExecCtxOpaque *` has a second pointer after the
    preempt word's: the context's `H2Direct` block (h2gen.h,
    `runtime::direct`), or null, in which case no call is direct (the test
    host; `ExecCtx::enable_direct_calls(false)`). The block starts with
    the runtime's entry table `live` (null until the runtime has one), the
    module's `pcmap`, the runtime's host-call thunk and the module's text
    range. A runtime without the block refuses the module by its feature
    bit, and a direct-call module needs the entry table and host calls in
    place (§2, §3). The wasm tier's modules make static direct calls and
    tail jumps on the same block in its wasm32 layout, with no pcmap, view
    or host calls (`wasmgen_abi::direct`; docs/recompiler/wasmgen/wasm-tier.md,
    "Direct calls").
  - `live[i]` is the handler a call to entry index `i` may invoke, or 0.
    The runtime keeps it (`runtime::direct::Live`): a function entry's row
    handler while no enabled override takes its address and the address
    is lifted code (`Guest::guard_code`) with the execute bit; the
    host-call thunk while an enabled override takes it; 0 for an interior
    entry and for everything else. `edit_dispatch` rewrites the overridden
    elements before it returns, so an override registered, enabled,
    disabled or replaced (from any thread) sends calls of that entry to
    the thunk, or back to the handler, at once; a direct call never
    bypasses an override, and no call needs a runner dispatch first. The
    execute bit is read
    when the table is checked against the guest's code identity
    (`Guest::code_id`, which moves when a guard is added, when a
    whole-mapping `Guest::protect` touches lifted code, and when a
    snapshot or view layout is adopted), at the runner's next handler
    invocation after it moved; `map`, `unmap` and `protect_range` cannot
    take Execute from lifted code, so no call reads the page.
  - A static `call` or tail `jmp` to a function entry of the module calls
    what `live` holds for the callee's entry index (`H2_DCALL`, `H2_DJUMP`),
    through its linked symbol when that is what it holds. Indirect calls
    and jumps, and calls through a kernel import slot, look the evaluated
    target PC up in `pcmap` and use what `live` holds for that index; a
    target outside `[text_lo, text_hi)` uses the host-call thunk
    (`H2_ICALL`, `H2_IJUMP`). A static `call` to a target that is no
    function entry of the module (an override whose guest code the lift
    left out, an address outside the text) calls the host-call thunk
    (`H2_HCALL`), as the wasm tier's `direct_enter_host` does. Every call
    form requires a continuation
    selector in the calling handler. Lazy flags and the access count are
    settled before entering the target.
  - It is direct only if, at that moment: `live` holds a handler for the
    target (or the target is outside the text, or no function entry for
    `H2_HCALL`); `depth` is
    under `cap`; the whole preempt word, `IRQ_QUEUED` included, is 0 (so
    the runner's safe point would do nothing); and the block's `budget`
    (the runner's `max_transfers` left) is non-zero. Otherwise the handler
    leaves with the ordinary `CALL`/`JUMP`, exactly as without the flag.
  - The handler takes a transfer and a nesting level, records the frame
    (kind, target, continuation, ESP) at `frames[depth]`, spills its state
    to `CpuAbi` (x87 pointers too), sets `eip` = target and calls the
    callee's handler with start = target.
  - With `H2_FASTMEM` (and unless `H2_DIRECT_VIEW=0`; module feature 4)
    the caller first lends the callee its inline RAM view: it stores it in
    the block's last word, `view`, which every handler's entry takes and
    clears. A handler with a lent view does not call
    `h2abi_v1_fast_acquire`, and on its way out (epilogue or hand-up)
    calls `h2abi_v1_exit` only to charge a count of its own, never just to
    release. With view charging the lent view can already hold accesses
    counted by the caller. The safe-point check accounts for that count.
    The first Rust helper that observes the count, or the runtime after
    the outermost handler returns, settles it. Its budget is what acquire
    would have set again, so the slice runs out at the same access. The runtime
    clears `view` before it invokes any native handler itself, so a
    handler entered through the runner always acquires.
  - The callee's result continues inline only if it is `RETURN`/
    `RETURN_TARGET` to exactly the continuation, with no event, ESP above
    the return slot, and again a quiet safe point and a transfer left (the
    continuation is in the caller's own function: no page check). The
    handler takes one more transfer,
    drops the frame, reloads everything a fresh entry with that start would
    load and goes on from the continuation's label (`P_` for a loop header,
    as the runner's resume skips the poll). The runner would have resumed
    this same handler there: the continuation is its own registered resume.
  - Anything else (a fault, a stop, a return elsewhere or with ESP at or
    below its slot, a call or jump out, a preemption or interrupt now
    pending, the budget spent) is returned unchanged as this handler's own
    transfer, without running the epilogue: `CpuAbi` is as the callee left
    it. The runner then handles it at its safe point as it would have.
    A host that recovers from STOPs therefore does it in the runner, not by
    wrapping handlers: a wrapper is not the callee's handler, so no direct
    call would match it. `Dispatch::set_stop_recovery` installs a hook the
    runner calls with every STOP a generated handler returns, handed up or
    not, and the CPU as it is; the runner carries on with what it returns.
  - **Host calls in place** (module feature 32). The host-call thunk
    (`h2rt_thunk`, `runtime::direct`) has the handler signature and is
    called like any direct callee: after the quiet test, with its transfer
    taken and its frame recorded. It does for that transfer what the
    runner does after a safe point that found nothing to do
    (`runner::step`: continuation and kernel tokens, resolution, the
    execute check, the handler, stop recovery) and returns the handler's
    transfer. The caller treats it as any callee's: inline only on a plain
    return to its continuation with the word still zero, else a hand-up,
    so an HLE function that blocks, calls back into the guest with a
    continuation or raises a preemption reaches the runner as it would
    have. On entry it settles what the caller lent (the view's count, a
    lent hold on the RAM gate) and gives nothing back. Rust code under
    it sees the shadow stack the runner would have shown it: the frames
    not yet replayed are replayed on entry. On the way out it makes the
    callers' own test: if one will continue inline, the shadow stack is
    rewound and the frames stay in C for a later hand-up to replay;
    otherwise `depth` drops back to where it started replaying, so they
    are not replayed twice. A runner or handler nested under it
    (a callback, an override running its original) records direct frames
    above the caller's and replays and drops only those, so the cap still
    bounds the host stack. The transfers it and anything under it take
    are counted by the runner around the caller, as direct transfers.
  - A hand-up leaves `depth` where it is, so `frames[0..depth]` are the
    direct calls and jumps still live. After every invocation the runner
    takes back the budget left (direct transfers count in `transfers` and
    `direct_transfers`) and replays those frames into the shadow stack as
    it would have recorded them (`unwind`, `call`, `enter`), then zeroes
    `depth` (inside the host-call thunk: back to the thunk caller's
    depth). An event recorded while C is nested
    takes its backtrace with those frames on top. A call that returns
    inline leaves the shadow stack as it found it; the one difference is
    that the runner's `unwind` at that return is skipped, so a stale record
    (left by a longjmp-style ESP restore) goes at the next routed transfer
    whose ESP is above it rather than at this return.
  - Profile: `runner_safe_points` counts only the runner's; direct
    transfers pass none. `generated_batches` counts handler exits, one
    fewer per inline return.
  - A runner nested inside a handler (an override running a callback)
    restores the outer budget when it returns. Handlers invoked outside a
    runner see a budget of 0 and make no direct calls.
  - A generated handler never continues past a failed accessor (it leaves
    with that FAULT), so no latched `pending_fault` can be pending when a
    callee returns inline; `handler::execute` still checks it when the
    outermost handler returns.
- **Exclusivity.** Handler pointers are synchronous and do not retain
  `cpu` or `ctx`. One `CpuAbi` is used by one thread at a time. C never
  unwinds.

## 5. Build inputs

Objects are compiled with clang at `-std=c11 -fno-strict-aliasing
-fno-fast-math -ffp-contract=off` plus the profile flags, for
`arm64-apple-macos11` or `x86_64-apple-macos11`, and linked into the
module straight from the objects; no static library is written. `h2 emit` defaults to the host architecture; use
`--arch all` for both, or `--arch arm64` / `--arch x86_64` for one.
`--jobs N` selects clang parallelism (default: available cores). The profile is `-O1` with no debug info by default;
`H2_OPT` (`0`, `1`, `g`, `s`, `2`) picks the optimisation level and
`H2_DEBUG` (`none` by default, `lines` for `-gline-tables-only`, `full` for `-g`) the debug info; the boot stamp leaves it out. The
`H2_FASTMEM`, `H2_X87_NATIVE`, `H2_SSE_NATIVE` and `H2_DIRECT_CALLS`
switches are `-D` flags too (on unless `0`). The object
cache is keyed on the sources, `h2gen.h`, `h2simd.h`, `h2x87.h`, `h2abi.h`, the
flags, the target and the toolchain identity. Clang dependency preprocessing
also discovers every transitive include for each translation unit, including
system/SDK and include-environment headers. The key includes their contents.
Headers are hashed once per build; dependency discovery is repeated on cache
lookup so newly added include shadows are detected. This work is reported
in the cache stage. The expanded `clang -###` invocation and the contents of
explicit/default configuration files clang reports reading are keyed too;
response-file option expansion is included. This handles config edits under
unchanged environment paths. The toolchain identity covers the
compiler executable, which is `clang` resolved on `PATH` once and then
invoked by that path for every compile: its path, its symlink target and
its content (size and mtime if over 64 MiB). It also covers that
compiler's version and resource directory, the `xcrun` clang, the SDK
path and version, `xcode-select -p`, and the SDK/include environment
variables. A different compiler or SDK never reuses an object.

Objects live in `<out>/obj` unless `H2_OBJ_CACHE` names another
directory, which several checkouts can share: an object's name is
`{stem}.{arch}.{key}.o` with the content key above, and each compile
writes a per-process temporary that is renamed into place, so two builds
never see a partial object. Reusing an object refreshes its modification
time. Each build pins its objects in `<out>/pin/<arch>` (hard links, or
copies across file systems) and links the pins, so another checkout
pruning the shared cache can only cost a recompile. A
`libh2gen-<arch>.a` left by an older build is deleted.

`h2 emit` then deletes objects oldest first until the directory fits
the cap: `H2_OBJ_CACHE_MAX` (`20G`, `512M`, or bytes), 4 GiB when unset,
none for `off`. It never
deletes an object of the build that just ran, for either architecture,
even when those alone exceed the cap. The pins hold their objects' disk
space until the next build into the same `<out>`, so the space a shared
cache really uses can exceed the cap by the checkouts' current builds.

The CLI keeps an emission receipt under `<out>` (default `$TMPDIR/h2gen`).
A hit skips analysis, lifting and C emission only after checking the XBE,
package version, executable contents, and the contents and names of every
source and support header. Changing the executable invalidates this receipt
including when the package version is unchanged. ABI installation and the
object cache checks still run. `--no-emit-cache` or `H2_TRACE` forces the
front end to run again. See [BUILD-CACHE.md](../../../docs/recompiler/emit/build-cache.md).


The CLI serializes each complete output-directory transaction with
`<out>/.h2-emit.lock`, including receipt validation, source writes, ABI
installation, object/cache/pin work and final link/use. It rejects resolved
output/cache paths inside a git work tree unless `--allow-repo-output` is
explicitly supplied.

After taking the output lock, the CLI rejects every existing descendant
symlink in the output/cache trees, including directory, source/header, ABI,
pin, receipt, library and object aliases. This check applies even with
`--allow-repo-output`; the override changes only the repository-location
policy. The lock file itself is opened with `O_NOFOLLOW`.


Mutable files are published through new sibling inodes and atomic rename:
generated C, support/ABI headers, manifests, receipts, bridge sources and
native tool outputs never truncate an existing destination. This detaches
pre-existing hard links without changing the file at another link name.
Temporary paths are reserved with exclusive creation; unfinished output is
removed on failure. Cached objects keep their immutable hard links/pins,
and host dylibs retain their final install name after publication.
