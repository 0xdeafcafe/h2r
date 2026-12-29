# Halo 3 water: the settings of the three multiplayer waters

Evidence for `crates/games/h3-water`, which holds these numbers for Halo 3 water a person lays on another level ([water.md](../../../engine/native-render/water.md#halo-3s-water-elsewhere)). Tags: **V** read from data, **S** supposed.

Source: the owner's `halo3.iso` (Xbox 360), as `h3_convert::water::look` and `ripples` write it into the imported water packs of `zanzibar`, `riverworld` and `deadlock`. Taken at commit `93f483cbb1`. No picture is in the repository.

Reproduce, with the disc:

```sh
H3_ISO=disc/halo3.iso cargo xtask test --no-ledger -p h3-water --disc
```

`disc_every_value_is_the_tag_s` reads each `rmw ` and `rwrd` off the disc and compares every number, pick and map.

## The settings

**V.** The numbers are the rows of `h3_water::looks`, one to one; Valhalla's equal [the shader note](2026-12-06-water-shader-evidence.md)'s. These set the three apart:

| Value | Last Resort (`zanzibar`) | Valhalla (`riverworld`) | High Ground (`deadlock`) |
|---|---|---|---|
| watercolor, bankalpha, global_shape | pure, paint, depth | texture, depth, paint | texture, paint, depth |
| wave tiles, x and y | 2.31, 1.78 | 1, 3 | 1.7779, 1.7779 |
| wave height, main and second | 0.5, 0.5 | 0.5, 0.6 | 0.3, 0.3 |
| choppiness | 2, 1, 0.5 | 1, 0.5, 0.4 | 5, 3, 3 |
| seconds a loop | 2, 1.8 | 0.8, 1.2 | 1.537, 1.137 |
| murkiness | 200 | 3 | 12 |
| reflection coefficient | 15 | 600 | 30 |
| Fresnel coefficient | 0.1 | 0.1 | 0.15 |
| amplitude of every vertex | 3.8115 | 3.1776 | 2.5159 |

**S.** The amplitude is about the world units a tile of the texture coordinates covers: the mean triangle of the three has 4.07, 3.19 and 2.81. `Settings::placed` sizes the waves by it.

## The ripples

**V.** The three `rwrd` tags are the same bytes at each of the 44 places the disc has them. A root is 0x4c bytes:

| Offset | Value | small | medium | large |
|---|---|---|---|---|
| 0x00 | flags (1 drifts, 2 swings, 4 foams, 8 foam in world units) | 1 | 1 | 1 |
| 0x04 | radius at the start | 0.05 | 0.15 | 0.2 |
| 0x08 | height at the start | 0.01 | 0.06 | 0.06 |
| 0x0c | speed it widens at | 0.3 | 0.6 | 1 |
| 0x10 | speed bias | 1 | 1 | 1 |
| 0x14 | scatter | 0.01 | 0.15 | 0.1 |
| 0x18, 0x1c | longest and shortest life | 0.2, 0.1 | 1.3, 0.4 | 2, 0.5 |
| 0x20 | share of its life it rises for | 0.1 | 0.1 | 0.1 |
| 0x24, 0x26 | curves of the rise and the fall (u16) | late, early | late, early | late, early |
| 0x28, 0x2c | swing: turning, repeats along the radius | 0, 0 | 0, 0 | 0, 0 |
| 0x30, 0x34, 0x38 | shapes from and to, their curve (u16, 2 bytes unused) | 1, 2, linear | 1, 2, linear | 1, 2, linear |
| 0x3c to 0x48 | foam: radius, fade distance, seconds, curve (u16, 2 bytes unused) | 0 | 0 | 0 |

The five `liquid_thin_water` materials each name small, medium and large for their three sizes.

## The pictures

**V.** Means and standard deviations of level 0, in bytes. The stand-ins (`h3_water::stand_in`) are held to them, and its tests assert it.

| Map | Red | Green | Blue | Alpha |
|---|---|---|---|---|
| waves (`wave_test1_displ_water`) | 127.5, 34.8 | 127.5, 42.8 | 127.5, 40.4 | 255 |
| slopes (`wave_test1_slope_water`, biased by 128) | 191.5, 16.7 | 191.5, 19.6 | 0 | 255 |
| foam (`wave_foam`) | 195.1, 24.7 | 191.2, 26.6 | 187.7, 29.3 | 167.2, 41.0 |
| Last Resort's cube | 73.2, 18.4 | 97.8, 14.9 | 119.1, 16.2 | 12.7 (median 11, the sun 255) |
| ripple shapes, lowest to highest | 28 to 221, 21 to 242, 39 to 225 | the same | the same | 255 |

A colour map painted for its own shore is not carried over. Its mean is, linear: Valhalla 0.0031, 0.0158, 0.0183; High Ground 0.0557, 0.0920, 0.1033.
