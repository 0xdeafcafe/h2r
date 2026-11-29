# The runtime in the browser

Status: Partly built. The page contract, the in-memory partitions, the step loop and the HLE services (XAPI, DirectSound, the D3D entries and the frame step, feature `services`; the canvas behind the present seam, feature `draw`) are written; the WebAssembly lifter backend's handlers, the feature plan's simulation rows and the worker's canvas entry are not.
Code: `crates/runtime/web-runtime/src/machine.rs` (`WebMachine::init`, `WebMachine::step`), `src/exports.rs` (`h2rt_*`), `src/services.rs` (`services::attach`, `services::service`, `services::draw::PageDraw`), `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`), `crates/platform/input/src/backend/page.rs` (`PagePads`). Tests: the unit tests in `crates/runtime/web-runtime/src/*.rs`, `crates/runtime/vfs/src/memory.rs` and `crates/platform/input/src/backend/page.rs`.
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
   table's rows as an `H2GenModule` (a handler is its table index),
   attaches `kernel::Kernel::for_image_with` and `kernel::Machine` with the
   disc on `\Device\CdRom0` and the partitions from `storage::Storage`,
   and installs the services (`services::attach`, below).
4. Once per animation frame the worker sets its pads (`h2rt_pad`), calls
   `h2rt_step`, then `h2rt_service`, and moves the waiting samples to its
   AudioWorklet (`h2rt_audio_take`).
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
| `h2rt_service()` | after a step (feature `services`): the pads into XInput, audio time up to the kernel's; returns the samples waiting, `u32::MAX` on an error |
| `h2rt_pad(port, connected, buttons, analog_lo, analog_hi, left, right)` | port 0 to 3's report for the next service (`services::gamepad_from_words`); `connected` 0 unplugs it |
| `h2rt_audio_take(out, max)`, `h2rt_audio_rate()` | up to `max` waiting samples, interleaved stereo `f32`, at 48 kHz |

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
guest's swap calls (`render_bridge::frame_wait::on_swap`, set by the
services); `Presenter::present` is what the renderer implements to draw
on the worker's `OffscreenCanvas`, called in the step that saw the
present, with `Presented { frame, logical_ticks }`.
`services::draw::PageDraw` implements it over `native_render::PageFrames`
([wasm32-port.md](wasm32-port.md), the draw).

Storage (`src/storage.rs`, `vfs::MemoryBackend`): five partitions in
memory, sized and laid out as `vfs::Vfs::with_storage` lays out the host's,
each a `MemoryBackend` that follows `HostBackend`'s rules for names,
capacity, clusters and attributes. The store blob is `H2RS`, a version,
then each directory and file with its partition; timestamps are not kept.

## Services

`services::attach` (`src/services.rs`) is the one call `WebMachine::init`
makes after the kernel has its VFS. It installs what the host's boot
installs around the kernel, in the boot's order, with no thread, clock or
device under it. Without feature `services` it does nothing.

| Service | Installed as | Host counterpart |
|---|---|---|
| D3D | `render_bridge::guest_entries::register`, `frame_wait::register`, the 60 Hz vblank source (`frame_wait::clocked_vblanks`), `frame_wait::on_swap` raising the machine's `PresentSignal` | `game::render_glue::install_headless`, `presents::install` |
| DirectSound | `dsound::register`, `dsound::xwma::register` (tables from the XBE), a 48 kHz `audio::Mixer`, `Hle::spawn_output` with `Pacing::Logical`, the completion DPC | `game::dsound_glue::install_parts` |
| XAPI | `xapi::register` over `xapi::VfsStorage` on the kernel's VFS, an `InputManager` with `PagePads` as its one backend | `game::xapi_glue::register_with` |
| Feature plan | `hooks::leaves::EngineLeaves`, `render_bridge`'s `Rasterizer`, `DecalPool`, `RenderTiming`, `Display`, `CampaignLoading`, `NativeMapWork`, `FrameSceneStep`, `RenderFrame`, built and installed with `hooks::Registry` | `boot::registration::register_core` and the boot's frame step |

`services::service` runs between steps (`h2rt_service`): `xapi::service_input`,
then `Output::advance_to` at the kernel's logical time. `services::GuestRam`
is a read-only `guest_layout::memory::GuestMemory` over the runtime's guest
(virtual addresses, through the same translation the lifted code uses), for
what the page reads between steps; the frame step reads the guest from
inside its hooks, as on the host.

### Input

The page maps the Gamepad API and the keyboard to an Xbox report per port
and passes it with `h2rt_pad` before each step. `PagePads`
(`crates/platform/input/src/backend/page.rs`) is the backend: a slot with a
report is a connected pad on that port, an empty slot is unplugged, and
reports are already in Xbox units (`HostPadState::from_gamepad`, no
deadzone). `input` builds without default features: no gilrs, no
GameController, no HID.

### Sound

`dsound` with `playback` and logical pacing renders on the page's step:
on wasm32 `Hle::spawn_output` starts no output thread and never opens the
sink (`crates/platform/dsound/src/output.rs`), so the sample tap
(`Output::tap_samples`) is the output. It feeds `services::Pcm`, a ring of
one second of stereo at 48 kHz that drops the oldest frames when the page
falls behind. The worker moves samples out with `h2rt_audio_take` and
posts them to an AudioWorklet, which plays them; the worklet is the page's.

### The frame

The frame step runs inside the guest: `FrameSceneStep` begins a scene at
`render_views` and seals it after `render_frame_and_present`, whose Rust
body (`RenderFrame`) presents. The seal raises `PresentSignal`, and the
step that sees it hands its `Presenter` the frame. With feature `draw`,
`services::draw::PageDraw` is that presenter: its seal observer turns each
sealed scene into a `native_render::Frame` on a paced mailbox, and its
`present` calls `PageFrames::frame`, which draws and presents the newest.
The worker builds it once its canvas is up (`GfxContext::for_offscreen_canvas`,
`gfx::Presenter::new`, `Renderer::with_options`) and sets it with
`WebMachine::set_presenter`.

## Rules and limits

- Host behaviour is unchanged: the wasm32 paths are `cfg` gates
  (`runtime::window` has no window on a 32-bit host, the timeline's and
  the VFS's clocks are settable cells on wasm32, `dsound` starts no output
  thread there) or default-on features (the `zstd` of `snapshot`, `kernel`,
  `xapi`, `dsound`, `wma` and `audio`).
- Without `zstd`, a snapshot's compressed sections fail with
  `Unsupported`; the browser takes no snapshots.
- The kernel's pacer is off: the page's animation frame paces the steps.
- One step runs to its end; a guest that never yields within a slice
  holds the worker until `transfers` ends the slice.
- Audio time and input move once per step, not per slice as on the host:
  a step is a frame at most.
- The feature plan has no simulation rows: `sim_bridge`'s tick driver,
  sound table, World and physics are left out, because the tick's ledger
  reads `Instant` (`engine::sim_tick`), so the lifted tick runs. The game
  crate's rows (agent, HUD, UI kit, the native stages' glue) are not in it
  either; a frame draws what the frame step's scene holds, with no stage
  ops.
- The loader takes `LoadOptions::halo2()` without the boot's
  write-combined window (`0xf0000000 | phys`, a boot stopgap in
  `game::render_glue`); a guest CPU blit there faults.
- Gaps that stop a boot: there is no fallback interpreter, so an address
  the table does not cover stops the machine; the worker has no entry that
  makes the canvas's `PageDraw` (it needs wasm-bindgen for the
  `OffscreenCanvas`, and the machine lives in `src/exports.rs`); the cache
  partitions live in memory and are lost unless the page keeps the blob
  (OPFS sync access handles are the next step); `eprintln!` goes nowhere;
  timeline collection must stay off (its gauges read `Instant`); there is
  no flat RAM fast path, so every guest access is an import call.

## Not verified

- That the `machine` feature checks for `wasm32-unknown-unknown`: CI's
  wasm32 job runs it as an advisory step; the page contract alone
  (`--no-default-features`) is a required step. Read, not built, here:
  `memmap2`, `tags`, `content` and `mem-watch` under `vfs`.
- That `--features draw` (the services, render-bridge, sim-bridge,
  engine's `runtime-glue`, native-render on WebGPU) checks for
  `wasm32-unknown-unknown`: CI's wasm32 job runs it as an advisory step.
  The services build on the host only with the feature, which no host job
  turns on.
- That the feature plan builds and installs over Halo's image with only
  the rows above, and that the guest reaches its first `Swap` without the
  rows left out.
- A boot in a browser: it needs the lifter backend's module.
- The cost of an import call per guest access in a browser engine.

## Related

- [wasm32-port.md](wasm32-port.md): per crate, what builds for wasm32.
- [web-play.md](web-play.md): the site and its worker.
- [kernel README](../../crates/runtime/kernel/README.md): the cooperative scheduler and logical clock.
- [cranelift-tier.md](../lifter/cranelift-tier.md): the import table the slot order comes from.
