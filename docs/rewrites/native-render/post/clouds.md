# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the content item and the Graphics row are built and tested on a headless device; they have not run in the game, the cost is an estimate, and Studio has no editor for the item yet.
Code: `crates/rewrites/native-render/src/clouds.rs` (`Clouds::apply`, `Clouds::make_noise`, `Params`, `clock`, `noise`, `light`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::clouds`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`); `crates/platform/frame-types/src/sky_clouds.rs` (`SkyClouds`, `get`, `set`); `crates/extensions/game-render/src/sky_clouds_package.rs` (`install`), `native_first_person_glue.rs` (the call at a map's first frame); `crates/tools/workspace/src/sky_clouds.rs` (the builder); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/`. Tests: `clouds::tests`, `crates/rewrites/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds_package::tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, in the style Horizon Zero Dawn and Frostbite describe: separate cumulus with flat bases and rounded, billowing tops, high above the terrain with clear sky between them. A weather map places the clouds and sets each one's type and height, shape and detail noise volumes build them, Beer-Powder light from the sun with a silver lining lights them, a quarter of the pixels marched and blended with last frame's result, and the scene's depth so terrain and towers stand in front of it.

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
| Noise | the first frame a target set draws clouds | three compute passes: shape 128³, detail 32³, weather 256², `Rgba8Unorm` | `Clouds::make_noise`, `clouds_make.wgsl` |
| March | every frame, half width by half height | each texel's ray through the layer's slab: coarse steps in clear sky, 64 fine steps a span in cloud, at most 128 samples; 5 towards the sun at a step in cloud | `fs_march` |
| Resolve | same size | the march blended with last frame's result reprojected, clamped to the march's 3x3 neighbourhood | `fs_resolve` |
| Composite | full size, scissored to the view | the result upsampled over the scene: `scene * transmittance + light` | `fs_composite`, the blend state |

### The noise

| Texture | Channels | Tile |
|---|---|---|
| Shape | r: Perlin-Worley (four octaves of gradient noise from 4 cells, remapped by Worley octaves from 4 cells); g, b, a: three-octave Worley from 4, 8 and 16 cells | `shape_size` world units |
| Detail | r, g, b: three-octave Worley from 2, 4 and 8 cells | `detail_size` |
| Weather | r: coverage (Worley cells from 8 for distinct clouds, over gradient noise from 4 for regions of more and fewer, stretched to fill 0 to 1); g: cloud type; b: cloud height | `weather_size` |

Every function tiles (lattice cells wrap), so a repeat sampler shows no seam. `clouds_noise.wgsl` holds them once for both modules; `clouds::noise` is its CPU twin, function for function, and `the_gpu_noise_is_the_cpu_noise` holds the GPU's texels to it within 1.5/255.

### The density

At a world point, with `h` its height in the layer (0 base, 1 top; outside the layer there is no cloud):

| Step | Formula | Code |
|---|---|---|
| Coverage | `smoothstep(lo, lo + 0.3, weather.r)`, `lo = 1 - 1.15 · coverage`: 0 below the threshold, so the sky between clouds is clear and about `coverage` of it is cloud | `light::coverage` |
| Type and top | type `cloud_type + (weather.g - 0.5) / 2`; the cloud's top `mix(0.4, 1, type) · mix(0.6, 1, weather.b)` of the layer; `hn = h / top` | `light::cloud_kind`, `light::cloud_top` |
| Profile | full within 4% of the layer above the base (a flat base), then `sqrt(1 - hn²)`: a dome narrowing to nothing at the top | `light::height_gradient` |
| Shape | the shape's r remapped by its Worley octaves, then cut: `remap(base, 1 - k, 1, 0, 1) · k` with `k` the coverage times the profile, so the cut rises towards the top and only the cores reach it (rounded tops) | `light::base_shape`, `light::shape_cloud` |
| Erosion (fine steps only) | the detail's octaves, wispy at the base and billowy above, eat `detail · (1 - c)` off the cloud `c`: the edges go, a dense core keeps its shape | `light::erode` |
| Extinction | the cloud times `density` per world unit | `march` |

`light::cloud` is the CPU twin of `cloud_at`, and `light::column_peak` the densest cloud in a column. At Delta Halo's item about a quarter of the sky is cloud: `deltas_layer_leaves_clear_sky_between_its_clouds` (the CPU's noise) and `deltas_layer_leaves_clear_sky_and_nothing_below_its_base` (the GPU's textures) hold over 30% of the columns of a weather tile clear and none below the base.

The shape tiles every `shape_size` (about four billows a tile); the weather map, a tile of `weather_size` ten times wider, places the clouds across it, so the repeat does not show. The weather map and the shape drift with `wind`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Sun through the cloud | `max(e^-d, 0.7 e^-d/4)`: Beer's law with a floor for multiple scattering | `light::beer_powder` |
| Powder | `1 - e^-2d`, faded out as the view turns to the sun, so thin edges darken only with the sun behind the eye | `light::beer_powder` |
| In-scatter | `(0.05 + c^p) · rise`, `p` from 0.5 low in the cloud to 2 high, `rise` 0.1 at the base to 1 by `hn` 0.14; the sun's light times `mix(0.3, 1, in_scatter)`: a thick cloud's base and thin outer parts are dark, its tops bright | `light::in_scatter` |
| Phase | `4π · mix(HG(0.7), HG(-0.25), 0.5)`: a narrow forward lobe (the silver lining round a cloud in front of the sun) and a broad back one, over isotropic | `light::phase` |
| Ambient | the item's `ambient` at a cloud's top, `ambient_bottom` of it at its base, graded by `hn` | `march` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |

The sun is the Dynamic lighting's direction when the frame noted one (`glamour::sun`), else the item's `sun_azimuth_deg` and `sun_elevation_deg`. Its light is `sun_tint * sun_strength`.

### The march

```
 clear sky: coarse steps (3 fine)     cloud: fine steps (span / 64)
 ──o─────────o─────────o──┐  hit      ┌─o──o──o──o──o──o──o──o──── 6 empty: coarse again
                          └─ back one ┘
```

The ray starts a coarse step times the dither into the slab. A coarse step samples weather and shape only (clear weather costs one fetch); one that finds cloud backs up a coarse step and goes on fine, with the detail and the light; six fine steps without cloud go back to coarse. A ray takes at most 128 samples and ends when the transmittance is under 0.01. The cloud fades into the sky behind it over the far half of `max_distance` (by the front's distance) and below `horizon_fade_deg` of elevation.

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

A `sky-clouds` item is one YAML document of `frame_types::sky_clouds::SkyClouds`, scoped to maps by its `maps`; it adds no tag and changes no map (client scope). `content/sky/package.toml` lists the shipped ones; a map takes the last item whose `maps` name it, and a map no item takes draws no clouds. The game reads the package at a map's first frame (`native_first_person_glue`, `sky_clouds_package::install`) and the renderer reads `sky_clouds::get` every frame. Studio lists the items under **Sky**; an editor and a live edit are not built.

| Field | Default | Unit |
|---|---|---|
| `coverage` | 0.35 | the share of the sky that is cloud, 0 clear to 1 overcast |
| `altitude`, `thickness` | 600, 300 | world units (z up, about 3 m each): the base well above terrain and towers |
| `density` | 0.06 | extinction per world unit |
| `wind` | [2.0, 0.6] | world units a second |
| `detail` | 0.4 | edge erosion, 0 to 1 |
| `cloud_type` | 0.5 | 0 stratus, 0.5 cumulus, 1 cumulonimbus; the weather map varies it 0.25 either way |
| `shape_size`, `detail_size`, `weather_size` | 1200, 100, 12000 | world units a tile |
| `sun_tint`, `sun_strength`, `ambient` | warm white, 1, pale blue | linear colour |
| `ambient_bottom` | 0.4 | the share of `ambient` at a cloud's base, 0 to 1 |
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees, used when the frame has no sun |
| `max_distance` | 8000 | world units; the cloud fades over its far half |
| `horizon_fade_deg` | 5 | degrees of elevation below which the cloud fades into the sky, 0 to 90 |
| `sky_depth` | 0.999 | stored depth that counts as sky |

## Levels

| Level | Map | Item | Why |
|---|---|---|---|
| Ascension | `ascension` | `ascension.clouds.yaml` | the spire stands in the sky: cumulus tops below it (base -220, top -20), coverage 0.5, the best test of depth and parallax |
| Delta Halo, Uprising | `05a_deltaapproach`, `08a_deltacliffs` | `delta.clouds.yaml` | separate billowing cumulus high over the lake, towers and cliffs: base 650, 350 deep, coverage 0.3 |
| Coagulation, Burial Mounds, Zanzibar | `coagulation`, `burial_mounds`, `zanzibar` | `multiplayer.clouds.yaml` | fair-weather cumulus over open terrain: base 600, 300 deep, coverage 0.35 |
| Outskirts | `03a_oldmombasa` | `earth.clouds.yaml` | flatter cumulus over the city in a warm late sun: base 550, 220 deep, type 0.4 |

Also covered: Headlong, Beaver Creek, Relic, Sanctuary, Containment, Terminal, Metropolis, Regret, Quarantine Zone and The Great Journey. Interiors (Lockout, Midship, Cairo Station) have no item.

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is `clouds`, its passes `Clouds march`, `Clouds resolve`, `Clouds composite`), per eye at 3840x2160 on an M1 Max-class GPU:

| Pass | Work | Estimate |
|---|---|---|
| March | 2.07 M rays; about half reach the layer; about 22 coarse samples of 1 or 2 fetches across clear sky, and at a fine step in cloud 3 fetches and 5 light samples of up to 2: at a third of the sky cloud, about 250 fetches a ray that reaches it, 0.26 G fetches | 1.5 to 2.5 ms |
| Resolve | 2.07 M texels, 11 fetches | 0.1 to 0.2 ms |
| Composite | 8.3 M pixels, 3 fetches and a blend | 0.2 to 0.3 ms |
| **Frame** | | **about 2 to 3 ms per eye; 4 to 6 ms a headset frame** |

A whole view of overcast with a low sun takes every ray's 128 samples fine and no early exit: about 1.7 G fetches, 8 to 10 ms per eye. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations: tens of ms, once). Memory per target set: the noise 8.4 MB; at 4K the march, front and two history textures 58 MB.

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the fades over the far half of `max_distance` and below `horizon_fade_deg` hide the edge.
- The sky model's own painted clouds stay; the layer draws over them.

## Not verified

- What the sky model writes into depth on the disc's maps. `sky_depth` (0.999) assumes the sky leaves depth at the clear; a sky drawn nearer would cut the march short.
- The look on any real map, the per-level numbers in `content/sky/` (each map's terrain and tower heights against its `altitude`), and the cost: no game run and no `profile.gpu` yet.
- That the Dynamic lighting's sun and the item's fallback sun agree with each map's sky light.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
