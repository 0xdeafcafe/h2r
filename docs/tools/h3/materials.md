# Halo 3 materials: Guardian's four families, and what a port needs

Status: Partly built. The spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. The WGSL ports (slice 6 of [import.md](import.md)) are not.
Code: `crates/tools/h3map/src/material.rs` (`census`), `crates/tools/h3map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `crates/tools/h3map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`. Tests: `crates/tools/h3map/src/shader_tests.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3map`).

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

## What the ports need

| Need | Families | Source |
|---|---|---|
| Albedo pass: albedo and normal targets | `rmsh`, `rmtr`, `rmhg` | the albedo entry point of each option set on the level |
| SH lightmap lighting (8 + 2 slice arrays, compression constants) | `rmsh`, `rmtr` | static_per_pixel; the lightmap bundle of [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md) |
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

## Not verified

- The disc tests have run only as a Python mirror of the code against the file, not as the Rust tests.
- The string-id set table is from Assembly's retail description; only Guardian's names were checked.
- Which decal materials the level places (`decs` is not typed).
- The two interpolators the lighting pass multiplies and adds are read as fog from their use, not from the vertex shader.
- The SH slice layout of `lightprobe_texture_array` (coefficient order and packing): the next step, against [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md).
