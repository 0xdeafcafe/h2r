# Halo 3 static lighting: the SH lightmap, and the bundle it becomes

Status: Partly built (slice 5 of [import.md](import.md)). Per-pixel lighting (clusters and instances with a page) and per-vertex SH (instances lit per vertex) convert into a lightmap bundle the native `rmsh` family draws through its parts' charts. Probe constants are not converted (Guardian has none); objects are lit by a stand-in probe from the bundle ([materials.md](materials.md), "Object lighting"). Our own bake of a converted level writes a second bundle beside the import, which Evolved and Dynamic draw ("Our bake"). Disc tests compile, not yet run.
Code: `crates/games/h3-convert/src/lighting.rs` (`convert`, `decode_pair`, `decode_word`, `instances`), `crates/formats/level-packs/src/lightmap_bundle.rs` (`Basis::Halo3`, `ShPage`, `Chart`, `Stream`, `stream_atlas`), `lightmap_bundle/irradiance.rs` (`Sample::irradiance`), `crates/games/h3-render/src/world.rs` (`atlas_texels`, `batch_uniform`), `crates/games/h3-render/src/bundles.rs` (`pick`), `crates/games/h3-convert/src/bake.rs` (`Halo3Level`), `crates/tools/light-bake/src/level.rs` (`LevelSource`). Tests: `h3-convert/src/bake_tests.rs`, `h3-render/src/bundles.rs`, `h3-convert/src/lighting_tests.rs`, `lightmap_bundle/tests.rs`, `native-render/tests/h3_world.rs`; disc tier `cargo xtask test --disc -p h3-convert`.
Switch: none. Evidence: [notes/2026-12-05-lighting-evidence.md](notes/2026-12-05-lighting-evidence.md), [notes/2026-12-06-per-vertex-sh-evidence.md](notes/2026-12-06-per-vertex-sh-evidence.md).

```mermaid
flowchart LR
  sldt[sLdT lightmap_bsp_s] -- lightprobe_texture_reference --> sh[DXT5 array, 8 slices]
  sldt -- dominant_light_intensity_texture_reference --> dom[DXT5 array, 2 slices]
  sldt -- lightmap_compress_scale_0..3, _dominant --> dec
  sh --> dec[pair sums times scales]
  dom --> dec
  dec --> page[bundle page: sh0..sh3, dominant in w]
  sldt -- clusters, instances --> charts[bundle charts]
  sldt -- bsp_per_vertex_data --> pv[lighting geometry buffers, decl 6]
  pv --> stream[bundle streams: one texel a vertex]
  page --> eval[irradiance: CPU reference and LIGHTMAP_WGSL]
  stream --> eval
```

## The SH lightmap

Halo 3 stores incident light per texel as linear SH, a set a colour channel, in world space, plus a dominant light intensity. `static_per_pixel` reads two DXT5 arrays and the BSP's compression scales; `h3_convert::lighting` decodes the same texels ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md)).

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

`0.886227` and `1.023328` are the clamped cosine's band weights times the basis constants. The bundle's evaluator returns `pi * out`, so the family divides by pi ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md), "The evaluator").

| Lighting | Where | State |
|---|---|---|
| Per pixel | `lightprobe_texture_array_index` names the image; mesh lightmap coordinates (an instance's through `per_instance_lightmap_texcoords`) | converted |
| Per vertex | `pervertex_block_index` to a `bsp_per_vertex_data` element, `light_probe_vertex_buffer_index` to a buffer of the lighting geometry; the tag's `lightprobe_data` is empty on Guardian | converted ("Per-vertex SH") |
| Probes (`static_sh`) | `probes`: dominant direction and intensity, 9 coefficients a channel; ten constants `p_lighting_constant_0..9` (bands 0 and 1 stored, band 2 made from the dominant light: [materials.md](materials.md), "Object lighting") | not read; empty on Guardian; objects take the lightmap under them |

## Per-vertex SH

An instance lit per vertex draws through `static_per_vertex`: its vertex shader decodes one 20-byte element a vertex and passes the SH to the pixel shader, which runs `static_per_pixel`'s maths above on it. `h3_convert::lighting` decodes the same elements.

| Piece | Rule |
|---|---|
| Buffer | `bsp_per_vertex_data[pervertex_block_index].light_probe_vertex_buffer_index` in the lighting geometry resource; declaration 6, stride 20 (`geometry::DECL_PER_VERTEX_SH`); one element a vertex of the instance's mesh, in vertex-buffer order. Another declaration or stride fails the conversion |
| Element | five big-endian `BYTE4N` words (`TEXCOORD3..7`, stream 4): the dominant intensity, then `L00`, `L1-1`, `L10`, `L11` |
| Word | bytes `exponent, blue, green, red`; `snorm(b) = max(b / 127, -1)` |
| Decode | `rgb = snorm(red, green, blue) * 2^(31.75 * snorm(exponent))`, no compression scale |

```text
word  = [e, b, g, r]                       bytes, first to last
value = (r, g, b) / 127 * exp2(31.75 * e / 127)
o5..o7 = red, green, blue of L00, L1-1, L10, L11      o8.xyz = dominant
```

In the bundle each instance's elements are one stream (`Stream`, `StreamData::Halo3`), its texels laid out as a page texel is (coefficient `k` in `sh<k>`, the dominant in `w` of `sh0..sh2`), and a chart naming the stream. The streams lie end to end in one atlas, 1024 texels wide (`lightmap_bundle::stream_atlas`). A vertex's lightmap coordinates hold its atlas texel over 32767 (`atlas_coordinates`), exact in a structure section's normalised 16-bit lightmap stream (`0x1f`). The family's vertex stage loads the four SH layers at that texel and interpolates them across the triangle, as retail interpolates `o5..o8`; the pixel stage evaluates them as a page texel.

## A two-BSP campaign zone

`crates/games/h3-convert/src/lighting/zone.rs` links the two source bundles to the composed structure before the importer writes its materials and water. It selects each lighting row by scenario BSP index. Both imports must match their source structure checksums and agree on the map, exposure, exposure weights and sky sun.

| Reference in the second BSP | Offset in the zone |
|---|---|
| Cluster chart | First BSP's source cluster count, excluding spill sections |
| Instance chart | First BSP's placement count, including unlit placements |
| Page chart, shader key, mesh or water page | First BSP's page count |
| Stream chart | First BSP's stream count |
| Vertex-lit mesh or decal coordinate | First BSP's stream texel count, with row wrap in the shared atlas |

The linker checks each spill section against its parent cluster and updates each referenced vertex once. Page UVs stay local to the page. The zone bundle occupies output BSP 0 and carries the composed structure checksum. Its state hash covers that checksum, both source hashes in member order, the page and stream sizes and the remapped charts.

## The bundle

| Halo 3 | Bundle ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md), "The layout") |
|---|---|
| image `i` | page `i`, `Basis::Halo3`, 1 mip, the image's size |
| `L_k` decoded | layer `sh<k>`, `Rgba16Float`, `rgb` |
| dominant intensity | `w` of `sh0`, `sh1`, `sh2`; `sh3.w` is 0 |
| compression scales | multiplied in, not stored |
| cluster or instance with a page | a `Chart` naming the page |
| instance lit per vertex | a `Stream` of its decoded elements and a `Chart` naming it |
| suns | none: folded into the SH |

The state hash is the SHA-256 of the scales, the slices' decoded bytes, the per-vertex buffers' bytes, the camera exposure (with the alt exposure settings), the sky's sun and the structure checksum; the tier is `import`. The manifest carries the scenario's camera exposure and the alt exposure settings, the globals' where the scenario passes them on (`exposure`, [materials.md](materials.md) "Exposure"), which the lighting is drawn under, and the sun the level's sky names (`sky_sun`, [dynamic-lighting.md](dynamic-lighting.md#the-sun)). `h2 import halo3` writes `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` (`level_packs::lightmap_bundle::path_for`). It then removes the bundles the new one supersedes, the same basis, map, BSP and structure checksum (`Bundle::superseded`), a file of an older layout (`BundleError::Outdated`) included.

`h2 import halo3 --map <stem> --lightmaps-only` writes only these bundles: it opens the disc's map set, converts each structure BSP's lighting (`h3_store_import::import_lightmaps`) and touches no tag store, pack or level entry. A bundle that does not write fails its map and the exit status.

The launch rebuild runs it for a level whose import is missing or outdated, before our bake, which is fitted to the import: `h3_convert::rebuild::Halo3Import` is Halo 3's `level_light::auto_rebake::ImportSource` ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md), "Rebuild at launch"). A level's import is current when each `lightmaps/<stem>-bsp<N>` directory holds an import of basis `halo3` that reads and none is of an older layout (`rebuild::import_state`); the levels are those of the store's `halo3/levels/`. The Halo 3 disc is found as `h2 import halo3` finds it (`disc/halo3.iso` of the checkout).

The game takes the newest bundle of basis `halo3` and tier `import` under `lightmaps/*-bsp<N>/` whose manifest names the BSP's structure checksum as the level's own (`halo3_bundles` in `native_world_glue.rs`, `lightmap_bundle::of_structure`). An import and our bake never supersede each other (`Manifest::is_import`).

## Our bake

The Lighting row picks the bundle (`h3_render::bundles::pick`):

| Lighting | Draws | Ours not baked |
|---|---|---|
| Retail | the level's own (the import) | the import |
| Evolved, Dynamic | ours | the import, logged once with the bake command |

The bake also writes the live bounce file (`.h2lb`) beside ours, through the same `write_live_bounce` as the Halo 2 bake (`cmd-live` `lighting/gi/level_bake.rs`, `lightmaps::live_bounce_line`), from the transport above and the level's sun: the sky's (`Open::suns`), else the sun the import's own lightmaps fit (`h3_render::lights::fit_sun`). Dynamic's automatic rebake (`dynamic_prep`) runs this bake, so a converted level gets its bounce; a bundle of the state already on disc with no `.h2lb` is baked again.

`lightmap.source` 1 and 2 force the pick for A/B. The world's materials (`H3World::bound`, one material group a bundle) and the object probes (`objects::Level::probes`) take the same pick, so a Halo 1, 2 or 3 object is lit by the bundle the level beside it shows ([materials.md](materials.md), "Object lighting"). Camera exposure, the sky's sun and the water read the import under every value.

```mermaid
flowchart LR
  lvl[converted BSP, rmsh materials] --> src[h3_convert::bake::Halo3Level]
  imp[import .h2lm] --> src
  src -- receivers per chart, albedo, glow, sun --> bake[light_bake::bake_bsp]
  src -- target: import irradiance --> fit[trace_and_fit, linear]
  fit --> bake
  bake -- Halo 2 basis pages --> conv[world_pages: WorldSh per texel]
  conv -- import's charts, streams, exposure --> ours[ours .h2lm, basis halo3]
```

| Step | Is |
|---|---|
| The seam | `light_bake::level::LevelSource`, registered by `h3_convert::bake::register` from `h2 lighting lightmaps`; it claims a BSP whose materials are stored `rmsh` shaders. A BSP no source claims bakes as Halo 2 |
| Receivers | each page part's triangles at its lightmap coordinates on its page; each part lit per vertex as a quad a vertex around its stream texel on one atlas page after the import's (`Open::atlas_page`, 1024 wide); unlit parts are not baked |
| Materials | the base map's mean from the texture pack, linear, times `albedo_color`, held to luminance 0.05 to 0.85; self-illumination colour times intensity times its map's mean as a glow group |
| Lights | the sky's sun (`sky_sun`), one fitted sky, the BSP's placed lights |
| The fit | each texel's target is the import's irradiance under it at its normal, in stored units (255 a unit of light); the transfer is linear |
| The pages | the bake's Halo 2 basis turned to world SH through each texel's tangent frame (`Sample::world_sh`): ambient and vectors exact, the first sun the dominant light, a further sun folded into the linear band. The atlas page goes back to the streams; a page not baked keeps the import's |
| The hash | `lightmap_recipe::fitted_state(state, import's state)`: a new import or a changed level makes ours stale (`lighting.state`) |

`h2 lighting lightmaps guardian` and `h2 lab bake --map guardian` bake it. The live bounce (`.h2lb`) is not drawn on Halo 3 surfaces: Evolved and Dynamic draw ours as baked.


## Draw to chart

A stored Halo 3 material carries its chart in its key and root ([materials.md](materials.md), "The stored material"). `h3_convert::structure` (the `add` step) gives each converted part's material one slot per chart, so a section mixing charts needs no split. Collision materials name the `@none` key.

| Part | Chart | Drawn with |
|---|---|---|
| piece with `lightmap_texture` `t` and lightmap coordinates on every vertex | `Page(t)`, suffix `@page<t>` | the page's four SH layers at its lightmap coordinates |
| instance lit per vertex | `Vertex`, suffix `@vertex`; stored flag `per_vertex` | its vertices' texels of the stream atlas, interpolated |
| anything else (unlit) | `None`, suffix `@none` | a 1 x 1 mean lit texel (white `L00` when none) |

A part lit per vertex in a bundle with no streams draws the mean texel, logged once. On Guardian all 426 instances lit per vertex (of 479) have their streams; the import log names how many lack one.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Disc tests have not run; `disc_guardian_lighting_bundle_writes_and_reads_back` prints the decode's plausibility.
- Which constant takes which tag scale, beyond the dominant's being the largest.
- The signed byte fetch as `v / 127` (**S**, [notes/2026-12-06-per-vertex-sh-evidence.md](notes/2026-12-06-per-vertex-sh-evidence.md)).
- The texture filter (the fetch constant is set at run time; the CPU reference reads one texel).
- A Studio render against a Halo 3 capture; `disc_guardian_renders_through_the_standard_family` has none beside it.

## Related

[materials.md](materials.md), [geometry.md](geometry.md) (lightmap coordinates, `Piece::lightmap_texture`), [gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md).
