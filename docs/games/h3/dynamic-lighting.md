# Halo 3 surfaces in the dynamic light gather

Status: Partly built. Lights' diffuse, their Dynamic shadows, the live sun and retail's first probe ray are built; the gel, the specular arm, PRT and retail's other probe rays are not. The GPU path has not run in game.
Code: `crates/games/h3-render/src/lights.rs` (`of_scene`, `bytes`, `sky_sun`, `Bound`), `lights.wgsl` (`h3_dynamic_lights`, `h3_sun_live`), `lights_core.wgsl` (`h3_light`, `h3_lights_plain`: the part the water reads, see water.md), `atmosphere.wgsl` (`h3_scatter`), `standard.wgsl`, `world.rs` (`WorldLights`, `H3World::lights_write`, the `ShaderFamily::lights_write` the world pass calls), `objects.rs` (`H3Objects::encode`), `probe.rs` (`Probes::at_sphere`), all in `crates/games/h3-render/src/`; `crates/engine/native-render/src/program.rs` (`ProgramSet::has_sun`, `sun_is_sky`), `gpu.rs` (`GpuWorld::sun_frame`, `note_sun`), `glamour.rs` (`sky_sun`), `crates/games/h3-convert/src/lighting.rs` (`sky_sun`, `sky_of`, `sun_of`), `crates/extensions/game-render/src/native_lights_glue/host.rs` (`frame_light_items`). Tests: `h3-render/src/lights_tests.rs`, `h3-render/src/probe.rs`, `h3-convert/src/lighting_tests.rs` (`a_skys_sun_is_its_last_light`, `a_bsps_sky_is_its_default_or_its_one_active_sky`; disc tier `disc_the_levels_bundles_store_the_sun_their_sky_names`).
Switch: `H2_LIGHTING` (the Lighting row), listed in [switches.md](../../runtime/switches.md). Evidence: [notes/2026-12-06-dynamic-lighting-evidence.md](notes/2026-12-06-dynamic-lighting-evidence.md), [notes/2026-12-06-sky-evidence.md](notes/2026-12-06-sky-evidence.md) ("The sky's sun").

Halo 3 levels (Guardian, Valhalla) draw through the native `h3` passes. Those passes take the same lights the Halo 2 content gets: the game's view lights (flashlight, muzzle flashes, light objects), and under Lighting Dynamic the cascaded sun and each light's live shadow ([dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md)). The surface's response to a light is retail Halo 3's `dynamic_light` diffuse. Under every other Lighting value the sun stays the baked one, so the level reads as retail.

## How it works

```mermaid
flowchart LR
  lights[frame_light_items: view lights] -->|of_scene| offer[h3::lights::offer per view]
  offer --> fw[H3World::frame_write: list, not live]
  sun[GpuWorld::sun_frame: cascades, local shadows] --> lw[H3World::lights_write: list, live, slots]
  fw --> g0[group 0 bindings 4..11]
  lw --> g0
  g0 --> world[standard.wgsl: world and objects]
```

| Lighting | What an h3 surface adds |
|---|---|
| Retail, Vibey, relight | the view's lights, `h3_dynamic_lights`, no shadows |
| Dynamic | the same lights shaded by their local shadow maps, and the sun's share of each texel's dominant light shaded by the cascades (`h3_sun_live`) |

1. `frame_light_items` holds the installed `objects::Level` while `of_scene` maps each `frame_scene::Light` to an `h3::lights::Light`. It skips dark lights and logs missing constants or unknown shapes once.
2. `WorldPass::record` sets the view (`h3::lights::set_view`), and the world's `frame_write` writes the list with `live` 0.
3. `GpuWorld::sun_frame`, when the cascades run, appends a second write of the list with `live` 1 and each light's local shadow slot.
4. The object pass (`H3Objects::encode`) writes its own list per record, `live` when `sun_world::cascades_live()` and the part is not the sky.
5. The fragment adds `albedo * diffuse_coefficient * Σ lights` after the fog, divided by the view's exposure (see "Units"). Vertex-colour and halogram parts take no lights; glass's are scaled by its alpha.

Each BSP installation starts with empty light lists. A view’s world and object passes share its list until another offer replaces it. Finishing a gather for an old BSP cannot overwrite the next BSP’s lights.

Imported objects on a level without a Halo 3 BSP read the host’s [object lighting](materials.md#object-lighting) and receive no local light list from a previous level.

### The response (`dynamic_light`)

Retail's per-light pass, diffuse arm (**D**):

```
A = max(c21.x / (d² + c18.w) + c21.z, 0) * (max((l · c19.xyz) c21.y + c21.w, 0)^c20.w + c19.w)
E = c20.rgb * A * max(n · l, 0)
```

`h3_light` and `Light::diffuse` compute it. The surface normal uses `l` pointing towards the light. The posed Halo 2 frustum's `forward` points from the apex towards the far plane, so the cone cosine is `−l · forward`.

The lights are Halo 2 `ligh` records, so the converter has no Halo 3 constants. `Falloff` fits them (**S**):

| Halo 2 light | `c18.w` | `c21.x` | `c21.z` | Cone |
|---|---|---|---|---|
| sphere, radius R | k R² | (1 + k) k R² | −k | none (`c21.y` 0, `c21.w` 1) |
| frustum | as the sphere, R the far corner's distance | | | `c21.y = 1/(1 − e)`, `c21.w = −e/(1 − e)`, exponent 1, e the cosine of the wider half angle |

`k` is `SPHERE_FALLOFF` (1): A is 1 at the centre and 0 at R. The colour is the light's unshadowed colour A with its scale mode undone (`colour_of`); a host light's is its colour times intensity.

### Units

Halo 3's pass multiplies by `g_exposure.x` and writes HDR. The h3 family writes after its own exposure and tone curve, so the lights' sum, which is display-referred like the game's Halo 2 lights, is divided by `h3_camera.x` (the view's exposure) before it is added. A light then has the brightness on a Halo 3 wall it has on a Halo 2 one.

### The sun

A Halo 3 texel folds every light into SH and keeps its dominant light apart: `xps_lightmap_halo3` adds `π · 0.281 · I_dom · max(0, n · d)`, `d` the luminance-weighted `(−L11, −L1-1, L10)`.

The sun is the one the level's sky names, as default.xex takes its real sun (**X**, `0x8216fbf8`): the last `sky_lights` element of the sky object's render model (`scen` → `hlmt` → `mode +0xe8`). The converter (`h3_convert::lighting::sky_sun`) stores it in the bundle's manifest (`sky_sun`: the sky, the unit direction towards the sun, `intensity × solid_angle`) and `lights::sky_sun` reads it.

| Step | Rule |
|---|---|
| The sky (`sky_of`) | the BSP's `default_sky_index` when it names one, else the one `skies` element whose `active_on_bsps` holds the BSP |
| The sun (`sun_of`) | that sky's last sky light, normalised; none for an empty list or a zero direction |

| Level | Sky lights | The sun |
|---|---|---|
| Guardian | 199 dome lights of 4π/199 sr, then one of 5.0e-5 sr, intensity (715, 563, 381) | (0.355, 0.727, 0.588) |
| Valhalla | the same dome, then one of 4.7e-5 sr, intensity (4.98e4, 4.26e4, 3.37e4) | (0.641, 0.299, 0.707), `haze_skydome`'s pitch 45 heading 25 exactly |

The converted `sky ` tag carries the same sun as its one light (`h3_convert::objects::sky_root_with_sun`: yaw and pitch of the unit direction, parameters flags 15, the colour scaled to a brightest channel of 1, power 1; `sky_light_of`), so the no-bake path (`native_render::level_world::sky_sun`, which reads the Halo 2 `sky ` tag's first light with parameters) names it before and without a bundle. A sky whose render model names no sun converts with no light and a named loss.

A bundle with no sky sun (none stored, or imported before it was) gives the level no live sun, no Sun Glare and no sun on the clouds, logged once; the import report names why. `fit_sun` (the top 10% of texels by dominant luminance, their weighted mean direction refined within cosine 0.95) is a check only: the disc test holds it against the stored sun.

Guardian's atmosphere setting `forest_base` (pitch 56, heading 30) overrides the sun for its own inscatter only ([objects.md](objects.md), "The sky's atmosphere"); the lightmaps and default.xex's real sun are the sky light's.

Under Dynamic, per texel:

```
share = smoothstep(0.80, 0.95, d · to_sun)
E_dyn = max(E + π · 0.281 · I_dom · max(0, n · d) · share · (lit · strength − 1), 0)
```

The imported HDR bake supplies the dominant intensity. `strength` uses the live scale times the light's weight (`1 + split.w`). Glamour's boost for translated direct pages (`light.w`) does not scale this intensity. At unit strength and visibility the texel keeps its authored radiance.

`lit` includes the moving casters on every receiver. The SH page and per-vertex SH already include the world's static shadows at the tag sun. As the sun turns, `Day::words` raises the static map's weight (`day_to.w`) from zero to one over the angle that triggers a cascade redraw (`sun_world::REDRAW_ANGLE_DEG`). Object probes and moonlight use both maps at full weight. `ProgramSet::has_sun` counts the sky's sun, so `attach_sun` gives Halo 3 levels the cascades and local shadow maps even without a translated sky arm.

### Day and night

Under the engine's day ([day-night.md](../../engine/native-render/lighting/day-night.md), "Other games") the sky's sun is the tag's: the live sun moves it, the cascades take the sun or the moon. The light list's header carries the day (`h3_render::day::Day::words`: the tag's sun with `w` 1 when live, the true sun now, the sky's mean tint), written live by `lights_write` and by each object draw; a sky's parts take the turn and a tint of 1, since the sky's tint pass dims them.

```
share  = smoothstep(0.80, 0.95, d · from)          from: the tag's sun
d'     = turn(d, from → to_light)                  Rodrigues; d itself at the tag
E_day  = (E − π·0.281·I_dom·max(0, n·d)·share) · tint
       + π·0.281·I_dom·max(0, n·d')·share · lit · strength · colour
```

The atmosphere (`h3_scatter`) turns `c233.xyz` from the tag's sun to the true sun and multiplies `c234.rgb` by the tint. With the day at the tag's sun the turn is the identity and the tint 1: `E_day` is `E_dyn` above.

`colour` comes from the sun block. For a moved sun it uses `SkyTint::light`, the ratio of direct sunlight through the air at the live and authored elevations. This applies to world surfaces and object probes even when no Halo 2 lightmap batch accepts the sky arm. The moon supplies its own colour.

### Object probes

An h3 object is lit by one SH probe ([materials.md](materials.md), "Object lighting"). `Probes::at_sphere` casts retail's first ray (**X**, `0x8215cee8`): from the sphere centre plus `(0, 0, max(R, 0.05))` straight down `10 · max(R, 0.4)`, the first lightmapped BSP hit taken.

Not taken: the extra rays along −up of types 0 and 6 and the 2- and 9-ray variants, objects as hits, the cluster-probe fallback, the temporal cache (`0x8244ec60`) and the floor scale (`0x82170c98`, off by default).

## Interfaces

| Binding (group 0) | Resource | From |
|---|---|---|
| 4 | `H3Lights` storage, `H3_LIGHTS` bytes: a 64-byte header (count, live, the day's three words) and 64 lights; read by the vertex stage too (the atmosphere's day) | `lights::bytes` |
| 5, 6, 7 | sun block, cascades, comparison sampler | `sun_world::registered` or `Fallback` |
| 8, 9, 10, 11 | local lights, faces, map, comparison sampler | `local_shadows::published` or `Fallback` |

`H3World::rebind` rebuilds the world's view groups when those resources change identity (`Bound`'s `PartialEq`).

## Rules and limits

- Not ported: the gel (`p_dynamic_light_gel_xform`), the specular arm, a rectangular frustum (drawn as the circular cone through its wider side).
- PRT ambient (vertex declarations 9, 10, 11): not worth it while the converter carries no PRT streams ([objects.md](objects.md)).
- At most 64 lights a view, nearest the eye first; more are logged once.
- Halo 3 parts cast into the cascades as solid; alpha-tested holes do not.
- A multiview pass draws no h3 parts, so no lights there.
- The Sun Glare and the clouds take the sky's sun on Halo 3 levels under every Lighting value (`GpuWorld::note_sun` notes it as the sky's; `glamour::sky_sun`; the clouds' `source` `sky`).

## Not verified

- Brightness of a light on a Halo 3 wall next to a Halo 2 one; the falloff fit against a retail capture.
- That `frame_light_items` runs on Halo 3 levels and offers the flashlight.
- Valhalla through a day: the turned baked sun against the cascades' shadows, the night's dimmed texels and haze.
- That the bake's brightest dominant lights agree with the sky's sun on both levels (the disc test asserts a cosine above 0.9 and prints it).
- The shadow's look on Guardian and Valhalla under Dynamic.

## Related

- [materials.md](materials.md), [lighting.md](lighting.md), [objects.md](objects.md)
- [dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md), [native-light-gather.md](../../engine/native-render/lighting/native-light-gather.md)
- [notes/2026-12-06-dynamic-lighting-evidence.md](notes/2026-12-06-dynamic-lighting-evidence.md)
