# Dynamic, fully live: sky light, bounces, haze and shafts

Status: Design. Nothing on this page is built; it extends the live sun's bounce ([live-bounce.md](live-bounce.md)), which is.
Code: none yet. It grows `crates/formats/level-packs/src/live_bounce.rs`, `crates/tools/light-bake/src/live.rs`, `crates/engine/native-render/src/live_bounce.rs` and `live_bounce.wgsl`, and adds `atmosphere.rs`, `volumes.rs` and a `sky-light` content item beside `sky-clouds`.
Switch: none of its own. It is what Lighting Dynamic draws ([graphics-options.md](../post/graphics-options.md), "Lighting"); the `render.param` dials are in "Dials".

Lighting Dynamic with no baked ambient: every texel's light is solved
from the live sun, a live sky, every emitter and two to three bounces, and
the view gets haze and shafts from the same sun and sky. It sits between
the bake's transport ([live-gi.md](live-gi.md)) and layer 3's arm
([gpu-lightmaps.md](gpu-lightmaps.md), "What layer 3 draws"). The rule
that must hold: at the authored sun, each cluster's mean light is within
10% of Retail's, so a map keeps its palette and its brightness.

Evidence labels are those of [dynamic-lighting.md](dynamic-lighting.md)
("Evidence labels"). Every cost is an **Estimate** until slice D0.

```text
today      ambient' = max(0, baked + E_live - E_ref)            first sun's bounce only
this page  ambient' = X * max(floor, E_sky + E_bounce + E_lamps + fill * F)
           light(n) = shoulder(ambient' * (1 + s * dot(vec, n - z)) + X * k' * max(0, dot(sun, n)) * S * cloud)
```

## Why the bounce-only sheet is dark

The lab's `coagulation-bounceonly-v13.jpg` (middle column: direct sun and
the live bounce alone) reads well on lit surfaces and black in every shadow.

| Seen | Cause | Answered by |
|---|---|---|
| Every shadow is black | the gathers leave the sky senders out, so a shaded texel gets no sky light ([live-bounce.md](live-bounce.md), "Gathers") | "Sky light" |
| Bounce is weak in the open | physics: most of an open texel's 256 rays leave the level, so its bounce share is small. Retail's shade outdoors is sky light, not bounce | "Sky light"; `gi.bounce.gain` |
| Base interiors are black | placed lights and glow reach only the baked `ambient` | "Emitters" |
| Sunlit ground is under Retail | the fit sits under Retail and leaves the rest to the fill ([note](../notes/2026-12-07-coagulation-sunlit-dark.md)) | "The fill is an emitter"; "Staying bright" |

## How it works

```mermaid
flowchart LR
  subgraph Bake["Bake, once a BSP (no new rays)"]
    T[(transport.h2gi)] --> LB[".h2lb v2: gathers, sky visibility, lamp taps, fill, key"]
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
| `a` | `sky.authored`, 0.6 (**Design**) | |
| Sun colour | `k' = k * T(sun) / T(sun_ref)`, `T` the transmittance LUT at the sun's elevation | `k`, the fit's |
| Below the horizon | the sun's `k'` falls to 0 over 4 degrees; the sky keeps its twilight from the multiple-scattering LUT | not reached |

A map with no sky light (22 of 91 skies, **V**, live-gi.md) and a sealed
cluster take no sky term. A map's `sky-light` item (in `content/sky`,
beside its `sky-clouds` item) can set the atmosphere's Rayleigh and Mie
scale, ground albedo and `a`; with no item the defaults are Earth's from
the paper, tinted as above.

**Sky visibility.** Geometry is static, so what each texel sees of the sky
is baked. The transport already holds it: each receiver's and surfel's
links to the 32 sky senders, which the `.h2lb` leaves out today. The bake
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

**It bounces.** A surfel's direct light gains `D_sky = o * SH_L(b)`, so sky
light reaches under overhangs by the links, tinted by what it hit.

### Emitters

`R = rho * (D_sun + D_sky + D_lamps + I) + M_glow + M_fill`, per surfel, in
page units ([gpu-lightmaps.md](gpu-lightmaps.md), "Units").

| Emitter | On pixels, direct | Into the solve | Live inputs |
|---|---|---|---|
| Sun | the arm: `k' * n.l * S * cloud` (cascades, as today) | the solve's sun map, times the cloud map at the surfel | direction, `sun.scale`, `k'` |
| Sky | `E_sky` in the page | `D_sky` | the sky SH, cloud cover |
| Placed lights, "lightmaps only" ones too (lightmap mode 2: Coagulation's `mp_sphere_blue`, [note](../notes/2026-12-07-coagulation-interiors-dark.md)) | **lamp taps** in the page: per texel up to 8 of (light, share), the share the bake's exact direct term at unit strength with its traced visibility (`light_bake::placed`) | the traced footprint ([live-gi.md](live-gi.md), "Light sources") | colour, intensity, on or off, the definition's function (flicker) |
| The same lights' highlights | Vibey's chosen lights for the 16 nearest the eye, diffuse off so nothing counts twice ([vibey-lighting-lights.md](vibey-lighting-lights.md)) | | |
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

### Bounces

One pass of the links adds one bounce; the fixed point is every bounce.
Two to three is how fast a change shows, and it is the energy too: at a
mean reflectance of 0.3, three bounces hold 97% of the series.

| Phase | Each frame | Ends |
|---|---|---|
| Burst, after a change of sun, sky or a lamp over a threshold | relight every surfel; bounce every surfel `gi.bounces` times over that many frames (3), reading the newest values; receive the pages in view | 3 frames: bounce 1 shows in the frame of the change, 3 by the third |
| Trickle, while clouds drift, a lamp flickers or a glow animates | relight and bounce surfels `i = f (mod 4)`; receive pages `p = f (mod 8)`, pages in view first | 24 frames after the last change |
| Settled | nothing | the next change |

A day cycle or a dragged sun stays in the burst's first row at one bounce
pass a frame. The schedule counts frames, never the clock, as
`live_bounce::Schedule` does, so a sun moved every frame settles where one
set there does. `render.capture {gi: "converged"}` runs the passes to the
fixed point before the frame.

`gi.bounce.gain` scales `rho` in the links (1.0; held under the value that
makes the series diverge), for the owner's "make that better" where sky
light alone leaves the open flat.

**Objects** read the same texel as the world. The surfels' radiance is read
back when a pass lands (0.6 MB, a few frames late), and
`relight::ObjectLight` evaluates the gather, sky and lamp taps of the texel
under the object on the CPU through `live_bounce`'s CPU solve. SH probes
stay [lighting-tiers.md](lighting-tiers.md) slice 8.

**Bump vectors** (`red`, `green`, `blue`) stay the bake's until slice D10,
which writes one live direction a texel: the bent sky direction and the
gather's mean sender direction, weighted by their light.

### Haze and shafts

One froxel grid a view carries aerial perspective, sun shafts and lamp
volumes (Wronski; Hillaire's unified volumetrics).

```text
grid      160 x 90 x 64 slices, exponential in depth to the far plane, Rgba16Float
inject    sigma = retail fog's density (the view's atmosphere state) * volume.density + atmosphere * atmo.scale
          L_in  = k' * phase(sun) * S_cascade * cloud_map          sun, shadowed by level, objects and clouds
                + sky SH mean                                       sky fill
                + sum of chosen lights * falloff (* cone shadow)    lamp volumes, at most 8 a tile
integrate front to back: (in-scatter, transmittance) per froxel
apply     one full-size pass after the last opaque op: scene * T + L, one trilinear fetch at the pixel's depth
```

| Part | Design |
|---|---|
| Aerial perspective | the same LUTs: distance haze takes the sky's colour towards the sun and away from it. Halo's maps are under 1 km across, where Earth's air is clear, so `atmo.scale` stretches distance; its default makes the haze at the retail fog's opaque distance equal the retail fog's density there |
| Halo's fog | the sky's atmospheric fog stays in the passes, scaled by `1 - fog.aerial` (0.5), and its colour follows the live sky: `fog * L(view) / L_ref(view)`. Planar and patchy fog are untouched. At the authored sun with `fog.aerial` 0 the fog is retail's |
| Sun shafts | the sun term above. Through cloud gaps by the cloud shadow map, through trees and doorways by the cascades, in true depth, with the sun off screen. Phase: Henyey-Greenstein, `volume.g` 0.7 |
| Cloud shadow map | 1024 x 1024 `R16Float`, top down over the BSP's bounds: optical depth of the cloud layer towards the sun, an eighth redrawn a frame. One fetch each in `xps_sun_lit` (ground shadows), the surfels' relight, the sky's cover and the froxels |
| Lamp volumes | the chosen lights of [vibey-lighting-lights.md](vibey-lighting-lights.md) binned to froxel tiles; a cone that Ultra shadows reads its own map |
| No history | each froxel is jittered along its ray by a fixed hash and the grid is blurred once in x, y. Nothing reads last frame, so a capture is one frame ([lighting-tiers.md](lighting-tiers.md), "Dynamic" rules) |
| The clouds' `fs_shafts` | stays for the sky's own pixels; its add over terrain is dropped where the froxels draw |
| The painted sky | sky pixels are multiplied by `mix(1, M(d) / M_ref(d), sky.repaint)` in the apply pass, so the dome warms and dims with the sun. 1 at the authored sun |
| VR | one grid covering both eyes (`immersive::cover`), off until measured |

This is the god-rays lane the owner queued behind the cloud sign-off
(cloud shadow map plus volumetric shafts), and it replaces row 7 and slice
11 of [lighting-tiers.md](lighting-tiers.md) (a quarter-resolution march).
Transparents drawn before the apply pass take the haze of the opaque
surface behind them.

### Staying bright

The frame is 8-bit display values with no tone-mapping chain
(`COLOUR_FORMAT`, `Rgba8Unorm`), and a float chain would retune every glow
and screen effect ([graphics-options.md](../post/graphics-options.md),
"Considered and given no row"). So exposure lives in the light, in page
units, and the HUD, effects and sky keep retail's values.

| Step | Formula | Why |
|---|---|---|
| Key, baked per cluster | `key = logmean(retail page) / logmean(live light)` at the authored state, low-passed across cluster portals | the map is as bright as Retail where it starts, whatever the fit explained |
| Exposure | `X = gi.exposure * key * auto` | one dial for the owner |
| Auto | `auto = clamp(target / meter, 0.7, 2.5)`, `meter` the area-weighted log-mean of `D + I` over the surfels of the clusters in view, eased over 45 frames (faster when brightening) | a turned sun or a dark hall stays readable; the range is narrow so night is still night |
| Floor | `max(floor, .)`, `floor = gi.floor * tint * contact` (0.03) | no pixel is black: the lowest shade is a dim sky colour with its creases |
| Shoulder | `light` unchanged under `gi.shoulder` (0.8), rolled off to 1.5 above | the sun at `X` over 1 does not clip the base map flat (Hable's and Narkowicz's curves, on light) |
| Look terms | Vibey's `contrast`, `bounce_sat` and `shade_depth` apply after, at the identity by default | one arm, [lighting-tiers.md](lighting-tiers.md) "Vibey" |
| Post | Glamour's bloom and highlight shoulder, unchanged ([glamour.md](../post/glamour.md)) | |

## Interfaces

**The file.** `.h2lb` version 2 (`level_packs::live_bounce`), still keyed
by the bundle's state hash. `BAKE_VERSION` moves; the transport's trace
does not (`cache::TRACE_SINCE` stays), so a re-bake is a fit and a fold,
about a minute a BSP.

| The bake adds | Per | Bytes | From |
|---|---|---:|---|
| Sky visibility (`b`, `o`) | receiver texel, surfel | 4 | the receivers' and surfels' links to the 32 sky senders |
| Lamp taps | receiver texel | 4 a tap, at most 8 | `light_bake::placed` at unit strength |
| Lamp footprints | placed light | small | the transport's |
| Fill `F` | receiver texel, surfel | 4 | `cache::Baseline::fill` |
| Glow group and scale | surfel | 2 | the fit's glow groups |
| Key | cluster | 4 | the CPU solve at the authored state against the retail page |
| Authored sky reference | BSP | 64 | the sky's fitted colour, `M_ref`'s SH |

### Dials

Each is a `render.param`, so the Studio Light lens lists it with no change
to the lens ([light-lens.md](../../../apps/studio/light-lens.md): "the lens
lists every parameter the game lists"). **Save to map...** writes the
`sky-light` item, which closes the lens's "Not saved" row for the sun and
bounce values.

| Group | Param (default) | Does |
|---|---|---|
| Live GI | `gi.live` (1) | 0 draws today's `baked + E_live - E_ref`, for sheets |
| | `gi.sky` (1) | the sky term's strength |
| | `gi.bounces` (3), `gi.bounce.gain` (1) | bounce passes a burst; reflectance scale |
| | `gi.lamps` (1), `gi.glow` (1) | placed lights' and glow's strength |
| | `gi.fill` (1), `gi.floor` (0.03) | the fill emitter's share; the floor |
| | `gi.view` (0) | one term alone: 1 sky, 2 bounce, 3 lamps, 4 fill, 5 exposure as grey |
| Exposure | `gi.exposure` (1), `gi.exposure.auto` (1), `gi.shoulder` (0.8) | "Staying bright" |
| Sky | `sky.authored` (0.6), `sky.cloud` (0.5), `sky.repaint` (0.5) | painted against model; cloud dimming; dome tint |
| Atmosphere | `atmo.rayleigh` (1), `atmo.mie` (1), `atmo.scale` (fitted) | the model's two scales; distance stretch |
| Haze and shafts | `fog.aerial` (0.5), `volume.density` (1), `volume.shafts` (1), `volume.g` (0.7), `volume.lamps` (1) | "Haze and shafts" |

`lighting.state` grows `live`: the phase (`burst`, `trickle`, `settled`),
bounce passes run, `key` and `auto` for the eye's cluster, the LUTs' and
the cloud map's last redraw, and the grid's size.

## Slices

One lane each, in order. Every slice ends with a lab sheet of close-ups in
three columns: Retail, Dynamic today (`gi.live 0`), Dynamic with the
slice, at the authored sun and turned 90 degrees, with `profile.gpu` at 4K.

| | Slice | Builds | Close-ups on the sheet | Passes when |
|---:|---|---|---|---|
| D0 | Sheet and measure | the pinned cameras as a lab script; `profile.gpu` of today's Dynamic; `gi.live` | Coagulation: under base A's ramp, cliff foot in shade, base A lower inside, field; 05a landing zone; a 03a street | the baseline is on record |
| D1 | Sky light, flat | sky visibility in `.h2lb` v2; `E_sky` and `D_sky` from the fitted sky colour as a uniform dome; `gi.sky`, `gi.exposure`, `gi.floor`; `ambient` no longer read | ramp shade, cliff foot | shade is sky-blue, not black; open ground within 15% of Retail |
| D2 | Emitters | lamp taps and footprints, glow emission with live function values, the fill as an emitter | base A's corridor and lower floor; a 03a interior | the corridor reads as Retail's; a lamp turned off (`gi.lamps 0`) darkens its pool and its bounce only |
| D3 | Bounces | burst and trickle, `gi.bounces`, `gi.bounce.gain`, pages in view first, `gi: "converged"` captures, objects on the live texel | cliff under a turned sun at frames 1, 3 and settled; a Spartan crossing a shadow edge | frame 3 within 5% of settled |
| D4 | Exposure and look | the baked key, auto exposure, the shoulder, the `sky-light` item and Save | each camera at `sun.time` 0.1, 0.3, 0.5 | each cluster's mean within 10% of Retail at the authored sun; nothing clips flat |
| D5 | Atmosphere | the three LUTs, sky SH, `tint` and `sky.authored`, `k'`, global cloud dimming | a sun sweep strip; shade colour at noon and dusk | at the authored sun D5 equals D4 within 2/255 |
| D6 | Cloud shadow map | the map; ground shadows in `xps_sun_lit`; surfels and sky cover read it | Coagulation's field and Delta Halo's lake from above | shadows drift with the wind and match the clouds overhead |
| D7 | Sun shafts | the froxel grid, sun term, apply pass; flat only | 05a's forest; base A's doorway into the sun; under a cloud gap | beams in true depth with the sun off screen; no bands at 64 slices |
| D8 | Aerial perspective | the atmosphere's haze in the grid, `atmo.scale`'s fit, the fog blend and live fog colour | Coagulation end to end; Delta Halo's far shore | far cliffs take the sky's colour; with `fog.aerial` 0 the fog is retail's |
| D9 | Lamp volumes and moving lights | chosen lights in the grid; attached lights into the solve (cubes) | a dark corridor with the flashlight; a plasma shot past a wall | the cone is visible in the air; the wall lights and goes dark ticks later |
| D10 | Polish | sky repaint, live bump vectors, the VR grid and its numbers, the cone read with quadratic sky SH | dusk and dawn on three maps; a bumped wall under a turned sun | the owner's sign-off sheet |

D1 to D4 need no clouds and no new pass; they are the "too dark" fix. D6
and D7 are the god-rays lane and start after the owner signs off the cloud
sheet; D5 does not wait for them.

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
| Exposure meter | one reduce over the surfels | under 0.05 |
| **All, sun and clouds moving** | | **under 3.0** |
| **All, sun still, Clouds Off** | the apply pass and the grid | **under 1.6** |

**Memory**, a BSP at the caps (150,000 surfels, 500,000 receivers) on top
of today's `.h2lb` and pages:

| What | Bytes |
|---|---:|
| Sky visibility, fill, glow (texels and surfels) | 4.9 MB |
| Lamp taps (mean 2 a lit texel, a quarter of texels lit, **Guess**) | 1 MB |
| LUTs and sky SH | 0.5 MB |
| Froxel grid, two volumes | 15 MB flat; one grid for both eyes in VR |
| Cloud shadow map | 2 MB |
| Four depth cubes (D9) | 1.6 MB |
| Radiance readback | 0.6 MB |

- A BSP with no `.h2lb` version 2 draws today's Dynamic, named once.
- Moving geometry neither blocks nor reflects the bounce, as in live-gi.md.
- Under Retail and Evolved nothing here runs.
- `sim.hashes` are equal across the row: the solve reads the scene and
  writes pixels.
- The solve, the meter and the grid hold no random number and no clock.

## Risks

| Risk | Sign | Answer |
|---|---|---|
| The disc's emitters explain 60% of the lightmap (03a: 61.8%, [note](../notes/2026-12-05-gi-checkpoint-03a.md)), so interiors rest on the fill | D2's interiors dim with `gi.fill 0` | the fill stays an emitter; the report names each cluster's share |
| Linear SH visibility is blunt: a slot of sky reads as a dim wide cone | soft light under ledges where Retail has a gradient | the cone read with quadratic sky SH (D10), no re-bake |
| The palette drifts from Halo's as the model takes over | a sheet reads "generic blue" | `sky.authored`; the key; the authored sun is always retail's colours |
| No temporal filter on the froxels | bands or crawl in shafts | 64 slices, fixed jitter, blur; a history like the clouds' resolve is the fallback, with `converged` captures |
| 8-bit targets band a faint haze | steps in a dusk sky's haze | ordered dither in the apply pass |
| The painted sun glow stays where it was painted | a turned sun and a glow that disagree | `sky.repaint` dims it; the clouds item's sun is already the live one |
| Clouds keep the solve in trickle for ever | 0.3 ms that never ends | cloud change under a threshold skips the relight |
| Objects trail the world by the readback | a Spartan lit a few frames late at a cut | a cut waits for the readback, as the reference phase does today |
| Auto exposure pumps | brightness breathing as the view turns | the meter is per cluster set, not per pixel; narrow range; off by one dial |
| VR cost | the apply pass twice | one grid for both eyes; off until measured |

## Not verified

- Every cost and size. D0 measures today's Dynamic; each slice measures itself.
- That the fitted sky colour per sky is right for every cluster that
  borrows it (live-gi.md, risk 7).
- That 32 sky senders give a bent direction smooth enough across a chart.
- That the retail fog's density and opaque distance give a usable
  `atmo.scale` on every map with a sky.
- That the chosen lights can be drawn with diffuse off without a second
  program set.
- That a 2048 x 2048 solve sun map and the cascades agree at shaft edges.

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

[live-bounce.md](live-bounce.md) (the surfels, links, gathers and passes
this extends), [live-gi.md](live-gi.md) (the transport, the fit, the fill,
G2 to G5), [lighting-tiers.md](lighting-tiers.md) ("Dynamic": rows 3, 7
and 10), [gpu-lightmaps.md](gpu-lightmaps.md) ("Units"),
[dynamic-lighting.md](dynamic-lighting.md),
[clouds.md](../post/clouds.md) ("The shafts", the sky cube),
[glamour.md](../post/glamour.md),
[native-water-fog.md](../world/native-water-fog.md),
[light-lens.md](../../../apps/studio/light-lens.md).
