# Halo 3 water: ripple and underwater evidence

Evidence for the ripple and underwater phases of the [water study](../../../engine/native-render/notes/2026-12-07-h3-water.md) (phase 1, no code in the engine). What Halo 3's ripple pass and underwater view compute, read off the retail disc, plus the picks every multiplayer map's `rmw ` uses. Nothing here states what the code does; [water.md](../../../engine/native-render/water.md) does. Same model as [water-shader-evidence](2026-12-06-water-shader-evidence.md). Tags: **V** read from data or microcode, **S** supposed, **G** gap.

Source: the owner's `halo3.iso`; the Xenos microcode is disassembled by `scripts/h3-render-method-dump.py`'s port of `xenos-ucode`. State at the commit of this note.

## Picks of the eleven multiplayer maps

| Map | `rmw ` tags | Picks |
|---|---|---|
| riverworld (Valhalla) | 1 | waveshape default, watercolor texture, reflection static, refraction dynamic, bankalpha depth, appearance default, global_shape paint, foam both |
| deadlock | 1 | as above, bankalpha paint, global_shape depth |
| zanzibar | 1 | as Deadlock, watercolor pure |
| chill, construct, cyberdyne, guardian, isolation, salvation, shrine, snowbound | 0 | no water render method |

**V** (`scripts/h3-map-census.py`, group counts of each tag index). Every pick in use is already in `h3_convert::water::ACCEPTED`, so nothing widens: `dynamic` reflection, `none` options, `bump` waveshape and `auto` or `paint` foam appear on no multiplayer map. Tests: `every_pick_the_multiplayer_maps_use_is_accepted` (the three tuples) and the disc test `disc_every_multiplayer_map_s_water_reads` (every `rmw ` of the eleven maps reads into a look).

## The ripple is a GPU particle system, not a simulated field

The ripple variant is not a second compiled shader: `k_is_water_interaction` is a boolean (`b101`) inside the one `static_per_pixel` (pixel) and `static_per_vertex` / `water_tessellation` (vertex) shaders, which branch on it. The ripple's own code is one standalone `vtsh` + `pixl` pair, `rasterizer\shaders\water_ripple`, that no render method template names, plus a bitmap and `rwrd` tags. **V**.

### The pass list

`rasterizer\shaders\water_ripple` fills five entry points; the entry names are the engine's slots, reused:

| Entry (slot) | Vertex shader | Pixel shader | What it is |
|---|---|---|---|
| 12 `active_camo` | 4 | 4 (dummy) | spawn: copies new particles into a ring buffer by memexport |
| 0 `default` | 0 | 0 (dummy) | update: ages every particle by memexport |
| 1 `albedo` | 1 | 1 | stamp: draws each live particle as a quad into the height buffer |
| 9 `dynamic_light` | 2 | 2 | step: a full-screen pass turning the height buffer into the slope and height buffer |
| 11 `shadow_apply` | 3 | 3 | the underwater full-screen fog (below) |

**V**. The two dummy pixel shaders write constants and their vertex shaders emit a degenerate `oPos` (`sgt oPos, -|r0|.x, ...` is 0): draws with no pixels, run for the memexport (`eA`, `eM0`) alone.

### Particles

| Fact | Evidence |
|---|---|
| A particle is 8 `float4` (128 bytes) in a ring buffer | spawn writes `eM0` at index * 8 plus 0 to 7 (`c253 = (1, 3, 2, 0)`, `c254 = (4, 5, 7, 6)`, `c255.x = 8`); the index is `(vertex + k_vs_ripple_particle_index_start) mod k_vs_maximum_ripple_particle_number` (`c138`, `c139`) |
| The count and base address are the engine's | `c139`, `c130 k_vs_ripple_memexport_addr`: set by code, not data. **G** the maximum |
| Update runs on real frame time | `k_vs_ripple_real_frametime_ratio` (`c133`): `age += rate * ratio` for two timers, a velocity term `xy += v * ratio`, and a time field drops by `ratio * 0.03` (`c254.z`; **S** 0.03 s is one 30 Hz frame). The updates are predicated on per-particle fields (`setp_gt_push`, `setp_ne_push`), whose meaning is **G** |
| Spawn is CPU-fed | the spawn shader `vfetch`es eight `float4` of a source buffer per vertex and exports them unchanged, plus a `sne` mask of which fields are non-zero in slot 6 |

### Placement: a camera-centred window with a square-root warp

Both the particle quad (stamp vertex shader, slots 109 to 115) and every water vertex (water vertex shader, `b101` block, slots 103 to 109) map a world point to a ripple buffer coordinate the same way. **V**:

```
d  = (p.xy - camera.xy) / k_ripple_buffer_radius        (c133)
uv = d / sqrt(|d|) + k_ripple_buffer_center              (c134)
ripple uv = saturate(0.5 uv + 0.5)                       (o9.zw)
```

So the buffer is a window around the eye whose edge is `k_ripple_buffer_radius` world units out, and a distance `f` of the radius lands at `sqrt(f)` of the half-width: the near field has more texels. The radius and the buffer size are the engine's (**G**, below).

### The stamp (pixel shader 1)

Inputs from the quad: `r0.xyz` pattern uv and slice, `r0.w` amplitude, `r1.x` phase, `r1.y` ring frequency, `r2.x` fade amount, `r2.y` outer radius (in quad units), `r2.z` falloff width. **V** from the microcode, **S** from the roles of the names. With `pat` the pattern texel (`tfetch3D` of `tex_ripple_pattern`, the `water_ripples` array below), `d = |2 uv - 1|`:

```
x = (pat.r - 0.5) * amplitude
if phase > -0.01:  x *= cos( frac((phase - d * frequency) / 2pi + 0.5) * 2pi - pi )
y = 0
if fade > 0.01:    y = min(max(outer - d, 0) / max(falloff, 0.001), 1) * fade * pat.a
out = (x, y)                                  (oC0.xy; z and w are 0)
```

`x` is a signed height impulse (a ring when the phase is live); `y` is a window weight. Contributions of overlapping particles are summed by the blend state, which is not in the shader (**G**; additive is the only reading that makes the pass work).

### The step (pixel shader 2)

Reads the height buffer (`tex_ripple_buffer_height`) at the pixel, one texel right (`offset_x = 1`) and one texel down (`offset_y = 1`): `h`, `hx`, `hy`, and the pixel's `y`. **V**:

```
border = min(saturate(100 (0.497 - |u - 0.5|)), saturate(100 (0.497 - |v - 0.5|)))     (zero at the edge, one 0.01 in)
out.x = (saturate(0.5 (1 + h)) - 0.5) * border + 0.5          height, biased: h * border / 2 + 0.5
out.y = (saturate(0.5 (hx - h) + 0.5) - 0.5) * border + 0.5   slope along u, biased
out.z = (saturate(0.5 (hy - h) + 0.5) - 0.5) * border + 0.5   slope along v, biased
out.w = border * y                                            the window weight, carried
```

So the second buffer, `tex_ripple_buffer_slope_height`, is four channels each 0.5-biased: height, two slopes, and the weight. There is no wave-equation step (no previous-frame term, no velocity): the field is rebuilt from the live particles every frame. A ring spreads because particles carry their own radius and phase.

### The read, in the water shaders

| Where | Reads | Uses |
|---|---|---|
| Pixel (`static_per_pixel`, slots 30 to 32, 43 to 57) | `tf1` at `o9.zw` when `b101` | slope `((tex.z - 0.5) * 6, (tex.y - 0.5) * 6)`, added to the wave slope sum before `normalize(sx, sy, 1)` (the buffer's v slope feeds the frame's x, its u slope the frame's y); and the `k = 1` that divides the wave slope sum becomes `1 + sx + sy` clamped to 0.3 to 2.1 |
| Pixel (foam, slot 124) | `tex.w` | `max(foam, tex.w)`: a ripple stamp raises foam |
| Vertex (`b101`, slots 140 to 152) | `tf21` (vertex sampler 1) at the ripple uv, channel x | decoded `h = 2 tex.x - 1`; the vertex moves `0.1 h min(10 depth_factor + 0.1, 1)` along its normal, and the wave's chop terms are divided by `1 + 3 |h|` |

**V**. The earlier note's supposition that the ripple does not displace is wrong: it displaces the surface by up to 0.1 world units, less in the shallow bank (`depth_factor` is the saturated depth over the influence depth, as for the bank alpha).

### Pattern bitmap and authoring

| Piece | Holds | Label |
|---|---|---|
| `levels\shared\bitmaps\nature\water\water_ripples` | array of 3, 256 x 256, `a8r8g8b8`, linear, 8 mips; usage `palettized_effects_only` (19), flags 0x10; `r` is the centred pattern, `a` its window | **V** (`bitmap` below) |
| `matg` materials `liquid_thin_water`, `_puddle`, `_shallow`, `_deep`, `_bottomless` | `water_ripple_small`, `_medium`, `_large` tagrefs to `rwrd`, all five to `fx\water\default_small`, `_medium`, `_large` | **V** (the same five on the four maps read: Valhalla, Deadlock, Zanzibar, Chill) |
| `rwrd` (water ripple definition), 23 tags on Valhalla | `default_small`, `_medium`, `_large`, `explosion_tiny` to `_large`, `impact_bullet_small` to `_large`, `impact_plasma_medium`, `_large`, `vehicle_boost`, `_collision`, `_grinding`, `_grinding_small`, `_rolling`, `_rolling_small`, `_rolling_chopper`, `ghost_antigrav`, `gravlift`, `character_jump_land`, `character_collision` | **V** names |
| `rwrd` layout | one 0x4c-byte root per tag: a big-endian flags word (1 for `default_*`, 0xd to 0xf for the effect ones), eight `f32` from +4, 0x28 further bytes, then sound sweetener refs (`snd!`) in the tag's child data. The three `default_*` tags are neighbours in the map (small 0x4c bytes, medium 0x4c, large 0xdc), each its own root: small (0.05, 0.01, 0.3, 1, 0.01, 0.2, 0.1, 0.1), medium (0.15, 0.06, 0.6, 1, 0.15, 1.3, 0.4, 0.1), large (0.2, 0.06, 1, 1, 0.1, 2, 0.5, 0.1). An earlier reading took the neighbours for three entries of one tag, which failed on `default_large` (its bytes at +0x4c are sweetener data, not floats): Deadlock, Valhalla and Zanzibar logged "an entry value is not finite" and drew no ripples. Tag extents come from the sorted tag addresses (the next tag address minus this one, as `h3_map`'s `read_tag` does) | **V** bytes, **G** field names |

The ripple events are the sweetener of a contact (material by `matg`, size small, medium or large), so the stamp list comes from the same impact events that play a splash sound. **S**: the entries are spawn parameters (radius, strength, frequency, life); the bytes do not name them.

## Underwater

| Piece | What it is | Label |
|---|---|---|
| Water shader, surface seen from below | `k_is_camera_underwater` (`b103`, microcode `b231`) sets a flag; at the end `colour = fog + 0.5 T (colour - fog)`, `T = exp(-murkiness * distance_to_eye)`, from `k_ps_underwater_murkiness` (`c220`) and `k_ps_underwater_fog_color` (`c221`) | **V** (slots 28 to 29 and 207 to 217) |
| A full-screen pass, `water_ripple` entry 11 | reads the LDR scene (`tex_ldr_buffer`) and the depth (`tex_depth_buffer`), rebuilds the world position through `k_ps_water_view_xform_inverse`, takes the distance to `k_ps_camera_position`, and writes the same `fog + 0.5 T (scene - fog)` with the exposure and gamma tail | **V** (pixel shader 3) |
| Where murkiness and colour come from | `skya` `underwater_settings` (`name` `water_physicsNN`, `murkiness`, `fog_color`): Valhalla 14 entries, murkiness 1, colour (0.318, 0.459, 0.659) once and (0.345, 0.580, 0.596) thirteen times; Deadlock one, (0.067, 0.094, 0.094); Zanzibar one, (0.035, 0.133, 0.129); the other eight maps none | **V** |
| Fog planes in `scnr` and `sbsp` | none: their `atmosphere` and `atmosphere_palette` blocks pick above-water `skya` atmosphere settings; the readable layouts hold no water plane or fog volume | **V** (layouts), **G** if an unlisted field does |
| When the eye is underwater | the engine sets `b103`; the test is not in any tag | **G** (the XEX) |
| `k_is_under_screenshot` (`b104`) | in the water vertex shader; its job is not decoded | **G** |

The weight 0.5 is in both microcode copies (`c255.x` and `c254.x`), so it is read, not guessed; it halves the scene even with no distance (**S** a hand-tuned darkening of the underwater view).

## Answers to the study's open questions

| Question | Answer |
|---|---|
| Height or slope? | both, in a second buffer: the stamp pass accumulates a signed height from particles; a step pass derives a biased height, two slopes and a weight. The water pixel shader reads the slopes (and the weight as foam); the vertex shader reads the height and displaces up to 0.1 units |
| Size | the pattern is 256 x 256 x 3, `a8r8g8b8`. The ripple buffers are engine render targets, not tags: **G**. Fixed by the shaders: four channels, 0.5-biased unorm-style encoding; slope by one-texel differences; an edge mask 0.003 of the width wide; a camera-centred window with a square-root warp |
| Rate | once per rendered frame: spawn, update, stamp, step; no fixed tick |
| Clock | real frame time (`k_vs_ripple_real_frametime_ratio`), not game ticks, for ripples. The wave functions of the `rmw ` name no input (every `input_name` is 0): their clock is the engine's, unread (**G**). The buoyancy pick (game time) is a design choice, not Halo 3's |
| Underwater pass kind | both: the water surface shades itself fogged from below, and a separate full-screen pass over scene colour and depth fogs everything else; the data are the sky's `underwater_settings` |
| Do other maps use `dynamic`, `bump` or `none` picks? | no: three maps hold water and their picks are all accepted |

## Reproduce

```sh
cd "$(mktemp -d)"            # scripts take the disc by path
ISO=/path/to/disc/halo3.iso
S=/path/to/repo/scripts
python3 -I $S/h3-map-census.py $ISO > census.json           # rmw picks, per map
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld shader pixl 'rasterizer\shaders\water_ripple'
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld shader vtsh 'rasterizer\shaders\water_ripple'
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld glvs 'shaders\water_shared_vertex_shaders' 1   # the water vertex shader
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld bitmap 'levels\shared\bitmaps\nature\water\water_ripples'
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld ripples                                           # matg -> rwrd
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld raw rwrd 'fx\water\default_small' 0x140
python3 -I $S/h3-water-ripple-dump.py $ISO riverworld anim 'levels\multi\riverworld\shaders\riverworld_water_rough'
for m in riverworld deadlock zanzibar chill; do python3 -I $S/h3-water-ripple-dump.py $ISO $m underwater; done
```

The pixel shader of the water itself (`b101`, `b103`, `tex_ripple_buffer_slope_height`) is in the output of `h3_render_method_text $ISO riverworld 'rmw ' 'levels\multi\riverworld\shaders\riverworld_water_rough' 18`. `scripts/h3-render-method-dump.py` prints a texture fetch's offsets and a conditional jump's target since this note; before, the one-texel taps of the step pass read as the same address.
