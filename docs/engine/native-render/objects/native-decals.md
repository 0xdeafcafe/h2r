# Native decals

Status: Built. All seven guest decal modes and the host's additive mode are admitted through `d3d::DrawAdmission`; pixel parity with D3D is not verified.
Code: `crates/engine/render-bridge/src/decal_pool.rs` and `crates/engine/sim-bridge/src/sim_decal_build/` (creation), `crates/engine/render-bridge/src/native_decals.rs` (the draw, and the store source it installs), `crates/extensions/game-render/src/native_decals_glue.rs` (the running map and its data), `crates/extensions/level-objects/src/decals.rs` (a draw and its stage) and `decals/placed.rs` (a level's own, with no game), `crates/engine/native-render/src/decal.rs`, `decal_gpu.rs`. Tests: `crates/engine/render-bridge/tests/native_defaults.rs` (switch), `crates/engine/native-render/tests/decals_gpu.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

The guest keeps the decal array and the wrapper's state. Where the guest callback runs, it keeps the per-record texture binds and duplicate markers and the stage replaces only the resolved `D3DDevice_DrawVertices` packet of each record; where the callback is cut, Rust walks it, writes its markers and draws each record from its mode's template ([retire-d3d-decals.md](../../../graphics/retire-d3d-decals.md)). Addresses and offsets below are research points from the guest code (**Code**, `h2 disasm`), not game data. Part of [native-renderer.md](../native-renderer.md).

| Piece | Owner |
|---|---|
| decal array (the Rust store's saved form), wrapper state, final solid-offset reset | guest |
| texture binds, duplicate markers | none: the callback returns without its body ([retire-d3d-decals.md](../../../graphics/retire-d3d-decals.md)) |
| the draw of each record | native stage from the scene's `DecalItem`s (`game-render/src/native_decals_glue.rs`, `level-objects/src/decals.rs`) |
| modes 0 to 7 | one admission each (7 is the host's [additive mode](#additive-mode)); depth, bias and blend per [Effective render state](#effective-render-state) |

```mermaid
flowchart LR
  L[0x00163cd0: callback per list entry] --> H[0x00044040: head by mode and argument, follow +0x34]
  H --> M[duplicate marker, bitmap and default-register setup]
  M --> A{ordered admission at DrawVertices}
  A -- recorded on every copy --> N[native packet]
  A -- any refusal --> D[resolved D3D packet]
```

## How it works

### The sorted-list handlers are not decals

The sorted transparent list calls the handler in each entry at `+0x20` with `entry+0x24`, in the order of its sort (`0x0001e370`). The two handlers below replay object and model scene layers. Neither is a decal boundary, and no decal implementation may suppress them.

- `0x000420a0` adds class-3 entries with handler `0x00041cc0` for records
  whose `+0x1c` is 1. Its payload is a count followed by layer IDs. The
  handler calls `0x00044c90` for each of those layers, then replays layers
  **1, 3, 8, 20, 7, 2, 16, 18**, conditionally **19**, then **15**.
- `0x00042760` adds class-3 entries with handler `0x000423c0` for records
  whose `+0x1c` is 3. Its payload is `(layer index, caller argument)`. The
  handler calls `0x00044c90` for that layer, then replays **1, 3, 8, 7, 2,
  16, 15, 21**.

The normal visibility pass (`0x00040e90`, at `0x00040f2f`/`0x00040f46` and `0x00040f35`/`0x00040f4c`) calls their list builders. The records at `0x004c152c` come from `0x0002cbf0`: the BSP and instanced-geometry producers store `-1` in the field tested as `+0x1c`, and the object producer at `0x001341d0` stores `[part+0x1c4]`. `0x00044c90` then walks the object render records in record and increasing part order through `0x00045ce0` and `0x00041040`. These handlers therefore have no single geometry format, depth state or blend state.

The replayed layer setup uses `0x00015370(1)` for layers 1 and 3 (stencil `ALWAYS`, reference and masks `0xff`, pass `REPLACE`, fail and z-fail `KEEP`) and `0x00015370(0)` for the others (stencil disabled). The earlier direct `0x00044c90` calls inherit their state.

### The dynamic decal path

`0x0017d220` initialises the runtime decal array through `0x00043890`. A new decal's vertices go to the pool `0x00043890` makes ([Creation](#creation)). The renderer is `0x00044040`, not either sorted-list handler.

### Creation

The pool is game state. `0x00043890` carves `0x14000` bytes from the top of the game-state arena, keeps its stream header at `[0x00509444]` (`+4` the physical base) and its allocator (`0x0013d170`, 64-byte units) at `[0x00509448]`. Checkpoints save the vertices with the records. `render_bridge::decal_pool` (feature `decal-pool`, every run) answers the one device step for the lifted callers of `0x000439d0`.

`0x0017ee20` and the store's lifecycle are Rust entries (`sim_bridge::sim_decal_build`, [decal-builder-port.md](../../sim-effects/decal-builder-port.md), "The entry and its hooks"). Each runs the Rust builder over `sim_effects::decals::Decals` gathered from the arena and writes back what changed, so the records, buckets, owners and vertices stay in these guest blocks and checkpoints carry them. The vertex pool `0x0013d170` builds is a page pool in Rust over its guest record ([page-pool.md](../../sim-effects/page-pool.md)): the entry allocates and releases through it with the store's callbacks in Rust, and stamps the allocation as `0x000439d0` would.

```mermaid
flowchart LR
  A[0x0017ee20 decal add: Rust entry] --> B[decal_build: setup, gather, emit]
  B --> C[0x0013d370 allocate quads x 64 bytes]
  B --> R[Decals::record_new]
  B --> S[vertex space: the stamp and offset in Rust]
  S --> W[quads written, transformed in place]
  W --> X[scene_extract::decals reads them per view]
```

| `0x000439d0` (EAX the allocation) | Who |
|---|---|
| address `[[0x00509444]+4] \| 0x80000000` plus the allocation's `+8` shifted by `[allocator+0x34]` | `decal_pool::vertex_space` |
| the allocation's stamp `+0x14` = `[allocator+0x38]` | `decal_pool::vertex_space` |
| `NV097_BREAK_VERTEX_BUFFER_CACHE` (`0x00041710`) through `[0x00407488]` | dropped: there is no device, and the frame reads the pool when it extracts the view |

A call before the pool exists panics, `decal pool: ...`. Tests: `render-bridge/src/decal_pool.rs`.

`scene_extract::decals` has two sources. The guest source reads the records at `0x004c152c` and the pool from guest memory. The store source reads the Rust decal store (`sim_effects::decals::Decals`) and the pool through its `Allocator`, and is the one the game draws from: `NativeDecals::build` installs it (`install_store`), reading the store as the last decal step left it (`sim_decal_build::lend`). A checkpoint revert, a full restore, a map load or a snapshot load drops that copy, and the draw shows no decals until the next step. The two make the same items; `the_store_draws_what_the_guest_draws` compares them over one arena ([decal-builder-port.md](../../sim-effects/decal-builder-port.md), "Render side").

`0x0002c370` (`points::RENDER_DECAL_MODE`, EAX the mode) is the only caller of the state wrapper `0x00043a40` and supplies `0x00044040` as the callback to `0x00163cd0`. Its seven call sites in `render_scene_passes`, for view kinds 1 and 2 only, sit in this order:

| Order | Stage in `render_scene_passes` | Decal modes called |
|---|---|---|
| 1 | layer 20 | 0 |
| 2 | `0x000335e0`, layer 7, dynamic lights | 1 |
| 3 | layer 2 | 2, 3, 4, 5, 6 |
| 4 | late passes, layer 15 | none |
| 5 | sorted transparents | none |
| 6 | first-person and player chain | none |

`0x00163cd0` invokes the callback once per entry of `[0x00547f94]`, in stored order, with the list value as the first stack argument and `0xffff` as the unused second. `0x00044040` selects the head at `[[0x004ea94c] + 4*(mode*512 + first_argument)]` and follows each record's `+0x34` link without sorting. The native path preserves both orders.

Each record is `0x40` bytes in the array at `[[0x004ea950]+0x44]`. The linked
record at `+0x38` has a frame marker at its `+8`; the handler skips duplicates
and writes `[0x004ba038]`'s low word after admitting the record. Native
replacement leaves the handler and these writes in place, replacing only the
resolved draw packets after their recording has succeeded.

### Geometry and programs

| Record field | Meaning |
|---|---|
| `+0x2a` | signed quad count; `0x00044189` passes primitive type 8 (`D3DPT_QUADLIST`, not quad strip) to `D3DDevice_DrawVertices`, so the vertex count is `4 * count` with no indices. The native expansion is the quad-list rule `[0,1,2, 0,2,3]` per quad |
| `+0x4` | geometry allocation. The byte offset is the allocation's `+8` value shifted left by `[[0x509448]+0x34]`; the guest vertex address is `([[0x509444]+0x4] | 0x80000000) + offset`, and the start vertex is `offset >> 4` |
| `+0x24` | vertex default `v10`; `v11` is zero. Any other unsupplied vertex input is a refusal |
| `+0x2c`, `+0x29` | the decal's `deca` tag datum and signed image selector. The callback reads the bitmap from the tag's `+0x8c` (`0x0004409c`). `0x000144f0` takes the selector modulo the image count and accepts only a 2D image, else the engine's default bitmap. `0x00014390` resolves the live texture header through `0x00012310`. Admission consumes the resolved stage view; an unresolved image, fallback or streaming case stays on D3D |

The attribute list at `0x0043f7b9` binds 16 bytes per vertex: a float3 position at `+0` in `v0`, and a `NORMPACKED3` dword at `+12` for semantic 3. The declaration builder at `0x0001c3b0` maps semantics to the register slots the vertex shader classification lists, and Colossus's decal program assigns semantic 3 to `v1`. Native pipelines bind the decoded field at the non-position register the declaration selects (`v1` through `v15`). Format code 16 maps through the table at `0x0035790` to `D3DVSDT 0x16`, an 11:11:10 signed normalised vector the NV2A fetches with `w = 1`; the native pass decodes it to three floats, as `gfx::repack` and the D3D translation do.

The vertex program is engine slot 3, selected at `0x00043fe8`. The table at `[[0x00485a80]+0x5c]` gives its shader datum; the resolved shader record's `+0x10` is the microcode and the signed shift of `+0x0c` by 4 its start slot. Admission consumes D3D's resolved copy of that program and its complete constants, never a fixed projection.

The program reads view constants only. Decoded from `01b_spacestation`'s `vrtx` (13 instructions), it reads these registers; the native stage takes every one from the game view's block (`frame_graph::view_inputs`, `program::GAME_VIEW_GIVEN`), and in `MapData::load` a program that reads a component outside it (a relative read based in the block) panics, named (`program::ViewGiven::check`). A game view with no fog block is a named panic.

| Register | Read as | What the view setup `0x000132d0` uploads | Our source |
|---|---|---|---|
| `c[0..3]` | `dph` rows into `oPos` | the view-projection rows (`0x00012d50`) | `ViewInputs::from_camera` |
| `c[10]` | `mul oPos.xyz` (the swizzle selects `w`, the mask drops it) | `(Ww/2 * Z, -Hh/2 * Z, 16777215, 0)` for the viewport `Ww x Hh` | `program::viewport_constants` (`model_view::view_inputs`) |
| `c[11].xyz` | `mad oPos.xyz` | `((Ww/2 + left) * Z + 0.5, (Hh/2 + top) * Z + 0.5, 0, 0)` | `program::viewport_constants` (`model_view::view_inputs`) |
| `c[12]` | `dph` | the near fog ramp (`0x00025a10`) | `frame_scene::ViewFog` |
| `c[15]` | `mul` | the fog block's copied words | `frame_scene::ViewFog` |

The block `0x00012fa0` uploads is `c[0..11]` in one `0x003f7330` call (48 dwords from index 0); `0x00025a10` uploads `c[12..17]` (upload `0x00025c75`). `Z` is 1 (`[0x004670c8]`, see [native-world.md](../world/native-world.md#what-a-world-pass-reads)). The rest of `c[4..9]` that other engine vertex shaders read is in [native-world.md](../world/native-world.md#what-a-world-pass-reads).

| Register | What `0x00025a10` puts there (`p` camera position, `f` forward, `d = p·f`) |
|---|---|
| `c[12]` | near ramp: `f / (end - start)`, `w = -(start + d) / (end - start)`, block `+0x2c`, `+0x30` |
| `c[13]` | the block's plane `+0xf4..+0x100` over `+0xb4`, `xyz` negated |
| `c[14]` | a third ramp: `f / +0xb0`, `w = -(+0x110 + d) / +0xb0` |
| `c[15]` | `clamp(-+0x108 / +0xb4, 0, 1)`, 0, `+0x28`, `+0xac` |
| `c[16]` | far ramp, block `+0x44`, `+0x48` |
| `c[17]` | `+0x40`, 0, 0, 0 |

Every divisor is at least `1e-4` (`[0x0045dbdc]`).

### Effective render state

`0x00043a40` sets RGB-only colour writes (`0x00010101`), disables alpha test,
sets `ZBIAS=0`, and then sets the following per mode. The polygon-offset
constant for modes 0 through 5 is loaded from `[0x0045e48c]`; it is not a
copied constant here. Mode 6 takes the no-offset branch. The wrapper disables
solid offset again at `0x0002c38d`.

Modes 0 to 5 test the depth and never write it. A decal lies on the
surface it marks, and the offset only lifts it in front of that surface:
if a decal wrote its offset depth, the next decal over the same ground
(overlapping scorch marks, a record's neighbouring quads) would test
against an equal depth and fight it pixel by pixel. The native material
sets both states (`decal_material::material`; tests
`decals_test_the_depth_with_the_retail_offset_and_do_not_write_it` in
`level-objects/src/decals.rs`, `a_decal_does_not_hide_the_next_one_on_the_same_ground`
in `native-render/tests/decals_gpu.rs`).

The scene draw takes counter-clockwise
culling for modes 0 through 5 and disables culling for mode 6, as
`render_bridge::pass_setup::states` does.

| Mode | Depth and polygon offset | Blend |
|---|---|---|
| 0, 1 | `ZENABLE=D3DZB_USEW`, `ZFUNC=LESSEQUAL`, `ZWRITEENABLE=0` (`0x00043b83..0x00043bad`); solid offset enabled, slope 0, constant from `[0x0045e48c]` (-200.0 in the retail XBE) | enabled, `ONE / INVSRCALPHA`, `ADD` |
| 2 | same | enabled, `DESTCOLOR / SRCCOLOR`, `ADD` |
| 3 | same | enabled, `DESTCOLOR / ZERO`, `ADD` |
| 4 | same | enabled, `MAX` (factors `ONE / ONE` do not affect `MAX`) |
| 5 | same | enabled, `ONE / INVSRCALPHA`, `ADD` |
| 6 | `ZENABLE=0` (the final `ZWRITEENABLE=1` has no effect); offset 0 | disabled explicitly |

| 7 (host) | same as 0 to 5 | enabled, `ONE / ONE`, `ADD` |

The mode's combiner block at `0x00484f68` is part of the snapshot and is translated with the vertex program, never replaced by a generic textured quad. Modes 0/1, 2/3, 4, 5 and 6 have their own
blocks, set at `0x00043d23`, `0x00043db9`, `0x00043e7d`, `0x00043f0f` and
`0x00043c88` respectively.

### Additive mode

Mode 7 is the host's: the guest has seven modes and a bucket table of seven. A `deca` of `layer` 6 (`frame_scene::decal::ADDITIVE_LAYER`) lands in the guest's bucket 6; `scene_extract::decals` labels that bucket's items mode 7 (`ADDITIVE_MODE`), so they draw in slot 7 after the guest's mode 6 (`ViewSlot::decal(7)` is `DecalsLate(7)`, `render_bridge::one_frame::game` calls modes 2 to 7). Retail `deca`s carry layers 1 to 5 only (V, [effects.md](../../../formats/tags/effects.md)), so layer 6 is empty in every retail map: retail decals draw as before, and mode 6 (opaque), which only a layer 6 `deca` could reach, is unreachable from content.

The mode is the max mode's material (`decal_material::material`: texture times diffuse) with the add op (`ONE / ONE`, `ADD`, `decal_gpu::expected_blend`), at the same depth state as modes 0 to 5. The layer-to-bucket identity (layer 6 is bucket 6) is **S**: the guest builder `0x00180d80` is not disassembled for it. Tests: `additive_is_the_host_mode_after_the_guests_seven` (`decal.rs`), `additive_blends_one_one_add_and_max_stays_max` (`decal_gpu.rs`), `additive_is_maximums_material_with_the_add_op` (`decal_material.rs`), `the_additive_layers_bucket_is_labelled_additive_and_draws_last` (`scene-extract/src/decals.rs`), `every_decal_mode_has_a_slot` (`view_slot.rs`).

**Stencil is inherited.** `0x00043a40` does not set it. Its call to `0x00016b10` reaches `0x00018900`, which can apply the previous shader implementation's restore-state list, so the effective stencil state is read from the device's ordered state at the callback. The native path draws the resolved state: its test and operations in the pipeline (off on a depth with no stencil aspect, `fog_gpu::layer_stencil`), its reference on the pass and each packet (`decal_gpu::check_state`).

The observers scope the current mode and outer-list entry. The replacement
point is the ordered `d3d::DrawAdmission` at each resolved
`D3DDevice_DrawVertices`. That snapshot
contains the exact declaration, streams, shader inputs, state, textures,
viewport and scissors. The guest callback still binds textures, writes every
duplicate marker and runs the wrapper's final solid-offset reset.

### Admission

| File | Role |
|---|---|
| `native-render/src/decal.rs` | shared mode, vertex and quad rules |
| `native-render/src/decal_gpu.rs` | translation and encoding |
| `render-bridge/src/native_decals.rs` | callback scope and tallies |
| `game-render/src/native_decals_glue.rs` | resolved-draw admission |

All eight modes, with their depth, bias and blend configurations, are implemented. The vertex program, all 192 vertex constants, all 16 attribute defaults and the live 60-word combiner (including `PSTEXTUREMODES` and the final-combiner latch) come from the resolved draw and go through the shared NV2A compiler. Records and quad lists keep their order.

The reference copy uses the original constants and guest scissors; the display copy uses the display lens or UI fit and its matching scissors. Both copies use immutable uniforms.

| Input | Rule |
|---|---|
| Stencil | the resolved device state |
| Fill, blend, colour state | supported combinations only |
| Final combiner | explicit, without fog, eye or bump inputs |
| Depth | the resolved z-perspective state selects W clipping; with W depth the fragment shader applies the live constant and slope offsets before storing or comparing W |
| Stage-0 sampler | hardware border addressing for supported preset colours; the shared NV2A shader border path for other colours or devices (it approximates linear filtering at the boundary, as in D3D) |
| Two-sided lighting | the vertex program's back colours on back faces, from the resolved front winding |
| Polygon stipple | the pushed NV2A control word when available, else the D3D state; each copy applies the resolved 32-row mask in guest pixels |
| Vertex inputs | position and the packed field, plus unsupplied `v10` and `v11` defaults; any other supplied input stays on D3D |
| Stage-0 texture | 2D, not a depth format; otherwise D3D |

Declaration refusals include the resolved layouts and bound strides.

The handoff supplies the resident stage views directly, with no custom bitmap decoder or map cache. Recording returns one range only after the draw is encoded on the required copy. Two-copy recording is transactional: partial recordings are discarded and D3D stays the owner until both are sealed, so a late refusal cannot leave the decal undrawn. The wgpu viewport is target-wide, as in D3D; the resolved clip and disjoint scissor rectangles do the clipping at each copy's scale.

### Per-record submission

The callback issues one array draw after duplicate marking and bitmap and default-register setup. The ordered admission resolves that draw once. If the native packet cannot be recorded on every participating copy, the backend uses the resolved D3D packet. The callback continues at the ordinary draw return `0x00044195` and clears its admission scope at `0x000441aa`.

The Rust store owns decal creation, the vertices' writes and retirement over the guest's blocks; the lifted allocator owns the pool's units ([Creation](#creation)). The log reports draws between completed presents with live decal pool occupancy and separately labelled process totals.

### A level's own, with no game

A process with no game draws the decals a level's structures place
(`level_objects::decals::HostDecals`, [level-view.md](../../../apps/studio/level-view.md#the-decals)).

```text
 sbsp +0xf4 placements, scnr +0x140 palette ─> where, which way, which deca
 sbsp and instanced geometry collision ──────> the surface it meets
        └─> sim_effects::decal_build ─> decal store ─> scene_extract::decals ─> DecalPass
```

| | In the game | Here |
|---|---|---|
| When | a cluster comes into play | once, every cluster of every structure |
| Room | the retail pool, which lets old decals go | as much as the level needs, 16 MB of vertices a structure at most |
| Clusters a decal reaches into | linked in each | drawn from its own cluster, as every cluster is drawn |
| The overlap rule | in the order the clusters come into play | in the clusters' own order, so another of two overlapping decals may be the one left out |

The surface is found by a walk over the collision's surfaces, not by the
engine's ray (`Solid::hit`): the first that faces the decal, or has two sides,
within a unit of its position.

## Not verified

- The per-copy decal range and invariant counters in `H2_FRAME_STATS` show actual recording and suppression. A runtime A/B still has to show actual replacement, exact depth, bias and blend, live texture identity, mixed native and D3D order, and zero unexplained invariants or pixel differences.

## Related

[native-renderer.md](../native-renderer.md), [native-particles.md](native-particles.md), [native-transparents.md](../world/native-transparents.md).
