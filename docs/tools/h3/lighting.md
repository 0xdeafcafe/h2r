# Halo 3 static lighting: the SH lightmap, and the bundle it becomes

Status: Partly built (slice 5 of [import.md](import.md)). Per-pixel lighting (clusters and instances with a page) converts into a lightmap bundle the native `rmsh` family draws through its parts' charts. Per-vertex SH and probe constants are not decoded: those parts draw the bundle's mean light. Disc tests compile, not yet run.
Code: `crates/tools/h3convert/src/lighting.rs` (`convert`, `decode_pair`), `crates/formats/content/src/lightmap_bundle.rs` (`Basis::Halo3`, `ShPage`, `Chart`), `lightmap_bundle/irradiance.rs` (`Sample::irradiance`). Tests: `h3convert/src/lighting_tests.rs`, `lightmap_bundle/tests.rs`; disc tier `cargo xtask test --disc -p h3convert`.
Switch: none. Evidence: [notes/2026-12-05-lighting-evidence.md](notes/2026-12-05-lighting-evidence.md).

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

Halo 3 stores incident light per texel as linear SH, a set a colour channel, in world space, plus a dominant light intensity. `static_per_pixel` reads two DXT5 arrays and the BSP's compression scales; `h3convert::lighting` decodes the same texels ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md)).

| Piece | Rule |
|---|---|
| Basis | Real SH bands 0 and 1, order `L00`, `L1-1`, `L10`, `L11`; `Y1-1 = -c y`, `Y10 = c z`, `Y11 = -c x`, `c = 0.4886025` |
| Space | World; the lighting pass evaluates at the albedo pass's world normal |
| Arrays | `lightprobe_texture_array` (8 slices, slice `s` at depth `s + 0.5`); `dominant_light_intensity_map` (2) |
| Pairs | Coefficient `k` is slices `2k`, `2k + 1`; the dominant is its two slices likewise |
| Decode | `L_k = scale_k * a.w * b.w * (2 (a.rgb + b.rgb) - 2)` |
| Scales | `p_lightmap_compress_constant_0.xyz` = `scale_0..2`, `_1.x` = `scale_3`, `_1.y` = dominant; the five floats at `lightmap_bsp_s + 0x8 + 0x18 i` |
| Dominant direction | not stored: `normalize(-lum(L11), -lum(L1-1), lum(L10))`, Rec. 709 |
| Dominant intensity | per texel `rgb`; its SH projection is removed and it returns as a clamped cosine |

```text
d   = normalize(-lum(L3), -lum(L1), lum(L2))          L0..L3 = L00, L1-1, L10, L11
L0' = L0 - 0.2820948 D       L1' = L1 + c d.y D
L2' = L2 - c d.z D           L3' = L3 + c d.x D       (L - Y(d) D)
E   = 0.886227 L0' + 1.023328 (-n.x L3' - n.y L1' + n.z L2')
out = E / pi + k_dom D max(0, dot(n, d))              k_dom: the shader's own weight
diffuse = out * albedo * diffuse_coefficient
```

`0.886227` and `1.023328` are the clamped cosine's band weights times the basis constants. The bundle's evaluator returns `pi * out`, so the family divides by pi ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), "The evaluator").

| Lighting | Where | State |
|---|---|---|
| Per pixel | `lightprobe_texture_array_index` names the image; mesh lightmap coordinates (an instance's through `per_instance_lightmap_texcoords`) | converted |
| Per vertex | `pervertex_block_index` to a `bsp_per_vertex_data` element, `light_probe_vertex_buffer_index` to a buffer; the tag's `lightprobe_data` is empty on Guardian | buffers named, not decoded |
| Probes (`static_sh`) | `probes`: dominant direction and intensity, 9 coefficients a channel; ten constants `p_lighting_constant_0..9` | not read; empty on Guardian |

## The bundle

| Halo 3 | Bundle ([gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md), "The layout") |
|---|---|
| image `i` | page `i`, `Basis::Halo3`, 1 mip, the image's size |
| `L_k` decoded | layer `sh<k>`, `Rgba16Float`, `rgb` |
| dominant intensity | `w` of `sh0`, `sh1`, `sh2`; `sh3.w` is 0 |
| compression scales | multiplied in, not stored |
| cluster or instance with a page | a `Chart` naming the page |
| instance lit per vertex | none written |
| suns | none: folded into the SH |

The state hash is the SHA-256 of the scales, the slices' decoded bytes, the camera exposure and the structure checksum; the tier is `import`. The manifest carries the scenario's camera exposure (`exposure`, [materials.md](materials.md) "Exposure"), which the lighting is drawn under. `h2 import halo3` writes `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` (`content::lightmap_bundle::path_for`). It then removes the bundles the new one supersedes, the same basis, map, BSP and structure checksum (`Bundle::superseded`).

The game takes the newest bundle of basis `halo3` under `lightmaps/*-bsp<N>/` whose manifest names the BSP's structure checksum (`halo3_bundle` in `native_world_glue.rs`, `Bundle::read_manifest`).

## Draw to chart

A stored Halo 3 material carries its chart in its key and root ([materials.md](materials.md), "The stored material"). `h3convert::structure` (the `add` step) gives each converted part's material one slot per chart, so a section mixing charts needs no split. Collision materials name the `@vertex` key.

| Part | Chart | Drawn with |
|---|---|---|
| piece with `lightmap_texture` `t` and lightmap coordinates on every vertex | `Page(t)`, suffix `@page<t>` | the page's four SH layers at its lightmap coordinates |
| anything else (per vertex, unlit) | `None`, suffix `@vertex` | a 1 x 1 mean lit texel (white `L00` when none); a named loss |

On Guardian the per-vertex instances (426 of 479) draw the mean light.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Disc tests have not run; `disc_guardian_lighting_bundle_writes_and_reads_back` prints the decode's plausibility.
- Which constant takes which tag scale, beyond the dominant's being the largest.
- Per-vertex buffer declaration and the `static_per_vertex` decode; probe constant layout.
- The texture filter (the fetch constant is set at run time; the CPU reference reads one texel).
- A Studio render against a Halo 3 capture; `disc_guardian_renders_through_the_standard_family` has none beside it.
- The mean lit texel as a stand-in for per-vertex light.

## Related

[materials.md](materials.md), [geometry.md](geometry.md) (lightmap coordinates, `Piece::lightmap_texture`), [gpu-lightmaps.md](../../rewrites/native-render/lighting/gpu-lightmaps.md).
