# Dynamic sun and local-shadow shading cost (2026-12-12)

Measured before: culled world pass 20.7 ms Dynamic vs 7.4 ms Retail (M1 Max, Coagulation). The change below is not yet measured.

## What changed (`crates/formats/shaders/src/psh/wgsl.rs`, `SUN_WGSL`)

| Change | Why | Picture |
|---|---|---|
| Vogel disc taps come from two constant tables (`XPS_SUN_SEARCH_DISC`, `XPS_SUN_FILTER_DISC`) rotated by one cos/sin pair per disc | the lookup ran `sqrt`, `cos`, `sin` per tap: 8 + 12 taps, so 20 sqrt and 40 trig per cascade lookup (twice in a blend band) per pixel; now 4 trig | same taps to float rounding (`tests/sun.rs` checks the tables against `xps_sun_disc`) |
| Receiver-plane normalizes (3 per cascade lookup) run only for a non-zero normal | with `n = 0` the gradient is 0 anyway | identical |

## Already in place (checked, no change)

- Blocker search finds none: returns lit before the filter. All nine taps blocked within the radius: returns 0 before the filter.
- Blend band: the second cascade is read only for `t > 0` (the last tenth of a cascade).
- Local lights: `xps_local_lit` returns before the cube face and the depth read for a point past the light's radius or a light with no faces.

## Not done

- `textureGatherCompare`: the taps are a turned Vogel disc at arbitrary sub-texel offsets, not 2x2 footprints, so a gather does not give the same weights.
- N.L <= 0 skip: the lookup flips the geometric normal to face the sun, and the lightmap arm feeds the lit fraction into `shade`, which other terms read; skipping changes the picture.
- Fully shadowed when every search tap is blocked and the depth is well beyond: the filter can still reach lit texels, so not exact.

## Estimated saving

Trig and sqrt are special-function ops: 60 per pixel become 4. Expect a few percent of the world pass at most; the 9 depth loads and 12 compares dominate and are unchanged. The larger gap to Retail is the texture work, so the next step is fewer taps (adaptive filter count by penumbra width), which changes the picture and needs an owner pick.

## How to measure

`h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'` on Coagulation under Dynamic, before and after this commit, comparing the world pass.

Tests: `cargo xtask test -p shaders -p native-render sun`.
