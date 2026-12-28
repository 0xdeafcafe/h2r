# Halo 3's HUD on Halo 2's HUD path

Status: Partly built (slice 13 of [import.md](import.md)). `chdt` and `chgd` read as typed tags; the player's and each weapon's HUD plan into Halo 2 `nhdt` widgets laid out as Halo 3's 4:3 view (shield meter at the top centre, grenades side by side at the top left, tracker at the bottom left, weapon panel at the top right, crosshair at the aim point); `h2 import halo3` stores them; the Spartan's biped and the Halo 3 weapons name them; the motion sensor's blips move to Halo 3's centre under the `halo3` HUD; the scoreboard is Halo 3's art fed as Halo 2's, named by the `halo3` sandbox's multiplayer globals. Static sprites and crosshairs draw baked in Halo 3's colours at rest. Weapon scopes keep their zoom gates. Widgets keep their wield gates, and a single crosshair splits at the aim while dual wielding. The shield pulses red when empty. Original meter and text colours, animation tags, overshield layers and messages remain unimplemented.
Code: `crates/games/h3-map/src/defs/{chdt,chgd}.txt` (typed tags), `crates/games/h3-convert/src/hud.rs` (read, plan, write), `crates/games/h3-convert/src/characters.rs` (`spartan_biped` names the player HUD), `crates/games/h3-assets/src/ramp.rs` (meter ramps), `crates/games/h3-import/src/h3_store_hud.rs` (the import step), `crates/engine/render-bridge/src/native_hud/{grenades,charge}.rs` (the grenade and charge seams), `crates/engine/sim-objects/src/hud_aux.rs`, `crates/engine/sim-objects/src/recent_hits.rs`, `crates/engine/hud-kit-core/src/damage_glow.rs`, `crates/engine/render-bridge/src/native_hud/damage_glow.rs` and `crates/games/h3-render/src/damage_glow.rs` (the damage glow), `crates/extensions/game-core/src/{hud,hud_swap}.rs` (style, sensor centre), `cargo xtask gen h3-def` (plugin to definition file).
Tests: `h3-map/src/tag_tests.rs` (`disc_guardian_hud_tags_say_what_the_hud_is_made_of`), `h3-convert/src/hud_tests.rs`, `h3-convert/src/characters_tests.rs`, `h3-assets/src/ramp.rs`, `game-core/src/{hud,hud_swap_tests}.rs`.
Switch: the sandbox file's `hud` ([asset-store.md](../h1/asset-store.md), "Settings"); no new environment switch.
Evidence: [notes/2026-12-06-hud-evidence.md](notes/2026-12-06-hud-evidence.md).

Halo 3's HUD is converted to Halo 2 `nhdt` tags and drawn by Halo 2's own HUD code, the way [Halo 1's](../h1-runtime/hud.md) is. No HUD code of Halo 3's runs.

```mermaid
flowchart LR
  chdt[chdt: widget collections] --> read[hud::read: Chud]
  chgd[chgd: views, anchors' step, sensor origin] -.constants.-> plan
  read --> plan[plan_unit, plan_weapon: Pieces + losses]
  plan --> nhdt[hud::nhdt: h1hud::Widget per piece]
  bm[halo3 bitmaps in the store] --> nhdt
  nhdt --> store[nhdt tag, halo3 key]
  store --> bipd[Spartan bipd: HUD interface]
  store --> weap[Halo 3 weap: hud]
  sandbox[hud: halo3] --> style[hud::HudStyle: h3-game's HUD model]
  style --> sensor[hud_swap::Sensor: the halo3 layout's sensor]
```

Labels: **V** checked on the owner's disc, **E** read from engine code (Halo 3's XEX or Halo 2's XBE, as cited), **Design** a choice made here, **S** supposed, with what would verify it.

## The tags

| Tag | Root | Holds |
|---|---|---|
| `chdt` `chud_definition` | `0x18` | `widget_collections` (`0x50` each), three ammo and battery thresholds |
| a collection | | name, scripting class (`weapon_stats`, `crosshair`, `shield`, `grenades`, `messages`, `motion_sensor`, `spike_grenade`, `fire_grenade`), sort layer, and blocks of state, placement, animation, render data, bitmap widgets (`0x54`) and text widgets (`0x44`) |
| a widget | | the same four blocks, then flags (`mirror_horizontal`, `mirror_vertical`, `extend_border`, ...), a bitmap and sequence, or a font and input string |
| render data (`0x40`) | | shader type, two external inputs, four custom colours and scalars, six colour and six scalar outputs |
| `chgd` `chud_globals` | `0xf0` | `hud_globals` (colours, `curvature_infos` per view: virtual frame, sensor origin and radius, safe frame; `grenade_anchor_offset`), the `shaders` block, sounds, training entries |

Names and layouts are Assembly's retail Halo 3 plugins, turned into definition files by `cargo xtask gen h3-def` and proved by the tag round trip on every `chdt` and `chgd` of Guardian ([tags.md](tags.md)). **V** by `disc_guardian_hud_tags_say_what_the_hud_is_made_of`.

A widget is gated by flag words (`state_data`), the collection's and its own: window state (the view), skin, unit, weapon, game and misc state. One matching flag per word is enough; the hidden-state words hide, and the flash words do not gate (the widget is drawn and an animation plays).

## The frame

Halo 3 lays its HUD out per view in a virtual frame (`curvature_infos`). Halo 2's HUD frame is 4:3, 544 by 408 HUD pixels inside 640 by 480 (E Halo 2 `0x1396c7`, `hud_kit_core::walk::anchor_point`). The plan takes Halo 3's own 4:3 view, `f_480i_fullscreen` (920 by 690, **V**), and scales it uniformly into Halo 2's frame (**Design**):

| Quantity | Halo 3 (480i full screen) | Halo 2 |
|---|---|---|
| Scale | virtual pixels | `SCALE` = 544 / 920 = 408 / 690 (0.591) |
| View | widgets with no window state, or `f_480i_fullscreen` (the collection's and the widget's) | drawn; other views' widgets are skipped, not losses |
| Offset | collection offset plus widget offset, x right, y down | (offset + anchor shift) x `SCALE` |
| Origin | the placement point in the sprite, -1 to 1 across, y down; beyond 1 outside it | registration `(origin + 1) / 2` |
| Text origin | counts are centred, scoreboard rows end at the bottom right | Centred counts use the disc’s Conduit 18 digit sprites at the source scale, registered to the ink centre. For text rectangles, horizontal justification follows the x origin. Halo 2 draws from the rectangle top, so `hud::piece` subtracts the registered row of the font's ink at the text's [size](#text-size) (`hud::ink_rows`: rows 5 to 16 of `h1hud::TEXT_DIGIT_INK` times the scale). At scale 1 centred text moves up 11 HUD pixels and bottom-aligned text moves up 17. The [scoreboard](#the-scoreboard) aligns its two scores with their meters |
| Scale | collection scale times widget scale | times `SCALE`, an `nhdt` scale effect ([h1-runtime/hud.md](../h1-runtime/hud.md), "Placement") |
| Negative scale | | widget flag bit 0 (across) or 1 (up and down), the size kept (E Halo 2 `0x22b29c`); zero is a loss |
| Mirror flags | a second copy flipped across the placement point, per flag (**S**, from the data: notes, "The widgets") | a copy with the registration mirrored and flag bit 0 or 1 toggled (`hud::mirrored`); both flags make four |

### Text size

Halo 3 names a font on each text widget (`text_widgets +0x3e`, `f_06_conduit_18` and the rest: a face and its nominal size). Halo 2's text widget draws in its Conduit, font byte 0, engine font 6, `conduit-13` (`h1hud::TEXT_FONT`, `TEXT_FONT_SIZE` 13). `hud::text_style` sizes a text as authored:

| Value | Where |
|---|---|
| Scale | Halo 3's size x the placements' scale (y) x `SCALE` / 13: Conduit 18 at scale 1 is 0.819, about 10.6 HUD pixels of a 13 pixel face |
| Font | byte 0 in every mode (`h1hud::text::FONTS`); a face other than Conduit is drawn in Conduit at its size, named in the report |
| Carried | the text widget's scale per mode (`+0x34`, `+0x38`, `+0x3c`, `h1hud::text::SCALES`), which Halo 2's draw never reads |
| Drawn | the native overlay scales a converted definition's glyphs and advance by it ([native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md#text-scale)) |
| Placed | the ink rows the offset registers are the font's at that scale (`hud::ink_rows`) |

A text whose font does not read keeps Halo 2's size (no scale written). Counts drawn as Conduit 18 digit sprites take the sprite's own scale; the text scale only cancels its own ink shift there.

### Anchors

Halo 3 places anchors in the virtual frame (E Halo 3 `0x8249ba68`, notes "The anchors"). Each maps to a Halo 2 corner plus a shift in virtual pixels (`hud::anchor`):

| Halo 3 | Point (E) | Halo 2 |
|---|---|---|
| `top_left`, `top_right`, `bottom_left`, `bottom_right` | the frame's corners | the same corners |
| `top_center` | (w/2, 0) | top left + (460, 0) |
| `center`, `center2` | (w/2, h/2) | top left + (460, 345) (`center2` **S**: the switch leaves it out) |
| `bottom_center` | (w/2, h) | bottom left + (460, 0) |
| `crosshair` | the aim point | Halo 2's centre, whose y is the aim point |
| `grenade_human`, `_plasma`, `_brute`, `_fire` | (53 k, 0), k = 0..3 (`grenade_anchor_offset`, **V** 53) | top left + (53 k, 0) |
| `s_b_friendly`, `s_b_enemy` | (w, h - s 26), (w, h - (1 - s) 26): cases 10 and 11, s the float at HUD state `+0x1410`, 26 `scoreboard_spacing_size` (`hud_globals +0x1fc`, **V**) | bottom right + (0, 0) and (0, -26): s = 0 (**S**, `SCOREBOARD_ROW`) |
| `s_b_friendly_score_offset`, `s_b_enemy_score_offset` | the row's point less the int at HUD state `+0x1400` across | not placed (the widgets are losses) |
| `parent` | the collection's | the collection's |

The centre anchors use corner offsets for layout because Halo 2's centre follows the aim point. The converter also records each group's pivot in the [widget flags](../../engine/native-render/ui/native-hud-overlay.md). The shield's pivot is the middle of the top edge, so the frame and filled meter stay together at half the view width on widescreen displays. The crosshair keeps its projected aim point.

For centred grenade counts, `hud::piece` places the ink at (8, 11) HUD pixels from each rounded slot anchor. This centres the number in the left half of the selection frame alongside its icon. Both the Conduit digits and the text rectangle use this placement. Weapon counts keep their authored position.

## What the plan draws

| Source | Halo 2 piece | Rule |
|---|---|---|
| `shield` collection | the meter on input 16, its border, and the glow `flahsy` around them while the shield is empty, at the top centre | `plan_unit`; widgets without `shield_available` (the overshield layers) are losses ([Meters](#meters)) |
| `in_helmet_top`, `in_helmet_bottom` | nothing: the corner plates drew as big translucent panels at the top corners and Halo 3's first-person multiplayer HUD shows none; each widget is a named loss | `plan_unit` |
| `motion_sensor` collection | the tracker frame and the 25 m range label | the ping (its sweep) and the meters are losses: Halo 2's sensor draws its own |
| `grenades` collections (frag, plasma) and the `spike_grenade` and `fire_grenade` collections | schematic and count always; the highlight while the slot is selected (`h1hud::GRENADE_STATES` for frag and plasma, `hud::HIGH_GRENADE_STATES` for spike and firebomb) | each slot at its own grenade anchor |
| `weapon_stats`, `crosshair` collections of a weapon | the panel's sprites, ammo meter, counts, the crosshair | `plan_weapon`, `h1hud::ACTIVE_WEAPON_STATE` |
| a weapon's `backpack` collection | the stowed weapon's icon | `hud::BACKPACK_STATE`: shown on word C `0x04`, the stowed weapon's pass ([hud-weapons.md](../h1-runtime/hud-weapons.md)) |
| A `simple`, `really_simple` or `crosshair` shader | static, baked in its Halo 3 colours through `ui\hud\shaders\player_training` ([Colours](#colours)); else the sprite through `ui\hud\shaders\widget_gradient_flash` | the sprite as authored |
| A `meter*` shader on an input Halo 2 has | meter, through `ui\hud\shaders\ammo_meter` | a ramp bitmap ([Meters](#meters)) |
| A `text` widget on a number output | text, through `ui\hud\shaders\text_flash` | input `0x33` reserve, `0x30` loaded, `0x32` battery (`h1hud::weapon_number_input`); a grenade count 20 (frag), 21 (plasma), `0x28` (spike) or `0x29` (firebomb) |

### Gates

`hud::gate` checks the collection and widget state words together. Weapon widgets keep the intersection of their allowed zoom levels and hand states. The `hidden_state.zoomed` flag excludes both zoom levels.

| Halo 2 hide word | Bits |
|---|---|
| A | `0x10` one weapon held, `0x20` two held; `0x40` unzoomed, `0x80` first zoom, `0x100` second zoom |
| C | `1` primary, `2` off hand, `4` backpack |

Grenade selection controls the two grenade highlights. Other state words must admit an ordinary first-person multiplayer view. A gate that excludes that view appears by name in the loss report.

### Dual wielding

`hud::wield` reads `unit_armed_state` on every HUD, the unit's, a
weapon's and the scoreboard's, and adds to hide word A what Halo 3 does
not draw in. Halo 2 sets `0x10` while one weapon is held and `0x20`
while two are ([hud-weapons.md](../h1-runtime/hud-weapons.md)).

| Halo 3 lists | Hide A gains | Halo 2 draws it |
|---|---|---|
| `single_wielding` and `dual_wielding` (or no word) | nothing | always |
| `single_wielding`, no `dual_wielding` | `0x20` | not while two are held |
| `dual_wielding`, no `single_wielding` | `0x10` | not while one is held |
| `unarmed` alone | `0x30` | only unarmed |
| `support_weapon` without `single_wielding` | a loss | never: Halo 2 holds a support weapon in one hand, so the widget would draw for every one-handed weapon |

Halo 2 has no bit that holds only while unarmed, so a unit widget drawn
armed but not unarmed also draws unarmed (**S**: a multiplayer player is
armed). A weapon HUD is never walked unarmed.

While two weapons are held Halo 2 walks both weapons' HUDs, the primary's
with word C `1` and the off hand's with `2`. A weapon whose crosshair
collections gate a widget to `dual_wielding` draws its own dual
crosshair through those widgets' gates.

Any other weapon has its single
crosshair split (`plan_weapon`): each static crosshair sprite drawn
unzoomed while one weapon is held hides on `0x20`, and two halves of it
(`hud::Half`, `hud::half_state`) show on `0x20` alone, the right of the
aim in the primary's walk (hide C `6`) and the left in the off hand's
(hide C `5`), as Halo 1's converted reticles split (`h1hud/weapon.rs`).

The importer bakes each half as the tinted sprite with the texels on
the other side of the aim cleared (`hud::half_texels`: the aim's column
from the registration, the offset and the scale, flipped for a mirrored
copy), stored as `<bitmap>_tint<sequence>_<tint>_<side><column>`. A half
with no baked bitmap is left out by name, never drawn whole. Other state words must admit an ordinary first-person multiplayer view. A gate that excludes that view appears by name in the loss report.

A crosshair whose target word includes `weapon_crosshair_state.normal`
uses its ordinary sprite with the same hand and zoom gates. Tracking-only
and headshot-only overlays stay in the loss report.

The crosshair turns red on an aim target: the build marks it from the
store as it is (`workspace::sandbox_reticle`; a baked crosshair rests on
special `0x0802` and gets a red `0x0801` copy through
`widget_gradient_flash`), and the walk draws it in `#f60606` while HUD
input `0x12` (autoaimed) is 1 ([native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md#target-reticles)).
The red is Halo 3's own `crosshair_enemy` colour, a constant of the walk
(`hud_kit_core::walk::TARGET_COLOUR`), not read from the tag.

The [zoom donor](../../dev/cross-game-data.md#zoom-pieces) for a zooming
sidearm under this HUD supplies the scope on top of the magnum panel.
The magnum reticle stays between the rifle scope’s side marks. The mask extends to the edges of the view.

### Meters

Halo 3 flashes an empty shield red: its meter, its border and a glow around
them, 150 ms up and 150 ms down
([the note](notes/2026-12-15-shield-empty-evidence.md)). The plan converts
no animation, so the build marks the pieces and the walk flashes them
(`sandbox_health::shield_warning`,
[native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md)
"Empty shield warning"):

| Halo 3, shield empty | Drawn |
|---|---|
| `meter`: past its fill, `#032037` to the `flash` colour `#f02525` | the legacy meter, special type `0x0800`: drawn whole, in the same two colours on the same flash |
| `border`: highlight `#5da9ff` to `#f02525` | the border, special type `0x0806`: its colours moved to `#f02525` on the same flash |
| `flahsy`: a `#ff1111` glow (`shield_flash_bleed`), alpha 0.1 to 1 | the glow, special type `0x0810`: drawn only while the shield is empty, its texels' alpha in `#ff1111` from a tenth to all of it on the same flash |

The plan marks the glow itself (`hud::glow`: `chud_meter` on the shield,
invisible while active, the `shields_out` flash on
`non_weapon_flash.shield_empty`). It is `Role::Glow`: input 16 and the HUD
clock (input 2), `GLOW_SPECIAL`, drawn through `widget_gradient_flash`,
whose colour and alpha scale the walk sets
(`hud_kit_core::walk::glow_colour`, by way of `target_colour`;
`target_shown` hides it while the shield holds any charge).

Its bitmap is
a copy of the sprite, `<art>_glow<sequence>`, whose alpha is the glow:
`shield_flash_bleed` is 200 x 96, green and blue 1, alpha up to 0.17 along
its bottom edge towards the mirrored side, fading to 0 at the outer end
and the top. Placed as Halo 3 places it (origin (1.02, 0), offset
(0, -15), scale (1.7, 1), mirrored across its point), it spans 680 x 96
virtual pixels across the bar, about twice its width.

A glow in
another colour (the Elite's, `crosshair_enemy`) is drawn in `#ff1111` and
named.

Under `health: halo1` the build adds Halo 1's health meter as a band around
the shield border ([health.md](../h1-runtime/health.md), "The health meter
in the HUD"), one clear texel off the border: down its left end, under its
bottom and up its right end, 4 texels thick at the ends and 10 along the
bar's long edge. One generator fits it to each player HUD's own border:

| HUD | Border | Band |
|---|---|---|
| `spartan_h3_hud` | 311 x 28, chamfered top corners | 321 x 39 texels; its cuts are diagonals on the long edge |
| `elite_h3_hud` | 320 x 45, a chevron with a 56 texel foot | 330 x 56; its cuts go square across the curved underside |
| `monitor_h3_hud` | 311 x 56, an arch | 321 x 67; the same, with the cross under the arch's feet |

The widget is the shield meter's with another bitmap and registration: its
top-centre point, fit flags and scale effect are the shield's, so the band
stays around the border at every aspect. It draws through `ammo_meter`
with the shield ramp's own split (`0xb7` lit: alpha `0x2d`, green `0x8a`)
in the shield meter's colour, is yellow from half health down and flashes
the flash red from a quarter (`hud_kit_core::walk::vitality_colour`). A
border no band can be made for leaves that HUD without one, as a named
gap, and the level builds.

Halo 2's meter shader fills where the texture's blue channel is below `hud_input1` ([h1-runtime/hud.md](../h1-runtime/hud.md), "Placement"). A Halo 3 meter takes a derived bitmap: `h3_assets::ramp::meter_ramp_masked` gives it the sprite's size, blue rising across the long side (left to right when wide, bottom to top when tall), and the art's shape (`ramp::mask`: the art's alpha, or the brighter of its red and green when the alpha is flat or next to nothing; never blue, which Halo 3 reads as the fill order), so bullet ticks fill tick by tick. The fill direction is **S**. A sprite whose art does not decode gets the opaque rectangle (`meter_ramp`), named in the report.

The shield border and meter use linear 311 × 28 DXT5 images. Each of their seven rows contains 78 blocks with a [pitch of 96 blocks](bitmaps.md#untiling). The decoder skips the padding before building the mask. The source sequence selects the sprite from the atlas, then `hud::nhdt` writes sequence 0 for all screen modes because each generated ramp contains just that sprite.

Where the shape lives depends on the shader (`ramp::Shader`).

Halo 2's legacy meter shader (`ammo_meter`) shows a texel's alpha plus, on the filled side, its green (`h1hud::legacy_meter_alpha`, **V**), so its ramp splits the shape (`ramp::legacy_split`): alpha a quarter of it, green the rest. A filled texel shows the shape whole, an unfilled one a quarter, as Halo 3's empty ticks and shield segments dim.

Both score rows use this split too, but their shader is `widget_meter_custom`, and an empty converted row drew no backing through it (the owner's Epitaph frame at score 0). Each row's unfilled side is its own piece, the backing ([The scoreboard](#the-scoreboard)). The bomb arming meter uses `Shader::LegacyFilledOnly` with all coverage in green and zero alpha, stored as `<bitmap path>_ramp<sequence>_filled`. A ramp with the whole shape in the alpha shows the same on both sides, so the meter reads as neither filled nor empty (an art whose alpha is a solid bar drew as a solid bar at any fill; one whose alpha is an outline drew only the outline).

| Halo 3 external input | Halo 2 input |
|---|---|
| `shield_amount` | 16 (the shield) |
| `weapon_ammo_loaded` | `0x36` (rounds) **S**: the hud-kit page lists it |
| `weapon_heat`, `weapon_battery` | `0x31`, `0x38` |
| `weapon_charge` | `0x2a` (free; answered by the charge seam, below) |

### Damage glow

Halo 3 shows a hit as a soft round glow on the screen's edge on the side
the hit came from: blue `(0, 0.5, 0.75)` while the shield takes it, red
`(0.9, 0, 0)` once it does not. No `chdt` widget draws it: it is the
directional flash of the hit's `damage_response`, drawn in the HUD pass
by `chud_directional_damage` ([the note](notes/2026-12-15-damage-feedback-evidence.md)).
Halo 2's HUD keeps no hit history to draw it from: its `hudg` damage
marker fields (`+0x2d0..+0x304`) are read by no code in the image.

| Step | Where |
|---|---|
| The `drdf` directional flash (duration, fade, size, inner and outer scale, colour) per slot, shielded and unshielded, onto the `jpt!`'s Halo 3 extension | `h3_convert::arsenal::directional_flash` ([weapons.md](weapons.md), "Damage responses") |
| A unit's HUD gets a marker widget, special type `0x0811`, which the walk never lays out | `plan_unit` (`Plan::damage_glow`), `nhdt`, `DAMAGE_GLOW_SPECIAL`; `hud_kit_core::walk::target_shown` |
| Halo 3 claims the marker with its default glow, for a hit whose effect carries none (any other game's weapon) | `h3_render::damage_glow::Halo3Glow`: `impact_bullet_slow`'s flash per class, registered by `h3_render::register` |
| Each hit to a player's unit is published with its tick, effect, side and whether the shield took some | `sim_objects::recent_hits`, fed at the damage report (`engine::sim_objects::damage`) |
| A HUD with the marker draws up to four glows, newest first, summed and capped at 0.3 alpha, under its widgets | `render_bridge::native_hud::damage_glow`, `hud_kit_core::damage_glow` ([native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md), "The damage glow") |
| What the glow takes from each hit and what the last frame drew | the agent read `hud.damage` ([agent-api-host.md](../../extensions/agent/agent-api-host.md), "Damage feedback: `hud.damage`") |

How a hit becomes a glow (Design, not verified: the code that fills the
shader's slots in `default.xex` was not read):

| Glow | From |
|---|---|
| Centre | the point on the view's edge in the direction the hit came from (the report's direction reversed, in the camera's right and up); a hit with neither (straight ahead, behind, above, below) at the centre |
| Radius | `size` view heights |
| Alpha at the centre, and everywhere outside the radius | `colour.a * inner_scale` and `colour.a * outer_scale`, times `fade(1 - age / duration)`: the fade's transition of the part left, as Halo 2 fades its own screen flash |
| Shape between | the shader's raised cosine, `(1 - cos(pi x)) / 2` |

A hit's full-screen flash is the damage effect's, not the HUD's
([damage-flash.md](../../engine/sim-objects/damage-flash.md)). A converted
Halo 3 effect lists its damage response's classes first, with Halo 3's
full-screen intensity (0 on the disc's maps), and its own player
responses after them with no flash ([weapons.md](weapons.md), "Damage
responses"), so it draws the glow and no full-screen flash. A Halo 2
effect draws Halo 2's flash and, under this HUD, Halo 3's default glow; a
Halo 1 effect draws its own Halo 1 flash and the default glow.

A hit from the right, from the tags (`impact_bullet_fast`, the battle
rifle; `impact_bullet_slow` is the same at 0.5 s), on the HUD's window
under the Design mapping above:

| | Full shield | Shield 0 |
|---|---|---|
| Edge | right, centred on the window's right edge | the same |
| Extent | radius 0.35 of the window's height: in a 640 by 480 window x 472 to 640, y 72 to 408; that window stretched over 1280 by 720, x 944 to 1280, y 108 to 612 (`hud.damage` `rect_1280x720`) | the same |
| Colour | (0, 0.5, 0.75) | (0.9, 0, 0) |
| Peak alpha | 0.5 x 0.4 = 0.2 at the edge point (0.158 two ticks in), 0.025 wash over the whole view | the same |
| Duration | 0.6 s (18 ticks), fade 3: `x^2` of the part left (the table the image holds at 3, [damage-flash.md](../../engine/sim-objects/damage-flash.md)), so it is strongest at the hit and drops fast | the same |

What a frame shows (`impact_bullet_slow`, `explosion_small`, V midship;
by reading, not seen in a game):

| Moment | Frame |
|---|---|
| 2 ticks after a frag at the feet, full shield | the shielded class's glow centred on the bottom edge's middle, radius half the view's height: 0.35 x 0.893 = 0.31 at the edge point, capped to 0.3, and a 0.089 wash over the rest of the view |
| an assault rifle hit at shield 0, 2 ticks after that | the frag's glow (0.28 at the bottom; 0.079 wash) and a red one on the hit's side, radius 0.35 view heights, 0.150 at its edge point (0.751 of `0.5 * 0.4`) over the frag's wash: 0.23 there, under the cap |

### The motion sensor

Halo 2 draws the sensor's sweep and blips itself around a point from its sensor table ([h1-runtime/hud.md](../h1-runtime/hud.md), `hud_swap::SENSOR_CENTRES`). Halo 3 centres them at `sensor_origin`, (55, 630) in the 480i frame, 60 above the bottom left (**V**).

Halo 3's HUD model (`h3-game`'s `game_registry::Hud`) takes its sensor centre from its HUD layout (`SensorCentre::Layout`), so under the `halo3` HUD `hud_swap::Sensor::activate` writes the `halo3` profile of `content/modes/hud-layouts.yaml`, (33, -35) from the bottom-left corner for every screen mode; `hud::sensor_centre` is the same point from the globals, and `the_halo3_layouts_sensor_is_the_converted_huds` holds the two together. Any other activation puts Halo 2's table back.

The tracker's art, 117 texels at scale 1.15, is 80 HUD pixels across, near Halo 2's 83 pixel sensor.

## Colours

Halo 3 colours each widget in its pixel shader from six colour outputs (`render_data` `color_output_a`..`f`: a custom colour, a `chgd` `hud_globals` colour, or one set while playing) and six scalar outputs. Halo 2's widget shaders colour from their own tag constants, one HUD colour. For a sprite the plan bakes Halo 3's colouring at rest into the art (`hud::tint`, `hud::tinted`) and draws it through `player_training`, which passes the texel through, its alpha times the HUD's opacity:

| Halo 3 shader | Colour (E: the shaders' microcode, notes "The colours") | Baked |
|---|---|---|
| `chud_simple`, `chud_really_simple` | `(G cA + (1 - G) cB)(1 - sa) + B cC + sa cD`, alpha `A` | per texel |
| `chud_crosshair` | `cA`; `cB` when `sa` is 1 or more, `cC` when -1 or less; alpha `A` | per texel |

`cA`..`cD` are colour outputs a to d; `sa` is scalar output a. At rest an input reads `zero` 0 and `one` 1, a flash 0 (**S**). The default colour set (`hud::palette`, `ui\chud\globals` `hud_globals[0]`, **V**): primary background `#031c38`, secondary `#248bff`, highlight `#5da9ff`, flash `#f02525`, crosshair normal `#3795ff`. Most static widgets output highlight as `cA` and black as `cB` and `cC`, so they draw `G x #5da9ff`.

`h2 import halo3` stores one baked sprite per sprite and colour set, `<halo3 bitmap path>_tint<sequence>_<colours>` (A8R8G8B8, `h3_assets::ramp::baked`). A sprite whose colours are only known while playing (an animation's colour, a team colour, an input other than `zero` or `one`) keeps Halo 2's colour and is named in the report's untinted list.

Not baked: meters (Halo 2's meter shaders colour from their constants, the fill from the ramp's blue) and texts (`text_flash`).

## Grenade slots past Halo 2's two

Halo 2's HUD record carries two grenade counts and a selected type (inputs 20 and 21, word A bits `0x04` and `0x08`), so slots 2 and 3 (spike, firebomb) reach the walk through its seam ([native-hud-overlay.md](../../engine/native-render/ui/native-hud-overlay.md), "The override seam"):

| Part | Where |
|---|---|
| Counts | the grenade step publishes slots 2 and 3 after every change (`h3_sim::grenade` `publish`, `sim_objects::hud_aux`), because the `H3` store is out of the render thread's reach; the slots 0 and 1 and the selected slot are read from the unit body (`hud_aux::grenades_of`) |
| Seam | `render_bridge::native_hud::grenades`: an input byte `0x28` or `0x29` answers that slot's count as `hud_input1`; a widget whose state word A show bit is `0x4000` or `0x8000` shows while slot 2 or 3 is the unit's selected slot with a count. Registered by the walk on entry; Halo 2 definitions never use either byte or bit |
| Unit | the local user's player record's unit datum (`+0x2c`), looked up in the frame's object table |

The laser's heat meter is the ordinary heat input (`0x31`, `weapon_heat`). Its charge meter (`weapon_charge`) reads input `0x2a` (`hud::input::CHARGE`), which the render side answers the same way:

| Part | Where |
|---|---|
| Charge | `sim_objects::hud_aux::publish_charge` keeps a weapon's charge amount for the meter; no step publishes one (Halo 2's update fires the laser and keeps no amount, [weapons.md](weapons.md#what-halo-2s-update-does-not-do)), so the input reads 0 |
| Seam | `render_bridge::native_hud::charge`: input byte `0x2a` answers the charge of the unit's held weapon (`hud_aux::charge_of`: the unit's `weapon_index` slot of its `weapons`), 0 to 1, as `hud_input1`. Registered by the walk on entry; Halo 2 definitions never use the byte |

## The scoreboard

Halo 2's scoreboard is the plate at the bottom right: the multiplayer globals name an `nhdt` at universal `+0x540` (**V** beavercreek: `ui\hud\scoreboard`), and Halo 2's HUD walk draws it in every multiplayer game (`hud_kit_core::walk`, record word 6). Its widgets are the two score meters (`player_score`, `other_player_score`, art `scoreboard\score_meter`), the arrow `player_arrow`, the emblems `player_emblem` and `other_player_emblem` (special types 1 and 2, `hud_kit_core::walk::emblem_player`), the bomb meter and five texts. From the corner leftwards a row is the arrow, the bar, the emblem and the score's digits, with the variant's name above in every multiplayer game (`hud_kit_core::plate`). A frame showing that plate under the `halo3` sandbox is Halo 2's scoreboard, not the converted one: a build whose store lacks `halo3\ui\chud\scoreboard_h3_hud` drops the sandbox's `scoreboard` row, names it once in the build log and keeps the level's own (`workspace::sandbox`).

Halo 3 has its own: `chgd` `mini_scoreboard_reference`, `ui\chud\scoreboard` (**V** Guardian and Riverworld). `hud::plan_scoreboard` keeps Halo 3's art and placement and feeds each piece as its Halo 2 counterpart (`hud::retail`, **V** beavercreek): Halo 2's inputs, special type (3 the viewer's colour, 4 the other row's), shader, state words and string, so Halo 2's engine fills, colours and shows them. Halo 3's own gates narrow the state words (`hud::scoreboard_state`).

| Halo 3 widget | Halo 2 counterpart | Fed |
|---|---|---|
| `friendly_area` / `friendly_score` meter, its unfilled side | `player_score`'s words, a backing | inputs 64, 66; special 3; `widget_simple_custom`; bitmap `<art>_backing<seq>_<percent>`; drawn first |
| `friendly_area` / `friendly_score` meter | `player_score` | inputs 64, 66; special 3; `widget_meter_custom`; show D `0x30` |
| `friendly_area` / `friendly_score` text | `player_score` text | `scoreboard_playerscore`; `text_flash` |
| `enemy_area` / `enemy_score` meter, its unfilled side | `other_player_score`'s words, a backing | inputs 65, 66; special 4; as the viewer's |
| `enemy_area` / `enemy_score` meter | `other_player_score` | inputs 65, 66; special 4; show D `0x130`, hide D `0x200` |
| `enemy_area` / `enemy_score` text | `other_player_score` text | `scoreboard_otherplayerscore` |
| `variant_name` text | `scoreboard_variantname` | show D `0x30` (every multiplayer game) |
| `time_remaining` text | `scoreboard_timeleft` | show D `0x40`, hide D `0x80` |
| `speaker_name` text | `blahblahblah`, text flag 8 | show D `0x800` |
| `arming_meter` / `arming_meter_1st_person` | `bomb_defusal` | input 67; `bomb_defusal_meter`; show D `0x400` |

A Halo 3 row is its meter and its score text, nothing else (**V** `ui\chud\scoreboard` of `lockout.map`; Epitaph's import report names the same widgets). `friendly_area` holds the meter (`meter_single_color`, `scoreboard_meter`) and the score at (-140, 4). `enemy_area` holds the same and three possession icons. Neither row has a track, a frame or an emblem, so the converted plate has none: Halo 2's `player_emblem` and its team icon have no Halo 3 piece to take a place from.

What Halo 3 shows of an empty row is the meter itself (E: `rasterizer\shaders\chud_meter_single_color`, [notes](notes/2026-12-14-scoreboard-meter-evidence.md)). The shader draws the whole sprite in the row's colour `cA` (`scoreboard_friendly`, `scoreboard_enemy`), shaded by green.

A texel is unfilled past `sa / sb` across the sprite (`sa` the row's score, `sb` the most points, `chud_texture_bounds`). An unfilled texel keeps `A * (1 - B + B * sd)` of its alpha: blue 0 marks the frame, which shows at any fill, and the inside fades to `sd`. The rows' `sd` is `custom_scalar_b`: 0.4 for the viewer's row, 0.5 for the other.

| `scoreboard_meter` sequence 0 (144 × 31) | Green | Blue | Alpha | Unfilled (viewer's row) |
|---|---|---|---|---|
| top and left edge | 0.87 | 0 | 1 | 1 |
| inside | 0.49 .. 0.68 | 1 | 0.70 | 0.28 |
| shadow rows below | 0.16 | 0.30 | 1 | 0.82, dimmed to 0.26 |

Halo 2's `widget_meter_custom` takes its unfilled colour from a constant, not the texels, so the converted row draws that side as its own piece under the meter. `hud::backing_texels` bakes Halo 3's unfilled alpha into a white copy of the sprite, also dimmed by `min(2 G, 1)`, the part of the green shading a flat colour can carry. The piece draws through `widget_simple_custom`, which draws a texel's alpha in the widget's first colour: special 3 or 4 sets that colour to the row's (`hud_kit_core::walk::bitmap_widget`). It takes the meter's inputs and words, and the meter draws its fill over it. A row whose `scalar_output_d` is not a custom scalar has no fixed unfilled alpha, and its backing is a named loss.

| Halo 3 collection | Gate (`game_engine_state`) | Widgets |
|---|---|---|
| `variant_name` | `variant_name_available` | the name, at (0, -50) |
| `friendly_area` | `friendly_score_available` | meter, score |
| `enemy_area` | `enemy_score_available` | meter, score; flag, hill and bomb possession (`game_state` CTF, assault) |
| `time_remaining` | `time_left_available` | the time, at (0, -72) |
| `posession_markers` | none | `who_am_i` (`posession` sprite on `s_b_friendly_score_offset`, (-145, -2)); the possession icons and CTF alerts |

Each text draws at its Halo 3 font's size ([Text size](#text-size)). `hud::align_score_rows` centres each score's digit ink on its scaled meter, the font's ink rows at the score's scale (`hud::ink_rows`). It keeps the source x offset and right justification. The importer uses the sprite height saved with the ramp, including when both rows share its bitmap. A missing meter leaves the text at its source placement.

Halo 3's gates (`state_data` of the collection and the widget, `hud::scoreboard_state`): the words above are when Halo 2 has the data to show a piece, and Halo 3's game engine states narrow them. One flag of a word passing is enough, as for every gate.

| Halo 3 `game_engine_state` | Halo 2 word D | Applied |
|---|---|---|
| `friendly_score_available` | every multiplayer game (`0x30`) | nothing more |
| `variant_name_available` | every multiplayer game (`0x30`): every game has a variant, and Halo 2 shows its name all game | nothing more |
| `enemy_score_available` | `0x100` another row, `0x200` none (record `+0x1d0`) | hide `0x200` |
| `time_left_available` | `0x40` a time limit, `0x80` none (`+0x174`) | hide `0x80` |
| `arming_meter_available` | `0x400` (`+0x21c`), no complement | the only show word, on a piece otherwise shown in every game |
| `talking_player_available` | `0x800` (`+0x224`), no complement | as the arming meter |
| `round_start_period`, possession, `variant_custom_*`, `test_enabled` | none | the piece is a loss, named, never shown all game |

Two engine states in one word with no shared bit, or a state other gates cannot ask with the piece's show words, is a loss too. The other state words are read as a unit's ([`gate`](#gates), `HOLDS`).

Every piece hides on A `0x400`, as Halo 2's do. The meters take ramp bitmaps as other meters do ([Meters](#meters)). Losses, each named: the possession icons and the viewer's marker `who_am_i` (they sit on the `_score_offset` anchors, which follow the drawn score's width), the third-person arming meter, the arming meter's name, the CTF alerts, the radio indicator, the latency readout, and widgets with no render data (Halo 3 draws nothing of them).

The `halo3` sandbox's `scoreboard` row names `halo3\ui\chud\scoreboard_h3_hud`; a build under it writes that into the multiplayer globals (`sandbox_globals::set_scoreboard`). Other sandboxes leave Halo 2's.

## Who names the HUDs

| Owner | Reference | Code |
|---|---|---|
| The Spartan's `bipd` (`halo3\...\mp_masterchief`) | `unit.hud_interfaces`: one interface, `halo3\ui\chud\spartan_h3_hud` | `characters::spartan_biped` from `BipedSource::hud`; a map without `ui\chud\spartan` keeps the template's HUD, a named loss |
| Each Halo 3 `weap` | `hud` (`+0x2b0`): `<chdt path>_h3_hud` | `arsenal` (`hud_key`, [weapons.md](weapons.md)) |
| The multiplayer globals (`mulg`) of a build under `halo3` | universal `+0x540`: `halo3\ui\chud\scoreboard_h3_hud` | the sandbox's `scoreboard` row ([The scoreboard](#the-scoreboard)) |

Both owners belong to the `halo3` sandbox alone, so no HUD swap pairs them. A mix that takes the Spartan from the `halo3` sandbox and the HUD from another (`hud=halo2`) gives the Spartan that sandbox's player unit's HUD interfaces at build time, so the unit draws that game's HUD and not Halo 3's: the Spartan's `unit.hud` is not at home under the `halo2` model, so the role ladder fills it from the `hud` sandbox's unit of the same role (rung 2, `workspace::facets`, [cross-game-data.md](../../dev/cross-game-data.md), [asset-store.md](../h1/asset-store.md#mixed-sandboxes)). The weapons do the same through `weapon.hud`, and Halo 3's Elite under another HUD takes that sandbox's Elite, else its kind donor's (`donors: { unit: player.multiplayer }`). `h2 sandbox explain <mix>` prints each fill. `hud: halo3` makes `hud::style_of` answer the `halo3` HUD model for a level built under it (`sandbox::Built::hud`, resolved through `game_registry::hud_model`); the model moves the sensor. `HudSwap::halo3` stays optional in the manifest for an owner shared with another game's HUD.

## Weapon pictures

The converter marks baked held and backpack schematics with
`h3_weapon_picture`, preserving sprite dimensions, placement, tint and
pass gates. The [weapon fitter](../../dev/cross-game-data.md#weapon-icons)
uses the held model on each sprite. A source without a usable bake keeps
its source sprite without a marker. A panel with no usable marker fails
the fit. Re-import the HUDs before checking the disc matrix.

## The importer step

`h2 import halo3` runs `h3_store_hud::hud` after the bitmaps. For each `chdt` with a shield collection (the player's), a `weapon_stats` or `crosshair` collection (a weapon's, a turret's), or the path `ui\chud\scoreboard` it plans, writes `<halo3 path>_h3_hud` as an `nhdt`, and puts one ramp per meter sprite as `<halo3 bitmap path>_ramp<sequence>`. A meter whose sequence gives no sprite size gets no ramp and is left out by name; the rest of its HUD is written. Errors are named, as for every step.

The report prints the counts and each widget left out. `HudStep::pairs` lists each HUD's owners in the map (the `bipd` ending in the player's name, the `weap` named as the HUD) for the report.

The HUD step records its own converter version in the tag index. When a map refreshes this step alone, the sandbox can select its HUD over an older copy from the same game and mode.

## What draws and what does not

| Part | State |
|---|---|
| Shield meter and border, tracker frame and 25 m label | planned |
| Helmet frame (`in_helmet_*` corner plates and bars) | not planned: named losses |
| Four grenades, side by side, counts, selected highlight | built, not yet seen in game |
| Weapon panel, ammo ticks, reserve, divider, stowed icon and crosshair | converted, fitted pictures need in-game verification |
| Halo 3's colours of static sprites and crosshairs | planned: baked at rest ([Colours](#colours)) |
| Halo 3's colours of meters and texts | not planned: Halo 2's meter and text shaders colour from their constants |
| Animations (`chad`: dimming, flashes, ping) | not planned: Halo 2's widgets have no animation tags. The empty shield's flash is the walk's ([Meters](#meters)) |
| Empty shield glow (`flahsy`) | planned: shown and pulsed by the walk while the shield is empty, in `#ff1111` ([Meters](#meters)) |
| Damage directional flash (`damage_response`, `chud_directional_damage`) | built, not yet seen in game: up to four glows, 0.3 alpha together, under the unit HUD, Halo 3's default for another game's weapon ([Damage glow](#damage-glow)); the HUD microtexture is not drawn |
| Overshield layers (`shield_meter` and `meter_sup2..4`, gated by `unit_misc_state.overshield_2..4`) | not drawn, named: Halo 2's HUD has no overshield state word; its one shield meter takes the shield on input 16 (past 1 while an over shield stands, the retail sheet's overshield state in `hud-kit`) and shows on word A `0x1000` at every level, so a stacked layer has no widget of its own (`hud::OVERSHIELD_REASON`). Not yet seen in a game: a retail overshield HUD capture would settle whether a state bit exists |
| Spike and fire grenades | built: the plan writes their collections with inputs `0x28`, `0x29` and highlight bits `0x4000`, `0x8000` of state word A; the engine answers both ([Grenade slots](#grenade-slots-past-halo-2s-two)); the pickup flash is not drawn |
| Dual wielding | planned: wield gates kept on every HUD; a single crosshair splits at the aim ([Dual wielding](#dual-wielding)); not yet seen in game |
| Zoom-level widgets | weapon scopes keep their zoom gates. Scope masks extend their border texels. Binoculars remain unimplemented |
| Scoreboard: both rows' meters, backings and scores, variant name, time left, talking player, arming meter | planned, fed as Halo 2's scoreboard under Halo 3's gates, texts at Halo 3's font size ([The scoreboard](#the-scoreboard)); a piece gated on a state Halo 2 lacks is a loss |
| Scoreboard possession icons and the viewer's marker | not planned: they follow the drawn score's width |
| Messages, training, navpoints, medals, kudos counts | not planned |
| Other views (720p, split screen) | the 480i full-screen view only |

## Not verified

- A render or a game run.
- The baked colours' encoding: Halo 3's shaders end with `sqrt(rgb)` when `ldr_gamma2` is set, and which target the HUD draws to is not read. The bake stores the linear result.
- Halo 3's widget alpha: the shaders multiply by `c31.w`, whose packing from `scalar_output_e`/`f` is not read; the bake keeps the texel's alpha.
- The texture channels the shaders read as G, B and A (the fetch constant's swizzle): the bake takes the decoded texel's.
- Which scoreboard row is the viewer's at rest (`SCOREBOARD_ROW`): the writer of HUD state `+0x1410` is not found.
- The mirror reading (a flipped copy across the placement point).
- Which Guardian weapons gate a crosshair to `dual_wielding` and which split (`disc_guardians_weapon_huds_keep_their_wield_gates_and_split_their_crosshairs` prints both), and a dual-wield render under `hud: halo3`.
- That Halo 3's 480i virtual frame meets Halo 2's frame at its corners (both safe areas): the tracker sits 8 virtual pixels outside it, as in Halo 3.
- Halo 2's rounds input for the loaded-ammo meter, and the ramps' fill direction.
- That `widget_meter_custom` adds green to alpha as `ammo_meter` does.
- Centred ammo and grenade counts use the Conduit 18 sheet from the disc font package. The importer stores one sequence of ten sprites with 12-pixel advances. The digit widgets share a centre and keep the source scale. If the sheet cannot be built, the report names the failure and counts use the Halo 2 text path at their font's size. Scoreboard text also uses that path.
- That Halo 2's `nhdt` draw takes Halo 3 bitmaps' sprite sequences as authored (it takes the converted sequence's first sprite).
- That Halo 3's and Halo 2's nominal Conduit sizes (18, 13) measure alike: the text scale takes their ratio.
- When Halo 3 clears `variant_name_available`: the plan reads it as every multiplayer game.
- What `widget_meter_custom` draws of a texel on the unfilled side: the backing lies under it, so the converted row shows both.
- That `widget_simple_custom`'s first colour reaches the shader at full alpha: the backing's alpha is all in its texels.
- Halo 3's green shading above the row colour (up to 1.74 `cA` on the frame) and the glow at the fill's edge: the backing and the meter draw neither.
- Whether Halo 3 shows the other row with one player: `enemy_area` follows `enemy_score_available`, whose producer is not found, and the plan keeps Halo 2's gate (hidden on D `0x200`).
- That Halo 3 hides `flahsy` whenever the shield is not empty: its active animation `invisible` is read as that; at rest it would keep a tenth of its alpha (at most 0.017).
- The glow's alpha past the texels': `chud_meter` ends with `c31.w`, not read. The glow takes none.
- The damage glow's placement, radius and two alphas from `size`, `inner_scale` and `outer_scale` ([Damage glow](#damage-glow)): the shader settles only the falloff and the cap.
- That the damage report's direction points from the source to the victim: the glow takes it reversed as the hit's side.
- That Halo 2's player response at intensity 0 draws no flash.
- The glow's blend over the frame: drawn as straight alpha; Halo 3's `chud_directional_damage_apply` multiplies by the HUD microtexture (`directional_damage_microtexture`, scale 48) and the exposure, neither drawn.
