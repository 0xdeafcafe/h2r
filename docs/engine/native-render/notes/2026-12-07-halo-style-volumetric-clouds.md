# Halo-style volumetric clouds: research and proposal

Supports [clouds.md](../post/clouds.md). Research and a proposal, not a design. Nothing here says what the code does today. Base `93befb5b64`.

## 2026-12-07: why ours look so different, and how to make Halo's painted clouds volumetric

The owner: our volumetric clouds "look SO different to halo clouds. how can we make the halo clouds style be volumetric".

### What Halo 2's clouds are

A painted cloud layer is a sky part with a `two_alpha_clouds` or `sky_two_alpha_clouds` shader. It draws `mask × tile` in colour and alpha (`scenario_edit::scene::mask_plan`):

```
  mask (stage 1)                 tile (stage 2)                 dome (behind)
  256² once over the dome        256² tiled ~8x, scrolling      painted panorama
  RGB: the clouds' colour        the photo cloud texture        horizon banks,
       and shading               (cumulus / stratocumulus)      haze, mountains
  A:   where the cloud is
          └──────────── × ────────────┘
                        │ alpha blend over the dome, at infinity
                        ▼
              soft translucent veil, no parallax, no sun lighting
```

Exported with `h2 bitmap <map> <tag> --out` to `$RUSH_KEEP/lab/clouds-ref/` (retail pictures, not committed; contact sheet `sheet.webp`). Each bitmap measured in display values (an `ffmpeg` decode to RGBA, then plain Python): luma mean and standard deviation, the mean step between neighbouring texels (`grad`, softness: lower is softer), the mean alpha, and the mean colour of the darkest, middle and brightest thirds of texels.

| Map | Bitmap | Size | Luma (sd) | grad | Mean α | Dark / mid / bright colour |
|---|---|---|---|---|---|---|
| Coagulation | `coag_cloudcover_mask` | 256² DXT5 | 0.76 (0.13) | 0.025 | 0.25 | 0.59 0.62 0.64 / 0.76 0.79 0.81 / 0.88 0.90 0.91 |
| | `coag_cloudtile` | 256² Y8 | 0.98 (0.04) | 0.008 | (Y8) | near white, thin grey wisps |
| Zanzibar | `clouds_low_mask` | 256² DXT5 | 0.67 (0.13) | 0.003 | 0.19 | 0.52 0.51 0.51 / 0.71 0.68 0.64 / 0.86 0.82 0.73 |
| | `clouds` (tile) | 256² DXT1 | 0.79 (0.08) | 0.014 | 1 | 0.70 0.71 0.73 / 0.76 0.78 0.81 / 0.85 0.88 0.91 |
| | `sky_dome` | 512² DXT1 | 0.50 (0.14) | 0.006 | 1 | fisheye: blue zenith, ring of pink-lit cumulus at the horizon |
| Headlong | `clouds_low_mask_bridge` | 256² DXT5 | 0.39 (0.07) | 0.005 | 0.25 | 0.39 0.30 0.25 / 0.49 0.37 0.29 / 0.63 0.43 0.27 |
| | `nm_clouds` (tile) | 256² Y8 | 0.58 (0.09) | 0.014 | (Y8) | grey |
| | `ec_misty_mask` | 128x32 | 0.50 (0.05) | 0.005 | 0.18 | amber band |
| | `nm_sky_dome_color` | 1024x256 | 0.46 (0.11) | 0.008 | 1 | dusk panorama, amber cloud banks |
| Burial Mounds | `moon_layer_mask` | 128² DXT5 | 0.50 (0.09) | 0.004 | 0.11 | one soft blob, 0.59 0.42 0.36 / … / 0.76 0.57 0.45 |
| | `moon_layer_tile` | 256² DXT1 | 0.45 (0.08) | 0.016 | 1 | 0.43 0.35 0.26 / 0.52 0.42 0.30 / 0.63 0.53 0.41 |
| | `sky_dome` × `sky_dome_color` | 1024x256 | 0.58 (0.11) | 0.012 | 1 | grey cloud panorama times a sunset gradient |
| Containment | `sky_shq_stormcloud_noon` | | | | 0.12 | not on our disc image (`maps/containment.map` missing); the item's notes: a grey tile under a noon mask, one storm patch |

The style, read from the bitmaps and the both-sets frames
(`$RUSH_KEEP/lab/frames-12-06/coagulation-oneset-clouds.jpg`, left column):

| Trait | Halo 2 painted | Our layer (multiplayer item, v6) |
|---|---|---|
| Opacity | veils: mean α 0.11 to 0.25, so column optical depth `τ = -ln(1-α)` about 0.1 to 0.3 | bodies: `density` 0.03 × `thickness` 120 gives τ up to 3.6 (T 0.03); Delta 0.06 × 1100 |
| Edges | blurred: grad 0.003 to 0.025; a 256² mask over the dome is about 1.4° a texel, magnified | cut: density full from 0.3 of the eroded cloud (`EDGE`), then the edge noise frays it into hard strands; reads as paper cut-outs |
| Shapes | fields, not objects: a mask region filled with a photo's stratocumulus texture, with internal grey mottling | discrete objects (decks or towers) on clear blue |
| Light | baked into the pictures; no sun direction; the shading is the photo's own | sun-lit side and shadowed side, white tops |
| Contrast | luma sd 0.07 to 0.13 | lit rims 0.5 to 0.68 against bellies 0.32 to 0.36 (the 12-06 note); white tops |
| Colour | tinted to the dome: blue-grey (Coagulation), cream (Zanzibar), amber (Headlong), brown-orange (Burial Mounds) | white sun on white cloud, the sky cube's ambient |
| Height | at infinity: no parallax | a slab at 3000 units |
| Motion | the tile drifts under a fixed mask: texture moves, regions stay | the whole weather drifts |
| Horizon | domes have painted banks (Zanzibar's ring, Headlong's and Burial's panoramas) | fades out below `horizon_fade_deg` |

So "Halo clouds" are thin, soft, low-contrast, sky-tinted veils whose shape is a photograph and whose light is painted. Our layer is a physically lit, opaque, crisp cloudscape (Horizon Zero Dawn's target). Every v1 to v6 change pushed it further that way (crisper `EDGE`, denser, `full_res`).

### Research

| Source | What it gives us |
|---|---|
| Schneider, Vos, "The Real-time Volumetric Cloudscapes of Horizon Zero Dawn", SIGGRAPH 2015 Advances [1] | the 2.5D model we already have: a 2D weather map (coverage, precipitation, cloud type), per-type height gradients (stratus, stratocumulus, cumulus), Perlin-Worley shape plus Worley erosion, Beer-powder for dark crevices, Henyey-Greenstein silver lining; high cirrus kept as 2D layers |
| Schneider, "Nubis: Authoring Real-Time Volumetric Cloudscapes with the Decima Engine", SIGGRAPH 2017 Advances [2] | authoring: art-directed cloud maps and type gradients drive the volume; the volume follows the 2D map rather than the noise deciding |
| Schneider, "Nubis, Evolved", SIGGRAPH 2022 Advances [3] | a profile field (0 at a cloud's edge, 1 deep inside) that shapes density and drives cheap ambient and internal-light terms; fly-through clouds |
| Schneider, "Nubis³", SIGGRAPH 2023 Advances [4] | voxel clouds as volumetric skyboxes; approximations for dark edges and inner glow; fluid-sim modelling (out of scope for us) |
| Hillaire, "Physically Based Sky, Atmosphere and Cloud Rendering in Frostbite", SIGGRAPH 2016 PBS course [5] | energy-conserving step integration, Wrenninge's octave multi-scattering, sky ambient as a top and bottom term from the sky probe, a cloud shadow map; artist-placed cloud layers with their own weather textures |
| Wrenninge, Kulla, Lundqvist, "Oz: The Great and Volumetric", SIGGRAPH 2013 [6] | the multi-scattering octaves (attenuation `a`, contribution `b`, eccentricity `c`) as art dials: raising `b` flattens a thick cloud's shading, which is the Halo look |
| Bauer, "Creating the Atmospheric World of Red Dead Redemption 2", SIGGRAPH 2019 Advances [7] | one world-wide cloud map (two layers' density) from weather and time of day; near and far marched differently; clouds share the sky's colour through one atmosphere model |
| Unreal Engine Volumetric Cloud component and material [8][9] | art direction through 2D layout textures (`Layout_GlobalCloudMask`, a height-profile texture), `Cloud_AlbedoColor`, multiscatter contribution, occlusion and eccentricity dials; a cloud shadow map in place of a second march |
| Ang, "The Technical Art of Sea of Thieves", SIGGRAPH 2018 Talks [10] | stylised art-directed clouds without raymarching; far clouds get an alpha threshold for a graphic edge: the look is chosen per distance, not inherited from physics |
| Stylized Station thread on stylised and volumetric skies (Genshin Impact and others) [11] | community breakdown, not a primary source: stylised games keep far sky clouds as 2D cards composited into one sky, and use volumes where parallax matters |
| Heckel, "Real-time dreamy cloudscapes with volumetric raymarching" [12] | a soft, low-density, ambient-dominated march reads painterly; hard edges come from density, not from the march |
| thatgamecompany, "Art of Sky: Children of the Light", GDC 2020 [13] | no public cloud tech; the art talk is about art direction (palette first, tech serves it) |

Three lessons apply to us:

1. **The 2D map leads, the noise follows** [2][8][7]. Our weather map is procedural; Halo's painted mask is a hand-made weather map we already own, one per sky.
2. **Opacity and edge softness are art dials, not physics** [10][12][6]. Halo's veils are τ 0.1 to 0.3 with blurred edges. Matching that is a density and edge change, not a new renderer.
3. **Colour comes from the sky** [5][7][9]. Halo bakes it into the mask's RGB; a volume can take its albedo and its shadow and lit tones from the same texels.

### Proposal (not built)

```
 bake, once a map load                                    every frame
 ┌────────────────────────────────────────┐   ┌────────────────────────────────────────┐
 │ replay the painted parts into a cube    │   │ march (existing)                        │
 │  writing their mask UV and tile UV      │   │  cover, τ target  ← paint cover map     │
 │ project onto the cloud plane            │──▶│  shape × tile luma (scrolled like retail)│
 │  → paint cover map: α, τ target, type   │   │  soft edge, high multi, low sun         │
 │  → paint tint map: rgb, tone            │   │ grade: colour = paint tint × tone ramp  │
 └────────────────────────────────────────┘   │ painted layer kept below ~20°, crossfade │
                                              └────────────────────────────────────────┘
```

#### (a) Weather and type from the painted layer

| Step | How |
|---|---|
| UV bake | replay the item's `painted_clouds` parts through `Walk::sky_cube`'s face loop into a second cube (128² faces), with an output that writes the parts' stage-1 UV (mask) and stage-2 UV (tile) instead of colour, α 1 where the part covers. Exact for any sky mesh; no per-sky projection maths |
| Plane projection | a compute pass fills a 512² map over the cloud plane centred on the map's origin, extent `max_distance`: each texel's direction from the origin at the layer's mid height looks up the UV cube, then samples the mask bitmap there |
| Channels | r: cover = mask α; g: type from the mask's tone (bright, dense areas taller: `type = mix(0.15, 0.6, luma)`), b: height jitter from a low octave of the mask's luma; a: τ target `-ln(1 - min(α · opacity, 0.95))` |
| Density | `σ = τ_target / (thickness · ∫profile)` times the shape noise normalised to mean 1, so a column's opacity matches the painting (Coagulation: mean τ about 0.3, not 3.6) |
| Tile | the tile bitmap through the UV cube's tile UV, scrolled by the shader's own transform, multiplies density (`paint_tile`): the retail photo's mottling becomes density variation, moving as retail moves it |
| Repeat | the paint map is not tiled: clamp, and the procedural weather takes over past its extent (`paint` mixes them) |

Parallax error at the seam: a player 200 units off the origin, cloud 20000 away, about 0.6°. Under a texel of the mask.

#### (b) Colour from the painting

| Term | Source |
|---|---|
| Albedo tint | the mask's RGB (times the tile's, for DXT1 tiles) at the column, stored unpremultiplied in a second 512² map |
| Tone ramp | three tones per map from the measured terciles (table above): shadow, mid, lit. The march's light, as a 0..1 lit fraction `s` (sun term over sun plus sky), picks along the ramp, like a gradient map. Coagulation: 0.59 0.62 0.64 → 0.88 0.90 0.91 |
| Sun side vs away | the sky cube's lobe hue (`sun_hue`) multiplies the lit tone, its opposite azimuth's blurred texel the shadow tone, weighted by the phase's forward lobe: Headlong's and Burial's warm side comes from their own domes |
| `paint` grade | `colour = mix(volumetric colour, tint × ramp(s), paint)`; at 1 the clouds carry Halo's colours exactly and the volume only adds parallax, form and a soft self-shadow |

#### (c) Shape per Halo style

| Style | Maps | Layer | Shape |
|---|---|---|---|
| Veil field (altostratus with stratocumulus mottling) | Coagulation, Beaver Creek, Containment | altitude 2500 to 3500, thickness 300 to 500 | deck 1, style 0.6, shape 6000, detail 800, `edge` 0.2, `streak` 2, tile mottling 0.6 |
| Soft cumulus field | Zanzibar, Dune | 1500 to 2500, thickness 600 | deck 0.6, style 0.3 (billows), shape 3000, detail 500, `edge` 0.3, type from the mask 0.4 to 0.7 |
| Smog and dusk stratus | Headlong | 1800, thickness 400; the mist band stays painted | deck 1, style 0.9, stretch 4, streak 6, shape 8000, `edge` 0.1, no towers |
| Broken dusk altocumulus | Burial Mounds | 3000, thickness 250 | deck 0.8, style 0.5, shape 2500, detail 400, tile mottling 0.8 |

All with `full_res` off: soft edges need no per-pixel march, which takes about three quarters off the march's cost against the shipped thin items.

#### (d) Lighting

| Change | Why | Value |
|---|---|---|
| Soft shell: `EDGE` an item field `softness` (0.3 today) | the 12-06 v6 note made edges crisp on purpose; Halo needs the blur back | 0.8 to 1.0 for the Halo items |
| High multi-scatter contribution | flattens a thick cloud's shading [6][9] | `multi` 0.9 |
| Powder off | no dark crevices in a painting | `powder` 0 |
| Weak sun, strong sky | Halo's light is the dome's | `sun_strength` 0.3 to 0.5, `sky_strength` 4 |
| Bellies near tops | painted shadow tone is 0.67 to 0.8 of lit | `ambient_bottom` 0.9 |
| Contrast squeeze | target luma sd about 0.1, as the masks | `contrast`: luma pulled toward the tile's mean, `L' = m + contrast · (L - m)`, 0.4 |
| Silver lining small | a narrow glow round the sun only | `silver` 0.2 |

#### (e) Painted vs volumetric

```
 elevation  90° ┐ volumetric only (overhead: parallax, VR depth, fly-under)
            30° ┤ ── crossfade: painted α × (1 - w), cloud cover × w ──
            15° ┤ painted only: the layer's far banks and the dome's own
             0° ┘ horizon banks, haze, mountains (Zanzibar's ring, Headlong's dusk)
```

Instead of hiding the painted layer (`sky_clouds::hides_now`), draw it below the blend band with its alpha scaled by `1 - w(elevation)`, and the volume's cover by `w`. Both read the same mask, so the seam is the same cloud. That needs a per-part elevation fade in the sky pass (`native_objects_glue/sky.rs`), not only a skip.

#### (f) Studio Light-lens dials

| Dial | Range | What |
|---|---|---|
| `paint` | 0..1 | procedural weather (0) to the painted layer's cover, type and colour (1) |
| `opacity` | 0..3 | scales the painted α before `τ = -ln(1-α)` |
| `softness` | 0.1..1 | the edge shell (`EDGE`) |
| `contrast` | 0..1 | luma squeeze toward the painting's mean |
| `paint_tile` | 0..1 | the retail tile's mottling in the density |
| `blend_low_deg`, `blend_high_deg` | 0..60 | painted below, volume above |
| `shadow_tone`, `lit_tone` | colours | the ramp, seeded from the bake, overridable |

### Build plan, ranked

| # | Step | Code | Dev cost | GPU cost | Gain |
|---|---|---|---|---|---|
| 1 | Veil items: `softness` field, `contrast`, powder 0, multi 0.9, τ matched by hand (density ≈ 0.3 / thickness), `full_res` off | `clouds.wgsl` (`soften`), `Params`, `SkyClouds`, the five items | 1 day | −75% march on the thin items | most of the look: soft, translucent, flat |
| 2 | Paint grade: tone ramp and tint from the bake's mean colours (no map yet) | `march`, `light::tone` | 1 day | ~0 | Halo's colours per map |
| 3 | UV bake and paint cover/tint maps | `frame_graph/probe.rs` (a UV replay mode), a new compute pass, `clouds_make.wgsl` | 3 to 4 days | one bake a load; one more fetch a coarse step | the clouds sit where the painting has them, at its opacity |
| 4 | Tile mottling, scrolled as retail | `cloud_in`, the shader's texture transform | 1 day | one 2D fetch a fine step | the photo's internal texture |
| 5 | Elevation crossfade of the painted layer | `native_objects_glue/sky.rs`, the sky stage's alpha | 1 day | ~0 | painted horizon banks kept, no seam |
| 6 | Studio dials and per-map tuning on preview sheets, then a lab check | `play/look.rs`, `ui/light.rs` | 1 to 2 days | | owner tuning |

Steps 1 and 2 need no new data and can be judged on the A/B frames within a day. Step 3 is the part that makes each map's clouds that map's clouds. The cloud shadow map and shafts lane (already planned) follows; a veil casts a faint shadow, so it matters less for these items than for Delta Halo.

Not measured: any of this on a running game. Reproduce the bitmap numbers: `h2 bitmap <map> <tag> --out DIR` for the tags in the table, `ffmpeg -i X.png -f rawvideo -pix_fmt rgba X.rgba`, then luma `0.2126 r + 0.7152 g + 0.0722 b` per texel.

### Sources

1. Schneider, Vos, SIGGRAPH 2015: https://www.advances.realtimerendering.com/s2015/The%20Real-time%20Volumetric%20Cloudscapes%20of%20Horizon%20-%20Zero%20Dawn%20-%20ARTR.pdf
2. Schneider, SIGGRAPH 2017: https://advances.realtimerendering.com/s2017/Nubis%20-%20Authoring%20Realtime%20Volumetric%20Cloudscapes%20with%20the%20Decima%20Engine%20-%20Final%20.pdf
3. Schneider, SIGGRAPH 2022: https://advances.realtimerendering.com/s2022/SIGGRAPH2022-Advances-NubisEvolved-NoVideos.pdf (summary: https://www.guerrilla-games.com/read/nubis-evolved)
4. Schneider, SIGGRAPH 2023: https://advances.realtimerendering.com/s2023/Nubis%20Cubed%20(Advances%202023).pdf (summary: https://www.guerrilla-games.com/read/nubis-cubed)
5. Hillaire, SIGGRAPH 2016: https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016_pbs_frostbite_sky_clouds.pdf
6. Wrenninge, Kulla, Lundqvist, SIGGRAPH 2013: https://fpsunflower.github.io/ckulla/data/oz_volumes.pdf
7. Bauer, SIGGRAPH 2019 (slides linked from the course page): https://advances.realtimerendering.com/s2019/index.htm
8. Unreal Engine, Volumetric Cloud component: https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-cloud-component-in-unreal-engine
9. Unreal Engine, Volumetric Cloud material: https://dev.epicgames.com/documentation/unreal-engine/volumetric-cloud-material-in-unreal-engine
10. Ang, SIGGRAPH 2018 Talks: https://history.siggraph.org/wp-content/uploads/2022/09/2018-Talks-Ang_The-Technical-Art-of-Sea-of-Thieves.pdf
11. Stylized Station thread: https://threadreaderapp.com/thread/1659208008491208704.html
12. Heckel: https://blog.maximeheckel.com/posts/real-time-cloudscapes-with-volumetric-raymarching/
13. Tanabe, GDC 2020: https://gdcvault.com/play/1026903/Art-of-Sky-Children-of
