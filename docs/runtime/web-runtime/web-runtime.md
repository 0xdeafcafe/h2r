# The runtime in the browser

Status: Partly built. The page contract, the in-memory partitions, the step loop, the lifted module's side of the `wasmgen-abi` contract, the browser's lifter, the page's game worker and the HLE services (XAPI, DirectSound, the D3D entries and the frame step, feature `services`; the canvas behind the present seam, feature `draw`) are written, and so is the disc served through our baked content packages with their kits (`content`, feature `services`); that has not been run in a browser. The feature plan is boot's, built by the same functions (`game::plan::register_game`), and the simulation reads the page's clock (`timeline::host_clock`); the plan builds for wasm32 in the `draw` module `scripts/game-web.sh` makes. On the host the retail image lifts and runs to its first unanswered kernel call ("Not verified"); the worker gives the runtime its canvas's WebGPU device (`h2rt_gpu`). In Chrome the retail disc boots through its loading screen to the title screen, drawn by the native renderer on WebGPU ("Evidence").
Code: `crates/runtime/web-runtime/src/machine.rs` (`WebMachine::init`, `WebMachine::step`), `src/lifted.rs` (`Lifted`, `register`, `import_table`, `TableHandlers`), `src/exports.rs` (`h2rt_*`), `src/page_gpu.rs` (`h2rt_gpu`, `h2rt_resize`, `h2rt_render_options`), `src/host.rs` (the `h2rt` imports), `src/services.rs` (`services::attach`, `services::service`, `services::draw::prepare`, `services::draw::take`, `services::draw::PageDraw`), `src/page_settings.rs` (`page_settings::store`, `page_settings::changed`), `crates/formats/settings/src/store.rs` (`Store::load_text`, `Store::text`), `src/clock.rs` (`PageClock::install_host_clock`), `src/content.rs` (`content::mount`), `build.rs` (the baked packages), `crates/tools/workspace/src/serve.rs` (`install_entries`, `rewrite`), `crates/extensions/game/src/plan.rs` (`register_game`), `crates/extensions/game/src/registration.rs`, `crates/extensions/game/src/render_glue.rs` (`install_game`, `install_headless`, `take_page_frames`), `crates/rewrites/native-render/src/page.rs` (`PageFrames`), `crates/runtime/timeline/src/host_clock.rs`, `crates/apps/lift-web/src/lib.rs` (`h2lift_*`), `web/src/halo2/gameWorker.ts`, `web/src/halo2/liftCache.ts`, `web/src/halo2/gameKeep.ts`, `web/src/halo2/LiftedGame.tsx`, `web/src/halo2/pageInput.ts`, `web/src/halo2/padPorts.ts`, `scripts/game-web.sh`, `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`), `crates/runtime/web-runtime/src/storage.rs` (`open_disc`, `SharedDisc`), `crates/runtime/vfs/src/stream.rs` (`StreamFile`), `crates/platform/input/src/backend/page.rs` (`PagePads`). Tests: the unit tests in `crates/runtime/web-runtime/src/*.rs` (the content set's in `src/content.rs`, feature `services`), `crates/tools/workspace/src/serve.rs`, `crates/runtime/vfs/src/memory.rs` and `crates/platform/input/src/backend/page.rs`, `crates/runtime/web-runtime/tests/retail_boot.rs` (ignored, needs the disc), `web/test/halo2/liftedRun.test.ts`, `web/test/halo2/liftCache.test.ts`, `web/test/halo2/gameKeep.test.ts`, `crates/formats/settings/src/store.rs` (`a_text_store_saves_into_its_text_and_loads_back`), `crates/extensions/game/src/plan.rs` (`text_settings_round_trip_a_save`), `web/test/halo2/pageInput.test.ts`, `web/test/halo2/padPorts.test.ts`.
Switch: none. The page passes an options string instead (`src/options.rs`); Play boots the lifted game.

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
    W->>R: the glue's init (h2rt imports on self.h2rt)
    W->>R: h2rt_gpu(canvas), with WebGPU
    W->>R: h2rt_disc_xbe(disc)
    R-->>W: default.xbe
    W->>L: h2lift_run(xbe)
    L-->>W: env.h2lift_stage(1..4), as each stage starts
    L-->>W: module bytes
    W->>M: compile, instantiate (h2.memory, 44 helpers from R's table)
    W->>R: grow table, copy h2w_table at base
    W->>R: h2rt_settings_load(the kept settings)
    W->>R: h2rt_init(disc, version, registry, strings, base, count, options, the kept saves)
    loop each animation frame
        loop while h2rt_due()
            W->>R: h2rt_step()
            R->>M: handler (cpu, ctx, start) through the table
            M->>R: h2abi_v1_read/write, x87, SSE
            R->>W: the frame drawn on the canvas, at a Swap
            R-->>W: a changed hard disk (h2rt_saves), changed settings (h2rt_settings), to keep
        end
        W->>R: h2rt_draw(), when no step presented
    end
```

1. The worker loads this module through its wasm-bindgen glue
   (`web_runtime.js`, "Building it") with the `h2rt` imports
   (`src/host.rs`): `read_at` and `file_size` over the visitor's `File`
   (the shapes `h2-web`'s `h2w` imports have), `now_ms`, `wall_ms` and
   `log`. They are wasm-bindgen imports of the worker's global `h2rt`
   object; a build without feature `draw` takes the same functions as the
   raw import module `h2rt`. With WebGPU it then calls `h2rt_gpu` with the
   canvas ("The frame"), before anything boots.
2. `h2rt_disc_xbe` opens the disc as `vfs::DiscBackend::shared` over
   `storage::SharedDisc` (every read a synchronous `read_at`; the image is
   never loaded whole) and answers `default.xbe`. The lifter
   (`crates/apps/lift-web`, its own instance and memory) runs
   `wasmgen::lift_xbe` on it with `Options::lenient` and the image's
   exposed entries (`guest_layout::points::image_entries`, the list
   `boot::register_image_entries` gives recomp), calling the worker's
   `env.h2lift_stage` as each of the lift's four stages starts
   (`wasmgen::LiftOptions::on_stage`).
3. The worker compiles the module, binds function import `i` to the
   function at `h2rt_imports()[i]` in this module's
   `__indirect_function_table` and `h2.memory` to this module's memory,
   checks `h2w_abi_version` against `h2rt_abi_version`, grows the table by
   the module's `h2w_table` length and copies the handlers in at the old
   length (`base`).
4. `h2rt_init` takes the module's version, its `h2w.registry` and
   `h2w.strings` sections (`WebAssembly.Module.customSections`), `base`
   and the handler count, the options string and the hard disk the page
   kept ("Kept between visits"; none on a first visit, and one the store
   codec cannot read is logged and left out); `h2rt_settings_load` has
   handed it the kept settings text first. It makes the page's clocks the host clock the simulation reads
   (`PageClock::install_host_clock`, "The host clock"), then
   `WebMachine::init` loads `default.xbe` with `runtime::load_xbe_with`
   and Halo 2's physical arena, registers the registry's rows
   (`lifted::register`), and attaches `kernel::Kernel::for_image_with` and
   `kernel::Machine` with the disc on `\Device\CdRom0` and the partitions
   from `storage::Storage`, and installs the services (`services::attach`,
   "Services").
5. At each animation frame the worker passes a changed canvas size
   (`h2rt_resize`), then, while `h2rt_due` says a step is due, calls
   `h2rt_step`, then `h2rt_service` ("Pacing"). Pads
   (`h2rt_pad`) and an AudioWorklet fed by `h2rt_audio_take` are the
   exports for the page's input and sound; the worker calls neither yet,
   so no pad is plugged in and the samples age out of the ring.
   `WebMachine::step` runs `Machine::run(1)` slice by slice and stops at
   the first of: the guest presented (`PresentSignal` moved), logical time
   reached the frame's deadline (`frame::FrameClock`, on the periodic
   sources' grid), the slice budget, or the machine ending. Before it runs
   it sets the clocks the runtime's crates read: `timeline::set_now_ns` and
   `vfs::Timestamp::set_web_now`.
6. The step's code (`frame::StepOutcome::code`) says whether to step again.
   When `h2rt_saves()` is nonzero the result buffer starts with the kept
   partitions as a store blob; then `h2rt_settings` puts the settings text
   there when a save changed it. The worker keeps both ("Kept between
   visits"). The step that ends the machine follows the saves with its
   report line (`outcome=… slices=… ticks=… frames=… skipped=… detail=…`);
   a runnable step writes none, and the page reads presents from
   `h2rt_frames()`. The worker posts the page the first picture
   (`picture-ready`) and the end, not every step.
7. A title launch ends the machine. XLaunchNewImageA queues its request in
   XAPI and stops its thread (`xapi::register`, [xapi.md](../../platform/xapi/xapi.md#launch-utility-and-startup)).
   On that stop `WebMachine::step` takes the request (`set_launches`,
   `services::take_launch`) and ends as `StepOutcome::Launch` (code 8),
   its detail `launch=dashboard` for no path (Halo 2's sign-out and quit
   from its main menu) or `launch=<path>` (`machine::Launch::detail`). The
   worker posts a dashboard launch to the page as `quit`
   (`quitOf` in `liftedRun.ts`) and any other as `end`.

### Pacing

The game runs at its own speed, a 30 Hz tick, whatever the display's
rate, and the display's other frames show the game between ticks, as
natively.

- A step is due when logical time has not run ahead of wall time
  (`WebMachine::due`, `h2rt_due`). The rule is the native machine's
  pacer (`kernel::pacer::Pacer`): natively it sleeps until wall time
  reaches the logical time of the next work (`Pacer::wait`); the page
  cannot sleep, so it asks (`Pacer::ahead`, the same decision on the
  page's clock) and steps at a later animation frame instead.
- At each animation frame the worker runs the steps due
  (`runFrame` in `web/src/halo2/workerPace.ts`), at most 8 and at most
  two 30 Hz ticks of logical time. When none presented it asks for a
  frame between ticks (`h2rt_draw`, "The frame"). A 60 Hz display steps
  at about every frame and a 120 Hz one at about every other; both run
  the game at 30 ticks a second.
- A page more than two ticks behind (`machine::MAX_CATCH_UP`: a hidden
  tab, whose animation frames stop, a long step, a load) counts again
  from the present (`Pacer::max_lag`), rather than hurrying the game
  through the time it lost.
- Steps still end at a present or at the logical frame deadline
  (`frame_hz`, 60), so a tick is about two steps.
- Option `pace=off` steps at every animation frame, as fast as the
  display runs (a benchmark; the game then runs at the display's speed).

Guest RAM is the runtime's `Backing::Heap` block in linear memory
(`h2rt_ram_base`, `h2rt_ram_len`). Every guest access the lifted code
makes goes through `h2abi_v1_read`/`h2abi_v1_write` and the atomics, so
a page fault, a protection fault or a misaligned access is a status the
helper returns, not a signal.

### The lifted module

`wasmgen-abi` is the contract both sides build against
([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md), "Interfaces"); `src/lifted.rs` is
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
| `h2rt_step()` | one step; returns `StepOutcome::code` (0 presented, 1 frame deadline, 2 budget, 3 exited, 4 stopped, 5 deadlock, 6 host stop, 7 failed, 8 launch) |
| `h2rt_result_ptr()`, `h2rt_result_len()`, `h2rt_saves()` | the last call's result; the saved hard disk's length at its start |
| `h2rt_frames()` | presents the steps have seen so far |
| `h2rt_ticks()` | the kernel's logical clock in 100 ns ticks, as a double |
| `h2rt_due()` | 1 when a step is due now, else 0 ("Pacing") |
| `h2rt_draw()` | an animation frame with no present: the display frame between ticks that is due drawn on the canvas ("The frame"); 1 when one was drawn |
| `h2rt_phase_ns(which)` | host nanoseconds every step so far spent in a phase (`machine::Phases`: 0 the queued background work, 1 guest slices, 2 the present's draw, 3 the frames drawn between ticks); -1 for another `which` |
| `h2rt_ram_base()`, `h2rt_ram_len()` | guest physical RAM in linear memory |
| `h2rt_settings_load(ptr, len)` | feature `services`, before `h2rt_init`: the page's kept `settings.toml` text (UTF-8; 0 bytes for none) for the plan's settings store (`page_settings::set_text`); 0, or 1 when it is not UTF-8 |
| `h2rt_settings()` | feature `services`, after a step's result is read: the settings text into the result buffer when a save changed it since the last call, its length; 0 (the buffer untouched) when nothing changed (`page_settings::changed`) |
| `h2rt_service()` | after a step (feature `services`): the pads into XInput, audio time up to the kernel's; returns the samples waiting, `u32::MAX` on an error |
| `h2rt_pad(port, connected, buttons, analog_lo, analog_hi, left, right)` | port 0 to 3's report for the next service (`services::gamepad_from_words`); `connected` 0 unplugs it |
| `h2rt_key(code, len, down)` | a key by its DOM `code` (UTF-8 at `code`) down or up for the keyboard (`services::key`); 2 for a key the bindings do not know |
| `h2rt_pad_name(port, name, len)` | port 0 to 3's pad name, the browser's `Gamepad.id` (UTF-8; empty for none): its kind picks the button icons (`services::set_pad_name`) |
| `h2rt_mouse_button(button, down)` | a mouse button by its DOM `button` (`services::mouse_button`) |
| `h2rt_mouse_motion(dx, dy)` | pointer-lock motion in CSS pixels, +y down: the right stick (`services::mouse_motion`) |
| `h2rt_input_release()` | the game lost focus: every key and button let go (`services::release_input`) |
| `h2rt_audio_take(out, max)`, `h2rt_audio_rate()` | up to `max` waiting samples, interleaved stereo `f32`, at 48 kHz |
| `h2rt_gpu(canvas, render)` | feature `draw`, wasm-bindgen, async (`src/page_gpu.rs`): the WebGPU device and presenter on the worker's `OffscreenCanvas` at its size, with the page's options `render`, for the next `h2rt_init` (`services::draw::prepare`); resolves to the adapter's name, rejects with why there is no device. The device's uncaptured errors go to the log (the first 16): the browser reports a refused shader or pipeline there, after the call, so `gfx::program::validated_resource` keeps the resource |
| `h2rt_resize(width, height)`, `h2rt_render_options(render)` | feature `draw`, wasm-bindgen: the canvas's size in device pixels and the page's options from the next frame (`services::draw::resize`, `set_options`); the in-game Graphics rows lie over the page's options at each frame, so the worker calls neither for them |
| `h2rt_net_event(id, kind, ptr, len)` | feature `services`: a WebSocket event for the runtime's socket `id`, between steps ("The network"); 0, or 1 for an unknown `kind` |
| `h2rt_agent_open(id)`, `h2rt_agent_line(id, ptr, len)`, `h2rt_agent_close(id)` | feature `services`, with option `agent=1`: a connection the dev server relays opened, a JSON-RPC line from it (UTF-8), and its close (`services::agent`, over `agent::relay::Relay`); 0, or 1 when the game has no agent |
| `h2rt_agent_serve()` | the same: answers what is due between steps (`AgentGlue::after_slice`) and leaves every waiting line in the result buffer, one record a line, `<id> <line>` or `<id>` for a connection the agent dropped (`web_runtime::agent::encode`); 0, or 1 with the error there |

`render` is `field=value` pairs (`native_render::options::FIELDS`, the
values `RenderOptions::apply` reads) separated by `&`, `;`, commas or
spaces, over the retail rows; empty is retail. They are the page's launch
options, as the `H2_*` variables are natively: the Graphics rows of the
settings store lie over them.

The lifter (`crates/apps/lift-web`): `h2lift_alloc`, `h2lift_free`,
`h2lift_run(ptr, len)` (0 with the module's bytes in the result buffer, or
1 with the error), `h2lift_result_ptr/len/free`, `h2lift_report_ptr/len`
(one line: functions, lifted, owners, entries, resumes, stubbed, bytes,
the code and registry sections' and the largest handler's bytes, and the
lifter's memory after each stage) and
`h2lift_abi_version`. Its one import is `env.h2lift_stage(n)`, called
inside `h2lift_run` as stage `n` starts (`wasmgen::LiftStage`: 1 analyse,
2 lift, 3 plan, 4 lower); the worker passes it to
`WebAssembly.instantiate` and posts each as `build`.

Options (`key=value`, separated by `&`, `;` or spaces; an unknown key is an
error): `slices` (20000), `frame_hz` (60), `preempt` (65536, or `off`),
`transfers` (1000000), `transfer_yields` (49, or `off`; "Rules and
limits"), `utility_partition` (5), `epoch_100ns` (the page's
wall clock), and the game's Live: `live` (the server's `http` or `https`
base URL), `live_accounts` (the accounts file in hex; needs `live`) and
`live_seed` (32 bytes in hex; `live` needs it). With `live` the services
install the Live client (`services::install_live`); without it there is
none ([web-play.md](../../apps/h2-web/web-play.md), "Xbox Live"). `agent`
(`0` or `1`, default `0`) puts the agent API in the plan
(`services::want_agent`, "The agent API"). `pace` (`on` or `off`,
default `on`) holds logical time to wall time ("Pacing").

The renderer (`src/machine.rs`): `PresentSignal::presented` is what the
guest's swap calls (`render_bridge::frame_wait::on_swap`, set by the
services); `Presenter::present` is what the renderer implements to draw
on the worker's `OffscreenCanvas`, called in the step that saw the
present, with `Presented { frame, logical_ticks }`.
`services::draw::PageDraw` implements it over what boot's
`render_glue::install_game` installed ("The frame";
[wasm32-port.md](wasm32-port.md), the draw).

Storage (`src/storage.rs`, `vfs::MemoryBackend`): five partitions in
memory, sized and laid out as `vfs::Vfs::with_storage` lays out the host's,
each a `MemoryBackend` that follows `HostBackend`'s rules for names,
capacity, clusters and attributes. The store blob is `H2RS`, a version,
then each directory and file with its partition; timestamps are not kept.
It holds Partition1 (E:) and Partition2 (C:) only (`storage::KEPT`):
Partitions 3 to 5 are the console's scratch caches, which a title rebuilds
when it finds them empty, and Halo 2 copies hundreds of megabytes of maps
into its utility partition, so a change there is not a save and the caches
live for the visit only.

## In the page

| Piece | Does |
|---|---|
| `web/src/halo2/liftedRun.ts` | the messages, the ending step's report's parse, which file boots (a disc image; a game folder can't yet) |
| `web/src/halo2/agentLink.ts` | the agent API on the dev server ("The agent API"): on localhost only, the relay's WebSocket opened before the boot (`agent=1` when it answers), its messages to `h2rt_agent_*`, and `h2rt_agent_serve`'s records back after each step and message |
| `web/src/halo2/liveNet.ts` | the network's `h2rt` imports ("The network"): a synchronous `XMLHttpRequest` per request, the WebSockets by the runtime's ids, each socket event handed to `h2rt_net_event` |
| `web/src/halo2/gameWorker.ts` | the sequence above: the runtime's glue imported, and its module and the lifter fetched from `web/public/halo2/game/` (or where the page names them), their bytes read posted as `download` against their Content-Lengths together (0 when one is missing or the body comes compressed; `sizeOf`, `runtimeWasmUrl` in `liftedRun.ts`) at most every 100 ms; the lift's stages as they start (the lifter's `env.h2lift_stage`, `liftStage` in `liftedRun.ts`), its end and a cache hit posted as `build` (`analyse`, `lift`, `plan`, `lower`, `done`, `cached`); a step that ends in a launch of the dashboard posted as `quit`; the canvas's device given to `h2rt_gpu`, the disc read with `FileReaderSync`, the steps due at each `requestAnimationFrame` (a 60 Hz timer where the worker has none; "Pacing"), on a clock that parks while the page is hidden (`frameClock` in `workerFrames.ts`; the page posts `visible` with `followVisibility`) so a hidden tab draws nothing |
| `web/src/halo2/stepStats.ts` | on a page on this machine (localhost) only: a `pace:` log line every 5 s (wall time against logical time, presents, frames drawn between them and animation frames a second, late and capped frames, and each frame's milliseconds in the step's phases, the service and the draw-only frames), and each call into the runtime as a `performance.measure` span (`h2rt_step`, `h2rt_service`, `h2rt_draw`) for a Chrome trace; the spans are cleared at each line |
| `web/src/halo2/liftCache.ts` | the lifted module kept in the origin private file system between visits, named `lifted-<SHA-256 of default.xbe>-<SHA-256 of lift_web.wasm>.wasm` (the lifter's hash taken from the deploy's manifest when it names one, [web-play.md](../../apps/h2-web/web-play.md#heavy-files)): the lift is a pure function of the two, so a later visit with the same disc and lifter takes the module and skips step 2's lift. Storing an entry deletes the older ones; a store that fails only costs the next visit a lift; `?nocache` on the address lifts anyway |
| `web/src/halo2/gameKeep.ts` | the saves and the settings kept between visits ("Kept between visits") |
| `web/src/halo2/LiftedGame.tsx` | a full-screen canvas, handed to the worker (`transferControlToOffscreen`) with its size in device pixels and each change of it (`ResizeObserver`); the worker's log goes to the console (`[halo2] …`); the room's Esc or Back returns. The worker's `download` and `build` go to the page through `onInstall`, its errors through `onError`, and the game's quit to the dashboard through `onQuit` |
| `web/src/halo2/Home.tsx` | Play opens it |

The game is drawn by the native game's renderer ("The frame"): each step
that sees the game's `Swap` draws the newest sealed frame on the canvas,
and the animation frames between draw the display frames between ticks.
A browser without WebGPU (`navigator.gpu`) keeps its canvas: the worker
runs the same module with no device, which installs no renderer, and the
room's hint line says nothing is drawn (`onNote`). So does a `h2rt_gpu` that rejects.

A panic traps the worker with only "unreachable". Its message goes to the
log first, as `panic: …` (`host::log_panics`, `src/host.rs`): the page's
first entry sets the hook, `h2rt_gpu` with WebGPU and `h2rt_init` in every
worker, so a run with no device logs it too. The worker then logs the
trap's wasm frames as `where:` (`frames` in `gameWorker.ts`).

The runtime installs no `tracing` subscriber (`logging::init` is boot's
and the CLI's), so a `logging::warn!` in the browser reaches no log. The
world load (`native-world load`) therefore sends its error down its stage
channel (`StageReady::Failed`, `report_load` in
`crates/extensions/game/src/native_world_glue.rs`), and the frame's
publish panics with it (`MapState::publish` in `native_world_setup.rs`):
`one_frame: <map> BSP <n> load failed before publishing the world: <why>`.
A load that ends with neither its world nor a reason panicked (its own
`panic:` comes first) or never ran.

## Building it

`scripts/game-web.sh` builds both modules, release, for
`wasm32-unknown-unknown` into `web/public/halo2/game/` (ignored by git): the
runtime with feature `draw` and `--export-table --growable-table` (the
page binds imports from and adds handlers to its table), then
`wasm-bindgen --target web --keep-lld-exports` over it (without the flag
it drops `__indirect_function_table`, which its own glue doesn't use; the CLI at the lock's `wasm-bindgen`
version, 0.2.130) as `web_runtime.js` and `web_runtime_bg.wasm`; the
lifter with `--max-memory=4294967296` as `lift_web.wasm`. The glue keeps
the module's own exports: the worker takes the raw `h2rt_*` functions,
`memory` and `__indirect_function_table` from what its init returns
(`liftedRun.ts`, `functionTable`). The runtime links zstd's C (through
`zstd-sys`, for film and snapshot), which takes a clang with the
WebAssembly backend and an `llvm-ar` that indexes wasm objects: the script
sets `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown` to
Homebrew's LLVM on macOS (Apple's clang has no wasm backend and Apple's
`ar` writes an empty archive, so the link fails on undefined `ZSTD_*`) or
to `clang` and `llvm-ar`/`llvm-ar-NN` on PATH, unless they are already set.
On live.forbes.red the two `.wasm`
files are blobs and the glue a static asset ([web-play.md](../../apps/h2-web/web-play.md#heavy-files)). The Pages workflow runs it
with `continue-on-error`; without the modules the room's failure message says they are not
in the build.

## Services

`services::attach` (`src/services.rs`) is the one call `WebMachine::init`
makes after the kernel has its VFS. It installs what the host's boot
installs around the kernel, in the boot's order, with no thread, clock or
device under it. Without feature `services` it does nothing.

| Service | Installed as | Host counterpart |
|---|---|---|
| D3D and the renderer | boot's: `game::render_glue::install_game` on the page's device with feature `draw` ("The frame"), else `install_headless` (the guest's D3D entries and frame wait); their vblank as the 60 Hz source; `frame_wait::on_swap` counting the game's present (`game::presents::present`) and raising the machine's `PresentSignal` | the same `render_glue` calls, `presents::install` |
| DirectSound | `dsound::register`, `dsound::xwma::register` (tables from the XBE), a 48 kHz `audio::Mixer`, `Hle::spawn_output` with `Pacing::Logical`, the completion DPC; the mixer set up as boot's audible path sets it (`game::plan::setup_audible_mixer`: HRTF and distance reverb from the page's switches, the medal announcer's lines, the Pogo Stick's sounds, the `audio.meter` meter fed from the output's tap) | `game::dsound_glue::install_parts`, then the same `setup_audible_mixer` |
| XAPI | `xapi::register` over `xapi::VfsStorage` on the kernel's VFS, an `InputManager` with `PagePads` as its one backend | `game::xapi_glue::register_with` |
| Content | `content::mount` before the kernel's VFS mounts (`services::content_disc`): the baked packages' list entries and map variants handed to the game, and the disc served through their rewrite with the kits on the page's inputs ("Content") | `boot::packages::at_boot`, the same `workspace::serve` calls |
| Movies | `game::movies_glue::install_from_disc` (`bink-hle` with `playback`, not `transcode`): the disc's `.bik` files the kernel's VFS serves (`vfs::FileSource::Stream`), read a packet at a time through the shared disc reader and decoded in Rust, sound into the DirectSound mixer, the picture through the player's native draw; skip mode (`register_skip`) when the disc has none ([bink-hle.md](../../platform/bink-hle/bink-hle.md#host-integration)) | `game::movies_glue::install`, which adds the transcode fallback |
| Feature plan | `game::plan::register_game` with the page's services ("The feature plan"), built and installed with `hooks::Registry` | the same functions in `boot::run_hosted_with_live` |

### The feature plan

The browser builds boot's plan, from boot's functions, with the page's
services where boot passes the host's. `game::registration`
(`crates/extensions/game/src/registration.rs`) holds `register_core` and
`register_late`, which boot calls (re-exported as `boot::registration`,
with the plan's checks against the lift in
`crates/apps/boot/src/registration/`); `game::plan` holds the rows boot adds
outside them that every player's game runs, `register_render_stream` and
`register_sim`, and `register_game`, a player's game from all of them in
boot's order: `register_core`, the render stream, `register_late`, Forge
(`registration::local_forge`), the simulation (`SimNative`, the lightmap
store), the viewer skips and, in a `gpu` build that presents, the frame
step (`RenderFrame`). `services::install_plan` calls `register_game` with
`registration::profile_switches(Switches::defaults(), false)` under
`plan::browser_switches`, which turns Firefight and Forge off: each needs a
kit built from the disc into a data root (the table under "Content"), and
no pre-built kit comes from Live. So the lobby offers neither mode
(`lobby_tabs::Present`), the main menu has no FIREFIGHT row, and their
pages and content packages are left out; the game shows nothing that
cannot start. The plan takes these services:

| Service | The page's | The native host's |
|---|---|---|
| Files | the kernel's VFS, the disc served through the baked content set ("Content"); the settings from the page's kept `settings.toml` text (`page_settings::store`, `plan::text_settings`: one store for the plan and the renderer's rows and frame rate, each save into the text, "Kept between visits"); no data root | the VFS, the settings store, `<data>` and its packages |
| Network | the transport every Live client sends through: the worker's synchronous requests and its WebSockets (`net::install`, "The network"); the Live HLE when the page gives `live` (`install_live`: `live_glue::install_configured` with the page's server and accounts, at 127.0.0.1:3074, no map gate), else none; no telemetry transport; with option `agent=1` the agent with no listener, its connections relayed by the worker ("The agent API"), else none | the Live HLE over ureq, tungstenite and UDP sockets, telemetry, `H2_AGENT` |
| Pads | XAPI over `PagePads` | XAPI over the host's backends |
| Presenter | the canvas: with feature `draw` the plan is the `gpu` profile (`game/gpu`), the renderer and its glue are boot's (`render_glue::install_game`), and the frame step, the scene step and the native stages are in it; a `draw` build given no device installs no renderer and passes `presents: false`, so its plan has no frame step; without `draw` the plan is the Slim profile, as a native build without `gpu` | the window |
| Clock | the page's (`PageClock`, "The host clock") | std's |

The renderer is installed the way boot installs it, in boot's order:
`services::attach` calls `render_glue::install_game` (with feature `draw`
and a device) or `install_headless` first, before DirectSound, XAPI and
the plan, so the plan's hooks wrap the D3D entries and the native stages'
overrides as they do natively. `install_game` makes the renderer, the
frame owner's mailbox and the seal observer (the world marks, the
captures and the probes with it), and installs every native stage's glue
(the world, objects, decals, particles, first-person, world layers,
targets, flares, fog and cinematic producers, the HUD blit). The page
passes:

| Argument | The page's | Why |
|---|---|---|
| device, presenter | the canvas's (`services::draw::prepare`, before `WebMachine::init`) | the frame owner presents on it |
| output | the canvas's size, read live (`services::draw::resize`) | the window's size natively |
| options | the plan's settings store's Graphics rows over the page's options, read live (`render_glue::graphics_rows`, `services::draw::set_options`): a row changed in the in-game Graphics page draws from the next frame | `render_glue::render_options`: the same rows over the `H2_*` launch options |
| fps | `render_glue::frame_rate` over the plan's settings store | the same row; only the native owner's display frames read it |
| loading_screen | `true` | as a played window; the loading screen thread is native only, so the page draws none |
| profile | `run_plan::compiled_render_hooks()`, `film::RenderHooks::Gpu` in the `gpu` build | boot's with no film |

Only the frame owner is a host service. On wasm32 `install_game` hands it
to the page (`FrameOwner::into_page`, taken with
`render_glue::take_page_frames`), and `services::draw::PageDraw`, which
`services::draw::take` gives the page after `WebMachine::init`, draws each
sealed frame in the step that saw its `Swap`. Natively (the host test)
`install_game` starts the owner's thread, which draws the same frames from
the same mailbox; `PageDraw` then holds what was installed and counts the
presents. The pipeline archive follows `gfx::options` (`pipeline_cache`,
none in `GfxOptions::web()`), and the present count keeps no wall-clock
history on wasm32 (`presents::keep_present_history(false)`: std's
`Instant` is not the worker's).

What boot adds around the two calls for its host alone stays out: the
Theater, the render aspect (the window's size), the lab takeover, the host
metrics, film and lockstep runs, the light host and `h2 sim`.

### Content

The game's content packages reach the browser as they reach the native
game: baked into the module and served through one rewrite of the disc
([studio-redesign.md](../../apps/studio/studio-redesign.md), "How the game
consumes packages"). `build.rs` writes the table of every package under
`content/` (the one `crates/apps/boot/build.rs` writes), so the module
carries our packages with no file read and no site file; nothing from the
visitor's disc is baked. `content::mount`, called by `WebMachine::init`
through `services::content_disc` before the kernel's VFS mounts, does
what `boot::packages::at_boot` does, with the same functions:

1. The set: the baked packages over no data root
   (`workspace::GameSet::baked_only`, what `GameSet::read` gives over an
   empty one), a package whose feature the plan's switches turn off left
   out whole (`services::page_switches`, the plan's own).
2. The set items (`workspace::serve::install_entries`): the `variant`
   items as the built-in list entries, the `map-variant` items in the map
   variant store.
3. The disc through the set's rewrite (`workspace::serve::rewrite`, a
   `vfs::RewriteBackend` over the disc): the per-map items (our screens,
   settings pages and skins on mainmenu, the pogo stick on every
   multiplayer map, and the rest), the pogo stick's weapons and the
   superbounce HUD font read from what the game is served, and the kits.

The kits (`workspace::kits`), on the page's inputs:

| Kit | Package | Input here | Served |
|---|---|---|---|
| `glyphs` | `core` | the page's button icons (`game::icons::Icons`, auto) | every font file with the icon sets, then the bot mark's gear, the Mods list's marks, the HUD's arrows and rings and the superbounce medals (`game::bot_mark`) |
| `campaign-cards` | `halo1` | none: the cards are found under a data root | mainmenu without level pictures, as a native boot with no campaign |

The HUD kit's HUDs (`hud` items) are compiled into `hud-kit-core` and
reach the browser with the plan.

The rewrite keeps no cache, where the native one keeps its built maps
under `<data>/packages/cache/`: each map a package is for is built in
memory on its first read in a visit, and the `vfs::RewriteBackend` holds
it as natively.

What needs a data root does not reach the browser, and is named here
rather than left out silently:

| Native | Why not here |
|---|---|
| `map` and `map-patch` items built to `<data>/maps/` before the VFS mounts (`boot::packages::prepare_maps`; the content stage, `content/stage`) | the build writes map packages under the data root, which `new_maps::install_at_boot` then installs to `T:\$c` |
| `convert` items (the Halo 1 maps, the Map Pack) | their input is a second disc and their output is under the data root |
| Forge's session kit: a Forge-mode start builds the map with the `forge_kit` recipe (`game::map_variant::pick_kit`, boot's `forge_maps::DiscMaps`, feature `test-maps`) | `forge_build` reads the disc by path and writes the built package to `<data>/maps/forge-*`; boot installs the builder outside the plan. Forge is switched off in the browser (`plan::browser_switches`), so no Forge start is offered |
| Firefight's ground (`firefight_kit::ground`, boot's `ground_builder`, feature `test-maps`) | the same: a build over the disc's maps into the data root. Firefight is switched off in the browser with Forge |
| Saved map variants and Forge documents (`forge::files`, `<data>/map-variants/`) | `forge::files` writes with `std::fs` (temporary files, hard links, `canonicalize`), which has no file system on wasm32; a Files seam over OPFS is the next step |

### The agent API

On the dev server the page's game answers `h2 agent`
([agent-api.md](../../extensions/agent/agent-api.md#the-browser-game)).
With option `agent=1` (`services::want_agent`, which `h2rt_init` sets
from the options before the machine) `install_plan` passes
`Host::agent`, so `register_game` adds the agent as boot does for a
recording, with no listener (`AgentSource::Relayed`). After the plan's
install `services::agent::configure` gives it what boot's loop gives its
agent: the plan for `features.list`, `ui.stack`, `game.menu`, answers
between slices only when the plan left the tick observer out, and the
browser's gate (`crate::agent::browser_gate`, `src/agent.rs`), the methods
a worker with one thread, no files and no std clock can answer.

The worker carries the dev server's connections to
`h2rt_agent_open`/`line`/`close` and serves after each step and each
message (`h2rt_agent_serve`). Pause and step are refused: holding the
game inside a tick would hold the worker's one thread.

### Kept between visits

The worker keeps two files in the origin private file system, beside the
lifted module (`web/src/halo2/gameKeep.ts`, over `liftCache.ts`'s
`opfsStore`), and hands both back at the next boot:

| File | Holds | Out of the runtime | Into it |
|---|---|---|---|
| `h2-saves-<SHA-256 of default.xbe>.bin` | the hard disk's E: and C: as a store blob ("Interfaces", Storage): the saves and profiles, for that disc | `h2rt_saves()` after a step | `h2rt_init`'s `saves` |
| `h2-settings.toml` | the game's `settings.toml`: every settings page, the skulls, the HUD position, the Graphics rows, per-profile values; one for every disc | `h2rt_settings()` after a step | `h2rt_settings_load` before `h2rt_init` |

The plan's settings store holds the file as text
(`settings::Store::load_text`, [settings-menu.md](../../formats/settings/settings-menu.md#where-settings-persist)):
each save edits the text and moves its revision, and `page_settings::changed`
hands the text out once per move.

The worker offers each copy to a keeper
(`keeper` in `gameKeep.ts`), which writes the newest copy two seconds
(`KEEP_EVERY`) after the first change it has not written, so a stream of
changes is written every two seconds and not each step. It writes what
waits at once when the page hides (`{ op: "visible", visible: false }`)
and when the machine ends or quits.

A write is a temporary file moved over
the entry, as the lifted module's is; one that fails (quota, a private
window) loses only that copy, and the next change writes again. No store
(a browser with no origin private file system) keeps nothing and boots
with an empty hard disk and every setting at its default.

### The host clock

`timeline::host_clock` (`crates/runtime/timeline/src/host_clock.rs`) is
the monotonic and wall clock the code shared with the native host reads:
the tick driver's ledger (`engine::sim_tick`), the sound phase's time
(`sim_sound::entries`), the sound seed's `time(0)` (`sim_sound::lifecycle`)
and the lightmap store's load time (`engine::sim_lightmap`). The world
marks' API reads it too: `gfx::world_lines` (`ImageMarks`, `ImageSamples`,
`probe`), the editor lease behind it (`agent::editor`) and the window's mark
overlay (`app::overlay`) take and return its `Instant`, so a lease deadline
or a probe's present time means the same on the page.

Natively its
`Instant` is std's and `since_unix_epoch` reads `SystemTime`, so host
timings do not change. On wasm32 both read the `Source` installed by
`h2rt_init` before the machine is made: `PageClock::install_host_clock`, the
page's `performance.now()` and `Date.now()`. None of it drives the game: the
kernel's logical clock does.

`services::service` runs between steps (`h2rt_service`): `xapi::service_input`,
then `Output::advance_to` at the kernel's logical time. `services::GuestRam`
is a read-only `guest_layout::memory::GuestMemory` over the runtime's guest
(virtual addresses, through the same translation the lifted code uses), for
what the page reads between steps; the frame step reads the guest from
inside its hooks, as on the host.

### Input

A worker has no Gamepad API and sees no key or mouse events, so the page
(`web/src/halo2/LiftedGame.tsx`, `web/src/halo2/pageInput.ts`) reads them
and posts them to the game worker once per animation frame
(`{ op: "input" }`). The worker hands them to the runtime before the next
step (`give` in `web/src/halo2/gameWorker.ts`):

- **Pads.** Each browser pad in the standard mapping becomes an Xbox report
  (`padWords`): A, B, X, Y and the triggers by pressure, LB as White and RB
  as Black (the host keyboard's bumpers), Back, Start, the stick clicks and
  the d-pad as bits, the y axes turned up. Each pad keeps a port from the
  read it connects on until it unplugs (`PadPorts` in
  `web/src/halo2/padPorts.ts`, keyed by `Gamepad.index` and `id`): a new
  pad takes the lowest free port, an unplugged pad's port stays empty and
  the others stay where they are, and a fifth pad waits for a free port.
  The page holds one map (`padPorts`) for whatever shows the ports. The
  reports go to the runtime through `h2rt_pad`. `PagePads`
  (`crates/platform/input/src/backend/page.rs`) is their backend: a slot
  with a report is a connected pad on that port, an empty slot is
  unplugged, and reports are already in Xbox units
  (`HostPadState::from_gamepad`, no deadzone).
- **Keyboard and mouse.** Keys go by their DOM `KeyboardEvent.code`
  (`h2rt_key`), mouse buttons by `MouseEvent.button` (`h2rt_mouse_button`)
  and pointer-lock motion as summed CSS pixels (`h2rt_mouse_motion`) to the
  host's own `KeyboardMouse` with the default bindings
  (`input::bindings::Bindings::default`: WASD, mouse look, Space jump, left
  button fire, Escape Start, Tab Back). `KeyboardFallback` merges it over
  the first pad, as the desktop app's player one does
  (`services::install_xapi`). A click on the canvas focuses it and captures
  the mouse; the browser's Escape lets the mouse go, and the next Escape is
  the game's Start. The room's Back and Esc leave the game.
- **The room's view control.** In the room (`viewTaken`), Backquote and a
  PlayStation pad's touchpad click (`viewButton`) switch between the couch
  and full screen and never reach the game; neither is a control of the
  game's, so it keeps Tab and every pad's Back
  ([web-room-tv.md](../../apps/h2-web/web-room-tv.md), "In the game and watching it").
- **The tube.** `{ op: "tube", on }` asks for the picture: the page sends
  the tube's 640 by 480 as the size, and after each step that presented a
  frame the worker transfers an `ImageBitmap` of the canvas, flipped
  bottom row first, as `{ kind: "picture" }`, one on its way at a time.
- **Focus.** Input reaches the game only while it has focus
  (`gameFocused`): the tab shown, the window focused, and focus on the
  canvas or nothing, or the mouse captured; never while a control of the
  page's own has it. When focus goes, every held key and button is let go
  (`h2rt_input_release`), and connected pads report at rest, so the game
  sees no pad come or go.
- **Button icons.** The prompts follow the device in use, as on the host
  ([button-icons.md](../../platform/input/button-icons.md), `auto`): the disc's fonts
  are served with every icon set by the `glyphs` kit ("Content",
  `services::content_disc`), and
  `game::icons::install` hooks the glyph lookups with the page's keyboard
  as its last-used device. Each pad's name is the browser's `Gamepad.id`
  (`h2rt_pad_name`, `PagePads::set_name`), so `input::active::pad_kind`
  tells a PlayStation pad, by name or by Sony's USB vendor `054c`, from
  an Xbox one.
- **Short taps.** The worker holds a press at least three steps (50 ms at
  60 Hz) before it passes the release: the game reads A, B, X and Y over
  more than one poll, and a tap can begin and end between two steps.

`input` builds without default features: no gilrs, no GameController, no
HID.

### Sound

`dsound` with `playback` and logical pacing renders on the page's step:
on wasm32 `Hle::spawn_output` starts no output thread and never opens the
sink (`crates/platform/dsound/src/output.rs`), so the sample tap
(`Output::tap_samples`) is the output. It feeds `services::Pcm`, a ring of
one second of stereo at 48 kHz that drops the oldest frames when the page
falls behind. The worker moves samples out with `h2rt_audio_take` and
posts them to an AudioWorklet, which plays them; the worklet is the page's.

### The frame

The frame step runs inside the guest, in the plan's `gpu` profile
(feature `draw`): `FrameSceneStep` begins a scene at `render_views` and
seals it after `render_frame_and_present`, whose Rust body (`RenderFrame`)
presents. The seal raises `PresentSignal`, and the
step that sees it hands its `Presenter` the frame. With feature `draw`,
`services::draw::PageDraw` is that presenter: the seal observer
`render_glue::install_game` installed turns each sealed scene into a
`native_render::Frame` on a paced mailbox, and on wasm32 `present`
applies the canvas's size and rows and calls `PageFrames::frame`, which
draws and presents the newest, or the blend toward it, through the native
frame owner's display-rate loop (`display_rate::Display::at_swap`).

At an animation frame where no step presented the worker calls
`h2rt_draw` (`WebMachine::draw_between`, `Presenter::between`):
`PageDraw` calls `PageFrames::idle`, the owner's idle turn
(`Display::idle`) on the page's clock. It draws and presents the display
frame between the last two ticks when one is due, with each view's
camera blended ([frame-scene.md](../../rewrites/frame-scene/frame-scene.md),
section 7).

The loop's rate is the Frame Rate row (`graphics.fps`) read
from the plan's settings store (`render_glue::frame_rate`, as natively).
The browser starts the row at uncapped (`services::browser_frame_rate`)
when the kept settings set none; a row the visitor kept or sets wins
("Kept between visits"). Uncapped, a 60 Hz display draws a frame between at about every other animation
frame and a 120 Hz one at three of every four; at 30 none is drawn.

The worker, once its canvas is up and
before `h2rt_init`, calls `h2rt_gpu` (`src/page_gpu.rs`), which sets
`gfx::options::GfxOptions::web()`, makes the device
(`GfxContext::for_offscreen_canvas`, `gfx::Presenter::new` at the
canvas's size) and passes it with `services::draw::prepare`; `h2rt_init`
then takes the presenter with `services::draw::take` and sets it with
`WebMachine::set_presenter`.

`tests/retail_boot.rs` built with `--features draw` takes the same path
on the host: a headless device (`gfx::GfxContext::headless`) and an
offscreen sink presenter at 640x480 (`gfx::Presenter::sink`, as boot's
`H2_BOOT_GFX` headless renderer), `prepare` before `WebMachine::init` and
`take` after, so the run installs `install_game` and runs the page's
whole plan, the frame step and the world layers included, with the
frame owner's thread drawing.

### Host services for the game crates

`game` and `boot` build for wasm32 with every feature; only their host
services differ ([wasm32-port.md](wasm32-port.md), "Host services").

Files: the host-side readers (`game::native_map`, `game::map_override`,
`game::hot_glue`, the rules' sound lookup) read the disc through the page's
reader. `storage::open_disc` mounts the disc with `vfs::DiscBackend::shared`
over `storage::SharedDisc`, the page's `File` behind a lock, so
`Vfs::file_source` gives each disc file as a `vfs::FileSource::Stream`: its
extent in the image, read through the same `SharedDisc` the guest's reads
use ([storage.md](../vfs/storage.md), "Filesystem implementations"). A
disc file the content set rewrites as an overlay (mainmenu.map, for the
UI's screens, and the multiplayer maps) is a `vfs::FileSource::Spliced`
whose base is that `Stream` region, so the native map loaders (world,
lights, post, objects, all through `game::native_map::open`) open it by its
slot path as natively, with no host disc path. The partitions are
`MemoryBackend`s and have no source outside the VFS.

Two seams are this crate's to fill:

- Code loading: `recomp::set_loader` takes the `Loader` that `boot`'s
  `load_module` calls in the browser. Its job is what `WebMachine::init`
  does with the lifted module today (`lifted::register` over the
  registry, `TableHandlers` at `base`), returning a `recomp::Module` with
  the entry and resume counts. It is not installed yet: the machine
  registers the module itself and does not run through `boot`.
- The network: `live_net::page::set_transport` takes the page's transport
  (`live_net::page::Transport`); `services::attach` installs the worker's
  (`net::install`, "The network").

### The network

`src/net.rs` implements `live_net::page::Transport` for every Live client
in the browser (`live_net::http`, the co-op relay's `RelayLink`), over
six `h2rt` imports that `web/src/halo2/liveNet.ts` answers, raw or
wasm-bindgen as the others are (`src/host.rs`):

| Import | Does |
|---|---|
| `net_http(ptr, len)` | sends the request at `ptr` with the worker's synchronous `XMLHttpRequest` (`responseType` `arraybuffer`, the request's timeout) and returns its answer's length; the step waits for it |
| `net_http_take(ptr, len)` | copies that answer to `ptr` |
| `net_ws_open(id, ptr, len)` | opens a `WebSocket` to the URL at `ptr` as the runtime's socket `id`; 1 when the constructor refuses it |
| `net_ws_send(id, kind, ptr, len)` | sends a binary (1) or text (2) message on an open socket; 1 when it cannot |
| `net_ws_close(id)` | closes `id` and drops its handlers |
| `net_rtc_open(id, ptr, len)` | opens a WebRTC link with the JSON config at `ptr` as socket `id`: the page's `RTCPeerConnection`, relayed to the worker (`rtcProxy.ts`, `rtcPage.ts`); `net_ws_send` and `net_ws_close` take it ([webrtc-peers.md](../../live/live-hle/webrtc-peers.md)) |

The wire is little-endian, a string or byte block a `u32` length and its
bytes. A request is the method, the URL, the headers (a count, then each
name and value), the timeout in milliseconds (0 for none) and the body. An
answer is 1, the status, the status text, the final URL, the headers and
the body, whatever the status; or 0 and why it never reached the server,
which `live_net::http` reports as a transport error.

A socket's events (open, a binary or text message, error, close with its
code and reason) fire only while no step runs. `liveNet.ts` copies each
into a block of the runtime's and calls `h2rt_net_event`; `net::Sockets`
queues it under the socket's id. During a step `try_recv` takes the oldest
and never blocks. Sends made while a socket connects wait in it (256 at
most) and go when it opens, in order; a close comes after everything
received before it, once, and later calls fail. A socket keeps 4,096
received messages; past that the oldest go, which a datagram path (the
relay) survives.

A browser's WebSocket cannot send request headers. A client that opens a
socket with `Authorization` gets a ticket instead (`net::ticket_url`):
for `wss://<live>/v1/sessions/<id>/relay` the transport posts the bearer
to `/v1/sessions/<id>/relay/ticket`, for a dedicated host's
`wss://<live>/v1/hosts/<lease>/tunnel` to `/v1/hosts/<lease>/tunnel/ticket`,
and opens the socket with `?ticket=<ticket>`, which admits one upgrade
([live-api-social.md](../../live/live-server/api/live-api-social.md#co-op-relay),
[Tunnel tickets](../../live/live-server/dedicated-host/dedicated-host-ops.md#tunnel-tickets)).
Any other socket with `Authorization` (the telemetry ingest) is refused
with that reason; other request headers are not sent.

`XMLHttpRequest` follows redirects itself,
so a request's `redirects(0)` does not hold, and headers the browser sets
itself (`Content-Length`, `Host`) are dropped. Live shares the site's
origin (live.forbes.red), so neither needs CORS.

The Live HLE (`crates/live/live-hle`) runs on the page's one thread; the
services call `Hle::tick` between steps (`services::service`):

- Its HTTP worker is a background service (`client::Service::run_worker`,
  `background::serve`, [background-work.md](../background/background-work.md)):
  the commands the game queued reach it at the start of the next step,
  each request a synchronous one. `Hle::tick`, once a step, wakes it only
  when the heartbeat is due (`client::NextPing`, which the worker moves on
  after each ping); the steps between send it nothing. A retry goes at
  once (`pause_for`). A
  host-facing read (`Pending::wait`, `client::Waits::Poll`) runs nothing:
  it takes what is there, keeps an unanswered request, and a read on a
  later step takes its answer
  ([live-client-hle.md](../../live/live-hle/live-client-hle.md#host-facing-reads)).
  `Hle::tick` also reads the joined session every `live_hle::JOINED_FRESH`,
  so a game start's one read finds the host's advertisement in.
- The plan's Live features that poll or wait on threads natively are
  `background::every` jobs here
  ([background-work.md](../background/background-work.md)): the co-op
  pinger and guest watcher (`coop_live::start_watchers`), the Forge
  relay's connector (`forge_glue::link::start_relay`) and the game
  variants' refresh (`game_variants::Refresh`). A sign-in screen's account
  call (`account_setup::Job`) is a queued job. A guest's start asks for its
  host's variant options once (`variant_ext::wait_for_host`).
- With no data root the game variant store is in memory and no saves are
  ported (`game_variants::install`), and the Custom Game browser's filters
  last for the run (`custom_games::browser_filters::install`).
- `Hle::tick` also reads every dedicated host tunnel
  (`tunnel_client::pump`, [Game traffic](#game-traffic)).
- Its timers read the page's clock (`timeline::host_clock`).
- Its random bytes (XNet's keys and nonces) come from the page's seed,
  `live_hle::seed_random`, a xoshiro256** stream (`network::seeded`).
- Its accounts are bytes, `LiveConfig::accounts_json`, read in place of
  `accounts_path`: the site's records are the same (`web/src/state/account.ts`,
  `accountsFile`).
- The region QoS echoes (`client.rs`, a thread each) and the QoS
  measurement (`qos::measure`, UDP) do not run there: the queue ticket
  says `browser` and a probe step sends no samples
  ([Game traffic](#game-traffic)). The browser is never a QoS responder
  (`Hle::guest_ping` starts none), and a co-op ping has no answer.

The title's own sockets are in memory (`crates/live/live-hle/src/host_memory.rs`):
datagram sockets open, bind (port 0 takes a free one) and send, so the
title sees a network. A datagram to a port the title has bound arrives
there; any other is dropped. Stream sockets refuse to connect. Nothing
waits: an empty socket answers `WSAEWOULDBLOCK` and readiness is answered
at once. `live-hle`'s feature `memory-sockets` uses the same adapter
natively, to run a game with the browser's sockets.

### Game traffic

The game's traffic between peers is UDP between the XNet ports
([live-coop-live.md](../../live/coop/live-coop-live.md), section 15.2).
From the browser it goes to a dedicated host through the host's tunnel
over the page's WebSocket (`crates/live/live-hle/src/tunnel_client_web.rs`,
`tunnel_page.rs`), and to any other peer over a WebRTC data channel the
page holds ([webrtc-peers.md](../../live/live-hle/webrtc-peers.md)): a
peer-hosted party or lobby with a native host, or a browser hosting.

| Piece | In the browser |
|---|---|
| Queue | The search's ticket sets `browser` (`sessions.rs`) and each probe step answers with no samples (`client.rs`). Live matches it only onto an ad hoc host on the tunnel, at any distance; the match's region is the native players' choice, or the default region when all are browsers ([Browser players](../../live/live-hle/live-matchmaking-search.md#browser-players)) |
| Open | The join (`client.rs`, `join_dedicated`) calls `connect_tunnel` with the lease's tunnel URL and a `sessions.relay` bearer; the transport buys a tunnel ticket with it and opens the socket. It returns before the host's hello |
| Read | `Hle::tick` calls `tunnel_client::pump` once a step: each connection takes what the page queued (`PageTunnel::pump`), the hello first |
| Join check | The join asks the host's QoS through the tunnel (`qos::query_once` on wasm32 calls `tunnel_client::qos_lookup`): the lookup goes as a frame on channel 2 and the answer, kept 2 s, answers the next lookup. Until then the check says not ready and runs again with the same connection (`DedicatedJoin.tunnel`), for up to 10 s (`DEDICATED_CHECK`), then requeues |
| To the host | A send to the host's advertised address goes out as a datagram frame on its channel, as natively (`network/tunnel.rs`) |
| From the host | A datagram frame goes into the title's socket bound to `1000 + channel` (`host_memory::deliver`), from the connection's own address, which the title sees as the host's (`Network::tunnel_source`) |
| Not offered | The actor channel (its offer is a request header) and the datagram path (no UDP): the match uses retail replication over the WebSocket |
| Peer-hosted | A peer the title registers or looks up gets a link (`network/rtc.rs`): its datagrams and QoS lookups ride the data channel, which `Hle::tick` reads once a step (`rtc::tick`) |

The wire, the host's side and its limits are the native tunnel's
([Host tunnel](../../live/live-server/dedicated-host/dedicated-host-ops.md#host-tunnel)).

## Rules and limits

- Host behaviour is unchanged: the wasm32 paths are `cfg` gates
  (`runtime::window` has no window on a 32-bit host, the timeline's and
  the VFS's clocks are settable cells on wasm32, `dsound` starts no output
  thread there) or default-on features (the `zstd` of `snapshot`, `kernel`,
  `xapi`, `dsound`, `wma` and `audio`).
- Without `zstd`, a snapshot's compressed sections fail with
  `Unsupported`; the browser takes no snapshots.
- The kernel's pacer does not sleep in the machine (`Machine::pacer` is
  `None`): the page asks the same pacer between steps instead ("Pacing").
- One step runs to its end; a guest that never yields within a slice
  holds the worker until `transfers` ends the slice. A slice that spends
  `transfers` does not stop the machine there: the step ends
  (`StepOutcome::Budget`), and the next step runs the background queue
  and services first, then resumes that thread before any DPC or other
  thread (`kernel::Machine::transfer_yields`, `held`; the runner keeps
  the undispatched transfer, `ExecCtx::yield_at_transfer_limit`). That
  is how the game's main thread (thread 2, `application_thread_start`)
  gets on when an async hook body's guest call spins: its atomic
  continuation holds off preemption (`ExecCtx::call_guest_atomic`), and
  what it may be waiting on, a background job, a service or the host's
  clock, moves only between steps here, where natively a thread of its
  own moves it meanwhile. After `transfer_yields` (49) steps in a row
  the thread stops on `TransferLimit`: 50 million transfers with the
  default `transfers`, the budget `h2 run` gives one slice
  ([boot.md](../boot.md)). Natively `transfer_yields` is off and a spent
  budget stops the machine.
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

- The content set's maps are built in memory on each visit's first read
  of a map, with no cache; that a multiplayer map's build fits the
  worker's time and memory has not been measured. `eprintln!` goes
  nowhere, so a package problem or a map served without its packages is
  not shown on the page.

- Audio time and input move once per step, not per slice as on the host:
  a step is a frame at most.
- The feature plan needs the `game` crate, which does not build for
  wasm32 yet ([wasm32-port.md](wasm32-port.md), `game`): `services` and
  `draw` stop there until it does. Its rows run in the browser with no
  thread: one that starts a thread, opens a host file or reads std's clock
  at install or in a hook fails there, and none has been run.
- The movies play from the disc in the module's own decoder, on the step
  that calls `BinkDoFrame`: a 640x480 frame costs what the `.bik` decoder
  costs in wasm32, which has not been measured. The retail player's draw
  (`0x00156960`) is never run: it would begin its screen-quad batch
  (`0x00035b90`) through the D3D device `[0x00407488]`, which is never
  made ([d3d-entries.md](../../rewrites/render-bridge/guest-entries.md)), and read address 0
  at `0x00035c51`. Without a `draw` build's renderer the native draw has
  no display and counts each picture it cannot place.
- The loader takes `LoadOptions::halo2()` without the boot's
  write-combined window (`0xf0000000 | phys`, a boot stopgap in
  `game::render_glue`); a guest CPU blit there faults.
- Gaps that stop a boot: there is no fallback interpreter, so an address
  the table does not cover stops the machine; the cache
  partitions live in memory and are lost unless the page keeps the blob
  (OPFS sync access handles are the next step); `eprintln!` goes nowhere;
  timeline collection must stay off (its gauges read `Instant`); there is
  no flat RAM fast path, so every guest access is an import call.

## Evidence

- **Run** (Chrome, Apple GPU, the retail disc picked on the page, `bun
  run dev:halo2`, `scripts/game-web.sh`): the `draw` build loads, the
  worker lifts or takes the cached module (136.4 MB), boots in 0.2 s, and
  steps through the loading screen into the title screen ("press start to
  continue"), presenting more than 1600 frames with no trap and no WebGPU
  error in the log. So `wasm-bindgen --keep-lld-exports` keeps the raw
  exports and the table, the `h2rt` imports resolve, the worker has
  `requestAnimationFrame` with an OffscreenCanvas, and boot's plan
  (`game::plan::register_game`) installs and reaches its `Swap`s.
- **Test**: the browser's background queue, services and `recv`, run
  natively ([background-work.md](../background/background-work.md), "Evidence").
- **Run** (Chrome, the same build): with focus on the canvas, Escape is
  Start (the title screen opens the profile list) and Space is A ("Create
  New Profile" opens the name keyboard), each as a tap of under a frame;
  with focus on the room's Back button, ArrowDown leaves the game's menu
  as it was. With the keyboard last used, the profile screen's prompts
  are keycaps ("SPACE Select", "V Back").
- **Test**: `web/test/halo2/pageInput.test.ts`: the standard mapping's
  report, the ports, the focus rule, and held keys let go on focus loss.
- **Test**: `web/test/halo2/liveNet.test.ts`: the network's wire (the
  request `src/net.rs`'s test writes), a synchronous request with its
  headers, timeout and body, a failed one, and a socket's events handed to
  the runtime in order with their blocks freed.

## Not verified

- The network: `src/net.rs` has not been built for wasm32 or run against
  Live, and its host tests (the wire, the queueing between steps, the
  waiting sends, the close, the relay's ticket route; `cargo xtask test -p
  web-runtime -E 'test(net::)'`) have not been run. The ticket route
  tests (`test(ticket)`) pass natively.
- The plan's Live features on wasm32: the `every` jobs, the queued
  account call and the browser branch of `variant_ext::wait_for_host` are
  `cfg` paths that have not been compiled for wasm32 or run in a page. The
  plan registering with Live and no data root is tested natively
  (`game::plan::tests`).
- Game traffic: the tunnel client (`tunnel_client_web.rs`) has not been
  built for wasm32 or run against a host; its connection (`tunnel_page.rs`)
  passes natively with a stand-in socket
  (`cargo xtask test -p live-hle -E 'test(tunnel_page)'`).

- That the adapter's default limits and features cover every native
  stage: only the title screen has been drawn.
- That the `machine` feature, `lift-web` and the game worker build and run
  for `wasm32-unknown-unknown` in CI: CI's wasm32 job checks the machine as
  an advisory step and `lift-web` as a required one; the page contract
  alone (`--no-default-features`) is a required step.
- How far the retail boot gets on the host: `tests/retail_boot.rs`
  reports it through wasmi; it has not been run, so there are no numbers.
- A physical pad and mouse look in a browser: the pad mapping and the
  pointer lock are tested off the page only. The mouse's turn rate against
  the desktop's at the same sensitivity.
- The content set in a browser: that `workspace` and the rewrite build
  and run for `wasm32-unknown-unknown`, that our screens and the `glyphs`
  kit's marks are drawn, and a map's build time there.
- The lift's time and memory in a browser on a cold cache, gameplay past
  the menus, and the cost of an import call per guest access in a
  browser engine.

## Related

- [wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md): the backend and the contract.
- [wasm32-port.md](wasm32-port.md): per crate, what builds for wasm32.
- [web-play.md](../../apps/h2-web/web-play.md): the site and its worker.
- [kernel README](../../../crates/runtime/kernel/README.md): the cooperative scheduler and logical clock.
