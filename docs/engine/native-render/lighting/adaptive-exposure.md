# Adaptive exposure

Status: Built. Tests written, not yet run on a GPU; the target and bands are first guesses (**S**: a lab run of a day and a night map settles them).
Code: `crates/engine/native-render/src/exposure.rs` (`Law`, `measure`, `Reducer`, `Live`, `apply`, `band`), `exposure_reduce.wgsl`, `frame_graph/exposure.rs` (the measure stage), `crates/platform/sky-light/src/exposure.rs` (`ExposureDoc`), `gpu.rs` (`sun_frame`). Tests: `exposure.rs` and `exposure.rs` (sky-light) `mod tests`, `crates/games/h3-render/tests/h3_exposure.rs`.
Switch: none (the Lighting row's `dynamic`; [switches](../../../runtime/switches.md)).

Under Lighting Dynamic the live light's exposure follows the frame's brightness, in every game. Halo 3 keeps its own retail law; the other games use the same machinery with a narrow band.

```text
frame (after the last stage, before the HUD)
  -> reduce (GPU, grid 18 x 10 of mean luminance, game's decode)
  -> read back 1-3 frames late -> measure (log2, weighted)
  -> Law.step: stops toward  previous + target - measure, inside the band
  -> Dynamic: x gain 2^stops on the live light's exposure   (gpu.rs sun_frame)
```

## One module, a seam for each game

| Piece | Engine (`native_render::exposure`) | A game gives |
|---|---|---|
| Law | `Law`, `Settings`, `Feedback`, `clamp_stops` | `Constants { ring, ticks_per_second, ramp }` |
| Measure | `measure(grid, weights, w, h, blend, epsilon)` | its epsilon, blend and weight map |
| Reduction | `Reducer`, `reduce_source(decode)`, `Live` | the WGSL `decode(v) -> vec3` of its frame texel |
| Stage | `frame_graph::exposure::Measure`, planned from [`install`] | nothing: it measures whatever `Live` is installed |
| Clock | `Clock::ticks` | its ticks a second |

Halo 3 supplies RING, RAMP, `GLOBALS_FEEDBACK`, its epsilon and `exposure_decode.wgsl` (`h3_render::exposure`, [Halo 3 exposure](../../../games/h3/materials.md)); its tests (`h3_exposure.rs`) pass unchanged. The engine stage plans only while a `Live` is installed, so Retail runs no stage.

## Dynamic's band

By day the stops stay within `day_min..day_max` (half a stop either way). The band widens smoothly toward `night_min..night_max` with the night factor, and its top widens with a deep interior.

| Input | Source | Effect |
|---|---|---|
| `night` 0..1 | `night_of_sun(to_sun[2])`: 0 above sun elevation sine 0.1, 1 below -0.1 | both ends lerp day to night |
| deep interior | the stops the frame wants past `day_max` (`previous + target - measure`) | the top lerps to `night_max` as the want runs from `INTERIOR_ONSET` (1) to 3 stops past |

0 stops is the retail-matched Dynamic light; the gain multiplies `live_bounce::exposure()`'s exposure, so the dials (`gi.exposure`) still set the centre. `night` comes from the live sun's elevation until `day_cycle` carries a night factor of its own (**S**: swap `night_of_sun` for it).

## Settings

One `ExposureDoc` per map, the `"exposure"` object of `<data root>/environment/<map>.json` (`sky_light::environment::EnvDoc::exposure`). The map load puts it in force (`level_light::sky_light_package::start_environment`).

| Field | Unit | Range | Default |
|---|---|---|---|
| `target` | log2 mean luminance of the frame | -8 to 0 | -2 |
| `day_min`, `day_max` | stops | within +-6, min <= max | -0.5, 0.5 |
| `night_min`, `night_max` | stops | within +-6, hold the day's band | -1, 3 |
| `rate` | share of the way to the target a tick (30 a second) moves | 0.001 to 0.2 | 0.02 |

| Call | Does |
|---|---|
| `native_render::exposure::settings() -> ExposureDoc` | the settings in force |
| `native_render::exposure::set_settings(ExposureDoc) -> Result<(), String>` | checks and puts them in force; the next frame steps inside them |

## Not verified

- The target and the night band against retail-matched pictures of a day map, a night map and a deep interior.
- The measure of a Halo 1 or Halo 2 frame decodes display values as gamma 2 (`ADAPTIVE_DECODE`).
- HDR light past the display's 1 measures as 1.
