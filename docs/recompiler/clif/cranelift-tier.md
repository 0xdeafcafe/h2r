# A Cranelift fast tier for the first build

Status: Partly built. `crates/recompiler/clif` lowers all integer, control-flow, memory, transfer, flag, atomic and REP constructs, and x87 and SSE through helper calls; its module is Cranelift objects only, linked by the platform's linker, so a fast build needs no C compiler. `boot::tier` runs it when asked (`fast`, or `bridge` with clang's module building in the background). Not built: direct calls, native floating point and hot swap (section 8).
Code: `crates/recompiler/clif/src/lib.rs` (`compile_shard`, `build_dylib`), `crates/recompiler/clif/src/cache.rs` (the object cache), `crates/recompiler/clif/src/lower.rs`, `crates/recompiler/clif/src/module.rs`, `crates/recompiler/emit/src/compile.rs` (`link_objects`), `crates/runtime/recomp/src/tier.rs`. Tests: `crates/recompiler/clif/tests/differential.rs`, `crates/recompiler/clif/tests/cache.rs`, `crates/runtime/recomp/tests/fast_tier.rs`.
Switch: `H2_TIER` and `--tier` (`fast`, `clang`, `auto`), `H2_CLIF_OPT`, `H2_CLIF_CACHE`, listed in [switches.md](../../runtime/switches.md).

The cold `h2 build` spends about eleven minutes in clang on 1,001 shards of
generated C ([notes/build-perf.md](../emit/notes/build-perf.md)); everything before clang takes
under two seconds when cached. The fast tier is a second backend that lowers
the same planned IR (`emit::Owner`) straight to machine code with
Cranelift, so a first build is ready in seconds. A start runs clang's
optimised build unless asked for the fast tier; with `bridge` it starts on
the fast tier and clang's build runs in the background for the next start.

## 1. What the fast tier is

- **Input**: exactly what the C emitter gets: `emit::plan` output, one
  `Owner` per function, after the same `opt` passes, with the same
  selectors, resumes, interior entries and loop headers. Planning stays in
  one place, so both tiers register the same addresses.
- **Output**: a host dylib with the same exports as clang's module:
  `h2gen_module`, `h2gen_module_abi_version`, the boot bridge's install
  functions and one `h2fn_<entry>` per owner with the C signature
  `TransferAbi h2fn(CpuAbi *, ExecCtxOpaque *, uint32_t start)`. Boot,
  the runtime's dispatch and the test host load it with no change.
- **Not in it**: no new runtime ABI, no new kind of handler. A Cranelift
  handler is an `H2Handler` like any other.

## 2. Where the code lives: objects linked into a dylib

Three options were weighed.

| | In-process JIT at game start | JIT, cached as a blob | Objects per shard, linked into a dylib |
|---|---|---|---|
| Start-up cost | compile all 18,647 functions every launch | custom loader, relocation, W^X, cache keys | `dlopen`, as today |
| New runtime code | JIT module lifetime, symbol resolution | a loader and its format | none |
| Debuggers, profilers, `perf` crate's symbol map | JIT maps needed | JIT maps needed | ordinary symbols |
| Windows/tvOS later | no JIT on tvOS (no W+X pages) | same | the same objects and link step |
| Cache | none | new | the existing per-object cache |

**Choice: `cranelift-object`, one object per shard, linked into a dylib
by the platform's linker.** The decisive points are tvOS (no runtime code
generation allowed), zero change to boot and the runtime, and that every
existing loader, test host, profiler and stamp check keeps working.
Start-up cost is the same as today's `dlopen`. The cost is the link (2.3 s
for 1,001 objects, less for fewer, larger shards).

Every object in the module is Cranelift's, so a fast build compiles no C
and needs no C compiler:

1. **Shards**: the handlers, sharded like the C (entry >> 12), each with
   its own `h2gen_abi_version_<stem>` probe.
2. **The registry** (`clif::module::registry`): `h2gen_module_abi_version`
   and `h2gen_module` with the entry and resume tables, the rows emit's C
   `registry` writes, as data with relocations to the handlers and probes,
   and no clock or call features (no accounting, no block clock, no direct
   calls; see section 5), with `H2GEN_FEATURE_IMPRECISE_FAULTS` when the
   passes ran with imprecise faults, as they do by default
   ([block-clock-imprecise-faults.md](../../runtime/block-clock-imprecise-faults.md);
   `clif::module::features`).
3. **The bridge** (`clif::module::bridge`): the import table
   `h2clif_imports`, hidden in the module, and the installers the hosts
   call to fill it. Every call a handler makes out of the module (the
   checked accessors, events, atomics, the x87 helpers, the SSE helper,
   `h2abi_v1_fast_acquire`)
   loads its target from a fixed slot of the table and calls it
   indirectly, so a shard has no undefined function symbols. The bridge
   exports boot's `h2boot_install_v3`, the test host's
   `h2bridge_install_v3` and `h2bridge_layout_v3`, and
   `h2x87bridge_install`, each with the C bridges' size and layout
   checks, so `load_module` and `emit::host::Generated::load` install a
   fast module exactly as a clang one. The fast tier's own helpers come
   through `h2clif_install_v1`, which both hosts call when a module
   exports it (`recomp::shim::clif_helpers`). An x87 slot left null
   answers `H2X87_UNMODELLED`, as the C bridge's forwarders do, and a
   helper never installed answers `H2SHIM_UNMODELLED`.

`emit::compile::link_objects` links them with the linker alone: `ld` on
the Apple targets (with `xcrun` asked once for the SDK, for `-lSystem`),
`ld.lld` or `ld` on Linux, `lld-link` on Windows with the exports listed.
A linker is still required; a C compiler is not.

### The object cache

A fast build takes a shard whose owners and code generator are unchanged
from the object cache instead of compiling it (`clif::cache`,
`clif::build_dylib_with`). The cache is clang's object directory
(`H2_OBJ_CACHE`, else `<out>/obj`), so worktrees and output directories
share it, and the cap (`H2_OBJ_CACHE_MAX`, 4 GiB unless set) prunes
both tiers' objects by least recent use after a fast build. `H2_CLIF_CACHE=off` compiles every shard.

An entry is `<stem>.clif-<arch>.<key>.o`. The key (`clif::cache::shard_key`)
hashes:

- the code generator: `CLIF_CODEGEN_SOURCE_HASH` (recomp's build.rs: the
  sources of ir, emit, x87, clif and simd, the `Cargo.lock` entries clif
  reaches and the rustc version) and the module ABI version;
- the ISA (`clif::cache::isa_identity`): its triple, the shared flags with
  `H2_CLIF_OPT`'s level, and the CPU features;
- the stem;
- every field of every owner in the shard, through their derived `Debug`.

The analyzer's, the lifter's and the IR passes' sources are not in the key:
what they produce is the owners, which it hashes in full. A change to the
lifter or a pass therefore recompiles only the shards whose owners it
changed, and a new output directory for an unchanged generator compiles
nothing.

Each worker writes its shard's object (a hard link to the entry, or a copy
across file systems) as soon as it has it, so the objects are never all in
memory at once. A cache that can't be written costs the next build a
compile, never this build its object. The build prints the compiled and
reused shard counts and the CPU spent keying.

`crates/recompiler/clif/tests/cache.rs` checks that a rebuild reuses every
shard and still matches the IR interpreter, that changing one owner
recompiles its shard alone, and that another generator reuses nothing.

## 3. Lowering

### 3.1 Function shape

One Cranelift function per owner, signature `(sret i64, i64 cpu, i64 ctx,
i32 start)` in the target's C convention. Cranelift passes a
`StructReturn` parameter in x8 on AArch64 and in the first integer
register on x86-64 System V, which is how C returns the 28-byte
`TransferAbi`, so the symbol is callable as an `H2Handler`.

- **Entry**: load the eight GPRs, EFLAGS and its defined mask from
  `CpuAbi` into Cranelift variables, then switch on `start` over the
  owner's selectors (`cranelift_frontend::Switch`); any other value stops
  with `H2SHIM_BAD_ENTRY`, as the C does.
- **Blocks**: one Cranelift block per IR block, split again at any
  selector inside a block (REP restart points). A loop header gets a poll
  block in front of it, and a selector for a header enters past the poll,
  like the C's `P_` labels.
- **Exit**: every way out jumps to one shared exit block with the
  transfer's kind, route, target, resume, event and EIP as block
  parameters. It spills the variables to `CpuAbi` (EFLAGS with bit 1 set),
  writes `cpu->eip`, stores the `TransferAbi` through the sret pointer and
  returns. One spill per handler, as `H2_EPILOGUE` has.

All eight registers are kept in variables (the shape the C had before
register homes): the loads of registers a handler never writes are dead after
Cranelift's SSA construction except at the spill, which writes back what
was read. Nothing else writes those `CpuAbi` fields while a handler runs
except the atomic accessors, around which the variables are spilled and
reloaded.

### 3.2 Values

| IR width | Cranelift type |
|---|---|
| W1 | `i8`, 0 or 1 |
| W8, W16, W32, W64 | `i8`, `i16`, `i32`, `i64` |
| W80, W128 | `i128` (W80 in the low 80 bits) |

Temps are instruction-local and single-assignment, so they map to
Cranelift values directly (a map per instruction, cleared at each one).
`Repeat` bodies redefine their temps per trip, which is the same thing
inside a Cranelift loop body block.

### 3.3 Integer operations

IR operations are total; Cranelift's are not, so each partial one is
guarded:

- `Shl`/`Shr`: `select(count >= width, 0, op)`, since Cranelift masks the
  count. `Sar`: the count is clamped to `width - 1` first.
- `Rol`/`Ror`: Cranelift's rotates already take the count modulo the
  width.
- `Udiv`/`Urem`/`Sdiv`/`Srem`: the divisor is replaced by 1 when zero (and
  for signed, the `MIN / -1` case by a negate), then the IR's defined
  results are selected: quotient 0 and remainder = dividend for a zero
  divisor; `MIN / -1` = `MIN`, `MIN % -1` = 0. Cranelift's division traps
  are never reachable. 128-bit division has no Cranelift lowering on
  AArch64; the lifter never produces it, and the backend refuses the
  function (it is then left to the slow path, section 6).
- `Parity`: `popcnt(low byte)` and the inverted low bit. `Ctz`/`Clz`:
  Cranelift's own, which give the width for zero, as the IR does.
- Compares are `icmp`, whose `i8` 0/1 result is a W1 value. Casts are
  `uextend`, `sextend`, `ireduce`, with W1 sign extension as a negate and
  narrowing to W1 or W80 as a mask.

### 3.4 Flags

The C keeps EFLAGS in one local and does a read-modify-write per flag.
Cranelift does better with **one variable per modelled flag and one per
defined bit** (seven of each, `i8`), plus the other EFLAGS bits and their
defined bits in two `i32` variables. A flag that is overwritten before it
is read is then a dead value and Cranelift removes the computation, which
is what the C's lazy flags (`emit::lazy`) work for. So `Stmt::LazyFlags`
is lowered **eagerly**: its formula's flags are computed in place and
written to the variables. That is exactly the IR's definition of the
statement; the dead ones fold away.

`ReadEflags` assembles the word from the variables, `WriteEflags` splits
its value under the mask, and the exit assembles EFLAGS and the defined
mask once. `FlagValue::Undefined` stores 0 and clears the defined bit, as
the IR requires.

### 3.5 Memory

A handler's entry calls `h2abi_v1_fast_acquire(ctx)` once, through the
import table's last slot (`clif::abi::FAST_SLOT`, which the bridge
installers copy from the bridge's `fast_acquire` field), for the
runtime's fast-memory view: the same `FastAccess` the clang tier's
`H2_FASTMEM` path gets ([guest-memory.md](../emit/guest-memory.md), "The
inline RAM path"). The view is null with fast memory off, in a
flat-RAM runtime, or in a host that lends none (the table's slot before
an installer fills it answers null).

Every guest load and store then runs the shared access recipe in place
(`lowering::fastmem::access` on the `NATIVE64` layout, translated by
`clif::recipe` from `clif::lower`'s `fast_host`;
[lowering.md](../lowering/lowering.md), "Guest memory"): its checks, the
gate taken from entirely clear, the access counted and a written page
marked dirty, then the width (1, 2, 4, 8, 10 or 16 bytes) loaded or stored
at the address it answers and the gate let go. The runner settles the
count after the handler returns (`ffi::call_native`). The handler takes
the gate per access, never across one.

A failed check goes to a cold block, through one that lets the gate go
once it is held, and calls the checked accessor:
`h2abi_v1_read(ctx, pc, addr, width, 1, buf)` with `buf` a stack slot, and
`h2abi_v1_write` likewise. A non-zero status is the event id; the handler
leaves through the exit with `FAULT`. `Segment::Fs` adds `cpu->fs_base`.
There is no access accounting: the fast path charges one per access, as
the helpers do.

`H2_FASTMEM=0` at the fast build, as at clang's, lowers every access to
the checked accessor and asks for no view (`clif::lower::fast_memory`,
`Shape::fast_memory`); the object cache's key includes it.

The offsets the recipe reads are `clif::abi::FAST_LAYOUT`
(`lowering::fastmem::Layout::NATIVE64`), which the runtime asserts equal
to its structures (`runtime::ffi::fast_layout`); `recomp::shim` asserts
that the boot bridge's `fast_acquire` is the field the installer copies.

### 3.6 Control flow and transfers

- Local branches, jumps, fall-through and switch cases are Cranelift
  jumps. A tail destination leaves with `JUMP`/`ENTRY`.
- `Switch` compares the loaded target against the validated cases
  (`Switch` again) and stops with `UNKNOWN_TARGET` otherwise.
- Calls leave with `CALL`/`ENTRY` and the continuation as resume PC;
  returns with `RETURN`/`RETURN_TARGET`; indirect jumps with
  `JUMP`/`ENTRY`. The runner dispatches all of them, so a Cranelift
  handler and a clang one can call each other freely: the only interface
  is the transfer, the entry table and the resume table.
- **Direct calls** (`H2_DCALL`) are not built: every call
  goes back to the runner. The module declares no
  `H2GEN_FEATURE_DIRECT_CALLS`, which the runtime already handles. The
  decision is shared ([lowering.md](../lowering/lowering.md), "Direct
  calls"): `lowering::direct::site` names the sites, and `enter` and
  `back` on `Layout::NATIVE64` with `Thunk::Callee` are the tests, ready
  to translate with `clif::recipe::Clif`. What is missing is the rest:
  emitting the entry table and pcmap (`H2GEN_FEATURE_ENTRY_TABLE`),
  declaring host calls in place (`H2GEN_FEATURE_HOST_CALLS`: call
  whatever `live` holds, and the block's `thunk` for an indirect target
  outside the text), a handler entering itself again at the
  continuation after `back`, and lending the view and gate down the call
  where each handler now takes its own. Its loop polls compare the whole preempt word,
  so the module must not set the entry-table bit until they mask
  `IRQ_QUEUED` (RUNTIME-CONTRACT.md section 4, "Loop safe points").
- **Loop safe points**: each loop header polls the context's preempt word
  (the first pointer in the context) with one load and leaves with
  `JUMP`/`RESUME` to the header when it is set, as `H2_LOOP_POLL` does.

### 3.7 Faults, stops and REP

Guest exceptions and stops call `h2shim_v1_event` (traps report the next
instruction as the saved EIP), unsupported instructions call
`h2shim_v1_unsupported` with the mnemonic and detail as constant strings
in the object. `Repeat` is a three-block loop (test ECX, body, decrement
and the REPE/REPNE test); the flag variables are saved before it and
restored on every exit from inside the body, matching the IR's contract
that a faulting `repe cmpsb` reports its starting flags. The C's bulk
`rep movs` copy is a fast-memory feature and is not used.

### 3.8 Atomics

As in the C: the pure prefix, then spill every variable, one call to
`h2abi_v1_atomic_rmw`, `xchg` or `cmpxchg` with the old value written to a
stack slot, leave with `FAULT` on failure, reload the variables, and merge
the old value into its register.

### 3.9 x87 and SSE

Both go through calls first, correct before fast:

- **x87**: one call per `X87Op` to the `h2x87_v1_*` helpers the bridge
  already exports (`crates/recompiler/x87`, the authority the native C path is
  checked against). Status handling follows the C macros: `MF` raises #MF
  with the status word, `UNMODELLED` stops with code 12, `SUPPRESS` skips
  the store or compare. FIP/FOP/FDP and the selectors are written to
  `X87Abi` directly at each `Mark`, so `X87Abi` is current at every helper
  call and every exit, which is what the C's locals-and-spill achieves.
- **SSE and the small intrinsics**: `MXCSR`, control and status word
  reads, `MmxEnter`, `Emms`, `X87Wait`, XMM and MMX register access are a
  few loads and stores and are inlined. The 28 `SseOp`s call one Rust
  helper in the host, `ir::interp::sse_helper(&cpu->mxcsr, op, args,
  out)`: the operation's number in `SseOp::ALL`, its operands in 16-byte
  slots at their own widths, the result at its width, and 0 or
  `H2SHIM_SIMD_EXCEPTION` back, as `h2i_sse_*` return. It runs
  `ir::interp::sse_op`, the interpreter's own SSE code on the `simd`
  crate, which `crates/recompiler/simd/tests/differential.rs` proves
  bit-identical to `h2simd.h`, the C tier's reference that its native
  `H2_SSE_NATIVE` path is proved equal to. Before the call, the forms
  with a shared recipe (`lowering::sse`: arithmetic, `comiss`, `ucomiss`,
  `cvtsi2ss`) do their common case inline in Cranelift floats, with the
  helper call in a cold block ([lowering.md](../lowering/lowering.md),
  "SSE"); `H2_SSE_NATIVE=0` leaves every operation to the helper.
- `ReadTsc` calls `h2shim_v1_rdtsc`.

Native Cranelift FP for the x87's guarded common cases (as
`h2x87_native.h` does in C) is a later optimisation and must be proved
equal to the authority the same way.

## 4. Tiering

**A start runs clang's module, building it first; the fast tier runs
only when asked for, and the two never build at once unless `bridge`
asks.** No hot swap.

- `h2 build --tier fast` writes `<out>/fast/libh2game.dylib` and its own
  stamp (`crates/runtime/recomp/src/tier.rs`): it starts `tier fast` and names the
  image, the generator's sources plus crates/recompiler/clif and the `Cargo.lock`
  entries of the packages clif reaches (name, version, source, checksum; other
  dependency changes leave it alone), the lift pruning inputs, the IR passes,
  Cranelift's optimisation level and the module ABI. Neither
  tier's stamp passes for the other's. Plain `h2 build` builds clang's
  module in `<out>/libh2game.dylib`.
- `h2 run` and `h2 play` (`--tier auto`, the default, or `H2_TIER`) run
  clang's module, building it in the foreground when it is not current. A
  background build of it already running holds `<out>/clang-build.lock`:
  the start waits for it (`tier::wait_background`), then builds only if it
  did not finish. The fast tier competes with clang for the CPU and runs
  slowly, so a start on it beside clang's build is opt-in.
- `--tier bridge` (`H2_TIER=bridge`) runs clang's module when it is
  current; else the fast tier's, building it first if need be, and starts
  clang's build as a separate process:
  `h2 build <disc> --out <out> --tier clang --background`, at nice 19
  (clang inherits it), logging to `<out>/clang-build.log`, and leaving at
  once when another background build holds `<out>/clang-build.lock`. It
  builds in place: `boot::build` removes the old stamp first and writes the
  new one last, so a half-built module is never current. The next start
  finds clang's module current and uses it. While that build runs, `h2
  play`'s window says "Running slower: full-speed version in about N
  min.", counting down from a typical 15-minute cold build, then "Full-speed
  ready. Restart from debug menu > Game > Game code." (or that the build
  failed), each short enough for one line of the debug menu, from the log (`play_cmd.rs`, `tier_banner`;
  the text is `game_code::banner_text`). The debug menu's Game > Game code
  page and `game.code` show the same state, and `game.code.restart`
  starts `h2 play` again in place (same executable and arguments) once the
  full-speed module is built ([agent-api.md](../../extensions/agent/agent-api-host.md#game-code-full-speed-or-the-slower-start)). `--tier fast` runs the fast
  tier only; `--tier clang` is `auto` by name. `h2 serve` never
  builds and runs clang's module unless told `--tier`.
- **Why not hot-swap**: a running guest has handlers on the host stack
  (direct calls), resumes recorded as `(owner handler, start)`, and the
  runtime's entry table holding handler pointers (`direct::Live`).
  Swapping at a safe point is feasible in principle, since every resume
  and entry is by guest address and the table is rebuilt from dispatch,
  but it needs every guest thread parked outside generated
  code, and the old library kept loaded until then. The payoff is one
  session; the risk is a whole class of use-after-unload bugs. A later
  stage can add it behind a flag once the fast tier is trusted.

## 5. Determinism and lockstep co-op

What must be identical, bit for bit, between the two tiers on the same
input:

1. All architectural state at every transfer: GPRs, EFLAGS and the defined
   mask (undefined flags stored as 0), EIP, all eight 80-bit x87 registers,
   control/status/tag words and the instruction/data pointers, XMM, MXCSR.
2. Guest memory, and the order and content of every event (fault, stop,
   unsupported).
3. **Where the guest can be interrupted.** The scheduler preempts on the
   access budget and at safe points (loop headers, handler exits, the
   runner). Lockstep needs the guest's threads to interleave the same way
   on every machine.

Points 1 and 2 hold by construction: integer semantics are the IR's
(checked against the interpreter), and all FP arithmetic is helper code
proved equal to the clang tier's: the same `h2x87_v1_*` helpers for x87,
and for SSE the `simd` crate, the Rust twin of `h2simd.h` (section 3.9).
Cranelift emits no host FP instruction.

Point 3 does **not** hold across tiers. The fast tier charges every access
through the runtime (the access clock) and makes no direct calls; clang's
module runs the block clock and calls handlers directly, which moves the
runner's safe points. Two machines on different tiers can therefore preempt
at different instructions, and one dispatch refuses a fast-tier module
beside a block-clock one (`RegistrationError::MixedClock`). So:

- **Lockstep sessions require the same module on every peer.** The
  module's stamp (which names the tier) is part of the session handshake,
  and a peer on a different stamp is refused with a message naming both.
  In practice, co-op waits for the clang build; a host on the fast tier
  can host only peers also on the fast tier of the same build.
- Single-player and non-lockstep sessions may use either tier.

The co-op crates are outside this lane; the handshake check is a separate
change for whoever owns them.

## 6. What the fast tier refuses

A function the backend cannot lower (an unsupported construct, a Cranelift verifier error) fails the fast build with an error naming the entry (`clif::compile_shard`, `lower::Unsupported`). There is no stop-handler fallback; the count of refused functions on the retail image is not recorded here.

## 7. Proof

- `crates/recompiler/clif/tests/differential.rs` runs every synthetic fixture of
  `crates/recompiler/emit/tests/differential.rs` (shared source) through the IR
  interpreter, the clang module and the Cranelift module from the same
  random states, and requires identical ends, CPU state and memory.
- The x87 and SSE fixtures of the same harness, then `native_x87.rs` and
  `native_sse.rs`, cover the FP paths.
- `crates/runtime/recomp/tests/fast_tier.rs`: a fast-tier module builds
  with a `PATH` holding only the linker and fakes of `clang`, `cc` and
  `gcc` that mark when run, and none runs; it exports what `load_module`
  looks up and takes boot's bridge and helpers. `tier.rs`'s tests cover
  the stamps, the choice of module and the background command.
- `crates/recompiler/clif/tests/fastmem.rs` runs the inline path in
  `emit::host` with its paged view (`emit::host::paged`, the runtime's
  view over the test memory): every width at every page edge ends as the
  interpreter and the same module without a view do, with the same
  accesses charged; an unmapped address, a page without the permission
  bit, a physical page past RAM and a gate held or wanted take the
  helper; the entry's physical page is where the access lands; a store
  while watching marks its page dirty and a load marks nothing; the
  access that reaches the budget sets the slice bit.
  `cranelift_in_place_matches_the_interpreter_and_c` in `differential.rs`
  runs every fixture with the paged view in both the Cranelift and the
  clang module, and `tests/tiers.rs` adds the wasm tier with its view:
  all four end alike, and the Cranelift and wasm tiers, on the same
  recipe, make the same accesses in place.
- `emit::compile`'s unit tests check that the link's arguments compile
  nothing for any target; `clif`'s that every import has its own table
  slot; `ir::interp`'s that the SSE helper reads operands at their widths
  and matches the interpreter.

## 8. Stages

1. **Built**: `crates/recompiler/clif/src/lower.rs`: integer, control flow, memory, transfers, flags, atomics and REP; `crates/recompiler/clif/src/x87.rs` and `ir::interp::sse_helper`: x87 and SSE through helper calls; `crates/recompiler/clif/src/module.rs`: the registry and the bridge as Cranelift objects, so the module needs no C compiler.
2. **Built**: the differential harness, `crates/recompiler/clif/tests/differential.rs`, against the interpreter and the C tier.
3. **Not recorded**: the timed whole-image fast build against the 30 s cold target. No test in the tree times it.
4. **Built**: `boot::tier` (`Tier`, `Choice`, `build_fast`, `background_build`) loads either tier, builds clang's in the foreground by default and in the background for `bridge`; `crates/runtime/recomp/tests/fast_tier.rs` covers the link.
5. **Built**: inline fast memory (section 3.5), per access with the gate taken and released around each.
6. **Not built**: direct calls, native Cranelift floating point and hot swap.

## Not verified

- Wall time of a cold fast build on the retail image.
- Frame time of the fast tier with the inline path on the retail image, against the helpers (`H2_FASTMEM=0`).
- The Windows link of a fast module (`lld-link /noentry` with the bridge's and registry's exports listed): only `windows_play_prepares_and_loads_both_tiers` in `crates/runtime/recomp/src/lib.rs` builds one, on a Windows host.
- Lockstep behaviour of two peers on different tiers (refused by design, section 5; the handshake check belongs to the co-op crates).
