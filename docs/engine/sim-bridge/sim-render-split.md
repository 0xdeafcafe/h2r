# Sim and render split

Status: Design. The render random stream, the gather-lens exit, the frame guard (slice 1), the tick-end node matrices (slice 4), the flare store (slice 6), the render scratch store (slice 8), the particle view stamps (slice 9), the simulation's lightmap sample (slice 8, the effect tint) and the counters and the gate (slice 10) are built; every other row is a slice below.
Code: `crates/extensions/game-core/src/render_rng.rs` (the private stream), `crates/extensions/game-core/src/render_counters.rs` and `render_loop/tick_writes.rs` (`settle`, the frame counters), `crates/live/sim-bench/src/blind.rs` and `scripts/render-blind-gate.sh` (the gate), `crates/extensions/game-render/src/flare_store.rs` (the flare store), `crates/extensions/game-render/src/render_scratch.rs` (the render scratch store), `crates/engine/engine/src/sim_lightmap/` and `crates/engine/sim-bridge/src/sim_lightmap.rs` (the lightmap store and sample), `crates/engine/render-bridge/src/effects_shadow/stamps.rs` (the particle stamps), `crates/engine/engine/src/particle_seen.rs` (particles age as if seen), `crates/extensions/lockstep/src/frame_guard.rs` and `frame-guard.toml` (the frame guard and its allowlist), `crates/engine/engine/src/tick_poses.rs` (the tick-end node matrices), `crates/engine/render-bridge/src/native_scene_lists/setup.rs` (`outside_gather_lens`, the object setup seam). Tests: the unit tests in `frame_guard.rs` and `render_scratch/tests.rs`.
Switch: `impl.sim.frame-guard` (off, **Code**), `impl.sim.lightmap-store` (on, **Code**) and `film.verify` (off, Design, added to [switches.md](../../runtime/switches.md) by slice 12).

```mermaid
flowchart LR
  T[tick: writes the arena] --> A[(arena, hashed)]
  A -- read only --> F[frame step: gather, setup, draw]
  F --> P[(render-private store, never hashed)]
  F --> G[GPU: one copy, display size]
  G -. counts and texels .-> P
  P -. nothing .-> A
```

The simulation is a function of its inputs and its own state. The frame step reads the arena and writes only a render-private store, and no GPU result reaches memory the tick reads. Films and network games are then deterministic whatever the window, lens, scale or frame rate, and no 640x480 reference copy is drawn beside the display ([high-resolution.md](../native-render/post/high-resolution.md), "Determinism").

Evidence labels as in [docs-style.md](../../meta/docs-style.md): **E**, **Code**, **Test**, **S**, **Design**. Addresses are research points; no game data is in the repo.

## The one rule

| Rule | Enforced by |
|---|---|
| A frame step leaves every hashed byte as it found it | `impl.sim.frame-guard`: the arena's dirty pages across the frame step, named by page and writer (slice 1) |
| The tick never reads a byte a frame step wrote | the reader census of each render-private field (slices 2 and 8) |
| A run's hash series is the same with the render skipped and with it drawn in any window | the render-blind gate ([The proof](#the-proof)) |
| Ordinary frames never wait for the renderer to take a scene | `frame_scene::mailbox::Publisher::publish` replaces a pending ordinary frame and increments `timeline::scenes_dropped`. A native capture can wait up to 5 seconds (`KEPT_WAIT`) when 8 readback frames (`KEPT_CAPACITY`) are queued. If the queue stays full, the new frame becomes replaceable. wasm32 never waits for room. See [frame-scene.md](../frame-scene/frame-scene.md), section 6, and the tests `the_publisher_never_waits_for_the_renderer` and `a_kept_scene_past_the_capacity_waits_for_the_render_thread` |

The second rule is answered by drawing one copy, at display size, in every session: no second, retail-shaped frame exists for the guest to read, and no readback reaches memory the tick reads.

The first three rules let the sim publish an ordinary frame and continue. A frame the render thread never takes changes nothing the tick reads. The renderer reads only what the published frame carries, so the sim may overwrite the arena at once.

## Couplings

Sources: [high-resolution.md](../native-render/post/high-resolution.md), "Determinism"; [sim.md](../../live/sim-bench/sim.md), "What the render writes that the sim reads"; [framescene.md](../frame-scene/frame-scene.md), "5.2 Writes the tick reads".

| # | Coupling | Guest site | Reaches the sim through | Owner at the end |
|---|---|---|---|---|
| 1 | Animation variant pick | object setup `0x00133790` -> pose request `0x000bd610` -> animate `0x000bdb60` -> overlays `0x000bd970` -> channel select `0x001cb410` (flags `0x7f`) -> selector `0x001dd630` | a stack channel, so only the seed draw at `0x001dd6e1` (gameplay bit set) and the pose it feeds | couplings 2 and 3 ([1](#1-animation-variant-picks)) |
| 2 | Node matrices | `0x000bd610`: the section test at `0x000bd750`, the evaluation at `0x000bd7b2` | shared node matrices, body flag bit 30 cleared; marker lookup reads them | built: `tick_poses.rs` ([2](#2-node-matrices)) |
| 3 | Shared random seed | object code `0x001032a0` reached from the render; `[0x004e7408]` | the tick's next random numbers | built: `render_rng.rs` ([3](#3-the-random-stream)) |
| 4 | Flare visibility byte | writer `0x00020bb0`, reader `0x00020770` (its count read at `0x000207b0`'s call `0x00020840`) | a GPU sample count smoothed into byte 3 of each entry of the array at `0x0051f40c`. No tick code reads the byte; `object_new` reads the entries' heads to free an owner's flares | the renderer ([4](#4-the-flare-visibility-byte)) |
| 5 | Push-buffer callback texels | insert `0x0002460e` in `0x000245c0`, callback `0x00024970`, texels through `0x003fdbc0` and `0x00024a70` | none: the one call passes mode 0, so the insert is never reached | nobody, dead code ([5](#5-the-push-buffer-callback)) |
| 6 | Render scratch in the arena | the gathers and the setup: object visit marks, object `+0xcc`, light render fields, lighting cache | the arena hash, and the tick's effect update through `0x0003ddd0` ([6](#6-render-scratch-and-stamps)) | built: `render_scratch.rs` ([6](#6-render-scratch-and-stamps)) |
| 7 | Particle view stamps | per-view update `0x00174420` | system `+0x0d` bit 2 and `+0xc` bit `0x400`, particle `+0x30`; the stamp read by the location move at `0x00248870` | built: `effects_shadow/stamps.rs`, `particle_seen.rs` ([6](#6-render-scratch-and-stamps)) |
| 8 | Animation cache | get `0x001237e0` from the render, request `0x001236f0` from the tick | use stamps `+0x14`; which clips are resident when the tick samples | the clip store ([6](#6-render-scratch-and-stamps)) |
| 9 | Frame counters | present `0x00013f10` (`0x00485aa0`), `render_views` (`0x004ba034`, byte `0x004e6098`) | the tick's effect and particle code | built: `render_counters.rs` ([7](#7-frame-counters)) |
| 10 | Game-time bracket | `0x00146de0`, `0x00146b80` around `render_views` | not identified (**S**) | settled by the gate: if the five arms agree no tick reader of it exists; if not, the frame guard's page names it |

Frame timing (`0x0012b2e0`, the vblank count) is the logical clock, not the render, and stays as it is.

### 1. Animation variant picks

| | |
|---|---|
| Guest | The pose request `0x000bd610` calls the animate `0x000bdb60` at `0x000bd7ba`, as the tick's `0x000bd090` does at `0x000bd358`. Its overlay loop `0x000bd970` builds a channel on its own stack (`esp+0x24`, `0x20` bytes, at `0x000bd98d`..`0x000bd9cc`) and binds each overlay into it with `0x001cb410`, flags `0x7f` (bit `0x10` remaps through `0x001dd630`, `0x000bda53`), then samples it (`0x001c6f60`). The facial update `0x0010e530` binds with flags 0 (`0x0010e822`), so it never reaches the selector (**E**, lifted image; **Code**: `sim_anim/manager/tracks/bind.rs`). |
| Why it couples | Every evaluation picks again into a channel that dies with the frame, so no pick is left in a shared channel. What the render's extra evaluation changes is the seed (a draw when the manager's gameplay bit is set) and the node matrices the pick feeds. |
| Move | None of its own. The draw is coupling 3, closed for every session by slice 5; the matrices are coupling 2, closed by slice 4. With both, the render's evaluation reads a pose the tick built and draws only from the render stream. |
| Bar | Contract D, as slices 4 and 5 ([sim-rewrite.md](../sim-rewrite.md), section 3). |
| Proof | Run: `sim.render_writes` reports zero gameplay-bit seed draws inside a frame (slice 5's error) and zero setup-time pose evaluations (slice 4). |

**S**: the object type's own animate, `[type +0x6c]` from the table at `0x00468630` (the indirect call at `0x001090a5`), for types other than the unit; the unit's (`0x00112070`) binds without bit `0x10` (`sim_native/unit/tail.rs`, `0x00112cd8`). A type whose animate remaps into the object's own manager channels would leave a pick in the arena; slice 0's selector counter names it if one exists.

### 2. Node matrices

| | |
|---|---|
| Guest | At `0x000bd750` the selected section bytes index the pose-section bitset at the model definition's `+0xc4`. On a hit, with body flag bit 30 set and bit 29 clear, `0x000bd7b2` evaluates the pose into the object's shared node matrices and clears bit 30 (**E**; **Code**: `native_scene_lists/setup/palette.rs::object_pose`, `object_lod.rs`). The tick's own build is `0x000bd090`, which also clears bit 30 ([sim-rewrite-objects.md](../sim-objects/sim-rewrite-objects.md)). |
| Why it couples | Marker lookup (`sim_native/marker.rs`) reads those matrices. A listed object has fresh ones and an unlisted one stale ones, so a marker position depends on the camera. A headless host never evaluates them at all. |
| Move | `engine::tick_poses` runs after the record's close in the tick driver (`sim-bridge/src/tick.rs`, before the sound phase, and again after the tick's end rows, which can move or spawn an object). It builds the matrices of every object left with bit 30 set and bit 29 clear by calling `0x000bd090` (the Rust body `sim_objects/pose.rs`, whose node loop is the native [skeleton walk](../engine/skeleton-walk.md); its guest callees are the animation ones), in object index order with an object's pending parents (body `+0x14`) first, so bit 30 is clear on every object when the frame step runs (**Code**). `0x000bd090` animates only the nodes outside the model definition's render-only node mask (`+0xa4`, inverted into `0x0055eeb4`) and sets bit 30 again when it used that mask (`0x000bd358`..`0x000bd365`); retail leaves those nodes to the setup's evaluation at `0x000bd7b2`. So when a build leaves bit 30 set, the phase does that evaluation itself (`tick_poses.rs::render_only`, `0x000bd790`..`0x000bd907`): it clears bit 30, animates with the render-only mask (`0x000bdb60`) and builds each render-only node's matrix (`0x001421f0`) composed with its parent's (`0x00142a60`). That node loop runs on the skeleton walk's kernel in one call (`RenderOnly::walk`, `impl.sim.tick-poses`, on), with the kernel's rules: a walk off its fast path, with a parent outside the nodes, a fault or written matrices over its reads makes the two guest calls per node instead; `tick_poses::stats()` counts both (`walked`, `declined`, `called_nodes`). Retail's speaking path builds that last step into a static copy; the phase builds the shared matrices, from which the display overlay makes its copy. The builds run inside the objects store's seam (`tick.rs::build_poses`): the table's dirty slots go to the arena before them and the table reads the arena back after them, because the frame step reads object bodies from the table (`render_bridge::sim_view`), not the arena. Guest code between the tick's end and the frame sets bit 30 again on some objects (Cairo's opening cinematic: Hood, the Chief, the marines), and the frame's import of the arena (`render_bridge::one_frame::game_views`) brings that into the table, so the frame builds the same way right after that import (`tick.rs::build_frame_poses`), once the map has ticked; `sim.render_writes` counts these builds (`frame_pose_builds`) and the builds that leave bit 30 set (`pose_builds_left_dirty`). The rest of the frame step reads matrices and never writes them. A display-only pose (interpolation, a display LOD) stays on the private overlay of `native_scene_lists/setup.rs`. |
| Cost | Bounded by the census: objects carrying bit 30 at tick end, per map. Hosts pay it too, and get the markers a rendered client has. A sim report's `tick_phases.breakdown` splits the `poses` row into `poses/tick poses …` seams: `scatter`, `scan`, `build bd090` (one call a build), `render-only animate bdb60`, `render-only walk`, `render-only node calls`, `overlay scan`, `overlay preload 1dd9d0` (one call a request) and `import`. |
| Proof | Unit (**Test**): `after_the_tick_end_build_the_setup_reads_every_pose_and_writes_none` (the gather-lens fixture reversed, `native_scene_lists/setup.rs`), `every_pending_object_is_built_at_tick_end_whatever_the_view_listed` (`tick_poses/tests.rs`), `the_render_only_walk_writes_what_the_node_calls_write` (the kernel against the leaf ports, `tick_poses/tests.rs`), `the_tick_ends_with_the_dirty_poses_built` and `the_tick_end_build_leaves_the_table_level_with_the_arena` (`sim-bridge/src/tick.rs`). Differential: `sim-bridge/src/sim_post_pose/tests.rs` covers `0x000bd090` against the lifted function. Run: zero `0x000bd7b2` evaluations from the setup in `sim.render_writes`; `Refusal::Palette` for a dirty pose counts zero; `tick_poses::stats().left_dirty` is zero. |

After this slice the gather-lens exit (`outside_gather_lens`) is a cost saving only. A game of several machines can then take the window's frustum, which is open slice 2 of [high-resolution.md](../native-render/post/high-resolution.md).

### 3. The random stream

| | |
|---|---|
| Guest | The render steps the shared seed through object code (`0x001032a0`). |
| Built | The frame step swaps the seed for a private stream and restores the simulation's at the frame's end (`render_rng.rs`, `Seeds::enter`, `Seeds::leave`, run by the frame step's `At::FrameStart` and `At::FrameEnd` rows). Every session that renders registers it, lockstep and tapes included. |
| Move | Built: registered for every session that renders. Open: the private seed lives in the render-private store. Once slices 3 and 4 land, a gameplay-bit draw inside a frame is a named error under the frame guard. |
| Proof | Test: the seed bytes before `RENDER_FRAME` equal the bytes after it for a frame that draws N times. Run: the render-blind gate. |

### 4. The flare visibility byte

| | |
|---|---|
| Guest | The writer `0x00020bb0` counts samples of a quad per flare; the reader `0x00020770` divides the count from two frames back by the quad's area and smooths the entry's byte ([d3d-visibility.md](../../graphics/d3d-visibility.md)). The draw pass `0x0002df00` reads the byte. |
| Sim readers | None known: the byte gates flare draws, and the scripted look tests pass on their own conditions (**S**, from the static trace in d3d-visibility.md). Slice 2 proves it: a read census of the array with the tick's code as the reader set ([pipelined-render-census.md](../render-bridge/notes/pipelined-render-census.md) has the tool), zero reads expected. |
| Move | The flare state `0x0051f408..0x005234c8` is render state (**Code**: `crates/extensions/game-render/src/flare_store.rs`). Around every frame step (its `At::FrameStart` and `At::FrameEnd` rows) the region holds the render's copy; at the frame's end the copy goes to the render-private store and the simulation's bytes are put back, as the render stream does for the seed. The guest's registration, query, reader and draw pass, the water's class 5 query included, run on the render's copy. A headless run has no entries, and a drawn run's region holds the same bytes. When the simulation's bytes or the loaded map's name (`0x00547898`) change between frames, the copy is dropped. The native query counts on the display copy's depth, one sample per guest pixel, and keeps the reference copy's count only when the display is drawn through a wider lens than the quads (`native_flare_query_glue::counts_on`; **Test**: `single_copy_visibility_counts_guest_pixels`). |
| The tick's free | `object_new` (`0x000b7b40`) calls `0x0002e1e0`, which frees through `0x00020e50` every in-use entry (head bit 4) whose owner (bits 6 to 17) is the new object's index. In the simulation's bytes no entry is in use, so it writes nothing. The store keeps each in-use entry's owner salt at a frame's end and, before the next frame, frees an entry whose owner slot holds a live object of another salt (`Store::enter`). |
| If the census finds a tick reader | That reader gets a value made from sim state: the flare's marker tested against the collision world from the listener's camera, in the tick. No pixel count reaches it. |
| Proof | The census result as a note. **Test**: `flare_store::a_frame_leaves_the_flare_state_as_the_simulation_left_it` (the region's bytes equal across a frame with a flare fully visible and fully hidden), `a_reused_owner_slot_frees_its_flares`; boot's `every_rendering_session_keeps_the_flare_state_out_of_the_arena`. |

### 5. The push-buffer callback

| | |
|---|---|
| Guest | `render_screen_effects` (`0x00013870`) runs `0x000245c0` on the screen record `[0x00485890]` (ESI) and the histogram `0x0051ecf0` (EAX), with the mode in BX. A mode of 1 to 3 every eighth call draws the view into a 64x48 target (`0x000249f0`) and inserts `0x00024970` at `0x0002460e`. The callback builds a 256-float histogram of the block's first byte (`0x00024a70`), normalises it (`0x00024b80`) and writes six floats to the record (`0x00024c70`). Any other mode takes the reset at `0x00024642`: the record gets `{0, [0x0045dc2c], [0x0045dd30]}` (0, 0.75, 0.4) twice and the counter `+0x20` is 0. |
| Sim readers | None. The record is read only by render code (`0x00013870`, `0x000245c0`, `0x00024ee0`), and the callback never runs: the one call of `0x000245c0` (`0x000138a8`) clears EBX first (`0x000138a1`), so every frame takes the reset. Nothing else branches to `0x000245c0` or holds its address, and `0x00024970` appears only as the insert's immediate (`0x00024617`). |
| Move | None. The record's values are the reset's constants, written by the guest every frame, so the native renderer has no value to make and no texel is read back. The insert and the callback are dead guest code; the device's callback delivery (`runtime_glue::deliver_push_callback`) has no caller in Halo. |
| Proof | Test: `engine/tests/screen_record_differential.rs` (needs the XBE): the call site and references by a scan of the image, and `0x000245c0` lifted from any record with BX 0 reaching the call of `0x00024ee0` with the reset's six floats, while BX 1 to 3 takes the insert path. |

### 6. Render scratch and stamps

| State | Move | Proof |
|---|---|---|
| Object `+0xcc`, light render fields, the render-state cache | `game::render_scratch` holds the render's copy of each field. At the frame step's entry (`render_rows::At::FrameStart`, the first row) it puts the render's copy in every field the tick has not written since the last frame; at the exit (`At::FrameEnd`, the last row) it keeps the render's bytes and puts the tick's back. Every writer in the frame step, a guest body or a Rust port, writes the render's copy (**Code**) | frame guard: no dirty page under the object, light and cache pools; unit (**Test**): `a_frame_leaves_the_arena_as_it_found_it`, `the_tick_sees_the_same_bytes_with_the_frame_skipped_or_drawn` |
| Object visit marks, palettes, records | The marks' stamps are not located in the arena (**S**). Palettes and records are outside it, and the display's stay on the setup's private overlay (`native_scene_lists/setup.rs`) | frame guard |
| Animation cache use stamps and residency | The tick samples from the clip store (`sim-rewrite.md`, section 2, static data), which holds every clip of the map. The guest cache serves only the render, and its stamps are render-private. The tick end requests a speaking unit's overlay clips (`engine::tick_poses::preload_overlays`, `0x001dd9d0`) because the render's overlay never loads. The overlay reads the cache on the game thread only, when the view's records are published (`native_scene_lists::setup::publish_answers::pose`); the frame path's walk borrows the published matrices directly ([frame-scene.md](../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"). The resident get's stamp is one store, `0x0012387a`: the cache's use counter `[[0x004e3b54]+0x38]` into `[[[0x004e3b54]+0x64]+0x44] + 24 × (record +0xc & 0xffff) + 0x14` (**Code**, the lifted image). | cache-cold arm of the verification ladder, with the guest animation cache emptied each tick |
| Texture and geometry residency, the async I/O pool | Render only (collision is in the tags). | none needed |

The store's fields, by `render_scratch::fields`:

| Field | Where | Span |
|---|---|---|
| Render-state cache | the datum array at `[0x00509434]`, `0x100`-byte records | header, bitmap and every record, each its own field |
| Light render fields | the lights array at `[0x004e030c]`, `0x110`-byte records | `+0x84` and `+0xac` (the re-pose, 0x18 bytes each), `+0xf8..+0x110` |
| Object render-state handle | body `+0xcc` of each live object (`[0x004e0300]`, below the high water) | 4 bytes |

A field whose tick bytes differ from the ones the last frame put back was written by the tick since, and the frame starts it from the tick's bytes: a datum reused, a map loaded and a revert drop the render's copy of what they changed. A game's end drops every copy. The tick does write the cache: the effect update calls `0x0003ddd0` (`sim_effects::bodies::alive`, step 5) and reads the record's lighting into the effect's `+0x104` and `+0x108`. With the store it reads the tick's own record, which only the tick's own sample reaches (the effect tint, below).

**The effect tint.** The tick's read, `alive.rs` at `0x001796e2`: when the record's byte `+2` is set it copies the record's `+0x2c` to the effect's `+0x104` and `+0x28` to `+0x108`. Both sides of it are read (**E**, `h2 disasm` and the lifted C):

| | Who | Inputs |
|---|---|---|
| Record byte `+2` | `0x0003dfe0` sets it at `0x0003e14f` when the sample `0x000d1850` at the object's centre succeeds; `0x0003ddd0` clears it on a new record (`0x0003df22`) | `0x0003dfe0`'s one caller is `0x0003db00` (`0x0003db98`), whose one caller is the object setup's `0x0004b5d0` (`0x0004ba21`): frame-step code only |
| Record `+0x1c..+0x30` | The 0x14-byte sample lands at `+0x30`; `+0x1c` gets a copy of it (`0x0003e28a`) or a blend towards it (`0x0003e262`..`0x0003e283`). `+0x28` and `+0x2c` are its words 3 and 4, two packed colours | the object's centre `+0x30` (sim) and the BSP lightmap (tags), read through the geometry cache: `0x000d1e10` asks `0x0012de70` (flags 3) for the cluster's block (`0x000d1d70`) and, on an instance hit, the PRT entries `0x004b89b0` the render rebuilds at each view (`0x00022850`; read at `0x000d21fd`, `0x000d241e`). Paced by the render frame counter `0x004ba034` against record `+8` (`0x0003dfe8`, `0x0003e132`). Render state |
| `0x000d3e46`, `0x000d3e92`, `0x000d4682` | `0x000d4080` (from `0x0003e309`, ESI record `+0x54`) and `0x000d37f0` under it build the `+0x54` sample from `+0x1c` | not `+0x28` or `+0x2c` |

The effect's two words are read by the tick only: no render function in the effect code reads them (a scan of the lifted C over `0x00174000`..`0x0017ffff`, `0x0018c000`..`0x0018cfff` and `0x00246000`..`0x00249fff`, direct calls only).

| Effect `+0x104`, `+0x108` | Site | Reached from |
|---|---|---|
| Written: `0xff808080` each | `0x00178213`, `0x00178219` (`0x00178120`) | the effect new `0x00175fa0` (`0x00175fd1`) |
| Written: a parent's `+0x54`, `+0x58`; else the object's record, as at `0x001796e2` (`0x0017b63f`); else its own sample at the effect's location, `0x000d2a50` (`0x0017b6e7`), defaults `0xff404040` | `0x0017b5d0` | the effect new (`0x00176182`) |
| Written: the record's copy | `0x001796e2` | the effect walk `0x00176e40`, tick |
| Read: into the event's particle systems | `0x00178cb3`, `0x00178cb9` (`0x00178c80`) | `0x00176e40` -> `0x001792b0` -> `0x00179020`; `0x00178eb0` (`0x00179001`) |
| Read: the particle system's colour `+0x50` (`0x00175a80`) | `0x001770a4`, `0x001770aa` (`0x00177040`) | the frame-time update `0x00137ed0` -> `0x00176f60` (`0x00176fc1`), the simulation's side of the frame |
| Read: copied to the parent's `+0x54`, `+0x58` | `0x0017b729`, `0x0017b732` | the effect new |

So the value is made in the tick, from sim state. The guest's sample cannot make it: called from the tick it reads the geometry cache's residency, which follows the I/O queue and the render's requests, and the PRT entries, which only a drawn view builds, so the tick's words would differ between a drawn and a skipped run. The effect new's own sample (`0x0017b6e7`) already reads them that way, and with the store the tick's record never has byte `+2`, so `0x0017b5d0` takes that sample whenever its caller asks for one (**E**).

**The simulation's sample** (`engine::sim_lightmap`, switch `impl.sim.lightmap-store`, on; **Code**, not yet run):

| Piece | What it does |
|---|---|
| The store (`sim_lightmap/store.rs`) | Every geometry block of the active structure (clusters `+0xa0`, instanced definitions `+0x13c`, the info at `+0x28`) and of its lightmap's buckets (`+0x0c`), and level 0 of each lightmap bitmap image, read from the map file at the first sample after a map load or structure switch. Each block sits at a token address (`0xd0000000` up) with its resources fixed up as `0x00223c70` fixes them in the cache. A block or image the load did not list (a model's section, a shader's base map) is read at its first ask; its bytes are the map file's either way |
| The view (`sim_lightmap/view.rs`) | Guest memory with the store over the token window. `0x0012de70` and the runtime section pointer become `View::section` (the store's token; an in-tag section's own pointer); the texture cache's gets and the lock `0x0001d2f0` become `View::pixels`; `[0x005093e8]`, the PRT table's count, is 0, the answer of a frame no view drew |
| The port (`sim_lightmap/sample.rs`, `sample/`) | `0x000d1e10` and its callees in Rust over the view, both paths (structure and object), the P8 and DXT texel reads, the colour packs. The palette table `0x00484dd4` that `0x00015b70` builds at a BSP load is rebuilt from the same tag reads. Not ported: `0x000241c0` and the PRT arm `0x000d2491`..`0x000d286a` (only with PRT entries), the mip-level branch of `0x001362b0` (both callers pass level 0) |
| The hook (`sim-bridge/src/sim_lightmap.rs`) | `0x000d1e10` for every caller: the port answers, its stores outside its frame are committed, a store into a held section is dropped (`0x000d35a0` sets it again before reading it). A call the store cannot answer runs the guest's body, named once |
| The record get | `0x0003ddd0` for every caller: `render::object_lighting::record` (`sim_lightmap::record_call`) under the caller's MXCSR and x87 control word. EAX takes the handle and ESP is past `ret 4`; no caller reads ECX or EDX after it |
| The object sample (`sim_lightmap/object.rs`, `object/`) | `0x000d1850` and its callees but the sampler in Rust: the directions `0x000d2a50`, the ray `0x0014af40` (entry J natively, up to three restarts) its structure hit `0x0014ac60` with the inverse placement `0x00142700`, the part search `0x0016e1b0` and the triangle test `0x0011e800`, and its hit on an object whose render model has lighting blocks (`+0x74`, `+0x7c`), `0x0014a8e0`: the section of the hit's region and permutation (resident through `View::section`), the point in the node's space, the triangle of the node's lighting run on the hit's collision surface (`0x001efb40`, `0x001efd80`), its corners by the vertex block's kind (`0x0023ac30`); the sky `0x000d1a30`. The frames sit at the guest's stack addresses, as J reads its start, delta and record through pointers |
| The tick's record | At the two tick reads (`0x001796e2`, `0x0017b61f`), after `0x0003ddd0` gives the record, the port of `0x000d1850` (`sim_lightmap::tick_sample`) samples the object (EDI, first-sample byte 1, out at record `+0x30`, as `0x0003e146`); on success `+0x30..+0x44` is copied to `+0x1c` and `+2` set, so the read copies words 3 and 4 into the effect's `+0x104` and `+0x108`. No blend: the frame step's pacing is the render's. The retail tick takes no sample here, so the ray's entry J marks are the render's: the visit epochs `[0x004e7414]`, `[0x004e7c1c]`, `[0x004de2fc]`, their active bytes and mark arrays (`0x004de2f8..0x004e0300`, `0x004e7411..` to the players globals) are saved before the sample and put back after (`VisitMarks`), so the tick's counters are retail's |

No guest code runs for the tick's record: the record get, the object sample and its ray are Rust. The effect new's own sample (`0x0017b6e7`) is the guest's `0x000d2a50`, which reaches the sampler's port.

Proof: the unit tests in `sim_lightmap/tests.rs` (the fixup, the view, the record), `sim_lightmap/sample/tests.rs` (each path on hand-built sections, palettes and pixels) and `sim_lightmap/object/tests.rs` (the object sample on a hand-built world with entry J scripted); Contract D, `engine/tests/sim_lightmap_differential.rs`: the lifted `0x000d1e10` with every block resident against the port; then the render-blind gate with effects owned by moving objects.

The render-state records under the render scratch store: a tick fill changes the tick's bytes of the record, so the next frame starts the record from them and its own `0x0003dfe0` samples again.

**S**: which other render fields lie inside `SimRegion::HALO2`. The frame guard's first run lists them.

### 7. Frame counters

`engine::render_loop::tick_writes` makes the present counter, the render-frame counter and the one-shot byte for a skipped frame ([sim.md](../../live/sim-bench/sim.md)), and is their only writer in every mode, on the logical frame clock.

| Frame | Who writes the words |
|---|---|
| Headless, skipped | `tick_writes::frame` (`SimFrame`) |
| Drawn world frame that presented | the guest's frame, then `tick_writes::settle`: `Words::predict` of the entry's words, whatever the views, presents or reference copy did (`render_counters::Counters`, on the two frame rows of `render_rng.rs`) |
| Loading frame (a cache still running) or outside the world | the guest's words stand |
| Light host's rendered frame (`sim.render_every`) | the guest's; `SimFrame::check` compares with the prediction and falls back on a difference |
| Loop frames outside `0x00223240` (`0x0012b6f0`, the map load's two) | the publish adds to the present counter; they run only outside gameplay |

Proof: the unit tests in `tick_writes.rs` and `render_counters.rs` (a drawn frame with any number of presents leaves the headless step's words), and the render-blind gate at two frame rates.

## The render-private store

The stores that live in the frame (the random seed, the flare state, the render scratch) are entered and left by the frame step itself: `render_bridge::render_frame` runs the render rows at `At::FrameStart` as the step begins and `At::FrameEnd` before it returns, so they hang no hook on `RENDER_FRAME`'s chain and nothing of theirs stands between that chain and the render thread (`Chain::render_thread`). Each takes the guest memory it is handed, so a frame on another `Guest` enters the same store. The particle stamps have no enter or leave: the tick's move writes the seen stamp (`engine::particle_seen`) and the render's stay out of the arena. Rows other features hang on the point (Theater's camera enters the same seed first) order with `after_feature`.

| Holds | Keyed by | Lifetime |
|---|---|---|
| the render random seed | process | a session |
| the flare state `0x0051f408..0x005234c8` and the owners' salts | entry | a map: dropped when the simulation's bytes or the map's name change |
| object overlay: pose for display, palettes, records | object datum | a frame |
| render scratch: render-state cache, object `+0xcc`, light render fields (`render_scratch.rs`) | arena address | until the tick writes the field, or the game ends |
| particle view stamps | system or particle element, its salt | until the datum is reused or the tick writes the field |

It is host memory, outside guest RAM: no checkpoint, film, keyframe or hash holds it. A revert or a film seek drops it, and the next frame rebuilds it. **Design.**

## The frame reads its own tables

The sim owns the object pool and the players in Rust. The frame step reads them through a `FrameWorld` (`sim-bridge/src/frame_world.rs`): an object table and a players state of its own, so that nothing the tick does changes what the frame sees, and the frame can run on a thread of its own.

| Step | Where |
|---|---|
| Fill, at the `RENDER_FRAME` entry (`render_bridge::one_frame::game_views`) | `FrameWorld::import` (the `import` ledger row): the arena is imported into the sim's tables and the frame's poses are built (`tick.rs::build_frame_poses`, above); then `FrameWorld::copy_timed` (the `frame_copy` row) copies both tables (`ObjectTable::frame_copy`, `PlayersState::frame_copy`) directly from typed state, preserving canonical slots and saved bytes while rebuilding dirty marks and transient scratch, with no merge baselines (a frame reads its copy and never scatters it); the players' entry `env` is carried over |
| Install | `FrameWorld::install` makes it the thread's world until the guard drops, which is the end of the frame step |
| Read | `render_bridge::sim_view` (`with_sim_owned`, `with_objects_of`, `with_players_of`) and `one_frame::sim_locals` read through `frame_world::{with_tables, with_objects, with_players}` |
| Outside a frame step (a menu frame, a test) | no world is installed, and the same calls read the sim's tables under their locks; `frame_world::live_reads` counts them |

The fill's import and pose build still write the sim's tables, on the game thread at the frame's entry, as the serial frame always did; they move into the frame's own table when the frame step leaves the game thread. The frame step owns its installed world until the guard drops. Queued object plans hold the extracted data and draw resources, so they can outlive the tables ([frame-scene.md](../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"). Lights and effect parts have no frame reader that names them yet, so `FrameWorld` holds neither.

Proof: `frame_world_ratchet::the_render_threads_planner_names_no_guest_memory` fails when a render-thread planner file names guest memory, `FrameWorld`, `frame_world::` or a sim table; `frame_world_ratchet::the_frame_names_no_table_the_tick_writes` (`render-bridge`) fails when a file in `render-bridge`, `scene-extract`, `native-render` or the game crate names `sim_bridge::world::{objects, lights, effects, WORLD, with_players, lock*}` and so on, beyond the allowed non-frame files it lists, whose counts only fall; `sim_view::tests::the_frame_reads_its_own_tables_while_the_ticks_change` changes the sim's tables under an installed world and reads the entry's.

## The read census

A reader that runs over `render_bridge::sim_view::SimOwned` reads the sim's objects and players from the frame's tables and falls back to guest memory for every other address. Those fallbacks are what tie a reader to the game thread, so each one is counted (`engine::read_census`, `render.census` in [agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md)):

| Key | From |
|---|---|
| step | the frame-ledger step open on the reading thread (`engine::frame_ledger::current_step`, set by `frame_ledger::time`), `none` outside every step |
| region | `image` below `0x00600000`, `arena` (`0x3fe000` bytes behind `0x004e6080`, read once per `SimOwned`), `physical` at `0x80000000` and up, `other` |
| thread | a read on a thread other than the one `render_frame` marks at the frame's start (`read_census::mark_frame_thread`) is also counted `off_thread` |

The frame count is the ledger's (`frame_ledger::begin_frame`), so a row over `frames` is that step's reads in a frame. A reader that moves to the render thread takes what it read by value in the sealed scene instead ([frame-scene.md](../frame-scene/frame-scene.md), "6.1 Object planning on the render thread"), and its `off_thread` reads stay zero. Every object layer plans there; the object extraction reads on the game thread, in `draw_view`'s rows, and that section's table names the arena state that keeps them on the game thread.

The game thread publishes the view after the lighting step (`native_scene_lists::publish_records`). The view carries projection, fade, LOD, overlay, quantisation and rectangle constants, the camouflage state and shader, and the active structure's lightmap group. A missing constant refuses only the branch that uses it.

The walk holds its lighting records in `setup/cache_store.rs`. The record writer uses the owner's published light class for unplaced sections. Attachments inherit the sample and light from the walk's record for the full root handle.

The palette borrows published speaking and look-adjust poses directly (`setup/palette.rs`). Ordinary poses still use the frame's object tables. The lighting step (`setup/light_pass.rs`) and publication stay on the game thread.

Proof: `read_census::tests` (regions, a read charged to the open step, a read off the frame thread), `frame_ledger::tests::the_open_step_is_the_threads_until_its_timer_drops`, `sim_view::tests::a_read_the_tables_do_not_answer_is_counted_by_step_and_region`, and `agent`'s `the_census_answers_reads_per_frame_by_step_and_region` and `render_census_answers_without_a_game_and_refuses_unknown_fields`.

## The scene thread

The frame step's views can run on a thread of their own, `scene`, against a copy-on-write view of guest RAM: `render_bridge::scene_executor` ([second-executor.md](../../runtime/second-executor.md), "The scene thread"). The views' chain (`RENDER_GAME_VIEWS`, the frame step's alone) is on its allow list; anything else the views reach that is not generated code or a context-only chain is refused by name, the frame is not published, and three refusals in a session turn overlap off. Frames still run serially on the game thread: nothing launches one on `scene` yet.

`RENDER_FRAME`'s own chain stays off it (`Chain::render_thread`) for the frame step alone. In a default play (`boot` test `the_scene_thread_runs_the_views_and_render_frames_chain_holds_only_the_frame_step`) the chain holds that one hook; the others moved out of it, each still once a frame and in the place it had (the main loop runs the rumble item, then `RENDER_FRAME`, then the sound service, with nothing between):

| Hook | Now at | Why it is there |
|---|---|---|
| `render-frame`: the frame step | `RENDER_FRAME` (implementation) | stays on the game thread: it runs the world skip, the frame wait and the present, and calls the views, which are what move |
| `frame-scene`: `frame_scene_seal` | render row, `At::FrameEnd`, observe after (last at the exit, after the stores' leave rows) | the frame step's exit: the same moment as after the body, and it also runs for a frame with no views |
| `map-slots`: drop outdated map slots | `SOUND_UPDATE`, observe after | reads guest memory and the VFS every few seconds, nothing of the frame |
| `return-to-menu`: hand back to the main menu's frames | `SOUND_UPDATE`, observe before | counts presents, not the view |
| `agent-matchmaking`: observe matchmaking lifecycle | `LOOP_RUMBLE`, observe after | records into the agent's shared trace |
| `bots`: phantom pads | `LOOP_RUMBLE`, observe after | writes the phantoms' pads into live RAM, which the scene thread may never do |

Anything after the body refuses the whole chain, since the chain then calls its body through a shadow with a Rust continuation; a feature that needs a place around the render takes one of these rows rather than a hook on `RENDER_FRAME`.

## The proof

| Check | What runs | Pass |
|---|---|---|
| Frame guard (`impl.sim.frame-guard`) | at the entry of `0x00223240` the write watch over the arena's pages is drained, the arena copied and the access trap armed for writes on it; at the exit each written page is compared with the copy, and the `SimExt` digest with its entry value | no changed page outside the allowlist; a failure names the page, the pools its changed bytes lie in and the first writer's `pc` (or the host). The allowlist is `frame-guard.toml`, by pool, each entry naming the slice that empties it; it only shrinks (`MAX_ALLOWED`), like `tick-ledger.toml`, and the game-end line names entries no frame wrote |
| Census (`sim.render_writes`, agent API) | counters per frame: setup-time selector calls, setup-time pose evaluations, gameplay-bit seed draws inside a frame, objects with bit 30 at tick end, guarded pages dirtied | all zero but the tick-end count |
| Render-blind gate (`scripts/render-blind-gate.sh`, `h2 sim blind`) | one input tape, seed 7, 1,800 ticks, Lockout and Waterworks and one campaign level, in five arms: render skipped (`h2 sim`); 640x480; a 32:9 window at 4x; Theater's free camera; 30 and 120 display frames a second | every `state_hashes_v1` row and arena block equal on every tick; `h2 sim diff` prints nothing |
| Cross-machine | the gate's skipped arm on arm64 and x86-64 against a drawn arm on the other | equal hash series |

### Running the gate

Per map (Lockout, Waterworks, one campaign level), with `impl.sim.arena-hash` on in every arm. Record the tape once from a saved start (`state.save`, then `input.record` for 1,800 ticks, seed 7); each arm is one game started with the arm's setting, held at that start:

| Arm | Game |
|---|---|
| `skipped` (the reference) | `h2 sim run <match> --socket S` (no render), or a game with `sim.render_every` 0 |
| `640x480` | a window at 640x480, scale 1 |
| `wide` | a 32:9 window, `H2_RENDER_SCALE=4` |
| `camera` | Theater's free camera over the tape's game |
| `fps30`, `fps120` | `H2_FPS=30` and `H2_FPS=120` |

```sh
scripts/render-blind-gate.sh $OUT <snapshot> <tape> 1800 \
  skipped=$S0 w640=$S1 wide=$S2 camera=$S3 fps30=$S4 fps120=$S5
```

For each arm the script loads the snapshot, replays the tape for 1,800 ticks (it fails if the tape ran out or read no inputs), reads `sim.hashes` and writes `$OUT/<arm>.json`; then `h2 sim blind --ticks 1800 skipped=... wide=...` compares every arm with the first. It exits non-zero on the first differing tick (naming the arm and whether the gameplay or the arena digest differs), on an arm with fewer ticks or without the arena hash, and on a tick one arm lacks. `h2 sim blind` also reads sim reports (`state_hashes_v1`), so a `h2 sim run --report` file is an arm as it is. Per-block arena names for a failing pair come from `h2 sim diff` of two sim reports.

The gate is step 4 of the verification ladder in [sim-rewrite.md](../sim-rewrite.md) with the render as the variable. It joins the ladder as a step every later phase climbs.

## Slices

Each is one lane of a day or less. A slice lands when its proof row passes; 11 waits for 10.

| # | Slice | Model | Lands |
|---|---|---|---|
| 0 | Census counters and `sim.render_writes`, with a note of the counts per map | Sonnet | the numbers that size 3, 4 and 8 |
| 1 | Frame guard and its shrinking allowlist | Opus | the rule as a test mode |
| 2 | Reader census for the flare array and the callback's stores; static trace of `0x00024970` | Opus | couplings 4 and 5: no tick reader of the byte or the callback's stores; the tick's flare free named |
| 3 | Folded into 4 and 5: the render's variant picks land in a stack channel | none | coupling 1, with 4 and 5 |
| 4 | Node matrices at tick end; the setup's pose path read-only | Opus | coupling 2 |
| 5 | Render stream for every session; gameplay-bit draw in a frame is an error | Sonnet | coupling 3 |
| 6 | Flare array and query in the render-private store, counts from the display depth | Opus | coupling 4 |
| 7 | Callback reach: the one call passes mode 0, so the insert is dead | Opus | coupling 5 closed, nothing to move |
| 8 | Object, light and cache scratch onto the overlay | Opus | coupling 6 |
| 9 | Particle stamps to a side table; animation sampling off the guest cache | Opus | couplings 7 and 8 |
| 10 (built) | Counters from the tick driver in every mode; the render-blind gate in `h2 sim` and the ladder | Sonnet | coupling 9, the gate, coupling 10's answer |
| 11 (built) | Delete exact mode | Opus | the end state below |
| 12 | Film compare behind `film.verify` | Sonnet | the end state below |

Slices 0 to 2 run together. 4 follows 0; 6 and 7 follow 2; 5, 8 and 9 follow 1.

## Independent operation inside Studio

Design target. Studio hosts both subsystems. Its existing
[World viewport](../../apps/studio/frame.md) draws a level through
`native_render::Renderer` in `crates/apps/studio/src/viewport/level.rs`.
That path is the starting point for independent operation.

| Running in Studio | What the user can do | What stays unloaded |
|---|---|---|
| Renderer only | Inspect and edit a map or the last published scene, change camera and preview rendering changes | Simulation, tick scheduler and network session |
| Simulation only | Step, play, inspect, edit and replay state without drawing a world frame | World renderer, GPU device in the simulation process, sound output and presentation waits |
| Both | Play while editing either side and reload one without restarting the other | Neither |
| Neither | Edit the project or restore a checkpoint before starting either side | Both |

Studio owns the document, edit history and session checkpoints. Each
subsystem owns its working state. A viewport requests a picture when
ready. Coalesce pending requests for the same view. At the next tick
boundary, extract an owned, immutable, versioned scene only for a pending
request. With no request, skip scene traversal, allocation, copying and
publication. The renderer reads only the snapshot and its own resources,
never live simulation state. Use a bounded handoff based on the existing
`frame_scene::FrameScene` contract. A slow viewport can skip superseded
frames. It cannot stall a tick. The renderer keeps the last complete scene
while the simulation is stopped. Ordered commands, gameplay events and
edit acknowledgements use a separate reliable path. They cannot be lost
when a frame is skipped.

At a tick boundary, capture the tick, random streams, ordered pending
commands, timers, object slots, salts and allocation cursors. Keep
renderer settings, camera, selected passes, asset revisions and any
history needed to resume the effect chain independently. Rebuild GPU
resources from their descriptions. Do not retain pointers into unloaded
code. Validate a replacement against the checkpoint schema and document
revision before switching. If migration or shader compilation fails,
keep the last working version and show the error in Studio.

### Dedicated server and batch simulation

Use the same simulation entry point for Studio, the dedicated server
and batch runs. A server keeps its network and real-time pacing. A batch
worker advances a fixed simulation timestep without wall-clock sleeps.
Neither path constructs a scene, opens a graphics device or starts sound
output. Keep gameplay-visible sound events in the simulation. Run
independent worlds in parallel with separate mutable state and random
streams. Preserve the order of work within each world.

### Acceptance checks

- Build the simulation and renderer independently. Check their transitive
  dependencies in both directions. Run the server without a graphics
  or audio device and Studio's viewport without starting a simulation.
- Run 1,800 ticks with no viewer. Require zero scene extractions and
  publications. Request one picture, verify one complete snapshot, then
  disconnect and check that extraction stops while ticks continue.
- Stall presentation, pause each subsystem, and unload and reload each
  while the other runs. Verify tick progress, retained scene revision,
  camera, edits and object identity. Exercise an incompatible checkpoint
  and a broken shader to check rollback.
- Use the same snapshot and input tape for Studio, server and batch.
  Compare the per-tick hashes in [the proof](#the-proof) across 1,800 ticks,
  including a reload. For a state edit, apply the same command at the same
  tick in the reference run.
- Measure server tick latency at the 95th and 99th percentiles and missed
  deadlines under equal load. Measure batch ticks per second per core
  and total throughput at fixed worker counts. Record memory per world.
  Report performance gains only for runs that preserve the reference hashes.

## End state

| Thing | State |
|---|---|
| The reference copy | none: no second backend, paired handles, resync or proxy-depth repairs, or `frame-NNNNN-1x.png` |
| Exact mode | none: no readback policy and no single-copy setting. One copy is drawn, at display size, in every session. Relit pixels feed no guest readback, so lighting places no limit on the policy |
| Guest readbacks | none the tick reads. Counts and texels stay in the render-private store |
| Camera | every session takes the window's lens; lockstep and tapes register the fit |
| Films | record and replay without a reference; a film replays in any window. The per-tick gameplay hash and the arena hash run only under `film.verify`, which the gate and CI set |
| Hosts | compute the same picks, matrices and counters as a client that draws |
| Renderer's view of the sim | `&dyn SimRead` ([sim-rewrite.md](../sim-rewrite.md), section 7): the compiler holds the rule once the guest front-end is gone |

## Not verified

- Who sets body flag bit 30, and how many objects carry it at tick end.
- That `0x000bd090` plus the render-only evaluation gives the matrices `0x000bd7b2` gave for the same object, machines included: the post update (`0x000bc820`) skips `0x000bd090` for type 7, and the tick-end build does not.
- How a pending variant is marked in a channel, and whether an eager pick alters a channel the tick would have replaced before playing it.
- That no tick code reached through an indirect call reads the flare state: the static census follows direct calls and tail transfers only. The run-time census answers it.
- Which render-written fields lie inside the hashed region: the frame guard has not run on a game, so its first findings, and whether the seed's pools are written in a frame step, are open.
- That the light render fields are the three spans `render_scratch::LIGHT_FIELDS` names, and that no frame writes a light byte outside them.
- That the object `+0xcc` the tick sees, now never a render's handle, leaves the hash series of a recorded film unchanged; golden films may need re-recording.
- That the port matches the lifted sampler on a real map: Contract D runs on synthetic worlds; the lock's format round trip (`0x0001d2f0`) is read from the code, not compared, and the image's own `+0x54` path (both texture gets resident) reads 0 on every tag image.
- What the tick fill costs: one ray and one sample per lit effect of an object per tick.
- Frames outside `0x00223240` (the loops at `0x0012b6f0` and the map load's): they draw without the store.
- Arena writes made through another alias of a page: the watch sees them, the trap does not, so their writer reads `unseen`.
- That no render reader besides `0x00174420` reads a particle's `+0x30` (the census found only the location move); a sampled or refused frame still writes and restores the stamps, so the frame guard sees those pages dirty.
- That `0x00248750` runs in `h2 sim` as in a drawn session, and the visual effect of every system taking the seen path.
- What the game-time bracket writes.
- The tick-end phase's cost on a full campaign level and on a dedicated host.

## Related

[high-resolution.md](../native-render/post/high-resolution.md), [native-renderer.md](../native-render/native-renderer.md), [sim-rewrite.md](../sim-rewrite.md), [sim.md](../../live/sim-bench/sim.md), [framescene.md](../frame-scene/frame-scene.md), [native-objects.md](../native-render/objects/native-objects.md), [film-format.md](../../live/film/film-format.md).
