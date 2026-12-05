# Halo 3 materials: Guardian's four families, and what a port needs

Status: Partly built. The spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. One native family is built, `rmsh` standard (albedo and SH diffuse, no specular or reflections); the other option sets and families (slice 11 of [import.md](import.md)) draw the placeholder. Not yet seen in the game or against a retail capture.
Code: `crates/tools/h3map/src/material.rs` (`census`), `crates/tools/h3map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `crates/tools/h3map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`; `crates/tools/h3convert/src/shader.rs` (`family`, `stored`, `Chart`), `crates/formats/tags/src/h3_shader.rs` (`Halo3Shader`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`halo3_shader`), `crates/rewrites/native-render/src/h3/` (`standard.wgsl`, `world.rs`, `reference.rs`), `crates/extensions/game-render/src/native_world_glue.rs` (`Drawn::Halo3`, `halo3_bundle`). Tests: `crates/tools/h3map/src/shader_tests.rs`, `crates/tools/h3convert/src/{shader_tests,render_tests}.rs`, `crates/formats/tags/src/shader_tests.rs` (`h3_shader_group_switch`), `crates/rewrites/native-render/tests/h3_world.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3map -p h3convert`).

A Halo 3 material (`rmsh`, `rmtr`, `rmd `, `rmhg`) picks one option per category of its `render_method_definition` and names the `render_method_template` compiled for that pick. The template names a pixel and a vertex shader tag holding Xenos microcode per entry point. The ports read that microcode as spec, family by family, like Halo 1's nine families.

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
| Option set | `rm*.options` (`short` per element) | One index a category, in `rmdf.categories` order; a missing index is option 0 |
| Template | `rm*.postprocess[0].shader_template` | One template per option set on Guardian (the census checks it) |
| Entry points offered | `rmt2.available_entry_points` | A flag set may name an entry point with no compiled pixel shader (`shadow_generate`) |
| Shaders of an entry point | `pixl.entry_points[e]` | `start_index`, `count` into `compiled_shaders`; `shader::pixel_entry_point` |
| Compiled shader | `compiled_shaders[i].runtime_shader` | A D3D shader object (0x28 bytes pixel, 0x368 vertex), then the container header; the object's word at +0x10 is the data address |
| Parameter names | `xenon_constants` | String id, register start and count, register set (bool, int, float, sampler) |
| String ids | header +0x158 (count, size, index, data) | Set (bits 16..24) and index (bits 0..16) to a global index: `string_index` |

Sampler `s<n>` in a constant table is texture fetch constant `tf<n>` in the microcode. A pixel shader's bool `b<n>` and loop constant `i<n>` appear in the microcode as `b<n+128>` and `i<n+16>`.

## Census: Guardian

The map holds the level's materials and every object's. "Level" counts the materials Guardian's structure BSP names (`sbsp.materials`).

| Family | Materials | On the level | Option sets | Categories | Entry points with pixel shaders |
|---|---|---|---|---|---|
| `rmsh` shader | 350 | 64 | 128 (22 on the level) | 10 | albedo, static_per_pixel, static_per_vertex, static_sh, static_prt_ambient/linear/quadratic, dynamic_light, active_camo, lightmap_debug_mode, vertex_color_lighting, dynamic_light_cinematic |
| `rmtr` terrain | 6 | 6 | 4 | 6 | albedo, static_per_pixel, static_per_vertex, static_sh, dynamic_light, lightmap_debug_mode, dynamic_light_cinematic |
| `rmd ` decal | 11 | 0 | 6 | 6 | default |
| `rmhg` halogram | 41 | 1 | 15 | 7 | as `rmsh`, without active_camo and lightmap_debug_mode |

Decals reach the level through the scenario's `decs` palette, which is not traced here.

### `rmsh` picks on the level (64 materials)

| Category | Options picked (materials) |
|---|---|
| albedo | default 61, two_detail 1, color_mask 1, constant_color 1 |
| bump_mapping | standard 43, detail 15, off 6 |
| alpha_test | none 62, simple 2 |
| specular_mask | specular_mask_from_diffuse 56, no_specular_mask 4, specular_mask_from_texture 4 |
| material_model | two_lobe_phong 56, diffuse_only 5, glass 3 |
| environment_mapping | dynamic 53, none 6, per_pixel 5 |
| self_illumination | off 51, illum_detail 7, simple 6 |
| blend_mode | opaque 61, pre_multiplied_alpha 2, alpha_blend 1 |
| parallax | off 52, simple 11, interpolated 1 |
| misc | first_person_never 64 |

The commonest set in the map, `bump_mapping=standard specular_mask=specular_mask_from_diffuse material_model=two_lobe_phong environment_mapping=dynamic` (30 materials), is also the level's (27). Its template takes 18 float parameters (`albedo_color`, `diffuse_coefficient`, `specular_coefficient`, normal and glancing specular power and tint, `fresnel_curve_steepness`, area, analytical and environment specular contributions, `albedo_specular_tint_blend`, `analytical_anti_shadow_control`, `env_tint_color`, `env_roughness_scale`, and a transform per map), 2 bools (`no_dynamic_lights`, `order3_area_specular`) and three samplers (`base_map`, `detail_map`, `bump_map`).

### The other families

| Family | Picks | Parameters and samplers of the commonest set |
|---|---|---|
| `rmtr` | blending morph (all); environment_map none (all); material_0 to 2: diffuse_only or diffuse_plus_specular or off; material_3 off (all) | `blend_map`, `global_albedo_tint`, per material `base_map_m_<i>`, `detail_map_m_<i>`, `bump_map_m_<i>`, `detail_bump_m_<i>`; specular adds diffuse/specular coefficient, power, tint, fresnel, area and analytical specular per material |
| `rmd ` | albedo diffuse_only 7, emblem_change_color 2, change_color 2; blend alpha_blend 10, additive 1; render_pass pre_lighting (all) | `u_tiles`, `v_tiles`; `base_map` (or `change_color_map`, or two emblem samplers) |
| `rmhg` | blend additive 40; self_illumination self_illum_times_diffuse 11, plasma 10, illum_detail 9, multilayer_additive 7; edge_fade simple 17; overlay additive_detail 6 | `base_map`, `detail_map`, `albedo_color`, `self_illum_map`, `self_illum_color`, `self_illum_intensity`; the level's one halogram is `self_illumination=simple edge_fade=simple` |

`disc_census_of_guardians_four_material_families` prints every option set with its template's entry points, parameters and samplers.

## What the commonest `rmsh` computes

Its pixel shaders, disassembled by `disc_the_common_rmsh_static_pixel_shaders_disassemble`:

| Entry point | Reads | Computes | Writes |
|---|---|---|---|
| albedo | `base_map`, `detail_map`, `bump_map` at the mesh UVs (each with its transform) | albedo = base × detail × `albedo_color`; normal from the two-channel bump map (z rebuilt), into world space by the interpolated tangent frame | oC0 albedo (alpha: specular mask), oC1 world normal packed to [0, 1] |
| static_per_pixel | the albedo and normal targets at the pixel's screen position (point, unnormalised); `lightprobe_texture_array` (8 slices) and `dominant_light_intensity_map` (2 slices) at the lightmap UV | SH lightmap decoded by `p_lightmap_compress_constant_0/1`; diffuse irradiance from the SH at the normal; a dominant direction from the SH's luminance; two-lobe Phong (normal/glancing power and tint blended by a Fresnel curve) for analytical and area specular; `analytical_anti_shadow_control`; up to `simple_light_count_int` simple lights (5 registers each) unless `no_dynamic_lights`; reflection into two dynamic cube maps blended by `dynamic_environment_blend`, LOD from `env_roughness_scale` | albedo × diffuse × `diffuse_coefficient` + specular × `specular_coefficient` × mask, then × and + two interpolators (fog), × `g_exposure`: oC0 and oC1 (HDR), each optionally square-rooted (`ldr_gamma2`, `hdr_gamma2`) |
| static_sh | the same targets | as static_per_pixel, with the SH from ten constants (`p_lighting_constant_0..9`) and `k_ps_dominant_light_direction`/`_intensity`, no lightmap textures | the same |

The native `shader` family fuses the two into one forward pass per option set (the owner's pick, [import.md](import.md)): the albedo arm's colour and normal feed the lighting arm directly, with no intermediate targets. Halo 3's exposure applies, and the result goes to Halo 2's LDR frame.

## The stored material

A level `rmsh` the native family covers is stored under its own key of group `rmsh` (`tags::h3_shader`), a fixed root of 0x80 bytes that names the converted bitmaps. Every other material stays a copy of Halo 2's `shaders\invalid` under a `shad` key, named in the import's errors with the category that refused it.

| Offset | Field | From |
|---|---|---|
| `0x00` | `u16` family (1: standard) | the picks (`h3convert::shader::family`) |
| `0x02` | `u16` flags, bit 0: the bump map is drawn | `bump_mapping=standard` |
| `0x04` | `i32` lightmap page, -1 for none | the key's chart |
| `0x08` | `albedo_color`, 4 `f32` | `postprocess[0].float_constants`, named by the template's `float_constants` |
| `0x18`, `0x28`, `0x38` | base, detail, bump transform: scale x, y, offset x, y | the float constant each texture's `texture_transform_constant_index` names |
| `0x48` | `diffuse_coefficient` | as `albedo_color` |
| `0x50`, `0x58`, `0x60` | `u64` keys of the base, detail and bump maps in the BSP's texture pack, 0 for none: FNV-1a 64 of the Halo 3 bitmap path, lower-cased (`tags::h3_shader::map_key`) | `postprocess[0].textures`, named by the template's `textures` |

The root names no tag, so a built map carries no Halo 3 bitmap: the maps are in the texture pack beside it.

The key is the material's path with a chart suffix, `@page<p>` or `@vertex` (`h3convert::shader::Chart`): a material whose parts read different charts is one material slot per chart ([lighting.md](lighting.md), "Draw to chart"). The structure's render and collision materials name these keys; the level step (`halo3_shader`) reads the `rmsh` from the map by name and writes the root.

## The texture pack

The maps the native materials read sit outside the map, in one pack per BSP (`content::texture_pack`), written by the import beside the lightmap bundle and found the same way. Guardian's multiplayer map has an 80 MiB cache budget (`map::writer::cache_size_limit`, the retail header validator's per-type limit), and the maps, held as Halo 2 bitmaps (a normal map's DXN becomes A8R8G8B8, four times the bytes, [bitmaps.md](bitmaps.md)), would take the built map past it. The native pass is the only reader of these pixels, so they need not be in the cache at all.

| Piece | Rule |
|---|---|
| Path | `<data>/materials/<map>-bsp<N>/textures.h2tp` (`texture_pack::path_for`) |
| Written by | `h2 import halo3`, the `lightmaps` step: `h3convert::textures::pack` over the maps of every `rmsh` of the BSP the family draws |
| Found by | the game's glue (`halo3_textures`): the first pack under `materials/*-bsp<N>/` whose structure checksum is the BSP's |
| Keys | `map_key` of the bitmap path, the stored root's keys |
| Formats | Halo 3 `dxt1`, `dxt3`, `dxt5`, `dxn` keep their blocks as BC1, BC2, BC3, BC5; every other format is decoded to RGBA8 |
| Levels | the contiguous levels from 0 that the bitmap reader gives |
| Curve | the image's `curve`: gamma 2 (`xrgb_gamma_about_2_0`, `gamma_2_0`, and `unknown`), linear (`linear`, `offset_log` named as a loss), sRGB |
| In the game | each map is decoded to RGBA with its mips (`texture_pack::decode`), its BC1 to BC3 blocks kept for a device that samples BC |

A map the pack cannot read (a cube or array, an interleaved texture, no pixels) is left out, named in the import's errors, and the material draws the family's default for it.

## The standard family

The picks it draws (`h3convert::shader::STANDARD`): `albedo=default`, `bump_mapping=standard`, `off` or `detail`, `alpha_test=none`, `self_illumination=off`, `blend_mode=opaque`, `parallax=off`, `simple` or `interpolated`; any `specular_mask`, `material_model` and `environment_mapping`. `bump_mapping=detail` draws its `bump_map` alone and parallax draws flat (`APPROXIMATED`, each named in the import's losses). It covers the commonest set (27 level materials) and the other level sets with these picks; the import's report counts the stored materials and names the rest.

One forward pass a material (`native_render::h3::STANDARD`, CPU reference `h3::reference::shade`):

```text
base, detail  = curve(texel(map, uv * scale + offset))   the map's curve: c * c, c, or sRGB
albedo        = base * detail * 4.59479 * albedo_color
n             = bump ? T/B/N * (bump.xy * 2 - 1, z rebuilt) : interpolated normal
E             = xps_lightmap_halo3(sh0..sh3 at the lightmap uv, n)     the bundle's evaluator
out           = sqrt(max(albedo * E / pi * diffuse_coefficient * exposure, 0))   ldr_gamma2's sqrt
exposure      = pi / Y(mean lit texel's irradiance over the six axes)    h3::world::auto_exposure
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

The shader applies no gamma: the texture fetch does, by each image's curve. The bump map is used as fetched, so the fetch returns it signed; the family maps the stored bytes with `* 2 - 1`.

| What the family leaves out | Drawn instead |
|---|---|
| Specular: two-lobe Phong analytical and area, the specular mask | nothing |
| Environment maps (dynamic and per-pixel cubes) | nothing |
| Simple (dynamic) lights | nothing |
| The two fog interpolators | no fog on Halo 3 surfaces |
| Per-vertex SH | the bundle's mean lit texel ([lighting.md](lighting.md), "Draw to chart") |

Culling is off and depth writes `LessEqual`, as Halo 1's world families.

## In the world pass

`Drawn::Halo3` (`tags::material`) picks out a shader of group `rmsh` before any Halo 2 rule. The glue (`native_world_glue.rs`) takes every cluster part of such a material that has positions and texture coordinates, and installs the looks with `ProgramSet::install_h3`, each map taken from the BSP's texture pack by key (`halo3_map`). Placed instances of a Halo 3 material are refused, named. The lighting is the BSP's Halo 3 bundle found by structure checksum (`halo3_bundle`); with none, the family draws in white light and logs it.

`H3World` (`native_render::h3::world`) shares Halo 1's view block, frame uniform and direct pass (`ProgramSet::family_batch`, `family_pipelines`, [h1-shaders.md](../../rewrites/native-render/h1-shaders.md)). A batch binds its uniform block (with the base and detail maps' curves), its three maps (white, grey 128, flat when absent or missing from the pack) and the four SH layers of its page, or a 1 x 1 texture of the bundle's mean lit texel for a part with no page.

## What the ports need

| Need | Families | Source |
|---|---|---|
| Albedo pass: albedo and normal targets | `rmsh`, `rmtr`, `rmhg` | the albedo entry point of each option set on the level |
| SH lightmap lighting (8 + 2 slice arrays, compression constants) | `rmsh`, `rmtr` | static_per_pixel, decoded in [lighting.md](lighting.md); the bundle's evaluator ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), "The evaluator") |
| Per-object SH (10 constants + dominant light) | objects, instances | static_sh |
| Two-lobe Phong, Fresnel, area specular | `rmsh` (56 level materials), `rmtr` diffuse_plus_specular | static_per_pixel |
| Dynamic cube maps, blend, roughness LOD | `rmsh` dynamic (53) | static_per_pixel |
| Simple lights loop | every lit family | static_per_pixel, dynamic_light |
| Self-illumination, parallax, alpha test, pre-multiplied blend | `rmsh` (about a sixth of the level) | the matching option sets |
| Morph blend of up to three materials | `rmtr` | its albedo and static_per_pixel |
| Additive halogram with edge fade | `rmhg` (1 on the level) | its albedo and static entry points |
| Decal with alpha blend | `rmd ` | `default` entry point |

## Evidence

| Claim | Label | Where |
|---|---|---|
| The census numbers above; every material of a family names one definition; one template per option set; every set's template has a pixel shader | V (script against the file, mirroring `census`) | `disc_census_of_guardians_four_material_families` |
| String ids resolve with the set table: category, option, parameter and constant names read as words | V (script) | `string_ids_map_set_and_index_to_the_global_table` (rule), the census test (names) |
| `pixl`/`vtsh` layouts, the object sizes 0x28 and 0x368 and the container right after the object, for all 2,122 shaders | V (script) | `disc_every_guardian_shader_disassembles_with_no_unknown_opcodes` |
| What the commonest `rmsh` computes | V (read from its disassembly) | `disc_the_common_rmsh_static_pixel_shaders_disassemble` |
| The albedo arm: base times detail times 4.59479 times `albedo_color`, no gamma in the shader, the bump map used as fetched | V (read from the albedo entry point's disassembly) | the same test, `$H3_UCODE_OUT` |
| The lit output: times `g_exposure.x`, clamped at 0, square-rooted under `ldr_gamma2` | V (the same, `static_per_pixel` slots 175 to 185) | the same test |
| The family's diffuse arm: SH at the normal, `/ pi`, `diffuse_coefficient` | V (the lighting disassembly, [lighting.md](lighting.md)) | the same test |
| The GPU pass matches the CPU reference (flat and bumped, lit and mean-lit) | Test | `h3_world_a_lit_part_draws_the_reference`, `h3_world_a_part_with_no_chart_reads_the_mean_light` |
| The stored root, its keys and the template-named postprocess values | Test | `a_stored_halo3_shader_reads_back`, `a_stored_material_takes_the_postprocess_values_by_name`, `a_chart_key_names_its_page_and_splits_back` |
| Guardian drawn untextured, albedo only (`sqrt(albedo)`) and lit, from a view inside the most-covered cluster, its maps from the texture pack; the coverage by triangle area per option set | Test (disc), pictures | `disc_guardian_renders_through_the_standard_family` writes `guardian-<dir>-{untextured,albedo,lit}.png` to `$H3_RENDER_OUT` (default `$TMPDIR/h3-guardian-render`) |
| The pack's layout, its refusals and the BC decode | Test | `a_pack_writes_and_reads_back`, `a_bad_pack_is_refused_by_name`, `blocks_decode_as_bc_defines_them` (`crates/formats/content/src/texture_pack_tests.rs`) |
| Each map reads through its curve | Test | `h3_world_each_map_reads_through_its_curve` |

## Not verified

- The disc tests have run only as a Python mirror of the code against the file, not as the Rust tests.
- The string-id set table is from Assembly's retail description; only Guardian's names were checked.
- Which decal materials the level places (`decs` is not typed).
- The two interpolators the lighting pass multiplies and adds are read as fog from their use, not from the vertex shader.
- The fetch's gamma (**S**): that it follows each image's `curve`, the gamma-2 curve as `c * c` (Xenos fetches a piecewise-linear gamma), and `unknown` read as gamma 2.
- The bump map's sign (**S**): the shader uses the fetch as signed; the pack's BC5 is read unsigned and mapped with `* 2 - 1`, right for a biased fetch, not for a two's-complement one. `diagnostics.txt` prints each bump map's mean stored texel (about 0.5 for a biased map).
- Exposure (**S**): retail's `g_exposure` comes from the camera's auto exposure, whose settings are not read; `auto_exposure` stands for it with one value a level. The output's `sqrt` follows `ldr_gamma2` into Halo 2's frame.
- `disc_guardian_renders_through_the_standard_family` writes `diagnostics.txt` beside its pictures: each native material's `albedo_color`, `diffuse_coefficient` and transforms, each map's curve and mean texel before and after it, the bundle's mean light, the exposure, the pack's size and the coverage by triangle area per option set.
- Culling: Halo 3's cull mode per material is not read.
