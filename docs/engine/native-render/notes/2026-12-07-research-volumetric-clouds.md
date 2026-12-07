# Volumetric clouds that keep a painted look: research

Supports [clouds.md](../post/clouds.md) and follows [the Halo-style note](2026-12-07-halo-style-volumetric-clouds.md). Research, not a design. Base `ee5e846e93` plus the staged, uncommitted painted-shape work in the `rush/b8b84ffc` tree (`paint_at`, `painted_cloud`, `clouds_paint.wgsl`), read on 2026-12-07.

The owner's goal: Halo 2's painted cloud layers made volumetric. Keep the painted shapes and their fine texture (today they turn into blobs), make them taller, and keep them mostly about 70% see-through, with patches from opaque to clear.

## 2026-12-07: what the sources say, and what to change

### Sources

Public talks and papers only. The numbers are the authors' own, on their hardware.

| Source | What it does | Numbers | What to copy |
|---|---|---|---|
| Schneider, Vos, *Real-time Volumetric Cloudscapes of Horizon Zero Dawn*, SIGGRAPH 2015 [1] | 2.5D: a 2D weather map (R coverage, G precipitation, B type), height gradients per type, Perlin-Worley shape eroded by Worley detail, curl distortion. Beer-powder, HG silver lining. Cirrus are 2D scrolling layers | shape 128³, detail 32³, curl 128²; slab 1500 to 4000 m; 64 to 128 view steps, 6 cone light samples; 20 ms naive, about 2 ms after a quarter-res buffer updates 1 pixel in 16 a frame with reprojection (10x and more) | **"For the E3 trailer we overrode the weather system with custom textures. We painted custom skies for each shot."** A painted weather map is the documented way to art-direct. Keep cirrus 2D |
| Schneider, *Nubis: Authoring Real-Time Volumetric Cloudscapes*, SIGGRAPH 2017 [2] | Authoring: a cloud map (coverage, type) plus a weather state (skew, anvil, wind, density). Coverage applied as erosion: `remap(noise, coverage, 1, 0, 1)`. Height gradients from two remaps. In-scatter probability in place of powder. Multi-scatter `max(e^-d, 0.7·e^-0.25d)` | map about 100 km², 54 to 96 steps, 5 cone samples; 22 ms → 8.1 (LOD and step) → 3.34 (light only where dense) → 1.2 ms (horizon and depth culling) | **The noise animates and the coverage does not**, so "the general shapes do not change, but the details do". That is Halo's own motion: a fixed mask with the tile scrolling. Constants: `depth_p = 0.05 + lod_density^remap(h, .3, .85, .5, 2)`, `vertical_p = remap(h, .07, .14, .1, 1)^0.8` |
| Schneider, *Nubis, Evolved*, SIGGRAPH 2022 [3]; summarised in Nubis³ [4] | Two ways to model a cloud. A vertical profile: `profile = vertical × coverage`. An envelope: `profile = bottom × top × edge` gradients. Density is `saturate(noise − (1 − profile))`. Ambient `(1 − profile)^0.5` | Nubis noise is 128³ in four channels (Perlin-Worley plus three Worley octaves), 4.2 MB; 1.3 ms and 4.2 ms for the two cases shown | **The profile carries the authored shape and the noise only removes density where the profile is below 1.** The core keeps its shape. The ambient term comes free from the profile |
| Schneider, *Nubis³ (Nubis Cubed)*, SIGGRAPH 2023 [4] | Voxel clouds. The NVDF grid holds dimensional profile, detail type and density scale, with an SDF beside it. The authored profile is up-resed with noise: `ValueErosion(profile, noise) × density_scale`, then `pow(d, lerp(0.3, 0.6, scale⁴))` to sharpen. Wispy noise `lerp(r, g, profile)`, billowy noise `lerp(b, a, profile^0.25) × 0.3`. Light: dark edges, inner glow, ambient from a voxel light grid | NVDF 512×512×64 BC6, 16.8 MB, 8 m voxels; sampler 10 ms at 960×540 against 30+ ms on a dense grid; march 2.2 to 4 ms; 4 ms at 30 Hz, 2.1 ms at 40/60 Hz split (< 200 m at 480×270); light grid 0.1 to 0.2 ms every 8 frames | **Shape and opacity are separate channels** (profile, density scale). That is the owner's spec: the painted α gives the shape, a separate scale gives about 70% see-through. The noise's frequency follows the profile, coarse inside and fine at the rim |
| Hillaire, *Physically Based Sky, Atmosphere and Cloud Rendering in Frostbite*, SIGGRAPH 2016 [5] | Artists paint a weather texture (R density, G type), and a type texture indexed by (type, height) gives density and erosion amount (0 smooth to 1 fully eroded). Energy-conserving step. Dual-lobe HG. Wrenninge octaves. Ambient from an SH probe, weighted bottom to top over `[a, 1]`. Cloud shadow baked to a 2D texture | Xbox One: 0.91 ms at 720p, 1.6 ms at 1080p; half res, 16 samples a pass, N = 2, temporal blend of jittered samples | **Erosion per height as a painted curve.** Use `a ≤ b` in the octaves to conserve energy. 16 jittered steps with a temporal blend is enough for soft media |
| Wrenninge, Kulla, Lundqvist, *Oz: The Great and Volumetric*, SIGGRAPH 2013 [6] | Multiple scattering as octaves: extinction × aⁱ, contribution bⁱ, eccentricity cⁱ | defaults N = 8, a = b = c = 1/2 | Already ours (4 octaves, a 0.4, c 0.5). Raising b flattens shading. That suits a painting |
| Bauer, *Creating the Atmospheric World of Red Dead Redemption 2*, SIGGRAPH 2019 [7] | A world cloud map (two layers) built from masks, noise, weather and time of day. A 1×128 height LUT per weather (RGB: shape low, high, noise softness). `density = smoothstep(shape + lut.xy, c)`, then `rescale(noise, lut.z, density)`. Two direct-light octaves. A cloud ESM. Ambient from a paraboloid of the sky, weighted towards the sun | map 512² R16G16 over about 32×32 km; ESM 768² R16F, 6 mips, blurred; PS4: raymarch 1.31 ms, reconstruction 0.23, ESM 0.16, map 0.04; HG g 0.8 for cloud; cirrus at about 8 km is one 2D lookup | **The noise's softness is a per-height knob (`lut.z`).** Masks times noise make the map. The shadow map is blurred so a veil's shadow stays soft |
| Patry, *Real-Time Samurai Cinema* (Ghost of Tsushima), SIGGRAPH 2021 [8] | Clouds marched into a hemispherical paraboloid (RGB11F: Mie, Rayleigh, transmittance), lit later by sky LUTs. Density is cut where the texel's footprint is large (density AA). HG g blends from −0.15 to 0.85 by `T_light × T_segment`. Backscatter is scaled 2.16 for multiple scattering, and **no powder heuristic** | 768² paraboloid; three textures: two blended while scrolling, one rebuilt over 60 frames | **A sky at infinity can be marched once into a direction map and amortised.** Halo's MP clouds are effectively at infinity. Thin media get dark edges and silver linings from the g blend, not from powder |
| Unreal Engine, Volumetric Cloud docs [9][10] | A material evaluated per sample. Conservative density (X ≤ 0 skips the costly material; a top-down 2D texture is the docs' example). Layout masks. Beer shadow maps or a ray-marched shadow. Multi-scatter octaves 0 to 2 (one advised for games) with contribution and occlusion | `r.VolumetricRenderTarget` mode 0 traces at quarter res, reconstructs at half; mode 1 traces at half for ground views | **Test the cheap 2D mask before the 3D noise.** Mode 1 (half res) is the ground-view setting, which is ours |
| Toft, Bowles, Zimmermann, *Optimisations for Real-Time Volumetric Cloudscapes*, 2016 [11] | Jittered, analytically integrated steps plus TAA in place of partial pixel updates | similar result at 1/16 of the steps | Few large, jittered steps suit low-σ veils |
| Ang et al., *The Technical Art of Sea of Thieves*, SIGGRAPH 2018 Talks [12] | Art-directed clouds with no raymarch: meshes drawn off-screen, quarter res, Gaussian-blurred RGB, box-blurred depth, composited with a distortion map. Low and high noise blended by distance. Distant clouds get an alpha threshold for a graphic edge | quarter res | **The style is picked per distance at composite.** Detail added at full res after a soft low-res body |
| Genshin Impact, Ghibli-style NPR | No primary talk found. A community thread [13] reports layered cards and quads composited into one sky | none | Not used as evidence |
| Häggström, *Real-time rendering of volumetric clouds*, Umeå 2018 [14] | Thesis record found. The full text did not download (the server stalled at 2 MB) | not read | Nothing taken |

### What the sources agree on

| # | Lesson | From |
|---|---|---|
| 1 | The 2D map holds the shape. The 3D noise erodes only where the profile is below 1 (`saturate(noise − (1 − profile))`), so an authored core survives | [2][3][4][5][7] |
| 2 | Shape and opacity are separate dials: profile against density scale | [4] |
| 3 | The map stays fixed and the detail moves. The cloudscape keeps its composition | [2], Halo's tile over its mask |
| 4 | The noise's softness and frequency follow height and profile: fine at the rim, coarse in the core | [4][5][7] |
| 5 | Thin media need neither powder nor many octaves. A depth-driven phase gives dark edges and silver linings | [8][9] |
| 6 | Soft media march with few jittered steps and a temporal blend. The resolution must stay at or below the finest authored texel | [1][5][11] |
| 7 | A sky at infinity can be marched into a direction map and amortised over frames | [8], Nubis "volumetric skybox" [4] |

### The staged painted shape against the sources

The staged code already follows lessons 1 to 3. The painted layers alone go into a 512² paint cube, `u` is the painting's luma over its typical cloud plus `paint_detail · (m − blurred)`, `α = mix(mean·smoothstep(0, .2, u), u^g, spread)` with `g = ln(mean)/ln(.5)`, and each column holds `τ = −ln(1 − α)` in a soft profile. What the sources flag:

| Aspect | Staged code | Sources | Verdict |
|---|---|---|---|
| Projection | vertical column: the cube along `(w.xy, slab middle)` from the origin | 2D maps are world-space top-down [1][5][7]; Halo's mask is a direction at infinity | **The cause of the blobs once the slab is tall.** See below |
| Shape vs opacity | α from `u`; the top from α (`paint_top`); τ normalised per column | separate profile and density scale [4] | good |
| Column top | `paint_top(α)` per texel, α including the high-pass detail | envelope from smooth gradients [3] | tops as noisy as the texture: needle pillars. Use the blurred value |
| Erosion | 3D detail on the vertical profile only (`erode(paint_profile(hn), d, …)`) | `saturate(noise − (1 − profile))`, with the profile also falling off at the 2D edge [3][4] | fine. The painted edge already fades by α |
| Steps | the procedural march's: fine `max(dt0, 1% of t)`, 6 light samples | 16 jittered [5]; 1/16 [11] | at σ ≈ 3.6e-4 a unit the steps can be 5 to 10 times longer |
| Light | `multi` 0.9, `powder` 0, an analytic column shadow `paint_light_depth`, the ambient probe fetch 150 units up | Nubis ambient `(1−profile)^.5` [3]; Patry g blend [8] | the ambient fetch can be analytic from the column's τ above |
| Motion | the cube is redrawn every 20 frames (`PAINT_REFRESH`) | two blended textures [8] | the tile scroll steps visibly at 20 frames |
| Shadow pass | `fs_cloud_shadow` calls `weather_at(w)`; `weather_at` takes `(w, foot)` | | **WGSL arity error in the staged tree**: the module will not compile. `weather_at(w, len)` |

#### Why tall columns turn the painting into blobs

```
 eye ≈ origin                 vertical columns              radial (from the origin)
                               ┌──┬──┬──┬──┐ 4200            ╲  ╲  ╲  ╲   4200
 view ray at 45° ──────────▶   │  │╱ │  │  │                  ╲  ╲  ╲  ╲
                               │ ╱│  │  │  │                   ╲ ╱╲  ╲  ╲
                               │╱ │  │  │  │ 2600   ray ──▶    ╲╱  ╲  ╲  ╲  2600
                     crosses many columns: smears            stays in one painted texel
```

A ray from the eye crosses `thickness / tan(e)` of ground in the slab. Each vertical column looks the painting up at the slab's middle, so one pixel averages a band of the painting. Slab 2600 to 4200 (the staged multiplayer item), cube texel 0.176° (512² face):

| Elevation | Painting smeared into one pixel, vertical | In cube texels | Radial, eye 150 units off the origin | Opacity of a 0.3 column along the ray |
|---|---|---|---|---|
| 75° | 6.7° | 38 | 1.2° | 0.31 |
| 60° | 11.7° | 66 | 0.9° | 0.34 |
| 45° | 13.6° | 77 | 0.6° | 0.40 |
| 30° | 12.0° | 68 | 0.3° | 0.51 |

The mask's texel is about 1.4° and the tile's about 0.18° (the earlier note). A 7 to 14 degree smear erases the tile's texture and blurs the mask's shapes. The opacity also climbs with `1/sin(e)`, so the averaged band turns into a uniform, denser veil. Those are the blobs. A 400-deep slab smeared a quarter as much, which is why tallness exposed it.

### Recipe: the painted layer as the weather map

| Step | Formula | Cost a sample | From |
|---|---|---|---|
| Direction | `dir = normalize(w − O)`, `O` the map's origin at the ground. The cube along `dir` at the footprint's level. Seen from `O`, every point on a ray reads one texel | same 2 cube fetches | [8], Halo's dome |
| Value | `u = 0.5·gain·(m + k·(m − m_blur)) / typical` (staged). The high-pass `m − m_blur` is the tile's texture; `m_blur` (2 to 3 levels down) is the shape | as now | [4] wispy/billowy by profile |
| Opacity | `α = Q(u)` from the painting's own histogram: the stats pass bins `u` over cloudy directions (32 bins), and the curve puts the bins' median at `paint_mean` (0.3: 70% see-through), the top `paint_opaque_share` (about 5%) at 0.985, and the bottom `paint_clear_share` at 0. Clear where `u ≤ 0.01` | 1 table read (uniform) | [4] density scale; the owner's spec as a distribution |
| Height | top `= mix(0.3, 1, smoothstep(0, .6, α_blur))` of the slab, base `= 0.15·(1 − α_blur)`. The low-frequency value shapes domed banks; the fine texture never moves the surface | 0 (blur already fetched) | [3] envelope |
| Profile | `P = smoothstep(base, base + .2, hn) · (1 − smoothstep(.45, 1, hn))` (staged), times the 2D edge `smoothstep(0, .2, α_blur)` | 0 | [3] |
| Erosion | `ρ = saturate(n − (1 − P))`, with `n = lerp(wisps, billows, P^0.25)` from the detail volume [4]. Detail tile at most the painting's texel at the slab (about 10 units overhead), so it frays only below the painting's scale. Then `pow(ρ, 0.45)` to keep the core | 1 detail fetch, near only | [3][4][7] |
| Extinction | `σ = τ(α) · sin(e_O) / (thickness · ∫P)`, `e_O` the elevation of `dir`. The ray's optical depth from `O` equals the painting's at every elevation. A `paint_slant` dial runs from 0 (physical, `sin` dropped) to 1 | 0 | Halo is flat at infinity |
| Sun | `T_sun = e^(−τ_above / max(sun_z, 1/4))` (staged `paint_light_depth`, the column above along `dir`), plus 2 short light samples for the eroded rim | 2 fetches (now 6) | [2] cone; [8] |
| Phase | `g = mix(−0.15, 0.85, T_sun · T_step)`; backscatter × 2.16; powder 0 | 0 | [8] |
| Multi-scatter | 2 octaves, `a ≤ b`, b = `multi` (0.9 for the veils), or Nubis `max(e^−d, 0.7·e^−0.25d)` | half of 4 octaves | [2][5][6] |
| Ambient | `sky_top · mix(ambient_bottom, 1, hn) · (1 − P)^0.5 · e^(−0.8·τ_above)` with the sky cube's upper hemisphere and horizon ring as top and bottom | drops the 150-unit probe fetch | [3][5][7] |
| Colour | the staged paint grade: the ramp by lit share, tinted by the cube's lobe | as now | earlier note |
| March | 12 to 16 jittered steps across the painted slab (σ·dt ≤ 0.04 at dt 100), reprojected. Half-res trace (0.13° at 1080p) stays under the cube's 0.176° | about 1/4 of the fine steps | [5][11] |
| Motion | redraw one cube face a frame (a 6-frame cycle), or two cubes blended by the tile's scroll phase | 1 face of 512² a frame | [8] |

Cost against the staged march, estimated, not measured. Fewer fine steps (about 4x), 2 light samples in place of 6, and no ambient probe fetch put the painted slab's march near a quarter of the staged one at 1600 deep. The cube fetches stay. The histogram adds 32 atomics in the existing stats workgroup every refresh.

### Ranked change list

| # | File | What | Why | Risk |
|---|---|---|---|---|
| 1 | `clouds.wgsl` `fs_cloud_shadow` | `weather_at(w, len)` | the staged module has a WGSL arity error and will not compile, so clouds and the cloud shadow fail | none |
| 2 | `clouds.wgsl` `paint_at`, `paint_sigma`, `paint_light_depth`; `clouds::light` twins | radial lookup `normalize(w − O)`, and σ times `sin(e_O)` under a `paint_slant` dial | removes the 7 to 14 degree smear (the blobs) and the `1/sin` opacity climb; the painting holds at any thickness | columns lean outward (unseen from inside a map); a far eye drifts about 1° at 150 units; the shadow map leans too |
| 3 | `paint_top`, `painted_cloud` | top and base from the blurred value, not α | needle pillars become domed banks; the texture carves density only | low |
| 4 | `march_layer` | painted-slab step: 12 to 16 jittered steps across the slab; 2 light samples; analytic ambient | the slab is 4x deeper than the veils were; the cost stays flat | banding if the jitter or history fails; check in motion |
| 5 | `clouds_paint.wgsl` `cs_paint_stats`, `paint_opacity` | 32-bin histogram, quantile curve; dials `paint_opaque_share`, `paint_clear_share` | "mostly 70%, patches 0 to 100%" holds for any painting, whatever its histogram | the earlier note's tests change shape |
| 6 | `sun_scatter`, `powder_dim` (painted path) | Patry g blend and the 2.16 backscatter; 2 octaves | right for τ ≤ 1 veils, and cheaper | the procedural path keeps its own; two light models to tune |
| 7 | `clouds.rs` `PaintCube` | one face a frame, or two cubes blended | removes the 20-frame step in the tile's drift | 7 MB more for a second cube |
| 8 | `clouds.wgsl` `fs_composite` | optional full-res detail: alpha × `(m/m_blur)^k` from the cube | the tile's texture at full res over a half-res body [12] | an outline where the history disagrees |
| 9 | new mode in `clouds.rs` | for maps whose cloud is far above all geometry, march the painted volume from `O` into a cube over 16 frames, and composite per pixel | near-zero per-frame cost, exact painting (Tsushima [8]) | no parallax (about 1.7° across a 100-unit map: negligible), not for Delta Halo or Ascension |

Steps 1 to 3 fix the look. Step 4 pays for the height. Step 5 makes the opacity spec exact.

Not measured: every number here other than the sources' own. The smear table is geometry (`python3`, slab 2600 to 4200, texel `90°/512`, the eye 150 units off along the ray's azimuth).

### Sources

1. https://www.advances.realtimerendering.com/s2015/The%20Real-time%20Volumetric%20Cloudscapes%20of%20Horizon%20-%20Zero%20Dawn%20-%20ARTR.pdf
2. https://advances.realtimerendering.com/s2017/Nubis%20-%20Authoring%20Realtime%20Volumetric%20Cloudscapes%20with%20the%20Decima%20Engine%20-%20Final%20.pdf
3. https://advances.realtimerendering.com/s2022/SIGGRAPH2022-Advances-NubisEvolved-NoVideos.pdf (formulas as quoted in [4]; summary https://www.guerrilla-games.com/read/nubis-evolved)
4. https://advances.realtimerendering.com/s2023/Nubis%20Cubed%20(Advances%202023).pdf (summary https://www.guerrilla-games.com/read/nubis-cubed)
5. https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016_pbs_frostbite_sky_clouds.pdf
6. https://fpsunflower.github.io/ckulla/data/oz_volumes.pdf
7. https://advances.realtimerendering.com/s2019/slides_public_release.pptx (course page https://advances.realtimerendering.com/s2019/index.htm)
8. https://www.advances.realtimerendering.com/s2021/jpatry_advances2021.pdf
9. https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-cloud-component-in-unreal-engine
10. https://dev.epicgames.com/documentation/unreal-engine/volumetric-cloud-material-in-unreal-engine
11. https://arxiv.org/abs/1609.05344
12. https://history.siggraph.org/wp-content/uploads/2022/09/2018-Talks-Ang_The-Technical-Art-of-Sea-of-Thieves.pdf
13. https://threadreaderapp.com/thread/1659208008491208704.html (community, not primary)
14. http://urn.kb.se/resolve?urn=urn:nbn:se:umu:diva-149700
