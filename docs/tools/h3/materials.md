# Halo 3 materials: Guardian's four families, and what a port needs

Status: Partly built (slice 11 of [import.md](import.md)). Spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. One native family draws, `rmsh` standard (albedo and SH diffuse; no specular, environment maps or dynamic lights). Its surfaces render too dark against retail (open). Every other option set and family, and most materials, draw the placeholder. Not matched against a retail capture.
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

## Census and the commonest shader

Guardian's census (families, option sets, picks on the level, templates) and what the commonest `rmsh` pixel shaders compute: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md). The native `shader` family fuses the albedo and lighting arms into one forward pass per option set ([import.md](import.md)): the albedo arm's colour and normal feed the lighting arm, Halo 3's exposure applies, and the result goes to Halo 2's LDR frame.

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
out           = sqrt(max(albedo * E / pi * diffuse_coefficient * exposure, 0))
```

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

Each claim with its label (V verified against the file, E engine code, S suspected, Test) and the test that checks it: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md).

## Not verified

Rolled up in [import.md](import.md), "What's left".

- The disc tests have run only as a Python mirror of the code against the file, not as the Rust tests.
- The string-id set table is from Assembly's retail description; only Guardian's names were checked.
- Which decal materials the level places (`decs` is not typed).
- The two interpolators the lighting pass multiplies and adds are read as fog from their use, not from the vertex shader.
- The standard family's albedo arm (**S**): the detail multiplier 4.59479 and the order of base, detail and `albedo_color`. `disc_the_common_rmsh_static_pixel_shaders_disassemble` prints the albedo entry point to check them.
- The curve of an image whose `curve` is `unknown` (read as gamma 2), and that the fetch's gamma follows the image's curve.
- Open: Guardian draws darker than a retail capture: `disc_guardian_renders_through_the_standard_family` prints each native material's `albedo_color`, its maps' mean texels before and after their curve, and the bundle's mean light, which locate the loss.
- Exposure (**S**): `h3::world::EXPOSURE` is 1, not the camera's `g_exposure`; the output's `sqrt` follows `ldr_gamma2` into Halo 2's frame.
- Culling: Halo 3's cull mode per material is not read.
