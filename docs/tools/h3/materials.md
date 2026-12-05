# Halo 3 materials: Guardian's four families, and what a port needs

Status: Partly built (slice 11 of [import.md](import.md)). Spec tooling is built: shader tags read, microcode disassembled ([xenos-ucode.md](../../formats/xenos-ucode/xenos-ucode.md)), family census. One native family draws, `rmsh` standard (albedo and SH diffuse; no specular, environment maps or dynamic lights). Its surfaces render too dark against retail (open). Every other option set and family, and most materials, draw the placeholder.
Code: `crates/tools/h3map/src/material.rs` (`census`), `h3map/src/shader.rs` (`H3Map::compiled_shaders`, `Compiled::text`), `h3map/src/defs/{pixl,vtsh}.txt`, `H3Map::string_id`; `crates/tools/h3convert/src/shader.rs` (`family`, `stored`, `Chart`), `crates/formats/tags/src/h3_shader.rs` (`Halo3Shader`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`halo3_shader`), `crates/rewrites/native-render/src/h3/` (`standard.wgsl`, `world.rs`, `reference.rs`), `crates/extensions/game-render/src/native_world_glue.rs` (`Drawn::Halo3`, `halo3_bundle`). Tests: `h3map/src/shader_tests.rs`, `h3convert/src/{shader_tests,render_tests}.rs`, `formats/tags/src/shader_tests.rs` (`h3_shader_group_switch`), `native-render/tests/h3_world.rs`; disc tier `cargo xtask test --disc -p h3map -p h3convert`.
Switch: none. Census and the commonest shader's disassembly: [notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md).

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

A level `rmsh` the native family covers is stored under its own key of group `rmsh` (`tags::h3_shader`), a fixed 0x80-byte root naming the converted maps. Every other material stays a copy of Halo 2's `shaders\invalid` under a `shad` key, named in the import's errors with the category that refused it.

| Offset | Field | From |
|---|---|---|
| `0x00` | `u16` family (1 standard) | picks (`h3convert::shader::family`) |
| `0x02` | `u16` flags; bit 0 bump map drawn | `bump_mapping=standard` |
| `0x04` | `i32` lightmap page, -1 none | the key's chart |
| `0x08` | `albedo_color`, 4 `f32` | `postprocess[0].float_constants` by the template's names |
| `0x18`, `0x28`, `0x38` | base, detail, bump transform (scale x, y, offset x, y) | the constant each `texture_transform_constant_index` names |
| `0x48` | `diffuse_coefficient` | as `albedo_color` |
| `0x50`, `0x58`, `0x60` | `u64` base, detail, bump keys in the texture pack, 0 none: FNV-1a 64 of the lower-cased bitmap path (`tags::h3_shader::map_key`) | `postprocess[0].textures` |

The key is the material path plus `@page<p>` or `@vertex` (`h3convert::shader::Chart`): one slot per chart ([lighting.md](lighting.md), "Draw to chart"). The level step (`halo3_shader`) reads the `rmsh` by name and writes the root. A built map carries no Halo 3 bitmap.

## The texture pack

The maps sit outside the built map, one pack per BSP (`content::texture_pack`), because Guardian's 80 MiB cache budget (`map::writer::cache_size_limit`) cannot hold them as Halo 2 bitmaps (DXN becomes A8R8G8B8, 4x; [bitmaps.md](bitmaps.md)) and only the native pass reads them.

| Piece | Rule |
|---|---|
| Path | `<data>/materials/<map>-bsp<N>/textures.h2tp` (`texture_pack::path_for`) |
| Written by | `h2 import halo3`, `lightmaps` step: `h3convert::textures::pack` over the maps of every `rmsh` the family draws |
| Found by | `halo3_textures` in the game glue: first pack under `materials/*-bsp<N>/` with the BSP's structure checksum |
| Keys | `map_key` of the bitmap path |
| Formats | `dxt1`, `dxt3`, `dxt5`, `dxn` keep blocks as BC1, BC2, BC3, BC5; others decode to RGBA8 |
| Levels | contiguous from 0 as the bitmap reader gives |
| Curve | gamma 2 (`xrgb_gamma_about_2_0`, `gamma_2_0`, `unknown`), linear (`linear`; `offset_log` a named loss), sRGB |
| In the game | decoded to RGBA with mips (`texture_pack::decode`); BC1 to BC3 blocks kept for a device that samples BC |

A map the pack cannot read (cube, array, interleaved, no pixels) is named in the import's errors; the material draws the family default.

## The standard family

Picks drawn (`h3convert::shader::STANDARD`): `albedo=default`, `bump_mapping=standard`, `off` or `detail`, `alpha_test=none`, `self_illumination=off`, `blend_mode=opaque`, `parallax=off`, `simple` or `interpolated`; any `specular_mask`, `material_model`, `environment_mapping`. `bump_mapping=detail` draws its `bump_map` alone and parallax draws flat (`APPROXIMATED`, named in the import's losses). It covers the commonest set (27 level materials) and the other level sets with these picks.

One forward pass a material (`native_render::h3::STANDARD`, CPU reference `h3::reference::shade`):

```text
base, detail  = curve(texel(map, uv * scale + offset))   the map's curve: c * c, c, or sRGB
albedo        = base * detail * 4.59479 * albedo_color
n             = bump ? T/B/N * (bump.xy * 2 - 1, z rebuilt) : interpolated normal
E             = xps_lightmap_halo3(sh0..sh3 at the lightmap uv, n)     the bundle's evaluator
out           = sqrt(max(albedo * E / pi * diffuse_coefficient * exposure, 0))
```

| Left out | Drawn instead |
|---|---|
| Specular (two-lobe Phong analytical and area, mask) | nothing |
| Environment maps (dynamic, per-pixel) | nothing |
| Simple (dynamic) lights | nothing |
| The two fog interpolators | no fog on Halo 3 surfaces |
| Per-vertex SH | the bundle's mean lit texel ([lighting.md](lighting.md), "Draw to chart") |

Culling is off, depth writes `LessEqual`, as Halo 1's world families.

## In the world pass

`Drawn::Halo3` (`tags::material`) picks a shader of group `rmsh` before any Halo 2 rule. The glue (`native_world_glue.rs`) takes each cluster part with positions and texture coordinates and installs it with `ProgramSet::install_h3`, maps from the pack by key (`halo3_map`). Placed instances of a Halo 3 material are refused, named. Lighting is the BSP's bundle by structure checksum (`halo3_bundle`); with none the family draws in white light and logs it.

`H3World` (`native_render::h3::world`) shares Halo 1's view block, frame uniform and direct pass (`ProgramSet::family_batch`, `family_pipelines`, [h1-shaders.md](../../rewrites/native-render/h1-shaders.md)). A batch binds a uniform block (with the maps' curves), three maps (white, grey 128, flat when absent) and the page's four SH layers, or a 1 x 1 mean lit texel for a part with no page.

## What the ports need

| Need | Families | Source |
|---|---|---|
| Albedo pass (albedo, normal targets) | `rmsh`, `rmtr`, `rmhg` | each option set's albedo entry point |
| SH lightmap lighting | `rmsh`, `rmtr` | static_per_pixel ([lighting.md](lighting.md)) |
| Per-object SH (10 constants + dominant) | objects, instances | static_sh |
| Two-lobe Phong, Fresnel, area specular | `rmsh` (56 level), `rmtr` diffuse_plus_specular | static_per_pixel |
| Dynamic cube maps, blend, roughness LOD | `rmsh` dynamic (53) | static_per_pixel |
| Simple lights loop | every lit family | static_per_pixel, dynamic_light |
| Self-illumination, parallax, alpha test, pre-multiplied blend | `rmsh` (about a sixth of the level) | matching option sets |
| Morph blend of up to three materials | `rmtr` | albedo, static_per_pixel |
| Additive halogram with edge fade | `rmhg` (1 on the level) | albedo, static entry points |
| Decal with alpha blend | `rmd ` | `default` |

## Evidence

[notes/2026-12-05-materials-evidence.md](notes/2026-12-05-materials-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Open: Guardian draws darker than a retail capture; `disc_guardian_renders_through_the_standard_family` prints each material's `albedo_color`, map means before and after the curve, and the bundle's mean light.
- Disc tests ran only as a Python mirror, not as Rust tests; the string-id set table is Assembly's, checked on Guardian's names only.
- Which decal materials the level places (`decs` untyped).
- The two interpolators read as fog from use, not from the vertex shader.
- The albedo arm (**S**): detail multiplier 4.59479 and the order of base, detail, `albedo_color`; `disc_the_common_rmsh_static_pixel_shaders_disassemble` prints it.
- The curve of an `unknown` image (read as gamma 2), and that the fetch's gamma follows it.
- Exposure (**S**): `h3::world::EXPOSURE` is 1, not `g_exposure`; `sqrt` follows `ldr_gamma2`.
- Halo 3's cull mode per material is not read.
