# Dynamic: sky light, atmosphere and the no-bake path

Status: The live bounce solve, the froxel volumes, contact AO, the cloud shadow map on the world, Dynamic's Rebaked lightmaps and `dynamic_prep`'s background bake are removed ([not-adopted.md](../../notes/not-adopted.md)); Dynamic is a cheap analytic light. Sections below that still describe those stages are history awaiting the analytic Dynamic's rewrite.
Code: `crates/engine/native-render/src/{nobake,sky_visibility,atmosphere,sky_compose,sky_draw,level_world}.rs`, `frame_graph/sky_stage.rs`, `crates/engine/native-render/src/hot_params.rs` (the `nobake.*`, `sky.*` and `atmo.*` dials).
Switch: none of its own. It is what Lighting Dynamic draws ([graphics-options.md](../post/graphics-options.md), "Lighting"); the `render.param` dials are in "Dials".


Lighting Dynamic with no baked ambient: every texel's light is solved
from the live sun, the sky, every emitter and two to three bounces, and
the view gets haze and shafts from the same sun and sky. It sits between
the bake's transport ([live-gi.md](live-gi.md)) and layer 3's arm
([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). The rule
that must hold: at the authored sun, each cluster's mean light is within
10% of Retail's, so a map keeps its palette and its brightness.

The three Lighting values draw a level's ambient three ways:

| Lighting | Ambient | Built in |
|---|---|---|
| Retail | the game's own pages | retail |
| Dynamic | our bounce only: no baked ambient | this page |

## What Dynamic draws

Dynamic draws the live sun (the cascades, soft), the atmosphere, the local
lights, the sky's light and the live bounce, and nothing from a baked
lightmap page: no layer of a bundle page, no retail page, no sun split.

| Path | Under Dynamic | Code |
|---|---|---|
| A world batch with a bundle | the arm's Dynamic group, whatever the Lightmaps row or `lightmap.source` say | `ProgramSet::lit_batch_pick` |
| Its layers | the page's live `ambient` (or the live sky term, below), zero vectors, zero baked sun, and the live normals (or zero) in the `shade` binding: never a baked layer | `program::layer_sources`, `BundleBatches::layers` |
| A world batch with no bundle | the sky group: the arm with the live sky term (at `nobake.sky`) and the sun the level's sky names, `N.L` under the cascades and the clouds ("No bake"); with no sky sun the sky term alone | `ProgramSet::install_sky`, `sky_write` |
| The live bounce's mode | `Live` (`Alone` for the bounce view); `gi.bounce` 0 brings no baked ambient back, there is no `gi.live` | `live_bounce::mode_of` |
| An object's lighting sample | the live ambient at the texel, else the live sky term at the object's centre, plus the bundle's sun on the flat normal towards the live sun, unshadowed (the record's direct share takes the cascades' shadow on the GPU); with no bundle, the sky term at `nobake.sky` plus the no-bake sun's `k` on the flat normal, unshadowed in the sample (the cascades shadow it on the GPU) | `relight::ObjectLight::at_dynamic`, `relight::SkyLight` |
| A rebake | holds no BSP on retail pages | `level_light::rebake_job::Job::holds_in` |

The arm's Dynamic sun has no baked tangent frame (the sun layer is zero),
so a bump map's sun is turned along the tangent's x: a flat normal's
facing is exact, a bumped texel's azimuth is not (`xps_lm_live_sun`'s
"no azimuth to carry" case, [live-sun-facing.md](live-sun-facing.md)).

### No bake

The owner's goal: open a map with no lightmap, drag the sun across the
sky, and see the whole map lit live. A BSP with no bundle of ours (the
bake not run yet, running, or failed) draws the no-bake path under
Dynamic; nothing of it is baked and nothing is baked for it.

```text
sun      the level's sky: the BSP's sky (scenario structure entry +0x40), else the first sky
         with a light; its first light with parameters, turned above the horizon (level_world::sky_sun)
texel    sky * nobake.sky  +  k * max(0, n . l) * S * cloud            linear, page units
k        nobake.sun * strength * colour / luma(colour)                  strength = scale * weight * clouds' share
n        the bump normal in the arm's frame (the flat normal turned along the tangent's x: no baked frame)
S        the cascades' soft lookup (drawn every frame)
object   sky(centre) * nobake.sky + k * max(0, l.z)                     the record's direct share takes S on the GPU
```

| Part | Built |
|---|---|
| The world's groups | `ProgramSet::install_sky` with the sky's `AuthoredSun`: the arm's block live (`p.y`), its ambient the sky term (`a.x`) at `nobake.sky` (`a.z`), its sun facing known (`d.w`); every layer the one-texel black ambient or zero layer. A batch with no page (a level with no lightmap) binds a white stand-in, which the arm under Dynamic does not draw |
| The sun | `ProgramSet::has_sun` and `sun_direction` take the sky's sun last, so `attach_sun` makes the cascades and `sun_frame` fits and draws them, casters and all; the object-shadow tiles stand down |
| Each frame | `sun_frame` writes the sky groups' block (`sky_write`): `k` at the live sun's strength, the atmosphere's colour for the live sun over the sky's (`xps_lm_sun_tint`), `gi.exposure` and `gi.shoulder` (`live_bounce::exposure_dials`). Dragging the sun or a dial changes the next frame; nothing is baked |
| Objects | `relight::SkyLight { sun }` with `nobake::k_now`, the `k` the world's last frame drew with |
| The fade | a world with a bounce whose first Dynamic frame comes within a second of a no-bake frame mixes its Dynamic blocks with a falling share of the no-bake look over `nobake::FADE_SECONDS` (1 s, smoothstep): `a.y` the share, `a.w` the no-bake sun's strength, `xps_lm_nobake` the look on the same normal, shadow and exposure (`Fade`, `bundle_fade_writes`). A map loaded with its bounce draws it at once |
| A failed bake | the no-bake path stays; `lighting.state`'s `dynamic.path` says `failed` with `dynamic.why` |
| `lighting.state` `dynamic.path` | `nobake` (waiting, preparing, loading), `blending` (with `nobake_share`), `ready`, `failed`, `off` (`dynamic_prep::path`) |

| Dial | Default | Mark |
|---|---|---|
| `nobake.sun` | 0.9 page units (`nobake::SUN_STRENGTH`) | **Guess**: a sunlit floor in the open; to be set on the lab so the map's mean at the authored sun is not under Retail's |
| `nobake.sky` | 1.4 (`nobake::SKY_GAIN`) | **Guess**: with no bounce the shade is the sky alone, so it stands over the bundle path's 1 |

The 10% rule of this page holds for the full path. The no-bake path's rule
is weaker: at the authored sun its mean is not darker than Retail's. Both
dials are unmeasured.

| Limit | Why |
|---|---|
| No bounce | interiors are the sky through their openings, the sun through them and the local lights, as "Its limits" above |
| Bump azimuth | the arm has no baked tangent frame here either: a flat normal's facing is exact, a bumped texel's azimuth is not (as the bundle's Dynamic arm) |
| Transfer | the no-bake light is linear; a bundle whose fit found Gamma22 encodes its own share, so the fade mixes two encodings for its second |
| Fade | per world, at its first Dynamic frame; a bundle that arrives under Retail and is switched to Dynamic later cuts |
| Studio | Studio's own World picture (`scenario_edit::native_view`) draws layer 3 through `FogSet` with the retail page and no arm, so it draws none of this; only the game's renderer does. Studio's sun drag writes the Environment draft, not the sky tag, so the background bake (keyed on `bake_dirty::Inputs`) never starts for a drag |

Unverified on screen; no frame of it is measured.

## How it works

### Slice 1: Bright Dynamic

Slice 1 builds the "too dark" fix: no baked ambient under Dynamic, with
the sky flat (the fitted sky as a uniform dome), every emitter at its
fitted strength, three bounces and exposure. Where it differs from the
full design below:

| Part | Built | The full design ("Sky light" to "Staying bright") |
|---|---|---|
| Sky radiance | each cluster's sky as a uniform dome `C`: the fitted sky senders' values, cosine-weighted over the upper hemisphere, times the recipe's `sky_gain` (`live::flat_skies`). `E_sky = gi.sky * o * C`, `D_sky` the same at a surfel | the atmosphere's SH through the bent cone (slice 2) |
| Sky visibility | baked per texel (its gather's receivers) and per surfel from the transport's sky-sender links: bent direction and openness, 4 bytes (`live_bounce::sky_word`). The bent direction is stored, not yet read | read through `cone(o)` (slice 2) |
| Placed lights | lamp taps per texel (up to 8, `light_share` at the receiver: facing, falloff or fade, a shadow ray) and the footprints per surfel, at each definition's fitted strength times `gi.lamps` | plus the light's live colour, on or off and function (slice 2 onwards) |
| Glow | each surfel's emission times its glow group's fitted scale, times `gi.glow` | the material's live function value |
| Fill | `F` per texel, the fit's fill with its own bounce, weighted `gi.fill * mix(1, gi.sky, o)`. The surfels emit no fill: its bounce is in `F` already (the solve is linear) | `M_fill` per surfel too |
| Bounces | burst and trickle ("Bounces"), `gi.bounces`, `gi.bounce.gain`. A burst receives every page, not those in view first | pages in view first |
| Key | per cluster at the bake: the log-mean luminance of the fit's light less the sun's direct term over that of the live light at the authored state, from the CPU solve (`live::key`), held in 0.5 to 2. No low-pass across portals | low-passed across portals |
| Auto | the log-mean of `D + I` over every surfel of the BSP against the bake's (`meter_ref`), in 0.7 to 2.5, computed by the passes on the GPU each working frame (`cs_meter`); it follows the solve, so no easing | the clusters in view, eased over 45 frames |
| Objects | the bundle's baked `ambient` (`relight::ObjectLight`) | the live texel |
| Captures | wait for `lighting.state`'s `live_bounce.phase` `settled` | `render.capture {gi: "converged"}` |

### Slice 2: Atmosphere

Slice 2 shapes the flat sky by Hillaire's model, colours the live sun
through it, shadows the sun with the clouds and gives the view an aerial
volume to read. Shade stays sky-blue: at the authored sun every texel's
sky scale is 1 (slice 1's light), and a turned sun moves only the model's
share.

| Part | Built | The full design |
|---|---|---|
| The model | on the CPU, small tables (`atmosphere::model`: transmittance 64 x 32, multi-scattering 16 x 16, radiance by a march through both), cached per look; on the GPU the transmittance (256 x 64), multi-scattering (32 x 32) and sky-view (192 x 108) LUTs from `atmosphere.wgsl`, the first two redrawn when the look changes, the sky-view when the sun moves. Both tables put texel i at i / (n - 1) of their range; the GPU reads go through Bruneton's remap `0.5 / n + x (1 - 1 / n)` (`unit_to_uv`), the CPU's `bilinear` reads the same texels | as built; nothing reads the sky-view yet |
| Sky shape | quadratic SH (9 a channel) of `(1 - a) * M + a * M_ref * lum(mean M) / lum(mean M_ref)` over the upper hemisphere (`atmosphere::sky_shape`), `a` = `sky.authored`; `P`, the painted sky, is `M_ref` | `P` from the clouds' sky cube |
| `E_sky` through the bent cone | each texel's and surfel's sky times `cone_mean(SH, b, sqrt(1 - o)) / cone_mean(SH_ref, up, 0)` a channel (`live_bounce.wgsl` `sky_scale`; `live_bounce::sky_scale` on the CPU), dimmed and greyed by `sky.cloud * cover` | as built |
| `k'` | the live sun's colour `k * T(sun) * fade / (T(sun_ref) * fade_ref)`, in the sun block's free words (`SunBlock::tinted`, `xps_lm_sun_tint`) and the surfels' relight | as built |
| Cloud shadow map | 1024 x 1024 `R16Float` over the BSP's square, an eighth redrawn a frame by the clouds pass (`fs_cloud_shadow`, 12 steps), read while the clouds drew within 2 frames: by the arm's sun (`xps_cloud_lit`), the surfels' relight and the sky cover. While the clouds drift the solve keeps trickling | as built; the froxels read it in slice 3 |
| Aerial perspective | `atmosphere::AerialLut`: a 32 x 32 x 32 `Rgba16Float` camera volume (in-scatter, transmittance), slices linear in depth to 3000 world units, drawn every Dynamic frame | read by slice 3's apply pass at `fog.aerial`'s share (`atmosphere::offer_to_volumes`); the fog blend is not built |
| Lamps | `live_bounce::set_lamps_live` takes each placed light's live colour times its state; a change restarts a burst | a feeder from the sim's lights |
| Captures | `render.capture {gi: "converged"}` asks the solve for a burst of 8 bounce passes and waits up to 120 presents for it to end | as built |
| Objects | `relight::ObjectLight` reads the live ambient of the texel under the object (`live_ambient_at`) in place of the bundle's: the live pages are read back every 8 working frames and at a burst's end, mapped 3 frames later | as built |
| `sky-light` item and Save | built ("The `sky-light` item") | as built |
| Not built | live bump vectors and glow's live function values (both change `.h2lb`); pages in view first; the `atmo.scale` fit; the fog blend; `lighting.state`'s LUT and cloud map rows. The sky repaint and the live fog colour are the day cycle's ([day-night.md](day-night.md)) | slice 2 |

```mermaid
flowchart LR
  subgraph Bake["Bake, once a BSP (no new rays)"]
    T[(transport.h2gi)] --> LB[".h2lb v3: gathers, sky visibility, lamp taps, fill, key"]
  end
  subgraph Change["When sun, sky, clouds or a lamp change"]
    SUN[live sun] --> LUT[atmosphere LUTs]
    LUT --> SKY[sky SH, sun colour]
    CL[cloud layer] --> CSM[cloud shadow map]
    SKY --> SOLVE[relight, bounce, receive]
    CSM --> SOLVE
    LB --> SOLVE
    SOLVE --> PAGE[live ambient pages]
  end
  subgraph Frame["Every frame"]
    PAGE --> ARM[layer 3 arm, exposure, shoulder]
    LUT --> FROX[froxels: haze, shafts, lamp volumes]
    CSM --> FROX
    FROX --> COMP[composite over the scene]
  end
```

### Sky light

**The atmosphere.** Hillaire's model: a transmittance LUT (256 x 64), a
multiple-scattering LUT (32 x 32) and a sky-view LUT (192 x 108), all
`Rgba16Float`. The first two are drawn when the map's atmosphere changes,
the sky-view when the sun moves. One compute invocation projects the
sky-view's upper hemisphere onto linear SH (four coefficients a channel), as
the clouds' `cs_sky_stats` reads the sky cube ([clouds.md](../post/clouds.md), "The sky cube").

**Keeping the map's palette.** The model gives the change with the sun;
the map gives the colour.

| Term | Formula | At the authored sun |
|---|---|---|
| Sky radiance | `L(d) = tint * ((1 - a) * M(d) + a * P(d) * mean(M) / mean(M_ref))` | `a = 1`: the painted dome's light |
| `tint`, per sky and channel | the fit's sky colour over the hemisphere mean of the bracket at the authored sun ([live-gi.md](live-gi.md), "Calibration and the fill") | an open floor gathers the fitted sky exactly |
| `M`, `M_ref` | the model at the live and the authored sun | equal |
| `P` | the painted sky from the clouds' sky cube (32 texels a face) | the retail sky |
| `a` | `sky.authored`, 0.6 | |
| Sun colour | `k' = k * T(sun) / T(sun_ref)`, `T` the transmittance LUT at the sun's elevation | `k`, the fit's |
| Below the horizon | the sun's `k'` falls to 0 over 4 degrees; the sky keeps its twilight from the multiple-scattering LUT, then holds `night.floor` ("Day and night") | not reached |

A map with no sky light (22 of 91 skies, **V**, live-gi.md) and a sealed
cluster take no sky term. A map's `sky-light` item (in `content/sky`,
beside its `clds` and `wrld` tags) can set the atmosphere's Rayleigh and Mie
scale, ground albedo and `a`; with no item the defaults are Earth's from
the paper, tinted as above.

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

**Sky visibility.** Geometry is static, so what each texel sees of the sky
is baked. The transport already holds it: each receiver's and surfel's
links to the 32 sky senders. The bake (`live::SkyFold`, `.h2lb` version 3)
folds them into four bytes:

| Stored, per receiver texel and per surfel | Format | Read as |
|---|---|---|
| bent direction `b` (world frame), length the share of open rays that agree | 3 x snorm8 | where the open sky is |
| openness `o`, the cosine-weighted share of rays that leave | unorm8 | 1 on an open floor, 0 in a sealed room |

`E_sky = o * dot(SH_L(b), cone(o))`: the sky's SH read along the bent
direction through a cone as wide as the openness. This is linear SH
visibility times linear SH sky, with the data of a bent normal and cone, so
a wall under a ledge takes the horizon's colour and a floor the zenith's.
Fine contact detail is not here: it is the bundle's `contact` channel
([lighting-tiers.md](lighting-tiers.md), slice 4) and the Contact pass.

**Clouds dim it.** The sky term is scaled by `1 - sky.cloud * cover`,
`cover` the cloud shadow map's mean over the page's cluster (its 1/16 mip),
and pulled towards grey by the same share. With Clouds Off the term is 1.

**Occluded share.** A texel or surfel with sky visibility 0 takes
`SKY_OCCLUDED` (0.25) of the open sky (`level_packs::live_bounce::sky_open`,
twin `sky_open` in `live_bounce.wgsl`; a Guess), because the gathers lose
the rock's bounce where a surfel's cell sits under the surface
([note](../notes/2026-12-07-coagulation-bounce-alone.md)) and Retail's
overhang is lit rock. A cluster with no sky (black `C`) stays dark. The
no-bake path holds the same share (`sky_visibility::OCCLUDED_SKY`).

**Hue.** The key is a luminance ratio, so it cannot carry a cluster's
colour. The bake first runs `live_bounce::fit_hue`: it scales each
cluster's flat sky `C` per channel, luminance-neutral, until the solved
texels' hue at the authored sun follows the fit's (the retail page), then
takes the key. Warm red rock stays warm instead of drawing the sky's
grey-blue. The no-bake path has no page to read and keeps `OPEN_SKY`'s hue.

**It bounces.** A surfel's direct light gains `D_sky = o * SH_L(b)`, so sky
light reaches under overhangs by the links, tinted by what it hit.

### Day and night

A time of day (`sun.time`) moves the sun along the map's world (a planet,
a Halo ring or a fixed sky), hands the night to a moon, and takes the sky
light, the painted sky, the fog and the clouds with the true sun, over a
dim cool floor: [day-night.md](day-night.md).

### Emitters

`R = rho * (D_sun + D_sky + D_lamps + I) + M_glow + M_fill`, per surfel, in
page units ([gpu-lightmaps.md](gpu-lightmaps.md), "Units").

| Emitter | On pixels, direct | Into the solve | Live inputs |
|---|---|---|---|
| Sun | the arm: `k' * n.l * S * cloud`, `n` the texel's smooth shading normal and `S` the cascades' soft lookup per pixel ([live-sun-facing.md](live-sun-facing.md)) | the solve's sun map, times the cloud map at the surfel | direction, `sun.scale`, `k'` |
| Sky | `E_sky` in the page | `D_sky` | the sky SH, cloud cover |
| Placed lights, "lightmaps only" ones too (lightmap mode 2: Coagulation's `mp_sphere_blue`, [note](../notes/2026-12-07-coagulation-interiors-dark.md)) | **lamp taps** in the page: per texel up to 8 of (light, share), the share the bake's exact direct term at unit strength with its traced visibility (`light_bake::placed`) | the traced footprint ([live-gi.md](live-gi.md), "Light sources") | colour, intensity, on or off, the definition's function (flicker) |
| The same lights' highlights | the guest's lights, drawn as retail draws them, diffuse off so nothing counts twice | | |
| Glowing materials (`shad +0x0c`) | the gather: an emitting surfel is a sender | `M_glow`, the fitted scale times the live function value | the material's animation |
| Glowing and lit objects, attached lights (muzzle, plasma, headlights) | retail's and Vibey's per-light passes | the four strongest through a 128-texel depth cube, the rest by cluster reach (live-gi.md, G5) | the live light array |
| The fill | `fill * F` in the page | `M_fill` | `gi.fill`, see below |

A lamp tap is 4 bytes. A baked light never leaks through a wall, since its
visibility was traced, and it costs nothing per pixel.

**The fill is an emitter.** The fit's fill is the light of emitters the
disc lacks ([live-gi.md](live-gi.md), "Calibration and the fill"). Dynamic
keeps it as a static emitter, apart from `ambient`, at `F` a texel
(`Rgb9e5Ufloat`) and `M_fill` a surfel. Its weight is `gi.fill` times
`mix(1, sky_now / sky_ref, o)`: indoors it stays (unseen lamps), in the
open it follows the live sky and goes down with the sun.

## Interfaces

### Dials

Each is a `render.param` (`game-core/src/hot_glue.rs`), so the Studio
Environment tool lists it ([light-lens.md](../../../apps/studio/light-lens.md):
"the lens lists every parameter the game lists"); `studio/src/play/look.rs`
gives `gi.exposure.auto`, `vol.on` and `vol.vr` a switch and
`gi.view` a choice, and draws the `vol.*` dials as the Volumetrics group
and the `sky.*`, `atmo.*` and `fog.aerial` dials as the Sky and
atmosphere group. The `gi.*` dials act under Dynamic; a change restarts a
burst. The `vol.*` dials act under Dynamic on the next frame's grid. The
`sky.*`, `atmo.*` and `fog.aerial` dials default to NaN, the map's
`sky-light` item (`atmosphere::FIELDS`); **Save to scenario...** writes them
into the item.

| Group | Param (default) | Does | Built |
|---|---|---|---|
| Sky | `sky.authored` (0.6), `sky.cloud` (0.5), `sky.repaint` (0.5) | painted against model; cloud dimming; how far the painted sky's colour follows the model as the sun moves | yes (`sky.repaint` in the sky tint, "Day and night") |
| Atmosphere | `atmo.rayleigh` (1), `atmo.mie` (1), `atmo.albedo` (0.3), `atmo.scale` (0.05 km a world unit) | the model's two scales; ground albedo; distance stretch | yes; `atmo.scale` not fitted |
| No bake | `nobake.sun` (0.9, at most 8), `nobake.sky` (1.4, at most 8) | the no-bake path's sun strength and sky term gain ("No bake"); **Guess** | yes |
| Day and night | `sun.time` (NaN), `sun.time.speed` (0), `sun.time.real` (0) | the clock hour on the map's world; clock hours a game second; 1 runs at the world's day length ("Day and night") | yes |
| | `moon.on` (1), `moon.strength` (NaN: a planet's 1/25, a ring's planet-shine 1/150), `moon.colour` (1: blue-teal 0.40, 0.52, 1; 0 white, 2 twice as far), `moon.offset` (0 degrees) | the moon as the night's light | yes |
| | `night.floor` (0.03) | the night sky's least light over the authored sky's open-floor luminance, tinted the moon's colour | yes |
| | `night.sky.up.r/g/b`, `night.sky.down.r/g/b`, `night.fog.r/g/b`, `night.dusk.day`, `night.dusk.night`, `night.dawn.night`, `night.dawn.day` | the night look's hemisphere colours, fog and the dusk and dawn blends; presets, ranges and references in [day-night.md](day-night.md), "The night look" | yes |

## Slices

Three slices, one lane each, in order. Every slice ends with a lab sheet of
close-ups in three columns: Retail, Dynamic with
the slice, at the authored sun and turned 90 degrees, with `profile.gpu` at
4K. The sheets' pinned cameras: Coagulation under base A's ramp, the cliff
foot in shade, base A's corridor and lower floor, the field; 05a's landing
zone; a 03a street and interior.

| | Slice | Builds | Close-ups on the sheet | Passes when |
|---:|---|---|---|---|
| 1 | Bright Dynamic (built) | sky visibility in `.h2lb` v3; `E_sky` and `D_sky` from each cluster's fitted sky as a flat dome; lamp taps and footprints, lightmaps-only lights too; glow materials of the BSP as emitters at their fitted scale; the fill as an emitter; burst and trickle with `gi.bounces` and `gi.bounce.gain`; the baked key, auto exposure, the shoulder, the floor; the dials; `ambient` no longer read under Dynamic | ramp shade, cliff foot, base A's corridor, a 03a interior; the cliff under a turned sun at frames 1, 3 and settled; each camera at `sun.time` 0.1, 0.3, 0.5 | shade is sky-blue, not black; the corridor reads as Retail's and `gi.lamps 0` darkens its pools and their bounce only; frame 3 within 5% of settled; each cluster's mean within 10% of Retail at the authored sun; nothing clips flat |
| 2 | Atmosphere (built) | the three LUTs, sky SH, `tint` and `sky.authored`, `k'`; `E_sky` through the bent cone, then with quadratic sky SH; the cloud shadow map (ground shadows in `xps_sun_lit`, surfels and sky cover read it); aerial haze in the grid, `atmo.scale`'s fit, the fog blend and live fog colour; sky repaint; live bump vectors; glow's live function values and the lamps' live colour and state; pages in view first, `gi: "converged"` captures, objects on the live texel; the `sky-light` item and Save | a sun sweep strip; shade colour at noon and dusk; Coagulation's field and Delta Halo's lake from above; Coagulation end to end; Delta Halo's far shore; a bumped wall under a turned sun | at the authored sun slice 2 equals slice 1 within 2/255; cloud shadows drift with the wind and match the clouds overhead; far cliffs take the sky's colour; with `fog.aerial` 0 the fog is retail's |
| 3 | Volumetrics (built) | the froxel grid's sun shafts and apply pass; lamp volumes; attached lights into the solve (cubes); the VR grid and its numbers | 05a's forest; base A's doorway into the sun; under a cloud gap; a dark corridor with the flashlight; a plasma shot past a wall | beams in true depth with the sun off screen, no bands at 64 slices; the cone is visible in the air; the wall lights and goes dark ticks later |

Slice 1 needs no clouds and no new pass; it is the "too dark" fix. Slice
3 owns the froxel grid; slice 2 adds its aerial haze and cloud shadows
through the two seams in "Haze and shafts", fed from its own. Slice 2's cloud shadow map
and slice 3's shafts are the god-rays lane. Glowing and lit objects as
dynamic lights are [native-lights.md](native-lights.md)'s;
of those, the attached ones (at most four) light the solve too.

## Rules and limits

**Cost targets** (M1 Max, 3840 x 2160, flat; taps priced at half the base
M3's 0.09 ms a million, a **Guess**, [notes/live-gi-technique.md](../notes/live-gi-technique.md)):

| Stage | Work | Target, ms |
|---|---|---:|
| Sky light, lamps, fill on pixels | inside the page: no per-pixel work | 0 |
| Solve, burst frame | 150,000 surfels relit, 7 M links read, the pages in view received | 0.5 to 1.0 |
| Solve, trickle frame | a quarter of that | 0.15 to 0.3 |
| Solve, settled | nothing | 0 |
| Atmosphere LUTs, sky SH | the sky-view on a sun change; the other two on an atmosphere change | 0.05 to 0.1, else 0 |
| Cloud shadow map | an eighth of 1024 x 1024, 12 steps | 0.1 to 0.2 |
| Froxels: inject and integrate | 0.92 M froxels, about 6 taps each | 0.4 to 0.6 |
| Froxels: apply | 8.3 M pixels, one 3D fetch and a blend | 0.6 to 0.9 |
| **All, sun and clouds moving** | | **under 3.0** |
| **All, sun still, Clouds Off** | the apply pass and the grid | **under 1.6** |

**Memory**, a BSP at the caps (150,000 surfels, 500,000 receivers) on top
of version 2's `.h2lb` and pages:

| What | Bytes |
|---|---:|
| Sky visibility, fill, glow (texels and surfels) | 4.9 MB |
| Lamp taps (mean 2 a lit texel, a quarter of texels lit, **Guess**) | 1 MB |
| LUTs and sky SH | 0.5 MB |
| Froxel grid, three volumes (two in-scatter for the history, one integrated) | 22 MB a game view flat; one grid for both eyes in VR (about 37 MB at 150 rows) |
| Cloud shadow map | 2 MB |
| Four depth cubes, 128 texels, `Depth32Float` | 1.6 MB |
| Radiance readback | 0.6 MB |

- A BSP with no `.h2lb` version 5 (none, or an older one, refused) draws
  the live sky term under Dynamic ("Before the bounce exists"), named once
  in the log.
- Mirrors and the live environment probe draw the world under Retail's
  light while Dynamic is drawn: the sun's block holds the view's rows, not
  the reflection's (`native_world_glue`'s mirror stage).
- A converted Halo 3 level keeps its own (or our baked) SH bundle under
  Dynamic: its world is the Halo 3 family's (`h3_render::bundles`), which
  has no sky term yet.
- Moving geometry neither blocks nor reflects the bounce, as in live-gi.md.
- Under Retail nothing here runs. The `Drawn` mode, sun only
  (live-bounce.md), is reached by no Lighting value.
- Slice 1's and 2's limits: one mip of live ambient; glow
  at its fitted strength (no animation); the lamps' live colour and state
  only through `set_lamps_live`, which nothing calls yet; auto exposure
  over the whole BSP, not eased; no portal low-pass on the key; exposure on
  the world's arm only, not on objects; objects' live ambient a few frames
  late; Halo's fog not yet scaled by `1 - fog.aerial`.
- Slice 3's limits: the aerial volume is drawn for the sun frame's camera,
  so a second view or eye reads the first's; the grid's air has no local
  fog volumes beyond the view's own fog plane, no wind noise); transparents
  take no haze; the attached lights are the first game view's only;
  `DENSITY`, `PLANAR_DENSITY`, `PHASE_FLOOR` and `vol.height`'s 40 units are
  guesses for the lab sheet to tune. A lamp's volume is as bright as the
  light it gives a wall times the air's density, which is faint in the
  default haze: `vol.lamps` (up to 256) is the dial that brings beams up.
- `sim.hashes` are equal across the row: the solve reads the scene and
  writes pixels.
- The solve, the meter and the grid hold no random number and no clock:
  the grid's jitter steps with its build count.

## Risks

| Risk | Sign | Answer |
|---|---|---|
| The disc's emitters explain 60% of the lightmap (03a: 61.8%, [note](../notes/2026-12-05-gi-checkpoint-03a.md)), so interiors rest on the fill | slice 1's interiors dim with `gi.fill 0` | the fill stays an emitter; the report names each cluster's share |
| Linear SH visibility is blunt: a slot of sky reads as a dim wide cone | soft light under ledges where Retail has a gradient | the cone read with quadratic sky SH (slice 2), no re-bake |
| The palette drifts from Halo's as the model takes over | a sheet reads "generic blue" | `sky.authored`; the key; the authored sun is always retail's colours |
| The visibility history | sun shafts that smear behind a fast turn; a moving object's shaft shadow lags | history on visibility only, reprojected through last frame's grid camera, none at a cut; `vol.history` (seconds) lower, or 0 for a capture |
| Lamps lit fresh every frame | a lamp cone's edge shimmers with no TAA | blue-noise jitter over the whole froxel, four samples on a history miss |
| 8-bit targets band a faint haze | steps in a dusk sky's haze | triangular blue-noise dither in the apply pass |
| The painted sun glow stays where it was painted | a turned sun and a glow that disagree | `sky.repaint` dims it; the clouds item's sun is already the live one |
| Clouds keep the solve in trickle for ever | 0.3 ms that never ends | cloud change under a threshold skips the relight |
| Objects trail the world by the readback | a Spartan lit a few frames late at a cut | a cut waits for the readback, as the reference phase does today |
| Auto exposure pumps | brightness breathing as the view turns | the meter is per cluster set, not per pixel; narrow range; off by one dial |
| VR cost | the apply pass twice | one grid for both eyes; off until measured |

## Not verified

- Every cost and size. Each slice's lab sheet measures its own.
- That the fitted sky colour per sky is right for every cluster that
  borrows it (live-gi.md, risk 7).
- That 32 sky senders give a bent direction smooth enough across a chart.
- That the retail fog's density and opaque distance give a usable
  `atmo.scale` on every map with a sky.
- That the chosen lights can be drawn with diffuse off without a second
  program set.
- That a 2048 x 2048 solve sun map and the cascades agree at shaft edges.
- Slice 3 has not been compiled, run or seen: its WGSL is checked by
  naga in its tests only, and the auto-layout bindings, the apply blend,
  the reprojection, the tile early out, the column-a-thread froxel pass's
  occupancy (14,400 threads at 16:9), the roof map, the planar fog's sign
  and the VR grid are unchecked on a GPU.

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
- Wronski, "Volumetric Fog", SIGGRAPH 2014 (the froxel grid):
  <https://bartwronski.com/wp-content/uploads/2014/08/bwronski_volumetric_fog_siggraph2014.pdf>
- Hillaire, "Physically Based and Unified Volumetric Rendering in
  Frostbite", SIGGRAPH 2015 (lights and fog in one grid):
  <https://www.slideshare.net/slideshow/physically-based-and-unified-volumetric-rendering-in-frostbite/51840934>
- Hillaire, "Physically Based Sky, Atmosphere and Cloud Rendering in
  Frostbite", SIGGRAPH 2016 (cloud shadows, sky light under cloud):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/s2016-pbs-frostbite-sky-clouds-new.pdf>
- Schneider, "The Real-time Volumetric Cloudscapes of Horizon Zero Dawn":
  <https://www.guerrilla-games.com/read/the-real-time-volumetric-cloudscapes-of-horizon-zero-dawn>
- Mitchell, "Volumetric Light Scattering as a Post-Process", GPU Gems 3
  (today's `fs_shafts`): <https://developer.nvidia.com/gpugems/gpugems3/part-ii-light-and-shadows/chapter-13-volumetric-light-scattering-post-process>
- Ramamoorthi and Hanrahan, "An Efficient Representation for Irradiance
  Environment Maps", 2001 (sky light as SH): <https://cseweb.ucsd.edu/~ravir/papers/envmap/>
- Sloan, "Stupid Spherical Harmonics Tricks", 2008 (SH products, cones):
  <https://www.ppsloan.org/publications/StupidSH36.pdf>
- Jimenez and others, "Practical Real-Time Strategies for Accurate
  Indirect Occlusion", 2016 (bent normals and cones):
  <https://www.activision.com/cdn/research/Practical_Real_Time_Strategies_for_Accurate_Indirect_Occlusion_NEW%20VERSION_COLOR.pdf>
- Stachowiak, "Global Illumination Based on Surfels", SIGGRAPH 2021:
  <https://www.ea.com/seed/news/siggraph21-global-illumination-surfels>
- Lagarde and de Rousiers, "Moving Frostbite to Physically Based
  Rendering" (exposure, metering):
  <https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/course-notes-moving-frostbite-to-pbr-v2.pdf>
- Hable, "Filmic Tonemapping Operators":
  <http://filmicworlds.com/blog/filmic-tonemapping-operators/>; Narkowicz,
  "ACES Filmic Tone Mapping Curve":
  <https://knarkowicz.wordpress.com/2016/01/06/aces-filmic-tone-mapping-curve/>

## Related

live-bounce.md (the surfels, links, gathers and passes
this extends), [live-gi.md](live-gi.md) (the transport, the fit, the fill,
G2 to G5), [lighting-tiers.md](lighting-tiers.md) ("Dynamic": rows 3, 7
and 10), [gpu-lightmaps.md](gpu-lightmaps.md) ("Units"),
[dynamic-lighting.md](dynamic-lighting.md),
[clouds.md](../post/clouds.md) ("The shafts", the sky cube),
[glamour.md](../post/glamour.md),
[native-water-fog.md](../world/native-water-fog.md),
[light-lens.md](../../../apps/studio/light-lens.md).
