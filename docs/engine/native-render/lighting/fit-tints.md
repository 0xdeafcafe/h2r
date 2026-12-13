# Source colours in a custom lightmap

Status: Built for Studio maps.
Code: `crates/apps/cmd-live/src/lighting/gi/disc.rs` (`sky_sources`, `placed_lights`), `gi/level_bake.rs` (`solve_level`), `crates/tools/light-bake/src/solve.rs`.
Switch: [Lighting commands](../../../runtime/switches.md).

## How it works

Both [offline commands](gpu-lightmaps.md#who-bakes) use the light sources
in the served map. The lightmap tag supplies the chart layout. Its pixel
colours do not set the strength of a source.

| Source | What the solve uses |
|---|---|
| Sun | The sky light's colour times its power, along its authored direction |
| Sky | The sky's fallback colour times the recipe's `sky_gain` for each direction bin |
| Lamp | The definition's `ligh` colour at the upper intensity bound |
| Glow | The emitting material's own colour with unit gain |

`solve_level` runs the [transport solve](live-gi.md) for each group with
nonzero colour. It scales the result channel by channel and sums it into
the surfels, receivers and probes. The cache stores these values in page
units scaled by the reciprocal of `cache::PAGE_UNIT`.

## Rules and limits

Only Studio's offline tools bake custom levels. A shipped level uses its
own lightmaps, including when a conversion stores those pages in a bundle.

## Related

- [GPU lightmaps](gpu-lightmaps.md)
- [Lighting tiers](lighting-tiers.md)
