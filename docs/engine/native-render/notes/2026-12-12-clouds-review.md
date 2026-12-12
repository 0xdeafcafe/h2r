# Clouds review: why they read as blobs, what Halo 1's are, the plan

Supports [clouds.md](../post/clouds.md). A review and a plan, not the design.

## 2026-12-12: the review

Base `9735df7c6d`. Method: the shaders, the twins, the shipped tags and the
Halo 1 sky notes read line by line. Nothing was built, run or captured; the
numbers below are worked from the code's own formulas. The line numbers are
the base commit's.

The owner's ask: the clouds render like Halo 1's in design, thickness and
pattern; they sit in the skybox's light and air (aerial perspective, sky-lit
undersides, sun-lit rims, fading into the haze and the painted sky), "not
just blobs of mayo"; and each map's layer matches its painted sky (tones,
cover, height, colour of light).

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
| 5 | Pattern scale | `shape_size: 6000`, `detail_size: 800` at a base of 2600 (`multiplayer.clds.yaml:48`) | where the procedural weather draws (Terminal, the crossfade off), the shape's first cell is 1500 units: 30° of sky overhead | Halo 1's tile repeats 6 times across the dome: a tile is 30° overhead and holds several puffs. Ours has one lump where the tile has a field of them |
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

In one line: the layer is thick, soft and solid where Halo's is thin,
patterned and see-through, and its colour is a constant where Halo's is the
sky's.

### What Halo 1's clouds are

From the repo's own reading of the disc
([sky.md](../../../games/h1/assets/sky.md), "Clouds";
[the sky reference](../../../games/h1/assets/notes/2026-12-05-sky-reference.md#the-models-shaders);
`crates/games/h1-convert/src/sky_clouds.rs`, `sky_shaders.rs`):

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
| Layers | one sheet, a `schi` of two maps on the sky model; several cloud shaders on one sky are several sheets | `Recipe::Clouds`, `sky_clouds::read` |
| Thickness | none: a card on the dome, at no distance | the sky model |
| Pattern | the tile, 6 by 6 across the dome: 30° a tile overhead, several puffs a tile, so a puff is 5 to 10° | `CloudLayer::tile_scale` |
| Where | the mask, once over the dome: broad and soft, 21% mean alpha | `disc_coverage` |
| Opacity | mask alpha times tile alpha: see-through, full only where both are | the `two_alpha_clouds` program |
| Colour | the tile's own, a white a little towards blue (0.77, 0.79, 0.82), blended over the dome's gradient: three quarters of what the eye sees is the sky behind | `mean_colour` |
| Light | none of its own. It looks lit because the tile is a picture of lit cloud and the dome shows through it | |
| Motion | the tile slides under a fixed mask: the pattern moves, the regions stay | `Slide`, `sky_clouds::wind` |
| Horizon | the dome's mesh foreshortens the tile into rows towards the horizon, where the mask ends and the dome's haze band takes over | the mask's circle |

Halo 2's painted layers are the same program (`two_alpha_clouds`,
`sky_two_alpha_clouds`) with a coloured mask and a tile 8 times over (the
12-07 note). So one design covers both games: **mask times tile, thin,
see-through, coloured by the sky**. Only Blood Gulch's values are read off
the disc; the census of the other 23 Halo 1 skies is open (sky.md, "What's
left").

### The plan

The volumetric layer becomes that design with depth added: a thin, high
sheet whose mask is the map's painted layer and whose tile is the noise, lit
only by the sky cube and the sun.

| # | Change | Where | Answers |
|---|---|---|---|
| 1 | The painted layer is the sheet's **mask**, not its body. `paint_shape` weighs the painted layer's cover (`paint_at`, the same lookup, rank and curve) into the weather's sheet term in place of the procedural broad field; the procedural towers go where it does. The column march, its profile, its light and its phase are deleted | `weather_at`, `masked_weather`, `cloud_in`, `march_layer`; `march_painted`, `painted_cloud`, `painted_light`, `painted_scatter` and the profile's functions removed | 1, 3, 4, 12 |
| 2 | The **tile** is the shape noise at Halo 1's scale: `shape_size` about 0.6 of the base's height over the ground (a first cell of 8 to 9° overhead), `detail_size` a sixth of it, cut by the coverage into separate puffs at the mask's rims | the tags; `h1_convert::sky_clouds::clouds` (`SHEET_TILE`) | 5 |
| 3 | **Thin**: a slab about a tenth of the base's height deep; `opacity` (the fullest column's) 0.6 to 0.75 so a puff's core is nearly solid and its rim clear; `softness` 0.6, `thin` 0.3 | the tags; `h1_convert` (`SHEET_DEPTH`) | 2, 4 |
| 4 | **No constant colour**: `paint` 0 and `contrast` 1 on every tag. The measured tones stay in the tags as the reference the captures are judged by | the tags | 6 |
| 5 | **The sun models the puff**: `sun_strength` 0.8 to 1, `multi` 0.55, `silver` 0.5 to 0.6. By `sun_scatter` a depth of 1 then takes the sun's term from 1.24 to 0.77: a lit rim and a core about 0.15 of display darker, which the sky's light fills | the tags | 7 |
| 6 | **The sky's light is the sky's where the cloud is**: half of it from the cube blurred to 2 texels a face about the ray lifted towards the zenith, half the hemisphere's mean (`sky_light_at`, `LOCAL_SKY`) | `clouds.wgsl`, `light::local_light` | 8 |
| 7 | **The underside takes the horizon under it**: the bounce reads the cube's horizon at the ray's own heading (`ground_light_at`), weighed by how far the ray is from the zenith; `bounce` 0.7 to 0.8 | `clouds.wgsl`, `light::local_light` | 9 |
| 8 | **Down to the haze**: the blend band 6° to 16° and the horizon fade 4° to 6°, so the sheet's far rows run into the painted horizon and the haze (`haze`, unchanged) takes them | the tags | 10, 11 |
| 9 | **A second layer**: the cirrus sheet on (0.25 to 0.4) above the puffs, lit by the same local sky, for the streaks | the tags; `cirrus` | layers |
| 10 | **Each map**: cover from its mask's mean alpha, base and tile from its height, sun tint and heading from its tag, tones measured (reference). Delta Halo, Outskirts and Ascension move to the same sheet with their own cover and sun | `content/sky/tags/*.clds.yaml` | the third ask |
| 11 | A converted Halo 1 level's layer is the sheet too, sized from the level's height | `h1_convert::sky_clouds::clouds` | the first ask |

Not in this plan: the Halo 1 mask as the converted level's own mask (the
converter writes no `clds` tag and lists no painted layer, sky.md "What's
left"); a second volumetric deck; the sun's colour through the air under the
static lighting (Dynamic has it, `atmosphere::cloud_sun`).

Not measured: everything. The captures that judge it are in the lane's
report; reproduce the review sheet with `preview_frames`
([clouds.md](../post/clouds.md), "The preview").
