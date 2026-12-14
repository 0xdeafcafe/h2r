# The game crates on wasm32

Status: Partly built. `sim-core`, `sim-world`, `frame-scene`, `assets` and `font` are checked for `wasm32-unknown-unknown` by CI's wasm32 check on every push and pull request, as are `gfx`, `native-render` and `scene-extract`; so is `web-runtime` without default features, and `web-runtime` with its machine (runtime, kernel, vfs) and with its services and draw (`--features draw`) as advisory steps; the other crates below are read, not built, for that target.
Code: `.github/workflows/ci.yml` (job `wasm32`), `crates/apps/web-runtime` ([web-runtime.md](web-runtime.md)), `crates/runtime/snapshot/src/compress.rs` (feature `zstd`), `crates/platform/audio/Cargo.toml` (features `snapshot`, `zstd`), `crates/platform/dsound/src/output.rs` (no output thread on wasm32), `crates/platform/input/src/backend/page.rs` (`PagePads`), `crates/engine/engine/src/filter_step.rs` and `camera_mode.rs` (guest-free, outside `runtime-glue`), `crates/platform/assets/src/resource.rs` (`ReaderSource`), `crates/platform/gfx/src/context.rs` (`GfxContext::for_offscreen_canvas`), `crates/platform/gfx/src/options.rs`, `crates/engine/native-render/src/page.rs` (`PageFrames`), `crates/runtime/recomp/src/native_load.rs` and `web_load.rs` (`set_loader`), `crates/live/live-net` (`http`, `page::Transport`), `crates/live/coop/src/relay_web.rs`, `crates/live/live-telemetry/src/server_web.rs`, `crates/live/live-hle/src/tunnel_client_web.rs`, `tunnel_host_web.rs`, `socket_wait_web.rs` and `host_windows.rs`. Tests: CI's wasm32 job and the Pages workflow's check step.
Switch: none.

The browser runs our Rust game built to `wasm32-unknown-unknown`, reading the
visitor's disc ([web-play.md](../h2-web/web-play.md), "Playing in the browser"). This
page is the work list: per crate, what stops the build, what fails at run
time, and the fix. A crate joins the wasm32 check once it builds, so it stays
clean.

| Wave | Crates | State |
|---|---|---|
| 1 | `sim-core`, `sim-world`, `frame-scene` (with `simd`, `x87`, `frame-types`); `assets` (with `gfx` without `gpu`, `tags`, `map`, `mem-watch`) and `font`, for `h2-web`'s boot load ([web-play.md](../h2-web/web-play.md), "The boot load") | in the wasm32 check |
| 2 | `sim-anim`, `sim-havok`, `sim-game`, `sim-sound`, `sim-objects`, `sim-players`, `sim-effects`, `sim-state`, `sim-script`, `map`, `xbe`, `canvas-fit`, `mopp`, `hs`, `audio` without default features | no blocker found by reading; check, then add |
| 3 | `sim-collision`, `tags` (checked through `assets`), `content`, `timeline`, `host-dirs`, `input` without default features | build, with run-time gaps |
| 4 | `gfx`, `native-render`, `scene-extract` (with `engine` without `runtime-glue`, `hud-kit-core`, `guest-layout`, `sim-state`) | in CI's wasm32 check (`ci.yml`) |
| web | `h2-web`, `studio-web`, `lift-web` (the browser's lifter, [web-runtime.md](web-runtime.md)) | in CI's wasm32 check (`ci.yml`) |
| 5 | `runtime`, `kernel` and `snapshot` without default features, `vfs`, `hostfault`, `web-runtime` | the lifted game's runtime ([web-runtime.md](web-runtime.md)); advisory check |
| 6 | `xapi`, `dsound` (with `playback`), `wma`, `audio`, `input` without default features, `bink-hle` with only `playback`, `hooks`, `render-bridge`, `sim-bridge`, `engine` with `runtime-glue`, `game` | the services under `web-runtime --features draw`, which `scripts/game-web.sh` builds and Chrome boots; an advisory step in CI's check |
| 7 | `game` and `boot` with their default features, through `recomp`, `emit`, `live-net`, `live-hle`, `live-telemetry`, `coop`, `film`, `cloud-saves` and `agent` | the host services behind `cfg` ("Host services"); `game` builds with the web runtime's features (`rules`, `movie-player`, `gpu`) and `live-hle`; `boot` and the default features are read, not checked |

## How it works

`wasm32-unknown-unknown` has `std`, but no operating system under it. Most
host calls compile and then fail, so a crate can build cleanly and still
stop at its first file open or clock read.

| Host call | On wasm32-unknown-unknown | Seen in |
|---|---|---|
| `std::fs`, `std::net` | compile; every call returns `Unsupported` | `tags`, `content`, `assets`, `sim-collision`, `mem-watch` |
| `std::process::id` | compiles; panics | `content`, `sim-collision` |
| `std::env::var` | compiles; always unset | `native-render` (`RenderOptions::from_env`: unset is the defaults), `host-dirs`; `gfx` takes `GfxOptions` from the caller |
| `thread::spawn`, `thread::sleep`, `Condvar::wait` | compile; panic (`thread::Builder::spawn` answers an error) | `audio::mix_thread`, `native_render::frame_owner`, `frame_scene::mailbox` |
| `Instant::now`, `SystemTime::now` | compile; panic (the crates the browser runs use `timeline::host_clock`: "Host clocks") | `frame_scene::display`, `input`, `audio::output`, `kernel::pacer`, `timeline`'s gauges; `timeline::now_ns` and `vfs::Timestamp::now` read cells the page's clock sets; the simulation and the world marks (`gfx::world_lines`, `agent::editor`) read `timeline::host_clock`, the page's clock there ([web-runtime.md](web-runtime.md), "The host clock") |
| `Mutex`, atomics, `thread_local!`, `LazyLock` | work, one thread | everywhere |
| `libc::mmap` and other `libc` items | do not exist: a build error unless gated | `runtime` (`Backing::Heap` off unix and Windows), `hostfault` (`Unsupported`), `vfs` (`cfg(unix)`) |
| C sources (`zstd-sys`) | need a C compiler for wasm32: a build error here | `snapshot` (feature `zstd`, default on) |
| `asm!`, `std::arch` | build error unless gated | `sim-core` (gated, with fallbacks) |

The guest-free crates were written for one host thread on a logical clock
([kernel README](../../../crates/runtime/kernel/README.md)), so the threads they
start are host conveniences, not the design. On the web the worker's frame
callback runs the tick, the scene build and the draw in turn.

The draw, from the page's side:

1. Once, asynchronously, before `h2rt_init`, in the worker's call to
   the wasm-bindgen export `h2rt_gpu(canvas, render)`
   (`crates/apps/web-runtime/src/page_gpu.rs`):
   `gfx::options::set(GfxOptions::web())`,
   `GfxContext::for_offscreen_canvas(canvas).await`,
   `gfx::Presenter::new(&ctx, surface, size)`, then
   `web_runtime::services::draw::prepare(ctx, presenter, size, options)`.
   `WebMachine::init` installs boot's renderer on them
   (`game::render_glue::install_game`: the renderer, a paced
   `frame_scene::mailbox::channel`, the seal observer and every native
   stage's glue), which hands the frame owner to the page as
   `native_render::PageFrames` (`render_glue::take_page_frames`). After
   init, `h2rt_init` takes the `PageDraw` over it
   (`services::draw::take()`) and sets it with
   `WebMachine::set_presenter`.
2. Each frame callback: `h2rt_step` runs the guest, and the frame step
   inside it (`render_bridge::scene_step`, hooks the services install, over
   the runtime's guest as on the host) seals a scene, which the seal
   observer publishes as a `native_render::Frame`. The `Swap` ends the
   step, whose presenter calls `PageFrames::frame` to draw and present it
   (or the blend toward it, the frame owner's `Display::at_swap`); a frame
   callback with no present calls `h2rt_draw`, whose `PageFrames::idle`
   draws the display frame between ticks that is due (`Display::idle`).
   `services::draw::resize` and `set_options` (the exports `h2rt_resize`
   and `h2rt_render_options`) run between steps and reach `PageFrames` at
   the next draw. Nothing blocks.

## Interfaces

Per crate. "Build" is what stops `cargo check --target wasm32-unknown-unknown`;
"Run" is what compiles and fails when called.

| Crate | Build | Run | Fix |
|---|---|---|---|
| `sim-core` | none: `lanes.rs` falls back to `lanes::scalar` | checked regions need the host's floating-point exception flags, which wasm has none of | `det/host.rs` `soft`: the status word in software (MXCSR's layout), binary32 operations on the `simd` crate's model, binary64 on wasm's own with inexact proven by integer arithmetic; `soft_flags_match_the_hardware` holds it to the native host's flags (**Code**) |
| `sim-world` | none (deps: `sim-core`) | none | in the check |
| `frame-scene` | none (deps: `frame-types`, `bytemuck`, `serde`) | `Stamp::published` and `display::DisplayLoop` take `std::time::Instant`; `mailbox`'s receiver blocks on a `Condvar` when empty (its publisher never waits) | in the check. A host clock type from the page's `performance.now` in place of `Instant`, and `try_publish`/`try_take` for a one-thread host |
| `simd`, `x87` | none; `Instant` only in benches under `cfg(test)` | none | checked through `sim-core` |
| `sim-anim`, `sim-havok`, `sim-game`, `sim-sound` | none found: deps are `sim-core`, `sim-world`, `simd`, `x87` | none | wave 2 |
| `sim-objects`, `sim-players`, `sim-effects`, `sim-state` | none found: `guest-layout` without `runtime-glue` is `paste` only | none | wave 2 |
| `sim-script` | none found: `hs` pulls `map`, `xbe`, `iced-x86` (pure Rust), `serde_json` | none | wave 2 |
| `sim-collision` | `memmap2` builds its stub off unix and Windows (**S**: the check shows it) | `store.rs` maps and writes a cache file under `host-dirs` | a cache that lives in memory on wasm32, or in OPFS through the page |
| `map`, `xbe`, `xiso` | none: `h2-web` builds them | `map::reader` opens a path | callers use `from_reader`, as `h2-web`'s `PageFile` does |
| `tags`, `content` | none found; `tags/build.rs` runs on the build host; `flate2` uses `miniz_oxide`, pure Rust | 82 and 42 `std::fs` lines; `content` names temporary files with `std::process::id`, which panics | a `Read + Seek` source in place of paths for what the game reads; the writers stay host-only behind a feature. The boot load's reads (`StructureRender`, `Lightmap`, `DecodedTag`) already take a `Map` over any `Read + Seek` |
| `h1-import`, `h1-store`, `h1-map`, `h1-convert`, `h1-campaign`, `level-store`, `weapon-glyph` | none found in their sources; `h1-campaign` pulls `engine`; **U**: the check has not run | none: their reads and writes go through `hostfs`; the clock through `timeline::host_clock`; `h1_import::workers` runs in order on `wasm32`. Left: `h1-objects`, `h1-assets`, `h1-convert` have `std::fs`/`std::env` only under `cfg(test)` | the browser import of Halo 1 ([web-content.md](web-content.md), "Halo 1") |
| `assets` | none found (`gfx` without `gpu`, `tags`, `map`, `png`) | `resource.rs` opens a `Region` by path, which answers `Unsupported` | `ReaderSource` (`ResourceFiles::set_reader`): a selector read from a region of a `Read + Seek` stream, which `h2-web`'s boot load feeds from the worker's `read_at`. In the check |
| `font` | none | none outside tests: `Font::parse` takes bytes | in the check; the boot load reads each font file whole |
| `canvas-fit`, `mopp`, `frame-types` | none | none outside tests | wave 2 |
| `audio` | `zstd-sys` (C) through `snapshot` with `zstd`; `cpal` behind `device` | `mix_thread` starts a thread; `output` reads `Instant` | `--no-default-features` drops both (`snapshot` and `zstd` are features). Output is an AudioWorklet fed from the samples the worker's step renders (`web_runtime::services::Pcm`) |
| `dsound`, `xapi`, `wma` | `zstd-sys` (C) through `snapshot`, behind their default `zstd` | `dsound`'s output thread and its stats clock; `register::spawn_pump` (unused there) | without default features (`dsound` with `playback`). On wasm32 `Hle::spawn_output` starts no thread and reads no `Instant`: logical pacing renders on the step and the sample tap is the output |
| `input` | `gilrs` (default) on wasm32 is web-sys (**S**); the `objc2` crates are Apple-only | `pad_hid` starts a thread; `Instant` (`keyboard`, `remote`) | `--no-default-features`; `backend::page::PagePads`, the four reports the page sets once a frame |
| `render-bridge`, `sim-bridge`, `hooks` | none found: `runtime`, `guest-layout` with `runtime-glue`, `engine` with `runtime-glue`, `native-render` without `gpu` | `scene_step::seal` stamps the publish on `timeline::host_clock`; `map_load::wait_for` reads the clock and sleeps only while a set is loading; the tick ledger, the sound phase and seed and the lightmap load read `timeline::host_clock` | the services' feature plan ([web-runtime.md](web-runtime.md), "The feature plan") |
| `bink-hle` | none: `playback` brings `audio` and the pure-Rust `.bik` decoder (`infinitier_bik_decoder`, GPL-3.0-or-later); `transcode` brings `movies` and the platform decoders | pacing reads `timeline::host_clock`; `BikSource::with_region` opens a host file, which the browser does not use | `playback` without `transcode`: the disc's movies through the shared disc reader in the services ([web-runtime.md](web-runtime.md), "Services") |
| `mem-watch` | none found: `libc` is `cfg(unix)`, `objc2-metal` macOS only, `backtrace` has a no-op backend | the recorder writes files; `Instant` | the recorder is off on wasm32 |
| `timeline` | none found: the Apple and Windows clocks are gated | on wasm32 `now_ns` reads the cell `set_now_ns` sets, and `host_clock` the `Source` the web runtime installs (`PageClock::install_host_clock`); the host-sampling gauges still read `Instant` | collection off in the browser |
| `game` | none with the web runtime's features (`rules`, `movie-player`, `gpu`): `recomp`, the network crates and `zstd-sys` are native-only dependencies or off ("Host services") | installs and hooks that start a thread, open a host file or read std's clock fail; the boot to the title screen runs | built by `scripts/game-web.sh`; its feature plan (`plan.rs`, `registration.rs`) is the browser's ([web-runtime.md](web-runtime.md), "The feature plan") |
| `runtime` | `libc` items gated; `window::VA_SIZE` is 0 on a 32-bit host, so there is no flat window | `hostfault` answers `Unsupported`; guest RAM is a heap block; a contended memory lock and profiling read `Instant` | the web runtime: every access through the checked helpers |
| `kernel`, `snapshot` | `zstd-sys` with default features | `pacer` sleeps and reads `Instant` (off in the browser); a compressed section fails `Unsupported` without `zstd` | `default-features = false` |
| `vfs` | `memmap2`'s stub off unix and Windows (**S**); `libc` and `rustix` are `cfg(unix)` | `HostBackend` and disc mapping need files and a flush thread | `MemoryBackend` for the partitions, `DiscBackend::shared` over the page's `read_at` for D:, its files' `file_source` a `FileSource::Stream` of that reader |
| `host-dirs` | none | every directory is unset | OPFS roots from the page |
| `gfx` | none found: without `gpu` (texture decoding and formats, as `assets` takes it) `naga` is pure Rust; with it, `wgpu` 30's `webgpu` backend over web-sys and wasm-bindgen, with `fragile-send-sync-non-atomic-wasm` on wasm32 so the WebGPU handles keep the host's `Send + Sync` bounds, and `web-sys`'s `OffscreenCanvas` (`Cargo.toml`) | `GfxContext::headless` blocks on `pollster` and is host-only; `readback::try_read_texture` answers an error on wasm32, where a WebGPU map completes only on the event loop | in the check. `GfxContext::for_offscreen_canvas(canvas).await` makes the WebGPU instance (`context::web_instance`), adapter and device on the worker's OffscreenCanvas, and its surface. `gfx::options::set(GfxOptions)` passes the compile workers, pipeline cache and prewarm count in; `GfxOptions::web`, the wasm32 default, is none, off and 0. `compile::Compiler` starts no worker on wasm32 and queues nothing: a draw's `submit` builds the pipeline at once (an admission that only polls `Pending::previous_frame`, as the objects', lights' and decorators' do, sees it from the next frame), a prewarm is left to its first user, and `Pending::get` never blocks; `pipeline_store` writes nothing without a path. `Presenter::acquire` and `Presenter::present` run once per page frame |
| `native-render` | as `gfx`; `background` is `libc` on Linux only; `scene-extract` is a plain dependency | `FrameOwner` blocks on the mailbox and reads `Instant` (its `spawn` is host-only), as does the display-rate loop (`frame_graph::display_rate::Display::new`); `markers::note_drawn` skips its clock on wasm32; the cull and sort read-backs (`cull_gpu::read_back`, `TransparentSort::sort`) are for tests and tools | in the check. `PageFrames` (`page.rs`) is the page's frame owner: `PageFrames::new(Renderer::with_options(ctx, size, options), presenter, receiver)`, then each page frame `set_options`, `resize` and `frame`, which takes the newest sealed `Frame` from a paced mailbox with `try_take`, draws it whole and presents it. No display frames between ticks: their clock is the host's. Options come from the page (`RenderOptions::from_vars` over its values) |
| `scene-extract` | none found: `engine` and `guest-layout` without `runtime-glue` (no `runtime`), `hud-kit-core` (`map`, `tags`, `assets`, `font`, `serde_yaml_ng`) | none of its own: it reads guest memory only through `scene_extract::GuestRead` | in the check. `engine` without `runtime-glue` keeps the players phases' guest-free leaves (`engine::filter_step`, `engine::camera_mode`). The frame step (`render_bridge::scene_step`) runs in the web runtime's guest hooks and reads the runtime's guest as a `GuestRead` (`Ro`); `web_runtime::services::GuestRam` is the same view between steps |
| `emit` | `libloading` (no `Library` off unix and Windows) in `host.rs` and `compile/pgo.rs`, which every `emit.workspace` dependency turns on with the default `host` | `compile::build` and `host_dylib` start clang, which answers `Unsupported` | `host`'s dependencies are native only and `host` and `write_profile` are `cfg(not(target_arch = "wasm32"))`, so `emit` builds with its default features |
| `recomp` | `libloading` in `load_module` and `install_bridge`; `clif` (Cranelift) under `desktop-runtime` | `build` and `tier::prepare` start clang; `tier::build_fast_for` answers an error | `native_load.rs` is native only; on wasm32 `web_load.rs` keeps `Module` and `load_module` over `set_loader`; `clif` and `libloading` are native dependencies ("Host services") |
| `live-net` | none: ureq natively, `serde`, `serde_json` and `url` on wasm32 | every request answers `NOT_CONNECTED` until the page installs its `Transport` (`web_runtime::net::install`, in the services) | the HTTP and WebSocket seam ("Host services") |
| `live-hle`, `film`, `cloud-saves` | `polling`, and `rustls` through `ureq` and `tungstenite` | the title's sockets are in memory (`host_memory.rs`); HTTP answers `NOT_CONNECTED`; the tunnel client and the WebRTC link run over the page's transport | HTTP through `live_net::http`; `polling` and `tungstenite` native only, with the `_web.rs` stand-ins ("Host services") |
| `coop` | `rustls` through `tungstenite` | `UdpLink` answers `Unsupported`; `RelayLink::connect` answers `NOT_CONNECTED` without the page's transport | `relay_web.rs` over `live_net::page::websocket` |
| `live-telemetry` | `rustls`, `ureq`, `tungstenite` in the Live sink | `ServerSink::new` and `for_host` report not connected; the JSONL file sink works | `server_web.rs` |

The lift pipeline builds for wasm32 so the page can lift the visitor's XBE
([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md)): `xbe`, `analyze`, `lift`, `ir`,
`opt`, `emit` (its `host` module is native only, "Host services"),
`wasmgen`, `wasmgen-abi` and
`lift-web` (with `guest-layout`), in the wasm32 check. `emit::par` runs on one thread there. The lifted game runs on
the web runtime ([web-runtime.md](web-runtime.md)): `runtime`, `kernel`,
`vfs` and `hostfault` build for wasm32 under it. Out of scope: the native
code tiers (clang and Cranelift).

## Host services

The browser runs every feature the native game runs. What differs is the
host services under them, and only those sit behind
`cfg(target_arch = "wasm32")`, never behind a feature: `game` and `boot`
build for wasm32 with their default features. A host service's native
crates are target-specific dependencies (`[target.'cfg(not(target_arch =
"wasm32"))'.dependencies]`); its wasm32 side is a seam the page supplies,
or a stand-in with the native API that reports the service as absent.

| Service | Native | Why not on wasm32 | wasm32 seam | State |
|---|---|---|---|---|
| Loading code | `recomp::load_module` opens the module as a dylib with `libloading` (`crates/runtime/recomp/src/native_load.rs`); `emit::host` and `emit::compile::pgo::write_profile` do the same for tests and PGO; `tier::build_fast_for` links Cranelift's objects (`clif`) | there are no dylibs or native code: `libloading`'s items are `cfg(unix, windows)`, Cranelift emits host machine code | `recomp::set_loader(Loader)` (`src/web_load.rs`): `load_module` calls the loader the browser installs, which registers the lifted wasm module's rows as `web_runtime::lifted::register` does. `Module`, the stamps, the tiers' plans and the interpreter build unchanged; `tier::build_fast_for` answers an error | no loader is installed yet: web-runtime registers the module itself, without `boot` |
| HTTP | `live_net::http` is ureq with rustls (`crates/live/live-net/src/http.rs`) | rustls's `ring` has no system random source on `wasm32-unknown-unknown`, and there are no sockets | `live_net::http` has ureq's calls over `live_net::page::Transport::http`, the page's fetch (`src/http_web.rs`, `src/page.rs`); statuses of 400 and up are `Error::Status` as in ureq | `live-hle`, `film` and `cloud-saves` use it. The web runtime's services install the worker's synchronous `XMLHttpRequest` (`web_runtime::net`, [web-runtime.md](web-runtime.md), "The network"); without it every request answers `live_net::NOT_CONNECTED` |
| WebSockets | tungstenite over TCP and rustls: the co-op relay (`coop/src/relay.rs`), the telemetry ingest (`live-telemetry/src/server.rs`), the dedicated tunnel (`live-hle/src/tunnel_client.rs`, `tunnel_host.rs`) | as HTTP; and a browser's WebSocket is message-based and cannot set request headers | `live_net::page::Transport::websocket`: a `WebSocket` that queues whole messages for `try_recv` between steps. The relay (`coop/src/relay_web.rs`) and the dedicated tunnel's client (`live-hle/src/tunnel_client_web.rs`, `tunnel_page.rs`) run over it | the telemetry sink (`server_web.rs`) reports not connected until it runs over the seam; a browser is never a tunnel host (`tunnel_host_web.rs`). The web runtime's transport is the worker's `WebSocket` over `h2rt` imports (`web_runtime::net`); a bearer travels as a ticket (`?ticket=`) for the relay and a host's tunnel, and any other socket with `Authorization` is refused |
| Sockets and their readiness | XNet's sockets (`live-hle/src/host.rs`) and `polling` (`socket_wait.rs`) | no BSD sockets and no `poll`/`kqueue`: `polling` does not build | the socket adapter is in memory (`host_memory.rs`): datagram sockets open, bind and send, a datagram reaches a socket of the title's own bound to its port and any other is dropped, stream sockets refuse to connect, and readiness is answered at once; feature `memory-sockets` uses it natively. `socket_wait_web.rs` opens no readiness source, so the QoS responder does not start | by design: game traffic in the browser goes through a dedicated host's tunnel or a WebRTC link, delivered into these sockets (`host_memory::deliver`, [game-traffic.md](../../live/live-hle/game-traffic.md)) |

## Host clocks

`Instant::now`, `SystemTime::now` and `std::process::id` panic on
`wasm32-unknown-unknown`, so a crate the browser runs reads them through
`timeline` ([web-runtime.md](web-runtime.md), "The host clock"):

| std | Use |
|---|---|
| `std::time::Instant` (type and `now`) | `timeline::host_clock::Instant`: std's `Instant` natively, the page's `performance.now` on wasm32; `Add`, `Sub`, `AddAssign`, `SubAssign`, `checked_*`, `elapsed` and `duration_since` as std's |
| `SystemTime::now()` | `timeline::host_clock::system_now()`, or `since_unix_epoch()` for a duration |
| `std::process::id()` | `timeline::process_id()` (a temp file's name) |

A `clippy.toml` in each crate of the browser's graph makes the three
`disallowed-methods` (`cargo clippy -p <crate>` warns, CI's `-D warnings`
fails). The crates without one run on a host only or keep std clocks on
purpose: `audio` (device output), `game-vr` (the headset's servers and
encoders), `live-proto` (its benchmark), `live-telemetry` (the socket
server), `locate`, `perf`, `scenario-edit`, `movies` (child processes),
`emit` (native compile), `mem-watch` (process sampling), `host-dirs` (a
formats crate cannot depend on `timeline`), `hostfs` and `timeline`. To
read a std clock in a guarded crate that really runs on a host only, put
`#[allow(clippy::disallowed_methods)]` on that item with a comment saying
why it never runs in the browser; a test may do the same. A crate that
gains browser code adds the same `clippy.toml` (copy any guarded crate's).

## Rules and limits

- A crate in the wasm32 check stays clean: a change that breaks its wasm32
  build fails CI's wasm32 check and stops the deploy.
- Host behaviour does not change: a wasm32 fix is a `cfg` gate, a feature
  that is on by default, or a trait the host already implements.
- Features are the same on both targets: only a host service (code
  loading, the network, sockets) is behind `cfg(target_arch = "wasm32")`,
  with its native crates as target-specific dependencies ("Host services").
- No wasm-bindgen in the format and sim crates. `wgpu`'s web backend brings
  it in, so the graphics crates and the page glue over them (
  `web-runtime` with `draw`: `src/host.rs`, `src/page_gpu.rs`) are the
  places it appears (**Design**).

## Not verified

- Wave 1 checks for `wasm32-unknown-unknown` (Pages run for `c5b68b5a8`);
  the other waves are read, not built. `cargo check --target
  wasm32-unknown-unknown -p <crate>` per row settles each "none found".
  `web/scripts/halo2/wasm.ts` still builds `h2-web` without its `boot` feature
  when the full build fails.
- That `memmap2` 0.9 and `backtrace` 0.3 build for wasm32 without features.
- That waves 5 and 6 check clean: their CI steps are advisory until they do.
- That wave 7 checks clean with default features, and `boot` at all: the
  host-service seams are written from reading.
- The telemetry sink does not yet run over the page's transport.
- That the tunnel's browser client and the WebRTC link (`rtc/page.rs`)
  build for wasm32 at their current state and carry a match
  ([web-network.md](web-network.md#not-verified)).
- `wgpu` 30 with WebGPU in a worker's OffscreenCanvas through `gfx` and
  `native-render`: the
  wasm32 check builds them; nothing yet runs them in a browser, so the
  adapter's features and limits against what the stages ask for are
  unchecked.

## Related

- [web-play.md](../h2-web/web-play.md): the site, and the plan this page serves.
- [lifted-to-rust-map.md](../../engine/sim-bridge/lifted-to-rust-map.md): the slices that leave the game all Rust.
- [sim-world-design.md](../../engine/sim-world/sim-world-design.md): the World and its stores.
