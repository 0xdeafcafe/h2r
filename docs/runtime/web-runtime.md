# The runtime in the browser

Status: Partly built. The page contract, the in-memory partitions, the step loop, the lifted module's side of the `wasmgen-abi` contract, the browser's lifter and the page's game worker are written; the HLE services (XAPI, D3D, DirectSound) and a renderer behind the present seam are not in it yet, and no boot has been run in a browser.
Code: `crates/runtime/web-runtime/src/machine.rs` (`WebMachine::init`, `WebMachine::step`), `src/lifted.rs` (`Lifted`, `register`, `import_table`, `TableHandlers`), `src/exports.rs` (`h2rt_*`), `crates/apps/lift-web/src/lib.rs` (`h2lift_*`), `play/src/gameWorker.ts`, `play/src/LiftedGame.tsx`, `scripts/game-web.sh`, `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`). Tests: the unit tests in `crates/runtime/web-runtime/src/*.rs` and `crates/runtime/vfs/src/memory.rs`, `crates/runtime/web-runtime/tests/retail_boot.rs` (ignored, needs the disc), `play/test/liftedRun.test.ts`.
Switch: none. The page passes an options string instead (`src/options.rs`); Play boots the lifted game with `?boot=lifted` on the page's address.

The site's game worker runs the lifted game in the browser: this crate,
built for `wasm32-unknown-unknown`, holds guest RAM, the kernel and the
storage, and the module `wasmgen` makes from the visitor's own XBE in the
same tab holds the handlers. Both share this module's one linear memory and
function table. The kernel runs every guest thread cooperatively on the
worker's one thread, on its logical clock, so there is no
`SharedArrayBuffer` and no cross-origin isolation to set up. The rule that
must hold: where a step ends never changes what the guest does, because
every deadline is on the kernel's logical clock, not the page's.

## How it works

```mermaid
sequenceDiagram
    participant W as game worker
    participant R as web_runtime.wasm
    participant L as lift_web.wasm
    participant M as lifted module
    W->>R: instantiate (h2rt imports)
    W->>R: h2rt_disc_xbe(disc)
    R-->>W: default.xbe
    W->>L: h2lift_run(xbe)
    L-->>W: module bytes
    W->>M: compile, instantiate (h2.memory, 44 helpers from R's table)
    W->>R: grow table, copy h2w_table at base
    W->>R: h2rt_init(disc, version, registry, strings, base, count, options)
    loop each animation frame
        W->>R: h2rt_step()
        R->>M: handler (cpu, ctx, start) through the table
        M->>R: h2abi_v1_read/write, x87, SSE
    end
```

1. The worker instantiates this module with the `h2rt` imports
   (`src/host.rs`): `read_at` and `file_size` over the visitor's `File`
   (the shapes `h2-web`'s `h2w` imports have), `now_ms`, `wall_ms` and
   `log`.
2. `h2rt_disc_xbe` opens the disc as `vfs::DiscBackend` over
   `disc::DiscReader` (every read a synchronous `read_at`; the image is
   never loaded whole) and answers `default.xbe`. The lifter
   (`crates/apps/lift-web`, its own instance and memory) runs
   `wasmgen::lift_xbe` on it with `Options::lenient` and the image's
   exposed entries (`guest_layout::points::image_entries`, the list
   `boot::register_image_entries` gives recomp).
3. The worker compiles the module, binds function import `i` to the
   function at `h2rt_imports()[i]` in this module's
   `__indirect_function_table` and `h2.memory` to this module's memory,
   checks `h2w_abi_version` against `h2rt_abi_version`, grows the table by
   the module's `h2w_table` length and copies the handlers in at the old
   length (`base`).
4. `h2rt_init` takes the module's version, its `h2w.registry` and
   `h2w.strings` sections (`WebAssembly.Module.customSections`), `base`
   and the handler count, the options string and any saved hard disk.
   `WebMachine::init` loads `default.xbe` with `runtime::load_xbe_with`
   and Halo 2's physical arena, registers the registry's rows
   (`lifted::register`), and attaches `kernel::Kernel::for_image_with` and
   `kernel::Machine` with the disc on `\Device\CdRom0` and the partitions
   from `storage::Storage`.
5. Once per animation frame the worker calls `h2rt_step`.
   `WebMachine::step` runs `Machine::run(1)` slice by slice and stops at
   the first of: the guest presented (`PresentSignal` moved), logical time
   reached the frame's deadline (`frame::FrameClock`, on the periodic
   sources' grid), the slice budget, or the machine ending. Before it runs
   it sets the clocks the runtime's crates read: `timeline::set_now_ns` and
   `vfs::Timestamp::set_web_now`.
6. The step's code (`frame::StepOutcome::code`) says whether to step again.
   The result buffer holds a report line and, when `h2rt_saves()` is
   nonzero, the partitions as a store blob first, for the page to keep in
   OPFS or IndexedDB.

Guest RAM is the runtime's `Backing::Heap` block in linear memory
(`h2rt_ram_base`, `h2rt_ram_len`). Every guest access the lifted code
makes goes through `h2abi_v1_read`/`h2abi_v1_write` and the atomics, so
a page fault, a protection fault or a misaligned access is a status the
helper returns, not a signal.

### The lifted module

`wasmgen-abi` is the contract both sides build against
([wasm-tier.md](../lifter/wasm-tier.md), "Interfaces"); `src/lifted.rs` is
this side of it.

| Part | Here |
|---|---|
| Version | `Lifted::parse` refuses a `h2w_abi_version` other than `wasmgen_abi::VERSION`; `Registry::decode` checks the section's own |
| Imports | `import_table`: `wasmgen_abi::IMPORTS` order, the runtime's `extern "C"` helpers (`runtime::ffi`, `runtime::generated`, `x87::abi::ffi`), `h2w_unsupported_v1` (the string id through the registered strings to `h2shim_v1_unsupported`) and `ir::interp::sse_helper` |
| Registry | `register`: each entry row (function or interior) a generated original (`Dispatch::register_generated_rust`) running handler `index` with selector = address; each resume row against its owner's function entry with its `start`. Checked first: unknown features (all but `FEATURE_IMPRECISE_FAULTS`), a handler index outside the owners, a resume without a function entry |
| Handler call | `Handlers::call`: the runtime's `CpuAbi` copied into a `Frame` (448 bytes, 16-aligned), the handler `(frame, ctx, start) -> kind` run, the CPU and the `TransferAbi` at `frame::TRANSFER` copied out. `ctx` is the runtime's `ExecCtx`, whose first field is its preempt word's address |
| wasm32 | `TableHandlers`: handler `i` is function pointer `base + i`, a `call_indirect` of the contract's type |
| Host | `tests/retail_boot.rs`: wasmi runs the module; its imports call the same helpers on a host copy of the frame and the runtime's `ExecCtx` |

## Interfaces

The page (`src/exports.rs`):

| Export | Does |
|---|---|
| `h2rt_alloc(len)`, `h2rt_free(ptr, len)` | blocks for the page to write into |
| `h2rt_imports()`, `h2rt_import_count()` | the helpers' table indices, `wasmgen_abi::IMPORTS` order |
| `h2rt_abi_version()` | `wasmgen_abi::VERSION` |
| `h2rt_disc_xbe(disc)` | the disc's `default.xbe` into the result buffer; 0 or 1 with the error |
| `h2rt_init(disc, version, registry, registry_len, strings, strings_len, base, count, options, options_len, saves, saves_len)` | boot; 0 or 1 with the error in the result buffer |
| `h2rt_step()` | one step; returns `StepOutcome::code` (0 presented, 1 frame deadline, 2 budget, 3 exited, 4 stopped, 5 deadlock, 6 host stop, 7 failed) |
| `h2rt_result_ptr()`, `h2rt_result_len()`, `h2rt_saves()` | the last call's result; the saved hard disk's length at its start |
| `h2rt_ram_base()`, `h2rt_ram_len()` | guest physical RAM in linear memory |

The lifter (`crates/apps/lift-web`): `h2lift_alloc`, `h2lift_free`,
`h2lift_run(ptr, len)` (0 with the module's bytes in the result buffer, or
1 with the error), `h2lift_result_ptr/len/free`, `h2lift_report_ptr/len`
(one line: functions, lifted, owners, entries, resumes, stubbed, bytes) and
`h2lift_abi_version`.

Options (`key=value`, separated by `&`, `;` or spaces; an unknown key is an
error): `slices` (20000), `frame_hz` (60), `preempt` (65536, or `off`),
`transfers` (1000000), `utility_partition` (5), `epoch_100ns` (the page's
wall clock).

The renderer (`src/machine.rs`): `PresentSignal::presented` is what the
guest's swap calls (the D3D glue, once it runs here); `Presenter::present`
is what the renderer implements to draw on the worker's
`OffscreenCanvas`, called in the step that saw the present, with
`Presented { frame, logical_ticks }`. It needs the frame's draw state from
the D3D glue, which `gfx` and `native-render` do not take in the browser
yet ([wasm32-port.md](wasm32-port.md)).

Storage (`src/storage.rs`, `vfs::MemoryBackend`): five partitions in
memory, sized and laid out as `vfs::Vfs::with_storage` lays out the host's,
each a `MemoryBackend` that follows `HostBackend`'s rules for names,
capacity, clusters and attributes. The store blob is `H2RS`, a version,
then each directory and file with its partition; timestamps are not kept.

## In the page

| Piece | Does |
|---|---|
| `play/src/liftedRun.ts` | the messages, the step report's parse, which file boots (a disc image; a game folder can't yet) |
| `play/src/gameWorker.ts` | the sequence above: both modules fetched from `play/public/game/`, the disc read with `FileReaderSync`, a step per `requestAnimationFrame` |
| `play/src/LiftedGame.tsx` | the worker's log, the current step and how the machine ended; Esc or Back returns |
| `play/src/Home.tsx` | Play opens it instead of the boot load when the address has `?boot=lifted` |

Nothing is drawn yet: the panel shows how far the boot gets.

## Building it

`scripts/game-web.sh` builds both modules, release, for
`wasm32-unknown-unknown` into `play/public/game/` (ignored by git): the
runtime with `--export-table --growable-table` (the page binds imports
from and adds handlers to its table) as `web_runtime.wasm`, the lifter with
`--max-memory=4294967296` as `lift_web.wasm`. The Pages workflow runs it
with `continue-on-error`; without the modules the panel says they are not
in the build.

## Rules and limits

- Host behaviour is unchanged: the wasm32 paths are `cfg` gates
  (`runtime::window` has no window on a 32-bit host, the timeline's and
  the VFS's clocks are settable cells on wasm32) or default-on features
  (`snapshot`'s and `kernel`'s `zstd`).
- Without `zstd`, a snapshot's compressed sections fail with
  `Unsupported`; the browser takes no snapshots.
- The kernel's pacer is off: the page's animation frame paces the steps.
- One step runs to its end; a guest that never yields within a slice
  holds the worker until `transfers` ends the slice.
- A lifted handler is a Rust original to the dispatch
  (`register_generated_rust`): each call copies the CPU into the frame and
  back, and opens the `hle call` timeline span. The registry's features
  do not reach `Dispatch::module_features`.
- `h2w_unsupported_v1` reads the strings of the last module registered in
  the process: one lifted module per runtime instance.
- Gaps that stop a boot: no XAPI, D3D or DirectSound services are
  registered (their crates take `snapshot` with its defaults, and their
  host sides are native); there is no fallback interpreter, so an address
  the registry does not cover stops the machine; an owner the backend
  stubs stops with `H2SHIM_UNMODELLED` when entered; the cache partitions
  live in memory and are lost unless the page keeps the blob (OPFS sync
  access handles are the next step); `eprintln!` goes nowhere; timeline
  collection must stay off (its gauges read `Instant`); there is no flat
  RAM fast path, so every guest access is an import call.

## Not verified

- That the `machine` feature, `lift-web` and the game worker build and run
  for `wasm32-unknown-unknown`: CI's wasm32 job checks the machine as an
  advisory step and `lift-web` as a required one; the page contract alone
  (`--no-default-features`) is a required step. Read, not built, here:
  `memmap2`, `tags`, `content` and `mem-watch` under `vfs`.
- That `--export-table` and `--growable-table` give the table the worker
  grows, and that a funcref from the lifted module's `h2w_table` set into
  it is called through `call_indirect` with the contract's type.
- How far the retail boot gets: `tests/retail_boot.rs` reports it on the
  host, through wasmi; it has not been run, so there are no numbers.
- A boot in a browser, the lift's time and memory there, and the cost of
  an import call per guest access in a browser engine.

## Related

- [wasm-tier.md](../lifter/wasm-tier.md): the backend and the contract.
- [wasm32-port.md](wasm32-port.md): per crate, what builds for wasm32.
- [web-play.md](web-play.md): the site and its worker.
- [kernel README](../../crates/runtime/kernel/README.md): the cooperative scheduler and logical clock.
