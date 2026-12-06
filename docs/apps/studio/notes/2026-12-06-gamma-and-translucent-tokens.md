# Gamma and translucent tokens (2026-12-06)

Measured on the review-1 captures (`shots/all/`, branch `rush/befb2d88` @ `60afc91630`),
read back from the PNGs of `survey2.sh`.

| Authored | Rendered before | Cause |
| --- | --- | --- |
| `SELECT` white a 0.07 over `PANEL` -> 46,47,50 | 79,80,81 | linear-light blend |
| `ACCENT_SOFT` a 0.14 -> 61,52,50 | 105,78,63 | linear-light blend |
| `PANEL` 30,31,35 | 24,25,30 | `GammaMode::Auto` decodes with a 2.2 power, the target encodes with the sRGB curve |

The surface is `*UnormSrgb`: Dear ImGui's colours are decoded in the shader and the
GPU blends in linear light, so a translucent token lands about three times heavier
than authored. Studio's tokens are opaque, pre-mixed over the surface they sit on
(`theme.rs`, test `fills_are_opaque_but_the_scrims`); only `SCRIM` and
`ModalWindowDimBg` are translucent. The renderer runs `GammaMode::Srgb` (the exact
sRGB curve) on an sRGB target (`main.rs`, `headless.rs`, `web/run.rs`) and
`theme::clear_colour` decodes with the same curve. Recheck the `PANEL` read-back
after the change: it should be 30,31,35.
