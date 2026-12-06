# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the content item, the Graphics row and live tuning are built and tested on a headless device; the look has been judged on the preview and on Delta Halo, the cost is an estimate, and Studio has a parameter list (`clouds.params`) but no editor for the item.
Code: `crates/rewrites/native-render/src/clouds.rs` (`Clouds::apply`, `Clouds::make_noise`, `Params`, `fine_step`, `clock`, `noise`, `light`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::clouds`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`); `crates/platform/frame-types/src/sky_clouds.rs` (`SkyClouds`, `FIELDS`, `get`, `loaded`, `set`, `set_override`, `overrides`); `crates/extensions/game-render/src/sky_clouds_package.rs` (`load`, `install`, `ensure`, `state`, `report`), `crates/extensions/game-core/src/hot_glue.rs` (`declare_cloud_params`), `crates/extensions/game-core/src/sandbox.rs` (`level_clouds`), `crates/tools/h1convert/src/sky_clouds.rs` (a converted level's layer), `native_world_glue.rs` (`load_bsp`, the call at a map's first BSP); `crates/tools/workspace/src/sky_clouds.rs` (the builder); `crates/apps/studio/src/play/engine.rs` (`clouds_of`, `Engine::clouds_json`), `crates/apps/studio/src/api/world.rs` (`clouds.params`, `clouds.set`); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/`. Tests: `clouds::tests`, `crates/rewrites/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds_package::tests`, `play::engine::tests`, `api::tests::world_tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, in the style Horizon Zero Dawn and Frostbite describe, high above the terrain with gaps of sky between the clouds. The look it aims at is a stormy late day (the owner's references: Red Dead Redemption 2 and Flight Simulator): deep stratocumulus decks heaving into towers, near-black underneath, the sun breaking through the gaps in blinding rims and shafts, torn wispy edges, and the far deck greying into the sky's dome colour.

Each map's item mixes decks and towers (`deck`) and picks a style for the rims (cumulus billows or wispy fibres) to match its retail sky. A weather map places the clouds and sets each one's type and height; shape and detail noise volumes build them; the sun's light is marched through them in four scattering octaves (Hillaire's and Nubis's approximation) with a strong forward lobe and a powder term; the sky's light comes from above in the scene's own sky's hue, shaded by the cloud above, with the ground's bounce from below; a quarter of the pixels are marched and blended with last frame's result; the sun's shafts are blurred from the clear sky round it; and the scene's depth puts terrain and towers in front.

It is an experiment: the Graphics row Clouds (`graphics.clouds`, Off or On) defaults to Off and both presets write Off. A map draws clouds only when its content names a `sky-clouds` item for it. The rule: a cloud reads the same in both eyes of a headset.

## Where it runs

```
 game view ops ──▶ [clouds] ──▶ [Edge] ──▶ [Glamour] ──▶ HUD, UI
                   per game view, after its last op
```

After each game view's last op and its graph stages (`walk_with`, `cloud_views`), before Edge anti-aliasing and Glamour, so Edge smooths the clouds against the towers and Glamour blooms their lit rims. It reads the scene's depth and writes the scene's colour; it is not a stage of the sky pass, which draws the sky model, and it adds no second sky pipeline. The stage is named `clouds` in `profile.gpu`.

## How it works

| Step | When | What | Code |
|---|---|---|---|
| Noise | the first frame a target set draws clouds | five compute passes: shape 128³, detail 64³, weather 256² (`Rgba8Unorm`), then each volume's mip chain, each level the mean of the one above | `Clouds::make_noise`, `clouds_make.wgsl` (`cs_down`) |
| March | every frame, half width by half height (full size with `full_res`) | each texel's ray through the layer's slab: coarse steps in clear sky, fine steps in cloud, at most 192 samples; 6 towards the sun at a step in cloud; reads the scene's colour up its column for the sky's dome colour | `fs_march` |
| Resolve | same size | the march blended with last frame's result reprojected, clamped to the march's 3x3 neighbourhood in YCoCg | `fs_resolve` |
| Shafts | same size | 24 taps from each texel towards the sun's place on the screen over the resolved clear sky round it (one channel, `R16Float`) | `fs_shafts` |
| Composite | full size, scissored to the view | the result upsampled over the scene, `scene * transmittance + light`, plus the shafts in the sun's colour | `fs_composite`, the blend state |

### The noise

| Texture | Channels | Tile |
|---|---|---|
| Shape | r: Perlin-Worley (four octaves of gradient noise from 4 cells, remapped by Worley octaves from 4 cells); g, b, a: three-octave Worley from 4, 8 and 16 cells | `shape_size` world units, and a second sample at 0.23 of its frequency |
| Detail | r, g, b: three-octave Worley from 2, 4 and 8 cells; a: the fibres, Worley from 16 and 32 cells | `detail_size` |
| Weather | r: towers' coverage (Worley cells from 12 for distinct clouds, over gradient noise from 4 for regions of more and fewer, stretched to fill 0 to 1); g: cloud type; b: cloud height; a: decks' coverage (five octaves of gradient noise from 3 cells: broad sheets torn by smaller gaps, 0.3..0.7 stretched to 0 to 1) | `weather_size` |

Every function tiles (lattice cells wrap), so a repeat sampler shows no seam. `clouds_noise.wgsl` holds them once for both modules; `clouds::noise` is its CPU twin, function for function, and `the_gpu_noise_is_the_cpu_noise` holds the GPU's texels to it within 1.5/255. `the_volumes_mip_levels_are_the_means_of_the_first` holds the last level of each chain to the mean of the first.

The march picks each volume's level by its footprint: the larger of the march texel's cone at that distance and half the step (`lod_of`), so far cloud reads a blurred volume, not a sparkle of the finest one.

### The density

At a world point, with `h` its height in the layer (0 base, 1 top; outside the layer there is no cloud):

| Step | Formula | Code |
|---|---|---|
| Coverage | towers `smoothstep(lo, lo + 0.3, weather.r)`, `lo = 1 - 1.15 · coverage · (1 - deck / 2)`: 0 below the threshold, so the sky between clouds is clear. Decks `smoothstep(m - 0.1, m + 0.1, weather.a)`, `m = 0.5 + (0.5 - coverage) / 2`: full over about `coverage` of the sky, ramping in at a sheet's rim. The point's coverage is `max(towers, sheet · min(2 · deck, 1))`: the sheets at full strength from `deck` 0.5, a higher `deck` thinning the towers; its share of deck (`flat`) is `deck` where the sheet is the larger, 0 where the towers are: towers stand in a deck's gaps | `light::coverage`, `light::sheet_coverage`, `light::weather_cloud` |
| Wind frame | weather, shape and detail are sampled in the wind's frame (along, across), squeezed along the wind by `stretch` (the detail by its square root), so clouds are drawn out along it | `along_wind`, `light::along_wind` |
| Type and top | type `cloud_type + (weather.g - 0.5) / 2`; a tower's top `mix(0.5, 1, type) · mix(0.7, 1, weather.b)` of the layer, a deck's `mix(0.2, 1, weather.b²)` (mostly low, a few parts heaving up the whole layer), mixed by `flat`; `hn = h / top` | `light::cloud_kind`, `light::cloud_top`, `light::deck_top` |
| Profile | by `style` and `flat`: cumulus (0) full within 4% of the layer above the base (a flat base), wispy (1) fading in over the lower 40% of its own cloud and a deck over 30% (a soft base, no cut edge underneath); then `1 - hn^p`, `p` 2 for a tower (narrowing to nothing at the top) to 2.5 for a deck (full further up, its top billowing) | `light::height_gradient` |
| Larger sample | the shape again at 0.23 of its frequency and an offset (`LARGE`, `LARGE_OFFSET`): its Perlin-Worley scales the coverage from 0.55 to 1.2 (`large_scale`), so the shape's tile does not repeat across the sky, and its Worley octaves curl the shape's own lookup by up to 0.05 of a tile times `curl` (`SHAPE_CURL`) | `large_at`, `light::large_scale`, `light::column` |
| Shape | the shape's r remapped by its Worley octaves (weighted 0.45, 0.35, 0.2: the finer billows count) and stretched to 0..1 from 0.65..0.95 for a tower, so the Worley billows stand out, and from 0.5..0.95 for a deck, so its lumps still read; then cut: `remap(base, 1 - k, 1, 0, 1) · smoothstep(0, 0.3, k)` with `k` the scaled coverage times the profile, so the cut rises towards the top and only the billows reach it; inside the cut a cloud runs up to 1 at its cores whatever the coverage, so low coverage makes fewer, smaller clouds, each still a solid mass | `light::base_shape`, `light::shape_cloud` |
| Erosion | the detail, sampled `curl` round the shape's Worley octaves, eats `m · detail · (1 - c)^0.35` off the cloud `c`, reaching far in from the rim (a core of 1 keeps its shape), so the rim is torn into the detail's pattern. Cumulus (`style` 0): `m` the billows (r, g, b weighted 0.625, 0.25, 0.125), wispy at the base and billowy above (the billows or their inverse by `hn`). Wispy (1): `m` the fibres (a, g, b weighted 0.5, 0.3, 0.2). The fine steps erode by the detail's texel out to 4000 units (`DETAIL_REACH`, fading to its mean over the last quarter), and by its mean (0.5, no fetch) beyond and in the light's march, so the light sees the eroded cloud's extent and a thinned rim is lit through | `light::erode`, `cloud_in` (`FINE`, `SHADE`) |
| Soft rim | `c · smoothstep(0, 0.5, c)` (`EDGE`): a rim's density rises slowly over its eroded strands, so the edge dissolves into the sky rather than ending in an outline; a core is unchanged | `light::soften` |
| Extinction | the cloud times `density` per world unit | `march` |

`light::cloud` is the CPU twin of `cloud_in`, and `light::column` gives a column's densest cloud and optical depth. Delta Halo's deck item and the multiplayer maps' cumulus one leave over 30% of the columns of a weather tile clear (about 45% and 83%) and have no cloud below the base: `decks_and_towers_leave_gaps_and_a_deck_covers_more` (the CPU's noise, which also holds the deck's cover and optical depth over the same layer as towers', about 55% clear, and over the cumulus item's) and `both_styles_leave_clear_sky_and_nothing_below_the_base` (the GPU's textures). `a_deck_is_a_sheet_with_a_soft_base` holds the deck's profile.

The weather map, a tile of `weather_size` over ten times the shape's, places the clouds; the larger sample breaks the shape's repeat between them. The weather map and the shape drift with `wind`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Light march | `d`, the optical depth towards the sun at the full extinction: 6 samples of the shape eroded by the detail's mean, each half a stride longer than the last, out to 400 world units (`LIGHT_REACH`), so a cloud shades its own base and the far side of its billows. The samples take the point's own weather and larger sample (both span far more than a light march), a fetch each | `light_depth` |
| Sun through the cloud | `Σ b^i · e^(-a^i·d) · phase(cos, c^i)` over 4 octaves, `a = 0.4`, `b = 0.5`, `c = 0.5` (`MS_ATTEN`, `MS_CONTRIB`, `MS_ECC`): the first octave is single scattering (Beer's law), the later ones the multiply scattered light, going further, dimmer and more evenly spread, so a thick mass is dark but keeps its form | `light::sun_scatter` |
| Phase | `4π · mix(HG(-0.25k), HG(0.85k), 0.5)` (`G_BACK`, `G_FORWARD`, `FORWARD`), `k` the octave's eccentricity: a narrow forward lobe, about 85 times the light across the sun at single scattering (the blinding rims and the glow round the sun where it breaks through), and a broad back one that lights the sunlit side, over isotropic | `light::phase_k` |
| Powder | `mix(1, 1 - e^(-2(3c + d)), 0.6 · (1 - smoothstep(0.5, 1, cos)))` on the sun's light: a point with little cloud round it has had little light scattered in, so thin rims and the cracks between billows are darker, fully wherever the view is more than 60 degrees from the sun | `light::powder_dim` |
| Sky's dome | the darkest of 4 sky texels up the march texel's column, from it to the view's top: the dome's own colour, not the glow round the sun or a painted cloud (with no sky up the column, the item's `ambient`) | `sky_dome` |
| Sky's light | the item's `ambient` at its brightness, its hue 0.75 (`SKY_TINT`) of the way to the dome's, so the clouds take the retail sky's colour | `sky_light`, `light::sky_light` |
| Ambient | the sky's light times `mix(ambient_bottom, 1, hl) · mix(0.55, 1, hn) · e^(-1.5 c_up)`, `c_up` the shape 150 units above (`AMBIENT_PROBE`, `AMBIENT_OCC`), so undersides and the cloud under a cloud are dark; plus the ground's and the lake's bounce, `0.3 · ambient · (1 - hl)` (`BOUNCE`), so a base is lifted from black | `light::ambient_share`, `light::sky_occlusion`, `light::bounce` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |
| Exposure | the cloud's light over its cover through `1 - e^(-1.3x)` (`EXPOSURE`), as a display value like the scene's own (`Rgba8Unorm`, no sRGB view): with Delta's numbers a lit lump about 0.45 to 0.6, a base under 0.1, only the forward rims near white | `light::tone` |
| Aerial perspective | `0.9 · (1 - e^(-dist / (0.35 · max_distance)))` (`HAZE`, `HAZE_REACH`) of the cloud's colour taken to the sky's dome colour, by the front's distance; the cover is kept, so a far deck greys into the sky and still hides a painted cloud behind it | `light::haze`, `march` |

`the_shader_constants_are_the_twins` holds the shader's constants to `light`'s.

The sun is the Dynamic lighting's direction when the frame noted one (`glamour::sun`), else the item's `sun_azimuth_deg` and `sun_elevation_deg`. Its light is `sun_tint * sun_strength`.

### The march

```
 clear sky: coarse steps (3 fine)     cloud: fine steps
 ──o─────────o─────────o──┐  hit      ┌─o──o──o──o──o──o──o──o──── 6 empty: coarse again
                          └─ back one ┘
```

A fine step is the longer of the item's shortest (`fine_step`: a 28th of the layer's thickness, `FINE_STEPS_ACROSS`, and no more than 0.5 of optical depth through a full cloud, `STEP_OD`) and 1% of the distance (`DT_GROWTH`), so a cloud is sampled as a volume near the eye and far cloud takes longer steps. The ray starts a coarse step times the dither into the slab. A coarse step samples weather and shape only (clear weather costs one fetch and strides two coarse steps, `CLEAR_STRIDE`); one that finds cloud backs up a coarse step and goes on fine, with the larger sample, the detail, the light and the cloud above; six fine steps without cloud go back to coarse. A ray takes at most 192 samples.

It ends at the transmittance floor (`transmittance_floor`: 0.01 for cumulus up to 0.05 for wisps, and a step never takes it lower). The cover fades out only over the last 10% of `max_distance` (`FAR_FADE`, by the front's distance) and below `horizon_fade_deg` of elevation (1 degree on the shipped items).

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

A `sky-clouds` item is one YAML document of `frame_types::sky_clouds::SkyClouds`, scoped to maps by its `maps`; it adds no tag and changes no map (client scope). `content/sky/package.toml` lists the shipped ones; a map takes the last item whose `maps` name it, and a map no item takes draws no clouds. The game reads the package from the checkout `h2 play` was built from (`game_core::native_map::checkout_path`; the working directory without one) once per map load, at its first BSP (`native_world_glue`'s `load_bsp`, `sky_clouds_package::ensure`), whatever else the map draws, and the renderer reads `sky_clouds::get` every frame. `render.clouds` on the agent reads the layer in force, its source (`package`, `level`, `none`) and file, each link to the level's own layer, the session's overrides and the layer as YAML ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)). Studio lists the items under **Sky**; an editor is not built.

A converted level (Halo 1's, from the store) has its own layer: the import writes a `sky-clouds` document from the level's sky to `<data>/tags/<game>/levels/<stem>/clouds.yaml` ([sky.md](../../../tools/h1/assets/sky.md), "Clouds"), and the map load takes it when the map is served from a store level's image and no package item names the map (`game_core::sandbox::level_clouds`, `sky_clouds_package::load`). A package item that names the map wins.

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
| `curl` | 0 | how far the detail curls round the shape and the larger sample curls the shape, 0 to 1 |
| `full_res` | false | march every pixel, not one in four: sharp strands in a thin layer, about four times the march's cost |
| `shape_size`, `detail_size`, `weather_size` | 700, 70, 12000 | world units a tile |
| `sun_tint`, `sun_strength`, `ambient` | warm white, 1, pale blue | linear colour |
| `ambient_bottom` | 0.4 | the share of `ambient` at a cloud's base, 0 to 1 |
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees, used when the frame has no sun |
| `max_distance` | 8000 | world units; the cloud fades over its last 10% |
| `horizon_fade_deg` | 5 | degrees of elevation below which the cloud fades into the sky, 0 to 90 |
| `sky_depth` | 0.999 | stored depth that counts as sky |
| `shafts` | 1 | the sun's shafts' strength, 0 (none) to 4 |

The defaults are the Halo 1 converter's base (`h1convert::sky_clouds`, which scales the sizes and the density by the level's height); the shipped items set their own.

## Tuning live

Every field of the layer is a `render.param` parameter on a running game, `clouds.<field>` (`frame_types::sky_clouds::FIELDS`: `clouds.coverage`, `clouds.wind.x`, `clouds.sun_tint.r`, `clouds.full_res` as 0 or 1). Its default is NaN, the map's item's value. A set value goes over the loaded layer (`sky_clouds::set_override`) at the next frame and holds across map loads until it is reset (`value: null`); a value the layer would not pass `SkyClouds::check` with is logged and left out. `render.clouds` lists the overrides in force and dumps the layer in force as YAML, to paste into the item once tuned.

```sh
h2 agent render.param '{"name":"clouds.coverage","value":0.7}'
h2 agent render.clouds          # in_force, overrides, yaml
```

Studio's `clouds.params` lists the paired game's `clouds.*` parameters and no others, each with its value in the layer in force, and `clouds.set {name, value}` sends one ([agent-api-workspace.md](../../../apps/studio/agent-api/agent-api-workspace.md); [benches.md](../../../apps/studio/benches.md), G5).

## Levels

| Level | Map | Item | Style | Why |
|---|---|---|---|---|
| Ascension | `ascension` | `ascension.clouds.yaml` | cumulus and decks (deck 0.45, style 0.6) | the spire stands above a sea of cloud: deep sunlit tops and broken sheets below it (base -560, top 40), frayed rims, dark gaps, coverage 0.5, sun 1.6, the best test of depth and parallax |
| Delta Halo, Uprising | `05a_deltaapproach`, `08a_deltacliffs` | `delta.clouds.yaml` | decks and towers (0.5), wispy rims (0.7) | a stormy late-day deck in the retail sky's dusky indigo: base 500, 1000 deep, density 0.04, coverage 0.65, cloud type 0.8, shape 2000, detail 240, sun 1.1 in a cool tint, ambient dark slate, shafts 1, reach 16000; darker than the sky's painted cirrus, so the cirrus reads as a higher layer through the gaps |
| Coagulation, Burial Mounds, Zanzibar | `coagulation`, `burial_mounds`, `zanzibar` | `multiplayer.clouds.yaml` | cumulus | fair-weather cumulus over open terrain: base 600, 900 deep, density 0.04, coverage 0.35, shape 1800, sun 1.5 |
| Outskirts | `03a_oldmombasa` | `earth.clouds.yaml` | mostly wispy (0.8) | hazy streaks over the city in a warm late sun: base 550, 300 deep, density 0.015, stretch 3, shafts 0.5 |
| Blood Gulch (Halo 1) | `bloodgulch` | the store's `clouds.yaml`, converted at import | cumulus | Halo 1's `clouds puffy light`: coverage 0.266 from its mask, base 276 (250 over the canyon's top), 187.5 deep, wind along the tile's slide ([sky.md](../../../tools/h1/assets/sky.md), "Clouds") |

Also covered: Headlong, Beaver Creek, Relic, Sanctuary, Containment, Terminal, Metropolis, Regret, Quarantine Zone and The Great Journey. Interiors (Lockout, Midship, Cairo Station) have no item. Every shipped item keeps a fine step at or under 0.5 of optical depth (`a_fine_step_keeps_a_full_clouds_depth_under_half`).

## The preview

`preview_frames` in `tests/clouds_gpu.rs` renders an item's review sheet: five views (`horizon`, `level`, `up`, `into-sun`, `away`) from 20 units above the ground at a 70 degree field of view and 2560x1662, over Delta Halo's dark indigo dome with a ridge to about 7 degrees of elevation 3000 units off (in the depth too, so the clouds and the shafts go behind it), each as the sky alone, the clouds and the clouds through Glamour; then eight frames yawing 6 degrees a frame with the wind a second on, through one history. The sun is `CLOUDS_PREVIEW_SUN` (the map's own) else the item's fallback.

```sh
CLOUDS_PREVIEW_OUT=$TMPDIR/clouds CLOUDS_PREVIEW_ITEM=content/sky/delta.clouds.yaml \
  cargo xtask test -p native-render -E 'test(preview_frames)' --run-ignored only
```

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is `clouds`, its passes `Clouds march`, `Clouds resolve`, `Clouds shafts`, `Clouds composite`), per eye at 3840x2160 on an M1 Max-class GPU:

| Pass | Work | Estimate |
|---|---|---|
| March | 2.07 M rays; coarse samples of 1 or 2 fetches across clear sky and the empty slab round a deck, and at a fine step in cloud 5 fetches and 6 light samples of 1 (11 fetches, and a few dozen ALU ops for the four octaves); 8 fetches a ray for the depth footprint and the dome. The first decks pass counted 28 to 56 fetches a texel, at most 0.12 G a frame ([the note](../notes/2026-12-06-clouds-decks.md)); the deeper layer, shorter steps and larger sample are not counted yet; the estimate allows 0.31 G | 2.5 to 4 ms |
| Resolve | 2.07 M texels, 11 fetches | 0.1 to 0.2 ms |
| Shafts | 2.07 M texels, 24 taps of 2 fetches | 0.3 to 0.5 ms |
| Composite | 8.3 M pixels, 4 fetches and a blend | 0.2 to 0.3 ms |
| **Frame** | | **about 3 to 5 ms per eye; 6 to 10 ms a headset frame** |

A dense deck ends its rays early (the transmittance floor within a few fine steps); a whole view of thin overcast with a low sun takes every ray's 192 samples fine and no early exit: about 3 G fetches, 12 to 16 ms per eye. A `full_res` item costs about four times the march; no shipped item sets it. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations, and the mip chains: tens of ms, once). Memory per target set: the noise 11 MB with its mips; at 4K the march, front, shafts and two history textures 62 MB (245 MB with `full_res`).

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the fades over the last of `max_distance` and below `horizon_fade_deg` hide the edge.
- The sky model's own painted clouds stay; the layer draws over them.
- The shafts are screen-space: none from a sun off the view, and none from cloud the view does not show.
- The scene's colour is `Rgba8Unorm`: a lit rim stops at white, and the glare past it is Glamour's.

## Not verified

- What the sky model writes into depth on each disc map. The sky draws with depth clamp and, per [retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), writes no depth, so its pixels keep the clear (1.0) and `sky_depth` (0.999) holds; a sky material that writes depth nearer than the far plane would cut the march short (the `sky_draw_*_zw*` counters in `render.scene` show it).
- The look of the deeper layer on any real map and each map's terrain and tower heights against its `altitude` (no doc gives Delta Halo's tower heights, so its base of 500 is a guess to check); tune it live (`render.param` `clouds.*`).
- The cost of the deeper layer, the larger sample and the shafts: no `profile.gpu` yet.
- Each item's style against its retail sky: judged from the level descriptions above, the owner's word for Delta Halo, and Delta Halo's in-game frames.
- That the Dynamic lighting's sun and the item's fallback sun agree with each map's sky light.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
