# Halo 3 HUD: the empty shield (2026-12-15)

What "Meters" in [hud.md](../hud.md) and "Empty shield warning" in [native-hud-overlay.md](../../../engine/native-render/ui/native-hud-overlay.md) rest on: what Halo 3 draws while the shield reads zero. Read from retail Heretic (`midship.map`), tag `ui\chud\spartan` (`chdt`) and the `chad` tags it names. Base: `f3c9fdf9e4`.

Reproduce: decode `ui\chud\spartan` through `h3_map`'s `chdt` definition (`crates/games/h3-map/src/defs/chdt.txt`) and read collection 1, `shield_meter`. A `chad` tag has no definition; it was read by hand at the offsets under "The animation". Method here: a Go program outside the tree that walks the map's tag index and prints those blocks.

## The widgets

Collection `shield_meter`, shown on `unit_misc_state` bits 7 and 15. Every widget below is shown on bit 15 and carries `non_weapon_flash` bit 1 (the shield is empty) with `flashing_animation` `ui\chud\animations\shields_out`. The `_small` copies (window state 7) hold the same values at scale (0.75, 0.8).

| Widget | Bitmap | Shader | Rest animation | Custom colours a..d | Scalars a..d |
|---|---|---|---|---|---|
| `flahsy` | `ui\chud\bitmaps\shield_flash_bleed`, mirrored | 1 (`meter`) | none | `#ff1111`, `#032037`, `#66bcff`, 0 | 1, 0.1, 0, 0 |
| `border` | `ui\chud\bitmaps\shield_border` | 3 (`meter_shield`) | `shield_dimming` | 0, `#032037`, `#66bcff`, 0 | 2, 1, 0.7, 1 |
| `meter` | `ui\chud\bitmaps\shield_meter` | 3 (`meter_shield`) | `shield_dimming` | 0, `#032037`, `#66bcff`, `#ffffff` | 2, 0.2, 0.7, 1 |

What each shader is given:

| Widget | Colour outputs a..e | Scalar outputs |
|---|---|---|
| `flahsy` | custom a (`#ff1111`) on all | a the shield amount, b the flash animation, c 1, d 0.1 |
| `border` | the highlight (`#5da9ff`) on a..d, the `flash` colour (`#f02525`) on e | a the shield amount, b the recent damage, e the flash animation |
| `meter` | secondary background, custom c, custom d, custom b (`#032037`), `flash` | the same as `border` |

- `meter_shield` draws the part past the fill as `(1 - e) * colour d + e * colour e`: the meter's empty part goes from `#032037` to `#f02525` with the flash, and the border, whose four colours are one, from `#5da9ff` to `#f02525`.
- `flahsy` is a glow around the bar: placed from its parent at origin (1.02, 0), offset (0, -15), scale (1.7, 1). Its alpha runs from scalar d (0.1) to 1 with the flash.
- The overshield layers (`meter_sup2..4`) have no flash state.

## The animation

`ui\chud\animations\shields_out` (`chad`):

| Field | Offset | Value |
|---|---|---|
| flags | `+0x00` | bit 2: loops there and back |
| flash track | `+0x40`, keys of 8 bytes (time in ms, value) | (0, 0), (150, 1) |
| alpha track | `+0x34` | none |
| period | `+0x58` | 150 ms |

The flash amount rises 0 to 1 in 150 ms and falls in 150 ms: a 0.3 second cycle. `shield_dimming`, the rest animation of `border` and `meter`, holds alpha 0.6.

## The converted HUD before the flash was ported

Frames of the Halo 3 HUD on a `health: halo1` build at `47d8014700`, shield at 0 for 141 ticks: an empty border in its resting blue with a faint brown-red wash inside, and no change between frames. The walk tinted the unfilled ramp (a quarter of the lit opacity) from `#602525` to `#f02525` over 0.6 seconds and left the border alone.
