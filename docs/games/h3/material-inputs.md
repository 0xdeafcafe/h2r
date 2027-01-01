# Halo 3 material inputs and shader parameters

Status: Partly built. The converter reads material tags and textures. The shader applies their animated parameters.
Code: `crates/games/h3-map/src/material.rs`, `crates/games/h3-map/src/shader.rs`.
Switch: [Switches](../../runtime/switches.md).

[Back to Halo 3 materials: Guardian's four families, and what a port needs](materials.md)

## Reading the tags

| Piece | Where | Rule |
|---|---|---|
| Option set | `rm*.options` (`short` each) | one index a category in `rmdf.categories` order; missing is 0 |
| Template | `rm*.postprocess[0].shader_template` | one per option set on Guardian |
| Entry points | `rmt2.available_entry_points` | may name one with no pixel shader (`shadow_generate`) |
| Shaders of one | `pixl.entry_points[e]` | `start_index`, `count` into `compiled_shaders`; `shader::pixel_entry_point` |
| Compiled shader | `compiled_shaders[i].runtime_shader` | D3D object (0x28 pixel, 0x368 vertex), then the container; word at +0x10 is the data address |
| Parameter names | `xenon_constants` | string id, register start and count, set (bool, int, float, sampler) |
| String ids | header +0x158 | set (bits 16..24) and index (0..16) to a global index: `string_index` |

Sampler `s<n>` is texture fetch constant `tf<n>`; a pixel shader's bool `b<n>` and loop `i<n>` are `b<n+128>` and `i<n+16>` in the microcode.

## The stored material

A level `rmsh`, `rmtr` or `rmhg` a native family covers is stored under its own key of group `rmsh` (`h3_tags::shader`), a fixed-size root (`h3_tags::shader::ROOT`) naming the converted maps: up to four layers of base, detail and bump map, the terrain's blend map, a standard material's self-illumination, albedo option (with its second and third maps) and alpha test, the blend mode, glass's Fresnel values, the halogram's edge fade and a sky material's atmosphere ([objects.md](objects.md), "The sky's atmosphere"). Every other material stays a copy of Halo 2's `shaders\invalid` under a `shad` key, named in the import's errors with the category that refused it.

| Offset | Field | From |
|---|---|---|
| `0x00` | `u16` family (1 standard, 2 terrain, 3 halogram, 4 decal) | group and picks (`h3_convert::shader::family_for`) |
| `0x02` | `u16` flags: bit `i` layer `i` draws its bump map, bit `4 + i` layer `i` drawn, `i` 0 to 3 (the layers run to the last drawn), bit 8 self-illuminated, bit 9 `illum_detail`, bit 10 `self_illum_times_diffuse`, bit 12 alpha tested, bit 13 lit per vertex, bit 14 glass's alpha, bit 15 the edge fade | `bump_mapping`, `material_<i>`, `self_illumination`, `albedo`, `alpha_test`, the chart, `material_model=glass`, `edge_fade=simple` |
| `0x04` | `i32` lightmap page, -1 none | the key's chart |
| `0x08` | `albedo_color` (terrain: `global_albedo_tint.x` in red, green, blue; 1 in alpha), 4 `f32` | `postprocess[0].float_constants` by the template's names |
| `0x18` | blend map transform (scale x, y, offset x, y) | `blend_map`'s transform constant |
| `0x28` | `u64` blend map key, 0 none | `blend_map` |
| `0x30 + 0x50 i` (`i` 0 to 2), `0x200` (layer 3) | layer `i`: base, detail, bump transforms (3 x 16 bytes); base, detail, bump keys (3 x `u64`); `diffuse_coefficient` | standard: `base_map`, `detail_map`, `bump_map`; terrain: `base_map_m_<i>`, `detail_map_m_<i>`, `bump_map_m_<i>`, `diffuse_coefficient_m_<i>` |
| `0x120` | self-illumination: colour (4 `f32`), map and detail map transforms, their keys (2 x `u64`), intensity | `self_illum_color`, `self_illum_map`, `self_illum_detail_map`, `self_illum_intensity` |
| `0x164` | `u32` blend mode ("Blend modes") | `postprocess[0].blend_mode` (+0x68) |
| `0x168` | `u32` the albedo option (`h3_tags::shader::Albedo`: 0 default, 1 `constant_color`, 2 `two_detail`, 3 `color_mask`, 4 `two_change_color`, 5 to 8 the detail-mixing options, 9 `four_change_color`) | `albedo` |
| `0x170` | albedo option: `albedo_color2`, `albedo_color3`, `neutral_gray`; second map and alpha test map transforms, their keys | `color_mask_map`, `detail_map2` or `change_color_map`, `alpha_test_map` |
| `0x1d0` | glass: Fresnel coefficient, curve steepness, curve bias (3 `f32`) | `fresnel_coefficient`, `fresnel_curve_steepness`, `fresnel_curve_bias` |
| `0x1dc` | the halogram's edge fade: edge tint, centre tint (2 x 3 `f32`), power | `edge_fade_edge_tint`, `edge_fade_center_tint`, `edge_fade_power` |
| `0x350` | the self-illumination's animated parameters: 5 ramps of (from, to, period) `f32`; period 0 still | `parameters[].animated_parameters` ("Animated parameters") |
| `0x1f8` | `self_illum_times_diffuse`'s blend (`f32`, flag bit 10) | `primary_change_color_blend` |
| `0x1fc` | the self-illumination map's frame input (`u16`, `h3_tags::shader::FrameInput`; 0 none) | the `self_illum_map` texture's `frame_index` overlay ("Map frames") |
| `0x250` | a decal's distance fade, start and end (2 `f32`; second flags at `0x16c`, bit 1) | the `decs` `distance_fade_range` ([decals.md](decals.md)) |
| `0x38c` | extras bits 16 and 17: the base map, and the self-illumination's first map, are the texture camera's picture ([Screens](#screens)) | `postprocess[0].textures[].external_texture_mode` |
| `0x5c0` | terrain detail normals (extras bit 11, exclusive with the halogram overlay), four 24-byte rows of transform and bitmap key in blend channel order | `detail_bump_m_<i>`, key zero when absent |
| `0x640` | a waterfall's scrolling layers (extras bit 6): 6 ramps of (from, to, period) `f32`, the translation x and y of `waterfall_layer0` to `2`; period 0 still | the layers' animated types 5 and 6 ("The custom shader") |

A key is FNV-1a 64 of the lower-cased bitmap path (`h3_tags::shader::map_key`), from `postprocess[0].textures`. A material's key is its path plus `@page<p>` or `@vertex` (`h3_convert::shader::Chart`): one slot per chart ([lighting.md](lighting.md), "Draw to chart"). The level step (`halo3_shader`) finds the `rmsh`, `rmtr` or `rmhg` by name (`h3_convert::shader::find`) and writes the root. A built map carries no Halo 3 bitmap.

A key is FNV-1a 64 of the lower-cased bitmap path (`h3_tags::shader::map_key`), from `postprocess[0].textures`. A material's key is its path plus `@page<p>`, `@vertex` or `@none` (`h3_convert::shader::Chart`): one slot per chart ([lighting.md](lighting.md), "Draw to chart"). The level step (`halo3_shader`) finds the `rmsh` or `rmtr` by name (`h3_convert::shader::find`) and writes the root. A built map carries no Halo 3 bitmap.

### Self-illumination

static_per_pixel of the self-illuminated sets (`disc_the_level_rmsh_variants_and_rmhg_pixel_shaders_disassemble`; sets 15 `simple` and 58 `illum_detail` alone, the same arm in 10, 41, 82, 86) adds a glow to the lit colour before the fog interpolators and the exposure:

```text
glow  = tfetch(self_illum_map, uv * self_illum_map_xform)                         tf0
        * tfetch(self_illum_detail_map, ...) * 4.59479                            illum_detail only (c254.y)
        * self_illum_color * self_illum_intensity.x * g_alt_exposure.x            c234, c98, c12
out   = sqrt(tone(clamp((diffuse + glow) * exposure, 0, 1)))
```

The standard family draws one layer, so the glow's two maps take layer 1's base and detail slots of the batch (`h3::world::batch_uniform`); CPU reference `h3::reference::self_illumination`. `g_alt_exposure.x` is the camera's ("Exposure"), in the view group's camera block (`h3_camera.y`).

`self_illum_times_diffuse` (`mp_masterchief`, the Spartan's `lights`) multiplies the glow by the albedo where the map's green is under 0.9, and mixes its colour toward the object's primary change colour ("Change colours"). The `lights` set's static_sh, slots 77 to 88 ([notes/2026-12-06-character-materials-evidence.md](notes/2026-12-06-character-materials-evidence.md)):

```text
si    = tfetch(self_illum_map, uv * self_illum_map_xform)                       77 (tf3)
t     = max(si.g * 10 - 9, 0)                                                   79, 82 (c254.z 10, c253.x -9)
tint  = self_illum_color * (1 - primary_change_color_blend)
        + primary_change_color_blend * primary_change_color                     78, 80, 81
glow  = ((1 - t) * albedo + t) * tint * self_illum_intensity * si.rgb           83 to 87
out  += glow * g_alt_exposure.x                                                 88
```

`albedo` is the albedo entry point's, change colours and all. The batch says it with `illum.z` 2 and the blend in `illum.w`.

### Self-illumination options

`plasma`, `3_channel_self_illum`, `simple_with_alpha_mask`, `meter` (`rmsh`, `rmcs`) and `multilayer_additive` (`rmhg`) replace the map glow. The converter stores the option and its parameters (`Halo3Shader::self_illum`: `glow`, `color`, `colors`, `scalars`); the batch says it with `illum.z` 3 plasma, 4 three-channel, 5 multilayer and the extra colours and scalars in `glow_b`, `glow_c`, `glow_p`, `glow_q` (`h3::world::GLOW`). Maths from the retail static_per_pixel microcode ([notes/2026-12-06-self-illumination-families-evidence.md](notes/2026-12-06-self-illumination-families-evidence.md)); CPU references `h3::reference::{plasma, three_channel, multilayer}`:

| Option | Maps (slot) | Parameters | Glow |
|---|---|---|---|
| `plasma` | `noise_map_a`, `noise_map_b` (layer 1 base, detail), `alpha_mask_map` (third map) | `color_medium`, `color_wide`, `color_sharp`, `thinness_*` | `d = 1 - abs(noise_a.r - noise_b.r)`, `P_t = d^thinness_t` per band; `mask * intensity * g_alt_exposure.x * (wide.rgb wide.a (P_wide - P_medium) + sharp.rgb sharp.a P_sharp + medium.rgb medium.a (P_medium - P_sharp))` |
| `3_channel_self_illum` | `self_illum_map` | `channel_a`, `channel_b`, `channel_c` | the map's r, g, b weigh the three colours (rgb times alpha), times the intensity and exposure |
| `multilayer_additive` | `self_illum_map` | `layer_depth`, `layer_contrast`, `layers_of_4`, `texcoord_aspect_ratio`, `depth_darken` | `4 * layers_of_4` map reads stepped along the view vector's tangent and binormal parts (`multilayer_step`), weight `depth_darken^k`, averaged, to the power `layer_contrast`, times colour, intensity and exposure |
| `simple_with_alpha_mask` | `self_illum_map` | `self_illum_color`, `self_illum_intensity` | the `simple` glow times the map's alpha and the colour's alpha (`mul r1, tex, c235`, `mulsc c99.x, r1.w`); the assault rifle's `compass` and `display`, `batch.illum.z` 6 |
| `scope_blur` | `self_illum_map` (a halogram's) | `self_illum_color`, `self_illum_heat_color`, `self_illum_intensity` | four taps of the map half a texel off its coordinate, their mean red `r` and mean green `g`; `(r * color + g (1 - r) * heat_color) * intensity * g_alt_exposure.x` (`standard.wgsl` `h3_scope_blur`); `illum.z` 9; the rifle and turret scopes, the Mauler's and the Ghost's viewers |
| `from_diffuse` | none | `self_illum_color`, `self_illum_intensity` | the albedo entry point's colour (base times detail times `albedo_color`) times the colour and the intensity, times `g_alt_exposure.x` (static_per_pixel of Chill's `sun_ring`: `mul c100`, `c235.x`, `c12.x` after the albedo's `mul c98`; `h3::reference::from_diffuse`); `illum.z` 8 |
| `meter` | `meter_map` (layer 1's base slot, read raw) | `meter_color_on`, `meter_color_off`, `meter_value` | no lighting: `(tex.r >= 0.5) * (meter_value >= tex.a ? on : off) * g_alt_exposure.x` (`sge`, `sge`, `cndgt` of static_per_pixel); the Covenant weapons' gauges (`plasma_rifle_gauge`, `carbine_display`, `carbine_switch`, `plasma_pistol_display`), `illum.z` 7 |

Plasma masks use the source bitmap format. The texture pack expands Y8 and R8 to opaque grey, so the converter sets `glow_p.w` to 1 to read coverage from red. Other masks use their alpha. A mask shared with the albedo keeps its original base colour and alpha.

Additive plasma on structure geometry fades as the eye crosses the luminous sheet. `plasma_visibility.wgsl` uses perpendicular distance to the surface, fading the entire RGB contribution from zero at 0.02 world units to full strength at 0.12. This is a camera clipping adjustment. Object materials keep their authored colour.

Their colours move by their functions ("Colour functions"); a meter's colour overlays, value and the compass's image follow the object and the view ("Meters", "Map frames"). The maps' scrolling and the intensity move ("Animated parameters"). A plasma with `albedo=two_detail_overlay` or `three_detail_blend` is refused (`family`): both want the third map's slot. The halogram also draws `edge_fade=none`.

### Animated parameters

The standard and sky colour shaders apply translation ramps to the detail, second and third texture slots with `h3_scroll_xform`. The converter matches parameters to the bound slots, including sky cloud layers and waterfalls. Static slots keep their original transform.

The self-illumination also uses `parameters[].animated_parameters` for the self-illumination map's translation x and y (the plasma's noise maps in the same two slots, `noise_map_a` then `noise_map_b`) and `self_illum_intensity`. Guardian's and salvation's `rmhg` panels scroll a `multilayer_additive` map this way. The converter reads the function blob (`h3_convert::shader::ramp_of`): kind 8 is a linear map of its input onto the first and second value (the same blob the frame-index overlay's `08 34 00 00`, 0.0, 10.0 is), kind 1 a constant. A function that moves, with a `time_period` above 0, is stored as a ramp (from, to, period; `Halo3Shader::self_illum.animation`, root `0x350`).

```text
value = from + (to - from) * fract(t / period)        h3::reference::ramp, standard.wgsl h3_ramp
map k offset += value (translation x, y)              h3_illum_xform: the self-illumination map's transform, slots 3 and 4
intensity     = value                                 h3_intensity (else self_illum_intensity)
```

`t` is the camera block's `z` (`h3::world::Camera::time`, wall seconds since the first frame, set each frame by `H3World::camera`, which the object parts share). **S**: the input is taken as the time over `time_period`, looping, as the water's (`h3_convert::water`); a translation adds to the transform's offset, in the map's own uv.

The converter also reads a time-driven map translation with a scalar kind 2 transition, shape 0 and unit interval. The light beams in `110_hc` use this form to scroll the detail texture once every 100 seconds.

A time-driven map translation can also use a scalar sawtooth (kind 3, wave 6). With unit frequency, zero phase and an output range of 0 to 1, the wave follows the same looping ramp. On Narrows, the two noise maps of `cit_beam` and `cit_beamb` scroll in opposite directions along V. The first moves from 1 to 0 over two seconds and the second from 0 to 1 over one second.

Other transition shapes and scalar waves stay at their first values. For animated colours see "Colour functions".

### Colour functions

The colour parameters of a self-illumination (`self_illum_color`; a plasma's `color_medium`, `color_wide`, `color_sharp`; a 3-channel's `channel_a`, `channel_b`, `channel_c`; a meter's `meter_color_on`, `meter_color_off`) move by their `animated_parameters` of type 1 (colour). The converter reads each function blob (`h3_convert::shader::colour_fn`, big-endian, `0x34` bytes, `0x20` for a constant) as chill's retail blobs have it (`cargo xtask probe h3-render-method` prints each animated parameter's `func=` bytes: `metal_blown_open`'s channels and its plasmas):

```text
+0x00  type: 1 constant, 2 transition, 3 periodic, 8 multi-spline         +0x01 flags (0x30, 0x34, 0x14)
+0x02  colour graph: 0 scalar, 1 one colour, 2 two, 3 three
+0x04  colour 0, +0x08 colour 1, +0x10 the last colour   as 0x00RRGGBB, byte / 255 (the postprocess constants are the same bytes / 255)
+0x1c  the bytes that follow (0x0c, 0x14, 0x24, 0x34)
+0x20  periodic:     wave (byte), +0x24 frequency, +0x28 phase, +0x2c minimum, +0x30 maximum
       transition:   shape (byte), +0x24 from, +0x28 to
       multi-spline: piece count (u32), then each piece's 16 bytes from +0x24: a byte 4 and 3 bytes of padding,
                     +4 the end of the piece's range of x (FLT_MAX for the last), +8 slope, +0xc intercept
```

A constant, or a graph of one colour, holds the postprocess constant: nothing is stored. A multi-spline over a `time_period` of 0 holds its x at 0 and also holds still. A multi-spline, a transition over an object function and a periodic function are stored as `h3_tags::shader::ColourFn` (`Halo3Shader::colour_fns`, root `0x3d0`, slots `color`, `colors[0]`, `colors[1]`):

```text
x      = the clock t (no input_name), or the object function's value (input_name set)
y      = multi-spline: the first piece whose end is above x (else the last): clamp(slope * x + intercept, 0, 1)
                       over the clock x = fract(t / period)                         ColourFn::piece_at, ramp_at
         transition:   the engine's curve 2: from + (to - from) * shape(x)          colour_fns::position
         periodic:     the engine's curve 3: wave(frequency * x + phase) from minimum to maximum, clamped to 0..1    colour_fns::position
colour = the graph at y: two colours mix; three mix the first two over y 0..0.5, the last two over 0.5..1       ColourFn::graph
```

`t` is the camera block's clock, as the scalar animated parameters'. Each frame the world (`H3World::frame_write`) and the object stage (`H3Objects::encode`) write the three colours' rgb into the material's batch block (`colour_fns::Live`: `illum_color`, `glow_b`, `glow_c`, alpha kept), so the WGSL reads them as it reads a still colour. A periodic function and a transition go through the same evaluator Halo 2's shader animations use (`tags::effects::function::Function::evaluate_with`) over `Tables::engine()`: the cosine, triangle and sawtooth waves are exact, and the baked noise waves (3, 5, 7 to 11: `wander`, `jitter`, ...) have their values wherever a game has installed the engine's tables, else they read 0 (the graph's first colour). Chill's, Guardian's and Zanzibar's retail colour functions are periodic waves 3, 9 and 10, multi-splines of one to three pieces, and transitions of an object function.

An object function's value comes from the object a part belongs to: a `ColourFn::input` is `0` for the clock, a `FrameInput`'s number for a function the object stage has a value for, or `INPUT_UNSEEN` for any other, read at 0. The values are the object's `frame_scene::FunctionValues` (`render_bridge::native_scene_lists::setup::view::object_functions`, read on the game thread into the object's record):

| Input (`input_name`) | Value | Key |
|---|---|---|
| `heat`, `ammo`, `primary_ammunition_ones`, `primary_ammunition_tens` | a weapon's Halo 2 object functions of the same names ("Map frames", "Meters") | Halo 2 string ids |
| `body_vitality`, `shield_vitality` | the object body's `+0xec` and `+0xf0`, clamped to 0 to 1 (**S**: that `+0xec` is the body's and `+0xf0` the shield's, from the base import's names and `sim-rewrite-objects.md`, not traced against the retail function) | `BODY_VITALITY`, `SHIELD_VITALITY` (private keys, not string ids) |
| `random_glow` | a value 0 to 1 from the object's handle, kept for its life (**S**: Halo 3's is random per object) | `RANDOM_GLOW` |
| `talking` | 1 while the unit's dialogue block holds a line (its line word, at the block `+0x0c` from the offset at the unit part's `+0x216`, positive), else 0; units only | `TALKING` |
| `driver_seat_power`, `occupied_boost` | the unit's driver seat's power (`UnitPart::SEAT_POWER` seat 0, the unit part's `+0x130`: it rises with the seat occupied over the seat's power-up time and falls over its power-down time, the converted vehicle's `driver_powerup_time` and `driver_powerdown_time`), clamped to 0 to 1; both read the same (**S**: that `occupied_boost` follows the seat's power rather than a step) | `DRIVER_SEAT_POWER`, `OCCUPIED_BOOST` |
| `blade_activate`, `engine_power`, `health`, `dash_meter`, `primary_charged`, `stowed`, `variant`, `teleporter_active`, `audio_move` | none | `INPUT_UNSEEN`, read at 0 |

`h3_render::objects::colour_inputs` takes the draw's values in `METER_STEPS` steps into the material group's key, so an object gets a group per distinct value and `Live::with_inputs` writes that value's colour each frame; a structure part has no object, so its function-driven colours read 0. The names with no value are named in the import's losses (`COLOUR_LOSS_INPUT`); giving them values takes each one's source in the Halo 2 object (a vehicle's engine, a device's state, a weapon's charge), which the setup does not read. `random_glow`, `talking`, `driver_seat_power` and `occupied_boost` are read (`view::object_functions`, `unit_functions`); the vehicle's and biped's body is read for the last three only when its type byte (`+0xaa`) is 0 or 1.

**S** (not traced in the XEX): that the periodic function's input is the clock in seconds, not the clock over `time_period` (chill's `channel_a` has `time_period` 2 and frequency 0.5, which reads as a 2 s cycle with the input in seconds); that a multi-spline over the clock runs x over `fract(t / period)`; that an object function's value is 0 to 1; that a transition's shape is the engine's transition shape of the same number; that a three-colour graph's colours are the words at `+4`, `+8` and `+0x10`; the payload offsets above, from the blobs alone. The piece layout is **V** by continuity: `ghost_metal`'s `occupied_boost` pieces end at 0.475 with slope 0 and intercept 0, then slope 1.9047 and intercept -0.9063 (0 at 0.475, 0.998 at 1), and `mongoose_speedo`'s `engine_power` three pieces join at 0.8 and 0.801 at 0 and 1 with slope 1000 and intercept -800 ([note](notes/2026-12-11-terrain-env-contrail-colourfn-evidence.md)). A colour function of a type not read (linear key, spline, exponent), or a transition over the clock, draws at its first value and is named in the import's losses (`COLOUR_LOSS_KIND`).

### Detail bump and parallax

Both are in the albedo entry point of the sets that pick them, read from chill's `metal_blown_open` (`bump_mapping=detail`, `parallax=simple`) and snowbound's `icicles` (`parallax=interpolated`) on the disc (`H3_EP=1 cargo xtask probe h3-render-method ... --ucode`). Registers: `r1` the normal, `r2` the binormal, `r3` the tangent and `r4` the vector to the eye, as the halogram's.

```text
bump_mapping=detail                                   standard.wgsl h3_detail_normal, h3::reference::detail_bump_normal
  b, d   = bump.xy, bump_detail.xy as fetched (signed; the family maps the stored bytes * 2 - 1)
  sb, sd = rsq(1 + |b|^2 - min(|b|^2, 1))             the xy of a tap longer than the unit disc, scaled back
  n      = normalize((b sb + d sd, sqrt(1 - min(|b|^2, 1)) sb))                      no coefficient: the template has none

parallax=simple                                       h3_parallax_uv, h3::reference::parallax_uv
  p0 = uv * S + O (the height_map transform)   h = the height map's green (tfetch2D r0._y__)
  s0 = height_scale * (h - 0.5)                uv' = uv + s0 (V.T, V.B) / S
parallax=interpolated
  p1 = p0 + s0 (V.T, V.B)    s1 = height_scale * (h(p1) - 0.5)    A = s0 - s0 V.N    B = s1 - s0 V.N
  A, B the same sign:   p = p1 + B (V.T, V.B)
  else:                 p = p0 + s0 / (s0 + s0 V.N - s1) * s0 (V.T, V.B)
  uv' = (p - O) / S
```

`uv'` is the coordinate the base, detail, bump, detail bump and the albedo option's other maps are read at; the self-illumination maps, read in static_per_pixel, keep the surface's (**S**: that entry point was not read for parallax). A one-layer material has no layer 3, so the height map takes layer 3's base slot and the detail bump map its bump slot (`batch_group`; grey, the neutral height, and flat where the material has none); their transforms, the parallax mode (1 `simple`, 2 `interpolated`), `height_scale` and a flag for the detail bump are the block's `ext` and `xforms_ext` (floats 196 to 207). The converter stores them from `bump_detail_map`, `height_map` and `height_scale` (`Halo3Shader::detail_bump`, root `0x390`; `parallax`, `0x3b0`). The [terrain family](materials.md#the-terrain-family) uses the empty layer's three texture slots for `detail_bump_m_<i>`.

### The custom shader

`rmcs` (`shaders\custom`) has `rmsh`'s layout and categories (`family_for` takes `RMSH | RMCS`); its extra option `albedo=waterfall` (construct's sky waterfall) draws the mask times the three layers (`Albedo::Waterfall`): `waterfall_base_mask` is the base map, `waterfall_layer0` the detail map, `waterfall_layer1` the second map and `waterfall_layer2` the third map; the colour is their product (no `albedo_color`, no detail multiplier), the alpha `saturate((a0 + a1 + a2) * transparency_frothy_weight + mask.a * transparency_base_weight + transparency_bias)` (the weights in `mask_colors[0]`), from the albedo entry point. The three layers' translation ramps (`waterfall_layerN`'s animated types 5 and 6) scroll them (`Halo3Shader::scroll`, `h3::world::SCROLL`, `h3_scroll_xform`). Its two bump maps blend as `bump_mapping=detail`'s do, named as an approximation (`shader::APPROXIMATED`); a plasma with it is refused (the third slot).

Its extra option `alpha_test=multiply_map` tests the alpha test map's alpha times the `multiply_map`'s (`Halo3Shader::alpha_multiply`, its transform in `alpha_multiply_transform`; the map takes layer 2's bump slot, white where missing). Deadlock's two net materials are the retail set.

### Map frames

The assault rifle's counter (`assault_rifle\shaders\ones` and `tens`: `constant_color` black, `self_illumination=simple`, `blend_mode=additive`) draws one image of `battle_rifle\bitmaps\numbers_plate`, ten 32 x 32 digits, image `k` the digit `k` ([bitmaps.md](bitmaps.md), "Interleaved textures"). The image is picked by an overlay of the postprocess:

| Halo 3 field | Value (`ones`) | Read as |
|---|---|---|
| `textures[self_illum_map].block_index_data` | `0x400` | its overlays: count in bits 10 up (1), first in bits 0 to 9 (0), as `entry_points` and `passes` pack theirs |
| `overlays[0].type` | 7 `frame_index` | the image index |
| `overlays[0].input_name` | `primary_ammunition_ones` (`tens`: `primary_ammunition_tens`) | the object function |
| `overlays[0].animation_function` | `08 34 00 00`, then 0.0, 10.0 | input 0 to 1 onto frames 0 to 10 |

Halo 2 has functions of the same names (`0x000ffb4d`, `0x000ffbbd`): the ones or tens digit of magazine 0's rounds (weapon body `+0x22c`, `i16`, when the `weap` has a magazine at `+0x2c0`) times 0.1. The draw reads that function, not the rounds: the frame is its value times ten.

| Step | Rule | Code |
|---|---|---|
| Convert | a `frame_index` overlay on `self_illum_map` whose input is one of the two names is stored at `0x1fc`; the bitmap's every image goes in the pack, image `i` under `frame_key(map_key, i)` | `h3_convert::shader::read` (`Params::frames`), `stored` (`Stored::framed`), `textures::pack` |
| Function | the draw's object, when it is a weapon: Halo 2's own object function of the input's name (`primary_ammunition_ones`, `_tens`), evaluated by the evaluator the Halo 2 shaders' animated properties read (`sim_objects::functions`, `ff5f0`), by string ID (`frame_scene::object::PRIMARY_AMMUNITION_ONES` and the rest of `WEAPON_INPUTS`) | read on the game thread by `setup::functions::weapon`: published as `frame_scene::ObjectRecord::functions` for the objects' `H3Draws::add`, read directly for `FirstPersonNative::functions`; a non-weapon has none |
| Draw | the value times ten, rounded, picks the image; its material group is keyed by it; image 0 when the pack lacks the image or the object has no value | `h3::objects::map_frame`, `framed`, `H3Objects::material` |

The assault rifle's `compass` (`simple_with_alpha_mask`, a `frame_index` overlay of input `compass`) takes its image from the viewer's heading: the heading in turns from the world's +x axis (`h3::objects::heading_of`, the view block's clip-w row `c[3]`, whose xyz is the view's forward), times the images the bitmap has in the pack, floored (`map_frame`). The overlay's own function (`08 34 ..`) is not read, so the heading mapping onto the images and its zero are `S`, from the name alone; a bitmap with one image draws it.

### Screens

A texture's `external_texture_mode` (`postprocess[0].textures + 0x14`) says its image is a render target's. The material's own `parameters` only mark it, in `bitmap_flags` bit 4; `bitmap_extern_rtt_mode` is 0 on every material read.

| Mode | Picture | Materials | Here |
|---|---|---|---|
| 1 | the texture camera's | `base_map` of `tex_cam_screens\shaders\texture_camera` and `screen_big_shader` (`020_base`); `self_illum_map` of `pelican_monitor`; both of `cit_tapestry_vid` (`100_citadel`) | `Halo3Shader::screens`: an object's draw binds target `0x12` in the map's place while a camera is on (`h3_render::objects::filmed`) |
| 1 | the same, as a reflection | `environment_map` of `visor_realtime` | not drawn (`SCREEN_LOSS`) |
| 2 | a scope's | `scope_alpha`, `gauss_alpha`, `ghost_dash_zcam`, the Mauler's `viewers` | the bitmap the material names (`SCOPE_LOSS`) |

The rest of the material draws as it does without a camera: the monitors' scan lines, noise, blue colour and glow (`two_detail`, `from_diffuse`) go over the picture. The picture is read through the gamma-2 curve, as a map is.

With no camera on a screen shows the bitmap it names: `monitor_screen_blank` on `020_base`, black on a Pelican. So does a material of the level's structure (`cit_tapestry_vid`), whose pass has no such target.

[The texture camera](../../engine/native-render/world/texture-camera.md) makes the picture, and [the mission's scripts](missions.md#screens) aim it.

### Meters

A `meter` material's value follows its scalar overlay (type 0): the first one's `input_name` (`heat` on the plasma rifle and pistol, `ammo` on the carbine's display and switch) is stored as the shader's frame input (`Params::scalar_overlays`, `SelfIllum::frame`, `Glow::Meter`). The object's values are Halo 2's object functions of the same names, evaluated like the digits' (`setup::functions::weapon`, `frame_scene::ObjectRecord::functions`), and kept in 32 steps, one material group each (`h3::objects::METER_STEPS`, `metered`):

| Input | Halo 2 function | Value | Retail read |
|---|---|---|---|
| `ammo` | `primary_ammunition` (`0x1200056a`) | magazine 0's rounds over its loaded maximum, clamped | `0x000ffa17`..`0x000ffab3`, the import handler's magazine fraction |
| `heat` | `heat` (`0x04000567`) | body `+0x180`, clamped | `0x000ff7d6` |

The overlay's own function is read as the identity, and the Halo 2 function's name is the input's (`ammo` for `primary_ammunition`): both mappings are `S`. The `compass` input alone has no Halo 2 function: it is the view's heading (`h3::objects::heading_of`). The meters' colour overlays (type 1: `primary_charged`, the colour pulses) are not drawn; the on and off colours are the tag values.

Not drawn: a `frame_index` overlay on another map or with another input, and every other overlay type (scrolling, colour and scale animation).

### Albedo options and alpha test

Each option's albedo entry point (sets 113 `constant_color`, 125 `two_detail`, 126 `color_mask` in the variant dump), with `bd` = base times detail, linear:

| Option | Albedo | Ucode |
|---|---|---|
| `default` | `bd * 4.59479 * albedo_color` | the standard family's |
| `constant_color` | `albedo_color` | `max oC0.xyz, c98, c98` |
| `two_detail` | `bd * detail_map2 * 21.112095` (4.59479 squared), no `albedo_color` | `mul r8, r0, c255.xxxy`, `mul oC0, r7, r6` |
| `color_mask` | `bd * 4.59479 * product over k (mask_k * color_k / neutral_gray + 1 - mask_k)`; `color_k` `albedo_color`, `albedo_color2`, `albedo_color3`, `mask` the `color_mask_map` texel | `mul r8, r7.x, c98`, `rcp c102`, `mad r8, r8, 1/gray, 1 - mask.x` |
| `two_change_color` | `bd * 4.59479 * (cc.r * primary + 1 - cc.r) * (cc.g * secondary + 1 - cc.g)`, `cc` the `change_color_map` texel, no `albedo_color`; alpha `base.a * detail.a` | `mad r6.xyz, r4.x, c235, 1 - r4.x` (`primary_change_color`), `mul r4.yzw, r4.y, c100` and `add r4, 1 - r4.y, r4` (`secondary_change_color`) |
| `four_change_color` | `bd * 4.59479 * product over k of (cc_k * color_k + 1 - cc_k)`, `cc` the map's red, green, blue (through its curve) and alpha (linear), `color_k` primary, secondary, tertiary, quaternary; no `albedo_color`; alpha `base.a * detail.a` | `add r9, -r10.zyxw, 1`, `mad r10.xyz, r10.x, c235, r9.z` (primary), `mad r9.xyz, r10.w, c100, r9.w` (secondary), `mad r8.xyz, r10.y, c101, r9.y` (tertiary), `mad r6.xyz, r10.z, c102, r9.x` (quaternary), the product at 26, 29, 30, 31 |

`two_change_color` is the Spartan's armour and the first-person arms' metal (`efp_mp_arms_metal`; [notes/2026-12-06-riverworld-materials-evidence.md](notes/2026-12-06-riverworld-materials-evidence.md)); `four_change_color` the `mp_cobra` and `mp_intruder` armour ([notes/2026-12-06-character-materials-evidence.md](notes/2026-12-06-character-materials-evidence.md)). Their colours are the object's change colours, set at run time, not tag values ("Change colours"). The map is the second map (layer 2's base slot); the colours are the batch's `change_colors`.

### Change colours

For actors with named colour choices, `characters::actor_colours::read`
copies the biped’s default variant and initial colour permutations from
`bipd +0x30` and `+0xd4` into Halo 2’s `obje.default_variant` and
`obje.change_colors`. Halo 2 selects eligible rows by **variant name**
(`0xbe3c7..0xbe44d`), then applies their weights and RGB bounds.

Both Brute armour channels have twelve named choices. For example,
`captain_major` is model variant 11 and colour row 8. The
`two_change_color` armour shader reads both channels.
Multiplayer players keep their profile colour slots.

A Halo 3 material on an object reads the object's change colours where Halo 2's own shaders do: the object's render-state record (`object_lighting::colours_at`, `0x0003dd10`) packs the body's change colours (the second half of the 12-byte colours at `body + body[+0x126]`, `body[+0x124]` bytes, `0x000bad50`) into colour slots 0 to 3 at the lighting's `+0x64`, its count at `+0x74`; vector inputs 42 to 45 unpack them, the default colour past the count (`scene_extract::layout::object_lighting::change_colours`). Slot 0 is the primary, 1 the secondary, 2 the tertiary, 3 the quaternary.

| Draw | Colours from |
|---|---|
| A third-person object (`native_objects_glue/frame.rs`, `H3Draws::add`) | its published lighting copy and the inputs' defaults |
| The first person (`FirstPersonNative::change_colours`) | the private record's owner (the unit for arms). The walk refreshes colour slots from the live body even on a static tag because a profile change can recolour the player |
| The sky, a structure part | white (`h3::reference::WHITE_CHANGE_COLOURS`); a structure material that reads them is logged once |

The object pass puts them in the batch's `change_colors` (`h3::world::put_change_colours`), each channel squared: Halo 2's colours are gamma-2 values its shaders multiply into a gamma-2 frame, this family's maths is linear (its maps go through `Curve::Gamma2`) and the frame takes `sqrt` of it, so unsquared a team red read as a washed-out one (**S**: gamma 2 is the frame's, not traced in a Halo 3 retail constant), one material group per material and colour set (`h3::objects::GroupKey`) for a material that reads them (`h3::world::reads_change_colours`).

The options that mix their detail maps by the base map's alpha (Valhalla's sky; templates `_1_`, `_6_`, `_9_`, `_5_` of `shaders\shader`), with `b` the base map, `d1` `detail_map`, `d2` `detail_map2`, `d3` the third map, colours linear; none reads `albedo_color` (`h3::reference::detail_albedo`):

| Option | Albedo | Alpha | Ucode |
|---|---|---|---|
| `detail_blend` | `b * 4.59479 * lerp(d1, d2, b.a)` | `lerp(d1.a, d2.a, b.a)` | `mul r2, b.a, d2`, `mad r0, 1 - b.a, d1, r2`, `mul oC0, b * c255.x, r0` |
| `two_detail_overlay` | `b * 21.112095 * lerp(d1, d2, b.a) * d3`, `d3` `detail_map_overlay` | `lerp(d1.a, d2.a, b.a) * d3.a` | as `detail_blend`, then `mul oC0, r0, overlay` |
| `two_detail_black_point` | `b * d1 * d2 * 21.112095` | `a = d1.a * d2.a` past the black point `b.a`: `(1 + b.a) / 2 * saturate((a - b.a) / ((1 - b.a) / 2)) + saturate(a - (1 + b.a) / 2)` | `add r0.y, b.a, 1`, `rcp (r3.x - b.a)`, `mul_sat`, `mad r1.w` |
| `three_detail_blend` | `b * 4.59479 * lerp(lerp(d1, d2, saturate(2 b.a)), d3, saturate(2 b.a - 1))`, `d3` `detail_map3` | 1 | `adds r0.y, b.a, b.a`, `maxs_sat`, `add_sat r9.y, 2a, -1` |

`alpha_test=simple` writes the `alpha_test_map` texel's alpha to `oC0.w` in both entry points; the test itself is the render state's, whose reference is not read (**S**: 0.5, `h3::reference::ALPHA_REFERENCE`). A pixel under it is discarded. The second map and the alpha test map take layer 2's base and detail slots (grey and white where the material names none); the third map takes layer 1's bump slot (grey), its curve the batch's `base_curve.w`. The stored root's albedo option (`0x168`) numbers them 5 to 8 (`h3_tags::shader`).
