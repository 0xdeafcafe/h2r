# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the content item and the Graphics row are built and tested on a headless device; they have not run in the game, the cost is an estimate, and Studio has no editor for the item yet.
Code: `crates/rewrites/native-render/src/clouds.rs` (`Clouds::apply`, `Clouds::make_noise`, `Params`, `clock`, `noise`, `light`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::clouds`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`); `crates/platform/frame-types/src/sky_clouds.rs` (`SkyClouds`, `get`, `set`); `crates/extensions/game-render/src/sky_clouds_package.rs` (`load`, `install`, `ensure`, `state`), `crates/extensions/game-core/src/sandbox.rs` (`level_clouds`), `crates/tools/h1convert/src/sky_clouds.rs` (a converted level's layer), `native_world_glue.rs` (`load_bsp`, the call at a map's first BSP); `crates/tools/workspace/src/sky_clouds.rs` (the builder); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/`. Tests: `clouds::tests`, `crates/rewrites/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds_package::tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, in the style Horizon Zero Dawn and Frostbite describe, high above the terrain with clear sky between the clouds. Every cloud is a solid volume: a thick lit mass that shades itself, with a dark underside, a bright sunlit top, a silver lining towards the sun and a glow of multiply scattered light inside, hazing into the sky with distance. Each map's item picks a style for the masses' rims to match its retail sky: cumulus (flat bases, rounded billowing tops) or wispy (rims frayed into strands drawn out along the wind), or a blend. A weather map places the clouds and sets each one's type and height, shape and detail noise volumes build them, the sun's light marched through them in three scattering octaves (Hillaire's and Nubis's approximation) with a powder term and the sky's light from above lights them, a quarter of the pixels marched and blended with last frame's result, and the scene's depth so terrain and towers stand in front of it.

It is an experiment: the Graphics row Clouds (`graphics.clouds`, Off or On) defaults to Off and both presets write Off. A map draws clouds only when its content names a `sky-clouds` item for it. The rule: a cloud reads the same in both eyes of a headset.

## Where it runs

```
 game view ops ──▶ [clouds] ──▶ [Edge] ──▶ [Glamour] ──▶ HUD, UI
                   per game view, after its last op
```

After each game view's last op and its graph stages (`walk_with`, `cloud_views`), before Edge anti-aliasing and Glamour, so Edge smooths the clouds against the towers and Glamour blooms their lit tops. It reads the scene's depth and writes the scene's colour; it is not a stage of the sky pass, which draws the sky model, and it adds no second sky pipeline. The stage is named `clouds` in `profile.gpu`.

## How it works

| Step | When | What | Code |
|---|---|---|---|
| Noise | the first frame a target set draws clouds | three compute passes: shape 128³, detail 64³, weather 256², `Rgba8Unorm` | `Clouds::make_noise`, `clouds_make.wgsl` |
| March | every frame, half width by half height (full size with `full_res`) | each texel's ray through the layer's slab: coarse steps in clear sky, fine steps in cloud (64 a span, no longer than a twelfth of the layer's thickness, `FINE_STEPS_ACROSS`), at most 160 samples; 6 towards the sun at a step in cloud | `fs_march` |
| Resolve | same size | the march blended with last frame's result reprojected, clamped to the march's 3x3 neighbourhood | `fs_resolve` |
| Composite | full size, scissored to the view | the result upsampled over the scene: `scene * transmittance + light` | `fs_composite`, the blend state |

### The noise

| Texture | Channels | Tile |
|---|---|---|
| Shape | r: Perlin-Worley (four octaves of gradient noise from 4 cells, remapped by Worley octaves from 4 cells); g, b, a: three-octave Worley from 4, 8 and 16 cells | `shape_size` world units |
| Detail | r, g, b: three-octave Worley from 2, 4 and 8 cells; a: the fibres, Worley from 16 and 32 cells | `detail_size` |
| Weather | r: coverage (Worley cells from 12 for distinct clouds, over gradient noise from 4 for regions of more and fewer, stretched to fill 0 to 1); g: cloud type; b: cloud height | `weather_size` |

Every function tiles (lattice cells wrap), so a repeat sampler shows no seam. `clouds_noise.wgsl` holds them once for both modules; `clouds::noise` is its CPU twin, function for function, and `the_gpu_noise_is_the_cpu_noise` holds the GPU's texels to it within 1.5/255.

### The density

At a world point, with `h` its height in the layer (0 base, 1 top; outside the layer there is no cloud):

| Step | Formula | Code |
|---|---|---|
| Coverage | `smoothstep(lo, lo + 0.3, weather.r)`, `lo = 1 - 1.15 · coverage`: 0 below the threshold, so the sky between clouds is clear and about `coverage` of it is cloud | `light::coverage` |
| Wind frame | weather, shape and detail are sampled in the wind's frame (along, across), squeezed along the wind by `stretch` (the detail by its square root), so clouds are drawn out along it | `along_wind`, `light::along_wind` |
| Type and top | type `cloud_type + (weather.g - 0.5) / 2`; the cloud's top `mix(0.5, 1, type) · mix(0.7, 1, weather.b)` of the layer; `hn = h / top` | `light::cloud_kind`, `light::cloud_top` |
| Profile | by `style`: cumulus (0) full within 4% of the layer above the base (a flat base), wispy (1) fading in over the lower 40% of its own cloud (a soft base, no cut edge underneath); then `1 - hn²`, narrowing to nothing at the top | `light::height_gradient` |
| Shape | the shape's r remapped by its Worley octaves and stretched from 0.65..0.95 to 0..1, so the Worley billows stand out; then cut: `remap(base, 1 - k, 1, 0, 1) · smoothstep(0, 0.3, k)` with `k` the coverage times the profile, so the cut rises towards the top and only the billows reach it; inside the cut a cloud runs up to 1 at its cores whatever the coverage, so low coverage makes fewer, smaller clouds, each still a solid mass | `light::base_shape`, `light::shape_cloud` |
| Erosion (fine steps only) | the detail, sampled `curl` round the shape's Worley octaves, eats `m · detail · reach` off the cloud `c`, at its edges only (a core of 1 keeps its shape). Cumulus (`style` 0): `m` the billows (r, g, b weighted 0.625, 0.25, 0.125), wispy at the base and billowy above (the billows or their inverse by `hn`), `reach = 1 - c`. Wispy (1): `m` the fibres (a, g, b weighted 0.5, 0.3, 0.2), `reach = sqrt(1 - c)`, so the rim frays further in, into strands; then a wisp's faintest parts (under 0.2) fall away faster, so strands end in a fine edge | `light::erode`, `light::sharpen` |
| Extinction | the cloud times `density` per world unit | `march` |

`light::cloud` is the CPU twin of `cloud_at`, and `light::column` gives a column's densest cloud and optical depth. Both styles' items (Delta Halo's wispy, the multiplayer maps' cumulus) leave over 30% of the columns of a weather tile clear and have no cloud below the base: `both_styles_leave_clear_sky_and_wisps_are_thinner` (the CPU's noise, which also holds the wispy style's mean optical depth under the cumulus one's at one coverage) and `both_styles_leave_clear_sky_and_nothing_below_the_base` (the GPU's textures).

The shape tiles every `shape_size` (about four billows a tile); the weather map, a tile of `weather_size` over ten times wider, places the clouds across it, so the repeat does not show. The weather map and the shape drift with `wind`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Light march | `d`, the optical depth towards the sun at the full extinction: 6 samples of the shape, each half a stride longer than the last, out to 0.9 of the layer's thickness, so a cloud shades its own base and the far side of its billows | `light_depth` |
| Sun through the cloud | `Σ b^i · e^(-a^i·d) · phase(cos, c^i)` over 3 octaves, `a = b = c = 0.5` (`MS_ATTEN`, `MS_CONTRIB`, `MS_ECC`): the first octave is single scattering (Beer's law), the later ones the multiply scattered light, going further, dimmer and more evenly spread, so deep inside a cloud it is dark but never black and a thick cloud glows softly | `light::sun_scatter` |
| Phase | `4π · mix(HG(0.8k), HG(-0.3k), 0.6)`, `k` the octave's eccentricity: a narrow forward lobe (the silver lining and the glow into the sun) and a broad back one that lights the sunlit side, over isotropic | `light::phase_k` |
| Powder | `mix(1, 1 - e^(-2(3c + d)), 0.6 · (1 - cos) / 2)` on the sun's light: a point with little cloud round it has had little light scattered in, so thin rims and the cracks between billows are darker seen away from the sun, and lit towards it | `light::powder_dim` |
| Ambient | the item's `ambient` times `mix(ambient_bottom, 1, hl) · mix(0.55, 1, hn)`: the sky's light from above, dimmer low in the layer (`hl`) and in a cloud's own lower part (`hn`), so undersides are dark | `light::ambient_share` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |
| Exposure | the cloud's light over its cover through `1 - e^(-1.3x)` (`EXPOSURE`), as a display value like the scene's own (`Rgba8Unorm`, no sRGB view): a sunlit top about 0.88, a shadowed base about 0.3, the silver lining saturating to white rather than clipping | `light::tone` |
| Aerial perspective | the colour mixed towards the sky's (`tone(1.5 · ambient)`) by `0.7 · (1 - e^(-dist / (0.35 · max_distance)))` (`HAZE`, `HAZE_REACH`), by the front's distance: far clouds lose contrast and take the sky's colour | `light::haze` |

`the_shader_constants_are_the_twins` holds the shader's lighting constants to `light`'s.

The sun is the Dynamic lighting's direction when the frame noted one (`glamour::sun`), else the item's `sun_azimuth_deg` and `sun_elevation_deg`. Its light is `sun_tint * sun_strength`.

### The march

```
 clear sky: coarse steps (3 fine)     cloud: fine steps (span / 64)
 ──o─────────o─────────o──┐  hit      ┌─o──o──o──o──o──o──o──o──── 6 empty: coarse again
                          └─ back one ┘
```

The ray starts a coarse step times the dither into the slab. A coarse step samples weather and shape only (clear weather costs one fetch); one that finds cloud backs up a coarse step and goes on fine, with the detail and the light; six fine steps without cloud go back to coarse. A ray takes at most 160 samples.

It ends at the transmittance floor (`transmittance_floor`: 0.01 for cumulus up to 0.05 for wisps, and a step never takes it lower). The cloud fades into the sky behind it over the far half of `max_distance` (by the front's distance) and below `horizon_fade_deg` of elevation.

### Depth

A ray's `t` is view depth (`clouds::rays` scales each ray to a unit component along the camera's forward), so it compares with the W-buffer's `depth * far` directly. The march stops at the farthest surface of its 2x2 footprint; a stored depth at or above `sky_depth` is sky and does not stop it. The march also writes the view depth of the cloud's front (transmittance-weighted); the composite hides the cloud where the pixel's own surface stands in front of that front, so a tower's edge is sharp at full resolution.

### Temporal reprojection

The resolve takes the march's cloud point (or, with no cloud, the march's far end) through this eye's last world-to-clip, samples last frame's result there, clamps it to the box of the march's 3x3 neighbourhood and keeps 88% of it (`HISTORY_WEIGHT` 0.12). The march's dither moves by the golden ratio each frame, so the history averages the steps. A new size, a new game view or the first frame resolves from the march alone.

## Both eyes

Each eye of a stereo draw walks the frame on its own targets ([stereo-single-pass.md](../stereo-single-pass.md)), so each has its own `Clouds`, its own history and its own camera. What keeps a cloud the same in both:

| Part | Why it matches |
|---|---|
| The volume | in world space: the eyes see one cloud from 6.4 cm apart |
| The clock and the frame | `clock` keys them by the eye draw (`immersive::walk_eyes`), so the second eye gets the first's wind offset and dither frame |
| The dither | keyed by the ray's world direction in cells of 1/512, not by the pixel: the eyes see a distant point along almost one direction (about 1e-4 radians apart at 200 units) |
| The noise | each target set makes it with the same functions; it is the same bits |

`the_eyes_share_the_dither` and `two_eyes_see_the_same_clouds` (each eye its own `Clouds`, 6.4 cm apart) hold this.

## The content item

A `sky-clouds` item is one YAML document of `frame_types::sky_clouds::SkyClouds`, scoped to maps by its `maps`; it adds no tag and changes no map (client scope). `content/sky/package.toml` lists the shipped ones; a map takes the last item whose `maps` name it, and a map no item takes draws no clouds. The game reads the package from the checkout `h2 play` was built from (`game_core::native_map::checkout_path`; the working directory without one) once per map load, at its first BSP (`native_world_glue`'s `load_bsp`, `sky_clouds_package::ensure`), whatever else the map draws, and the renderer reads `sky_clouds::get` every frame. `render.clouds` on the agent reads the layer in force, its source (`package`, `level`, `none`) and file, and each link to the level's own layer ([agent-api-render.md](../../../extensions/agent/agent-api-render.md#renderclouds)). Studio lists the items under **Sky**; an editor and a live edit are not built.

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
| `stretch` | 1 | how many times longer along the wind than across, 1 to 16 |
| `curl` | 0 | how far the detail curls round the shape, 0 to 1 |
| `full_res` | false | march every pixel, not one in four: sharp strands in a thin layer, about four times the march's cost |
| `shape_size`, `detail_size`, `weather_size` | 700, 70, 12000 | world units a tile |
| `sun_tint`, `sun_strength`, `ambient` | warm white, 1, pale blue | linear colour |
| `ambient_bottom` | 0.4 | the share of `ambient` at a cloud's base, 0 to 1 |
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees, used when the frame has no sun |
| `max_distance` | 8000 | world units; the cloud fades over its far half |
| `horizon_fade_deg` | 5 | degrees of elevation below which the cloud fades into the sky, 0 to 90 |
| `sky_depth` | 0.999 | stored depth that counts as sky |

## Levels

| Level | Map | Item | Style | Why |
|---|---|---|---|---|
| Ascension | `ascension` | `ascension.clouds.yaml` | cumulus | the spire stands above a sea of cloud: billowing tops below it (base -220, top -20), coverage 0.5, the best test of depth and parallax |
| Delta Halo, Uprising | `05a_deltaapproach`, `08a_deltacliffs` | `delta.clouds.yaml` | mostly wispy (0.7) | big stratocumulus and cumulus masses just above the towers and cliffs, white on top with dark undersides, rims frayed into wisps along the wind: base 280, 260 deep, density 0.06, coverage 0.35, stretch 1.8, half size march |
| Coagulation, Burial Mounds, Zanzibar | `coagulation`, `burial_mounds`, `zanzibar` | `multiplayer.clouds.yaml` | cumulus | fair-weather cumulus over open terrain: base 600, 450 deep, coverage 0.35 |
| Outskirts | `03a_oldmombasa` | `earth.clouds.yaml` | mostly wispy (0.8) | hazy streaks over the city in a warm late sun: base 550, 150 deep, stretch 3 |
| Blood Gulch (Halo 1) | `bloodgulch` | the store's `clouds.yaml`, converted at import | cumulus | Halo 1's `clouds puffy light`: coverage 0.266 from its mask, base 276 (250 over the canyon's top), 187.5 deep, wind along the tile's slide ([sky.md](../../../tools/h1/assets/sky.md), "Clouds") |

Also covered: Headlong, Beaver Creek, Relic, Sanctuary, Containment, Terminal, Metropolis, Regret, Quarantine Zone and The Great Journey. Interiors (Lockout, Midship, Cairo Station) have no item.

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is `clouds`, its passes `Clouds march`, `Clouds resolve`, `Clouds composite`), per eye at 3840x2160 on an M1 Max-class GPU:

| Pass | Work | Estimate |
|---|---|---|
| March | 2.07 M rays; about half reach the layer; about 22 coarse samples of 1 or 2 fetches across clear sky, and at a fine step in cloud 3 fetches and 6 light samples of up to 2 (15 fetches, and a few dozen ALU ops for the three octaves): at a third of the sky cloud, about 300 fetches a ray that reaches it, 0.31 G fetches | 2 to 3 ms |
| Resolve | 2.07 M texels, 11 fetches | 0.1 to 0.2 ms |
| Composite | 8.3 M pixels, 3 fetches and a blend | 0.2 to 0.3 ms |
| **Frame** | | **about 2.5 to 3.5 ms per eye; 5 to 7 ms a headset frame** |

A whole view of overcast with a low sun takes every ray's 160 samples fine and no early exit: about 2.5 G fetches, 10 to 13 ms per eye. A `full_res` item costs about four times the march; no shipped item sets it. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations: tens of ms, once). Memory per target set: the noise 9.3 MB; at 4K the march, front and two history textures 58 MB (230 MB with `full_res`).

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the fades over the far half of `max_distance` and below `horizon_fade_deg` hide the edge.
- The sky model's own painted clouds stay; the layer draws over them.

## Not verified

- What the sky model writes into depth on each disc map. The sky draws with depth clamp and, per [retire-d3d-r5.md](../../../graphics/retire-d3d-r5.md), writes no depth, so its pixels keep the clear (1.0) and `sky_depth` (0.999) holds; a sky material that writes depth nearer than the far plane would cut the march short (the `sky_draw_*_zw*` counters in `render.scene` show it).
- The look on any real map, the per-level numbers in `content/sky/` (each map's terrain and tower heights against its `altitude`; no doc gives Delta Halo's tower heights, so its base of 280 is a guess to check), and the cost: no game run and no `profile.gpu` yet.
- The look of the lighting: judge it with the preview (`preview_frames` in `tests/clouds_gpu.rs`: four views over a hazy late-day sky, with the sky alone beside each).
- Each item's style against its retail sky: the styles are judged from the level descriptions above and the owner's word for Delta Halo (wispy), not from the sky tags' bitmaps.
- That the Dynamic lighting's sun and the item's fallback sun agree with each map's sky light.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
