# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the cloud tag, the Graphics row and live tuning are built and tested on a headless device; the march is timed on a bench and not in the game ([Cost](#cost)). The layer draws on a running game (Coagulation under Evolve). The shipped Halo 2 layers are judged on the bench; the other styles by game, the painted mask and the sky's local light are written with their tests and not seen on a running game ([the review](../notes/2026-12-12-clouds-review.md) lists the captures that judge it). Studio's Sky tool and Clouds panel edit and save the `clds` and `wrld` tags; they are unit-tested on sources and the API, not yet on a running game. The `clds` and `wrld` tags are built and unit-tested (the layout, the guest index scan, a live edit put in force); no game has yet loaded a map built with them.
Code: `crates/engine/native-render/src/clouds.rs` (`Clouds::apply`, `frame_passes`, `Clouds::make_noise`, `Clouds::sky_cube`, `SkyCube`, `SkyCube::poll_report`, `PaintCube`, `paint_scope`, `painting`, `Sun`, `SunSource`, `sky_report`, `note_sun`, `Params`, `fine_step`, `clock`, `noise`, `light`; in `clouds.wgsl` also `cirrus`, `march_layer`, `marched`, `edge_erode`, `thinned`, `paint_at`, `paint_rank`, `paint_opacity`, `masked_weather`, `weather_at`, `sky_light_at`, `ground_light_at`, `grained`, `shaped_cloud`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `clouds_sky.wgsl`, `clouds_paint.wgsl`, `frame_graph.rs` (`walk_with`, `cloud_anchors`, `Walk::clouds`, `Walk::note_clouds`, `CLOUDS_STAGE`), `frame_graph/probe.rs` (`Walk::sky_cube`, `Walk::paint_cube`, `Walk::cube_faces`, `face_camera_of`, `Mips`, `Mips::kept_groups`, `Mips::encode_kept`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`), `object_program.rs` (`sky_fade_module`), `object_program_gpu.rs` (`PlannedDraw::sky_fade`, `LitObjects::issued`); `crates/formats/shaders/src/psh/wgsl.rs` (`PixelOptions::sky_fade`, `SKY_FADE_WGSL`, `sky_fade_rows`); `crates/platform/sky-clouds/src/lib.rs` (`SkyClouds`, `FIELDS`, `get`, `loaded`, `set`, `set_override`, `overrides`, `set_painted`, `lists_painted`, `fade_band_now`, `painted_share`, `note_fading`, `fading`), `crates/platform/sky-clouds/src/tag.rs` (`LAYOUT`, `read_root`, `write_root`, `painted_block`, `read_source`); `crates/platform/sky-light/src/world/tag.rs` (the `wrld` root); `crates/formats/tag-defs-data/defs/clds.txt`, `wrld.txt`; `crates/extensions/game-render/src/native_objects_glue/sky.rs` (`faded_parts`, `draw`), `native_objects_glue.rs` (`ObjectsPass::mirrored_packets`, the paint cube's draws); `crates/extensions/game-core/src/sky_tag_store.rs` (`find`, `entries_of`, `read_clouds`, `read_world`, `written`), `crates/engine/level-light/src/sky_tag_store.rs` (`install`, `in_force`, `world_of`, `Found`, `InForce`), `crates/extensions/game-render/src/sky_tags.rs` (`ensure`, `level_layer`, `state`, `report`, `sky_json`), `crates/extensions/game-core/src/hot_glue.rs` (`declare_cloud_params`, `tag_written`), `crates/extensions/game-core/src/sandbox.rs` (`level_clouds`), `crates/games/h1-convert/src/sky_clouds.rs` (a converted level's layer), `native_world_glue.rs` (`load_bsp`, the call at a map's first BSP); `crates/apps/studio/src/play/engine.rs` (`clouds_of`, `Engine::clouds_json`, `Engine::set_param`), `crates/apps/studio/src/play/look.rs` (`dials`, `CLOUDS_IN_TAG`), `crates/apps/studio/src/ui/screens/world/sky/volume.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.params`, `clouds.set`, `clouds.save`, `light.params`, `light.set`); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/` (`tags/*.clds.yaml`, `tags/*.wrld.yaml`, `edits/`). Tests: `clouds::tests`, `crates/engine/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds::tag::tests`, `sky-light/tests/converted.rs`, `game_core::sky_tag_store::tests`, `game_render::sky_tags::tests`, `play::engine::tests`, `play::look::tests`, `api::tests::world_tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, built as Horizon Zero Dawn and Frostbite describe, high above the terrain with gaps of sky between the clouds. The clouds sit in the map's painted retail sky rather than replace it: their light, their haze and their brightness come from that sky ([The sky cube](#the-sky-cube)), the sun from the map's tag (or the Dynamic lighting), the far layer thins into it, and the painted horizon (its haze and mountains) stays in view. The look is the map's own game's clouds given depth ([The styles by game](#the-styles-by-game)): a converted Halo 1 level draws Halo 1's thin sheet of small puffs, a Halo 2 map full clouds of the kind its sky has painted, a Halo 3 map Halo 3's heaped cumulus in the haze. In each the cloud's colour is the sun's and the sky's light where the cloud is, never a constant: a lit rim towards the sun, an underside in the colour of the horizon it hangs over, far cloud taken by the haze; not dense rounded blobs with soft shells (the owner's "blobs of mayo", [the review](../notes/2026-12-12-clouds-review.md)).

Over a sky with painted cloud layers a tag may take the painted layer as its mask ([The painted mask](#the-painted-mask)): it places the cloud, and the shape noise is the pattern within it. No shipped tag does: a mask that is a quarter opaque makes a thin sheet, not a cloud. The painted layer gives way to the volume while it draws; with the tag's `keep_painted` it stays below the blend band ([The painted clouds](#the-painted-clouds)).

Each map's tag mixes decks and towers (`deck`) and picks a style for the rims (cumulus billows or wispy fibres) to match its retail sky. A weather map places the clouds and sets each one's type and height; shape and detail noise volumes build them, a finer octave of the detail frays their thin parts (`edge`), the detail is drawn out along the wind (`streak`) and thin cloud is thinned further (`thin`); the sun's light is marched through them in four scattering octaves (Hillaire's and Nubis's approximation, the later octaves' weight `multi`) with a two-lobe Henyey-Greenstein phase (`silver`) and a powder term on the single scattering only (`powder`); the sky's light comes from above, from the painted sky's upper hemisphere (`sky_strength`), shaded by the cloud above, with the bounce of its horizon from below (`bounce`); a sheet of cirrus streaks lies above the layer (`cirrus`); one history texel of each 2x2 is marched a frame (a sixteenth of the screen's pixels at the half-size history) and the rest reprojected from last frame's result; the sun's shafts are blurred from the clear sky round it,; and the scene's depth puts terrain and towers in front.

It is an experiment: the Graphics row Clouds (`graphics.clouds`: Off, On or Fast) defaults to Off and both presets write Off. A map draws clouds only when it has a `clds` tag ([The cloud tag](#the-cloud-tag)), and never under Lighting Retail, where the row does nothing and the painted clouds are whole (`clouds::drawn_with`). The rule: a cloud reads the same in both eyes of a headset.

## Where it runs

```
 game view ops ──▶ [sky cube] ──▶ [clouds] ──▶ [Edge] ──▶ [Glamour] ──▶ HUD, UI
                   when due        per game view, after its last op
```

`cloud_anchors` places clouds before each view's sorted transparents, or at its last stage if no earlier stage exists. The sky's own stages at that op (the sun's disc) draw ahead of them (`sky_first`), so a cloud hides the sun. `Walk::clouds` reads scene depth so objects and terrain cover the clouds. Particles, transparents, screen effects, Edge and Glamour draw over the result. The sky cube replays the view's sky stages. The GPU profiler lists `clouds` and `clouds sky`.

## How it works

| Step | When | What | Code |
|---|---|---|---|
| Sky cube | the first frame, a cut, and every 600 frames (`SKY_REFRESH`) | the view's sky stages drawn into six 32² faces, their mips, and one compute invocation for the numbers | `Walk::sky_cube`, `SkyCube::finish`, `clouds_sky.wgsl` |
| Paint cube | with `paint_shape` over 0: all six faces on the first frame and a cut, then one face a frame in turn (`PAINT_FACES`, `PaintCube::due`) | the sky's painted cloud layers alone drawn over black into the cube's 512² faces, the drawn faces' mips, and one workgroup for the numbers and the painting's 32-bin histogram ([The painted mask](#the-painted-mask)) | `Walk::paint_cube`, `PaintCube::finish`, `clouds_paint.wgsl` |
| Noise | the first frame a target set draws clouds | five compute passes: shape 128³, detail 64³, weather 256² (`Rgba8Unorm`), then each volume's mip chain, each level the mean of the one above | `Clouds::make_noise`, `clouds_make.wgsl` (`cs_down`) |
| Shade map | 256 by 256, every frame the level's sun casts | what the clouds let through on the way to the sun from each place on their base ([The shadow](#the-shadow)) | `fs_shade_map`, `clouds::shade` |
| Shade | full size, scissored to the view, every frame the level's sun casts | the scene times what the shadow leaves of it, before the clouds go over it | `fs_shade` |
| March | every frame, one texel of each 2x2 of the history (half width by half height, a third with the row at Fast, full size with `full_res`) in a Bayer order over four frames (`march_phase`), into a target a quarter of the history's size (`sparse_size`) | each marched texel's ray through the layer's slab: coarse steps in clear sky, fine steps in cloud, at most 128 samples; 6 towards the sun at a step in cloud; reads the sky cube's numbers and its blurred texel along the ray; then the cirrus behind what the layer lets by. Under a painted mask each weather lookup reads the paint cube twice ([The painted mask](#the-painted-mask)) | `fs_march`, `march`, `march_layer`, `cirrus` |
| Resolve | the history's size | last frame's result reprojected, held near the march's 3x3 neighbourhood in YCoCg; the march under a tent over those nine texels (`TENT`) blends in at `HISTORY_WEIGHT` for a texel marched this frame, at a quarter of it for the rest; under a cloud that stands still on the screen each march counts for less (`STILL_SHARE`) | `fs_resolve`, `sparse_of` |
| Shaft source | the march's size, into the march's colour (free after the resolve) | each texel's clear sky (the resolved transmittance) by the share of its scene pixels that are sky by the glow round the sun | `fs_shaft_source`, `shaft_line` |
| Shafts | the march's size | 24 filtered taps of the source from each texel towards the sun's place on the screen (one channel, `R16Float`) | `fs_shafts` |
| Composite | full size, scissored to the view | the result upsampled over the scene, `scene * transmittance + light`, its opacity carved by the painting's full-resolution grain with `paint_grain` over 0, plus the shafts in the sun's colour | `fs_composite`, `grained`, the blend state |

### The passes

`render.frame` lists the layer as a pass of its own on `SceneColour` (no depth attachment; the march reads `SceneDepth`) after the view's last stage before its sorted transparents, under that stage's slot and the stage `clouds` (`frame_graph::CLOUDS_STAGE`, `Walk::note_clouds`):

```
 pass N    SceneColour SceneDepth   world, objects, ...        the view's opaque stages
 pass N+1  SceneColour None         clouds                     Clouds noise x5 (first frame only)
                                                               Clouds shade map    256 x 256
                                                               Clouds shade        the scene's colour
                                                               Clouds march        quarter of the history
                                                               Clouds resolve      the history
                                                               Clouds shaft source quarter of the history
                                                               Clouds shafts       quarter of the history
                                                               Clouds composite    the scene's colour
 pass N+2  SceneColour SceneDepth   effects place, layers, ... the transparents, over the clouds
```

Each pass is one draw named in `vs`, with the texture it draws in `target` (`clouds::frame_passes`). A `snap` of the clouds' pass reads the scene with the layer in it. A headless `h2 serve` with `H2_BOOT_GFX` walks the same graph on its headless device, so a whole-frame `render.capture` holds the layer at the capture's size ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderframe)). A sparse layer (Infinity's `coverage` 0.2) shows as a few faint puffs above the painted horizon at 640x480; `render.param clouds.coverage` thickens it for a check. Test: `a_headless_frame_with_clouds_on_records_the_cloud_passes` (`clouds_gpu.rs`).

### The sky cube

The map's sky model, drawn once per level into a small cube, is what the clouds take from the painted sky. `Walk::sky_cube` (in `frame_graph/probe.rs`) replays the game view's sky stages (`Pass::Sky`, the stages that mirror) into each face through the live probe's face cameras at 32 texels a side (`face_camera_of`, `face_words_of`, `mirror::Replay::Probe`; the faces' world z is turned, as the probe's), copies each into the cube (`SKY_SIZE`, 6 levels), and the probe's box filter (`Mips`) makes its levels. `Walk::cube_faces` is the probe's own face loop, with the world left out. The cube is drawn when never drawn, on a cut (a load, a revert, a BSP switch: a new sky) and every 600 frames (`SKY_REFRESH`, for a sky model that loaded after the cut's frame); a frame whose view draws no sky leaves it.

A level picture whose map wears a sky of its own ([level-view.md](../../../apps/studio/level-view.md)) draws it with no such stage, so `LevelPicture` gives the cube its six faces from that sky's picture whenever it is another (`Renderer::set_hosted_sky`, `SkyCube::give`), and black ones when the map wears none. Another level or sky model has the next frame that draws a sky draw the faces again (`SkyCube::refresh`). `a_level_s_clouds_are_lit_by_the_sky_it_wears_now` (level-picture) holds it.

One compute invocation (`cs_sky_stats`, its CPU twin `light::sky_stats`) reads 512 directions spread evenly over the sphere (`SKY_DIRS`, a Fibonacci sphere) at level 2 (8 texels a face: the sky blurred over about 11 degrees) and writes four vectors the march binds as a uniform. The same pass copies them to a buffer of their own that `SkyCube::poll_report` maps a few frames later for `render.clouds` (`sky_report`, [agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)); a map that fails is logged once and the report keeps the last numbers.

| Number | What | Read as |
|---|---|---|
| `ambient` | the upper hemisphere's light, cosine-weighted (linear: the display value squared); the peak luma above -0.05 of z | the sky's light on the clouds; the tone cap's floor |
| `bounce` | the horizon ring's mean light (`|z|` under 0.15: the painted haze and mountains); 1 when the peak reaches 0.02 | the bounce; whether the cube holds a sky |
| `sun` | the brightest lobe: the luma-weighted mean direction of the directions within 0.9 of the peak, at least 0.02 high | reported only (`render.clouds`'s `sky.cube.lobe`), to aim a tag's `sun_azimuth_deg` by |
| `sun_hue` | the lobe's light at luma 1; the mean luma | reported only |

The cube holds the sky as painted, whatever the hour. A frame whose sun moved draws that sky times `atmosphere::SkyTint`, so the clouds take the same change (`Now`, `Clouds::under`, in `clouds/now.rs`; `hour_at`): overhead, low towards the sun and low away from it, on the haze's colour, on the cap's `behind` and `peak`, and its hue on the sky's light. With no moved sun it is 1. At sunset (`sunset`: how far the hour warms the low sky towards the sun, none by day or night) a low sun gives a cloud little, and the glowing sky round it is most of what it shows: the hue goes on as its square, as light is of a display value, 0.9 of it is kept (`SUNSET_HUE`), and the light from above is up by 3.4 and from below by 1.5 (`SUNSET_SKY`, `SUNSET_GROUND`). On the sun's side of the sky up to 0.42 of that light's hue is the low glow's (`glowing`, `SUNSET_GLOW`), as on the painted clouds there. So a cloud by the sunset has a dusky rose-grey shade and an orange-brown body, and one across the sky stays blue and mauve. `a_low_sun_dims_the_far_side_and_the_cap` holds it.

A cube not drawn yet, or drawn black (a sky whose model is not loaded), holds no sky: the clouds take the tag's `ambient` and no cap (`sky_valid`). `the_sky_cubes_sun_is_its_glow_and_its_light_the_domes` holds the twin on a dusk sky; `the_sky_cubes_numbers_are_the_cpus` holds the GPU's numbers to it on the preview's painted sky (the sun's azimuth, so the faces' directions and the z turn agree, the peak and the light).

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
| Coverage | ends with distance: times `1 - smoothstep(0.35 R, 0.8 R, dist)`, `R` the tag's `max_distance`, `dist` across the ground from the eye (`COVER_FADE_START`, `COVER_FADE_END`), so a deck breaks up into scattered clouds and then stops, with no lid where the march ends. Towers `(smoothstep(lo, lo + 0.34, g) - 0.2) / 0.8`, `lo = 1 - 1.15 · coverage · (1 - deck / 2)`, `g = weather.r + 0.6 · (weather.a - 0.5) + 0.06` (`GATHER`): the broad field gathers them, so a lone cell in its clear part goes, and the low end, which would leave only specks, is clear. Decks `smoothstep(m - 0.1, m + 0.1, weather.a)`, `m = 0.5 + (0.5 - coverage) / 2`: full over about `coverage` of the sky, ramping in at a sheet's rim. The point's coverage is `max(towers, sheet · min(2 · deck, 1))`: the sheets at full strength from `deck` 0.5, a higher `deck` thinning the towers; its share of deck (`flat`) is `deck` where the sheet is the larger, 0 where the towers are: towers stand in a deck's gaps. A deck at a coverage near 1 is closed (`closed_deck`, from 0.75): no towers, and its cover never under 0.64 (`DECK_THIN`), so a hole in the field is a thin place. Under a painted mask (`paint_shape`) the painted cover stands in for the sheet's broad field and the towers go, by the mask's weight ([The painted mask](#the-painted-mask)) | `weather_at`, `masked_weather`, `light::masked_weather`, `light::distance_cover`, `light::coverage`, `light::sheet_coverage`, `light::weather_cloud` |
| Wind frame | weather, shape and detail are sampled in the wind's frame (along, across); the weather and the shape squeezed along the wind by `stretch`, so clouds are drawn out along it, and the detail and the edge noise by `streak`, so torn strands stream downwind | `along_wind`, `light::along_wind` |
| Type and top | type `cloud_type + (weather.g - 0.5) / 2`; a tower's top `mix(0.5, 1, type) · mix(0.4, 0.95, weather.b)` of the layer, lower where the coverage is low (`rim_top`: the rims round off), a deck's `mix(0.2, 1, weather.b²)` (mostly low, a few parts heaving up the whole layer), a closed deck's `0.55 + 0.45 · weather.b`, mixed by `flat`; `hn = h / top` | `light::cloud_kind`, `light::cloud_top`, `light::deck_top`, `light::rim_top` |
| Base | a tower's own base stands up to 0.22 of the layer over the layer's by the weather's type (`BASES`), and `h` and `top` are over it. Its lumps lift it: broad ones from the larger sample by up to 0.11 of the cloud (`HANG`), small ones from the shape by 0.05 (`RAG`), and the detail eats into its lowest part (`FRAY`), so an underside is broken and its rim no even curve. Below 0.14 of its height a tower is its slice there drawn down (`BASE_SHARE`), so the base cuts it wide. In a layer of towers a cloud is less than one lump of the shape high, so its shape goes by 2.4 times as fast upwards as across (`UPRIGHT`): a lump rounds off and another starts over it, where it would go through the cloud as an upright column. How much a layer is one of towers (`towering`) is the product of three: its thickness over `shape_size` from 0.35 to 0.45, its `cloud_type` from 0.5 to 0.55 and its `stretch` from 1.75 down to 1.25. A layer of low, long or flat banks has none of it and stays broad and soft: of the shipped Halo 2 layers only Coagulation's is one of towers. A deck stands on the layer's base; a veil with gaps has no lumps, a closed deck has | `light::point_of`, `light::base_of`, `light::hang`, `light::footed` |
| Profile | by `style` and `flat`: cumulus (0) full within 3% of the layer above the base (a flat base), wispy (1) fading in over the lower 40% of its own cloud and a deck over 30%, between by `style²` (a soft base, no cut edge underneath); then `1 - hn^p`, `p` 2 for a tower (narrowing to nothing at the top) to 2.5 for a deck (full further up, its top billowing) | `light::height_gradient` |
| Larger sample | the shape again at 0.23 of its frequency and an offset (`LARGE`, `LARGE_OFFSET`): its Perlin-Worley scales the coverage from 0.75 to 1.2 (`large_scale`), so the shape's tile does not repeat across the sky, and its Worley octaves curl the shape's own lookup by up to 0.05 of a tile times `curl` (`SHAPE_CURL`) | `large_at`, `light::large_scale`, `light::column` |
| Shape | the shape's r remapped by its Worley octaves (weighted 0.45, 0.35, 0.2: the finer billows count) and stretched to 0..1 from 0.4..1 for a tower, so its lumps join into one heaped mass, and from 0.5..0.95 for a deck, so its lumps still read; then cut: `remap(base, 1 - k, 1, 0, 1) · smoothstep(0, 0.3, k)` with `k` the scaled coverage times the profile, so the cut rises towards the top and only the billows reach it; inside the cut a cloud runs up to 1 at its cores whatever the coverage, so low coverage makes fewer, smaller clouds, each still a solid mass. Where a tower's coverage is low the shape takes up to 0.9 of what is missing off it (`LEAN`), so its rim is no upright wall. A closed deck has a body of 0.65 under its noise (`DECK_BODY`), thinner and ragged where its cover is low | `light::base_shape`, `light::shape_cloud`, `light::cloud` |
| Erosion | the detail, sampled `curl` round the shape's Worley octaves, eats `1.5 · m · detail · mix(0.45, 1, (1 - c)^0.5)` (`DETAIL_GAIN`) off the cloud `c`: most at the rim, some all over (a core of 1 keeps its shape), so a body is heaped and its rim torn. Cumulus (`style` 0): `m` the billows (r, g, b weighted 0.42, 0.34, 0.24, `stretched` over their whole range), wispy at the base and billowy above (the billows or their inverse by `hn`). Wispy (1): `m` the fibres (a, g, b weighted 0.5, 0.3, 0.2). The fine steps and the light march's first sample erode by the detail's texel out to half of `max_distance` (`DETAIL_REACH`, fading to its mean over the last quarter), and by its mean (0.5, no fetch) beyond and in the rest of the light's march, so the strands the eye sees shade themselves and a thinned rim is lit through | `light::erode`, `cloud_in` (`FINE`, `SHADE`) |
| Edge | the view's own samples (`EDGE_FINE`) only: the detail again at `edge_size` of its tile, drawn out by `streak`, curled by the detail and offset (`EDGE_OFFSET`), eats `edge · strands · (1 - c)^0.5 · mix(1, 0.6, hn)` (`EDGE_REACH`), `strands` the edge noise's billows turned inside out (wisps) mixed 0.4 with its fibres: thin parts fray first and a base more than a top, so a cloud's rim and base trail wisps and a core keeps its shape. The light's samples leave it out | `edge_erode`, `light::edge_erode` |
| Density | `smoothstep(0, softness, c)`, the tag's `softness`: at 0.3 (the default) full from 0.3 of the eroded cloud in, so a body is solid to its eroded edge and the strands the erosion leaves stand out crisp; at 0.8 to 1 a soft shell whose optical depth rises over the whole cloud, the blurred rim of a painted veil (a dense cloud with that shell reads as a blurred blob from the ground, so only a thin one takes it). From a softness of 0.4 (`RIM_CRISP`) to 0.9 (`RIM_SOFT`) the rim is thinner again, times up to `smoothstep(0, 1.2, c)` (`RIM_DEEP`), so a soft layer ends in a haze with no line and no specks | `soften`, `light::soften` |
| Thinning | times `mix(1, smoothstep(0, 0.9, k), thin)`, `k` the scaled coverage times the profile: where little is kept (a sheet's rim, a small cloud, the top of the profile) the cloud is thinner, so thin cloud is see-through and only the fuller banks are solid | `thinned`, `light::thinned` |
| Extinction | the cloud times `density` per world unit (at 0.06 a full cloud's optical depth reaches 1 in about 17 units, so its edge is a surface, not a haze); with an `opacity` set, `-ln(1 - opacity) / (thickness · 0.567)` in its place, so the layer's fullest column (a deck the whole layer deep, its profile integrating to `FULL_COLUMN`) hides that share of the sky | `march`, `light::density_of` |

`light::cloud` is the CPU twin of `cloud_in` (the edge noise left out: it only eats cloud), and `light::column` gives a column's densest cloud and optical depth near the eye (no distance end). Every Halo 2 layer's weather and Valhalla's cumulus leave over 30% of the columns of a weather tile clear and have no cloud below the base, and a cloudy column's mean optical depth is under its full column's: `decks_and_towers_leave_gaps` (the CPU's noise, which also holds a deep slab to about half the sky whatever its share of deck) and `both_styles_leave_clear_sky_and_nothing_below_the_base` (the GPU's textures). `a_deck_is_a_sheet_with_a_soft_base` holds the deck's profile, `the_opacity_sets_a_full_columns_depth` the opacity's density.

The weather map, a tile of `weather_size` over ten times the shape's, places the clouds; the larger sample breaks the shape's repeat between them. Each point looks the weather up as much as a tenth of a shape tile aside, as the shape itself says there at a level down (`BANK_PUSH`, `BANK_FINE`), and in a layer of towers a seventh, at twice the shape's scale (`CELL_PUSH`, `CELL_FINE`), so a cell of the weather has no straight upright side; a full deck or a whole painted mask has no such sides and takes no push. The weather map and the shape drift with `wind` from the tag's `offset`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Light march | `d`, the optical depth towards the sun at the full extinction: 4 samples, each 2.4 times the last (`LIGHT_GROWTH`), over the layer's thickness along the sun (its elevation's sine counted as 0.35 at least, `LIGHT_LOW`), so the first are short enough for a billow to shade itself and the last reach the far side of a deep cloud. The first takes the cloud with its detail (`FINE_LIGHT`), the rest the shape eroded by the detail's mean. The first three take the point's own weather, the last (`OWN_WEATHER`) the weather where it is; all take the point's larger sample. The march ends where it leaves the layer | `light_depth`, `light::light_reach`, `light::light_samples` |
| Sun through the cloud | `Σ b^i · e^(-a^i·d) · phase(cos, c^i)` over 4 octaves, `a = 0.4`, `b` the tag's `multi` (0.7 by default), `c = 0.5` (`MS_ATTEN`, `MS_ECC`): the first octave is single scattering (Beer's law), the later ones the multiply scattered light, going further, dimmer and more evenly spread, so a thick mass is shaded but keeps its form and its light. The last octave is light spread out through the body and falls as `2.6 / (1 + 0.16 d)` (`DEEP_SHARE`, `DEEP_LOSS`), or `2.6 / (1 + 0.09 d)` in a layer of towers (`TOWER_LOSS`, by `towering`), so a heap at noon is one lit body with a soft mid-grey base; a higher `multi` lifts a thick body and lets a sunward edge glow | `light::sun_scatter` |
| Phase | `4π · mix(HG(-0.25k), HG(0.85k), silver)` (`G_BACK`, `G_FORWARD`, the tag's `silver`, 0.5 by default), `k` the octave's eccentricity: a narrow forward lobe, about 85 times the light across the sun at single scattering (the bright rims and the glow round the sun where it breaks through), and a broad back one that lights the sunlit side, over isotropic | `light::phase_k` |
| Lit from behind | added to the two rows above: `silver · 0.2 / (1 + 0.11 d) · 4π · HG(g)` (`THROUGH`, `THROUGH_LOSS`), `g` from 0.7 in a thin cloud to 0.4 in a deep one, half way at an optical depth of 15 (`G_THROUGH`, `G_SPREAD`, `SPREAD_DEPTH`). A drop throws most of its light on near the way it came, so a sheet seen towards the sun or the moon glows in its colour over far more of the sky than the bright rim does, and dims away from it | `sun_through`, `light::sun_through` |
| Uneven light | the sun's light times 2 (`SUNLIT`), and all of it times: down to 0.62 where the detail has cut deep into the uncut lump (`CREVICE`); down to 0.5 in the hollows of a tower's base (`HOLLOW`) and to 0.35 in those of a roll with sky beside it, the more the thicker the cloud over the point (`SHEET_HOLLOW`, `SHEET_THICK`), a layer of towers keeping 0.8 and 0.72 in place of the first two (`TOWER_CREVICE`, `TOWER_HOLLOW`), so a wide flat underside has relief and a thin sheet has none; from 0.62 under a closed deck's rolls to 1.3 in its thin places (`ROLL_DARK`, `ROLL_LIGHT`). A closed deck's light is 0.85 the sun's hue alone (`DECK_WHITE`): grey-white at noon, amber at dusk. The lumps that hang from a tower's base have up to 1.2 times the bounce more than the hollows beside them, in the sun's hue, as the ground they see has it (`HUNG_LIGHT`); only in a layer of towers (`towering`), since a bank's form is the shade under it | `march_layer` |
| Powder | `mix(1, 1 - e^(-2(c + d)), powder · (1 - smoothstep(0.7, 1, cos)))` on the first octave only: a point with little cloud round it has had little light scattered in, so the cracks between billows are darker wherever the view is more than about 45 degrees from the sun. The multiply scattered light is left whole, so a sunward edge glows rather than going brown | `light::powder_dim` |
| Sky's light | `mix(mean, local, 0.5)` (`LOCAL_SKY`) times the tag's `sky_strength` (3 by default; 2 on the shipped tags): `mean` the cube's upper hemisphere (`ambient`), `local` the cube's light blurred to 2 texels a face (`LOCAL_LEVEL`) along the ray lifted half way to the zenith (`LOCAL_UP`). A cloud by the painted glow is lit by the glow and one across the sky by the sky there; the cirrus takes the same light. Its hue is whitened, half where it is cold and 0.15 where it is warm (`whitened`: the painting's display value squared is bluer than daylight), and 0.75 of it is taken (`SKY_SHARE`), as of the light from below. It is never less than what stores as bright as the sky it came from (`seen_as_sky`, from below as well), so a cloud under a dim sky is a shade of that sky and not a black shape on it. The tag's `ambient` with no cube | `sky_light_at`, `light::local_light`, `light::seen_as_sky` |
| Ambient | the sky's light times `mix(ambient_bottom, 1, hl) · mix(0.6, 1, hn) · mix(0.18, 1, e^(-0.22 d_up))` (`OWN_BASE`, `SKY_FLOOR`, `SKY_ATTEN`; 0.75, 0.35 and 0.12 in a layer of towers, which have open sky beside them: `TOWER_BASE`, `TOWER_FLOOR`, `TOWER_ATTEN`), `d_up` the optical depth up to the cloud's own top, from the cloud at the point and 0.4 of the way up (`AMBIENT_PROBE`): the inside and the base of a deep cloud are dark, a thin veil keeps nearly all of its sky light. So a veil's underside is a soft grey-blue a little darker than the top (a shipped veil's base keeps 0.36 of the top's sky light, about fair-weather cumulus's contrast), never heavy or brown; plus the bounce, `bounce · ring · (1 - hl)` (the tag's `bounce`, 0.35 by default), `ring` the light from below times `sky_strength`: the cube's horizon ring's mean and, by half how far the ray is from the zenith, the cube's own horizon at the ray's heading (0.2 above the horizon, blurred to 4 texels a face: `GROUND_UP`, `GROUND_LEVEL`), so an underside takes the colour of the painted horizon it hangs over (the tag's `ambient` with no cube) | `ground_light_at`, `light::local_light`, `light::ambient_share`, `light::sky_occlusion`, `light::bounce` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |
| Exposure | the cloud's light over its cover through `1 - e^(-1.6x)` (`EXPOSURE`), as a display value like the scene's own (`Rgba8Unorm`, no sRGB view): then its luma held under `max(3 · behind, peak)`, `behind` the sky cube's blurred luma along the ray and `peak` the cube's peak luma (`TONE_CAP`, `TONE_FLOOR`). Near the sun or the moon the cap rises, by the 24th power of the cosine to it (`THROUGH_FOCUS`), to what 3 times its light stores as, at most 0.75 (`THROUGH_CAP`, `THROUGH_MOST`): there a cloud is as bright as the light that comes through it, however dark the sky. Where a cloud in the open (`white_of`: the sun through no cloud and the whole sky) would pass the cap, the whole cloud is scaled down to it, so its shading keeps its contrast under a dim sky; the brighter rims roll off from 0.85 of the cap (`TONE_KNEE`) and go to the light's own hue from 0.6 of it, so a low sun lines a cloud in gold and not white: a lit top may stand out of the sky behind it, never glare against it, and a dim belly is left alone | `light::tone`, `tone_cap`, `tone_capped`, `light::tone_cap`, `light::lit_cap`, `light::white_of`, `light::toned_luma`, `light::capped_luma` |
| Aerial perspective | `h = 0.99 · (1 - e^(-2x²))`, `x = dist / (0.4 · max_distance)` (`HAZE`, `HAZE_REACH`), by the front's distance, so a cloud overhead stays white and a far one goes: `h` of the cloud's colour is taken to the sky cube's blurred texel along the ray (the tag's `ambient` with no cube), while its cover stays: the haze is in front of the cloud, and the sun, the ring and the stars behind it are hidden | `light::haze`, `haze_colour`, `march` |

`the_shader_constants_are_the_twins` holds the shader's constants to `light`'s; `a_cloud_takes_the_light_of_the_sky_about_it` holds the local light's mix.

### A sky of the level's own

The renderer's sun is white at the hour a level was made for, which is wrong
for a level made under a moon. Where a level has a sky document whose clock
stands still, its clouds and its mist have that sky's light instead.

```text
 sky document ─► Studio: level_sky::own_light ─┬─► the map's environment file ─► the map load ─┐
                                               ├─► own.* params, while it is being made ───────┤
                                               └─► LevelLook::own_light, each World picture ───┤
                                                                          own_light::now ◄─────┘
                                                                            │
                                                  the clouds (on_clouds) ◄──┴──► the mist (Light::noted)
```

| Number | From the sky document | On the clouds |
|---|---|---|
| `lamp`, `through` | the sun or the moon, whichever casts, as the ground gets it; the share the painted clouds let through | `lamp / through` in place of `sun_tint` times `sun_strength`: clouds with depth are not under the painted ones. A fifth of the way to white (`WHITER`), as light that scatters many times loses its colour: a deep orange moon leaves them tan |
| `above` | the sky's light from above | in place of `ambient`, which is used where there is no sky cube |
| `below` | the light from below | not used; the mist takes it |

| When | The light |
|---|---|
| the level's sky document stands still and lights the level | that sky's (`sky_light::own_light::OwnLight`) |
| its day runs, or a clock is set (`sun.time`) | the hour's sun or moon, as on any level |
| the sky is a picture for a level that keeps its own light (`keeps_level`), or there is no sky document | the same |
| Lighting Retail | none of this |

On the Incursion map a match can bring a day of its own (`MatchClock::Fallback`).
It runs over such a sky, and its hour lights the level, the clouds and the mist
alike. The layer's own light stays in its tag and is not seen there.

### The paint grade

No shipped layer grades (`paint` 0, `contrast` 1): a constant tone does not follow the sky or the hour, and at a cloud's opacity it reads as a cream surface. The grade stays for an item that wants it; the shipped tags keep each painted mask's measured tones as the reference a capture is judged against.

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
| Ramp | `smoothstep(0.35, 1, s)` (`RAMP_LOW`) places the cloud on the tag's three tones, `shadow_tone` at 0, `mid_tone` at 0.5, `lit_tone` at 1, linear between, as a gradient map | `ramp_at`, `ramp`, `light::ramp_at`, `light::ramp` |
| Sides | by `f = 0.5 + 0.5 cos`, `cos` the view's cosine to the sun: the lit tone times `mix(1, warm, side · f)`, `warm` the hue (at luma 1) of the sky cube's brightest lobe, the tag's sun tint with no cube; the shadow tone times `mix(1, cool, side · (1 - f))`, `cool` the hue of the painted sky opposite the sun's azimuth, 17 degrees up, the tag's `ambient` with no cube; each held to 0..1 | `painted`, `light::tinted`, `light::hue_of`, `light::sun_side` |
| Squeeze | the volumetric colour's luma pulled towards the mid tone's, `L' = m + contrast · (L - m)`, its hue kept; 1 leaves it | `squeeze`, `light::squeeze` |
| Grade | `mix(squeezed, painted, paint)`, then the haze as before: at `paint` 1 the cloud carries the painting's colours and the volume adds parallax, form and its soft self-shadow | `march_layer` |

`the_grade_ramps_the_painted_tones_and_squeezes_the_light` holds the twins.

### The cirrus

```
 cirrus_altitude ─ ─ ─ ─ ─ ─ ═══ ══  ═════ ═══  ─ ─   streaks: one plane, 4 fetches
 layer top       ──────────────────────────────────
                     ▒▒▒░    ▒▒▒▒▒▒░      ▒▒░        the volumetric layer, marched
 altitude        ──────────────────────────────────
 eye ●
```

A thin sheet of ice cloud above the layer, where the ray crosses the plane at `cirrus_altitude` before the scene's surface (`cirrus`, then composited behind what the layer lets by in `march`). Its sheets are the weather map's broad field (a) at a quarter of the cirrus's frequency (`CIRRUS_BROAD`), about the tag's `cirrus` share of the sky. All of it lies in the wind's frame, squeezed `cirrus_stretch` times along it over a tile of `cirrus_size`, so the streaks run downwind and converge on the horizon.

| Part | From |
|---|---|
| Bend | the weather map's two smooth fields push the streaks sideways, so none is straight (`CIRRUS_BEND`) |
| Hooks | the shape's Worley octaves curl their ends (`CIRRUS_HOOK`) |
| Bands | the shape's Perlin-Worley and the detail's broad octave: where the strands are thick (`CIRRUS_LOW`, `CIRRUS_HIGH`) |
| Strands | the detail twice: broad ones, and hair-fine ones that cross them at a slant (`CIRRUS_STRANDS`) |
| Veil | a thin even sheet between them (`CIRRUS_VEIL`) |

These add up to a depth, and the sheet hides `1 - e^-depth` of the sky, at most 0.85 (`CIRRUS_ALPHA`).

It is lit as a thin cloud: 1.3 of the sun whichever way it is seen (`CIRRUS_SUN`; ice is white), the sun through the single-scattering phase (bright towards the sun), and the sky's light, through the same exposure, cap and haze as the layer, reaching twice the march's reach and fading below `horizon_fade_deg`. It costs four fetches a ray where it is, none where `cirrus` is 0.

The sun (`clouds::Sun`, `Walk::clouds`, `to_sun`, `sun_colour`) is, on a Halo 3 level, the sun its sky names under every Lighting value (`glamour::sky_sun`, [dynamic-lighting.md](../../../games/h3/dynamic-lighting.md#the-sun)); else the frame's noted sun (`glamour::sun`: the sky tag's through the live override that Studio's Environment, `sun.time` and `render.sun` write, so the Dynamic lighting's under that row and the world's under any other); the item's `sun_azimuth_deg` and `sun_elevation_deg` only when the world has no sun. Each is lit `sun_tint * sun_strength`, from one direction over every cloud whatever the painted sky behind it, so a cloud has a lit side and a shadowed side. The sky cube never sets the sun: a painted sky with no warm patch has no lobe to find, and its brightest patch can be a painted cloud. The shafts use the same sun, the one the Sun Glare and the sky's lens flares stand at (`one_frame/lights.rs` turns the sky lights that are the tag's sun to the live sun's angles for the flares' submit `0x0003eec0`, then back). `render.clouds` reports the sun in force (`sky.sun`, `source` `sky`, `dynamic`, `world` or `item`), the frame's noted sun (`sky.noted`) and the cube's lobe (`sky.cube.lobe`), so a tag's azimuth can be set to the painted glow's heading.

Under Lighting Dynamic with the day cycle the layer follows the sun's
colour through the air (`frame_graph::lit_clouds`,
`atmosphere::cloud_sun`; [day-night.md](../lighting/day-night.md#sunrise-and-sunset)):

| Sun | The layer's sun |
|---|---|
| Up | `sun_tint` times the transmittance to the layer's base over the authored sun's there: orange, then red, as it sinks |
| Just set (under the ground's horizon, over the base's: about 1.7 degrees for a base 3 km up) | the true sun's direction, under the base: the light march (`light_depth`) walks down out of the base, so undersides light and tops shade, in deep red |
| Set for the layer | the moon, by its weight and colour |

The base's height is the tag's `altitude` over the eye at world units'
true size (`atmosphere::cloud_height_km`). The silver lining is the
phase's forward lobe (`silver`) and the shafts and the cloud shadow map
take the same direction, so both lengthen as the sun drops (the map stops
once the sun is under the horizon). No step is added to the march: the
change is the sun's direction and colour in the block.

### The march

```
 clear sky: coarse steps (3 fine)     fine steps      the face      cloud: steps grow
 ──o─────────o─────────o──┐  hit      ┌─o───o───o──┐  2 halvings  ┌─o─o──o────o────o── 9 empty: coarse again
                          └─ back one ┘            └─ back ───────┘
```

A fine step is the longer of the tag's shortest (`fine_step`: a 28th of the layer's thickness, `FINE_STEPS_ACROSS`, and no more than 0.5 of optical depth through a full cloud, `STEP_OD`) and 4.8% of the distance in a layer of towers or a closed deck (`DT_GROWTH`), 3.5% in one of banks, whose thin wisps a longer step pits (`BANK_GROWTH`), so a cloud is sampled as a volume near the eye and far cloud takes longer steps. The growth stops at a 14th of the ray's way through the layer (`ACROSS`), so a thin sheet high up is still a volume and not one sample of it. The ray starts a coarse step times the dither into the slab. A coarse step samples weather and shape only (clear weather costs one fetch, two where the weather is pushed aside, and strides two coarse steps, `CLEAR_STRIDE`); one that finds cloud backs up a coarse step, never over ground searched already, and goes on fine, with the larger sample and the detail; nine fine steps without cloud, each 1.3 of a fine step (`EMPTY_RUN`, `EMPTY_STEP`), go back to coarse. A ray takes at most 128 samples.

A fine step far off is longer than a rim is deep, so the first one that finds cloud goes back: two halvings (`FACE_HALVINGS`) find the face between it and the last clear place, and the steps start again there at 0.6 of a fine one, each twice the last up to a whole one (`FACE_STEP`, `FACE_GROWTH`). Only these steps take the light and the cloud above. So a rim is a slope, not hit or missed, and a lit face takes its light at the face.

It ends at the transmittance floor (`transmittance_floor`: 0.01 for cumulus up to 0.05 for wisps, and a step never takes it lower; the cover is counted over the floor, so a ray that stops there is opaque), at `max_distance` along the ray, and where the coverage is gone (0.8 of `max_distance` across the ground). The cover fades below `horizon_fade_deg` of elevation (4 to 10 degrees on the shipped tags), so the painted horizon stays, by the haze's share, and, where the sky keeps a painted cloud layer (`keep_painted`), in over the blend band (`volume_share`, [The painted clouds](#the-painted-clouds)). The cirrus fades the same way.

The dither is a lattice over the ray's world direction in cells of a march texel's angle (`cone`, `DITHER`), so march texels side by side start evenly apart, which the resolve's tent adds up, and both eyes share it; it moves on by the golden ratio each time the texel is marched, every fourth frame. It sets where the coarse steps start, and where the fine ones do when a coarse step's way back ends at ground searched already (the layer's own base, for far cloud): without it whole rows of texels would start alike there and draw a lit rim as lines.


### The shafts

The sun's shafts are a radial blur (Mitchell, "Volumetric light scattering as a post-process", GPU Gems 3): from each march texel, 24 taps over 0.6 of the way to the sun's place on the screen, each weighing the clear sky there (the resolved transmittance, over sky texels of the scene's depth only) by `cos^24` of its angle to the sun and 0.94 of the last tap's weight. That product is the shaft source, made once a march texel (`fs_shaft_source`: the transmittance, the share of the texel's 2x2 scene pixels that are sky, the glow) into the march's colour target, which the resolve has read; each tap is then one filtered fetch of it. Reading the history, a full-resolution depth and the glow at each of the 24 taps cost 13.9 ms on the lab Mac at Coagulation ([the note](../notes/2026-12-07-dynamic-optimisation-pass.md)). A deck's gaps and a ridge's notches throw rays; a sky with no cloud near the sun gives an even glow.

The sum's mean times 0.4 (`SHAFT_GAIN`) and the tag's `shafts` is added in the sun's colour over everything in the view, the terrain too. None when the sun is behind the eye (faded in from 84 to 60 degrees off the view's forward) or below the horizon. The first tap is dithered by a fixed hash of the direction, so the rays have no bands and do not flicker.

The clouds' shadow in the mist gives rays in true depth where a level has mist ([mist.md](mist.md)).

### The shadow

```text
 sun
   \    ▒▓▓▒       clouds, base to top
 ═══\══[ map ]══   what they let through, for each place on the base
     \
 ─────x─────────   a place in the level is looked up along its ray
```

The clouds shade the level as they pass over it (`clouds::shade`, `clouds_shade.wgsl`, `clouds_over.wgsl`). The map covers 8192 units a side of the clouds' base, in the middle of what is seen from the eye along the way to the sun, and goes with the eye by whole texels. Each texel takes 10 steps through the layer towards the sun with the march's own cloud, and keeps `1 / (1 + 0.15 d)` of an optical depth `d`: a thick cloud scatters light on to the ground, so its shadow is not black.

`fs_shade` then multiplies the scene, before the clouds are drawn. A sunlit surface in full shadow keeps half its red and more of its green and blue (`SHADE_LEFT`), as the sky lights it still. The live sun's own shadow map (`xps_sun_shadow_at`) says which surfaces the sun reaches, so the inside of a base does not dim as a cloud goes over.

| Where | Shadow |
|---|---|
| Evolve, the level's sun or moon casting (`sun_world::cascades_live`) | yes |
| Retail, a level with no sun that casts, a picture of the clouds alone (`Clouds::casting` off) | none |
| A sun lower than about 9 degrees | fades, to none at 2 |
| A place up in the clouds, or over them | less as it goes up, none over them |
| Towards the map's edge | fades to none |

It multiplies the finished colour, so a lamp or a lit panel that stands in the sun dims with the ground about it. Past the sun's shadow map, a place inside a building far off dims too.

### Depth

A ray's `t` is view depth (`clouds::rays` scales each ray to a unit component along the camera's forward), so it compares with the W-buffer's `depth * far` directly. The march stops at the farthest surface of its 2x2 footprint; a stored depth at or above `sky_depth` is sky and does not stop it. The march also writes the view depth of the cloud's front (transmittance-weighted); the composite hides the cloud where the pixel's own surface stands in front of that front, so a tower's edge is sharp at full resolution.

### Temporal reprojection

The resolve takes the march's cloud point (or, with no cloud, the march's far end) through this eye's last world-to-clip, samples last frame's result there, clamps it to 0.6 (`HELD`) of the way from the tent's value to the ends of the box of the march's 3x3 neighbourhood in YCoCg (luma and two chroma axes, so a clamped colour keeps its hue rather than drifting green as a per-channel RGB box lets it), so a lone bright texel does not stay, and blends in the march under a tent over those nine texels: at `HISTORY_WEIGHT` (0.18) for the one texel of each 2x2 marched this frame, at a quarter of that for the rest. A texel waits four frames for its own march, so over them it keeps about 92% a frame, as a march of every texel at 0.08 does: the grain of a march with few samples goes in some thirty frames, and the clamp keeps a turning view from smearing. Where the cloud moves under half a scene pixel a frame (`STILL`, all of it gone at two, `MOVING`) the history gathers more marches: the box is 0.35 wider each way (`STILL_ROOM`), so a thin rim that one march meets and the next misses keeps its mean and has no grain; and a march counts for 0.45 of its weight (`STILL_SHARE`). That ends where the ray comes to the layer 0.2 to 0.35 of the reach away (`STILL_NEAR`, `STILL_FAR`): a march seldom meets the small cloud there, and one that does would stay as a speck. A new size, a new game view or the first frame resolves from the tent alone.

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

## The cloud tag

A map's cloud layer is a tag of our own group `clds`, and its world (what the day cycle moves the sun by, [day-night.md](../lighting/day-night.md)) one of the group `wrld`. Each holds every field of its type by the same name: `sky_clouds::SkyClouds` and `sky_light::world::SkyWorld`. Their definitions are `crates/formats/tag-defs-data/defs/clds.txt` and `wrld.txt`, with names, ranges, units, defaults and a line each; the byte layout is `sky_clouds::tag::LAYOUT` and `sky_light::world::tag`, and `the_definition_is_the_layout` holds the two to each other.

| Group | Title | Root | Path by convention | Effect |
|---|---|---|---|---|
| `clds` | Clouds | 0x124 bytes, align 4 | `sky\clouds` | `applies=frame` |
| `wrld` | World | 0x20 bytes, align 4 | `sky\world` | `applies=frame` |

**How the game finds them.** At a map's first BSP, `native_world_glue`'s `load_bsp` calls `game_render::sky_tags::ensure`, which calls `game_core::sky_tag_store::find`. That scans the guest's tag index (`TAG_INDEX`, `TAG_ENTRIES`) for the first tag of each group, whatever its path, reads the roots and puts them in force (`sky_tags::install`): the layer with `sky_clouds::set`, its painted layers with `sky_clouds::set_painted`, the world with `day_cycle::set_world`. The first entry stays selected even if its root fails to decode. A live edit can repair it. A second tag of a group is named in `problems` and ignored on both load and edit. A map's `sky ` tag cannot point at either, because a Halo 2 tag has no field for an extension, so the link is that a map holds one of each.

| The map has | It draws |
|---|---|
| a `clds` tag that reads | that layer |
| a `clds` tag with a value out of range | as with none, and `problems` says which value |
| no `clds` tag, served from a converted store level with a `clouds.yaml` | the level's layer (`sky_tags::level_layer`) |
| no `clds` tag | no clouds |
| no `wrld` tag, served from a converted store level with a `world.yaml` | the level's world (`sky_tags::level_world`) |
| no `wrld` tag | the default planet, its noon sun the sky tag's |

A converted level (from the store) has its own layer: the Halo 1 import writes a `sky-clouds` document (`SkyClouds` as YAML) from the level's sky ([sky.md](../../../games/h1/assets/sky.md), "Clouds"), and the Halo 3 import one from the level's authored `[clouds]` in `content/halo3/levels/<stem>.toml`, its fallback sun the sky's ([scenario.md](../../../games/h3/scenario.md)), to `<data>/tags/<game>/levels/<stem>/clouds.yaml`. The map load takes it when the map is served from a store level's image and has no `clds` tag that reads (`game_core::sandbox::level_clouds`, `sky_tags::level_layer`). Its world is the same: the Halo 1 import writes `world.yaml` from the level's lore (`h1_convert::sky_world::WORLDS`), the Halo 3 import from the level's `[world]`, and the map load takes it when the map has no `wrld` tag that reads (`game_core::sandbox::level_world`, `sky_tags::level_world`; `render.clouds` names it under `world.source`, `level`). A store level's image is built without the content packages, so a `content/sky` tag item never reaches it; the import's files are its layer and its world.

The log names each map's source once a load, at target `clouds`: `tag`, `level` or `none`, with what did not read.

The renderer reads `sky_clouds::get` every frame: the layer in force with the session's `clouds.*` overrides over it.

**The shaders live.** `clouds.wgsl` and `clouds_make.wgsl` saved in the render overrides folder take the build's place in the running game ([hot-iteration.md](../../../platform/hot-render/hot-iteration.md), "Native shader requests").

**In the package.** `content/sky/package.toml` lists each layer as a `tag` item at `tag = 'sky\clouds'` (the world at `'sky\world'`), its `maps` the maps that take it, so a map is in at most one item of each group (a path the map already has stops the build). Tag items change the map, so they have sim scope and the maps they name are built with them ([tag-workspace.md](../../../tools/workspace/tag-workspace.md)). A source is `tags/<name>.clds.yaml`:

```yaml
block:                       # one add a painted layer
  - {path: painted_clouds, op: add}
fields:
  coverage: 0.3
  wind: [3.0, 1.0]
  flags: [keep_painted]      # `full_res` and `keep_painted`
  "painted_clouds[0].shader": 'shad:scenarios\skies\multi\zanzibar\shaders\clouds_low'
```

A map made in Studio has its layer in its own sky document (`Sky::depth`, a source's fields as text), and each build lays it as the map's `clds` tag (`workspace::lay_clouds`; [water-and-sky.md](../../../apps/studio/water-and-sky.md)).

A field left out keeps its default. Two maps that share a layer but not a sky model take their painted layers from an `edits` item on those maps alone (`edits/coagulation.yaml`), since a reference the map lacks stops the build.

**The fields.** Floats at the offsets of `LAYOUT`, little-endian; `wind` is `f32[2]`, the colours `f32[3]`.

| Offset | Field | Type | Range | Unit | Default |
|---|---|---|---|---|---|
| 0x0 | `coverage` | f32 | 0 to 1 | fraction | 0.35 |
| 0x4 | `altitude` | f32 | any | world units | 600 |
| 0x8 | `thickness` | f32 | above 0 | world units | 450 |
| 0xc | `density` | f32 | above 0 | per world unit | 0.1 |
| 0x10 | `wind` | f32[2] | any | world units a second | 2, 0.6 |
| 0x18 | `detail` | f32 | 0 to 1 | fraction | 0.5 |
| 0x1c | `cloud_type` | f32 | 0 to 1 | fraction | 0.6 |
| 0x20 | `style` | f32 | 0 to 1 | fraction | 0 |
| 0x24 | `deck` | f32 | 0 to 1 | fraction | 0 |
| 0x28 | `stretch` | f32 | 1 to 16 | times | 1 |
| 0x2c | `curl` | f32 | 0 to 2 | | 0 |
| 0x30 | `flags` | flags32 | bit 0 `full_res`, bit 1 `keep_painted` | | clear |
| 0x34 | `shape_size` | f32 | above 0 | world units | 700 |
| 0x38 | `detail_size` | f32 | above 0 | world units | 70 |
| 0x3c | `weather_size` | f32 | above 0 | world units | 12000 |
| 0x40 | `sun_tint` | f32[3] | 0 or more | linear colour | 1, 0.96, 0.9 |
| 0x4c | `sun_strength` | f32 | 0 or more | | 1 |
| 0x50 | `ambient` | f32[3] | 0 or more | linear colour | 0.5, 0.56, 0.66 |
| 0x5c | `ambient_bottom` | f32 | 0 to 1 | fraction | 0.4 |
| 0x60 | `sun_azimuth_deg` | f32 | any | degrees | 45 |
| 0x64 | `sun_elevation_deg` | f32 | -90 to 90 | degrees | 40 |
| 0x68 | `max_distance` | f32 | above 0 | world units | 8000 |
| 0x6c | `horizon_fade_deg` | f32 | 0 to 90 | degrees | 5 |
| 0x70 | `sky_depth` | f32 | above 0 to 1 | | 0.999 |
| 0x74 | `shafts` | f32 | 0 to 4 | | 1 |
| 0x78 | `edge` | f32 | 0 to 1 | fraction | 0.5 |
| 0x7c | `edge_size` | f32 | 0.05 to 4 | | 0.35 |
| 0x80 | `streak` | f32 | 1 to 16 | times | 1 |
| 0x84 | `thin` | f32 | 0 to 1 | fraction | 0.5 |
| 0x88 | `powder` | f32 | 0 to 1 | fraction | 0.3 |
| 0x8c | `multi` | f32 | 0 to 0.95 | | 0.7 |
| 0x90 | `bounce` | f32 | 0 to 2 | | 0.35 |
| 0x94 | `silver` | f32 | 0 to 1 | fraction | 0.5 |
| 0x98 | `sky_strength` | f32 | 0 to 8 | times | 3 |
| 0x9c | `cirrus` | f32 | 0 to 1 | fraction | 0 |
| 0xa0 | `cirrus_altitude` | f32 | any | world units | 4000 |
| 0xa4 | `cirrus_size` | f32 | above 0 | world units | 12000 |
| 0xa8 | `cirrus_stretch` | f32 | 1 to 16 | times | 6 |
| 0xac | `softness` | f32 | 0.1 to 1 | | 0.3 |
| 0xb0 | `contrast` | f32 | 0 to 1 | fraction | 1 |
| 0xb4 | `opacity` | f32 | 0 to 0.95 | | 0 |
| 0xb8 | `paint` | f32 | 0 to 1 | fraction | 0 |
| 0xbc | `side` | f32 | 0 to 1 | fraction | 0 |
| 0xc0 | `shadow_tone` | f32[3] | 0 to 1 | display colour | 0.6, 0.62, 0.66 |
| 0xcc | `mid_tone` | f32[3] | 0 to 1 | display colour | 0.76, 0.78, 0.8 |
| 0xd8 | `lit_tone` | f32[3] | 0 to 1 | display colour | 0.88, 0.9, 0.91 |
| 0xe4 | `blend_low_deg` | f32 | 0 to 90, below `blend_high_deg` | degrees | 15 |
| 0xe8 | `blend_high_deg` | f32 | 0 to 90 | degrees | 30 |
| 0xec | `paint_shape` | f32 | 0 to 1 | fraction | 0 |
| 0xf0 | `paint_mean` | f32 | 0.02 to 0.95 | | 0.35 |
| 0xf4 | `paint_spread` | f32 | 0 to 1 | fraction | 1 |
| 0xf8 | `paint_gain` | f32 | 0.1 to 4 | | 1 |
| 0xfc | `paint_detail` | f32 | 0 to 2 | | 0.5 |
| 0x100 | `paint_height` | f32 | 0 to 1 | fraction | 0.6 |
| 0x104 | `paint_slant` | f32 | 0 to 1 | fraction | 1 |
| 0x108 | `paint_clear_share` | f32 | 0 to 0.3 | | 0.1 |
| 0x10c | `paint_opaque_share` | f32 | 0 to 0.3 | | 0.05 |
| 0x110 | `paint_grain` | f32 | 0 to 2 | | 0 |
| 0x114 | `painted_clouds` | block of 8 bytes | `shader`: a `shad` tagref | | empty |
| 0x11c | `offset` | f32[2] | any | world units | 0, 0 |

`offset` slides the weather across the ground. The march samples the weather at the point plus `offset` plus the wind's drift (`Params::new`'s `wind`). A drag on the clouds in Studio's picture sets it ([clouds-editor.md](../../../apps/studio/clouds-editor.md)). `read_root` and `sky_tag_store::read_clouds` refuse a root shorter than `SIZE` (0x124), one built before `offset`: the map is built again.

The ranges are `SkyClouds::check`'s; a root that fails it does not go in force. The `wrld` root:

| Offset | Field | Type | Range | Unit | Default |
|---|---|---|---|---|---|
| 0x0 | `kind` | enum32 | `planet`, `ring`, `fixed` | | planet |
| 0x4 | `flags` | flags32 | `ring_shadow`, `own_latitude`, `own_tilt`, `own_day`, `own_day_length`, `own_axis`, `own_ring_width` | | clear |
| 0x8 | `latitude` | f32 | -90 to 90 | degrees | 0 |
| 0xc | `tilt` | f32 | planet 0 to 90, ring -90 to 90 | degrees | 23.44 |
| 0x10 | `day` | f32 | 0 to 366 | days from 1 January | 79 |
| 0x14 | `day_length_hours` | f32 | 0.01 to 10000 | real hours | 24 |
| 0x18 | `axis` | f32 | -360 to 360 | degrees | 0 |
| 0x1c | `ring_width` | f32 | 0 to 1 | width over radius | 0.064 |

A value counts only with its `own_` bit set; with the bit clear the kind's default or the sky tag's sun gives it (`sky_light::world::tag::read_root`). A value set for a kind it does not fit (a latitude on a ring) fails `SkyWorld::check`.

**Live reload.** An edit to either tag on a running game is in force at the next frame, with no restart and no map reload:

```text
Studio edit.set / edit.batch (or any hot tag write)
  -> hot_tags::Editor writes the bytes in guest memory
  -> TagWrite {group, datum, address, size}
  -> game_core::hot_glue::tag_written, its clds / wrld arm
  -> game_core::sky_tag_store::written: reads the root again, checks it
  -> sky_clouds::set + set_painted, or day_cycle::set_world
  -> the next frame draws it
```

A root that fails its check leaves the last good one in force and adds a line to `problems`; `live_edits` counts the edits taken. The `clouds.*` `render.param` overrides stay over the tag's values, so a dial set this session still wins until it is reset. A change to a `content/sky` source reaches the game when the map is next built and loaded.

**Agent methods.** On the game: `render.clouds` reports the layer in force, `source` (`tag`, `level`, `none`), `tag` (the `clds` datum), `painted_listed` (the painted layers' datums), `world` (`tag`, `in_force`), `live_edits`, `problems`, the overrides and the layer as YAML ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)); `render.param` `clouds.<field>` sets an override. On Studio: `edit.set` and `edit.batch` on `clds:sky\clouds` or `wrld:sky\world` write the tag live. `clouds.save` saves the tag into its source, `env.set {cloud_cover, world}` edits the tags. Studio names the groups `clouds` and `world` (`app::kinds::extension_known`).

**In Studio.** The Sky tool's Clouds and What it stands on, a drag on the clouds in the picture, the time bar's cover and `env.set` write the map's tags as tag edits (live on a paired game through the path above) and save the fields changed into the item's `tags/<name>.clds.yaml` or `.wrld.yaml`, each line in place; a map with no item gets its own (**Add clouds**, **Give it its own**, `clouds.save {add}`) ([light-lens.md](../../../apps/studio/light-lens.md), "Clouds and the world as tags").

The fields in words:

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
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees (azimuth from +x towards +y), the sun only when the world has no noted sun |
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
| `keep_painted` | off | whether the sky's painted cloud layers stay low in the sky under the volume; off, they give way to it everywhere |
| `blend_low_deg`, `blend_high_deg` | 15, 30 (4, 10 on Headlong) | degrees of elevation, read with `keep_painted`: the painted layers alone below the first, the volume alone above the second (low below high) |
| `paint_shape` | 0 | the painted mask's weight, 0 (the procedural weather places the cloud) to 1 (the sky's painted cloud layers do), a blend between ([The painted mask](#the-painted-mask)) |
| `paint_mean` | 0.35 | a typical painted cloud's cover, 0.02 to 0.95: low is separate puffs, high (0.85) a veil with few gaps |
| `paint_spread` | 1 | the cover's spread from the mean, 0 to 1: at 1 the plateau runs 0.6 to 1.5 times the mean with the clear and full shares at its ends, at 0 the mean wherever there is cloud |
| `paint_gain` | 1 | the painted value's gain before the cover, 0.1 to 4 |
| `paint_detail` | 0.5 | how much the painting's fine texture carves the cover, 0 to 2 |
| `paint_height` | 0.6 | how much the layer's top follows the blurred painting's cover, 0 (its own top everywhere) to 1 (0.3 of it where the painting is thin) |
| `paint_slant` | 1 | how much the masked density follows the elevation's sine from the map's origin, 0 to 1: at 1 the layer is as see-through at every elevation, at 0 the slab's own depth, denser towards the horizon |
| `paint_clear_share` | 0.1 | the faintest share of the painted cloud that is clear, 0 to 0.3, times `paint_spread` |
| `paint_opaque_share` | 0.05 | the brightest share of the painted cloud that is opaque, 0 to 0.3, times `paint_spread` |
| `paint_grain` | 0 | the painting's full-resolution grain at the composite, 0 (off) to 2: the cloud's opacity times `(m / m_blur)^paint_grain` |

The defaults are the Halo 1 converter's base (`h1_convert::sky_clouds`, which scales the sizes and the density by the level's height); the shipped tags set their own.

The tag's `painted_clouds` block lists the sky model's painted cloud layers it crossfades with, as `shad` references ([The painted clouds](#the-painted-clouds)). The list is the tag's, not the layer's: `SkyClouds` has no field for it, and `sky_clouds::set_painted` holds the datums.

### The painted clouds

A Halo 2 sky model draws its painted clouds in one of two ways, read from the disc's tags (each sky's `mode`, its `shad`s and their `stem`s; `h2 shader <map> <tag>` prints one):

- **A layer of its own**: a part whose shader is a cloud template, `two_alpha_clouds` or `sky_two_alpha_clouds` (a mask times a tiled cloud texture, alpha blended), over the dome's other parts. It gives way to the volumetric layer.
- **In the dome picture**: the dome's own picture has cloud in it. It stays; it cannot be taken out without new art.

While the volumetric layer draws, each sky part whose shader the map's tag lists is not seen, and the volume covers the sky at every elevation. With the tag's `keep_painted` the painted clouds stay low in the sky:

```
 elevation 90° ┐ volume alone: parallax, form, both eyes
     blend_high ┤ ── painted α × (1 - w), volume cover × w, w = smoothstep(sin low, sin high, sin el) ──
     blend_low  ┤ painted layer alone: its far banks, the dome's horizon banks, haze, mountains
             0° ┘
```

A listed part then fades out over the tag's blend band (`blend_low_deg`, `blend_high_deg`) and the volume's cover fades in over it, so the two meet with no seam. Headlong keeps its mist this way. Without the flag the band is one under every direction (`sky_clouds::NOWHERE`), so the same draw has no share anywhere. `native_objects_glue/sky.rs` (`faded_parts`) marks such a part's draws with the band (`PlannedDraw::sky_fade`, `sky_clouds::fade_band_now`) where it records the sky's draws, and notes whether any part faded this frame (`sky_clouds::note_fading`), which the march reads for the volume's side (`sky_clouds::fading`, `Params::blend`: only with `keep_painted`). A marked draw takes its program's sky fade variant (`object_program::sky_fade_module`: the pixel shader translated again with `PixelOptions::sky_fade`), whose output alpha is scaled by `xps_sky_fade` of the fragment's elevation (`1 - smoothstep(sin low, sin high, sin el)`, `sky_clouds::painted_share`). The elevation comes from the view's own rays: at the encode, `shaders::psh::sky_fade_rows` inverts the view's clip rows x, y and w over directions (`c[0..4]`) and its window (`c[10..12]`, guest pixels over host) into the program's `bump_mat` rows, which a cloud template never reads (a pixel shader that reads them is refused its variant, logged, and draws nothing while the layers crossfade). Each eye takes its own rows, so a fading draw is left out of a multiview pass (`stereo_ready`).

That holds when the last frame drew the layer (the Clouds row On and a layer in force; the frame graph notes it, `sky_clouds::note_drawn`) and the `clouds.crossfade` toggle is on (the default). A tag whose list names no part of this map's sky (Terminal, whose tag lists none) fades nothing and the volume covers every elevation. The sky cube and the live probe replay the same draws through their own face rays, so the clouds are lit by the sky as it is drawn behind them. `render.toggle clouds.crossfade` off draws both whole, for an A/B ([agent-api-edit.md](../../../extensions/agent/agent-api-edit.md#cloud-toggles)); `render.clouds` reports the list, whether its layers are hidden or crossfade, and over which band. A painted cloud the tag does not list, or one painted into a dome picture, stays behind the volume. Tests: `the_document_has_no_painted_list`, `a_source_reads_its_fields_flags_and_painted_layers` (`sky_clouds::tag`), `a_painted_layer_fades_only_under_the_volumetric_layer_with_the_toggle_on` (`sky-clouds`), `a_painted_cloud_part_fades_and_the_others_draw_whole` (`sky.rs`), `the_sky_fade_rows_rebuild_the_views_rays` (`shaders`), `the_sky_fade_variant_keeps_the_vertex_half_and_fades_the_alpha` (`object_program.rs`), `each_open_map_lists_the_painted_clouds_it_replaces` (`game_render::sky_tags`).

| Map | Sky's painted clouds (shader: what the mask shows) | Dome | Tag's list |
|---|---|---|---|
| Coagulation, Beaver Creek | `coag_cloudcover` (`two_alpha_clouds`): soft flat clumps over about a quarter of the sky (mean alpha 0.25), white shaded blue-grey, a fine tile eight times over | blue starfield (`coag_stars`), no cloud | `coag_cloudcover` |
| Zanzibar, Dune | `clouds_low` (`sky_two_alpha_clouds`): a soft disc of warm cream cloud overhead (mean alpha 0.19) | cumulus ring painted round the horizon (`sky_dome`) | `clouds_low` |
| Headlong | `nm_clouds_low`: a broad amber patch overhead (0.25); `ec_misty`: a mist band on the horizon (0.18) | dusk panorama with cloud in it (`nm_sky_dome_color`) | both |
| Burial Mounds | `moon_clouds` (`sky_two_alpha_clouds`): a sparse dusky orange patch overhead (0.11) | sunset cloud panorama (`sky_dome` times `sky_dome_color`) | `moon_clouds` |
| Containment | `sky_shq_stormcloud_noon` (`two_alpha_clouds`): one soft grey storm patch (0.12) | clear blue gradient (`sky_shq_noon`) | `sky_shq_stormcloud_noon` |
| Ascension | `ascension_cloudcover` (`two_alpha_clouds`): an overcast grey cover (mean alpha 0.89) that is the sky's colour | dark starfield (`ascension_stars`) | none: without it the sky is near black |
| Delta Tap | none of its own: `sanc_sky` and `overhead` are dome pictures with the clouds painted in | cloud panorama | no `clds` tag: the painted sky alone |

### The painted mask

Halo's painted cloud layer is a mask times a tile: the mask, once over the dome, says where the cloud is; the tile, repeated across it, is the cloud's pattern. With the tag's `paint_shape` the volumetric layer is built the same way: the sky's painted cloud layers are its mask and the shape noise is its tile. The painting places the cloud where the painted sky has it; the layer's depth, pattern, density and light stay the layer's own.

```
 paint cube (one face a frame)                    march, at a point w in the slab
 ┌───────────────────────────────────┐            ┌───────────────────────────────────────────────┐
 │ sky stages replayed into 6 × 512²  │            │ dir = w / |w|   (from the map's origin)        │
 │ under paint_scope: only the draws  │   cube     │ m, m_blur = luma(cube(dir)), 2 levels down     │
 │ with a fade band (the tag's       │──────────▶ │ r = gain · (m + detail·(m − m_blur)) / typical │
 │ painted layers), whole, over black │            │ cover = curve(rank(r)): clear share → 0,       │
 │ = mask × scrolled tile × alpha     │  numbers,  │     median → paint_mean, full share → 0.985    │
 │ mips; typical m; 32-bin histogram  │  histogram │ weather: cover in place of the broad field,    │
 │ of m / typical (cumulative shares) │──────────▶ │   no towers; top by cover(m_blur); σ by slant  │
 └───────────────────────────────────┘            │ then the shape, the detail, the light as ever  │
                                                  └───────────────────────────────────────────────┘
```

#### The painted shape

| Step | How | Code |
|---|---|---|
| Capture | `Walk::paint_cube` replays the view's sky stages into a cube of 512² faces through the probe's face cameras, as the sky cube does, cleared to black, under `clouds::paint_scope`: the sky's objects stage then draws only its draws with a fade band (the parts the tag's `painted_clouds` lists, `PlannedDraw::sky_fade`), each with the band `PAINT_BAND` (past the zenith, so whole at every elevation), and no other sky stage draws. A texel holds what the painting adds to the sky there: the mask times the tile, times its alpha, at the tile's scroll that frame. All six faces on the first frame and a cut, then one a frame in turn with its levels. The level groups and the numbers' group are made with the cube (`Mips::kept_groups`), so a frame's redraw makes nothing | `Walk::paint_cube`, `Walk::cube_faces`, `ObjectsPass::mirrored_packets`, `PaintCube::due`, `PaintCube::finish` |
| Numbers | one workgroup reads 4096 directions over the sky above 0.2 of elevation sine (`PAINT_DIRS`, `PAINT_LOW`) at level 2 (128² a face): the mean painted value (luma) over the directions that hold cloud (over 0.02, `PAINT_CLOUDY`), their share, the peak, and whether any does; then the same directions at level 0 (`PAINT_HIST_LEVEL`) binned by value over that mean into 32 bins over 0 to 3 (`PAINT_BINS`, `PAINT_BIN_TOP`) with workgroup atomics, written as cumulative shares (`PaintStats.cdf`; 144 bytes in all) | `cs_paint_stats`, `light::paint_stats`, `light::paint_cdf` |
| Lookup | a point `w` of the slab reads the cube along `w / |w|`, the direction from the map's origin to the point itself, so the mask stays where the painting is at every elevation. The level is the march's footprint over the cube's texel angle there | `paint_at` |
| Value | `r = max(gain · (m + detail · (m − m_blur)) / typical, 0)`: `m` the texel's luma, `m_blur` the same two levels down (`PAINT_BLUR`), `typical` the numbers' mean: a typical painted cloud is 1 | `light::paint_value` |
| Rank | the value's cumulative share in the histogram, linear within a bin: the share of the painting's cloud fainter than it | `paint_rank`, `light::paint_rank` |
| Cover | by rank `f`: 0 under the clear share `c` (`paint_clear_share` times `spread`); rising over 0.1 of the ranks (`PAINT_EDGE`) to `0.6 · mean`; `mean` at the median; `1.5 · mean` 0.1 short of the full share `o` (`paint_opaque_share` times `spread`); 0.985 over it (`PAINT_PLATEAU_LOW`, `PAINT_PLATEAU_HIGH`, `PAINT_MAX`); none where `r` is at or under 0.01 (`PAINT_CLEAR`). The curve is the same whatever the painting's own histogram | `paint_opacity`, `paint_alpha`, `light::paint_opacity` |
| Weather | by the mask's weight `k` (`paint_shape` times whether the cube holds painted cloud): the layer's cover is `max(towers · (1 − k), mix(field · min(2 · deck, 1), cover, k))`, `field` the procedural weather's broad field: at `k` 1 the painted cover is the coverage and there are no towers. A low cover leaves separate puffs of the shape noise, a high one a sheet with few gaps (`paint_mean`) | `masked_weather`, `light::masked_weather` |
| Top | the layer's own top times `mix(1, mix(0.3, 1, smoothstep(0, 0.6, cover(m_blur))), paint_height)` (`PAINT_LOW_TOP`): a painted bank is deepest in its middle | `paint_top`, `light::paint_top` |
| Slant | the density times `mix(1, max(sin e, 0.05), paint_slant)`, `e` the elevation of `w / |w|` (`PAINT_MIN_SINE`): a ray from the origin crosses `1 / sin e` of the slab, so at 1 the layer is as see-through at every elevation; at 0.5 the far reach thickens towards the horizon without closing | `paint_slant`, `light::paint_slant` |
| Grain | with `paint_grain` over 0 the composite scales each full-resolution pixel's cloud opacity by `(m + 0.02) / (m_blur + 0.02)` to the power `paint_grain`, held within 1/4 to 4 (`PAINT_GRAIN_FLOOR`, `PAINT_GRAIN_SPAN`), read along the direction from the origin to the cloud's front. Two cube fetches a pixel with cloud; no shipped tag sets it | `grained` |
| No painting | a cube with no painted cloud (no listed layer drew: `clouds.crossfade` off, the first frames after a load, a sky with none, Terminal under the shared tag) has weight 0: the procedural weather places the cloud | `paint_weight`, `weather_at` |

The march, the shape, the erosion, the light, the crossfade, the haze and the horizon fade are the layer's own, as for any cloud. `the_painted_mask_places_the_sheet`, `the_painted_value_maps_to_mostly_translucent_patches`, `the_slant_holds_the_sheets_opacity_at_every_elevation`, `the_paint_cubes_numbers_find_the_typical_cloud`, `the_paint_cubes_histogram_ranks_the_painting` and `the_paint_scope_draws_the_painted_layers_whole` hold the twins; `the_painted_shape_stands_where_the_painting_has_cloud` and `the_paint_cubes_histogram_is_the_twins` (`clouds_gpu.rs`) hold the GPU's numbers and histogram to them, the clouds to the painting's half of the sky, and the face-a-frame turn.

### The styles by game

Each game paints its clouds its own way, and a map's volumetric layer is its own game's clouds given depth ([the review](../notes/2026-12-12-clouds-review.md) has each game's sources).

| | Halo 1 | Halo 2 | Halo 3 |
|---|---|---|---|
| The game's clouds | one flat card: a mask times a picture of small puffs, six across the dome, alpha blended, unlit | flat cards: a coloured, shaded mask times a faint mottle tile, eight across the dome; soft, low in contrast, a quarter opaque; banks painted into the dome's horizon | cloud meshes at several depths (cumulus, a front-lit bank, a patchy layer, a horizon bank, additive wisps), lit by vertex colours, fogged by a scattering atmosphere |
| Our layer | a thin, soft, half see-through veil, no crisp rims | full clouds of the kind the sky has painted, in the painted layer's place | heaped cumulus bodies in the haze, wisps above |
| Where it is set | `h1_convert::sky_clouds::sheet` (the level's `clouds.yaml`) | `content/sky/tags/*.clds.yaml` | `content/sky/tags/valhalla.clds.yaml`, `content/halo3/levels/<stem>.toml` `[clouds]` |
| `deck`, `cloud_type`, `style` | 1, 0.2, 0.3 | 0.1 to 0.7, 0.3 to 0.55, 0.15 to 0.3 (0.9 on Burial Mounds) | 0.25, 0.6, 0.1 |
| `thickness` over the base's height | 0.12 | 0.7 to 1.6; 0.2 and 0.4 for the high puffs and rags | 0.72 |
| `shape_size` over the base's height | 0.6 | 1.3 to 5; 0.45 for the high puffs | 1.4 |
| `opacity` (the fullest column) | 0.9: a puff has a core | 0, so `density` holds (0.018 to 0.05): solid | 0.95: solid |
| `softness`, `thin` | 0.6, 0.3 | 0.4 to 0.7, 0.4 | 0.45, 0.4 |
| `multi`, `silver`, `powder` | 0.55, 0.55, 0 | 0.7, 0.4, 0 | 0.5, 0.5, 0.3 |
| `bounce`, `ambient_bottom`, `sky_strength` | 0.75, 0.6, 2 | 0.75, 0.6, 2 | 0.6, 0.5, 2 |
| Mask | none: the layer's own noise places it | none: the layer's own weather places it | none: the sky's cloud meshes are not painted layers |
| Second layer | none | cirrus 0.2 to 0.5 | cirrus 0.35 (the hazy wisps) |
| Reach | the defaults scaled to the base | 40000: the haze takes the far bodies | 18 times the base's height: the haze takes the far bodies |

All three take their colour from the sun and the sky alone (`paint` 0, `contrast` 1) and none marches at full size.

#### The Halo 1 sheet

Halo 1's layer is a card with one pattern: the tile's field of small puffs, seen through where the mask or the tile is thin ([sky.md](../../../games/h1/assets/sky.md), "Clouds"). The converted level's layer is a soft, low-contrast veil: a slab a fifth of its base's height deep, all deck, whose shape tile is as wide as that height (a soft patch about 14° overhead, the picture's broad mottling over the dome). A fullest column is half opaque, so the sky and its stars show through; its density rises over the whole patch (`softness` 0.65) and thins where little is kept (`thin` 0.6), and the detail takes little off the rim (`detail` 0.3, `style` 0, `curl` 0.3, `edge` 0.2), so there are no crisp rims or strands. The sun lights it (`multi` 0.55) at a strength that puts a lit rim at the tile's own brightness (`sheet_sun`), its forward lobe and shafts (`silver` 0.65, `shafts` 0.6) make it glow towards the sun, and the horizon lights it from below. The level's judged coverage places it; the mask as its weather map is not built. `the_layer_is_halo_1s_soft_thin_veil` (`h1_convert::sky_clouds`) holds it.

#### The Halo 2 clouds

Halo 2's painted clouds are flat cards a quarter opaque (mean alpha 0.11 to 0.25; [the 12-07 note](../notes/2026-12-07-halo-style-volumetric-clouds.md) has each mask's numbers). A volume that thin has no form to light: it is a grey blur overhead. So each map's layer is the full cloud its card is a picture of, in the card's place: heaps over Coagulation and Zanzibar, long rolls over Headlong, Containment and Delta Halo, torn rags over Burial Mounds, a mackerel sky over Outskirts.

The shape is the layer's own (`paint_shape` 0) and a full column is solid (an optical depth of 4 or more). The light is the sun's in the map's own tint and the sky cube's, so the clouds keep the painted sky's colour; the tones each mask was painted in stay in the tag as the reference. `the_halo_2_items_are_full_clouds_of_their_own_shape` and `each_open_maps_layer_is_its_games` hold the tags to it.

#### The Halo 3 cumulus

Halo 3's sky is built of cloud meshes at several depths, lit by their vertex colours and fogged by the sky's own scattering atmosphere, whose inscatter is also the sky's blue ([objects.md](../../../games/h3/objects.md), "The sky's atmosphere"; Valhalla's: `clouds_cumulus`, `clouds_fore_frontlit`, `clouds_patchy`, `clouds_horizon`, `clouds_hazy_wisps`). Valhalla's layer is that sky's cumulus: separate heaped bodies (`deck` 0.25, `cloud_type` 0.6) in a slab three quarters of the base's height deep, solid at the core (`opacity` 0.95), modelled by the sun (`multi` 0.5, `powder` 0.3: a shaded core and crevices; `silver` 0.5: a lit rim), under a sheet of wisps (the cirrus). Its reach is short (16000 over a base of 900), so the haze takes the far bodies as the atmosphere takes the sky's cloud meshes; the haze's colour is the sky cube's, which holds that atmosphere. The sky's cloud meshes are not painted layers and draw whole beside it. `the_halo_3_item_is_heaped_cumulus_in_the_haze` holds it.

## Tuning live

Every field of the layer is a `render.param` parameter on a running game, `clouds.<field>` (`sky_clouds::FIELDS`: `clouds.coverage`, `clouds.wind.x`, `clouds.sun_tint.r`, `clouds.edge`, `clouds.cirrus`, `clouds.full_res` as 0 or 1). Its default is NaN, the map's tag's value. A set value goes over the loaded layer (`sky_clouds::set_override`) at the next frame and holds across map loads until it is reset (`value: null`); a value the layer would not pass `SkyClouds::check` with is logged and left out. `render.clouds` lists the overrides in force and dumps the layer in force as YAML. The overrides sit over the tag: a live edit of the `clds` tag changes what is under them, and a field with no override shows the tag's new value at the next frame ([The cloud tag](#the-cloud-tag), "Live reload").

A map's script sets or fades the cover with the host builtins `cloud_cover_set` and `cloud_cover_fade` (`native_render::cloud_cover`: the same `clouds.coverage` override, glided on game ticks; [haloscript.md](../../../formats/hs/haloscript.md#host-builtins)).

```sh
h2 agent render.param '{"name":"clouds.coverage","value":0.7}'
h2 agent render.clouds          # in_force, overrides, yaml, sky (cube numbers, sun)
```

Studio's clouds pane ([clouds-editor.md](../../../apps/studio/clouds-editor.md)) edits the map's `clds` tag, saved into the source ([light-lens.md](../../../apps/studio/light-lens.md), "Clouds and the world as tags"); the `render.param` overrides above stay over the tag until reset. Its API is `env.set {cloud_cover}`, `clouds.save {write?, add?}`, and for the overrides `clouds.params` and `clouds.set {name, value}` ([agent-api-workspace.md](../../../apps/studio/agent-api/agent-api-workspace.md)).

## Levels

| Level | Game | Map | Source | Style | Why |
|---|---|---|---|---|---|
| Coagulation, Beaver Creek | Halo 2 | `coagulation`, `beavercreek` | `tags/multiplayer.clds.yaml` | cumulus heaps | in place of `coag_cloudcover`: base 900, 1400 deep, coverage 0.4, white sun 1.0 at 45 degrees; reference tones `[0.59, 0.62, 0.64]`, `[0.76, 0.79, 0.81]`, `[0.88, 0.90, 0.91]` (blue-grey) |
| Terminal | Halo 2 | `triplicate` | `tags/multiplayer.clds.yaml` | cumulus heaps | the same layer; its sky has no painted layer to give way |
| Zanzibar, Dune | Halo 2 | `zanzibar`, `dune` | `tags/zanzibar.clds.yaml` | fair-weather heaps | in place of `clouds_low`: base 1400, 1000 deep, coverage 0.5, warm sun `[1.0, 0.93, 0.82]` 0.95; reference tones `[0.52, 0.51, 0.51]`, `[0.71, 0.68, 0.64]`, `[0.86, 0.82, 0.73]` (cream) |
| Headlong | Halo 2 | `headlong` | `tags/headlong.clds.yaml` | long rolls drawn out along the wind | in place of `nm_clouds_low`, with `ec_misty` kept on the horizon (`keep_painted`, 4 to 10 degrees): base 1000, 900 deep, coverage 0.6, amber sun 0.7 at 15 degrees; reference tones `[0.39, 0.30, 0.25]`, `[0.49, 0.37, 0.29]`, `[0.63, 0.43, 0.27]` (amber) |
| Burial Mounds | Halo 2 | `burial_mounds` | `tags/burial_mounds.clds.yaml` | torn rags | in place of `moon_clouds`: base 1200, 450 deep, coverage 0.45, dusk sun 0.8 at 15 degrees; reference tones `[0.59, 0.42, 0.36]`, `[0.675, 0.495, 0.405]` (between the measured two), `[0.76, 0.57, 0.45]` (brown-orange) |
| Containment | Halo 2 | `containment` | `tags/containment.clds.yaml` | broken rolls, grey beneath | in place of `sky_shq_stormcloud_noon`: base 800, 900 deep, coverage 0.55, noon sun 0.95 at 50 degrees; storm-grey tones estimated (its map is not on the disc image) |
| Delta Halo, Regret, Quarantine Zone, Uprising, `08b_deltacontrol` | Halo 2 | `05a_deltaapproach`, `05b_deltatowers`, `06b_floodzone`, `08a_deltacliffs`, `08b_deltacontrol` | `tags/delta.clds.yaml` | heavy broken rolls | base 900, 700 deep, coverage 0.6, dusk sun 0.75 at 285 degrees and 12 up, cirrus 0.45; the sky's own cloud cards are not listed and draw beside it |
| Outskirts, Metropolis | Halo 2 | `03a_oldmombasa`, `03b_newmombasa` | `tags/earth.clds.yaml` | mackerel sky | small puffs in rows high over the city in a warm late sun: base 2200, 450 deep, coverage 0.65, shape tile 1000, cirrus 0.5, sun 0.85; the sky's own painted layers are not listed and draw behind it |
| Ascension | Halo 2 | `ascension` | `tags/ascension.clds.yaml` | a cloud sea under the map, not a veil | the spire stands above a sea of cloud: deep sunlit tops and broken sheets below it (base -760, top 40), frayed rims, dark gaps; its painted cover (`ascension_cloudcover`) is its sky's colour and stays |
| Valhalla | Halo 3 | `riverworld` | `tags/valhalla.clds.yaml` (the level's `[clouds]` holds the same values) | cumulus | heaped bodies over the valley, base 900, 650 deep, coverage 0.45, the sky's sun (heading 25, elevation 45), reach 16000, wisps at 3200; the sky's cloud meshes draw beside it |
| Blood Gulch | Halo 1 | `bloodgulch` | the store's `clouds.yaml`, converted at import | soft veil | Halo 1's `clouds puffy light`: base 276 (250 over the canyon's top), 55 deep, shape tile 277, judged coverage 0.05, wind along the tile's slide ([sky.md](../../../games/h1/assets/sky.md), "Clouds") |

Delta Tap (Sanctuary) has no `clds` tag: its clouds are in its dome picture. Interiors (Lockout, Midship, Cairo Station) have none; Halo 3's Guardian has none (a forest canopy). Every shipped tag keeps a fine step at or under 0.5 of optical depth (`a_fine_step_keeps_a_full_clouds_depth_under_half`).

### Every level's world and sky light

Each Halo 2 level by its map file's stem, its world (`tags/<name>.wrld.yaml`; kinds in [day-night.md](../lighting/day-night.md)) and its sky light (`light/<name>.light.yaml`, [dynamic-live-gi.md](../lighting/dynamic-live-gi.md), "Sky light"). Maps sharing a sky share an item. `every_level_has_a_world` (`game_render::sky_tags`) holds this table to the package: every level in one `wrld` item.

| Map | Level | World | Sky light |
|---|---|---|---|
| `00a_introduction` | The Heretic (intro) | `fixed` | `enclosed` |
| `01a_tutorial` | The Armory | `fixed` | `enclosed` |
| `01b_spacestation` | Cairo Station | `fixed` | `enclosed` |
| `03a_oldmombasa`, `03b_newmombasa` | Outskirts, Metropolis | `earth` (planet, -4) | `haze` |
| `04a_gasgiant`, `04b_floodlab` | The Arbiter, The Oracle | `fixed` | `alien` |
| `05a_deltaapproach`, `05b_deltatowers` | Delta Halo, Regret | `delta` (ring) | `dusk` |
| `06a_sentinelwalls`, `06b_floodzone` | Sacred Icon, Quarantine Zone | `delta` (ring) | `storm` |
| `07a_highcharity`, `07b_forerunnership` | Gravemind, High Charity | `fixed` | `alien` |
| `08a_deltacliffs` | Uprising | `delta` (ring) | `storm` |
| `08b_deltacontrol` | The Great Journey | `delta` (ring) | `storm` |
| `ascension` | Ascension | `planet` | `clear` |
| `beavercreek`, `coagulation` | Beaver Creek, Coagulation | `delta` (ring) | `clear` |
| `burial_mounds` | Burial Mounds | `planet` | `haze` |
| `colossus` | Colossus | `fixed` | `alien` |
| `cyclotron` | Ivory Tower | `planet` | `clear` |
| `foundation` | Foundation | `planet` | `enclosed` |
| `headlong` | Headlong | `earth` (planet) | `haze` |
| `lockout` | Lockout | `fixed` | `snow` |
| `midship` | Midship | `fixed` | `enclosed` |
| `waterworks` | Waterworks | `planet` | `clear` |
| `zanzibar`, `dune` | Zanzibar, Relic | `zanzibar` (planet, -6.2), `planet` | `clear` |
| `backwash` | Backwash | `delta` (ring) | `storm` |
| `containment` | Containment | `delta` (ring) | `clear` |
| `deltatap` | Sanctuary | `delta` (ring) | `clear` |
| `elongation` | Elongation | `fixed` | `enclosed` |
| `gemini` | Gemini | `fixed` | `alien` |
| `triplicate` | Terminal | `earth` (planet) | `storm` |
| `turf` | Turf | `earth` (planet) | `haze` |
| `warlock` | Warlock | `planet` | `storm` |
| `derelict` | Desolation | `delta` (ring) | `clear` |
| `highplains`, `highplains2` | Tombstone | `planet` | `haze` |

Converted store levels take no package tag item (their image is built without the packages): the import writes `clouds.yaml` and `world.yaml` beside the level's entry ("The cloud tag"). Their `sky-light` items match the map's header name, the bare stem, so Halo 1's `beavercreek` and Halo 3's `zanzibar` take Halo 2's items of the same name.

| Store level | World | Sky light |
|---|---|---|
| Halo 1, open (`bloodgulch`, `sidewinder`, `damnation`, `prisoner`, `wizard`, `hangemhigh`, `beavercreek`, `dangercanyon`, `deathisland`, `gephyrophobia`, `icefields`, `infinity`, `timberland`, `a30`, `a50`, `b30`, `b40`, `c10`, `c40`) | `ring` (Alpha Halo, `h1_convert::sky_world`) | `clear`; `snow` for `sidewinder`, `icefields`, `prisoner`, `b40`; `storm` for `c10` |
| Halo 1, closed (`boardingaction`, `carousel`, `chillout`, `longest`, `putput`, `ratrace`, `a10`, `c20`, `d20`, `d40`) | `fixed` | `enclosed` |
| Halo 3 (`content/halo3/levels/<stem>.toml`) | `[world]`: `riverworld` planet 40, `cyberdyne` planet -3.4, `zanzibar` planet -6.2, `chill`, `shrine` fixed (the Ark), the rest planet at the sky's noon | `clear` (`riverworld`, `guardian`, `cyberdyne`, `deadlock`, `construct`), `haze` (`shrine`, `salvation`), `storm` (`isolation`), `snow` (`chill`, `snowbound`) |

## The preview

`preview_frames` in `tests/clouds_gpu.rs` renders a tag source's review sheet: five views (`horizon`, `level`, `up`, `into-sun`, `away`) from 20 units above the ground at a 70 degree field of view and 2560x1662, over a plausible painted sky in Delta Halo's manner (`painted_sky`: a dusky indigo dome, a warm glow low on the sun's side, painted mountains to about 9 degrees) with a ridge of real ground to about 7 degrees of elevation 3000 units off (in the depth too, so the clouds and the shafts go behind it), each as the sky alone, the clouds and the clouds through Glamour; then eight frames yawing 6 degrees a frame with the wind a second on, through one history. The sky cube is filled from the same painted sky (`fill_sky_cube`), so the clouds take their light, haze and cap from it as in a game without the Dynamic lighting. The sun (and the painted glow round it) is `CLOUDS_PREVIEW_SUN` (the map's own) else the tag's.

```sh
CLOUDS_PREVIEW_OUT=$TMPDIR/clouds CLOUDS_PREVIEW_ITEM=content/sky/tags/delta.clds.yaml \
  cargo xtask test -p native-render -E 'test(preview_frames)' --run-ignored only
```

## Cost

Measured with `air-view` on an M1 Max at 2560x1440 (history 1280x720, 640x360 rays a frame), least of 24 frames ([the note](../notes/2026-12-27-cloud-march-cost.md)); the game's own frame is not timed yet (`profile.gpu`, the stage `clouds`):

| Pass | GPU |
|---|---|
| March: scattered cumulus | 1.4 to 2.1 ms |
| March: a closed deck over the whole view | 1.7 ms |
| March: a shipped Halo 2 layer (Delta Halo's) | 1.7 ms |
| Resolve, shaft source, shafts and composite: 0.04, 0.05, 0.07 and 0.10 | 0.3 ms |
| March with the row at Fast: scattered cumulus, a closed deck | 0.7 to 1.0 ms, 0.9 ms |

The shadow's two passes are not timed.

Fast (`clouds::fast`) marches a history a third of the picture each way in place of a half (`march_scale`), whatever `full_res` says: the same clouds and light, a little softer inside, with a little more grain on a bright rim. It draws a level's mist with fewer cells too ([mist.md](mist.md)). The shadow on the level is the same.

A dense deck ends its rays early (the transmittance floor within a few fine steps); a thin overcast with a low sun takes the most samples. A `full_res` layer costs about four times the march; no shipped tag sets it. A headset draws each eye.

The painted mask (`paint_shape` over 0), estimated, not measured:

| Part | Work | GPU | Memory |
|---|---|---|---|
| Paint cube | one face of the painted layers at 512² a frame (each eye's view its own turn), its nine mip dispatches, one workgroup of 8192 fetches and 32 atomic bins | about 0.1 ms a frame, no six-face spike | 7 MB with its face targets, a 144-byte block; no buffer, view or group after its first frame |
| March | two cube fetches at each weather lookup (the texel and its blurred twin), none where the distance ends the cover; a whole mask with no painting at a point skips the weather fetch | under a tenth over the procedural march's fetches | none added |
| Grain | with `paint_grain` over 0, two cube fetches a full-resolution pixel with cloud | 0.1 to 0.2 ms a 4K eye | none |

The sky cube costs six draws of the sky model at 32² and one compute invocation, once per level. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations, and the mip chains: tens of ms, once). Memory per target set: the noise 11 MB with its mips; at 4K the march, front, shafts and two history textures 62 MB (245 MB with `full_res`).

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the coverage's end with distance, the haze's thinning and the fade below `horizon_fade_deg` hide the edge.
- The layer draws over the whole sky model, its mountain cards included: the haze thins far cloud into the painted sky, and the horizon fade keeps the painted horizon. The painted cloud layers a tag lists give way to it ([The painted clouds](#the-painted-clouds)); cloud painted into a dome picture stays. Drawing the clouds between the sky's dome and its mountain cards is not built (see below).
- A painted layer fades from the frame after the first that draws the volumetric layer: the sky records its draws before the frame graph notes the row, so a frame that turns Clouds On draws the painted layer whole once and the volume at every elevation once.
- The sky fade scales the painted layer's alpha: right for the alpha-blended cloud templates, not for an additive one.
- The painted mask reads the painting along the direction from the world's origin: a player far from the origin sees the mask off the painting's own place by about the angle the distance makes at the layer's height (about 3 degrees at 150 units under a base of 2600). The shadow map reads it the same way. The mask needs the crossfade: with `clouds.crossfade` off no draw has a fade band, the paint cube holds nothing and the procedural weather places the cloud.
- The paint cube redraws one face a frame: a face shows the tile's scroll up to five frames late, and the numbers mix faces drawn up to five frames apart.
- The histogram bins the level-0 painting without the march's `paint_detail` carving, so a value the carving pushes past the painting's own range ranks as clear or as full.
- The sky cube is the sky model alone: the atmosphere's fog screen pass, which fogs the sky on Halo 2 maps, is not in it, so its colours are the unfogged painted sky's.
- The shafts are screen-space: none from a sun off the view, and none from cloud the view does not show.
- The scene's colour is `Rgba8Unorm`: a lit rim stops at white, and the glare past it is Glamour's.

## Not verified

- What the sky model writes into depth on each disc map. The sky draws with depth clamp and, per [retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), writes no depth, so its pixels keep the clear (1.0) and `sky_depth` (0.999) holds; a sky material that writes depth nearer than the far plane would cut the march short (the `sky_draw_*_zw*` counters in `render.scene` show it).
- Each map's terrain and tower heights against its `altitude`; tune it live (`render.param` `clouds.*`).
- The cost of the deeper layer, the larger sample, the shafts and the shadow's two passes: no `profile.gpu` yet.
- The shadow on a level: drawn on a flat ground on the bench alone, not in a game.
- Each tag's style against its retail sky: set from each game's sky data (the styles' tables), not judged on frames.
- That the Dynamic lighting's sun and each tag's sun agree with each map's sky light. Delta Halo's 285 degrees is read off the in-game frames (the warm band at the horizon just left of a 270 degree view, `2026-12-06-j29`), not from its sky tag's lights; `render.clouds`'s `sky.cube.lobe` and `sky.noted` give the cube's and the tag's headings to check it by.
- Ascension's layer (`tags/ascension.clds.yaml`) keeps heaped bodies under the spire, judged on the review sheet only ([the note](../notes/2026-12-06-clouds-decks.md)); it is not one of the styles by game.
- The terracing a dense cloud's steep density shows between fine steps up close (8 units at density 0.06) once the history has settled in motion.
- Whether a map's sky model holds its painted mountain cards as their own regions (`native_objects_glue/sky.rs` draws each region's first permutation as one stage). If they are, the sky stage could split into the dome and the cards and the clouds composite between them; if not, a mask from a sky-only capture (the cube's faces against the clear, or the sky drawn alone into the view's size) could hold the clouds behind the cards. Neither is built.
- The open maps' sun headings: their tags keep 40 degrees; `render.clouds`'s `sky.cube.lobe` gives each sky's glow to aim them by.
- The styles on a running game: Halo 1's sheet, and Halo 3's cumulus are set from each game's data and the CPU twin's numbers, and Halo 2's layers on the bench under a plain sky, none on the game's own frames. The tones are the masks' alone; for a `DXT1` tile (Zanzibar's, Burial Mounds') the painting is the mask times the tile, which the tones leave out. Halo 3's cloud bitmaps and vertex colours are not measured. The captures that judge each are in [the review](../notes/2026-12-12-clouds-review.md).
- The painted mask, the sky's local light and the face-a-frame cube: not built, run or seen. The shaders are not validated and the twins and the GPU tests not run. The risks to look for: a seam between faces drawn frames apart, the mask's edge where the crossfade band ends, and the local light's cube level showing the cube's faces.
- The painted mask on a running game: that the paint cube's replay draws the listed layers alone (the stats' cloudy share against the mask's measured cover, about a quarter on Coagulation), that the face cameras put the painting where the view's sky has it (the crossfade's band should show no seam), and its see-through against the lab sheet's painted sky.
- The sky fade's rows on a split-screen view and a VR eye (each view's own `c[0..4]` and window), and that the band lines up with the volume's on a running game.
- The campaign skies' painted cloud layers under their tags: Outskirts and Metropolis (`clouds_low2`, `clouds_low`, `ec_misty`, `skysmoke`, `nm_clouds_low`), Delta Halo (`stormclouds` and `sky_stormfront` cards on Delta Approach, `dcr_cloudcover` on Uprising, `dcr_cloudcover_b` on 08b, `sky_shq_stormcloud*` on Quarantine Zone). Their tags list none, so both sets draw there.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
