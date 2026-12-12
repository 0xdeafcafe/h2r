# Halo 3 material inputs and object lighting

Status: Partly built. The converter reads material tags and textures. The renderer samples the imported lighting.
Code: `crates/games/h3-map/src/material.rs`, `crates/games/h3-render/src/objects.rs`.
Switch: [Switches](../../runtime/switches.md).

[Back to Halo 3 materials: Guardian's four families, and what a port needs](materials.md)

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

An object model's material (`h3_convert::model::read`: placed scenery, weapons and their first-person models, the Spartan, the first-person hands and body) whose render method a native family covers (`h3_convert::shader::family_of`) is named by its `@none` key, `halo3\<rm path>@none.rmsh`; the rest keep a placeholder `shad`. The level step stores each as a world material (`halo3_shader`), and `h3_store_level::object_methods` lists their render-method paths for the texture packs: every BSP's pack holds the object materials' maps beside its own (`h3_convert::textures::pack`'s `objects`).

| Piece | Rule |
|---|---|
| Part | a part whose material is a stored Halo 3 shader leaves the item walk (`first_person_items::Native`, `ModelPart.native` by `native_objects_glue::is_family`) |
| Parts the pass does not draw | the standard and halogram families draw on an object; a part of another family is named once at its model's load (`halo 3 part not drawn`) and the frame leaves it out as Halo 3's (`H3Objects::unsupported`), never handing it to the Halo 1 family |
| Vertices | the game's stream formats read to `h3::objects::ObjectVertex` (position, tangent frame, texture coordinate, up to four nodes and weights; `h3::objects::vertices`) |
| Skinning | each vertex blends its nodes' palette rows by weight (`object.wgsl`, `vs_object`); a rigid part has one node at weight 1 |
| Maps | the level's texture pack, installed with the bundle (`h3::objects::install_level`); a material's group is made at its first draw in a level |
| Pass | `H3Objects` in the objects' opaque slot (`ObjectStage`, `Pass::Objects`); the first person's after its layer 3 in the transparents slot (`Pass::FirstPerson`) |
| Per-draw constants | a draw's palette (storage), probe and atmosphere (uniforms) are one blob in the submission's upload ring (`ExternalAttachments::uploads`, `SubmissionUploads::stage_aligned`), each part on the device's offset alignment; the draw group (group 2) has three dynamic offsets and is made once for a ring buffer and a palette class (`draw_slots::Groups`). A palette is padded to 64, 128, ... 4096 rows (at most twice its size; more is cut and named once). A settled scene creates no buffer or bind group per draw; per view it makes the frame block's buffers and group (`h3 object frame`, about five objects). A transparent view's block copy reads the same ring (`Transparents::encode`) |
| Fragment | `standard.wgsl`'s, the batch's `params.y` 3: albedo and the probe's irradiance, then the world's exposure and tone curve |
| Change colours | the object's four, as Halo 2 gives its own objects' shaders ("Change colours"); a material that reads them has a material group per colour set |
| Blended | a material whose blend mode blends draws after the stage's opaque parts, with its blend and no depth write, in the order given (not in the sorted transparent list) |
| Not drawn | `rmtr` and other families on objects; a multiview pass (logged once) |

## Object lighting

Retail lights an object by `static_sh` (entry point 7): ten pixel constants `c1`..`c10`, also vertex `c240`..`c249`, packed by `0x82179f40`. They are a third-order SH, nine coefficients a channel: bands 0 and 1 as stored, from the lightmap texel a ray from the object hits (`0x8215d3a0`, called by `0x8215ca08`; a page read by `0x822b7ec0`, a per-vertex stream by `0x8215f128`), and band 2 made as `I · Y2(d)` (`0x82161ff0`) with `d = normalize(−lum L11, −lum L1-1, lum L10)` and `I` the dominant light's intensity. There is no clamped-cosine term of the dominant light; it feeds the specular only.

Guardian's `scenario.probes` block is empty (its instances' policies: 426 per vertex, 51 per pixel, 2 single probe), so the converter has no probe to carry. The stand-in (**S**): `h3::probe::Probes::at_sphere` casts retail's first ray (`0x8215cee8`: from the sphere centre plus `max(R, 0.05)` straight down `10 · max(R, 0.4)`; [dynamic-lighting.md](dynamic-lighting.md), "Object probes") and takes the first Halo 3 lightmapped BSP surface it hits, its page's SH bilinear at the hit or its per-vertex chart's by barycentric weights, the BSP's mean texel when nothing is under it. One probe lights the whole object; the first person's is the owner's centre.

The probes are the bundle's the Lighting row picks, the level's own or ours (`objects::Level::probes`; [lighting.md](lighting.md), "Our bake"), so every object on the level, Halo 1, 2 or 3, is lit by the bundle the level shows.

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

The maps sit outside the built map, one pack per BSP (`level_packs::texture_pack`), because Guardian's 80 MiB cache budget (`map::writer::cache_size_limit`) cannot hold them as Halo 2 bitmaps (DXN becomes A8R8G8B8, 4x; [bitmaps.md](bitmaps.md)) and only the native pass reads them.

| Piece | Rule |
|---|---|
| Path | `<data>/materials/<map>-bsp<N>/textures.h2tp` (`texture_pack::path_for`) |
| Written by | `h2 import halo3`, `texture packs` step after the level: `h3_convert::textures::pack` over the maps of every BSP material a family draws and of the level's object materials ("Object materials") |
| Found by | `halo3_textures` in the game glue: first pack under `materials/*-bsp<N>/` with the BSP's structure checksum |
| Keys | `map_key` of the bitmap path; image `i` of a framed bitmap ("Map frames") `frame_key(map_key, i)` |
| Formats | `dxt1`, `dxt3`, `dxt5`, `dxn` keep blocks as BC1, BC2, BC3, BC5; others decode to RGBA8 |
| Levels | contiguous from 0 as the bitmap reader gives |
| Curve | gamma 2 (`xrgb_gamma_about_2_0`, `gamma_2_0`, `unknown`), linear (`linear`; `offset_log` a named loss), sRGB |
| In the game | `h3::world::pack_image(pack, key, bc)`: with `bc` (`takes_bc`, the device samples BC) a BC1 to BC3 map whose size is a whole block is kept as its blocks alone, no RGBA decoded (about four times the blocks, on the CPU and, were it uploaded, on the GPU); any other map decodes to RGBA with mips (`texture_pack::decode`) |
| Uploaded once | one `MapCache` a level (`objects::Level::maps`), shared by the world's install and the object parts' material groups; it is never wiped while the level stands (a part group cap or a new level makes the groups again, not the maps) and is dropped with the level or on another device |
| Staging | each map is `write_texture`d a level at a time; wgpu holds every staging buffer until the next submit, and a load submits no frame, so the cache submits an empty queue each 64 MiB written (`world::FLUSH_BYTES`) and the staging is freed in turn |
| Counters | `host.memory.gpu` reads `h3.object_buffers_created`, `h3.object_bind_groups_created` (made by the object path, ever; two readings apart are a frame's share, steady state is the per-view frame block only), `h3.object_draws` and `h3.object_staged_bytes` (draws encoded and bytes staged for their constants, ever), and also reads `h3.map_textures` (textures held), `h3.map_texture_bytes` (bytes written for them: blocks on a BC device, else RGBA), `h3.upload_bytes` (map bytes written to the queue, ever); with `native.decoded_image_bytes` and `metal.current_allocated_bytes` they say whether a load's memory is held maps or transient staging ([agent-api-host.md](../../extensions/agent/agent-api-host.md), "Explain memory growth") |

A water look's maps join the pack too: its two arrays and its cube with their square slices stacked down one RGBA8 texture, mips made per slice, `v8u8` biased by 128 (`h3_convert::water::texture`; [water.md](../../engine/native-render/water.md), "The water pack"). A `v8u8` bump map (Sandtrap's HEV bumps) packs as RGBA8 biased by 128 and read linear, so the family's `t * 2 - 1` gives back the signed vector (`h3_convert::textures::image`; [bitmaps.md](bitmaps.md), "Formats"). Any other map the pack cannot read (a cube or array no water look names, no pixels in the map) is named in the import's errors; the material draws the family default.
