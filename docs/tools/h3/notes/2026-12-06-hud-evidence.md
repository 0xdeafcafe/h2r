# Halo 3 HUD: evidence (2026-12-06)

What [hud.md](../hud.md) rests on, read from retail Guardian (`disc/halo3.iso`, `maps/guardian.map`) through the typed `chdt` and `chgd` definitions, and from Halo 3's `default.xex` in the `h3` Ghidra project (no symbols; addresses as Ghidra loads it). Base: master `55b379bd1a`.

Reproduce: `H3_ISO=$PWD/disc/halo3.iso cargo xtask test --disc -p h3convert -E 'test(disc_the_globals_give_the_view_the_plan_takes) | test(disc_guardians_player_hud_is_laid_out_as_halo_3s) | test(disc_the_assault_rifles_hud_shows_its_stowed_icon_on_the_backpack_pass)'`. The code reads: `scripts/ghidra disasm` on the `h3` project, or the `.text` bytes from the project read as PowerPC.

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
| above 36 (`center2`) | `0x8249c28c` | not placed by this switch |

## The widgets

| Fact | Where seen |
|---|---|
| The tracker's ping is centred at (55, -59) from the bottom left at 720p: collection offset (5, 3) plus widget (50, -62), origin (0, 0) | `sensor_origin` (55, 661) in the 720 high frame |
| A mirror flag draws a second copy flipped across the placement point | `middle_bar_480i` (origin 1.02, offset x 0) and `flahsy` (origin 1.02) would sit left of centre alone; the binocular and scope masks (origin (-1, -1), both flags, `extend_border`) cover one quadrant each |
| Origin is the placement point in the sprite, -1 to 1, y down; beyond 1 is outside it | the tracker (-1, 1) on `bottom_left`, the shield (0, -1) on `top_center`, `corners_480i` (2.73, -1) |
| Grenade highlight widgets gate on `human_gren_selected` / `plasma_gren_selected`; the schematic and the count do not | `ui\chud\spartan` collections 4 and 5 |
| A weapon's `backpack` collection gates on `weapon_armed_state.backpack` | every weapon `chdt` read (`assault_rifle`, `battle_rifle`, `magnum`, `sniper_rifle`) |
| Range labels gate on `hindsight_state.sensor_range_*` | `motion_tracker_10m` .. `_150m` |
