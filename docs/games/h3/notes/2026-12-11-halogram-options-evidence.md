# Halogram options evidence

Evidence for [materials.md](../materials.md), "The halogram's options". Read with `python3 -I scripts/h3-render-method-dump.py disc/halo3.iso <map> <material> --ucode` on the disc's `.map` files, 2026-12-11. Registers are the disassembly's; `c<n>` names are the header's.

## Where the materials come from

Every one of these is an `rmhg` (template `shaders\halogram_templates\_...`), drawn on an object model (`objects\...`) or a sky (`levels\multi\zanzibar\sky`).

| Material (map) | Picks past `albedo=default`, `edge_fade=simple` |
|---|---|
| `powerup_plasma`, `_red`, `_yellow` (chill) | `self_illumination=plasma`, additive |
| `cov_camp_stool_antigrav` (construct), `shade_antigrav_effect`, `plasma_sm_red`, `altar_holo_guardian*` | `plasma`, additive |
| `sentinel_aggressor_shield` (construct) | `albedo=constant_color`, `plasma` |
| `waterfall_mist` (construct) | `albedo=constant_color`, `plasma`, `overlay=multiply`, `edge_fade=none` |
| `scope_alpha`, `gauss_alpha` | `self_illumination=scope_blur`, `overlay=additive_detail`, opaque, `edge_fade=none` |
| `viewers`, `viewers_right` (deadlock) | `scope_blur`, `additive_detail`, additive |
| `ghost_dash_zcam` (chill) | `albedo=constant_color`, `scope_blur`, `additive_detail`, additive |
| `guardian_halogram` (guardian) | `multilayer_additive`, `overlay=multiply_and_additive_detail` |
| `jitter_dataplate1`, `2`, `_dots` (salvation) | `multilayer_additive`, `warp=from_texture`, `edge_fade=none` |
| `island_water_edges` (zanzibar) | `self_illumination=from_diffuse` |

## plasma (powerup_plasma, static_per_pixel)

`dp3` and `rsq` of `r5` give the unit view vector; the three maps are `alpha_mask_map` (`tf0`, `r0.w`), `noise_map_a` and `noise_map_b`; slots 19 to 35 are the standard family's plasma bands (`d = 1 - |a - b|`, `d^thinness` three times, the colours times their alphas), then `mul r1.xyz, r1, r0.w` (the mask), `mul c98.x` (intensity), `mul c12.x` (`g_alt_exposure`), `mul r0.xyz, r1, r0` (the edge fade of slots 28 to 31), `mul r6` (extinction), `mul c0.x` (exposure). The glow is the standard family's, so `h3_plasma` draws it and the halogram arm fades it.

## from_diffuse (island_water_edges)

Slots 9 to 15: `base_map` (`tf0`) times `detail_map` (`tf1`) times `c255.w` (4.59479) times `albedo_color` (`c98`); slots 24 to 28: times `self_illum_intensity` (`c235.x`), `g_alt_exposure` (`c12.x`) and `self_illum_color` (`c100`), then the fade `lerp(c102, c101, |N.V|^c103.x)`; slot 29: `mul r6`, no inscatter (additive). `b0` is `actually_calc_albedo`: the executing branch reads the maps, the other reads the albedo and normal buffers.

## scope_blur (scope_alpha, static_per_pixel)

```text
 8  tfetch self_illum_map offset (+0.5, -0.5) -> r1.xy   (red, green)
 9  tfetch self_illum_map offset (-0.5, -0.5) -> r1.zw
12  tfetch self_illum_map offset (+0.5, +0.5) -> r2.zw
13  tfetch self_illum_map offset (-0.5, +0.5) -> r2.xy
17-19  sums of the four reds and greens, times c255.z = 0.25      r = mean red, g = mean green
20  r1.y = 1 - r
21  r0.x = g * (1 - r)
22  r2.xyz = r0.x * c235 (self_illum_heat_color)
23  r0.xyw = r * c234 (self_illum_color) + r2.xyz
24  r0.xyw *= c98.x (self_illum_intensity)
25  r0.xyz = r0.xyw * c12.x (g_alt_exposure) + overlay
26  r0.xyz = r0.xyz * r6 + r7                          extinction and inscatter
```

The overlay is slots 14 to 24's `overlay_map` (`tf1`) times `overlay_detail_map` (`tf2`) times `c255.x` (4.59479) times `overlay_tint` (`c101`) times `overlay_intensity` (`c102.x`), added after the exposure term. This opaque halogram takes the inscatter; the blended ones end `mul r0.xyz, r0, r6`.

## multiply_and_additive_detail (guardian_halogram, static_per_pixel)

After the multilayer's mean (`pow` by `c100.x`, times `self_illum_color` `c234`, `self_illum_intensity` `c98.x`, `g_alt_exposure` `c12.x`), `mad r1.xyz, r2, r3.xyww, r1`: the glow times `overlay_multiply_map`'s rgb (`tf3`, fetched `xy_z`, so its blue lands in `w`) plus the additive overlay (`r1`, as scope_blur's), then `mul r0.xyz, r1, r0` (the fade), `mul r6`.

## overlay=multiply (waterfall_mist)

Slots 17 to 21: `r1 = overlay_map(tf3) * c107 (overlay_tint) * c236.x (overlay_intensity)`; slots 26 to 29: the plasma glow times the mask, intensity (`c98.x`) and exposure (`c12.x`), then `mul r0.xyz, r1, r0` and `mul r6`.

## warp=from_texture (jitter_dataplate1, static_per_pixel)

Slot 8: `r0.zw = uv * c98 (warp_map_xform)`; 9: `warp_map` (`tf0`) -> `r0.zw` (red, green); 13 and 14: `c99.x * red` (`warp_amount_x`), `c234.x * green` (`warp_amount_y`); 15: `r0.y = uv.y + amount_y * green`, `r0.w = uv.x + amount_x * red`; 18 and 19: those times `c100.xy` plus `c100.zw` (`self_illum_map_xform`) give the first read's coordinates `r2`, and each later layer's (22 to 24) is that minus the per-layer shift `r0.xw`, so every layer reads from the warped coordinates. The postprocess's `warp_amount_x` and `warp_amount_y` are 0 with animated functions of `phantom_power` (type 0, `input=phantom_power`), so the draw at rest is the unwarped one. Slot 18's `muls_prev` on `r0.z` multiplies by the scalar unit's previous result, which the disassembly shows as 0 (`sgts`); the per-layer shift is taken as the multilayer's own (`h3_multilayer`), not read from this shader's register use (**not verified**).

## Not drawn

`levels\solo\070_waste\sky\waterfall\shaders\waterfall` (`rmcs`, `albedo=waterfall`: four maps, a detail bump, a specular mask map and a self-illumination map, past the pipeline's sampled textures) and the `rmd ` materials of the Spartan's and the Elite's decals (`mc_emblem` and `elite_emblem` `albedo=emblem_change_color`, `mp_personal_decals` `albedo=change_color`, `elite_inscriptions` and the Scorpion's `no_step` `tinting=fully_modulated`): the dump script does not read `rmd ` templates, and an object decal part draws nothing on objects yet.
