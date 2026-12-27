# Halo 2's graphics settings on converted Halo 1 levels: measurements

Evidence for [../README.md](../README.md) ("What's left"),
[../assets/sky.md](../assets/sky.md) ("Clouds") and
[gpu-lightmaps.md](../../../engine/native-render/lighting/gpu-lightmaps.md)
("Install").

## 2026-12-06: what each setting reads on Blood Gulch

Commit: `cf1c8b31f8` (the `h2` it built). Method: `h2 play disc/halo2.iso
--level bloodgulch --set game.sandbox=native` on a clone of an imported
store (store converter `1.1.1`), settings `lighting retail, shadows ultra,
reflections full, clouds on, lightmaps rebaked, sun_glare on`, then the
agent API. Reproduce the same way; the calls are named per row.

| Setting | What it needs from the level | What Blood Gulch gave | Call |
|---|---|---|---|
| Lightmaps: Rebaked | a bundle in `<data>/lightmaps/bloodgulch-bsp0/`, baked by the game's queue | queue job `standard`: `file not found: maps/bloodgulch.map` (the baker opened the disc, which has no such map); `source: retail` | `lighting.state` |
| Lighting: Dynamic | a sun bake or a bundle | `the Dynamic lighting row draws retail's lightmaps here: no sun bake is installed for this level` (log) | the play log |
| Sun Glare | the sky's sun, from a sun bake or a bundle | `render.sun` `tag: null` | `render.sun` |
| Shadows (object) | a caster whose lighting sample strength, times its fade, is over 0.09 | no tile planned (`no caster has a tile in any frame so far`); the Warthog is eligible (`obje +0x18` is 0) and lit `ambient (0.09, 0.09, 0.09) primary (0.12, 0.12, 0.12) secondary (0.09, 0.09, 0.09)` from the lightmap at its bound centre | `render.sun_tiles`, `edit.read`, `render.object` |
| Clouds | a `sky-clouds` item naming the map | none: `content/sky` names Halo 2 maps only | the package |
| Reflections | an ocean, a lake or pool template, or an object's environment pass | `native_water: 0 of 0 layer-6 edge materials`; Halo 1 water (`swat`) draws the placeholder | the play log |

The sky's light reads as yaw 10°, pitch 40°, colour (0.906, 0.894,
0.796), power 1.8 (the cache file's bytes at the `sky ` tag, light record
`+0x50` to `+0x6c`): the sun is there for a bake to take.

The clouds' inputs, from `h2 h1 bitmap` and the cache file:
`sky\clear afternoon\shaders\clouds puffy light` is a `schi` of two maps,
`cloud mask` (A8 256², scale 1, still; alpha a ring around a clear centre,
mean 0.209 over the square and 0.266 inside its circle) and `clouds puffy
light` (DXT1 256², scale 6, u slide function 6, period 30 s, scale 1; mean
colour 0.774, 0.791, 0.823). The BSP's world bounds are x 5.91 to 131.9,
y -190.22 to -45.06, z -0.35 to 26.23.

## 2026-12-06: why converted objects drew near black

Commit: the branch that adds `h1_convert::leaf_triangles` (level converter
12). Method: a throwaway Python reader over the Halo 2 disc's
`coagulation.map` and `lockout.map` and an imported
`h1_bloodgulch.map` (store converter `15.16.11`), reading `sbsp +0x2c`
(leaf runs), `+0x4c` (their list) and the collision BSP at `+0x14`.

| Map | Leaves | Leaves with count 0 | List entries | Entries naming -1 | Named node an ancestor of the leaf |
|---|---|---|---|---|---|
| Coagulation | 7,512 | 460 | 24,861 | 2,369 | 22,492 of 22,492 |
| Lockout | 2,313 | 97 | 12,532 | 1,779 | 10,753 of 10,753 |
| Blood Gulch, converted | 8,051 | 8,051 | 0 | | |

Every named node's plane is one of its leaf's 2D reference planes (both
retail maps). Read: the converted level had no leaf runs, so the lighting
ray's structure hit (`0x0014ac60`) found no triangle, every direction
failed, and every object kept the default grey lighting: the Warthog's
`(0.09, 0.12, 0.09)` in the first table. The scenario's `gldf` reference
(`scnr +0x338`) is null on all four maps. Correction, 2026-12-27: the light
build then takes the `gldf` the globals name (`matg +0x180`), which every
retail map has, so retail maps do not take the default arm
([native-objects-host.md](../../../engine/native-render/objects/native-objects-host.md#the-light-over-a-floor)).
