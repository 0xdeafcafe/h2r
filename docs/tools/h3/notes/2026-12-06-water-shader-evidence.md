# Water shader evidence

Evidence for [water.md](../../../rewrites/native-render/water.md): what Halo 3's water shader (`rmw `, definition `shaders\water`) computes, read from Valhalla's (`riverworld`) one water material, its compiled vertex and pixel microcode and its maps. Nothing here states what the code does; the design page does.

Source: the retail `halo3.iso` (`riverworld.map`), commit `87654d8475`. Reproduce: `cargo run -p h3map --example h3_render_method_text -- disc/halo3.iso riverworld 'rmw ' 'levels\multi\riverworld\shaders\riverworld_water_rough' 18` prints the picks, values, maps and the disassembly of every entry point's pixel shader. The vertex shaders are the definition's shared ones, `shaders\water_shared_vertex_shaders` (`glvs`: +0 the vertex types block, +0x10 the compiled shaders, 0x50 bytes each; 0 `water_tessellation`, 1 `static_per_pixel`, 2 `static_per_vertex`), which the example does not read yet: they were disassembled with a scratch reader of that layout through a Python port of the `xenos-ucode` disassembler.

## The material

`levels\multi\riverworld\shaders\riverworld_water_rough`, template `shaders\water_templates\_0_1_1_1_1_0_1_3`, blend mode 0; entry points `water_tessellation`, `static_per_pixel`, `static_per_vertex`; vertex type 18 only. The map has one `rmw `.

| Category | Pick (of) |
|---|---|
| waveshape | default (default, none, bump) |
| watercolor | texture (pure, texture) |
| reflection | static (none, static, dynamic) |
| refraction | dynamic (none, dynamic) |
| bankalpha | depth (none, depth, paint) |
| appearance | default |
| global_shape | paint (none, paint, depth) |
| foam | both (none, auto, paint, both) |

Values (`postprocess[0]` float constants): `slope_range_x` 0.5, `_y` 0.4; `wave_displacement_array` (1, 3, 0, 0), `wave_slope_array` (2, 2, 0, 0); `detail_slope_scale_x` 10, `_y` 3, `_z` 3, `detail_slope_steepness` 0.5; `watercolor_coefficient` 1, `reflection_coefficient` 600, `sunspot_cut` 0.01, `shadow_intensity_mark` 0.5; `refraction_texcoord_shift` 0.12, `water_murkiness` 3, `refraction_extinct_distance` 1000, `minimal_wave_disturbance` 1, `refraction_depth_dominant_ratio` 0.95; `bankalpha_infuence_depth` 0.22, `fresnel_coefficient` 0.1, `water_diffuse` (0.0667, 0.1137, 0.1373); `foam_texture` (2, 1, 0, 0), `foam_texture_detail` (3, 1.5, 0, 0), `foam_height` 0.5, `foam_pow` 2; `displacement_range_x` 0.3, `_y` 0.2, `_z` 0.3; `wave_height` 0.5, `wave_height_aux` 0.6; `choppiness_forward` 1, `_backward` 0.5, `_side` 0.4; `wave_visual_damping_distance` 8.

Animated values that move (`parameters[].animated_parameters`; function kind byte 1 is a constant and holds still): `time_warp` 0 to 1 over 0.8 s and `time_warp_aux` over 1.2 s (kind 8); the slope array's offset x 0 to -1 over 30 s, y 0 to 1 over 20 s; the foam map's x -1 over 3 s, y -1 over 22 s; the foam detail's x -1 over 3 s, y 1 over 22 s (kind 2). The same eight are `postprocess[0].overlays`. **S**: each is read as a ramp over its period; kinds 2 and 8 are not traced in the XEX.

## The maps

| Map | Bitmap | Image 0 |
|---|---|---|
| `wave_displacement_array` | `rasterizer\water\wave_test1\wave_test1_displ_water` | array of 16, 128², 7 mips, `a8r8g8b8`, curve 3 (linear); alpha 255, rgb centred at 127.5 |
| `wave_slope_array` | `...\wave_test1_slope_water` | array of 16, 128², 7 mips, `v8u8` (format 22), curve 3; both bytes 0 to 127, mean 63.5: read signed they span 0 to 1, mean 0.5, which `s * range - range / 2` centres |
| `global_shape_texture` | `levels\multi\riverworld\bitmaps\riverworld_water_multipurpose` | `dxt1` 512 x 1024; address 17 (clamp) |
| `watercolor_texture` | `...\riverworld_water_diffuse` | `dxt5` 512 x 1024, curve 1; clamp |
| `environment_map` | `...\z_cubemap_temp` | cube, `a8r8g8b8` 64², curve 1; clamp |
| `foam_texture`, `foam_texture_detail` | `...\riverworld_water_foam_dif` | `dxt5` 512², linear; wrap |

Both arrays loop: the difference from slice 15 to slice 0 is that of one slice to the next.

## Vertex shader (`static_per_pixel`, compiled shader 1)

Tessellated: `r0.xyz` are the barycentrics and `r1.x` the patch index; the three corners come from `COLOR0..2` of the water triangle stream (vertex index, water vertex index), weights A `z`, B `x`, C `y`.

| Step | Microcode reads |
|---|---|
| per corner by vertex index | `POSITION0`, `TEXCOORD0`, `TANGENT`, `BINORMAL`, `TEXCOORD1` (lightmap uv) |
| per corner by water vertex index | `POSITION1.xy` (value 0, about 3.178 on every Valhalla vertex: the amplitude; value 1: the depth, `o7.w`), `POSITION3.xy` (values 6, 7: the global shape's and colour map's uv, `o8.xy`) |
| frame | `T` normalised (`o2`), `B' = -binormal` normalised (`o3`), `N = normalize(cross(T, B'))` (`o1`) |
| level of detail | `max(distance / wave_visual_damping_distance, 1)`, the distance from the undisplaced point |
| global shape | paint: the shape map's `x` the height factor, `y` times the choppiness; depth: `saturate(depth / globalshape_infuence_depth)`; none: 1 |
| fetches | vertex samplers 1 to 3 are `tf21..23`; main: the displacement array at `(uv * displ_xform, time_warp)`; aux: the same array at `(uv * slope_xform + scroll, time_warp_aux)` |
| texel | each channel `t * range - range / 2`: forward from `t.y` with range y, side from `t.x` with range x, up from `t.z` with range z |
| sum | `(main * wave_height + aux * wave_height_aux) / sqrt(max(displ_xform.x, .y)) * amplitude`; up also times the shape |
| chop | forward times `choppiness_backward` where `>= 0`, else `choppiness_forward`, along `T`; side times `choppiness_side`, along `B'` |
| outputs | `o5` view direction and distance, `o6` world position, `o7 = (sqrt(shape h), sqrt(shape h_aux), 0, depth)`, `o8 = (shape uv, up * 10, 0.5 amplitude range_z (h + h_aux) shape * 10)`, `o9 = (lightmap uv, ripple uv)`, `o10`, `o11` the atmosphere |

The `water_tessellation` entry is a memexport pass: per edge `min(15, 100 (half length / distance) saturate(1 - 0.025 distance)² / diagonal)` (`c253 = (1/3, 100, 3, 0)`, `c254 = (15, 5, 0.025, 0.5)`), 15 for a near edge, and a cull of triangles off screen.

## Pixel shader (`static_per_pixel`)

| Step | Microcode |
|---|---|
| slopes | main at `(uv * c13 (the displacement transform), time_warp)`; aux at `(uv * slope transform, time_warp_aux)`; detail at `(uv * c13.xy * detail_slope_scale.xy + c13.zw, time_warp * detail_slope_scale_z)`; each `s * range - range / 2` (x range on `.x`, y on `.y`) |
| sum | `k = 1` without the ripple; `(aux * sqrt(shape h_aux) + detail * steepness) + main * sqrt(shape h)`; the refraction's with `max(sqrt(shape h), minimal_wave_disturbance)`; both over `max(lod, 1)` |
| normal | `normalize(sx, sy, 1)` → `normalize(nz N + sy B' + sx T)` |
| light | the lightmap's layers 0 and 1: `(a + b) * 2 - 2`, times `c210` and both alphas |
| refraction | the thickness from the scene's depth through the inverse view projection; offset `shift * slope * saturate(3 thickness) * saturate(2 / distance)`; an offset that lands in front of the water is dropped; `T = exp(-murkiness lerp(ray, |dz|, 0.95))`, `fade = saturate(1 - distance / extinct)`; `lerp(watercolor * coefficient * light, scene, T fade)` |
| foam | `max(saturate((o8.z - foam_height) / (o8.w - foam_height))^foam_pow, shape.b)` times `foam.a * detail.a`; colour `foam.rgb * detail.rgb` |
| reflection | the cube at `reflect(-V, N')`, rgb times `min(a, cut) + saturate(a - cut) * |saturate(light - mark)|²`, times `reflection_coefficient` |
| diffuse | `saturate(N'.z) * water_diffuse * light` |
| Fresnel | `F0 + (1 - F0)(1 - N.V)^2.5`, `F0` `fresnel_coefficient` |
| bank | `saturate(depth / bankalpha_infuence_depth)` |
| out | `k_s = (T fade (1 - F) bank + 1 - bank)(1 - foam)`; `col = lerp(lerp(scene, lerp(refr, refl, F) + diffuse, bank), foam lit, foam)`; `oC0 = k_s scene + exposure ((col - k_s scene) extinction + inscatter (1 - k_s))`; `oC1 = oC0 / c0.y` |

Left out of the port: the dynamic lights' loop (`no_dynamic_lights` 0), the ripple (`k_is_water_interaction`), the underwater fog.

## Options of the other maps

Deadlock's `deadlock_water_awesome` and Zanzibar's `zanzibar_water_awesome` pick two options Valhalla's does not: `bankalpha` `paint` (both) and `watercolor` `pure` (Zanzibar). Source: the retail `halo3.iso`, `deadlock.map` and `zanzibar.map`, commit of this note; read off the render method definition `shaders\water` (`rmdf`) and each option's `rmop` (`shaders\water_options\*`, the parameters it declares), and the two methods' own `parameters`. Reproduce: `scripts/h3-map-census.py` for the picks; the `rmop` parameter lists with the same reader (`rmdf` +0x10 categories, option +0x4 tagref, `rmop` +0x0 parameters).

| Category | Option | Parameters the option declares |
|---|---|---|
| watercolor | texture | `watercolor_texture`, `watercolor_coefficient` |
| watercolor | pure | `water_color_pure` (a colour) |
| bankalpha | depth | `bankalpha_infuence_depth` |
| bankalpha | paint | `watercolor_texture` |
| global_shape | depth | `globalshape_infuence_depth` |

Both maps pick `waveshape` default, `reflection` static, `refraction` dynamic, `appearance` default, `global_shape` depth and `foam` both, all decoded already. Deadlock: `watercolor` texture with `deadlock_water_awesome_alpha_dif`; Zanzibar: `pure` with `zanzibar_water_awesome_alpha` also set as its `watercolor_texture`. So:

- `pure` reads only `water_color_pure`: the flat colour replaces the colour map's rgb, and the option has no coefficient (the converter writes 1).
- `paint` reads only the colour map, no influence depth: the bank alpha is the colour map's alpha, which is why Zanzibar keeps a colour map under a pure colour. **S**: the pixel microcode of `paint` and `pure` was not disassembled; "the bank is that alpha at the colour uv (water values 6 and 7)" follows from the parameter lists and the maps' names, not the code.
