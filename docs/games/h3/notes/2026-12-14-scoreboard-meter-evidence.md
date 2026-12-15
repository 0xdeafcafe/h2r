# Halo 3 scoreboard meter: evidence (2026-12-14)

What [hud.md](../hud.md#the-scoreboard) says Halo 3 draws of an empty score row. The reads come from `disc/h3x/lockout.map` (pixl `rasterizer\shaders\chud_meter_single_color`, `chgd` `ui\chud\scoreboard`, bitmap `scoreboard_meter`) and from `default.xex` in the `h3` Ghidra project. Base: `rush/00c80e1b` at `ccf16bcd75`.

Reproduce: the shader came from a scratch Go port of `h3-map`'s reader and `xenos-ucode`'s disassembler, which was not kept. `hud::unfilled_alpha` and `hud::backing_texels` (`crates/games/h3-convert/src/hud.rs`) carry the numbers, and `hud_tests.rs` (`a_rows_backing_*`) checks them.

## The shader

Its constants are `c24` `chud_color_output_a` (`cA`), `c30` scalars `sa..sd`, `c31` `se, sf`, `c32` `chud_texture_bounds` and `c0` `g_exposure`. It averages four taps; each fetch gives B, G and A.

| Step | Value |
|---|---|
| fill coordinate | `t = (u - c32.x) / (c32.y - c32.x)` |
| unfilled | `sb t > sa` |
| colour, both sides | `cA ((1 - m) cA + m) + (M - 1) cA`, `m = min(2 G, 1)`, `M = max(2 G, 1)` |
| alpha, unfilled | `A (1 - B + B sd)` |
| alpha, filled | `A`, plus a glow `pow(max(0, (sb t - sa + se sb) / (se sb)) B, 16)` added to the colour |
| ending | alpha times `c31.w` and `g_exposure.w`; rgb `sqrt` with `ldr_gamma2` |

## The rows (`ui\chud\scoreboard`)

| Widget | `sa` | `sb` | `sd` | `se` | Colour |
|---|---|---|---|---|---|
| `friendly_score` | `s_b_friendly_score` | `s_b_max_score` | 0.4 | 0.6 | `scoreboard_friendly` |
| `enemy_score` | `s_b_enemy_score` | `s_b_max_score` | 0.5 | 0.25 | `scoreboard_enemy` |

`sd` and `se` are `custom_scalar_b` and `custom_scalar_c`.

## The bitmap (`scoreboard_meter`, 256 x 64 DXT5)

Sequence 0 is a 144 x 31 sprite at the top left. Its top row and left column have B 0 and alpha 1, so they are the frame, which shows at any fill. The inside has B 1, alpha 0.70, and G from 0.68 down to 0.49. The shadow rows below have texel `9b294cff`. Sequence 1 is a 200 x 30 sprite of another look (R and B 0.61, alpha 0.93 down to 0.77).

At score 0, the viewer's row draws the whole sprite in `cA`: the frame at full alpha, and the inside at 0.4 x 0.70 = 0.28 alpha (0.35 for the other row).

## Not found

- **The producer of `game_engine_state.enemy_score_available` and `variant_name_available`.**
  - A scan for `rlwinm`/`ori` bit windows over the chud code (0x82480000..0x824c0000) found no writer.
  - No writer of the per-user row value `+0x1410` was found either. Its record is at `[[r13]+0xdc] + user * 0x2880`; `+0x1400` is the score's width, read at 0x8249c030.
  - Whether one player shows the other row, and when the variant name clears, stay unsettled.
