# Riverworld's ground and the first-person arms: why they drew a grid

Evidence for [materials.md](../materials.md), "The terrain family" and "Albedo options and alpha test". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: `riverworld.map` on the owner's `halo3.iso`, read by a Python mirror of `h3-map`'s tag reader and of `xenos-ucode`'s disassembler (the lane ran no Rust tests). Reproduce with the disc tier: `H3_UCODE_MAP=riverworld H3_RMTR_UCODE_OUT=rmtr.txt cargo xtask test --disc -p h3-map -E 'test(disc_the_level_rmtr_pixel_shaders_disassemble)'` for the shaders, and `disc_riverworld_s_terrain_draws_in_the_terrain_family` and `disc_the_first_person_arms_metal_draws_in_the_standard_family` (`h3-convert`) for the picks. Commit: the one that adds this note.

### What drew

Store before the fix (converter 27): `riverworld_ground`, `_ground_cliff`, `_ground_snow` and `_ground_water` were `.shad` copies of Halo 2's `shaders\invalid`, whose base map is `objects\bitmaps\default\grid_256x256`: the banded, lettered grid on the ground. `objects\characters\masterchief\shaders\efp_mp_arms_metal` was the same placeholder: the grid on the sleeve. The same model and material draw on Guardian; its screenshot does not show the forearm. The bitmap errors the import lists (`reference_grids` interleaved, `gray_50_percent_linear` with no pixels) are not read by these materials.

### Riverworld's terrain picks

`shaders\terrain`'s `material_3` options are `off`, `diffuse_only_(four_material_shaders_disable_detail_bump)` and `diffuse_plus_specular_(four_material_shaders_disable_detail_bump)`; `material_0` to `material_2` keep `diffuse_only`, `diffuse_plus_specular`, `off`.

| Material | material_0..3 | Template | Blend map (format) |
|---|---|---|---|
| riverworld_distant | d, d, d, off | `_0_0_0_0_0_0` | riverworld_distant_blend (dxt1) |
| riverworld_cliff_blend | s, s, d, off | | riverworld_cliff_blend (dxt1) |
| riverworld_ground | d, d, d, 4s | `_0_0_0_0_0_2` | cliff_snow_distant_blend (dxt5) |
| riverworld_ground_cliff | s, off, d, 4d | `_0_0_1_2_0_1` | cliff_snow_distant_cliff_blend (dxt5) |
| riverworld_ground_snow | off, d, d, 4s | `_0_0_2_0_0_2` | |
| riverworld_ground_water | s, d, off, 4s | `_0_0_1_0_2_2` | |

d `diffuse_only`, s `diffuse_plus_specular`, 4d and 4s the four-material options. A four-material set samples no `detail_bump_m_<i>` in its albedo shader (riverworld_ground: s0 blend, s1 to s9 layers 0 to 2's base, detail, bump; s14 to s16 layer 3's).

### The four-material albedo entry point

`riverworld_ground` (all four drawn):

```text
12  tfetch2D r4, r4.xy, tf0              blend map, r4 = (r, g, b, a)
16  dp4 r2.w, r4.wzxy, c255.wwww         sum of the four channels (c255.w = 1)
18  rcp r2.w, r2.w
19  mul r4, r2.wwww, r4.xywz             r4 = (r, g, a, b) / sum
21  cndgt r6, r4.xxxx, r5, 0             layer 0 (tf1, tf2) by r
32  (p0) mad r6, r8, r4.yyyy, r6         layer 1 (tf4, tf5) by g
44  (p0) mad r6, r8, r4.wwww, r6         layer 2 (tf7, tf8) by b
56  (p0) mad r6, r7.yzwx, r4.zzzz, r6    layer 3 (tf14, tf15) by a
59  mul r0.x, c99.xxxx, c255.zzzz        global_albedo_tint.x * 4.59479
```

`riverworld_ground_snow` (layer 0 off) fetches `r5.yzw_` (g, b, a) and sums them with `dp3`; `riverworld_ground_cliff` (layer 1 off) fetches `r5.xzw_` (r, b, a). Each layer's weight is its own channel over the drawn channels' sum; alpha is layer 3's.

### The four-material static_per_pixel

`riverworld_ground`: `tfetch2D r1.wxyz` (r1 = a, r, g, b), `dp4 r0.y, r1.xwyz, 1` (the sum), `rcp r0.z`, `muls_prev r2.y, r1.x` (a / sum), `mulsc r0.w, c99.x, r2.y` (`diffuse_coefficient_m_3` times it), `cndeq r15, (0,0,0,1), r1.wyzz, 1` and `dp4 r4.w, (1/s, 1/s, 1/s, r0.w), r15`: the coefficient is `(b + r + g) / sum + w3 * diffuse_coefficient_m_3`, the `diffuse_only` layers at 1. The SH is one 3D fetch of `lightprobe_texture_array` (s12) at `offset_z` 0.5 to 7.5.

### efp_mp_arms_metal

Picks: `albedo=two_change_color`, `bump_mapping=detail`, `alpha_test=none`, `specular_mask=specular_mask_from_diffuse`, `material_model=cook_torrance`, `environment_mapping=dynamic`, `self_illumination=off`, `blend_mode=opaque`, `parallax=off`, `misc=first_person_sometimes`. Maps: `efp_mp_arms_x` (base, dxt5), `gun_detail`, `efp_arms_cc` (change colour map, dxt1, gamma 2), `efp_arms_zbump` (dxn). Its albedo shader:

```text
16  mul r9, r6, c255.xxxy                base * (4.59479, 4.59479, 4.59479, 1)
17  mul oC0.w, r9.w, r5.w                base.a * detail.a
22  add r7.yzw, -r4.xxyz, 1              1 - cc.r, 1 - cc.g
23  mad r6.xyz, r4.x, c235.xyz, r7.y     cc.r * primary_change_color + 1 - cc.r
24  mul r4.yzw, r4.y, c100.xxyz          cc.g * secondary_change_color
29  add r4, r7.xzzz, r4                  + 1 - cc.g
26  mul r5, r9.xwyz, r5.xwyz             base * detail * 4.59479
30, 31, 32, 33                           oC0.rgb = bd * primary term * secondary term
```

`primary_change_color` (c235) and `secondary_change_color` (c100) are not in the material's `postprocess` floats: the game sets them per object. Of the Spartan's materials on Riverworld, `mp_masterchief`, `_rubber`, `_black`, `lights` and ten of the armour permutations pick `two_change_color`; `mp_cobra` and `mp_intruder` pick `four_change_color`.
