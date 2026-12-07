# Vibey lighting: sun shadows from objects

Status: Partly built. The tile plan, cache, atlas, caster and receiver draws, the models and world receivers, and the frame graph's object-shadow stage are built and tested on invented scenes, and in VR the plan is made once from both eyes. The materials' layer-10 and layer-11 programs are not used yet. Live captures and timing are pending.
Code: `crates/engine/native-render/src/sun_tiles.rs` (plan and cache), `sun_tiles_gpu.rs` (atlas, tiles, receivers), `sun_casters.rs` (casters and receivers from the scene, world receivers), `frame_graph/shadows.rs` (the stage). Tests: `crates/engine/native-render/tests/world_layers_gpu/sun_tiles.rs`, `tests/world_layers_gpu/frame_graph.rs`, the unit tests in `sun_tiles.rs` and `sun_casters.rs`.
Switch: `H2_LIGHTING` (`retail`), listed in [switches.md](../../../runtime/switches.md).

One depth map per caster replaces retail's object-shadow masks (**Design**). The section "Sun shadows from objects" of [vibey-lighting.md](vibey-lighting.md) is the summary; this page is the design and what is built.

| Stage | Where | Code |
|---|---|---|
| Gather casters near the view (the eyes' cover in VR) | sim thread | `scene_extract::layout::nearby_casters`, `FrameScene::nearby_casters` |
| Size each tile for the cameras that draw it | render thread | `sun_casters::sight_diameter`, `frame_graph::shadows::sun_caster` |
| Place tiles in a 4096-square depth atlas | render thread | `SunTilePlanner::plan` |
| Draw changed tiles, depth only | first stage of the frame | `SunShadows::draw_tiles` |
| Multiply the scene by each tile after the view's opaque block | scene stage | `frame_graph::shadows` |

## How it works

### Casters

- **Which objects.** **R**. With an active lightmap and the shadow mode enabled, `0x000335e0` calls `0x00033400`. The gather applies the view-mode bits and `0x0003d7f0`'s object, definition, distance and fade tests. It admits up to 32 objects, then ranks them with a history and a target of four.
- **The draw.** The draw at `0x00032350` requires a root object and a valid visible hierarchy. Creature roots take a separate ground-shadow path at `0x00032ce0`, which Vibey keeps for creatures.
- **The scene's casters.** Once per game view at its open, `scene_extract::layout::nearby_casters` walks live root objects in slot order. It keeps up to 32: spheres that meet the frustum (in VR the eyes' cover, `scene_step::caster_camera`), and outside-frustum spheres whose sweep away from the light meets the view within eight world units. It checks the definition's shadow policy and uses the default or owner-checked cache sample from `0x0003dc90`. Node matrices are copied only after the sweep passes.
- **Where they live.** The casters are in `FrameScene::nearby_casters`. The frame graph's object-shadow stage (`frame_graph::shadows`) draws each one's tile and its receivers (opaque parts of the view's clusters and placements; no object, as retail projects object shadows on the environment only) before that view's first layer-7 stage, with the same atlas and W-depth test ([native-renderer.md](../native-renderer.md), "Object shadows"). Test: `the_shadow_stage_runs_for_a_view_with_casters`.

### Direction and strength

**R**. The ordinary draw resolves its lighting sample at `0x0003dc90` from a valid object lighting-cache entry or the default lighting. It normalises the vector at sample `+0x0c`. Strength is the positive scalar at sample `+0x1c` times the current object fade and the ranked entry's faded weight, and the product must clear the draw threshold. The tile uses the opposite of the normalised sample vector (towards the light, receiver `c[41]` at `0x00048f85`) and the final strength ([object chain](native-shadows.md#object-chain)).

### The map

| Property | Value |
|---|---|
| Shape | orthographic depth tile fitted to the caster's bounding sphere along the direction |
| Edge | next power of two above 1.5 times the sphere's diameter in display pixels, 128 to 2048, so a texel is never larger than a pixel on the caster |
| Atlas | one 4096-square `Depth32Float` atlas, tiles packed each frame by size. **Design**: shared with the local lights' tiles; built: the sun has its own atlas |
| Overflow | the largest class halves and `atlas_halved` counts it |
| Memory | 64 MB as 32-bit depth |

### Drawing and receiving

- **Caster draw.** **Design**: select the material's layer-10 depth writer at the LOD drawn, with the blended palette rows and its alpha test, and keep the retail shadow for a caster with a part that has no supported depth writer. Built: depth only, the caster's world-space triangles (blended, skinned) through the tile's rows under a viewport and scissor on its rectangle. The material's alpha test is: an alpha-tested material's triangles discard the fragments whose alpha fails it ([native-shadows.md](native-shadows.md#cutout-casters)); the rest of its writer is not used.
- **Receivers.** The caster itself, the instances whose spheres meet the tile's box swept along the direction, and the cluster parts that do. The frame graph's object-shadow stage takes the cluster parts only ([native-shadows.md](native-shadows.md), "The object shadows in the one frame"). **Design**: each is drawn with its material's layer-11 receiver pass, which samples a depth map and multiplies the frame (**R**: implementation 3 in [native-shadows.md](native-shadows.md)), at equal depth.
- **Coverage of that pass.** **R**. Across 165 distinct template names, 72 have a layer-10 depth writer and 69 have it and the multiplying receiver in the same LOD. Only 15 have the pair in every LOD. At the selected LOD a missing receiver uses a Vibey receiver based on the material's depth vertex path, admitted only when it reproduces the same position, normal and coverage inputs ([counts per map](../notes/vibey-lighting.md)).
- **Where.** **Design**: at retail's object-shadow point, before layer 7, so self-illumination and environment maps are added over the shadow as in retail. Built: after the view's last layer-3 to 5 stage and before its first of layer 7 or above (`frame_graph::contact::anchors`), in place of retail's masks, which the native frame does not draw.
- **Self-shadowing** (**Design**; the built stage has no object receivers) is the caster receiving its own tile. **R**. Implementation 3 writes the vertex normal dotted with hardware `c[41]` to diffuse RGB. Its six populated vertex classifications use the normal in world space, transformed by the rigid or skinning rows where needed. The shadow setup at `0x00048f85` supplies the direction towards the light. The pixel combiner interpolates between unity and the depth comparison using that vertex colour. A triangle whose three vertex terms clamp to zero keeps destination RGB, and at a terminator the interpolated gate can be fractional. The alpha-only receivers have a different gate ([program evidence](../notes/vibey-lighting.md)).
- **Not done.** The first-person model neither casts into tiles nor receives them; it has its own projection.

## Built

### The models and the world receivers

| What | Built by | Offered as | Read by |
|---|---|---|---|
| Caster models | `crates/extensions/game-render/src/native_objects_glue.rs` (`CasterSet`), default variant via `model_load::default_model` (the rules `load_object_model` uses: one section per region, highest LOD, a run-time permutation refused) | `sun_casters::set_models` for the map's epoch | `sun_casters::models_for`, for a scene of that epoch only, keyed by object definition |
| World receivers | `crates/extensions/game-render/src/native_world_glue.rs` (`load_ready`, building `sun_casters::SunWorld`): every opaque part of the BSP, placed, before the native layer-3 filter | `sun_casters::set_world` for the map's epoch | `sun_casters::world_for` (`WorldReceivers::current`) while the BSP it was loaded for is the guest's |

Retail never reads either. A BSP switch withdraws the world until the next one loads. A part's mesh is built at its first ask and kept; the frame graph uploads it once per device and drops the upload when its world is gone.

`WorldReceivers::shadow_parts` gives the structure parts of the view's clusters that a tile's box meets; no object receives, the caster included (`only_the_structure_receives_an_object_shadow`, `frame_graph/shadows.rs`). A scene with no caster models or no world for its map plans no stage. Tests: `world_entries_receive_from_the_loaded_structure` and `world_receivers_serve_only_their_maps_current_bsp` (`sun_casters.rs`), `a_box_shadows_the_structure_it_stands_on` (`tests/world_layers_gpu/sun_tiles.rs`).

### The plan and the cache

`SunTilePlanner::plan` takes each caster's sphere, screen diameter (`sight_diameter`: the largest among the cameras it stands in front of, the smallest when it is behind them all), direction towards the light, strength and a hash of its blended rows (`rows_hash`). It sorts the tiles largest first, then by caster, and places them along a Morton curve of 128-texel cells, so they never overlap and the same casters get the same rectangles each frame. While their area exceeds the atlas, every tile of the largest class halves (`atlas_halved`). A caster with no usable sphere, direction or strength, or with no room at 128, is refused and counted (`SunWork::refused`); it draws no shadow.

The atlas persists. A tile is cleared and redrawn only when its rows hash, direction, rectangle or bounding sphere changed (`sun_tiles_redrawn`). `SunShadows::draw_tiles` refuses a redraw whose caster mesh is missing and forgets the atlas's contents, so the next frame draws every tile.

### The receiver program

The receiver is Vibey's own program, the fallback for a material with no layer-11 receiver. Its vertex gate is the world normal dotted with the direction towards the light, clamped to `[0, 1]`. The pixel term is `1 - gate * strength * (1 - lit)`, with `lit` the Sharp comparison ([the edge](vibey-lighting.md#the-edge)) kept inside the tile's rectangle. It multiplies the frame's RGB and does not write alpha, and a triangle whose three gates are zero multiplies by exactly one.

The lookup is offset 1.5 texels along the normal with one texel of depth bias, so a caster does not shade its own lit faces. Receivers draw with `LessEqual` and no depth write over the frame's depth, through the same invariant vertex transform that laid it, once for each tile whose box they meet.

### The frame graph's stage

`frame_graph::shadows::plan` gives each game view with a caster above retail's 0.09 one object-shadow stage before its first layer-7 stage, in the Retail and Vibey lightings, and under Dynamic on a level with no sun at all, no bundle and none in its sky (`sun_world::cascades_live` is false: the sky term and these tiles draw); while the Dynamic cascades draw they carry the casters. Shadows Off plans none.

- The view's first stage to record prepares the frame: fits each caster with a loaded model and posed nodes to its skinned mesh's sphere, sizes and places its tile, then skins and uploads only the meshes of the tiles that changed and draws them. Each view's stage then multiplies the scene's colour by its receivers against their tiles.
- Receivers write the guest's W-buffer depth for their view depth (full scale, `1 / far`, floored), less `RECEIVER_DEPTH_BIAS` (0.005 world units) towards the eye, and test it `LessEqual` against the guest's depth, under the walk's own view-projection.
- Each device keeps its atlas and planner (`shadows_for`), and each its structure uploads (`world_mesh`).
- A two-eye draw ([vibey-lighting.md](vibey-lighting.md), "VR: two eyes") sizes the tiles for both eyes and keeps the prepared frame in one slot per draw (`shared_prepared`, keyed by `immersive::WalkEyes::draw` and the scene): the first eye's walk plans, skins, uploads and draws the tiles; the second eye and a scope's ring reuse them and draw only their receivers.

Tests: `a_view_with_casters_gets_the_shadow_stage_after_its_last_opaque_stage`, `a_caster_seen_only_by_the_right_eye_gets_a_tile_sized_by_that_eye`, `the_walks_of_a_two_eye_draw_share_one_plan` (`frame_graph/shadows.rs`), `the_shadow_stage_runs_for_a_view_with_casters` (`tests/world_layers_gpu/frame_graph.rs`).

### Counters

`Stage::sun_work` hands each record's work to the walk (`VibeyCounts::add_sun`), which `render.frame` and `render.stats` show under `vibey` in a Vibey frame: caster draws are the `vibey.sun_tiles` pass, receiver draws the `vibey.sun` pass; `sun_tiles`, `sun_tiles_redrawn` and `atlas_halved` are the plan's (once, on the first view); `sun_tiles_offscreen` counts the tiled casters with receivers whose sphere is outside every camera's frustum. In a two-eye draw the report is the second eye's walk, so its `vibey.sun_tiles` draws are 0.

## Not verified

- An outdoor gameplay tick shows a shadow around every caster, in both eyes in VR ("VR: two eyes" in [vibey-lighting.md](vibey-lighting.md), the live check).
- GPU ms with 8, 16 and 32 casters (`sim.spawn`) at 1x and 4x, and `sun_tiles_redrawn` at 60 fps.
- The L8 live check: with the caster behind the head, `render.stats` `display_frame.vibey.sun_tiles_offscreen` above 0 and `vibey.sun` draws. Lab sim-thread frame-step increase under 0.1 ms.
- That retail's layer-11 receiver gives an acceptable terminator when a caster receives its own tile. Vibey's own receiver is checked on an invented L-shaped caster only (`an_l_shaped_caster_shadows_itself`).

## Related

[vibey-lighting.md](vibey-lighting.md), [native-shadows.md](native-shadows.md),
[framescene.md](../../frame-scene/frame-scene.md), [notes/vibey-lighting.md](../notes/vibey-lighting.md).
