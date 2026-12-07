# Research: real-time volumetric lighting against our froxel grid

Evidence for [dynamic-live-gi.md](../lighting/dynamic-live-gi.md), "Haze and shafts" and
"Slice 2: Atmosphere". Read 2026-12-07 at docs revision `e347c446a4`, public papers and
talks only (no leaked or leak-derived code). Reproduce by opening each URL; slide decks
were read as text (`pdftotext`, the PPTX's slide and note XML). Our code read:
`volumes.rs`, `volumes.wgsl`, `volumes_gpu.rs`, `frame_graph/volumes.rs`, `atmosphere.rs`,
`atmosphere.wgsl`, `cloud_shadow.rs` in `crates/engine/native-render/src/`.
A world unit is 3.048 m (`crates/apps/studio/src/play/vr_bench.rs`).

## Ours against the shipped systems

| | Ours (**Code**) | AC4 (Wronski 2014) | Frostbite (Hillaire 2015) | RDR2 (Bauer 2019) | Unreal (docs, cvars) |
|---|---|---|---|---|---|
| Grid | 160 x 90 x 64, `Rgba16Float` | 160x90x64 or x128 | 8x8 px tiles x 64 (4x4, 16x16 options) | 160x88x64 | 16 px cells x 64 slices |
| Range | 0.1 to 400 u (0.3 m to 1.2 km) | 50 to 128 m | not given | up to 160 m, artist-set, raymarch past it | 60 m default view distance (S) |
| Slices | pure exponential, far/near 4000 | exponential, "concentrated near the camera" | exponential | exponential | mixed: `exp2(slice / 32)` plus a near offset, "so they aren't all clustered at the near plane" |
| Density | one constant | 1 octave Perlin + height falloff | height fog, depth fog, local volumes, density textures | global + fog map + up to 32 volumes (clustered) + particles, wind noise | height fog + volume materials |
| Sun shadow | cascades, one HW 2x2 PCF a froxel; far 2048 map; cloud map | cascades downsampled 4x to an ESM (R32F 1024x256), box blurred | cascades | separate R16F shadow volume, temporally filtered, + cloud + terrain maps | CSM/VSM/static |
| Ambient | flat sky radiance everywhere | constant ambient; later SH sky/GI | one SH probe at the volume's centre | irradiance probe grid; "ambient intensity" per volume for interiors | sky light, DFAO-shadowed |
| Local lights | 16 chosen, all looped a froxel; local shadow if Ultra drew one | artist-flagged point lights, no shadows | tiled light lists; shadow maps and 32^3 volumetric shadow maps | clustered local lights | any count, shadowed costs 3x |
| Phase | HG g 0.7 (sun), g/3 (lamps), isotropic sky | art 2-colour gradient | HG, g averaged a froxel | several HG octaves, g falling each, + back-scatter floor | HG, "Scattering Distribution" |
| Jitter | xy in the middle half of the cell, z full; IGN hash + R2/golden step | none shipped; 1-sample jitter + reprojection after AC4 | Halton jitter, one offset per ray | blue noise | sub-voxel jitter a frame |
| History | in-scatter + extinction, weight 0.9, miss = 1 sample | (post-AC4) | weight 0.95 (5% new) | **none on scattered light**: material and shadow volumes only; dithered lookups + TAA | weight 0.9, 4 samples on a miss |
| Integration | `S (1 - e^-st dz) / st`, energy-conserving | Riemann sum | energy-conserving (introduced here) | slice march | as Frostbite |
| Transparents | untouched (drawn after the apply) | same volume, per pixel | per vertex, applied per pixel | forward look-up | per vertex by default, per-pixel option |
| Cost | unmeasured | 1.1 ms XB1 (light+density 0.43 ms); 1.6 ms at 2x | PS4 900p: 2.95 ms (8x8), 0.83 ms (16x16) | PS4: shadow vol 0.204, material 0.33, scattering 0.34 ms | ~1 ms PS4 High, ~3 ms GTX 970 Epic (8x voxels) |

## Sources

### Wronski, "Volumetric Fog", SIGGRAPH 2014 (AC4)
<https://bartwronski.com/wp-content/uploads/2014/08/bwronski_volumetric_fog_siggraph2014.pdf>

- Does: frustum-aligned volume (NDC xy, exponential z), inject density + light, 2D compute
  march front to back, one trilinear look-up and an FMA to apply, deferred and forward alike.
- Numbers: 160x90x64 (= a 720p surface's texels); range 50 to 128 m; 1.1 ms total on XB1,
  density+lighting 0.43 ms, every other pass under 0.2 ms; shadow cascades 4 x 1536^2
  downsampled 4x to an R32F ESM, separable box blur, "leaking ... wasn't noticeable" in media.
- Copy: an ESM or prefiltered shadow for the air (high-res cascades alias in froxels); skip
  froxels behind a tile's max depth (Hi-Z); bind the volume to transparents; height density.

### Hillaire, "Physically Based and Unified Volumetric Rendering in Frostbite", SIGGRAPH 2015
<https://www.slideshare.net/DICEStudio/physically-based-and-unified-volumetric-rendering-in-frostbite>,
<https://www.ea.com/frostbite/news/physically-based-unified-volumetric-rendering-in-frostbite>

- Does: V-buffer of media (scattering+extinction, emissive+g, both RGBA16F) voxelised from
  height fog, depth fog, local volumes and particles; light scattering per froxel from sun
  (cascades), SH probe and tiled local lights; temporal EMA; energy-conserving integration.
- Numbers: PS4 900p, 64 slices: 8x8 tiles 2.95 ms (local lights 1.1, sun +0.5, temporal +0.4),
  16x16 tiles 0.83 ms; volumetric shadow maps 32^3, 0.04 ms a spot, 0.14 ms a point; history
  95%; history skipped off-frustum.
- Open issues it names: trails from animated media and moving lights; velocity reprojection
  and neighbour clamping proposed, not solved; flicker of moving lights' shadows.
- Copy: the integration (ours has it); history miss handling; media sources as volumes.

### Bauer, "Creating the Atmospheric World of Red Dead Redemption 2", SIGGRAPH 2019 Advances
<https://advances.realtimerendering.com/s2019/index.htm> (slides `slides_public_release.pptx`, slides 42 to 57)

- Does: three froxel volumes (shadow R16F; material 2 x RGBA8; scattered light RGBA16F), a
  half-res raymarch past the grid (blue-noise origin, 1 ray in 2x2, 4-frame reconstruction,
  blue-noise dithered upscale), multi-octave HG with a back-scatter floor.
- Numbers: 160x88x64 to at most 160 m; PS4: cloud/fog map 0.04, cloud ESM 0.156, shadow
  volume 0.204, material 0.33, scattering 0.34, raymarch 1.31, reconstruction 0.232 ms; cloud
  shadow map 1 ray in 4x4 a frame.
- Key decision: **no temporal blending on the scattered light** ("ghosting for moving lights",
  "trailing ... in highly anisotropic fog when the camera moves"); history on the shadow
  volume and the media only. Interiors: material history uses wind velocity scaled down
  by a velocity-magnitude volume, else exterior fog leaks in.
- Copy: history on the sun's visibility, not the lit result; per-volume ambient scale for
  interiors; phase octaves + back-scatter floor.

### Unreal Engine volumetric fog
<https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine>;
cvar defaults <https://indxzero.github.io/ue544cvarwiki/articles/r.volumetricfog.historyweight>,
<https://indxzero.github.io/ue544cvarwiki/articles/r.volumetricfog.depthdistributionscale>,
<https://indxzero.github.io/ue544cvarwiki/articles/r.volumetricfog.gridpixelsize>

- Numbers: 16 px cells, 64 slices, `DepthDistributionScale` 32 with a 9.5 cm near offset,
  `HistoryWeight` 0.9, `HistoryMissSupersampleCount` 4; ~1 ms PS4 High; shadowed point/spot
  lights cost ~3x unshadowed.
- Known artefact in the docs: "fast-changing lights such as flashlights and muzzle flashes
  leave lighting trails"; the docs' fix is turning their volumetric scattering off.
- Copy: the mixed slice distribution; 4 samples on a history miss.

### Hillaire, "A Scalable and Production Ready Sky and Atmosphere Rendering Technique", EGSR 2020
<https://sebh.github.io/publications/egsr2020.pdf>, code <https://github.com/sebh/UnrealEngineSkyAtmosphere>

| LUT | Paper PC (GTX 1080) | Paper iPhone 6s | Ours |
|---|---|---|---|
| Transmittance | 256x64, 40 steps, 0.01 ms | 256x64, 40, 0.53 ms | 256x64, 40, **linear mu** |
| Multi-scattering | 32^2, 20 steps, 64 dirs, 0.07 ms | 32^2, 20, 0.12 ms | 32^2, 16 steps, 64 dirs |
| Sky-view | 200x100, 30 steps, 0.05 ms; quadratic latitude about the horizon | 96x50, 8 | 192x108, 24, **v = (1 - cos z) / 2** |
| Aerial perspective | 32^3 over 32 km, 30 steps, 0.04 ms | 32^2 x 16, 8 | 32^3 over 3000 u (9.1 km), 2 steps a slice |

- Total 0.31 ms at 720p on the 1080. Volumetric shadows need a march (32 samples, 1.0 ms)
  or a froxel grid; the AP LUT is unshadowed. Transparents take AP per vertex.
- Ours matches the model: `cs_multi`'s `L2 / (1 - f_ms)` with isotropic phase, `f_ms`
  without phase, the ozone tent at 25 km +-15, Cornette-Shanks Mie.
- Copy: Bruneton's transmittance mapping (below) and the sky-view's quadratic latitude, when
  something reads the sky-view.

### Bruneton and Neyret, "Precomputed Atmospheric Scattering", EGSR 2008 (and the 2017 code)
<https://inria.hal.science/inria-00288758>, <https://ebruneton.github.io/precomputed_atmospheric_scattering/>

- Transmittance at (r, mu) stored by `x_mu = (d - d_min) / (d_max - d_min)` (d the distance
  to the top), `x_r = rho / H`: more texels at the horizon. Every read goes through
  `u = 0.5/n + x (1 - 1/n)` so texel centres hold the end values.
- Copy both: our LUTs write `mu = 2 i / (n - 1) - 1` (centres at the ends) but read
  `u = (mu + 1) / 2` (no remap), up to half a texel off at the ends; and linear mu wastes
  texels near the zenith where nothing changes.

### Gjøl, "Low Complexity, High Fidelity: INSIDE" (GDC 2016) and "Banding in Games" (2016)
<https://loopit.dk/rendering_inside.pdf>, <https://loopit.dk/banding_in_games.pdf>

- Volumetric light raymarch at half res: 128 samples needed brute force, 3.2 ms; blue-noise
  offsets cut it to a few samples. IGN and Bayer "very hard to filter out moiré-like
  artefacts"; blue noise ~5% slower than IGN, far fewer samples.
- Banding: dither every 8-bit write; a triangular-PDF dither over 2 LSB removes the error's
  dependence on the signal that a 1 LSB uniform dither leaves.
- Copy: a tiled blue-noise texture for the froxel offset and the apply dither; triangular PDF.

### Supporting
| Source | What to take |
|---|---|
| Wolfe et al., "Spatiotemporal Blue Noise Masks", EGSR 2022, <https://research.nvidia.com/publication/2022-07_spatiotemporal-blue-noise-masks> (masks: GitHub NVIDIAGameWorks/SpatiotemporalBlueNoiseSDK) | blue in space and over frames: converges faster under an EMA than white or IGN + golden step; volumetrics is one of its demos |
| Drobot, "Improved Culling for Tiled and Clustered Rendering", SIGGRAPH 2017, <https://www.advances.realtimerendering.com/s2017/2017_Sig_Improved_Culling_final.pdf> | z-binning (min/max light id a depth bin, 2 x 16 bit); RDR2 uses it for its 32 fog volumes. Needed only past ~32 lights |
| Hillaire, "Physically Based Sky, Atmosphere and Cloud Rendering in Frostbite", SIGGRAPH 2016, <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016-pbs-frostbite-sky-clouds-new.pdf> | cloud shadow into the froxel sun term (ours does); time-sliced LUT updates |
| Jendersie and d'Eon, "An Approximate Mie Scattering Function for Fog and Cloud Rendering", SIGGRAPH 2023 talk, <https://research.nvidia.com/labs/rtr/approximate-mie/> | HG + Draine blend fitted to droplet size; ~95% match to tabulated Mie, beats HG mixes |

## Where ours contradicts the literature

| # | Ours (**Code**) | Literature | Effect |
|---|---|---|---|
| C1 | History on the lit in-scatter, weight 0.9, no rejection (`cs_inject`) | RDR2 refuses it for moving lights and anisotropic phase; UE and Frostbite name the trails as their open artefact | the flashlight, plasma bolt and shield-flash lights (merged `93dc7fc237`) trail ~10 frames; HG 0.7 haze smears when strafing |
| C2 | Slices pure exponential, 0.1 to 400 u: 17 of 64 slices inside 1 u (3 m), 35 inside 10 u; 25 u thick at 200 u | UE spaces them "so they aren't all clustered at the near plane"; AC4 and RDR2 reach 128 to 160 m | far shafts step in depth; near slices wasted (computed table below) |
| C3 | Sky fill `sky * vol.sky` at every froxel, unshadowed | AC4 adds GI to stop dark shadowed fog, but RDR2 needs per-volume ambient for interiors, Frostbite a probe, UE DFAO | Halo interiors fill with sky-blue haze; shafts through a window lose contrast |
| C4 | Sun visibility: one 2x2 PCF of the full-res cascades a froxel | AC4: downsample to a blurred ESM; RDR2: its own filtered shadow volume | shaft edges shimmer at 160 columns; with `vol.history 0` (captures) they alias |
| C5 | xy jitter only in the middle half of the cell (`* 0.5 + 0.25`) | UE, Frostbite: jitter over the whole cell | shaft edges keep a 160-column stair |
| C6 | IGN hash + golden step; apply dither IGN, uniform +-0.5 LSB | Gjøl: IGN leaves moiré, use blue noise; triangular PDF over 2 LSB; STBN | visible pattern in thin haze without a TAA to hide it (we have none) |
| C7 | Lamp falloff `(1 - t^2)^2` window, no inverse square, times `LAMP_GAIN` 150 (**Guess**) | Frostbite/UE inject the same light the surface receives (`sigma_s * p * E(x)`) | lamp volumes and lit walls disagree in brightness; one more guess dial |
| C8 | Lamps use HG(g/3) to show a cone from behind | RDR2: HG octaves + a back-scatter floor; the same medium has one phase | ad hoc; the haze's g and the lamp's differ for one medium |
| C9 | Transparents drawn after the apply take no haze | Wronski, Frostbite, Hillaire 2020: same volume, per vertex | water, glass and particles read un-fogged in hazy rooms |
| C10 | Doc says sky fill `/ 4pi`; code adds `sky` radiance directly (`light = grid.sky.rgb * medium.w`) | isotropic in-scatter of a uniform full sphere of radiance L is L; of a lit upper hemisphere only, L/2 | doc/code mismatch; the code is ~2x bright for a sky above a dark ground |
| C11 | Atmosphere LUT reads with no half-texel remap; transmittance in linear mu; sky-view linear in cos z | Bruneton's unit-range remap and horizon mapping; Hillaire's quadratic latitude | small bias at the LUT ends; coarse horizon (sky-view unread today) |
| C12 | History weight per frame | UE/Frostbite likewise, but at 30 to 60 Hz | at 90 to 120 Hz in VR the same 0.9 halves the time constant in seconds; noisier |

Matches the literature (keep): energy-conserving step (Hillaire 2015); grid size (AC4,
RDR2); HG for the sun; trilinear apply at the pixel's own depth (Wronski: no edge
artefacts); off-frustum history miss; the cloud shadow map in the sun term (Hillaire 2016,
RDR2); Hillaire 2020's model and LUT sizes; one grid over both eyes.

Slice spacing, ours against UE's formula with our near and far (`exp2(s/S)` form, near
offset 9.5 cm), computed:

| Spacing | First slice ends | Slices <= 1 u | <= 10 u | <= 50 u | Thickness at 5 u / 50 u / 200 u |
|---|---|---|---|---|---|
| Ours (pure exp) | 0.11 u | 17 | 35 | 47 | 0.7 / 6.1 / 25.4 u |
| UE form, S 32 | 3.4 u | 0 | 3 | 14 | 3.1 / 4.1 / 7.3 u |
| UE form, S 16 | 1.6 u | 0 | 6 | 23 | 1.4 / 3.4 / 9.9 u |
| UE form, S 12 | 1.1 u | 0 | 11 | 29 | 0.9 / 3.4 / 12.2 u |

## Ranked changes

| Rank | File | What | Why | Gain | Risk |
|---|---|---|---|---|---|
| 1 | `volumes.wgsl` `cs_inject`, `volumes_gpu.rs`, `volumes.rs` | Move the history off the lit result: keep an R16F sun-visibility volume (cascade/far map x cloud) with its own reprojected history (RDR2's shadow volume); evaluate phase, sky and lamps fresh every frame; drop the scatter history or keep it at <= 0.5 for the sun term only | C1, C4: no trails from the flashlight and plasma lights; no anisotropic smear; shafts still stable | the new lights stop ghosting; sun shafts as stable as today | 2 more R16F 160x90x64 textures (~1.8 MB each); lamps get noisier (fixed by 4 and 5) |
| 2 | `volumes.rs` `slice_depth`/`depth_slice`, `volumes.wgsl` `slice_depth`, `grid_uvw`, `previous_uvw` | UE's mixed spacing (`(exp2(s/S) - O) / B`), S about 12 to 16, near about 1 u; one function shared by inject, integrate, apply and reprojection | C2: 11 to 18 slices back to the far half; half the slice thickness at 200 u | sharper far shafts, less depth stepping, same cost | flashlight beam right at the muzzle falls in the first slice; the apply's fade before slice 0 covers it. Tests `slices_are_exponential_and_invert` change |
| 3 | `volumes.wgsl` sky term, new top-down map beside `cloud_shadow.rs`/the far sun map | Sky fill times a sky-visibility term: a top-down (zenith) depth map of the static BSP drawn once a BSP like `live_bounce`'s far map, `sky_vis = smoothstep` of the froxel's height under the roof; or the cluster's sky visibility from `.h2lb` | C3: interiors stop glowing sky-blue; shafts through windows read | large on Halo 2's interiors | a second map (1024^2 depth, 4 MB); overhangs read as roofs (acceptable for haze) |
| 4 | `volumes.wgsl` `froxel_hash`, `fs_apply` | Replace IGN with a 64x64 tiled blue-noise (STBN) texture indexed by froxel and frame; jitter xy over the whole cell; triangular-PDF dither over 2 LSB in the apply | C5, C6: no moiré without TAA; faster EMA convergence | cleaner thin haze and shaft edges | none worth naming; one more binding |
| 5 | `volumes.wgsl` `cs_inject` | On a history miss take 4 jittered samples (UE's `HistoryMissSupersampleCount` 4) | edges revealed by a turn start noisy for 10 frames | cleaner turns, VR head motion | 4x inject cost on miss froxels only |
| 6 | `volumes.wgsl` `lamp`, shared with the surface light WGSL | In-scatter from the same `E(x)` the surface shading uses for that light (its falloff, cone and function), phase applied, no `LAMP_GAIN` beyond `vol.lamps` | C7: lamp volume and lit wall agree; one guess gone | consistent look; fewer dials | brightness changes on every map; re-tune `vol.lamps` |
| 7 | `volumes.wgsl` `hg`, `lamp`, sun | One phase for the medium: RDR2-style two HG octaves (g, then g/2 at half weight) plus a back-scatter floor, or the HG+Draine fit; same for sun and lamps | C8: one medium, one phase; cones still read from behind | consistency, one dial less | look shifts; re-tune `vol.g` |
| 8 | `volumes.wgsl` inject, `volumes.rs` `Inputs` | Density: exponential height falloff from a base height, and the retail planar fog volumes (`engine::planar_fog`) injected as density, with optional wind-scrolled 3D noise (AC4: one octave Perlin) | the haze has no shape today; beams and lamps would light the level's own fog | big for fog-plane maps | planar fog is also drawn by `fog_quad`; needs one owner under Dynamic |
| 9 | transparent and particle pipelines | Bind the integrated volume; apply `c * T + L` per vertex (Frostbite, Hillaire 2020), additive blends `c * T` only | C9 | water, glass, plasma stop popping out of the haze | touches many retail-emulated shaders; do particles first |
| 10 | `volumes.wgsl` `cs_inject`, a 160x90 tile max-depth pass | Skip lighting froxels behind the tile's farthest depth (Wronski's Hi-Z early out); mark them history-invalid | indoors most froxels sit behind walls | likely 30 to 60% of inject (**S**, measure via `render.frame`'s "volumes grid") | disocclusion misses (rank 5 covers) |
| 11 | `volumes.rs` `grid_block` | History weight as a time constant: `w = exp(-dt / tau)`, tau about 0.1 s | C12 | same look at 30, 60, 120 Hz and in VR | none |
| 12 | `atmosphere.wgsl`, `atmosphere::model` | Bruneton's transmittance mapping and unit-range remap on every LUT write and read; Hillaire's quadratic latitude for the sky-view before anything reads it | C11 | horizon and sunset colour precision; the CPU model's 64x32 table gains most | must change the CPU `model` and the GPU passes together (tests compare them) |
| 13 | `dynamic-live-gi.md` | Fix the sky-fill line (`/ 4pi`) to what the code does, and decide hemisphere (L/2 + ground) or sphere | C10 | doc truth | none |

Not worth copying here: RDR2's raymarch past the grid (a Halo 2 level fits in 400 u;
the aerial LUT covers past it); z-binning (16 lights a view, `light_choice::LIT_CAP`);
Frostbite's volumetric shadow maps for particles (no extinction volume yet).

## VR notes

| Point | Source | For us |
|---|---|---|
| Froxel cost is fixed by the grid, not the resolution | Wronski 2014 | one grid over both eyes (`vol.vr`) costs the same as one view; only the apply doubles |
| UE's fog under instanced stereo has had one-eye and offset bugs | UE forum and issue tracker (UE-58981) | our cover grid is read through each eye's own lens in the apply (`fs_apply` uses `apply.*`), which avoids the offset class |
| History per frame at 90 Hz | rank 11 | set weight by time |
| Apply is full-screen per eye | ours | measure "volumes apply" under `vol.vr`; fold into an existing full-screen pass if it shows |

## Not verified

- Every cost on our GPU: none of ranks 1 to 12 is measured. The reference numbers are
  PS4/XB1/GTX-era and do not carry to an M1 Max.
- That the scene target the apply writes is 8-bit (`volumes.rs` comments say so); if it is
  linear `Rgba8Unorm`, dark haze bands more than the dither alone hides.
- Unreal's slice formula is read from a third-party cvar index of the source, not Epic's own.
- That a zenith depth map separates Halo 2 interiors from exteriors well enough (rank 3).
