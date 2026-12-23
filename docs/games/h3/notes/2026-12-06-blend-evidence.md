# Blend: default.xex's blend setter, and glass and the halogram's pixel shaders

Evidence for [materials.md](../materials.md), "Blend modes", "Glass", "The halogram family". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: `default.xex` in the Ghidra project `h3` ([Halo 3 executable](../../../apps/cli/zword.md), "Halo 3 executable") through ghidra-cli, its `.text` dumped and the setter and its helpers read word by word. Guardian's materials: read from `guardian.map` on the owner's `halo3.iso` by a Python mirror of `h3-map`'s tag reader and `xenos-ucode`'s disassembler (the lane ran no Rust tests); `disc_guardian_glass_and_the_halogram_are_blended` (h3-convert) checks the classification. Commit: the one that adds this note.

### The setter

| Address | What | Evidence |
|---|---|---|
| 0x82196118 | blend mode switch, 0 to 12 | `cmplwi r4, 12`, jump table at 0x82196150 |
| 0x82168b98 | enable; off writes `RB_BLENDCONTROL = 0x00010001` | the store; alpha fields copied from the colour's unless `+0x2e44` bit 1 |
| 0x82168c18 | combine, bits 5 to 7 (0 add, 3 max) | `rlwimi` into the shadow |
| 0x82168c98 | source factor, bits 0 to 4 | same |
| 0x82168d18 | destination factor, bits 8 to 12 | same |
| 0x8244e810, 0x82457b04 | the callers: `lwz r4, 0x68(rX)`, the material's `postprocess.blend_mode`, cached at `-0x2548` | the loads before `bl 0x82196118` |

Per case, the factors passed (Xenos: 0 Zero, 1 One, 4 SrcColor, 6 SrcAlpha, 7 InvSrcAlpha, 8 DstColor, 10 DstAlpha):

| Mode | Enable | Combine | Source | Destination |
|---|---|---|---|---|
| 0 | off | | | |
| 1 | on | 0 | 1 | 1 |
| 2 | on | 0 | 8 | 0 |
| 3 | on | 0 | 6 | 7 |
| 4 | on | 0 | 8 | 4 |
| 5, 7 | on | 0 | 1 | 7 |
| 6 | on | 3 | 1 | 1 |
| 8 | on | 0 | 10 | 1 |
| 9 | on | 0 | 6 | 1 |
| 10 | on | 0 | 7 | 6 |
| 11, 12 | calls 0x8216f008, 0x8216f0a8; no blend field written | | | |

Every Guardian `rmt2`'s 13 passes have `alpha_blend_mode` 0.

### Guardian's blended materials

71 level render methods; three option sets blend:

| Set | Group | Materials | `blend_mode` |
|---|---|---|---|
| 1 | `rmsh`, `material_model=glass`, `specular_mask_from_texture`, `environment_mapping=dynamic` | `guardian_glass_platform`, `guardian_glass_liftroom` (2 structure materials each) | 5 |
| 2 | `rmsh`, the same picks, `blend_mode=alpha_blend` | `guardian_centerplatform_glass` | 3 |
| 3 | `rmhg`: `albedo=default`, `self_illumination=simple`, `blend_mode=additive`, `misc=first_person_never`, `warp=none`, `overlay=none`, `edge_fade=simple` | `guardian_light_volume_a`: `albedo_color` (0.51, 0.83, 1, 0.2), `self_illum_intensity` 0.3, edge tint 0, centre tint 1, power 1 | 1 |

### Glass, static_per_pixel (template `_0_1_0_2_5_2_0_5_0_0`)

Constants: c0 `g_exposure`, c16 `camera_position_ps`, c101 `diffuse_coefficient`, c105 `fresnel_coefficient`, c106 `fresnel_curve_steepness`, c107 `fresnel_curve_bias`.

| Slot | Instruction | Read as |
|---|---|---|
| 167 | `add r10.w, -c105.x, c251.y` | `1 - coefficient` |
| 182 | `subsc r0.y, c251.y, r0.x` | `1 - max(N.V, 0)` |
| 183, 184, 185 | `log`, `mulsc c106.x`, `exp r9.w` | `^ steepness` |
| 187 | `mad r0.y, r10.w, r9.w, c105.x` | F |
| 188 | `addsc r2.x, c107.x, r0.y` | F + bias |
| 191 | `mad r0.xyz, r3.xyz, r8.w, r0.xyz` | diffuse times the albedo's alpha, plus the specular |
| 193 | `maxs ps, r2.xx` | |
| 196 | `adds_prev_sat r0.x, r8.w` | alpha = saturate(albedo.a + F + bias) |
| 197 | `mul r0.yzw, r0.yyzw, r0.xxxx`; `mulsc r1.w, c0.w, r0.x` | pre-multiplied colour; written alpha times `g_exposure.w` |

The alpha-blended set (template `_0_1_0_2_5_2_0_3_0_0`) has the same arm without slot 197's colour multiply.

### The halogram, static_per_pixel (template `_0_1_1_0_0_0_1`)

Constants: c0 `g_exposure`, c12 `g_alt_exposure`, c98 `self_illum_intensity`, c99 `self_illum_map_xform`, c100 `edge_fade_edge_tint`, c101 `edge_fade_power`, c234 `self_illum_color`, c235 `edge_fade_center_tint`.

| Slot | Instruction | Read as |
|---|---|---|
| 12, 14 | `tfetch2D r0.xyz, tf0`; `mul r0.yzw, c234` | map times colour |
| 16 | `dp3 r0.x, r2, r1` | N.V |
| 17 to 19 | `mul c98.x`; `log |r0.x|`, `mulsc c101.x`, `exp`; `mul c12.x` | intensity, `|N.V|^power`, alt exposure |
| 18, 20 | `add r3, c235, -c100`; `mad r0, r3, r0.x, c100` | lerp(edge, centre) |
| 22 | `mul r0.xyz, r0.xyz, r6.xyz` | the interpolator (left out) |
| 23 | `mul c0.x` | exposure |
| 32 | `max oC0.xyz0, r1, r1` | alpha 0 |

## 2026-12-14

### Sorted structure faces

Base `d88129f3d6`. Read the supplied disc's `default.xex` in the same Ghidra project. To reproduce, follow the two queue callbacks below, then the loop that reads their record at +152. Read the low three bits of the device shadow at +0x2948 before the loop.

| Address | Evidence |
|---|---|
| 0x82162cc0–0x82162d08 | Cluster part material index × 0x24, shader reference +12, shader sort layer +0x36. Pass callback 0x8218f2c8 to 0x821634d0. |
| 0x821631b0–0x821631f8 | Instance part queues callback 0x82182688 the same way. |
| 0x8216352c, 0x821638c4–0x821638d0 | 164-byte record with layer at +36, callback at +152 and arguments at +156 and +160. |
| 0x8217f860–0x8217f868 | Set raster state with argument 2. |
| 0x825a4e88–0x825a4ea0 | `rlwimi r4,r11,0,0,28` preserves the high 29 bits of `PA_SU_SC_MODE_CNTL` and writes the low three. Value 2 selects back-face culling. |
| 0x8217f8c4–0x8217f8e0 | Dispatch the sorted record through its callback. Cluster callback selects pass 3, mask 4 and jumps to 0x82175c68. Instance callback selects mask 4 at 0x821826d0. |

In `chill.map`, cluster 7 mesh 111 part 17 has type 5, material index 13, start 2616 and count 264. Its `cit_beam` render method has sort layer 1 and blend mode 1. The source triangle list winds counter-clockwise about the vertex normals.

At the standing eye (−0.060886, 25.796335, 61.520008), a ray down the slope can cross a front face and then the underside of the next panel. Only the front contributes. The additive blend still uses One and One.
