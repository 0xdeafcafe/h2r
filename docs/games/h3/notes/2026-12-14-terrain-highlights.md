# Terrain highlight evidence

## 2026-12-14

Source at `f4aa11735b`. The retail Xbox 360 disc's `riverworld.map` has
`riverworld_cliff_blend` in BSP material slot 24. Layers 0 and 1 select
`diffuse_plus_specular`, layer 2 is diffuse, and layer 3 is off. No cube
is named. The packed render method, template and pixel shader on disc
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
