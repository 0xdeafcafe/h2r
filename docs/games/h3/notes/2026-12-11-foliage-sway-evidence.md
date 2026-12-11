# Foliage wind sway evidence

Evidence for [materials.md](../materials.md) ("Foliage"). Nothing here states what the code does; the design page does.

## 2026-12-11

Method: `H3_VTSH_INDEX=<n> python3 -I scripts/h3-render-method-dump.py <halo3.iso> riverworld --vtsh` on the owner's disc (read-only). `--vtsh` finds the `glvs` tag `shaders\foliage_shared_vertex_shaders` and prints, per vertex type, each entry point's shader index, then a shader's constant map, literal constants and microcode. Nothing was compiled or run in the game.

### The shared vertex shaders

| Fact | Label | Source |
|---|---|---|
| The `glvs` is two blocks: 22 vertex types (12 bytes: entry point count, address, 4 bytes), each a block of 18 entry points (16 bytes, the shader index in the last word, -1 none); then 24 compiled shaders (`0x50` bytes, as `vtsh`'s `compiled_shaders`) | V | the tag's bytes |
| World: albedo 0, static_per_pixel 1, static_sh 2, static_per_vertex 3, shadow_generate 4, prt 5 to 7. Rigid: the same plus 8. Skinned: the same plus 16 (static_sh is shader 18) | V | the entry point table |
| The constant map names `g_tree_animation_coeff` (`c250`) and `animation_amplitude_horizontal` (`c251`) in shaders 2, 10 and 18 | V | `; f 250..250`, `; f 251..251` |
| The literal constants sit in two ranges: 4 registers at `c228` and 4 at `c252` (the container header's two `(register, size)` rows, `0x00e40010` and `0x00fc0010`, the second at data offset `0x40`). The disassembly script labels all eight `c228`..`c235`; the second four are `c252`..`c255` | V | header words at `+0x7c`, `+0x84`, `+0x88`; the code reads `c252.y` as 2π |

Literals of shader 10 (rigid static_sh), the file's `c232`..`c235` read as `c252`..`c255` and `c231` as `c231`:

```text
c231 = (-1.02333, 0.31831, 3, -2)
c252 = (0.333333, 0.5, 0.886227, -1.5)      c253 = (0.3, 0.001, 0.429043, 6.28319)
c254 = (-0.5, -3.14159, 0, 1)               c255 = (1.37552, 2.69542, 0.895015, 1.88679)
```

Shader 18 (skinned) has `c231 = (-1.02333, 7, 0.31831, -2)`, `c252 = (0.333333, 6.28319, 0.5, 0.886227)`, `c253 = (0.3, 0.001, 0.429043, 3)`, `c254`, `c255` the same; shader 2 (world) `c230 = (7, ...)`, `c231 = (-1.02333, -1.5, 0.31831, -2)`, `c232 = (0.333333, 3, 0.5, 0.886227)`. The three shaders use the same numbers in different slots.

### The sway, shader 10 (rigid), instructions 25 to 41, under `b0` (`always_true`)

```text
25: mad r5.__zw, r2.xxxy, c14.xxxy, c14.zzzw        uv = the compressed uv * scale + offset
26: floor r0.xy__, r5.zwww                           fx, fy = floor(u), floor(v)
27: addsc r0.___w, c231.z, r0.x                      fx + 3
28: mad r0.__z_, r0.yyyy, c230.xxxx, r0.wwww         s = 7 fy + fx + 3
29: mul r4, r0.zzzw, c255                            (1.37552 s, 2.69542 s, 0.895015 s, 1.88679 (fx + 3))
30: add r5.xy__, r4.zwww, c250.xxxx                  + g_tree_animation_coeff
31: frc r0._yzw, r5.xxzy                             fract: y 0.895015 s + T, z u, w 1.88679 (fx + 3) + T
32: add r2.__zw, r0.yyyw, c254.xxxx                  - 0.5
    + frcs r4.x___, r4.x
33: mad r2.__zw, |r2|.zzzw, c231.wwww, c252.yyyy     0.5 - 2 |f - 0.5|
34: mad r2.__zw, r2.zzzw, c252.yyyy, c252.yyyy       * 0.5 + 0.5
35: mul r4.__zw, r2.zzzw, c253.wwww                  * 2 pi
    + frcs r4._y__, r4.y
36: add r4, r4, c254.xxyy                            (fract(1.37552 s) - 0.5, fract(2.69542 s) - 0.5, a - pi, b - pi)
37: sin r0.x___, r4.w
38: sin r0._y__, r4.z
39: mul r4._yz_, r4.xxyy, r0.xxxx                    y, z of r4: the two fract terms times sin(w)
    + mulsc r4.x___, c253.x, r0.y                    0.3 sin(z)
40: mul r0.xyz_, r4.xyzz, r0.zzzz                    * fract(u)
41: mad r5.xyz_, r0.xyzz, c251.xxxx, r3.xyzz         * amplitude + the vertex after its node transform
42-45: dp4 r4.xyzw, c0..c3.zxyw, r5                  the view projection of that
```

`r3` and `r5` hold the position as (z, x, y): `r3.y` is node row `c16` (x), `r3.z` row `c17` (y), `r3.x` row `c18` (z), and `c0.zxyw` pairs `r5.x` with `c0.z`. The same sequence is in shader 18 (skinned: instructions 48 to 64, the uv read before the compression, `c231.y` = 7, `c252`..`c255` as above) and shader 2 (world: 16 to 32, uv from `r2`). The lighting, the normals and the atmosphere that follow (`cf6` on in shader 2, `cf10` on in 18) read the vertex where it stood (`r7`, `r5` recomputed from `r4`), so only the clip position sways.

```text
tri(x)    = pi (0.5 - 2 |fract(x) - 0.5|)                               from 31 to 38: sin(tri) is the wave
offset.x  = (fract(1.37552 s) - 0.5) sin(tri(1.88679 (fx + 3) + T))    world x
offset.y  = (fract(2.69542 s) - 0.5) sin(tri(1.88679 (fx + 3) + T))    world y
offset.z  = 0.3 sin(tri(0.895015 s + T))                                world z
position += offset * fract(u) * animation_amplitude_horizontal
```

### The amplitude

| Fact | Label | Source |
|---|---|---|
| `riverworld_tree_leafa`'s `animation_amplitude_horizontal` is a real parameter with one animated parameter of type 0, a constant function (`01 34 00 00`, 0.02 twice), and the template float is 0.02; `cit_tree_leafa` is 0.04 | V | the parameter dump |
| The amplitude is the template float in world units | S | the shader adds it after the node transform |
| `g_tree_animation_coeff` is the engine's `tree_animation_timer` (`rmop` `source_extern` 49); its rate is not recorded, so the clock in seconds stands (one triangle cycle a second) | S | `rmop.txt`; no executable trace |
