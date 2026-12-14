# Terrain highlight evidence

## 2026-12-14

Source at `f4aa11735b`. The retail Xbox 360 disc's `riverworld.map` has
`riverworld_cliff_blend` in BSP material slot 24. Layers 0 and 1 select
`diffuse_plus_specular`, layer 2 is diffuse, and layer 3 is off. No cube
is named.

The packed render method, template and pixel shader on disc
give the [terrain equations](../materials.md#the-terrain-family).

| Entry point | Slots | Observation |
|---|---|---|
| albedo | 17, 22–23, 34, 36, 50, 52, 57–58 | The weighted base and detail products include alpha. The global tint and 4.59479 multiply RGB only. |
| static_per_pixel | 44–77 | Power and Fresnel divide by the specular weight plus 0.001. The numerators add 0.001 and 0.005 respectively. The two light gains accumulate coefficient times contribution per channel. |
| static_per_pixel | 103, 105–128 | Sampler 10 supplies the albedo. The dominant term tests the eye and light against the surface normal and uses the normalized Phong lobe. |
| static_per_pixel | 129–146 | RGB SH evaluated along the reflection supplies the area response. Fresnel tint and albedo alpha multiply both terms before adding diffuse. |

For comparison, slot 23 (`riverworld_ground_cliff`) has coefficient 0.2,
power 22, area 0.8 and analytical 0.5 in channel 0. Slot 26
(`riverworld_ground_snow`) has 0.5, 1, 0.1 and 1 in channel 3.

Reproduce the two entry points with the Halo 3 disc configured.

```sh
H3_UCODE_MAP=riverworld H3_RMTR_UCODE_OUT="$TMPDIR/riverworld-rmtr.txt" scripts/agent-build cargo xtask test --disc -p h3-map -E 'test(disc_the_level_rmtr_pixel_shaders_disassemble)'
```

## Layer weights

`terrain_specular.wgsl` evaluates one lobe about the reflection of the mixed normal. A page or vertex stream supplies the four SH rows. Here `q` keeps only the `diffuse_plus_specular` channels of `w`.

```text
mask       = sum(w * base.a * detail.a)
power      = (0.001 + dot(q, specular_power)) / (0.001 + sum(q))
steepness  = (0.005 + dot(q, fresnel_curve_steepness)) / (0.001 + sum(q))
F0         = sum(q * mix(specular_tint, albedo, albedo_specular_tint_blend))
F          = mix(F0, 1, (1 - saturate(N.V)) ^ steepness)
area       = dot(q, specular_coefficient * area_specular_contribution)
analytical = dot(q, specular_coefficient * analytical_specular_contribution)
highlights = mask * F * (area * reflected_SH / pi + analytical * direct)
```

The reflected SH term uses the full RGB constant and first band along the reflection. The direct term uses the dominant light times `(power + 1) / (2 pi) * max(R.L, 0)^power` on front-lit, front-facing surfaces. Both terms replace the authored sun with the visible moving sun, sharing the diffuse shadow sample.

The five layer scalars at `0x640` share storage with nonterrain scrolls. Extras bits 12 through 15 select specular channels. The shared `TerrainEnv` rows carry tint and steepness even without a cube. The batch packs the channel mask, powers and scaled light strengths into the four vectors used by other families for self-illumination.
