# Graphics: the wgpu layer under the native renderer

Status: Built. Reference for `crates/platform/gfx`.
Code: `crates/platform/gfx/src/`. Tests: `crates/platform/gfx/tests/`.
Switch: none of its own; the variables it reads are in [switches.md](../../runtime/switches.md).

`crates/platform/gfx` holds what the native renderer (`native-render`,
[native-renderer.md](../../engine/native-render/native-renderer.md)) and the app shell share: the retail
texture and format tables, typed pass state and its translation to wgpu
descriptors, the pipeline compiler and its persisted key list, translated
Xbox shader programs, upload rings and the presenter. It has no Direct3D
device: the game's own D3D calls are answered by `render_bridge`
([retire-d3d.md](../../graphics/retire-d3d.md)), and nothing here emulates the NV2A.

Nothing here needs the disc. `cargo xtask test -p gfx` covers everything
except the GPU tests (`tests/depth_bits.rs`), which run on any machine with a
wgpu adapter and skip themselves otherwise.

| Part | Code | Page |
|---|---|---|
| Texture decode and format table | `texture.rs`, `swizzle.rs`, `dxt.rs`, `convert.rs` | [graphics-textures.md](graphics-textures.md) |
| State model, vertex layouts | `state.rs`, `vertex.rs`, `xdk.rs` | "State model" below |
| Recorded draws, upload rings | `renderer.rs`, `ring.rs` | "Batching", "Merged passes" below |
| State to wgpu | `translate.rs`, `pipeline.rs` | "Translation" below |
| Pipeline compiles and the persisted cache | `compile.rs`, `pipeline_store.rs` | "Pipeline compiles" below |
| Presenting and readback | `presenter.rs`, `blit.rs`, `readback.rs` | the code's module docs |

## Layers

```
 retail bytes / raw state words
          |
          v
 +-------------------------------+   pure Rust, no GPU, unit tested
 | format  swizzle  dxt  convert |   Xbox D3DFORMAT, Morton, DXT, texel expansion
 | texture                       |   header parse, mip/cube/volume layout, decode
 | state   vertex                |   typed pass state, FVF, declarations
 | translate  pipeline           |   state -> wgpu descriptors, pipeline cache key
 +-------------------------------+
          |
          v
 +-------------------------------+   wgpu, window-agnostic
 | context  renderer  ring       |   device, recorded draws and their encoder, rings
 | presenter                     |   wgpu::Surface in, frames out
 +-------------------------------+
```

The app shell is the only code that knows about windows: it builds a
`wgpu::Surface`, passes it to `Presenter::new`, forwards resizes and drives
`acquire` and `present`. `Presenter` and `OffscreenTarget` both yield a
`RenderTarget`, so the native renderer draws to a window or a texture
identically.

### Textures a device does not take

An Apple TV, a phone and a Quest take no BC textures. The native renderer
repacks each DXT block as one ASTC 4x4 block there
(`gfx::astc`, from `native_render::gpu::texture`).

| Block | Becomes | Off by |
|---|---|---|
| Colour only | two 8-bit colours, four mixes | rounding |
| One alpha throughout | the same with that alpha | rounding |
| Alpha that varies | a second set of four mixes for the alpha, ends in 48 levels | up to 8 of 255 in a colour and 46 in an alpha between the ends. Clear and solid stay exact |

A texel takes one byte in place of four. What has no blocks, and every image
where neither kind is offered, is decoded on the CPU (`gfx::dxt`,
`DecodeOptions::bc_supported = false`). A map load sends its textures off
every 32 MB, since wgpu keeps a copy of each until then.

## Texture handling

Header words become a `TextureDesc`, `layout()` places each level and face,
`decode_texture` unswizzles or strips the pitch and converts, and
the caller uploads the result. The format table, swizzle, mip and cube layout
and the open format questions are in [graphics-textures.md](graphics-textures.md).

## State model

`state.rs` has typed enums with the Xbox raw values for every state that
affects pipeline construction (`CompareFunc`, `BlendFactor`, `BlendOp`,
`StencilOp`, `CullMode`, `FrontFace`, `FillMode`, `DepthBufferMode`,
`ColorWriteMask`, texture address/filter/op/arg), a `RenderState` struct with
D3D8 defaults, and `RenderStateType` / `TextureStageStateType` slot-index enums
so the HLE layer can forward raw `(index, value)` writes through
`RenderState::set_raw` / `TextureStageState::set_raw`.

Two hazards for the HLE layer:

* Render-state *indices* are XDK-build dependent. `RenderStateType` uses the
  canonical numbering (Cxbx's `X_D3DRS_*`, equal to 5849/5933 below index 154).
  `xdk::RenderStateTable` maps guest indices to canonical ones; it defaults to
  build 5849 (`HALO2_BUILD`, every library Halo 2 links). Cxbx keeps one
  canonical table annotated with the first build each state appears in (and
  the build it was removed), and derives a per-build index by counting the
  states present. For 5849 the only effect is that `MULTISAMPLETYPE` (154,
  removed in 4034) is absent, so guest states >= 155 sit one slot lower. Use
  `RenderState::set_guest(&table, guest_index, value)` from the HLE layer.
  Texture-stage indices for 5849 are assumed to follow the header numbering.
* The *values* are NV2A/OpenGL constants (`D3DBLEND_SRCALPHA = 0x302`), not the
  PC ones. `CompareFunc::from_xbox_or_pc` also accepts the PC numbering
  `1..=8` defensively; the Xbox values `0x200..0x207` are confirmed.

`vertex.rs` covers primitive types (including the Xbox-only line loop, quad
list/strip and polygon, which `PrimitiveType::to_host` rewrites to wgpu
topologies with index lists), FVF decoding, and `D3DVSD_*` declaration parsing
into stream layouts. Vertex data types with no float wgpu equivalent
(`SHORT1..4`, `NORMSHORT1/3`, `PBYTE1/3`, `NORMPACKED3`, `FLOAT2H`) are
handled by `repack.rs` in one of two modes (`FetchMode`, per draw in
`Draw::vertex_fetch`):

* GPU fetch (the default for translated programs; `set_vertex_fetch`
  selects the old path for tests and benches). Every type maps to a wgpu format that reads the
  guest bytes unconverted (`SHORT3` as `Sint16x4`, `NORMPACKED3` as
  `Uint32`, `FLOAT2H` as `Float32x3`, ...) and the vertex program's entry
  point finishes the decode (`shaders::vsh::InputFetch` in
  `VertexOptions::input_fetch`, part of the program key). A stream whose
  stride and offsets meet WebGPU's alignment rules is bound as is; any
  other (a 6-byte `NORMSHORT3` stream, packed odd offsets) is *realigned*:
  each attribute's bytes copied, still unconverted, into 4-aligned slots.
* CPU repack (`RepackPlan::new`, and the built-in shader always): shorts,
  bytes and packed normals converted to Float32 on the render thread.

`RepackPlan::with_mode(layout, strides, mode)` is a pure function, so the
program's `input_fetch` (computed by `Nv2aShaders`) and the pipeline's
vertex formats (`PipelineKey::from_plan`) always agree.
`NORMPACKED3` stores x in the low bits. The register number is the wgpu shader location. Multi-stream
draws are supported via `Draw::streams`.

### Shader hook
`ShaderProgram` plus `Renderer::register_shader(ShaderId, ...)`; a draw picks
one with `Draw::shader`, and `PipelineKey::shader` keys the cache. Extra
resources go in `Draw::bind_groups` (`BoundGroup`: index, group and its
dynamic offsets). `program::ProgramBindings` implements
the resource contract of `crates/formats/shaders` (docs/formats/shaders/shaders.md): group 0 holds
the vertex and pixel uniforms (dynamic offsets into one upload ring; bytes
equal to the previous draw's reuse its copy), group 1 a texture and sampler
per sampled stage (cached by views and sampler keys, dropped after four
frames unused, with a 4,096-group limit). It builds and caches the layouts per set of stage dimensions,
wraps a linked module into a `ShaderProgram`, caches samplers by
`SamplerKey` (up to 256), and binds a 1x1 opaque-black stand-in for a stage with nothing
usable bound. `d3d::nv2a::Nv2aShaders` is the user: it translates each draw's
vertex program and combiner program (or the fixed-function texture stages)
and registers one program per distinct translation.

### Batching (`RecordedDraw`, `encode_pass`, `ring.rs`)

```mermaid
flowchart LR
  R["prepared draw: validated, pipeline fetched, bytes staged in rings"] --> D[RecordedDraw]
  D --> E["encode_pass: one render pass, a new one at each start_pass draw"]
  E --> F["flush_uploads, submit, submitted()"]
```

A `RecordedDraw` holds its pipeline, buffers, bind groups, viewport and
scissor. Vertex and index bytes are staged in upload rings (`ring::UploadRing`:
one buffer per ring, written through a few 2 MB `queue.write_buffer_with`
staging views, so bytes are copied once). A ring that fills moves to a new
buffer of double the size, up to 64 MB; draws recorded earlier keep the old
one.

`encode_pass` encodes the draws into one render pass, or a new one at each
draw marked with `RecordedDraw::start_pass`, and skips viewport, scissor,
pipeline, blend-constant and bind group calls that repeat the previous draw's.

The owner flushes the rings before the submit that runs the draws and calls
`submitted()` after it, which lets the rings start over. Queued writes are
ordered after work already submitted, so a region reused after the reset
never races a draw still reading it.

### Merged passes

| Setter | Behaviour | Used by |
|---|---|---|
| default (loose rule) | consecutive draws to one target share a render pass; only counted draws and target switches split | the game |
| `GfxBackend::set_merge_masks(true)` | the exact rule: a draw whose program can `discard`, and a draw after a partly masked one with a different mask, get a render pass of their own | tests, references |
| `GfxBackend::set_merge_passes(false)` | one render pass per draw, the exact reference | tests |

`GfxBackend` encodes a pending pass (consecutive draws to one target) as one
render pass. Merging roughly doubles the main menu's frame rate. On Apple
GPUs (Metal through wgpu 30) a few draws' edge pixels depend on what earlier
draws in the same render pass left in the tile, so the exact rule splits
where that can happen.

The default is the loose rule: no draw starts a render pass of its own
because of the draw before it. It trades edge pixels a few levels off for
render-thread headroom in heavy scenes (the owner's call), because each
render pass costs two Metal command buffers and a render encoder.

The check narrows a difference down to the first draw that shows it and a
smallest set of earlier draws it needs, with each draw's bindings and
pipeline state. The alpha write mask looks like the trigger and implicit-LOD
sampling at triangle edges looks like what shows it; the rules are not
proven in general. The regression tests pin the rules, not the GPU
behaviour:

- the pixel shader generator emits `discard` only when the program can kill
  (`PixelShader::discards`, tested in `shaders/tests/psh.rs`), so most
  programs have none and stay merged;
- with the exact rule, the d3d backend gives each draw whose program can
  discard, and each draw after a partly masked draw with a different mask, a
  render pass of its own.

The built-in pre-transformed shader has a `discard` (alpha test) but samples
no textures, so its draws stay merged. Cases found, costs and the loose
rule's measurements: [merged-passes.md](../../engine/native-render/notes/merged-passes.md).

### Translation (`translate.rs`) and pipeline cache (`pipeline.rs`)

| D3D state | wgpu |
|---|---|
| `ALPHABLENDENABLE`, `SRCBLEND`, `DESTBLEND`, `BLENDOP` | `BlendState` (same factors on colour and alpha) |
| `BLENDOP = MIN/MAX` | factors forced to `One/One` (wgpu requires it) |
| `BLENDCOLOR` | `set_blend_constant` at draw time; `CONSTANTALPHA` approximated by splatting alpha |
| `COLORWRITEENABLE` | `ColorWrites` |
| `ZENABLE`, `ZWRITEENABLE`, `ZFUNC` | `DepthStencilState`; disabled = `Always`, no write; W-buffer treated as Z here (translated vertex programs store w themselves, docs/formats/shaders/shaders.md "Position fixup") |
| `STENCIL*` | front = back `StencilFaceState`, masks; `STENCILREF` is a draw-time `set_stencil_reference`; ignored on depth-only formats |
| `POLYGONOFFSET*` | `DepthBiasState`; the constant is scaled by `2^depth_bits`, approximate and unvalidated |
| `CULLMODE`, `FRONTFACE` | as D3D programs the NV2A (`SetRenderState_CullMode`, `0x3f53d0`): `front_face` is `FRONTFACE`, `cull` is `Front` when `CULLMODE == FRONTFACE`, else `Back`. Culling depends on `CULLMODE` alone; `FRONTFACE` decides `front_facing` (two-sided lighting) |
| `FILLMODE` | `PolygonMode` (`Line`/`Point` need `POLYGON_MODE_LINE/POINT`; falls back to `Fill`) |
| `BACKFILLMODE` | not expressible in a pipeline; ignored |
| `ALPHATEST*` | built-in shader: per-draw uniform and `discard`; translated programs: `PixelOptions::alpha_test` |
| `FOG*`, `SHADEMODE`, `TEXTUREFACTOR` | shader inputs (`d3d::nv2a` feeds them to the translated programs) |
| stage address/filter/mip/aniso | `SamplerKey` -> `SamplerDescriptor` (hashable); `MIPMAPLODBIAS` goes to `textureSampleBias` in the translated pixel shader, per stage and on implicit samples only, clamped to WGSL's range; standard border colours use `ADDRESS_MODE_CLAMP_TO_BORDER` when available; other colours use a shader substitution outside the texture, approximating linear filtering at the boundary; quincunx and gaussian-cubic filters approximate to linear |
| stage ops/args (`COLOROP`, ...) | typed; `d3d::nv2a::fixed_function_def` turns them into a register-combiner program |

`PipelineKey` is built from the *translated* wgpu descriptors
(`PrimitiveState`, `DepthStencilState`, `ColorTargetState`, vertex layouts)
plus a shader id and sample count, so states that translate identically
share one pipeline. Changing the stencil reference, blend constant, alpha
ref or fog colour never rebuilds one, and a `QUADLIST` draw reuses the
`TRIANGLELIST` pipeline. `PipelineCache<V>` is generic over the stored value
so its behaviour is unit tested without a GPU; `Renderer` instantiates it
with `Arc<gfx::compile::PendingPipeline>`.

### Pipeline compiles (`compile.rs`) and the pipeline cache

| Mechanism | Where | Rule |
|---|---|---|
| Compile workers | `gfx::compile::Compiler`, `H2_GFX_COMPILE_THREADS` | `Renderer::record` queues a missing pipeline; `encode_pass` collects it |
| Bounded residency | `gfx::pipeline::PipelineCache` | 1,536 draw pipelines, 128 count pipelines |
| Frame-buffer copy pool | `Backend::snapshot_surface`, `snapshot_surface_into` | 3 per surface size and format, 8 in all |
| Copy destruction | `GfxBackend::destroy_released` | at the next present but one, 64 released copies at most |
| Polling | `GfxBackend::poll` | every present, without waiting |
| Persisted keys | `gfx::pipeline_store`, `H2_PIPELINE_CACHE` | JSON lines, versioned, compacted, scoped by map |
| Native programs | `crates/engine/native-render/src/pipelines.rs` | own archive, `.native-v1` suffix |

A first-time pipeline is expensive, and about 97% of it is the Metal
compiler (the cost table is in
[pipeline-compile-cost.md](../../graphics/notes/pipeline-compile-cost.md)). wgpu 30's
pipeline cache is a no-op on Metal, so nothing compiled persists through
wgpu. The mechanisms below hide the cost instead.

- **Off the drawing thread.** `Renderer::record` does not build a missing
  pipeline. It makes a `PendingPipeline` and queues it on the compile
  workers (`H2_GFX_COMPILE_THREADS`, default half the cores clamped to 2-4,
  read through `gfx::options`; none on wasm32, where each pipeline is built
  inline, [wasm32-port.md](../../apps/web-runtime/wasm32-port.md)). A
  compiler with no workers queues nothing: a draw-priority `submit` builds
  the value there and then, since a caller that only polls
  `Pending::previous_frame` would otherwise wait for good.
  The draw is recorded as usual, and the pipeline is collected in
  `Renderer::encode_pass` when the pending pass is flushed (a target switch,
  a readback, a present). A pipeline no worker has started is built by the
  encoding thread itself, so nothing waits on a queue.
- **Priorities.** Draw-time misses go ahead of prewarming, and so does a
  prewarmed pipeline a draw needs before a worker has reached it:
  `Renderer::record` queues it again at draw priority, once
  (`Compiler::submit` queues nothing for a value already waiting at that
  priority or built).
- **Never skipped.** A draw is never dropped or deferred while its pipeline
  compiles: draws feed render-to-texture, readbacks and visibility counts
  the game reads back, so a missing draw could change the guest's own
  state. Output is identical with or without workers and with or without the
  cache (`d3d/tests/pipeline_cache.rs`). Several misses in one pass compile
  in parallel.
- **One build per module at a time.** Metal makes a pipeline's library
  from its module's source, so two pipelines of one module that differ only
  in state ask it for the same library. Asked from two threads at once,
  the second waits inside Metal on the first's build, and that build can
  wait for good on the compiler service's reply: both workers stop and
  every later pipeline stays pending. `gfx::churn::create_render_pipeline`
  runs each build under its vertex module through `compile::Exclusive`, so
  builds of one module take turns and builds of different modules still run
  side by side. Calls to `device.create_render_pipeline` that skip `churn`
  are not gated.
- **Bounded residency.** Each renderer holds up to 1,536 draw pipelines and
  128 count pipelines. A draw miss at the cap evicts the coldest quarter,
  including entries kept only for prewarming. Prewarming takes available
  slots. Recorded draws retain their pipelines, and queued compile slots use
  weak references so eviction can free the inputs of work that has yet to
  start. `Nv2aShaders::follow_map` drops cached texture groups on map
  changes.
- **Frame-buffer copies are a fixed pool.** A draw that samples a frame
  buffer reads a copy of it, a texture at the target's size (about 19 MB at
  2560x1920). The device keeps at most three per surface size and format and
  eight in all, made once (`Backend::snapshot_surface`) and refilled in
  place by a GPU copy (`Backend::snapshot_surface_into`). The ordering and
  the backends are in docs/graphics/d3d.md, "Frame buffers as textures".
- **Frame-buffer copies are destroyed, not just dropped.** A copy for a
  draw that samples a frame buffer is a `HostTexture` whose handles share one
  release token. When the last handle drops, the texture goes on its
  backend's released list, and the backend destroys it at its next present
  but one (`GfxBackend::destroy_released`, counted in
  `BatchStats::snapshots_destroyed`). `wgpu::Texture::destroy` frees the
  memory once the GPU is done with it, even while a cached bind group or view
  still holds a handle; dropping alone would keep every copy a cache holds for
  as long as the cache does. The one-present delay covers the copy's uses: by
  then this backend's are submitted, and so are a scaled view's uses of a
  reference copy. The same present drops the `ProgramBindings` texture groups
  over the destroyed copies (`forget_textures`). A backend holds at most 64
  released copies; more are only dropped.
- **Every present polls.** `queue.submit` already frees what finished GPU
  work released. A present also calls `device.poll(PollType::Poll)` without
  waiting (`GfxBackend::poll`), at the guest's `Swap` (`submit_present`) and
  at host-only display frames (`show_replay`). A `D3DSWAP_FINISH` wait polls
  already. The upload pool keeps up to four idle submissions within 128 MiB
  of combined CPU staging capacity and GPU buffer size
  (`gfx::ring::UploadPool`).
- **Persisted keys, prewarmed.** `gfx::pipeline_store` appends every
  pipeline a draw needed to a JSON-lines file: the NV2A program
  (`ProgramKey`: microcode or the pre-transformed program, the combiner
  program without constants, the code-changing options), the maps each
  program drew on, and the `PipelineKey`.
  - *Versioned.* Every line carries the record version
    (`nv2a::STORE_VERSION`, from `PROGRAM_KEY_VERSION` in `nv2a.rs` and
    `gfx::pipeline::KEY_VERSION`). Only the running build's version loads.
    Lines of an older version, lines with no version and torn lines are
    dead; a newer build's lines are kept for it. A key whose meaning
    changes while it still parses bumps the version.
  - *Compacted.* When dead lines (stale, torn, duplicate, or naming a
    program never recorded) reach `COMPACT_DEAD_LINES` or a quarter of the
    file, `PipelineStore::open` writes the live lines to a temporary file
    and renames it over the cache. One process appending during a rewrite
    can lose that append, but no reader sees a partial file. A file with no
    record in it is never rewritten.
  - *Scoped by map.* The game publishes each loaded map
    (`pipeline_store::set_map`, from the `loaded_map` feature), and a
    program's first draw on a map records a sighting. At startup
    `Nv2aShaders` prewarms the programs seen before any map loaded and on
    the main menu (`MENU_MAP`); when a map loads it prewarms that map's. Each
    scope takes the most recently seen programs first, at most
    `PREWARM_PROGRAMS` (1024; `H2_PREWARM_PROGRAMS`, `0` or `off` for none).
    A new scope replaces what is left of the last, on the prewarm thread and
    on the compile workers (`Renderer::drop_prewarms`; `Compiler::prewarm`
    tags each with its renderer). The menu a boot publishes after the
    startup scope went out is not a new scope; the menu after a level is
    (`next_scope` in `nv2a.rs`). A scope's registered programs have their
    recorded pipelines queued again, so a dropped prewarm is redone when its
    map comes back. An unbuilt pipeline still in the cache is reused: a draw
    that needs it queues it at draw priority. Why prewarming is bounded:
    [pipeline-cache.md](../../engine/native-render/notes/pipeline-cache.md#2026-11-21-the-main-menu-after-a-level-at-5-to-12-fps).
  - *Paced.* One thread translates the batch and makes each program's
    module, at most `PREWARM_BACKLOG` (16) ahead of registration. Each
    present (`ShaderProvider::maintain`) registers at most
    `PREWARM_PER_PRESENT` (8) of them and queues their pipelines on the
    workers. A draw that needs a program the thread has not delivered
    translates it on the spot and the thread skips it. Registered programs
    keep their module, which later pipelines of the same program are built
    from, and their recorded pipeline keys. The thread's and the
    translator's allocations are tagged `render.prewarm` and
    `render.translate` in mem-watch.

  The file is `H2_PIPELINE_CACHE` (a path, or `off`), by default
  `pipelines-v2.jsonl` in the cache directory
  ([storage.md](../../runtime/vfs/storage.md#host-directories)). It derives from
  the game's shaders, so it is never committed. `h2 play` and `h2 run`
  (`H2_BOOT_GFX`) use it. Why it is bounded: [pipeline-cache.md](../../engine/native-render/notes/pipeline-cache.md).

The native world, object, light, fog, water and decorator programs use
`crates/engine/native-render/src/pipelines.rs`. Their utility workers
compile observed target formats, vertex layouts and render states against
the current map's shader modules. The archive appends `.native-v1` to the
configured cache filename and stores shader fingerprints and descriptors. It
accepts up to 8,192 recipes through a nonblocking 256-message queue, and a
live program keeps up to 256 pipeline variants.

The GPU loader reads the archive on a worker and starts matching variants
when their programs load. A newly requested variant takes priority over
those prewarms. D3D draws remain eligible until a later guest swap observes a
validated pipeline. Disabling the disk cache still permits async compiles.

In frame stats (`H2_FRAME_STATS`) the `pipelines` counter counts the
pipelines the game thread had to wait for or build at encode time (the
`pipeline wait` span), not cache misses: a miss a worker finished in time
costs the frame nothing. Workers record no timeline spans.
`Renderer::cache().misses()` still counts misses.

## Live texture memory

The native renderer registers its device with the memory watchdog, even
when it draws without an app frame handoff. Renderers and handoffs sharing
a device have one registration. The flight recorder and
[`host.memory.gpu`](../../extensions/agent/agent-api-host.md#finding-a-leak-after-the-fact)
report the same counters.

`native.display_raster_pixels` sums the physical scene area of the latest
display draw of each live renderer, excluding any extra eye or scope passes.

On macOS, `gfx.metal_<owner>_textures` and `gfx.metal_<owner>_bytes`
measure live textures by creator. `gfx::texture_memory` reads Metal's
`allocatedSize` once per texture and retires both gauges on its final
native release. Cached views and queued work can keep an allocation alive
after a resize. The gauges appear on first use.

| Owner | Textures |
|---|---|
| `scene`, `game`, `auxiliary` | scene colour and depth, game table entries, other frame targets and reflection copies |
| `presenter`, `handoff` | presenter depth and offscreen colour, app frame slots |
| `glow`, `screen`, `snapshot`, `smaa`, `glamour` | opaque glow copies, screen effects, snapshot scratch, antialiasing and glamour targets |
| `showcase`, `ui_target` | model previews, overlay offscreen, depth, blur and held targets |
| `ui_bitmap`, `ui_glyph`, `ui_movie` | overlay bitmaps, font pages and movie frames |

The `glow_bound` and `world_bound` rows are **overlapping subsets** of
these owners. Each counts a texture once across all views in the glow
binding cache or the world material accumulation target cache. Exclude
both rows when summing creators. The device total also includes untracked
textures, buffers and driver allocations.

Compare the same menu at its original raster, after a resize, and again
at the original raster after pending submissions drain. If live bytes stay
above their starting value, compare the two binding subsets with the
creator rows to see which caches still reference the allocations.

## The device's turn

The render thread draws and the main thread presents the window on one
wgpu device. wgpu-core 30 holds the device's snatch lock, a task-fair
`parking_lot` `RwLock`, for reading through all of
`CommandEncoder::finish`, where a frame's passes are encoded, and takes it
for writing in `Queue::present`. A present that arrives while the render
thread finishes an encoder waits to write, and every new reader queues
behind it, the render thread's next `Queue::submit` included. Both
threads spin on `thread_yield` before they sleep.

`gfx::turn::hold` is one mutex around the long spans:

| Holder | Span | Where |
|---|---|---|
| render thread | an encoder's finish, its upload copies and the submit | `frame_graph::Walk::submit` through `gfx::turn::submit` |
| main thread | the window's present | `app::shell` redraw, `app::embedded`, `Presenter::present` to a window |

A present then waits on the mutex, comes in between two of the render
thread's submits, and holds the snatch lock for writing only while the
render thread's reads are short (recording calls). The turn changes no GPU
order: each thread's submissions keep their order, and the window reads a
frame only after the render thread published it. It does not nest, and no
wgpu callback takes it. The samples behind it are in
[the VR render-thread note](../../extensions/game/notes/2026-12-05-vr-render-thread.md).

### Waiting on the GPU

A thread that waits for GPU work it submitted (a blocking readback, the
`render.picture` surface copy) waits on the work's callback, never inside
`device.poll` with `PollType::Wait`: that holds the snatch lock for
reading until the GPU has finished everything submitted before the work,
so the window's present waits to write for as long, holding the turn, and
the render thread's next submit waits behind both. With a stereo draw a
frame or more behind on the GPU, every such wait stalls the render
thread for that long. `gfx::readback::wait_for_callback` looks at the
device (`PollType::Poll`, a short read) once a millisecond and waits on
the callback's channel in between; `try_read_texture` and the picture's
`SurfacePair::write` (`crates/apps/app/src/picture.rs`) use it. Tests and
offline tools that own their device may still wait inside the poll.

## What the crate holds

Draws are made by `native-render`'s stages; this crate supplies the retail
tables, `RecordedDraw` and `encode_pass`, the pipeline compiler and the
program bindings. Translated shaders come from `crates/formats/shaders`
(vertex programs, register combiners and the fixed-function texture stages
as a synthesized combiner program); fog follows the NV2A fog unit as D3D
programs it (shaders.md "Fog").

### Gaps

* Untransformed fixed-function vertices (transform, lighting, texgen),
  fixed-function bump-env ops, colour key and point sprites.
* Multisampling states, point size, line width, edge AA and dithering.
* The D3D flicker setting and the kernel TV encoder's flicker/luma settings
  are recorded, but neither filter reaches presentation (see
  `crates/runtime/kernel/XAPI.md`).
* Exact linear filtering at custom texture borders and `D3DTSS_COLORKEY*`
  are not modelled (no retail Halo 2 material sets `COLORKEYOP`).

## References (pinned)

* Cxbx-Reloaded `585c49a50af1255ab155099e06f24505f9c5a800`:
  `src/core/hle/D3D8/XbD3D8Types.h` (format table, header masks, `X_D3DRS_*`,
  `X_D3DTSS_*`, `X_D3DTOP_*`, `X_D3DPT_*`, `X_D3DFVF_*`, `X_D3DVSD*`).
* xemu `4bdad199102b22ed0cfa998e9af6b35d76238b3e`: `hw/xbox/nv2a/nv2a_regs.h`
  (`NV097_*` constants), `hw/xbox/nv2a/pgraph/texture.c` (layout and sizes),
  `hw/xbox/nv2a/pgraph/swizzle.c`, `hw/xbox/nv2a/pgraph/gl/constants.h`
  (per-format channel swizzles), and the NV2A LOD bias in
  [xemu's texture sampler](https://github.com/xemu-project/xemu/blob/master/hw/xbox/nv2a/pgraph/vk/texture.c).

Both projects are GPL-licensed; this crate contains no code from either.
Constants and layouts are facts about the hardware and SDK ABI that we
re-derived from their descriptions and cite for traceability. The repository
license is `MIT OR Apache-2.0`; keep it that way by describing, not copying,
when reading these sources.
