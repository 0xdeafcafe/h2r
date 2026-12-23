# To the screen: what Halo 3 does to a pixel after the material

Evidence for [materials.md](../materials.md), "To the screen" and "Exposure". Nothing here states what the code does; the design page does.

## 2026-12-06

Method. Shaders: the `pixl` tags under `rasterizer\shaders\` of `guardian.map` on the owner's `halo3.iso`, read and disassembled by a Python mirror of `h3_map::shader` and `xenos-ucode` (the disc test `disc_the_postprocess_pixel_shaders_disassemble` in `h3-map` writes the same text to `$H3_POSTPROCESS_UCODE_OUT`; it has not run as Rust). Code: `default.xex` in the Ghidra project `h3` ([Halo 3 executable](../../../apps/cli/zword.md), "Halo 3 executable"), its memory read through the ghidra-cli bridge and disassembled outside Ghidra (much of the code is not disassembled in the project). Function bounds from `.pdata`. Commit: the one that adds this note.

### Which shader is which

`globals\rasterizer_globals` (`rasg`) holds the explicit shaders, a block of `(vtsh, pixl)` references at `+0x38`; the code names one by index. 0x8216d438 binds one: `rasg + 0x3c` plus `index * 0x20`.

| Index | Shader | Bound by |
|---|---|---|
| 0x12 | `final_composite` | 0x82186130 (`li r3, 0x12`, plus 0xf with depth of field: 0x21) from 0x82184298 |
| 0x21 | `final_composite_dof` | the same |
| 0x4a, 0x4b | `final_composite_zoom`, `final_composite_debug` | 0x82184298 (a zoom flag), 0x82186130 (a debug mode) |
| 0x30 | `downsample_4x4_block_bloom` | 0x82184298 |
| 0x43 | `downsample_4x4_block_bloom_ldr` | 0x82184298 |
| 0x42, 0x0a | `bloom_add_alpha1`, `add` | 0x82456778 (from 0x82184298) |
| 0x2a | `gamma_correct` | 0x822a40a8 |

0x82184298 is the frame's postprocess, called from the view's draw (0x82164540 at 0x82164ddc) with `view.0x298 + 0xe4` (the camera state of [2026-12-06-exposure-evidence.md](2026-12-06-exposure-evidence.md)) and the screen-effect parameters 0x8216aa78 fills.

### The targets

| Claim | Label | Evidence |
|---|---|---|
| The material writes `oC0 = max(colour * g_exposure.x, 0)` (alpha `g_exposure.w`) and `oC1 = oC0 / g_exposure.y` (alpha `g_exposure.z`), each square-rooted under `ldr_gamma2` (b14) and `hdr_gamma2` (b15) | V | `shaders\shader_templates\_0_0_0_0_0_0_0_0_0_0`, static_per_pixel, slots 97 to 108 |
| Surface 0xd is the LDR target and 0xe the HDR one: the composite samples 0xd as `surface_sampler`, the bloom reads 0xe as `dark_source_sampler` and squares it (`hdr_gamma2`'s inverse) | V | 0x82186130 (`li r4, 0xd`, `bl 0x8217fd48` for sampler 0); 0x82184298 (`li r4, 0xe` into the 0x30 pass); `downsample_4x4_block_bloom` slots 8 to 11 |
| The plain composite reads the LDR target as fetched, linear: it has no `ldr_gamma2` and no square; the depth-of-field variant squares it under `ldr_gamma2` (`exec b142`, `mul r1.xyz_, r1.xyzz, r1.xyzz`) | V (shaders) | `final_composite`, `final_composite_dof` slot 7 |
| The LDR target's format, and whether the plain composite's fetch undoes the gamma in hardware (Xenos PWL gamma) | not traced | |

### final_composite

```text
surface = tfetch(s0, uv).rgb                                    slot 4
bloom   = tfetch(s2, uv * c5.xy + c5.zw)                        slots 3, 5 (bloom_sampler_xform)
c       = surface * bloom.a + bloom.rgb                         slot 7
c       = (dot(c229, (c, 1)), dot(c230, (c, 1)), dot(c231, (c, 1)))   slots 8 to 10, 20 (hue_saturation_matrix; the compiler rotates the rows)
y       = dot(c, 0.333)                                         slot 11
c       = c * |y|^c232.x / y                                    slots 12 to 16 (contrast)
x       = min(c, c3.x)                                          slot 17
oC0.rgb = x * (c3.y + x * (c3.z + x * c3.w)), oC0.a = 1         slots 18 to 20
```

### Its constants (0x82186130)

| Constant | Value | Evidence |
|---|---|---|
| c3, `tone_curve_constants`, the curve on | `k = 1.4938016 / W`; `(1.4938016 / k, k * 1.0041494, 0, k^3 * -0.15)` | `f32`s at 0x82000b3c (0x3fbf34e4), 0x82000b50 (0x3f8087f8), 0x82000b54 (0xbe19999a); the 0 is 0x8202251c; stores to device shadow `+0x17b0` (pixel c3) at 0x82186748 |
| c3, the curve off | `(65535, 1.4938016 / W, 0, 0)` | 0x82000a80 (0x477fff00), 0x8218670c |
| `W` | 1.0 | the `f32` at 0x82737658 (`0x8273762c + 0x2c`), a rasterizer global in `.data`; 0x8216bce0 multiplies the exposure by it too |
| the curve's switch | on: the byte at 0x82737655 is 1 | 0x82184298 passes `lbz r7, 0x29(r26)`, `r26 = 0x8273762c`; .data holds `0x01010000` at `+0x28` |
| c232, `p_postprocess_contrast` | `clamp(p.0x18 + 1 - p.0x1c, 0.01, 10)` in all four | 0x82184304 to 0x82184390 (`stfs` to `+0x2600`); 0.01 at 0x820334a8, 10 at 0x82022850 |
| c229 to c231, `p_postprocess_hue_saturation_matrix` | built by 0x821849e8 from a TLS block (`r13`, `+0x21c`: hue, saturation, a colour) and the screen-effect parameters | written with 0x8217a188 at register 0xe5 (229), 3 registers |
| the screen-effect parameters `p` | zero but `+0x20..0x28` (1, 1, 1) when no screen effect acts | 0x8216aa78 (stores of `f31` = 0 and `f1` = 1, the `f32`s at 0x8202251c and 0x820221fc) |

With `W = 1` the curve is `(1, 1.5, 0, -0.5)`: `1.5 x - 0.5 x^3` for `x` up to 1, slope 1.5 at black and 0 at white. `1.4938016` is `1 / 0.66943`, the scale in `g_exposure.x` ([2026-12-06-exposure-evidence.md](2026-12-06-exposure-evidence.md)): the exposure divides by it and the curve's slope at black gives it back. With no screen effect `p` gives a contrast of 1; whether the matrix is the identity then depends on the TLS block at `+0x21c`, not read (**S**: identity).

### Bloom (not ported)

| Pass | What | Evidence |
|---|---|---|
| `downsample_4x4_block_bloom` | four bilinear taps of the HDR target, squared, averaged, `* g_exposure.y`; `y = dot(c, intensity_vector)`; out `c * max(y - scale.x, y * scale.y) / y`, alpha `y` | its ucode; `intensity_vector = (0.299, 0.587, 0.114)` (`f32`s at 0x82000b2c, 0x82000b18, 0x82000b1c, stored at 0x821845fc); `scale.x = state.0x114 * W * 0.66943 * 2^stops` and `scale.y = state.0x118` (0x82184640) |
| `state.0x114`, `state.0x118`, `state.0x11c` | `cfxs + 0x34`, `+ 0x44`, `+ 0x54` (Guardian: 1.5, 0.1, 0.1), each smoothed by 0x8216bc40 | 0x8216ae48 |
| `bloom_add_alpha1`, `add` | `original * scale + add`, alpha 1; `original * scale * add.a + add`, alpha `add.a`; the scales from `state.0x130..0x150` (`cfxs + 0x64`, `0x74`, `0x84`, colours) and `state.0x11c` | their ucode; 0x82456778 |

The composite multiplies the LDR target by the bloom's alpha and adds its colour; after `bloom_add_alpha1` that alpha is 1.

### g_alt_exposure

0x8216ae48 keeps two more smoothed settings: `state.0x154` from `cfxs + 0xc8` and `state.0x158` from `cfxs + 0xd8`, each from the first tag of the chain whose flags at `+0xc4`, `+0xd4` lack bit 0, else the chain's last (the globals' `cfxs`, `matg + 0x4fc`). Then `state.0x15c = 0x154 + (stops - 0x154) * 0x158` (0x8216b46c to 0x8216b4a8, the stops the same sum 0x8244ccb8 subtracts). So `g_alt_exposure.x = 2^(0x15c - stops)`.

| Tag | `+0xc4` | `+0xc8` | `+0xd4` | `+0xd8` |
|---|---|---|---|---|
| `levels\multi\guardian\guardian` | 0x0011 (passes on) | 0 | 0x0011 | 0.3 |
| `globals\default` (`matg + 0x4fc`) | 0x0011 (last: taken) | 0 | 0x0011 | 0.3 |

On Guardian `g_alt_exposure.x = 2^(-0.7 stops)`: self-illumination draws at `0.66943 * 2^(0.3 stops)` where the lit colour draws at `0.66943 * 2^stops`, 0.30 times it at the 2.5-stop maximum. `disc_guardian_lighting_carries_the_camera_exposure` (h3-convert) checks the values the import reads.

### gamma_correct

`oC0 = c^gamma_power` per channel (log, multiply, exp); 0x822a40a8 draws it with `gamma_power = 0.51282` (1 / 1.95, the `f32` at 0x8205_8b54) into surface 0xa. 0x822a40a8 also runs the composite (0x822a4480); which frames take that path is not traced.

### The luminance measure (not ported)

`exposure_downsample`: taps of a weight map (s1, green) and of the source (s0, alpha) at offsets out to 7 texels, summed with the weights, with `log` and `scale` (c2) at the end and `1e-5` among its literals. Read only in outline: it is the feedback's measure ([2026-12-06-exposure-evidence.md](2026-12-06-exposure-evidence.md), 0x8216b4b8), not drawn here.

### Not traced

- The LDR and HDR targets' formats, and the front buffer's: whether the hardware applies gamma on the composite's fetch or write.
- The TLS block at `r13 + 0x21c` behind the hue and saturation matrix.
- Which frames run 0x822a40a8 (`gamma_correct` at 1 / 1.95).
- `bloom_sampler_xform` (c5) and the bloom chain's blur passes.
