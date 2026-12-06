# Halo 3 dynamic lights and object probes: retail evidence

Date: 2026-12-06. Branch: the h3 dynamic lighting lane, from master `87654d8475`.
For [dynamic-lighting.md](../dynamic-lighting.md).

Labels as in [materials.md](../materials.md): **D** read from the disc's
data or microcode, **X** read from the Halo 3 XEX (Ghidra project `h3`),
**S** a stand-in of ours.

## The `dynamic_light` pixel shader (**D**)

Source: Guardian's most-used `rmsh` option set
(`albedo=default bump_mapping=standard specular_mask=specular_mask_from_diffuse
material_model=two_lobe_phong environment_mapping=dynamic`, template
`shaders\shader_templates\_0_1_0_1_2_2_0_0_0_0`), `compiled_shaders[4]`
(entry point `dynamic_light`), disassembled with the Xenos microcode reader.

| Constant | Name in the shader's table | Use |
|---|---|---|
| `c0` | `g_exposure` | `.x` scales the sum |
| `c5` | `p_dynamic_light_gel_xform` | the gel's projection |
| `c16` | `camera_position_ps` | the specular arm's eye |
| `c18`..`c21` | `simple_lights` | one light |
| `c98` | `diffuse_coefficient` | scales the diffuse |
| `b13` | `dynamic_light_shadowing` | turns the 9-tap shadow lookup on |

The diffuse arm, `l` the unit vector to `c18.xyz`, `d²` its squared distance:

```
A = max(c21.x / (d² + c18.w) + c21.z, 0)
  * (max(dot(l, c19.xyz) * c21.y + c21.w, 0) ^ c20.w + c19.w)
out = max((c20.rgb * A * gel * (n . l) * albedo * c98 + specular) * c0.x * shadow, 0)
```

The pass reads the albedo and normal render targets (Halo 3 draws one quad
or volume per light over the deferred targets). The specular arm uses
`c99`..`c102` and the two-lobe Phong of the static pass.

## The object probe ray (**X**)

| Address | What it holds |
|---|---|
| `0x8215ca08` | the object's lighting sample; calls `0x8215cee8` and `0x8215d3a0` |
| `0x8215cee8` | the rays: the first from the sphere centre plus `(0, 0, Rs)` straight down `10 Rm`; the first hit is taken |
| `0x82022838` | `.rdata` 0.05: `Rs = max(R, 0.05)` |
| `0x82022db8` | `.rdata` 0.4: `Rm = max(R, 0.4)` |
| `0x82022850` | `.rdata` 10.0: the length factor |
| `0x8244ec60` | the temporal cache: resamples every 2 to 60 ticks by the object's `f1`, blends old to new with a step floor of 0.08 |
| `0x82170c98` | `scale = max(1, floor / max(Σ |lum| of the first four coefficients, 0.001))` |
| `0x82149a20` | the floor at record `+0x200`: −1 (off) by default, else `sqrt(table[type] / f1)` |

Object types 0 and 6 cast more rays along the object's own −up; flag
variants cast 2 or 9. Objects are hit as well as the BSP. A miss falls back
to the cluster's probes or the cache's last value. `.rdata` starts at
`0x82000400`.

## PRT (**D**)

The converter stores no PRT stream (vertex declarations 9, 10 and 11;
[objects.md](../objects.md)), so there is nothing for a PRT ambient term to
read. Porting it means carrying the streams first.

## Reproduce

The shader: `h3-map` over `disc/halo3.iso`, Guardian's `rmsh` shaders grouped
by option set, `compiled_shaders[4]`'s microcode through the Xenos microcode reader
([xenos-ucode.md](../../../formats/xenos-ucode/xenos-ucode.md)). The XEX: open the
Ghidra project `h3` at the addresses above.
