# Directional lightmaps, bake quality and live relighting: what others do

Research for [lighting-tiers.md](../lighting/lighting-tiers.md),
[gpu-lightmaps.md](../lighting/gpu-lightmaps.md),
[live-bounce.md](../lighting/live-bounce.md) and
[dynamic-live-gi.md](../lighting/dynamic-live-gi.md). Nothing here states
what the code does; the design pages do. Public papers and talks only.

## 2026-12-07

Code read at `61aeeaa616` (`crates/tools/light-bake/src`: `receivers.rs`,
`transport.rs`, `paths.rs`, `shade.rs`, `sun.rs`, `live.rs`, `finish.rs`).
Open problems taken in: triangle-shaped patches in the live bounce and sky
terms on faceted cliffs, whole triangles one shade, triangles in the sun's
`shade` layer, and a bake of about 6 s a BSP with a target of 4 s.

### Findings in our code, first

| # | Where | What the code does | Why it paints triangles |
|---:|---|---|---|
| F1 | `shade::ray`, `shade::point`, `shade::fill_void` | a hard ray leaves the flat triangle point; facing the sun by the smooth normal but not by the facet's plane is `Void` and is never traced from the smooth surface. Voids take the chart's majority for 4 rings, and what is left becomes `Blocked(0.0)`, contact shade | near the terminator a whole facet that turns away is void. Its interior ends up as contact shade, and the distance field rebuilds that as a sharp triangle at screen resolution. `sun.rs` traces the same rays from `receivers::smooth_point`, so `V` and `shade` disagree on exactly these facets (Hanika's terminator problem, half fixed) |
| F2 | `transport::Tracer::shoot` (receivers and surfels) | one origin a receiver, lifted 1e-3 along the **flat** normal; the cosine lobe is about the smooth normal, and rays below the facet's plane are **mirrored** about it | the mirror plane and the origin are constant over a triangle, so the lobe's shape, the sky share `o`, the bent direction `b` and every surfel share step at facet edges. `live::gather` and `SkyFold` read these rays, so the live bounce and sky inherit a per-triangle bias. Averaging over neighbours (the 3x3 join) does not remove a bias |
| F3 | `transport::surfel_cells` -> `Cell::of(t.cluster, n, ...)` | the cell's facing comes from the **flat** normal's major axis | on a cliff near 45 degrees, neighbouring triangles land in different facing classes, so one cell splits into surfels made of whole triangles. Each surfel has its own mean point and radiance, so a sender's light is patchy by triangle |
| F4 | `transport::finish_surfels` | a surfel gathers from its cell's area-weighted mean point, lifted 1e-3 | 8 to 10% of 03a's surfels sit under a bump or convex crease and gather nothing ([note](2026-12-07-coagulation-bounce-alone.md)). The live sun map also tests them from that point. CoD:IW drops such samples with "feeler" rays, and Frostbite discards a texel with over 50% back-face rays |
| F5 | `finish::denoise` | a 3x3 box weighted by `cos^8` of the smooth normals and by distance | too small to let the paths take fewer samples (bake time). Frostbite's preview uses a chart-aware a-trous variance-guided filter |
| F6 | `live::gather` | top 32 shares (`MAX_GATHER`), scaled to the total | neighbours keep different top-32 sets; this gives small noise, not triangles. Low priority |

F1 to F3 are biases tied to the flat facet, not noise, so more samples or
more blur won't remove them. Each source below that handles low-poly
smooth-shaded geometry does it the same way: rays leave the smooth surface
(Hanika; Bakery's "Generate smooth positions"), invalid samples are
dropped rather than mirrored (Frostbite, CoD:IW), and lighting is gathered
at a resolution that doesn't see the facets (Enlighten's target meshes).

### Sources: what each does, numbers, what to copy

| Source | What it does | Numbers | Copy |
|---|---|---|---|
| Valve, "Shading in Valve's Source Engine" (SIGGRAPH 2006) | radiosity normal mapping: 3 RGB lightmaps, irradiance on three tangent-space directions; the pixel blends them by the squared dot products with the bump normal | 9 values a texel; 3 dot products | nothing new; the reference point for bump response |
| Chen and Liu, "Lighting and Material of Halo 3" (SIGGRAPH 2008); our H3 import ([lighting.md](../../../games/h3/lighting.md)) | incident light per texel as SH. Shipped: linear SH per channel plus a dominant light's colour, with its direction taken from the L1 luminance | DXT5 pairs, 32 B a texel in our bundle | keep the H3 basis as imported. A dominant light split off from L1 is the AHD idea |
| Habel and Wimmer, "Efficient Irradiance Normal Mapping" (I3D 2010) | H-basis: SH made orthonormal over the hemisphere | H4 (4 coefficients) has the error of least-squares-projected L1 SH; H6 comes close to L2 SH (9); of 9-coefficient bases only L2 SH beats H6; L2 SH irradiance averages under 3% error | its quality needs no new format: least-squares projection onto the hemisphere gives the same (CoD:IW slide 63) |
| Neubelt and Pettineo, The Order: 1886 (SIGGRAPH 2015); Pettineo's SG series and Baking Lab | spherical Gaussians with fixed directions and sharpness; only the RGB amplitude is stored, one lightmap a lobe; least squares or NNLS solve | SG5 to SG12: 15 to 36 floats a texel; 9 to 12 lobes reported for the game | only worth it for baked specular on glossy surfaces, which H2 doesn't draw from lightmaps |
| Iwanicki, "Lighting Technology of The Last of Us" (SIGGRAPH 2013) | ambient plus one directional light a texel (AHD); seams stitched by least squares over points along each seam | | the seam stitch (we have it as `finish::stitch`) |
| Iwanicki and Sloan, "Precomputed Lighting in CoD: Infinite Warfare" (SIGGRAPH 2017) | bakes L2 SH in world space, then fits AHD at the end; the fit keeps scalar irradiance and keeps both colours non-negative; samples checked with "feeler" rays; SH de-rung by the smallest window that keeps the cosine-convolved signal non-negative, one window for all 3 channels | H-basis, L1 and eigen-bases compared: AHD has the most contrast; H-basis and L1 are flatter and ring | **feeler-ray validity, one window for all channels, accumulating in a higher order and projecting late** |
| Roughton, "Hemispheres" (SIGGRAPH Advances 2024, Activision) | AHD is non-linear, so stored AHD overshoots under bilinear filtering. IrradZ stores irradiance along the surface normal plus an ambient weight, and rebuilds AHD so that `Iz` survives the filter | 2.5 B a texel block-compressed | **store what filters linearly.** Our `ambient` is already irradiance on the normal, and the vectors are ratios |
| O'Donnell, "Precomputed GI in Frostbite" (GDC 2018) | RGB L1 SH: L0 HDR plus L1/L0 as 3 LDR textures (our format); non-linear L1 (Hazel) at runtime; 64 Hammersley points a texel, one per ray at random; Halton rays turned per texel; stops on standard error (5% at 95%); back-face rays ignored, texel dropped over 50%; chart masks that count the bilinear footprint; global packing | 4 B a texel (BC6H+BC7), 2.5 B (BC6H+BC1); 25 cm a texel on SWBF2; packing 75% to 96%, 263k charts in 10 s | **many origins a texel, stop on error, non-linear L1, filling invalid texels with the 4x4 block's mean** |
| Apers et al., RTG ch. 23 (Frostbite preview) | GPU bake that converges over frames; dilation, then an a-trous variance-guided denoiser in lightmap space with the chart ID as the edge stop; irradiance caches | about 8 valid sample points a texel, clipped centroids for slivers | **the chart-aware a-trous denoiser** (F5) |
| Hazel, "Converting SH radiance to irradiance" (2017) | non-linear L1 reconstruction `E = R0 (a + (1-a)(p+1) q^p)`, with `q = (1 + R1hat.n)/2`, `p = 1 + 2|R1|/R0`, `a = (1-|R1|/R0)/(1+|R1|/R0)`: never negative, energy preserved, more contrast | a few ALU | **the evaluator** (C6) |
| Sloan, "Stupid SH Tricks" (2008); "Deringing SH" (SIGGRAPH Asia 2017) | windowing (Hanning, Lanczos) trades ringing for blur; the 2017 paper finds the smallest window that removes negatives | | window only when the reconstruction goes negative |
| Hanika, "Hacking the Shadow Terminator" (RTG II ch. 4, 2021) | moves the shadow ray's origin to a quadratic surface built from the vertex normals; concave corners are clamped to the flat triangle; indirect rays have the same problem, more subtly | a few ALU a ray | already `receivers::smooth_point`, but **not used by `shade.rs` or the transport** (F1, F2) |
| Bakery (geom.io) | directional modes: Dominant direction (1 extra map, "faint, grey" bumps), RNM (3 HDR maps), SH (L1, 4 maps, "highest quality"), MonoSH (RGB L0 plus mono L1, 1 extra map). Settings: "Generate smooth positions", "Adjust sample positions", "Fix seams", denoising (OIDN or OptiX), "Use bicubic interpolation for lightmaps" | | smooth positions (F1, F2); bicubic in the arm (C8); MonoSH for the Quest |
| Unity directional lightmaps | colour map plus a map of the dominant direction and the share of the light from it | 2 textures | nothing; Bakery calls the look faint |
| Unreal HQ lightmaps (forum and third-party write-ups only) | L1-style luminance direction plus colour, 2 textures, luminance in log space | | nothing |
| OIDN `RTLightmap` filter | HDR lightmap denoiser; `directional` mode for normalised L1 (L0 divided out, [-1, 1]); there is a Metal device | | an option for C5, at the cost of a C++ dependency |
| Schied et al., SVGF (HPG 2017) | a-trous filter guided by variance, normals and depth | | the filter behind Frostbite's preview |
| Martin and Einarsson, Enlighten (SIGGRAPH 2010) | radiosity over clusters on a simplified **target mesh**, lifted to the detailed mesh offline; low-resolution, clean output in "directional irradiance"; one bounce a frame feeds back and converges in about 4 frames (66 ms at 60 fps) | output "very low resolution" | **resolution of light apart from geometry.** Our smooth-normal surfels are the same idea, and F3 breaks it |
| Silvennoinen and Lehtinen, precomputed local reconstruction from sparse probes (SIGGRAPH Asia 2017) | each receiver keeps fixed weights to a few nearby radiance probes, which account for visibility | | the same shape as our gathers (taps to surfels) |
| Seyb et al., UberBake (SIGGRAPH 2020) | baked lighting with switchable lights and doors, as per-light deltas applied at runtime | | how lamp taps (Dynamic) could stay baked |
| Majercik et al., DDGI (JCGT 2019) | probes on a grid: 8x8 octahedral irradiance and 16x16 depth moments; a Chebyshev visibility test, back-face weighting and a normal bias stop leaks; hysteresis blend | 7 ms a frame in their tests | not for the world (we have baked visibility). Its normal bias and back-face weighting suit objects (slice 8) |
| Boulton, "Static Lighting Tricks in Halo 4" (GDC 2013); Mitton, "Lightmap tricks" | global chart packing by bit masks; collapsing flat charts after the bake | | not needed while we keep retail's charts |

### The bases compared

For diffuse irradiance with the sun kept analytic (our layers). "Values"
counts the stored scalars a texel for RGB.

| Basis | Values | Quality (diffuse, sun out) | Bump response | Filters linearly | Ringing | Cost a pixel |
|---|---:|---|---|---|---|---|
| HL2 3-vector | 9 | fair; covers only the hemisphere, weak at grazing angles | good, colour from 3 directions | yes | none | 3 dots |
| H-basis H4 / H6 | 12 / 18 | H4 equals least-squares L1; H6 comes close to L2 | good | yes | slight, de-ringable | 4 / 6 MADs per channel |
| SH L1, linear | 12 | flat; goes negative under one strong light | good, colour per channel | yes | yes, linear form | 3 MADs per channel |
| SH L1, Hazel non-linear | 12 | more contrast, never negative | good | storage yes, evaluation no (that is fine) | none | about 10 ALU per channel |
| SH L2 | 27 | best of these (under 3%) | best | yes | yes, needs a window | 2.25 times L1 in bytes |
| SG, 9 to 12 lobes | 27 to 36 | best for specular; diffuse similar to L2 | good | yes (fixed lobes) | none with NNLS | 9 to 12 lobes |
| AHD (ambient and dominant) | 7 | most contrast; one direction, so light from two sides in two colours fails | strong, liked by lighters (CoD) | **no**: overshoots unless stored as IrradZ | none | 1 dot |
| MonoSH (L0 RGB, mono L1) | 6 | L1 with one direction for every colour | good, colour bleeding by direction lost | yes | as L1 | 1 dot |

**Our choice: keep RGB L1 SH, stored as now** (`ambient` HDR plus per-channel
L1 ratios, Frostbite's layout), and change two things:

1. Accumulate L2 in float during the bake, and project to L1 by least
   squares over the hemisphere at `finish`. That is H-basis-quality
   storage in the same 16 bytes, and the arm doesn't change.
2. Evaluate it non-linearly (Hazel) in Vibey and Dynamic, after a check
   against retail on the Retail row.

Why not the others:

- The sun is already analytic and sharp in `sun n` and `shade`, so what is
  left is smooth. L2 or SG doubles or more the bytes for detail the
  residual doesn't have.
- AHD's contrast is what Vibey wants, but it doesn't filter linearly. Our
  live `ambient'` adds and subtracts in the same units, and AHD would break
  that.
- HL2 drops below-horizon light that a bent bump normal sees.
- MonoSH is the fallback for the Quest's memory: 8 bytes against 16.

### Ranked changes for our code

Ranked by effect on the faceting first, then by cost.

| # | File | Change | Why | Risk |
|---:|---|---|---|---|
| C1 | `shade.rs` (`point`, `ray`, `fill_void`) | when a ray faces the sun by the smooth normal but not by the facet, trace it from `receivers::smooth_point` (as `sun::texel_rays` does from lifted footprints). Where there is no smooth point (a concave facet), use the 64-ray `V` through the soft-texel rule, never `Blocked(0.0)`. Test on `receivers::tests::ridge` lit low: the shade texels either side of the crease agree, and no facet's interior is contact shade | F1: whole facets turn into crisp contact-shade triangles; it is the "sun shade layer" problem | low; the rule already exists in `sun.rs` |
| C2 | `transport.rs` (`Tracer::shoot`, the receiver points in `build_timed`) | receivers leave from the smooth surface (`smooth_point`, falling back to the flat point) with `crate::offset`'s scale-relative bias. A ray below the facet's plane that the smooth point doesn't clear is **dropped and the rest reweighted**, not mirrored. Spread a receiver's 256 rays over its 16 footprint points (Frostbite: one origin a ray, at random) | F2: the per-triangle lobe and origin bias the sky fold (`o`, `b`) and every gather share. Test: two facets with one shading normal give the same `o` and `E` within 2% | mid: changes the transport (cache version, re-bake everything); needs `smooth_point` on `World` triangles, which carry no vertex normals today (`transport::smooth_normals` can give them) |
| C3 | `transport.rs` (`surfel_cells`) | key the facing on the smoothed shading normal, not the flat one; place the surfel's origin at the smooth surface over its mean (or the sub-centroid nearest the mean, lifted by `crate::offset`) | F3, F4: surfels split by triangle and gather from under the surface | mid: surfel count changes a little; cache version |
| C4 | `transport.rs` (after `gather_all` for surfels) | validity as CoD:IW does it: a surfel over half of whose rays meet back faces moves to its best sub-centroid and is traced again, or its links are those of its cell neighbours of the same facing | F4: 8 to 10% of surfels are dead and show as dark senders and holes in gathers | low |
| C5 | `finish.rs` (`denoise`) | a chart-aware a-trous filter, 3 to 5 passes (1, 2, 4, 8 texels), weighted by the variance the path loop keeps for its noise bar (`paths::done`), the smooth normal and the world distance, as RTG ch. 23 does; then drop Standard's path samples (64 to 32) and re-measure | F5 and bake time: a stronger filter buys fewer samples. Frostbite's stop on 5% error at 95% (`paths::done`) matches our noise bar | low; a mean-luminance check keeps Retail within 10% |
| C6 | `shaders/src/psh/wgsl.rs` (`xps_lightmap_irradiance`), `level_packs::lightmap_bundle::irradiance` | Hazel's non-linear L1 for basis 0. `ambient` is `E(z)`, not `L0`, so the bake writes `L0` in its place (or the arm recovers `L0` from `E(z)` and the stored vector's `z`) | negative lobes gone, more contrast on bumps in shadow (Vibey's look) | mid: the look moves; Retail stays linear until it is matched |
| C7 | `accumulate.rs`, `finish.rs` | accumulate L2 (9 per channel) in float; at finish, least-squares project onto L1 over the upper hemisphere of the texel's frame (H4-equivalent), with Sloan's window only where the result goes negative, one window for all 3 channels | better bump response near grazing at no runtime cost | low; 20 extra floats a texel of working memory |
| C8 | `psh/wgsl.rs` (`lightmap_arm`), the live ambient's sampler | bicubic (4-tap B-spline) sampling of `ambient` and of the live `ambient'` under Vibey and Dynamic | 1x pages and the live page with one mip show texel steps that read as facets from close up | low; 3 more fetches a layer, so off in VR until measured |
| C9 | `live.rs` (`gather`) | after C2, smooth `o`, `b` and the shares over the 3x3 join by the same weights as C5, and raise `MAX_GATHER` only if a drag shows noise | F6, leftovers | low |
| C10 | `shade.rs` (`bake_page`) | trace hard rays only in shade texels whose 1x `V` is strictly between 0 and 1, or which differ from a neighbour; every other texel takes `V`'s bit | bake time: 17 M hard rays on 05a at 4x mostly confirm what `V` knows | low; thin casters are caught by the existing rule |
| C11 | `finish.rs` (`stitch`) | stitch the vectors too, turned into the world frame for the stitch and back | the stitch moves only `ambient` and `V`, so a seam keeps a bump-lighting step | low |

C1 to C4 are the faceting work: C1 alone for the shade layer; C2 and C3
together for the live bounce and the sky, one transport cache bump. C5 and
C10 are the time work.

For time, the bake's own phases (`phases` line in `run.log`,
[lab-bakes.md](../../../apps/cli/lab-bakes.md)) say where the 6 s goes.
Read them before choosing between C5 and C10. Job 0049 gives
"receivers, sun, paths, finish" 1.9 to 5.9 s a BSP
([2026-12-06-bundle-sizes.md](2026-12-06-bundle-sizes.md)); the transport
is separate and cached.

### Not adopted, with reasons

| Idea | Why not |
|---|---|
| L2 SH or SG layers | 2.25 to 3 times the bytes; the residual is smooth with the sun out |
| AHD stored directly | doesn't filter linearly; breaks `ambient' = ambient + E_live - E_ref` |
| DDGI for the world | baked visibility already exists; probes blur contact; adds a per-frame trace |
| Enlighten-style authored target meshes | no authoring; smooth-normal surfels (after C3) do the same job |
| OIDN now | a C++ dependency for what a native a-trous gives at our noise levels; revisit if C5 falls short |

### How to reproduce

Read the code at `61aeeaa616`: `shade.rs` lines 595 to 616 and 1141 to
1194 (F1), `transport.rs` 790 to 850 (F2), 176 to 200 and 544 to 575 (F3).
Slide and page numbers are as cited in "Sources".

### Sources

- Valve, McTaggart, Mitchell et al., SIGGRAPH 2006: <https://advances.realtimerendering.com/s2006/Mitchell-ShadingInValvesSourceEngine.pdf>
- Chen and Liu, Halo 3, SIGGRAPH 2008: <https://advances.realtimerendering.com/s2008/SIGGRAPH-Lighting%20of%20Halo%203.pdf>
- Habel and Wimmer, I3D 2010: <https://www.cg.tuwien.ac.at/research/publications/2010/Habel-2010-EIN/Habel-2010-EIN-paper.pdf>
- Pettineo, SG series parts 1 and 6: <https://therealmjp.github.io/posts/sg-series-part-1-a-brief-and-incomplete-history-of-baked-lighting-representations/>, <https://therealmjp.github.io/posts/sg-series-part-6-step-into-the-baking-lab/>
- Neubelt and Pettineo, SIGGRAPH 2015: <https://blog.selfshadow.com/publications/s2015-shading-course/rad/s2015_pbs_rad_slides.pdf>
- Iwanicki, The Last of Us, SIGGRAPH 2013: <https://history.siggraph.org/learning/lighting-technology-of-the-last-of-us-by-iwanicki>
- Iwanicki and Sloan, CoD:IW, SIGGRAPH 2017 (notes, slides 18, 62 to 78, 91, 105 to 107): <https://advances.realtimerendering.com/s2017/Precomputed%20Lighting%20in%20CoD%20IW_20_PPS.pdf>
- Roughton, Hemispheres, SIGGRAPH Advances 2024: <https://advances.realtimerendering.com/s2024/content/Roughton/SIGGRAPH%20Advances%202024%20-%20Hemispheres%20Presentation%20Notes.pdf>
- O'Donnell, Frostbite, GDC 2018: <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/gdc2018-precomputedgiobalilluminationinfrostbite.pdf>
- Apers, Edblom, de Rousiers, Hillaire, RTG ch. 23: <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/2019-ray-tracing-gems-chapter-23-apers-edblom-derousiers-hillaire.pdf>
- Hazel, non-linear L1: <https://grahamhazel.com/blog/2017/12/22/converting-sh-radiance-to-irradiance/>
- Sloan, Stupid SH Tricks: <https://www.ppsloan.org/publications/StupidSH36.pdf>; Deringing SH: <https://www.activision.com/cdn/research/Deringing_Spherical_Harmonics_PPS_V2.pdf>
- Hanika, RTG II ch. 4: <https://jo.dreggn.org/home/2021_terminator.pdf>
- Bakery manual: <https://geom.io/bakery/wiki/index.php?title=Manual>
- Unity directional mode: <https://docs.unity.com/en-us/engine/current/manual/lighting-overview/direct-and-indirect-lighting/lightmapping/configure-lightmapping-settings/directional>
- OIDN: <https://www.openimagedenoise.org/documentation.html>
- Schied et al., SVGF: <https://research.nvidia.com/publication/2017-07_spatiotemporal-variance-guided-filtering-real-time-reconstruction-path-traced>
- Martin and Einarsson, Enlighten, SIGGRAPH 2010: <https://advances.realtimerendering.com/s2010/Martin-Einarsson-RadiosityArchitecture(SIGGRAPH%202010%20Advanced%20RealTime%20Rendering%20Course).pdf>
- Silvennoinen and Lehtinen, SIGGRAPH Asia 2017: <https://arisilvennoinen.github.io/Projects/RTGI/index.html>
- Seyb et al., UberBake, SIGGRAPH 2020: <https://history.siggraph.org/?p=104375>
- Majercik et al., DDGI, JCGT 2019: <https://jcgt.org/published/0008/02/01/>
- Boulton, Halo 4, GDC 2013: <https://archive.org/details/GDC2013Boulton>
