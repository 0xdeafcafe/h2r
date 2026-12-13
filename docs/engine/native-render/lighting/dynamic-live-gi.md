# Dynamic: analytic light, sky and atmosphere

Status: Built. Unverified on screen; no frame of it is measured.
Code: `crates/engine/native-render/src/{cluster_light,sun_world,sky_visibility,nobake,atmosphere,sky_compose,sky_draw,exposure,level_world}.rs`, `frame_graph/sky_stage.rs`, `crates/engine/native-render/src/hot_params.rs` (the `nobake.*`, `sky.*` and `atmo.*` dials).
Switch: none of its own. It is what Lighting Dynamic draws ([graphics-options.md](../post/graphics-options.md), "Lighting"); the `render.param` dials are in "Dials".

Lighting Dynamic is a cheap analytic light: a level's ambient and direct
light are computed per pixel from constants and the live sun, with no
baked lightmap read and nothing baked at run time. A shipped game's maps
are never rebaked and load no bundle of ours; a bake is for a custom map
alone ([gpu-lightmaps.md](gpu-lightmaps.md), "Retail is never rebaked").

| Lighting | Ambient | Built in |
|---|---|---|
| Retail | the game's own pages | retail |
| Dynamic | cluster constants: a sky hemisphere, a bounce term and up to four cluster lights | [dynamic-cluster-light.md](dynamic-cluster-light.md) |

## What Dynamic draws

| Part | How | Page |
|---|---|---|
| World lighting stage | the cluster light: hemisphere, bounce term, cluster lights, and the sun times its cascade shadow | [dynamic-cluster-light.md](dynamic-cluster-light.md) |
| Sun shadow | `sun_world` caches a 1024² map for the static world. `xps_sun_lit` combines it with the 512² map of moving casters | [sun-soft-shadows.md](sun-soft-shadows.md) |
| Local lights and their shadows | `local_shadows` | [dynamic-lighting.md](dynamic-lighting.md) |
| Sky, painted sky, clouds | the live sun's tint through the atmosphere, at the clock hour | "Day and night", [clouds.md](../post/clouds.md) |
| Exposure | adaptive, in a per-map band | [adaptive-exposure.md](adaptive-exposure.md) |
| Objects | retail's lighting record: Dynamic sets Lightmaps Retail, so our bundle's object query does not answer | [native-objects.md](../objects/native-objects.md), "Object lighting" |

The world's program holds both the arm of [gpu-lightmaps.md](gpu-lightmaps.md)
("What layer 3 draws") and the cluster stage; Dynamic's draw block picks the
latter (`PixelOptions::dynamic_branch`). `ProgramSet::lit_batch_pick` binds a
bundle's Dynamic group (a custom map's bake, or a converted level's), else
the sky group ("No bake"); neither path's cluster stage reads a baked layer.

### No bake

A BSP with no bundle, which is every shipped Halo 2 BSP, draws the same
cluster light; nothing is baked for it. `level_world::install_light` installs the sky groups
(`ProgramSet::install_sky`) with the sun the level's sky names
(`level_world::sky_sun`: the BSP's sky, else the first sky with a light; its
first light with parameters, turned above the horizon). A batch with no
lightmap page binds a white stand-in, which Dynamic does not draw.

| Part | Built |
|---|---|
| The sun of the cascades | `ProgramSet::has_sun` and `sun_direction` take the sky's sun last, so `attach_sun` makes the cascades and `sun_frame` draws them |
| The cluster set's sun | the bundle's first sun, else the sky sun's colour at the `nobake.sun` strength (`native_cluster_glue::install`), taken when the set is built |
| The arm's block | `sky_write` gives it `nobake::AuthoredSun::k` and `nobake.sky` each frame, for a program that draws the arm instead of the cluster stage |

| Dial | Default | Mark |
|---|---|---|
| `nobake.sun` | 0.9 page units (`nobake::SUN_STRENGTH`) | **Guess** |
| `nobake.sky` | 1.4 (`nobake::SKY_GAIN`) | **Guess** |

### Before the bounce exists

A world with no sun at all (no bundle and none in its sky) still follows the
time of day (`GpuWorld::sky_frame`): the live sun moves from
`sky_visibility::STAND_IN_SUN` on the map's world, the sky term
(`sky_visibility::sky_light`, `OPEN_SKY` under the atmosphere's change) and
the cluster constants follow it, and the painted sky takes its tint. Nothing
casts.

## How it works

### Sky light

**The atmosphere.** Hillaire's model: a transmittance LUT (256 x 64), a
multiple-scattering LUT (32 x 32) and a sky-view LUT (192 x 108) on the GPU
(`atmosphere.wgsl`), with small CPU tables (`atmosphere::model`) for the sky's
shape and tint. The first two are drawn when the map's atmosphere changes, the
sky-view when the sun moves. It also builds an aerial perspective volume
(`atmosphere::AerialLut`), which no pass reads.

**Keeping the map's palette.** The model gives the change with the sun; the
map gives the colour.

| Term | Formula | At the authored sun |
|---|---|---|
| Sky shape | `(1 - a) * M + a * M_ref * lum(mean M) / lum(mean M_ref)`, `M` the model at the live sun, `M_ref` at the authored one, `a` = `sky.authored` (`atmosphere::sky_shape`) | the painted dome's |
| Sky change | the open floor's light under the live shape over the authored one (`sky_visibility::day_of`), which scales the sky term and the cluster hemispheres | 1 |
| Sun colour | `k' = k * T(sun) / T(sun_ref)`, `T` the transmittance at the sun's elevation (`SunBlock::tinted`) | `k` |
| Below the horizon | the sun falls to nothing over 4 degrees; the sky holds `night.floor` ("Day and night") | not reached |

No cloud shadows the world, so the sky's shape takes no cloud cover.
A map's `sky-light` item (in `content/sky`, beside its `clds` and `wrld`
tags) sets the atmosphere's Rayleigh and Mie scale, ground albedo and `a`;
with no item the defaults are Earth's.

**The `sky-light` item.** One YAML document of `sky_light::SkyLight`
(`crates/platform/sky-light`), client scope, adding no tag and changing no
map. A map takes the last item whose `maps` name it; a map no item takes has
the defaults. The game reads the package once per map load, at the map's
first BSP, and hands the renderer the item (`sky_light_package::ensure`,
`native_render::atmosphere::set_look`). Each field is a `render.param`
dial; the item is what Studio's Save to scenario writes
([light-lens.md](../../../apps/studio/light-lens.md)):

| Field (YAML) | Dial | Default | Range |
|---|---|---|---|
| `authored` | `sky.authored`: the painted sky against the model | 0.6 | 0 to 1 |
| `cloud` | `sky.cloud`: how far clouds dim the sky's light | 0.5 | 0 to 1 |
| `repaint` | `sky.repaint` | 0.5 | 0 to 1 |
| `rayleigh` | `atmo.rayleigh` | 1.0 | 0 to 8 |
| `mie` | `atmo.mie` | 1.0 | 0 to 8 |
| `albedo` | `atmo.albedo`: the ground's albedo | 0.3 | 0 to 1 |
| `scale` | `atmo.scale`: km of air per world unit | 0.05 | 0.001 to 2 |
| `aerial` | `fog.aerial`: the aerial perspective | 0.5 | 0 to 1 |

`render.clouds` carries the item in force under `sky_light`
([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)).

### Haze and shafts

The clouds pass draws the sun's shafts from the clear sky round the live sun
([clouds.md](../post/clouds.md), "The shafts"). Fog is retail's
([clouds-sun-fog.md](clouds-sun-fog.md), "One fog").

### Day and night

A time of day (`sun.time`) moves the sun along the map's world (a planet,
a Halo ring or a fixed sky), hands the night to a moon, and takes the sky
light, the painted sky, the fog and the clouds with the true sun, over a
dim cool floor: [day-night.md](day-night.md).

### Staying bright

Dynamic's exposure is the adaptive law's gain alone, within the map's band
([adaptive-exposure.md](adaptive-exposure.md)).

## Interfaces

### Dials

Each is a `render.param` (`game-core/src/hot_glue.rs`), so the Studio
Environment tool lists it ([light-lens.md](../../../apps/studio/light-lens.md):
"the lens lists every parameter the game lists"); `studio/src/play/look.rs`
draws the `sky.*`, `atmo.*` and `fog.aerial` dials as the Sky and atmosphere
group. The `sky.*`, `atmo.*` and `fog.aerial` dials default to NaN, the map's
`sky-light` item (`atmosphere::FIELDS`); **Save to scenario...** writes them
into the item.

| Group | Param (default) | Does | Built |
|---|---|---|---|
| Sky | `sky.authored` (0.6), `sky.cloud` (0.5), `sky.repaint` (0.5) | painted against model; cloud dimming (the shape takes no cover, so it changes nothing); how far the painted sky's colour follows the model as the sun moves | yes (`sky.repaint` in the sky tint, "Day and night") |
| Atmosphere | `atmo.rayleigh` (1), `atmo.mie` (1), `atmo.albedo` (0.3), `atmo.scale` (0.05 km a world unit) | the model's two scales; ground albedo; distance stretch | yes; `atmo.scale` not fitted |
| No bake | `nobake.sun` (0.9, at most 8), `nobake.sky` (1.4, at most 8) | the no-bake path's sun strength and sky term gain ("No bake"); **Guess** | yes |
| Day and night | `sun.time` (NaN), `sun.time.speed` (0), `sun.time.real` (0) | the clock hour on the map's world; clock hours a game second; 1 runs at the world's day length ("Day and night") | yes |
| | `moon.on` (1), `moon.strength` (NaN: a planet's 1/25, a ring's planet-shine 1/150), `moon.colour` (1: blue-teal 0.40, 0.52, 1; 0 white, 2 twice as far), `moon.offset` (0 degrees) | the moon as the night's light | yes |
| | `night.floor` (0.03) | the night sky's least light over the authored sky's open-floor luminance, tinted the moon's colour | yes |
| | `night.sky.up.r/g/b`, `night.sky.down.r/g/b`, `night.fog.r/g/b`, `night.dusk.day`, `night.dusk.night`, `night.dawn.night`, `night.dawn.day` | the night look's hemisphere colours, fog and the dusk and dawn blends; presets, ranges and references in [day-night.md](day-night.md), "The night look" | yes |

## Rules and limits

- Render only: `sim.hashes` are equal under Retail and Dynamic.
- Mirrors and the live environment probe draw the world under Retail's light
  while Dynamic is drawn: the sun's block holds the view's rows, not the
  reflection's (`native_world_glue`'s mirror stage).
- A converted Halo 3 level keeps its own SH bundle under Dynamic
  (`h3_render::bundles`); it is not rebaked.
- Under Retail nothing here runs.

## Not verified

- Every cost, and both `nobake.*` guesses, on a lab run.
- That the fog's density and opaque distance give a usable `atmo.scale`.

## Sources

Read 2026-12-07, all public, nothing copied.

- Hillaire, "A Scalable and Production Ready Sky and Atmosphere Rendering
  Technique", EGSR 2020 (the three LUTs, the aerial perspective volume):
  <https://sebh.github.io/publications/egsr2020.pdf>, code
  <https://github.com/sebh/UnrealEngineSkyAtmosphere>
- Bruneton and Neyret, "Precomputed Atmospheric Scattering", EGSR 2008:
  <https://inria.hal.science/inria-00288758>,
  <https://ebruneton.github.io/precomputed_atmospheric_scattering/>
- Epic, the Sky Atmosphere component (tinting a physical sky by art
  direction): <https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-atmosphere-component-in-unreal-engine>
- Hillaire, "Physically Based Sky, Atmosphere and Cloud Rendering in
  Frostbite", SIGGRAPH 2016 (cloud shadows, sky light under cloud):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016-pbs-frostbite-sky-clouds-new.pdf>
- Ramamoorthi and Hanrahan, "An Efficient Representation for Irradiance
  Environment Maps", 2001 (sky light as SH): <https://cseweb.ucsd.edu/~ravir/papers/envmap/>
- Sloan, "Stupid Spherical Harmonics Tricks", 2008 (SH products, cones):
  <https://www.ppsloan.org/publications/StupidSH36.pdf>
- Lagarde and de Rousiers, "Moving Frostbite to Physically Based
  Rendering" (exposure, metering):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/course-notes-moving-frostbite-to-pbr-v2.pdf>
- Hable, "Filmic Tonemapping Operators":
  <http://filmicworlds.com/blog/filmic-tonemapping-operators/>; Narkowicz,
  "ACES Filmic Tone Mapping Curve":
  <https://knarkowicz.wordpress.com/2016/01/06/aces-filmic-tone-mapping-curve/>

## Related

[dynamic-cluster-light.md](dynamic-cluster-light.md),
[dynamic-lighting.md](dynamic-lighting.md),
[day-night.md](day-night.md),
[lighting-tiers.md](lighting-tiers.md) ("Dynamic"),
[clouds.md](../post/clouds.md) ("The shafts", the sky cube),
[glamour.md](../post/glamour.md),
[native-water-fog.md](../world/native-water-fog.md),
[light-lens.md](../../../apps/studio/light-lens.md).
