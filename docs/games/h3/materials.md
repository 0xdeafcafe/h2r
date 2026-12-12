# Halo 3 materials: Guardian's four families, and what a port needs

Status: Partly built (slice 11 of [import.md](import.md)). Spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. Two native families draw, `rmsh` standard (albedo, SH diffuse and dynamic lights' diffuse; no specular or environment maps) and the `rmhg` halogram; a material whose blend mode blends (glass, the halogram) draws in the sorted transparent pass with retail's blend state ("Blend modes"). It writes the frame through final_composite's tone curve ("To the screen"); bloom is not drawn. The self-illumination options `plasma`, `3_channel_self_illum` and `multilayer_additive` and the `rmcs` custom shader draw natively ("Self-illumination options", "The custom shader"). Every other option set and family, and most materials, draw the placeholder.
Code: `crates/games/h3-map/src/material.rs` (`census`), `h3-map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `h3-map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`; `crates/games/h3-convert/src/shader.rs` (`family`, `stored`, `Chart`), `crates/games/h3-tags/src/shader.rs` (`Halo3Shader`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`halo3_shader`), `crates/games/h3-render/src/` (`standard.wgsl`, `world.rs`, `reference.rs`), `crates/extensions/game-render/src/native_world_glue.rs` (`Drawn::Halo3`, `halo3_bundles`), `native_layers_glue/h3.rs` (the transparent parts in the sorted list). Tests: `h3-map/src/shader_tests.rs`, `h3-convert/src/{shader_tests,render_tests}.rs`, `formats/tags-material/src/shader_tests.rs` (`stored_bytes_are_the_root_of_the_named_group`), `h3-render/tests/h3_world.rs`, `game-render/src/native_layers_glue/h3.rs`; disc tier `cargo xtask test --disc -p h3-map -p h3-convert`.
Switch: none. Census and the commonest shader's disassembly: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md); the composite: [notes/2026-12-06-composite-evidence.md](notes/2026-12-06-composite-evidence.md); the blend states and the blended pixel shaders: [notes/2026-12-06-blend-evidence.md](notes/2026-12-06-blend-evidence.md); foliage and the counter's map frames: [notes/2026-12-06-interleaved-foliage-counter-evidence.md](notes/2026-12-06-interleaved-foliage-counter-evidence.md).

Status: Partly built (slice 11 of [import.md](import.md)). Spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. One native family draws, `rmsh` standard (albedo, SH diffuse and dynamic lights' diffuse; no specular or environment maps), on the world BSP and on object models (scenery, weapons, the Spartan and the first person), the objects lit by an SH probe ("Object lighting"). It writes the frame through final_composite's tone curve ("To the screen"); bloom is not drawn. The self-illumination options `plasma`, `3_channel_self_illum` and `multilayer_additive` and the `rmcs` custom shader draw natively ("Self-illumination options", "The custom shader"). Every other option set and family, and most materials, draw the placeholder.
Code: `crates/games/h3-map/src/material.rs` (`census`), `h3-map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `h3-map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`; `crates/games/h3-convert/src/shader.rs` (`family`, `stored`, `Chart`), `crates/games/h3-tags/src/shader.rs` (`Halo3Shader`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`halo3_shader`), `crates/games/h3-render/src/` (`standard.wgsl`, `object.wgsl`, `world.rs`, `objects.rs`, `probe.rs`, `reference.rs`), `crates/extensions/game-render/src/native_world_glue.rs` (`Drawn::Halo3`, `halo3_bundles`), `native_objects_glue.rs` (`h3_look`, `h3_parts`), `native_first_person_{load,glue}.rs`, `crates/engine/render-bridge/src/native_scene_lists/setup/viewmodels.rs` (`take_first_person_natives`). Tests: `h3-map/src/shader_tests.rs`, `h3-convert/src/{shader_tests,render_tests,model_tests}.rs`, `cmd-h1/src/h3_store_level_tests.rs` (`object_methods`), `native-render/src/h3/{objects,probe,reference}.rs`, `formats/tags-material/src/shader_tests.rs` (`stored_bytes_are_the_root_of_the_named_group`), `h3-render/tests/h3_world.rs`; disc tier `cargo xtask test --disc -p h3-map -p h3-convert`.
Switch: none. Census and the commonest shader's disassembly: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md); the composite: [notes/2026-12-06-composite-evidence.md](notes/2026-12-06-composite-evidence.md).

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

| Piece | Where | Rule |
|---|---|---|
| Option set | `rm*.options` (`short` each) | one index a category in `rmdf.categories` order; missing is 0 |
| Template | `rm*.postprocess[0].shader_template` | one per option set on Guardian |
| Entry points | `rmt2.available_entry_points` | may name one with no pixel shader (`shadow_generate`) |
| Shaders of one | `pixl.entry_points[e]` | `start_index`, `count` into `compiled_shaders`; `shader::pixel_entry_point` |
| Compiled shader | `compiled_shaders[i].runtime_shader` | D3D object (0x28 pixel, 0x368 vertex), then the container; word at +0x10 is the data address |
| Parameter names | `xenon_constants` | string id, register start and count, set (bool, int, float, sampler) |
| String ids | header +0x158 | set (bits 16..24) and index (0..16) to a global index: `string_index` |

Sampler `s<n>` is texture fetch constant `tf<n>`; a pixel shader's bool `b<n>` and loop `i<n>` are `b<n+128>` and `i<n+16>` in the microcode.

## The stored material

A level `rmsh`, `rmtr` or `rmhg` a native family covers is stored under its own key of group `rmsh` (`h3_tags::shader`), a fixed-size root (`h3_tags::shader::ROOT`) naming the converted maps: up to four layers of base, detail and bump map, the terrain's blend map, a standard material's self-illumination, albedo option (with its second and third maps) and alpha test, the blend mode, glass's Fresnel values, the halogram's edge fade and a sky material's atmosphere ([objects.md](objects.md), "The sky's atmosphere"). Every other material stays a copy of Halo 2's `shaders\invalid` under a `shad` key, named in the import's errors with the category that refused it.

| Offset | Field | From |
|---|---|---|
| `0x00` | `u16` family (1 standard, 2 terrain, 3 halogram, 4 decal) | group and picks (`h3_convert::shader::family_for`) |
| `0x02` | `u16` flags: bit `i` layer `i` draws its bump map, bit `4 + i` layer `i` drawn, `i` 0 to 3 (the layers run to the last drawn), bit 8 self-illuminated, bit 9 `illum_detail`, bit 10 `self_illum_times_diffuse`, bit 12 alpha tested, bit 13 lit per vertex, bit 14 glass's alpha, bit 15 the edge fade | `bump_mapping`, `material_<i>`, `self_illumination`, `albedo`, `alpha_test`, the chart, `material_model=glass`, `edge_fade=simple` |
| `0x04` | `i32` lightmap page, -1 none | the key's chart |
| `0x08` | `albedo_color` (terrain: `global_albedo_tint.x` in red, green, blue; 1 in alpha), 4 `f32` | `postprocess[0].float_constants` by the template's names |
| `0x18` | blend map transform (scale x, y, offset x, y) | `blend_map`'s transform constant |
| `0x28` | `u64` blend map key, 0 none | `blend_map` |
| `0x30 + 0x50 i` (`i` 0 to 2), `0x200` (layer 3) | layer `i`: base, detail, bump transforms (3 x 16 bytes); base, detail, bump keys (3 x `u64`); `diffuse_coefficient` | standard: `base_map`, `detail_map`, `bump_map`; terrain: `base_map_m_<i>`, `detail_map_m_<i>`, `bump_map_m_<i>`, `diffuse_coefficient_m_<i>` |
| `0x120` | self-illumination: colour (4 `f32`), map and detail map transforms, their keys (2 x `u64`), intensity | `self_illum_color`, `self_illum_map`, `self_illum_detail_map`, `self_illum_intensity` |
| `0x164` | `u32` blend mode ("Blend modes") | `postprocess[0].blend_mode` (+0x68) |
| `0x168` | `u32` the albedo option (`h3_tags::shader::Albedo`: 0 default, 1 `constant_color`, 2 `two_detail`, 3 `color_mask`, 4 `two_change_color`, 5 to 8 the detail-mixing options, 9 `four_change_color`) | `albedo` |
| `0x170` | albedo option: `albedo_color2`, `albedo_color3`, `neutral_gray`; second map and alpha test map transforms, their keys | `color_mask_map`, `detail_map2` or `change_color_map`, `alpha_test_map` |
| `0x1d0` | glass: Fresnel coefficient, curve steepness, curve bias (3 `f32`) | `fresnel_coefficient`, `fresnel_curve_steepness`, `fresnel_curve_bias` |
| `0x1dc` | the halogram's edge fade: edge tint, centre tint (2 x 3 `f32`), power | `edge_fade_edge_tint`, `edge_fade_center_tint`, `edge_fade_power` |
| `0x350` | the self-illumination's animated parameters: 5 ramps of (from, to, period) `f32`; period 0 still | `parameters[].animated_parameters` ("Animated parameters") |
| `0x1f8` | `self_illum_times_diffuse`'s blend (`f32`, flag bit 10) | `primary_change_color_blend` |
| `0x1fc` | the self-illumination map's frame input (`u16`, `h3_tags::shader::FrameInput`; 0 none) | the `self_illum_map` texture's `frame_index` overlay ("Map frames") |
| `0x250` | a decal's distance fade, start and end (2 `f32`; second flags at `0x16c`, bit 1) | the `decs` `distance_fade_range` ([decals.md](decals.md)) |
| `0x640` | a waterfall's scrolling layers (extras bit 6): 6 ramps of (from, to, period) `f32`, the translation x and y of `waterfall_layer0` to `2`; period 0 still | the layers' animated types 5 and 6 ("The custom shader") |

A key is FNV-1a 64 of the lower-cased bitmap path (`h3_tags::shader::map_key`), from `postprocess[0].textures`. A material's key is its path plus `@page<p>` or `@vertex` (`h3_convert::shader::Chart`): one slot per chart ([lighting.md](lighting.md), "Draw to chart"). The level step (`halo3_shader`) finds the `rmsh`, `rmtr` or `rmhg` by name (`h3_convert::shader::find`) and writes the root. A built map carries no Halo 3 bitmap.

A key is FNV-1a 64 of the lower-cased bitmap path (`h3_tags::shader::map_key`), from `postprocess[0].textures`. A material's key is its path plus `@page<p>`, `@vertex` or `@none` (`h3_convert::shader::Chart`): one slot per chart ([lighting.md](lighting.md), "Draw to chart"). The level step (`halo3_shader`) finds the `rmsh` or `rmtr` by name (`h3_convert::shader::find`) and writes the root. A built map carries no Halo 3 bitmap.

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
| Part | a part whose material is a stored Halo 3 shader leaves the item walk (`first_person_items::Native`, `ModelPart.native` by `native_objects_glue::is_family`) |
| Parts the pass does not draw | the standard and halogram families draw on an object; a part of another family is named once at its model's load (`halo 3 part not drawn`) and the frame leaves it out as Halo 3's (`H3Objects::unsupported`), never handing it to the Halo 1 family |
| Vertices | the game's stream formats read to `h3::objects::ObjectVertex` (position, tangent frame, texture coordinate, up to four nodes and weights; `h3::objects::vertices`) |
| Skinning | each vertex blends its nodes' palette rows by weight (`object.wgsl`, `vs_object`); a rigid part has one node at weight 1 |
| Maps | The active BSP's pack wins. For missing maps and on Halo 1 or 2 levels, `h3_render::objects::textures` resolves the exact bitmap key in the sandbox's exported packs. A material's group is made at its first draw in a level. |
| Pass | `H3Objects` in the objects' opaque slot (`ObjectStage`, `Pass::Objects`); the first person's after its layer 3 in the transparents slot (`Pass::FirstPerson`) |
| First-person depth | `native_first_person_glue::h3_draws` groups parts by the Halo 2 record's bit 11. The arms and held model use the view's auxiliary rows and clip range through `object_program_gpu::aux_for_display`. `ObjectStage::set_aux_depth` follows the blended camera. The look-down body keeps world depth. |
| Per-draw constants | a draw's palette (storage), probe and atmosphere (uniforms) are one blob in the submission's upload ring (`ExternalAttachments::uploads`, `SubmissionUploads::stage_aligned`), each part on the device's offset alignment; the draw group (group 2) has three dynamic offsets and is made once for a ring buffer and a palette class (`draw_slots::Groups`). A palette is padded to 64, 128, ... 4096 rows (at most twice its size; more is cut and named once). A settled scene creates no buffer or bind group per draw; per view it makes the frame block's buffers and group (`h3 object frame`, about five objects). A transparent view's block copy reads the same ring (`Transparents::encode`) |
| Fragment | `standard.wgsl`'s, the batch's `params.y` 3: albedo and the probe's irradiance, then the world's exposure and tone curve |
| Change colours | the object's four, as Halo 2 gives its own objects' shaders ("Change colours"); a material that reads them has a material group per colour set |
| Blended | a material whose blend mode blends draws after the stage's opaque parts, with its blend and no depth write, in the order given (not in the sorted transparent list) |
| Not drawn | `rmtr` and other families on objects; a multiview pass (logged once) |

## Object lighting

Retail lights an object by `static_sh` (entry point 7): ten pixel constants `c1`..`c10`, also vertex `c240`..`c249`, packed by `0x82179f40`. They are a third-order SH, nine coefficients a channel: bands 0 and 1 as stored, from the lightmap texel a ray from the object hits (`0x8215d3a0`, called by `0x8215ca08`; a page read by `0x822b7ec0`, a per-vertex stream by `0x8215f128`), and band 2 made as `I · Y2(d)` (`0x82161ff0`) with `d = normalize(−lum L11, −lum L1-1, lum L10)` and `I` the dominant light's intensity. There is no clamped-cosine term of the dominant light; it feeds the specular only.

Guardian's `scenario.probes` block is empty (its instances' policies: 426 per vertex, 51 per pixel, 2 single probe), so the converter has no probe to carry. The stand-in (**S**): `h3::probe::Probes::at_sphere` casts retail's first ray (`0x8215cee8`: from the sphere centre plus `max(R, 0.05)` straight down `10 · max(R, 0.4)`; [dynamic-lighting.md](dynamic-lighting.md), "Object probes") and takes the first Halo 3 lightmapped BSP surface it hits, its page's SH bilinear at the hit or its per-vertex chart's by barycentric weights, the BSP's mean texel when nothing is under it. One probe lights the whole object; the first person's is the owner's centre.

The probes are the bundle's the Lighting row picks, the level's own or ours (`objects::Level::probes`; [lighting.md](lighting.md), "Our bake"), so every object on the level, Halo 1, 2 or 3, is lit by the bundle the level shows.

On a Halo 1 or Halo 2 level, Halo 3 objects use the host record described under [Object materials](#object-materials) and the default camera exposure (`objects::object_camera`). The animation clock continues independently of the last Halo 3 world. The previous level’s [local lights](dynamic-lighting.md) stay with that level.

The irradiance (`h3::reference::probe_irradiance`, `h3_probe_irradiance`):

`E(n) = 0.886227 L00 + 1.023328 (−n.x L11 − n.y L1-1 + n.z L10) + 0.3125 P2(n · d) I`, with `P2(c) = (3c² − 1) / 2`.

Left out: the render setup's scale `max(1, floor / Σ lum)` (the floor at object `+0x200` is not carried), the `static_prt_*` entry points' PRT (no PRT stream is carried), the specular, and retail's other rays, object hits and temporal cache ([dynamic-lighting.md](dynamic-lighting.md), "Object probes"). The view's dynamic lights and, under Lighting Dynamic, the live sun light objects as they light the level ([dynamic-lighting.md](dynamic-lighting.md)).

### Halo 2 and Halo 1 objects

A part drawn by Halo 2's translated object passes (a Halo 2 object, or a converted Halo 1 one: the Halo 1 sandbox's weapons, hands and vehicles, whose `soso` shaders convert to `shad`) reads Halo 2's lighting record. The level's `ltmp` names no lightmap bitmap (`h3_convert::structure`, `lightmap_bitmap` null), so Halo 2's sample counts the structure unlit (`sim_lightmap::object`, `unlit`) and the record's light has nothing to do with the level's light: such a part drew near white in one place and near black in another, beside Halo 3 parts lit by their probe. On a Halo 3 level the record takes the probe instead (`h3_render::object_light`, through `engine::render::level_light`; [native-objects.md](../../engine/native-render/objects/native-objects.md), "Object lighting"): the probe of the body's sphere (`Probes::at_sphere`, the owner's for the first person) at the exposure the level's materials draw with (`world::current_camera`).

The fit (**S**; retail has no Halo 2 object on a Halo 3 level). `D(n) = to_screen(E(n) / pi × exposure)` is what a Halo 3 part shows for a white albedo facing `n`; `d` is the probe's dominant direction. Halo 2's `x2` pass draws `2 × base × (ambient + primary max(0, n·−p) + secondary max(0, n·−s))`:

| Field | Value |
|---|---|
| ambient | `D(side) / 2`, `side` the mean of four normals square to `d` |
| primary, its direction | `max(D(d) − D(side), 0) / 2`, travelling `−d` |
| secondary, its direction | `max(D(−d) − D(side), 0) / 2`, travelling `d` |

The pass then draws `D` exactly at `d`, `−d` (where it is the brighter) and the sides, and never above white. Not matched: the probe's band 2 between those normals, and the tone curve's bend on a dark albedo (a gamma-2 base map times `D` is Halo 3's colour where the curve is near its slope at black). Tests: `h3-render` `object_light::tests`, `engine` `refresh::tests::{a_level_that_lights_its_objects_writes_its_light_over_the_build, a_record_with_no_sample_is_lit_by_its_level}`.

## The texture pack

For a composed campaign zone, `h3_convert::textures::pack_zone` collects
render methods from both structures and the level's objects before decoding
images. Shared methods are read once. Animated maps keep the union of
requested frames. The pack uses the combined structure's checksum, matching
its lighting bundle.

The maps sit outside the built map, one pack per BSP (`level_packs::texture_pack`), because Guardian's 80 MiB cache budget (`map::writer::cache_size_limit`) cannot hold them as Halo 2 bitmaps (DXN becomes A8R8G8B8, 4x; [bitmaps.md](bitmaps.md)) and only the native pass reads them.

| Piece | Rule |
|---|---|
| Path | `<data>/materials/<map>-bsp<N>/textures.h2tp` (`texture_pack::path_for`) |
| Written by | `h2 import halo3`, `texture packs` step after the level: `h3_convert::textures::pack` over the maps of every BSP material a family draws and of the level's object materials ("Object materials") |
| BSP lookup | `halo3_textures` in the game glue selects a pack with the BSP's structure checksum |
| Object lookup | The model loader searches extra packs by map stem and numeric BSP index. `texture_pack::Index` reads headers on first use and seeks to the requested image and its mips. The loader caches hits and misses. All animation frames come from the pack supplying image 0. |
| Keys | `map_key` of the bitmap path; image `i` of a framed bitmap ("Map frames") `frame_key(map_key, i)` |
| Formats | `dxt1`, `dxt3`, `dxt5`, `dxn` keep blocks as BC1, BC2, BC3, BC5; others decode to RGBA8 |
| Levels | contiguous from 0 as the bitmap reader gives |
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

| What the family leaves out | Drawn instead |
|---|---|
| Specular (two-lobe Phong analytical and area, mask) | nothing |
| Environment maps (dynamic, per-pixel) | nothing |
| Simple (dynamic) lights' gel and specular | the diffuse arm alone ([dynamic-lighting.md](dynamic-lighting.md)) |

Culling is off, depth tests `LessEqual`, as Halo 1's world families; an opaque material writes depth, a blended one does not ("Blend modes").

### The atmosphere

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

static_per_pixel of the self-illuminated sets (`disc_the_level_rmsh_variants_and_rmhg_pixel_shaders_disassemble`; sets 15 `simple` and 58 `illum_detail` alone, the same arm in 10, 41, 82, 86) adds a glow to the lit colour before the fog interpolators and the exposure:

```text
glow  = tfetch(self_illum_map, uv * self_illum_map_xform)                         tf0
        * tfetch(self_illum_detail_map, ...) * 4.59479                            illum_detail only (c254.y)
        * self_illum_color * self_illum_intensity.x * g_alt_exposure.x            c234, c98, c12
out   = sqrt(tone(clamp((diffuse + glow) * exposure, 0, 1)))
```

The standard family draws one layer, so the glow's two maps take layer 1's base and detail slots of the batch (`h3::world::batch_uniform`); CPU reference `h3::reference::self_illumination`. `g_alt_exposure.x` is the camera's ("Exposure"), in the view group's camera block (`h3_camera.y`).

`self_illum_times_diffuse` (`mp_masterchief`, the Spartan's `lights`) multiplies the glow by the albedo where the map's green is under 0.9, and mixes its colour toward the object's primary change colour ("Change colours"). The `lights` set's static_sh, slots 77 to 88 ([notes/2026-12-06-character-materials-evidence.md](notes/2026-12-06-character-materials-evidence.md)):

```text
si    = tfetch(self_illum_map, uv * self_illum_map_xform)                       77 (tf3)
t     = max(si.g * 10 - 9, 0)                                                   79, 82 (c254.z 10, c253.x -9)
tint  = self_illum_color * (1 - primary_change_color_blend)
        + primary_change_color_blend * primary_change_color                     78, 80, 81
glow  = ((1 - t) * albedo + t) * tint * self_illum_intensity * si.rgb           83 to 87
out  += glow * g_alt_exposure.x                                                 88
```

`albedo` is the albedo entry point's, change colours and all. The batch says it with `illum.z` 2 and the blend in `illum.w`.

### Self-illumination options

`plasma`, `3_channel_self_illum`, `simple_with_alpha_mask`, `meter` (`rmsh`, `rmcs`) and `multilayer_additive` (`rmhg`) replace the map glow. The converter stores the option and its parameters (`Halo3Shader::self_illum`: `glow`, `color`, `colors`, `scalars`); the batch says it with `illum.z` 3 plasma, 4 three-channel, 5 multilayer and the extra colours and scalars in `glow_b`, `glow_c`, `glow_p`, `glow_q` (`h3::world::GLOW`). Maths from the retail static_per_pixel microcode ([notes/2026-12-06-self-illumination-families-evidence.md](notes/2026-12-06-self-illumination-families-evidence.md)); CPU references `h3::reference::{plasma, three_channel, multilayer}`:

| Option | Maps (slot) | Parameters | Glow |
|---|---|---|---|
| `plasma` | `noise_map_a`, `noise_map_b` (layer 1 base, detail), `alpha_mask_map` (third map) | `color_medium`, `color_wide`, `color_sharp`, `thinness_*` | `d = 1 - abs(noise_a.r - noise_b.r)`, `P_t = d^thinness_t` per band; `mask * intensity * g_alt_exposure.x * (wide.rgb wide.a (P_wide - P_medium) + sharp.rgb sharp.a P_sharp + medium.rgb medium.a (P_medium - P_sharp))` |
| `3_channel_self_illum` | `self_illum_map` | `channel_a`, `channel_b`, `channel_c` | the map's r, g, b weigh the three colours (rgb times alpha), times the intensity and exposure |
| `multilayer_additive` | `self_illum_map` | `layer_depth`, `layer_contrast`, `layers_of_4`, `texcoord_aspect_ratio`, `depth_darken` | `4 * layers_of_4` map reads stepped along the view vector's tangent and binormal parts (`multilayer_step`), weight `depth_darken^k`, averaged, to the power `layer_contrast`, times colour, intensity and exposure |
| `simple_with_alpha_mask` | `self_illum_map` | `self_illum_color`, `self_illum_intensity` | the `simple` glow times the map's alpha and the colour's alpha (`mul r1, tex, c235`, `mulsc c99.x, r1.w`); the assault rifle's `compass` and `display`, `batch.illum.z` 6 |
| `scope_blur` | `self_illum_map` (a halogram's) | `self_illum_color`, `self_illum_heat_color`, `self_illum_intensity` | four taps of the map half a texel off its coordinate, their mean red `r` and mean green `g`; `(r * color + g (1 - r) * heat_color) * intensity * g_alt_exposure.x` (`standard.wgsl` `h3_scope_blur`); `illum.z` 9; the rifle and turret scopes, the Mauler's and the Ghost's viewers |
| `from_diffuse` | none | `self_illum_color`, `self_illum_intensity` | the albedo entry point's colour (base times detail times `albedo_color`) times the colour and the intensity, times `g_alt_exposure.x` (static_per_pixel of Chill's `sun_ring`: `mul c100`, `c235.x`, `c12.x` after the albedo's `mul c98`; `h3::reference::from_diffuse`); `illum.z` 8 |
| `meter` | `meter_map` (layer 1's base slot, read raw) | `meter_color_on`, `meter_color_off`, `meter_value` | no lighting: `(tex.r >= 0.5) * (meter_value >= tex.a ? on : off) * g_alt_exposure.x` (`sge`, `sge`, `cndgt` of static_per_pixel); the Covenant weapons' gauges (`plasma_rifle_gauge`, `carbine_display`, `carbine_switch`, `plasma_pistol_display`), `illum.z` 7 |

Their colours move by their functions ("Colour functions"); a meter's colour overlays, value and the compass's image follow the object and the view ("Meters", "Map frames"). The maps' scrolling and the intensity move ("Animated parameters"). A plasma with `albedo=two_detail_overlay` or `three_detail_blend` is refused (`family`): both want the third map's slot. The halogram also draws `edge_fade=none`.

### Animated parameters

A material's `parameters[].animated_parameters` that move are drawn for the self-illumination: the self-illumination map's translation x and y (the plasma's noise maps in the same two slots, `noise_map_a` then `noise_map_b`) and `self_illum_intensity`. Guardian's and salvation's `rmhg` panels scroll a `multilayer_additive` map this way. The converter reads the function blob (`h3_convert::shader::ramp_of`): kind 8 is a linear map of its input onto the first and second value (the same blob the frame-index overlay's `08 34 00 00`, 0.0, 10.0 is), kind 1 a constant. A function that moves, with a `time_period` above 0, is stored as a ramp (from, to, period; `Halo3Shader::self_illum.animation`, root `0x350`).

```text
value = from + (to - from) * fract(t / period)        h3::reference::ramp, standard.wgsl h3_ramp
map k offset += value (translation x, y)              h3_illum_xform: the self-illumination map's transform, slots 3 and 4
intensity     = value                                 h3_intensity (else self_illum_intensity)
```

`t` is the camera block's `z` (`h3::world::Camera::time`, wall seconds since the first frame, set each frame by `H3World::camera`, which the object parts share). **S**: the input is taken as the time over `time_period`, looping, as the water's (`h3_convert::water`); a translation adds to the transform's offset, in the map's own uv. Kinds other than 8 and 1 (periodic, splines) are not read for scalars: those parameters stay at their first values. Colours are "Colour functions".

### Colour functions

The colour parameters of a self-illumination (`self_illum_color`; a plasma's `color_medium`, `color_wide`, `color_sharp`; a 3-channel's `channel_a`, `channel_b`, `channel_c`; a meter's `meter_color_on`, `meter_color_off`) move by their `animated_parameters` of type 1 (colour). The converter reads each function blob (`h3_convert::shader::colour_fn`, big-endian, `0x34` bytes, `0x20` for a constant) as chill's retail blobs have it (`scripts/h3-render-method-dump.py` prints each animated parameter's `func=` bytes: `metal_blown_open`'s channels and its plasmas):

```text
+0x00  type: 1 constant, 2 transition, 3 periodic, 8 multi-spline         +0x01 flags (0x30, 0x34, 0x14)
+0x02  colour graph: 0 scalar, 1 one colour, 2 two, 3 three
+0x04  colour 0, +0x08 colour 1, +0x10 the last colour   as 0x00RRGGBB, byte / 255 (the postprocess constants are the same bytes / 255)
+0x1c  the bytes that follow (0x0c, 0x14, 0x24, 0x34)
+0x20  periodic:     wave (byte), +0x24 frequency, +0x28 phase, +0x2c minimum, +0x30 maximum
       transition:   shape (byte), +0x24 from, +0x28 to
       multi-spline: piece count (u32), then each piece's 16 bytes from +0x24: a byte 4 and 3 bytes of padding,
                     +4 the end of the piece's range of x (FLT_MAX for the last), +8 slope, +0xc intercept
```

A constant, or a graph of one colour, holds the postprocess constant: nothing is stored. A multi-spline over a `time_period` of 0 holds its x at 0 and also holds still. A multi-spline, a transition over an object function and a periodic function are stored as `h3_tags::shader::ColourFn` (`Halo3Shader::colour_fns`, root `0x3d0`, slots `color`, `colors[0]`, `colors[1]`):

```text
x      = the clock t (no input_name), or the object function's value (input_name set)
y      = multi-spline: the first piece whose end is above x (else the last): clamp(slope * x + intercept, 0, 1)
                       over the clock x = fract(t / period)                         ColourFn::piece_at, ramp_at
         transition:   the engine's curve 2: from + (to - from) * shape(x)          colour_fns::position
         periodic:     the engine's curve 3: wave(frequency * x + phase) from minimum to maximum, clamped to 0..1    colour_fns::position
colour = the graph at y: two colours mix; three mix the first two over y 0..0.5, the last two over 0.5..1       ColourFn::graph
```

`t` is the camera block's clock, as the scalar animated parameters'. Each frame the world (`H3World::frame_write`) and the object stage (`H3Objects::encode`) write the three colours' rgb into the material's batch block (`colour_fns::Live`: `illum_color`, `glow_b`, `glow_c`, alpha kept), so the WGSL reads them as it reads a still colour. A periodic function and a transition go through the same evaluator Halo 2's shader animations use (`tags::effects::function::Function::evaluate_with`) over `Tables::engine()`: the cosine, triangle and sawtooth waves are exact, and the baked noise waves (3, 5, 7 to 11: `wander`, `jitter`, ...) have their values wherever a game has installed the engine's tables, else they read 0 (the graph's first colour). Chill's, Guardian's and Zanzibar's retail colour functions are periodic waves 3, 9 and 10, multi-splines of one to three pieces, and transitions of an object function.

An object function's value comes from the object a part belongs to: a `ColourFn::input` is `0` for the clock, a `FrameInput`'s number for a function the object stage has a value for, or `INPUT_UNSEEN` for any other, read at 0. The values are the object's `frame_scene::FunctionValues` (`render_bridge::native_scene_lists::setup::view::object_functions`, read on the game thread into the object's record):

| Input (`input_name`) | Value | Key |
|---|---|---|
| `heat`, `ammo`, `primary_ammunition_ones`, `primary_ammunition_tens` | a weapon's Halo 2 object functions of the same names ("Map frames", "Meters") | Halo 2 string ids |
| `body_vitality`, `shield_vitality` | the object body's `+0xec` and `+0xf0`, clamped to 0 to 1 (**S**: that `+0xec` is the body's and `+0xf0` the shield's, from the base import's names and `sim-rewrite-objects.md`, not traced against the retail function) | `BODY_VITALITY`, `SHIELD_VITALITY` (private keys, not string ids) |
| `random_glow` | a value 0 to 1 from the object's handle, kept for its life (**S**: Halo 3's is random per object) | `RANDOM_GLOW` |
| `talking` | 1 while the unit's dialogue block holds a line (its line word, at the block `+0x0c` from the offset at the unit part's `+0x216`, positive), else 0; units only | `TALKING` |
| `driver_seat_power`, `occupied_boost` | the unit's driver seat's power (`UnitPart::SEAT_POWER` seat 0, the unit part's `+0x130`: it rises with the seat occupied over the seat's power-up time and falls over its power-down time, the converted vehicle's `driver_powerup_time` and `driver_powerdown_time`), clamped to 0 to 1; both read the same (**S**: that `occupied_boost` follows the seat's power rather than a step) | `DRIVER_SEAT_POWER`, `OCCUPIED_BOOST` |
| `blade_activate`, `engine_power`, `health`, `dash_meter`, `primary_charged`, `stowed`, `variant`, `teleporter_active`, `audio_move` | none | `INPUT_UNSEEN`, read at 0 |

`h3_render::objects::colour_inputs` takes the draw's values in `METER_STEPS` steps into the material group's key, so an object gets a group per distinct value and `Live::with_inputs` writes that value's colour each frame; a structure part has no object, so its function-driven colours read 0. The names with no value are named in the import's losses (`COLOUR_LOSS_INPUT`); giving them values takes each one's source in the Halo 2 object (a vehicle's engine, a device's state, a weapon's charge), which the setup does not read. `random_glow`, `talking`, `driver_seat_power` and `occupied_boost` are read (`view::object_functions`, `unit_functions`); the vehicle's and biped's body is read for the last three only when its type byte (`+0xaa`) is 0 or 1.

**S** (not traced in the XEX): that the periodic function's input is the clock in seconds, not the clock over `time_period` (chill's `channel_a` has `time_period` 2 and frequency 0.5, which reads as a 2 s cycle with the input in seconds); that a multi-spline over the clock runs x over `fract(t / period)`; that an object function's value is 0 to 1; that a transition's shape is the engine's transition shape of the same number; that a three-colour graph's colours are the words at `+4`, `+8` and `+0x10`; the payload offsets above, from the blobs alone. The piece layout is **V** by continuity: `ghost_metal`'s `occupied_boost` pieces end at 0.475 with slope 0 and intercept 0, then slope 1.9047 and intercept -0.9063 (0 at 0.475, 0.998 at 1), and `mongoose_speedo`'s `engine_power` three pieces join at 0.8 and 0.801 at 0 and 1 with slope 1000 and intercept -800 ([note](notes/2026-12-11-terrain-env-contrail-colourfn-evidence.md)). A colour function of a type not read (linear key, spline, exponent), or a transition over the clock, draws at its first value and is named in the import's losses (`COLOUR_LOSS_KIND`).

### Detail bump and parallax

Both are in the albedo entry point of the sets that pick them, read from chill's `metal_blown_open` (`bump_mapping=detail`, `parallax=simple`) and snowbound's `icicles` (`parallax=interpolated`) on the disc (`H3_EP=1 scripts/h3-render-method-dump.py ... --ucode`). Registers: `r1` the normal, `r2` the binormal, `r3` the tangent and `r4` the vector to the eye, as the halogram's.

```text
bump_mapping=detail                                   standard.wgsl h3_detail_normal, h3::reference::detail_bump_normal
  b, d   = bump.xy, bump_detail.xy as fetched (signed; the family maps the stored bytes * 2 - 1)
  sb, sd = rsq(1 + |b|^2 - min(|b|^2, 1))             the xy of a tap longer than the unit disc, scaled back
  n      = normalize((b sb + d sd, sqrt(1 - min(|b|^2, 1)) sb))                      no coefficient: the template has none

parallax=simple                                       h3_parallax_uv, h3::reference::parallax_uv
  p0 = uv * S + O (the height_map transform)   h = the height map's green (tfetch2D r0._y__)
  s0 = height_scale * (h - 0.5)                uv' = uv + s0 (V.T, V.B) / S
parallax=interpolated
  p1 = p0 + s0 (V.T, V.B)    s1 = height_scale * (h(p1) - 0.5)    A = s0 - s0 V.N    B = s1 - s0 V.N
  A, B the same sign:   p = p1 + B (V.T, V.B)
  else:                 p = p0 + s0 / (s0 + s0 V.N - s1) * s0 (V.T, V.B)
  uv' = (p - O) / S
```

`uv'` is the coordinate the base, detail, bump, detail bump and the albedo option's other maps are read at; the self-illumination maps, read in static_per_pixel, keep the surface's (**S**: that entry point was not read for parallax). A one-layer material has no layer 3, so the height map takes layer 3's base slot and the detail bump map its bump slot (`batch_group`; grey, the neutral height, and flat where the material has none); their transforms, the parallax mode (1 `simple`, 2 `interpolated`), `height_scale` and a flag for the detail bump are the block's `ext` and `xforms_ext` (floats 196 to 207). The converter stores them from `bump_detail_map`, `height_map` and `height_scale` (`Halo3Shader::detail_bump`, root `0x390`; `parallax`, `0x3b0`). The terrain's `detail_bump_m_<i>` is a different path and still left out.

### The custom shader

`rmcs` (`shaders\custom`) has `rmsh`'s layout and categories (`family_for` takes `RMSH | RMCS`); its extra option `albedo=waterfall` (construct's sky waterfall) draws the mask times the three layers (`Albedo::Waterfall`): `waterfall_base_mask` is the base map, `waterfall_layer0` the detail map, `waterfall_layer1` the second map and `waterfall_layer2` the third map; the colour is their product (no `albedo_color`, no detail multiplier), the alpha `saturate((a0 + a1 + a2) * transparency_frothy_weight + mask.a * transparency_base_weight + transparency_bias)` (the weights in `mask_colors[0]`), from the albedo entry point. The three layers' translation ramps (`waterfall_layerN`'s animated types 5 and 6) scroll them (`Halo3Shader::scroll`, `h3::world::SCROLL`, `h3_scroll_xform`). Its two bump maps blend as `bump_mapping=detail`'s do, named as an approximation (`shader::APPROXIMATED`); a plasma with it is refused (the third slot).

Its extra option `alpha_test=multiply_map` tests the alpha test map's alpha times the `multiply_map`'s (`Halo3Shader::alpha_multiply`, its transform in `alpha_multiply_transform`; the map takes layer 2's bump slot, white where missing). Deadlock's two net materials are the retail set.

### Map frames

The assault rifle's counter (`assault_rifle\shaders\ones` and `tens`: `constant_color` black, `self_illumination=simple`, `blend_mode=additive`) draws one image of `battle_rifle\bitmaps\numbers_plate`, ten 32 x 32 digits, image `k` the digit `k` ([bitmaps.md](bitmaps.md), "Interleaved textures"). The image is picked by an overlay of the postprocess:

| Halo 3 field | Value (`ones`) | Read as |
|---|---|---|
| `textures[self_illum_map].block_index_data` | `0x400` | its overlays: count in bits 10 up (1), first in bits 0 to 9 (0), as `entry_points` and `passes` pack theirs |
| `overlays[0].type` | 7 `frame_index` | the image index |
| `overlays[0].input_name` | `primary_ammunition_ones` (`tens`: `primary_ammunition_tens`) | the object function |
| `overlays[0].animation_function` | `08 34 00 00`, then 0.0, 10.0 | input 0 to 1 onto frames 0 to 10 |

Halo 2 has functions of the same names (`0x000ffb4d`, `0x000ffbbd`): the ones or tens digit of magazine 0's rounds (weapon body `+0x22c`, `i16`, when the `weap` has a magazine at `+0x2c0`) times 0.1. The draw reads that function, not the rounds: the frame is its value times ten.

| Step | Rule | Code |
|---|---|---|
| Convert | a `frame_index` overlay on `self_illum_map` whose input is one of the two names is stored at `0x1fc`; the bitmap's every image goes in the pack, image `i` under `frame_key(map_key, i)` | `h3_convert::shader::read` (`Params::frames`), `stored` (`Stored::framed`), `textures::pack` |
| Function | the draw's object, when it is a weapon: Halo 2's own object function of the input's name (`primary_ammunition_ones`, `_tens`), evaluated by the evaluator the Halo 2 shaders' animated properties read (`sim_objects::functions`, `ff5f0`), by string ID (`frame_scene::object::PRIMARY_AMMUNITION_ONES` and the rest of `WEAPON_INPUTS`) | read on the game thread by `setup::functions::weapon`: published as `frame_scene::ObjectRecord::functions` for the objects' `H3Draws::add`, read directly for `FirstPersonNative::functions`; a non-weapon has none |
| Draw | the value times ten, rounded, picks the image; its material group is keyed by it; image 0 when the pack lacks the image or the object has no value | `h3::objects::map_frame`, `framed`, `H3Objects::material` |

The assault rifle's `compass` (`simple_with_alpha_mask`, a `frame_index` overlay of input `compass`) takes its image from the viewer's heading: the heading in turns from the world's +x axis (`h3::objects::heading_of`, the view block's clip-w row `c[3]`, whose xyz is the view's forward), times the images the bitmap has in the pack, floored (`map_frame`). The overlay's own function (`08 34 ..`) is not read, so the heading mapping onto the images and its zero are `S`, from the name alone; a bitmap with one image draws it.

### Meters

A `meter` material's value follows its scalar overlay (type 0): the first one's `input_name` (`heat` on the plasma rifle and pistol, `ammo` on the carbine's display and switch) is stored as the shader's frame input (`Params::scalar_overlays`, `SelfIllum::frame`, `Glow::Meter`). The object's values are Halo 2's object functions of the same names, evaluated like the digits' (`setup::functions::weapon`, `frame_scene::ObjectRecord::functions`), and kept in 32 steps, one material group each (`h3::objects::METER_STEPS`, `metered`):

| Input | Halo 2 function | Value | Retail read |
|---|---|---|---|
| `ammo` | `primary_ammunition` (`0x1200056a`) | magazine 0's rounds over its loaded maximum, clamped | `0x000ffa17`..`0x000ffab3`, the import handler's magazine fraction |
| `heat` | `heat` (`0x04000567`) | body `+0x180`, clamped | `0x000ff7d6` |

The overlay's own function is read as the identity, and the Halo 2 function's name is the input's (`ammo` for `primary_ammunition`): both mappings are `S`. The `compass` input alone has no Halo 2 function: it is the view's heading (`h3::objects::heading_of`). The meters' colour overlays (type 1: `primary_charged`, the colour pulses) are not drawn; the on and off colours are the tag values.

Not drawn: a `frame_index` overlay on another map or with another input, and every other overlay type (scrolling, colour and scale animation).

### Albedo options and alpha test

Each option's albedo entry point (sets 113 `constant_color`, 125 `two_detail`, 126 `color_mask` in the variant dump), with `bd` = base times detail, linear:

| Option | Albedo | Ucode |
|---|---|---|
| `default` | `bd * 4.59479 * albedo_color` | the standard family's |
| `constant_color` | `albedo_color` | `max oC0.xyz, c98, c98` |
| `two_detail` | `bd * detail_map2 * 21.112095` (4.59479 squared), no `albedo_color` | `mul r8, r0, c255.xxxy`, `mul oC0, r7, r6` |
| `color_mask` | `bd * 4.59479 * product over k (mask_k * color_k / neutral_gray + 1 - mask_k)`; `color_k` `albedo_color`, `albedo_color2`, `albedo_color3`, `mask` the `color_mask_map` texel | `mul r8, r7.x, c98`, `rcp c102`, `mad r8, r8, 1/gray, 1 - mask.x` |
| `two_change_color` | `bd * 4.59479 * (cc.r * primary + 1 - cc.r) * (cc.g * secondary + 1 - cc.g)`, `cc` the `change_color_map` texel, no `albedo_color`; alpha `base.a * detail.a` | `mad r6.xyz, r4.x, c235, 1 - r4.x` (`primary_change_color`), `mul r4.yzw, r4.y, c100` and `add r4, 1 - r4.y, r4` (`secondary_change_color`) |
| `four_change_color` | `bd * 4.59479 * product over k of (cc_k * color_k + 1 - cc_k)`, `cc` the map's red, green, blue (through its curve) and alpha (linear), `color_k` primary, secondary, tertiary, quaternary; no `albedo_color`; alpha `base.a * detail.a` | `add r9, -r10.zyxw, 1`, `mad r10.xyz, r10.x, c235, r9.z` (primary), `mad r9.xyz, r10.w, c100, r9.w` (secondary), `mad r8.xyz, r10.y, c101, r9.y` (tertiary), `mad r6.xyz, r10.z, c102, r9.x` (quaternary), the product at 26, 29, 30, 31 |

`two_change_color` is the Spartan's armour and the first-person arms' metal (`efp_mp_arms_metal`; [notes/2026-12-06-riverworld-materials-evidence.md](notes/2026-12-06-riverworld-materials-evidence.md)); `four_change_color` the `mp_cobra` and `mp_intruder` armour ([notes/2026-12-06-character-materials-evidence.md](notes/2026-12-06-character-materials-evidence.md)). Their colours are the object's change colours, set at run time, not tag values ("Change colours"). The map is the second map (layer 2's base slot); the colours are the batch's `change_colors`.

### Change colours

A Halo 3 material on an object reads the object's change colours where Halo 2's own shaders do: the object's render-state record (`object_lighting::colours_at`, `0x0003dd10`) packs the body's change colours (the second half of the 12-byte colours at `body + body[+0x126]`, `body[+0x124]` bytes, `0x000bad50`) into colour slots 0 to 3 at the lighting's `+0x64`, its count at `+0x74`; vector inputs 42 to 45 unpack them, the default colour past the count (`scene_extract::layout::object_lighting::change_colours`). Slot 0 is the primary, 1 the secondary, 2 the tertiary, 3 the quaternary.

| Draw | Colours from |
|---|---|
| A third-person object (`native_objects_glue/frame.rs`, `H3Draws::add`) | its published lighting copy and the inputs' defaults |
| The first person (`FirstPersonNative::change_colours`) | the private record's lighting the first-person walk refreshed for the record's owner: the record's owner (the unit for the arms), as Halo 2's first-person shaders read them |
| The sky, a structure part | white (`h3::reference::WHITE_CHANGE_COLOURS`); a structure material that reads them is logged once |

The object pass puts them in the batch's `change_colors` (`h3::world::put_change_colours`), one material group per material and colour set (`h3::objects::GroupKey`) for a material that reads them (`h3::world::reads_change_colours`).

The options that mix their detail maps by the base map's alpha (Valhalla's sky; templates `_1_`, `_6_`, `_9_`, `_5_` of `shaders\shader`), with `b` the base map, `d1` `detail_map`, `d2` `detail_map2`, `d3` the third map, colours linear; none reads `albedo_color` (`h3::reference::detail_albedo`):

| Option | Albedo | Alpha | Ucode |
|---|---|---|---|
| `detail_blend` | `b * 4.59479 * lerp(d1, d2, b.a)` | `lerp(d1.a, d2.a, b.a)` | `mul r2, b.a, d2`, `mad r0, 1 - b.a, d1, r2`, `mul oC0, b * c255.x, r0` |
| `two_detail_overlay` | `b * 21.112095 * lerp(d1, d2, b.a) * d3`, `d3` `detail_map_overlay` | `lerp(d1.a, d2.a, b.a) * d3.a` | as `detail_blend`, then `mul oC0, r0, overlay` |
| `two_detail_black_point` | `b * d1 * d2 * 21.112095` | `a = d1.a * d2.a` past the black point `b.a`: `(1 + b.a) / 2 * saturate((a - b.a) / ((1 - b.a) / 2)) + saturate(a - (1 + b.a) / 2)` | `add r0.y, b.a, 1`, `rcp (r3.x - b.a)`, `mul_sat`, `mad r1.w` |
| `three_detail_blend` | `b * 4.59479 * lerp(lerp(d1, d2, saturate(2 b.a)), d3, saturate(2 b.a - 1))`, `d3` `detail_map3` | 1 | `adds r0.y, b.a, b.a`, `maxs_sat`, `add_sat r9.y, 2a, -1` |

`alpha_test=simple` writes the `alpha_test_map` texel's alpha to `oC0.w` in both entry points; the test itself is the render state's, whose reference is not read (**S**: 0.5, `h3::reference::ALPHA_REFERENCE`). A pixel under it is discarded. The second map and the alpha test map take layer 2's base and detail slots (grey and white where the material names none); the third map takes layer 1's bump slot (grey), its curve the batch's `base_curve.w`. The stored root's albedo option (`0x168`) numbers them 5 to 8 (`h3_tags::shader`).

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
| The grid | the HDR target's exposed colour, unclamped, through a 4x4 block and two Gaussian downsamples | `exposure_reduce.wgsl` with `exposure_decode.wgsl`: the first game view's part of Halo 2's frame after its last stage and before the HUD (the engine's measure stage, `native_render::frame_graph::exposure`), each texel's exposed colour back from `h3_to_screen` (`2 sin(asin(v^2) / 3)`, clamped at the LDR target's 1, as `downsample_4x4_block_bloom_ldr` reads), each cell's mean |
| The measure | `exposure_downsample` | `exposure::measure` on the CPU over the grid read back, the taps' edges clamped (**S**) |
| Readback | the half the frame before wrote (8 surfaces in turn) | the newest of 3 buffers mapped once their frame's work is done |
| Camera | `g_exposure`, `g_alt_exposure` constants | the view group's camera block (`h3_camera`, `H3World::frame_write`) |

The import carries the scenario's exposure fields, the law's (`exposure_rate`, `exposure_window`, `auto_exposure_blend`: `level_packs::lightmap_bundle::Feedback`), and the alt exposure's from the scenario or the globals' `cfxs`, in the lightmap bundle's manifest (`Exposure`, `AltExposure`; `h3_convert::lighting::exposure`, `globals_camera`), with the weight map (`exposure_weights`, `h3_convert::lighting::exposure_weights`). `H3World::drive` starts the law; `h3::world::Camera::of` is its first camera. A bundle without the law's settings takes `globals\default`'s (`GLOBALS_FEEDBACK`), one without the weight map weighs the grid evenly, and one without the alt settings draws self-illumination at `g_alt_exposure.x = 1` (`ALT_EXPOSURE`), each logged once. Guardian's: the feedback on, 1.25 to 2.5 stops, so `g_exposure.x` is 1.59 to 3.79. A bundle with no exposure draws at 1, logged (`halo3_bundles`).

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

Evidence: [notes/2026-12-11-foliage-sway-evidence.md](notes/2026-12-11-foliage-sway-evidence.md) (`H3_VTSH_INDEX=10 python3 -I scripts/h3-render-method-dump.py <iso> riverworld --vtsh`). **S**: that `g_tree_animation_coeff` is the clock in seconds (the engine's `tree_animation_timer` rate is not recorded; `H3_SWAY_TIME`), that the vertex shader's uv is the converted uv with its integer parts (`h3_convert::geometry` expands the 16-bit uv across the section's bounds), and that the amplitude is the template's float in world units; the sway is not compared with a frame of the retail game.

Alpha tested, not blended, a foliage part draws in the opaque pass (`structure::part_kind`, `model::transparent`). The `rmfl` root is `rmsh`'s layout (`h3-map/src/defs/rmfl.txt`).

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

A native material whose mode is not 0 is a transparent part of the BSP (`h3_convert::structure::part_kind`): it leaves the opaque pass and joins the sorted transparent list (layer 15) with the structure's own transparent parts and the objects', keyed by its bounds' centre along the view as they are (`h3::world::sort_key`, class 2, no radius), drawn farthest first (`layer_sort::transparent_order`). `native_layers_glue/h3.rs` keys them and draws each run of them at its place in the list (`H3TransparentStage`): depth tested `LessEqual`, no depth write, the mode's blend. The families cover the six named options (0 to 5); `blend_state` holds the whole table, and a mode with no blend written (11, 12) draws unblended, named in the load. A multiview pass does not draw them yet.

What a blended pixel writes (`standard.wgsl`, CPU reference `h3::reference::blended`):

| Material | Colour | Alpha |
|---|---|---|
| Any blended `rmsh` | the standard family's | `base.a * detail.a * albedo_color.a` |
| Glass (`material_model=glass`) | diffuse times the albedo's alpha ("Glass") | `saturate(albedo.a + bias + F)` |
| The halogram | its glow ("The halogram family") | 0 |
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

Picks drawn (`h3_convert::shader::HALOGRAM`): `albedo` `default` or `constant_color` (the glow reads no albedo but `from_diffuse`'s), `self_illumination` `simple`, `multilayer_additive`, `plasma`, `from_diffuse` or `scope_blur`, any of the six blend modes, `warp` `none` or `from_texture`, `overlay` `none`, `additive_detail`, `multiply_and_additive_detail` or `multiply`, `edge_fade` `simple` or `none`; `misc` any. The same WGSL draws it (the batch's halogram flag) on the structure, the sky and objects (`h3::objects`): no lighting, its self-illumination faded from edge to centre (static_per_pixel, slots 13 to 23):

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
| `self_illumination=plasma` | as the standard family's | the same glow, then the edge fade (`powerup_plasma`, `sentinel_aggressor_shield`) |
| `self_illumination=from_diffuse` | `base_map`, `detail_map` | the albedo entry point's colour times the colour, intensity and the edge fade (`island_water_edges`, a sky) |
| `self_illumination=scope_blur` | `self_illum_map` | "Self-illumination options" |
| `overlay=additive_detail` | `overlay_map`, `overlay_detail_map` | `glow * g_alt_exposure.x + overlay_map * overlay_detail_map * 4.59479 * overlay_tint * overlay_intensity`, the overlay not scaled by the exposure term |
| `overlay=multiply_and_additive_detail` | the same and `overlay_multiply_map` | the glow times the multiply map's rgb, then as `additive_detail`; the fade multiplies the sum (`guardian_halogram`) |
| `overlay=multiply` | `overlay_map` | the glow times `overlay_map * overlay_tint * overlay_intensity` (`waterfall_mist`) |
| `warp=from_texture` | `warp_map` | the self-illumination's coordinates `uv + (warp_amount_x * warp.r, warp_amount_y * warp.g)` before the map's transform, every layer of a multilayer glow reading from them (`jitter_dataplate`); the amounts are functions of the object's `phantom_power`, which the renderer has no value of, so they stay at their constants |

The overlay's maps take the second map's, the alpha test map's and the multiply map's texture slots, the warp map layer 3's base slot; a halogram has none of those otherwise, so the pipeline's sampled textures stay at fifteen. An opaque halogram keeps the atmosphere's inscatter (`mad r0.xyz, r0, r6, r7`, the scope halograms), a blended one takes the extinction alone.

## The terrain family

Picks drawn (`h3_convert::shader::TERRAIN`): `material_0` to `material_2` each `diffuse_only`, `diffuse_plus_specular` or `off`; `material_3` `off`, `diffuse_only_(four_material_shaders_disable_detail_bump)` or `diffuse_plus_specular_(four_material_shaders_disable_detail_bump)`; not all four off. `blending` and `environment_map` take any option.

Every `rmtr` of Guardian and Riverworld is drawn; Riverworld's ground, snow, cliff and water bank have a fourth material. Each drawn layer reads `base_map_m_<i>`, `detail_map_m_<i>` and `bump_map_m_<i>`; a `diffuse_plus_specular` layer (either `material_3` specular option too) also reads `diffuse_coefficient_m_<i>`, a `diffuse_only` one lights at 1. An off layer between drawn ones keeps its place, undrawn (flag bit `4 + i` clear). The stored `albedo_color` is `global_albedo_tint.x` in red, green and blue.

The same pass and WGSL as the standard family, the layers mixed as the retail `rmtr` albedo and static_per_pixel entry points mix them (`disc_the_level_rmtr_pixel_shaders_disassemble`; Riverworld's four-material sets in [notes/2026-12-06-riverworld-materials-evidence.md](notes/2026-12-06-riverworld-materials-evidence.md)):

```text
w_i      = blend[i] / sum(blend over the drawn layers)            blend r, g, b, a for layers 0 to 3
             dp4 with 1 (four layers), dp3 of the drawn three, adds r, g (two), rcp
             a layer with w_i <= 0 is skipped (cndgt / setp_gt); a sum of 0 skips every layer (rcp inf: NaN weights)
albedo   = sum(w_i * base_i * detail_i) * (global_albedo_tint.x * 4.59479)     mul r0.x, c99.x, c255.z
n        = T/B/N * normalize(sum(w_i * (bump_i.xy, z rebuilt)))                   the standard family's frame
diffuse  = sum(w_i * diffuse_coefficient_i)                       static_per_pixel: mad r2.w, w1, diffuse_coefficient_m_1, w0
out      = sqrt(max(albedo * E / pi * diffuse * exposure, 0))
```

Where every weight is 0 the family draws black and lights the interpolated normal (retail's normal is NaN there).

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
| A `diffuse_plus_specular` layer's specular | nothing |
| a `dynamic` `environment_map`'s cube made at run time | the cube bitmap the material names (the converter names it as an approximation, `shader::approximations`) |
| `detail_bump_m_<i>` (three-material sets; the four-material sets sample none) | the layer's `bump_map_m_<i>` alone |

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

`native_objects_glue::is_h3_shader` picks a tag of group `rmsh` (`h3_tags::shader::GROUP`, read through `tags_material::ShaderLibrary::stored_bytes`) (both families) before any Halo 2 rule. The glue (`native_world_glue.rs`) takes each cluster part with positions and texture coordinates and installs it with `ProgramSet::install_h3`, maps from the pack by key (`halo3_map`). Placed instances of a Halo 3 material are refused, named.

`native_objects_glue::is_h3_shader` picks a tag of group `rmsh` (`h3_tags::shader::GROUP`, read through `tags_material::ShaderLibrary::stored_bytes`) (both families) before any Halo 2 rule. The glue (`native_world_glue.rs`) takes each cluster part with positions and texture coordinates and installs it with `ProgramSet::install_h3`, maps from the pack by key (`h3::world::pack_image`). Placed instances of a Halo 3 material are refused, named. Lighting is the BSP's bundle by structure checksum, the import or ours by the Lighting row (`halo3_bundles`, [lighting.md](lighting.md), "Our bake"); with none the family draws in white light and logs it.

A cluster part of a blended material is not in the opaque batches: the glue lists it (`Ready::h3_transparents`) and the sorted list draws it ("Blend modes"). Lighting is the BSP's bundle by structure checksum, the import or ours by the Lighting row (`halo3_bundles`, [lighting.md](lighting.md), "Our bake"); with none the family draws in white light and logs it.

`H3World` (`h3_render::world`) is a `native_render::family::ShaderFamily` and shares the engine's view block (`family::frame_bytes`), frame uniform and world-pass hooks (`ProgramSet::family_batch`, `family_described`, `family_pipelines`, [h1-shaders.md](../../engine/native-render/h1-shaders.md)). A batch binds a uniform block (the maps' curves, the drawn layers, each layer's transforms, coefficient and bump flag), twelve maps (three per layer: white, grey 128, flat when absent; bindings 1 to 12), the blend map (white when absent; 13) and the page's four SH layers as one array texture of four layers (`h3::world::sh_texture`, binding 14, as retail's `lightprobe_texture_array`), or a 1 x 1 mean lit texel for a part with no page. That is 14 sampled textures a stage, under the 16 the device grants by default.

One WGSL (`standard.wgsl`) draws the three families: the uniform's terrain flag turns the layer blend on, its halogram flag the halogram's arm, and its blend mode, Fresnel and edge fade slots the blended outputs. The uniform block is 284 floats (`h3::world::BATCH_FLOATS`): the material's fields, the change colours at 112, the decal's fade at 128, the atmosphere's seven constants at 132 (`ATMOSPHERE`, "The atmosphere"), the glow's extra colours and scalars at 160 (`GLOW`) the animated parameters at 176 (`ANIM`) and detail bump and parallax at 196 (`EXT`), a waterfall's scrolling layers at 260 (`SCROLL`). The frame group's binding 2 is the camera block, binding 3 the eye (`h3::world::eye_of`), which the vertex stage reads for the atmosphere; the sorted pass writes the view and eye blocks (`H3World::view_write`) and reads the camera block the world pass wrote. One pipeline per family, blend mode and target formats.

The maps' sampler (`h3::world::wrap_sampler`) is in the view group, one group per Texture Filtering row: its anisotropy is the row's clamp, 1 at Retail, as Halo 2's plain world fetches are raised.

## What the ports need

| Need | Families | Source |
|---|---|---|
| Albedo pass (albedo, normal targets) | `rmsh`, `rmtr`, `rmhg` | each option set's albedo entry point |
| SH lightmap lighting | `rmsh`, `rmtr` | static_per_pixel ([lighting.md](lighting.md)) |
| Per-object SH (10 constants + dominant) | objects, instances | static_sh (diffuse drawn from the probe at retail's first ray, "Object lighting") |
| Two-lobe Phong, Fresnel, area specular | `rmsh` (56 level), `rmtr` diffuse_plus_specular | static_per_pixel |
| Dynamic cube maps, blend, roughness LOD | `rmsh` dynamic (53) | static_per_pixel |
| Simple lights loop | every lit family | dynamic_light (diffuse drawn, [dynamic-lighting.md](dynamic-lighting.md); gel and specular not) |
| Glass's specular and dynamic cube map | `rmsh` glass (3) | static_per_pixel |
| Morph blend of up to three materials | `rmtr` | albedo, static_per_pixel |
| Decal palettized, emblem and the other tinted albedos | `rmd ` | `default` |

## Global materials and material effects

`h3_convert::materials` (`crates/games/h3-convert/src/materials.rs`) indexes a surface name by Halo 3's own global material first, then by `TABLE` (a Halo 3 name to the Halo 2 global of the same substance), then by Halo 2's own name. The material effects (`foot`) name surfaces Halo 3's globals do not list; `soft_terrain_sand`, `soft_inorganic_plastic`, `soft_tough_armor` and `soft_floodflesh_carrierform` take Halo 2's `tough_terrain_sand`, `tough_inorganic_plastic`, `tough_inorganic_armor_hum` and `tough_floodflesh_carrierform`, so their effects and sounds convert instead of being dropped as "no Halo 2 global material".

A global material's own `material_effects` (`foot`) is not converted: Halo 2's alias material keeps its retail ones, a by-design loss. Halo 3's carry through each object's own `foot` (a biped's, a vehicle's, a weapon's `item.obje.material_effects`, a projectile's material responses), converted with the object (`Cx::foot`). A render water ripple part of a material effect is Halo 2's retail water ripple decal ([weapons.md](weapons.md), "Effects and sounds"). Halo 2's vehicle update has no material effects table (its contact effects are the definition's `+2a0` at markers), so a registered step's material effect logs the runtime gap `vehicle: a registered step's material effect has no Halo 2 service` (`sim_vehicle::step_material_effect`).

## Evidence

[notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tests have run only as a Python mirror of the code against the file, not as the Rust tests.
- The string-id set table is from Assembly's retail description; only Guardian's names were checked.
- The camera cluster's setting changes whole at a cluster boundary: retail's blend between settings is not traced. A split-screen game takes the main view's cluster for every view. At most four settings a map; the decal and water families draw none (water takes slot 0 if it draws any), and Halo 2 objects on a level under Halo 3's atmosphere are not fogged.
- That the halogram's `rmdf` names the same shared vertex shaders as `rmsh` (its `o6` read as the extinction).
- The fetch's gamma (**S**): that it follows each image's `curve`, the gamma-2 curve as `c * c` (Xenos fetches a piecewise-linear gamma), and `unknown` read as gamma 2.
- The terrain's `detail_bump_m_<i>`: retail adds it to the layer's bump (both as fetched); the batch has no texture slot left for three more maps (16), so it is left out.
- Exposure (**S**): the luminance feedback's start and its measure of Halo 2's LDR frame ("Exposure"); the law, the clamp, the scale, the weight map and the settings are retail's. No scripted exposure (the TLS block at `r13 + 0xe0`, zero on a multiplayer map as far as read). The output's `sqrt` follows `ldr_gamma2` into Halo 2's frame.
- `disc_guardian_renders_through_the_standard_family` writes `diagnostics.txt` beside its pictures: each native material's family, `albedo_color`, blend map and layers (coefficient, bump, transforms), each map's curve and mean texel before and after it, the bundle's mean light, the exposure, the pack's size and the coverage by triangle area per option set.
- Culling: Halo 3's cull mode per material is not read.
- Blend (**S**): the blended alpha is written as if `g_exposure.w` were 1; separate alpha blending (0x2e44 bit 1) is taken as off; the sort key is Halo 2's (class 2, the bounds' centre), not Halo 3's own transparent sort, which is not traced. Glass takes the atmosphere as the standard family does (slot 195), before its alpha scales the colour.
- `g_alt_exposure`: the settings and the formula are retail's; a Guardian imported before the alt settings were read draws self-illumination at 1 until it is imported again.
- To the screen (**S**): the LDR target's format and whether the hardware ungammas the composite's fetch are not traced; the composite is taken to read it linear (the depth-of-field variant squares it under `ldr_gamma2`, the plain one does not). The frame takes the curve's output as `sqrt`, as the LDR target under `ldr_gamma2`; retail's front buffer format and `gamma_correct`'s path (`c^(1/1.95)`) are not traced. The hue and saturation matrix is taken as the identity with no screen effect (its TLS block at `r13 + 0x21c` is not read). No bloom.
- The alpha test's reference (**S**): in the render state, not the ucode; taken as 0.5.
