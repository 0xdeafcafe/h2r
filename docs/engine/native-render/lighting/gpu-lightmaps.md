# GPU lightmaps: a bake of our own, and lights you can edit

Status: Design. Slice 1 (Rays) is built and its ray rate is not yet measured: run `h2 lighting rays` on the M1 Max ("The tracer"). Slice 2 is built on the CPU and the GPU tracer: steps 2 (Receivers), 4 (Sun), 5 (Paths, on the GPU with the CPU as its oracle), 6 (Accumulate) and 7 (Finish) of "The bake" run end to end as `light_bake::bake_bsp`, and `h2 lighting lightmaps` writes a BSP's `.h2lm` bundle; step 3 runs as the transport (its rays on the GPU tracer when there is a device), and the solve, fit and fill on the CPU's cores ([live-gi.md](live-gi.md), slice G1). Slice 3 is partly built: the loader, the layer-3 arm under Retail, Vibey and Dynamic, the bump normal per pass, the object query and the Lightmaps row are built and tested on invented passes, walls and bundles; vertex streams and the `render.capture` pairs on three levels are not, and which disc passes take the bump has not been counted on a run. Slice 4 is built and tested on invented packages, light states and bundles: the `lightmap` item and its recipe, the state hash, the loader's order by it, `lighting.state`, `lighting.state`, and the game's record of what each BSP drew with the command that bakes it (the game never bakes). Slices 5 to 8 are not built, and no disc BSP has been baked or timed.
Code: `crates/tools/light-bake` (`bvh.rs`, `flat.rs` the storage buffers, `mask.rs` the alpha test, `gpu.rs` and `trace.wgsl` the compute tracer, `rays.rs`, `rooms.rs` the invented levels, `receivers.rs` and `receivers.wgsl` the lightmap-space raster and its CPU reference, `sun.rs` the sun's visibility, `paths.rs` the paths on the CPU, `gpu_paths.rs` and `gpu_paths.wgsl` the paths on the GPU ([gpu-paths.md](gpu-paths.md)), `accumulate.rs` the sums, and the CPU core `transport.rs`, `solve.rs`, `fit.rs`, `cache.rs`), `crates/apps/cmd-live/src/lighting/gi/rays.rs` (the bench). `crates/formats/level-packs/src/lightmap_bundle.rs` (the `.h2lm` writer and reader, both bases), `crates/formats/level-packs/src/lightmap_bundle/irradiance.rs` and `shaders::psh::LIGHTMAP_WGSL` (the evaluator, `crates/formats/shaders/tests/lightmap.rs`). Layer 3: `crates/engine/level-light/src/relight.rs` (`load_bundle`, the loader), `crates/extensions/game-render/src/relight.rs` (its calls with the data root and the rebake's hold), `crates/extensions/game-render/src/native_world_glue.rs` (its order at BSP load), `shaders::psh::PixelOptions::lightmap_arm` in `crates/formats/shaders/src/psh/wgsl.rs` (the arm, `crates/formats/shaders/tests/lightmap_arm.rs`), `crates/engine/native-render/src/bundle_world.rs` (the layers on the GPU), `program::bundle_scope`, `program::ProgramSet::install_bundle` and `program::lighting_vector_registers` in `crates/engine/native-render/src/program.rs`, `shaders::psh::bump_dot` in `crates/formats/shaders/src/psh/arm.rs` (the bump per pass), `engine::sim_lightmap::bundle` in `crates/engine/engine/src/sim_lightmap/bundle.rs` and `level_light::relight::ObjectLight` (the object query), the Lightmaps row in `crates/engine/native-render/src/options.rs` and `crates/extensions/game-core/src/graphics_options.rs`. Slice 4: `crates/formats/level-packs/src/lightmap_recipe.rs` (the recipe, its resolve over the stack, the state hash), `crates/formats/tags/src/bake_lights.rs` (the light state), `crates/tools/workspace/src/lightmap.rs` (the item's check), `content/lighting` (the built-in item), `crates/extensions/game-render/src/lightmap_state.rs` (`lighting.state`, the bake command a stale or retail BSP logs), `crates/engine/level-light/src/lightmap_state.rs` (`expected_state`, the BSP's state hash). Planned: the compute passes in `crates/tools/light-bake` and `crates/apps/studio/src/api/lighting.rs`.
Switch: the Lighting row, `graphics.lighting` (`H2_LIGHTING`: `retail` draws retail's lightmaps, `evolved` and `dynamic` ours), and the `lightmap.source` render param over it ([graphics-options.md](../post/graphics-options.md), "Lighting" and "Internal knobs").

A bake that runs on the GPU in seconds and writes a new set of lightmaps
for each structure BSP, drawn by every Lighting mode in place of the
retail pages. In Studio the sun and the level's lights are edited as
patches, and the bake follows the edit while it is dragged. The rule that
must hold: a BSP with no bundle that matches its lights draws the retail
lightmap, named once, and nothing the simulation reads changes.

```mermaid
flowchart LR
  subgraph Inputs
    G[level geometry, materials, textures]
    L[sky lights, light fixtures: tags plus patches]
    R[recipe: the lightmap item]
    T[(transport cache, per BSP)]
  end
  G --> B[bake: wgpu compute]
  L --> B
  R --> B
  T --> B
  B --> U[(bundle: layers per retail page)]
  U --> W[layer 3, every Lighting mode]
  M[retail lightmap in the map] -. fallback .-> W
```

Evidence labels are those of [dynamic-lighting.md](dynamic-lighting.md)
("Evidence labels"), with [live-gi.md](live-gi.md)'s **Guess**.

## Summary

| Question | Answer |
|---|---|
| Technique | path tracing in lightmap space, by compute passes over a BVH in storage buffers; the cached transport of live-gi.md gives the instant answer and ends each path |
| Output | a bundle of layers per retail page, on the retail charts and coordinates: HDR colour, a lighting vector per colour channel, and the sun kept apart. The retail page format would hold the bake back ("The layout") |
| Time per BSP, M1 Max | a frame while dragging, 0.35 s settled, about 2 s Standard, 15 to 35 s Final at the size cap (**Estimate**, "Tiers and times") |
| Install | a `lightmap` package item scoped to a map. It holds a recipe, never pixels; each machine bakes from its own disc into a cache |
| The sun | the sky tag's light, not a scenario light ("Where the sun is") |
| Edits | `set` and `block` patches on `sky `, `scnr` and `ligh`; bake settings in the item's recipe |
| Live | the game re-bakes a stale BSP itself, on its own GPU, under a frame budget. Dynamic draws the direct light and its shadow at once |
| Default look | fitted to the retail lightmap's strengths, with the light no source on the disc explains kept as a fill |

## How Bungie did it

Tool's own lightmapper (a CPU photon map with at most 8 gathers a texel) is compared with ours in [notes/2026-12-07-retail-lightmapper-comparison.md](../notes/2026-12-07-retail-lightmapper-comparison.md).

| Source | What it says | What we learn | Where this design goes further |
|---|---|---|---|
| Chen, GDC 2008, the Halo 2 slide | A colour per lightmap texel. Per vertex, a dominant light direction and an "ambientness". Bump maps modulate the lightmap colour. Objects sample the lightmap and build stand-in lights. Its own verdict: bumps see one directional light and vanish in shadow, the pipeline is LDR, and under half the atlas texels are used | It matches what the disc holds (**V**, [lighting.md](../../../formats/tags/lighting.md): P8 pages, stream `30`). The verdict is our list of things to fix | a vector per texel and per colour channel, HDR pages |
| c20, the Halo 2 Tool page | A photon-mapped bake: 5 to 20 million photons, a gather distance, 1 to 4 antialiasing samples a texel by quality level, no bounce below the draft levels, a farm of worker processes, the top level slow even across several processes | Sample the texel's footprint, and keep a cheap direct-only tier for checking geometry | unbiased paths: no photon count or gather radius to tune and no blotches; 16 footprint samples; seconds on one GPU |
| c20, Halo 2 materials and the level guide | Materials that emit only in the lightmapper, are skipped by it or refuse sky photons. Per-material resolution, power, half-life and diffuse scales. Instances lit per vertex or per pixel by the artist's choice | Part of what lit the retail bake is not on the disc, so no bake from the disc alone gives retail's rooms | the fit and the fill keep that light; a baked fixture is its editable form |
| Chen and Liu, SIGGRAPH 2008 | Halo 3 stores incident light per texel as quadratic SH, not an exit colour, so bump maps render directly and shadows stay as sharp as a lightmap's. Baked by distributed photon mapping on a farm. A stored direction texture must survive filtering | Store incident light in a basis, per texel. Store vectors as ratios that filter, not unit directions | linear SH with the sun kept analytic: the sharp part is exact and can take a live shadow, the stored part is smooth |
| Chen, GDC 2008, the pipeline and object slides | Stages: direct illumination, photon cast, radiance estimate, exit illumination, final gather, compression. 256 servers. Objects are lit from a sample of the surface, shadowed by per-vertex precomputed transfer (the slide is terse; the reading is ours) | Direct and bounce are separate problems | one machine; an edit never waits on a farm |
| Hu, GDC 2008 (**P\***, a slide transcript) | Texels belong where the light changes: charts are resized by the SH gradient, then each coefficient is packed as a pair of DXT textures | Density should follow the signal | charts are resized by their texels a metre and repacked ("Repacked charts"); by the light's gradient is open |
| Microsoft Learn, Halo 3 lightmap quality | The sun takes 1 ray at draft and 64 from direct-only up. Final gather iterates until variance is under a threshold. 2x2 then 3x3 samples a texel | 64 sun rays; sample to a noise bar, not a count | the bar is per texel, with a denoiser after it |

Research only: every row is **P** ("Sources"). No kit code, tool, tag
definition or data is used here, and nothing in the design depends on
one. A third-party GPU port of the Halo 2 kit's lightmapper came up in
search and was not opened, its provenance being unknown.

## The layout

| Retail page (**V**, **E**, [lighting.md](../../../formats/tags/lighting.md)) | Limit | The bundle |
|---|---|---|
| a P8 index into 256 colours a palette | banding in slow gradients | float colour |
| the value is the pass's multiplier, 8 bits, base times lightmap times two | highlights clip at twice the base map | `Rgb9e5Ufloat`, clamped only by the display |
| one colour a texel; the direction is per vertex (stream `30`) | bump maps go flat in shadow and take one direction for every colour | a vector per texel and per channel |
| the sun is in the colour | a live shadow needs a fitted split (dynamic-lighting.md, "The split, offline") | the sun's direction and baked visibility in a layer of their own |
| the page's size is the bitmap's, and its charts use under half of it | a shadow edge is a retail texel wide | 1x, 2x or 4x pages, each chart redrawn at its own scale and repacked on its page ("Repacked charts") |
| **Kept**: page numbers, charts as units, `1f` coordinates in the vertex stream, bucket runs, `native_render::world::LightmapKey` | | a reader finds its texel through its page's chart remap |

The retail page format holds the bake back in the five ways above. The
bundle keeps what makes a page findable and replaces what it stores:

| Layer, per page and mip | Format | Holds | Bytes a texel |
|---|---|---|---:|
| `ambient` | `Rgb9e5Ufloat` | irradiance on the texel's normal (its triangle's vertex normals interpolated, `receivers::smooth_normal`) from everything but the suns' direct light: sky, every bounce, glow, baked fixtures, the fill | 4 |
| `red`, `green`, `blue` | `Rgba8Snorm` x 3 | that channel's irradiance gradient over its `ambient`, in the texel's tangent frame: `E(n) = ambient (1 + s dot(vec, n - z))`, so the mean over the sphere is `ambient (1 - s vec_z)` (the arm's L0); `w` spare | 12 |
| `sun n`, one per sky light that lights the BSP | `Rgba8Snorm` | `xyz` the direction to the sun in the tangent frame, `w` its baked visibility `V` | 4 |
| vertex streams, `v<n>.<layer>` | the page layers' formats, one texel a vertex in the mesh's vertex order | the same layers for geometry lit per vertex; the loader turns them into what the pass reads | as the layers |
| manifest | text | basis, map and structure checksums, BSP, state hash, tier, the transfer ("Units"), each sun's sky and light index, direction and `k` (`colour`), the pages, streams and charts, digests | |

A bundle is in one of two bases (`level_packs::lightmap_bundle::Basis`); the
table above is Halo 2's. A Halo 3 import ([lighting.md](../../../games/h3/lighting.md))
keeps Halo 3's own:

| | `halo2` | `halo3` |
|---|---|---|
| Layers | `ambient`, `red`, `green`, `blue`, `sun<n>` | `sh0` to `sh3`, `Rgba16Float`: linear SH coefficient `k` of red, green, blue in `rgb`; the dominant light's red, green, blue in `w` of `sh0` to `sh2` |
| Normal's frame | tangent | world |
| Suns | their own layers | folded into the SH; none listed |
| Charts | the retail charts, by the cluster's lightmap page | `charts`: each cluster or instance names a page (its lightmap coordinates address the whole page) or a vertex stream |
| Bytes a texel | 16 + 4 a sun | 32 |

### On disk

`Bundle::write` and `LiveBounce::write` put the format's bytes in one zstd
frame (level 3, `level_packs::frame`). `Bundle::read`,
`Bundle::read_manifest` and `LiveBounce::read` tell a frame from a bare file
by its first four bytes and read either, so a file written bare still reads.
The digests are over the bare layers.

| File (Lockout BSP 0) | Bare | In the frame |
|---|---:|---:|
| `.h2lm` | 109 MB | 21 MB |
| `.h2lb` | 78 MB | 49 MB |

### Repacked charts

Retail's 1x pages are 8.6 to 24.1% covered ([notes/2026-12-06-lightmap-coverage.md](../notes/2026-12-06-lightmap-coverage.md)).
The bake keeps each page's size and number and redraws its charts on it
at the density each chart needs (`light_bake::repack`,
`crates/tools/light-bake/src/repack.rs`):

| Step | What it does |
|---|---|
| Charts | On each retail page, the triangles whose texel rectangles share a texel join, until no two charts' rectangles share one (`repack::islands`). A chart is a rectangle of retail texels; a retail coordinate's texel names one chart. No chart is unwrapped again |
| Scale | Each chart's retail texels a metre, from its triangles' UV and world areas. Its scale, bundle texels a retail texel, is the target over that, clamped to 0.5 to 4 (`SCALE_RANGE`) |
| Target | The recipe's `texels_per_metre` at Final, times a lower tier's density over Final's (`Recipe::texels_per_metre_at`). Unset: the target whose charts' boxes fill 70% of the pages' texels at the tier's density (`repack::fill_target`, `FILL`) |
| Pack | A skyline, tallest first, into the bundle page of the same number and size, 2 texels between charts and from the edge (`repack::pack`, `GUTTER`). A page whose charts do not fit takes the largest share of the target that does |
| Keep | A page whose packed charts hold fewer texels than its retail layout scaled whole keeps that layout and lists no charts (`Packed::kept`), as does a page of more than 4096 charts |
| Store | Per chart: its retail page, rectangle, corner on the bundle page and scale (`lightmap_bundle::ChartRemap`, the manifest's `packed`) |

The bake's every step after the repack (receivers, sun, paths, shade,
finish, seams) reads the repacked mesh; nothing in them knows of charts.
The live bounce file's grids are laid out as the bundle's pages
(`live_bounce::Page::repacked`).

The readers keep the disc's `1f` coordinates and remap them:

| Reader | How |
|---|---|
| The arm | `xps_lm_packed` in `shaders::psh` reads the page's chart remap at `LIGHTMAP_REMAP_BINDING` (27, an `R32Uint` texture: a header, an entry `[kx, ky, ox, oy]` a chart with the identity first, then each retail texel's entry, empty texels taking a chart within 2 texels; `packed::remap_texels`, uploaded by `bundle_world::upload_remap`). Every bundle layer, the live ambient and the live normals are read at `uv * k + o`; the retail page, the bump and every other stage at `uv` |
| The object query and Dynamic's CPU light | `Bundle::page_uv` (`level_light::relight::ObjectLight`) |
| A converted level's pages | `light_bake::level::world_pages` reads each texel of the level's own layout through `Bundle::page_uv` |
| Retail look, Retail pages | unchanged: no group without a bundle page binds anything but the identity (`bundle_world::identity_remap`) |

A partial bake carries a page from the bundle before it only where its
charts lie as this bake put them (`Bundle::carry_pages_from`).

- **Tangent space.** A vector is stored in the frame the vertex program already interpolates, so the pixel program needs no new varying and the translated vertex programs do not change.
- **Why linear SH.** With the sun out, what is left is smooth, and four
  coefficients a channel carry it. Quadratic SH is 2.25 times the bytes
  for diffuse light alone. The bake accumulates SH in float, so the stored
  basis is a late choice ("Risks and decisions").
- **Size.** 20 bytes a texel with one sun: 13 MB a BSP at the receiver cap at 1x and 53 MB at 2x, mips included, against about 0.7 MB of P8. Only the active BSP's bundle is resident.
- **File.** `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm`, beside the
  BSP's `transport.h2gi`, with `<state hash>.h2lb`, the live sun's bounce
  ([live-bounce.md](live-bounce.md)), beside it. All hold
  data derived from the owner's disc and stay out of Git and out of packages.
- **Built.** `level_packs::lightmap_bundle` (`crates/formats/level-packs/src/lightmap_bundle.rs`)
  writes and reads the file: the magic `H2LM`, version 4, the manifest as
  TOML (basis, checksums, BSP, state hash, tier, scale 1, 2 or 4, each sun's
  sky, light, direction and colour, the pages with each page's `shade`
  crop and size, vertex streams and charts, the repacked charts (`packed`), and every
  layer's name, size and SHA-256), then the layer blobs: pages first, each
  page's `shade` layers after its base mips ([lighting-tiers.md](lighting-tiers.md),
  "Retail: the shade layer"), then streams. `Bundle::read` refuses a wrong
  magic, version, size or digest, each with its own `BundleError` (an older
  version is `Outdated`, whose text says to bake it again), and a bundle
  mixing the bases, a chart naming a page or stream it lacks, or a
  repacked chart outside its page. `Bundle::halo2` builds a Halo 2 bundle;
  `rgb9e5_pack`, `snorm8_pack` and `f16_pack` store the layers;
  `HALO2_VECTOR_SCALE` is `s`; `path_for` gives the file's path.

### What layer 3 draws

One `PixelOptions` arm in `shaders::psh::wgsl`, `lightmap_arm`, in the
place of `sun_stage`, for all three Lighting values:

```text
shade      = smoothstep(-half, half, sd)  Retail, Vibey, from the page's shade layer
           = sun.w                        Retail, Vibey, a page with no shade layer
           = S, the cascade lookup        Dynamic
to_sun     = sun.xyz                      Retail, Vibey
           = the live sun, tangent frame  Dynamic
light_c(n) = ambient_c * (1 + s * dot(vec_c, n - z))
           + k_c * max(0, dot(to_sun, n)) * shade        c = r, g, b
```

`n` is the pass's bump sample, `z` the texel's normal (the frame's `z`, the smooth normal the bake stored about), `k` the sun's strength and `s` the vectors' scale (`HALO2_VECTOR_SCALE`); both are in the arm's uniform block (`LightmapArmBlock`), `k` from the manifest's sun (`Sun::colour`, the fit's scale the bake lit with, "Units"). The arm puts `light(n)`, encoded by the bundle's transfer, where the pass sampled the lightmap: it samples the page's `ambient`, `red`, `green`, `blue` and first `sun` layers at the lightmap's coordinates with the lightmap stage's sampler and calls `xps_lightmap_irradiance`, then `xps_lm_encode`. The page's alpha stays the retail page's.

The sun's shade under Retail and Vibey comes from the page's first `shade` layer (`Rg8Unorm`, a sixth view, binding 21) where the page has one: `sd = (shade.r - 0.5) * 2 * SPREAD`, `half = max(shade.g * SPREAD * edge, 0.5 * max(fwidth(cuv * shade_size)))`, `shade = smoothstep(-half, half, sd)` (`xps_lm_shade_of`; the CPU reference is `irradiance::shade_of` through `Bundle::drawn_shade`), `edge` 1 at Retail. The layer is sampled at `cuv = uv * scale + offset`, which the page's block carries from the retail page's coordinates into the layer's crop (`LightmapArmBlock::with_shade`, made per page by `bundle_world::page_block`), with the same sampler, so the layer is filtered as the base layers are and its mips follow the pixel.

A page with no layer binds one black texel and a block whose `h.w` is 0, and the arm draws `sun.w`. The result keeps the `lightmap.scale` multiplier the structure's pass applies (`1 + xps.alpha_ref.z`); Dynamic's `S` replaces `shade` and leaves the layer unread. The base layers are whole pages: the block's crop is the shade layer's.

A retail pass lights its bump from the tangent-space lighting vector `L` (stream `30`, which the vertex program turns into the tangent frame and writes to an interpolant, or to the coordinates of a stage that fetches the normalisation cube at it), in one of two forms. The factor: one combiner dots the bump texel with `L` and the product chain multiplies the lightmap by it, `page * dot(n, L)`. The offset (03a's `lightmap_tex_detail`, `lightmap_env` and `old_lightmap_tangentspace`, which `tex_bump`, `tex_bump_env_combined` and `tex_bump_detail_blend_detail` draw): `d = dot(n, L)`, `z.a = L.b` (the flat normal's dot), `x.a = k * d.b - k * z.a` with `k` an interpolant's alpha, then `t<lm> + t<lm> * x.a`, so `page * (1 + k (n.L - z.L))`.

Where either is replaceable the arm takes the bump: `LightmapArm::bump` names the bump stage, whose texel is `n` in the tangent frame (the bundle's vectors' frame), and `LightmapArm::dot` the combiner output it replaces where the bundle draws (retail's where the page draws): the factor's dot by 1, the offset's alpha sum `x.a` by 0 (`ArmDot::offset`), so both become `light(n)`, and the dot and `z` stay for their other reads (the specular). Elsewhere the pass takes `light(z)`, a retail lightmap colour. `program::lighting_vector_registers` finds the registers `v5` (the world vertex's lighting vector) reaches: the colours, a pass-through stage's coordinates, a cube stage's coordinates. `psh::bump_dot` then decides, and where it refuses, `psh::bump_offset`:

| The pass | Arm |
|---|---|
| One RGB dot of `t<b>` (a plain 2D fetch before the lightmap, bound 2D) with a lighting vector register, the bump read `expand_normal` (unsigned) or `signed_identity` (signed), the dot's register read only as an unmapped factor of products that meet the lightmap's before the colour | `light(n)`, the dot 1 |
| That dot, neither summed nor copied to alpha, and one later alpha sum `k * d.b - k * z.a` (signed reads, one negated, no mux, scale or bias, `z.a` last written as `L`'s blue times 1, the dot unwritten between), then an RGB sum `t<lm> * 1 + t<lm> * x.a` (the page unwritten before it), `x.a` read nowhere else until it is written again | `light(n)`, the offset 0 |
| No such dot, or two; or the dot summed, muxed, biased, dotted again, copied to alpha, read as blue, read with an expand, the final combiner's blend or `D`, or its product meeting the lightmap never or twice, and no offset of the form above | `light(z)` |

The compile logs each pass family (`spas` tag and implementation) once: `lightmap arm: pass ... : the bump at stage b is lit at its normal` or `lit on the flat normal, <factor rule>; as an offset, <offset rule>`, with the running count of families that take the bump (`program::arm_bump_families`). With `shade = sun.w` Dynamic draws the Retail image exactly, so the closure rule of dynamic-lighting.md holds by construction and needs no fit.

The game's side:

| Step | Where | Does |
|---|---|---|
| Load | `level_light::relight::level_bake`, at BSP load | the newest `.h2lm` in `<data>/lightmaps/<map>-bsp<N>/` whose manifest is a Halo 2 bundle of the map and BSP with both checksums (the state hash is slice 4's), read whole by `Bundle::read`. None there: retail, nothing said. One refused (magic, version, size, digest, layer, another revision, no transfer, a sun not a unit vector): retail, named once. With none drawn, Lighting Dynamic draws the live sky term through the same arm (`ProgramSet::install_sky`, [dynamic-live-gi.md](dynamic-live-gi.md)) |
| Compile | `native_render::program::bundle_scope` around the world's programs | a lit pass's lightmap stage takes the arm; a pass whose lightmap fetch is not a plain projective one is refused by name, as under the split |
| Upload | `native_render::bundle_world`, `ProgramSet::install_bundle` | each bundle page the world's batches sample, by its retail page number: `ambient` `Rgb9e5Ufloat`, the vectors and the sun `Rgba8Snorm`, the first sun's `shade` `Rg8Unorm` (one black texel for a page with none), every mip, and the page's two arm blocks with its crop. The `ambient` is always held; the vectors, the sun and the `shade` (layers 1 to 5, `bundle_world::layers_needed`) are held only while a Lighting value that reads them draws: under Dynamic they are the one-texel zero layer, read again from the bundle's file (`ProgramSet::install_bundle_kept` keeps its path and state hash, not the bundle; `bundle_world::reread`) when the value changes (`ProgramSet::sync_baked_layers`, at `refilter`'s points) and the bundle's groups bound again. Two groups a batch: the sun shaded by `V` (Retail, Vibey) and by the cascades (Dynamic). A pass that also samples the texture accumulation target (a `_combined` template's lighting pass over its layer-1 colour, such as `opaque\tex_bump_detail_blend_detail`, which converted Halo 1 `senv` detail blends draw with) keeps its page and layers instead (`BatchTextures::Accumulation`), and its group is made per draw with the target the frame pins (`ProgramSet::accumulation_group`), as at Retail. Refused when a lightmap page the world samples did not decode. A lit part with no native program, or in a section that did not read, draws nothing under any source (the gap `draw_scene` names), so it holds no install back; the relight review and the sky term install on the same rule. A refused bundle draws nowhere: `lighting.state` gives `installed: false` and `refused`, and the load logs a warning |
| Draw | `ProgramSet::lit_batch_pick` | Rebaked: the bundle's group for the Lighting value. Retail, and a BSP without a bundle: the retail group, whose black layers and block (`bundle_world::retail`, `w` 0) draw the page. Each world pass counts its draws of lightmapped parts by the source it bound (`bundle_world::DRAWN`), which `lighting.state` gives as `drawn` |

Objects keep the game's lighting inputs ([native-objects.md](../objects/native-objects.md), "Object lighting"): the frame's one sample under an object (`0x0003dfe0`, as retail) reads, where the page's texel was, the bundle's `ambient` plus the first sun's `k * max(0, sun.z) * V` at the same page and coordinates, point sampled at mip 0 (`relight::ObjectLight`, `light(z)` encoded by the transfer). `ObjectLight::new` copies what the query reads and the load then drops the bundle: the page sizes, the manifest, the first sun's `k`, and per mip 0 texel the stored `ambient` and the share `max(0, sun.z) * V` kept as its two snorm8 factors, multiplied at the query (6 bytes a texel; none without a sun), so the sample is `ambient + k * share` and the live ambient still takes the first term's place. The sample's result, normal and base colour stay retail's. `engine::sim_lightmap::bundle` holds it while the BSP's bundle draws and answers only under Rebaked and only in the render's refresh, so the tick's samples, and `sim.hashes`, are the same under both values of the row. A change of what answers (the bundle installed or removed, the row moved) has the render's pass sample every record again that was sampled before it, since a still object keeps its sample (native-objects.md, "The light sample pass"). `render.object`'s lighting stage shows, per ray, the page read and whether the bundle's light or the retail page's stood (`ray[].page`).

### Units

The arm draws a Halo 2 bundle's light where the page's sample, 0 to 1, was, so the light is in page units: a retail stored value of 255 is 1. A bundle baked in stored units draws the page term clamped at 1 everywhere, the world at its base maps times 2 and objects at full light ([notes/2026-12-06-midship-dark-floor.md](../notes/2026-12-06-midship-dark-floor.md)). The fit works in stored units, 0 to 255 a channel (live-gi.md, "Calibration and the fill"), and the bake divides by 255 once, on what it lights with (`cache::Baseline::page_light`):

| Input | Page units |
|---|---|
| Sky, surfels (the paths' tail), glow | the fitted sky times `sky_gain`, the fitted surfel radiance, each glow group's fitted scale on its emission, over `255 pi`. The solve's values are exitance: a receiver's light is its links' weighted sum, the weights summing to 1, so a receiver open to a sky of `S` gathers `S`. A path's are radiance, a texel's `ambient` `pi` times their mean, so a path takes the solve's over `pi` and the texel bakes the fit's value |
| A placed light | its definition's fitted scale (`Group::Light`, one strength in its `ligh` tag's colour, [fit-tints.md](fit-tints.md); kept in the cache as `cache::Baseline::lights`) over 255: irradiance on a surface facing it at a share of 1 (`transport::light_share`), in the solve, the paths and the texel's direct light alike. Each placed light of the BSP (`solver::lamp::baked`) bakes at its definition's (`bsp::LightBake`, `gi::lightmaps`) |
| A sun's `k` | the fit's scale for that sun over 255 (irradiance on a surface facing it, in the solve, the paths and the arm alike), the sun found by its scenario sky and its index in that sky (`gi::lightmaps::fitted_suns`, `disc::Level::sun_ids`). The receivers and the fit take a cluster's sky from one selector (below), so every sun a receiver can pick is fitted; a sun the fit still lacks, from a cache whose suns do not match, is left out of the bake with a logged gap. Not the sky's colour times power, whose scale is the source game's: 03a's is about 47, 35, 30 and a converted Halo 1 sky's about 1 |
| The fill | the fit's fill per receiver (`fit::Fitted::fill`, kept apart in the cache as `cache::Baseline::fill`): the light retail holds that the fitted sources leave under it, with its bounce, times the recipe's `fill`, over 255 (`Baseline::page_fill`). It is light on the receiver, as `ambient` is, so no `pi`. The bake adds it to each texel's `ambient` (`page_fill::PageFill`): the receiver's texel under the texel's centre on the same chart, or the nearest of its chart within 2 receiver texels, at level 0 or the level 1 a BSP over the receiver cap reads. The vectors keep their gradient, so the fill has no direction. Without it a page draws the fitted sources alone, under retail wherever the fit is, sunlit ground most ([notes/2026-12-07-coagulation-sunlit-dark.md](../notes/2026-12-07-coagulation-sunlit-dark.md)) |
| Transfer | the fit's (`fit::Transfer`), in the manifest as `transfer` (`linear` or `gamma22`); the arm and `ObjectLight` draw `light` or `light^(1/2.2)` (`Transfer::encode`, `xps_lm_encode`). A Halo 2 bundle with none was baked in stored units, and the game refuses it |

### The evaluator

The arm's lighting is one WGSL function for both bases,
`xps_lightmap_irradiance` in `shaders::psh::LIGHTMAP_WGSL` (beside
`SUN_WGSL` in `crates/formats/shaders/src/psh/wgsl.rs`). The arm samples
a texel's four layers and passes them with the unit normal; the function
returns irradiance `E`.

| `basis` | `t0`, `t1`, `t2`, `t3` | `n` | `E` |
|---|---|---|---|
| 0, Halo 2 | `ambient`, `red`, `green`, `blue` | tangent frame | `light_c(n)` above, one sun (`xps_lightmap_sun` adds more) |
| 1, Halo 3 | `sh0` to `sh3` | world | Halo 3's `static_per_pixel` diffuse light times pi ([lighting.md](../../../games/h3/lighting.md)) |

A Halo 2 pass puts `E` where it read the lightmap colour; a Halo 3 family
divides by pi, as Halo 3's shader does. The CPU reference is
`level_packs::lightmap_bundle::irradiance(bundle, texel, normal, sun_colours)`
(`Sample::irradiance`, and `Sample::irradiance_look` with the look's
`soft`); `crates/formats/shaders/tests/lightmap.rs` runs
the WGSL on the GPU against it for both bases, and for Halo 2's two
evaluators. The layer-3 arm calls it with basis 0.

**Halo 2's vectors, two evaluators.** The arm block's `s.x`
(`LightmapArmBlock::with_look`) chooses, per arm of `ProgramSet::install_bundle`:

| Arm | Lighting | Vectors | `ambient` fetch |
|---|---|---|---|
| `ARM_RETAIL` | Retail (the Lightmaps row's Rebaked) | linear: `ambient (1 + s dot(vec, n - z))` | one bilinear tap |
| `ARM_EVOLVED` | Evolved | Hazel's non-linear L1 | four taps, a cubic B-spline (`xps_bicubic`) |
| `ARM_DYNAMIC` | Dynamic | Hazel's non-linear L1 | as Evolved |

Each channel's linear form is `E(n) = r0 + g . n` with `g = ambient s vec`
and the mean `r0 = ambient - g_z`: the bundle stores `E(z)` and the
vector's `z`, so it holds no L0 of its own. Hazel's evaluator
(`xps_lightmap_halo2_soft`, CPU `lightmap_bundle::irradiance::halo2_soft`)
takes `r1 = g / 2` and gives
`r0 (a + (1 - a)(p + 1) q^p)`, `q = (1 + r1hat . n) / 2`,
`p = 1 + 2 rho`, `a = (1 - rho) / (1 + rho)`, `rho = min(|r1| / r0, 1)`.
It is never negative, its mean over the sphere is `r0` (the linear form's),
at `r1 = 0` it is `r0`, and its slope at small `rho` is the linear form's.
With `r0 <= 0` (a field the linear form takes negative everywhere) the arm
draws the linear form clamped at zero. The four-tap `ambient` is off where
the stereo draw runs (`stereo::active()`, read each frame: `ProgramSet::bundle_look_writes` rewrites the Evolved and Dynamic blocks when it changes; `BICUBIC_AMBIENT`);
the other layers stay one bilinear tap.

## The bake

| Step | On | Does | Rays at the cap, 1x |
|---|---|---|---:|
| 1 Scene | CPU, once per BSP | triangles, materials and the BVH (`light_bake::bvh`), flattened into storage buffers (`flat::Scene`); base maps, alpha and glow in one atlas | |
| 2 Receivers (built, `receivers.rs`) | GPU raster, then a CPU pass | each page drawn in lightmap space in two passes: position, the smooth normal (the triangle's vertex normals interpolated, so a rock cut into flat triangles bakes without facets; `receivers::smooth_normal`), the flat normal rays lift along, tangent frame, triangle and chart per texel. Then `receivers::resolve` makes them leak-free: an uncovered texel that a triangle overlaps takes a receiver at the triangle's nearest point (`edge_receivers`), so a chart's edge texels are sampled, not filled; and each covered texel's 16 footprint positions are stored: a 4 by 4 cell centre inside the texel's triangle is that point, one outside moves to the triangle of the same chart that covers its UV or else to the nearest point of its own, and a segment from the texel's centre to it that meets geometry ends at the hit, so no point sits behind a wall or inside the solid a chart runs under (lighting-tiers.md, "No leaks, no seams"). `h2 lighting lightmaps` counts the edge texels, and the texels of triangles with almost no UV area for their size in the world (`receivers::FOOTPRINT_REACH`, the bound an unresolved page's footprint keeps). In a bake the edge receivers run as each page is drawn and the traced steps run over a whole page group at once (`receivers::resolve_traced`), and the pages are kept in the receivers' cache ("The receivers' cache") | |
| 3 Transport (built, `transport.rs`) | GPU, once per BSP | live-gi.md's surfels, receivers and links, traced by the compute tracer with the CPU's ray set; a material whose cutout varies is traced with its grid on the device, the alpha test in the trace as in the paths (live-gi.md, "Transport, offline"). A receiver's and a surfel's rays leave their facet, a texel receiver's its 16 footprint points, and a direction below the facet is dropped and redrawn on the CPU before the batch goes to the device, so the device traces the same 256 a point; each receiver finds its facet with one short ray on the device first (live-gi.md, "Normals") | 170 M, and one a receiver |
| 4 Sun (built, `sun.rs`) | compute | `sun.xyz` from the frame; `V` from rays over the footprint and the sun's disc, lifted along the flat normal, from the footprint point on the triangle when the ray is above the triangle's plane (`receivers::facet_point`). A ray below the smooth normal's plane is blocked; one between that plane and the triangle's is void, and so is one whose first hit is a back face nearer than a texel (it started inside a solid): void rays are left out of `V`, and a texel over half of whose rays are void takes its chart neighbours' `V` (`sun::fill_void`). A ray between the two planes from a footprint point on the smooth surface above a convex facet is traced, not void (lighting-tiers.md, "Smooth normals") | 1 (draft), 16, 64 a texel |
| 5 Paths (built: `gpu_paths.rs` on the GPU, `paths.rs` on the CPU) | one sample a texel a pass | a cosine ray about the smooth normal from a footprint point on the triangle (`receivers::facet_point`), lifted along the flat normal, mirrored in front of the triangle's plane where it would leave behind it (`paths::above`); at each of two hits, a ray to each sun (a point of the disc) and one chosen placed light, the material's albedo and glow (a per-material table for now); a bounce; then the surfel solve's radiance at the third hit (`Tail`) or the sky ends the path. The sun's direct light at the texel is not added: the arm lights it live. The GPU's paths light a placed light's bounce without its gel, with one line naming how many have one. On the GPU a wavefront around the tracer ([gpu-paths.md](gpu-paths.md)); the CPU's `paths::bake_page` is its oracle and the fallback | 7 a sample |
| 5b Placed lights (built, `placed.rs`) | CPU, per page, after its paths | each covered texel takes the direct light of every placed light whose reach meets the page: the mean over its 16 footprint points of the light's strength times its share (facing the smooth normal, the sphere's linear falloff or the frustum's fade and gel, and a shadow ray from the point lifted along the flat normal). Exact, not sampled, so every tier bakes the same value; it adds to `ambient` and its gradient `E l / max(l.z, COSINE_FLOOR)` to the vectors. Retail's lightmapper baked these lights into the page and nothing draws them live, so without it a room lit only by fixtures (Coagulation's bases) took their light only after three bounces ([notes/2026-12-07-coagulation-interiors-dark.md](../notes/2026-12-07-coagulation-interiors-dark.md)) | at most 16 a texel a light in reach |
| 6 Accumulate (built, `accumulate.rs`; `gpu_sums.rs` on the device) | f32: on the device at a fixed sample count, on the CPU under the noise bar | per texel and channel, `ambient` (pi times the mean radiance) and the gradient over it in the tangent frame, stored over `SH_SCALE`. The bake takes the L2 SH of the radiance over the upper hemisphere (each sample weighted `pi Y_k(w) / max(w.z, FLOOR)`), convolves it with the clamped cosine and projects the irradiance by least squares onto `e0 + g . n` over the hemisphere (`accumulate::projector`). The projection is linear, so a texel sums only what it reads, 19 floats in 76 bytes on the CPU (`Sums`) and on the device (`SUMS_ROW`, `gpu_sums.wgsl`) alike, which `bsp::group_bytes` counts as one: the radiance, each channel's gradient `g`, four luminance coefficients (`c0`, `c20`, `c2yz`, `c2xz`) that with the luminance's `g` rebuild its bands, and the variance's `m2`. Where the luminance's irradiance is negative somewhere on the hemisphere, one Sloan window `1 / (1 + lambda l^2 (l + 1)^2)`, the smallest `lambda` that leaves none negative, scales every channel's `g` (`accumulate::window_and_anchor`); the fit is scaled to the exact `ambient` by the luminance's ratio, so a colour's gradient follows the luminance's window and anchor. The luminance's variance and standard error, and `done` when it is under the bar. `BakedPage` holds `ambient`, `sh`, `sun` and the variance as the bundle's writers take them | |
| 6b Denoise (built, `denoise.rs`; `gpu_sums.wgsl` on the device) | after the paths, before the placed lights | an edge-stopping à-trous filter within a chart, as Frostbite's preview runs it: 4 passes of a 5 by 5 B3-spline kernel, taps 1, 2, 4 and 8 texels apart, each tap stopped by its chart, the smooth normals' cosine to the 16th, its distance off the texel's plane, a world distance past twice the expected (a chart torn in the world), and its luminance against the larger of the two texels' standard errors (4 of them), each texel's variance first pooled over its 3 by 3 chart neighbours (`denoise::prefilter`, as SVGF does), so a texel that missed a rare bright path does not refuse the neighbour that found it and leave it a round blotch. It filters `ambient` and each channel's gradient, so the vectors are the filtered gradient over the filtered `ambient`. A buried texel gives and takes nothing. The placed lights' exact direct light and the fill are added after it, unfiltered | |
| 6c Fill (built, `page_fill.rs`) | CPU, per page | the fit's fill joins `ambient` ("Units") | |
| 7 Finish (built, `finish.rs`, on the CPU) | per page beside its group's shade: on one thread beside the next group's steps, on every core for the last group (`bsp::finish_workers`, [gpu-paths.md](gpu-paths.md#memory-profiles)) | the denoiser where the layers come unfiltered (`finish::Options::denoise`, for callers outside the bake); fill a texel with over half of its rays on back faces (the rest leave such rays out of their mean) from its valid neighbours in the chart, and a gutter of 4 texels around each chart; stitch each UV seam's two sides (`ambient` and each sun's `V`) to their mean at points along it (`receivers::seams`), and, once every page is finished, the seams between pages the same way over the finished pages (`receivers::cross_seams`, `finish::stitch_pages`, which makes the mips of a page it changed again from its mip 0); box mips over the texels that hold data, each mip with a gutter of its own from the same fill, the chain ending where a page's shorter edge is 8 texels (`finish::MIP_FLOOR`); encode `rgb9e5` and `snorm8`. Sampling on where a texel is over the noise bar is the path loop's `done` | |

### The receivers' cache

Step 2's pages hang only on the geometry, so a bake of the same BSP at the
same density reads them instead of drawing and tracing them
(`light_bake::receivers_cache`). The file sits beside the transport cache,
`receivers-<density>x.h2gi` in the bundle's folder, a `.h2gi` so no
package ships it. Its key is a SHA-256 over the mesh, the tracer's
triangles and coverage masks, the pages and their sizes, and
`receivers_cache::VERSION`; a file of another key is baked over.

`light_bake::prepare_receivers` writes the cache without the bake: it
repacks the charts, draws each page, gives its edge receivers and resolves
groups of pages (`PREPARE_GROUP_COVERED` covered texels a group) the way a
bake's first run does, so the file is the one the bake would write. The
lightmaps verb calls it on a thread beside the transport and the fit, which
the receivers do not read; the bake then reads the cache and resolves
nothing. Inside `receivers::resolve_traced` and `push_out` the rays of each
block of `SEGMENT_BLOCK` texels are made on every core and listed in texel
order, so the device is handed one large submission a block and the order of
a serial run is kept.

Pages are
read and written one at a time in the bake's order, so the cache adds
nothing to a group's bytes. A file that fails partway is deleted and made
again on the next bake. The `phases` line marks a bake that read it
(`receivers … s (cached)`).

| Part | Bytes |
|---|---|
| header: `H2RC`, version, key, pages | 44 |
| a page: index, width, height, edge texels, texel count | 20 |
| its texels (`receivers::Texel`) | 60 a texel |
| its footprints: rows, the row of each texel, 16 points a row, the lifted bits | 4 + 4 a texel + 194 a covered texel |

### Baking some pages

`light_bake::bake_bsp_pages` runs the sun's visibility, the paths, the shade
and the finish for the pages named and no others; every page's receivers are
still read (from the receivers' cache) or drawn, so the cache is whole. While
that cache is being written, the first bake of a BSP, every page bakes and
`Baked::only` is none. The bundle it returns holds the pages baked; the verb
(`--pages`, with `--bsp`, not `preview`) fills it from the BSP's newest bundle
of another state with `Bundle::carry_pages_from`, which refuses a bundle with
other suns, another density or another page size (`Bundle::carry_refusal`), and
then the whole BSP bakes with the reason printed. The shade layers' gutter texels (page texels no triangle covers) are
rewritten after the pages are stitched as the soft texel of the finished `V`
there (`shade::rewrite_gutter`), for each page baked, so shade and `V` agree
across a chart border. The shade budget
(`settle_shades`) is settled over the pages baked, so a carried page keeps its
densities and a baked one takes the budget alone. Nothing here says which pages
an edit reaches: that is the area to page table
([light-bake-background.md](../../../apps/studio/light-bake-background.md)).

### Progressive bakes

`Preview` is the first look at an edit: 8 path samples, filtered, 4 sun
rays a texel, 1x. `light_bake::bake_bsp_progressive` bakes it and hands it
to the caller, which writes the bundle at once, then bakes `Standard` of
the same state (the receivers from the cache the first made) and the
caller writes it over the preview: a lower tier never replaces a higher
one, and Standard ranks above Preview. `h2 lighting lightmaps --tier
preview` and a recipe whose `tier` is `preview` bake this way and print a
`phases` line for each; `light_bake::bake_bsp` with `Tier::Preview` bakes
the preview alone. Studio's Bake button takes this path.

Nothing is random: sample `i` of texel `t` is a point of a fixed
low-discrepancy set turned by a hash of `t`, as `light_bake::transport` does. The
same inputs on the same GPU give the same bundle.

### Technique choice

| Technique | Verdict |
|---|---|
| **Path tracing per texel, compute passes over our own BVH** | **Yes.** Unbiased, progressive by nature, texture-exact albedo and alpha at every hit, one code path from the first frame of a drag to Final |
| Relit transport alone (live-gi.md) | The first answer and the tail of each path, not the picture: 48 links and 0.3 unit surfels blur contact light and colour |
| Metal ray queries through wgpu | Not a dependency: experimental in wgpu 30.0.2 (dynamic-lighting.md, "Hardware ray tracing on Apple, as wgpu has it"), and the M1 Max has no ray tracing hardware (**P\***). Slice 1 times it as an option |
| Photon mapping with a final gather | No. Two estimators to tune and blotches when under-sampled |
| Rasterised hemicubes | No. Aliasing, and a draw per texel |

### What is reused

In `crates/tools/light-bake/src/` unless the path says `cli`
(`crates/apps/cmd-live/src/lighting/`):

| Existing | Use |
|---|---|
| `bvh.rs` (`Bvh::new`, `closest`) | the build (binned SAH, live-gi.md "Tracing"), flattened for the GPU (`flat.rs`); `closest` is the oracle the compute tracer is tested against |
| cli `gi/disc.rs`, `solver/scene.rs` (`gi_geometry`, `covers`), `solver/lamp.rs` | the BSP's triangles, materials, alpha tests, scenery and placed lamps |
| cli `solver/gi_inputs.rs` | the CPU receivers, as the oracle for step 2 |
| `transport.rs` (`build`, the ray sets, `sun_share`, `point_share`) | step 3 behind the same `Inputs`, with a GPU tracer; the links end step 5's paths and drive the Drag tier |
| `solve.rs` | the reference for the GPU's surfel solve, which is live-gi.md's passes 1 and 2 |
| `fit.rs` (`fit`, `fill`) | the default look: source strengths fitted to the retail lightmap, and the fill |
| `cache.rs` (`transport.h2gi`, `Key`) | unchanged: the transport does not depend on the lights, so one file serves every edit |
| cli `split.rs` (`publish`) | the atomic directory write for the bundle and the report |

The compute passes are new, in the bake's crate. Drawing changes are arms
of existing stages and translator options, and the bake uses the
renderer's device, meshes and texture uploads.

### The shade step's time

The shade step's own stages are timed into the `phases` output's second
line, `shade phases` (`shade::Times`, summed over pages and strips):
seam lattices, seam seeds, raster, hard rays (made, traced and answered),
void fill, seeds/bisect, distance, thin casters and the gutter, then the
tracer's time, its submits and the requests that made them. Pages shade
side by side (`bsp::SHADE_PAGES`) and their rays go through a
`coalesce::Coalescer`: a thread that finds the device idle traces its
rays together with every request that queued while it was busy, as one
submission, and each caller gets its own hits back (a ray's hit does not
depend on its batch). The distance search skips a texel with no edge point
under its window (`Buckets::any`, a summed-area table over the buckets).
What a submit costs an idle and a loaded Mac, and where a rebake's time
goes, is in
[notes/2026-12-09-bake-critical-path.md](../notes/2026-12-09-bake-critical-path.md).

### The tracer

`light_bake::gpu::Tracer` runs `trace.wgsl`, one ray an invocation, over
the buffers `flat::Scene` packs from the CPU BVH. The walk and the
arithmetic are `Bvh::closest`'s: the nearest covered hit in `(0, limit]`,
both faces, ties to the lower triangle index.

The device walks a 4-wide BVH (`wide.rs`): the binary SAH tree collapsed by
splitting the largest-area child until a node holds four children (a
binary leaf of over four triangles becomes two). A node is 64 B and holds
its children's refs and boxes quantised to 8 bits an axis against its own
box, `lo + q * step` with a power-of-two step (exact in `f32`), rounded
outward, so a quantised box holds every triangle under it
(`wide::tests::every_triangle_is_inside_its_quantised_boxes`). One fetch
tests four children. The walk sorts the hit children by entry distance
(a four-key network), pushes them farthest first and keeps each entry's
distance, passing over an entry that starts beyond the nearest hit when
it is popped. A looser box only visits more nodes, so the walk finds the
hit the binary walk finds
(`wide::tests::the_wide_walk_hits_what_the_binary_walk_hits`; the CPU twin
is `flat::Scene::closest_wide`, and `flat::Scene::closest` over the binary
nodes stays the reference). The stacks are in workgroup memory, 64 lanes
by `Scene::stack` entries (the build bounds it; a node is kept narrow
where the bound would pass `wide::STACK_BUDGET` or the binary depth);
`gpu::shader_source` puts them in private memory where they would not fit
16 KB.

A batch is traced with its rays grouped (`group.rs`, run before the upload
on the CPU, at least `group::MIN` rays): by the octant of the direction,
then the Morton code of the origin in the scene's box, so a wave of rays
starts in one corner and goes one way and shares nodes. The order and the
gather run on every core (`group::order`: each chunk's key-and-index pairs
sorted, then the key range cut into buckets sorted one a worker; the pairs are
distinct, so it is the serial sort's order, pinned by
`group::tests::the_order_on_every_core_is_the_serial_order`). The hits are put
back in the order the rays came in. Rays the paths' wavefront writes on
the device are not grouped.

`Tracer::record_any` (the `first_hit` entry) stops
at the first covered hit: the paths' shadow rays, which read only whether
a ray met anything (`gpu::tests::the_first_hit_walk_meets_what_the_nearest_hit_walk_meets`).

| Buffer | Entry | Holds |
|---|---|---|
| nodes | 64 B | four children's refs (a leaf of at most four triangles: flag bit 31, count, first; or a node), their quantised boxes, the corner and the step's exponents |
| triangles | 48 B | a corner, its two edges (Möller–Trumbore's), input index, material; contiguous in leaf order |
| UVs | 24 B | the material UV at the three corners |
| materials | 16 B | `[kind, first bit, width, height]`: solid, empty or mask |
| masks | 4 B | coverage bits, 32 a word |
| rays, hits | 32 B, 16 B | origin, limit, direction; triangle (bit 31 the front face), `t`, barycentrics |

The alpha test reads one texel, nearest, of a mask that repeats every UV
unit (`mask.rs`). The disc's cutouts run a pixel shader, so the bake and
the bench sample each BSP material's coverage on its cutout's grid
(`GiGeometry::sampled`): a cell a texel of its alpha-test image over the
repeats its texture transform puts in a UV unit, 32 to 256 cells each way.
Every ray the bake casts takes the test, and a card's back face is lit,
not a leak ([bake-cutouts.md](bake-cutouts.md)).

| Proof | Test |
|---|---|
| the flat walk on the CPU hits what `Bvh::closest` hits, exactly | `flat::tests::the_flat_walk_hits_what_the_bvh_hits` |
| a million rays through invented rooms (grates, leaves, ghost panels) hit on the GPU what `Bvh::closest` hits; at most one in 10,000 may part at an edge or a texel border, as Metal compiles with fast math; skips with no device | `gpu::tests::a_million_rays_hit_on_the_gpu_what_the_bvh_hits` |

To measure the rate, from the checkout on the M1 Max:

```
cargo run --profile play -p cli -- lighting rays
```

It traces 4 M incoherent rays (cosine, from the front faces) eight times
through 20 by 20 invented rooms (229,920 triangles), checks 100,000
against the CPU, and adds a dated entry to
[gpu-ray-rate.md](../notes/gpu-ray-rate.md). `--map NAME --bsp N` runs a
disc BSP instead; `--no-note` only prints. Metal ray queries are not
timed.

### Quality targets

| Property | Target at Final |
|---|---|
| Density | 2 texels per retail texel, linear; 4 by recipe |
| Sun edge | penumbra from the sun's disc (a recipe field, 0.27 degrees by default) over 16 footprint positions and 64 rays; no stair-steps at any density |
| Noise | relative standard error of `ambient` luminance at most 2% a texel before the denoiser, at most 256 samples |
| Seams | two texels on one world edge in different charts differ by under 2 of 255 |
| Leaks | none through a wall: every ray meets the real triangles, every footprint point stays on its own side of the geometry it runs under (`receivers::resolve`), and a sun ray that starts inside a solid is void; a texel centre inside a solid moves out of it (`receivers::push_out`); a path that starts inside one is left out of its texel's mean, and a texel with over half of its path rays on back faces is filled from its chart |
| Range | no clipping: the stored colour is float |
| Bump maps | lit per texel and per channel, in sun and in shadow |
| Mood | each cluster's mean luminance within 10% of retail with the authored lights and the fill at 1 (**Design**; the owner may move it) |

### Seams measured

`h2 lighting seams MAP [--bsp N] [--data DIR] [--disc ISO] [--tsv FILE] [--at X,Y,Z]` (`lighting/seams.rs`, the measure in `lighting/seam_measure.rs`) checks the "Seams" target on a baked bundle and against retail. It reads the BSP's retail mesh as `h2 lighting lightmaps` does (`receivers_mesh::load`, retail coordinates), the newest Halo 2 bundle of the BSP's structure under the data root (`lightmap_bundle::of_structure`), and each retail page through its palette (`decode_page`, as `--page` exports it).

| Step | Does |
|---|---|
| Edges | every world edge two triangles share, across all pages: positions welded by `receivers::SEAM_WELD`, a hard crease (vertex normals under `SEAM_NORMAL`) left out |
| Points | 4 along each edge, stepped 0.25 retail texel into each triangle, the coordinate mapped to the bundle page by `packed::page_uv` and read bilinearly at mip 0: `ambient` luminance through the manifest's transfer, the first sun's shade as the arm draws it (the page's `shade` layer through `irradiance::shade_of`, edge 1 and a half shade texel's floor, else the baked `V`), and the retail page's luminance, each in 0 to 255 |
| Rows | an edge's value is the mean over its points of the difference between its two sides; the TSV adds each side's mean `ambient`, retail luminance, drawn shade and baked `V` |
| Classes | same chart, chart to chart on one page, page to page; each kept (the page lists no charts in `Manifest::packed`) or repacked; each side's chart scale (`ChartRemap::scale`) is listed |

Two layers could show a seam, and the measure tells them apart. The sun's `V` is path traced and steps little across a chart's edge; the drawn shade steps if the shade layer is built a chart at a time, an edge bisected only between texels of one chart and a texel's distance read from that chart's edge points alone, so a shadow edge that crosses a chart's border is known to one side. `ambient` steps at a page's edge if the stitch stays within a page. "Joining seams" is how the bake closes both.

It prints a table of edge count and the median, 95th percentile and maximum of each difference per class, then the 20 edges with the largest `ambient` step with their position, pages, charts and scales; `--tsv` writes every edge. The retail column is the floor: a bundle step well above it on the same class is the seam the bake adds.

`--at X,Y,Z` (retail coordinates) probes one place instead of measuring all. For each shared edge passing within 0.05 m of the point (`seam_measure::probe`), at each of the 4 measured points and on each side, it prints the page and chart, the retail UV, the bundle page UV and texel with the chart remap that mapped it, `V`'s raw `i8` 2x2 texels, the shade layer's crop, size, shade UV and its 2x2 texels with their raw `[d, p]` bytes, and the drawn shade. Each shade texel's centre is mapped back to the retail page (through the page's repacked chart, if it lists any) and tested against the mesh: "covered by this chart", "covered by chart N only" or a gutter, so a shade read from a texel the side's chart does not draw shows as such.

### Joining seams

| Layer | How the two sides of a seam agree |
|---|---|
| `ambient` and each sun's `V`, within a page | `finish::stitch`: at points along each seam (`receivers::seams`) the two sides' bilinear reads move to their mean |
| `ambient` and each sun's `V`, between pages | `finish::stitch_pages` over the finished pages, with the points of `receivers::cross_seams` (a stitch names both pages and a UV on each); the texels the reads take are relaxed together, and a page it changed has its mips made again from its mip 0. A page not in the bake (a partial bake, `bake_bsp_pages`) leaves its seams out |
| The shade layer | `shade::seam_seeds`: each seam of a page (`receivers::seam_links`, those whose UVs differ) has a lattice of points over both sides of the shared world edge, the two triangles' planes unfolded into one, at the finer side's shade texel; the lattice's neighbours that differ are bisected as a texel pair's are, and each edge point is put into the UV of both triangles as a seed of that triangle's chart. The distance search reads a chart's own pairs' points and these, so the texels of both charts see the one edge. Lattice points past a triangle are left out, so an edge reaches across a seam as far as the two triangles that meet there; a texel with none in reach keeps the rule that reads `V` where its answer parts from it (`shade::LONE_BAR`) |

### Tiers and times

| Tier | Runs | Density | Sun rays | Path samples | Rays | Time |
|---|---|---|---:|---:|---:|---:|
| Drag | every frame of a drag | half | 4 | none: the surfel solve through the links | 0.5 M | 6 to 8 ms |
| Settle | when the edit pauses | 1x | 16 | 8, denoised | 32 M | 0.35 s |
| Preview (`Tier::Preview`) | Studio's Bake button, first ("Progressive bakes") | 1x | 4 | 8, filtered on the device | 30 M | about 1 s a BSP, a cached BSP |
| Standard | on release, a player's first bake, and after a Preview | 1x | 16 | 64, filtered on the device | 224 M | at most 4 s a BSP |
| Final | the Bake button, the CLI | 2x | 64 | to the noise bar, 128 to 256 | 1.7 to 3.2 G | 15 to 35 s |
| The disc, 78 BSPs (**V**, [mopp.md](../../../formats/mopp/mopp.md)) | CLI | | | | | 3 minutes at Standard, under 45 at Final |

All **Estimate**, at the 500,000-receiver cap, on an M1 Max, at a planning
rate of 100 M incoherent rays a second. `h2 lighting rays` measures the
rate ([gpu-ray-rate.md](../notes/gpu-ray-rate.md)) and every time scales
with it.

The rate's basis: one coherent ray a pixel takes a base M2, which has no
ray tracing hardware, 25.20 ms (**P**, dynamic-lighting.md, "Approaches"),
about 195 M rays a second if that is for 4.92 M pixels (**S**). An M1 Max
is about 2.3 times a base M3 in Metal compute (**P\***), and a base M2 is
taken as no faster than a base M3. Incoherent rays with alpha tests in
our own traversal are taken as a quarter of the 450 M that gives.

Where near-instant does not hold:

| Case | Cost |
|---|---|
| The first open of a BSP | the transport (about 2 s on the GPU) and the fit to retail on the CPU (**Guess**: 5 to 30 s), once, cached |
| Final on the largest BSPs, or at 4x | 15 to 35 s, and four times that at 4x |
| A game drawing on the same Mac | the bake takes a budget of GPU time a frame (2 ms in a level): Standard in about 20 s, Final in minutes. Menus and loads give it the whole GPU |
| A base M3 | 2.3 times every time above; Drag drops to 1 sun ray |
| A geometry edit | the BVH, receivers and transport of that BSP again: seconds, not frames |
| A new sun (a `block` on the sky's lights) | a map reload |

## Install

| Part | Is |
|---|---|
| The item | `kind = "lightmap"`, `source = "lightmaps/<name>.lightmap.yaml"`, `maps = ["<map>"]` or a class word (`content::package::Kind::Lightmap`, client scope, checked by `workspace::lightmap`). It changes no map, as the `vr-grip` item does not |
| The recipe | `level_packs::lightmap_recipe::RecipeDoc`: `format`, `density` (1, 2 or 4: Final's; Draft, Preview and Standard bake at 1x), `sun_radius_deg`, `sky_gain`, `fill`, `calibrate: retail \| none`, `tier` (what the CLI bakes with no `--tier`: `draft`, `preview` (progressive: Preview, then Standard), `standard` or `final`), `texels_per_metre` (above 0: Final's target for the repacked charts; unset fills the pages, "Repacked charts"), each field known by name. A map's recipe is every item whose `maps` take it laid over the defaults in load order (`lightmap_recipe::resolve`): `content/lighting` (in a game, under the checkout `h2 play` was built from, `game_core::native_map::checkout`), then the folders under `<data>/packages/` in `set.toml`'s order less its `off` (`lightmap_recipe::stack`); a later item changes only the fields it names. The bake reads `density`, `texels_per_metre`, `sun_radius_deg`, `sky_gain` (on the fitted sky) and `fill` (on the fitted fill, "Units"); `calibrate` is in the hash and not yet read by the bake. Text, ours, exportable |
| The built-in package | `content/lighting`: one item for `all` maps with the default recipe (`lightmaps/default.lightmap.yaml`: 2x, a 2-degree disc (the real sun is 0.27; wider softens far shadows of low-poly geometry), gains 1, `retail`, Final), on by default. An item per map where the look is tuned comes with slice 8 |
| The state hash | `level_packs::lightmap_recipe::state_hash`: the recipe resolved over the stack, less its tier; the light state of the map as loaded, patches applied (`tags::bake_lights::read`: each of the scenario's skies with each light's yaw, pitch and parameter block, each light fixture placement, and each `ligh` it places with its shape, colour, intensity and function fields, every tag by its path and no pointer); map and structure checksums; `BAKE_VERSION`. The skies and fixtures are the scenario's, so a light of another BSP makes this one stale too. The glow inputs of the materials are not in it. A tier is how well a state was baked: Standard and Final of one state share the hash and the file, and a lower tier never replaces a higher one (`Tier::rank`) |
| The cache | the bundle under its hash, `<data>/lightmaps/<map>-bsp<N>/<hash>.h2lm`, beside the BSP's `transport.h2gi`, with the live sun's bounce `<hash>.h2lb`. A package refuses all three by name (`.h2lm`, `.h2gi`, `.h2lb`: `Manifest::validate`, `workspace::forbidden_files`, `h2pkg::forbidden_name`), so `package_doc::exportable` and a `.h2pkg` carry the recipe alone: the receiver's machine bakes from its own disc |
| Who bakes | Studio (`lighting.bake`, not built), the CLI (`h2 lighting lightmaps <map>... [--bsp N \| --all] [--tier T] [--memory M]`), the lab (`h2 lab bake`, which runs the CLI on the lab Mac into that Mac's own data root: [lab-bakes.md](../../../apps/cli/lab-bakes.md)), and never the running game's process: **the game never bakes in process**, whatever the tier or the Lightmaps row, because the first Standard bake's transport held about 6 GB and took a game down; `lighting.rebake` runs the CLI beside it as a child process ([Rebake from the game](#rebake-from-the-game)). A BSP that loads stale or retail draws what the loader chose and logs once, with the map and BSP, the command that bakes it (`h2 lighting lightmaps <map> --bsp N`, or `h2 lab bake --map <map>`); `lighting.state` carries it as `bake_command` (`game::lightmap_state`). The bake reads the map as the game's native loaders read it (`game::native_map::write_served`): the file the map's slot was loaded from, with the VFS's rewrites applied (the package set's items laid over a disc map or a store level's image, which give it a new header checksum and may patch its lights). It writes those bytes out whole to `<data>/lightmaps/<map>.<pid>.level.map` for the bake (the process id keeps two bakes of one map apart), with the disc's shared maps for its resources (`cmd::bitmap::open_with_disc_shared`), and removes it after (`play_cmd::served_map_file`), so the bundle records the loaded map's checksums and state hash and the loader takes it at the next load. The CLI reads its maps this way: `h2 lighting lightmaps` boots the game as `h2 play` does (the image under `--out`, the data root, the switches, the package set, staged maps and store levels) to the moment its VFS is mounted (`boot::Host::on_vfs`), mounts the native loaders' sources over it (`game::native_map::mount`), writes each map through `play_cmd::served_map_file`, bakes it, and exits before the guest runs (`crates/apps/cli/src/lightmap_bake.rs`); that boot reads every level as its own game (`boot::Host::levels_native`, `game::sandbox::boot_id`), whatever `game.sandbox` is saved as, and draws no menu (`boot::Host::levels_only`: no map-select catalogue, no level pictures, no font or menu kit inputs; the package set's map items still lay over the maps), since a bake depends only on the level's own geometry and lights (the rebake child is this verb, so it does too); a bundle names a map by its native header checksum (`tags::bake_lights::native_map_checksum`, from the header the store keeps under `<data>/tags/maps`: the file named for the map, else the one header whose own name field is the map's, since the store files a converted level by the name the game serves it as, `halo3_guardian.header` holding the map `guardian`; without that a converted level took the image's checksum, which each sandbox rebuilds, and its bake never matched the scan or the loader), not the checksum of the image in hand, which a sandbox rebuilds as its own identity (netgame map match, films); the bake, the game's loader (`level_light::lightmap_state::expected_state`, `relight::load_bundle`), the launch rebuild and Studio all take it there, so a bake and a game under a mix take the same bundle. The BSP's structure checksum is read as it is: a mix must not change it (unverified), and a level with no store header, or two with different checksums under its name, takes the image's checksum; a bake with no served map is refused (`cmd_live::lighting::lightmaps`). The new bundle is drawn at the BSP's next load, or at once on the BSP on screen after `lighting.reload` (which `lighting.rebake` sends when its bake ends) |
| The verb's state | `h2 lighting lightmaps <map>... [--bsp N \| --all] [--tier draft\|preview\|standard\|final] [--memory low\|balanced\|high] [--gpu-share full\|low\|menu] [--pages N,N,...] [--resume] [--drop-caches] [--summary FILE] [--data DIR] [--out DIR] [--census]` bakes each BSP, one at a time, with `light_bake::bake_bsp` and writes the bundle at `level_packs::lightmap_bundle::path_for` under `--data` (default the game's root) (atomically, `Bundle::write`), printing a line as each BSP starts and, as it ends, the time, texels, samples, bytes and path, a `phases, memory <profile>:` line with each step's time (`bsp::Phases`) and a `lightmaps: <map> BSP <n> <tier>: <status> in <s> s` line; `--memory` is the memory profile the bake runs under (default the `lighting.bake_memory` setting, `balanced`; [gpu-paths.md](gpu-paths.md#memory-profiles)), which changes its speed and peak memory and not its bundle; `--gpu-share` is how much of the GPU it takes (default `full`; `low` is the rebake beside the game's, [Rebake from the game](#rebake-from-the-game); `menu` is the launch rebuild's in the menus); `--all` takes every BSP of each map named, or of every map on the disc but `shared` and `single_player_shared`. With several BSPs, one that fails is reported and the next goes on; the verb then fails. `--summary` writes a TSV, a row a BSP as it ends (`map`, `bsp`, `tier`, `seconds`, `bytes`, `status`: `baked`, `kept`, `none`, `failed`). A tier is a density (1x, 1x, 1x, the recipe's), the sun's rays a texel (`sun::DRAFT`, `bsp::PREVIEW_SUN_RAYS`, `sun::STANDARD`, `FINAL`) and the path samples (8, 8, 64, and for Final 128 to 256 to a relative standard error of 2%); `preview` is progressive ("Progressive bakes"). The paths end in the solve of the BSP's `transport.h2gi` beside the bundle (`SolvedTail` on its fitted surfel radiance); the verb traces the transport, fits it and writes that file when none matches the BSP's checksums, and fits again without tracing when the file's trace reads but its fit does not (`cache::TRACE_SINCE`), since a trace is the bake's longest step and gigabytes of heap (`gi/bake.rs`, `trace_and_fit`, shared with `h2 lighting bake`; its rays run on the bake's device). The verb prints the transport and fit times, the cache's write time and the fit's phases. A ray that leaves the level takes the fitted radiance of its cluster's sky in the nearest of the `SKY_BINS` directions (`cache::sky_radiance`); the fit has one strength a sky, so every bin of a sky holds it. The BSP's placed lights bake at their definitions' fitted strengths: at the paths' hits, and at each texel directly (step 5b). `light_bake::bake_bsp` alone, given no cache, ends the paths dark with one line saying so. The bundle is named by the state hash (`BspInput::state_hash`); with no `--tier` the recipe's tier bakes, and a bundle of a higher tier of the same state is kept; with `--resume` one of the same tier is kept too (`lightmaps::keeps`), checked before the BSP's geometry is read, so a stopped run carries on where it was. Once a bundle is written, `lightmaps::tidy` removes from its directory the bundles it replaces (`Bundle::superseded`: our older states of the BSP), staged `*.tmp` files a stopped bake left (untouched for 10 minutes) and, with `--drop-caches`, the transport and receivers caches (`transport.h2gi`, `receivers-<density>x.h2gi`, up to about a GB a BSP), which the game never reads; the next bake of that BSP traces again. `--census` keeps the print-only census (`gi/receivers_mesh.rs`: each page's texels, covered rectangle and texel size in world units, and totals), read from the disc with no boot. The verb prints where its read goes: a `lightmaps: boot X s to the files; <step> Y s; ...` line when the boot mounts the VFS (the launch steps of 0.05 s or more, `timeline::launch`), a `served map written in`, `map opened in` and `GPU device` line a map, and a `<map> BSP <n>: read phases: boot X s, structure, state hash, bundle check, receivers, geometry, world, cache` line before each BSP's bake (`lightmaps::Phases`; "with the read" on the bake's line counts these, and the live bounce after it, whose time is its own `live bounce` line). `h2 lighting measure [PATH...] [--pages] [--tsv FILE]` reads the baked bundles and writes nothing else: each bundle's populated texels and their rectangles, the mean `ambient` `I` and sun term `D`, `k` against `I`, and the share of sun-facing texels whose `V` is 0, 1 or between (`level_packs::lightmap_bundle::measure`) |

At BSP load the game takes the first that holds:

1. the bundle whose hash is the BSP's state;
2. another bundle of the same structure checksum, marked stale, while the
   game re-bakes ("Live preview and the progressive re-bake");
3. the retail lightmap, with the reason logged once.

`level_light::relight::level_bake` does this by the hash `lightmap_state::expected_state` (in `level_light`) takes from the loaded map (of several bundles of the state: the highest tier, then the newest; no hash: the newest, stale); `lightmap_state::loaded` records it for `lighting.state`.

A patch that moves the sun changes the hash, so a package from Live makes
its maps stale on every machine and each re-bakes on its own GPU.

### Other games

A converted level of another game bakes through a seam: `light_bake::level::LevelSource` (`crates/tools/light-bake/src/level.rs`), registered by the game's crate (`h3_convert::bake::register`). The source claims a BSP by its materials and opens it into receivers, materials, suns, a fit target a texel and a bundle writer (`OpenLevel`); `h2 lighting lightmaps` bakes a claimed BSP through it (`cmd_live::lighting::gi::level_bake`) and every other BSP as Halo 2. Halo 3's is in [h3/lighting.md](../../../games/h3/lighting.md), "Our bake".

| Lighting | Draws on a map with its game's own bake |
|---|---|
| Retail | the game's own (Halo 3's converted bundle) |
| Evolved, Dynamic | ours, else the game's own, logged once with the bake command |

Objects never ask which bundle lit the map. Every bundle answers one probe seam in one form, linear SH and a dominant light (`lightmap_bundle::WorldSh`, `Sample::world_sh`): a Halo 2 texel through its tangent frame, a Halo 3 texel as stored. On a Halo 3 level the Halo 1, 2 and 3 object passes read the picked bundle's probes (`h3_render::objects::Level::probes`, through `engine::render::level_light` for Halo 1 and 2 objects).

## Rebake from the game

The debug menu's Game > Lightmaps page and `lighting.rebake` bake the
loaded map's BSPs beside the running game and swap the new lightmaps in
with no restart and no map reload. The game's own process bakes nothing:
the bake is `h2 lighting lightmaps` in a background child process.

```text
 Game > Lightmaps > Rebake   game: lighting.rebake (lightmap_state)     thread "rebake" (rebake_job)
 -------------------------   --------------------------------------     ----------------------------
 confirm (press twice) --->  plan: map + BSPs (Ledger::plan)
                             Job::start: Running, the BSPs held
                             active BSP held? world reload -> retail
                             reply {started: true} at once  --------->  per BSP, in turn:
                                                                          nice -n 10 h2 lighting lightmaps <map>
                                                                            --bsp N --memory low --gpu-share low
                                                                            --disc --data --out
                                                                            H2_BAKE_PRESSURE=<tmp>/h2-rebake-<pid>.pressure
                                                                          thread "rebake pressure": the file every 100 ms
                                                                          stdout+stderr -> Job::line: phase, percent,
                                                                            time left, log tail
                                                                          exit -> Job::exited
                             lighting.rebake.cancel -> kill child       all ended / cancelled -> Job::finish
                             lighting.state's rebake <--- Job::json       active BSP baked? lighting.reload's path:
                                                                          world reload -> Reloading -> its load -> Done
```

| State | Means |
|---|---|
| `idle` | no bake since the start |
| `running` | a BSP's bake process runs; the BSPs of the bake draw retail |
| `reloading` | every bake ended; the active BSP's world reloads with the new bundle |
| `done` | swapped in (the other baked BSPs take theirs at their next load) |
| `failed` | a bake failed or crashed: `error` says which and why; the game draws what is on disk, the old bundle when none was written (bundles are written beside and renamed, so a failed bake never leaves half a file) |
| `cancelled` | `lighting.rebake.cancel` killed the bake; the BSPs draw what they did before |

- **Where the bake comes from.** `h2 play`, `h2 run` and `h2 serve` set
  `agent_proto::rebake::BakeEnv` before the run: this `h2` binary
  (`current_exe`), the disc, data root and image directory (`--out`), and
  the game code tier the start runs, which the child takes as `H2_TIER`
  so its boot to the game's files reuses the built module. A lab job runs
  one of those. A game with no `BakeEnv` refuses with the commands to run
  by hand.
- **Retail while baking.** `relight::level_bake` answers `retail` with
  `why: baking: retail lightmaps until done` for a BSP the running bake
  holds (`rebake_job::holds_retail`), so no bundle is installed and
  Lighting Dynamic takes its no-bundle path for it. The active BSP's
  world reloads at the start to drop its bundle; a BSP switched to during
  the bake loads retail too. At the end the hold goes and the active BSP's
  world reloads again: the new bundle, or after a failure or a cancel,
  what it drew before.
- **The swap** is `lighting.reload`'s path (`native_map_work::reload_bsp_swap`):
  the world drawn keeps drawing, with its old lightmaps, while a new one
  loads on the worker; the frame after the new world is complete (its
  world, lights, fog, water and layers all published,
  `MapState::drawn`) draws the new one whole, so no frame has a world
  missing or half in. A BSP switch or a map load meanwhile drops the old
  copy as it always did. The new load of the BSP, with the map loaded, takes the bundle of its
  state hash and reads the live bounce (`.h2lb`) beside it from disk;
  `live_bounce::retire` drops the old live state and `install_bundle`
  makes a new `LiveBounce`, whose schedule starts with a burst. The
  objects' bundle light (`sim_lightmap::bundle`) is reinstalled with it.
- **Sharing the machine.** The child runs at nice 10 so the game's
  threads keep the CPU, with `--memory low`, which holds one 384 MiB
  page group at a time (the bake's smallest GPU budget), and with
  `--gpu-share low` so it keeps off the game's GPU (below).
- **Sharing the GPU.** wgpu gives a process no GPU priority on Metal, and
  an unpaced bake's submissions (a million rays a dispatch, half a
  million paths of three bounces a pass) left the game at 1.4 fps on an
  M1 at 2560x1662 (p50 620 ms, p99 1437 ms) while the game still ticked
  at 30. Under `--gpu-share low` (and `menu`, below) the bake paces itself
  (`crates/tools/light-bake/src/pace.rs`):

  | Part | How |
  |---|---|
  | Pieces | every submission is split: the tracer's batches (`gpu::Tracer::submit_paced`: transport, sun visibility, receivers, shade), each path pass (`gpu_paths::PathTracer::submit_paced`, its samples to the read back or the device sums from their row), the sums' filter passes and read back (`gpu_sums::DeviceSums::finish_paced`, rows `first..first + count`). A piece is sized to about 1.5 ms of device time (`Budget::target`) by the cost a ray, path or row learnt from the pieces before (`pace::Sizer`; first pieces 32 Ki rays, 4 Ki paths, 64 Ki rows). A page's receivers draw, the paths' uploads and the sums' clear are paced whole |
  | Duty cycle | each piece is waited for and followed by a rest of busy x 0.88 / 0.12, so the bake holds 12% of the device: one or two pieces in a 60 Hz frame, 2 to 3 ms of it. One paced submission runs at a time in the process |
  | Adaptive duty | the 12% is the floor. While the game's recent frame interval stays within 5% (and 0.5 ms) of the interval it had before the bake, the duty rises 1 point a piece to 50%; between that and the gate's budget it holds; the moment frames go over budget it falls to 12%, and with no fresh pressure reading it stays at 12% (`light_bake::pace::adapt_duty`; test `the_duty_rises_with_headroom_and_drops_when_frames_slip`) |
  | The game's pressure | the window reports each new frame (`agent_proto::rebake::frame_shown`, from `app::shell`); `rebake_job` takes the game's median frame interval at the start as the baseline and writes `h2-bake-pressure <unix ms> <recent ms> <baseline ms>` (`agent_proto::rebake::pressure_line`; recent is the mean of the last half second, or the time since the last frame when longer) every 100 ms to the file `H2_BAKE_PRESSURE` names. Before each piece the bake reads it and waits while recent is over baseline x 1.2 + 2 ms (`pace::Gate`), at most a second; a game still over with the bake idle that long is slow on its own, so its interval becomes the baseline until it is back under the first. A file older than 2 s, or a game that showed no frame for 2 s (hidden, loading), holds nothing |
  | Small work | traces of at most 4096 rays run on the CPU (`Tracer::trace_or_walk`, the receiver anchors), which agrees with the device's walk to float ties |
  | Progress | the bake prints `lightmaps: progress P%, about S s left` at most every 2 s at either share (`pace::progress`, Studio's `lighting.status` reads it too): the transport's trace takes the first 40% where it runs (by surfel and receiver points), then the page groups by pages, each group's suns, path passes and finish in turn; a progressive bake's preview takes 15% of the rest. `Job::line` maps it to 5% to 98% of the BSP and stops taking the phase lines' steps; `lighting.state`'s `rebake.bsp_seconds_left` is the time left it said. A line `<map> BSP N: gpu share low: pieces, device s, rested s, held for the game s` follows each BSP |
  | Bundle | the pieces are the same work, so the bundle is the full-speed bake's but for the CPU's small traces |

  A paced bake's GPU steps take about 1 / 0.12, 8 times, their
  full-speed time and longer while the game is held for; its CPU steps
  (the fit, the shade, the finish, at nice 10) take what they did. A BSP
  whose full-speed bake is 2 minutes of mostly GPU work takes about 15 to
  20 minutes beside the game. A standalone `h2 lighting lightmaps` or
  `h2 lab bake` is `--gpu-share full` and paces nothing.
- **The menu share** (`--gpu-share menu`, `GpuShare::Menu`,
  `Budget::MENU`): the launch rebuild's bake behind a menu, which draws
  little, so the bake takes most of the device and only the size of a
  submission is bounded. An unpaced submission can hold the device for
  seconds, and the menu's frames wait behind it (8.9 fps, p99 3.8 s frames).
  Under `menu` every submission is a piece of about 4 ms of device time
  (the same `Sizer`), followed by a rest of busy x 0.2 / 0.8 (1 ms), a fixed
  80% duty (no adaptive rise), so a menu frame waits behind at most one
  piece. The gate holds only while the game's recent frame interval passes
  50 ms (`Budget::hold_over_ms`, whatever the baseline), at most 250 ms a
  piece. Traces of at most 1024 rays run on the CPU. A BSP's GPU steps take
  about 1.25 times their full-speed time. Its child runs `--memory
  balanced` (`agent_proto::rebake::memory_for`: 768 MiB page groups, the
  next group's shading beside the paths); `low` and `full` run `--memory
  low`. Tests: `the_menu_budget_takes_most_of_the_device_in_small_pieces`,
  `the_menu_gate_holds_only_for_frames_past_fifty_ms`.
- **What bakes**: by default the loaded BSPs that draw a stale bundle or
  retail lightmaps; `all: true` every loaded BSP; `bsp` one
  (`lightmap_state::Ledger::plan`). One bake at a time: another
  `lighting.rebake` while one runs is refused `BUSY`.
- **The restart fallback** (`restart: true`): the plan goes to the
  `h2 play` that started the game through a process-wide slot
  (`agent_proto::rebake::request`) and the window closes; `h2 play`
  bakes each BSP with the game gone (`crates/apps/cli/src/play_rebake.rs`)
  and starts itself again with its own arguments, `--level` set to the
  baked map (`play_rebake::relaunch_args`) and `--difficulty` to the
  request's when it names one. Under `h2 follow` it exits for the follower
  to start it. Refused unless `h2 play` offered the loop (`rebake::offer`;
  `lighting.state`'s `rebake.restart`).

Code: `crates/engine/level-light/src/rebake_job.rs` (`Job`,
`parse_line`), `crates/extensions/game-render/src/rebake_job.rs` (`start`, `cancel`), `crates/extensions/game-render/src/lightmap_state.rs`
(`rebake`, `rebake_cancel`, `reload`), `crates/extensions/agent-proto/src/rebake.rs`
(`BakeEnv`, `FrameWindow`, `pressure_line`), `crates/tools/light-bake/src/pace.rs`
(`Sizer`, `rest_after`, `Gate`, `submit`). Tests: `level_light::rebake_job::tests`, `game_render::rebake_job::tests`,
`game_render::lightmap_state::tests`, `agent_proto::rebake::tests`,
`light_bake::pace::tests`, the debug menu's `sources::game::tests`.

## Rebuild at launch

The player's launch (`h2 play`, which calls `agent_proto::rebake::offer_rebuild`;
not a lab job, which sets `H2_LAB_JOB_ID`), or any game with a `BakeEnv` and
`H2_LIGHTING_BACKGROUND_REBUILD=on` (`h2 serve`, `h2 run`;
`auto_rebake::opted_in`), with the
`lighting.background_rebuild` setting on (the Display page's Rebuild
Lighting in the Background row, off by default: the one switch for what the
game bakes on its own, which also lets Lighting Dynamic bake the bounce
light of the map on screen,
[dynamic-live-gi.md](dynamic-live-gi.md#before-the-bounce-exists);
[switches.md](../../../runtime/switches.md#settings)) bakes, in the
background, every disc map's BSPs that have no bundle of their state, and
every converted level (a game's own levels, "Converted levels" below) whose
imported lighting is missing or outdated. A first launch has none; a new `BAKE_VERSION`
(`crates/formats/level-packs/src/lightmap_recipe.rs`) changes every state
hash, so every BSP is baked again. When every bundle is current nothing
runs and nothing is drawn.

```text
 first frame, BakeEnv set, setting on        thread "rebuild" (game_render::auto_rebake)
 ------------------------------------        -------------------------------------------
 frame start: the game's phase  ----------> disc maps (level_boot::disc_levels), less
                                              shared and single_player_shared, in order:
                                              the loaded map, multiplayer, campaign
                                            each map as the loader reads it (native_map::open):
                                              each BSP with a lightmap, its state hash
                                              (lightmap_state::expected_state), its bundle kept?
                                            none missing -> current: done, nothing drawn
                                            per BSP, the loaded map's first:
                                              rebake_job::start_slot: --gpu-share by phase,
                                                --resume, --memory low, nice 10
                                              menus: 2 at once, menu (--memory balanced);
                                                loading: 1, full; a level: none, it waits
                                              bakes when a level starts: both stopped,
                                                queued first in order, started again in the menus
                                              paused, setting off: stopped, queued first
 views end: the card (main menu) or         all ended -> "Lighting updated" once
   the corner line (a level)
```

| Part | How |
|---|---|
| What needs a bake | a BSP whose bundle at `path_for(<data>, map, bsp, state hash)` does not read, is of a lower tier than the recipe's bake keeps (Preview keeps the Standard that replaces it), or has no live bounce beside it of its own (`level_light::auto_rebake::keeps`, as `h2 lighting lightmaps --resume` keeps one). A BSP whose state hash can't be taken, or a map that does not open, is skipped with a log line |
| Converted levels | a game registers a `level_light::auto_rebake::ImportSource` at startup (`h3_convert::rebuild::register`, called by `h2 play`); the engine names no game. The source says which converted levels are installed (`maps`, by the name the game serves them as), whether each one's import bundles are current (`state`), the `h2` arguments that import only its lightmaps (`import_args`) and the state hash of the import our bake is fitted to (`import_hash`). A level whose import is missing or of an older bundle layout (`BundleError::Outdated`) is planned as an Import item, then its BSPs: they are fitted to the import ([Other games](#other-games)), so they are scanned after the import ends and queued behind it (`Run::extend`). A level with a current import is scanned like a disc map, its bundle named by `lightmap_recipe::fitted_state(base, import hash)`; a BSP with no import is left out |
| Order | the map loaded at the scan first; then the multiplayer maps and then the campaign, each in the order of the main menu's levels lists the game shows (`tags::ui_levels::read_mp` by its sort order, `read_campaign` in play order), which also name the maps on the card; a disc map the lists don't name goes after all of them by its file's stem, named by it, with a log line (`auto_rebake::order`, `display_name`); the converted levels, which the lists never name, go after the disc maps by name (`auto_rebake::with_converted`). A map the player loads while the rebuild runs has its BSPs baked next (`Run::prefer`) |
| An import | the child `h2 import <game> --map <stem> --lightmaps-only --data --disc` at nice 10 (`game_render::auto_rebake::import_one`): it writes only the level's lightmap bundles and removes the ones they supersede, and opens no tag store ([`h2 import halo3`](../../../games/h3/lighting.md#the-bundle)). It has no progress of its own: the bar holds while it runs, its time stays out of the bake mean (`Run::ended`), and it is not restarted when a level starts. A failure is listed in `failed` with the child's last lines and tried again at the next launch |
| Slots | each BSP is one bake ([Rebake from the game](#rebake-from-the-game)) of `--bsp N --resume --drop-caches` at nice 10 (`--memory` by share), a child `h2 lighting lightmaps` process of its own (`rebake_job::start_slot`, one `rebake_job::Bake` each, which shares `command_with` and `bake_one` with the hand's bake). The slots follow the phase (`auto_rebake::slots_for`): `MENU_SLOTS` (2) in the menus, 1 while a level loads, none in a level. Two BSPs bake together so one's CPU steps (fit, shade, finish) overlap the other's GPU steps (two Arbiter BSPs side by side took 41 s against 53 s one after the other, on a heavily loaded Mac); they may be two BSPs of one map, and the loaded map's still go first (`Run::prefer`). A bake running when a load starts carries on and a new one waits for a free slot. Each BSP draws retail lightmaps until it is baked, and when it is the BSP on screen its world reloads with the new bundle; any other takes its bundle at its next load. An import runs alone: it starts when no bake runs and nothing starts beside it (`Run::next`). A `lighting.rebake` or Dynamic's own bake goes first: the rebuild starts nothing while one runs (`rebake_job::hand_running`), and that bake is refused `BUSY` while the rebuild's run. `lighting.rebake` is still one job in one slot |
| GPU share | taken at each BSP's start from the game's phase (`auto_rebake::share_for`): `menu` on the main menu and in a lobby (about 4 ms pieces at 80% duty, `--memory balanced`, [the menu share](#rebake-from-the-game)); `full` while a level loads; none while a level is played or in a cutscene, where the rebuild waits. Bakes still running when a level starts are all stopped and queued first, in the order they started, and start again in the menus (`Run::restart_due`, `Run::ended`); a transport the stopped bake had finished tracing is in its cache beside the bundle and is not traced again. The paced `low` share took some 8 times the menu's time a BSP and cost the level frames, so the rebuild does not use it. An import already running carries on. Test: `the_share_follows_the_game_phase_and_levels_wait` |
| Phase | each frame's start (`At::FrameStart`): a load running (`render_bridge::load_progress`), else the active game's mode (`level_boot::active_mode`: campaign or multiplayer is a level), and in a level the cinematic globals' `+5` |
| Resume | a quit or a crash part way leaves no bundle for the BSP baking (bundles are written beside and renamed) or a progressive bake's Preview, which `keeps` does not take: the next launch's scan plans it again with the rest |
| Pause | `lighting.rebuild {pause: true}` or the setting turned off stop the bake under way (it is queued first again); `{pause: false}` or the setting on carry on. A `lighting.rebake.cancel` of the rebuild's bake pauses it. The setting off at launch plans nothing; turned on later, the rebuild starts then |
| Failure | a BSP whose bake fails is counted as ended, listed in `failed`, and tried again at the next launch. A bake that finds the disk full (`auto_rebake::disk_full`: "No space left on device") is not a failure: the run pauses with that BSP queued first again, the card's time line reads "Paused: the disk is full" and `lighting.state`'s `rebuild.disk_full` is true; resuming clears it. Test: `a_full_disk_pauses_the_run` |

**The card.** On the main menu (and in a lobby), while BSPs are left, a
panel in the menus' colours (the `ui_kit` panel fill, the theater bar's
track and fill, the body font) in the title-safe bottom right:

```text
+----------------------------------------------+
| Updating lighting                            |
| This version of the game bakes new lighting  |
| for every map. It runs while you are in the  |
| menus and waits while you play; maps show    |
| their original lighting until theirs is      |
| ready.                                       |
| [##############............................] |
| Map 3 of 40: Zanzibar                        |
| About 25 minutes left                        |
| Pause in Settings > Video                    |
+----------------------------------------------+
```

The bar is the BSPs ended and the parts of the ones baking
(`Run::fraction`); the map line names the first baking. The time left is
the longest of the baking BSPs' own estimates and each BSP after them at
the time a BSP takes at the share it will get (the game's phase,
`Run::phase`), shared between that phase's slots: the mean of the baked
ones at that share, else a baking one's whole time when it runs at that
share, else the mean of every baked one, over `slots_for` (`Run::seconds_left`);
in a level, the menu's share and slots.
Paused, the time line reads Paused and the prompt Resume. While a
converted level's import runs the map line adds what is imported: "Map 41
of 42: Guardian (importing Halo 3 lighting)", the label the source gives
(`ImportSource::label`).

**In a level.** Bare text in the bottom right, "Updating lighting 34%,
waiting for the menus",
shown for 4 s (fading over the last second) when a level starts and again
when a map finishes; never in a cutscene (a map finished during one shows
when it ends). When every BSP has ended, "Lighting updated" shows once,
in a level or on a plate on the main menu, then nothing
(`auto_rebake::Corner`).

**`lighting.state`'s `rebuild`.** `state`: `no_env`, `not_offered` (not the player's launch), `off`, `idle`,
`scanning` (`maps_read`, `maps_total`), `current`, `running`, `paused`,
`done` or `failed` (`error`); while it runs `bsps_done`, `bsps_total`,
`maps_done`, `maps_total`, the first BSP baking (`map`, `map_name`, `bsp`,
`share`, `bsp_percent`), `baking` (every one: `map`, `bsp`, `share`,
`bsp_percent`, `import`), `percent`, `seconds_left`, `queued` and
`failed`; and `enabled`, `phase` and `why` (the card's reason).

Code: `crates/engine/level-light/src/auto_rebake.rs` (`order`, `Listed`,
`display_name`, `opted_in`, `plan`, `keeps`, `share_for`, `slots_for`, `Run`, `card`,
`Corner`), `crates/extensions/game-render/src/auto_rebake.rs` (the levels list, the scan, the thread
and `drive`, the draw, `LightingRebuild`), `crates/extensions/game-render/src/rebake_job.rs`
(`start_with`, `start_slot`, `Bake`, `Opts`), `crates/extensions/agent-proto/src/rebake.rs` (`offer_rebuild`), `crates/extensions/game-core/src/setting_defs.rs`
(`BACKGROUND_REBUILD`). Tests: `level_light::auto_rebake::tests`,
`game_render::rebake_job::tests`, `agent_proto::rebake::tests`.

## Where the sun is

| Datum | Where |
|---|---|
| Direction | `sky ` `lights[i].yaw` and `.pitch`, radians (**E** `0x0003eec0`, `0x000d1a30`; [lighting.md](../../../formats/tags/lighting.md), "Atmosphere groups") |
| Colour, power | `lights[i].parameters[0].color`, `.power` (**V**, `crates/formats/tag-defs-data/defs/sky_.txt`) |
| Disc size | `parameters[0].cutoff_angle`, 2 to 20 degrees (**V**); that it is the disc is **S**, so the bake's radius is a recipe field |
| Which sky lights a surface | its cluster's lighting sky (**E**, 0x00130f60, `solver::scene::lighting_sky`): the cluster's first sky field (`6c`) when set, else its drawn sky (`6e`) when that sky's flag 16 is clear, else the BSP's own sky when its permission bit is set ([structure-bsp.md](../../../formats/tags/structure-bsp.md)). The receivers, the transport, the fit and the census all read it through `solver::bsp_sky_lights`; the camera's draw-sky fallback (0x0014b360) is a different selector. 00a_introduction BSP 0 lights by sky 6 where it draws sky 2 |
| How many | 71 lights over 91 skies; 22 skies have none (**V**) |
| Scenario lights | `scnr` `light_fixtures`, each naming a `ligh` through `light_fixture_palette`: 428 placements, all local lights (**V**, [effects.md](../../../formats/tags/effects.md)) |
| A baked copy | `level_packs::relight::Sun::direction` in a sun split's manifest, `level_packs::lightmap_bundle::Sun::direction` in a bundle's (**Code**). The arm's block carries the bundle's (`LightmapArmBlock::d`) as the frame the sun layer was stored in; the sun drawn is the live one (`sun_live`, `render.sun`), which the cascades and, under Dynamic, the facing follow ([live-sun-facing.md](live-sun-facing.md)) |

The sun is the sky tag's light. No scenario light is the sun.

## Edits are patches

| Edit | Patch | Scope | Reaches the game |
|---|---|---|---|
| Sun direction | `set` on `sky :<path>`: `lights[i].yaw`, `.pitch` | this level by default; the strip names the other maps that hold the sky | live |
| Sun colour, power | `set`: `lights[i].parameters[0].color`, `.power` | the same | live; no ray is traced, the sun's `k` and its bounce scale |
| Add or remove a sun | `block` on the sky's `lights` | the same | reload |
| Move a light | `set` on `scnr`: `light_fixtures[i].position`, which `world.move` writes | the level, fixed | live |
| Rotate a light | `set` on the fixture's rotation, a field `defs/scnr.txt` does not name yet | the level, fixed | live |
| Add or remove a light | `block` on `light_fixtures`, and on `light_fixture_palette` for a definition the level lacks | the level, fixed | next tick (`world.placement.edit`) |
| Colour, intensity, radius, cone | `set` on `ligh:<path>`: `diffuse_colour_lower`, `diffuse_colour_upper`, `brightness`, `radius`, the cone fields | this level by default. **Make unique** is a `new` `ligh` `like` the original, and the fixture's palette entry set to it | live |
| A light only the bake sees | the same fixture with `placement_flags.not_automatically` set: the game creates no light, the bake reads it (**S**) | the level, fixed | re-bake |
| Bake settings | the recipe, written with `package.item.set` | the item's maps | re-bake |

Every edit goes to the write target through `patches.add`
([tag-workspace.md](../../../tools/workspace/tag-workspace.md), "Patches").
A light the game draws per pixel puts only its bounce in the bundle, as
live-gi.md rules, so nothing is counted twice. A baked fixture puts its
direct light in `ambient` too.

## Live preview and the progressive re-bake

```mermaid
sequenceDiagram
  participant S as Studio
  participant P as package
  participant G as game
  S->>P: patch, autosaved
  S->>G: live write (edit.batch, world.placement.edit)
  Note over G: the scene carries the new sky light and lights
  Note over G: Dynamic: direct light and cascades, next frame
  G->>G: state hash differs: Drag tier, every frame of the drag
  G->>G: Settle at the pause, Standard on release
  S->>S: Final on Bake, written to the cache
  G->>G: takes the Final bundle when its hash matches
```

The bake runs where the picture is drawn. The game holds the level, a GPU
and the same crate, so Studio sends the edit and no pixels. This is also
how a player's game follows a package: stale, then re-baked.

| Lighting | Direct sun | Its shadow | Local lights | Bounce |
|---|---|---|---|---|
| Dynamic | the scene's sky light, next frame | cascades, next frame | the game's own passes, next tick | Drag tier in one or two frames, then the tiers |
| Retail, Vibey | the sun layer from the Drag tier, one or two frames | Drag's 4 rays at half density, sharp at Settle | the game's own passes, next tick | the same |

- **An edit restarts at Drag.** Each tier replaces the last tier's layers
  through `GpuWorld::rewrite_page`'s path; a tier in flight is dropped.
- **A colour or intensity edit traces nothing**: the surfel solve is
  linear in each source, and `k` is a uniform.
- **Final is never run by a drag.** It runs on Bake, in the CLI, or
  after 30 s without an edit when the owner turns that on.
- **Budget.** In a level the bake takes at most 2 ms of GPU a frame
  (4 ms while Studio is driving a drag); `render.stats` reports it.
- **With live-gi.md's runtime** (G4 on), its solve is Dynamic's bounce
  every tick, and this bundle is its baseline and its Retail form.

## Studio

```
+------------------------------------------+------------------------------------+
| WORLD (o) Game ( ) Draft                 | [L] LEVEL zanzibar  bsp 0          |
|  view: Lit | Lightmap | Ambient | Sun |  | Playtest Cinematics Scripts Live   |
|        Vectors | Density | Noise | Stale | [Lighting]                         |
|                                          | ---------------------------------- |
|      sun gizmo: an arc on the sky,       | BAKE  Standard 1.9 s  hash 4be2    |
|      drag to turn; fixtures as icons     |   state: stale (sun moved)         |
|      with radius and cone handles        |   [Bake Final] [Bake all] [Retail] |
|                                          | SUN   sky 0, light 0   EDITS GO TO |
|  [ retail | ours ] compare slider        |   Heading 214.0  Pitch 38.5        |
+------------------------------------------+   Colour [####]  Power 1.20        |
| OUTLINE                                  |   Disc 0.27 deg                    |
| v Suns       1                           | LOOK  Density [2x]  Sky 1.00       |
| v Lights     9   (3 baked)               |   Fill 1.00   Calibrate [retail]   |
| v Crates    12                           | CHECKS  seams 0  leaks 0  noise ok |
+------------------------------------------+------------------------------------+
```

The Lighting lens is a level lens, in the Bench at Here
([frame.md](../../../apps/studio/frame.md)), beside Playtest and Live. A
picked light is a placement like any other: a hop to its inspector.

| Part | Does |
|---|---|
| Outline | **Suns** (each sky light the BSP's clusters name) and **Lights** (fixtures, the baked ones marked) |
| World | the sun's arc and the fixtures' handles, on the Game or the Draft source; a drag ends in the patch its field edit writes |
| Views | Lit, Lightmap alone, each layer, texel density, noise, stale texels, and retail against ours under a slider |
| Inspector of a light | position, rotation, colour, intensity, radius, cone; **Live or Baked**; the `ligh` chip with its reach; **Make unique** |
| Lens | the bake's state and tier, the sun rows, the recipe's look fields, the checks |
| Edit strip | the sky tag's scope in the warning colour when the patch is level-scoped and other maps hold the sky |

## Interfaces

Studio's socket ([agent-api.md](../../../apps/studio/agent-api/agent-api.md)).
A light moves with `world.move`; its fields are `patches.add`.

| Method | Access | Params | Result |
|---|---|---|---|
| `lighting.get` | read | `{map, bsp?}` | per BSP: `state` (`retail`, `stale`, `baking`, `baked`) with why, `hash`, `tier`, progress, noise, seconds, bytes; the suns, lights and fill, each with its patches |
| `lighting.sun.set` | act | `{map, sky, light, direction? \| yaw?, pitch?, colour?, power?}` | the `set` patch, its scope and `live` |
| `lighting.light.add`, `.remove` | act | `{map, like \| definition, position, rotation?, baked?}`, `{address}` | the `block` patch and the placement's address |
| `lighting.bake` | act | `{map, bsp?, tier, wait?}` | `{job}`, or the finished state with `wait` |
| `lighting.status` | read | `{job?}` | tier, pass, rays, seconds, noise |
| `lighting.render` | read | `{map, bsp, view, camera?, out}` | a PNG of a layer's pages, or of the level from a camera in one of the World's views |
| `lighting.compare` | read | `{map, bsp, against: "retail" \| hash}` | per cluster: luminance and colour error; seam, leak and noisy texel counts |

`check.run` gains the lighting rules: a stale BSP, a seam, a leak, a noisy
or clipped texel, a bundle over its memory budget.

The game ([agent-api.md](../../../extensions/agent/agent-api.md)):

| Method | Access | Params | Result |
|---|---|---|---|
| `lighting.state` | read | none | per loaded BSP: `source` (`bundle`, `stale`, `retail`) with `why`, `hash` (or `hash_error`), the drawn bundle's `bundle_hash`, `tier`, `path` and `bytes`, the `recipe`, `bake_command` for a BSP that is not `bundle`, and `installed` and `refused` (whether the world bound the bundle); `drawn`, the last walk's world draws of lightmapped parts by source; `rebake`, whether `lighting.rebake` can bake beside this game (`ok`, `why`, `restart`) and its bake's `state`, `bsp`, `phase`, `percent`, `bsp_seconds_left`, `log_tail` and `error`. The game has no `lighting.bake`: its process never bakes |
| `lighting.rebake` | act | `{all?, bsp?, difficulty?, restart?}` | bakes beside the running game and swaps the bundle in ([Rebake from the game](#rebake-from-the-game)); answers `{closing: false, started: true, map, bsps, commands}`. Refused `BUSY` while a bake runs, with the commands when the game was not started by `h2`, and when no BSP needs a bake (`all: true` bakes current ones too). `restart: true`: hands the bake to `h2 play` and closes the window |
| `lighting.rebake.cancel` | act | none | stops the running bake; its BSPs go back to what they drew |
| `lighting.rebuild` | act | `{pause?}` | pauses (`true`) or resumes (`false`) the rebuild at launch; answers `lighting.state`'s `rebuild` ([Rebuild at launch](#rebuild-at-launch)); refused `UNAVAILABLE` when no rebuild runs |
| `render.capture`, `render.compare` | read | `options: {lighting, lightmaps}` | one sealed scene under each arm |

- **The row.** No row of its own: the Lighting row picks the set
  (Retail: retail's; Evolved and Dynamic: Rebaked; the player setting
  starts Retail until ours match retail up close, and a host with no
  settings runs Retail). `RenderOptions::lightmaps` is the knob it sets;
  `render.param lightmap.source` forces either set live. `Apply::Live`:
  both sets of groups are resident, and the switch is a binding
  (`native_render::options::lightmaps_rebaked`).
- **FrameScene.** The view's sky light (direction, colour, power) beside
  the sky index dynamic-lighting.md adds. The row and the bundle are
  parameters of the render thread, so the scene's hash does not know them.
- **Loaders.** `level_light::relight::level_bake` loads the bundle at BSP load,
  by the state hash.

## Rules and limits

- The map's bytes do not change: the retail lightmap stays in the map and
  the simulation reads what it always read.
- A bundle is refused, by name, on a checksum, digest, size or layer
  mismatch, and the BSP draws the next entry of "Install".
- No pixels in Git or in a package: recipes and patches travel, bundles
  and transport caches do not.
- Geometry lit per vertex stays per vertex: a colour, one vector and `V`
  per vertex, with no shadow detail inside a triangle.
- Moving geometry is outside the bake: doors, vehicles and bodies neither
  block nor reflect baked light.
- The sky's painted sun, the fog and the lens flare's tag follow the
  authored sun. A moved sun parts from the painted one.
- The bake's working buffers are about 180 MB at Final at the cap; a GPU
  with less runs it in tiles.
- A Halo 1 map converted by `h1-convert` has colour pages (palette `-1`, read direct
  by cli `solver/input.rs`) and no fitted sources; it bakes with `calibrate: none`.

## Slices

| | Slice | Proof |
|---|---|---|
| 1 | **Rays** (built, `h2 lighting rays`; the rate not yet measured). The `light-bake` crate from `gi/`'s core; the BVH in storage buffers; the compute tracer with alpha tests; a bench verb | The same million rays on invented rooms hit what `Bvh::closest` hits. The M1 Max's ray rate in `notes/`. Go at 50 M rays a second or more |
| 2 | **The bake.** Receivers by raster, the sun layer, paths with transport tails, SH, the noise bar, denoise, seams, mips, the bundle; the tiers; the CLI verb | Invented rooms: a closed white box's irradiance within 1% of the closed form; a penumbra as wide as the disc; the GPU within 3% of `light_bake::solve`. Time per tier on three owner BSPs in `notes/` |
| 3 | **The game reads it** (partly built: the loader and its order, the arm under Retail, Vibey and Dynamic, the bump normal per pass, the object query, the Lightmaps row; `shaders` `tests/lightmap_arm.rs`, `game::relight::tests`, `engine::sim_lightmap::sample::tests`). The loader and its order, the layer-3 arm under Retail, Vibey and Dynamic, the bump normal per pass, vertex streams, the object query, the Lightmaps row | GPU tests on an invented wall, occluder and bump: the draw equals the layers' sum; Dynamic with `S = V` equals Retail; a refused bundle draws retail, named once. `render.capture` pairs on three levels; `sim.hashes` equal across the row |
| 4 | **The item and the record** (built). `Kind::Lightmap`, the recipe, the state hash, the cache, `content/lighting`, and `lighting.state` with the bake command a stale or retail BSP names | Workspace tests: an item scoped to one map reaches only it, a patched sky changes the hash (`content` `lightmap_recipe::tests`); a `.h2pkg` carries the recipe and refuses a bundle (`studio` `an_archive_carries_the_lightmap_recipe_and_refuses_a_bundle`); a stale bundle is taken as stale (`game::relight::tests`); `lighting.state` reports each source and the bake command of a stale or retail BSP, and the game-side module holds no baker (`game::lightmap_state::tests`). A second data root baking to the same hash is not tested: it needs a disc |
| 5 | **Edits as patches.** `lighting.sun.set`, light add and remove, baked fixtures, the Outline rows, the gizmos, the inspector | Socket tests: each edit's patch (op, tag, `from`, scope); undo removes it; a sky held by two maps is patched for the level and the other map is not stale |
| 6 | **The live re-bake.** The stale check, Drag, Settle and Standard in the game and in Studio under the budget, Dynamic's sun from the scene | Invented: Drag's sun layer within a bar of Standard's. Game: after `lighting.sun.set`, `render.capture` shows the moved shadow next frame in Dynamic and within three in Retail; `render.stats` holds the budget; `h2 lab` frame time through a drag |
| 7 | **The Lighting lens.** The lens, the views, the slider, `lighting.render`, `lighting.compare`, the `check.run` rules | `headless::frame_shots` of the lens; `check.run` names a stale BSP, a seam and a leak on an invented level |
| 8 | **The default look.** All 78 BSPs at Final, sheets against retail, the default recipe tuned, the tuned maps' items | `notes/`: per BSP the time, bytes, error against retail and explained share. The owner signs the sheets. `h2 lab`: frame time and memory with the row at each value |

## Risks and decisions

Risks, largest first:

1. **The disc's sources do not explain the retail light** (live-gi.md's
   first risk, unrun). Then the fill carries most of a room, the new look
   there is a sharper sun and better bumps, and a moved sun leaves the
   fill where it was.
2. **The ray rate is under the estimate.** Every time scales with it; at a
   quarter, Standard is 9 s and Drag needs a quarter density.
3. **The bake and a game share one GPU.** The budget protects the frame
   and slows the bake; a VR session gives it nothing.
4. **The layer-3 arm does not fit every pass.** Where the vector is not a
   replaceable dot, that material keeps flat-normal light.
5. **Memory.** 53 MB a BSP at 2x against under 1 MB; block compression
   (BC6H on macOS, ASTC elsewhere) is the answer if it shows.
6. **Retail's charts set where texels go**, and under half the atlas is
   used (**P**, Chen; 8.6 to 24.1% on four disc BSPs). The bake repacks
   them per page at a target density ("Repacked charts"), which leaves
   three risks. A page's charts stay on that page, so a dense page gains
   little. Charts joined by their rectangles may join a whole page into
   one, which then scales whole. A 2 by 2 fragment quad that spans two
   charts takes its mip from both, which may blur a chart's edge at a
   distance. None is measured: the census after a bake gives the first
   two, `render.capture` the third.
7. **Objects** are lit from one sample under them, as retail's are, so a
   character in a doorway takes the light of the floor it stands on.

| Decision for the owner | Options | Pick |
|---|---|---|
| Layout | layers on the retail charts; colour pages written into the map's own lightmap; quadratic SH | layers on the retail charts |
| Default look | fitted to retail with the fill; authored values alone | fitted, with the fill |
| Default density | 1x; 2x; 4x | 2x |
| Chart density | pages scaled whole; charts redrawn at a target texels a metre and repacked on their page; re-unwrapped charts | repacked on their page, the target filling the pages ("Repacked charts") |
| What travels | the recipe, each machine bakes; bundles too | the recipe |
| The player's choice | a Lightmaps row; the package's box alone | the Lighting row's Evolved and Dynamic; Retail by default until ours match retail up close |
| A player's first bake | Standard in the load (about 2 s), Final from the queue; Final before play | `h2 lighting lightmaps` from a terminal or `lighting.rebake` beside the game: the game's process never bakes |
| Per-vertex geometry | stays per vertex; new charts for it | stays, with new charts an open follow-up |
| Final after an idle edit | off; on after 30 s | off |
| Objects | one sample under them, as retail; SH probes, turned back into retail's ambient and two stand-in lights | the sample; probes after the bake meets the retail bar |
| Quest | SH at retail page size (scale 1); retail pages | SH at scale 1 |
| Turning the live sun | the sun's facing lit live per texel from the stored normal, `max(0, dot(sun, n))`; the authored sun's facing baked into a direct page | lit live: the bake stores no sun term, so a wall the sun turns onto lights up |

## Not verified

- Every time and size on this page. Nothing is measured.
- That a compute BVH tracer reaches the planning rate on an M1 Max.
- How many of the disc's pass families take the bump (the compile's log line on a run), and that each one's dot is the stream `30` vector's and not another vector the vertex program mixes into the same interpolant.
- That the game reads a sky light's yaw, pitch, colour and power each
  frame, so a live `set` moves the flare and the objects' sun.
- That `not_automatically` on a fixture stops the game creating its
  light, and where a fixture's rotation is.
- Whether `placement::BLOCKS` covers light fixtures for
  `world.placement.edit`.
- That the object lighting query can read a float page of another size.
- The fit and the fill on the owner's disc (live-gi.md, "The checkpoint").
- What the Draft source draws of a bundle.
- That an unpatched loaded map's light state reads as the disc's, so the CLI's bundle matches in the game.
- That the scenario offsets `tags::bake_lights` reads (skies `+0x8`, light fixtures `+0xe8`, palette `+0xf0`) hold on every disc map.

## Sources

Read 2026-12-04, all public. Nothing was copied and no leaked file was
opened. The editing kits were read about, not used.

- Hao Chen, "Lighting and Material of Halo 3", GDC 2008 slides (the
  Halo 2 slide, parameterisation, the farm, object lighting):
  <https://www.froyok.fr/blog/2024-01-breakdown-syndicate/resources/presentations/GDC_LightingMaterial_Halo3.pdf>
- Hao Chen and Xinguo Liu, "Lighting and Material of Halo 3", SIGGRAPH
  2008 course notes, section 1.3:
  <https://advances.realtimerendering.com/s2008/SIGGRAPH-Lighting%20of%20Halo%203.pdf>
- Yaohua Hu, "Lightmap Compression in Halo 3", GDC 2008, through a slide
  transcript: <https://www.slideserve.com/cutler/lightmap-compression-in-halo-3>
- c20, the Halo 2 Tool page (the `lightmaps` quality table and the farm):
  <https://c20.reclaimers.net/h2/tools/h2-ek/h2-tool/>
- c20, Halo 2 materials: <https://c20.reclaimers.net/h2/source-data/h2-materials>
- c20, Halo 2 level guide, additional info (instance lighting policy):
  <https://reclaimers.net/h2/guides/map-making/level-creation/blender-level-modeling/blender-level-creation-additional-info/>
- Microsoft Learn, "Halo 3 Lightmap Quality Settings":
  <https://learn.microsoft.com/en-us/halo-master-chief-collection/h3/art/lightmap/qualitysettings>
- The ray-rate basis and the M1 Max ratio: dynamic-lighting.md, "Sources".

## Related

[dynamic-lighting.md](dynamic-lighting.md), [live-gi.md](live-gi.md),
[vibey-lighting.md](vibey-lighting.md), [relighting-review.md](relighting-review.md),
[native-lights.md](native-lights.md), [native-world.md](../world/native-world.md),
[graphics-options.md](../post/graphics-options.md),
[lighting.md](../../../formats/tags/lighting.md),
[frame.md](../../../apps/studio/frame.md),
[realtime-edits.md](../../../apps/studio/realtime-edits.md),
[tag-workspace.md](../../../tools/workspace/tag-workspace.md),
[modeling-targets.md](../../../tools/mesh-edit/modeling-targets.md).
