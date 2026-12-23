# Sky: vertex colour lighting, the atmosphere and the cloud albedo options

Evidence for [objects.md](../objects.md), "The sky" and "The sky's atmosphere", and [materials.md](../materials.md), "Albedo options and alpha test". Nothing here states what the code does; the design pages do.

## 2026-12-06

Method: `default.xex` in the Ghidra project `h3` ([Halo 3 executable](../../../apps/cli/zword.md), "Halo 3 executable") read through a running bridge with a read-only disassembler; Guardian's and Valhalla's (`riverworld`) tags and shader ucode read from the owner's `halo3.iso` by a Python mirror of `h3-map`'s tag reader and the Xenos disassembler (the lane ran no Rust tests). Checked by `disc_the_skies_carry_their_vertex_colour_and_atmosphere` and `disc_guardian_s_render_models_read_with_their_side_streams` (h3-convert), `atmosphere::tests` and `h3::reference` tests. Commit: the one that adds this note.

### The sky models

| What | Value | Label |
|---|---|---|
| Sky materials, both maps | every one an `rmsh` of `shaders\shader` | V |
| Guardian's | `skydome_dark` (`constant_color` 0.753), `tree_branches`, `treebark_a`, `tree_strip`, `guardian_canopy` (`two_detail_black_point`, `alpha_blend`), `fog_plane` (`parallax=simple`, `alpha_blend`); `shader_flags` all 0 | V |
| Valhalla's `levels\multi\riverworld\sky\sky` | 10 meshes, all but mesh 6 with a declaration 14 stream (mesh flags bit 0) | V |
| Valhalla's materials | `skydome` (`constant_color` (0.0039, 0.0039, 0.063), stars as self-illumination), `clouds_patchy` (`two_detail_black_point`), `clouds_horizon` (`default`), `clouds_cumulus` (`detail_blend`), `clouds_fore_frontlit` (`two_detail_overlay`), `clouds_hazy_wisps` (`two_detail_overlay`, additive), `mountains_snow`, `mountains_terrain` (`three_detail_blend`), `matte_waypoint_reverse`, `sun_halves`, `sun_ring`, `sun_lines`, `sundisk` | V |
| Valhalla's `shader_flags` | skydome, clouds, mountains: bit 1, index 1; matte: index 3; suns: index 0; `sun_ring`: bit 0 | V |
| Structure clusters, both maps | atmosphere index (`+0x19`) -1 in every cluster; atmosphere palette empty | V |

The skydome's own albedo is near black: Valhalla's blue sky is the atmosphere's inscatter.

### The pixel stage

`vertex_color_lighting` (entry point 14) of Valhalla's `skydome` and `clouds_cumulus` and Guardian's `skydome_dark`: `(vertex colour + simple lights) * albedo + self-illumination * g_alt_exposure.x`, then `mad r0.xyz, r0, r6, r7` (o6 extinction, o7 inscatter), then `* g_exposure.x`; no 1/pi, no `diffuse_coefficient`. **E**.

Albedo entry points (pixel `compiled_shaders[0]` of each template), `c255` literals 4.59479 and 21.112095:

| Option | Template | Slots read |
|---|---|---|
| `detail_blend` | `_1_0_0_0_0_0_0_3_0_0` | 8 to 13 |
| `two_detail_overlay` | `_6_0_0_0_0_0_0_3_0_0` | 11 to 17 |
| `two_detail_black_point` | `_9_0_0_0_0_0_0_3_0_0` | 8 to 17 |
| `three_detail_blend` | `_5_1_0_0_0_0_0_0_0_0` | 14 to 24 |

`two_detail_black_point`'s `muls_prev r3.y, r2.w` and `two_detail_overlay`'s `muls_prev oC0.w, r2.w` multiply a previous scalar the disassembly does not show; read as `d1.a` and as `oC1.w`'s product. **S**.

### The atmosphere

Vertex stage: glvs rigid `vertex_color_lighting`, `compiled_shaders[23]`, slots 45 to 85, constants named `v_atmosphere_constant_0..5` (c233 to c238) and `v_atmosphere_constant_extra` (c15). **E**.

| Address | What |
|---|---|
| 0x82164f90 | per frame: each setting's weights; the camera's cluster setting at 0x82165860 |
| 0x821655f0 | accumulates the weighted settings (bit 0 `enable_atmosphere` only) |
| 0x8216c7d8 | the overridden sun: colour by luminance (sRGB/D65 Y), direction `deg * pi / 180` |
| 0x8216ca48 | the seven constants, vertex constants from 0xE9 (233), six; c15 at device `+0x870` |
| 0x82180618 | off: `c234 = (0, 0, 0, -1)` |
| 0x82171968, 0x8244e660 | per draw: `shader_flags` bit 0 off, bit 1 `0x8217bd18(custom_fog_setting_index)` at weight 1 |

`c235.w = 1 + g` (`fadds f13, f13, f9` at 0x8216cc50), `c15 = 2g` (0x8216cc44), `c238.xyz` times `1 - g^2` (`fnmsubs` at 0x8216cb04), `c234.w = max(thickness, 0.1)`. **E**.

Valhalla's `haze_skydome` (setting 1): flags 7, pitch 45, heading 25, colour (0.541, 0.584, 0.965), intensity 5, sea level 0, Rayleigh height 150, Mie height 5, g 0.1, bias 0, thickness 65536, `beta_m` (0.000825, 0.00141, 0.00296), `beta_p` (0.00172, 0.00222, 0.00315). **V**. Its constants: sun direction (0.641, 0.299, 0.707); sun colour (4.49, 4.85, 8.01); `c234.xyz` about (1764, 1336, 1311). At the horizon across the sun (cos 0) the inscatter tends to `c234.rgb (c237.rgb + 1.1^-1.5 c238.rgb)` = (0.69, 0.71, 1.08) before the exposure. **D**.

Guardian's `forest_base` (flags 7) is setting 0: its sky's `shader_flags` are 0, so it draws under the camera's setting, which is setting 0 ("The camera's setting"). **V**, **X**.

### The camera's setting

`0x82165860` (the camera's location: BSP byte, cluster byte): a BSP of -1, or one not loaded, gives none; no `sky_parameters` (scenario `+0x6dc`) gives none; else the cluster's `atmosphere_index` (`+0x19`, clusters at `sbsp +0xb8`, 0xdc bytes): -1 returns setting 0 of the `skya` (`+0x38`, when the count at `+0x34` is above 0); otherwise palette entry `sbsp +0x88 [index] +4` names the setting. **X**.

| Map | Setting 0 | Flags | Sun, colour, intensity | Betas (`beta_m`, `beta_p`), g, sea level, heights, bias, thickness |
|---|---|---|---|---|
| Guardian | `forest_base` | 7 | pitch 56, heading 30; (0.169, 0.780, 0.580); 0.95 | 0.00099, 0.197 (grey); 0.75; -10; Rayleigh 100, Mie 25; -20; 65535 |
| Valhalla | `haze_level` | 3 | pitch 45, heading 25; (0.541, 0.584, 0.965); 4 | (0.000295, 0.000502, 0.001059), (0.00143, 0.00185, 0.00263); 0.2; 0; 150, 6; -15; 65536 |

Every Guardian sky material has `shader_flags` 0, so retail draws the dome, the trees, the canopy and the fog plane under `forest_base`: past about 20 units of bias a far tree fades to its inscatter, green and brightest towards the sun. Retail's level surfaces with `shader_flags` 0 take setting 0 as well. **X**, **V**.

### The sky's sun

Method: `default.xex` disassembled from its `.text` (base `0x82080000`, `.rdata` from `0x82000400`); Guardian's and Valhalla's tags read with a Python mirror of `h3-map`'s cache reader. Checked by `disc_the_levels_bundles_store_the_sun_their_sky_names` (h3-convert).

| Address | What | Label |
|---|---|---|
| 0x8216c9ec..0x8216ca1c | a setting that does not override the sun: the real sun of the BSP's `default_sky_index` (scenario `structure_bsps +0x42`) | X |
| 0x8216fbf8 | the real sun of sky `i`: colour 1 and direction (0, 0, -1) (`.rdata` 0x8203ab18) by default; for a sky in range, scenario `skies[i] +0xc` (the object) → `scen +0x40` (its `hlmt`) → `hlmt +0xc` (its `mode`) → `mode +0xe8` `sky_lights`; the last element's `direction` (+0x0), and `intensity` (+0xc) times `solid_angle` (+0x18) times `.rdata` 0x8203385c as the colour | X |
| 0x8216fb18 | caches sky `i`'s sun and writes its colour and direction to the device's constants (`+0x16f0`, `+0x1700`); called per view with the sky its location shows (0x8216f39c) | X |

| Map | Skies | `default_sky_index` | Clusters' `scenario_sky_index` | `sky_lights` | Last light: direction, intensity, solid angle | V |
|---|---|---|---|---|---|---|
| Guardian (`levels\multi\guardian\sky\sky`) | 1, `active_on_bsps` 1 | -1 | 25 at -1, 1 at 0 | 200 | (0.355, 0.727, 0.588), (715, 563, 381), 5.03e-5 | V |
| Valhalla (`levels\multi\riverworld\sky\sky`) | 1, `active_on_bsps` 1 | -1 | 25 at -1, 1 at 0 | 200 | (0.641, 0.299, 0.707), (4.98e4, 4.26e4, 3.37e4), 4.71e-5 | V |

The other 199 lights are a dome, 0.06315 sr each (4π/199), radiances under 0.4. Neither sky has markers or object attachments (no lens flare). Valhalla's last light is its `haze_skydome` sun (pitch 45, heading 25) to three places. Guardian's `skya` (`levels\multi\guardian\sky\guardian`, the scenario's `sky_parameters`) has one setting, `forest_base`, flags 7, pitch 56, heading 30, about (0.718, 0.415, 0.559): not its sky light's direction. **V**.

Not proven: the names of `skya` root `+0x20..+0x28` (the weights' falloff), `0x82098c90` as pow, and that `rayleigh_multiplier`, `mie_multiplier`, `de_saturation` are unread beyond this path.
