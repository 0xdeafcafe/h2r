# Studio's crates in the browser

Status: Partly built. The crates behind Studio's documents take their files and clocks from the browser's layers and have a CI check; the tools' panels and the crates under "No check" stay native.
Code: `.github/actions/wasm/action.yml` (step "Check Studio's documents for wasm32"), `crates/formats/hostfs/src/lib.rs`, `crates/formats/zstd-any/src/lib.rs`, `crates/runtime/timeline/src/host_clock.rs`, `crates/apps/studio/src/web/files.rs`, `crates/apps/h2-web/src/ranges.rs` (`SentMap`).
Switch: none.

Studio's native build links 219 crates of this workspace. This page says which of them build for `wasm32-unknown-unknown`, what stops the rest, and what the viewport needs. [web-editor.md](web-editor.md) is the browser build itself.

| State | Crates | Meaning |
|---|---|---|
| required | 161 | in the graph of a CI step that must pass |
| advisory | 22 | in the browser game's graph (`web-runtime --features draw`), whose step may fail |
| none | 29 | no check compiles it for wasm32, and no dependency is known to stop it |
| blocked | 8 | a dependency does not build for wasm32 |

The required check also names `building-chunks` and `building-kit` by themselves.

## What a document stands on

```mermaid
flowchart TD
  tools["workspace, editor-core, scenario-edit, hud-edit, hopper-edit, geometry-edit, anim-edit, sound-edit, bitmap-edit, shader-edit, effect-edit, content-kit"]
  formats["map, tags, content, variants, level-packs, live-proto"]
  tools --> formats
  tools --> clock["timeline::host_clock"]
  formats --> fs["hostfs"]
  tools --> fs
  formats --> zstd["zstd-any"]
  fs -->|native| std["std::fs"]
  fs -->|wasm32| page["MemFs, PackFs, Overlay"]
  zstd -->|native| c["the C library"]
  zstd -->|wasm32| pure["ruzstd"]
```

| Need | Layer | Natively | In the browser |
|---|---|---|---|
| files | `hostfs::*`, `hostfs::PathExt` ([hostfs.md](../../formats/hostfs/hostfs.md)) | `std::fs` | the `Fs` the page installs: memory, or a pack in its private files |
| zstd frames | `zstd-any`, named `zstd` in each manifest ([zstd-any.md](../../formats/zstd-any/zstd-any.md)) | the C library | `ruzstd` |
| clocks | `timeline::host_clock` | `Instant`, `SystemTime` | the `Source` the page installs |
| temporary names | `hostfs::tmp_id` | `std::process::id` | 0 |
| random bytes | `getrandom` | the system's | `live-proto`'s wasm32 features (`js`, `wasm_js`) |
| the viewport | `scenario-edit`'s feature `native-preview`, on by default | `render`, `native_view` | off (`--no-default-features`) |

- A crate a document needs calls these, not `std::fs`, `Path::exists` or
  `Instant::now`, which compile and fail in the browser.
- `live-proto` needs no split: its dependencies are Rust with browser
  back ends, and the Cloudflare Worker builds it for the same target.

### What works only natively

| Part | In the browser |
|---|---|
| `tag_repo_build::compile` | starts no build |
| `workspace::history` | runs `git`: answers the spawn error |
| `content_kit::generate` | runs other programs to make pictures and sounds: answers the spawn error |

The map packages under `<data>/maps` (`content::Library`, and the `vfs` readers that serve them) are read through `hostfs`, so a package the page puts there opens in a document. The browser game lists none of them: `new_maps::install` (`game-core`) gives it an empty library, and its maps are the tag store's levels.

## Blocked by a dependency

| Crate | Dependency | What it needs |
|---|---|---|
| `studio` (`native`) | everything in this table, `rfd` (through `host-shell`), `portable-pty`, `ureq` with TLS, Dear ImGui's test engine (C++) | the panels move to the `web` feature as their documents do |
| `apps/app` | `cpal`; `gilrs` with `gamepads` | nothing: it is the desktop window |
| `live/live-server` | `tokio`, `axum-server`, `rustls` (`ring`), `sqlx` (SQLite), `libwebp-sys`, `meshopt` | nothing: it is a server |
| `apps/cmd-live` | `live-server`, `tokio`, `ureq`, `meshopt` | its account and catalogue calls in a crate over `live-net` |
| `apps/cmd`, `apps/cmd-dev`, `apps/cmd-drive`, `apps/cmd-h1` | `app`, `live-server`; `notify` in `cmd-drive` | nothing: they are the command line |
| `apps/ark-install` | `cmd-live` and the command line | its document parts split out |

`audio` with its default `device` (`cpal`) and `input` with its default `gilrs` are native too. The documents and the browser game take both without default features.

## No check

`None` in the last column is a crate with no host call outside its tests. "Host calls" counts source lines outside tests that name one, native-only branches included, so it is an upper bound.

| Crate | Host calls |
|---|---|
| `apps/app-icon` | files 1 |
| `apps/boot` | files 13, clock 2, threads 2, process id 1 |
| `apps/cli-common` | files 25, process id 1 |
| `apps/cli-help` | files 4 |
| `apps/cmd-import` | files 2, clock 2 |
| `apps/incursion-live` | files 1, clock 14, threads 6, process id 1 |
| `apps/live-mirror` | clock 2, threads 1 |
| `apps/map-pack` | none |
| `apps/studio-director` | files 9, clock 1, threads 3 |
| `apps/studio-proto` | none |
| `engine/level-frame` | none |
| `engine/physics-bridge` | none |
| `engine/screen-bridge` | none |
| `formats/jma` | none |
| `formats/movies` | files 18, threads 1, process 3, process id 1 |
| `formats/vista-mcc-map` | files 1 |
| `formats/vista-mcc-tags` | none |
| `games/campaign-evolved-convert` | none |
| `games/campaign-evolved-import` | files 11, process id 1 |
| `games/campaign-evolved-map` | files 8 |
| `games/campaign-evolved-tags` | files 2 |
| `games/campaign-evolved-view` | none |
| `games/h1-sim` | none |
| `games/h1-view` | files 3 |
| `games/h3-sim` | none |
| `crates/platform/voice` | threads 1 |
| `runtime/lifted` | files 1 |
| `tools/light-bake` | files 8, clock 87, threads 8 |
| `tools/reference-kit` | files 8 |

`light-bake` needs the GPU without a wait as the viewport does ("The viewport"). `boot`, `lifted`, `incursion-live`, `live-mirror` and `studio-director` run or watch a game on this machine; the browser has its own game in `web-runtime`.

## Checked, with host calls left

Files, sockets, threads and processes here belong to the game's or the lifter's native side, or are what the browser answers with an error ([wasm32-port.md](../web-runtime/wasm32-port.md)).

| Crate | CI step | Host calls |
|---|---|---|
| `engine/level-light` | required | files 10 |
| `engine/native-render` | required | clock 2, threads 5 |
| `engine/render-bridge` | required | files 4, threads 1 |
| `engine/sim-bridge` | required | files 4, threads 1 |
| `engine/sim-collision` | required | files 6, mmap 7 |
| `extensions/agent-proto-render` | advisory | files 3 |
| `extensions/agent-proto` | required | files 23, clock 1, sockets 7, mmap 6 |
| `extensions/agent` | required | files 24, clock 1, threads 8, process 1, sockets 10 |
| `extensions/forge` | required | files 12 |
| `extensions/game-core` | required | files 189, clock 9, threads 21, process 2, process id 1, sockets 7 |
| `extensions/game-forge` | required | files 4, sockets 3 |
| `extensions/game-render` | advisory | files 15, clock 1, threads 5, process 2 |
| `extensions/game-rules` | required | threads 1 |
| `extensions/game-superbounce` | advisory | files 2, threads 2 |
| `extensions/game-theater` | required | files 38, threads 5, process 2 |
| `extensions/game-vr` | advisory | files 17, clock 1, threads 11, process 3, sockets 8 |
| `extensions/game` | advisory | files 5 |
| `formats/content` | required | files 30 |
| `formats/host-dirs` | required | files 42, clock 2, threads 1, process 1, process id 1, sockets 1 |
| `formats/hostfs` | required | files 1, process id 1 |
| `formats/settings` | required | files 4 |
| `formats/tag-repo-build` | required | files 12 |
| `formats/tags` | required | clock 1 |
| `formats/ui-raster` | required | files 1 |
| `games/h1-assets` | required | files 1 |
| `games/h1-import` | advisory | threads 6 |
| `games/h3-convert` | advisory | files 3 |
| `games/h3-map` | advisory | files 5 |
| `games/h3-render` | advisory | files 1 |
| `hooking/guest-layout` | required | files 1 |
| `live/bots` | required | files 30, threads 3 |
| `live/cloud-saves` | required | files 23 |
| `live/coop` | required | threads 1, sockets 4 |
| `live/film` | required | files 16 |
| `live/live-hle` | required | files 78, clock 6, threads 17, process id 1, sockets 26 |
| `live/live-proto` | required | clock 4, sockets 6 |
| `live/live-telemetry` | required | files 5, threads 2, sockets 2 |
| `live/sim-bench` | required | files 4 |
| `crates/platform/audio` | required | clock 5, threads 2 |
| `crates/platform/bink-hle` | required | files 2 |
| `crates/platform/dsound` | required | files 1, threads 2 |
| `crates/platform/gfx` | required | files 7, threads 3 |
| `crates/platform/hot-render` | required | files 5, threads 1 |
| `crates/platform/input` | required | threads 2 |
| `crates/platform/sky-light` | required | files 3 |
| `crates/platform/sound-clips` | required | threads 1 |
| `recompiler/emit` | required | files 47, threads 4, process 10, process id 1 |
| `recompiler/locate` | required | files 1, clock 2 |
| `runtime/logging` | required | files 2 |
| `runtime/mem-watch` | required | files 21, threads 3, process 1, process id 5, sockets 1 |
| `runtime/recomp` | required | files 41, clock 1, threads 1, process 1, mmap 1 |
| `runtime/runtime` | required | files 7 |
| `runtime/snapshot` | required | files 8 |
| `runtime/timeline` | required | files 4, clock 4, process id 1 |
| `runtime/vfs` | required | files 115, clock 4, threads 5, mmap 8 |
| `tools/content-kit` | required | files 9, process 2 |
| `tools/hud-kit` | required | files 3 |
| `tools/level-sources` | required | files 5 |
| `tools/workspace` | required | process 1 |

## Checked, with none

| Group | Required |
|---|---|
| apps | `h2-web` |
| engine | `engine`, `frame-scene`, `game-registry`, `hud-kit-core`, `level-geo`, `scene-extract`, `sim-ai`, `sim-anim`, `sim-collision-bridge`, `sim-core`, `sim-effects`, `sim-game`, `sim-havok`, `sim-net`, `sim-objects`, `sim-players`, `sim-script`, `sim-section`, `sim-sound`, `sim-state`, `sim-tags`, `sim-world`, `ui-prim` |
| extensions | `debug-menu`, `hot-tags`, `level-mist`, `lockstep` |
| formats | `asf`, `campaign-cards`, `content-hash`, `dev-texture`, `firefight`, `font`, `forge-doc`, `forge-shapes`, `game-markers`, `host-log`, `hs`, `key-curves`, `level-packs`, `level-store`, `map`, `mopp`, `pathfind`, `pogo`, `rules`, `shader-program`, `shaders`, `surface-materials`, `tag-defs-data`, `tag-writers`, `tags-material`, `variants`, `vr-grip`, `xbe`, `xiso`, `zstd-any` |
| games | `h1-campaign`, `h1-contract`, `h1-convert`, `h1-map`, `h1-objects`, `h1-store`, `h1-tags`, `h3-tags` |
| hooking | `hooks` |
| live | `actor-net`, `live-net`, `superbounce`, `theater-state` |
| platform | `assets`, `canvas-fit`, `frame-types`, `input-hands`, `material-look`, `sky-clouds`, `vr-tuning`, `wma`, `xapi` |
| recompiler | `analyze`, `hostfault`, `ir`, `lift`, `lowering`, `opt`, `simd`, `x87` |
| runtime | `background`, `guest-callback`, `kernel` |
| tools | `anim-edit`, `bitmap-edit`, `blockout-build`, `building-kit`, `collision-build`, `editor-core`, `effect-edit`, `firefight-kit`, `forge-build`, `forge-nav`, `geometry-edit`, `ground-edit`, `hopper-edit`, `hud-edit`, `mesh-edit`, `path-array`, `plan-gen`, `scenario-edit`, `shader-edit`, `sound-edit`, `starter-map`, `starter-templates`, `structure-import`, `weapon-glyph` |

| Group | Advisory |
|---|---|
| extensions | `agent-proto-vr` |
| formats | `mappack-layout`, `xenos-ucode`, `xma` |
| games | `campaign-evolved-game`, `h1-game`, `h1-render`, `h1-runtime`, `h2-game`, `h3-assets`, `h3-game`, `h3-import` |
| platform | `xr-projection` |

## Opening a map in a document

Partly built: the open map is the file `/maps/<name>.map`, and the tag and scenario documents open it. The other documents take the same path, and wait for the worker to send the bytes they read.

| Step | Where | What | State |
|---|---|---|---|
| 1 | `web/src/halo2/worker.ts`, `h2_web::ranges::record` | the worker loads the document over a `Recorder` and sends the ranges it read | built for the tag document |
| 2 | `run::start`, `page::install_clock` | the page's `performance.now()` and `Date.now()` are the `host_clock` | built |
| 3 | `WebStudio::open_ranges`, `crates/apps/studio/src/web/files.rs` | the ranges are a `SentMap` in an `Overlay` over one `MemFs`, installed as `hostfs`'s file system. A read outside them is an error, not zeroes | built |
| 4 | `shell::open_doc` | the document opens the path | built for the tag document |
| 5 | `h2_web::scenario::record`, `h2w_scenario_open` | the worker opens the scenario document (`scenario_edit::Session`) over the map and the disc's shared caches, and sends the 4 KiB blocks of each file that were read | built |
| 6 | `WebStudio::open_scenario`, `h2_web::scenario::open_shape` | the page opens the shape from those files and advances collision between frames | built |
| 7 | `editor_core::MapSource` | opens the same path; `h2-web` needs a recorded load for each document over it | design |
| 8 | Save | the level's and the tag document's changes go to `doc.save`. Another document writes to `hostfs`, and the page downloads the file | built for the level and its tags |

The level opens once its tags are ready. The worker records the structure
tags with the shape, skipping collision classification. The page uses
those ranges for collision. Sky, models and textures come through the
[frame readers](viewport-desk.md#the-levels-materials) separately
(`Session::build_scenes` off). The level receives edits already made to
the tags. Another open drops the remaining work.

`scenario_edit::MapSource::on` names a file of a file system the caller has, with its shared caches beside it, on every target. The worker, Studio and the host tests all open the level through it.

What the tools write in the `MemFs` stays from one map to the next. The map's own file is read only, and there is one at a time.

Packages outlive the page as the rest of `/data` does: the page keeps a copy of each file and hands it back ([web-editor.md](web-editor.md#what-is-kept)).

## The viewport

Design. `gfx` and `native-render` already draw on WebGPU for the browser game (`web_runtime::services::draw`). Studio needs the same start, no thread to wait on, and its picture without a read-back.

```mermaid
flowchart LR
  start["Win::new: device, awaited"] --> ctx["GfxContext"]
  ctx --> load["Loading::start: queued jobs"]
  load --> frame["Win::draw: run_queued, then the frame"]
  frame --> level["LevelView::draw to HostedFrame"]
  level --> imgui["Dear ImGui samples the texture"]
```

### Device start

`Win::new` (`crates/apps/studio/src/web/run.rs`) sets `GfxOptions::web()`, makes the device with `GfxContext::new` on `web_instance` and keeps the context as `Win::gpu`. The rest is design.

| Function | File | Change |
|---|---|---|
| `Gpu::ctx` | `crates/apps/studio/src/viewport.rs` | takes `Win::gpu`, as `main.rs` passes the window's |
| `Headless::new` | `crates/apps/studio/src/headless.rs` | stays native: `GfxContext::headless` blocks on `pollster` and does not exist on wasm32 |

`GfxContext::new` is asynchronous and takes any surface, so `gfx` needs no change here. `GfxContext::for_offscreen_canvas` is the worker's variant and not Studio's.

### One thread

| Function | File | Change |
|---|---|---|
| `Loading::start` | `crates/apps/studio/src/viewport/level.rs` | `background::spawn_load` in place of `thread::Builder`: a thread natively, a queued job in the browser |
| `Win::draw` | `crates/apps/studio/src/web/run.rs` | call `background::run_queued()` first in each frame |
| `LevelView::draw`, `SkyLayer::new`, `objects_load` | `crates/apps/studio/src/viewport/level.rs` | built: `timeline::host_clock::Instant` |
| the map load's threads | `crates/apps/studio/src/app/loading.rs`, `side_reads.rs` | `background::spawn_load`; the `thread::scope` pair runs in order |
| `Compiler::with_worker_setup`, `Compiler::submit` | `crates/platform/gfx/src/compile.rs` | with no workers `submit` builds each pipeline at once. Keep background requests queued and add a call that builds them for a time budget each frame |
| `COMPILER` | `crates/engine/native-render/src/pipelines.rs` | exposes that call to `Win::draw`, so a level's first frames draw with what is ready |
| `GameWorld::read`, `GameWorld::upload_with_debug_maps` | `crates/engine/native-render/src/level_world.rs` | split by material: a queued job runs whole, so one level load holds the page |

`FrameOwner` and its `spawn` are not used: `LevelFrame::draw` calls `Renderer::draw_hosted`, which returns a texture and waits for nothing.

### Read-backs

A WebGPU buffer maps only after control returns to the page, so a call that waits for one cannot work.

| Function | File | In the browser |
|---|---|---|
| `readback::read_blocking` behind `try_read_texture`, `read_texture` | `crates/platform/gfx/src/readback.rs` | answers an error; `read_texture` panics on it, so no viewport path calls it |
| `LevelFrame::capture`, `Renderer::capture_frame_with` | `crates/engine/level-frame/src/lib.rs`, `crates/engine/native-render/src/renderer.rs` | not called by the viewport. `view.png` and the captures need an asynchronous form: start the copy, answer in a later frame |
| `read_stats`, `read_drawn` | `crates/engine/native-render/src/cull_gpu.rs` | tests and tools only: gate `read_back` to native |
| `sort` | `crates/engine/native-render/src/transparent_sort.rs` | tests and the shadow compare only: gate it to native |

Picking is `viewport::pick_click` over the documents' geometry on the CPU and reads nothing back.

### Pipeline cache

WebGPU has no pipeline cache data and `wgpu` 30's browser back end has no asynchronous pipeline creation: `create_pipeline_cache` returns an empty handle and its `get_data` is `todo!()`. What can be kept is the list of pipelines a map used.

| Function | File | Change |
|---|---|---|
| `PipelineStore::open`, `rewrite` and its append handle | `crates/platform/gfx/src/pipeline_store.rs` | `hostfs` in place of `std::fs` |
| `GfxOptions::web` | `crates/platform/gfx/src/options.rs` | takes a `pipeline_cache` path when the page has a pack |
| `pipelines::start` | `crates/engine/native-render/src/pipelines.rs` | drop the wasm32 branch that clears `path` |
| `run_archive` | the same file | a `background::serve` handler in place of its loop over the receiver, which never ends |
| the page | `web/src/halo2/studio/host.ts` | gives the list to Studio at start and stores it in OPFS through the worker |

The browser keeps compiled shaders itself (**S**: per browser; a second visit's first frame shows it).

### Order

| Step | What | Shown by |
|---|---|---|
| 1 (built) | `Win::new` on `GfxContext`; the shell unchanged on the larger limits | the page draws as before |
| 2 (built) | a map opened as a `scenario_edit::Session` ("Opening a map in a document") | the Viewport panel's counts |
| 3 (written) | `viewport.rs` built under `web`; what it takes of `App` comes through `Desk` and `Stage` ([viewport-desk.md](viewport-desk.md)) | it compiles without `native` |
| 4 (written) | the edit overlays (`scenario_edit::render::Viewport`) with no level | placements and volumes drawn, picked and moved |
| 5 | `viewport/level.rs` under `web`: the level (`LevelView`) with queued loads and budgeted compiles | a level drawn in the page |
| 6 | the stored pipeline list | fewer stalls on the second visit |

### Memory

Studio's module has a fixed 1 GiB memory, shared with Dear ImGui's provider, and WebAssembly memory does not shrink. The first 64 MiB are below the provider's `GLOBAL_BASE`. Measured natively ([document-memory.md](notes/document-memory.md)):

| Document | Largest level needs | Fits | Refused above |
|---|---|---|---|
| tags | 9.6 MiB sent, about twice that held | 256 MiB | 32 MiB sent (`MAX_HELD_BYTES`) |
| scenario, multiplayer | about 100 MiB in all | 256 MiB | `max_level_bytes`: 32 MiB sent |
| scenario, campaign | about 375 MiB in all, before Dear ImGui's heap | 512 MiB | `max_level_bytes`: 74 MiB sent |
| the level's picture (`level_art.rs`, `level_objects.rs`) | its shares come to about 450 MiB ([viewport-desk.md](viewport-desk.md)) | 1 GiB | each its own share, and any of them once less than 128 MiB are free (`shell::room_for`) |

`memory_mib` in `scripts/studio-web.sh` is the one number: the module's `--max-memory`, and the constant the provider's build reads (`SHARED_MEMORY_SIZE`, set in the script's own clone and checked in a checkout it is given). Studio reads the memory it runs in (`shell::memory`) and works out a level's limit from it, so a 256 MiB build opens tags and multiplayer levels and refuses the campaign's with a message.

`table_slots` beside it is how many functions the one table both modules share holds. The provider makes the table that long (`SHARED_TABLE_SIZE`) before Studio starts, and a browser refuses to start a module that needs more. The script reads what the module needs (`scripts/wasm-table.mjs`) and fails the build when it is too many.

A level's decoded textures pass through it on the way to the GPU. `NativeLoad::read` has to decode and upload one image at a time, dropping each, or the provider's memory has to grow (`scripts/studio-web.sh`, `--max-memory`).

## Next crates

| Batch | Crates | Work |
|---|---|---|
| imports | `reference-kit`, `h1-view`, `campaign-evolved-*`, `vista-mcc-map` | their files through `hostfs` |
| the viewport's crates | `level-frame`, `scenario-edit` with `native-preview`, `game-render` | "The viewport" |

## Not verified

- Studio's shell drawing in a browser on `GfxContext`'s device.
- The step's crates have not been compiled for wasm32 with these layers; the states are read from the manifests, the lock file and the sources.
- A document opened from `/maps/<name>.map` in a browser; the host tests open the tag and scenario documents so, on invented maps.
- A retail level recorded by the worker, its size and how long it takes.
- How long a level's pipelines take to build on the page's thread, and how much memory a level's textures and meshes need.
- `wgpu` 30's limits on the browsers Studio supports: `native-render` asks for more than the WebGPU defaults where the adapter offers it.

## Related

- [web-editor.md](web-editor.md): Studio's browser build.
- [viewport-desk.md](viewport-desk.md): what the viewport takes of the native `App`, and what stands in for it.
- [wasm32-port.md](../web-runtime/wasm32-port.md): the game's crates on wasm32.
- [hostfs.md](../../formats/hostfs/hostfs.md), [zstd-any.md](../../formats/zstd-any/zstd-any.md): the file and compression layers.
- [background-work.md](../../runtime/background/background-work.md): jobs on a thread or a page.
