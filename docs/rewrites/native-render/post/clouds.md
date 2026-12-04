# Clouds: a volumetric cloud layer over open skies

Status: Partly built. The passes, the noise, the content item and the Graphics row are built and tested on a headless device; they have not run in the game, the cost is an estimate, and Studio has no editor for the item yet.
Code: `crates/rewrites/native-render/src/clouds.rs` (`Clouds::apply`, `Clouds::make_noise`, `Params`, `clock`, `noise`, `light`), `clouds_noise.wgsl`, `clouds_make.wgsl`, `clouds.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::clouds`), `frame_graph/targets.rs` (`Targets::clouds`), `options.rs` (`Clouds`); `crates/platform/frame-types/src/sky_clouds.rs` (`SkyClouds`, `get`, `set`); `crates/extensions/game-render/src/sky_clouds_package.rs` (`install`), `native_first_person_glue.rs` (the call at a map's first frame); `crates/tools/workspace/src/sky_clouds.rs` (the builder); `crates/extensions/game-core/src/graphics_options.rs` (`CLOUDS`), `content/ui/settings/graphics.yaml`; `content/sky/`. Tests: `clouds::tests`, `crates/rewrites/native-render/tests/clouds_gpu.rs`, `sky_clouds::tests`, `sky_clouds_package::tests`, `options::tests`, `graphics_options::tests`.
Switch: `H2_CLOUDS` (`off`), listed in [switches.md](../../../runtime/switches.md).

Clouds draws a layer of raymarched cloud over the scene's colour, in the style Horizon Zero Dawn and Frostbite describe: a weather map, shape and detail noise volumes, Beer-Powder light from the sun, a quarter of the pixels marched and blended with last frame's result, and the scene's depth so terrain and towers stand in front of it. It is an experiment: the Graphics row Clouds (`graphics.clouds`, Off or On) defaults to Off and both presets write Off. A map draws clouds only when its content names a `sky-clouds` item for it. The rule: a cloud reads the same in both eyes of a headset.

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
| March | every frame, half width by half height | each texel's ray through the layer's slab, 48 steps, 5 towards the sun at a step in cloud | `fs_march` |
| Resolve | same size | the march blended with last frame's result reprojected, clamped to the march's 3x3 neighbourhood | `fs_resolve` |
| Composite | full size, scissored to the view | the result upsampled over the scene: `scene * transmittance + light` | `fs_composite`, the blend state |

### The noise

| Texture | Channels | Tile |
|---|---|---|
| Shape | r: Perlin-Worley (four octaves of gradient noise from 4 cells, remapped by Worley octaves from 4 cells); g, b, a: three-octave Worley from 4, 8 and 16 cells | `shape_size` world units |
| Detail | r, g, b: three-octave Worley from 2, 4 and 8 cells | `detail_size` |
| Weather | r: coverage (gradient and Worley); g: cloud type | `weather_size` |

Every function tiles (lattice cells wrap), so a repeat sampler shows no seam. `clouds_noise.wgsl` holds them once for both modules; `clouds::noise` is its CPU twin, function for function, and `the_gpu_noise_is_the_cpu_noise` holds the GPU's texels to it within 1.5/255.

### The density

At a world point, with `h` its height in the layer (0 base, 1 top):

1. Coverage: the item's `coverage` times `0.6 + 0.8 * weather.r`.
2. Base: the shape's r remapped by its Worley octaves, times the height gradient of the weather's cloud type (stratus, cumulus, cumulonimbus blended).
3. Coverage cut: the base remapped from `1 - coverage` to 1, times the coverage.
4. Erosion (primary steps only): the detail's octaves eat the edge, wispy at the base and billowy above, by `detail`.
5. Extinction: the cloud times `density` per world unit.

The weather map and the shape drift with `wind`; the detail drifts half as fast again.

### The light

| Term | Formula | Code |
|---|---|---|
| Sun through the cloud | `max(e^-d, 0.7 e^-d/4)`: Beer's law with a floor for multiple scattering | `light::beer_powder` |
| Powder | `1 - e^-2d`, faded out as the view turns to the sun, so thin edges darken only with the sun behind the eye | `light::beer_powder` |
| Phase | `4π · mix(HG(0.6), HG(-0.3), 0.3)`: a forward and a back lobe over isotropic | `light::phase` |
| Ambient | the item's `ambient`, half at the base, full at the top | `march` |
| Step | `light += T · S · (1 - e^-σ·dt)`, `T *= e^-σ·dt`: energy-conserving, albedo 1 | `light::step_scatter` |

The sun is the Dynamic lighting's direction when the frame noted one (`glamour::sun`), else the item's `sun_azimuth_deg` and `sun_elevation_deg`. Its light is `sun_tint * sun_strength`. The march ends when the transmittance is under 0.01, and the layer fades over the last third of `max_distance`.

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
| `coverage` | 0.45 | 0 clear to 1 overcast |
| `altitude`, `thickness` | 120, 60 | world units (z up, about 3 m each) |
| `density` | 0.12 | extinction per world unit |
| `wind` | [2.0, 0.6] | world units a second |
| `detail` | 0.35 | erosion, 0 to 1 |
| `shape_size`, `detail_size`, `weather_size` | 160, 28, 2400 | world units a tile |
| `sun_tint`, `sun_strength`, `ambient` | warm white, 1, pale blue | linear colour |
| `sun_azimuth_deg`, `sun_elevation_deg` | 45, 40 | degrees, used when the frame has no sun |
| `max_distance` | 3000 | world units |
| `sky_depth` | 0.999 | stored depth that counts as sky |

## Levels

| Level | Map | Item | Why |
|---|---|---|---|
| Ascension | `ascension` | `ascension.clouds.yaml` | the spire stands in the sky: a broad layer below and around it, the best test of depth and parallax |
| Delta Halo, Uprising | `05a_deltaapproach`, `08a_deltacliffs` | `delta.clouds.yaml` | tall cumulus over open water and cliffs |
| Coagulation, Burial Mounds, Zanzibar | `coagulation`, `burial_mounds`, `zanzibar` | `multiplayer.clouds.yaml` | wide open skies over terrain |
| Outskirts | `03a_oldmombasa` | `earth.clouds.yaml` | a hazy, flat layer over the city |

Also covered: Headlong, Beaver Creek, Relic, Sanctuary, Containment, Terminal, Metropolis, Regret, Quarantine Zone and The Great Journey. Interiors (Lockout, Midship, Cairo Station) have no item.

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is `clouds`, its passes `Clouds march`, `Clouds resolve`, `Clouds composite`), per eye at 3840x2160 on an M1 Max-class GPU:

| Pass | Work | Estimate |
|---|---|---|
| March | 2.07 M rays; about half reach the layer; 48 steps of 2 fetches, and at a step in cloud a detail fetch and 5 light samples of 2 fetches: about 300 fetches a ray that reaches it, 0.3 G fetches | 1.5 to 2.5 ms |
| Resolve | 2.07 M texels, 11 fetches | 0.1 to 0.2 ms |
| Composite | 8.3 M pixels, 3 fetches and a blend | 0.2 to 0.3 ms |
| **Frame** | | **about 2 to 3 ms per eye; 4 to 6 ms a headset frame** |

A whole view of overcast with a low sun reaches every step and no early exit: about 1.3 G fetches, 6 to 8 ms per eye. The noise is made once (about 2 M shape texels of 12 Worley and 4 gradient evaluations: tens of ms, once). Memory per target set: the noise 8.4 MB; at 4K the march, front and two history textures 58 MB.

## Rules and limits

- Render only: nothing reaches the guest, the scene or the simulation, so `render.scene`'s hash does not move with the row.
- The noise is made by the first frame a target set draws clouds, not at map load: the renderer has no load hook for it. Each eye's target set makes its own copy.
- Split screen: the history is one per target set, so views drawn in turn resolve from their own march alone (`Sized::view`).
- The layer is a flat slab in world z, not a sphere: no horizon curvature; the fade over the last third of `max_distance` hides the edge.
- The sky model's own painted clouds stay; the layer draws over them.

## Not verified

- What the sky model writes into depth on the disc's maps. `sky_depth` (0.999) assumes the sky leaves depth at the clear; a sky drawn nearer would cut the march short.
- The look on any real map, the per-level numbers in `content/sky/`, and the cost: no game run and no `profile.gpu` yet.
- That the Dynamic lighting's sun and the item's fallback sun agree with each map's sky light.

## Related

- [glamour.md](glamour.md): the post layer after it, and the sun it borrows.
- [graphics-options.md](graphics-options.md): the Graphics rows.
- [stereo-single-pass.md](../stereo-single-pass.md): the per-eye walk.
- [vibey-lighting-sun.md](../lighting/vibey-lighting-sun.md): the sun's direction in the Vibey and Dynamic modes.
