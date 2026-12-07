# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the content item, the Graphics row and live tuning are built and tested on a headless device; the look has been judged on the preview and on Delta Halo, the cost is an estimate. The Halo-style veils (soft shell, opacity, contrast, the paint grade), the crossfade with the painted layers and the painted shape (the painted layers' own clouds stood up through the slab) are built and unit-tested, not yet seen on a running game. Studio's Light lens tunes every field live and saves it into the map's item; it is tested on a fake game, not yet on a running one.
Code: `crates/engine/native-render/src/clouds.rs` (`Clouds::apply`, `Clouds::make_noise`, `Clouds::sky_cube`, `SkyCube`, `SkyCube::poll_report`, `PaintCube`, `paint_scope`, `painting`, `Sun`, `SunSource`, `sky_report`, `note_sun`, `Params`, `fine_step`, `clock`, `noise`, `light`; in `clouds.wgsl` also `cirrus`, `march_layer`, `edge_erode`, `thinned`, `paint_at`, `painted_cloud`, `shaped_cloud`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `clouds_sky.wgsl`, `clouds_paint.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::clouds`), `frame_graph/probe.rs` (`Walk::sky_cube`, `Walk::paint_cube`, `Walk::cube_faces`, `face_camera_of`, `Mips`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`), `object_program.rs` (`sky_fade_module`), `object_program_gpu.rs` (`PlannedDraw::sky_fade`, `LitObjects::issued`); `crates/formats/shaders/src/psh/wgsl.rs` (`PixelOptions::sky_fade`, `SKY_FADE_WGSL`, `sky_fade_rows`); `crates/platform/sky-clouds/src/lib.rs` (`SkyClouds`, `FIELDS`, `get`, `loaded`, `set`, `set_override`, `overrides`, `fade_band_now`, `painted_share`, `note_fading`, `fading`); `crates/extensions/game-render/src/native_objects_glue/sky.rs` (`faded_parts`, `draw`), `native_objects_glue.rs` (`ObjectsPass::mirrored_packets`, the paint cube's draws); `crates/extensions/game-render/src/sky_clouds_package.rs` (`load`, `install`, `ensure`, `state`, `report`, `sky_json`), `crates/extensions/game-core/src/hot_glue.rs` (`declare_cloud_params`), `crates/extensions/game-core/src/sandbox.rs` (`level_clouds`), `crates/games/h1-convert/src/sky_clouds.rs` (a converted level's layer), `native_world_glue.rs` (`load_bsp`, the call at a map's first BSP); `crates/tools/workspace/src/sky_clouds.rs` (the builder); `crates/apps/studio/src/play/engine.rs` (`clouds_of`, `Engine::clouds_json`, `Engine::set_param`), `crates/apps/studio/src/play/look.rs` (`dials`, `plan_save`, `write`), `crates/apps/studio/src/ui/light.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.params`, `clouds.set`, `clouds.save`, `light.params`, `light.set`); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/`. Tests: `clouds::tests`, `crates/engine/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds_package::tests`, `play::engine::tests`, `play::look::tests`, `api::tests::world_tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, in the style Horizon Zero Dawn and Frostbite describe, high above the terrain with gaps of sky between the clouds. The clouds sit in the map's painted retail sky rather than replace it: their light, their haze and their brightness come from that sky ([The sky cube](#the-sky-cube)), the sun from the map's item (or the Dynamic lighting), the far layer breaks up and thins into it, and the painted horizon (its haze and mountains) stays in view. The look it aims at is a natural late-day sky (the owner's references: Red Dead Redemption 2 and Flight Simulator): mostly open sky with a few broad banks kilometres across, crisp bodies whose rims and bases fray into wisps torn downwind, thin cloud you see through, soft grey-blue undersides a little darker than the lit tops, sunward edges that glow, a thin sheet of cirrus streaks high above, and shafts where the sun breaks through. Not dense rounded blobs with soft shells (the owner's "blobs of mayo", [the note](../notes/2026-12-06-clouds-decks.md)).

Over a sky with painted cloud layers the item makes Halo 2's look instead ([Halo veils](#halo-veils)): the painting's own clouds, at their full resolution and placement, stood up as tall soft banks mostly 70% see-through ([The painted shape](#the-painted-shape)), graded to the painting's own tones, crossfading with the painted layer, which keeps the sky below about 15 degrees of elevation.

Each map's item mixes decks and towers (`deck`) and picks a style for the rims (cumulus billows or wispy fibres) to match its retail sky. A weather map places the clouds and sets each one's type and height; shape and detail noise volumes build them, a finer octave of the detail frays their thin parts (`edge`), the detail is drawn out along the wind (`streak`) and thin cloud is thinned further (`thin`); the sun's light is marched through them in four scattering octaves (Hillaire's and Nubis's approximation, the later octaves' weight `multi`) with a two-lobe Henyey-Greenstein phase (`silver`) and a powder term on the single scattering only (`powder`); the sky's light comes from above, from the painted sky's upper hemisphere (`sky_strength`), shaded by the cloud above, with the bounce of its horizon from below (`bounce`); a sheet of cirrus streaks lies above the layer (`cirrus`); a quarter of the pixels are marched and blended with last frame's result; the sun's shafts are blurred from the clear sky round it; and the scene's depth puts terrain and towers in front.

It is an experiment: the Graphics row Clouds (`graphics.clouds`, Off or On) defaults to Off and both presets write Off. A map draws clouds only when its content names a `sky-clouds` item for it. The rule: a cloud reads the same in both eyes of a headset.

## Where it runs

```
 game view ops ──▶ [sky cube] ──▶ [clouds] ──▶ [Edge] ──▶ [Glamour] ──▶ HUD, UI
                   when due        per game view, after its last op
```

After each game view's last op and its graph stages (`walk_with`, `cloud_views`), before Edge anti-aliasing and Glamour, so Edge smooths the clouds against the towers and Glamour blooms their lit rims. It reads the scene's depth and writes the scene's colour; it is not a stage of the sky pass, which draws the sky model, and it adds no second sky pipeline: the sky cube replays the view's own sky stages. The stages are named `clouds` and `clouds sky` in `profile.gpu`.

## How it works

| Step | When | What | Code |
|---|---|---|---|
| Sky cube | the first frame, a cut, and every 600 frames (`SKY_REFRESH`) | the view's sky stages drawn into six 32² faces, their mips, and one compute invocation for the numbers | `Walk::sky_cube`, `SkyCube::finish`, `clouds_sky.wgsl` |
| Paint cube | with `paint_shape` over 0: the first frame, a cut, and every 20 frames (`PAINT_REFRESH`) | the sky's painted cloud layers alone drawn over black into six 512² faces, their mips, and one workgroup for the numbers ([The painted shape](#the-painted-shape)) | `Walk::paint_cube`, `PaintCube::finish`, `clouds_paint.wgsl` |
| Noise | the first frame a target set draws clouds | five compute passes: shape 128³, detail 64³, weather 256² (`Rgba8Unorm`), then each volume's mip chain, each level the mean of the one above | `Clouds::make_noise`, `clouds_make.wgsl` (`cs_down`) |
| March | every frame, half width by half height (full size with `full_res`) | each texel's ray through the layer's slab: coarse steps in clear sky, fine steps in cloud, at most 192 samples; 6 towards the sun at a step in cloud; reads the sky cube's numbers and its blurred texel along the ray; then the cirrus behind what the layer lets by | `fs_march`, `march`, `march_layer`, `cirrus` |
| Resolve | same size | the march blended with last frame's result reprojected, clamped to the march's 3x3 neighbourhood in YCoCg | `fs_resolve` |
| Shafts | same size | 24 taps from each texel towards the sun's place on the screen over the resolved clear sky round it (one channel, `R16Float`) | `fs_shafts` |
| Composite | full size, scissored to the view | the result upsampled over the scene, `scene * transmittance + light`, plus the shafts in the sun's colour | `fs_composite`, the blend state |

### The sky cube

The map's sky model, drawn once per level into a small cube, is what the clouds take from the painted sky. `Walk::sky_cube` (in `frame_graph/probe.rs`) replays the game view's sky stages (`Pass::Sky`, the stages that mirror) into each face through the live probe's face cameras at 32 texels a side (`face_camera_of`, `face_words_of`, `mirror::Replay::Probe`; the faces' world z is turned, as the probe's), copies each into the cube (`SKY_SIZE`, 6 levels), and the probe's box filter (`Mips`) makes its levels. `Walk::cube_faces` is the probe's own face loop, with the world left out. The cube is drawn when never drawn, on a cut (a load, a revert, a BSP switch: a new sky) and every 600 frames (`SKY_REFRESH`, for a sky model that loaded after the cut's frame); a frame whose view draws no sky leaves it.

One compute invocation (`cs_sky_stats`, its CPU twin `light::sky_stats`) reads 512 directions spread evenly over the sphere (`SKY_DIRS`, a Fibonacci sphere) at level 2 (8 texels a face: the sky blurred over about 11 degrees) and writes four vectors the march binds as a uniform. The same pass copies them to a buffer of their own that `SkyCube::poll_report` maps a few frames later for `render.clouds` (`sky_report`, [agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)); a map that fails is logged once and the report keeps the last numbers.

| Number | What | Read as |
|---|---|---|
| `ambient` | the upper hemisphere's light, cosine-weighted (linear: the display value squared); the peak luma above -0.05 of z | the sky's light on the clouds; the tone cap's floor |
| `bounce` | the horizon ring's mean light (`|z|` under 0.15: the painted haze and mountains); 1 when the peak reaches 0.02 | the bounce; whether the cube holds a sky |
| `sun` | the brightest lobe: the luma-weighted mean direction of the directions within 0.9 of the peak, at least 0.02 high | reported only (`render.clouds`'s `sky.cube.lobe`), to aim an item's `sun_azimuth_deg` by |
| `sun_hue` | the lobe's light at luma 1; the mean luma | reported only |

A cube not drawn yet, or drawn black (a sky whose model is not loaded), holds no sky: the clouds take the item's `ambient` and no cap (`sky_valid`). `the_sky_cubes_sun_is_its_glow_and_its_light_the_domes` holds the twin on a dusk sky; `the_sky_cubes_numbers_are_the_cpus` holds the GPU's numbers to it on the preview's painted sky (the sun's azimuth, so the faces' directions and the z turn agree, the peak and the light).

### The noise

| Texture | Channels | Tile |
|---|---|---|
| Shape | r: Perlin-Worley (four octaves of gradient noise from 4 cells, remapped by Worley octaves from 4 cells); g, b, a: three-octave Worley from 4, 8 and 16 cells | `shape_size` world units, and a second sample at 0.23 of its frequency |
| Detail | r, g, b: three-octave Worley from 2, 4 and 8 cells; a: the fibres, Worley from 16 and 32 cells | `detail_size` |
| Weather | r: towers' coverage (Worley cells from 12 for distinct clouds, over gradient noise from 4 for regions of more and fewer, stretched to fill 0 to 1); g: cloud type; b: cloud height; a: decks' coverage (five octaves of gradient noise from 3 cells: broad sheets torn by smaller gaps, 0.3..0.7 stretched to 0 to 1) | `weather_size` |

Every function tiles (lattice cells wrap), so a repeat sampler shows no seam. `clouds_noise.wgsl` holds them once for both modules; `clouds::noise` is its CPU twin, function for function, and `the_gpu_noise_is_the_cpu_noise` holds the GPU's texels to it within 1.5/255. `the_volumes_mip_levels_are_the_means_of_the_first` holds the last level of each chain to the mean of the first.

The march picks each volume's level by its footprint: the larger of the march texel's cone at that distance and a tenth of the step (`lod_of`, `FOOT_STEP`), so the strands stay sharp where the eye resolves them and far cloud reads a blurred volume, not a sparkle of the finest one.

### The density

At a world point, with `h` its height in the layer (0 base, 1 top; outside the layer there is no cloud):

| Step | Formula | Code |
|---|---|---|
| Coverage | ends with distance: times `1 - smoothstep(0.35 R, 0.8 R, dist)`, `R` the item's `max_distance`, `dist` across the ground from the eye (`COVER_FADE_START`, `COVER_FADE_END`), so a deck breaks up into scattered clouds and then stops, with no lid where the march ends. Towers `smoothstep(lo, lo + 0.3, weather.r)`, `lo = 1 - 1.15 · coverage · (1 - deck / 2)`: 0 below the threshold, so the sky between clouds is clear. Decks `smoothstep(m - 0.1, m + 0.1, weather.a)`, `m = 0.5 + (0.5 - coverage) / 2`: full over about `coverage` of the sky, ramping in at a sheet's rim. The point's coverage is `max(towers, sheet · min(2 · deck, 1))`: the sheets at full strength from `deck` 0.5, a higher `deck` thinning the towers; its share of deck (`flat`) is `deck` where the sheet is the larger, 0 where the towers are: towers stand in a deck's gaps | `weather_at`, `light::distance_cover`, `light::coverage`, `light::sheet_coverage`, `light::weather_cloud` |
| Wind frame | weather, shape and detail are sampled in the wind's frame (along, across); the weather and the shape squeezed along the wind by `stretch`, so clouds are drawn out along it, and the detail and the edge noise by `streak`, so torn strands stream downwind | `along_wind`, `light::along_wind` |
| Type and top | type `cloud_type + (weather.g - 0.5) / 2`; a tower's top `mix(0.5, 1, type) · mix(0.7, 1, weather.b)` of the layer, a deck's `mix(0.2, 1, weather.b²)` (mostly low, a few parts heaving up the whole layer), mixed by `flat`; `hn = h / top` | `light::cloud_kind`, `light::cloud_top`, `light::deck_top` |
| Profile | by `style` and `flat`: cumulus (0) full within 4% of the layer above the base (a flat base), wispy (1) fading in over the lower 40% of its own cloud and a deck over 30% (a soft base, no cut edge underneath); then `1 - hn^p`, `p` 2 for a tower (narrowing to nothing at the top) to 2.5 for a deck (full further up, its top billowing) | `light::height_gradient` |
| Larger sample | the shape again at 0.23 of its frequency and an offset (`LARGE`, `LARGE_OFFSET`): its Perlin-Worley scales the coverage from 0.55 to 1.2 (`large_scale`), so the shape's tile does not repeat across the sky, and its Worley octaves curl the shape's own lookup by up to 0.05 of a tile times `curl` (`SHAPE_CURL`) | `large_at`, `light::large_scale`, `light::column` |
| Shape | the shape's r remapped by its Worley octaves (weighted 0.45, 0.35, 0.2: the finer billows count) and stretched to 0..1 from 0.65..0.95 for a tower, so the Worley billows stand out, and from 0.5..0.95 for a deck, so its lumps still read; then cut: `remap(base, 1 - k, 1, 0, 1) · smoothstep(0, 0.3, k)` with `k` the scaled coverage times the profile, so the cut rises towards the top and only the billows reach it; inside the cut a cloud runs up to 1 at its cores whatever the coverage, so low coverage makes fewer, smaller clouds, each still a solid mass | `light::base_shape`, `light::shape_cloud` |
| Erosion | the detail, sampled `curl` round the shape's Worley octaves, eats `1.5 · m · detail · (1 - c)^0.35` (`DETAIL_GAIN`) off the cloud `c`, reaching far in from the rim (a core of 1 keeps its shape), so the rim is torn into the detail's pattern. Cumulus (`style` 0): `m` the billows (r, g, b weighted 0.625, 0.25, 0.125), wispy at the base and billowy above (the billows or their inverse by `hn`). Wispy (1): `m` the fibres (a, g, b weighted 0.5, 0.3, 0.2). The fine steps and the light march's first two samples erode by the detail's texel out to half of `max_distance` (`DETAIL_REACH`, fading to its mean over the last quarter), and by its mean (0.5, no fetch) beyond and in the rest of the light's march, so the strands the eye sees shade themselves and a thinned rim is lit through | `light::erode`, `cloud_in` (`FINE`, `SHADE`) |
| Edge | the view's own samples (`EDGE_FINE`) only: the detail again at `edge_size` of its tile, drawn out by `streak`, curled by the detail and offset (`EDGE_OFFSET`), eats `edge · strands · (1 - c)^0.5 · mix(1, 0.6, hn)` (`EDGE_REACH`), `strands` the edge noise's billows turned inside out (wisps) mixed 0.4 with its fibres: thin parts fray first and a base more than a top, so a cloud's rim and base trail wisps and a core keeps its shape. The light's samples leave it out | `edge_erode`, `light::edge_erode` |
| Density | `smoothstep(0, softness, c)`, the item's `softness`: at 0.3 (the default) full from 0.3 of the eroded cloud in, so a body is solid to its eroded edge and the strands the erosion leaves stand out crisp; at 0.8 to 1 a soft shell whose optical depth rises over the whole cloud, the blurred rim of a painted veil (a dense cloud with that shell reads as a blurred blob from the ground, so only a thin one takes it) | `soften`, `light::soften` |
| Thinning | times `mix(1, smoothstep(0, 0.9, k), thin)`, `k` the scaled coverage times the profile: where little is kept (a sheet's rim, a small cloud, the top of the profile) the cloud is thinner, so thin cloud is see-through and only the fuller banks are solid | `thinned`, `light::thinned` |
| Extinction | the cloud times `density` per world unit (0.06 on Delta Halo: a full cloud's optical depth reaches 1 in about 17 units, so its edge is a surface, not a haze); with an `opacity` set, `-ln(1 - opacity) / (thickness · 0.567)` in its place, so the layer's fullest column (a deck the whole layer deep, its profile integrating to `FULL_COLUMN`) hides that share of the sky | `march`, `light::density_of` |

`light::cloud` is the CPU twin of `cloud_in` (the edge noise left out: it only eats cloud), and `light::column` gives a column's densest cloud and optical depth near the eye (no distance end). Delta Halo's broken deck item and every veil item leave over 30% of the columns of a weather tile clear and have no cloud below the base, and a veil's cloudy columns are see-through (their mean optical depth under its full column's): `decks_and_towers_leave_gaps_and_a_deck_covers_more` (the CPU's noise, which also holds a deck layer's cover and optical depth over the same layer as towers') and `both_styles_leave_clear_sky_and_nothing_below_the_base` (the GPU's textures). `a_deck_is_a_sheet_with_a_soft_base` holds the deck's profile, `the_opacity_sets_a_full_columns_depth` the opacity's density.

The weather map, a tile of `weather_size` over ten times the shape's, places the clouds; the larger sample breaks the shape's repeat between them. The weather map and the shape drift with `wind`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Light march | `d`, the optical depth towards the sun at the full extinction: 6 samples, the first two of the cloud with its detail (`FINE_LIGHT`), the rest of the shape eroded by the detail's mean, each half a stride longer than the last, out to 400 world units (`LIGHT_REACH`), so a cloud shades its own base and the far side of its billows. The samples take the point's own weather and larger sample (both span far more than a light march), a fetch each | `light_depth` |
| Sun through the cloud | `Σ b^i · e^(-a^i·d) · phase(cos, c^i)` over 4 octaves, `a = 0.4`, `b` the item's `multi` (0.7 by default), `c = 0.5` (`MS_ATTEN`, `MS_ECC`): the first octave is single scattering (Beer's law), the later ones the multiply scattered light, going further, dimmer and more evenly spread, so a thick mass is shaded but keeps its form and its light; a higher `multi` lifts a thick body and lets a sunward edge glow | `light::sun_scatter` |
| Phase | `4π · mix(HG(-0.25k), HG(0.85k), silver)` (`G_BACK`, `G_FORWARD`, the item's `silver`, 0.5 by default), `k` the octave's eccentricity: a narrow forward lobe, about 85 times the light across the sun at single scattering (the bright rims and the glow round the sun where it breaks through), and a broad back one that lights the sunlit side, over isotropic | `light::phase_k` |
| Powder | `mix(1, 1 - e^(-2(c + d)), powder · (1 - smoothstep(0.7, 1, cos)))` on the first octave only: a point with little cloud round it has had little light scattered in, so the cracks between billows are darker wherever the view is more than about 45 degrees from the sun. The multiply scattered light is left whole, so a sunward edge glows rather than going brown | `light::powder_dim` |
| Sky's light | the cube's upper hemisphere (`ambient`) times the item's `sky_strength` (3 by default: the cube's light is linear, the display value squared, and a cloud lit by the whole painted dome reads about as bright as the dome at 3), or the item's `ambient` with no cube | `sky_light` |
| Ambient | the sky's light times `mix(ambient_bottom, 1, hl) · mix(0.6, 1, hn) · e^(-0.8 c_up)`, `c_up` the shape 150 units above (`AMBIENT_PROBE`, `OWN_BASE`, `AMBIENT_OCC`), so an underside is a soft grey-blue a little darker than the top (Delta Halo's belly keeps 0.42 of the top's sky light, about fair-weather cumulus's contrast), never heavy or brown; plus the bounce, `bounce · ring · (1 - hl)` (the item's `bounce`, 0.35 by default), `ring` the cube's horizon ring times `sky_strength` (the item's `ambient` with no cube), so a base is lifted in the horizon's colour | `ground_light`, `light::ambient_share`, `light::sky_occlusion`, `light::bounce` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |
| Exposure | the cloud's light over its cover through `1 - e^(-1.3x)` (`EXPOSURE`), as a display value like the scene's own (`Rgba8Unorm`, no sRGB view): then its luma held under `max(2.2 · behind, 0.8 · peak)`, `behind` the sky cube's blurred luma along the ray and `peak` the cube's peak luma, rolling off from 0.75 of that cap (`TONE_CAP`, `TONE_FLOOR`, `TONE_KNEE`): a lit top may stand out of the sky behind it, never glare against it, and a dim belly is left alone | `light::tone`, `tone_cap`, `tone_capped`, `light::tone_cap`, `light::capped_luma` |
| Aerial perspective | `h = 0.9 · (1 - e^(-dist / (0.6 · max_distance)))` (`HAZE`, `HAZE_REACH`) by the front's distance: `h` of the cloud's colour is taken to the sky cube's blurred texel along the ray (the item's `ambient` with no cube), and `h` of its cover taken away, so a far cloud thins into the painted sky behind it | `light::haze`, `haze_colour`, `march` |

`the_shader_constants_are_the_twins` holds the shader's constants to `light`'s.

### The paint grade

```
 volumetric colour ──▶ squeeze luma to mid tone's (contrast) ──┐
                                                               ├─ mix by paint ──▶ haze ──▶ out
 lit share s ──▶ ramp(smoothstep(0.35, 1, s)):                  │
   shadow tone (cooled by the sky opposite the sun, far side)  │
   ── mid tone ── lit tone (warmed by the sky's glow, sun side) ┘
```

| Term | Formula | Code |
|---|---|---|
| Lit share | per step, the luma of the step's light (sun and sky, as the march has it) over the light it would get with no cloud round it (the sun through no depth, the whole sky from above, the step's own bounce), clamped to 0..1, averaged as the light is (`T · (1 - e^-σ·dt)`) | `march_layer` |
| Ramp | `smoothstep(0.35, 1, s)` (`RAMP_LOW`) places the cloud on the item's three tones, `shadow_tone` at 0, `mid_tone` at 0.5, `lit_tone` at 1, linear between, as a gradient map | `ramp_at`, `ramp`, `light::ramp_at`, `light::ramp` |
| Sides | by `f = 0.5 + 0.5 cos`, `cos` the view's cosine to the sun: the lit tone times `mix(1, warm, side · f)`, `warm` the hue (at luma 1) of the sky cube's brightest lobe, the item's sun tint with no cube; the shadow tone times `mix(1, cool, side · (1 - f))`, `cool` the hue of the painted sky opposite the sun's azimuth, 17 degrees up, the item's `ambient` with no cube; each held to 0..1 | `painted`, `light::tinted`, `light::hue_of`, `light::sun_side` |
| Squeeze | the volumetric colour's luma pulled towards the mid tone's, `L' = m + contrast · (L - m)`, its hue kept; 1 leaves it | `squeeze`, `light::squeeze` |
| Grade | `mix(squeezed, painted, paint)`, then the haze as before: at `paint` 1 the cloud carries the painting's colours and the volume adds parallax, form and its soft self-shadow | `march_layer` |

`the_grade_ramps_the_painted_tones_and_squeezes_the_light` holds the twins.

### The cirrus

```
 cirrus_altitude ─ ─ ─ ─ ─ ─ ═══ ══  ═════ ═══  ─ ─   streaks: one plane, 3 fetches
 layer top       ──────────────────────────────────
                     ▒▒▒░    ▒▒▒▒▒▒░      ▒▒░        the volumetric layer, marched
 altitude        ──────────────────────────────────
 eye ●
```

A thin sheet of ice cloud above the layer, where the ray crosses the plane at `cirrus_altitude` before the scene's surface (`cirrus`, then composited behind what the layer lets by in `march`). Its sheets are the weather map's broad field (a) at a quarter of the cirrus's frequency (`CIRRUS_BROAD`), about the item's `cirrus` share of the sky; its bands are the shape's Perlin-Worley in one slice and its fibres the detail's finer octaves curled by the bands, all in the wind's frame squeezed `cirrus_stretch` times along it over a tile of `cirrus_size`, so the streaks run downwind and converge on the horizon. A full sheet hides at most 0.7 of the sky (`CIRRUS_ALPHA`).

It is lit as a thin cloud: the sun through the single-scattering phase (bright towards the sun) plus the sky's light, through the same exposure, cap and haze as the layer, reaching twice the march's reach and fading below `horizon_fade_deg`. It costs three fetches a ray where it is, none where `cirrus` is 0.

The sun (`clouds::Sun`, `Walk::clouds`, `to_sun`, `sun_colour`) is, on a Halo 3 level, the sun its sky names under every Lighting value (`glamour::sky_sun`, [dynamic-lighting.md](../../../games/h3/dynamic-lighting.md#the-sun)); else the Dynamic lighting's direction when that row runs and the frame noted one (`glamour::sun`); otherwise the item's `sun_azimuth_deg` and `sun_elevation_deg`. Each is lit `sun_tint * sun_strength`, from one direction over every cloud whatever the painted sky behind it, so a cloud has a lit side and a shadowed side. The sky cube never sets the sun: a painted sky with no warm patch has no lobe to find, and its brightest patch can be a painted cloud. The shafts use the same sun. `render.clouds` reports the sun in force (`sky.sun`, `source` `sky`, `dynamic` or `item`), the frame's noted sun (`sky.noted`) and the cube's lobe (`sky.cube.lobe`), so an item's azimuth can be set to the painted glow's heading.

### The march

```
 clear sky: coarse steps (3 fine)     cloud: fine steps
 ──o─────────o─────────o──┐  hit      ┌─o──o──o──o──o──o──o──o──── 6 empty: coarse again
                          └─ back one ┘
```

A fine step is the longer of the item's shortest (`fine_step`: a 28th of the layer's thickness, `FINE_STEPS_ACROSS`, and no more than 0.5 of optical depth through a full cloud, `STEP_OD`) and 1% of the distance (`DT_GROWTH`), so a cloud is sampled as a volume near the eye and far cloud takes longer steps. The ray starts a coarse step times the dither into the slab. A coarse step samples weather and shape only (clear weather costs one fetch and strides two coarse steps, `CLEAR_STRIDE`); one that finds cloud backs up a coarse step and goes on fine, with the larger sample, the detail, the light and the cloud above; six fine steps without cloud go back to coarse. A ray takes at most 192 samples.

It ends at the transmittance floor (`transmittance_floor`: 0.01 for cumulus up to 0.05 for wisps, and a step never takes it lower), at `max_distance` along the ray, and where the coverage is gone (0.8 of `max_distance` across the ground). The cover fades below `horizon_fade_deg` of elevation (4 to 10 degrees on the shipped items), so the painted horizon stays, by the haze's share, and, where the sky faded a painted cloud layer this frame, in over the blend band (`volume_share`, [The painted clouds](#the-painted-clouds)). The cirrus fades the same way.

The dither is keyed by the ray's world direction in cells of a march texel's angle (`cone`), so each march texel has its own and both eyes share it; it moves on by the golden ratio each frame.

### The shafts

The sun's shafts are a radial blur (Mitchell, "Volumetric light scattering as a post-process", GPU Gems 3): from each march texel, 24 taps over 0.6 of the way to the sun's place on the screen, each weighing the clear sky there (the resolved transmittance, over sky texels of the scene's depth only) by `cos^24` of its angle to the sun and 0.94 of the last tap's weight. A deck's gaps and a ridge's notches throw rays; a sky with no cloud near the sun gives an even glow.

The sum's mean times 0.4 (`SHAFT_GAIN`) and the item's `shafts` is added in the sun's colour over everything in the view, the terrain too. None when the sun is behind the eye (faded in from 84 to 60 degrees off the view's forward) or below the horizon. The first tap is dithered by a fixed hash of the direction, so the rays have no bands and do not flicker.

A top-down map of the optical depth towards the sun would give shafts in true depth, the cloud's shadow on the ground and the lake, and cloud-on-cloud shadow from one fetch; it needs a hook in the scene's lighting for the ground shadow and a channel of its own through the resolve, and is not built.

### Depth

A ray's `t` is view depth (`clouds::rays` scales each ray to a unit component along the camera's forward), so it compares with the W-buffer's `depth * far` directly. The march stops at the farthest surface of its 2x2 footprint; a stored depth at or above `sky_depth` is sky and does not stop it. The march also writes the view depth of the cloud's front (transmittance-weighted); the composite hides the cloud where the pixel's own surface stands in front of that front, so a tower's edge is sharp at full resolution.

### Temporal reprojection

The resolve takes the march's cloud point (or, with no cloud, the march's far end) through this eye's last world-to-clip, samples last frame's result there, clamps it to the box of the march's 3x3 neighbourhood in YCoCg (luma and two chroma axes, so a clamped colour keeps its hue rather than drifting green as a per-channel RGB box lets it) and keeps 88% of it (`HISTORY_WEIGHT` 0.12). A new size, a new game view or the first frame resolves from the march alone.

## Both eyes

Each eye of a stereo draw walks the frame on its own targets ([stereo-single-pass.md](../stereo-single-pass.md)), so each has its own `Clouds`, its own history and its own camera. What keeps a cloud the same in both:

| Part | Why it matches |
|---|---|
| The volume | in world space: the eyes see one cloud from 6.4 cm apart |
| The clock and the frame | `clock` keys them by the eye draw (`immersive::walk_eyes`), so the second eye gets the first's wind offset and dither frame |
| The dither | keyed by the ray's world direction in cells of a march texel's angle, not by the pixel: the eyes see a distant point along almost one direction (about 1e-4 radians apart at 200 units, against about 1e-3 a cell) |
| The noise | each target set makes it with the same functions; it is the same bits |
| The shafts | from each eye's own resolved result towards the sun's place in that eye: the same rays a few texels apart |

`the_eyes_share_the_dither` and `two_eyes_see_the_same_clouds` (each eye its own `Clouds`, 6.4 cm apart) hold this.

## The content item

A `sky-clouds` item is one YAML document of `sky_clouds::SkyClouds`, scoped to maps by its `maps`; it adds no tag and changes no map (client scope). `content/sky/package.toml` lists the shipped ones; a map takes the last item whose `maps` name it, and a map no item takes draws no clouds. The game reads the package from the checkout `h2 play` was built from (`game_core::native_map::checkout_path`; the working directory without one) once per map load, at its first BSP (`native_world_glue`'s `load_bsp`, `sky_clouds_package::ensure`), whatever else the map draws, and the renderer reads `sky_clouds::get` every frame. `render.clouds` on the agent reads the layer in force, its source (`package`, `level`, `none`) and file, each link to the level's own layer, the session's overrides and the layer as YAML ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)). Studio lists the items under **Sky**; an editor is not built.

A converted level (from the store) has its own layer: the Halo 1 import writes a `sky-clouds` document from the level's sky ([sky.md](../../../games/h1/assets/sky.md), "Clouds"), and the Halo 3 import one from the level's authored `[clouds]` in `content/halo3/levels/<stem>.toml`, its fallback sun the sky's ([scenario.md](../../../games/h3/scenario.md)), to `<data>/tags/<game>/levels/<stem>/clouds.yaml`. The map load takes it when the map is served from a store level's image and no package item names the map (`game_core::sandbox::level_clouds`, `sky_clouds_package::load`). A package item that names the map wins.

| Field | Default | Unit |
|---|---|---|
| `coverage` | 0.35 | the share of the sky that is cloud, 0 clear to 1 overcast |
| `altitude`, `thickness` | 600, 450 | world units (z up, about 3 m each): the base well above terrain and towers |
| `density` | 0.1 | extinction per world unit |
| `wind` | [2.0, 0.6] | world units a second |
| `detail` | 0.5 | erosion, 0 to 1 |
| `cloud_type` | 0.6 | 0 stratus, 0.5 cumulus, 1 cumulonimbus; the weather map varies it 0.25 either way |
| `style` | 0 | 0 cumulus to 1 wispy, or a blend |
| `deck` | 0 | 0 towers (separate cumulus) to 1 decks (wide stratocumulus sheets with gaps, towers in the gaps); the sheets are full from 0.5 |
| `stretch` | 1 | how many times longer along the wind than across, 1 to 16 |
| `curl` | 0 | how far the detail curls round the shape and the larger sample curls the shape, 0 to 2 |
| `full_res` | false | march every pixel, not one in four: sharp strands in a thin layer, about four times the march's cost |
| `shape_size`, `detail_size`, `weather_size` | 700, 70, 12000 | world units a tile |
| `sun_tint`, `sun_strength`, `ambient` | warm white, 1, pale blue | linear colour; the sun is `sun_tint * sun_strength` always; `ambient` holds with no sky cube |
| `ambient_bottom` | 0.4 | the share of the sky's light at a cloud's base, 0 to 1 |
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees (azimuth from +x towards +y), the sun unless the Dynamic lighting's runs |
| `max_distance` | 8000 | world units; the coverage ends from 35% to 80% of it across the ground; the haze's and the detail's reach scale with it |
| `horizon_fade_deg` | 5 | degrees of elevation below which the cloud fades into the sky, 0 to 90 |
| `sky_depth` | 0.999 | stored depth that counts as sky |
| `shafts` | 1 | the sun's shafts' strength, 0 (none) to 4 |
| `edge` | 0.5 | the edge erosion fraying thin rims and bases into wisps, 0 to 1 |
| `edge_size` | 0.35 | the edge noise's tile over the detail's, 0.05 to 4 (smaller: finer strands, seen up close) |
| `streak` | 1 | how many times longer the detail and the edge noise are along the wind than across, 1 to 16 |
| `thin` | 0.5 | how much thinner cloud is where the coverage is low, 0 to 1 |
| `powder` | 0.3 | the powder's darkening of the single scattering in the cracks, 0 to 1 |
| `multi` | 0.7 | each multiple-scattering octave's light over the last's, 0 to 0.95 |
| `bounce` | 0.35 | the bounce at the layer's base over the sky cube's horizon ring, 0 to 2 |
| `silver` | 0.5 | the forward lobe's weight in the phase, 0 to 1 |
| `sky_strength` | 3 | the sky cube's light on the clouds, times, 0 to 8 |
| `cirrus` | 0 | the cirrus's share of the sky, 0 (none) to 1 |
| `cirrus_altitude` | 4000 | the cirrus's world z |
| `cirrus_size` | 12000 | world units a tile of the cirrus's streaks |
| `cirrus_stretch` | 6 | how many times longer the cirrus's streaks are along the wind, 1 to 16 |
| `softness` | 0.3 | the share of the eroded cloud over which the density rises to full, 0.1 (crisp) to 1 (a veil's soft shell) |
| `opacity` | 0 | the opacity of the layer's fullest column, 0 to 0.95; sets the march's density in place of `density`; 0 leaves `density` |
| `contrast` | 1 | the volumetric light's luma pulled towards the mid tone's, 0 to 1 (1: none) |
| `paint` | 0 | the volumetric light (0) blended to the painted tones (1) |
| `side` | 0 | how far the sky's glow warms the lit tone on the sun's side and the sky opposite cools the shadow tone, 0 to 1 |
| `shadow_tone`, `mid_tone`, `lit_tone` | blue-greys | display colours, 0 to 1: the painted mask's darkest, middle and brightest thirds |
| `blend_low_deg`, `blend_high_deg` | 15, 30 | degrees of elevation: the painted layers alone below the first, the volume alone above the second (low below high); read only where a painted layer fades |
| `paint_shape` | 0 | the shape from the painted cloud layers (1) or the procedural weather (0), a blend between ([The painted shape](#the-painted-shape)) |
| `paint_mean` | 0.3 | a typical painted cloud's opacity, 0.02 to 0.95 |
| `paint_spread` | 1 | the opacity's spread from the mean, 0 to 1: at 1 the brightest painted patches opaque and the thin edges clear, at 0 the mean wherever there is cloud |
| `paint_gain` | 1 | the painted value's gain before the opacity, 0.1 to 4 |
| `paint_detail` | 0.5 | how much the painting's fine texture carves the cloud, 0 to 2 |
| `paint_height` | 0.6 | how much a painted column's top follows its opacity, 0 (every column the slab's depth) to 1 (a thin one 0.3 of it) |

The defaults are the Halo 1 converter's base (`h1_convert::sky_clouds`, which scales the sizes and the density by the level's height); the shipped items set their own.

An item may also list `painted_clouds`: the `shad` tag names of the sky model's painted cloud layers it crossfades with ([The painted clouds](#the-painted-clouds)). The list is the item's, not the layer's: `SkyClouds::parse` leaves it out and `sky_clouds::painted_clouds` reads it.

### The painted clouds

A Halo 2 sky model draws its painted clouds in one of two ways, read from the disc's tags (each sky's `mode`, its `shad`s and their `stem`s; `h2 shader <map> <tag>` prints one):

- **A layer of its own**: a part whose shader is a cloud template, `two_alpha_clouds` or `sky_two_alpha_clouds` (a mask times a tiled cloud texture, alpha blended), over the dome's other parts. The volumetric layer crossfades with it.
- **In the dome picture**: the dome's own picture has cloud in it. It stays; it cannot be taken out without new art.

```
 elevation 90° ┐ volume alone: parallax, form, both eyes
     blend_high ┤ ── painted α × (1 - w), volume cover × w, w = smoothstep(sin low, sin high, sin el) ──
     blend_low  ┤ painted layer alone: its far banks, the dome's horizon banks, haze, mountains
             0° ┘
```

While the volumetric layer draws, each sky part whose shader the map's item lists fades out over the item's blend band (`blend_low_deg`, `blend_high_deg`; 15 and 30 degrees on the shipped items) and the volume's cover fades in over it, so the two meet in one band with no seam and the painted horizon keeps its banks. `native_objects_glue/sky.rs` (`faded_parts`) marks such a part's draws with the band (`PlannedDraw::sky_fade`, `sky_clouds::fade_band_now`) where it records the sky's draws, and notes whether any part faded this frame (`sky_clouds::note_fading`), which the march reads for the volume's side (`sky_clouds::fading`, `Params::blend`). A marked draw takes its program's sky fade variant (`object_program::sky_fade_module`: the pixel shader translated again with `PixelOptions::sky_fade`), whose output alpha is scaled by `xps_sky_fade` of the fragment's elevation (`1 - smoothstep(sin low, sin high, sin el)`, `sky_clouds::painted_share`). The elevation comes from the view's own rays: at the encode, `shaders::psh::sky_fade_rows` inverts the view's clip rows x, y and w over directions (`c[0..4]`) and its window (`c[10..12]`, guest pixels over host) into the program's `bump_mat` rows, which a cloud template never reads (a pixel shader that reads them is refused its variant, logged, and draws nothing while the layers crossfade). Each eye takes its own rows, so a fading draw is left out of a multiview pass (`stereo_ready`).

That holds when the last frame drew the layer (the Clouds row On and a layer in force; the frame graph notes it, `sky_clouds::note_drawn`) and the `clouds.crossfade` toggle is on (the default). An item whose list names no part of this map's sky (Terminal under the shared item) fades nothing and the volume covers every elevation. The sky cube and the live probe replay the same draws through their own face rays, so the clouds are lit by the sky with its painted clouds below the band. `render.toggle clouds.crossfade` off draws both whole, for an A/B ([agent-api-edit.md](../../../extensions/agent/agent-api-edit.md#cloud-toggles)); `render.clouds` reports the list, whether a layer crossfades and over which band. Tests: `the_painted_list_reads_apart_from_the_layer`, `a_painted_layer_fades_only_under_the_volumetric_layer_with_the_toggle_on` (`sky-clouds`), `a_painted_cloud_part_fades_and_the_others_draw_whole` (`sky.rs`), `the_sky_fade_rows_rebuild_the_views_rays` (`shaders`), `the_sky_fade_variant_keeps_the_vertex_half_and_fades_the_alpha` (`object_program.rs`), `each_open_map_lists_the_painted_clouds_it_replaces` (`sky_clouds_package.rs`).

| Map | Sky's painted clouds (shader: what the mask shows) | Dome | Item's list |
|---|---|---|---|
| Coagulation, Beaver Creek | `coag_cloudcover` (`two_alpha_clouds`): soft flat clumps over about a quarter of the sky (mean alpha 0.25), white shaded blue-grey, a fine tile eight times over | blue starfield (`coag_stars`), no cloud | `coag_cloudcover` |
| Zanzibar, Dune | `clouds_low` (`sky_two_alpha_clouds`): a soft disc of warm cream cloud overhead (mean alpha 0.19) | cumulus ring painted round the horizon (`sky_dome`) | `clouds_low` |
| Headlong | `nm_clouds_low`: a broad amber patch overhead (0.25); `ec_misty`: a mist band on the horizon (0.18) | dusk panorama with cloud in it (`nm_sky_dome_color`) | both |
| Burial Mounds | `moon_clouds` (`sky_two_alpha_clouds`): a sparse dusky orange patch overhead (0.11) | sunset cloud panorama (`sky_dome` times `sky_dome_color`) | `moon_clouds` |
| Containment | `sky_shq_stormcloud_noon` (`two_alpha_clouds`): one soft grey storm patch (0.12) | clear blue gradient (`sky_shq_noon`) | `sky_shq_stormcloud_noon` |
| Ascension | `ascension_cloudcover` (`two_alpha_clouds`): an overcast grey cover (mean alpha 0.89) that is the sky's colour | dark starfield (`ascension_stars`) | none: without it the sky is near black |
| Delta Tap | none of its own: `sanc_sky` and `overhead` are dome pictures with the clouds painted in | cloud panorama | no item: the painted sky alone |

### The painted shape

The owner's direction for the open maps: the clouds keep the painting's shapes and its fine texture, stand taller, and are mostly 70% see-through, with patches up to opaque and down to 20% and clear. With the item's `paint_shape` the cloud's shape is the sky's painted cloud layers themselves, not the procedural weather.

```
 paint cube (every 20 frames)                     march, at a point w in the slab
 ┌───────────────────────────────────┐            ┌──────────────────────────────────────────────┐
 │ sky stages replayed into 6 × 512²  │            │ dir = (w.xy, slab middle) from the origin     │
 │ under paint_scope: only the draws  │   cube     │ m = luma(cube(dir)) at the footprint's level  │
 │ with a fade band (the item's       │──────────▶ │ u = 0.5 · gain · (m + detail·(m − blurred)) / │
 │ painted layers), whole, over black │            │       typical           (the painting's value)│
 │ = mask × scrolled tile × alpha     │   numbers  │ α = opacity(u): mean at 0.5, opaque at 1,     │
 │ mips; typical m over cloudy dirs   │──────────▶ │       20% at 0.4, none at 0.01                │
 └───────────────────────────────────┘            │ column: top by α, soft base and top, holds    │
                                                  │       τ = −ln(1 − α); shades its own underside│
                                                  └──────────────────────────────────────────────┘
```

| Step | How | Code |
|---|---|---|
| Capture | `Walk::paint_cube` replays the view's sky stages into a cube of 512² faces through the probe's face cameras, as the sky cube does, cleared to black, under `clouds::paint_scope`: the sky's objects stage then draws only its draws with a fade band (the parts the item's `painted_clouds` lists, `PlannedDraw::sky_fade`), each with the band `PAINT_BAND` (past the zenith, so whole at every elevation), and no other sky stage draws. A texel holds what the painting adds to the sky there: the mask times the tile, times its alpha, at the tile's scroll that frame. Drawn on a cut and every 20 frames (`PAINT_REFRESH`), so the shape follows the tile's drift a step at a time; the history smooths the step | `Walk::paint_cube`, `Walk::cube_faces`, `ObjectsPass::mirrored_packets`, `PaintCube` |
| Numbers | one workgroup reads 4096 directions over the sky above 0.2 of elevation sine (`PAINT_DIRS`, `PAINT_LOW`) at level 2 (128² a face): the mean painted value (luma) over the directions that hold cloud (over 0.02, `PAINT_CLOUDY`), their share, the peak, and whether any does | `cs_paint_stats`, `light::paint_stats` |
| Projection | a point `w` of the slab looks the cube up along the direction from the world's origin to `(w.x, w.y, slab middle)`: the columns are vertical and, seen from the origin, each stands where the painting has its cloud at the slab's middle. The level is the march's footprint over the cube's texel angle there, so near cloud reads the painting's full resolution | `paint_at` |
| Value | `u = clamp(0.5 · gain · (m + detail · (m − blurred)) / typical, 0, 1)`: `m` the texel's luma, `blurred` the same two levels down (`PAINT_BLUR`), `typical` the numbers' mean: a typical painted cloud is 0.5, and the painting's own fine texture carves it (a texel darker than round it thins, a brighter one thickens) | `light::paint_value` |
| Opacity | `α = mix(mean · smoothstep(0, 0.2, u), u^g, spread)`, `g = ln(mean) / ln(0.5)`, held under 0.985 (`PAINT_MAX`), none at or under `u` 0.01 (`PAINT_CLEAR`). At `mean` 0.3 and `spread` 1: a typical cloud 0.3 opaque, a bright core (u 1) opaque, an edge (u 0.4) 0.2, a gap clear | `light::paint_opacity` |
| Height | a column's top is `mix(1, mix(0.3, 1, smoothstep(0, 0.6, α)), paint_height)` of the slab: a thin column low, a dense one the slab's whole depth | `light::paint_top` |
| Profile | up the column (`hn`, 0 its base, 1 its top): `smoothstep(0, 0.2, hn) · (1 − smoothstep(0.45, 1, hn))`, a soft base, a full core and a soft top; its integral is 0.625 (`PAINT_PROFILE`). The detail (the item's `detail` and `style`) frays the base and the top (`erode`); the core keeps its shape | `light::paint_profile`, `painted_cloud` |
| Density | `σ = −ln(1 − α) / (thickness · top · 0.625)` at the core, so the column's optical depth is the opacity's, whatever its top and the slab's depth | `light::paint_sigma` |
| Shadow | the column's own optical depth above the point towards the sun, `τ · (1 − P(hn) / 0.625) / max(sun z, 1/4)` (`P` the profile's integral, `PAINT_SLANT`): a bank's top is lit and its underside shaded whatever its depth, which the light march's 400 units do not reach | `light::paint_light_depth`, `light_depth` |
| Mix | the painted cloud weighs `paint_shape` times whether the cube holds painted cloud; the procedural weather's coverage takes the rest (`1 − paint_shape`). A cube with no painted cloud (no listed layer drew: `clouds.crossfade` off, the first frames after a load, a sky with none, Terminal under the shared item) leaves the procedural weather in force | `weather_at`, `cloud_in`, `paint_weight` |

The paint grade, the sky's tint, the crossfade, the haze and the horizon fade apply as to any cloud. `the_painted_value_maps_to_mostly_translucent_patches`, `a_painted_column_holds_its_opacity_and_shades_its_base`, `the_paint_cubes_numbers_find_the_typical_cloud` and `the_paint_scope_draws_the_painted_layers_whole` hold the twins; `the_painted_shape_stands_where_the_painting_has_cloud` (`clouds_gpu.rs`) holds the GPU's numbers to them and the clouds to the painting's half of the sky.

### Halo veils

Halo 2's painted clouds are thin, soft, low-contrast, sky-tinted veils whose shape is a photograph and whose light is painted ([the note](../notes/2026-12-07-halo-style-volumetric-clouds.md)). The items over skies with painted layers take their shape from the painting ([The painted shape](#the-painted-shape): `paint_shape` 1, `paint_mean` 0.3, `paint_spread` 1, `paint_gain` 1, `paint_detail` 0.5, `paint_height` 0.6) in a slab 1000 to 1600 units deep, with the light flattened alike: `multi` 0.9, `powder` 0, `sun_strength` 0.4 to 0.5 against `sky_strength` 4, `ambient_bottom` 0.65 (a tall bank's belly about two thirds of its top's sky light), `silver` 0.2, `contrast` 0.4, `paint` 0.8, `side` 0.5, `full_res` off, no cirrus. The tones are each mask's measured thirds. The presets below shape the procedural weather, which draws where the painted layers do not.

| Preset | Maps | Layer | Shape | Opacity |
|---|---|---|---|---|
| Veil field (altostratus) | Coagulation, Beaver Creek, Containment | 2600, 1600 deep | deck 1, style 0.6, shape 6000, detail 800, edge 0.2, streak 2, softness 0.9 | 0.5; Containment 0.35 |
| Soft cumulus field | Zanzibar, Dune | 1800, 1600 deep | deck 0.6, style 0.3, cloud type 0.55, shape 3000, detail 500, edge 0.3, softness 0.8 | 0.45 |
| Smog and dusk stratus | Headlong | 1600, 1200 deep | deck 1, style 0.9, stretch 4, streak 6, shape 8000, edge 0.1, softness 1 | 0.5 |
| Broken dusk altocumulus | Burial Mounds | 2600, 1000 deep | deck 0.8, style 0.5, shape 2500, detail 400, softness 0.8 | 0.3 |

`the_veil_items_are_soft_thin_and_painted` and `the_open_maps_layers_are_soft_painted_veils` hold the items to it.

## Tuning live

Every field of the layer is a `render.param` parameter on a running game, `clouds.<field>` (`sky_clouds::FIELDS`: `clouds.coverage`, `clouds.wind.x`, `clouds.sun_tint.r`, `clouds.edge`, `clouds.cirrus`, `clouds.full_res` as 0 or 1). Its default is NaN, the map's item's value. A set value goes over the loaded layer (`sky_clouds::set_override`) at the next frame and holds across map loads until it is reset (`value: null`); a value the layer would not pass `SkyClouds::check` with is logged and left out. `render.clouds` lists the overrides in force and dumps the layer in force as YAML, to paste into the item once tuned.

```sh
h2 agent render.param '{"name":"clouds.coverage","value":0.7}'
h2 agent render.clouds          # in_force, overrides, yaml, sky (cube numbers, sun)
```

Studio's level **Light** lens draws every field as a dial on the paired game, live, with **Reset** to the item's value and **Save to map…**, which writes the set fields into the map's item (a map that shares an item gets one of its own) after showing the change ([light-lens.md](../../../apps/studio/light-lens.md)). Its API is `clouds.params`, `clouds.set {name, value}`, `light.params`, `light.set` and `clouds.save {write?}` ([agent-api-workspace.md](../../../apps/studio/agent-api/agent-api-workspace.md)).

## Levels

| Level | Map | Item | Style | Why |
|---|---|---|---|---|
| Ascension | `ascension` | `ascension.clouds.yaml` | cumulus and decks (deck 0.3, style 0.6) | the spire stands above a sea of cloud: deep sunlit tops and broken sheets below it (base -760, top 40), frayed rims, dark gaps, coverage 0.42, density 0.06, sun 0.9, base share 0.7, shape 3000, detail 450, curl 1.3, edge 0.8, streak 1.5, cirrus 0.3 at 3000, reach 20000, fade 4 degrees (the sea lies below the horizon), the best test of depth and parallax |
| Delta Halo, Uprising | `05a_deltaapproach`, `08a_deltacliffs` | `delta.clouds.yaml` | a broken deck (0.25) with heaped tops, frayed rims (0.35) | Fable's reviews of the in-game frames and the owner's "blobs of mayo" ([the note](../notes/2026-12-06-clouds-decks.md)): mostly open sky with a few banks kilometres across that sit in the retail sky's dusky indigo: base 700, 1100 deep, density 0.06, coverage 0.4, cloud type 0.75, stretch 2, curl 0.8, shape 3000, detail 450, edge 1 at 0.35, streak 3, thin 0.6, powder 0.25, multi 0.75, sky strength 3.5, cirrus 0.45 at 4000, a low sun (12 degrees) at 285 degrees, the painted dusk glow's heading as estimated from the frames, strength 0.8, tint `[1.0, 0.70, 0.55]`, ambient `[0.07, 0.07, 0.11]` with no cube, base share 0.7, reach 24000, fade 10 degrees so the painted mountains stay, `full_res` for the strands |
| Coagulation, Beaver Creek | `coagulation`, `beavercreek` | `multiplayer.clouds.yaml` | veil field | shaped by and crossfades with `coag_cloudcover`, 2600 to 4200: coverage 0.35, opacity 0.5, tones `[0.59, 0.62, 0.64]`, `[0.76, 0.79, 0.81]`, `[0.88, 0.90, 0.91]` (blue-grey), sun 0.4 at 45 degrees |
| Zanzibar, Dune | `zanzibar`, `dune` | `zanzibar.clouds.yaml` | soft cumulus field | crossfades with `clouds_low`: coverage 0.3, opacity 0.45, tones `[0.52, 0.51, 0.51]`, `[0.71, 0.68, 0.64]`, `[0.86, 0.82, 0.73]` (cream), warm sun `[1.0, 0.93, 0.82]` 0.5 |
| Headlong | `headlong` | `headlong.clouds.yaml` | smog and dusk stratus | crossfades with `nm_clouds_low` and `ec_misty`: coverage 0.38, opacity 0.5, tones `[0.39, 0.30, 0.25]`, `[0.49, 0.37, 0.29]`, `[0.63, 0.43, 0.27]` (amber), amber sun 0.4 at 15 degrees |
| Burial Mounds | `burial_mounds` | `burial_mounds.clouds.yaml` | broken dusk altocumulus | crossfades with `moon_clouds`: coverage 0.18, opacity 0.3, tones `[0.59, 0.42, 0.36]`, `[0.675, 0.495, 0.405]` (between the measured two), `[0.76, 0.57, 0.45]` (brown-orange), dusk sun 0.5 at 15 degrees |
| Containment | `containment` | `containment.clouds.yaml` | veil field | crossfades with `sky_shq_stormcloud_noon`: coverage 0.23, opacity 0.35, storm-grey tones estimated (its map is not on the disc image), noon sun 0.5 at 50 degrees |
| Outskirts | `03a_oldmombasa` | `earth.clouds.yaml` | mostly wispy (0.8) | hazy streaks over the city in a warm late sun: base 550, 300 deep, density 0.03, stretch 3, curl 0.8, shape 3500, detail 450, edge 1, streak 4, thin 0.7, cirrus 0.6 (stretch 8), sun 0.7, base share 0.75, reach 20000, fade 8 degrees, shafts 0.5 |
| Blood Gulch (Halo 1) | `bloodgulch` | the store's `clouds.yaml`, converted at import | cumulus | Halo 1's `clouds puffy light`: coverage 0.266 from its mask, base 276 (250 over the canyon's top), 187.5 deep, wind along the tile's slide ([sky.md](../../../games/h1/assets/sky.md), "Clouds") |

Also covered: Terminal (`multiplayer.clouds.yaml`), Metropolis, Regret, Quarantine Zone and `08b_deltacontrol`. Delta Tap (Sanctuary) has no item: its clouds are in its dome picture. Interiors (Lockout, Midship, Cairo Station) have no item. Every shipped item keeps a fine step at or under 0.5 of optical depth (`a_fine_step_keeps_a_full_clouds_depth_under_half`).

## The preview

`preview_frames` in `tests/clouds_gpu.rs` renders an item's review sheet: five views (`horizon`, `level`, `up`, `into-sun`, `away`) from 20 units above the ground at a 70 degree field of view and 2560x1662, over a plausible painted sky in Delta Halo's manner (`painted_sky`: a dusky indigo dome, a warm glow low on the sun's side, painted mountains to about 9 degrees) with a ridge of real ground to about 7 degrees of elevation 3000 units off (in the depth too, so the clouds and the shafts go behind it), each as the sky alone, the clouds and the clouds through Glamour; then eight frames yawing 6 degrees a frame with the wind a second on, through one history. The sky cube is filled from the same painted sky (`fill_sky_cube`), so the clouds take their light, haze and cap from it as in a game without the Dynamic lighting. The sun (and the painted glow round it) is `CLOUDS_PREVIEW_SUN` (the map's own) else the item's.

```sh
CLOUDS_PREVIEW_OUT=$TMPDIR/clouds CLOUDS_PREVIEW_ITEM=content/sky/delta.clouds.yaml \
  cargo xtask test -p native-render -E 'test(preview_frames)' --run-ignored only
```

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is `clouds`, its passes `Clouds march`, `Clouds resolve`, `Clouds shafts`, `Clouds composite`), per eye at 3840x2160 on an M1 Max-class GPU:

| Pass | Work | Estimate |
|---|---|---|
| March | 2.07 M rays; coarse samples of 1 or 2 fetches across clear sky and the empty slab round a deck, and at a fine step in cloud 6 fetches (the edge noise one of them) and 6 light samples of 1, the first two of 2 (14 fetches, and a few dozen ALU ops for the four octaves); 4 fetches a ray for the depth footprint, 2 of the sky cube and 3 of the cirrus where it is. Delta Halo's denser cloud (0.06) takes fine steps of 8 units against 22 near the eye, and ends its rays sooner in cloud; neither is counted yet. The first decks pass counted 28 to 56 fetches a texel, at most 0.12 G a frame ([the note](../notes/2026-12-06-clouds-decks.md)); the deeper layer, shorter steps and larger sample are not counted yet; the estimate allows 0.31 G | 2.5 to 4 ms |
| Resolve | 2.07 M texels, 11 fetches | 0.1 to 0.2 ms |
| Shafts | 2.07 M texels, 24 taps of 2 fetches | 0.3 to 0.5 ms |
| Composite | 8.3 M pixels, 4 fetches and a blend | 0.2 to 0.3 ms |
| **Frame** | | **about 3 to 5 ms per eye; 6 to 10 ms a headset frame** |

A dense deck ends its rays early (the transmittance floor within a few fine steps); a whole view of thin overcast with a low sun takes every ray's 192 samples fine and no early exit: about 3 G fetches, 12 to 16 ms per eye. A `full_res` item costs about four times the march; Delta Halo's sets it.

The sky cube costs six draws of the sky model at 32² and one compute invocation, once per level. The paint cube, with `paint_shape` on, costs six draws of the painted layers alone at 512², their mips and one workgroup every 20 frames, 7 MB with its face targets; the march takes two more fetches of it at each sample over the slab (the painting and its blurred twin) and no weather fetch at `paint_shape` 1. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations, and the mip chains: tens of ms, once). Memory per target set: the noise 11 MB with its mips; at 4K the march, front, shafts and two history textures 62 MB (245 MB with `full_res`).

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the coverage's end with distance, the haze's thinning and the fade below `horizon_fade_deg` hide the edge.
- The layer draws over the whole sky model, its mountain cards included: the haze thins far cloud into the painted sky, and the horizon fade keeps the painted horizon. The painted cloud layers an item lists crossfade with it ([The painted clouds](#the-painted-clouds)); cloud painted into a dome picture stays. Drawing the clouds between the sky's dome and its mountain cards is not built (see below).
- A painted layer fades from the frame after the first that draws the volumetric layer: the sky records its draws before the frame graph notes the row, so a frame that turns Clouds On draws the painted layer whole once and the volume at every elevation once.
- The sky fade scales the painted layer's alpha: right for the alpha-blended cloud templates, not for an additive one.
- The painted shape projects the painting from the world's origin: a player far from it sees each column off the painting's own place by about the angle the distance makes at the slab's height (200 units off at a slab 3400 up, about 3 degrees). The painting's shape needs the crossfade: with `clouds.crossfade` off no draw has a fade band, the paint cube holds nothing and the procedural weather draws.
- The paint cube follows the tile's scroll in steps of 20 frames, not every frame.
- The sky cube is the sky model alone: the atmosphere's fog screen pass, which fogs the sky on Halo 2 maps, is not in it, so its colours are the unfogged painted sky's.
- The shafts are screen-space: none from a sun off the view, and none from cloud the view does not show.
- The scene's colour is `Rgba8Unorm`: a lit rim stops at white, and the glare past it is Glamour's.

## Not verified

- What the sky model writes into depth on each disc map. The sky draws with depth clamp and, per [retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), writes no depth, so its pixels keep the clear (1.0) and `sky_depth` (0.999) holds; a sky material that writes depth nearer than the far plane would cut the march short (the `sky_draw_*_zw*` counters in `render.scene` show it).
- The look of the deeper layer on any real map and each map's terrain and tower heights against its `altitude` (no doc gives Delta Halo's tower heights, so its base of 500 is a guess to check); tune it live (`render.param` `clouds.*`).
- The cost of the deeper layer, the larger sample and the shafts: no `profile.gpu` yet.
- Each item's style against its retail sky: judged from the level descriptions above, the owner's word for Delta Halo, and Delta Halo's in-game frames.
- That the Dynamic lighting's sun and each item's sun agree with each map's sky light. Delta Halo's 285 degrees is read off the in-game frames (the warm band at the horizon just left of a 270 degree view, `2026-12-06-j29`), not from its sky tag's lights; `render.clouds`'s `sky.cube.lobe` and `sky.noted` give the cube's and the tag's headings to check it by.
- The v6 look (crisp frayed bodies, soft grey-blue bellies, the cirrus) on a running game: judged on the review sheet only ([the note](../notes/2026-12-06-clouds-decks.md)).
- The terracing a dense cloud's steep density shows between fine steps up close (8 units at density 0.06) once the history has settled in motion.
- Whether a map's sky model holds its painted mountain cards as their own regions (`native_objects_glue/sky.rs` draws each region's first permutation as one stage). If they are, the sky stage could split into the dome and the cards and the clouds composite between them; if not, a mask from a sky-only capture (the cube's faces against the clear, or the sky drawn alone into the view's size) could hold the clouds behind the cards. Neither is built.
- The retuned items (Delta Halo's from Fable's review) on a running game; of the thin multiplayer decks only Coagulation's values were seen live (the very-thin test), the others are read from their painted masks.
- The open maps' sun headings: their items keep 40 degrees; `render.clouds`'s `sky.cube.lobe` gives each sky's glow to aim them by.
- The veils on a running game: the presets, the opacities, the ramp's start (`RAMP_LOW` 0.35) and the tones are read from the masks, not tuned on frames. The tones are the masks' alone; for a `DXT1` tile (Zanzibar's, Burial Mounds') the painting is the mask times the tile, which the tones leave out. Check Coagulation with `clouds.crossfade` on and off.
- The painted shape on a running game: that the paint cube's replay draws the listed layers alone (the stats' cloudy share against the mask's measured cover, about a quarter on Coagulation), that the face cameras put the painting where the view's sky has it (the crossfade's band should show no seam), the 70% see-through mean, the opacity's spread, the columns' height and the lit tops over shaded bellies against the lab sheet's painted sky. The CPU twins and the GPU test (`the_painted_shape_stands_where_the_painting_has_cloud`) have not been run.
- The sky fade's rows on a split-screen view and a VR eye (each view's own `c[0..4]` and window), and that the band lines up with the volume's on a running game.
- The campaign skies' painted cloud layers under their items: Outskirts and Metropolis (`clouds_low2`, `clouds_low`, `ec_misty`, `skysmoke`, `nm_clouds_low`), Delta Halo (`stormclouds` and `sky_stormfront` cards on Delta Approach, `dcr_cloudcover` on Uprising, `dcr_cloudcover_b` on 08b, `sky_shq_stormcloud*` on Quarantine Zone). Their items list none, so both sets draw there.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
