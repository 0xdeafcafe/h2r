# Halo 3 HUD: evidence (2026-12-06)

What [hud.md](../hud.md) rests on, read from retail Guardian (`disc/halo3.iso`, `maps/guardian.map`) through the typed `chdt` and `chgd` definitions, and from Halo 3's `default.xex` in the `h3` Ghidra project (no symbols; addresses as Ghidra loads it). Base: master `55b379bd1a`.

Reproduce: `H3_ISO=$PWD/disc/halo3.iso cargo xtask test --disc -p h3-convert -E 'test(disc_the_globals_give_the_view_the_plan_takes) | test(disc_guardians_player_hud_is_laid_out_as_halo_3s) | test(disc_the_assault_rifles_hud_shows_its_stowed_icon_on_the_backpack_pass)'`. The code reads: `scripts/ghidra disasm` on the `h3` project, or the `.text` bytes from the project read as PowerPC.

## The views (`ui\chud\globals`, `curvature_infos`)

| View | Virtual frame | `sensor_origin` | `global_safe_frame` |
|---|---|---|---|
| `f_720p_fullscreen` | 1280 x 720 | (55, 661) | 0.87 |
| `f_480p_fullscreen` | 1138 x 640 | (55, 580) | 0 |
| `f_480i_fullscreen` | 920 x 690 (4:3) | (55, 630) | 0 |
| `f_720p_halfscreen` | 1600 x 580 | (55, 520) | 0.87 |

`hud_globals[0]`: `grenade_anchor_offset` 53, `equipment_horizontal_size` 56. Colours of the default HUD (`type` 0): primary background `#031c38`, secondary `#248bff`, highlight `#5da9ff`, crosshair normal `#3795ff`.

The shield, tracker, grenade and weapon panel widgets carry no window state or name every full-screen view, so 720p and 480i draw the same pixel sizes in their own frames. The helmet frame has one widget per view (`corners_720`, `corners_480i`, `center_480i`, `middle_bar_480i`).

## The anchors (`default.xex`)

The function at `0x8249ba68` switches on the anchor type (`cmplwi r29, 36`; jump table at `0x8249bb18`) and writes the anchor point, virtual pixels, y down, origin at the frame's top left. The frame's width and height are the floats at `0x828877a0 +0x88` and `+0x8c`; `0x82022dc0` is 0.5.

| Anchor | Case | Point |
|---|---|---|
| `top_left` | `0x8249bbac` | (0, 0) |
| `top_right` | `0x8249bc24` | (w, 0) |
| `bottom_right` | `0x8249bc44` | (w, h) |
| `bottom_left` | `0x8249bc68` | (0, h) |
| `crosshair` | `0x8249bcec` | the aim point, projected (`bl 0x8218b848`) |
| `top_center` | `0x8249be80` | (w/2, 0) |
| `grenade_human` .. `grenade_fire` | `0x8249bbc0` | (`grenade_anchor_offset` (`hud_globals +0x1e8`) * (k), 0), k = type - 6, one less for the fire grenade when a player byte (`+0x141c`) is set |
| `center` | `0x8249bf2c` | (w/2, h/2) |
| `bottom_center` | `0x8249becc` | (w/2, h) |
| `s_b_friendly` (10), `s_b_friendly_score_offset` (29) | `0x8249bfc0` | (w, h - s * spacing); the offset variant also less the int at HUD state `+0x1400` across |
| `s_b_enemy` (11), `s_b_enemy_score_offset` (30) | `0x8249c030` | (w, h - (1 - s) * spacing), likewise |
| above 36 (`center2`) | `0x8249c28c` | not placed by this switch |

`s` is the float at per-user HUD state `+0x1410` (stride `0x2880`, base `[r13] +0xdc`); its writer is not found. `spacing` is `hud_globals +0x1fc` `scoreboard_spacing_size`, 26 (**V**).

## The scoreboard

| Fact | Where seen |
|---|---|
| Halo 2's multiplayer globals name `ui\hud\scoreboard` at universal `+0x540` | beavercreek `mulg` |
| Halo 2's scoreboard widgets: `player_score` meter inputs 64, 66, special 3, `widget_meter_custom`, show A `0x1` D `0x30`, hide A `0x400`; `other_player_score` inputs 65, 66, special 4, show D `0x130`, hide A `0x400` D `0x200`; `player_arrow` `widget_simple_flash_red`; `bomb_defusal` input 67, show D `0x400`; texts `scoreboard_playerscore`, `scoreboard_otherplayerscore`, `scoreboard_variantname`, `scoreboard_timeleft` (show D `0x40`, hide D `0x80`), `blahblahblah` (flag 8, show D `0x800`), all through `text_flash` | beavercreek `ui\hud\scoreboard` |
| Halo 3's scoreboard is `chgd` `mini_scoreboard_reference`, `ui\chud\scoreboard`: rows on `s_b_friendly` / `s_b_enemy`, meter art `scoreboard_meter`, `meter_single_color` coloured `scoreboard_friendly`, scores at (-140, 4), variant name 50 and time 72 above the bottom right | Guardian, Riverworld |

## The widgets

| Fact | Where seen |
|---|---|
| The tracker's ping is centred at (55, -59) from the bottom left at 720p: collection offset (5, 3) plus widget (50, -62), origin (0, 0) | `sensor_origin` (55, 661) in the 720 high frame |
| A mirror flag draws a second copy flipped across the placement point | `middle_bar_480i` (origin 1.02, offset x 0) and `flahsy` (origin 1.02) would sit left of centre alone; the binocular and scope masks (origin (-1, -1), both flags, `extend_border`) cover one quadrant each |
| Origin is the placement point in the sprite, -1 to 1, y down; beyond 1 is outside it | the tracker (-1, 1) on `bottom_left`, the shield (0, -1) on `top_center`, `corners_480i` (2.73, -1) |
| Grenade highlight widgets gate on `human_gren_selected` / `plasma_gren_selected`; the schematic and the count do not | `ui\chud\spartan` collections 4 and 5 |
| A weapon's `backpack` collection gates on `weapon_armed_state.backpack` | every weapon `chdt` read (`assault_rifle`, `battle_rifle`, `magnum`, `sniper_rifle`) |
| Range labels gate on `hindsight_state.sensor_range_*` | `motion_tracker_10m` .. `_150m` |

## The colours

The `chud_*` pixel shaders of Guardian (`rasterizer\shaders\chud_<type>`, one compiled shader each), disassembled from their Xenos microcode. Constants: `c24`..`c28` `chud_color_output_a`..`e`, `c30` `chud_scalar_output_abcd` (a = x .. d = w), `c31` `chud_scalar_output_ef`, `c0` `g_exposure`; booleans `b7` `chud_cortana_pixel`, `b14` `ldr_gamma2`. Every shader ends: alpha times `g_exposure.w` and, with `ldr_gamma2`, rgb `sqrt(|rgb|)` (both skipped for Cortana). Each but `really_simple` averages four taps at about ±0.2222 of the screen derivatives.

| Shader | Colour before the ending |
|---|---|
| `chud_really_simple`, `chud_simple` | rgb `(G cA + (1 - G) cB)(1 - sa) + B cC + sa cD`, alpha `c31.w A` |
| `chud_meter` | filled where `255 B - sa < 0.5`: `G cA + (1 - G) cB`, alpha `sc A`; else `(1 - sb) cC + sb cD`, alpha `((1 - sb) sd + sb sc) A` |
| `chud_meter_single_color` | `cA` shaded by G (`cA^2` at 0, `cA` at 0.5, `2 cA` at 1); unfilled past `sa / sb` along u (`c32` bounds), alpha `A (1 - B + B sd)` there; a glow at the edge ([2026-12-14](2026-12-14-scoreboard-meter-evidence.md)) |
| `chud_meter_shield` | past `sb`: `(1 - e) cD + e cE`; else `(G cB + (1 - G) cA)(1 - f) + f cC`, `f` ramping from `sa` to `sb` |
| `chud_meter_gradient` | past `sa`: `cD`, alpha `sd A`; else `g^4 cC + G cB + (1 - G) cA` |
| `chud_text_simple` | the glyph's own colour where it has chroma, else `(1 - sb) cA + sb cB` |
| `chud_crosshair` | `cA`; `cB` at `sa >= 1`, `cC` at `sa <= -1`; alpha `c31.w A` |

Not settled: the operand order of `subs`/`subsc` (read as first minus second), `setp_ne`, the fetch constant's channel swizzle, which of `scalar_output_e`/`f` lands in `c31.w`, and whether the HUD draws with `ldr_gamma2` set.

`hud_globals[0]` colours (**V**): primary background `#031c38`, secondary `#248bff`, highlight `#5da9ff`, flash `#f02525`, crosshair normal `#3795ff`, enemy `#f60606`, friendly `#00ff00`.
