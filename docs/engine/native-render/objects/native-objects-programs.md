# Native objects: shading, lighting and programs

Status: Built. How the native object pass reproduces the game's own vertex programs, pixel shaders, lighting inputs, render state and streams. Part of stage 2 ([native-objects.md](native-objects.md)).
Code: `crates/engine/native-render/src/{object_program,object_program_gpu,object_state,object_streams,object_lighting,object_nodes}.rs`, `crates/engine/render-bridge/src/native_objects.rs`, `crates/extensions/game-render/src/native_objects_glue.rs`. Tests: `crates/engine/native-render/tests/object_lighting_differential.rs`, `crates/engine/render-bridge/tests/native_objects.rs`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

| Constant block | Source | Where it lands |
|---|---|---|
| `c[0..18]` | the view's | vertex block |
| `c[18 + i]` | the implementation's constants, lighting bindings put in from the port | vertex block |
| `c[21..25]`, bump matrices | the structure's parameter block ([native-objects-fade.md](native-objects-fade.md)) | vertex block, stages 1 to 3 |
| `c[50..]` | the node rows | vertex block |
| `c[170..173]` | the decompression | vertex block |
| combiner constants | lighting vectors and scalars, packed per object | pixel block |

## Shading

Opaque parts are drawn with the game's own vertex program and pixel shader (see "Object programs"). `model_gpu::GpuModels` and `models.wgsl` draw the base map times a fixed ambient plus one directional term (`ambient + diffuse · max(n·l, 0)`); only the theater viewer uses that pass (`crates/extensions/game-theater/src/theater/host_view.rs`). The sorted handler submits transparent parts (kind 4) at its indexed emitter ([native-transparents.md](../world/native-transparents.md)).

Base maps go through the world's stage decoder (`StageDecoder`, one per map's model worker). A palettized one (P8, P8 bump) is expanded through the device palette bound when the map's first object was asked for, at the stage its material binds it (the first layer-3 implementation that names the bitmap; stage 0 otherwise), as the D3D path samples it. The objects draw only while the palettes the expansions used stay bound (checked at each layer-3 view); a stage without a full palette refuses the material.

## Object lighting

A fixed ambient and directional term is not the game's lighting, so a material that reads the object's lighting is drawn only with the game's own inputs. `native_render::object_lighting` has the table (Code, `h2 disasm`).

- **The constants.** The object geometry draw `0x0004d0b0` calls `0x0004d9c0`, which hands the render record's lighting pointer (`+0x10`, cache record `+0x44`) to `0x0001bd50`. That makes it the current lighting `[0x00485a58]` and marks the engine inputs that read it dirty.
  The shader draw then evaluates the implementation's dirty inputs (`0x0001ae70`: scalars at `0x000336f0`, vectors at `0x00033980`). `0x00019be0` writes each of the implementation's engine vertex constants (implementation `+0x124`, records of the pass's `+0x38`: register bits 0..3, bank bit 4, mode bits 5..9, input byte 3) into bank 1, uploaded as hardware `c[18 + i]` by `0x00018e80` (bank 0 is the vertex attribute defaults, `0x00018d70`).
  So the lit vertex programs read their lighting from `c[18 + i]`, the registers their implementation names, computed from vector inputs 3, 4, 14..17, 21..24, 35, 40 and 42..45 and scalars 23 and 37.
- **The live sun.** With the Lighting row's `dynamic` value, a base layer-3 pass that reads the lighting scales its diffuse by the sun's cascade shadow over the record's direct share, in `PixelUniforms::eye[3]` (`sun_world::direct_share`, `PixelOptions::sun_receive`). The record's `+0x10` and `+0x30` colours are read as ambient and direct light, which the lit vertex programs' use of them has not confirmed. For an ordinary record the receiver applies the live strength and boost ([dynamic-lighting.md](../lighting/dynamic-lighting.md)).
- **Level probes.** When a level supplies its own object probes without a native lightmap group, `records::unplaced_class` selects class 2 for an owned lighting record. Class 3 may name the same vertex shader while binding none of the lighting inputs.
- **Time of day.** Under Dynamic, `surface_fog::scene_scale` gives a translated body with an authored lighting record the level's mean sky change under [camera atmosphere](native-objects.md), otherwise the sky change of the [first person](native-objects-first-person.md). The display transfer applies it in linear light to the lit base and bitmap cube reflections, including a separate layer 8. Authored daylight, unlit or emissive passes, auxiliary projections and normalisation cubes alone keep their original values. A live fit replaces the scale on the draws that receive it.
- **Camera fog.** The last atmosphere row carries the sky tint minus white. The vertex program applies it only to surface extinction, preserving the camera’s inscattered light.
- **Opening delivery.** The frame snapshots the aircraft's salted handle, map generation and progress. Matching opaque layer 3 parts carry the progress after the atmosphere block. The lattice follows decompressed model coordinates before skinning. The surface fills over the approach and the first second of hover. Auxiliary projections, blended passes and later flights keep their ordinary materials.
- **Reflective glass.** Sorted layer 15 takes the sky change on a material's bitmap cube. The transfer preserves coverage and leaves the sorted handler's fog alone. A material that samples a view or scene copy keeps the lighting in that image.
- **Live object fit.** A level can supply `LevelObjectLight::live_objects` after the world publishes the view’s sun. `ObjectsPass::live_objects` uses the displayed bounds. `LitObjects::draws_with_view` samples once per run of a body and `object_program::bind_live_light` updates only its light colours, directions and derived inputs in the upload blocks. A negative `eye[3]` carries the magnitude of the fitted direct share. The key already includes strength, so `xps_sun_receive` applies only visibility using the cosine toward the casting light. Auxiliary projections, structure streams, sky and later layers keep their own lighting.
- **The implementation.** The build `0x0004cbf0` picks which of the pass's implementations an object draws from its lighting: 0 when the byte `+0x76` is not `0xff`, 1 when it is, 2 for a shader flag. On 03a the object passes' programs are the `lightmap_dynamic*` and `sh_dynamic` vertex shaders (`h2 tags 03a_oldmombasa vrtx`).
- **The transform.** `0x0004d830` uploads a single-node object's matrix (record `+0x1c`) as three registers at hardware `c[50]`.
- **The port.** `object_lighting::vector_input` and `scalar_input` give every lighting input.
  Vector 40 (all three components) and scalar 37 are `object_lighting::root_value` (`0x00033670`): the object whose handle is the lighting's `+0` (`0x000badc0`, mask -1: index below the array's count, salt non-zero and equal), walked up its parents (`+0x14`) while its byte `+0xaa` is set, the elements read straight from `[0x004e0300] + 0x44` at a stride of 12. The value is the root's `+0x2b0` clamped to 0..1, or 0 when a handle does not resolve. Both read `[[0x00485a58]]` unchecked, so without a lighting they are not given. The value is taken with the lighting's words at hook time.
  `tests/object_lighting_differential.rs` checks every input bit for bit (NaN for NaN) against the lifted `0x00033980` and `0x000336f0` on seeded states, 40 and 37 over a seeded object array of parents, salts and empty elements.
  The hook copies each drawn object's `0x78` lighting bytes and the inputs' defaults into its `ObjectFrame` (`objects::object_lighting`: body `+0xcc`, the record still its own), so the pass has the frame's values whatever the cache does next.

A level can register extra points through `engine::render::level_light::register_footprint`.
The record refresh asks only when a stationary object needs a fresh held sample.
On a converted Halo 1 level, scenery adds four downward rays around the centre ray.

Each goes through the same collision, lightmap and bundle lookup.
The sample averages the valid texels and base colours and normalises the sum of incident directions.
`render.object` exposes the rays under `lighting.ray.rays`.

The lightmap is sampled for objects alone: one point under the object, plus a level's registered footprint (`0x0003dfe0`, `engine::render::object_lighting::refresh`; `sim_lightmap::object` in the object light pass, `render_bridge` `native_scene_lists/setup/light_pass.rs`). Ground built on the level samples none.

The default sample is one point under the object (`0x0003dfe0`, `engine::render::object_lighting::refresh`). Where a custom map's bundle draws and the Lightmaps row is Rebaked, that sample's light colour is the bundle's `ambient` and first sun at the same page texel (`engine::sim_lightmap::bundle`, `relight::ObjectLight`; [gpu-lightmaps.md](../lighting/gpu-lightmaps.md), "What layer 3 draws"); the tick's samples stay the page's. The query holds a slim copy of mip 0 (ambient and the sun's share per texel), not the bundle, which is freed once the world's light is installed.

Under Lighting Dynamic the Lightmaps row is Retail (`RenderOptions::set_lighting`), so the query does not answer and an object's record is retail's. The record's sample state carries the query's variant (`PageLight::variant`, 0).

A level that lights its objects itself answers the level-light seam (`engine::render::level_light`, [multi-game.md](../../../dev/multi-game.md), "Seams"):

| Step | What |
|---|---|
| Ask | the refresh, with the body's bounding sphere (`+0x30`, `+0x3c`) |
| Write | `light::write_level` supplies the ambient and both lights. The shadow follows the primary direction at strength 1 for caster admission. A record with no sample is lit too. |
| Who answers | `h3-render` on a Halo 3 level, from its probes ([materials.md](../../../games/h3/materials.md), "Halo 2 and Halo 1 objects"); on any level `game-render`'s `built_light::BuiltGround`, for an object whose nearest ground within 2 wu under its sphere is a live terrain patch or instance: the sky it sees as ambient and a light from above, the sun where nothing stands between as primary, from the rays built ground is lit by ([terrain-patches.md](../../sim-collision/terrain-patches.md), "Draw"). The first source that answers lights the object; elsewhere the record is retail's |
| Seen in | `render.object`: `arm` `level`, `level_source` the source's name, for a source that claims the level. `BuiltGround` claims none, so an object it lights reads `arm` `default` with the built light in `ambient` and `primary_colour` |

## Live instances

On generated Incursion ground, native objects take the same indirect
light as a vertical terrain face. The lower hemisphere includes light
bouncing off the ground. The secondary light supplies only the remaining
contrast with the sky. The planned sky fit applies in both the
main view and its reflection, without tracing the same rays again.

On alpha-tested detail passes without a bump map, the vertex program
can write only UV into T2 while the pixel program uses its blue channel
to scale ambient light. For a fitted light record, `missing_ambient_weight`
recognizes the expand and double operations and supplies 0.75 so the
ambient multiplier is one. An authored Z, ordinary light record or
different combiner keeps its own inputs.

The convex solids an editor puts in the level without a map build (`world.instance.set`, [agent-api-edit.md](../../../extensions/agent/agent-api-edit.md), "Live instances") draw in the opaque world pass. `game::instance_draw::frame` runs once a frame from the native world's `begin_frame`: it builds one model per light model (`native_render::instance_models::build`: each face a fan of its ring, one part per material, vertices in world space, one identity node) when the instances' change count moves, and publishes the groups (`bodies::publish_instances`). `WorldPass` submits each group alongside the BSP packets in the same colour and depth pass with `GpuModels`, keeping a group's upload per device until its change count moves.

`quick` is built ground: its vertices take the sun and the sky at their baked shares ("Terrain patches", `built_light`); `draft` is flat. A `quick` vertex with no light of its own would take the group's `Lighting`: the world's sun (`glamour::sun`), the ambient of the level's objects and the model path's diffuse. That ambient is the first lit object's lighting record's `+0x10` colour (`instance_models::ambient_of`, noted by `native_objects_glue::frame` each frame: `note_ambient`), the model path's default (`Lighting::DEFAULT`) until an object has been lit; a black record is not one.

The game resolves each starter material through `content/blockout/materials.yaml` (`blockout_build::Starter`). It reads the shader from the running map first, then the set's disc map. Both reads use `instance_draw::picture_from` (`picture_index` over `load::shader_bitmaps`, then `decode_first`). The texture repeats every 2.56 world units along the face's dominant axes (`instance_models::uv`).

On Incursion the BSP worker loads the human wall panel and all Forerunner starter materials except glass (`native_world_glue::load_ready`, `instance_draw::preload_incursion`). It opens each donor map once and hands the pictures off with the world.

Only live Incursion instances using `starter/human_wall` take olive field paint. The load worker keeps the original `nm_panel_bluegrey` image for terrain. For panels, `instance_draw::field_paint` replaces its hue with `#5B5F45`, preserving panel joints and stains through the source brightness. Bare metal, trim, concrete, floors, direct shader paths and other maps keep their original bindings.

The game holds Incursion's live bodies until it has a current world to draw. At that world's first frame boundary, instances and terrain receive the same image revision. A swap keeps the old world's bindings until the replacement draws.

Other materials load on first use, one thread per material. Workers queue results for the next frame boundary. A BSP preload takes priority over queued results for its slots and supersedes outstanding requests. A late result cannot replace the preloaded image or advance the revision.

The live geometry pipeline draws one picture a material: the structure's own programs are the translated guest passes and need a guest record an instance does not have, so a shader's other maps are not drawn, and `dev` (the ruler) and a shader no map holds draw white. The picture is the shader's base map (the first bitmap `load::is_base_map_name` takes). A `detail_blend` template's base map is a tint and blend mask laid over the whole level by the structure's own texture coordinates (Coagulation's ground), which a face tiled by world position cannot place, so there the picture is the first detail map after it (the next bitmap that is no default, bump or fade map), times twice the base map's mean colour, as the level's pass draws detail times base times two (`instance_draw::tinted`; tests `a_detail_blend_shader_draws_its_first_detail_and_any_other_its_base_map`, `a_detail_is_tinted_by_twice_its_base_maps_mean_colour`).

A model can carry a light a vertex (`bodies::ModelLight`, four bytes a vertex: its share of the sky, its share of the sun, the formation byte (zero by default) and alpha 1; `GpuModels::set_vertex_light`, the pipeline's second vertex buffer; a model with none binds zeros). Under a built light (`GpuModels::built`, `model_gpu::BuiltLight`: the open sky's upper and lower colours, the bounce and the sun, in the lightmap page's units) such a vertex draws `picture x e x 2` with `e = (mix(ground, upper, 0.5 + 0.5 n.z) + bounce x max(0.5 - 0.5 n.z, 0)) x sky share + sun x max(n.l, 0) x sun share`, the arithmetic of Lighting Dynamic's cluster stage ([dynamic-cluster-light.md](../lighting/dynamic-cluster-light.md)); `model_gpu::lit` is the same on the CPU, for tests. Any other vertex takes the frame's ambient and directional term.

Where the built light says `receive` and the device has the sun's resources, the terrain patches and `quick` instances use a second pipeline. Its shader reads the sun block's tint, strength and exposure (`model_gpu::receive_source`, `live_sun` and `live_expose` over `shaders::psh::sun_receive_wgsl`, group 3). The moving map's visibility blends directly into the baked sun share over the outer fifth of its width and camera-relative depth. The static map can shade that result further.

### Incursion passage formation

In a local Incursion run, `game_render::instance_draw::formation` tracks `live.N.ground.cx.cy` IDs by map generation. Adding a single unseen destination (1 through 4) to its visible predecessor releases dust once at the separating gate. The first snapshot, the canyon, batch restores, gate removals, repeated IDs and texture or lighting changes cannot start it. Removing either place cancels the effect.

`instance_models::Built::vertices` keeps each solid's range in the combined quick model. On a vertex light upload, `bodies::Formation::tagged` puts a channel in the blue byte of the upload copy. The shared bake keeps its original values.

Only the outgoing gate's three removable webs (`live.P.web.0:0` through `live.P.web.2:0`) and the upper jambs of `live.P.cut.7:0` receive dust. The jambs sit eight world units before the join. Terrain supplies the trigger and keeps its usual shading.

`models.wgsl` darkens two small pockets under the arch and catches the existing light on falling grains. Two uniform rows hold the fixed jamb positions and remaining lifetimes. The dust fades out within 0.6 seconds, when the shader bypasses the effect entirely.

The dust keeps opaque coverage and the same depth. It changes no mesh, collision, shadow map or terrain reveal.

#### Opening survey

The first valley has a separate visual clock. Within 24 units along
the road from the pad, `instance_draw::formation::Tracker` starts a single
5.5-second wireframe preview. The player can move immediately.

While private play awaits the Director's first terrain, a cached grid
feeds the same shader. It adds no collision, light bake or terrain sections.
Slot zero takes over the phase with at least two seconds left to settle.
Editor and lab hosts retain an empty starter until they supply ground.

A restored multi-place route skips the preview. Streaming a destination interrupts
it, and returning to the pad or respawning cannot replay it.

`models.wgsl` bends the distant lattice into shifting foothills and
ridges around a meandering channel and lake. The channel is a visual
guide during the survey. It has no water volume. The ground within ten
units of the camera retains its installed height.

In the last 1.85 seconds
the lattice settles onto the published terrain before the light panels
spread radially from the pad at 94 world units per second. The last trace
cools by ten seconds from launch. Physics, navigation and the Director
use the published geometry throughout.

`launch_run` stores the negative preview duration in `shape.x`. The
front starts at that duration times speed and reaches zero at the pad.
The shader reads radius from world XY, so equal-sized patches share a
single tag array. Later destinations use positive wire distances and
the arrival keys below.

#### Paint-in

The gallery hood and temple recess use the installed cool light bitmap.
Surface channel 12 keeps its diffuse multiplier at least (0.82, 0.96, 1)
inside a shadow. Only quick-lit Incursion fixture faces carry the channel.

Each emissive hull supplies a downlight below its lower face. The four
nearest strips within 64 units cast cool pools up to seven units across
the ground and walls. A crew member samples the same pool with a
line-of-sight test against the structural hulls.

Surface spill uses
range, cone and facing only. The sky and ground fill follow the outdoor
record with cool skylight and a warmer bounce from below.

When a destination arrives, `formation` shows wire at the join. The fill begins
when the first web (`live.P.web.N:0`) is gone and the player or their vehicle
comes within 18 world units along the road.

Without a local player the first cut starts the fill.
A first observation more than four units beyond
the join draws the road whole. Only the newest destination paints.

```mermaid
flowchart LR
  A[destination arrives] -->|wire at join| B[waiting]
  B -->|road open and player approaching| C[fill runs]
  C -->|front past span + band + 1.5 s| D[drawn whole]
  A -.->|restore, reload, place removed| D
```

The order (`instance_draw::formation::order`) is a geodesic over the pieces' boxes:

| Step | Rule |
|---|---|
| Start | The join's line (x = 224 + 256 x opening, y = 0) at the height of the ground there |
| Spread | Dijkstra over boxes within 0.6 units of each other. A step costs the distance from the piece's entry to the nearest point of the next box, which becomes its entry |
| Jump | A piece that touches nothing on the way costs 1.75 x its distance + 6, so a roof fills from its walls |
| Vertex | Least of entry distance plus distance from the entry, over its piece and each touching box that holds it, so patches agree along a seam |

Each piece's vertices carry two bytes in the light stream (`bodies::RevealKeys`, `Formation::tagged`). The blue byte keeps the channel in its low four bits, sets `REVEAL_TAG` (16) and holds the corner class in bits 5 and 6. Alpha keeps its high bit and holds the key, the square root of the arrival's share of the span in 128 steps. A vertex with no light of its own is not tagged and draws whole. `models.wgsl` decodes both in the vertex shader and hands the channel on flat.

The corner classes (first, second, last, other corner of a face's fan) give three outline functions, so `min` is zero on the polygon's edges and not on its diagonals. Ground uses a two-unit lattice instead.

| Fragment, by `lead` = front - arrival + noise | Draws |
|---|---|
| Below -ahead | Terrain only |
| -ahead to 0 | Faint cyan wire on the outlines, flickering in |
| 0 to band | Faceted hard-light panels, screen-door translucent at the fill, with a white-hot leading edge, a rising scan line and bright seams |
| Above band | The material with an edge trace and glow that cool over about 1.5 seconds |

Ground keeps its collision height and opaque coverage beneath the wire and panels. The noise is value noise from the world position and a seed from the pieces' ids, so the same plan paints the same way.

`Run` sets the timing from the span. The front crosses in `clamp(span / 60, 2.5, 4.5)` seconds, the wire leads by `0.45 x speed` (6 to 40 units) and the band is `0.25 x speed` (4 to 24 units).

The front follows the host clock since the approach, so a slow frame skips ahead and a frame after the end draws whole. Two uniform rows carry the front, span, speed and seed, then the shape. With the span zero the shader skips the effect.

The tags change only the upload copy of the light stream. `formation` folds a stamp into the tagged lights' change count, so the device uploads the stream again when the paint-in starts and ends. Models, bodies, the agent's sets and collision are unchanged (test `the_paint_changes_only_light_tags_and_rows_never_a_piece_or_its_collision`).

Once underway the fill follows the monotonic host clock, even if the player turns back. The renderer reads the instances, formation preview and terrain in one region snapshot. A slow frame can skip an intermediate revision. The effect can expire while paused and lighting can finish later.

#### Fold site batches

Fold uses the same keyed light stream and shader for the site chosen by the Director. `game::agent_methods::incursion::ford::reveal` parses the site's convex pieces from `content/incursion/fold` and resolves their surface roles to the Cascade map's Delta Temple stone and tower shaders. The entrance coordinates seed the order of growth.

`agent::hot::instances::formation` keeps a preview separate from the solid set. `game_render::instance_draw::formation::batch` draws its wire outlines while the base pictures load. Once all pictures are bound, the material spreads over 120 simulation ticks. The renderer acknowledges the fully textured model when it prepares the frame's instance groups, before display.

The host waits until no unit, vehicle or crate overlaps the new hulls. It then publishes all of their planes together and wakes nearby objects. A superseded or timed-out preview contributes no collision.

Committed pieces persist on return visits and leave with the map's instance set. The static BSP and its navigation stay unchanged.

## Terrain patches

Each live terrain patch (`world.patch.*`, [agent-api-edit.md](../../../extensions/agent/agent-api-edit.md), "Live terrain patches") supplies one independently resident section. `game_render::instance_draw::frame_with_preload` takes one `agent::hot::region::snapshot`. `terrain_draw::frame` builds the terrain group from that snapshot. `bodies::publish_instances` publishes the groups together.

`level_world::encoded_world` submits terrain once in the opaque world pass alongside the starter BSP. The starter BSP, its cluster tables and its visibility data stay resident.

The renderer and collision share `Grid::section()` ([terrain-patches.md](../../sim-collision/terrain-patches.md)). The section supplies the 4,225 sample positions, two upward triangles per solid cell and tight bounds over the referenced vertices. A section made entirely of holes has no draw.

`terrain_draw::blend` normalizes each solid cell's paint before averaging the cells that touch each vertex. Matching heights and material names let neighbouring sections share the same edge and corner weights even when palette orders differ. Zero paint selects the first layer. Holes contribute nothing.

The rigid mesh's node weights carry four normalized shares. `BodyModel::terrain_layers` keeps the texture IDs in palette order, including layers that never dominate a cell. In one draw, `models.wgsl::ground_blend` interpolates the shares and samples only contributing layers before lighting.

Interpolated linearly, those shares would draw every material edge as a soft ramp stair-stepped along the 0.5 wu grid. `ground_edges` breaks the edges up instead. Inside a transition each contributing layer bids its share plus two octaves of world-space value noise (its own per layer), its texture's brightness as relief, and a lift for the two rock layers on sloping ground. Layers bidding within `EDGE_WIDTH` of the highest share the fragment. Fully painted ground is unchanged, and every input agrees on both sides of a patch seam. `model_gpu::ground_edges` is the CPU copy the tests read (`terrain_edges_*`), and the constants must match the shader's.

Each view tests the same section tree as collision against its frustum. The first visible leaf admits the section, then material boxes cull individual draws. A rising section translates both tests by its reveal offset.

Normals use central differences across matching patch edges. Where a neighbour is missing or at a different height, the patch uses its own one-sided slope.

The terrain group sets `terrain_frequency` to one repeat per 2.56 world units. On steep slopes `models.wgsl` blends the top view with two side views by the surface normal. All three projections use the mesh coordinates so a patch keeps its texture while rising. The group uses the instances' pictures (`instance_draw::request`, `image_of`) with no depth offset.

Incursion grass and rock use a triangular grid in mesh coordinates on each projection. Each grid point rotates, scales and offsets the installed texture. Squared barycentric weights blend the three samples and share the same two views along each edge, including across patch boundaries.

`instance_draw::natural_surface` selects varied tiling per terrain layer via a bit mask in the highlight's red byte. Quick-lit cliff hulls, including `blood_cliffs`, select it via channel 11. The two cliff projections and hull face UVs use 43 percent of the ground frequency and limit rotation to 12 degrees either way to preserve bedding. On the steep sides of Incursion terrain the blue byte selects separate bends in the rock and cliff layers by material name, leaving paving and top surfaces unchanged.

For Incursion rock solids, `instance_draw::bind_sandstone` binds the installed sandstone detail to `blood_cliffs` and `coag_rocks` in the second texture slot. The grain repeats twelve times per nominal cliff tile and modulates the base colour at twice the sampled value. Its contribution fades between 5 and 22 world units. A missing detail leaves the original colour intact.

On generated terrain, the upper four bits of the same red byte select the beach sand layer by material. Its horizontal projection blends in a finer sample of the same tinted sand, fading out from 2.5 to 12 world units. The blend leaves the terrain paint and the rock projections intact.

The green byte carries the active bank's water elevation in eighths of a world unit plus 128. Zero means dry. The shader darkens sand near that height in proportion to its weight and lets the grain break up the damp edge. It uses the mesh elevation during the reveal, so the band stays attached as the beach rises.

`model_gpu::GpuModels` shares each terrain material's texture and sampler binding across patches in the group. Models and terrain use the source mip chain, including the tint on every level of a detail map. Each projection filters between levels using its own screen-space gradients. The side views take their gradients before the slope branch so adjacent pixels can use different projections.

Built ground is lit by the sun and the sky at each vertex's baked shares (`game::built_light`, [terrain-patches.md](../../sim-collision/terrain-patches.md), "Draw"). `instance_draw::frame` hands every patch's model and the `quick` instances' model to `built_light::frame`, which answers a light a vertex for each (the last bake, or open until one lands) and asks the "built-light" thread for the bakes a change reaches. The group carries them as `InstanceGroup::lights` and the frame's sky and sun as `InstanceGroup::built` (`built_light::sky`), its direction the light that casts (`built_light::to_light`). `world.patches` and `world.instances` report each through `Consumers::set_lights`.

`terrain_draw::Meshes` keeps a section while its grid, border normals, material weights, names and bound pictures match. Material slots stay stable across insertions and removals. Each device has one terrain stream independent of the order of the instance groups. Triangle counts may change independently.

`frame_graph::bodies::sections` uploads new and replaced sections while their predecessors still hold the shared material bindings. After native GPU validation, it retires missing sections and compacts geometry, material boxes and light handles together. A validation refusal keeps the preceding draw until a new revision arrives. Collision publication is independent of GPU validation.

A new light bake updates only its vertex light buffer. A `reveal` under 1 lowers the body by the patch's height range plus half a world unit times the missing share, without rebuilding the mesh. Under Lighting Dynamic the section casts into and reads the live sun's maps.

Coastal cliff faces below exposed edges also occlude the sun flare. `built_light::Current` tests the visible triangles at their drawn height and drops them when the patch retires. These faces extend the view beyond the playable ground and have no collision.

`world.region.status` reports the last snapshot published by the renderer under `frame` and the last prepared native world view under `gpu`. The latter is null before preparation, when the view’s revision is stale or when there is no drawable terrain. `revision` combines the mesh and picture revisions.

`resident`, `uploaded`, `retained` and `retired` count sections at the last revision change. `visible` and `triangles` count sections and triangles after culling for the latest view. These counts describe render preparation and do not certify display presentation.


## Object programs

```mermaid
flowchart LR
  M[map worker: compile base and scene-layer passes per material] --> R[resident plan]
  R --> W[scene walk or sorted emitter]
  W --> P[Host::draw: plan_view, every item]
  P --> Q{all items plannable and reserved on every copy?}
  Q -- yes --> A[ItemMasks::apply, commit, LitObjects::encode]
  Q -- no --> G[guest draws]
```

The map worker compiles each material's base and scene-layer passes independently. Models with only overlay or sorted passes can supply those draws. For a shader substituted by a render record, the worker compiles its layers 18, 19 and 21 over the model's drawn parts.

The layer lookup uses the shader, section and part selected by the record. Its base-layer coverage and display-only section list still require matching base passes.

A transparent-only model needs no base program. Its layer-15 draw uses the shader bindings and index range at the sorted emitter. A model made only of part kinds 0 and 5 has no drawable range. Both definitions can finish loading with an empty base-part list.

Sorted object entries resolve their resident model part by render record, part and shader and submit through the existing object program draws in the transparent slot.

### Layer inputs

An unbound direct read of `c[18]` (`ObjectPass::inherits_c18`) inherits the hardware register in every layer: `0x00018e80` uploads only bank 1's dirty rows, so the register holds what the last pass that wrote the row left, whichever layer drew it. The objects glue reads the row at the view's entry, together with row 0 and its dirty bit in shader material bank 1 (`entry_states`). Layers 1 and 17 bind it for every pass; the other layers for a pass that reads it unset (`binds_material_c18`). A pass in layer 1 or 17 that writes the row takes the lanes its material writes (`vertex_constants`, `written`) from the planned block and the rest from the bank's row, as `0x00018e80` uploads the whole bank row, replacing any pending upload.

After any pass that writes it the bank and the hardware are that row, clean (`MaterialConstant18::after`), which `one_frame` carries to the draws after it (`LitObjects::c18_after`). The plan carries it in retail's order (`render_scene_passes`, `0x0002bcd0`): layer 1, layer 3's parts, then layers 5, 8, 20, 7, 2 and 17 (`plan::layer_order`). The first person carries its layer-3 parts' row into the layers after its layer 1 the same way. The structure's passes and the decals drawn between those layers are not in the chain.

A direct read of `c[20]` the material does not declare (`ObjectPass::inherits_c20`) takes the bank's register 2 (`SETUP_CONTEXT + 0x1650`), read at the same entry (`MaterialConstant18::with_row20`): uploaded or pending, it is what hardware holds at the draw. A pass that declares `c[20]` replaces its written lanes in that row (`after`). Every layer takes the `c[20]` row (`MaterialConstant18::apply_c20`), not only 1 and 17, and so do layer 3's opaque parts (`PartInputs::row20`, carried from part to part with the `c[18]` row; `lightmap_dynamic_tex_detail` reads it under `bush_vine`'s implementation 2). The sorted layer in a model view reads the row at the view's entry like the others.

A pending upload for a pass that does not write the row runs through the binder and indexed emitter. If an earlier structure pass can write the row before an object that may inherit it, the layer planner preserves that upload in list order.

Layer 18 evaluates the pass's Xbox `BLENDCOLOR` writes in order. The pass can supply the starting colour or inherit it. A binding can change RGB while preserving alpha, or change alpha while preserving RGB. When the write must persist for later guest work, the handler performs it before native indexed submission.

Layer 19 takes fog vector 41 and scalar 39 from the view captured at layer begin. Object vertex and pixel bindings use the same values, including the view's disabled-fog defaults.

### Parts of an object program

- **The texture accumulation target** (engine texture 3, Code). The binding `0x00019530` takes for 3 (`0x000195b2`) binds render target 1 through `0x00014f60`. Its kind, the byte at `0x00015154 + 1`, takes `0x00015044`: the texture `0x0001dcc0(1)` returns, the descriptor `0x004b4b58 + 0x98` and its texture at `+4`, valid while `+0x88` is set and `+0x95` clear. It writes the target's size (`+0x80`, `+0x84`) as the stage's size, which engine vertex constants of modes 5..20 read. Layer 1's `_combined` passes draw into it; layer 3 samples it in screen space, a linear texture addressed in texels.
  - `object_look_stages` takes the stage out of the look (`EngineBound::texaccum`); it compiles as a 2D stage without a bias.
  - The pass asks the device for the level (`ExternalPass::sampled`, the header `TEXACCUM_HEADER`). After the drain the device finds the render-to-texture level over it as a draw binding it would (`Device::rtt_level`, in place, nothing written back) and the backend gives the pass that copy's view (`ExternalTarget::sampled`, the scaled copy's under the render scale).
  - A view whose objects need it is left to D3D when levels are not sampled in place (`Device::samples_levels_in_place`). An object whose parts need it is left to D3D at the hook, before its items' skip is kept, when the target is not bound (`object_nodes::texaccum_bound`, the check `0x0001dcc0` makes; `NativeSet::texaccum`). If the device still finds no level after the drain, those parts go undrawn for that view: logged once and counted.
  - Per draw the stage's coordinate scale is one over the level's guest size (`texaccum_scale`), and the engine vertex constants that read the stage's size (`ResolvedImplementation::dimension_bindings`, which the resolver left 0 by 0 for an engine texture) get it (`texaccum_dimensions`).
- **By item, in the list's order.** The skip is per item, not per object or section. `objects::clear_objects` reads each item's key (`objects::ItemKey`: the record, the item's shader, the record key's section and part, bits 9..17 and 0..3, and the implementation its `+0` picks). It offers the item only when the definition's native part at that (section, part) has that shader and implementation (`NativeSet::parts`, published per (definition, section, part) with the implementations that sample the texture accumulation target).
  A lit part is one geometry part of a section (`LitPart::part`; the section's parts share its programs). The feature hands the host the accepted items in the list's order (`objects::ItemDraw`: the item, its object's frame, its key and its record's node rows, `objects::record_rows`). One whose object, rows or texture accumulation target (`object_nodes::texaccum_bound`, for an implementation sampling it) do not read goes back first.
- **Planned before the skip is kept.** `Host::draw` plans every item before the hook returns (`plan_view` in the glue, `LitObjects::plan`/`object_program_gpu::plan_part`): its model on the GPU, exactly its part and implementation, every per-object constant (lighting, defaults, rows, decompression) and every state field resolved, the device W-buffered, and for a part sampling the texture accumulation target a device that samples levels in place. It says per item whether it can draw it.
  Each physical copy reserves that exact sequence and `LitObjects::encode` returns the issue count. A missing texaccum level, a partial encode or a validation error cancels all copies. After full reservation the host rechecks the load generation and calls `ItemMasks::apply(mem, &drawn)`, which runs `objects::keep_items` on the original mask overlay. Only confirmed items change guest memory, and the feature retains their full identities for restoration. A shadow comparison keeps its guest draw.
- **The state, field by field** (`object_state::resolve`). The host reads the render states the device holds at the layer-3 call from the guest's render-state array (`object_state::EntryStates`):

  | Group | Fields |
  |---|---|
  | depth | enable, function, write |
  | alpha | alpha test, function, reference; blend and its factors; colour writes |
  | raster | cull and winding; fill modes; solid offset and its biases; depth clip control |
  | stencil | enable, function, reference, masks, operations |
  | fog | fog state |

  A draw takes its implementation's own value for each field it sets and the device's for the rest, nothing from defaults. A field it depends on that does not read or decode refuses it. So does one the pass does not draw (blending in layer 3, fog without the scene's uniforms, a depth bias, a fill mode other than solid, Z-buffering its own `ZENABLE` sets) or an alpha test other than the one its program was compiled with. The stencil test draws: its function, masks and operations go in the pipeline and its reference in the packet.

  The W clip's clamp is the draw's (`D3DRS_DEPTHCLIPCONTROL`); its range the device's at the issue. This takes in the inherited cull: 03a's `concrete_rebar` part of `concrete_chunk_j` sets no `CULLMODE` and draws with the device's cull and winding. S: the layer's earlier draws leave those fields as at the layer-3 call; the comparison prints the D3D draws' own.
- **One load per map, BSP and generation.** The host keys a load by the map's name, the active BSP's address and its index (as the world's). Another key starts a new load (new models, a new worker, a new generation the set carries). A worker publishes only to the load it was started for (its own `Models`), so a worker of an earlier load of the same map (A, B, A again) publishes nothing, and `Host::draw` refuses a view planned against another generation.
- **The vertex block.** What the game's upload would hold for one drawn object (the table above). The lighting bindings come from the port (`object_vertex_uniforms`: the vector inputs through `ResolvedImplementation::vector_bindings`, the scalar ones through `scalar_bindings`, both keeping only what later bindings leave). Layer passes also resolve bound view inputs. A binding that targets a pixel combiner writes the per-object pixel block.
- **The node rows** (`node_rows`, Code). A record with a matrix at `+0x1c` uploads it transposed, without its scale, as three registers at hardware `c[50]` (`0x0004d830`). Otherwise `0x0004d8e0` reads the record's `+8` node block handle (-1: nothing is uploaded, so the object is refused).

  The block at `0x00487b1c + (handle & 0x0fffffff)` holds per part (`+0xc & 0xf`) a first matrix and a count at `+4 + 4·part`, and the matrices at `+0x44 + 0x30·n`, twelve floats in register order. A model record (`+0xc` bits 29..31 = 1) whose section names a node (`0x0004cb80`: the `mode`'s sections, stride `0x5c`, the i16 at `+0x2c`) uploads one matrix (the part's first when it has one, else that node's). Anything else uploads the part's whole palette (`0x000152a0`), `c[50 + 3·k]` for matrix `k`, which the skinned program indexes with `a0.x`. A palette that would run past `c[170]` is refused.
- **The decompression** (`decompression_rows`, `0x0001cdd0` from the section setup `0x0004d7c0`): `c[170]` half the position bounds' extent (w 1), `c[171]` their centre (w 0), `c[172]` the texture coordinate's scale and offset; the identity where the section's flag is clear.
- **The program** (`object_look`, `compile_object`). The implementation's look with its engine constants allowed, translated as the world's are. Every constant read directly must be one of the above, and a read relative to `a0.x` must start in the node rows.

  A read of a constant the pass does not set counts only where its value can reach a live output (`program::live_source_read`). One that reaches only the coordinate of a stage the pixel shader neither fetches nor reads (`program::dead_texcoords`) is not a read, as on the world path.

  The stencil programs (`stencil_texture`, `stencil_emissive`) write every stage's coordinate from `c[19 + n]` (`c[20]` for stages 2 and 3 in `stencil_texture`), and their layer 1 and 7 passes bind only the rows of the stages they sample. The unbound rows hold what an earlier upload left on the device (`0x00018e80` writes only a pass's dirty rows), which those coordinates carry unused. The device's `c[18]` and the structure rows `c[21..25]` are taken only for live reads, so such a pass records no structure read for the `c[21]` of an unsampled `oT2`.

  A vertex register the object streams do not supply is read only where it reaches a live output (`program::translate_object_pass`, `only_dead_outputs`). Those programs copy the vertex colours `v10` and `v11` into `oD0`, which a pixel shader with its own final combiner, defined texture modes (none reads the diffuse interpolant) and no read of `v0` before a stage writes it leaves unread (`program::combiner_reads_interpolant`: `two_change_color`'s layer-1 pass, `fp_arms`', writes `v0.rgb` and `v1.rgb` as scratch before its final combiner reads them) ([native-objects.md](native-objects.md#the-skys-vertex-colours)).
- **The vertex streams** (`object_streams`, Code). The draw sets its streams through `0x0001caa0`: the section's `vrtx` classification (`0x0001cb20`: the geometry classification at section `+0x18`, 0..2 as they are, 3 the influences byte `+0x14` plus 2 when the tag has that many, else 0), its program, and the streams (`0x0001c8c0`).

  The section's vertex buffer descriptors come in order, each stream's format the record of its type in the table at `0x0043f408` (`0x15` bytes a type: the type, then up to ten (semantic, format) pairs; semantic `0xfe` skips bytes, any other negative one ends it). The classification lists per register `v<i>` the semantic it reads; the declaration puts each attribute in the register reading its semantic. The format codes are the Xbox vertex types in order (float 1..4, packed bytes 1..4, shorts 1..4, normalised shorts 1..4, normalised packed 11:11:10, `D3DCOLOR`). The table is read from guest memory when the map is first seen, never copied.

  The draw adds streams only for a record lit by its lightmap placement (`0x0004d29c`..`0x0004d362`: a model at `+4`, `+0xc` bits 18..28 not `0x7ff`, implementation not 2 or 3; `scene_extract::layout::structure_lit`). The lightmap `[0x004e0344]`'s group (`+0x84`) maps the placement (`+0x64`, 12 bytes: `+2` the block, `+8` a u16 per section) to a block (`+0x44`, `0x38` bytes) whose flags byte gates two stream headers `0x20` apart at `[[block + 0x34] + 4]`: bit 0 the lighting vector, its offset the u16 times 4 (`0x0004d326`), declared as type `0x30` whatever its own type (`0x0001c9e0`); bit 1 the vertex colour (`0x0004dc60`), type `0x2e` (offset the u16 times 4) or `0x2f` (times 3), declared with its own type. `0x0001c8c0` binds the colour, then the lighting vector, after the section's streams; it returns false while a semantic the classification lists (`0x0001cb70`) has no stream, and the draw then skips the part (`0x0004d5a5`).

  | `vrtx` | Rigid (0, 1) | Rigid boned (2, 3) | Skinned (4..6) | Unsupplied by the section |
  |---|---|---|---|---|
  | `lightmap_pervertex*` | `v5`, `v6` (`0x0060`) | `v6`, `v7` (`0x00c0`) | `v7`, `v8` (`0x0180`) | semantic 8 (lighting vector), 14 (vertex colour) |
  | `lightmap_perpixel*` | `v5`, `v6` | `v6`, `v7` | `v7`, `v8` | semantic 8, 9 (lightmap coordinate) |

  The other object programs list semantics 0 to 6 (position, node indices, node weights, coordinate, normal, binormal, tangent), which the section's own streams give. A refusal names each missing register's semantic and says when only a structure-lit record's draw adds them (`object_streams::describe_unsupplied`).

  Which implementation a model record draws (`object_program_gpu::model_draws_implementation`): the record writer stores `0x0002d000`'s class in the record word (`0x0002cf33`). With a model it is 1 when the placement names this model in the active lightmap's group and the block is resident (`0x0012de70(block + 0xc, 3)`), else 2 or 3. 0 is only for a record without a model (the BSP's instances) and 4 is never written, so implementations 0 and 4 of a pass declaring several never draw for an object: one that does not build is neither logged nor required for a model's coverage. In particular `sh_dynamic`'s implementation 4 reads `c[29]`, which no layer-3 draw sets.

  An implementation whose base program reads the colour or the lighting vector compiles a second program over the section's streams plus the two the draw adds (`LitPart::structure_lit`, its `ObjectPass::prt` naming the added registers), over the section's own buffer. A record with `structure_lit::adds_streams` draws it (`part_implementation`); its plan reads the placement's streams from guest memory (`structure_lit::streams`, the block's vertex buffers) and gathers the registers the program reads (`LitObjects::fill_structure_lit`; a `0x2f` colour's three bytes become the `D3DCOLOR` the program was compiled for). The encode binds them beside the section's buffer, as layer 5's PRT stream. The plan gathers a draw's stream every frame, but the encode draws it from a buffer the section's buffer holds on the GPU while its bytes repeat (`object_program_gpu::HeldStreams`, two streams a buffer, the least recently drawn replaced): a stream equal byte for byte to one held is not staged again, and a new one gets a buffer of its own, written ahead of its submission (`a_repeated_gathered_stream_is_drawn_from_its_held_buffer`).

  A record whose program reads a stream its block does not give, or whose block is not resident, is a named gap, as the game draws nothing for it. A record that is not structure-lit has no program for such an implementation. A `lightmap_perpixel*` classification (semantic 9, the lightmap coordinate) builds for no record: no stream of a model draw gives it. When neither program of an implementation builds, its reason is the structure-lit program's if the base lacked only the added registers (`implementation_reason`), and a later level that builds nothing names only the implementations a model record draws (`level_refusal`).

  A section's streams are gathered once per declaration, each register's guest bytes in a 16-byte slot (`object_streams::gather`). The vertex unit converts them with the formats and shader fetch the D3D path's default (GPU) fetch uses (`object_program_gpu::vertex_fetch`, `input_fetch`; `NORMSHORT3` as `snorm16x4` read `(x, y, z, 1)`, and so on).

  Conversion stays on the GPU because a CPU division can round another way than the GPU's normalised conversion. A part whose layer-3 pass tests depth `Equal` against the depth its D3D pass wrote with the same program then fails wherever w differs in the last bit.
- **The implementation** (`record_implementation`, Code `0x0004cbf0`). The build of one record's draw switches on its third argument, the draw (the jump table at `0x0004d054`, indexed by the bytes at `0x0004d068` from draw 3). At draw 3, layer 3, it takes the record's `+0` bits 29..31 (`0x0004cc70`, the table at `0x0004d07c`: 0..4 as they are, 5..7 give 3), overriding what `0x00015d70` chose.

  The lighting's `+0x76` and the template's layer-15 bit (byte `+3` of its level's layer mask) pick the implementation only at draw 18 (`0x0004cc9f`..`0x0004cd46`), not at layer 3. The hook copies each section's implementation with its rows. Per material each implementation of its layer-3 pass that compiles for every section it is in, with its stage bitmaps decoded (linear textures refused, as the world programs do), is available to the resident walk. The emitter can submit a range whose selected implementation could not be preloaded.

  **Layer 3 per shader level.** An item draws the level its `+0x15` names (`0x0001bf50`, `0x00041040`), for every layer but the sorted layer 15, which draws level 0. So layer 3 compiles for every level the material has (`object_program::object_layer3_at`, `object_layer3_levels`), each level whose pass differs from the nearest lower level's as a `LitPart` of its own (`LitPart::level`) over the same buffers; a level with the lower level's pass makes none and draws that one (`part_at`). `one_frame` gives each opaque part its item's level (`frame_scene::PartDraw::level`, `SceneBuilder::push_part_at_level`, `LitObjects::plan_part_of`). The levels differ in state: the dervish's level 0 is `lightmap_env` testing depth `Equal` over layer 1's depth, its later levels `lightmap_tex_env_clamped` writing their own with no layer-1 pass; the Elite draws over layer 1's depth at levels 0 and 1 and writes its own from level 2. A level's implementations do not count toward the model's coverage; level 0's do. Tests: `layer_3_compiles_a_part_for_each_level_whose_pass_differs`, and on `06a_sentinelwalls` (`--disc`) `object_layer3_levels_of_the_dervish_draw_their_own_pass`, `object_layer3_levels_of_the_elite_keep_their_own_states`.
- **Layer 5's PRT constants** (`object_program::PRT_CONSTANTS`, Code `0x00024040`). The `prt` vertex programs read `c[68]` to `c[73]` directly: the object entry's vector at `c[68]`, the four floats at `0x0045dbc0`, `0x0045dc10`, `0x0045e448` and `0x0045e444` at `c[69]`, the coefficients from `c[70]` (`scene_extract::layout::prt::read`). The variant over the PRT stream (`compile_layer_sections` with a stream) treats a direct read from `c[68]` up to the position decompression (`c[170]`) as the draw's, so the pass compiles; the draw writes them from the item's stream (`PrtStream::constants`). The plain variant, whose items have no stream, refuses a direct read of `c[68..170)` as unsupplied registers (`vertex program reads registers we do not supply (c[N] is the PRT draw's ...)`): the `prt` program also reads the PRT stream's registers, which such an item (no PRT block, or a shader with flag bit 0) lacks, so retail's stream setup `0x0001c8c0` answers 0 and the draw returns (`0x0004d5a5`); the plan skips the item without a gap (`object_program_gpu::unsupplied_inputs`). The entry is the object setup's (`0x00023690`, called from `0x0004b5d0`), which `one_frame`'s setup builds through its port, and the item's stream is the model's mounted PRT stream ([native-objects-prt.md](native-objects-prt.md)). Any other unset constant keeps the refusal `vertex program reads c[N], which the object pass does not set`.
- **The normalisation cube.** A stage sampling engine texture 1 is bound to the vector normalisation cube the lights load (`native_lights_glue::light_textures`, the globals' rasterizer data), sampled as a cube without a bias, as the lights sample it.
- **The shader's property bitmap** (engine texture 26, Code). The material resolver binds the bitmap parameter the drawn shader's postprocess names, or the globals' rasterizer shader's for -1 (`tags_material::PROPERTY_BITMAP_TEXTURE`, [shader-instances.md](../../../formats/tags/shader-instances.md)), so the stage compiles as an ordinary bitmap stage. When the parameter falls back to the rasterizer default texture the pass is refused as any default-texture stage is (`DefaultTexture`). When the index does not read it stays `EngineTexture(26)`.
- **Animated bitmap frames** (bitmap animation component 0, Code). A stage whose slot's frame is animated binds every image of its bitmap at compile (`object_program_gpu::frame_images`; a cube or volume stage, such as the overshield orb's, each image whole, `layered_frame_images`), and each draw picks one from the render clock's frame with `layer_pass::frame_image`, the rule of `0x0001b0a0` (`object_program::animated_blocks`, `PlannedDraw::frames`). The encode caches a bind group per image choice. Components 8 and 9 are never read and are skipped; the proof and the refusals are in [shader-instances.md](../../../formats/tags/shader-instances.md#animated-bitmap-frames-and-components).
- **The lightmap stage** (`object_program::OBJECT_LIGHTMAP`, Code). An object's draw binds no lightmap page. The draw (`0x0004d0b0`, draw 3) sets the current page `[0x00485a60]` to -1 for every record with a model datum at `+4` (`0x0004d2c4`..`0x0004d2de`, `0x0004d362`, then `0x0004d420`). Only records without one (the BSP's instanced geometry, `0x0004d367`) get a cluster's page and palette through `0x00015c90`.

  With the page at -1 the stage setup (`0x00018c43`..`0x00018c4c`, then `0x00018d1f`) binds the globals' rasterizer data element's bitmap at `+0x64` (`[[0x00485a80] + 0x64]`) and no palette.
  No stream of a model draw carries a lightmap coordinate (semantic 9; type `0x2e` is the vertex colour, semantic 14, in the table at `0x0043f408`), so the stage reads that bitmap wherever its coordinate falls.

  The host loads that bitmap as stage 3 decodes it and takes it only when it is uniform (every texel of every level the same): it then samples the same wherever the coordinates fall. A bitmap that is not uniform refuses the implementation, with the reason.
- **Combiner constants** (`object_pixel_uniforms`). A lighting vector bound to a pixel combiner constant is packed per object as `0x00019ca0` packs an engine value (`pack_engine_colour`: alpha 0, `(x + 1) / 2` first where the binding halves it, each channel rounded to 8 bits) into the byte lanes the binding keeps, the rest as compiled.

  A lighting scalar goes through its binding's transform first (`tags_material::engine_scalar`, the one `0x00019ca0` applies: the complement, or a cosine or sine wave over one period clamped to 0..1), which the binding keeps.
- **Which implementations a map draws.** The observer counts live layer-3 object items by their record's implementation and logs the counts once per map, after 600 views.
- **The node rows at the hook** (`objects::record_rows`). The observer copies, for each accepted item, the rows its record's draw would upload; an item whose rows do not read keeps its D3D draw. Under the pipelined render this reads the render's snapshot, as the rest of the observer does ([notes/pipelined-render.md](../../render-bridge/notes/pipelined-render.md)): the node blocks at `0x00487b1c..` are guest RAM, so they are frame `k`'s. An object of a definition with lit parts is drawn only where its implementation's lighting inputs (and the root value inputs 40 and 37) read. An unavailable input leaves setup to the geometry handler.
- **The draw** (`LitObjects::encode`). One render pass over the same targets: per planned item, in the list's order, its vertex block (`object_vertex_uniforms` over the view's `c[0..18]`) and pixel block in one buffer at dynamic offsets, as the lights do. The viewport is the whole target, as the programs' own fix-up expects.

## The sky's vertex colours

The sky's layer-15 passes (`native_objects_glue/sky.rs`, compiled as object passes) use `transparent_generic_reflection`, whose program reads `v10` and `v11` (mask `0x0c00`). Nothing supplies them, on the disc or in the guest (**Code**, `h2 disasm`; **V**, Lockout's `vrtx`):

| Source | What it gives `v10`, `v11` |
|---|---|
| The stream declaration (`0x0001c330`) | nothing: every register starts as type 2 (`D3DVSDT_NONE`), and a register takes a stream only through its classification's semantic list, which stops before `v10` (three to seven entries) |
| The section's streams (`0x0001caa0` from `0x0004c690`, no extra stream) | nothing beyond those semantics |
| The pass (`sky_default_transparent_one_sided`) | no `SET_VERTEX_DATA4F_M` (`0x00018d70`): its implementation writes no bank-0 register |
| The device | the last value written, which is whatever drew before. In `render_scene_passes` the sky (`0x0002c0bc`) follows the decal modes 2 to 6, whose draw writes `v10` = the decal's tint (`0x00044132`, `SetVertexData4ub`) and `v11` = 0 (`0x00044153`, method `0x196c`) |

The value cannot reach the frame. The program blends the two into `oD0` only (`r7 = v11 · r11.y`, `oD0 = v10 · r11.x + r7`), and the pass's pixel shader (a cube on stage 0, plain fetches on 1 to 3, a final combiner over `t3`, `r0` and `v1.a`) never reads `v0`. The compile takes such a read as dead (`program::only_dead_outputs`): no texture mode reads the diffuse interpolant, so a cube or dot stage leaves `oD0` unread as a plain fetch does. A pass whose combiners read `v0`, or whose program carries the colours to another output, stays a named `NotCompiled`.

Programs reading unbound registers on Lockout, by `vrtx` (classifications with fewer semantics than the registers read): `transparent_generic_*`, `stencil_env_*`, `stencil_light_specular_tangentspace_sphere`, `lightaccum_frustum*` (`v10`, `v11`); `stencil_texture` (`v10`); `transparent_simple_world`, `stencil_shadow_cap_proj` (`v11`); `stencil_shadow_stitch_*` (`v11`, `v15`); `lightmap_dynamic_tex_change_color_env` (`v11` to `v15`, the decorators', [native-decorators.md](native-decorators.md)); `particle` (`v15`); `particle_model` (`v12` to `v14`); `decal` (`v10`, `v11`, which the decal draw sets, [native-decals-research.md](native-decals.md)). The screen, HUD, `decal_hardcoded` and lens-flare programs have no semantics at all: their draws write every register inline.
