# The game crates on wasm32

Status: Partly built. `sim-core`, `sim-world`, `frame-scene`, `assets` and `font` are checked for `wasm32-unknown-unknown` by CI's wasm32 check on every push and pull request, and again before each Pages deploy; `gfx`, `native-render` and `scene-extract` by CI's wasm32 check only; so is `web-runtime` without default features, and `web-runtime` with its machine (runtime, kernel, vfs) and with its services and draw (`--features draw`) as advisory steps; the other crates below are read, not built, for that target.
Code: `.github/workflows/ci.yml` (job `wasm32`), `.github/workflows/pages.yml` ("Check the game crates for wasm32"), `crates/runtime/web-runtime` ([web-runtime.md](web-runtime.md)), `crates/runtime/snapshot/src/compress.rs` (feature `zstd`), `crates/platform/audio/Cargo.toml` (features `snapshot`, `zstd`), `crates/platform/dsound/src/output.rs` (no output thread on wasm32), `crates/platform/input/src/backend/page.rs` (`PagePads`), `crates/rewrites/engine/src/filter_step.rs` and `camera_mode.rs` (guest-free, outside `runtime-glue`), `crates/platform/assets/src/resource.rs` (`ReaderSource`), `crates/platform/gfx/src/context.rs` (`GfxContext::for_offscreen_canvas`), `crates/platform/gfx/src/options.rs`, `crates/rewrites/native-render/src/page.rs` (`PageFrames`). Tests: CI's wasm32 job and the Pages workflow's check step.
Switch: none.

The browser runs our Rust game built to `wasm32-unknown-unknown`, reading the
visitor's disc ([web-play.md](web-play.md), "Playing in the browser"). This
page is the work list: per crate, what stops the build, what fails at run
time, and the fix. A crate joins the wasm32 check once it builds, so it stays
clean.

| Wave | Crates | State |
|---|---|---|
| 1 | `sim-core`, `sim-world`, `frame-scene` (with `simd`, `x87`, `frame-types`); `assets` (with `gfx` without `gpu`, `tags`, `map`, `mem-watch`) and `font`, for `h2-web`'s boot load ([web-play.md](web-play.md), "The boot load") | in the wasm32 check |
| 2 | `sim-anim`, `sim-havok`, `sim-game`, `sim-sound`, `sim-objects`, `sim-players`, `sim-effects`, `sim-state`, `sim-script`, `map`, `xbe`, `canvas-fit`, `mopp`, `hs`, `audio` without default features | no blocker found by reading; check, then add |
| 3 | `sim-collision`, `tags` (checked through `assets`), `content`, `timeline`, `host-dirs`, `input` without default features | build, with run-time gaps |
| 4 | `gfx`, `native-render`, `scene-extract` (with `engine` without `runtime-glue`, `hud-kit-core`, `guest-layout`, `sim-state`) | in CI's wasm32 check (`ci.yml`), not the Pages check |
| web | `play-web` (wgpu 30 with its `webgpu` backend, wasm-bindgen), `h2-web`, `studio-web`, `lift-web` (the browser's lifter, [web-runtime.md](web-runtime.md)) | in CI's wasm32 check (`ci.yml`), not the Pages check; `play-web` is read, not yet built |
| 5 | `runtime`, `kernel` and `snapshot` without default features, `vfs`, `hostfault`, `web-runtime` | the lifted game's runtime ([web-runtime.md](web-runtime.md)); advisory check |
| 6 | `xapi`, `dsound` (with `playback`), `wma`, `audio`, `input` and `bink-hle` without default features, `hooks`, `render-bridge`, `sim-bridge`, `engine` with `runtime-glue`, `game` | the services under `web-runtime --features draw`; advisory check, which stops at `game` |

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
| `Instant::now`, `SystemTime::now` | compile; panic | `frame_scene::display`, `input`, `audio::output`, `kernel::pacer`, `timeline`'s gauges; `timeline::now_ns` and `vfs::Timestamp::now` read cells the page's clock sets; the simulation reads `timeline::host_clock`, the page's clock there ([web-runtime.md](web-runtime.md), "The host clock") |
| `Mutex`, atomics, `thread_local!`, `LazyLock` | work, one thread | everywhere |
| `libc::mmap` and other `libc` items | do not exist: a build error unless gated | `runtime` (`Backing::Heap` off unix and Windows), `hostfault` (`Unsupported`), `vfs` (`cfg(unix)`) |
| C sources (`zstd-sys`) | need a C compiler for wasm32: a build error here | `snapshot` (feature `zstd`, default on) |
| `asm!`, `std::arch` | build error unless gated | `sim-core` (gated, with fallbacks) |

The guest-free crates were written for one host thread on a logical clock
([kernel README](../../crates/runtime/kernel/README.md)), so the threads they
start are host conveniences, not the design. On the web the worker's frame
callback runs the tick, the scene build and the draw in turn.

The draw, from the page's side:

1. Once, asynchronously: `gfx::options::set(GfxOptions::web())` (or the
   page's own), `GfxContext::for_offscreen_canvas(canvas).await`, then
   `gfx::Presenter::new(&ctx, surface, size)`,
   `native_render::Renderer::with_options(ctx, size, options)` and
   `web_runtime::services::draw::PageDraw::new(renderer, presenter)`, which
   makes `native_render::PageFrames` over a paced
   `frame_scene::mailbox::channel` and points the frame step's seal at it;
   the machine takes it with `WebMachine::set_presenter`.
2. Each frame callback: `h2rt_step` runs the guest, and the frame step
   inside it (`render_bridge::scene_step`, hooks the services install, over
   the runtime's guest as on the host) seals a scene, which the seal
   observer publishes as a `native_render::Frame`. The `Swap` ends the
   step, whose presenter calls `PageFrames::frame` to draw and present it;
   `PageFrames::resize` and `set_options` run between steps. Nothing
   blocks.

## Interfaces

Per crate. "Build" is what stops `cargo check --target wasm32-unknown-unknown`;
"Run" is what compiles and fails when called.

| Crate | Build | Run | Fix |
|---|---|---|---|
| `sim-core` | none: `lanes.rs` falls back to `lanes::scalar`, `det/host.rs` declines checked regions off x86-64 and AArch64 (**Code**) | none | in the check. The declined regions run the exact path, so results match the host |
| `sim-world` | none (deps: `sim-core`) | none | in the check |
| `frame-scene` | none (deps: `frame-types`, `bytemuck`, `serde`) | `Stamp::published` and `display::DisplayLoop` take `std::time::Instant`; `mailbox` blocks on a `Condvar` when full or empty | in the check. A host clock type from the page's `performance.now` in place of `Instant`, and `try_publish`/`try_take` for a one-thread host |
| `simd`, `x87` | none; `Instant` only in benches under `cfg(test)` | none | checked through `sim-core` |
| `sim-anim`, `sim-havok`, `sim-game`, `sim-sound` | none found: deps are `sim-core`, `sim-world`, `simd`, `x87` | none | wave 2 |
| `sim-objects`, `sim-players`, `sim-effects`, `sim-state` | none found: `guest-layout` without `runtime-glue` is `paste` only | none | wave 2 |
| `sim-script` | none found: `hs` pulls `map`, `xbe`, `iced-x86` (pure Rust), `serde_json` | none | wave 2 |
| `sim-collision` | `memmap2` builds its stub off unix and Windows (**S**: the check shows it) | `store.rs` maps and writes a cache file under `host-dirs` | a cache that lives in memory on wasm32, or in OPFS through the page |
| `map`, `xbe`, `xiso` | none: `h2-web` builds them | `map::reader` opens a path | callers use `from_reader`, as `h2-web`'s `PageFile` does |
| `tags`, `content` | none found; `tags/build.rs` runs on the build host; `flate2` uses `miniz_oxide`, pure Rust | 82 and 42 `std::fs` lines; `content` names temporary files with `std::process::id`, which panics | a `Read + Seek` source in place of paths for what the game reads; the writers stay host-only behind a feature. The boot load's reads (`StructureRender`, `Lightmap`, `DecodedTag`) already take a `Map` over any `Read + Seek` |
| `assets` | none found (`gfx` without `gpu`, `tags`, `map`, `png`) | `resource.rs` opens a `Region` by path, which answers `Unsupported` | `ReaderSource` (`ResourceFiles::set_reader`): a selector read from a region of a `Read + Seek` stream, which `h2-web`'s boot load feeds from the worker's `read_at`. In the check |
| `font` | none | none outside tests: `Font::parse` takes bytes | in the check; the boot load reads each font file whole |
| `canvas-fit`, `mopp`, `frame-types` | none | none outside tests | wave 2 |
| `audio` | `zstd-sys` (C) through `snapshot` with `zstd`; `cpal` behind `device` | `mix_thread` starts a thread; `output` reads `Instant` | `--no-default-features` drops both (`snapshot` and `zstd` are features). Output is an AudioWorklet fed from the samples the worker's step renders (`web_runtime::services::Pcm`) |
| `dsound`, `xapi`, `wma` | `zstd-sys` (C) through `snapshot`, behind their default `zstd` | `dsound`'s output thread and its stats clock; `register::spawn_pump` (unused there) | without default features (`dsound` with `playback`). On wasm32 `Hle::spawn_output` starts no thread and reads no `Instant`: logical pacing renders on the step and the sample tap is the output |
| `input` | `gilrs` (default) on wasm32 is web-sys (**S**); the `objc2` crates are Apple-only | `pad_hid` starts a thread; `Instant` (`keyboard`, `remote`) | `--no-default-features`; `backend::page::PagePads`, the four reports the page sets once a frame |
| `render-bridge`, `sim-bridge`, `hooks` | none found: `runtime`, `guest-layout` with `runtime-glue`, `engine` with `runtime-glue`, `native-render` without `gpu` | `scene_step::seal` stamps no `Instant` on wasm32; `map_load::wait_for` reads the clock and sleeps only while a set is loading; the tick ledger, the sound phase and seed and the lightmap load read `timeline::host_clock` | the services' feature plan ([web-runtime.md](web-runtime.md), "The feature plan") |
| `bink-hle` | none without `playback` (`runtime`, `timeline`); `playback` brings `movies` and the platform decoders | none in skip mode | skip mode only (`register_skip`): every movie skipped in the services ([web-runtime.md](web-runtime.md), "Services") |
| `mem-watch` | none found: `libc` is `cfg(unix)`, `objc2-metal` macOS only, `backtrace` has a no-op backend | the recorder writes files; `Instant` | the recorder is off on wasm32 |
| `timeline` | none found: the Apple and Windows clocks are gated | on wasm32 `now_ns` reads the cell `set_now_ns` sets, and `host_clock` the `Source` the web runtime installs (`PageClock::install_host_clock`); the host-sampling gauges still read `Instant` | collection off in the browser |
| `game` | `recomp` (a plain dependency) brings `emit`'s host side and `libloading`; `live-telemetry`, `coop` and `live-hle` bring `rustls`, `tungstenite`, `ureq` and `polling`; `xapi`, `dsound`, `audio` and `kernel` with their default features bring `zstd-sys` (C) | not run: installs and hooks that start a thread, open a host file or read std's clock | another lane: `recomp` and the network crates behind what the browser can build, without dropping a feature. Its feature plan (`plan.rs`, `registration.rs`) is the browser's ([web-runtime.md](web-runtime.md), "The feature plan") |
| `runtime` | `libc` items gated; `window::VA_SIZE` is 0 on a 32-bit host, so there is no flat window | `hostfault` answers `Unsupported`; guest RAM is a heap block; a contended memory lock and profiling read `Instant` | the web runtime: every access through the checked helpers |
| `kernel`, `snapshot` | `zstd-sys` with default features | `pacer` sleeps and reads `Instant` (off in the browser); a compressed section fails `Unsupported` without `zstd` | `default-features = false` |
| `vfs` | `memmap2`'s stub off unix and Windows (**S**); `libc` and `rustix` are `cfg(unix)` | `HostBackend` and disc mapping need files and a flush thread | `MemoryBackend` for the partitions, `DiscBackend` over the page's `read_at` for D: |
| `host-dirs` | none | every directory is unset | OPFS roots from the page |
| `gfx` | none found: without `gpu` (texture decoding and formats, as `assets` takes it) `naga` is pure Rust; with it, `wgpu` 30's `webgpu` backend over web-sys and wasm-bindgen, with `fragile-send-sync-non-atomic-wasm` on wasm32 so the WebGPU handles keep the host's `Send + Sync` bounds, and `web-sys`'s `OffscreenCanvas` (`Cargo.toml`) | `GfxContext::headless` blocks on `pollster` and is host-only; `readback::try_read_texture` answers an error on wasm32, where a WebGPU map completes only on the event loop | in the check. `GfxContext::for_offscreen_canvas(canvas).await` makes the WebGPU instance (`context::web_instance`), adapter and device on the worker's OffscreenCanvas, and its surface, as `play-web`'s `start` does. `gfx::options::set(GfxOptions)` passes the compile workers, pipeline cache and prewarm count in; `GfxOptions::web`, the wasm32 default, is none, off and 0. `compile::Compiler` starts no worker on wasm32, so each pipeline is built inline by its first draw and `Pending::get` never blocks; `pipeline_store` writes nothing without a path. `Presenter::acquire` and `Presenter::present` run once per page frame |
| `native-render` | as `gfx`; `background` is `libc` on Linux only; `scene-extract` is a plain dependency | `FrameOwner` blocks on the mailbox and reads `Instant` (its `spawn` is host-only), as does the display-rate loop (`frame_graph::display_rate::Display::new`); `markers::note_drawn` skips its clock on wasm32; the cull and sort read-backs (`cull_gpu::read_back`, `TransparentSort::sort`) are for tests and tools | in the check. `PageFrames` (`page.rs`) is the page's frame owner: `PageFrames::new(Renderer::with_options(ctx, size, options), presenter, receiver)`, then each page frame `set_options`, `resize` and `frame`, which takes the newest sealed `Frame` from a paced mailbox with `try_take`, draws it whole and presents it. No display frames between ticks: their clock is the host's. Options come from the page (`RenderOptions::from_vars` over its values) |
| `play-web` | wgpu 30 with default features: on wasm32 that is the `webgpu` backend over web-sys; wasm-bindgen for the exports | none by design: the device is made with `.await`, pipelines are made inline, no pipeline cache, no thread, the page's animation frame drives `Viewer::frame`, sizes come from the page | in CI's wasm32 check; see [web-scene.md](web-scene.md) |
| `scene-extract` | none found: `engine` and `guest-layout` without `runtime-glue` (no `runtime`), `hud-kit-core` (`map`, `tags`, `assets`, `font`, `serde_yaml_ng`) | none of its own: it reads guest memory only through `scene_extract::GuestRead` | in the check. `engine` without `runtime-glue` keeps the players phases' guest-free leaves (`engine::filter_step`, `engine::camera_mode`). The frame step (`render_bridge::scene_step`) runs in the web runtime's guest hooks and reads the runtime's guest as a `GuestRead` (`Ro`); `web_runtime::services::GuestRam` is the same view between steps |

The lift pipeline builds for wasm32 so the page can lift the visitor's XBE
([wasm-tier.md](../lifter/wasm-tier.md)): `xbe`, `analyze`, `lift`, `ir`,
`opt`, `emit` without its `host` feature, `wasmgen`, `wasmgen-abi` and
`lift-web` (with `guest-layout`), in the wasm32 check. `emit::par` runs on one thread there. The lifted game runs on
the web runtime ([web-runtime.md](web-runtime.md)): `runtime`, `kernel`,
`vfs` and `hostfault` build for wasm32 under it. Out of scope: the native
code tiers (clang and Cranelift) and `emit`'s `host` feature.

## Rules and limits

- A crate in the wasm32 check stays clean: a change that breaks its wasm32
  build fails CI's wasm32 check and stops the deploy.
- Host behaviour does not change: a wasm32 fix is a `cfg` gate, a feature
  that is on by default, or a trait the host already implements.
- No wasm-bindgen in the format and sim crates. `wgpu`'s web backend brings
  it in, so the graphics crates are the one place it appears (**Design**).

## Not verified

- Wave 1 checks for `wasm32-unknown-unknown` (Pages run for `c5b68b5a8`);
  the other waves are read, not built. `cargo check --target
  wasm32-unknown-unknown -p <crate>` per row settles each "none found".
  `web/halo2/scripts/wasm.ts` still builds `h2-web` without its `boot` feature
  when the full build fails.
- That `memmap2` 0.9 and `backtrace` 0.3 build for wasm32 without features.
- That waves 5 and 6 check clean: their CI steps are advisory until they do.
- `wgpu` 30 with WebGPU in a worker's OffscreenCanvas through `gfx` and
  `native-render` (`play-web` draws there with its own renderer): the
  wasm32 check builds them; nothing yet runs them in a browser, so the
  adapter's features and limits against what the stages ask for are
  unchecked.

## Related

- [web-play.md](web-play.md): the site, and the plan this page serves.
- [lifted-to-rust-map.md](../engine/lifted-to-rust-map.md): the slices that leave the game all Rust.
- [sim-world-design.md](../engine/sim-world-design.md): the World and its stores.
