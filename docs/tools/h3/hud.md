# Halo 3's HUD on Halo 2's HUD path

Status: Partly built (slice 13 of [import.md](import.md)). `chdt` and `chgd` read as typed tags; the player's and each weapon's HUD plan into Halo 2 `nhdt` widgets (statics, meters on ramp bitmaps, weapon and grenade counts); `h2 import halo3` stores them; the sandbox file selects `hud: halo3` and the HUD swap knows a third style. Not built: recording the pairs into a level's HUD swaps (the Halo 3 weapons and bipeds are not in the store), messages, flashes, the other resolutions. Nothing here has run in a game or been rendered.
Code: `crates/tools/h3map/src/defs/{chdt,chgd}.txt` (typed tags), `crates/tools/h3convert/src/hud.rs` (read, plan, write), `crates/tools/h3-assets/src/ramp.rs` (meter ramps), `crates/apps/cmd-h1/src/h3_store_hud.rs` (the import step), `crates/extensions/game-core/src/{hud,hud_swap}.rs` (style, swap), `crates/formats/content/src/manifest.rs` (`HudSwap::halo3`), `scripts/h3-plugin-to-def.py` (plugin to definition file).
Tests: `h3map/src/tag_tests.rs` (`disc_guardian_hud_tags_say_what_the_hud_is_made_of`), `h3convert/src/hud_tests.rs`, `h3-assets/src/ramp.rs`, `game-core/src/{hud,hud_swap_tests}.rs`.
Switch: the sandbox file's `hud` ([asset-store.md](../h1/asset-store.md), "Settings"); no new environment switch.

Halo 3's HUD is converted to Halo 2 `nhdt` tags and drawn by Halo 2's own HUD code, the way [Halo 1's](../../extensions/h1-runtime/hud.md) is. No HUD code of Halo 3's runs.

```mermaid
flowchart LR
  chdt[chdt: widget collections] --> read[hud::read: Chud]
  read --> plan[plan_unit, plan_weapon: Pieces + losses]
  plan --> nhdt[hud::nhdt: h1hud::Widget per piece]
  bm[halo3 bitmaps in the store] --> nhdt
  nhdt --> store[nhdt tag, halo3 key]
  store --> pair[HudSwap owner, halo2, halo3]
  pair --> swap[game_core::hud_swap at GAME_ACTIVATE, style Halo 3]
  sandbox[hud: halo3] --> style[hud::HudStyle::Halo3]
  style --> swap
```

Labels: **V** checked on the owner's disc, **E** read from Halo 2's engine code (the pages cited), **Design** a choice made here, **S** supposed, with what would verify it.

## The tags

| Tag | Root | Holds |
|---|---|---|
| `chdt` `chud_definition` | `0x18` | `widget_collections` (`0x50` each), three ammo and battery thresholds |
| a collection | | name, scripting class (`weapon_stats`, `crosshair`, `shield`, `grenades`, `messages`, `motion_sensor`, `spike_grenade`, `fire_grenade`), sort layer, and blocks of state, placement, animation, render data, bitmap widgets (`0x54`) and text widgets (`0x44`) |
| a widget | | the same four blocks, then flags, a bitmap and sequence, or a font and input string |
| render data (`0x40`) | | shader type, two external inputs, four custom colours and scalars, six colour and six scalar outputs |
| `chgd` `chud_globals` | `0xf0` | `hud_globals` (colour sets and curvature per resolution), the `shaders` block (one vertex and pixel shader pair per shader type), sounds, training entries |

Names and layouts are Assembly's retail Halo 3 plugins, turned into definition files by `scripts/h3-plugin-to-def.py` and proved by the tag round trip on every `chdt` and `chgd` of Guardian ([tags.md](tags.md)). **V** by `disc_guardian_hud_tags_say_what_the_hud_is_made_of`: counts of tags, collections and widgets, one widget's shader, input, bitmap and anchor, the globals' blocks and the 1280 by 720 virtual frame.

A widget is gated by flag words (`state_data`): window state (resolution and split screen), unit, weapon, game and misc state. The plugin's notes: one matching bit per word is enough, and the flash words do not gate (the widget is drawn and an animation plays).

## What the plan draws

| Source | Halo 2 piece | Rule |
|---|---|---|
| Collections of class `shield`, `motion_sensor` and the two helmet frames | bitmap widgets on the unit's `nhdt` | `plan_unit`; only the 720p full-screen view; the shield's overshield layers, text and widgets that a flash alone shows are losses |
| Collections of class `weapon_stats`, `crosshair` | bitmap widgets on a weapon's `nhdt` | `plan_weapon`; the warning flashes and counts are losses |
| A `simple`, `really_simple` or `crosshair` shader | static, through `ui\hud\shaders\widget_gradient_flash` | the sprite as authored |
| A `meter*` shader on an input Halo 2 has | meter, through `ui\hud\shaders\ammo_meter` | needs a ramp bitmap ([Meters](#meters)) |
| A `text` widget on a number output | text, through `ui\hud\shaders\text_flash` | a count: input `0x33` reserve, `0x30` loaded, `0x32` battery (`h1hud::weapon_number_input`); a grenade count on 20 (frag) or 21 (plasma) |
| Frag and plasma grenade collections | the unit's widgets, gated by Halo 2's grenade type states (`h1hud::GRENADE_STATES`) | both anchor at the top left, so the selected type's shows there **S** |
| Spike and fire grenades, kudos counts, other text, messages | nothing | a named loss |

Placement (**Design**) is one rule for every piece, so a layout is checkable against a render:

| Quantity | Halo 3 | Halo 2 |
|---|---|---|
| Anchor | `top_left`, `top_right`, `bottom_left`, `bottom_right`; `crosshair`, `center`, `center2` | corners; centre |
| | `grenade_human`, `grenade_plasma` | top left |
| | `top_center`, `bottom_center` | centre, 240 up or down (Halo 2's frame is 480 high) |
| | `parent` | the collection's |
| Offset | collection offset plus widget offset, 1280 by 720 pixels, x right, y down | times `HALF` (0.5), the same directions |
| Registration | widget origin, -1 to 1 | `(origin + 1) / 2`, the fraction of the sprite that sits on the anchor point |
| Scale | collection scale times widget scale | times `HALF`, as an `nhdt` scale effect ([hud.md](../../extensions/h1-runtime/hud.md), "Placement") |
| Mirror | a negative scale on an axis | widget flag bit 0 (across) or 1 (up and down), the scale's size kept (E `0x22b29c`); a zero scale is a loss |
| State | | `h1hud::STATE` (a unit's) or `ACTIVE_WEAPON_STATE` (a weapon's): shown while the HUD is |

The anchor and offset signs are **S**: every Guardian collection's offsets point from the safe frame towards the screen edge, which fits y down and the origin as the sprite's anchor point. A render of the unit HUD against a retail capture verifies it. The 0.5 for both axes is **Design**: 1280 to 640 across, and the frame's height difference (720 against 480) is not corrected.

### Meters

Halo 2's meter shader fills where the texture's blue channel is below `hud_input1` ([h1-runtime/hud.md](../../extensions/h1-runtime/hud.md), "Placement"). A Halo 3 meter bitmap is plain art, so a meter takes a derived bitmap whose blue is the fill order. `h3_assets::ramp::meter_ramp` makes it from the sprite's size alone: an opaque grey A8R8G8B8 image of that size, rising across the long side (left to right when wide, bottom to top when tall). The fill is the sprite's rectangle; the art's shape is not carried, and the direction is **S** (a render against a capture verifies it). `hud::nhdt` takes the bitmap from a closure and leaves a meter out, naming it, when the closure has none.

| Halo 3 external input | Halo 2 input |
|---|---|
| `shield_amount` | 16 (the shield) |
| `weapon_ammo_loaded` | `0x36` (rounds) **S**: the hud-kit page lists it |
| `weapon_heat`, `weapon_battery` | `0x31`, `0x38` |

## The switch

`hud: halo3` in `content/halo3/sandboxes/halo3.sandbox.yaml` makes `hud::style_of` answer `HudStyle::Halo3` for a level built under it (`sandbox::Built::halo3_hud`, from the level entry's `hud`). `hud_swap::apply` then points each owner at the pair's `halo3` datum, and puts Halo 2's back when the style changes. A pair with no `halo3` datum is left as it is under Halo 3. `HudSwap::halo3` is optional in the manifest, so Halo 1 packages are unchanged.

## The importer step

`h2 import halo3` runs `h3_store_hud::hud` after the bitmaps. For each `chdt` with a shield collection (the player's) or a `weapon_stats` collection it plans, writes `<halo3 path>_h3_hud` as an `nhdt`, and puts one ramp bitmap per sprite size as `halo3\ui\chud\ramps\<w>x<h>`. A meter whose sequence gives no sprite size gets no ramp and is left out by name; the rest of its HUD is written. Errors are named, as for every step. The report prints the counts and each widget left out.

Each HUD's owners are recorded in `HudStep::pairs`: the map's `bipd` ending in the player's name for the unit HUD, the `weap` whose last path part is the HUD's name for a weapon's. They become `HudSwap` pairs when a level image names Halo 3 owners; no Halo 3 weapon or biped is in the store yet, so no pair reaches a manifest.

## What draws and what does not

| Part | State |
|---|---|
| Typed `chdt` and `chgd` | read, round trip proved on Guardian |
| Shield border, helmet frames, motion tracker frame, weapon panel sprites, crosshair sprites | planned and written as widgets |
| Shield and ammo meters | planned; written on ramp bitmaps |
| Weapon counts, frag and plasma grenades and their counts | planned and written |
| Spike and fire grenades, messages, training, navpoints, medals, scoreboards | not planned |
| Flashes (low shield, low ammo), animations (`chad` tags) | not planned: Halo 2's widgets have no animation tags |
| Per-resolution variants | the 720p full-screen view only |
| The stored `nhdt` | `h2 import halo3` |
| The pairs in a level's HUD swaps | not built |

## Not verified

- Anchor and offset signs, the registration reading and the single 0.5 factor (above).
- Halo 2's rounds input for the loaded-ammo meter.
- That Halo 2's `nhdt` draw takes Halo 3 bitmaps' sprite sequences as authored (it takes the converted sequence's first sprite).
- The text widgets' justification from the origin, and their size (Halo 2's number font, not Halo 3's).
- A render or a game run.
