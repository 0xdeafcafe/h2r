# Halo 3 damage and empty shield feedback: evidence (2026-12-15)

What Halo 3 draws beyond the HUD's plates when the player is hit or the shield is empty. This backs "Meters" in [hud.md](../hud.md#meters).

Sources:
- `disc/h3x/midship.map` and `lockout.map`: every `chdt`, `ui\chud\globals` (`chgd`), the `drdf` tags, and the pixl tags `rasterizer\shaders\chud_directional_damage` and `chud_directional_damage_apply`.
- The epi3 tag store's raw `shield_flash_bleed`.

Base: `rush/00c80e1b` at `6dfa503046`.

Reproduce: the reads came from a scratch Go reader of the map's tag index and the Xenos microcode, outside the tree and not kept. It reads blocks at the `chdt.txt`, `chgd.txt` and `drdf.txt` offsets (`crates/games/h3-map/src/defs`).

## The HUD tags

Every `chdt` on both maps was searched for widgets that react to damage or an empty shield: anything on `non_weapon_flash`, on the inputs `shield_amount` or `shield_recent_damage`, or on the `flashes` sort layer.

| HUD | Widget | Draws |
|---|---|---|
| `spartan`, `elite`, `monitor` | `shield_meter` / `meter`, `border` (and `_small`) | the plate: the empty part and the border swing to `flash` on `shields_out` ([2026-12-15 shield note](2026-12-15-shield-empty-evidence.md)); `meter_shield` also lights the part `shield_recent_damage` names |
| `spartan` | `shield_meter` / `flahsy`, `flahsy_small` | the glow below |
| `elite` | `shield_meter` / `flahsy`, `flahsy_small` | the same glow from `elite_shield_flash_bleed`: layer `flashes`, origin (1.02, -1), offset (0, -28), scale (2, 1.4) (`_small` (1.75, 1.2)); colour outputs c and d `crosshair_enemy` (`#f50633` in the Elite's `hud_globals` set, `#f60606` in the default) |
| `monitor` | `shield_meter` / `flahsy` | `monitor_shield_flash_bleed`, the same states |
| weapon HUDs | `warning_flashes_*` (`red_flash`, `elite_corner_flash`) | ammo, battery and heat flashes on `weapon_flash`; not damage |

No other widget is gated on damage. There is no full-screen or screen-edge sprite in any `chdt`.

## The glow (`flahsy`, Spartan)

| Field | Value |
|---|---|
| bitmap | `ui\chud\bitmaps\shield_flash_bleed`, 200 x 96, one sprite; R 0, G and B 1, alpha from 0 at the outer end and top up to `0x2b` (0.17) along the bottom towards the mirrored side |
| flags | `mirror_horizontal`: drawn again flipped across its point |
| placement | parent `shield_meter` (`top_center`, origin (0, -1)); origin (1.02, 0), offset (0, -15), scale (1.7, 1): 680 x 96 virtual pixels across the bar |
| states | `window_state` 0x7f, `unit_misc_state.shield_available`, `non_weapon_flash.shield_empty` |
| animations | active `invisible`; flashing `shields_out` (0 to 1 in 150 ms and back) |
| render | `meter` (`chud_meter`), input a `shield_amount`; custom colour a `#ff1111` on all six outputs; scalar a input a, b the flash, c custom a (1), d custom b (0.1) |

`chud_meter` reads a texel as unfilled where `255 B - sa >= 0.5`. Blue is 1 everywhere, so every texel is unfilled. An unfilled texel draws `(1 - sb) cC + sb cD`, here `#ff1111`, at alpha `((1 - sb) sd + sb sc) A` = `(0.1 + 0.9 flash) A`. So the glow peaks at 0.17 alpha.

## The directional damage flash (no widget)

Halo 3's hit feedback is the `damage_response` (`drdf`) each `damage_effect` names. It has a full-screen flash, motion blur and a directional flash. On these maps every full-screen flash has intensity 0. The directional flash is what shows:

| `globals\damage_responses\` | Class | Duration (s) | Fade | Size | Inner | Outer | Colour (a, r, g, b) |
|---|---|---|---|---|---|---|---|
| `impact_bullet_slow` (assault rifle, magnum, spiker) | shielded | 0.5 | early | 0.35 | 0.4 | 0.05 | (0.5, 0, 0.5, 0.75) |
| | unshielded | 0.5 | early | 0.35 | 0.4 | 0.05 | (0.5, 0.9, 0, 0) |
| `impact_bullet_fast` (battle rifle) | both | 0.6 | early | 0.35 | 0.4 | 0.05 | as above |
| `impact_sniper` | shielded / unshielded | 0.75 / 1 | early | 0.4 | 0.45 | 0.05 | alpha 1 |
| `explosion_small`, `_large` | both | 1.2 | early | 0.5 | 0.35 | 0.1 | alpha 1; motion blur 1 to 1.25 s |
| `collision_melee` | both | 1 | early | 0.3 | 0.5 | 0.3 | alpha 0.5 |

Shielded hits flash blue `(0, 0.5, 0.75)` and unshielded ones red `(0.9, 0, 0)`. Halo 3 draws the flashes in its HUD pass, through two pixel shaders:

- **`chud_directional_damage`** reads four flash slots, `chud_screen_flash0..3_color` and `_data` (c34 to c41). For each slot:
  - `d` is the pixel's distance from `data.xy` and `x = max(1 - d / data.z, 0)`.
  - `w = (1 - cos(pi x)) / 2`.
  - The alpha is `w * color.a + (1 - w) * data.w` and the RGB is that alpha times `color.rgb`. A slot whose `data.z` is 0 or less adds nothing.
  - The slots add up, and the sum is scaled so its alpha is at most 0.3.
- **`chud_directional_damage_apply`** multiplies that by the HUD microtexture: `chud_globals` `directional_damage_microtexture`, `chud_microtexture`, at `directional_damage_micro_scale` 48.

Not read: how `default.xex` turns a hit's direction, `size`, `inner_scale` and `outer_scale` into `data.xy`, `data.z` and `data.w`. `chud_globals` also names `damage_arrow_reference`, `ui\chud\bitmaps\chud_directional_arrow`; what draws it is not read.

## Halo 2's damage markers

Halo 2's `hudg` has damage marker fields (`+0x2d0` offsets, `+0x2f8` the
atlas, `+0x300`, `+0x302` sequences, `+0x304` tint). Every load of the
`hudg` pointer `[0x00510c94]` in `.text` was listed (`h2 disasm` over the
section from `0x00012000`): none reads `+0x2d0..+0x304`. Halo 2 draws no
directional damage marker and keeps no hit history for one. The HUD's
indicator group at `0x00200462` draws nine icons from `+0x404`; it is not
damage.

On the converted maps a hit's `jpt!` carries Halo 3's full-screen flash
at its intensity, 0, so no full-screen flash draws for it.

The glow built from these readings: [hud.md](../hud.md#damage-glow).
