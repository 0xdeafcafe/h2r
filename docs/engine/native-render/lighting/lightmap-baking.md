# Lightmap charts and GPU bake stages

Status: Built for custom maps. Studio submits the job and the baker writes the pages of a local bundle.
Code: `crates/tools/light-bake/src/bsp.rs`, `crates/apps/cmd-live/src/lighting/gi/lightmaps.rs`.
Switch: [Switches](../../../runtime/switches.md).

[Back to GPU lightmaps: a bake of our own, and lights you can edit](gpu-lightmaps.md)

## Repacked charts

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

The readers keep the disc's `1f` coordinates and remap them:

| Reader | How |
|---|---|
| The arm | `xps_lm_packed` in `shaders::psh` reads the page's chart remap at `LIGHTMAP_REMAP_BINDING` (27, an `R32Uint` texture: a header, an entry `[kx, ky, ox, oy]` a chart with the identity first, then each retail texel's entry, empty texels taking a chart within 2 texels; `packed::remap_texels`, uploaded by `bundle_world::upload_remap`). Every bundle layer, the live ambient and the live normals are read at `uv * k + o`; the retail page, the bump and every other stage at `uv` |
| The object query and Dynamic's CPU light | `Bundle::page_uv` (`level_light::relight::ObjectLight`) |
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
  BSP's `transport.h2gi`. Both files stay out of Git and packages.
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

## The bake

| Step | On | Does | Rays at the cap, 1x |
|---|---|---|---:|
| 1 Scene | CPU, once per BSP | triangles, materials and the BVH (`light_bake::bvh`), flattened into storage buffers (`flat::Scene`); base maps, alpha and glow in one atlas | |
| 2 Receivers (built, `receivers.rs`) | GPU raster, then a CPU pass | each page drawn in lightmap space in two passes: position, the smooth normal (the triangle's vertex normals interpolated, so a rock cut into flat triangles bakes without facets; `receivers::smooth_normal`), the flat normal rays lift along, tangent frame, triangle and chart per texel. Then `receivers::resolve` makes them leak-free: an uncovered texel that a triangle overlaps takes a receiver at the triangle's nearest point (`edge_receivers`), so a chart's edge texels are sampled, not filled; and each covered texel's 16 footprint positions are stored: a 4 by 4 cell centre inside the texel's triangle is that point, one outside moves to the triangle of the same chart that covers its UV or else to the nearest point of its own, and a segment from the texel's centre to it that meets geometry ends at the hit, so no point sits behind a wall or inside the solid a chart runs under (lighting-tiers.md, "No leaks, no seams"). `receivers::FOOTPRINT_REACH` bounds an unresolved page's footprint, for triangles with almost no UV area for their size in the world. In a bake the edge receivers run as each page is drawn and the traced steps run over a whole page group at once (`receivers::resolve_traced`), and the pages are kept in the receivers' cache ("The receivers' cache") | |
| 3 Transport (built, `transport.rs`) | GPU, once per BSP | live-gi.md's surfels, receivers and links, traced by the compute tracer with the CPU's ray set; a material whose cutout varies is traced with its grid on the device, the alpha test in the trace as in the paths (live-gi.md, "Transport, offline"). A receiver's and a surfel's rays leave their facet, a texel receiver's its 16 footprint points, and a direction below the facet is dropped and redrawn on the CPU before the batch goes to the device, so the device traces the same 256 a point; each receiver finds its facet with one short ray on the device first (live-gi.md, "Normals") | 170 M, and one a receiver |
| 4 Sun (built, `sun.rs`) | compute | `sun.xyz` from the frame; `V` from rays over the footprint and the sun's disc, lifted along the flat normal, from the footprint point on the triangle when the ray is above the triangle's plane (`receivers::facet_point`). A ray below the smooth normal's plane is blocked; one between that plane and the triangle's is void, and so is one whose first hit is a back face nearer than a texel (it started inside a solid): void rays are left out of `V`, and a texel over half of whose rays are void takes its chart neighbours' `V` (`sun::fill_void`). A ray between the two planes from a footprint point on the smooth surface above a convex facet is traced, not void (lighting-tiers.md, "Smooth normals"). A group's covered texels are listed once and their rays made a batch ahead of the device: a batch is a run of whole texels that cannot pass `gpu::BATCH` rays (`sun::BATCH_RAYS`), its rays made on every core in texel order (`sun::make_rays`, runs of `MAKE_RUN` texels) while the batch before traces, one batch in flight under the tracer's turn (`Tracer::submit_grouped` and `collect`, as the transport's gathers do), the batch's texels saying whose hits are whose, so no ray carries an owner; where the bake is not paced, the paths' inputs (`PathTracer::prepare`) are made on a thread beside them | 1 (draft), 16, 64 a texel |
| 5 Paths (built: `gpu_paths.rs` on the GPU, `paths.rs` on the CPU) | one sample a texel a pass | a cosine ray about the smooth normal from a footprint point on the triangle (`receivers::facet_point`), lifted along the flat normal, mirrored in front of the triangle's plane where it would leave behind it (`paths::above`); at each of two hits, a ray to each sun (a point of the disc) and one chosen placed light, the material's albedo and glow (a per-material table for now); a bounce; then the surfel solve's radiance at the third hit (`Tail`) or the sky ends the path. The sun's direct light at the texel is not added: the arm lights it live. The GPU's paths light a placed light's bounce without its gel, with one line naming how many have one. On the GPU a wavefront around the tracer ([gpu-paths.md](gpu-paths.md)); the CPU's `paths::bake_page` is its oracle and the fallback | 7 a sample |
| 5b Placed lights (built, `placed.rs`) | CPU, per page, after its paths | each covered texel takes the direct light of every placed light whose reach meets the page: the mean over its 16 footprint points of the light's strength times its share (facing the smooth normal, the sphere's linear falloff or the frustum's fade and gel, and a shadow ray from the point lifted along the flat normal). Exact, not sampled, so every tier bakes the same value; it adds to `ambient` and its gradient `E l / max(l.z, COSINE_FLOOR)` to the vectors. Retail's lightmapper baked these lights into the page and nothing draws them live, so without it a room lit only by fixtures (Coagulation's bases) took their light only after three bounces ([notes/2026-12-07-coagulation-interiors-dark.md](../notes/2026-12-07-coagulation-interiors-dark.md)) | at most 16 a texel a light in reach |
| 6 Accumulate (built, `accumulate.rs`; `gpu_sums.rs` on the device) | f32: on the device at a fixed sample count, on the CPU under the noise bar | per texel and channel, `ambient` (pi times the mean radiance) and the gradient over it in the tangent frame, stored over `SH_SCALE`. The bake takes the L2 SH of the radiance over the upper hemisphere (each sample weighted `pi Y_k(w) / max(w.z, FLOOR)`), convolves it with the clamped cosine and projects the irradiance by least squares onto `e0 + g . n` over the hemisphere (`accumulate::projector`). The projection is linear, so a texel sums only what it reads, 19 floats in 76 bytes on the CPU (`Sums`) and on the device (`SUMS_ROW`, `gpu_sums.wgsl`) alike, which `bsp::group_bytes` counts as one: the radiance, each channel's gradient `g`, four luminance coefficients (`c0`, `c20`, `c2yz`, `c2xz`) that with the luminance's `g` rebuild its bands, and the variance's `m2`. Where the luminance's irradiance is negative somewhere on the hemisphere, one Sloan window `1 / (1 + lambda l^2 (l + 1)^2)`, the smallest `lambda` that leaves none negative, scales every channel's `g` (`accumulate::window_and_anchor`); the fit is scaled to the exact `ambient` by the luminance's ratio, so a colour's gradient follows the luminance's window and anchor. The luminance's variance and standard error, and `done` when it is under the bar. `BakedPage` holds `ambient`, `sh`, `sun` and the variance as the bundle's writers take them | |
| 6b Denoise (built, `denoise.rs`; `gpu_sums.wgsl` on the device) | after the paths, before the placed lights | an edge-stopping à-trous filter within a chart, as Frostbite's preview runs it: 4 passes of a 5 by 5 B3-spline kernel, taps 1, 2, 4 and 8 texels apart, each tap stopped by its chart, the smooth normals' cosine to the 16th, its distance off the texel's plane, a world distance past twice the expected (a chart torn in the world), and its luminance against the larger of the two texels' standard errors (4 of them), each texel's variance first pooled over its 3 by 3 chart neighbours (`denoise::prefilter`, as SVGF does), so a texel that missed a rare bright path does not refuse the neighbour that found it and leave it a round blotch. It filters `ambient` and each channel's gradient, so the vectors are the filtered gradient over the filtered `ambient`. A buried texel gives and takes nothing. The placed lights' exact direct light is added after it, unfiltered | |
| 7 Finish (built, `finish.rs`, on the CPU) | per page beside its group's shade: on one thread beside the next group's steps, on every core for the last group (`bsp::finish_workers`, [gpu-paths.md](gpu-paths.md#memory-profiles)) | the denoiser where the layers come unfiltered (`finish::Options::denoise`, for callers outside the bake); fill a texel with over half of its rays on back faces (the rest leave such rays out of their mean) from its valid neighbours in the chart, and a gutter of 4 texels around each chart; stitch each UV seam's two sides (`ambient` and each sun's `V`) to their mean at points along it (`receivers::seams`), and, once every page is finished, the seams between pages the same way over the finished pages (`receivers::cross_seams`, `finish::stitch_pages`, which makes the mips of a page it changed again from its mip 0); box mips over the texels that hold data, each mip with a gutter of its own from the same fill, the chain ending where a page's shorter edge is 8 texels (`finish::MIP_FLOOR`); encode `rgb9e5` and `snorm8`. Sampling on where a texel is over the noise bar is the path loop's `done` | |

The sun's own steps are timed into the `phases` output's `sun phases`
line (`sun::Times`, summed over a bake's suns): the texels' rays made on
the cores, the batches submitted, the waits for the device, the hits
counted and the fill. Where a group's head steps' time went, and what to
read in the line, is in
[notes/2026-12-09-bake-heads.md](../notes/2026-12-09-bake-heads.md).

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
lightmaps verb calls it on a thread beside the first transport trace; the bake then reads the cache and resolves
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
then the whole BSP bakes with the reason printed. The manifest names the pages
it took (`carried`): they hold the light of the earlier state, and a whole
bake never keeps such a bundle in its place.

The shade layers' gutter texels (page texels no triangle covers) are
rewritten after the pages are stitched as the soft texel of the finished `V`
there (`shade::rewrite_gutter`), for each page baked, so shade and `V` agree
across a chart border. The shade budget
(`settle_shades`) is settled over the pages baked, so a carried page keeps its
densities and a baked one takes the budget alone. Nothing here says which pages
an edit reaches: that is the area to page table
([light-bake-background.md](../../../apps/studio/light-bake-background.md)).

### Page progress

With `--page-progress`, `h2 lighting lightmaps` writes one line to stdout for
each finished atlas page. Studio reads this alongside the timed progress lines.

```text
lightmaps: page BSP TIER INDEX DONE TOTAL [WIDTH HEIGHT HEX]
```

`BSP` and `INDEX` start at zero. `DONE` counts finished pages from one and
`TOTAL` counts pages being baked, excluding any carried over. Both counts
start afresh for each BSP and each pass of a progressive bake. A kept BSP
emits no pages.

The last line of each group includes a preview up to 16 by 16 texels,
sampled from the page's ambient mip before stitching between pages. `HEX`
holds one eight-digit RGB9E5 word per texel in row order, without separators.
These lines report pages as they finish. Publication of the bundle still
depends on the final stitching and write succeeding.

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
tests four children.

The walk sorts the hit children by entry distance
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
| The first open of a BSP | a cached transport trace and a CPU solve using the current source strengths |
| Final on the largest BSPs, or at 4x | 15 to 35 s, and four times that at 4x |
| A game drawing on the same Mac | the bake takes a budget of GPU time a frame (2 ms in a level): Standard in about 20 s, Final in minutes. Menus and loads give it the whole GPU |
| A base M3 | 2.3 times every time above; Drag drops to 1 sun ray |
| A geometry edit | the BVH, receivers and transport of that BSP again: seconds, not frames |
| A new sun (a `block` on the sky's lights) | a map reload |
