# Halo 3 materials: Guardian's four families, and what a port needs

The [importer](import.md) reads shader tags and disassembles [Xenos microcode](../../formats/xenos-ucode/xenos-ucode.md). Standard world and object materials receive SH and dynamic diffuse lighting. Opaque objects with supported constant Cook–Torrance parameters also receive [probe highlights](#object-lighting).

The transparent pass sorts blended parts such as glass and halograms. The renderer supports plasma, three-channel and multilayer additive self-illumination, and the `rmcs` custom shader. It applies the final composite tone curve without bloom. Unsupported option sets draw the placeholder.

Code: `crates/games/h3-map/src/material.rs` (`census`), `h3-map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `h3-map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`; `crates/games/h3-convert/src/shader.rs` (`family`, `stored`, `Chart`), `crates/games/h3-tags/src/shader.rs` (`Halo3Shader`), `crates/games/h3-import/src/h3_store_level.rs` (`halo3_shader`), `crates/games/h3-render/src/` (`standard.wgsl`, `cook_torrance.wgsl`, `object.wgsl`, `world.rs` (`H3Look::read`), `objects.rs`, `probe.rs`, `reference.rs`), `crates/extensions/level-imported/src/packs.rs` (`Structure`), `native_objects_glue.rs` (`h3_parts`), `native_first_person_{load,glue}.rs`, `crates/engine/render-bridge/src/native_scene_lists/setup/viewmodels.rs` (`take_first_person_natives`), `native_layers_glue/h3.rs` (the transparent parts in the sorted list). Tests: `h3-map/src/shader_tests.rs`, `h3-convert/src/{shader_tests,render_tests,model_tests}.rs`, `h3-import/src/h3_store_level_tests.rs` (`object_methods`), `h3-render/src/cook_torrance_tests.rs`, `h3-render/src/world.rs` (`stored_look_distinguishes_foreign_tags_from_unreadable_roots`), `formats/tags-material/src/shader_tests.rs` (`stored_bytes_are_the_root_of_the_named_group`), `h3-render/tests/h3_world.rs`, `game-render/src/native_layers_glue/h3.rs`; disc tier `cargo xtask test --disc -p h3-map -p h3-convert`.
Switch: none. Census and the commonest shader's disassembly: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md); the composite: [notes/2026-12-06-composite-evidence.md](notes/2026-12-06-composite-evidence.md); the blend states and the blended pixel shaders: [notes/2026-12-06-blend-evidence.md](notes/2026-12-06-blend-evidence.md); foliage and the counter's map frames: [notes/2026-12-06-interleaved-foliage-counter-evidence.md](notes/2026-12-06-interleaved-foliage-counter-evidence.md).

A material (`rmsh`, `rmtr`, `rmd `, `rmhg`) picks one option per category of its `render_method_definition` and names the `render_method_template` compiled for that pick, which names a pixel and a vertex shader tag of Xenos microcode per entry point. The ports read that microcode as spec, family by family. The native `shader` family fuses the albedo and lighting arms into one forward pass per option set: the albedo arm's colour and normal feed the lighting arm, Halo 3's exposure applies, the result goes to Halo 2's LDR frame.

```mermaid
flowchart LR
  m[material rm*] -- definition --> d[rmdf: categories, options, entry points]
  m -- options: one index a category --> d
  m -- postprocess.shader_template --> t[rmt2: entry points, float/int/bool params, samplers]
  t --> p[pixl: compiled shaders by entry point]
  t --> v[vtsh: compiled shaders by entry point and vertex type]
  p -- runtime_shader --> u[XDK container + literals + microcode]
```

## Reading the tags

In [material-inputs.md](material-inputs.md#reading-the-tags).

## The stored material

In [material-inputs.md](material-inputs.md#the-stored-material).

## Object materials

On a level without a Halo 3 lightmap, world and first-person parts take
the light of their own render record. `h3_render::object_light::record_probe`
fits its ambient and two directional lights to the probe shader, reversing
the fixed camera exposure and tone curve. This approximation shares a
dominant direction for the second band. Missing or uninitialized records
use white light. Halo 3 levels sample their own probes.


An object model's material (`h3_convert::model::read`: placed scenery, weapons and their first-person models, the Spartan, the first-person hands and body) whose render method a native family covers (`h3_convert::shader::family_of`) is named by its `@none` key, `halo3\<rm path>@none.rmsh`; the rest keep a placeholder `shad`. The level step stores each as a world material (`halo3_shader`), and `h3_store_level::object_methods` lists their render-method paths for the texture packs: every BSP's pack holds the object materials' maps beside its own (`h3_convert::textures::pack`'s `objects`).

| Piece | Rule |
|---|---|
| No render method | a material naming none is the placeholder, as a structure's is; the rest of the model draws (`model::unnamed_material`) |
| Part | a part whose material is a stored Halo 3 shader leaves the item walk (`first_person_items::Native`, `ModelPart.native` by `native_objects_glue::is_family`) |
| Material families | Standard, halogram, decal and terrain share the fragment stage. Terrain on a model uses the blend map and layers from its material and the SH rows from the object's light probe. Invalid geometry is reported when the model loads. |
| Vertices | the game's stream formats read to `h3::objects::ObjectVertex` (position, tangent frame, texture coordinate, up to four nodes and weights; `h3::objects::vertices`) |
| Skinning | each vertex blends its nodes' palette rows by weight (`object.wgsl`, `vs_object`); a rigid part has one node at weight 1 |
| Maps | The active BSP's pack wins. For missing maps and on Halo 1 or 2 levels, `h3_render::objects::textures` resolves the exact bitmap key in the sandbox's exported packs. A material's group is made at its first draw in a level. |
| Pass | `H3Objects` in the objects' opaque slot (`ObjectStage`, `Pass::Objects`); the first person's after its layer 3 in the transparents slot (`Pass::FirstPerson`) |
| Full reflections | On world material probe faces, `ObjectStage` reuses the displayed poses of opaque world objects. It tests each imported object sphere against the face before uploading any palettes. First-person and unsized parts stay out of the cube. |
| First-person depth | `native_first_person_glue::h3_draws` groups parts by the Halo 2 record's bit 11. The arms and held model use the view's auxiliary rows and clip range through `object_program_gpu::aux_for_display`. `ObjectStage::set_aux_depth` follows the blended camera. The look-down body keeps world depth. |
| First-person lens | `h3_render::objects::first_person` uses 0.88 times the displayed vertical field of view for the arms and held model. The pitch places their forward axis at the active HUD aim point. Tracked hands, eye views, split layouts, aspect ratios above 1.8 and views without a projected aim retain the host lens. |
| Per-draw constants | a draw's palette (storage), probe and atmosphere (uniforms) are one blob in the submission's upload ring (`ExternalAttachments::uploads`, `SubmissionUploads::stage_aligned`), each part on the device's offset alignment; the draw group (group 2) has three dynamic offsets and is made once for a ring buffer and a palette class (`draw_slots::Groups`). A palette is padded to 64, 128, ... 4096 rows (at most twice its size; more is cut and named once). A settled scene creates no buffer or bind group per draw; per view it makes the frame block's buffers and group (`h3 object frame`, about five objects). A transparent view's block copy reads the same ring (`Transparents::encode`) |
| Fragment | `standard.wgsl`'s, the batch's `params.y` 3: albedo and the probe's irradiance, then the world's exposure and tone curve |
| Change colours | the object's four, as Halo 2 gives its own objects' shaders ("Change colours"); a material that reads them has a material group per colour set |
| Blended | a material whose blend mode blends draws after the stage's opaque parts, with its blend and no depth write, in the order given (not in the sorted transparent list) |
| Not drawn | A multiview pass (logged once) |

The first-person draw in `native_first_person_glue` captures `scene_extract::hud::aim` in the current window. This is the same point the HUD uses before widget offsets. The source observer pitches the view for aim (`0x82205690`) and its pose builder rotates non-camera nodes by the opposite angle (`0x82476890` through `0x8247696c`). The source also has a separate held lens (`0x82170730`, ordinary factor at `0x8273a1a8`).

The draw applies the lens to the displayed auxiliary rows once and solves the pitch using the host aim in that lens. The host camera, skeleton, depth range and HUD stay in their own coordinate systems. The source's dynamic camera effects and separate near planes have no mapping here.

## Object lighting

Retail lights an object by `static_sh` (entry point 7): ten pixel constants `c1`..`c10`, also vertex `c240`..`c249`, packed by `0x82179f40`. They are a third-order SH, nine coefficients a channel: bands 0 and 1 as stored, from the lightmap texel a ray from the object hits (`0x8215d3a0`, called by `0x8215ca08`; a page read by `0x822b7ec0`, a per-vertex stream by `0x8215f128`), and band 2 made as `I · Y2(d)` (`0x82161ff0`) with `d = normalize(−lum L11, −lum L1-1, lum L10)` and `I` the dominant light's intensity. There is no clamped-cosine term of the dominant light; it feeds the specular only.

Guardian's `scenario.probes` block is empty (its instances' policies: 426 per vertex, 51 per pixel, 2 single probe), so the converter has no probe to carry. The stand-in (**S**): `h3::probe::Probes::at_sphere` casts retail's first ray (`0x8215cee8`: from the sphere centre plus `max(R, 0.05)` straight down `10 · max(R, 0.4)`; [dynamic-lighting.md](dynamic-lighting.md), "Object probes") and takes the first Halo 3 lightmapped BSP surface it hits, its page's SH bilinear at the hit or its per-vertex chart's by barycentric weights, the BSP's mean texel when nothing is under it. One probe lights the whole object. The first-person parts sample the owner’s sphere with the same centre and radius as the world model.

Objects on a converted level sample the [imported lightmaps](lighting.md) through `objects::Level::probes`.

On a Halo 1 or Halo 2 level, Halo 3 objects use the host record described under [Object materials](#object-materials) and the default camera exposure (`objects::object_camera`). The animation clock continues independently of the last Halo 3 world. The previous level’s [local lights](dynamic-lighting.md) stay with that level.

The irradiance (`h3::reference::probe_irradiance`, `h3_probe_irradiance`):

`E(n) = 0.886227 L00 + 1.023328 (−n.x L11 − n.y L1-1 + n.z L10) + 0.3125 P2(n · d) I`, with `P2(c) = (3c² − 1) / 2`.

For opaque standard objects with `material_model=cook_torrance` and
`specular_mask_from_diffuse`, `Params::cook` reads the constant branch
(`use_material_texture=0`, no analytical anti-shadow adjustment).
`h3_tags::shader::CookTorrance` stores three rows at root `0x550`, marked
by bit 7 of `extras`. Terrain uses this space for its cube parameters.
Only `objects::object_uniform` sets the three rows on a draw.

The `static_sh` shader of `efp_arms_rubber` mixes `fresnel_color` with
linear albedo by `albedo_blend` (instructions 94–96). The analytical
term uses the dominant light, the bump normal and the eye vector. It
evaluates dielectric Fresnel, a Beckmann distribution with slope at
least 0.05 and Cook–Torrance visibility. The geometric normal limits
the highlight (97–138).

Diffuse alpha, `specular_coefficient` and
`specular_tint` scale the sum of the separately weighted analytical and
area terms before fog and exposure (257–269).

The area term is an approximation (**S**). `cook_torrance.wgsl` and
`reference::cook_torrance` remove the dominant light from bands 0 and 1,
sample the residual along the reflection and attenuate band 1 by
`max(0, (1 − roughness²) / (1 + roughness²))`. Band 2 consists entirely
of the dominant light.

For `environment_mapping=dynamic`, bit 8 of `extras` adds
`env_tint_color` and `env_roughness_scale` at `0x580`. Each object uses
the active BSP's [reflection probes](lighting.md#reflection-probes).
The material group caches the pair by texture keys. The per-draw
probe's unused fourth alpha holds the blend weight.

The `battle_rifle_metal` shader's `static_sh` instructions 261–293 flip
the reflection's Y component and sample two cubes at mip
`4 × roughness × env_roughness_scale`. Each sample's linear RGB is
multiplied by its own alpha and 256 before blending. Environment tint,
specular response, diffuse alpha, `specular_coefficient` and
`environment_map_specular_contribution` scale the result before fog.

The family approximates the lookup tables with dielectric Fresnel for
the reflection response. `objects::reflections` approximates the
selector with inverse-distance weights at the model root for the two
nearest distinct available probes. A single probe supplies both samples.
Without a local cube the object keeps its other lighting terms.

The renderer also omits the render setup's scale `max(1, floor / Σ lum)`
(the floor at object `+0x200`), the `static_prt_*` entry points' PRT
stream and retail's other rays, object hits and temporal cache.
[Dynamic lights](dynamic-lighting.md) and the live sun still add diffuse
light to objects.

### Halo 2 and Halo 1 objects

A part drawn by Halo 2's translated object passes (a Halo 2 object, or a converted Halo 1 one: the Halo 1 sandbox's weapons, hands and vehicles, whose `soso` shaders convert to `shad`) reads Halo 2's lighting record. The level's `ltmp` names no lightmap bitmap (`h3_convert::structure`, `lightmap_bitmap` null), so Halo 2's sample counts the structure unlit (`sim_lightmap::object`, `unlit`) and the record's light has nothing to do with the level's light: such a part drew near white in one place and near black in another, beside Halo 3 parts lit by their probe. On a Halo 3 level the record takes the probe instead (`h3_render::object_light`, through `engine::render::level_light`; [native-objects.md](../../engine/native-render/objects/native-objects.md), "Object lighting"): the probe of the body's sphere (`Probes::at_sphere`, the owner's for the first person) at the exposure the level's materials draw with (`world::current_camera`).

The fit (**S**; retail has no Halo 2 object on a Halo 3 level). `D(n) = to_screen(E(n) / pi × exposure)` is what a Halo 3 part shows for a white albedo facing `n`; `d` is the probe's dominant direction. Halo 2's `x2` pass draws `2 × base × (ambient + primary max(0, n·−p) + secondary max(0, n·−s))`:

| Field | Value |
|---|---|
| ambient | `D(side) / 2`, `side` the mean of four normals square to `d` |
| primary, its direction | `max(D(d) − D(side), 0) / 2`, travelling `−d` |
| secondary, its direction | `max(D(−d) − D(side), 0) / 2`, travelling `d` |

The projected tile travels along `−d`. Facing `d`, the opposite fill contributes zero. The tile removes at most `Y(primary) / (Y(ambient) + Y(primary))` of the display colour using the probe's luminance weights (`object_light::tile_direct_share`). An ambient-only probe casts no directional tile.

With [live cascades](dynamic-lighting.md#opaque-objects-under-dynamic-lighting), opaque bodies use a separate fit to the casting light.

The pass then draws `D` exactly at `d`, `−d` (where it is the brighter) and the sides, and never above white. Not matched: the probe's band 2 between those normals, and the tone curve's bend on a dark albedo (a gamma-2 base map times `D` is Halo 3's colour where the curve is near its slope at black). Tests: `h3-render` `object_light::tests`, `engine` `refresh::tests::{a_level_that_lights_its_objects_writes_its_light_over_the_build, a_record_with_no_sample_is_lit_by_its_level}`.

## The texture pack

For a composed campaign zone, `h3_convert::textures::pack_zone` collects render methods from both structures and the level's objects before decoding images. Shared methods are read once. Animated maps keep the union of requested frames. The pack uses the combined structure's checksum, matching its lighting bundle.

The maps sit outside the built map, one pack per BSP (`level_packs::texture_pack`), because Guardian's 80 MiB cache budget (`map::writer::cache_size_limit`) cannot hold them as Halo 2 bitmaps (DXN becomes A8R8G8B8, 4x; [bitmaps.md](bitmaps.md)) and only the native pass reads them.

| Piece | Rule |
|---|---|
| Path | `<data>/materials/<map>-bsp<N>/textures.h2tp` (`texture_pack::path_for`) |
| File | an index, little-endian: `H2TP`, version 2, the BSP's structure checksum, the map count, then 52 bytes a map: key (u64), width, height (u32 each), format, curve, level count, a zero byte, and the SHA-256 of its pixels (`texture_pack::Entry`, `parse_index`). A version 1 pack held its pixels; a reader opening one (`Index::open`, `Pack::read`) and every Halo 3 import rewrite it as an index first (`texture_pack::upgrade`; [import.md](import.md), "Texture packs share their pixels") |
| Pixels | each map's levels, level 0 first, tight, as a raw file of the store, `<data>/tags/raw/<hh>/<sha256>` (`texture_pack::raw_path`): a map that several BSPs, source BSPs or levels read is on disk once ([import.md](import.md), "Texture packs share their pixels"). `Pack::write` stores the pixels the store lacks, then the index; `Pack::read` and `Index::read` read them by hash and check their length against the layout. The raw prune counts every pack's hashes as named ([tag-repo.md](../../formats/tags/tag-repo.md), "Pruning raw resources") |
| Written by | `h2 import halo3`, `texture packs` step after the level: `h3_convert::textures::pack` over the maps of every BSP material a family draws and of the level's object materials ("Object materials") |
| BSP lookup | `level_imported::Structure::textures` selects a pack with the BSP's structure checksum |
| Object lookup | The model loader searches extra packs by map stem and numeric BSP index. `texture_pack::Index` reads the index on first use and the requested image's raw file, its mips with it. The loader caches hits and misses. All animation frames come from the pack supplying image 0. |
| Keys | `map_key` of the bitmap path; image `i` of a framed bitmap ("Map frames") `frame_key(map_key, i)` |
| Formats | `dxt1`, `dxt3`, `dxt5`, `dxn` keep blocks as BC1, BC2, BC3, BC5; others decode to RGBA8 |
| Levels | contiguous from 0 as the bitmap reader gives; a 2D map naming a cube takes the cube's first face (`textures::image`) |
| Curve | gamma 2 (`xrgb_gamma_about_2_0`, `gamma_2_0`, `unknown`), linear (`linear`; `offset_log` a named loss), sRGB |
| In the game | `h3::world::pack_image(pack, key, bc)`: with `bc` (`takes_bc`, the device samples BC) a BC1 to BC3 map whose size is a whole block is kept as its blocks alone, no RGBA decoded (about four times the blocks, on the CPU and, were it uploaded, on the GPU); any other map decodes to RGBA with mips (`texture_pack::decode`) |
| Uploaded once | Materials covered by the BSP pack share the world's `MapCache` (`objects::Level::maps`). The object loader keeps a separate GPU cache for materials using extra images and clears it when the level changes. Both caches survive a reset of part groups at the group cap. |
| Staging | each map is `write_texture`d a level at a time; wgpu holds every staging buffer until the next submit, and a load submits no frame, so the cache submits an empty queue each 64 MiB written (`world::FLUSH_BYTES`) and the staging is freed in turn |
| Counters | `host.memory.gpu` reads `h3.object_buffers_created`, `h3.object_bind_groups_created` (made by the object path, ever; two readings apart are a frame's share, steady state is the per-view frame block only), `h3.object_draws` and `h3.object_staged_bytes` (draws encoded and bytes staged for their constants, ever), and also reads `h3.map_textures` (textures held), `h3.map_texture_bytes` (bytes written for them: blocks on a BC device, else RGBA), `h3.upload_bytes` (map bytes written to the queue, ever); with `native.decoded_image_bytes` and `metal.current_allocated_bytes` they say whether a load's memory is held maps or transient staging ([agent-api-host.md](../../extensions/agent/agent-api-host.md), "Explain memory growth") |

A water look's maps join the pack too: its two arrays and its cube with their square slices stacked down one RGBA8 texture, mips made per slice, `v8u8` biased by 128 (`h3_convert::water::texture`; [water.md](../../engine/native-render/water.md), "The water pack"). A `v8u8` bump map (Sandtrap's HEV bumps) packs as RGBA8 biased by 128 and read linear, so the family's `t * 2 - 1` gives back the signed vector (`h3_convert::textures::image`; [bitmaps.md](bitmaps.md), "Formats"). Any other map the pack cannot read (a cube or array no water look names, no pixels in the map) is named in the import's errors; the material draws the family default.

## The standard family

Picks drawn (`h3_convert::shader::STANDARD`): `albedo=default`, `constant_color`, `two_detail`, `color_mask`, `two_change_color`, `four_change_color`, `detail_blend`, `two_detail_overlay`, `two_detail_black_point`, `three_detail_blend` or `waterfall` (a custom shader's), `bump_mapping=standard`, `off` or `detail`, `alpha_test=none`, `simple` or `multiply_map`, `self_illumination=off`, `simple`, `illum_detail`, `self_illum_times_diffuse`, `plasma`, `3_channel_self_illum`, `meter`, `simple_with_alpha_mask` or `from_diffuse`, `blend_mode=opaque`, `additive`, `multiply`, `alpha_blend`, `double_multiply` or `pre_multiplied_alpha` ("Blend modes"), `parallax=off`, `simple` or `interpolated`; any `specular_mask`, `material_model`, `environment_mapping`. `bump_mapping=detail` and `parallax` are drawn ("Detail bump and parallax"). It covers the commonest set (27 level materials), the other level sets with these picks, and every Spartan and Elite material on Riverworld. An object material no family covers is named in the import's errors with the pick that refuses it (`h3_convert::model::read`).

One forward pass a material (`h3_render::STANDARD`, CPU reference `h3::reference::shade`):

```text
base, detail  = curve(texel(map, uv * scale + offset))   the map's curve: c * c, c, or sRGB
albedo        = base * detail * 4.59479 * albedo_color
n             = bump ? T/B/N * (bump.xy * 2 - 1, z rebuilt) : interpolated normal
E             = xps_lightmap_halo3(sh0..sh3 at the lightmap uv, n)     the bundle's evaluator
x             = (albedo * E / pi * diffuse_coefficient * extinction + inscatter) * exposure    "The atmosphere"
out           = sqrt(tone(clamp(x, 0, 1)))                              h3::reference::to_screen ("To the screen")
exposure      = 0.66943 * 2^stops, stops the feedback's each frame       h3::exposure ("Exposure")
```

The albedo arm is the retail albedo entry point's (its disassembly, `disc_the_common_rmsh_static_pixel_shaders_disassemble`):

```text
r5 = tfetch(detail_map, uv * detail_map_xform.xy + .zw)       tf3
r4 = tfetch(base_map,   uv * base_map_xform.xy   + .zw)       tf0
albedo.rgb = base.rgb * (detail.rgb * c255.z) ; c255.z = 4.59479
albedo.a   = base.a * detail.a
oC0 = albedo * albedo_color                                   (alpha: albedo_color.w)
bump.xy = tfetch(bump_map, uv * bump_map_xform)               used as fetched: no * 2 - 1
n = normalize(x T + y B + sqrt(1 - min(x^2 + y^2, 1)) N), oC1 = n * 0.5 + 0.5
```

The shader applies no gamma: the texture fetch does, by each image's curve. The bump map is used as fetched, so the fetch returns it signed; the family maps the stored bytes with `* 2 - 1`. Guardian's bump maps are biased: their mean stored texel is about 0.5 (`diagnostics.txt`), which `* 2 - 1` maps to a flat normal.

A surface can draw near black in this family and be right: `guardian_outside_panel_b` has `albedo_color` (0.031, 0.047, 0.027), so its diffuse is dark, and its retail look is its specular and environment map, both left out.

### Two-lobe highlights on structure panels

Halo 3 shares the Halo 1 structure writer and its lightmap marker. The installed family requests probes through `WorldPass::material_probes_only` so the shared marker cannot schedule unused faces.

For opaque, charted `two_lobe_phong` surfaces with a diffuse-alpha mask, `Params::phong` keeps the two tints, powers and lighting weights. With `environment_mapping=none` it keeps the analytical and area highlights and sets the environment weight to zero. The material on Valhalla’s dam uses a separate streak map for weathering. Its metal detail normal repeats twelve times per base tile.

`h3-render/src/two_lobe_phong.wgsl` mixes the lobes by the view angle. The analytical term uses the dominant light and the green-channel energy remaining after its removal. The area term evaluates the lightmap along the reflection vector.

Under [Dynamic lighting](dynamic-lighting.md), analytical Phong and Cook–Torrance evaluate the residual dominant at its original angle and the visible sun at the live angle, with the green-channel energy test limited to the residual. Phong area and imported environment terms exchange the captured and live rays in the first two spherical harmonic bands. Terrain uses diffuse irradiance along the reflection vector. Cook–Torrance scales blended HDR cubemap radiance by the area light’s sky tint, preserving the original reflection at the authored sun and dimming it at night without repeating the direct shadow.

`world::split_reflections` selects the nearest two valid probes at each opaque part’s bounding-box centre. It splits batches where the pair changes, preserving draw order and lightmap pages. The pixel blends the two cube samples by distance to the probe positions.

The shader requests mip `4 × max(0.01, 1.01 − 0.005 × power) × env_roughness_scale`. The two dam probes have 128, 64 and 32 pixel faces. The dam's power of 10 and scale of 1 request mip 3.84, which clamps to the 32 pixel faces at level 2. `world::cube_texture` exposes exactly the [imported mip levels](lighting.md#reflection-probes).

With Dynamic lighting and Planar or Full reflections, a visible panel lit by a page or a vertex atlas with nonzero environment weight requests the [live probe](../../engine/native-render/post/graphics-options.md#the-probe). The cube approximates the scene from the camera position. `world::reflections::Panels` caches its bindings across split-screen views and reuses the material’s existing cube slots. Retail, replays and views without a complete cube use the imported pair.

The live path samples once at `(R.x, R.y, −R.z)` and caps blur at the last mip supplied by the local pair. It reverses the display transfer and camera exposure before applying the environment tint, Phong lobe tint, material weights and diffuse alpha. The capture includes moving lights and shadows. With no local pair the live path can use all mips and the fallback keeps the analytical and area terms.

| What the family leaves out | Drawn instead |
|---|---|
| Other Phong variants, textured Cook–Torrance and other specular masks | nothing |
| Constant object Cook–Torrance area tables | [Residual probe approximation](#object-lighting) |
| Standard environment maps outside these charted panels and constant dynamic objects | nothing |
| Simple (dynamic) lights' gel and specular | the diffuse arm alone ([dynamic-lighting.md](dynamic-lighting.md)) |

World materials test depth with `LessEqual`. Opaque materials write depth and draw both sides. Blended structure materials draw their front faces without writing depth ("Blend modes").

### The atmosphere

`h3-render/src/atmosphere.wgsl` turns and tints the sun for the current day, then calls `surface_scatter` in `native-render/src/surface_fog.wgsl`. The world, water and objects share its two exponential layers. An opaque translated object with no atmosphere of its own can use the view's seven atmosphere rows through [the native object pass](../../engine/native-render/objects/native-objects.md).

Retail fogs a surface in the vertex stage: every shared vertex shader (glvs `shaders\shader_shared_vertex_shaders`) runs the atmosphere routine of [objects.md](objects.md), "The sky's atmosphere", on the seven constants `c233`..`c238`, `c15`, and hands the pixel stage the extinction in `o6` and the inscatter in `o7`. The world vertex type's `static_per_pixel` (glvs compiled shader 1, slots 15 to 60) is the rigid `vertex_color_lighting`'s routine op for op. The pixel stage's `mad r0.xyz, r0, r6, r7` then takes the lit colour to `lit * extinction + inscatter` before the exposure (standard and glass; the halogram multiplies by the extinction alone). An additive `rmsh` (blend mode 1) takes the extinction alone as well (**S**: the halogram's ucode is traced, an additive `rmsh`'s is not): the blend adds the colour whatever the texel's alpha, so an added inscatter lit the whole card, its clear texels too, as a hard-edged pale rectangle (Valhalla's `clouds_hazy_wisps`, `sun_halves`, `sundisk`). `h3::reference::fogged_for`, `standard.wgsl`; test `an_additive_material_takes_no_inscatter`.

Which constants a draw takes is its material's (`0x82171968`, objects.md's table): the camera cluster's setting, setting 0 on the maps whose palettes name nothing else and the cluster's slot on the rest. The stored material carries them (`Halo3Shader::atmosphere`, `camera_atmospheres`, `h3_convert::atmosphere::drawn`). Each level picks whose fog its surfaces draw under (`h3::world::LevelFog`):

| Level's content (`content/halo3/levels/<stem>.toml`) | Scenario | Surfaces and object parts |
|---|---|---|
| `[fog]` authored | atmosphere element 0, named by every cluster | Halo 2's fog screen pass; the materials' atmosphere is not drawn (`c234.w` -1) |
| no `[fog]` | no atmosphere block, clusters at `0xff` | their material's atmosphere, in the vertex stage (`h3_scatter`) |
| no `[fog]`, the palettes name several settings | one marked element a camera slot, each cluster naming its slot at `+0x6f` | their material's atmosphere under the camera cluster's slot ("The sky's atmosphere" in objects.md) |

The marked elements draw no Halo 2 fog (density 0) and carry a fade distance of -1 (`h3_tags::shader::CAMERA_ELEMENT_FADE`; Halo 2 reads 0 or less as its default), which is how the game tells them from authored fog; Halo 2's code indexes the block from `+0x6f` unchecked, which is why the slots are elements. The game reads the scenario's atmosphere block at load (`native_render::load::scenario_atmosphere_fades`, `LevelFog::of_scenario`) and hands the choice to the world pass (`H3World::new`: the batch block's `atmosphere`, `h3::world::surface_atmosphere`) and the object parts (`h3::objects::Level::fog`, `atmosphere_of`). A sky part draws under its material's atmosphere either way.

See [notes/2026-12-06-world-atmosphere-evidence.md](notes/2026-12-06-world-atmosphere-evidence.md). CPU reference `h3::reference::atmosphere` and `fogged`; tests `valhalla_s_haze_level_fogs_a_level_path` (Valhalla's `haze_level` at hand-worked points) and `h3_world_a_surface_takes_its_material_s_atmosphere_on_a_halo_3_fogged_level`.

### Self-illumination

In [material-inputs.md](material-inputs.md#self-illumination).

### Self-illumination options

In [material-inputs.md](material-inputs.md#self-illumination-options).

### Animated parameters

In [material-inputs.md](material-inputs.md#animated-parameters).

### Colour functions

In [material-inputs.md](material-inputs.md#colour-functions).

### Detail bump and parallax

In [material-inputs.md](material-inputs.md#detail-bump-and-parallax).

### The custom shader

In [material-inputs.md](material-inputs.md#the-custom-shader).

### Map frames

In [material-inputs.md](material-inputs.md#map-frames).

### Screens

In [material-inputs.md](material-inputs.md#screens).

### Meters

In [material-inputs.md](material-inputs.md#meters).

### Albedo options and alpha test

In [material-inputs.md](material-inputs.md#albedo-options-and-alpha-test).

### Change colours

In [material-inputs.md](material-inputs.md#change-colours).

### Exposure

`g_exposure` is pixel constant c0, written each frame by default.xex 0x8216edb0 from the view's exposure; `g_alt_exposure` is c12 ([notes/2026-12-06-exposure-evidence.md](notes/2026-12-06-exposure-evidence.md)). The stops move each frame toward a target taken from the frame's measured luminance ([notes/2026-12-06-auto-exposure-evidence.md](notes/2026-12-06-auto-exposure-evidence.md)).

```text
cfxs  = scnr.camera_effects (exposure_flags bit 0: pass on to the next tag, the globals')   0x8216ae48
target = auto_exposure ? previous + auto_exposure_target - measure : exposure              0x8216b4b8
target = clamp(target, exposure_minimum, exposure_maximum)                                  0x8216b4b8
r      = min(exposure_rate, 0.05 * |stops - target|)                                         0x8216b4b8
stops  = (1 - r) * stops + r * target, once a frame                                         0x8216b4b8
g_exposure   = (0.66943 * 2^stops, 2^hdr, 1 / 2^mips, 1 / 2^mips)                           0x8216bce0, 0x8216edb0
alt   = cfxs.alt_exposure + (stops - cfxs.alt_exposure) * cfxs.alt_exposure_blend          0x8216ae48 (state.0x15c)
g_alt_exposure = (x, g_exposure.x * x, 0, 0), x = 2^(alt - stops)                         0x8244ccb8
```

`previous` is the stops at the start of the last frame's step. The stops move up only when they are below every target of the last `exposure_window` seconds (times 30 frames, 1 to 60), and down only when above every one; Guardian's window is one frame. Each `cfxs` setting has its own flags: bit 0 passes it to the next tag of the chain, and the chain's last tag, the one the globals tag names (`matg + 0x4fc`), is taken whatever its flags. Guardian's alt exposure settings pass on to `globals\default`'s, 0 and 0.3, so self-illumination draws at `0.66943 * 2^(0.3 stops)`: 0.30 times the lit colour's exposure at 2.5 stops ([notes/2026-12-06-composite-evidence.md](notes/2026-12-06-composite-evidence.md), "g_alt_exposure").

The measure is the log2 luminance of the frame before the HUD, on an 18 by 10 grid weighted by `rasterizer_globals`' `auto_exposure_weight`:

```mermaid
flowchart LR
  hdr[HDR target] -- "downsample_4x4_block_bloom: alpha = dot(exposed colour, 0.299 0.587 0.114)" --> b[288 x 160]
  b -- "downsample_4x4_gaussian x2" --> g[18 x 10]
  g -- "exposure_downsample, weight map" --> m[one half, read back next frame]
```

```text
taps     32 bilinear taps of the grid Y and the weight map w, 4 by 8 around the centre
measure  = blend * log2(1e-5 + sum(w Y) / sum(w)) + (1 - blend) * sum(w log2(Y + 1e-5)) / sum(w)
blend    = cfxs + 0x24 (auto_exposure_blend; Guardian 0.2, the globals' 0)
```

Here (`h3_render::exposure` gives the engine's `native_render::exposure` Halo 3's constants and decode; the game-neutral law, measure, reduction and stage are in [adaptive-exposure.md](../../engine/native-render/lighting/adaptive-exposure.md)):

| Part | Retail | Native |
|---|---|---|
| The law | 0x8216b4b8, once a frame at 30 frames a second | `Law::step`, once each 1/30 s of the frames drawn (`Driver::frame`, at most 4 a frame) |
| Start | not traced | **S**: the settings' `exposure`, clamped (Guardian: 1.25 stops) |
| The grid | the HDR target's exposed colour, unclamped, through a 4x4 block and two Gaussian downsamples | `exposure_reduce.wgsl` with `native-render/src/surface_transfer.wgsl`: the first game view's part of Halo 2's frame after its last stage and before the HUD (the engine's measure stage, `native_render::frame_graph::exposure`), each texel's exposed colour back from `h3_to_screen` (`2 sin(asin(v^2) / 3)`, clamped at the LDR target's 1, as `downsample_4x4_block_bloom_ldr` reads), each cell's mean |
| The measure | `exposure_downsample` | `exposure::measure` on the CPU over the grid read back, the taps' edges clamped (**S**) |
| Readback | the half the frame before wrote (8 surfaces in turn) | the newest of 3 buffers mapped once their frame's work is done |
| Camera | `g_exposure`, `g_alt_exposure` constants | the view group's camera block (`h3_camera`, `H3World::frame_write`) |

The import carries the scenario's exposure fields, the law's (`exposure_rate`, `exposure_window`, `auto_exposure_blend`: `level_packs::lightmap_bundle::Feedback`), and the alt exposure's from the scenario or the globals' `cfxs`, in the lightmap bundle's manifest (`Exposure`, `AltExposure`; `h3_convert::lighting::exposure`, `globals_camera`), with the weight map (`exposure_weights`, `h3_convert::lighting::exposure_weights`). `H3World::drive` starts the law, one for all the BSPs of a level (`Driver::shared`: each BSP is a world of its own, and the frame is measured once); `h3::world::Camera::of` is its first camera. A bundle without the law's settings takes `globals\default`'s (`GLOBALS_FEEDBACK`), one without the weight map weighs the grid evenly, and one without the alt settings draws self-illumination at `g_alt_exposure.x = 1` (`ALT_EXPOSURE`), each logged once. Guardian's: the feedback on, 1.25 to 2.5 stops, so `g_exposure.x` is 1.59 to 3.79. A bundle with no exposure draws at 1, logged (`halo3_import`).

Left out: the HDR arm of the measure (light past the LDR target's 1 measures as 1), a measure for each split-screen view (the first view's drives every view), a stereo frame's measure, the scripted exposure (`r13 + 0xe0`) and the screen effects' exposure (`state.108`).

### To the screen

Retail renders each material into two targets and composes the screen from them in a postprocess (default.xex 0x82184298; [notes/2026-12-06-composite-evidence.md](notes/2026-12-06-composite-evidence.md)):

```mermaid
flowchart LR
  m[material] -- "oC0: x = colour * g_exposure.x, sqrt under ldr_gamma2" --> ldr[LDR target, surface 0xd]
  m -- "oC1: x / g_exposure.y, sqrt under hdr_gamma2" --> hdr[HDR target, surface 0xe]
  hdr -- "squared, * g_exposure.y, over the threshold" --> bloom[bloom chain]
  ldr --> fc[final_composite]
  bloom -- "rgb, alpha 1" --> fc
  fc --> screen
```

```text
c   = ldr * bloom.a + bloom.rgb                       the LDR target as fetched, linear
c   = hue_saturation_matrix * (c, 1)                  c229..c231
c   = c * luminance(c)^(contrast - 1)                 c232, luminance = dot(c, 0.333)
x   = min(c, W)                                       tone_curve_constants (c3), W = 1
out = x * (1.5 / W + x * (0 + x * -0.5 / W^3))        1.5 x - 0.5 x^3
```

The curve's 1.5 at black (`1.4938016 / W`, `1.4938016` being `1 / 0.66943`) gives back the scale `g_exposure.x` takes out: the LDR target holds the scene at 0.669 times `2^stops`, and the curve takes the darks back to `2^stops` while it bends the rest to reach white, flat, where the target saturates (`x = 1`). Everything past that is white either way.

The native family has one target, Halo 2's frame, so it applies the per-pixel part in the material's pass: the lit, exposed colour clamped to 0..1 (the LDR target's range), the curve, then `sqrt` (the frame holds gamma 2, as the LDR target does under `ldr_gamma2`): `h3::reference::to_screen`, `h3_to_screen` in `standard.wgsl`. Left out, each with nothing drawn in its place: the bloom (the composite adds nothing and scales by 1), the hue and saturation matrix and the contrast (identity and 1 with no screen effect acting), and `gamma_correct` (`c^(1/1.95)`, 0x822a40a8, on a path not traced).

### Foliage

`shaders\foliage` (`rmfl`) is Valhalla's trees: the pines' branches (`levels\solo\100_citadel\shaders\cit_tree_leafa`, `_leafb`, on `plant_tree_pine` and `_twist`) and the BSP's `riverworld_tree_leafa` to `c`. Every retail foliage material picks `albedo=default`, `alpha_test=simple`, `material_model=default` (template `shaders\foliage_templates\_0_1_0`, blend mode 0). The standard family draws it (`h3_convert::shader::FOLIAGE`, `family_for`), read from the ucode:

| Entry point | Foliage's | Drawn as |
|---|---|---|
| albedo | byte for byte the standard `albedo=default` with the alpha test: `base * detail * 4.59479 * albedo_color`, `alpha_test_map` against 0.5 | the standard albedo and alpha test |
| static_sh, static_per_pixel, static_per_vertex, static_prt_* | one 252-byte shader: `albedo * v_diffuse * extinction + inscatter`, times `g_exposure`, no specular, no self-illumination, no bump; no `diffuse_coefficient` (lit at 1) | the standard lighting, layer coefficient 1 (the template has none) |
| dynamic_light | none | none |
| vertex (`shaders\foliage_shared_vertex_shaders`, skinned static_sh shader 18) | L2 SH irradiance per vertex from `c240`..`c249` (0.886227, -1.023328, 0.429043, -0.858086, times 1/π), no back-face normal flip; tree sway from `g_tree_animation_coeff` (`c250`) and `animation_amplitude_horizontal` (`c251`) | irradiance per pixel from the same SH (named loss); the sway below |
| Faces | two-sided | the native pipelines draw two-sided (`cull_mode: None`), no flip |

The sway is drawn in the vertex stage (`standard.wgsl` `h3_sway`, both `vs_main` and `vs_object`; the CPU form is `h3::reference::sway_offset`). The converter stores `animation_amplitude_horizontal` as `Halo3Shader::sway` (root `0x5b8`, extras bit 3), the batch block carries it in `sway` (`h3::world::SWAY`, floats 244 to 247), and the clip position of each vertex moves, the lighting and atmosphere reading it where it stood, as retail's:

```text
fx, fy = floor(u), floor(v)            the tree's per-vertex phase, in the uv's integer parts
s      = 7 fy + fx + 3
wave(x)= sin(pi (0.5 - 2 |fract(x) - 0.5|))
T      = the clock (h3_camera.z)       g_tree_animation_coeff
offset = ( (fract(1.37552 s) - 0.5) wave(1.88679 (fx + 3) + T),
           (fract(2.69542 s) - 0.5) wave(1.88679 (fx + 3) + T),
           0.3 wave(0.895015 s + T) )
position += offset * fract(u) * animation_amplitude_horizontal       world units, after the node transform
```

Evidence: [notes/2026-12-11-foliage-sway-evidence.md](notes/2026-12-11-foliage-sway-evidence.md) (`H3_VTSH_INDEX=10 cargo xtask probe h3-render-method <iso> riverworld --vtsh`). **S**: that `g_tree_animation_coeff` is the clock in seconds (the engine's `tree_animation_timer` rate is not recorded; `H3_SWAY_TIME`), that the vertex shader's uv is the converted uv with its integer parts (`h3_convert::geometry` expands the 16-bit uv across the section's bounds), and that the amplitude is the template's float in world units; the sway is not compared with a frame of the retail game.

Foliage draws in the opaque pass with an alpha test (`structure::part_kind`, `model::transparent`). Structure and object [shadow casters](../../engine/native-render/lighting/native-shadows.md#cutout-casters) read the same leaf mask. The `rmfl` root uses the `rmsh` layout (`h3-map/src/defs/rmfl.txt`).

## Blend modes

`postprocess[0].blend_mode` (+0x68) is the index default.xex's blend setter (0x82196118, a switch on 0 to 12) takes; its callers (0x8244e810, 0x82457b04) load it from the material. The setter writes Xenos `RB_BLENDCONTROL` through four helpers: enable (0x82168b98; off writes `0x00010001`, One and Zero), combine (0x82168c18, bits 5 to 7), source (0x82168c98, bits 0 to 4) and destination (0x82168d18, bits 8 to 12). The alpha fields copy the colour's unless separate alpha is on (state bit 1 at +0x2e44), which no traced path sets.

| Mode | Option | Combine | Source | Destination |
|---|---|---|---|---|
| 0 | `opaque` | off | | |
| 1 | `additive` | add | One | One |
| 2 | `multiply` | add | DstColor | Zero |
| 3 | `alpha_blend` | add | SrcAlpha | InvSrcAlpha |
| 4 | `double_multiply` | add | DstColor | SrcColor |
| 5, 7 | `pre_multiplied_alpha` (5) | add | One | InvSrcAlpha |
| 6 | | max | One | One |
| 8 | | add | DstAlpha | One |
| 9 | | add | SrcAlpha | One |
| 10 | | add | InvSrcAlpha | SrcAlpha |
| 11, 12 | | no blend written (0x8216f008, 0x8216f0a8) | | |

`h3::world::blend_state` is this table, alpha by the colour's factors. The rmt2 passes' own `alpha_blend_mode` is 0 on every Guardian template, so the material's mode is the one drawn.

A native material whose mode is not 0 is a transparent part of the BSP (`h3_convert::structure::part_kind`): it leaves the opaque pass and joins the sorted transparent list (layer 15) with the structure's own transparent parts and the objects', keyed by its bounds' centre along the view as they are (`h3::world::sort_key`, class 2, no radius), drawn farthest first (`layer_sort::transparent_order`), and before the effects, whose class 3 comes after (`layer_sort::effects_place`; [native-particles.md](../../engine/native-render/objects/native-particles.md), "Effects in the sorted order"): fire over a glass floor draws over the glass. Halo 3's own sort layer (`sort_layer`, render method `+0x36`) is not read. `native_layers_glue/h3.rs` keys them and draws each run of them at its place in the list (`H3TransparentStage`): depth tested `LessEqual`, no depth write, the mode's blend. The families cover the six named options (0 to 5); `blend_state` holds the whole table, and a mode with no blend written (11, 12) draws unblended, named in the load. A multiview pass does not draw them yet.

The [sorted queue](notes/2026-12-06-blend-evidence.md#sorted-structure-faces) sets back-face culling before drawing transparent parts. `h3::world::states` keeps the counter-clockwise fronts of blended BSP triangles, the winding that `h1_convert::structure::fix_winding` selects for the level. A folded additive sheet contributes once per visible front. Projected decals have a separate pass and keep both faces.

What a blended pixel writes (`standard.wgsl`, CPU reference `h3::reference::blended`):

| Material | Colour | Alpha |
|---|---|---|
| Any blended `rmsh` | the standard family's | `base.a * detail.a * albedo_color.a` |
| Glass (`material_model=glass`) | diffuse times the albedo's alpha ("Glass") | `saturate(albedo.a + bias + F)` |
| The halogram | its glow ("The halogram family") | albedo coverage for alpha blending, 0 otherwise |
| Mode 5 | the colour times the alpha, before the exposure | as above |

Retail writes the alpha times `g_exposure.w` (`mulsc r1.w, c0.w, r0.x`); it is taken as 1 (**S**).

### Glass

Guardian's glass is `rmsh` with `material_model=glass`, `specular_mask=specular_mask_from_texture`, `environment_mapping=dynamic`: `guardian_glass_platform` and `guardian_glass_liftroom` pre-multiplied (5), `guardian_centerplatform_glass` alpha blended (3). Its static_per_pixel (slots 166 to 196) shapes the alpha by a Fresnel curve of the shading normal against the direction to the eye (`camera_position_ps`, c16):

```text
F      = fresnel_coefficient + (1 - fresnel_coefficient) * (1 - max(N.V, 0))^fresnel_curve_steepness    167, 182 to 187 (log, mulsc, exp)
alpha  = saturate(albedo.a + F + fresnel_curve_bias)                                                     188, 193 (maxs ps), 196 (adds_prev_sat)
colour = diffuse * albedo.a  (+ specular and the cube map, left out)                                    191
colour = mode 5 ? colour * alpha : colour                                                                197
```

`h3::reference::glass_alpha`; the eye is the view's camera, `c[7].xyz` of a game view's constants (`h3::world::eye_of`, the frame group's binding 3). The specular lobes and the dynamic cube map are left out as in the standard family, so glass draws its tinted diffuse at the Fresnel alpha.

## The halogram family

Picks drawn (`h3_convert::shader::HALOGRAM`): `albedo` `default`, `constant_color` or `two_detail_overlay` (the glow reads albedo for `from_diffuse` and `self_illum_times_diffuse`), `self_illumination` `simple`, `illum_detail`, `self_illum_times_diffuse`, `multilayer_additive`, `plasma`, `from_diffuse` or `scope_blur`, any of the six blend modes, `warp` `none` or `from_texture`, `overlay` `none`, `additive`, `additive_detail`, `multiply_and_additive_detail` or `multiply`, `edge_fade` `simple` or `none`; `misc` any. The same WGSL draws it (the batch's halogram flag) on the structure, the sky and objects (`h3::objects`): no lighting, its self-illumination faded from edge to centre (static_per_pixel, slots 13 to 23):

```text
t     = |N.V|^edge_fade_power                                                        16, 17 to 19 (log, mulsc, exp)
fade  = lerp(edge_fade_edge_tint, edge_fade_center_tint, t)                          18, 20
glow  = self_illum_map * self_illum_color * self_illum_intensity * g_alt_exposure.x  14, 17, 19
out   = sqrt(tone(clamp(glow * fade * exposure, 0, 1))), alpha 0                     21, 23, max oC0.xyz0
```

`h3::reference::edge_fade`. Then `mul r0.xyz, r0, r6` (slot 22): the glow times the atmosphere's extinction, with no inscatter ("The atmosphere").

### The halogram's options

The options past `simple`, each traced from a retail halogram's static_per_pixel ([notes/2026-12-11-halogram-options-evidence.md](notes/2026-12-11-halogram-options-evidence.md)):

| Option | Maps | Draws |
|---|---|---|
| `self_illumination=illum_detail` | `self_illum_map`, `self_illum_detail_map` | The standard two-map glow with the halogram’s edge fade and blend mode. Cortana uses it for the additive shafts of light and the central console. |
| `self_illumination=plasma` | as the standard family's | the same glow, then the edge fade (`powerup_plasma`, `sentinel_aggressor_shield`) |
| `self_illumination=from_diffuse` | `base_map`, `detail_map` | the albedo entry point's colour times the colour, intensity and the edge fade (`island_water_edges`, a sky) |
| `self_illumination=scope_blur` | `self_illum_map` | "Self-illumination options" |
| `overlay=additive` | `overlay_map` | `glow * g_alt_exposure.x + overlay_map * overlay_tint * overlay_intensity` before edge fade (`editor_gizmo`, static_per_pixel slots 17, 21 and 25) |
| `overlay=additive_detail` | `overlay_map`, `overlay_detail_map` | `glow * g_alt_exposure.x + overlay_map * overlay_detail_map * 4.59479 * overlay_tint * overlay_intensity`, the overlay not scaled by the exposure term |
| `overlay=multiply_and_additive_detail` | the same and `overlay_multiply_map` | the glow times the multiply map's rgb, then as `additive_detail`; the fade multiplies the sum (`guardian_halogram`) |
| `overlay=multiply` | `overlay_map` | the glow times `overlay_map * overlay_tint * overlay_intensity` (`waterfall_mist`) |
| `warp=from_texture` | `warp_map` | the self-illumination's coordinates `uv + (warp_amount_x * warp.r, warp_amount_y * warp.g)` before the map's transform, every layer of a multilayer glow reading from them (`jitter_dataplate`); the amounts are functions of the object's `phantom_power`, which the renderer has no value of, so they stay at their constants |

The overlay maps reuse the second, alpha-test and multiply texture slots, while warp uses layer 3's base slot. Avalanche's wispy snow uses `two_detail_overlay` with two independently scrolling details and an overlay mask for alpha coverage. The converter rejects combinations with `overlay` or plasma because they need the same texture slots. An opaque halogram keeps the atmosphere's inscatter (`mad r0.xyz, r0, r6, r7`) and a blended one takes the extinction alone.

## The terrain family

Picks drawn (`h3_convert::shader::TERRAIN`): `material_0` to `material_2` each `diffuse_only`, `diffuse_plus_specular` or `off`; `material_3` `off`, `diffuse_only_(four_material_shaders_disable_detail_bump)` or `diffuse_plus_specular_(four_material_shaders_disable_detail_bump)`; not all four off. `blending` and `environment_map` take any option.

Every `rmtr` of Guardian and Riverworld is drawn; Riverworld's ground, snow, cliff and water bank have a fourth material. Each drawn layer reads `base_map_m_<i>`, `detail_map_m_<i>` and `bump_map_m_<i>`; a `diffuse_plus_specular` layer (either `material_3` specular option too) also reads `diffuse_coefficient_m_<i>`, a `diffuse_only` one lights at 1. An off layer between drawn ones keeps its place, undrawn (flag bit `4 + i` clear). The stored `albedo_color` is `global_albedo_tint.x` in red, green and blue.

The same pass and WGSL as the standard family, the layers mixed as the retail `rmtr` albedo and static_per_pixel entry points mix them (`disc_the_level_rmtr_pixel_shaders_disassemble`; Riverworld's four-material sets in [notes/2026-12-06-riverworld-materials-evidence.md](notes/2026-12-06-riverworld-materials-evidence.md)):

```text
w_i      = blend[i] / sum(blend over the drawn layers)            blend r, g, b, a for layers 0 to 3
             dp4 with 1 (four layers), dp3 of the drawn three, adds r, g (two), rcp
             a layer with w_i <= 0 is skipped (cndgt / setp_gt); a sum of 0 skips every layer (rcp inf: NaN weights)
albedo   = sum(w_i * base_i * detail_i) * (global_albedo_tint.x * 4.59479)     mul r0.x, c99.x, c255.z
xy_i     = signed(bump_i.xy) + signed(detail_bump_i.xy)           missing detail contributes zero
z_i      = sqrt(1 - saturate(dot(xy_i, xy_i)))
n        = T/B/N * normalize(sum(w_i * (xy_i, z_i)))
diffuse  = sum(w_i * diffuse_coefficient_i)                       static_per_pixel: mad r2.w, w1, diffuse_coefficient_m_1, w0
out      = sqrt(max((albedo * E / pi * diffuse + highlights + env) * exposure, 0))
```

`h3_convert::shader::stored` takes `detail_bump_m_<i>` and its UV transform from each drawn layer's texture bindings. The albedo program adds both signed samples before reconstructing Z. Only four active materials disable detail bumps. A blend with layer 0 off and layers 1–3 drawn can use all three detail normals. The blend map's alpha still weights layer 3.

`h3_render::world::batch_group` puts these maps into the highest unused layer's three texture slots, in blend channel order skipping that layer. The same slots carry their UV transforms.

The batch's `ext.w` is the unused layer index plus one, or zero without detail. A bump flag of 2 reads the extra normal. Missing maps leave the layer's original normal intact. This keeps the 16 sampled textures and the same bind group for all families.

Where every weight is 0 the family draws black and lights the interpolated normal (retail's normal is NaN there). For specular layers, `terrain_specular.wgsl` combines [area and directional highlights](notes/2026-12-14-terrain-highlights.md) using the mixed normal, texture alpha and the diffuse shadow sample.

A terrain's `environment_map` (`per_pixel` or `dynamic`) reflects a cube map the shading normal reflects the eye vector in, lit by the SH irradiance along the reflection (`h3::reference::terrain_environment`, `standard.wgsl`'s `env_add`):

```text
R      = reflect(-V, N)                                            world space
cube   = environment_map sampled along R                           rgb, and its alpha as a strength
E_R    = SH irradiance of the light probe along R                  the lightmap's, as the diffuse term's
k      = sum(w_i * environment_specular_contribution_m_i)          the layers' weights as above
s      = sum(w_i * fresnel_curve_steepness_m_i)
F0     = sum(w_i * specular_tint_m_i)
F      = F0 + (1 - F0) * (1 - N.V)^s                               Schlick
env    = E_R / pi * cube.rgb * env_tint_color * cube.a * k * F     added to the diffuse and the glow, before the atmosphere
```

The converter stores the cube, the tint and each layer's three values (`h3_tags::shader::TerrainEnv`, root `0x550`); a cube is a six-face bitmap the pack stacks down one texture as a water cube is (`h3_convert::textures::terrain_cubes`), and the render makes a cube texture of it (`h3::world::cube_texture`, binding 15 of the batch group; a material with none binds a black cube). The formula is read from retail's static_per_pixel microcode for `rmtr` with `environment_map=per_pixel` (the `$H3_RMTR_UCODE_OUT` dump): the SH irradiance of the reflection over pi times the cube times `env_tint_color` and the cube's alpha, weighted by the layers' contribution and a Schlick Fresnel. **S**: the specular tint as Schlick's F0; the cube read at its top level (retail picks a level by roughness); a cube's face orientation taken as the world's (+x, -x, +y, -y, +z, -z); the sun's live share not added to `E_R`.

| What the family leaves out | Drawn instead |
|---|---|
| Local simple lights' highlights | diffuse response |
| a `dynamic` `environment_map`'s cube made at run time | the cube bitmap the material names (the converter names it as an approximation, `shader::approximations`) |

`disc_the_level_rmtr_pixel_shaders_disassemble` (`h3-map`) writes each level `rmtr` option set's albedo and static_per_pixel shaders to `$H3_RMTR_UCODE_OUT`. `disc_the_level_rmsh_variants_and_rmhg_pixel_shaders_disassemble` writes every other level `rmsh` option set's and the `rmhg` sets' to `$H3_VARIANTS_UCODE_OUT`: the spec for the variants still drawn as placeholders. `disc_the_character_materials_list_their_refusals_and_disassemble` (`h3-convert`) lists every `objects\characters\` render method of `$H3_UCODE_MAP` (default `riverworld`) with its family or refusal, and writes the refused and `four_change_color` sets' albedo, static_per_pixel and static_sh shaders to `$H3_CHARACTER_UCODE_OUT`.

## The decal family

A `decs` decal system holds an `rmd ` render method inline; its scenario decals are geometry projected onto the structure at conversion and drawn by the decal family (4) through the same WGSL ([decals.md](decals.md)). A standalone `rmd ` tag an object model's material names (a barrel's `military_decals`) takes the same family (`shader::family_for`, `shader::native_of`, `shader::find`), its geometry the model's own with no fade. The object loader (`h3_render::objects::H3Objects::add_model`) accepts these parts alongside standard and halogram parts. They use the object's palette and change colours in the shared fragment stage.

| Category | Drawn |
|---|---|
| `albedo` | `diffuse_only`: `base_map * albedo_color`; `change_color` (`mp_personal_decals`, the Spartan's and the Elite's) |
| `blend_mode` | the six named modes ("Blend modes"); multiply and double multiply blend by the albedo |
| `bump_mapping` | `leave`, `standard`; `standard_mask` as `standard` |
| `tinting` | `none`; `fully_modulated` (`elite_inscriptions`, the Scorpion's `no_step`) |
| `render_pass`, `specular` | any; lit by the surface's light, no specular |

`change_color` (`Albedo::DecalChangeColor`) has no base map: its `default` pixel shader reads `change_color_map` (the second map) and gives `(m.r * primary + 1 - m.r) * (m.g * secondary + 1 - m.g) * (m.b * tertiary + 1 - m.b)` with the object's change colours ("Change colours"), alpha `m.a * fade`. `tinting=fully_modulated` (`Albedo::DecalFullyModulated`) gives `base * lerp(tint_color, 1, |base.rgb| / sqrt 3) * intensity`, alpha `base.a * fade` (`tint_color` is the albedo colour, `intensity` rides in the first mask colour). Both are `h3::reference::decal_albedo` and `standard.wgsl`'s decal arm; the two together are refused (`family`).

`albedo=emblem_change_color` (`mc_emblem`, `elite_emblem`) is not drawn: its shader reads the emblem sheet (`ui\halox\common\common_bitmaps\emblems`) at the player's foreground and background frames, coloured by the player's three emblem colours, and an object's draw carries the four change colours only. It stays the placeholder, named with that reason (`shader::refusal_note`).

Other picks leave the system undrawn, named in the import report (`h3_convert::decals::family`).

## In the world pass

`h3_render::world::H3Look::read` checks the group and reads each `rmsh` root through `tags_material::ShaderLibrary::stored_bytes`. The world, object, first-person and shadow passes share this reader. Other groups continue to their own readers. A damaged `rmsh` stays with the Halo 3 family and reports an error.

In `crates/extensions/level-imported/src/halo3.rs`, `h3_render::world::install_in` registers the structure materials and resolves textures by key through `pack_image`.

The renderer selects the shipped [lightmap import](lighting.md) by structure checksum (`level_imported::Structure::light`). If it is missing, the family draws in white light and logs it.

A cluster part of a blended material is not in the opaque batches: the glue lists it (`Ready::h3_transparents`) and the sorted list draws it ("Blend modes"). It uses the same imported lightmaps.

`H3World` (`h3_render::world`) is a `native_render::family::ShaderFamily` and shares the engine's view block (`family::frame_bytes`), frame uniform and world-pass hooks (`ProgramSet::family_batch`, `family_described`, `family_pipelines`, [h1-shaders.md](../../engine/native-render/h1-shaders.md)). A batch binds a uniform block (the maps' curves, the drawn layers, each layer's transforms, coefficient and bump flag), twelve maps (three per layer: white, grey 128, flat when absent; bindings 1 to 12), the blend map (white when absent; 13) and the page's four SH layers as one array texture of four layers (`h3::world::sh_texture`, binding 14, as retail's `lightprobe_texture_array`), or a 1 x 1 mean lit texel for a part with no page. That is 14 sampled textures a stage, under the 16 the device grants by default.

The shared program (`standard.wgsl`) uses material flags and fields to select terrain blending, halogram shading, Fresnel, edge fade and blending. The 312 floats in `world::BATCH_FLOATS` include change colours at 112, decal fade at 128, atmosphere at 132, glow at 160, animation at 176, bump and parallax at 196, scrolling at 260, Phong at 284 and Cook–Torrance at 300. The sorted pass writes the view and eye blocks (`H3World::view_write`) and reads the world camera block at binding 2, with the eye at binding 3 for atmosphere. Pipeline keys include family, blend mode, fragment entry, target formats and stencil state.

For opaque structure parts, `world::Fragment::of` selects a fragment entry from `opaque.wgsl`. Plain one-layer materials use `fs_solid`, two-lobe panels use `fs_panel`, terrain uses `fs_ground` and one-layer diffuse cutouts with a simple alpha map, flat normal and no parallax use `fs_cutout`. Glow, decals, blended materials and other combinations use the general entry. All share `standard.wgsl`’s `h3_diffuse` for sun, shadow and local light lookups.

The cutout entry reads alpha first. It computes gradients across the whole quad before discarding fragments below 0.5. The surviving fragments use these gradients for the base, detail and page reads so the texture footprint stays continuous across leaf edges. Wind and vertex lighting use the same vertex stage as the other entries.

Terrain reads its blend map first. It computes derivatives of each transformed coordinate before testing the channel weight and passes them to `textureSampleGrad`. A zero weight skips the corresponding base, detail and normal reads. When `ext.w` selects a spare triplet for detail normals, each normal follows the weight of its receiving channel.

In a planar reflection or a live cube face, terrain normals fade to the mesh normal between 12 and 36 world units from the reflected eye. Beyond 36 units the shader skips both normal maps per active layer. It keeps the blend, albedo, lighting and shadow lookups. The main camera keeps full terrain detail.

One-layer materials reuse the other slots for albedo options, self-illumination, alpha testing and overlays. Vertex-lit parts and object probes carry the four SH rows in the interpolators and skip the lightmap texture reads.

The maps' sampler (`h3::world::wrap_sampler`) is in the view group, one group per Texture Filtering row: its anisotropy is the row's clamp, 1 at Retail, as Halo 2's plain world fetches are raised.

## What the ports need

| Need | Families | Source |
|---|---|---|
| Albedo pass (albedo, normal targets) | `rmsh`, `rmtr`, `rmhg` | each option set's albedo entry point |
| SH lightmap lighting | `rmsh`, `rmtr` | static_per_pixel ([lighting.md](lighting.md)) |
| Per-object SH (10 constants + dominant) | objects, instances | static_sh (diffuse drawn from the probe at retail's first ray, "Object lighting") |
| Other Phong variants and area specular | Other `rmsh` masks | static_per_pixel |
| Dynamic cube maps, blend, roughness LOD | `rmsh` dynamic (53) | static_per_pixel |
| Simple lights loop | every lit family | dynamic_light (diffuse drawn, [dynamic-lighting.md](dynamic-lighting.md); gel and specular not) |
| Glass's specular and dynamic cube map | `rmsh` glass (3) | static_per_pixel |
| Morph blend of up to three materials | `rmtr` | albedo, static_per_pixel |
| Decal palettized, emblem and the other tinted albedos | `rmd ` | `default` |

## Global materials and material effects

`h3_convert::materials` (`crates/games/h3-convert/src/materials.rs`) indexes a surface name by Halo 3's own global material first, then by `TABLE` (a Halo 3 name to the Halo 2 global of the same substance), then by Halo 2's own name. The material effects (`foot`) name surfaces Halo 3's globals do not list; `soft_terrain_sand`, `soft_inorganic_plastic`, `soft_tough_armor` and `soft_floodflesh_carrierform` take Halo 2's `tough_terrain_sand`, `tough_inorganic_plastic`, `tough_inorganic_armor_hum` and `tough_floodflesh_carrierform`, so their effects and sounds convert instead of being dropped as "no Halo 2 global material".

A global material's own `material_effects` (`foot`) is not converted: Halo 2's alias material keeps its retail ones, a by-design loss. Halo 3's carry through each object's own `foot` (a biped's, a vehicle's, a weapon's `item.obje.material_effects`, a projectile's material responses), converted with the object (`Cx::foot`). A render water ripple part of a material effect is Halo 2's retail water ripple decal ([weapons.md](weapons.md), "Effects and sounds"). A vehicle's own `foot` (`obje +58`) plays only for its body's contacts: a friction point's contact (Halo 2's, and a registered step's wheel) plays the tyre material's `material_effects`, so that alias material's retail `foot` is the one a converted vehicle's tyres play: kind 14 rolling or 13 skidding on the global material under it (`1883e0`), the sounds as loops on the vehicle and the effects following the point until the contact ends (`sim_vehicle::step_material_effect`; [h1/physics.md](../h1/physics.md), "Outputs to animation and effects").

## Evidence

[notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tests have run only as a Python mirror of the code against the file, not as the Rust tests.
- The string-id set table is from Assembly's retail description; only Guardian's names were checked.
- The camera cluster's setting changes whole at a cluster boundary: retail's blend between settings is not traced. A split-screen game takes the main view's cluster for every view. At most four settings a map; the decal and water families draw none (water takes slot 0 if it draws any), and translated object materials receive the [camera atmosphere](../../engine/native-render/objects/native-objects.md) on scene colour layers. Separate light-volume and sorted transparent draws lack that transfer.
- That the halogram's `rmdf` names the same shared vertex shaders as `rmsh` (its `o6` read as the extinction).
- The fetch's gamma (**S**): that it follows each image's `curve`, the gamma-2 curve as `c * c` (Xenos fetches a piecewise-linear gamma), and `unknown` read as gamma 2.
- Exposure (**S**): the luminance feedback's start and its measure of Halo 2's LDR frame ("Exposure"); the law, the clamp, the scale, the weight map and the settings are retail's. No scripted exposure (the TLS block at `r13 + 0xe0`, zero on a multiplayer map as far as read). The output's `sqrt` follows `ldr_gamma2` into Halo 2's frame.
- `disc_guardian_renders_through_the_standard_family` writes `diagnostics.txt` beside its pictures: each native material's family, `albedo_color`, blend map and layers (coefficient, bump, transforms), each map's curve and mean texel before and after it, the bundle's mean light, the exposure, the pack's size and the coverage by triangle area per option set.
- Culling follows the sorted pass for supported blended BSP materials. Per-material overrides and other passes' cull modes are untraced.
- Blend (**S**): the blended alpha is written as if `g_exposure.w` were 1; separate alpha blending (0x2e44 bit 1) is taken as off; the sort key is Halo 2's (class 2, the bounds' centre), not Halo 3's own transparent sort, which is not traced. Glass takes the atmosphere as the standard family does (slot 195), before its alpha scales the colour.
- `g_alt_exposure`: the settings and the formula are retail's; a Guardian imported before the alt settings were read draws self-illumination at 1 until it is imported again.
- To the screen (**S**): the LDR target's format and whether the hardware ungammas the composite's fetch are not traced; the composite is taken to read it linear (the depth-of-field variant squares it under `ldr_gamma2`, the plain one does not). The frame takes the curve's output as `sqrt`, as the LDR target under `ldr_gamma2`; retail's front buffer format and `gamma_correct`'s path (`c^(1/1.95)`) are not traced. The hue and saturation matrix is taken as the identity with no screen effect (its TLS block at `r13 + 0x21c` is not read). No bloom.
- The alpha test's reference (**S**): in the render state, not the ucode; taken as 0.5.
