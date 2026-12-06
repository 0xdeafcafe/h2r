# The Spartan's and the Elite's materials: what the standard family refused

Evidence for [materials.md](../materials.md), "Albedo options and alpha test", "Self-illumination" and "Change colours". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: `riverworld.map` on the owner's `halo3.iso`, read by a Python mirror of `h3-map`'s tag reader and of `xenos-ucode`'s disassembler (the lane ran no Rust tests). Reproduce with the disc tier: `H3_CHARACTER_UCODE_OUT=chars.txt cargo xtask test --disc -p h3-convert -E 'test(disc_the_character_materials_list_their_refusals_and_disassemble)'` (the picks, the family or refusal of every `objects\characters\` render method, and the refused sets' `albedo`, `static_per_pixel` and `static_sh` shaders), and `disc_the_spartan_s_refused_armour_draws_in_the_standard_family` for the picks the converter now stores. Commit: the one that adds this note.

### What was refused

`errors.txt` named none of them: the model step stored a refused object material as the placeholder without a word. Of the Spartan's and the Elite's materials, two picks were outside the standard family:

| Material | Refused pick | Template |
|---|---|---|
| `masterchief\shaders\mp_masterchief` (third-person armour) | `self_illumination=self_illum_times_diffuse` | `_3_2_0_1_1_2_7_0_0_1` |
| `masterchief\shaders\lights` (additive) | `self_illumination=self_illum_times_diffuse` | `_3_0_0_0_0_0_7_1_0_1` |
| `masterchief\shaders\mp_cobra`, `mp_intruder` | `albedo=four_change_color` | `_4_2_0_1_1_2_0_0_0_1` |

Every other `masterchief\` and `elite\` material picks options the family drew (`two_change_color`, `self_illumination` `simple`, `bump_mapping=detail`, the six blend modes).

### four_change_color's albedo entry point

`mp_cobra`, compiled shader 0; `c235` primary, `c100` secondary, `c101` tertiary, `c102` quaternary change colour, `s4` `change_color_map`, `c255` = (4.59479, 1, 0, 0.5):

```text
10  tfetch2D r10.xzwy, r0.xy, tf4        r10 = (cc.r, cc.b, cc.a, cc.g)
17  mul r7, r7, c255.xxxy                base * (4.59479, 4.59479, 4.59479, 1)
18  mul oC0.___w, r7.wwww, r6.wwww       base.a * detail.a
19  add r9, -r10.zyxw, c255.yyyy         r9 = (1 - cc.a, 1 - cc.b, 1 - cc.r, 1 - cc.g)
21  mul r7, r7.wxyz, r6.wxyz             r7.yzw = base * detail * 4.59479
22  mad r6.xyz_, r10.zzzz, c102.xyzz, r9.xxxx     cc.a * quaternary + 1 - cc.a
23  mad r8.xyz_, r10.yyyy, c101.xyzz, r9.yyyy     cc.b * tertiary + 1 - cc.b
24  mad r10.xyz_, r10.xxxx, c235.xyzz, r9.zzzz    cc.r * primary + 1 - cc.r
25  mad r9.xyz_, r10.wwww, c100.xyzz, r9.wwww     cc.g * secondary + 1 - cc.g
26  mul r9.xyz_, r10.xyzz, r9.xyzz
29  mul r8.xyz_, r9.xyzz, r8.xyzz
30  mul r6.xyz_, r8.xyzz, r6.xyzz
31  mul oC0.xyz_, r7.yzww, r6.xyzz       bd * 4.59479 * the four terms
```

A fetch's destination swizzle names the fetched component each destination component takes (`mp_cobra_visor`'s `tfetch2D r4.wxyz` then `mul oC0, r4.yzwx, c98` writes base times `albedo_color`).

### self_illum_times_diffuse's static_sh

`lights`, compiled shader 2; `c101` `self_illum_intensity`, `c103` `self_illum_color`, `c104` `primary_change_color_blend`, `c235` `primary_change_color`, `c12` `g_alt_exposure`; `c253.x` -9, `c254.z` 10, `c255` = (0, 1, 0.429, -1); `r6` the albedo:

```text
77  tfetch2D r1.xyz_, r0.xy, tf3                 si = self_illum_map
78  add r0._y__, -c104.xxxx, c255.yyyy           1 - blend
79  mad r0.x___, r1.yyyy, c254.zzzz, c253.xxxx   10 si.g - 9
80  mul r0._yzw, r0.yyyy, c103.xxyz              (1 - blend) * self_illum_color
81  mad r0._yzw, c104.xxxx, c235.xxyz, r0.yyzw   + blend * primary_change_color
82  max r1.___w, r0.xxxx, c255.xxxx              t = max(10 si.g - 9, 0)
83  add r2.x___, -r1.wwww, c255.yyyy             1 - t
84  mad r2.xyz_, r2.xxxx, r6.xyzz, r1.wwww       (1 - t) * albedo + t
85  mul r2.xyz_, r2.xyzz, r0.yzww                * tint
86  mul r2.xyz_, r2.xyzz, c101.xxxx              * self_illum_intensity
87  mul r1.xyz_, r2.xyzz, r1.xyzz                * si
88  mad r0.xyz_, r1.xyzz, c12.xxxx, r0.xyzz      lit + glow * g_alt_exposure.x
```

`mp_masterchief`'s static_sh (322 slots, its specular and cube maps around it) has the same arm at slots 266 to 305: `t` from `max(10 r9.y - 9, 0)` (269 to 273, `c254.z` 10, `c253.y` 9), `(1 - t) * albedo + t` (300, 301), the colour `c105 * r0.w + c106 * c235` (284 to 288), then `* c103` intensity, `* r9` the map, `+ * c12.x` (302 to 305). Its `r0.w` is `1 + PS` (283, `adds_prev`) after an instruction whose scalar result the disassembler hides (282, no write mask); read as `1 - blend` from `lights`' plain form. The literal ranges of this shader (c224..c231 and c252..c255) are two entries of the literal table (`lo + 0x14 + 8 k`: start register plus 256 and float count, then the byte offset), which the mirror's one-range reader missed.

| Material | `self_illum_map` | `self_illum_color` | `self_illum_intensity` | `primary_change_color_blend` |
|---|---|---|---|---|
| `mp_masterchief` | `masterchief_illum` | (1, 1, 1) | 2.5 | 0 |
| `lights` | `mp_masterchief` (the base map) | (1, 1, 1) | 10 | 0 |

### Where the colours come from

Halo 2's object draw reads change colours as vector inputs 3, 4, 21, 22 and 42 to 45: colour slots of the object's lighting (`scene_extract::layout::object_lighting`, from `0x00033980`), packed by `0x0003dd10` (`engine::render::object_lighting::colours_at`) from the body's change colours at `body + body[+0x126]`, `body[+0x124]` bytes, second half (`0x000bad50`). The Spartan is written over Halo 2's `masterchief_mp` biped (`errors.txt`), so the body's colours are Halo 2's player colours.
