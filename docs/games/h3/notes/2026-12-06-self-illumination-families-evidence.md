# Self-illumination options and the custom shader: retail evidence (2026-12-06)

What `plasma`, `3_channel_self_illum`, `multilayer_additive` and `rmcs`'s `alpha_test=multiply_map` draw, read from `disc/halo3.iso` (the render method definitions, their options' parameters, and the compiled Xenos microcode of each set's entry points) for chill, construct, deadlock, isolation, salvation and snowbound. Design: [materials.md](../materials.md), "Self-illumination options" and "The custom shader".

Reproduce (read only): `python3 -I scripts/h3-render-method-dump.py disc/halo3.iso <map> [name-substring] [--level] [--ucode]`. `H3_EP=1,3,5` picks the entry points (albedo, static_per_pixel, static_sh), `H3_ALLSCALAR=1` lists every scalar parameter. The script ports `crates/formats/xenos-ucode`'s disassembler.

## What the maps use

| Map | Level materials |
|---|---|
| chill | 5 `plasma` |
| isolation | 3 `plasma` |
| salvation | 1 `plasma`; 2 `rmhg` `multilayer_additive` (`edge_fade=none`) |
| snowbound | 4: 2 `3_channel_self_illum`, 2 `plasma` |
| construct | 1 `rmhg` `multilayer_additive` |
| deadlock | 2 `rmcs` (`alpha_test=multiply_map`) |

## Parameters (the rmop of each option)

| Option | Parameters |
|---|---|
| `plasma` | maps `noise_map_a`, `noise_map_b`, `alpha_mask_map`; colours `color_medium`, `color_wide`, `color_sharp`; scalars `thinness_medium`, `thinness_wide`, `thinness_sharp`, intensity |
| `3_channel_self_illum` | map `self_illum_map`; colours `channel_a`, `channel_b`, `channel_c`; intensity |
| `multilayer_additive` | map `self_illum_map`; `self_illum_color`, intensity, `layer_depth`, `layer_contrast`, `layers_of_4`, `texcoord_aspect_ratio`, `depth_darken` |
| `alpha_test=multiply_map` | `alpha_test_map`, `multiply_map` and their transforms |

## Pixel maths (static_per_pixel, entry point 3, microcode read)

- Plasma: both noise maps fetched at their transforms, `d = 1 - |a.r - b.r|`, three `exp2(t log2 d)` powers, the bands' colours (rgb times alpha) weighted by the differences `P_wide - P_medium`, `P_sharp`, `P_medium - P_sharp`, times the alpha mask's alpha, the intensity and `g_alt_exposure.x`, added to the lit colour before the fog interpolators.
- Three-channel: one fetch; `r`, `g`, `b` weigh `channel_a`, `channel_b`, `channel_c` (rgb times alpha), times the intensity and `g_alt_exposure.x`.
- Multilayer: a loop of `4 * layers_of_4` fetches, each offset by a step of `layer_depth` along the view vector's tangent and binormal parts (the tangent part scaled by `texcoord_aspect_ratio`), weight `depth_darken^k`, averaged, then `layer_contrast` as the power.
- rmcs: `alpha_test=multiply_map` discards on `alpha_test_map.a * multiply_map.a`, the one pixel-shader difference from `rmsh`; every other category shares `rmsh`'s picks.

## Not settled by retail data

- The halogram's tangent and binormal interpolators (`r2` binormal, `r3` tangent, `r1` normal; the view vector is to the eye) are inferred from how the albedo shader composes its bump normal. The halogram vertex shader was not read.
- Animated parameters: the noise scrolling, the intensity and the time-driven colour functions are drawn (materials.md, "Animated parameters", "Colour functions"); a colour function of an object function, or of a type not read, is drawn at its first value (`COLOUR_LOSS_INPUT`, `COLOUR_LOSS_KIND`).
- A plasma with `albedo=two_detail_overlay` or `three_detail_blend` is refused, since the alpha mask map and the third map share a slot; none of the six maps has one.
- Nothing here was compiled or run: the unit tests (`h3_convert::shader_tests`, `native-render` `h3::reference`, `tests/h3_world.rs`) and the disc test `disc_the_self_illumination_families_and_the_custom_shaders_draw_natively` are written and unrun; no map was imported.
