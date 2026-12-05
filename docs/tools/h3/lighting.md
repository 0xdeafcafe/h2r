# Halo 3 static lighting: the SH lightmap, and the bundle it becomes

Status: Partly built. Per-pixel lighting (clusters and instances with a page) converts into a Halo 3 lightmap bundle, which the import writes and the native `rmsh` family draws through its parts' charts. The per-vertex data's decode and the probe constants are not read: those parts draw the bundle's mean light. The disc tests are written and compiled, not yet run.
Code: `crates/tools/h3convert/src/lighting.rs` (`convert`, `decode_pair`), `crates/formats/content/src/lightmap_bundle.rs` (`Basis::Halo3`, `ShPage`, `Chart`), `crates/formats/content/src/lightmap_bundle/irradiance.rs` (`Sample::irradiance`). Tests: `crates/tools/h3convert/src/lighting_tests.rs`, `crates/formats/content/src/lightmap_bundle/tests.rs`.
Switch: none. The disc tests are the disc tier (`cargo xtask test --disc -p h3convert`).

Halo 3 stores incident light per lightmap texel as linear SH a colour channel in world space, with the strongest light (the dominant light) stored as an intensity beside it. `static_per_pixel` reads it from two DXT5 texture arrays and the BSP's compression scales; `h3convert::lighting` decodes the same texels into a lightmap bundle ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md)), and one evaluator draws it. Slice 5 of [import.md](import.md).

```mermaid
flowchart LR
  sldt[sLdT lightmap_bsp_s] -- lightprobe_texture_reference --> sh[DXT5 array, 8 slices]
  sldt -- dominant_light_intensity_texture_reference --> dom[DXT5 array, 2 slices]
  sldt -- lightmap_compress_scale_0..3, _dominant --> dec
  sh --> dec[pair sums times scales]
  dom --> dec
  dec --> page[bundle page: sh0..sh3, dominant in w]
  sldt -- clusters, instances --> charts[bundle charts]
  page --> eval[irradiance: CPU reference and LIGHTMAP_WGSL]
```

## The SH lightmap

| Piece | Rule |
|---|---|
| Basis | Real SH, bands 0 and 1, in the order `L00`, `L1-1`, `L10`, `L11` with `Y1-1 = -c y`, `Y10 = c z`, `Y11 = -c x` (`c = 0.4886025`); one coefficient set a channel |
| Space | World: the albedo pass writes the world normal, and the lighting pass evaluates the SH at it with no frame change |
| Texture | `lightprobe_texture_array`, a DXT5 array of 8 slices, read with the lightmap coordinates (slice `s` at depth `s + 0.5`); `dominant_light_intensity_map`, a DXT5 array of 2 slices |
| Pairs | Coefficient `k` is slices `2k` and `2k + 1`: their `rgb` sum is the coefficient's red, green and blue; the dominant intensity is the two dominant slices the same way |
| Decode | `L_k = scale_k * a.w * b.w * (2 (a.rgb + b.rgb) - 2)` for the pair `a`, `b`: the two alphas multiply into a texel scale, the sum maps `[0, 2]` to `[-2, 2]` |
| Scales | `p_lightmap_compress_constant_0.xyz` are `scale_0..2`, `_1.x` `scale_3`, `_1.y` the dominant's; they are the five floats `sLdT` holds at `lightmap_bsp_s + 0x8 + 0x18 i` (`lightmap_compress_scale_*`) |
| Dominant direction | Not stored: the unit gradient of the luminance's linear part, `normalize(-lum(L11), -lum(L1-1), lum(L10))`, Rec. 709 weights |
| Dominant intensity | Stored per texel (`rgb`); the dominant light's SH projection is taken out of the coefficients and the light comes back as a clamped cosine |

What `static_per_pixel` computes from one texel, `n` the unit world normal:

```text
d   = normalize(-lum(L3), -lum(L1), lum(L2))          L0..L3 = L00, L1-1, L10, L11
L0' = L0 - 0.2820948 D       L1' = L1 + c d.y D
L2' = L2 - c d.z D           L3' = L3 + c d.x D       (L - Y(d) D)
E   = 0.886227 L0' + 1.023328 (-n.x L3' - n.y L1' + n.z L2')
out = E / pi + k_dom D max(0, dot(n, d))              k_dom: the shader's own weight
diffuse = out * albedo * diffuse_coefficient
```

`0.886227` and `1.023328` are the clamped cosine's band weights times the basis constants (`pi Y00`, `2 pi / 3 c`). The bundle's evaluator returns `pi * out` (irradiance), so a Halo 3 family divides by pi as the shader does ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), "The evaluator").

## Objects and instances

| Lighting | Where | Read |
|---|---|---|
| Per pixel | a cluster's or instance's `lightprobe_texture_array_index` names the image; the mesh's lightmap coordinates (an instance's own buffer through `per_instance_lightmap_texcoords`) address it whole | converted |
| Per vertex | an instance's `pervertex_block_index` names a `bsp_per_vertex_data` element; its `light_probe_vertex_buffer_index` names a vertex buffer of the lighting geometry. The tag's own `lightprobe_data` (per vertex: dominant intensity, `L0..L3` a channel, `i16`) is empty on Guardian | buffers named, not decoded |
| Probes (`static_sh`) | `probes`: dominant direction and intensity, 9 coefficients a channel (quadratic SH); the shader takes ten constants `p_lighting_constant_0..9` and `k_ps_dominant_light_direction`/`_intensity` | not read; empty on Guardian |

On Guardian: one image (both arrays), 26 clusters and 45 instances per pixel, 426 instances per vertex, 8 with neither.

## The bundle

| Halo 3 | Bundle ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), "The layout") |
|---|---|
| image `i` | page `i`, `Basis::Halo3`, 1 mip, the image's size |
| `L_k` decoded | layer `sh<k>`, `Rgba16Float`, `rgb` |
| dominant intensity decoded | `w` of `sh0`, `sh1`, `sh2` (red, green, blue); `sh3.w` is 0 |
| the compression scales | multiplied in, not stored |
| cluster or instance with a page | a `Chart` naming the page |
| instance lit per vertex | none written: the decode is not read |
| suns | none: Halo 3 folds them into the SH |

The state hash is the SHA-256 of the scales, the slices' decoded bytes and the structure checksum; the tier is `import`.

`h2 import halo3` writes each BSP's bundle to `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` (`content::lightmap_bundle::path_for`; the import's `lightmaps` step, [import.md](import.md)). The game finds it by the BSP's index and structure checksum: the first bundle of basis `halo3` under `lightmaps/*-bsp<N>/` whose manifest names that checksum (`halo3_bundle` in `native_world_glue.rs`, reading only the manifest with `Bundle::read_manifest`).

## Draw to chart

A stored Halo 3 material carries its chart in its key and its root ([materials.md](materials.md), "The stored material"). The structure conversion (`h3convert::structure`, the `add` step) gives each converted part's material one slot per chart:

| Part | Chart | Drawn with |
|---|---|---|
| a piece with `lightmap_texture` `t` and a lightmap coordinate on every vertex | `Page(t)`, key suffix `@page<t>` | the page's four SH layers at the part's lightmap coordinates |
| anything else (lit per vertex, unlit) | `None`, key suffix `@vertex` | a 1 x 1 texture of the bundle's mean lit texel (white `L00` when the bundle has none), a named loss |

Each slot is its own material in the `sbsp`, so a section that mixes charts needs no split. Collision materials name the `@vertex` key. On Guardian the per-vertex instances (426 of 479) draw the mean light until the per-vertex decode is read.

## Evidence

| Claim | Label | Where |
|---|---|---|
| Slice reads, pair sums, `2 x - 2`, the alpha products, which constant scales which pair, the luminance direction, the projection taken out, the band weights, `/ pi` and the dominant cosine | **V**, read from the disassembly of the commonest `rmsh` set's `static_per_pixel` | `disc_the_common_rmsh_static_pixel_shaders_disassemble` (`crates/tools/h3map/src/shader_tests.rs`) |
| The four alpha products: the disassembler hides a scalar op that writes no register, so the first factor of each product (`ps`) is inferred from the pattern of the other three | **S** | print scalar ops with an empty write mask |
| The basis order and signs | **Test** | `halo3_signs_follow_the_real_sh_basis`, `halo3_a_projected_light_leaves_only_its_cosine` |
| The five scales sit at `+0x8 + 0x18 i`, every other float of the nine rows is 0; their order matches the constants' | **V** for the bytes (a script against Guardian), **S** for the order: the dominant's is the largest | `disc_guardian_lighting_bundle_writes_and_reads_back` prints them |
| Both arrays are one 1024 x 1024 DXT5 image, no mips, linear curve | **V** (script) | the same test |
| The per-pixel, per-vertex and unlit counts above | **V** (script) | the same test |

## Not verified

- The disc tests have not run; the decode's plausibility (band 0 positive, the dominant light non-negative) is what `disc_guardian_lighting_bundle_writes_and_reads_back` prints.
- Which constant takes which tag scale, beyond the dominant's being the largest.
- The per-vertex buffers' declaration and the vertex shader's decode (`static_per_vertex`); the test prints each buffer's declaration and stride.
- The probe constants' layout (`static_sh`), for objects.
- The texture filter: the fetch constant is set at run time; the CPU reference reads one texel.
- A Studio render against a Halo 3 capture (slice 5's proof). `disc_guardian_renders_through_the_standard_family` (`crates/tools/h3convert/src/render_tests.rs`) draws Guardian lit through the bundle, with no capture beside it.
- The mean lit texel as a stand-in for per-vertex light: its level against the per-vertex buffers'.

## Related

- [materials.md](materials.md): what the lighting pass computes around this.
- [geometry.md](geometry.md): the lightmap coordinates and `Piece::lightmap_texture`.
- [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md): the bundle and the evaluator.
