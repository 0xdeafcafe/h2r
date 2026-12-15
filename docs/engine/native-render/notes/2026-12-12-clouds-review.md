# Clouds review: why they read as blobs, what each game's clouds are, the plan

Supports [clouds.md](../post/clouds.md). A review and a plan, not the design.

## 2026-12-12: the review

Base `9735df7c6d`. Method: the shaders, the twins, the shipped tags and the
Halo 1 sky notes read line by line. Nothing was built, run or captured; the
numbers below are worked from the code's own formulas. The line numbers are
the base commit's.

The owner's ask: the clouds render like the games' own in design, thickness
and pattern, Halo 1's, Halo 2's and Halo 3's each studied apart, since they
differ, and a map taking its own game's; they sit in the skybox's light and
air (aerial perspective, sky-lit undersides, sun-lit rims, fading into the
haze and the painted sky), "not just blobs of mayo"; and each map's layer
matches its painted sky (tones, cover, height, colour of light).

### What makes them blobs of mayo

The open maps (`content/sky/tags/multiplayer.clds.yaml` and the four like
it) set `paint_shape: 1`, so the march is `march_painted`
(`clouds.wgsl:1306`), not the procedural one.

| # | Part | Where | What it does | Why it reads as mayo |
|---|---|---|---|---|
| 1 | Shape | `paint_at` (`clouds.wgsl:833`), `painted_cloud` (`:859`) | the cloud is the painted mask itself, read along the ray from the map's origin and stood up as a column | Halo 2's masks are 256² over the whole dome (1.4° a texel) and soft (`grad` 0.003 to 0.025, the 12-07 note). Coagulation's tile is near white (luma 0.98, sd 0.04), so the layer's only pattern is the mask's broad clumps. Magnified and made solid they are smooth lumps with no pattern inside |
| 2 | Thickness | `thickness: 2912` over `altitude: 2600` (`multiplayer.clds.yaml:33`); 2184 on Headlong, 1820 on Burial Mounds | the slab is deeper than its base is high | a tall soft column seen from below is a round soft mass. Halo's layer is a card: no depth at all |
| 3 | Density | `paint_opacity` (`clouds.wgsl:714`), `PAINT_PLATEAU_LOW` 0.6, `PAINT_PLATEAU_HIGH` 1.5 | the painting's value is ranked in its histogram and mapped to a plateau: two thirds of the cloud is 0.6 to 1.5 times `paint_mean` | the painting's own gradient is flattened to one opacity with a soft rim: an even, creamy interior |
| 4 | Edge | `paint_profile` (`:771`), `softness: 0.9`, `PAINT_BLUR` 2 levels | a smoothstep base, a smoothstep top, the height from the painting blurred two levels | every boundary is a wide ramp; no rim is thinner or crisper than another |
| 5 | Pattern scale | `shape_size: 6000`, `detail_size: 800` at a base of 2600 (`multiplayer.clds.yaml:48`) | where the procedural weather draws (Terminal, the crossfade off), the shape's first cell is 1500 units: 30° of sky overhead | Halo 2's tile repeats 8 times across the dome and Halo 1's 6: a whole tile is 22° to 30° overhead. Ours has one lump the size of a tile |
| 6 | Colour | `marched` (`clouds.wgsl:1283` to `:1285`), `painted` (`:589`), `contrast: 0.4`, `paint: 0.8` | the light's luma is squeezed to 40% of its spread about the middle tone, then 80% of the colour is replaced by a three-tone ramp of constants | the tones are the mask's RGB thirds (0.59 to 0.91 on Coagulation). On the disc that RGB is blended at a mean alpha of 0.25 over the dome, so a retail cloud is three quarters sky. Ours shows it at up to 0.985 opacity: a cream surface whose colour no longer comes from the sky or the sun. The constants do not follow the hour either: under the day cycle the layer keeps its noon cream at dusk and at night |
| 7 | Sun | `sun_strength: 0.4`, `multi: 0.9`, `powder: 0`, `silver: 0.2`; `painted_scatter` (`:901`) | a weak sun, each scattering octave near the last's, a small forward lobe | by `sun_scatter` (`:318`) a depth of 1 towards the sun dims the light from 2.4 to 2.0 at `multi` 0.9 (17%), and the exposure `1 - e^(-1.3x)` (`:361`) presses that to under 0.03 of display. No lit rim, no shaded core: the sun does not model the cloud |
| 8 | Sky light | `sky_light` (`:442`), `sky_strength: 4` | one colour for every cloud: the cube's upper hemisphere mean, times 4 | a cloud by the dusk glow and one opposite it take the same light. With the sun at 0.4 the sky's term is most of the light, so the cloud is one flat tint |
| 9 | Underside | `ambient_share` (`:347`), `bounce` (`:354`), `ambient_bottom: 0.65`, `OWN_BASE` 0.6 | the underside keeps 0.39 of the top's sky light plus a bounce of 0.4 of the horizon ring's mean | the bounce is the ring's mean over every heading, so the underside does not take the colour of the sky it hangs over |
| 10 | Haze | `haze` (`:400`), `marched` (`:1282`, `:1285`, `:1289`) | by distance over `0.6 · max_distance` the colour goes to the sky cube's along the ray and the cover falls | this part is right, and it is the only tie to the air. At 24000 it takes 0.17 of a cloud overhead and 0.45 of one at 15° |
| 11 | Horizon | `volume_share` (`:603`), `blend_low_deg: 15`, `blend_high_deg: 30` | no volume below 15° and a share of it to 30° | the layer never reaches the haze. What the eye reads as a cloud layer is its far part, foreshortened into bands that fade into the horizon; ours stops overhead |
| 12 | Resolution | `PAINT_STEPS` 16 (`:249`), the half-size march, one texel of four a frame | 16 steps across a slab up to 2912 deep | 180-unit steps through a soft column: nothing under that size survives |

Delta Halo's tag (`delta.clds.yaml`, procedural, the map of the owner's
first "blobs of mayo") differs in kind and reads the same: `density: 0.0392`
over `thickness: 1430` is an optical depth of 56 through a full column, with
`cloud_type: 0.65`. Those are opaque heaped cumulus, Horizon's look, in a sky
whose own painted clouds are thin.

In one line: the layer is thick and solid where Halo 2's is thin and
see-through, and its colour is a constant where the games' is the sky's.
Valhalla, a Halo 3 map, drew the same Halo 2 veil tag.

### The three games' clouds

Halo 1, Halo 2 and Halo 3 paint their clouds differently. Each game's are read here from the repo's own reading of that game's disc, and a map's volumetric layer takes its own game's style.

```
 Halo 1                          Halo 2                             Halo 3
 one card on the dome            cards on the dome, banks in        cloud meshes at several depths
 mask × puffy tile (6 × 6)       the dome picture                   vertex-colour lit albedo cards
 unlit, alpha blended            coloured mask × faint tile (8×)    × extinction + inscatter of a
 small separate puffs            soft veils, a quarter opaque       Rayleigh/Mie atmosphere
                                 light painted into the mask        heaped cumulus, a horizon bank,
                                                                    patchy and wispy layers
```

#### Halo 1

Sources: [sky.md](../../../games/h1/assets/sky.md), "Clouds"; [the sky reference](../../../games/h1/assets/notes/2026-12-05-sky-reference.md#the-models-shaders); `crates/games/h1-convert/src/sky_clouds.rs`, `sky_shaders.rs`. Only Blood Gulch's values are read off the disc; the census of the other 23 skies is open (sky.md, "What's left").

```
  mask, once over the dome          tile, 6 x 6 over the dome, sliding
  A8, 256²: where the cloud is      DXT1, 256²: the cloud picture
  mean alpha 0.209 (0.266 inside    "clouds puffy light": a field of
  the dome's circle)                small puffs, mean 0.774 0.791 0.823
            └───────────── × ─────────────┘   one tile every 30 s along u
                           │ rgb and alpha multiplied, alpha blended,
                           ▼ no depth, drawn on the sky model
        one flat sheet at no distance, lit by nothing
```

| Trait | Halo 1 (Blood Gulch, `sky\clear afternoon\shaders\clouds puffy light`) | Source |
|---|---|---|
| Design | one sheet, a `schi` of two maps on the sky model; several cloud shaders on one sky are several sheets | `Recipe::Clouds`, `sky_clouds::read` |
| Thickness | none: a card on the dome, at no distance | the sky model |
| Pattern | the tile, 6 by 6 across the dome: 30° a tile overhead, several puffs a tile, so a puff is 5 to 10°. The pattern is the picture's: distinct small puffs with clear sky between | `CloudLayer::tile_scale` |
| Where | the mask, once over the dome: broad and soft, 21% mean alpha | `disc_coverage` |
| Opacity | mask alpha times tile alpha: see-through, full only where both are | the `two_alpha_clouds` program |
| Sky's light | none of its own. The tile is a white a little towards blue (0.77, 0.79, 0.82) blended over the dome's gradient: three quarters of what the eye sees is the sky behind, which is how it takes the sky's colour | `mean_colour` |
| Atmosphere | none on the card. The dome's mesh foreshortens the tile into rows towards the horizon, where the mask ends and the dome's own haze band takes over | the mask's circle |
| Motion | the tile slides under a fixed mask: the pattern moves, the regions stay | `Slide`, `sky_clouds::wind` |

#### Halo 2

Sources: [clouds.md](../post/clouds.md), "The painted clouds" (each sky's `mode`, `shad`s and `stem`s read from the disc); [the 12-07 note](2026-12-07-halo-style-volumetric-clouds.md) (each bitmap measured); `scenario_edit::scene::mask_plan`; `content/sky/tags/*.clds.yaml` (each tag's header).

| Trait | Halo 2 | Source |
|---|---|---|
| Design | two ways on one sky. A layer of its own: a part with a `two_alpha_clouds` or `sky_two_alpha_clouds` shader, mask times tile in colour and alpha, alpha blended over the dome. And cloud in the dome picture: banks and cumulus rings painted round the horizon (Zanzibar's ring, Headlong's and Burial Mounds' panoramas, Delta Tap's whole sky) | clouds.md's table |
| Thickness | none: cards at infinity, no parallax | the sky model |
| Pattern | the mask leads: 256² once over the dome (1.4° a texel), soft (`grad` 0.003 to 0.025), broad fields and patches. The tile, 8 times over, is a faint mottle: Coagulation's is near white (luma 0.98, sd 0.04), Zanzibar's and Headlong's grey with sd 0.08 to 0.09. Fields, not objects: no separate puffs | the 12-07 note's table |
| Opacity | veils: mean alpha 0.11 (Burial Mounds) to 0.25 (Coagulation, Headlong), a column optical depth of 0.1 to 0.3 | the same |
| Sky's light | painted. The mask's RGB carries the cloud's colour and shading in the dome's own palette: blue-grey on Coagulation (0.59 0.62 0.64 to 0.88 0.90 0.91), cream on Zanzibar, amber on Headlong, brown-orange on Burial Mounds. Low contrast: luma sd 0.07 to 0.13. No sun direction | the same |
| Atmosphere | the horizon is the dome picture's: painted banks, haze and mountains under the layer; Headlong adds a mist band (`ec_misty`, mean alpha 0.18). The fog screen pass fogs the sky as it does the level | clouds.md, "Rules and limits" |
| Motion | the tile drifts under a fixed mask | the template |

Against Halo 1: the same program, but the picture is the mask's (coloured, shaded, soft) and the tile only mottles it, where Halo 1's picture is the tile's (puffs) and the mask only places it. Halo 2's read as veils and fields; Halo 1's as a pattern of puffs.

#### Halo 3

Sources: [objects.md](../../../games/h3/objects.md), "The sky" and "The sky's atmosphere"; [the sky evidence note](../../../games/h3/notes/2026-12-06-sky-evidence.md); [materials.md](../../../games/h3/materials.md), "Albedo options and alpha test" and "The atmosphere"; `crates/games/h3-convert/src/atmosphere.rs`, `shader_tests.rs` (`the_skys_albedo_options_name_their_detail_maps`); `crates/games/h3-render/src/reference.rs`. Read for Valhalla (`riverworld`) and Guardian; Guardian's sky has no cloud (a dome, trees, a canopy and a fog plane).

| Trait | Halo 3 (Valhalla, `levels\multi\riverworld\sky\sky`) | Source |
|---|---|---|
| Design | cloud meshes of the sky model, each its own `rmsh` material: `clouds_cumulus` (`detail_blend`), `clouds_fore_frontlit` (`two_detail_overlay`), `clouds_patchy` (`two_detail_black_point`), `clouds_horizon` (`default`), `clouds_hazy_wisps` (`two_detail_overlay`, additive). A layered cloudscape of kinds: heaped cumulus, a front-lit bank, a patchy layer, a horizon bank, wisps | the sky evidence note's table |
| Thickness | the meshes are cards, but there are several at different depths and the sky stands where it is built (camera translation scale 0), and the pictures are of deep heaped cloud | objects.md, "The sky" |
| Pattern | a base map with one to three detail maps per material (the albedo options): large cloud forms with finer detail blended in, bodies rather than a field of puffs or a veil. The bitmaps are not measured here | materials.md |
| Sky's light | per vertex: `(vertex colour + simple lights) · albedo + self-illumination`, no sun term of its own. The artist's vertex colours are the light (`clouds_fore_frontlit` by name is lit from the front). They are not read out here | `vertex_color_lighting`, objects.md |
| Atmosphere | real: every cloud vertex goes through the sky's scattering atmosphere, `colour · extinction + inscatter`, under its own setting (`haze_skydome`: sun pitch 45, heading 25, colour (0.541, 0.584, 0.965) times 5, Rayleigh height 150, Mie height 5, g 0.1). The skydome's own albedo is near black, so the sky's blue is that inscatter and a far cloud goes to the same blue. The additive wisps take the extinction alone | the sky evidence note, "The atmosphere" |
| Motion | none read (no cloud scroll traced) | |

Against Halo 2: bodies at several depths in a physically hazed sky, where Halo 2 has one or two flat veils over a painted dome. Open: the cloud bitmaps' cover and tones, the vertex colours, and the other Halo 3 maps' skies.

### The plan

Each map's volumetric layer becomes its own game's clouds with depth added, lit only by the sky cube and the sun.

| # | Change | Where | Answers |
|---|---|---|---|
| 1 | The painted layer is the layer's **mask**, not its body. `paint_shape` weighs the painted layer's cover (`paint_at`, the same lookup, rank and curve) into the weather's sheet term in place of the procedural broad field; the procedural towers go where it does. The column march, its profile, its light and its phase are deleted | `weather_at`, `masked_weather`, `cloud_in`, `march_layer`; `march_painted`, `painted_cloud`, `painted_light`, `painted_scatter` and the profile's functions removed | 1, 3, 4, 12 |
| 2 | **Halo 1's sheet** for a converted Halo 1 level: all deck, a slab 0.12 of the base's height deep, a shape tile 0.6 of that height (a puff about 9° overhead), a fullest column 0.9 opaque (a core and a clear rim), `softness` 0.6, the sun modelling each puff (`multi` 0.55, `silver` 0.55, its strength from the tile's brightness) | `h1_convert::sky_clouds::sheet`, `SHEET_DEPTH`, `SHEET_TILE`, `sheet_sun` | 2, 5, 7 |
| 3 | **Halo 2's veil** for a Halo 2 map: all deck, a slab an eighth of the base's height deep, soft (`softness` 0.8) and see-through (a fullest column 0.7 opaque, a typical one a quarter, the masks' mean alpha), placed by the painted mask at a typical cover of 0.85 (a field, not puffs), mottled by a shape tile 0.45 of the base's height (the tile's 8 across the dome), gently lit (`multi` 0.7) | `content/sky/tags/*.clds.yaml` | 2, 3, 5, 7 |
| 4 | **Halo 3's cumulus** for a Halo 3 map: towers (`deck` 0.25, `cloud_type` 0.6) in a slab three quarters of the base's height deep, solid cores (`opacity` 0.95), firmer rims (`softness` 0.45), modelled by the sun (`multi` 0.5, `powder` 0.3, `silver` 0.5), a short reach so the haze takes the far bodies, wisps above (the cirrus) | `content/sky/tags/valhalla.clds.yaml`, `content/halo3/levels/riverworld.toml` | the delta item's opaque heaps, 7 |
| 5 | **No constant colour**: `paint` 0 and `contrast` 1 on every layer. Halo 2's measured tones stay in the tags as the reference the captures are judged by | the tags | 6 |
| 6 | **The sky's light is the sky's where the cloud is**: half of it from the cube blurred to 2 texels a face about the ray lifted towards the zenith, half the hemisphere's mean (`sky_light_at`, `LOCAL_SKY`) | `clouds.wgsl`, `light::local_light` | 8 |
| 7 | **The underside takes the horizon under it**: the bounce reads the cube's horizon at the ray's own heading (`ground_light_at`), weighed by how far the ray is from the zenith; `bounce` 0.6 to 0.75 | `clouds.wgsl`, `light::local_light` | 9 |
| 8 | **Down to the haze**: the blend band 6° to 16° and the horizon fade 4° to 6°, so the layer's far reach runs into the painted horizon and the haze (`haze`, unchanged) takes it | the tags | 10, 11 |
| 9 | **A second layer**: the cirrus sheet on above Halo 2's veils (0.2 to 0.5) and as Halo 3's hazy wisps (0.35), lit by the same local sky | the tags; `cirrus` | layers |
| 10 | **Each map**: cover from its mask's mean alpha, base and tile from its height, sun tint and heading from its tag or its sky, tones measured (reference). Delta Halo and Outskirts move to Halo 2's veil with their own cover and sun; Valhalla leaves Halo 2's multiplayer tag for its own | `content/sky/tags/*.clds.yaml`, `content/sky/package.toml` | the third ask |

Not in this plan: the Halo 1 mask as the converted level's own mask (the converter writes no `clds` tag and lists no painted layer, sky.md "What's left"); Halo 3's cloud meshes as a mask or a crossfade (they are not painted layers, so both draw); a second volumetric deck; Ascension's cloud sea, which is under the map and is none of the three styles; the sun's colour through the air under the static lighting (Dynamic has it, `atmosphere::cloud_sun`).

### The captures that judge it

Nothing is measured. On the lab, with `graphics.clouds` On and the crossfade on, before (the base commit) and after (this branch) from the same camera and sun; `render.clouds` beside each frame (the layer in force, the paint cube's cloudy share, the sky cube's lobe).

| Map (game) | Sun (`render.sun`) | Views | Judged against |
|---|---|---|---|
| `coagulation` (Halo 2) | the tag's; then `pitch` 10 at the tag's yaw | up 60° towards the sun's side; level towards the sun (horizon at a third of the frame); level away from the sun; `render.toggle clouds.crossfade` off for the painted layer alone from the first view | the painted `coag_cloudcover`: a quarter-opaque blue-grey veil, tones 0.59 to 0.91; no seam at 6° to 16°; an underside in the horizon's colour at the low sun |
| `headlong` (Halo 2) | the tag's (dusk, 15°) | level towards the dusk glow; level across it; up 45° | amber veil, dim (tones 0.39 to 0.63), warmer by the glow than across the sky (the local light); the mist band kept below the band |
| `zanzibar` (Halo 2) | the tag's | up 60°; level towards the painted cumulus ring | cream veil overhead, the dome's ring unchanged under it |
| `05a_deltaapproach` (Halo 2) | the tag's; then `yaw` 285 `pitch` 5 | level into the dusk glow; level away; up 45° | the owner's "blobs of mayo" frames: a thin see-through veil of streaks in the indigo sky, no opaque heaps, far reach into the haze |
| `riverworld` (Halo 3) | the sky's (yaw 25, pitch 45); then `pitch` 12 | level along the valley towards the sun; level away; up 45° | Halo 3's sky: heaped bodies with lit rims and shaded cores beside the sky's own cloud meshes, far bodies going to the haze's blue |
| `bloodgulch` (Halo 1, after a new `h2 import`) | the sky's (yaw 10, pitch 40) | up 60°; level along the canyon | Halo 1's layer: a thin sheet of small separate puffs, see-through between; at its judged cover of 0.05 a few puffs. `clouds.coverage` 0.27 (the mask's) for the pattern |

Reproduce the review sheet off the game with `preview_frames` ([clouds.md](../post/clouds.md), "The preview").

## 2026-12-15: Halo 1's sheet softened

The owner's frames on `infinity` (Halo PC; its sky `sky_infinity`, a night blue dome with stars and the ring, under `sky\clear afternoon\shaders\clouds puffy light`; judged coverage 0.20, base 340, height over the ground 333.5), same view, both kept under the session's `$RUSH_KEEP/clouds-owner/`:

| Frame | File | Look |
|---|---|---|
| Before `e350c9e99d` (wanted) | `old.webp` | a soft, low-contrast, lavender-grey veil, brighter towards the upper right, no hard edges, the stars faint through it |
| `e350c9e99d`'s sheet | `new.webp` | crisp, high-contrast, cyan-white wispy streaks across the whole sky |

The owner: "the new clouds could look as good, we just need to tweak the style a little more". The per-game styles stay; only `h1_convert::sky_clouds::sheet`, `SHEET_DEPTH` and `SHEET_TILE` change (h1 `CONVERTER` 65, so the next import rewrites `clouds.yaml`).

| Field | `e350c9e99d` | Now | Why |
|---|---|---|---|
| `opacity` | 0.9 | 0.5 | the fullest column half opaque: the painted sky and its stars show through, the colour leans to the sky's |
| `softness` | 0.6 | 0.9 | the density rises over the whole patch: no crisp rim |
| `thin` | 0.3 | 0.6 | thin cloud stays see-through |
| `detail` | 0.6 | 0.3 | less erosion: fewer strands |
| `style` | 0.3 | 0 | no fibres: the streaks came from them |
| `curl` | 0.6 | 0.3 | less twisting of the detail |
| `edge` | 0.5 (default) | 0.2 | the edge noise frays the rim less |
| `silver` | 0.55 | 0.65 | the forward lobe: brighter towards the sun |
| `shafts` | 0.3 | 0.6 | the glow towards the sun |
| `SHEET_DEPTH` | 0.12 | 0.2 | a slant ray's path through the slab blurs an edge; still a sheet |
| `SHEET_TILE` | 0.6 | 1.0 | a patch about 14° overhead, not a 9° puff: a broad veil |

Kept: `deck` 1, `multi` 0.55 (`sheet_sun`'s derivation), `sky_strength` 2, `bounce` 0.75, `contrast` 1, `paint` 0 (no grade, as every style). Before `e350c9e99d` the Halo 1 layer was `SkyClouds::default` with depth: towers (`deck` 0), `softness` 0.3, no `opacity` (`density` 0.1 over the height's share of 600), a slab three quarters of the clearance deep, the shape tile 700 times that share. Its soft look most likely came from little of that layer standing in the view at a judged cover of 0.2 over the sky's own painted clouds (not checked on a capture), so those values are not restored; the sheet takes the look instead.

Not captured: the tuning lane ran no game (the lane hook refuses `h2 serve`). To judge it without a new import, on a game on `infinity` with `graphics.clouds` On, from the owner's view, `render.capture` before and after:

```sh
for kv in opacity=0.5 softness=0.9 thin=0.6 detail=0.3 style=0 curl=0.3 edge=0.2 \
          silver=0.65 shafts=0.6 thickness=66.7 shape_size=333.5 detail_size=55.6; do
  h2 agent render.param "{\"name\":\"clouds.${kv%=*}\",\"value\":${kv#*=}}"
done
h2 agent render.capture '{}'
```

`thickness`, `shape_size` and `detail_size` are Infinity's (0.2, 1 and a sixth of 333.5). Reset each with `"value":null`.
