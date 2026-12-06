# Halo 3 surfaces in the dynamic light gather

Status: Partly built. Lights' diffuse, their Dynamic shadows, the live sun and retail's first probe ray are built; the gel, the specular arm, PRT and retail's other probe rays are not. The GPU path has not run in game.
Code: `crates/rewrites/native-render/src/h3/lights.rs` (`of_scene`, `bytes`, `fit_sun`, `Bound`), `h3/lights.wgsl` (`h3_dynamic_lights`, `h3_sun_live`), `h3/standard.wgsl`, `h3/world.rs` (`WorldLights`, `H3World::lights_write`), `h3/objects.rs` (`H3Objects::encode`), `h3/probe.rs` (`Probes::at_sphere`), `program.rs` (`ProgramSet::has_sun`), `gpu.rs` (`GpuWorld::sun_frame`), `crates/extensions/game-render/src/native_lights_glue/host.rs` (`frame_light_items`). Tests: `native-render/src/h3/lights_tests.rs`, `h3/probe.rs`, disc tier `h3convert/src/lighting_tests.rs` (`disc_the_levels_bundles_fit_the_sun_they_were_baked_with`).
Switch: `H2_LIGHTING` (the Lighting row), listed in [switches.md](../../runtime/switches.md). Evidence: [notes/2026-12-06-dynamic-lighting-evidence.md](notes/2026-12-06-dynamic-lighting-evidence.md).

Halo 3 levels (Guardian, Valhalla) draw through the native `h3` passes. Those passes take the same lights the Halo 2 content gets: the game's view lights (flashlight, muzzle flashes, light objects), and under Lighting Dynamic the cascaded sun and each light's live shadow ([dynamic-lighting.md](../../rewrites/native-render/lighting/dynamic-lighting.md)). The surface's response to a light is retail Halo 3's `dynamic_light` diffuse. Under every other Lighting value the sun stays the baked one, so the level reads as retail.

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

1. `frame_light_items` offers the view's lights when a Halo 3 level is loaded: `of_scene` maps each `frame_scene::Light` to an `h3::lights::Light`. A dark light is skipped; one with no constants or an unknown shape is logged once.
2. `WorldPass::record` sets the view (`h3::lights::set_view`), and the world's `frame_write` writes the list with `live` 0.
3. `GpuWorld::sun_frame`, when the cascades run, appends a second write of the list with `live` 1 and each light's local shadow slot.
4. The object pass (`H3Objects::encode`) writes its own list per record, `live` when `sun_world::cascades_live()` and the part is not the sky.
5. The fragment adds `albedo * diffuse_coefficient * Σ lights` after the fog, divided by the view's exposure (see "Units"). Vertex-colour and halogram parts take no lights; glass's are scaled by its alpha.

### The response (`dynamic_light`)

Retail's per-light pass, diffuse arm (**D**):

```
A = max(c21.x / (d² + c18.w) + c21.z, 0) * (max((l · c19.xyz) c21.y + c21.w, 0)^c20.w + c19.w)
E = c20.rgb * A * max(n · l, 0)
```

`h3_light` and `Light::diffuse` compute it. The lights are Halo 2 `ligh` records, so the converter has no Halo 3 constants. `Falloff` fits them (**S**):

| Halo 2 light | `c18.w` | `c21.x` | `c21.z` | Cone |
|---|---|---|---|---|
| sphere, radius R | k R² | (1 + k) k R² | −k | none (`c21.y` 0, `c21.w` 1) |
| frustum | as the sphere, R the far corner's distance | | | `c21.y = 1/(1 − e)`, `c21.w = −e/(1 − e)`, exponent 1, e the cosine of the wider half angle |

`k` is `SPHERE_FALLOFF` (1): A is 1 at the centre and 0 at R. The colour is the light's unshadowed colour A with its scale mode undone (`colour_of`); a host light's is its colour times intensity.

### Units

Halo 3's pass multiplies by `g_exposure.x` and writes HDR. The h3 family writes after its own exposure and tone curve, so the lights' sum, which is display-referred like the game's Halo 2 lights, is divided by `h3_camera.x` (the view's exposure) before it is added. A light then has the brightness on a Halo 3 wall it has on a Halo 2 one.

### The sun

A Halo 3 texel folds every light into SH and keeps its dominant light apart: `xps_lightmap_halo3` adds `π · 0.281 · I_dom · max(0, n · d)`, `d` the luminance-weighted `(−L11, −L1-1, L10)`. The bundle names no sun, so `fit_sun` finds it: the top 10% of texels by dominant luminance, their weighted mean direction, refined within cosine 0.95; it fits only when half that luminance gathers and the direction is above the horizon. With no fit the level has no live sun and logs once.

Under Dynamic, per texel:

```
share = smoothstep(0.80, 0.95, d · to_sun)
E_dyn = max(E + π · 0.281 · I_dom · max(0, n · d) · share · (lit · strength − 1), 0)
```

`lit` is the cascades' lit fraction at the fragment, `strength` the live sun's scale. With `lit · strength` 1 the texel is retail's; in shadow the sun's share of the dominant light goes. `ProgramSet::has_sun` counts the fitted sun, so `attach_sun` gives Halo 3 levels the cascades and local shadow maps.

### Object probes

An h3 object is lit by one SH probe ([materials.md](materials.md), "Object lighting"). `Probes::at_sphere` casts retail's first ray (**X**, `0x8215cee8`): from the sphere centre plus `(0, 0, max(R, 0.05))` straight down `10 · max(R, 0.4)`, the first lightmapped BSP hit taken.

Not taken: the extra rays along −up of types 0 and 6 and the 2- and 9-ray variants, objects as hits, the cluster-probe fallback, the temporal cache (`0x8244ec60`) and the floor scale (`0x82170c98`, off by default).

## Interfaces

| Binding (group 0) | Resource | From |
|---|---|---|
| 4 | `H3Lights` storage, `H3_LIGHTS` bytes, 64 lights | `lights::bytes` |
| 5, 6, 7 | sun block, cascades, comparison sampler | `sun_world::registered` or `Fallback` |
| 8, 9, 10, 11 | local lights, faces, map, comparison sampler | `local_shadows::published` or `Fallback` |

`H3World::rebind` rebuilds the world's view groups when those resources change identity (`Bound`'s `PartialEq`).

## Rules and limits

- Not ported: the gel (`p_dynamic_light_gel_xform`), the specular arm, a rectangular frustum (drawn as the circular cone through its wider side).
- PRT ambient (vertex declarations 9, 10, 11): not worth it while the converter carries no PRT streams ([objects.md](objects.md)).
- At most 64 lights a view, nearest the eye first; more are logged once.
- Halo 3 parts cast into the cascades as solid; alpha-tested holes do not.
- A multiview pass draws no h3 parts, so no lights there.
- Side effect: Sun Glare and Clouds see the fitted sun on Halo 3 levels.

## Not verified

- Brightness of a light on a Halo 3 wall next to a Halo 2 one; the falloff fit against a retail capture.
- That `frame_light_items` runs on Halo 3 levels and offers the flashlight.
- The fitted sun against the sky's (Valhalla's `haze_skydome` sun is about (0.641, 0.299, 0.707)); the disc test prints both.
- The shadow's look on Guardian and Valhalla under Dynamic.

## Related

- [materials.md](materials.md), [lighting.md](lighting.md), [objects.md](objects.md)
- [dynamic-lighting.md](../../rewrites/native-render/lighting/dynamic-lighting.md), [native-light-gather.md](../../rewrites/native-render/lighting/native-light-gather.md)
- [notes/2026-12-06-dynamic-lighting-evidence.md](notes/2026-12-06-dynamic-lighting-evidence.md)
