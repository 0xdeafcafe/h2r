# The runtime in the browser

Status: Partly built. The page contract, the in-memory partitions and the step loop are written; the HLE services (XAPI, D3D, DirectSound), a renderer behind the present seam and the WebAssembly lifter backend's handlers are not in it yet.
Code: `crates/runtime/web-runtime/src/machine.rs` (`WebMachine::init`, `WebMachine::step`), `src/exports.rs` (`h2rt_*`), `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`). Tests: the unit tests in `crates/runtime/web-runtime/src/*.rs` and `crates/runtime/vfs/src/memory.rs`.
Switch: none. The page passes an options string instead (`src/options.rs`).

The site's game worker runs the lifted game in the browser: this crate,
built for `wasm32-unknown-unknown`, holds guest RAM, the kernel and the
storage, and the module the WebAssembly lifter backend makes from the
visitor's own XBE holds the handlers. Both share one 32-bit linear memory
and one function table. The kernel runs every guest thread cooperatively on
the worker's one thread, on its logical clock, so there is no
`SharedArrayBuffer` and no cross-origin isolation to set up. The rule that
must hold: where a step ends never changes what the guest does, because
every deadline is on the kernel's logical clock, not the page's.

## How it works

1. The worker instantiates this module with the `h2rt` imports
   (`src/host.rs`): `read_at` and `file_size` over the visitor's `File`
   (the shapes `h2-web`'s `h2w` imports have), `now_ms`, `wall_ms` and
   `log`.
2. It reads `h2rt_imports()`: one function table index per helper, in the
   slot order of `src/abi.rs` (the fast tier's `h2clif_imports`: the eight
   bridge callbacks, the 35 x87 helpers, the SSE helper). It instantiates
   the lifted module against this module's memory and table with those
   helpers as its imports, and puts the lifted handlers in the table.
3. It writes the module table (`src/table.rs`), the options string and the
   saved hard disk (`src/store.rs`) into `h2rt_alloc` blocks and calls
   `h2rt_init`. `WebMachine::init` opens the disc as `vfs::DiscBackend`
   over `disc::DiscReader` (every read a synchronous `read_at`; the image
   is never loaded whole), reads `default.xbe`, loads it with
   `runtime::load_xbe_with` and Halo 2's physical arena, registers the
   table's rows as an `H2GenModule` (a handler is its table index), and
   attaches `kernel::Kernel::for_image_with` and `kernel::Machine` with the
   disc on `\Device\CdRom0` and the partitions from `storage::Storage`.
4. Once per animation frame the worker calls `h2rt_step`.
   `WebMachine::step` runs `Machine::run(1)` slice by slice and stops at
   the first of: the guest presented (`PresentSignal` moved), logical time
   reached the frame's deadline (`frame::FrameClock`, on the periodic
   sources' grid), the slice budget, or the machine ending. Before it runs
   it sets the clocks the runtime's crates read: `timeline::set_now_ns` and
   `vfs::Timestamp::set_web_now`.
5. The step's code (`frame::StepOutcome::code`) says whether to step again.
   The result buffer holds a report line and, when `h2rt_saves()` is
   nonzero, the partitions as a store blob first, for the page to keep in
   OPFS or IndexedDB.

Guest RAM is the runtime's `Backing::Heap` block in linear memory
(`h2rt_ram_base`, `h2rt_ram_len`). Every guest access the lifted code
makes goes through `h2abi_v1_read`/`h2abi_v1_write` and the atomics, so
a page fault, a protection fault or a misaligned access is a status the
helper returns, not a signal.

## Interfaces

The page (`src/exports.rs`):

| Export | Does |
|---|---|
| `h2rt_alloc(len)`, `h2rt_free(ptr, len)` | blocks for the page to write into |
| `h2rt_imports()`, `h2rt_import_count()` | the helpers' table indices, slot order |
| `h2rt_init(disc, table, table_len, options, options_len, saves, saves_len)` | boot; 0 or 1 with the error in the result buffer |
| `h2rt_step()` | one step; returns `StepOutcome::code` (0 presented, 1 frame deadline, 2 budget, 3 exited, 4 stopped, 5 deadlock, 6 host stop, 7 failed) |
| `h2rt_result_ptr()`, `h2rt_result_len()`, `h2rt_saves()` | the last call's result; the saved hard disk's length at its start |
| `h2rt_ram_base()`, `h2rt_ram_len()` | guest physical RAM in linear memory |

Options (`key=value`, separated by `&`, `;` or spaces; an unknown key is an
error): `slices` (20000), `frame_hz` (60), `preempt` (65536, or `off`),
`transfers` (1000000), `utility_partition` (5), `epoch_100ns` (the page's
wall clock).

The WebAssembly lifter backend (`src/abi.rs`, `src/table.rs`): a handler
is `runtime::GuestFn`, `(cpu, ctx, start) -> TransferAbi`; in wasm32's C
ABI the 28-byte `TransferAbi` comes back through a hidden first pointer,
so its wasm type is `(i32, i32, i32, i32) -> ()`. The helpers keep the
signatures in `runtime::ffi` with `i32` pointers. The module table is
`H2WM`, the ABI version, the counts and features, then `(addr, kind,
function)` and `(pc, owner, start)` rows; a table asking for the entry
table, direct calls or flat RAM is refused, since those need the pcmap and
fixup rows it does not carry. When the backend's ABI crate lands,
`src/abi.rs` re-exports its slot list; nothing else names a slot.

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
- Gaps that stop a boot: no XAPI, D3D or DirectSound services are
  registered (their crates take `snapshot` with its defaults, and their
  host sides are native); there is no fallback interpreter, so an address
  the table does not cover stops the machine; the cache partitions live in
  memory and are lost unless the page keeps the blob (OPFS sync access
  handles are the next step); `eprintln!` goes nowhere; timeline
  collection must stay off (its gauges read `Instant`); there is no flat
  RAM fast path, so every guest access is an import call.

## Not verified

- That the `machine` feature checks for `wasm32-unknown-unknown`: CI's
  wasm32 job runs it as an advisory step; the page contract alone
  (`--no-default-features`) is a required step. Read, not built, here:
  `memmap2`, `tags`, `content` and `mem-watch` under `vfs`.
- A boot in a browser: it needs the lifter backend's module and the HLE
  services.
- The cost of an import call per guest access in a browser engine.

## Related

- [wasm32-port.md](wasm32-port.md): per crate, what builds for wasm32.
- [web-play.md](web-play.md): the site and its worker.
- [kernel README](../../crates/runtime/kernel/README.md): the cooperative scheduler and logical clock.
- [cranelift-tier.md](../lifter/cranelift-tier.md): the import table the slot order comes from.
