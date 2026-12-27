# FrameScene: a native renderer that owns the frame (design)

Status: Partly built. Slices 0 to 3 are built; slices 4, 5, 6 and 8 are partly built (per the table below); slices 7, 9 and 10 are design.
Code: `crates/engine/frame-scene` (the type), `crates/engine/scene-extract` (guest memory to scene), `crates/engine/native-render` (scene to GPU), `crates/engine/render-bridge` (the frame step).
Switch: `impl.render.native` (on; `=off` is the D3D path, kept as the reference), `frame-scene.sink` and `frame-scene.census`, listed in [switches.md](../../runtime/switches.md).

This page is the spec for change 7 of the [architecture review](../../reviews/2026-11-20-architecture.md) (section 4.3 and section 5 item 7) and lane 7 of the [sim review](../../reviews/2026-11-20-sim.md) (the presentation snapshot): types, threads, the order of work, the gates for each slice. Evidence labels as in [feature-engine.md](../../hooking/hooks/feature-engine.md): **Code**, **S** (supposed), **Estimate**. Addresses and offsets are research points. No game data.

| Slice | State | Detail |
|---|---|---|
| 0 | built | [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md) |
| 1 | built | [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md) |
| 2 | built | [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md) |
| 3 | built | [framescene-slice-3.md](../../graphics/framescene-slice-3.md) |
| 4 | layer draws from the plan built (layers 1, 2, 5, 7, 8, 17, 20 and the first person's, groups of layers 10, 11, 14, the object filter); entry replacement not built | [Slice 4](#slice-4-whole-call-replacement-for-the-opaque-block) |
| 5 | extraction of fog, water and post, fog and water recorded on the render thread; entry replacement not built | [framescene-late-passes.md](../../graphics/framescene-late-passes.md) |
| 6 | carried census, private draws of sealed scenes, display owner (on wherever a renderer runs); scheduling, parity and timing gates not measured | [framescene-owner.md](../../graphics/framescene-owner.md) |
| 7 | design | [framescene-display-rate.md](../../graphics/framescene-display-rate.md) |
| 8 | pure blend and the display-rate loop built; the loop blends view cameras and scene-backed opaque models | [framescene-display-rate.md](../../graphics/framescene-display-rate.md) |
| 9, 10 | design | [framescene-display-rate.md](../../graphics/framescene-display-rate.md), [framescene-deletion.md](../../graphics/framescene-deletion.md) |

Other pages: [framescene-parity.md](../../graphics/framescene-parity.md) (section 9), [framescene-measure.md](../../graphics/framescene-measure.md) (section 12), [framescene-deletion.md](../../graphics/framescene-deletion.md) (sections 11 and 13).

## 1. Where it stands

- `impl.render.native` is the one render switch and is on by default.
- On the default path, native stages contribute to the D3D frame. The guest runs its render front end on the game thread. At a hook, a stage reads guest memory, prepares draws on the game thread and hands the D3D device packets that join its open pass (`gfx::RecordedDraw`). The stage then makes the guest skip the replaced items by editing mask bits and restoring them ([native-renderer.md](../native-render/native-renderer.md)). The A/B against D3D is in [notes/native-ab.md](../../graphics/notes/native-ab.md).
- Open on that path: the object walk gives back a part only when what it reads does not read (`walk_unsupported`, by cause `walk_part_*`), the lights stage keeps a light's layers on D3D when a pass is refused by name or the additional casters run, and side passes at a render scale above 1 are not deferred.
- Some renderer hooks still read records through `dyn GuestRead`. The camera reader and object walk live in `scene-extract`. The renderer takes their results through `frame-scene`.
- 60 and 120 fps are display frames between the last two sealed scenes, drawn by the frame owner on the render thread (section 7). Without a paced frame owner every scene is shown once, at 30 fps. That covers `frame-scene.sink=off`, a headless run, no render thread, and a frame the owner declines.

## 2. Decisions

The user's decision is that rendering is one path: the sim runs, then the native renderer draws, and nothing is drawn twice. The rest follows from that and from the two reviews.

1. **`FrameScene` is the only thing the renderer reads.** It is owned, typed data with no guest addresses and no borrowed guest memory. It is built on the sim thread during the frame step that follows the frame's ticks, sealed, and published. After the publish nothing reads guest memory to draw.
2. **Two grades of content, one renderer.** *Typed* content is extracted from engine records (camera, visible clusters, object instances and palettes, lights, fog, post parameters) and the guest code that would have drawn it does not run. *Carried* content is a guest draw that the D3D state model resolved (a `ResolvedDraw`, which holds no guest pointers), stored in the scene at its place in the frame order instead of being sent to a backend. The native renderer draws both. A stage moves from carried to typed when that saves guest time or is needed for smooth motion. Carried content is the fallback for everything, which lets the renderer own the frame before every stage is typed.
3. **The tick does not change, and neither does what it can see.** The guest's render front end writes state the tick reads (section 5). Every slice keeps those writes, by leaving the guest code that makes them running or by making the same writes from Rust in the same order. The gate is the gameplay digest series, not pixels.
4. **Stages skip guest work by whole-call replacement, not by mask bits.** When a stage is typed and has no remainder, its guest entry (a layer draw for one layer, the light pass, the screen effects) is implemented as "do the tick-visible writes, return". `skip.rs` and the per-draw admissions go.
5. **No new switches.** Each slice lands under `impl.render.native`. `=off` stays the whole D3D path until the deletion in section 11, and then the switch goes too. Diagnostics are agent API methods.
6. **Interpolation is a property of the renderer.** With two scenes in hand the render thread draws any number of frames between them. There is no D3D-side interpolation.
7. **Open items are not patched on the tenant path unless they block a slice.** Deferring side passes above 1x is not done: slice 6 removes the second copy, and with it the problem. The object-walk fallbacks and the refused lights are slice 3, because typed stages need them gone to drop their guest entries.
8. **The stage 7a ports and the pipelined-frame worker stay stopped.** `FrameScene` replaces the worker. The scene passes are not ported as an orchestrator; decision 4 needs only entries.

## 3. The frame, today and after

```text
today (impl.render.native=on)
  guest thread   input | tick | guest render front end ................ | Swap, wait
                                 |hook: read guest, prepare, packets|
  d3d-render                     decode'd draws + native packets -> encode -> submit
  window         composite the newest published frame

after slice 6
  sim thread     input | tick | frame step: owners, extract, carry | publish | wait
  render thread  take (S[n-1], S[n]) -> blend -> cull -> encode -> submit   (display rate)
  window         composite the newest published frame
```

The guest thread becomes the sim thread. It never waits for the GPU. The render thread never touches guest memory and takes no guest lock.

## 4. The `FrameScene` type

### 4.1 Crates

| Crate | Holds | Depends on |
|---|---|---|
| `frame-scene` | draw records, primitive list selection and transparent ordering (both in `layer_sort`), the builder, the two-scene history and the blend | `frame-types`, `timeline`, `bytemuck`, `serde` |
| `scene-extract` | guest records and the simulation's view builders | `frame-scene`, typed simulation readers, plus `engine` with the default `frame-step` feature |
| `native-render` | `FrameScene` to wgpu and the remaining render hooks | `frame-scene`, `scene-extract` without default features, `gfx`, `shaders`, `tags`, `map`, `wgpu` |
| `gfx` | the data types both sides need: `ResolvedDraw` and its parts, `PixelRect`, the packet and target types (`ExternalTarget`, `ExternalDraws`, `ExternalBundles`, `TargetCopy`), and the NV2A pipeline key (`d3d::nv2a`'s `NativeDrawKey`, `NativeDrawMaterial`, `NativeDrawProgram`, `w_buffered`, `d3d_fog`) | as before |
| `frame-types` | the types `d3d` and `frame-scene` share: the carried part (`carried`), the render camera (`camera`) and the view and instance keys (`keys`). `frame-scene` re-exports them under its own paths | `serde` |
| `d3d` | the guest-facing device. Depends on `frame-types` to fill the carried part and to classify its draws against the scene's cameras (`ReplayFrame::classify_cameras` takes `FrameScene::view_cameras`). Shrinks in section 11 | `gfx`, `shaders`, `frame-types` |

`render-bridge` uses `scene_extract::layout` directly for camera reads and the object walk. Flare quads and rings, decorator instances and geometry, vertex program classification and transparent sort keys live in `frame-scene` so both sides use the same types and math.

Check the renderer alone with `cargo check -p native-render --tests`. Building it alongside `render-bridge` or enabling `native-render/differential` also enables `scene-extract/frame-step` through Cargo feature unification.

### 4.2 Shape

Flat arrays and index ranges, so a scene is a handful of allocations that are recycled, and so the blend can walk it without chasing pointers.

```rust
pub struct FrameScene {
    pub id: SceneId,            // map_epoch, guest frame number, tick after this frame's ticks
    pub stamp: Stamp,           // published: Instant (sim thread, at publish); ticks_run: u8 (0, 1 or 2)
    pub cut: Cut,               // bitset: map or BSP change, revert or state.load, view-set change
    pub campaign: bool,         // the game globals' mode is 1 (solo or co-op), not multiplayer
    pub views: Vec<View>,       // at most 4 game views plus the alternate view
    pub clusters: Vec<u16>,     // visible cluster ids; views index ranges of it
    pub instances: Vec<Instance>,
    pub parts: Vec<PartDraw>,   // what each instance draws, in the guest's layer order
    pub rows: Vec<Row>,         // [[f32; 4]; 3] palette rows, world space; 48 bytes
    pub lights: Vec<Light>,
    pub shadows: Vec<ShadowMap>,
    pub carried: Carried,       // ordered guest ops per slot (4.4)
    pub uploads: Vec<TextureUpload>, // guest-made textures changed this frame (Bink, glyph pages)
    pub overlay: Overlay,       // one ordered list over the views: Quad, TextRun, Fill, MovieFrame, Blur, ModelView items, each with its clip rectangle and overlay slot (frame-scene/src/overlay.rs)
}

pub struct View {
    pub key: ViewKey,           // kind (game, cinematic, alternate), player index, view index
    pub cut: bool,              // this view's camera cut this tick (4.5)
    pub camera: Camera,         // position, forward, up, fov, near, far, viewport: today's RenderCamera
    pub first_person: Option<FirstPerson>, // its own projection, parts and rows in camera space
    pub clusters: Range<u32>,
    pub instances: Range<u32>,  // into FrameScene::instances, in the guest's order
    pub lights: Range<u32>,
    pub world: WorldState,      // texaccum use (a layer draw's material inputs are its LayerPass's)
    pub fog: FogState,          // planar and atmospheric fog words, resolved
    pub water: WaterState,
    pub post: PostParams,       // colour pass, screen effects, glow, fades: values, not draws
    pub slots: [Range<u32>; Slot::COUNT], // into Carried::ops
}

pub struct Instance {
    pub key: InstanceKey,       // object datum handle with its salt; identity across scenes
    pub model: ModelId,         // render model tag datum
    pub lod: u8,                // as the guest's setup chose it
    pub permutations: Permutations, // the guest's per-view permutation bytes, by value
    pub sphere: ([f32; 3], f32),
    pub lighting: Lighting,     // today's object_lighting record, by value
    pub defaults: Defaults,     // material function inputs, evaluated
    pub parts: Range<u32>,
    pub teleported: bool,       // set by extraction when the engine says so, else by distance
}

pub struct PartDraw {
    pub section: u16, pub part: u8, pub layer: u8,
    pub implementation: u8,     // the record's layer-3 implementation
    pub material: MaterialId,   // shader tag datum
    pub rows: Range<u32>,       // palette rows, already remapped for this section
    pub flags: PartFlags,       // stencil marking, strip topology (slice 3)
}
```

`Light`, `ShadowMap`, `FogState`, `WaterState` and `PostParams` take the fields today's stages read at their hooks (`native_render::lights::Light` and `LightConstants`, `shadows`, `fog::FogWords`, `post`), by value. The last three are `frame_scene::late`'s ([framescene-late-passes.md](../../graphics/framescene-late-passes.md)). `ModelId`, `MaterialId` and texture ids are tag datums plus the map epoch; they name GPU resources the loaders built from the tags, never guest pointers. `InstanceKey` is opaque to the renderer.

Bounds come from the guest's own tables (850 render records, 2,560 layer entries, **Code**, `object_walk.rs`), so a scene's typed part is a few hundred kilobytes at most (**Estimate**).

### 4.2.1 The view's slots

`frame_scene::view_slot::ViewSlot` is the traced draw order of one game view as data (`crates/engine/frame-scene/src/view_slot.rs`). Its variants are slots 1 to 13 of `render_scene_passes` `0x0002bcd0`, each with its guest call site in the doc comment, then the per-frame overlay `Hud`, `Fade`, `Ui`.

- `ViewSlot::decal(mode)` maps decal mode 0 to slot 2, mode 1 to slot 5 and modes 2 to 6 to slot 7 (`DecalsLate(mode)`, in mode order); other modes have no slot.
- `Ord` is draw order.
- Layers 18, 19 and 21 have no slot of their own: they draw at their sorted entry in slot 9, or 10 for the first person (`ViewSlot::sorted_layer`), each after the view snapshot its handler takes (`native_render::snapshot_gpu`; [notes/2026-11-27-snapshot-slot.md](../native-render/notes/2026-11-27-snapshot-slot.md)).
- Each overlay item names its slot (`OverlayItem::slot`, `Ui` unless its producer tags its part with `Overlay::set_slot`; `Overlay::in_slot` lists one slot's items). The HUD's parts are `Hud` (`game::hud_overlay`: `place_hud`, `place_text`, and a captured tag quad, glyph or screen draw inside the HUD's scope).
- Tests: `view_slots_follow_the_traced_order`, `every_decal_mode_has_a_slot`, `the_snapshot_layers_draw_in_their_sorted_lists_slot`, `the_overlay_draws_hud_then_fade_then_ui`, `a_hud_part_keeps_its_slot_in_the_scenes_list`.

A text run is shaped in Rust (`native-render/src/text.rs`: `FontFace::from_tag` reads the font tag, its glyph metrics give the pens, its bitmaps are packed once into `GlyphPages`, never the guest's glyph cache) and is one `TextRun` item, so one draw under its clip's scissor.

### 4.3 What is extracted, and where from

| Content | Source on the sim thread | Grade at the end | Slice |
|---|---|---|---|
| Views and cameras | the view records `render_game_views` `0x002234e0` builds (`RenderCamera::read`) | typed | 1 |
| Visible clusters, placements | the Rust scene lists (`feature::native_scene_lists`: camera visibility) | typed | 1 |
| Object instances, parts, palette rows, lighting | the Rust object setup and render records (`native_scene_lists::setup`, `objects::record_rows`, `object_lighting`) | typed | 1 |
| First person | the layer-3 caller in `0x0003fdf0` (return `0x00040136`): its items, each record's mode at `+4`, the owner's lighting | typed | 3 |
| World layers 1, 3, 5, 7, 8, 20 state | each layer draw's material inputs at its begin (`scene_extract::layout::layer_inputs`: the render time, the view-wide engine inputs, the defaults) and each object item's lighting, which carries the lightmap cycle | typed | 1 (layer 3), 3 and 4 (rest) |
| Model decorators | the layer-3 list's items of build `0x0004de20`, each instance's `v11..v15` as the draw `0x0004e260` sets them ([native-decorators.md](../native-render/objects/native-decorators.md)) | typed | 4 |
| Lights and their geometry | the Rust light order and gathered light geometry (`native_scene_lists::lights`, `native_lights::draw_view`) | typed | 3 |
| Shadow maps | the shadow layers' casters and projections (`native_shadows`) | typed | 3 |
| Fog (layer 16), water (layer 6) | the device-resolved fog words; the layer gates and items (`scene_extract::late`, the glue) | typed | 5 |
| Post: colour pass, screen effects, glow | the arguments of `0x00013870` and its callees (`scene_extract::late::post`), the strip rows of `0x0002d565` | typed | 5 |
| Gels | the template and quad sites | carried, then typed | 6, 9 |
| Transparents | the sorted list `0x0001e370` dispatches | carried, then typed | 6, 9 |
| Decals, particles, contrails, effects | the producers' draws | carried, then typed | 6, 9 |
| Sky model | per-view node rows, section part and layer-15 material at its indexed strip ([native-renderer.md](../native-render/native-renderer.md)) | typed; a refused strip keeps its guest draw | 6 |
| Other layer-15 draws, layers 18, 19, 21 | their draws | carried | 6 |
| Lens flares and their visibility tests | the flare writer `0x00020bb0` and reader `0x00020770` | typed (a native query) | 6 |
| HUD, menus, loading screens, movies | the UI dispatch `0x00147af1`, the fallback view `0x002232a0` | carried | 6 |

"The Rust scene lists" matters: `feature::native_scene_lists` already builds the visibility lists, object setup and render records in Rust and publishes them into guest memory for the guest's consumers. Extraction takes the same results before they are written out. When a list's last guest consumer is gone (its stage is typed and has no remainder), the write to guest memory stops, except for the words section 5 lists.

### 4.4 The carried part

```rust
pub struct Carried { pub ops: Vec<GuestOp> }

pub enum GuestOp {
    Draw { draw: ResolvedDraw, camera: CameraUse },
    Clear { target: TargetRef, rect: PixelRect, what: ClearMask, values: ClearValues },
    Bind { colour: TargetRef, depth: TargetRef },
    Copy { from: TargetRef, to: TargetRef, rect: PixelRect }, // framebuffer snapshots, scene copies
}

pub enum TargetRef { SceneColour, SceneDepth, Aux(AuxId), Texture(TextureId) }
pub enum CameraUse { Screen, View { view: u8, block: ViewBlock }, Unknown }
```

`Slot` names a position in the frame, in the guest's order: `Opaque`, `AfterOpaque`, `AfterLights`, `Transparents`, `AfterPost`, `Overlay` (HUD and UI), and `Outside` (frames that never enter a game view). The D3D device fills the slot the frame step declared current ([framescene-owner.md](../../graphics/framescene-owner.md)).

`Aux` targets are the guest's own side targets (a blur chain in a menu, a gel target) for a stage that is still carried. The renderer makes one texture for each at the display scale and plays the ops in order. Nothing in a scene can be read back by the guest (section 8.3).

`CameraUse::View` marks a draw whose vertex program's view block (`VIEW_CONSTANTS`) was rebuilt on the host from the view's camera and matched the uploaded words bit for bit. That is high-framerate.md's rule for design D, applied at capture: only such a draw may be redrawn with a blended camera. `Unknown` is drawn as the tick drew it.

### 4.5 Who writes, who reads

- **Writer: the sim thread only**, through `SceneBuilder`, during the frame step. Typed parts are written at fixed points (section 5.1). The builder seals a `View` when its last point has run, and the scene at the present. A sealed scene is immutable (`Arc<FrameScene>`).
- **Readers: the render thread**, and through it the agent API (`render.scene`, `render.frame`). The editor and `viewer` become readers later by building scenes without a guest (out of scope here; it is why `frame-scene` has no guest or GPU dependency).
- **Cuts.** Extraction sets `View::cut` on a scripted camera cut (by observing the scripted camera path `0x0016c840`), on a respawn, and by a position and angle threshold as the backstop. `FrameScene::cut` is set on a map or BSP change, a checkpoint revert, an agent `state.load` and a change in the set of views.
- **Recycling.** The render thread returns a scene's buffers to the sim thread through a free list when it drops the scene. No allocation in the steady state.
- **Back to the sim: nothing that changes guest memory.** The render thread sends counters, capture results and query results on a `RenderFeedback` channel. Lens-flare pixel counts are the one value the guest reads; they are answered by polling, as `GetVisibilityTestResult` is, and under the same rule for deterministic runs (`d3d::Device::set_visibility_poll(false)`, which the deterministic tests set: the answer waits). Any later feature that needs a render result in the sim applies it at a tick boundary and records it in films as an input.

## 5. The frame step and what the tick can see

### 5.1 The step

After the simulation ticks, `render_frame_and_present` enters the native frame.
The game thread builds scene items and queues stages. The render owner draws
the sealed frame. [Render loop](../engine/render-loop.md#one-frame)

| Point | Frame work |
|---|---|
| Game view records | Build the cameras and split rectangles, suspend the borrowed Havok pool and run display upkeep. |
| Per game view | Flood the visible portals, extract world and object items, queue the view's native stages and player overlay. |
| Final record | Draw the full-screen UI and apply the freeze frame. |
| Outside or loop view | Build the full-screen camera and collect movie, menu or loading overlays. |
| Present | Update the present counter, seal the scene and publish it to the render owner. |

### 5.2 Writes the tick reads

The render census ([notes/pipelined-render.md](../render-bridge/notes/pipelined-render.md), "Every dependency line" and "The new dependency sites") and sim mode ([sim.md](../../live/sim-bench/sim.md), "What the render writes that the sim reads") list them. The frame step leaves each one as the guest would:

| State | Writer in the guest's frame | Rule for a replaced entry |
|---|---|---|
| The shared random seed `[0x004e7408]` | object code the render reaches (`0x001032a0`) | **Blocking.** A replaced entry makes the same draws from the seed in the same order, or it still calls the guest function that makes them. A sim-mode run already differs from a rendered run here |
| The effects random word | particle draws | the particle producers keep running and keep drawing from the word; the typed effect list (`frame_scene::effect`, in the guest's visit order) carries what they produce, not the draws |
| Animation cache use stamps (`+0x14` per entry) | `animation_resource_get` `0x001237e0` | replayed in visit order, as the pipelined prototype does |
| Present counter `0x00485aa0`, frame timing `0x004e63a8` | `0x00013f10`, the frame wait `0x0012b2e0` | guest code keeps running |
| Game-time bracket | `0x00146de0` and `0x00146b80` around `render_views` | `one_frame::upkeep` suspends and reconstructs the borrowed Havok pool |
| Render frame counter `0x004ba034`, the one-shot byte `0x004e6098` | `render_views`, `0x00223080` | frame upkeep and `engine::view_records` update the words |
| Texture, geometry and animation residency, the async I/O pool | the render's cache requests | the object setup (`0x00133790`, [native-objects.md](../native-render/objects/native-objects.md), "Object setup") makes the guest's stamps and requests in its own turn; a request that needs a new queue entry is the guest cache's service; the renderer's own resources come from the tags and do not depend on them |
| Object visit marks, the object `+0xcc` handle, light render fields, the render-state cache | the gathers and the object setup | the frame writes the render's own copy, and the tick's bytes go back at the frame's end (`game::render_scratch`, [sim-render-split.md](../sim-bridge/sim-render-split.md), "6. Render scratch and stamps"); the visit marks are not in the store |

Each slice that replaces an entry adds its row to a table in `scene-extract`'s doc comment naming the writes it reproduces and the test that proves each. The gate in every slice is the gameplay digest series (and the arena hash) of a run, identical with `impl.render.native=off` and `on` ([framescene-parity.md](../../graphics/framescene-parity.md)).

A consequence, not a goal: a host that runs the frame step with extraction turned off would match a rendered client tick for tick, which sim mode cannot today.

## 6. Threads

| Thread | Does | Never |
|---|---|---|
| **sim** (the `guest` thread) | input, ticks, the frame step, publish, the logical frame wait | waits for the GPU, encodes, submits |
| **render** (`d3d-render`) | owns the pass graph and every GPU resource the frame uses; takes scenes, blends, culls, encodes, submits, publishes to the window's `TripleBuffer` | reads guest memory, takes the guest memory lock, runs guest code |
| **window** | composites the newest published frame (`app::frame`) | |
| **loaders** | tags to GPU resources at map load and on demand; pipeline compile workers (`gfx`) | |

**Hand-off.** The sim does not wait for the render thread, except to hand over a frame a capture reads back when eight of those are already waiting. `frame_scene::mailbox` has one mode in every run (play, `--unpaced`, headless, `H2_BOOT_STOP_AT_PRESENT`, film export):

```
sim:    publish(f1) publish(f2) publish(f3) publish(f4)    does not wait
queue:  [f1]        [f2]        [f2k, f3]   [f2k, f4]      f2k: read back
render:       take f1 ...draws...           take f2k, take f4
```

| Case | Behaviour |
|---|---|
| a scene the render thread has not taken | the newest replaces it; `Stats::dropped` and the process count `timeline::scenes_dropped` rise (the window title's and the watermark's `dropped`) |
| a frame a capture reads back (`render.capture`, `render.capture_clip`, `H2_BOOT_GFX`; `native_render::Frame::is_read_back`) | kept: drawn in order before the newest. With `KEPT_CAPACITY` (8) kept frames waiting, `publish` waits for the render thread to take one, so a clip on a busy machine slows the sim rather than losing frames. After `KEPT_WAIT` (5 s) it is published like any other, can be replaced, and its capture fails. wasm32 never waits |
| the render thread has exited | `publish` returns the scene |

The render thread keeps the last two scenes it took for the display frames between them (section 7); the queue holds none for it. A replaced scene changes nothing the tick reads: the frame step writes only the render-private store ([sim-render-split.md](../sim-bridge/sim-render-split.md), "The one rule"), and the renderer reads only the published frame, never guest memory. Under `--unpaced` the game runs at the sim's own rate, so the title's `guest` rate is the sim's and `shown` is what the window drew.

**Residency.** At map activation the object loader reads the scenario's object palettes. It prioritises those definitions in its tag scan and queues each distinct render model for GPU upload once. Each model's upload publishes its geometry and its immutable material implementation masks together. The object planner checks the published state before accepting a draw. The BSP loader uses the same target-independent worker command for its geometry, material programs and stage textures.

`render.scene` samples palette readiness on each game-view entry and joins it to the completed original present. A ready palette covers all its renderable definitions, every drawable model part and the layer-3 material implementations they require. A partial model, an invalid reference or a pending upload prevents a successful readiness gate.

Full cutover requires an unavailable instance to be omitted for that frame and counted. On the guarded display path, a declined object plan still leaves the guest's packet available to the frame owner. The worker's `scene_unresident` counts actual missing instances in relinquished work. Palette readiness independently measures the native cache even when a carried packet can draw the object.

**Before slice 6** the D3D backend is still in the frame, so its command queue is the order. A typed stage is one command in that queue (`d3d::SceneStage`): its attachments by slot, the plan naming the stage, its guest view and its ranges, and the stage's typed inputs by value. The render thread prepares and records it when it reaches it, into the pass that is open (the packet path). The sim thread does none of that work and does not wait for it. [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md) and [framescene-late-passes.md](../../graphics/framescene-late-passes.md) say which stages queue one and what stays on the sim thread.

**Snapshots and pause.** `state.save` needs no scene. `state.load` publishes a scene with `cut` set. A paused game publishes nothing; the render thread holds the last scene.

### 6.1 Object planning on the render thread

The sim publishes typed records by value; the render thread plans from them and never reads guest memory. A stage that plans this way pushes a `native_render::stage::FrameOp::Plan` where its ops belong, and `Frame::plan` replaces it in place with the ops it plans when the render thread takes the frame (`frame_owner::FrameOwner::swap`; every `Renderer::draw`, capture and walk calls it first, and a planned frame is left as it is).

Every object layer plans this way (`crates/extensions/game-render/src/native_objects_glue/plan.rs`), and slot 9's layer 15 with it (`native_layers_glue/sorted_plan.rs`):

| Where | Does |
|---|---|
| game thread, `draw_frame_objects` (`native_objects_glue/frame.rs`) | extracts the visible objects into the scene (instances, parts, rows); pushes the layer passes and items of layers 1, 5, 8, 20, 7, 2, 17 and the sorted list's (15, 18, 19, 21); keys the sorted list's entries, one per candidate (`frame::sorted_entries`), and queues them for slot 9 with an empty `native_layers_glue::SortedCell`; takes the plan's inputs (`frame_scene::ObjectPlanInputs`, `SceneBuilder::push_object_plan`, and in `plan::LayerPlans` the layers' entry state and `c[18]` row); pushes one `ObjectsPlan` |
| render thread, `Frame::plan`: `ObjectsPlan` | in retail's order (`plan::layer_order`): layer 1's items (`LitObjects::plan_layer_item`), then each part of layer 3's instances (`LitObjects::plan_part_of`, the structure-lit gather `fill_structure_lit`, the fade's stipple rows), then the later layers' items in pass order, the material bank's `c[18]` and `c[20]` rows carried from draw to draw through all three (`c18_after`); layer 1's stipple rows (layer 3's); `frame_pipelines_ready` for each layer's set and layer 3's, every set asked for before one holds the pass; the sorted list's draws by entry into the cell; then the ops: layer 1, the objects stage, the Halo 1 opaque parts, layers 5, 8, 20, 7, 2 and 17 |
| render thread, `Frame::plan`: `TransparentsPlan` | pushed by the view's layer 15 (`native_layers_glue/frame.rs`, `push_transparents`) when the queued entries wait on a cell; later in the frame's ops than the `ObjectsPlan`, so it takes the cell's draws, orders the structure's parts, the objects' entries and the structure's Halo 3 blended parts (`native_layers_glue/h3.rs`, keyed by `h3::keyed` in `frame.rs`) (`transparent_order`) and makes the layer's stages, a run of Halo 3 parts an `H3TransparentStage` |

Every sorted candidate takes its entry, whether or not its passes plan a draw: the game's list holds an entry for each layer-15 item, and one whose draw returns early still has its place in the order. An entry without draws draws nothing.

`ObjectPlanInputs` (`frame-scene/src/object.rs`) holds what planning reads beyond the scene, in `FrameScene::object_plans`:

| Field | Taken from |
|---|---|
| `view`, `instances` | the open view and the instances the objects stage pushed (`SceneBuilder::open_at`), so the first person's instances in the same view are not planned twice |
| `time`, `tint`, `row20` | the render clock (`layer_pass::render_time`), the cinematic's reflection tint, the material bank's register 2 |
| `fades` | each faded record's stipple rows (`opaque_material::faded_rows` under the game's control word) |
| `structure_lit` | each section lit by a lightmap placement, with its streams (`structure_lit::streams`) or why they did not read |
| `stream_formats`, `stream_bytes` | the stream format table's bytes and each structure stream's bytes, for the vertices of the buffer the part's draw takes (`LitObjects::structure_lit_vertices`) |

The frame step releases its `FrameWorld` at the end of extraction. Queued plans retain the sealed scene and the resources their draws use. An object with a layer 1 or 3 draw whose pipeline is still compiling is held whole, every layer's draws and its sorted entries with it (`plan::held_objects`, `plan::holds_object`), so it never shows only the parts whose pipelines are resident; a later layer's draw still compiling waits alone (`plan::admit`).

The plan draws the view's other objects, and `render_bridge::frame_wait::planned` keeps the hold until the render thread plans a newer frame with none waiting, which `frame_wait::held` reports with the game thread's own holds. A draw whose variant failed to compile is dropped and logged, never waited on. Only a view whose mounted object geometry is missing drops all its objects, the sorted list's entries with them.

Proof: `frame_world_ratchet::the_render_threads_planner_names_no_guest_memory` (no `GuestMemory`, `GuestRead`, `ReadMemory`, `sim_view`, `FrameWorld`, `frame_world::` or sim table named in a planner file: `plan.rs`, `sorted_plan.rs`), `frame_world_ratchet::the_object_extractions_guest_reads_only_fall` (the extraction files below name guest memory on no more lines than they do), `native_render::stage::tests::a_frame_plans_each_plan_in_place_once`, `frame_scene::builder::tests::an_object_plan_names_its_view_and_only_the_instances_after_its_start`, `frame_scene::object::tests::plan_inputs_answer_by_instance_section_and_exact_bytes`, `frame_wait::tests::a_planned_hold_lasts_until_a_newer_frame_plans_clean`, `native_objects_glue::plan::tests`, `native_objects_glue::frame::tests::each_sorted_candidate_takes_one_entry_in_pass_order`, `native_layers_glue::sorted_plan::tests`. `render.census` ([sim-render-split.md](../sim-bridge/sim-render-split.md), "The read census") counts the guest reads still made on the game thread by step; its `off_thread` stays zero.

**The sim's records.** After a view's lighting step (`one_frame::game::sample_lighting`: the roots' samples, then the first person's) the game thread publishes what object extraction reads in place of the arena, by value (`native_scene_lists::publish_records`, `setup/view.rs`; the types in `frame-scene/src/object_state.rs`). They go to the objects stage with the view (`native_objects::Host::frame_objects`). Records that do not read are a gap logged once, and the view's objects draw nothing.

| Record | Holds | Read by |
|---|---|---|
| `ViewRecord`, one a view | frame counter `0x004ba034`, view index `0x004ba050`, the projection (`ViewProjection`: camera `0x004b9da0` and its distance scale `+0x2c`, depth row `0x004b9e20`, pixel scale `0x004b9ed0`, object size scale `0x004ba028`), full-LOD switch `0x004ba019`, tier limit `0x004ba01c`, `MAIN_VIS` flags `+0x2a60` and eye `+0x2a68`, camera forward `+0xc`, first-person owner `0x004c1bd0`, view category, sky, sky fade and flat-ambient byte (`0x004b9ef0`, `0x004b9f8c`, `0x004b9ffc`, `0x004ba004`), the render clock `0x004858a0`; the record writer's camera (`RectCamera`: position `0x004b9da0`, projection `0x004b9e14` scale, rows `+4..+0x28` and screen scales and biases `+0x78`, `+0x98`, `+0x8c`, `+0x9c`, viewport camera `+0x30..+0x37`, full- and empty-rectangle switches `0x00509410`, `0x00509411`); the item build's view (`ItemView`: screen scale `0x004670e4`, position `0x00485618`, forward `0x00485624`, and the camouflage handler's state `CamoState`: sample index `0x004b9f5c`, off byte `0x004b9f88`, strengths `0x004b9f78`, `0x004b9f7c`, and the shader LOD chooser's inputs `LodScales`: full-LOD byte `0x004ba019`, its multiplier and the eight pixel scales `0x00485b28`, one per `shad` LOD bias: the seven `0x0001beb0` writes for the view and the word after, which `lowest` reads; an input that did not read refuses only a shader using it) | `frame_models` and `why_no_records` (`SceneView::Record` in `projected`, `lod_bytes`, `section_flags`, `sections::prepare` and its LOD chooser, `Walk::depth`, the record writer's rectangle `records::projected_rect`, the item build `first_person_items::mounted_records_by`); the objects stage (`native_objects_glue/frame.rs`: the first-person owner, `ObjectPlanInputs::time`, the Halo 1 parts' clock) |
| `ViewRecord::constants` (`ObjectConstants`) and `ViewRecord::camo_shader` (`CamoShader`) | the projection depth floor and size factor, fade scales, default distance, one, epsilon, camouflage alpha, LOD multipliers and default cuts, fraction cap and hysteresis thresholds, pixel and alpha quantisation scales, rectangle bounds, depth and tangent constants, and the camouflage shader `[0x00485a80] + 0xd0` | `setup.rs` projection, fade and section flags, `setup/sections.rs` effects and tier choice, `setup/palette.rs` fourth blend weight, `records.rs` quantisation and group rectangles, and `setup/publish_answers.rs` shader enumeration |
| `ObjectRecord`, one per visible object, each attachment and each attachment's root | parent `+0x14`; light class (`LightClass`: scene lighting for body `+7` bit 0, a structure light `+0xd0`, its own record, or its root's); its cache record `[0x00509434]` when body `+0xcc` names one that names it back (`CacheRecord`: owner, stamps, sample `+0x1c`, lighting copy `+0x44..+0xbc` with the saved palette and token, LOD per view `+0xbc`, permutation history `+0xc0`); the geometry answer (`extra_resident`: the render model's extra resource `+0x78` `+0x34` resident by `0x0012de70`, which sets the record's effect bit 6 and caps the tier at 4); for a root of class `Own`, what the lighting step did with it (`pass`, `LightPass`: refreshed, not reached, no lightmap store, or the port's stop); for class `Scene` or `Structure`, the `0x54` bytes the refresh copies (`light`, `SourceLight`: the scene lighting `[0x004de2f4] + 0x1c`, or the active structure `[0x004e0348]`'s light `+0x230 + 0x5c * index + 8`, or the index past its count `+0x22c`) | `frame_models`: the walk's own lighting records (`setup/cache_store.rs`, below), the effect flag (`sections::prepare`), the refresh (`setup/lighting.rs`) and unplaced lighting (`records::light_class` reads the owner’s `LightClass::Scene` flag) |
| `StructureLightmap`, one a view (`ObjectRecords::lightmap`) | whether the lightmap `[0x004e0344]` lights the active structure (`+0x80` above 0, the group `+0x84`'s `+0x1c` set and its `+4` the structure's `+8`); for each placement a published object names (body `+0x134` for an object of type slot byte 6), its row's identity (group `+0x5c`, row `+8`) and whether its block (group `+0x64`, `+0x44`) is resident by the mounted lookup (`Placement`) | the record writer's light class (`records::light_class`) |
| `ObjectFunctions`, one per object the frame's walk draws (`ObjectRecords::functions`; `view::walked`: the visible roots but the first person's owner, and their attachments) | the object function evaluator's answer (`0x000bab40`, scripted override first; `FunctionAnswer`: the value, or why it declined) for name 0, for each function input of each `shad` the object's records can draw with (its render model's materials `mode +0x64`, the camouflage shader `[0x00485a80] + 0xd0`, the hlmt's variant overlay row `+0x64` at `+0x80`, `+0x88`, `+0xec`, `+0xf4`, its function overlay `+0xf4`) and for the function overlay's name `+0xf8` (`setup/publish_answers.rs`, `functions`) | the lighting copies' function values (`functions::fill`), the function overlay's alpha (`sections::effects`, `functions::published_value`) |
| `DrawnPose`, one per walked unit that does not draw the sim's pose (`ObjectRecords::pose`) | a speaking unit's blended copy (`0x000bd7ca`..`0x000bd907`) with the look adjust's turned nodes (`0x000bd934`), the model's node matrices, or why it did not build (`publish_answers::pose`, `palette::drawn_pose`) | `palette::object_pose` borrows the published matrices for `palette::fill`. Only the guest setup stages a drawn copy at `0x004d8f20` |

The publisher captures image constants once per view and reuses the validated
object body for placement, attachments and material inputs. A missing group
of constants refuses only the branch that needs it.

Shader enumeration skips an unreadable camouflage shader. An overlay that
needs the shader gets the pointer or memory error captured at publication.

The guest's own setup call, the display views and the lighting step take the same globals where the guest keeps them (`SceneView::Guest`), and the guest's lighting cache. The lighting step (`setup/light_pass.rs`: `0x0003dfe0` over each drawn root's record, the last-used stamp `0x0004bac2`) writes the sim's cache on the game thread, as retail's setup does; the publish follows it.

**The walk's lighting records.** `frame_models` never reads or writes the lighting cache. Each walk (a root and its attachments) holds its objects' records itself, keyed by full handle (`setup::cache_store::Records`):

| The object | Its record in the walk |
|---|---|
| published with a cache record | that record's bytes at the offsets the setup reads (`cache_store::image`) |
| published without one (none made yet, or one another object owns) | a new record as `0x0003ddd0` makes it (`object_lighting::init`, `colours_at`): owner, unset stamps and LOD bytes, the default light, the callback, each view's permutations, the change colours |
| not published | none: the walk stops (`LightingRefusal::Unpublished`); the objects stage logs the gap once and the object draws nothing |

Attachments use the light sample from the full root handle’s record. Only a new record without published cache bytes needs the root body for initialisation.

When the published colour count (`+0xb8`) is zero and `+0x124` holds a 24-byte colour pair, `setup/lighting.rs::refresh` packs the current RGB values into the walk’s copy. This preserves the light sample and restores static colours even without a colour function. Uncoloured bodies need no write.

The sections, palette reuse, LOD chooser and lighting refresh read and write these records; an object the walk reaches twice (an overlay pass, then the base) finds what the first pass left, as in retail. The per-view LOD byte and permutation row then take what the object's last frame left (`setup/lod_carry.rs`; [native-objects.md](../native-render/objects/native-objects.md), "The LOD and permutation rows across frames"), so the frame step chooses each LOD with retail's hysteresis. The rest of the record goes with the walk.

The setup's ports, the record writer (`records::plan_append`) and the item build are the guest's own too and take a record as an address, so the walk's overlay serves the records in a window of its own (`cache_store::WINDOW`, `0xffe00000`, `Staged::holding`) that no guest data uses; nothing written there reaches the sim. The object's frame is read without the arena's lighting (`objects::read_object_unlit`) and takes the walk's.

Extraction stays on the game thread (`native_scene_lists::frame_models` and the item build `first_person_items::mounted_records_by`, the setup's port over `SimOwned` and a staged overlay). Object bodies, node matrices (body `+0x116`), change colours (`+0x124`), regions and permutations (`+0x118`, `+0x11a`) and the LOD inputs come from the frame's tables; the view's globals, the projection, fade, LOD and overlay constants, the camouflage state and the lightmap group from the view's records; each object's lighting record, geometry answer, lighting step answer, refresh light, function values and drawn pose from its record. Tag data and XBE constants could come from the map and the image.

**The walk's render scratch.** The record writer and the item build write the guest's render scratch on the walk's overlay. Retail's main view starts each frame from a reset, and the walk starts from the same state, so nothing the guest left there is read:

| Scratch | Retail | The walk |
|---|---|---|
| record counts `0x004c0b78`, `0x004c0b7c`, attachment count `0x004c1528`, group count `0x004c19ac`, group rows `0x004c152c` (32 of `0x24`) | the main view's reset `0x0002cb30` zeroes them (`0x0002cb45`..`0x0002cb9d`) | the same on its overlay (`setup::reset_records`), so the writer's `max` on the group count and the camouflage and hologram entry scans read only its own groups |
| a record's row at `0x004ba138` | past `.data`'s raw end (zero at boot) and written only by the writer `0x0002cbf0`, which keeps the old `+0x1b` high nibble (`0x0002cc9d`..`0x0002ccb6`, so always 0) and writes `+0x14` only under flag `0x40` (`0x0002cf76`); the one reader of `+0x14`, `0x000460d0`, reads it only under flag `0x40` | the row starts zeroed (`records::FramePath`); the view is the main view, kind 0, not read |
| the subpart mask pool, `MAIN_VIS` `+0xa5c` (words used) and `+0x25c` (`0x001332b0`) | a record with flag `0x40` takes words there | never asked: the walk's mode is `0x209`, a child's clears `0x40`, and no section or draw flag sets it; one that did is `UnsupportedRefusal::SubpartMask` |
| scene list 0 `0x004c1a48`, the sorted list's count `0x004b6280` and entries `[0x004b6288]` | the main view's item build appends there | its own lists (`first_person_items::Lists::Own`): no item index, each layer-15 part's sorted index counted from 0 and keyed, nothing written |

The guest's own setup call reads the same state where the guest keeps it (the pass's static `light_pass::pass_result`, the arena's pointers). The pose override lock `0x0047989c`, sky override `0x004b9ee9` and cluster `0x004b9eec` apply only to a locked pose. The frame walk starts with `lock_pose` false.

The first-person stage checks the view player `0x004b9ed8` and player windows `0x004ed284`. The world stage skips that owner as a root in `draw_frame_objects` and as an attachment in `Walk::visit`. The main and mirror walks pass their view globals separately to `frame_models` and borrow the same `ObjectRecords`. Only the mirror's copy of `ViewRecord` has the first-person owner cleared.

The frame path still depends on the game thread for these reads and calls.

| Read | Where | What moving it takes |
|---|---|---|
| the walk's memory: the setup's ports take a `&dyn GuestMemory` (`SimOwned` under a `Staged` overlay) and read object bodies from the frame's tables, but tag data (`[TAGS]`, models, shaders, hlmt), XBE constants (`.rdata`) and the palette's node blocks through live guest memory | `setup.rs`, `setup/*.rs`, `records.rs`, `first_person_items.rs` | a snapshot memory view for the render thread: the frame's `FrameWorld` tables for bodies, the map's tag data and the image's constants |
| the call itself | `native_objects_glue/frame.rs` runs `frame_models` in `draw_frame_objects` | run it in `Frame::plan` from the published records and the snapshot view, as `ObjectsPlan` plans |

Proof: `frame_scene::object_state::tests`, `native_scene_lists::setup::view::tests` (the record holds what the guest holds, the tier limit, the record writer's camera and the item build's view with it; a record view reads no guest memory; publish takes each object and its attachments with their class, and an attachment's root; a record another object owns is not published; a looping attachment chain is an error), `setup::cache_store::tests` (a published record reads back at the setup's offsets; the window answers each record by address), `setup::staged::tests::the_records_window_is_the_records_not_the_base_or_the_pages`, `setup::view::tests` for the values the light cut publishes (`the_item_view_holds_the_camouflage_handlers_state`, `the_view_keeps_the_camo_shader_and_its_function_inputs_together`, `missing_overlay_and_constants_refuse_only_when_used_and_never_reread`, `publish_takes_the_light_the_refresh_copies`, `publish_takes_the_lighting_steps_answer_for_an_own_lit_root`, `the_published_pass_of_a_root_the_step_did_not_reach_is_not_run`, `publish_takes_the_lightmap_rows_the_placed_objects_name`), `setup::lighting::tests` (`the_frame_paths_refresh_copies_the_published_light`, `the_frame_paths_refresh_names_a_published_light_out_of_range`, `the_frame_paths_refresh_takes_the_published_pass`, `the_frame_paths_refresh_refuses_an_unpublished_object`), `records::tests` (`the_published_lightmap_holds_the_group_and_each_placements_row`, `a_published_block_needing_a_queue_entry_is_not_resident`, `a_group_of_another_structure_publishes_no_rows`, `the_frame_paths_light_class_reads_the_published_rows_not_the_arena`, `a_placement_the_sim_did_not_publish_is_a_named_refusal`), `first_person_items::tests::a_camouflage_groups_second_layer_follows_the_given_views_state`, `first_person_items::tests::a_parts_level_follows_the_given_views_lod_inputs`, `setup::view::tests::the_item_view_holds_the_lod_inputs_of_its_view`, `frame_scene::object_state::tests` (`a_lightmap_answers_each_placement_and_keeps_the_first_of_a_repeat`, `a_source_light_gives_its_bytes_and_none_out_of_range`, `function_values_answer_by_handle_and_name_and_keep_the_first_of_a_repeat`, `a_drawn_pose_answers_by_handle_and_none_draws_the_sims`); for the walk's scratch, `records::tests::the_frame_paths_record_starts_from_a_zeroed_row_of_the_main_view`, `records::tests::a_frame_path_record_asking_for_a_subpart_mask_is_a_named_refusal`, `setup::tests::the_walks_records_start_from_the_main_views_reset_not_the_guests_rows`, `first_person_items::tests::the_world_walk_reads_no_guest_list`; for the function values, `setup::publish_answers::tests` (`an_objects_shaders_are_its_materials_and_overlays_each_once`, `publish_answers_each_name_the_objects_shaders_read`), `setup::view::tests::publish_takes_each_objects_function_values`, `setup::functions::tests` (`the_frame_paths_values_are_the_published_answers_not_the_evaluators`, `the_function_overlays_value_on_the_frame_path_is_the_published_answer`); for the drawn pose, `setup::publish_answers::tests::a_unit_that_draws_the_sims_pose_publishes_none`, `setup::tests::the_frame_paths_pose_is_the_published_drawn_copy` and the published copy in `setup::tests::both_arm_sections_use_their_own_pose_or_return_the_whole_setup_to_the_guest`; and in `setup::tests`: `frame_models_reads_the_views_globals_from_the_record_not_the_arena`, `frame_models_shares_the_owners_records_with_the_mirror`, `the_frame_path_reads_no_lighting_record_from_the_arena`, `the_frame_paths_refresh_copies_the_published_scene_light_not_the_arenas`, `an_object_published_without_a_record_gets_a_new_one_in_the_walk`, `an_unpublished_object_is_a_named_refusal`, `the_extra_resources_answer_is_the_published_one`, `the_tier_limit_is_the_view_records`, `frame_models_keeps_the_published_projection_fade_and_tier_constants`. `frame_world_ratchet::the_object_extractions_guest_reads_only_fall` holds the remaining reads to their counts.

## 7. 60 and 120 fps from two scenes

The tick stays 30 Hz and bit-identical, so super bounces are untouched by construction ([high-framerate.md](../../extensions/game/high-framerate.md), section 4). The rules below are that page's design D, with the scene in place of the replayed draw list. Typed content is GPU-resident and drawn with indirect draws, so a display frame costs a cull, a few uniform and palette uploads, and the encode, with no re-encode of a thousand guest draws.

**Time.** For a display frame due at wall time `t`, with scenes `A` (older) and `B` (newer):

```text
alpha = clamp((t - B.published) / (B.published - A.published), 0, 1)
```

One tick of delay, as D. If the next scene is late, hold at `alpha = 1`. Never extrapolate. If `B.ticks_run == 0` (pause, load) or the two are more than 45 ms apart or `B.cut` is set, there is no blend: draw `B`.

**Exactness at the ends.** At `alpha >= 1` the renderer uses `B`'s values themselves, not a blend that happens to equal them. A frame at `alpha = 1` is therefore the same image as the 30 fps frame of that tick, which is what the parity checks compare.

**What is blended**, with `B` as the base (its lists, its materials, its carried ops) and `A` supplying the earlier value:

| Thing | Matched by | Blend | Snap (use `B`) when |
|---|---|---|---|
| View camera | `ViewKey` | position linear, orientation slerp, fov linear; projection rebuilt | `View::cut`, no match |
| Instance palette rows | `InstanceKey` and model, then part and row index | per row: translation linear, rotation slerp, scale linear; a row folded to scale 0 at both ends (the VR own body's head, neck and IK-drawn arms) blends its translation and stays folded, and one that folds or unfolds between the two is `B`'s alone (`blend::blend_affine`) | no match, different model or row count, `teleported`, a row moved further than a threshold, a sheared or mirrored row |
| Native first-person parts (`FrameScene::native_parts`) | view, owner, model, section, part and flags, in draw order for equal keys | The stage reads the displayed palette from the scene. Parts that move with the camera blend in camera space, other parts in world space. A change of hand tracking snaps both to the newer pose. |
| An object's layer items (depth layer 1 and the rest) | owner, model, key, pass and level | as its parts: the gate is the instance of the item's model under the owner (`blend::item_instance`), the one its layer-3 parts blend with, so depth and colour draw one pose | as that instance's parts snap |
| First person | the view | rows blended in camera space, so the weapon stays locked to the blended camera | weapon or mode change |
| A view's auxiliary rows (`View::aux_depth`, `B`'s view-projection the first person's parts draw through) | the view | `B`'s rows re-based onto the blended camera, `rows · F_B · F_blend⁻¹` with `F` a camera's frame (`blend::rebase_aux`): a point placed relative to the blended camera projects where `B` draws it relative to its own | the view's camera snaps |
| Lights | light datum | position, direction, colour and cone linear | no match |
| Shadow maps | follow their casters | re-rendered from the blended casters when a caster moved; reused otherwise | |
| Visible clusters | | the union of `A`'s and `B`'s sets for the view, culled against the blended frustum | |
| Carried draws, `CameraUse::View` | | the view block is rebuilt from the blended camera; world-space geometry stays where tick `B` put it | |
| Carried draws, `Screen` | | as `B` drew them: 30 Hz, as authored | |
| Carried draws, `Unknown` | | as `B` drew them, and counted (`scene_held_draws`) | |
| Post parameters | | `B`'s | |

The blend runs on the render thread on CPU (a few thousand rows; the slerp is exact, and a matrix lerp in the shader is not). One palette buffer is uploaded per display frame.

**What a player sees** is D's care list: particles and decals are world-anchored and correct under camera motion but move at 30 Hz until they are typed (slice 9); objects culled at tick `B` can appear a frame late at the screen edge in a fast turn; water reflections and camouflage sample tick `B`'s scene copy.

**Pacing.** One frame per vsync at the display's rate, capped by `graphics.fps` (`H2_FPS`, `h2 play --fps`); 30 means one frame per scene. Alpha is computed for the predicted display time. On a variable-refresh display, present when ready up to the cap. The pacer is `frame-scene::pace` (rate, schedule, headroom cap and alpha) and the loop over it `frame-scene::display::DisplayLoop`.

**The loop.** It runs in the frame owner on the render thread (`native_render::frame_graph::display_rate`) in every run with a renderer; the display frames come from the last two scenes the owner took, not from the mailbox.

```mermaid
flowchart TD
  S[owned Swap: scene B] --> L[draw B on the live attachments: guest outputs exact]
  L --> W[window shown a display frame toward B]
  W --> P[B's frame drawn again on private targets, cameras blended from A]
  P --> I{anything queued?}
  I -- no --> F[loop asks for the frames after: host-only presents via GfxBackend::show_between]
  I -- yes --> N[next Swap]
```

The private draw uses `GuestDrawPass::new_lit`. `d3d::scene_sink::Retarget` rewrites the four view rows of carried draws with `CameraUse::View`, and moves a typed stage's draw through `ExternalPass::with_draw`. A Swap that goes out without the graph drops the pair. `render.stats`' `display_rate` reports the loop ([agent-api.md](../../extensions/agent/agent-api.md)). The built parts are listed in [framescene-display-rate.md](../../graphics/framescene-display-rate.md).

**The live camera.** A camera that moves faster than scenes arrive (Studio's editor camera, sent as `render.view.live`) is applied on display frames, as the head's turn is. The game publishes the placed eye view's pose to `native_render::live_view`; every draw (`Renderer::draw`, after the blend and the head's turn) puts game view 0 on it (`head_present::placed`, `Cameras::place`: position, forward and up; the scene's lens, viewport and clip planes stay), and the marks follow the drawn camera as they do for a blend. A moving private camera redraws the newest scene at display rate.
For a paused scene outside menus, after half a second with the same eye,
the renderer spaces repeat draws by 100 ms. It checks for camera movement
every 4 ms while waiting. Every new scene still draws immediately.

Those frames count as `between_newest`. At 30 or below there are no display frames and the camera moves at the scene rate. The guest's own scene carries the same pose one frame later (the live move also selects it as the private view), so the gather stays within a tick of where the display frames look; a fast fly can show an object late at the screen edge until the next scene. The frames reach the picture feed because they are presented like any display frame ([agent-api-render.md](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture)).

**Latency.** One tick, as D. Visual aim prediction (rotating the drawn camera by the turn the next tick will apply) stays optional and later; `boot::coop_look` already predicts look per rendered view and keeps its hook.

## 8. Cutting the D3D path, stage by stage

### 8.1 Order

The order is the guest's own pass order where that is free, and "what costs the most guest time" where it is not.

| Step | Stage | Before | After | Guest entry no longer run | Slice |
|---|---|---|---|---|---|
| 1 | Camera, world layer 3, objects | read guest at the layer hook, game-thread prepare, packets | typed; render-thread prepare | none yet (masks stay while there is a remainder) | 1, 2 |
| 2 | Object-walk remainder | about 14 objects a frame through D3D | typed (`PartFlags`) | the layer-3 geometry handlers for objects | 3 |
| 3 | First person | per-item replacement at issue | typed | the layer-3 call in `0x0003fdf0` | 3 |
| 4 | World layers 1, 5, 7, 8, 20, 2 and 17 | recorded at the resolved draw | typed | those layers' draws | 3 |
| 5 | Lights and shadows | admitted per packet; some lights refused | typed, shadows batched in one pass sequence | the light pass `0x00031c80` and the shadow layers | 3 |
| 6 | Opaque block as a whole | mask bits edited and restored | whole-call replacement | `LAYER_DRAW` for layers 1, 3, 5, 7, 8, 20 | 4 |
| 7 | Fog, water | native passes at their layer hooks | typed | layers 16 and 6 | 5 |
| 8 | Post (colour pass, screen effects, glow) | guest code runs, strips replaced | typed | `0x00013870` and its callees | 5 |
| 9 | Everything else in a game view | D3D backend | carried in its slot | none: the guest still produces the draws | 6 |
| 10 | Frames outside a game view (menus, loading, movies) | D3D backend | carried in `Outside` | none | 7 |
| 11 | Transparents, decals, particles, contrails, gels | carried | typed, one at a time by measured guest cost | their producers' emission, then the producers | 9 |

After step 10 no draw reaches a D3D backend. After step 11 the D3D state model serves only the UI, the HUD and the long tail.

### 8.2 The rule for replacing a guest entry

A stage's guest entry is replaced only when all four hold:

1. **No remainder.** Its refusal counters are zero over the census corpus (section 9.1) at the commit before.
2. **Writes accounted for.** The slice's table lists each tick-visible write under the entry (from the `render-census` feature, run by the coordinator on the corpus) and how it is kept.
3. **Hash parity.** Section 9.3.
4. **Pixel parity.** Section 9.2.

After a replacement, content the stage cannot draw is a named error: a counter (`scene_dropped_<stage>`), one log line per cause, and a row in `render.scene`. It is not sent to D3D.

The world layers schedule draws from the view's plan. `layer_pass::plan`
records the slot and cause for each refusal. See [native-world-walk.md](../native-render/world/native-world-walk.md)
for layer ownership.

A replaced entry is a **cut**: `render_bridge::cut::CUTS` lists it by its row name and entry, and its hook returns the entry's ABI result to the caller without running the guest body. No switch brings the body back; it survives only as a test oracle.

- The hook first runs `frame_step::before` for the producer, which makes the 5.2 writes the body made, in `frame_step::ROWS` order (guest order: the seed, the effects word, the stamps and residency requests inside the views, then `render_views`' frame counter and one-shot byte, then the present counter). The frame owner runs the `Step::Frame` rows once per frame.
- The rows for the seed, effects word and stamps are empty until the slice that cuts their writer fills them.
- The residency row belongs to the object setup, whose seam at `OBJECT_RENDER_SETUP` stages it with the records. The setup is not a cut: a call it cannot build runs the guest body ([native-objects.md](../native-render/objects/native-objects.md), "Object setup").
- Each row names its test in `crates/engine/render-bridge/tests/cut.rs`.

From slice 6 the fallback for a stage that is not ready is to stay carried, which costs guest time but draws correctly.

### 8.3 What the guest can no longer read

The guest can read what it drew: depth aliases, render-to-texture write-backs, pixel counts. That is why a render scale above 1 keeps a 1x reference copy. From slice 6 the scene is drawn once, at the display scale, and the guest cannot read it. Each reader needs an answer before slice 6:

| Reader | Answer |
|---|---|
| Lens-flare visibility (`0x00020bb0`, `0x00020770`) | a native query pass; counts scaled back to guest pixels; answered by polling (4.5) |
| The depth alias the fog pass samples | fog is typed (step 7) and samples the scene's depth on the GPU |
| Framebuffer snapshots (camouflage, screen effects, water) | `GuestOp::Copy` from `SceneColour`, on the GPU |
| A `LockRect` or write-back of a render target | none. Counted (`scene_readback`); the gate for slice 6 is zero over the corpus. If something real is found, it gets a typed stage or a feedback message |

## 9. Parity

Section 9 is in [framescene-parity.md](../../graphics/framescene-parity.md): the corpus, the pixel bar, the hash gate. In short:

### 9.1 Corpus

The gate corpus (every slice) is Old Mombasa from boot, one multiplayer map with four phantoms, the main menu with a blurred overlay, and a split-screen start, at render scale 1 and 4. The census corpus is every campaign level and multiplayer map, 3,000 presents each, counters only.

### 9.2 Pixels

`render.compare` over two launches' PNGs: `max_channel <= 8` and at most 0.01% of pixels off by more than 2. `render.parity` draws one tick both ways in one process. At `alpha = 1` the frame equals the 30 fps frame exactly.

### 9.3 The sim

`sim.hashes` returns the gameplay digest and arena hash series; the gate compares the series of `native=off` and `on` row by row and names the first differing tick. `h2 lockstep` localises but does not gate.

## 10. Slices

One lane each, in this order: slices 0 to 3, 4 to 7, then 8 to 10. Every slice lands under `impl.render.native` with no new switch or variable. Test commands are for the coordinator.

The detail of each slice is in the page the table at the top names.

### Slice 0: baseline and the three agent methods

`render.compare`, `render.capture`, `sim.hashes`. Built. [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md).

### Slice 1: `frame-scene`, extraction of camera, world and objects

The two crates and `render.scene`. Built. [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md).

### Slice 2: typed stages prepare and record on the render thread

`d3d::SceneStage`. Built. [framescene-slices-0-2.md](../../graphics/framescene-slices-0-2.md).

### Slice 3: no remainder in the opaque block

Objects, lights, first person and layers 1, 5, 7, 8, 20 in the scene. Built. [framescene-slice-3.md](../../graphics/framescene-slice-3.md). Its parts: objects (`PartFlags`, including "Bit 9", strip topology), lights, first person and world layers.

### Slice 4: whole-call replacement for the opaque block

`one_frame` draws the world's layers from the scene's plan; no guest layer draw runs.

- **Material inputs.** `frame_scene::LayerInputs`, read by `scene_extract::layout::layer_inputs`: the render time `0x004858a0` that animated properties divide by their period, the engine inputs the selectors `0x000336f0`, `0x00033980` and `0x00034060` evaluate (each with a mask of the ones that read), the lighting defaults, and each object item's own lighting (`LayerItem::lighting`). `layer_inputs::without_game(time)` runs the same selectors over a run state of its own, for the editor.
- **The plan.** `native_render::layer_pass` plans each item: its pass (an object's item names one; a structure item takes every pass of the first level its layer set draws), its implementation, the engine inputs, and its animations at the render time. An item that cannot be planned has a named cause (`LayerRefusal::name`).
- **Per-draw inputs.** A structure part's draw evaluates its pass's engine inputs as the geometry draw `0x0004d0b0` leaves them: `0x0004d9c0` makes the render record's `+0x10` the current lighting (`0x0001bd50`), and a cluster's record holds 0 there (`0x00133390` passes 0 to `0x0002cbf0`, which stores it at `+0x10`), so the inputs are the view's, the lighting defaults and the instance's own (`layer_pass::give`, the same code the HUD's quads take). A pass reading one that changes per draw (Beaver Creek's `bc_carve`, layer 2's `overlay` pass with an engine attribute default `v[10]`) compiles once at the load when the inputs reach only its registers (`fog_gpu::inputs_reach_constants_only`: no integer input selecting its fragments, no engine-driven state). The plan resolves its material again with the draw's inputs from the load's library (`layers_load::Resolved`, `LayersView::resolve_for_draw`), kept by `layer_pass::input_key` in a `layer_pass::DrawnCache` (the HUD's `hud_native::for_draw` keeps its quads' the same way), and the draw's registers are its sample (`fog_gpu::sampled_constants`). An input the draw does not give panics by name (`LayerRefusal::Input`); a pass whose program changes per draw stays a load refusal (`per-draw engine inputs`).
- **The stage.** `native_render::layers_load::load` compiles each world material's passes per layer once a map; the host (`extensions/game-render/src/native_layers_glue.rs`, called from `one_frame` through `render_bridge::native_layers::frame_layer`) plans each visible cluster's and placement's parts from those sets and one stage records them (`LayerViewPass`). Structure runs are culled on the GPU ([native-world.md](../native-render/world/native-world.md), "Cull"). A pass sampling the texture accumulation target binds a copy of the bound colour made just before the draw.
- **Editor.** `scenario_edit::native_view::NativeLayers` runs the same load with the view constants a camera gives (`layers_load::load_with`) and plans each material as one structure item (`layers_load::plan_without_game`); a material it cannot plan is counted by cause.
- **Layer 3.** Decorators, instanced ([native-decorators.md](../native-render/objects/native-decorators.md)); the world's untranslated materials stay with [native-world.md](../native-render/world/native-world.md), and the walk's refused parts with [native-objects.md](../native-render/objects/native-objects.md).
- **Lights and shadows.** Each light's sorted entries form a group of its pass (`scene_extract::light_groups::push`, `frame_scene::LightGroup`, `GroupSite`). The game host draws a light's layers 10 to 14 from its groups and the model parts (`native_render::light_models`), and the object-shadow stage takes an object shadow's layer-11 group as its receivers (`native_render::sun_casters`), from the scene alone ([native-lights.md](../native-render/lighting/native-lights.md), [native-shadow-layers.md](../native-render/lighting/native-shadow-layers.md)).

Tests: `crates/engine/native-render` (`layer_pass`, `layers_load`, `fog_gpu`) and `render_bridge::native_layers`.

### Slice 5: fog, water and post, typed

The late passes are in the scene; fog and water draw from it on the render thread. No entry is replaced. [framescene-late-passes.md](../../graphics/framescene-late-passes.md).

### Slice 6: the renderer owns game-view frames

The large one. A census comes first: the coordinator runs the census corpus and reports every guest readback and every side target still bound in a game view. The slice starts when section 8.3's table covers the list. The carried census, the sink, private draws and the display owner are built; the gates are not measured. [framescene-owner.md](../../graphics/framescene-owner.md).

The graph declares the targets each replayed frame touches (`native_render::frame_graph::targets::declare`): per target its size, its load (`Clear` when its first op clears every aspect, `Seeded` from an earlier clear or upload, else `Keep`), its uses, ops and slots, and the presented one. `FrameReport::targets` counts them. Each declared target carries its role (`Declared::role`), and the replay draws on the graph's surface for each role, the one the guest's commands drew on ([retire-d3d-display.md](../render-bridge/display.md#the-graphs-targets)). Tests: `the_graph_declares_every_target_it_draws`, `a_partial_clear_keeps_and_a_seed_is_named`.

Each game view is one pass per traced slot (`frame_graph::passes::plan`; `frame_scene::ViewSlot::PASSES`): the thirteen in order, view after view, then the overlay's HUD, fade and UI once. A pass names the declared targets its ops touch and their load there: the declared load in the first pass that touches a target, `Keep` after. The replay's five carried slots each span a run of traced slots (`ViewSlot::carried`), and an op goes in the first pass of its span, so no load is late. `FrameReport::passes` counts them; the replay's binds and clears still draw. Tests: `a_game_view_is_one_pass_per_slot`, `a_target_loads_in_its_first_pass_only`, `each_carried_slot_spans_its_traced_slots`.

| Carried slot | Traced slots |
|---|---|
| `Opaque` | 1 to 3 |
| `AfterOpaque` | 4 |
| `AfterLights` | 5 to 9 |
| `Transparents` | 9 to 13 |
| `AfterPost` | 13 |
| `Overlay` | HUD, fade, UI |

The scene's target select `0x0001cd30` and clear `0x00014b60` make no guest D3D entry (`render_bridge::native_targets`, both hooks `replaces_guest`). Each is a thin wrapper; the cut makes its decision in Rust and calls the device through the host (`game::native_targets_glue`):

| Call | Decision | Device |
|---|---|---|
| `0x0001cd30` | the cached pair `0x0051f3f4`/`f8` unchanged: none; same format and size: `0x003f7b30`; else `0x003f7870`; then the cache words, `al = 1` | `set_render_target_same_size`, `set_render_target` |
| `0x00014b60` | the game's flags as D3D's (`clear_flags`); with the prelude `0x00014ac0`'s gate set, the 640 x 480 screen cleared black between two viewports first (`native_targets::prelude`) | `set_viewport`, `clear` |

No body runs: a call the cut cannot make is a gap, logged once as `target_select: <cause>` or `scene_clear: <cause>`. Tests: `a_game_view_makes_no_target_bind`, `the_prelude_clears_the_screen_and_puts_the_viewport_back`, `a_refused_call_is_named`.

### Slice 7: frames outside a game view

Menus, loading screens and movies through `SceneSink` into `Outside` and `Overlay`. Design. [framescene-display-rate.md](../../graphics/framescene-display-rate.md).

### Slice 8: 60 and 120 fps

The display-rate loop blends cameras, scene-backed opaque object and first-person palettes, and light candidates. Cluster unions and shadow re-rendering from blended caster lists are design. [framescene-display-rate.md](../../graphics/framescene-display-rate.md).

#### Fractional grids

A sealed scene replays on a reduced `RenderScale` ratio per axis, whole or fractional. The rules (targets, viewports, depth, sampled targets, counters) are in "Fractional grids" of [framescene-display-rate.md](../../graphics/framescene-display-rate.md).

### Slice 9: type the carried stages that cost the most

One stage per sub-slice, chosen by measured guest time: transparents, particles and contrails, decals, gels. Design. [framescene-display-rate.md](../../graphics/framescene-display-rate.md).

### Slice 10: deletion

Section 11, as its own lane, after a soak the user decides.

## 11. Order of deletion

Each row is deleted in the slice named, in that slice's last commit, after its gate. The table, with what stays of `d3d`, is in [framescene-deletion.md](../../graphics/framescene-deletion.md). Slice 10 deletes `impl.render.native` and everything only `=off` reaches; [retire-d3d.md](../../graphics/retire-d3d.md) is the plan that types the carried remainder and deletes the crate.

## 12. Measurements

Performance numbers come from the quiet laptop through `h2 lab` ([lab.md](../../apps/cli/lab.md)); local runs are for parity and smoke checks. The A/B, counter, pixel and hash commands are in [framescene-measure.md](../../graphics/framescene-measure.md).

## 13. Risks and open questions

The list (the shared seed, whether `native=on` is hash-identical to `off`, readbacks nobody listed, carried draws at 120, change 5) is in [framescene-deletion.md](../../graphics/framescene-deletion.md).
