# Lighting tiers: what Retail, Vibey and Dynamic draw next (Vibey is a design tier with no Lighting value)

Status: Design. Slice 1, leak-free receivers, is built and has tests written but not yet run, nor a lab bake: the rows of "No leaks, no seams" but the hard rays' (slice 2), and the receivers' smooth normals ("Smooth normals"), in `receivers.rs`, `sun.rs`, `paths.rs`, `gpu_paths.rs` and `finish.rs`. Slice 2, the shade layer baked, is built with its tests written but not yet run, nor a lab bake: "The bake's steps", "Density per page" and the shade layer's crop in `shade.rs` and `bsp.rs`, bundle version 3 in `lightmap_bundle.rs`. Row 10's first piece, the live sun's bounce ([live-bounce.md](live-bounce.md)), is built with tests written but not yet run. `BAKE_VERSION` is 19 (7: a texel's sky looked up off its surface; 8: a texel above the play space takes the main sky, [gpu-paths.md](gpu-paths.md); 9: the live bounce file beside each bundle; 10: the bake draws the fit's fill, [gpu-lightmaps.md](gpu-lightmaps.md), "Units"; 11: the live bounce's taps cross facing cells; 12: the placed lights bake at their fitted strengths, at the paths' hits and directly at each texel, [gpu-lightmaps.md](gpu-lightmaps.md), "The bake", step 5b; 13: each texel gathers over its own receiver's links, [live-bounce.md](live-bounce.md), "Gathers"; 14: texel validity, pushed centres, the scale-relative bias, smooth-surface ray origins and the seam stitch, "No leaks, no seams" and "Smooth normals"; 15: the live file carries each texel's and surfel's sky visibility, the lamps and the cluster keys for Bright Dynamic, [dynamic-live-gi.md](dynamic-live-gi.md); 16: a surfel takes the smoothed shading normal of the facets under it, so a faceted cliff bounces as one smooth surface, [live-bounce.md](live-bounce.md), "Gathers"; and palettised cutouts read through the scene palette, masks sampled at their image's texels, and a card's back face lit rather than a leak, [bake-cutouts.md](bake-cutouts.md); and water is no surface a ray meets and the live file carries its patches and taps, [live-bounce.md](live-bounce.md), "Water"; 17: a placed light definition fits one strength in its `ligh` tag's colour and a glow one strength on its emission, [fit-tints.md](fit-tints.md); 18: a hard ray that faces the sun by the smooth normal but not the facet leaves the smooth surface, and the transport's rays leave it too, a below-facet direction dropped, not mirrored, and the surfels keyed and placed on it, "Smooth normals"; 19: Standard's 64 samples are filtered by the chart-aware à-trous denoiser, [gpu-lightmaps.md](gpu-lightmaps.md)). The other slices are not built.
Code: `crates/tools/light-bake/src/` (`receivers.rs`, `sun.rs`, `shade.rs`, `finish.rs`, `bsp.rs`), `crates/formats/level-packs/src/lightmap_bundle.rs` (and `lightmap_bundle/irradiance.rs`, the arm's shade on the CPU), `crates/formats/level-packs/src/lightmap_recipe.rs`, `crates/formats/shaders/src/psh/wgsl.rs` (`lightmap_arm`, `xps_sun_lit`, `LightmapArmBlock`), `crates/engine/native-render/src/` (`bundle_world.rs`, `sun_world.rs`, `contact_ao.rs`), `crates/extensions/game-render/src/lightmap_state.rs` and `crates/engine/level-light/src/lightmap_state.rs` (`expected_state`).
Switch: none of its own. The Lighting row ([graphics-options.md](../post/graphics-options.md), "Lighting"), listed in [switches.md](../../../runtime/switches.md), and the `lightmap.source` render param ("Internal knobs").

| Tier | Rows | Must read as | Gets its difference from |
|---|---|---|---|
| Retail | Lighting Retail with `lightmap.source` 2 (the row's Retail draws retail's lightmaps until ours match them up close) | Halo 2 as shipped, at a higher resolution | a `shade` layer: the sun's edge sharp at contact and soft with distance, no leaks, no seams |
| Vibey | none: the Lighting row has no such value (Retail, Dynamic) | the E3 2003 demo: hard, saturated, high contrast | look terms in the arm over the same bundle: a hard edge, deeper shade, coloured bounce, contact shade |
| Dynamic | Lighting Dynamic (our lightmaps) | Halo 2's art under a live sun | objects in the sun's shadow with a real penumbra, cloud shadows, probes on objects, bounce from live lights |

The three tiers draw one bundle a BSP. The bake grows one layer and three
channels, the arm grows a block of look terms, and Dynamic adds stages
around the sun. The rule that must hold: at the Retail tier each cluster's
mean luminance stays within 10% of the retail page
([gpu-lightmaps.md](gpu-lightmaps.md), "Quality targets"), and every tier
is render-only.

Evidence labels are those of [dynamic-lighting.md](dynamic-lighting.md)
("Evidence labels").

## Why the tiers look alike

The lab's comparison sheets of 05a and 08a show four near-equal frames.
Each cause below is read from the code or the bake logs.

| Cause | Evidence | Answered by |
|---|---|---|
| The world refused the bundle for parts that draw nothing, so every row drew the retail page while `lighting.state` said `bundle` | **Run**: lab job 0067, 05a BSP 0, `the bundle is refused (0 unread sections, 11 unowned page-lit parts, 0 unread pages)`; the world's pixels the same under Retail, Rebaked and Dynamic | the install refuses only an undecoded page ([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"); `lighting.state` gives `installed` and `drawn` |
| Parts at shader level 1 or 2 draw without the lighting arms | the layer-3 lane in flight | that lane |
| The lab's bundles are Standard: 1x density, fitted to retail | **Run**: lab job 0049, `tier standard` ([note](../notes/2026-12-06-bundle-sizes.md)); `Tier::density` gives Draft and Standard 1x | "The shade layer" |
| The sun's baked visibility is one filtered value a texel | **Code**: `accumulate::sun_layer` writes `V` in `sun.w`; the arm reads it with the page's sampler | "The shade layer" |
| Dynamic throws the baked visibility away | **Code**: `shade = select(lm_s.w, lit, xps_lm.p.y > 0.5)` in `psh/wgsl.rs`; by the owner's rule Dynamic reads no baked layer | "Dynamic": the cascades' soft lookup and casters in their own map |
| The sun lookup is the lesser of two 2 by 2 comparison sets, lit past the fade's end | **Code**: `xps_sun_lit` returns 1 when `w >= split.y` or the coordinates leave a map | slices 6 and 7 |
| Vibey changes object shadows and lights, nothing in layer 3 | **Code**: the arm's block has no look term (`LightmapArmBlock`: `k`, `p`) | "Vibey" |
| 05a is overcast, so the sun's `k` is small beside `ambient` | **S**: compare the manifest's `colour` with the pages' mean `ambient` (`lighting.state` gives the path) | slice 0 |

## Budget

Scaling whole pages does not fit. The bundles the lab baked hold 111 to 313
bytes a covered texel at 1x, since 76% to 91% of a BSP's texels are
under no triangle (**Run**: the census of 05a and 08a, [note](../notes/2026-12-06-lightmap-coverage.md);
bytes: [note](../notes/2026-12-06-bundle-sizes.md)). No page of the four
BSPs is over 51% covered.

| 05a BSP 0 (149 pages, 1.06 M covered texels) | Bytes on disc and on the GPU |
|---|---:|
| Standard, 1x (**Run**) | 118 MB |
| Every layer at 2x, the recipe's default for Final (**Estimate**: 4 times the page texels, [note](../notes/2026-12-06-lightmap-coverage.md)) | 470 MB |
| Every layer at 4x (**Estimate**: 16 times) | 1.9 GB |
| Base layers at 1x, `shade` at 4x on every page, no crop (**Estimate**) | 305 MB |
| Base cropped to twice the covered texels, `shade` at 4x on half the pages, cropped the same (**Estimate**, from the census's covered texels; the covered rectangles replace the 2x) | about 100 MB |

| Limit | Value | Where it binds |
|---|---|---|
| Bundle bytes a BSP, Mac | 192 MB (**Design**) | the density picker ("Density per page") |
| Bundle bytes a BSP, Quest | 48 MB (**Design**) | the same picker, with `shade` capped at 2x |
| A layer's edge | 4096 texels | the picker clamps a page's density to it |
| Bake footprint | 12 GiB, not raised ([lab-bakes.md](../../../apps/cli/lab-bakes.md)) | the transport sets the peak, 6.8 GB on 05a; this design adds under 200 MB |
| Working memory a page group | the memory profile's (`memory::Memory::group_bytes`): 384 MiB under `low` (`bsp::GROUP_BYTES`), 768 MiB under `balanced`, 2 GiB under `high`, two groups at once above `low` ([gpu-paths.md](gpu-paths.md#memory-profiles)) | the shade step runs a page at a time after its group's paths, a strip of rows at a time, in `bsp::group_bytes` as `shade::WORK_BYTES` (112 MiB) whatever the page's size; its layers, 2 bytes a shade texel a sun, are the bundle's |
| Bake time a BSP | the transport's, about 110 s on 05a BSP 0 | the new steps add under 5 s (**Estimate**, "The shade layer") |

In VR the Retail and Vibey tiers add one texture fetch a lit pixel and no
pass. Their cost there is memory, which the headset stream's Mac holds
under the Mac's limit.

## Retail: the shade layer

```mermaid
flowchart LR
  R[receivers, base density] --> F[footprint held inside the chart]
  F --> V[V: 64 rays over the sun's disc]
  F --> H[hard rays at shade density, hit distance kept]
  H --> B[bisect each flip to 1/16 texel]
  B --> D[distance to the edge, d]
  H --> P[penumbra from blocker distance, p]
  V --> E[soft texels: d from V, p at the spread]
  D --> S[(shade layer: d, p)]
  P --> S
  E --> S
  S --> A[layer-3 arm: smoothstep]
```

A lightmap texel cannot hold a sharp edge, so the sun's shade is stored as
a distance to the edge and a width, and the arm rebuilds the edge at the
screen's resolution. `ambient`, the vectors and `sun.xyz` hold only smooth
light once the sun is out of them, and stay at 1x.

| Layer, per page | Format | Density | Holds |
|---|---|---|---|
| `ambient`, `red`, `green`, `blue`, `sun n` | as [gpu-lightmaps.md](gpu-lightmaps.md), "The layout" | 1x, cropped | unchanged; `sun.w` keeps `V` at 1x for the object query (`relight::ObjectLight`) and for a renderer with no `shade` |
| `shade n`, one per sun (new) | `Rg8Unorm` | 1, 2, 4 or 8, or one texel | `r`: `d`, the signed distance to the sun's edge, 0.5 on the edge, 0 and 1 at 4 shade texels (`SPREAD`); `g`: `p`, the penumbra's half width over `SPREAD` |
| `red.w` (spare) | | 1x | `sky`: the share of the texel's first path segments that leave the level |
| `green.w` (spare) | | 1x | `contact`: the share whose first hit lies beyond 0.5 world units |
| `blue.w` (spare) | | 1x | `bounce`: the share of `ambient`'s luminance that arrived from a sun |

The three channels come from the paths the bake already traces: `sky` and
`contact` from each sample's first segment, `bounce` from a sun-only sum
added to `accumulate::Sums`. They cost no ray and 12 bytes a texel of
working memory. Retail does not read
them; Vibey and Dynamic do.

### The bake's steps

| Step | Does | Rays, 05a BSP 0 at 4x |
|---|---|---:|
| Hard rays | one ray from each shade texel's centre on its triangle to the disc's centre; the answer is a bit and the blocker's distance `t` (`gpu::Tracer` returns it) | 17 M |
| Bisect | where two neighbours differ, five rays halve the segment between them, so the edge is known to 1/16 texel | under 2 M (**S**: edge texels are under a tenth) |
| Distance | an exact distance transform on the CPU, seeded by the edge points, clamped at `SPREAD`, signed by the bit | none |
| Penumbra | at the nearest edge point, `p = t * tan(radius) / max(dot(n, sun), 0.2)` in shade texels; `radius` is the recipe's `sun_radius_deg` | none |
| Soft texels | where `p` passes `SPREAD` the edge is wider than the layer resolves: `p = SPREAD` and `d` is set so the arm's formula returns the 64-ray `V` | none |
| Thin casters | a texel whose rebuilt shade, averaged over its 16 footprint points, parts from `V` by over 0.1, confirmed by a stratified trace, is treated as a soft texel | none |

At 29.5 M rays a second ([gpu-ray-rate.md](../notes/gpu-ray-rate.md)) the
step is under a second of tracing a BSP (**Estimate**). A caster thinner
than a shade texel keeps its mean shade through the soft rule and loses
only its sharpness.

Built in `shade::bake_page`, a page at a time, each sun alone:

| Rule | Where |
|---|---|
| A shade texel's receiver is its centre on the page triangle whose UVs hold it, the last of several | `shade::rasterise` |
| A hard ray lifts by `SunParams::lift` along the triangle's own normal; facing away by the smooth normal is blocked at `t` 0 | `shade::ray` |
| A hard ray that faces the sun by the smooth normal but not by the triangle's plane leaves the smooth surface above the triangle (`receivers::smooth_point`), as `V`'s rays do, so `V` and the layer agree on those facets; on a concave facet, which has none, the texel is soft at its `V` | `shade::ray`, `a_faceted_curve_draws_the_shade_its_visibility_has` |
| A first hit that is a back face nearer than one page texel (at most `sun::MAX_VOID_DISTANCE`) is void; the texel takes most of its chart neighbours' answers, spreading `shade::VOID_PASSES` (4) rings at most; what is left is soft at its `V`, never contact shade | `shade::outcome`, `shade::fill_void` |
| A soft texel makes no edge with its neighbours: no bisect pair has one, so no contact-shade triangle grows from it | `shade::sun_strip` |
| A back face farther off: the ray started inside a solid, which is contact, `t` 0, so a wall's foot draws hard | `shade::outcome` |
| A bisect ray that is void counts as blocked at contact | `shade::bisect` |
| A page is worked a strip of rows at a time, each strip with the apron its steps read (gutter passes, the thin rule's page rows, the distance search and its pairs, the void fill), so the layer is the whole page's bit for bit; a strip holds at most `shade::WORK_BYTES`, 4096-wide layers in strips of 32 rows or more (at 8x; 72 at 4x) | `shade::bake_at`, `shade::Spans`, `strips_give_the_whole_page`, `a_layer_at_the_edge_cap_is_worked_within_its_bytes` |
| Within a strip the per-texel passes run on every core, a band of rows or a run of rays a job, gathered in order: the receivers, making the hard, bisect and recheck rays, the hits' answers, the distance and penumbra, the thin casters' means and the gutter's first pass. The next batch of hard rays is made while the device traces this one. A texel reads only the pass before's answers, so the layer is one thread's bit for bit | `shade::run_jobs`, `shade::hard_batch`, `the_workers_give_one_threads_layer` |
| Distance and penumbra take the nearest edge point of the texel's own chart, its own pairs' and the seams' (below); the search reads each row of its window's buckets as one run of edge points, in the buckets' order | `shade::Buckets`, `a_row_of_buckets_is_its_buckets_in_order` |
| A seam of the page is a lattice of points over both sides of its world edge, bisected like a texel pair, whose edge points are seeds in both charts' UVs, so a shadow edge that crosses a chart's border is one edge to the texels either side. The seeds are made once a page and a sun, and a strip takes those in its rows, so the layer stays the whole page's bit for bit | `shade::seam_seeds`, `shade::Lattice`, `a_shade_edge_across_a_seam_is_one_edge_in_both_charts`, `the_shade_either_side_of_a_seam_matches` |
| A soft texel past `SPREAD` takes `V` bilinear over its chart's page texels; a thin caster's soft texels take their page texel's own `V`, so the page texel's mean is kept | `shade::sun_strip`, `shade::v_at` |
| A thin-caster candidate (its mean parts from `V` by over 0.1) stands only if a stratified trace agrees: 16 rays over the disc on a Fibonacci spiral from each of its 16 footprint points. `V`'s 64 rays give each footprint point four in one quarter of the disc, so at an edge the layer resolves `V` errs by up to 0.2, and taken alone it makes about one edge texel in eight soft and widens the drawn penumbra by a third | `shade::recheck` |
| A soft texel stores `p` as 255 and no other does, so a halved layer knows its soft texels | `shade::halve` |
| Uncovered texels of the crop take their neighbours' over the gutter (`finish::GUTTER` page texels); after the first pass a pass looks only at the ring the pass before grew, which is the full scan's write set | `shade::fill_gutter`, `the_gutter_ring_fill_is_the_full_scan` |
| Once the pages are finished and stitched, each shade texel whose page texel no triangle covers is the soft texel of the finished `V` at that page texel (`shade::rewrite_gutter`, before the shade's mips), so a border drawn from gutter texels reads the shade and `V` alike; a covered texel whose drawn shade parts from that `V` by over `OPPOSE_BAR` (0.85), or `BORDER_BAR` (0.45) beside a gutter texel, is soft too | `shade::rewrite_gutter`, `gutter_texels_take_the_finished_v_as_soft_texels` |
| Mips are box means down to `finish::MIP_FLOOR`; a mip's distance stays in mip 0's shade texels | `shade::with_mips` |

### The arm

```text
sd    = (shade.r - 0.5) * 2 * SPREAD                 shade texels, lit side positive
half  = max(shade.g * SPREAD * edge, 0.5 * fwidth(uv * shade_size))
shade = smoothstep(-half, half, sd)                  Retail, Vibey
light = ambient_c * (1 + s * dot(vec_c, n - z)) + k_c * max(0, dot(sun.xyz, n)) * shade
```

`edge` is 1 at the Retail tier. The `fwidth` floor (the larger of the two
axes' derivatives) keeps the edge one screen pixel wide at any distance, so
no mip shows a stair. Built in `xps_lm_shade_of` (`shaders::psh::wgsl`),
sampled at the page's coordinates through the block's scale and offset
(`bundle_world::page_block`).

A page without the layer binds a one-texel
`shade` and a block whose `h.w` is 0, and the arm draws `sun.w`, as a
bundle with no layer always did. The arm's result keeps the
`lightmap.scale` multiplier. A one-value page (one shade texel) is a soft
texel (`irradiance::soft_texel`), which returns that value.

### Density per page

The bake picks each page's shade density; a recipe field caps it
(`shade_density`, 1 by default: sun shadows no sharper than a lightmap texel, as retail's) and `density` stays the base layers' (1 by
default: see "Decisions").

1. A page whose `V` is one value takes a single shade texel.
2. Any other page takes the smallest power of two that brings a shade
   texel under 0.02 world units, at most the cap and the 4096 edge.
3. Over the BSP's byte limit, the pages with the least edge length a byte
   drop one step at a time, in page order, until the bundle fits.

Built: rules 1 and 2 in `shade::bake_page` and `shade::wanted_density`,
with the cap from the recipe's `shade_density`; rule 3 in `shade::pick`
over every page once the last is baked (`bsp::settle_shades`), against
`shade::BYTE_LIMIT` (192 MiB) less the base layers' bytes. A page never
drops under 1x, and a dropped page's layer is halved from the one it was
baked at (`shade::halve`: each texel from the four under it, distance and
width halved into the new texels), not traced again.

The manifest's `scale` stays the base layers' density. Each page in it
names its `shade` layers' crop, width, height and mips
(`lightmap_bundle::ShadeShape`), beside the bytes and digest `LayerDigest`
holds, and the bundle's version is 3. The loader refuses an older version
by name (`BundleError::Outdated`, whose text says to bake it again), the
BSP draws retail, and its log line names the command that re-bakes it
(`relight::level_bake`, `lightmap_state::bake_command`). A Halo 3 import
of version 2 is refused the same way and is imported again.

**Crop.** A page's layers cover the bounding rectangle of its covered
texels plus the gutter (`shade::crop`); the manifest gives the rectangle,
and the arm's block, which is per page (`bundle_world::BundleLayers::block`,
made by `bundle_world::page_block`), carries the scale and offset from page
coordinates: `(pw / w, ph / h)` and `(-x / w, -y / h)` for the crop
`[x, y, w, h]` of a `pw` by `ph` page (`LightmapArmBlock::with_shade`).
Page numbers, charts and the `1f` coordinates stay retail's. The `shade`
layers are cropped and drawn from their crop; the base layers are whole
pages, so the block has the one crop, the shade layer's. Cropping the base
layers is not built.

### No leaks, no seams

| Fault | Cause | Change | Built |
|---|---|---|---|
| Light or shade crosses a wall at a chart's edge | a footprint that extrapolates its triangle's plane past the edge lands behind the wall or under it | a footprint point outside its triangle moves to the chart triangle that covers its UV, or to the nearest point of its own; a segment from the texel's centre to it that is blocked ends at the hit | yes: `receivers::resolve` |
| A shadow stops a texel short of a chart's edge | a texel whose centre no triangle covers takes the gutter fill's average (`finish::fill`) | a CPU pass gives each uncovered texel that a triangle overlaps a receiver at the triangle's nearest point, so it is sampled, not filled | yes: `receivers::edge_receivers` |
| A buried texel reads as shadow | a sun ray that starts inside a solid meets a back face and reads as blocked | a sun or hard ray whose first hit is a back face nearer than one texel is void: left out of `V`; a sun texel over half of whose rays are void (`finish::BURIED`) is invalid and takes its chart neighbours' (`sun::fill_void`), as a shade texel all of whose rays are void does | yes: sun rays in `sun::visibility_pages`, `sun::fill_void`; hard rays in `shade::outcome`, `shade::fill_void` |
| A texel near a wall foot is dark | a path whose first hit is a back face, counted as black, makes a texel a fifth of whose paths start inside a wall a fifth darker (Frostbite, GDC 2018: texel validity) | a back-face path is left out of the mean and counted; a texel over half of whose paths are is invalid and filled from its valid 3 by 3 neighbours, then the gutter dilates | yes: `accumulate::add_to`, `finish::BURIED`, `finish::fill` |
| A texel whose centre is inside a wall is lost | its centre and every footprint point are in the solid, so every ray is void or buried and the texel is only filled | Bakery's push: 8 rays from the centre along the triangle's plane, half the texel's world diagonal long (at most `receivers::PUSH_REACH`); on a back face the centre moves along the nearest to `PUSH_BIAS` past it, and the footprint is resolved from there | yes: `receivers::push_out` |
| Acne far from the origin | a fixed lift of 2e-3 falls towards the float spacing of large coordinates | every texel ray origin also moves each coordinate by its size times 2e-7 to the normal's side (Bakery) | yes: `light_bake::offset`, `lift_off` in `gpu_paths.wgsl` |
| A sliver triangle gets no texel | no texel centre falls inside it | conservative raster: an uncovered texel a triangle overlaps by any area takes a receiver on it (row 2); footprint points take the chart triangle under each of the 16 sub-texel points | yes: `receivers::edge_receivers`, `footprint_point` |
| Two charts on one world edge differ | each side of a UV seam is sampled and filled alone | the stitch after the fill (Iwanicki, SIGGRAPH 2013): edges of two triangles with the same end points and vertex normals (`receivers::SEAM_NORMAL`) and different UVs give stitch points two a texel; 32 relaxation passes move both sides' bilinear reads of `ambient` and of each sun's `V` to their mean by the least change to the four texels under each. The vectors and `sun.xyz` are in each side's tangent frame and are not stitched | yes: `receivers::seams`, `finish::stitch` |
| Charts bleed at a distance | a gutter of 4 texels at mip 0 alone (`finish::GUTTER`) is under a texel a few mips down | the fill runs on every mip, and the mip chain ends where a page's shorter edge is 8 texels | yes: `finish::MIP_FLOOR` |
| Contact gap or acne | the sun's rays lift 2e-3 world units (`SunParams::lift`) | hard rays lift by the same; `p` falls to 0 at contact, so the drawn edge there is the pixel floor | yes: `shade::ray`, `shade::outcome` |

`BAKE_VERSION` rises with each row, so every state hash changes and every
BSP re-bakes once.

### Smooth normals

A rock is flat triangles with shared vertex normals, which the game's
bump passes interpolate. A texel's normal is those vertex normals
interpolated at the texel (`receivers::smooth_normal`), so its tangent
frame, `ambient`'s cosine and `sun.xyz` turn smoothly across a facet edge
as the drawn surface does; Retail keeps H2's look, without the facets.

| Ray | Leaves from | Rule |
|---|---|---|
| Sun | above the triangle's plane: the footprint point on the triangle (`receivers::facet_point`), lifted along the triangle's own normal (`Texel::flat`); below it, the footprint point on the smooth surface | below the smooth normal's plane: blocked; between that plane and the triangle's: void from a point on the triangle, traced from a point on the smooth surface |
| First path segment | the footprint point on the triangle (`receivers::facet_point`), lifted along its own normal | cosine about the smooth normal; a direction behind the triangle's plane is mirrored in front of it (`paths::above`, and `generate` in `gpu_paths.wgsl`) |
| Hard ray (`shade`) | the shade texel's centre, lifted along the triangle's own normal; from the smooth surface where it faces the sun by the smooth normal only | below the smooth normal's plane: blocked; between that plane and the triangle's: traced from the smooth surface, soft at `V` on a concave facet |
| Transport (receivers, surfels) | a point on the facet, a texel receiver's 16 footprint points in turn, lifted by `crate::offset` (`origins` in `transport.rs`) | cosine about the smooth normal; a direction below the facet under its origin is dropped and another drawn, never mirrored ([live-gi.md](live-gi.md), "Normals") |


A ray above the triangle's plane leaves from the triangle (Hanika's
rule: the smooth surface answers only the rays the facet cannot). The
Phong surface of a large bent terrain triangle stands up to half a metre
over it, and a ray from there passed over a low stone's or a ledge's
shade: lit bands and lines along the triangle edges of Coagulation's
terrain. Only a ray below the plane, which the triangle would shade
itself, takes the lifted point.

Where the smooth surface lies above a triangle (a convex facet), a
footprint point moves up to it: the point on the Phong surface of the
vertex normals (`receivers::smooth_point`; Hanika, Ray Tracing Gems II,
ch. 4), when a segment from the triangle's point to it meets nothing
(`receivers::resolve`). Two facets that share an edge's vertex normals
give the same point along it, so a ray leaves from one surface with no
step at the edge, and a convex facet does not shade its neighbour near
the terminator. A concave corner keeps the triangle's point.

A vertex normal, or an interpolated one, that leans more than
`receivers::SMOOTH_FLOOR` (cosine 0.1) off the triangle's side takes the
flat normal; one that leans more than 60 degrees (`receivers::SMOOTH_LEAN`,
cosine 0.5) is turned towards it until it leans 60 (`receivers::settle_normal`,
used by the bake and by the live bounce's disc). The GPU raster
interpolates the vertex normals across the triangle (`receivers.wgsl`);
drawn flat, every texel took the provoking vertex's normal and a cliff's
triangles shaded as a unit, while the CPU's edge receivers between them
interpolated, a bright or dark line along each edge.

### Proofs

| Property | Test, on `sun.rs`'s floor and wall and new invented rooms | Built (`light_bake::tests::shade`, read through `Bundle::drawn_shade`) |
|---|---|---|
| Sharp at contact | at 4x, the drawn edge 0.1 units from the wall's foot is under 1/8 of a retail texel wide (10% to 90%) | `the_edge_is_sharp_at_contact`: a box's shadow side, 0.1 units from its foot |
| Soft with distance | at the shadow of the wall's top, the width is `2 t tan(radius) / dot(n, sun)` on the floor within 20% | `the_edge_is_soft_with_distance` |
| No blobs | a pole a quarter of a shade texel wide: the mean drawn shade along its shadow is the 64-ray `V` within 0.02 | `a_thin_pole_keeps_its_mean_shade`, at 2x, a pole the hard rays miss; the drawn shade at the shade texels' centres |
| No leaks | a floor chart that runs under a wall: no texel behind the wall is lit over 2 of 255, and none in front is darkened | `the_shade_layer_does_not_leak` |
| Seams | two charts on one floor edge, baked 1 and 3: the bilinear reads either side of every stitch point agree within 5% | `texels_either_side_of_a_uv_seam_match_after_the_stitch` (in `tests::bundle`); `a_seam_between_two_charts_has_stitch_points_along_it` |
| Validity | a texel two of five of whose paths start inside a wall keeps the mean of the other three; one over half is filled from its neighbours; a centre inside a wall an eighth of a unit from its face moves out of it | `back_face_samples_are_left_out_of_the_mean`, `a_texel_mostly_inside_a_wall_is_filled_and_one_mostly_outside_is_kept`, `a_centre_inside_a_wall_is_pushed_out_of_it` |
| Slivers | a chart 0.3 texels wide that no centre falls in gets the texels it crosses | `a_sliver_a_third_of_a_texel_wide_gets_texels` |
| Creases | a ridge with one smooth normal, lit low from one side: the texels either side of it read the same `V`, and `V` falls once down the facet that turns away | `a_crease_with_one_smooth_normal_reads_the_same_light_across_it`, `the_smooth_surface_rises_off_a_convex_facet_without_a_step` |
| Faithful | `ambient` is unchanged by the shade step; the page's mean `k * V` moves by under 1% between version 2 and 3 | `the_shade_keeps_the_pages_mean_light`; `ambient` by construction: the step reads only `V` and the geometry |

The thin-caster rule finds a caster only where the page texel's `V`
parts from the rebuilt shade by over 0.1, so a quarter-shade-texel pole is
caught at 1x and 2x (its page texel's `V` falls by a quarter or an eighth)
and not at 4x, where it falls by a sixteenth and the drawn shade there
stays lit. The picker's tests are `each_page_takes_the_least_density_under_the_target`
and `the_picker_holds_a_byte_limit`; version 2's refusal is
`lightmap_bundle::tests::a_version_2_bundle_is_refused_by_name`.

## Vibey: the look terms

Vibey is the Retail bundle drawn through look terms in the arm's block,
which grows from 32 to 64 bytes. Retail's values are the identity, so one
program serves both tiers.

```text
c       = pow(contact, contact_exp)
lum     = luma(ambient)
amb     = (lum + (ambient - lum) * (1 + bounce_sat * bounce)) * (1 + bounce_gain * bounce)
amb     = amb * c * mix(shade_depth, 1, shade)
E       = amb * (1 + s * dot(vec, n - z)) + k * sun_punch * max(0, dot(sun.xyz, n)) * shade
E       = E * pow(max(luma(E), 1e-4) / pivot, contrast - 1)
```

| Term | Does | Retail | Vibey |
|---|---|---:|---:|
| `edge` | scales the penumbra, so the level's shadows are as hard as the objects' sun tiles | 1 | 0.25 |
| `sun_punch` | the sun's strength | 1 | 1.25 |
| `shade_depth` | `ambient` inside the sun's shadow | 1 | 0.8 |
| `bounce_gain` | lifts light that came off a sunlit surface | 0 | 0.35 |
| `bounce_sat` | saturates that light's colour | 0 | 0.6 |
| `contact_exp` | darkens creases and wall feet by the baked `contact` | 0 | 1.5 |
| `contrast`, `pivot` | a power curve on the lightmap term about `pivot`, in page units; base maps are not touched | 1, 0.5 | 1.2, 0.5 |

The defaults are a starting point for the owner's eye (**Design**). They
live in the recipe's `look` block (`level_packs::lightmap_recipe`), outside the
state hash, so tuning one stales no bake and a map's item can carry its
own. `lighting.look {tier?, term, value}` (new, act) sets a term on the
running game and `lighting.look` with no params reads them, so a look is
tuned on one running frame and then written to the recipe.

Vibey keeps its own lights and object shadows
([vibey-lighting.md](vibey-lighting.md)). The hard `edge` closes that
page's "The lightmap problem": the building's shadow and the object's
beside it have the same edge. A BSP with no bundle draws Vibey as it does
today.

## Dynamic

```text
world     shade = min(S_world, S_casters) * cloud
objects   shade = min(S_world, S_casters) * cloud
```

Dynamic reads nothing of a baked page: not the `shade` layer, not the sun
layer, not the vectors, not the `ambient` (the owner's rule: bounce,
atmosphere and ambient only, [dynamic-live-gi.md](dynamic-live-gi.md),
"What Dynamic draws"). Every shadow is the cascades', at any sun; the
ambient is the live bounce, or before its file exists the live sky term.

Candidates, ranked by look for cost. Costs are **Estimate** bands at 4K on
the M1 Max, set against the stage times measured on an M3 Pro
([2026-12-03-gpu-stage-times.md](../notes/2026-12-03-gpu-stage-times.md):
Contact 2.5 ms, Edge 1.0 ms): low is under 0.3 ms, mid 0.3 to 1 ms, high 1
to 3 ms. Slice 0 measures them.

| # | Candidate | What it draws | Flat | VR | Risk |
|---:|---|---|---|---|---|
| 1 | Casters in their own map | `SunDepth` gains a caster-only array beside the world's, so a still world's cascades are drawn once; the world's shade stays the cascades' (no baked `shade` under Dynamic) | low: one more depth array | shared by both eyes (`immersive::cover`) | low |
| 2 | Soft cascades with a penumbra | 4 blocker taps, then 9 comparison taps over a radius from the blocker's distance and the recipe's disc, on a fixed pattern (no noise: there is no temporal pass) | mid | twice: per lit pixel | low |
| 3 | Cloud shadows | the Clouds row's weather map read at the fragment's point carried along the sun to the deck ([clouds.md](../post/clouds.md)): one fetch in `xps_sun_lit` | low | low | low; needs a map with a clouds item |
| 4 | Probes for objects | the bake writes linear SH at the transport's probes (`transport::MAX_PROBES`, 8,000 a BSP, 1 unit apart); the object query blends the 8 around an object into retail's ambient and two stand-in lights, in the render's refresh | CPU only | none | mid: how the record's inputs map is read from the lit vertex programs (dynamic-lighting.md, slice 5) |
| 5 | Contact shadows | four more taps towards the sun in Contact's half-resolution pass (`contact_ao.wgsl`, `fs_occlusion`), in its object mask | low over Contact; Contact itself is high | twice | low; multiplies colour, so strength stays under 0.6 |
| 6 | Bounce lamps | the flashlight and the two brightest chosen lights each place one unshadowed sphere light where their axis meets the level, coloured by the surfel's albedo there, through the lights beyond the guest's (`native_lights/chosen.rs`) | low | low | mid: a read-only ray into the collision BSP from the render's refresh (**S**) |
| 7 | Sun shafts | a quarter-resolution march of 16 steps through both cascade arrays, weighted by the level's fog, upsampled by depth; the clouds' `fs_shafts` stays for the sky | mid | twice; off in VR until measured | mid: banding with no temporal pass |
| 8 | Bounce follows the sun's strength | `ambient * (1 - bounce + bounce * r)`, `r` the live sun's scale times the cloud term's mean | none | none | low; right for strength, wrong for a turned sun |
| 9 | Specular occlusion | layer 8's cube fetch scaled by `max(sky, shade)` | low | low | high: layer 8's passes carry no lightmap coordinates on every family |
| 10 | Relit transport ([live-gi.md](live-gi.md), G2 to G5) | the bounce solved each tick from the live sun and lights; built for the first sun's bounce alone ([live-bounce.md](live-bounce.md): `ambient` plus the change of the live bounce, settled when the sun stops) | low for the sun's bounce (**Estimate** 0.1 to 0.3 ms while the sun moves, none when still); high for the rest | shared | high for the rest: behind live-gi.md's checkpoint, which the fit has not met |

Sky-light occlusion is the `sky` channel. On a static level it is already
inside `ambient`, so alone it draws nothing new; rows 4, 8 and 9 read it.
Object-to-world bounce beyond row 6 is not planned: a vehicle's tint on the
ground is small beside its cost.

Rows 1 to 6 are the tier. Row 7 is the showpiece on 05a's forest and is
built after the VR numbers are in. Row 10 is what a sun that turns through
a day needs: its first piece moves the first sun's bounce with the live
sun (Studio's drag, scripts, `render.sun`), and the rest stays parked
until the owner asks for it.

| Rule | Why |
|---|---|
| The world's shade is `min(S_world, S_casters)` at every sun | Dynamic reads no baked layer |
| Past the last cascade the world is lit | `xps_sun_lit` returns lit there; the live bounce's whole-level sun map shadows the bounce, not the pixel |
| No noise, no history | films and captures are single frames; the Edge pass is the only anti-aliasing |
| Each row is a term with its own off value in the block | `render.capture {options}` isolates one for a sheet |

## Slices

One lane each, in order. Slices 1 to 5 change the bake or the arm; 6 on
are Dynamic. Every bake slice ends with `h2 lab bake` of 05a and 08a at
Standard (time and bytes from `bake.tsv`, the peak from the job's
`peak_footprint_bytes`, under 12 GiB), and every draw slice with a short
`h2 lab run` at the sheets' pinned cameras, read through the agent API and
stopped at once.

| | Slice | Lane | Changes | Test | Lab measure |
|---:|---|---|---|---|---|
| 0 | Measure | Sonnet | the census prints each page's covered rectangle, coverage and texel size in world units, and `h2 lighting measure` the baked bundles' populated texels, rectangles and sun share; a note with the tiers' costs ([note](../notes/2026-12-06-lightmap-coverage.md) holds what has run) | `receivers_mesh` census tests on invented pages | `profile.gpu` over Retail, Vibey and Dynamic, flat at 4K and in a two-eye draw; `host.memory`; the manifest's `k` against mean `ambient` on 05a |
| 1 | Leak-free receivers (built) | Opus | "No leaks, no seams" but the hard rays' row; "Smooth normals" | the no-leak room; an edge texel is sampled, not filled; a ray that starts inside a solid is void; a texel normal is smooth across a facet edge; the "Proofs" rows Seams, Validity, Slivers and Creases | bake; `render.compare` against the old bundle at wall feet |
| 2 | The shade layer, baked (built) | Opus | hard rays, bisect, distance, penumbra, the picker, the crop, bundle version 3 | "Proofs" on the baked layers through `lightmap_bundle::irradiance`; the picker holds a byte limit | bake: seconds and bytes a BSP against the note |
| 3 | The arm draws it (built) | Sonnet | `bundle_world`'s sixth view, the crop in the block, the smoothstep | `shaders/tests/lightmap_arm.rs`: the draw equals the CPU reference; version 2 draws retail, named once | `render.capture` pairs Retail against Rebaked; `profile.gpu`; `sim.hashes` equal |
| 4 | Channels | Sonnet | `sky`, `contact`, `bounce` (the seam stitch is built, "No leaks, no seams") | a sealed room's `sky` is 0, an open floor's 1; a red wall's floor has `bounce` above 0 | bake; each channel's mean a BSP in the bake's line of `run.log` |
| 5 | Vibey's look | Sonnet | the block's terms, the recipe's `look`, `lighting.look` | identity terms draw Retail's pixels; each term against its formula on the CPU | a sheet a term on 05a and 03a for the owner; `profile.gpu` |
| 6 | Caster map | Opus | row 1 of "Dynamic" | invented wall, floor and box: the cascades draw the wall's edge and the box's shadow over it at any sun | `profile.gpu` flat and two-eye against slice 0; `render.sun` sweep captures |
| 7 | Soft cascades, cloud shadows | Sonnet | rows 2 and 3 | a box's shadow widens with its height by the disc's angle within 25%; a cloud map of 0.5 halves the sun term | `profile.gpu`; captures at 05a's landing zone |
| 8 | Probes for objects | Opus | row 4: the bundle's `probes`, the query | an object between a red and a white wall takes the red side's tint; `sim.hashes` equal across the row | render-thread time from `render.frame`; a capture of a character crossing a doorway |
| 9 | Contact shadows | Sonnet | row 5 | `contact_ao::tests`: a box on a sunlit plane darkens sunward of its foot only | `profile.gpu` of `contact occlusion` |
| 10 | Bounce lamps | Sonnet | row 6 | a lamp facing a red wall lights a white floor red; off, nothing | a capture in a dark interior with the flashlight |
| 11 | Sun shafts | Opus | row 7, flat only | an invented slot in a roof: light in the fog below it and none beside | `profile.gpu`; offered in VR only if slice 0's frame holds |

The API grows by `lighting.look` alone (slice 5). Every other check uses
methods that exist: `profile.gpu`, `render.capture`, `render.compare`,
`render.frame`, `render.sun`, `lighting.state`, `host.memory`,
`sim.hashes` ([agent-api.md](../../../extensions/agent/agent-api.md)).

## The bake runs outside the game's process

A running game's process never bakes, whatever the tier or the Lightmaps
row: a first Standard bake traces the transport, which is minutes of the
whole GPU and 6.8 GB on 05a, and that took a game down. Baking is the
CLI's (`h2 lighting lightmaps <map> --bsp N`, or `h2 lab bake` on the lab
Mac). `lighting.rebake` runs that command beside the game as a niced
child process and swaps the bundle in when it ends
([gpu-lightmaps.md](gpu-lightmaps.md#rebake-from-the-game)).

| A BSP that loads | The game draws | The game logs, once |
|---|---|---|
| with a bundle of its state | the bundle | the tier |
| with a stale bundle | the stale bundle, named stale | the map, the BSP and the bake command |
| with no bundle | Retail's lightmaps | the map, the BSP and the bake command |

`lighting.state` carries the same command as `bake_command`
(`game::lightmap_state`); the game has no bake queue and no `lighting.bake`
of its own.
A bake that is cheap enough for a level (one that skips the transport and
keeps Retail's page as the indirect light) is not built.

## Decisions

| Decision for the owner | Options | Lean |
|---|---|---|
| Where resolution goes | every layer at 2x (472 MB on 05a BSP 0); `shade` alone at up to 4x under a byte limit | `shade` alone; the recipe's `density` default drops from 2 to 1 |
| The Mac's byte limit a BSP | 128, 192, 256 MB | 192 |
| Vibey's data | look terms over Retail's bundle; a recipe and bake of its own | look terms: one bake a BSP |
| Vibey's defaults | the table in "Vibey" | tuned by the owner on sheets in slice 5 |
| A sun that turns through a day | parked with live-gi.md's G2 to G5; scheduled | parked |
| Sun shafts in VR | off until measured; on | off until measured |

## Rules and limits

- The map's bytes and the simulation's reads do not change: `sim.hashes`
  are equal across every row and term.
- A BSP with no bundle, or a version 2 bundle, draws retail, named once.
- No noise and no frame history in any term, so a capture is one frame.
- The `shade` layer describes one sun direction. A patch that moves the
  sun changes the state hash and stales it (`lightmap_recipe::state_hash`).
- Per-vertex geometry has no `shade` layer; it keeps `V` a vertex.
- A caster thinner than a shade texel is soft at any density.
- Moving geometry is outside the bake, as in gpu-lightmaps.md.

## Not verified

- Every cost and size marked **Estimate** or **S**. Slice 0 measures them.
- Page coverage: inferred from file sizes, not counted a page.
- That a crop to the covered rectangle saves much: it depends on where
  retail's charts sit in their pages.
- That an edge rebuilt from a distance at 4x reads as sharp on the disc's
  texel sizes, which the census has not printed.
- That 05a's sun is weak beside its ambient light.
- Dynamic's frame cost in a two-eye draw.
- That the render's refresh can cast a read-only ray into the collision
  BSP (row 6).

## Related

[gpu-lightmaps.md](gpu-lightmaps.md), [gpu-paths.md](gpu-paths.md),
[dynamic-lighting.md](dynamic-lighting.md), [live-gi.md](live-gi.md),
[vibey-lighting.md](vibey-lighting.md),
[native-shadows.md](native-shadows.md),
[graphics-options.md](../post/graphics-options.md),
[clouds.md](../post/clouds.md),
[lab-bakes.md](../../../apps/cli/lab-bakes.md),
[notes/2026-12-06-bundle-sizes.md](../notes/2026-12-06-bundle-sizes.md).
