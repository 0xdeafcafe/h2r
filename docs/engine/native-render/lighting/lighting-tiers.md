# Lighting tiers and custom lightmaps

Status: The renderer supports Retail and Dynamic. Studio can bake lightmaps offline for custom levels.
Code: `crates/tools/light-bake/src/` (`receivers.rs`, `sun.rs`, `shade.rs`, `finish.rs`, `bsp.rs`), `crates/formats/level-packs/src/lightmap_bundle.rs` (and `lightmap_bundle/irradiance.rs`, the arm's shade on the CPU), `crates/formats/level-packs/src/lightmap_recipe.rs`, `crates/formats/shaders/src/psh/wgsl.rs` (`lightmap_arm`, `xps_sun_lit`, `LightmapArmBlock`), `crates/engine/native-render/src/` (`bundle_world.rs`, `sun_world.rs`, `cluster_light.rs`), `crates/extensions/game-render/src/lightmap_state.rs` and `crates/engine/level-light/src/lightmap_state.rs` (`expected_state`).
Switch: none of its own. The Lighting row ([graphics-options.md](../post/graphics-options.md), "Lighting"), listed in [switches.md](../../../runtime/switches.md), and the `lightmap.source` render param ("Internal knobs").

| Setting | Level lighting |
|---|---|
| Retail | Shipped pages, or a custom map's baked pages when selected |
| Dynamic | [Cluster lighting](dynamic-cluster-light.md), sun shadows, the sky and [adaptive exposure](adaptive-exposure.md) |

The shade layer below belongs to custom bundles. Shipped maps keep their
original lighting data under either setting.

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
used by the bake). The GPU raster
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

## Dynamic

The world shader reads the cluster's hemisphere, ground reflection and
local lights. A cached 1024 × 1024 sun map and a moving-caster map
supply the shadow term. [Day and night](day-night.md) describes the clock,
moon and sky tint.

## The bake runs outside the game's process

Studio runs `h2 lighting lightmaps` for a custom map. It can ask the
game to reload the finished bundle through `lighting.reload`. The
[loader](gpu-lightmaps.md#install) uses the source that supplied the map.
A lightmap tag can describe the charts of a Studio map.

| Source | What loads |
|---|---|
| Shipped map or imported level | Original pages or converted lighting |
| Custom map | Matching bundle, then a stale bundle of the same structure, then the map's own pages |

`lighting.state` reports the choice and its reason for each loaded BSP.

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

## Related

[gpu-lightmaps.md](gpu-lightmaps.md), [gpu-paths.md](gpu-paths.md),
[dynamic-lighting.md](dynamic-lighting.md), [live-gi.md](live-gi.md),
[vibey-lighting.md](vibey-lighting.md),
[native-shadows.md](native-shadows.md),
[graphics-options.md](../post/graphics-options.md),
[clouds.md](../post/clouds.md),
[lab-bakes.md](../../../apps/cli/lab-bakes.md),
[notes/2026-12-06-bundle-sizes.md](../notes/2026-12-06-bundle-sizes.md).
