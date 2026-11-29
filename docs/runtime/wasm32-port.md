# The game crates on wasm32

Status: Partly built. `sim-core`, `sim-world`, `frame-scene`, `assets` and `font` are checked for `wasm32-unknown-unknown` by CI's wasm32 check on every push and pull request, and again before each Pages deploy; so is `web-runtime` without default features, and `web-runtime` with its machine (runtime, kernel, vfs) as an advisory step; the other crates below are read, not built, for that target.
Code: `.github/workflows/ci.yml` (job `wasm32`), `crates/runtime/web-runtime` ([web-runtime.md](web-runtime.md)), `crates/runtime/snapshot/src/compress.rs` (feature `zstd`), `.github/workflows/pages.yml` ("Check the game crates for wasm32"), `crates/platform/audio/Cargo.toml` (feature `snapshot`), `crates/platform/assets/src/resource.rs` (`ReaderSource`). Tests: the Pages workflow's check step.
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
| 4 | `gfx`, `native-render`, `scene-extract` | need the web GPU path or guest-free sources |
| web | `play-web` (wgpu 30 with its `webgpu` backend, wasm-bindgen), `h2-web`, `studio-web` | in CI's wasm32 check (`ci.yml`), not the Pages check; `play-web` is read, not yet built |
| 5 | `runtime`, `kernel` and `snapshot` without default features, `vfs`, `hostfault`, `web-runtime` | the lifted game's runtime ([web-runtime.md](web-runtime.md)); advisory check |

## How it works

`wasm32-unknown-unknown` has `std`, but no operating system under it. Most
host calls compile and then fail, so a crate can build cleanly and still
stop at its first file open or clock read.

| Host call | On wasm32-unknown-unknown | Seen in |
|---|---|---|
| `std::fs`, `std::net` | compile; every call returns `Unsupported` | `tags`, `content`, `assets`, `sim-collision`, `mem-watch` |
| `std::process::id` | compiles; panics | `content`, `sim-collision` |
| `std::env::var` | compiles; always unset | `gfx`, `native-render`, `host-dirs` |
| `thread::spawn`, `thread::sleep`, `Condvar::wait` | compile; panic | `audio::mix_thread`, `gfx::compile`, `native_render::frame_owner`, `frame_scene::mailbox` |
| `Instant::now`, `SystemTime::now` | compile; panic | `frame_scene::display`, `input`, `audio::output`, `kernel::pacer`, `timeline`'s gauges; `timeline::now_ns` and `vfs::Timestamp::now` read cells the page's clock sets |
| `Mutex`, atomics, `thread_local!`, `LazyLock` | work, one thread | everywhere |
| `libc::mmap` and other `libc` items | do not exist: a build error unless gated | `runtime` (`Backing::Heap` off unix and Windows), `hostfault` (`Unsupported`), `vfs` (`cfg(unix)`) |
| C sources (`zstd-sys`) | need a C compiler for wasm32: a build error here | `snapshot` (feature `zstd`, default on) |
| `asm!`, `std::arch` | build error unless gated | `sim-core` (gated, with fallbacks) |

The guest-free crates were written for one host thread on a logical clock
([kernel README](../../crates/runtime/kernel/README.md)), so the threads they
start are host conveniences, not the design. On the web the worker's frame
callback runs the tick, the scene build and the draw in turn.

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
| `audio` | `snapshot` pulls `runtime` (`libc::mmap`) and `zstd-sys` (C); `cpal` behind `device` | `mix_thread` starts a thread; `output` reads `Instant` | `--no-default-features` drops both (`snapshot` is a feature). Output is an AudioWorklet that pulls from the mixer the worker steps |
| `input` | `gilrs` (default) on wasm32 is web-sys (**S**); the `objc2` crates are Apple-only | `pad_hid` starts a thread; `Instant` | `--no-default-features`; a Gamepad API source the page fills once a frame |
| `mem-watch` | none found: `libc` is `cfg(unix)`, `objc2-metal` macOS only, `backtrace` has a no-op backend | the recorder writes files; `Instant` | the recorder is off on wasm32 |
| `timeline` | none found: the Apple and Windows clocks are gated | on wasm32 `now_ns` reads the cell `set_now_ns` sets; the host-sampling gauges still read `Instant` | collection off in the browser |
| `runtime` | `libc` items gated; `window::VA_SIZE` is 0 on a 32-bit host, so there is no flat window | `hostfault` answers `Unsupported`; guest RAM is a heap block; a contended memory lock and profiling read `Instant` | the web runtime: every access through the checked helpers |
| `kernel`, `snapshot` | `zstd-sys` with default features | `pacer` sleeps and reads `Instant` (off in the browser); a compressed section fails `Unsupported` without `zstd` | `default-features = false` |
| `vfs` | `memmap2`'s stub off unix and Windows (**S**); `libc` and `rustix` are `cfg(unix)` | `HostBackend` and disc mapping need files and a flush thread | `MemoryBackend` for the partitions, `DiscBackend` over the page's `read_at` for D: |
| `host-dirs` | none | every directory is unset | OPFS roots from the page |
| `gfx` | without `gpu` (texture decoding and formats, as `assets` takes it): none found, `naga` is pure Rust; with it, `wgpu` 30's web backend is `webgpu` over web-sys and wasm-bindgen (**S**) | `context.rs` blocks on `pollster`; `compile.rs` starts compile threads; `pipeline_store` writes to disk | async device creation; pipelines compiled inline on wasm32; the pipeline cache off |
| `native-render` | as `gfx`; `background` is `libc` on Linux only; `scene-extract` is a plain dependency, and through it `engine`'s guest offsets | `frame_owner` starts the render thread and sleeps; options from `std::env` | `gpu` on wasm32 runs on the worker's OffscreenCanvas, driven from its frame callback; options from the page. Until `scene-extract` leaves it (the crate-domains exception), the browser draws with `play-web` |
| `play-web` | wgpu 30 with default features: on wasm32 that is the `webgpu` backend over web-sys; wasm-bindgen for the exports | none by design: the device is made with `.await`, pipelines are made inline, no pipeline cache, no thread, the page's animation frame drives `Viewer::frame`, sizes come from the page | in CI's wasm32 check; see [web-scene.md](web-scene.md) |
| `scene-extract` | `engine` (guest offsets; `runtime` only with `runtime-glue`), `hud-kit-core` | reads guest memory | builds once its sources are guest-free ([lifted-to-rust-map.md](../engine/lifted-to-rust-map.md), slice R) |

The lift pipeline builds for wasm32 so the page can lift the visitor's XBE
([wasm-tier.md](../lifter/wasm-tier.md)): `xbe`, `analyze`, `lift`, `ir`,
`opt`, `emit` without its `host` feature, `wasmgen` and `wasmgen-abi`, in the
wasm32 check. `emit::par` runs on one thread there. The lifted game runs on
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
  `play/scripts/wasm.ts` still builds `h2-web` without its `boot` feature
  when the full build fails.
- That `memmap2` 0.9 and `backtrace` 0.3 build for wasm32 without features.
- That wave 5 checks clean: its CI step is advisory until it does.
- `wgpu` 30 with WebGPU in a worker's OffscreenCanvas (`play-web`), and which features
  `gfx` needs turned on for it.

## Related

- [web-play.md](web-play.md): the site, and the plan this page serves.
- [lifted-to-rust-map.md](../engine/lifted-to-rust-map.md): the slices that leave the game all Rust.
- [sim-world-design.md](../engine/sim-world-design.md): the World and its stores.
