# The runtime in the browser

Status: Partly built. The page contract, the in-memory partitions, the step loop, the lifted module's side of the `wasmgen-abi` contract, the browser's lifter, the page's game worker and the HLE services (XAPI, DirectSound, the D3D entries and the frame step, feature `services`; the canvas behind the present seam, feature `draw`) are written, and so is the disc served through our baked content packages with their kits (`content`, feature `services`); that has not been run in a browser. The feature plan is boot's, built by the same functions (`game::plan::register_game`), and the simulation reads the page's clock (`timeline::host_clock`); the plan builds for wasm32 in the `draw` module `scripts/game-web.sh` makes. On the host the retail image lifts and runs to its first unanswered kernel call ("Not verified"); the worker gives the runtime its canvas's WebGPU device (`h2rt_gpu`). In Chrome the retail disc boots through its loading screen to the title screen, drawn by the native renderer on WebGPU ("Evidence").
Code: `crates/apps/web-runtime/src/machine.rs` (`WebMachine::init`, `WebMachine::step`), `src/lifted.rs` (`Lifted`, `register`, `import_table`, `TableHandlers`), `src/exports.rs` (`h2rt_*`), `src/page_gpu.rs` (`h2rt_gpu`, `h2rt_resize`, `h2rt_render_options`), `src/host.rs` (the `h2rt` imports), `src/services.rs` (`services::attach`, `services::service`, `services::draw::prepare`, `services::draw::take`, `services::draw::PageDraw`), `src/page_settings.rs` (`page_settings::store`, `page_settings::changed`), `src/page_accounts.rs` (`page_accounts::accounts`, `page_accounts::take`), `crates/formats/settings/src/store.rs` (`Store::load_text`, `Store::text`), `src/clock.rs` (`PageClock::install_host_clock`), `src/content.rs` (`content::mount`), `build.rs` (the baked packages), `crates/tools/workspace/src/serve.rs` (`rewrite`), `crates/extensions/forge/src/files.rs` (`variants::install_packaged`), `crates/extensions/game/src/plan.rs` (`register_game`), `crates/extensions/game/src/registration.rs`, `crates/extensions/game-render/src/render_glue.rs` (`install_game`, `install_headless`, `take_page_frames`), `crates/engine/native-render/src/page.rs` (`PageFrames`), `crates/runtime/timeline/src/host_clock.rs`, `crates/apps/lift-web/src/lib.rs` (`h2lift_*`), `web/src/halo2/gameWorker.ts`, `web/src/halo2/liftCache.ts`, `web/src/halo2/gameKeep.ts`, `web/src/halo2/LiftedGame.tsx`, `web/src/halo2/pageInput.ts`, `web/src/halo2/padPorts.ts`, `scripts/game-web.sh`, `crates/runtime/vfs/src/memory.rs` (`MemoryBackend`), `crates/apps/web-runtime/src/storage.rs` (`open_disc`, `SharedDisc`), `crates/runtime/vfs/src/stream.rs` (`StreamFile`), `crates/platform/input/src/backend/page.rs` (`PagePads`). Tests: the unit tests in `crates/apps/web-runtime/src/*.rs` (the content set's in `src/content.rs`, the settings' in `src/page_settings.rs` and the accounts' in `src/page_accounts.rs`, feature `services`), `crates/tools/workspace/src/serve.rs`, `crates/runtime/vfs/src/memory.rs` and `crates/platform/input/src/backend/page.rs`, `crates/apps/web-runtime/tests/retail_boot.rs` (ignored, needs the disc), `web/test/halo2/liftedRun.test.ts`, `web/test/halo2/liftCache.test.ts`, `web/test/halo2/gameKeep.test.ts`, `crates/formats/settings/src/store.rs` (`a_text_store_saves_into_its_text_and_loads_back`), `crates/extensions/game/src/plan.rs` (`text_settings_round_trip_a_save`), `web/test/halo2/pageInput.test.ts`, `web/test/halo2/padPorts.test.ts`.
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
            M->>R: h2abi_v1_read/write off the fast path, x87, SSE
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
   `storage::SharedDisc` (read through a block cache, each miss a synchronous `read_at`;
   never loaded whole, [web-content.md](web-content.md#the-disc-and-the-host-readers)) and answers `default.xbe`. The lifter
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

The game runs at a 30 Hz tick whatever the display's rate; the other
frames show the game between ticks, as natively.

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
  the game at 30 ticks a second. Behind (a step still due), the next
  frame runs as the next task (`soon`, `workerFrames.ts`), not at vsync.
- A page more than two ticks behind (`machine::MAX_CATCH_UP`: a hidden
  tab, whose animation frames stop, a long step, a load) counts again
  from the present (`Pacer::max_lag`), rather than hurrying the game
  through the time it lost.
- Steps still end at a present or at the logical frame deadline
  (`frame_hz`, 60), so a tick is about two steps.
- Option `pace=off` steps at every animation frame (a benchmark).

Guest RAM is the runtime's `Backing::Heap` block in linear memory
(`h2rt_ram_base`, `h2rt_ram_len`). A handler makes an access in place where
its frame's fast-memory view allows it ([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md),
"Guest memory"); everything else, a watched page included, goes through the
helpers, where a page, protection or alignment fault is a status.

### The lifted module

`wasmgen-abi` is the contract both sides build against
([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md), "Interfaces"); `src/lifted.rs` is this side of it.

| Part | Here |
|---|---|
| Version | `Lifted::parse` refuses a `h2w_abi_version` other than `wasmgen_abi::VERSION`; `Registry::decode` checks the section's own |
| Imports | `import_table`: `wasmgen_abi::IMPORTS` order, the runtime's `extern "C"` helpers (`runtime::ffi`, `runtime::generated`, `x87::abi::ffi`), `h2w_unsupported_v1` (the string id through the registered strings to `h2shim_v1_unsupported`) and `ir::interp::sse_helper` |
| Registry | `register`: each entry row (function or interior) a generated original (`Dispatch::register_generated_rust`) running handler `index` with selector = address; each resume row against its owner's function entry with its `start`. Checked first: unknown features (all but `FEATURE_IMPRECISE_FAULTS`), a handler index outside the owners, a resume without a function entry |
| Entry table | `register` hands the entry rows, in registry order, to `Dispatch::set_entry_rows`: the runtime keeps its entry table (`runtime::direct::Live`) for them as for a C module's, and turns the preempt word's `IRQ_QUEUED` on. The module's direct calls read it through the context's second word ([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md), "Direct calls") |
| Handler call | `Handlers::call`: the runtime's `CpuAbi` copied into a `Frame` (448 bytes, 16-aligned), the handler `(frame, ctx, start) -> kind` run, the CPU and the `TransferAbi` at `frame::TRANSFER` copied out. `ctx` is the runtime's `ExecCtx`: its first field is its preempt word's address, its second its direct-call block's. A handler's direct callees run on the same frame |
| Fast memory | `with_view`: the context's `FastAccess` (`h2abi_v1_fast_acquire`) at `frame::VIEW` for the call, 0 with `fastmem=off` and on a 64-bit host; its count settled after (`h2abi_v1_fast_release`). Direct callees share the frame, so one acquire and one release cover the chain. Stores in place mark dirty bits the next memory guard publishes to the write watch, as natively. The offsets are asserted against `wasmgen_abi::fastmem` in the wasm32 build (`runtime::ffi::fast_layout`) |
| wasm32 | `TableHandlers`: handler `i` is function pointer `base + i`, a `call_indirect` of the contract's type. The frame comes from a `FramePool`: one spare, taken and given back with an atomic swap each, a fresh one for a nested call |
| Host | `tests/retail_boot.rs`: wasmi runs the module; its imports call the same helpers on a host copy of the frame and the runtime's `ExecCtx` |

## Interfaces

The page (`src/exports.rs`):

| Export | Does |
|---|---|
| `h2rt_alloc(len)`, `h2rt_free(ptr, len)` | blocks for the page to write into |
| `h2rt_imports()`, `h2rt_import_count()` | the helpers' table indices, `wasmgen_abi::IMPORTS` order |
| `h2rt_abi_version()` | `wasmgen_abi::VERSION` |
| `h2rt_disc_xbe(disc)` | the disc's `default.xbe` into the result buffer; 0 or 1 with the error |
| `h2rt_play_map(handle)` | the map file Studio hands over, before `h2rt_init`; it stands in the place of the disc's file of the `play` level |
| `h2rt_init(disc, version, registry, registry_len, strings, strings_len, base, count, options, options_len, saves, saves_len)` | boot; 0 or 1 with the error in the result buffer |
| `h2rt_step()` | one step; returns `StepOutcome::code` (0 presented, 1 frame deadline, 2 budget, 3 exited, 4 stopped, 5 deadlock, 6 host stop, 7 failed, 8 launch) |
| `h2rt_result_ptr()`, `h2rt_result_len()`, `h2rt_saves()` | the last call's result; the saved hard disk's length at its start |
| `h2rt_frames()` | presents the steps have seen so far |
| `h2rt_ticks()` | the kernel's logical clock in 100 ns ticks, as a double |
| `h2rt_due()` | 1 when a step is due now, else 0 ("Pacing") |
| `h2rt_draw()` | an animation frame with no present: the display frame between ticks that is due drawn on the canvas ("The frame"); 1 when one was drawn |
| `h2rt_phase_ns(which)` | host nanoseconds every step so far spent in a phase (`machine::Phases`: 0 the queued background work, 1 guest slices, 2 the present's draw, 3 the frames drawn between ticks); -1 for another `which` |
| `h2rt_disc_stats(which)` | the disc reader's counts so far (`disc::totals`): 0 reads asked of its block cache, 1 their bytes, 2 the page's `read_at` calls, 3 their bytes; -1 for another `which` |
| `h2rt_trip_stats(which)`, `h2rt_trip_targets(on)`, `h2rt_trip_top(n)` | the runner's trips so far by kind, then the transfers made in place, the host calls in place, the slice ends and the limit yields (`runtime::trips::NAMES` order; -1 for another `which` or before init); keep each trip's target from now on (1, clearing what was kept) or stop (0); the `n` busiest (trip, target) pairs as `count trip target` lines in the result buffer, its length ([runner-trips.md](../../runtime/runner-trips.md)) |
| `h2rt_ram_base()`, `h2rt_ram_len()` | guest physical RAM in linear memory |
| `h2rt_settings_load(ptr, len)` | feature `services`, before `h2rt_init`: the page's kept `settings.toml` text (UTF-8; 0 bytes for none) for the plan's settings store (`page_settings::set_text`); 0, or 1 when it is not UTF-8 |
| `h2rt_settings()` | feature `services`, after a step's result is read: the settings text into the result buffer when a save changed it since the last call, its length; 0 (the buffer untouched) when nothing changed (`page_settings::changed`) |
| `h2rt_live_account()` | feature `services`, after a step's result is read: the Live accounts made or recovered in the game's own sign-in since the last call, as an accounts file (a JSON array of entries, each with its private key) into the result buffer, its length; 0 (the buffer untouched) when there are none (`page_accounts::take`) |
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
error): `slices` (20000), `frame_hz` (60), `preempt` (65536, or `off`), `transfers` (1000000), `transfer_yields` (49, or `off`; "Rules and
limits"), `utility_partition` (5), `epoch_100ns` (the page's wall clock), and the game's Live: `live` (the server's `http` or `https`
base URL), `live_accounts` (the accounts file in hex; needs `live`) and `live_seed` (32 bytes in hex; `live` needs it). With `live` the services
install the Live client (`services::install_live`), its accounts held in memory (`page_accounts::accounts`) and "New Account" listed beside them;
without it there is none ([web-play.md](../h2-web/web-play.md), "Xbox Live"). `agent` (`0` or `1`, default `0`) puts the agent API in the plan
(`services::want_agent`, "The agent API"). `pace` (`on` or `off`, default `on`) holds logical time to wall time ("Pacing"). `fastmem=off`
(default `on`) sends lifted accesses through the helpers (Rust's keep the page table).

The renderer (`src/machine.rs`): `PresentSignal::presented` is what the
guest's swap calls (`render_bridge::frame_wait::on_swap`, set by the
services); `Presenter::present` is what the renderer implements to draw
on the worker's `OffscreenCanvas`, called in the step that saw the
present, with `Presented { frame, logical_ticks }`.
`services::draw::PageDraw` implements it over what boot's
`render_glue::install_game` installed ("The frame";
[wasm32-port.md](wasm32-port.md), the draw).

Storage (`src/storage.rs`, `vfs::MemoryBackend`) follows the host's FATX rules.
The versioned `H2RS` blob keeps Partition1 (E:) and Partition2 (C:) files,
directories and partition numbers, omitting timestamps.

Partitions 3 to 5 use `MemoryBackend::new_sparse` for one visit. FATX counts the
file's full length in 16 KiB clusters. Only clusters written with nonzero data
consume memory. Holes read as zero. `grow_capacity` raises the quota in place.

## In the page

| Piece | Does |
|---|---|
| `web/src/halo2/liftedRun.ts` | the messages, the ending step's report's parse, which file boots (a disc image; a game folder can't yet) |
| `web/src/halo2/agentLink.ts` | the agent API on the dev server ("The agent API"): on localhost only, the relay's WebSocket opened before the boot (`agent=1` when it answers), its messages to `h2rt_agent_*`, and `h2rt_agent_serve`'s records back after each step and message |
| `web/src/halo2/liveNet.ts` | the network's `h2rt` imports ("The network"): a synchronous `XMLHttpRequest` per request, the WebSockets by the runtime's ids, each socket event handed to `h2rt_net_event` |
| `web/src/halo2/gameWorker.ts` | the sequence above: the runtime's glue imported, and its module and the lifter fetched from `web/public/halo2/game/` (or where the page names them), their bytes read posted as `download` against their Content-Lengths together (0 when one is missing or the body comes compressed; `sizeOf`, `runtimeWasmUrl` in `liftedRun.ts`) at most every 100 ms; the lift's stages as they start (the lifter's `env.h2lift_stage`, `liftStage` in `liftedRun.ts`), its end and a cache hit posted as `build` (`analyse`, `lift`, `plan`, `lower`, `done`, `cached`); a step that ends in a launch of the dashboard posted as `quit`; the canvas's device given to `h2rt_gpu`, the disc read with `FileReaderSync`, the steps due at each `requestAnimationFrame` (a 60 Hz timer where the worker has none; "Pacing"), on a clock that parks while the page is hidden (`frameClock` in `workerFrames.ts`; the page posts `visible` with `followVisibility`) so a hidden tab draws nothing |
| `web/src/halo2/stepStats.ts` | on a page on this machine (localhost) only: a `pace:` log line every 5 s (wall time against logical time, presents, frames drawn between them and animation frames a second, late and capped frames, and each frame's milliseconds in the step's phases, the service and the draw-only frames, `disc:` the reads asked of the disc reader a second against the page's `read_at` calls, their KiB and their milliseconds a second, and `trips:` the runner's trips a second by kind, busiest first, then the transfers made in place, the host calls in place and the slice ends a second, [runner-trips.md](../../runtime/runner-trips.md)), and each call into the runtime as a `performance.measure` span (`h2rt_step`, `h2rt_service`, `h2rt_draw`) for a Chrome trace; the spans are cleared at each line |
| `web/src/halo2/liftCache.ts` | the lifted module kept in the origin private file system between visits, named `lifted-<SHA-256 of default.xbe>-<SHA-256 of lift_web.wasm>.wasm` (the lifter's hash taken from the deploy's manifest when it names one, [web-play.md](../h2-web/web-play.md#heavy-files)): the lift is a pure function of the two, so a later visit with the same disc and lifter takes the module and skips step 2's lift. Storing an entry deletes the older ones; a store that fails only costs the next visit a lift; `?nocache` on the address lifts anyway |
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
trap's wasm frames as `where:` (`frames` in `gameWorker.ts`) and sends the page the panic's message and place, not "unreachable" (`trapReason`, `liftedRun.ts`).

The runtime installs no `tracing` subscriber (`logging::init` is boot's
and the CLI's), so a `logging::warn!` in the browser reaches no log. The
world load (`native-world load`) therefore sends its error down its stage
channel (`StageReady::Failed`, `report_load` in
`crates/extensions/game-render/src/native_world_glue.rs`), and the frame's
publish panics with it (`MapState::publish` in `native_world_setup.rs`):
`one_frame: <map> BSP <n> load failed before publishing the world: <why>`.
A load that ends with neither its world nor a reason panicked (its own
`panic:` comes first) or never ran.

## Building it

`scripts/game-web.sh` builds both modules, release, for
`wasm32-unknown-unknown` into `web/public/halo2/game/` (ignored by git):

| Output | How |
|---|---|
| `web_runtime.js`, `web_runtime_bg.wasm` | the runtime with feature `draw` and `--export-table --growable-table` (the page binds imports from and adds handlers to its table), then `wasm-bindgen --target web --keep-lld-exports` (the CLI at the lock's `wasm-bindgen` version, 0.2.130; without the flag it drops `__indirect_function_table`) |
| `lift_web.wasm` | the lifter with `--max-memory=4294967296` |

The worker takes `h2rt_*`, `memory` and `__indirect_function_table` from the
glue's init result (`liftedRun.ts`, `functionTable`).

The runtime links zstd's C (`zstd-any` with its feature `c`, for film and snapshot),
which takes a clang with the WebAssembly backend and an `llvm-ar` that
indexes wasm objects. Unless they are set, the script sets
`CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown` to Homebrew's
LLVM on macOS (Apple's clang has no wasm backend and Apple's `ar` writes an
empty archive, so the link fails on undefined `ZSTD_*`), or to `clang` and
`llvm-ar`/`llvm-ar-NN` on PATH.

On live.forbes.red the two `.wasm` files are blobs and the glue a static
asset ([web-play.md](../h2-web/web-play.md#heavy-files)). The Pages
workflow runs the script with `continue-on-error`; without the modules the
room's failure message says they are not in the build.

### Checking a boot

From `web/` with `puppeteer-core` installed, run `bun scripts/halo2/game-boot.mjs --iso ../disc/halo2.iso --out DIR`.
Chrome writes `console.log`, screenshots and `result.json` under `DIR`.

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
| Content | `content::mount` before the kernel's VFS mounts (`services::content_disc`): the baked packages' list entries and map variants handed to the game, and the disc served through their rewrite with the kits on the page's inputs ("Content") | `boot::packages::at_boot`, the same game registries and `workspace::serve::rewrite` |
| Movies | `game::movies_glue::install_from_disc` (`bink-hle` with `playback`, not `transcode`): the disc's `.bik` files the kernel's VFS serves (`vfs::FileSource::Stream`), read a packet at a time through the shared disc reader and decoded in Rust, sound into the DirectSound mixer, the picture through the player's native draw; the guard of the menu's idle movie (`game::attract`) in the feature plan, with `ui.attract` for the agent; skip mode (`register_skip`) when the disc has none ([bink-hle.md](../../platform/bink-hle/bink-hle.md#host-integration)) | `game::movies_glue::install`, which adds the transcode fallback |
| Feature plan | `game::plan::register_game` with the page's services ("The feature plan"), built and installed with `hooks::Registry`; after it `game::community_variants::install_with_live` with the page's Live: the hooks on the localized-string lookup (`0x1a0180`: our variants' names, the matchmaking status, the layout pages' texts, the keyboard's title prompt), the built-in variant list and the description numbers ([community-gametypes.md](../../formats/variants/community-gametypes.md#what-the-code-does)) | the same functions and call in `boot::run_hosted_with_live` |

### The feature plan

`services::install_plan` registers `h1_runtime::Halo1` in `game::plan::Host::games`.
The `draw` feature enables its GPU hooks. `game::hot_glue::install_lightmap_files`
binds the kernel VFS so first-person and world objects can sample lighting
from disc and installed levels.

`game::registration` in `crates/extensions/game/src/registration.rs` defines
`register_core` and `register_late`. Boot re-exports both as `boot::registration`
with the lift checks in `crates/apps/boot/src/registration/`.

The shared `game::plan` module defines
`register_render_stream` and `register_sim` for every player. Its `register_game`
starts with `register_core`, the render stream, `register_late`, Forge
(`registration::local_forge`), the simulation (`SimNative`, the lightmap
store), the viewer skips and, in a `gpu` build that presents, the frame
step (`RenderFrame`). `services::install_plan` calls `register_game` with
`registration::profile_switches(Switches::defaults(), false)`, boot's own
switches. Forge and Firefight are on: a worker of the page's builds their maps
([web-forge.md](web-forge.md)). Our settings screens have the rows of
`video_screen::Switches::PAGE`: Video with Display and Graphics, Fall Assist and
Forge Body; none for the window, a headset, a pad's speaker or voice. The plan
takes these services:

| Service | The page's | The native host's |
|---|---|---|
| Files | the kernel's VFS, the disc served through the baked content set ("Content"); the settings from the page's kept `settings.toml` text (`page_settings::store`, `plan::text_settings`: one store for the plan and the renderer's rows and frame rate, each save into the text, "Kept between visits"), and the browser's data root (`/data`) | the VFS, the settings store, `<data>` and its packages |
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

The game's content packages are baked into the module and served through
one rewrite of the disc (`content::mount`). The data root also supplies
installed levels and their campaign cards. See
[web-content.md](web-content.md#listing-and-loading-the-levels).

### A level Studio hands over

With option `play=<map file's name>` the game starts that level at once, with no
menus (`src/play.rs`, `game_core::level_boot`). `variant`, `time_limit` and
`score` choose a stock game type, `difficulty` a mission's, and `hold=1` leaves
the simulation unmounted until `sim.mount`. `bots` (1 to 15) and `skill`
host the level as a System Link lobby those bots join, as
`game::editor_bots` does natively. Its XNet keys come of `live_seed`, 32
random bytes in hex, which the page gives. A map given by `h2rt_play_map` is
served byte for byte over the content packages' rewrite; without one the
disc's own level goes through it. `forge=1` starts it in Forge
([web-forge.md](web-forge.md#a-start-in-forge)). Saves and settings are neither read nor
kept ([web-play.md](../studio-web/web-play.md)).

### The agent API

On the dev server the page's game answers `h2 agent`
([agent-api.md](../../extensions/agent/agent-api.md#the-browser-game)).
With option `agent=1` (`services::want_agent`) `install_plan` passes
`Host::agent`, so `register_game` adds the agent with no listener
(`AgentSource::Relayed`), and `services::agent::configure` gives it the
plan and the browser's gate (`crate::agent::browser_gate`, `src/agent.rs`).

### Kept between visits

The worker keeps the hard disk's E: and C: (per disc) and the game's
`settings.toml` (one for every disc) in the origin private file system and
hands both back at the next boot (`h2rt_saves`, `h2rt_settings`,
`h2rt_settings_load`). See [web-content.md](web-content.md#kept-between-visits).

### The host clock

`timeline::host_clock` (`crates/runtime/timeline/src/host_clock.rs`) is
the monotonic and wall clock the shared code reads (the tick driver's
ledger, the sound phase and seed, the lightmap store, the world marks'
API and the editor lease behind it). Natively it is std's `Instant` and
`SystemTime`; on wasm32 it reads the `Source` `h2rt_init` installs
(`PageClock::install_host_clock`: `performance.now()` and `Date.now()`).
None of it drives the game: the kernel's logical clock does.

`services::service` runs between steps (`h2rt_service`): `xapi::service_input`,
then `Output::advance_to` at the kernel's logical time. `services::GuestRam`
is a read-only `guest_layout::memory::GuestMemory` over the runtime's guest
(virtual addresses, through the same translation the lifted code uses), for
what the page reads between steps; the frame step reads the guest from
inside its hooks, as on the host.

### Input

The page reads the pads, keys and mouse (a worker sees none of them) and
posts them to the worker once per animation frame; the worker hands them
to the runtime before the next step (`h2rt_pad`, `h2rt_key`,
`h2rt_mouse_*`, `PagePads`). See [web-input.md](web-input.md).

### Sound

`dsound` renders on the page's step: on wasm32 `Hle::spawn_output` starts
no output thread (`crates/platform/dsound/src/output.rs`), so the sample
tap (`Output::tap_samples`) feeds `services::Pcm`, a one-second 48 kHz
stereo ring that drops the oldest frames when the page falls behind. The
worker takes samples with `h2rt_audio_take` for the page's AudioWorklet.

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
camera blended ([frame-scene.md](../../engine/frame-scene/frame-scene.md),
section 7).

Two pictures are the page's own (`services::draw::OwnFrames`), where the
desktop's window draws them from its own thread. While a level loads and the
game has made no frame for 100 ms, `h2rt_draw` draws the loading screen moving
on (`game::loading_host::Host`,
[native-map-load.md](../../engine/native-render/world/native-map-load.md)). From
the moment a match ends for the menu until the menu's own frames are ready, the
canvas is black (`game::return_to_menu`). Both are drawn between steps, so a
step that loads for long without returning holds the last picture.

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

The game crates' host services differ from the native host's only behind
`cfg` ([wasm32-port.md](wasm32-port.md), "Host services"). Files are the
page's disc reader and the in-memory partitions
([web-content.md](web-content.md#the-disc-and-the-host-readers)). Two seams
are this crate's to fill:

- Code loading: `recomp::set_loader` takes the `Loader` that `boot`'s
  `load_module` calls in the browser. It is not installed: the machine
  registers the lifted module itself (`lifted::register`, `TableHandlers`)
  and does not run through `boot`.
- The network: `live_net::page::set_transport` takes the page's transport;
  `services::attach` installs the worker's (`net::install`).

### The network

Every Live client in the browser sends through the worker's synchronous
requests and WebSockets (`src/net.rs`, `liveNet.ts`), the Live HLE runs
between steps, and the title's sockets are in memory. See
[web-network.md](web-network.md).

### Game traffic

From the browser the game's datagrams go to a dedicated host through its
tunnel over the page's WebSocket, and to any other peer over a WebRTC
link. See [game-traffic.md](../../live/live-hle/game-traffic.md) for the
paths and [web-network.md](web-network.md#game-traffic) for the browser's
side.

## Rules and limits

- Host behaviour is unchanged: the wasm32 paths are `cfg` gates
  (`runtime::window` has no window on a 32-bit host, the timeline's and
  the VFS's clocks are settable cells on wasm32, `dsound` starts no output
  thread there) or default-on features (the `zstd` of `snapshot`, `kernel`,
  `xapi`, `dsound`, `wma` and `audio`).
- Without `zstd` snapshots fail (`Unsupported`); the browser takes none.
- The kernel's pacer does not sleep in the machine (`Machine::pacer` is
  `None`): the page asks the same pacer between steps instead ("Pacing").
- One step runs to its end. A slice that spends `transfers` ends the
  step (`StepOutcome::Budget`) without stopping the machine; the next
  step runs the background queue and services, then resumes that thread
  first (`kernel::Machine::transfer_yields`, `held`,
  `ExecCtx::yield_at_transfer_limit`). An async hook body's guest call
  that spins (its continuation holds off preemption,
  `ExecCtx::call_guest_atomic`) waits on work that here moves only
  between steps. After `transfer_yields` (49) steps in a row the thread
  stops on `TransferLimit`, 50 million transfers with the default budget
  ([boot.md](../../runtime/boot.md)). Natively `transfer_yields` is off.
- A lifted handler is a Rust original to the dispatch
  (`register_generated_rust`): each call copies the CPU into the frame and
  back, and opens the `hle call` timeline span. The registry's features
  do not reach `Dispatch::module_features`.
- One lifted module per runtime instance (`h2w_unsupported_v1` reads the last one's strings).
- Audio time and input move once per step, not per slice as on the host:
  a step is a frame at most.
- The feature plan's rows run with no thread: one that starts a thread,
  opens a host file or reads std's clock at install or in a hook fails.
- The movies play from the disc in the module's own decoder, on the step
  that calls `BinkDoFrame`; a frame's cost in wasm32 is not measured. The
  retail player's draw (`0x00156960`) never runs: it would use the D3D
  device `[0x00407488]`, which is never made
  ([d3d-entries.md](../../engine/render-bridge/guest-entries.md)).
- The loader takes `LoadOptions::halo2()` without the boot's
  write-combined window (`0xf0000000 | phys`, a boot stopgap in
  `game::render_glue`); a guest CPU blit there faults.
- Gaps that stop a boot: no fallback interpreter (an address the table
  misses stops the machine), `H2SHIM_UNMODELLED` on an owner the backend
  stubs, `eprintln!` goes nowhere, and timeline collection must stay off.

## Evidence

- **Run** (Chrome, Apple GPU, the retail disc picked on the page,
  `scripts/game-web.sh`): the `draw` build lifts or takes the cached
  module (136.4 MB), boots in 0.2 s and steps through the loading screen
  to the title screen, over 1600 frames with no trap and no WebGPU error:
  the raw exports, the table and the `h2rt` imports resolve, and
  `game::plan::register_game` installs and reaches its `Swap`s.
- **Test**: the browser's background queue, services and `recv`, run
  natively ([background-work.md](../../runtime/background/background-work.md), "Evidence").
- Input and the network: see [web-input.md](web-input.md#evidence) and
  [web-network.md](web-network.md#evidence).

## Not verified

- The network, the content set and the kept saves in a browser: see
  [web-network.md](web-network.md#not-verified) and
  [web-content.md](web-content.md#not-verified).
- That the adapter's default limits and features cover every native
  stage: only the title screen has been drawn.
- That the `machine` feature, `lift-web` and the game worker build and run
  for `wasm32-unknown-unknown` in CI: CI's wasm32 job checks the machine as
  an advisory step and `lift-web` as a required one; the page contract
  alone (`--no-default-features`) is a required step.
- The lift's time and memory in a browser on a cold cache, gameplay past
  the menus, and the fast-memory view in a browser (no profile yet).

## Related

- [wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md): the backend and the contract.
- [wasm32-port.md](wasm32-port.md): per crate, what builds for wasm32.
- [web-play.md](../h2-web/web-play.md): the site and its worker.
- [web-network.md](web-network.md), [web-content.md](web-content.md), [web-input.md](web-input.md): the network; files, content and saves; input.
- [kernel README](../../../crates/runtime/kernel/README.md): the cooperative scheduler and logical clock.
