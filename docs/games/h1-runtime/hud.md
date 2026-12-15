# Halo 1's HUD on converted Halo 1 maps

Status: Built. Unit, grenade and weapon HUDs convert; the HUD globals do not. A game run of the whole set is not recorded.
Code: `crates/games/h1-objects/src/h1hud.rs` (conversion), `crates/extensions/game-core/src/{hud,hud_swap}.rs` (the switch), `crates/games/h1-runtime/src/h1_hud_text/` (campaign text and weapon warnings).
Tests: `crates/games/h1-objects/tests/{hud_disc,hud_layout_disc}.rs`, `crates/extensions/game-core/src/hud_swap_tests.rs`.
Switch: the player's HUD choice and the feature `h1-hud` ([switches.md](../../runtime/switches.md)). A third style, Halo 3's, needs no swap (its biped and weapons name its HUDs) and moves the sensor to Halo 3's centre ([hud.md](../h3/hud.md)); `HudSwap::halo3` remains for a shared owner.

Converted Halo 1 maps default to their source unit, grenade and weapon interfaces. The converter records a Halo 1 and a Halo 2 HUD for each owner and the game swaps between them at activation. Everything is built from Halo 1's tags and drawn by Halo 2's HUD code; no retail `nhdt` is copied.

Labels: **E** engine code (`h2 disasm`; addresses are Halo 1's XBE unless marked Halo 2), **V** checked on the owner's discs, **Design** a choice made here.

```text
 h1 unhi / grhi / wphi ─ h1_objects::h1hud ─► nhdt "<name>_h1_hud" / "_h1_weapon_hud"
                                               │ pair (owner, h1 nhdt, h2 nhdt)
 package manifest / <level>.hud.toml ◄─────────┘
        │
 game_core::hud_swap (feature h1-hud) ── at GAME_ACTIVATE ──► owner's HUD references
        │                                                     and the sensor table
 hud::style_for_map(map) = the sandbox the level image was built for
```

Pages: weapon HUDs, zoom and scope in [hud-weapons.md](hud-weapons.md); health in [health.md](health.md); campaign help and objective text in [text.md](../h1/campaign/text.md).

## What converts

`h1hud` turns the unit HUD (`unhi`) into an `nhdt`. The converted player biped (`health_hud::is_player_biped`) names it in every HUD interface (`unit +0x1a0`). The Halo 1 sandbox's multiplayer Elite, the campaign Elite biped (no HUD of its own), is given the multiplayer cyborg's HUD by the build on load (the role ladder's `unit.hud`, the sandbox's kind donor; [multiplayer-sandbox.md](../h1/multiplayer/multiplayer-sandbox.md), "The Elite's HUD"). The HUD's health meter is not the converter's decision: the build on load adds or removes the widget in each player unit's HUD by the sandbox's `health` ([health.md](health.md), "The health meter in the HUD").

| Halo 1 element (`unhi`), in draw order | Widget |
|---|---|
| HUD background `+0x24` | static (skipped when null) |
| shield panel meter `+0xf4` | meter on input 16 (shield) |
| shield panel background `+0x8c` | static, over the meter |
| health panel meter `+0x1e4` | meter on input 17 (body) |
| health panel background `+0x17c` | static (null on the cyborg: skipped) |
| motion sensor background `+0x26c` | static, bottom left |
| motion sensor foreground `+0x2d4` | static, bottom left |

The draw order is the unit HUD's (E `0x000dcf8f`..`0x000dd63b`, each element through `0x000e1830`). Element layout (V): offset (two `i16`) `+0`, scale (two `f32`) `+4`, bitmap `+0x24`, colour `+0x34`, a static's sequence `+0x54`, a meter's `+0x46`. `unhi +0` is the anchor (`u16`).

### Placement

| Rule | Halo 1 (E) | Halo 2 widget |
|---|---|---|
| bitmaps | Halo 1's, converted unchanged (`h1bitmaps`); sprite sheets | a widget draws its sequence's sprite (Halo 2 `0x22ae94`..`0x22aeeb`) |
| meters | A8Y8 luminance ramp under an alpha mask (V) | `ui\hud\shaders\ammo_meter` (`widget_legacy_meter`: fills where the texture's blue is below `hud_input1`) |
| inputs | shield, body | 16 and 17 (`0x13ad48`); type 5 is Halo 2's own shield meter (`0x22aff1`) |
| anchor | `unhi +0`; the sensor uses a stand-in, 2 (`0x000dd5ab`) | Halo 2's corners (`0x1396c7`): 0 top right, 1 top left, 2 bottom left, 3 bottom right, 4 centre |
| offset | inward from the anchor's corner, x negated on a right anchor, y on a bottom one (`0x000e07a0`) | `h1hud::to_halo2_offset` |
| sprite | laid out from that point away from the corner (`0x000e0330`); the registration point is never read | registered at the sprite's corner on the anchor's side (`h1hud::registration`) |
| hiding | n/a | the shield meter's state flags (`h1hud::STATE`); drawn behind HUD_SHOWN (`0x13939b`), so pause, cinematics, Blind and death hide it ([health.md](health.md), "HUD draw and its gates") |

## The switch: one map, both HUDs

A runtime swap, no map variants (**Design**). The HUD reads its `nhdt` datum from the owner's tag every frame, a weapon's from `weap +0x2b4` (E `0x0013b071`), a unit's from its HUD interfaces. Both are loaded tag data, so rewriting the datum before the game starts changes what is drawn.

- `hud::style_for_map` takes the `hud` word of the sandbox the loaded level's image was built for (`game_core::sandbox::loaded`; [asset-store.md](../h1/asset-store.md), "Settings") and resolves it to that game's registered HUD model (`game_registry::hud_model`, [game-capabilities.md](../../dev/game-capabilities.md#health-and-hud-models)). A level served from its own file, or a word with no model, gets the host's (Halo 2's).
- `hud_swap` (feature `h1-hud`) runs before `GAME_ACTIVATE`. It points every recorded owner's HUD references (a `bipd`'s HUD interfaces, a `weap`'s `+0x2b0`) at the HUD of the model's word (`HudSwap::hud_for`), both ways. A target that is not a loaded `nhdt`, or an owner that is not a loaded `bipd`/`weap`, is left alone.
- The pairs come from a package manifest under `<data>/maps`, `[[variant]] hud = [{ owner, halo1, halo2 }]` (`content::HudSwap`), and for campaign levels from `<data>/campaigns/<campaign>/<level>.hud.toml` (`content::LevelHud`).
- The converter records each pair (`h1_objects::convert::Tree::hud_swaps`; `h1_convert::Fresh` keeps the Halo 2 HUD through the prune because no placement names it; `h1_campaign::scenario` remaps the datums for levels).

## Weapon HUDs

Weapon panels, warnings, the scope and counts are in [hud-weapons.md](hud-weapons.md#weapon-huds).

### Zoom level

The zoom-level readout is in [hud-weapons.md](hud-weapons.md#zoom-level).

## Grenades

Halo 1 draws the selected grenade type's `grhi` (E `0x000db3c0`..`0x000db5c1`: the type `[unit +0x2cc]`, its `grhi` from the globals' grenades block `matg +0x128`, `0x44` each, reference `+0x14`), in this order: background `+0x24`, total background `+0x8c`, the count `+0xf4`, the icon `+0x14c`. `Converter::unit_hud` appends all four to the unit's `nhdt` per type, in that order, with the state flags of Halo 2's own grenade background (`h1hud::GRENADE_STATES`; V: `ui\hud\masterchief` widgets 0 and 1, word 0 bit `0x04` frag, `0x08` plasma), so only the selected type shows. Type order is frag, plasma in both. `h1hud::grenade_huds` finds the `grhi`s, `grenade_elements` reads the backgrounds.

```text
 grhi ─┬─ +0x24  background        ─► static widget      (h1hud::grenade_elements)
       ├─ +0x8c  total background  ─► static widget
       ├─ +0xf4  count             ─► one digit widget per cell (h1hud::grenade_digits)
       └─ +0x14c icon overlays     ─► static widget      (h1hud::grenade_overlays)
```

### The count

Halo 1 draws the count as the number element `grhi +0xf4` when its digits byte `+0x138` is not 0 (E `0x000db514`, number draw `0x000e1a60`): digits `+0x44`, flags `+0x45` (bit `0x01` leading zeros, bit `0x04` a glyph cell first), fraction digits `+0x46`, colour `+0x24` of the element. On the disc every count is one digit with leading zeros at (107, 3), colour alpha 255.

Every digit is a sprite of the `hud#` tag's bitmap (`hud#` `+0x00`; the globals' first interface element `+0xb0` names the tag): the number draw hands the bitmap and sequence 0 to the sprite pick `0x000e06f0` with the digit as the sprite index (`0x000e1f8b`..`0x000e1f9f`) and draws it as an element (`0x000e14f0`). There is no shear in the draw: the italic is the art's (V: `ui\hud\bitmaps\combined\hud_counter_numbers`, A8Y8 128 x 128, one sequence of 15 sprites, 0 to 9 the digits, every one slanted). `hud#` holds only sizes: bitmap digit width 12 (`+0x10`), screen digit width 9 (`+0x11`, the cell), x and y offsets 1 and 0, decimal point and colon widths 6 and 6 (V, all maps alike).

| Rule | Halo 1 (E) | Converted (`h1hud`) |
|---|---|---|
| sprite | digit `d` is sprite `d` of sequence 0 | a digit widget (`tags::hud_digit`, [native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md), "Digit widgets") on `digits_bitmap`, `DIGIT_SEQUENCE` |
| cells | `digits` cells, right to left; the pen moves one cell (`hud#` `+0x11`) left after each (`0x000e1fd4`..`0x000e1fee`) | one widget per cell, ones first (`digit_widgets`) |
| start | the ones digit's point: left anchor `+ (cells - 2) * w` (`2.0` at `0x001f0b04`), right anchor none, centre `+ (cells - 1) * w / 2` (switch `0x000e1bd1`) | `digit_offset`, registered at the anchor's corner as an element |
| leading zeros | stops when what is left of the value is 0, unless flag `0x01` (`0x000e1f5d`..`0x000e1f6f`); 0 unpadded draws nothing | the digit widget's pad bit |
| value | the type's count | input `20 + type` (Halo 2's frag and plasma counts) |
| colour | the element's | its alpha in a copy of the bitmap (`Converter::hud_bitmap`), as a static's |

`h1hud::grenade_digits` writes the widgets; a count with fraction digits or a glyph cell (`digits_drawable` false; none on the disc) is a named conversion error. The low-count flash colour (`+0x148`) is not carried, as no colour's RGB is ("Colours" below).

### The icon

The icon is an overlay part at `grhi +0x14c`, laid out as a weapon's overlay element ([hud-weapons.md](hud-weapons.md)): bitmap `+0x14c` (datum `+0x158`), overlays block `+0x15c`, `0x88` each, drawn by the overlay draw `0x000e16b0` after the count (`0x000db54e`..`0x000db5b8`). Each overlay: offset `+0`, scale `+4`, colour `+0x24`, frame rate `+0x44`, sequence `+0x48`, the mask it shows on `+0x4a`, flags `+0x4c` (bit 1 hidden). The draw hands the overlays a mask by the count and the low count `+0x148` (`h1hud::grenade_overlay_mask`):

| Bit | When |
|---|---|
| `0x01` flashing | count at or under the low count |
| `0x02` empty | count 0 |
| `0x04` default | neither |
| `0x08` always | always |

V (Blood Gulch): each `grhi` has two overlays of one sprite of `ui\hud\bitmaps\combined\hud_ammo_type_icons` (frag sequence 2 at (90, 4), plasma sequence 3 at (88, 2)), one shown on flashing, one on default, alike but for the colour's RGB; low count 1. Together they show at every count.

`h1hud::grenade_overlays` makes one static element per look (sequence, offset, scale, alpha) with its overlays' masks together, kept when those show at every count (`grenade_overlay_always`); the converted HUD shows it while the type is selected. A look shown at some counts only, or an animated overlay (frame rate not 0), is a named conversion error; a hidden overlay is skipped.

### Numbers left as Halo 2 text

A Halo 1 number with fraction digits or a glyph cell is a Halo 2 text widget in Halo 2's font (the sniper rifle's range and elevation readouts, [hud-weapons.md](hud-weapons.md)). Halo 2 draws texts in `conduit-13` (E `0x22aa16`; string `0x22a871`, value `0x22ace7`, caller `0x13a63d`), `0x54` bytes in the `nhdt`'s `+0x10` block:

| offset | field |
|---|---|
| `+0x00` | name (string ID) |
| `+0x04` | four inputs (`0x13ad48`); values are `hud_input1`..`hud_input4` |
| `+0x08`..`+0x1b` | state flags, as a bitmap widget's (`0x13ac87`) |
| `+0x1c` | anchor (`u16`) |
| `+0x1e` | flags: 1 draws the number `+0x28` names; 2 pads to two digits, 4 to three; 8 the player's name; else `+0x28` is a text |
| `+0x20` | shader (no shader, no draw) |
| `+0x28` | string ID: `hud_input1` is the first input's value |
| `+0x2c` | justification: 0 starts at the point, 1 centred, 2 ends at it |
| `+0x30`..`+0x32` | font byte for full, half, quarter screen: 0 is the engine's font 6, 1 its font 8 (E `0x22a85b`) |
| `+0x40`, `+0x44`, `+0x48` | offset (two `i16`) for full, half, quarter screen |

Such a text ends where Halo 1's last digit cell does (`h1hud::number_point`). The draw puts the text rectangle's top at the widget's point (E `0x22aa16`, `0x22ac83`); `conduit-13`'s digits have ink on rows 5 to 16 of 21 (V; `h1hud::TEXT_DIGIT_INK`), so the point's y is set to centre that ink on Halo 1's digit rows.

## Scale and anchors

Halo 1 multiplies the draw basis by the two authored floats at `+4` and `+8` (E `0x000e15f4`); placement is separate (`0x000e07a0`) and never scaled, so a scaled sprite keeps its anchor corner and grows away from it.

`h1hud::widget_for` and `weapon_widget` put the factors in `Widget::scale`; `h1hud::nhdt` writes a scaled widget's effects element (scale flag 1, constant functions in the X and Y slots `+0x10`, `+0x24`), which Halo 2 applies about the registration point (Halo 2 `0x22be12`..`0x22beaa`). Scale 1 writes no effects element. In split screen Halo 1 first halves the crosshair basis unless overlay `+0x0c` bit 1 is set (`0xdae8f`); `hud_swap` applies that factor before the native effect.

`h1hud::check_scale` refuses a factor that is not finite or not above 0 (none on the disc). A number's scale is the number draw's (`h1hud::number_scale`: not above 0 is 1.0); weapon numbers pass 0. A grenade count whose factor is not 1.0 is a named conversion error.

### At any aspect

The runtime places a HUD draw in the 640 x 480 frame at the uniform scale `min(w / 640, h / 480)` and pins each corner group to its own window corner ([high-resolution.md](../../engine/native-render/post/high-resolution.md), "HUD and UI"). Halo 1 anchors land on the window's corners (`h1hud::hud_corner`), offsets stay Halo 1 HUD pixels, and a sprite's size, scale included, is `size * scale / 480` of the window height. `h1hud::halo1_screen_rect` and `halo2_screen_rect` model both; tests compare them.

## Colours: alpha only; the motion sensor

Halo 1 tints every element with its colour (ARGB `+0x34`), alpha included (E `0x000e1830`). Halo 2's `widget_gradient_flash` takes its colours from its own constants and keeps the texture's alpha (`a = t0.a * c0.a`). The converter therefore carries the alpha only: a static element whose colour alpha is under 255 draws a copy of its bitmap with every texel's alpha scaled (`h1hud::scale_alpha`, `Converter::hud_bitmap`, `<bitmap>_alpha_<aa>`).

The copy has no Halo 1 bitmap of its name, so the object stage stores it as `halo1\<name>.bitm` with the HUD that names it (`to_store::put_tree`), including a campaign unit HUD, which the level conversion does not build with the same colours. A copy that does not build is a named conversion error with the map and the bitmap, never a missing key.

- Formats with an alpha byte (A8, A8Y8, A8R8G8B8) scale in place.
- The rest (block-compressed, 16-bit, no alpha), among them the motion sensor's, decode with `h1bitmaps::decode_image` and are written as linear A8R8G8B8, top level only, 64-byte row pitch (`h1hud::alpha_scaled_argb`), as retail Halo 2 HUD bitmaps are (E: `grenade_bkd`).
- The sensor background is a faint disc at `0x28/255`.

Halo 1's colour RGB would need a `shad` per colour reaching the pixel shader's last-stage `c0`; which `colors` entry or binding feeds it is not established ([shader-instances.md](../../formats/tags/shader-instances.md), E `0x0001717b`).

## The motion sensor's centre

Halo 2's `nhdt` does not place the sensor's blips: the retail sensor is bitmap widgets 5 and 7 (`motion_sensor`, anchor 2, offset (-1, -84)). The game draws the blips (`0x1a2823`) around a point of its own (E `0x00139614`..`0x00139685`): anchor 2 plus an entry of the table at `0x47ff40` (`.data`), two `i16` each: (41, -42) fullscreen, (31, -31) half and quarter screen (V), the centre of the 83 x 83 background.

Halo 1 draws its sweep and blips (`0x000da1e0`) around the point `unhi` sensor placement `+0x35c` gives, placed by `0x000e07a0` from a bottom-left stand-in anchor (E `0x000dd658`..`0x000dd691`). `h1hud::sensor_centre` turns it into the table's terms (y up from the bottom); the converter records `hud_sensor = [x, y]` in a package's `[[variant]]` and `sensor` in a level's `.hud.toml`.

`hud_swap` writes it into all three table entries at each activation while Halo 1's HUD is shown, and at every other activation puts back what the table held before its first write (`hud_swap::Sensor`).

## Layout: where each element lands (`hud_layout_disc`)

Both games lay a sprite out the same way. Halo 1 (`0x000e07a0`, `0x000e0330`): the point is the offset negated across on a right anchor and down on a bottom one, the sprite spans `[0, w]` or `[-w, 0]` across and `[0, h]` or `[-h, 0]` down by the anchor, its size the sprite's bounds times its image's size (`h1hud::halo1_rect`). Halo 2 (`0x22aff1`): the registration (fractions of the sprite) lands on the anchor point plus the offset (`h1hud::halo2_rect`). Both use a 640 x 480 frame; the corners differ (Halo 2's are the safe area's), which moves a corner group together and nothing within it.

The disc test checks the two rectangles equal for every element of every unit HUD, both grenade HUDs and every converted static and meter of Blood Gulch's weapons.

### Shield over health

The cyborg's shield meter sprite (122 x 31) and health meter (88 x 14) overlap as rectangles in Halo 1 too, but no texel shows in both (V). Halo 2's legacy meter shader shows more: its alpha is the texel's alpha plus, on the filled side, its green (`h1hud::legacy_meter_alpha`; V: `ammo_meter`'s combiners). Halo 1's A8Y8 meter sprites carry a luminance ramp under the clear parts, so with both meters full 849 texels would show both (297 on `cyborg_mp`).

Each meter gets its own copy, `<bitmap>_meter`, with every clear texel's colour made black (`h1hud::clear_meter_colour`; other formats decode to linear A8R8G8B8 first). A8Y8 sprites are rewritten as linear A8R8G8B8, and the green of every partly covered texel (alpha 1 to 254) is cut to 0 (`h1hud::soften_meter_edges`): the shader adds green to alpha and saturates, which made an anti-aliased edge opaque (the ammo bullets drew stair-stepped). Opaque texels are unchanged, and the alpha Halo 1 shows is the sprite's own. Weapon meters get the same copy.

The health meter a build adds to the Halo 2 and Halo 3 HUDs ([health.md](health.md), "The health meter in the HUD") uses the same rule on purpose: a segment keeps a quarter of its opacity in the alpha and the rest in the green, so an unlit segment shows dim and a lit one whole. It wraps its shield plate one clear texel off the plate's outline, so no texel shows in both.

## The HUD globals (`hudg`): not converted

Halo 2's `hudg` is Halo 1's with Halo 2's additions from `+0x3f8`; a 16-byte Halo 1 reference becomes 8 bytes, so offsets drift by 8 per reference. Compared byte for byte on the discs (V: Blood Gulch's `ui\hud\default` against ascension's, lockout's, 01a's and `shared`'s), the colours, message timing, multiplayer and damage settings are already alike and the one sound both read is null on both. What differs:

| Halo 1 | Halo 2 | What | Halo 1 / Halo 2 |
|---|---|---|---|
| `+0x2d0` | `+0x290` | motion sensor range (E `0x000da21a` / `0x001a26e2`) | **20.0 / 8.0** |
| `+0x2d4` | `+0x294` | movement threshold (E `0x000d97b5`: speed squared / `0x001a1deb`: speed, non-units only) | **0.0002 / 0.03** |
| `+0x90` | `+0x80` | one message time | 1.35 / 1.1 |
| `+0x150`, `+0x160` | `+0x118`, `+0x120` | waypoint arrow bitmap and list (10 / 15; Halo 2 `0x0024dacb`) | Halo 2's own assets |
| `+0x338` | `+0x2f8` | damage indicator bitmap | Halo 2's own asset |
| `+0x94`..`+0xc4` | `+0x84`..`+0x9c` | item and icon messages | campaign event text rebuilds them ([text.md](../h1/campaign/text.md)) |

Not converted because:

- `hudg` is one tag for the whole game (Halo 2 keeps it at `[0x00510c94]`, E `0x00191764`), not a HUD's, while the style is the player's run-time choice. Halo 1's values would have to be written at activation like the sensor centre.
- The range alone is not Halo 1's sensor: Halo 1 draws a blip at `distance * scale / range` pixels (`0x000da209`), Halo 2 at `(distance / range + 1) * 32` in a 64-wide grid (`0x001a27d0`) that its draw (`0x001a28ac`..`0x001a2917`) scales by a factor not read.
- The sweep is not carried; the blips keep Halo 2's radius and background size, only the centre is Halo 1's.

## Tests

| Command | Checks |
|---|---|
| `cargo xtask test -p tags hud_digit` | a digit widget's special type and the digit each place draws |
| `cargo xtask test -p hud-kit-core walk` | a digit widget draws its place's digit as that sprite, nothing past the value unpadded, a refusal on too few sprites |
| `cargo xtask test -p h1-objects --lib h1hud` | grenade count digits and their cell offsets per anchor; the grenade icon's overlay masks; weapon meter sources, padding, selectors, zoom and screen flags, dormant entries, placement, native scale and flash data; each anchor against its corner at 4:3 and 21:9; scaled element size; the scale effect |
| `cargo xtask test -p game-core hud_swap hud::` | the swap both ways on bipeds and weapons, other HUDs left alone, refused targets, campaign tables, the sensor table both ways |
| `cargo xtask test -p h1-runtime h1_hud_text::weapon` | warning predicates, clock transitions, input transfer, draw frame |
| `H1_ISO=... cargo xtask test -p h1-objects --test it hud_disc:: -- --ignored` | every `unhi` reads with sprites; every `wphi` chain (`weapon_huds_read --nocapture` prints them); grenade HUDs |
| `H1_ISO=... H2_DISC=... cargo xtask test -p h1-objects --test it hud_layout_disc:: -- --ignored` | every element's Halo 2 rectangle against Halo 1's; shield and health meters sharing no shown texel; grenade and weapon count digits at Halo 1's digit points for every digit sprite (`grenade_count_digits_stand_where_halo1_draws_them`, `weapon_ammo_digits_stand_where_halo1_draws_them`); the grenade icons (`grenade_icons_stand_where_halo1_draws_them`); scope masks; ammunition type icons; `every_retail_weapon_hud_element_is_placed` |

## What a game run should show

On a converted Halo 1 map in the Halo 1 sandbox, or a Halo 1 campaign level:

- Shield and health bars top right; the shield drains from the right and the health bar likewise; with the shield full, only the shield bar's shape is lit.
- Motion sensor frame bottom left; ammunition counter top left in Halo 1's slanted digits inside the panel, with Halo 1's leading zeros; the selected grenade type's indicator right of it with its icon and its count in the same slanted digits.
- Crosshair centred; "Reload", "No ammo" and "Battery depleted" as in [hud-weapons.md](hud-weapons.md); the whole HUD hides in the pause menu, under Blind and in cinematics.
- An element off Halo 1's place points at how Halo 2 scales HUD pixels to the screen.

## What's left

| Item | State | Where |
|---|---|---|
| Colour RGB of elements | not carried; alpha only | "Colours" above |
| `hudg` values (sensor range and threshold, message time) | not converted | "The HUD globals" |
| Motion sensor sweep and range | Halo 2's blips and radius | "The motion sensor's centre" |
| Grenade low-count flash colour (`+0x148`, the icon's flashing overlay) | not carried; alpha only | "The count", "The icon" |
| HUD swap for store-built levels | pairs come from package manifests and campaign `.hud.toml` only, not the sandbox rows | [asset-store.md](../h1/asset-store.md), slice 7 |
| Game run of the whole HUD set | not recorded | [notes/hud.md](notes/hud.md) |
