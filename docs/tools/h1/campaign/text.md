# Halo 1 text: `ustr`, `hmt `, and their conversion to Halo 2

Halo 1 keeps its user-facing text in two tag groups. `crates/tools/h1-assets`
(`src/text/`) reads them through the [`h1map`](../assets/map-format.md) reader and
converts them to Halo 2 localized text ([localisation.md](../../../formats/tags/localization.md)):
string IDs, locale rows in the `matg` globals, one `unic` tag per Halo 1 list.

```
ustr / hmt  ──▶ h1_assets::text::convert::Locales ──▶ unic tags + English rows + matg descriptor
hmt         ──▶ rebuilt legacy hmt (HUD messages) ──▶ game_h1::h1_hud_text draws them
```

Evidence labels: **V** verified on the owner's retail disc by the ignored tests
`real_disc_every_string_list_decodes` (every `ustr` and `hmt ` on 10 campaign
levels, 13 multiplayer maps and `ui.map`, `$H1_ISO`) and
`real_disc_a30_converts_and_reads_back_through_halo_2`; **CE-V** checked on
Custom Edition maps (`dangercanyon`, `timberland`, `$H1_CE_DIR`) by
`custom_edition_text_reads_from_loc_map`; **E** an XBE address; **S**
unverified. No game text is in the crate or tests; tests build invented lists.

## `ustr`: unicode string list

**V** (418 tags, 5,397 strings): a block (count, address, unused) of 20-byte
elements followed by the strings packed in element order, little-endian UTF-16,
`size/2 - 1` units and a NUL.

| Offset | Type | Meaning |
|---|---|---|
| `00` | u32 | byte size of the string, NUL included; even, at least 2 |
| `04` | u32 | flags; 0 on the disc |
| `08` | u32 | offset from the tag's data address, **unpadded** |
| `0c` | u32 | tag-data address of the string's bytes |
| `10` | u32 | unused; 0 |

Campaign maps store strings unpadded, so `08` equals the address there (a30:
every element). Multiplayer and `ui.map` dword-pad the string data, so the
address leads by 2 per padded string (1,262 elements match exactly, 4,135
lead). The engine uses the address; the reader does too.

## `hmt `: HUD message text

**V** (34 tags, 400 messages): a 20-byte data reference to a UTF-16 blob, then
two blocks.

| Offset | Field |
|---|---|
| `00` | data reference (size, flags, offset-from-tag-start, address, unused) to the blob |
| `14` | block of 2-byte elements |
| `20` | block of messages, `0x40` each |
| `28`..`80` | zero padding (the blob starts at `+0x80` on every disc map) |

Element: `type` u8, `value` u8. Type 0 is **text**: the value is a length in
UTF-16 units, NUL included; type-0 lengths in tag order sum exactly to the blob.
Type 1 is **glyph** (**E** `0x000dfc14`): a controller glyph, an action bound to a
control, or an event parameter by index (shared `ui\hud\hud messages` uses 18,
32, 33, 24; a30's level messages use 26). No other type occurs; glyphs carry no
text.

Message (`0x40`):

| Offset | Type | Meaning |
|---|---|---|
| `00` | char[32] | name, NUL-padded ASCII |
| `20` | u16 | start in the blob, in code units (**E** `0xdfbd6`; V on a10, a30, d40) |
| `22` | u16 | first element |
| `24` | u8 | element count (**E** `0xdfbdf`) |
| `25`..`40` | | zero |

Messages tile the element block in order. A message's text is its parts in
order (`HudMessage::plain_text` drops glyphs): a `tutorial_x` of elements 0 to
2 is text "Press ", glyph 26, text " to do X".

## The scenario's text references

**V** on every campaign map (`ui.map`'s scenario sets none):

| Offset | Field |
|---|---|
| `574` | `ustr`: names scripts give placed objects (`custom_object_names`); null on a10, c20, d20 |
| `584` | `ustr`: in-game help text (`player_help_text_<level>`) |
| `594` | `hmt `: the level's HUD messages |

A non-null reference naming a tag of the wrong group is refused.

## Conversion to Halo 2

Halo 2 localized text is one structure per map: per language an index of
`(packed string ID, blob offset)` rows over a NUL-terminated UTF-8-like blob,
described by a descriptor in `matg` at `+0x188`; a `unic` tag is `0x34` bytes
whose nine `(start, count)` ranges select rows. Halo 1 has only English and
addresses lists by tag and index.

`h1_assets::text::convert::Locales` (the `Converted` pattern of
[models.md](../objects/models.md)):

- `add_ustr` mints one string ID per string, named `<Halo 1 tag path>\<index>`,
  interned into the `TagSet`. `add_hmt` names each message
  `<Halo 1 tag path>\<message name>` and drops glyphs (Halo 2 has its own).
  Rows append to one English table.
- Each list returns a `Converted` `unic`: 16 zero build bytes, the English range
  `[start, start + n)`, eight empty ranges.
- The blob is UTF-8; the engine narrows four-byte sequences to 16 bits, so text
  outside the BMP is refused (none occurs). `»`, `\r\n` and private-use
  characters pass byte-identical.
- `patch_matg` writes the English descriptor (row count, blob size, index and
  blob file offsets). The set is built once to learn the raw offsets
  (`BuildLayout::raw`), patched, and built again; the layout stays put.

Disc test: a30's 21 lists (19 `ustr`, 2 `hmt `) become 21 `unic` tags over 239
rows, each reading back through `tags::Localization` byte-identical.

## Campaign integration

| What | How |
|---|---|
| Level text | `h1_assets::text::scenario::LevelText` rebuilds `ustr` and mission `hmt ` as `unic` lists under `h1\<source path>`. The base's English rows keep indices and bytes; new rows append. `matg` describes the rebuilt index and blob with sector-aligned offsets (pinned builder: file prefix; scratch writer: local resources). Byte extents are rows times 8 and blob size (**E** `0x1a01e0`). `scnr +0x1f8` keeps the object-name `unic` reference |
| Legacy `hmt ` | Rebuilt from `tags::defs/hmt_.txt` beside its list. Halo 2's help and objective setters read `scnr +0x20c` for the datum, then the message pointer `hmt +0x14` and element pointer `+0x0c` (**E** `0x24c831`, `0x24c878`). Message indices keep source order. The compiler resolves tokens case-insensitively and fails if a HUD message term can't resolve (the native setter indexes the array directly). All 70 help and 44 objective setters name the message at their encoded index; each objective is one text run |
| Mission glyphs | Halo 1 draws literal controls 0 to 17, resolves 18 to 28 through its input-action table at `0x21bfc0`, handles 29 to 31 as literals (**E** `0xdfc14`..`0xdfd27`). The converter uses Halo 2 font glyphs and input-action substitutions (**E** `0x22d2ee`, `0x22dcbc`, `0x22df04`; [button-icons.md](../../../platform/input/button-icons.md)). The shared event list uses glyphs 32 and up as argument indices in the player HUD message entry (**E** `0xdfc65`..`0xdfd19`) |
| Interaction and pickup templates | The converter keeps the shared templates from `hudg +0xfc` and binds them to the native interaction and pickup string fields of rebuilt objects. At `0x13925f` the game already chose object and action; the hook uses that string ID to select a template and expands it with argument rows. Vehicle entry uses seat and vehicle names from `hudg +0xc0`, the vehicle's `+0x13c` and the seat's `+0xec` (**E** `0xe2d28`, `0xe2fc3`); flip uses the vehicle name |
| Weapon sprites | Pickup, swap and switch reminders use the silhouette from the weapon's `wphi +0x13c` in the `hudg +0xa4` bitmap (**E** `0xe2ed5`, `0xe2f5e`, `0xe31e7`, `0xdf520`). Each campaign pickup weapon with an authored icon becomes a static sprite: the converter crops its UV rectangle and stores ARGB4444 pixels and glyph metrics in the rebuilt `hmt `. Halo 2 measures and advances the sprite inline with text and glyphs; hooks supply metrics to the font cache (**E** `0x140b20`, `0x140b80`, `0x141020`) and pixels to the atlas upload (**E** `0x140870`, `0x140960`, `0x1f85f`). The cache key includes pixels and metrics. A weapon with no sprite uses its label |
| Exit vehicle and swap powerup | On the native interaction fallback (**E** `0x191976`), `exit_vehicle` names the local unit's live parent vehicle in a valid seat with local input enabled and Action unclaimed by scripts (a10's cryo lesson supplies its own row, `tutorial_action_1`; Halo 1's action 3 reads the parent's icon-message row, **E** `0xe2dd4`, `0xe25d0`). `swap_powerup` names held then nearby powerup (**E** `0xe2d77`); the nearby candidate comes from Halo 2's pickup scan (**E** `0x1508e0`, `0x150e30`) and counts only when the unit is on foot and its held-equipment slot (**E** `0xccb80`) holds a live powerup of a different type. Xbox Halo 1 compares the incoming type with itself at `0xf5939`, leaving action 5 unreachable, so the converted trigger compares the two equipment definitions and uses the source pickup text when the icon-message row is the placeholder. The press uses native attach/detach (**E** `0x151c90`, `0xb8ee0`, `0xb9a50`) to exchange items; automatic pickups with an empty held slot use the native scan |
| Custom phrase and counts | The source control placement's `+0x34` is a one-based custom phrase index (**E** `0x118f16`, `0xe2e30`), kept through placement remapping; the hook reads the object's placement index at `+0x1a` (**E** `0x191cf0`, `0xb7c87`), so two instances of one switch can differ. Pickup notifications use the item row at `+0x180` (**E** `0xe0147`); the next row's `%d` becomes the queued-count substitution U+E422 (**E** `0x24caf4`, `0x24d472`, `0x22d9e0`); counted ammo and grenades use the native queue's singular/plural and accumulation |

## Multiplayer pickup text

Halo 2 picks the interaction and item before looking up the prompt. The weapon
action reads a string ID at `weap +0xcc..+0xdc` (**E** `0x191d89`..`0x191e42`);
automatic power-up pickup reads `eqip +0xe0` (**E** `0x151fc3` to `0x191fc9`).
Both go through the HUD lookup at `0x13925f`, which reads the `unic` at `hudg
+0x3f8` (Coagulation's names `ui\hud\hud_messages`, V). The battle rifle's rows
use the interact binding and a weapon glyph; its notification names the rifle.

Converted weapons' fields would be zero and the scenario would carry no `hmt `.
Halo 1 holds the templates in `hudg +0xf0`, the item text in `hudg +0x94`, the
icon atlas in `hudg +0xa4` (V). `PickupText` (`h1_assets::text::multiplayer`)
builds a shared event `hmt ` from them, attaches it to `scnr +0x208` before
pruning (pinned and fresh writers both carry it) and binds the route IDs to the
rebuilt item slots. `game_h1::h1_hud_text` expands the selected template; the
stock renderer substitutes the player's button glyph.

In the Halo 1 sandbox the weapon name comes from the source `item +0x180` row.
Its picture is the Halo 2-style glyph `h2 import halo1` drew from the weapon's
model (private-use U+E700 + slot, added to every font by the `glyphs` kit;
Halo 2 rows name the battle rifle's U+E112; [button-icons.md](../../../platform/input/button-icons.md),
"Halo 1 weapon glyphs"), else the authored silhouette from `wphi +0x13c` (**E**
`0xe0147`, `0xe2ed5`, `0xe2f5e`). The MP weapon argument shows name and picture
inline; the campaign's the picture alone; a weapon with neither shows its name.
The Halo 2 sandbox's equivalent weapons use retail rows. The retained Halo 1
overshield, camouflage and health pack use their named pickup notification in
either sandbox (Xbox power-ups are automatic; the icon-message field holds a
placeholder, V).

## Script control and the native HUD draw

Every slot below has a native evaluator. `h1campaign::scripts::hud::BUILTINS`
checks evaluator address and signature in the retail XBE when naming a slot. No
retail Halo 2 scenario calls these slots or 657 to 663.

| Halo 1 builtin | Halo 2 slot | Evidence |
|---|---:|---|
| `show_hud` | 625 | **E** `0x2aa5e0` sets the HUD visibility byte |
| `show_hud_help_text` | 626 | **E** `0x2aa640` sets the legacy help flag, returns the boolean |
| `enable_hud_help_flash`, `hud_help_flash_restart` | 628, 629 | **E** `0x2aa700`, `0x2aa770` |
| `hud_clear_messages` | 664 | **E** `0x2aae20` clears the display queue via `0x24cdaf` |
| `hud_set_help_text`, `hud_set_objective_text` | 665, 666 | **E** `0x2aae40`, `0x2aae90` pass the short index to `0x24c831`, `0x24c878` |
| `hud_set_timer_time`, `_warning_time`, `_position` | 667 to 669 | **E** `0x2aaee0`..`0x2ab002` |
| `show_hud_timer`, `pause_hud_timer`, `hud_get_timer_ticks` | 670 to 672 | **E** `0x2ab010`..`0x2ab12c` |

`h1_contract::hud_builtins::CONTROL_BUILTINS` reserves retired entries with
retail signature `(boolean) -> void` and shared evaluator `0x2ab130`. The hook
evaluates the argument with the retail VM at `0x209d50`, returns through
`0x209ae0`, and runs only when the scenario names a rebuilt mission HUD. The
slots are independent of AI's slot 300.

| Slot | Control |
|---:|---|
| 657 | `hud_show_health` |
| 658 | `hud_blink_health` |
| 659 | `hud_show_shield` |
| 660 | `hud_blink_shield` |
| 661 | `hud_show_motion_sensor` |
| 662 | `hud_blink_motion_sensor` |
| 663 | `hud_show_crosshair` |
| 903 | `display_scenario_help` |

Slot 903 has the retail discarded `(short) -> void` signature. Halo 1's
evaluator `0xf2f30` passes a help-list row to `0xd0930`. The converter appends
the scenario's help rows to its HUD tag with their own base index so mission
indices still address the original messages; the evaluator shows the row in the
native help panel. a30's two cave rows use `%move`, `%look`, `%left-stick`: the
first pair follows the player's thumbstick layout at `0x51ea18 + 0x1c * port +
0x18` (**E** `0x22df4c`), the last token always shows the physical left stick.

**Draw path.**

- `game_h1::h1_hud_text` restores the link between selection and drawing. Halo
  2's legacy display already tests an objective's hold time and the help
  visibility flag (`0x24d02c`, `0x24d045`) and copies an inline UTF-16 buffer
  at `0x24d2b7`. The hook opens that path for the selected message with a
  full-length buffer for substitution, measurement and draw; Halo 2 draws it
  with its own font and current bindings. Objectives have priority during their
  native hold time. Help flashing applies `hudg +0xd0`, sampled from the
  script-controlled tick (`+0x1380` in HUD state); Halo 1's draw passes that
  record to its flash curve (`0xdf9d3`, curve `0xe04b0`).
- The countdown uses the legacy draw's final text pass (`0x24d67f`, `0x24d698`,
  `0x24d6bb`) while the timer shows, taking the script's corner and offsets;
  a warning colour starts at the native threshold; it replaces the normal
  auxiliary label while up.
- Flags reflect the stores in Halo 1's evaluators (`0xee820`..`0xee580`). The
  widget gate at `0x13ac87` matches string IDs recorded at conversion; the radar
  blip draw at `0x1a2823` follows the motion-sensor visibility gate.
- Health and shield panels and the two radar layers keep their bitmap alpha.
  Each layer carries its own colour pair and flash timing from `unhi`
  (static draw `0xe18ed`, flash curve `0xe04b0`); the sampled ARGB goes into
  the widget shader's active combiner constants at draw time (**E** `0x22a7dd`,
  `0x18ee0`, `0x1b050`), and the material cache is restored after the native
  upload. Fill and blip passes keep the separate widget behaviour at `0xdd2ea`,
  `0xdd52e`, `0xdd690`.
- Retail HUD readers consume the first `0x18` bytes of the rebuilt `hmt `; the
  rest is converter metadata for message lists and widget controls. Hooks check
  the marker and call site. The simulation thread writes control bits and blink
  start ticks from scripts; the render thread reads guest state and uses native
  draw calls.

## Commands

The campaign import installs the converted lists. `h2 h1 tags` lists source
`ustr` and `hmt ` tags; `h2 strings` reads the localized lists in a converted map.

## Custom Edition text

On a Custom Edition (v609) map the `ustr`, `font` and `hmt ` tags are resources
in the shared `loc.map` (`Tag::resource`). The readers take bytes with
`tag_data` and resolve addresses through `tag_view` (the resource itself, with
addresses as offsets from its start; on an Xbox map, the tag data). Layouts are
otherwise unchanged. **CE-V:** every `ustr` and `hmt ` of `dangercanyon` and
`timberland` reads. There is no `font` reader; the test only checks each resolves.

```
H1_CE_DIR=/path/to/h1pc cargo xtask test -p h1-assets --disc -E 'test(custom_edition_text)'
```

## Verifying on the disc

`real_disc_every_string_list_decodes` prints per map the `ustr`/`hmt ` counts,
string and message totals and glyph counts (disc-wide **418 `ustr`, 5,397
strings; 34 `hmt `, 400 messages; 0 failures**).
`real_disc_a30_converts_and_reads_back_through_halo_2` prints the unic and row
counts and the strings-checked count (239). Run the ignored tests of `h1-assets`
with `H1_ISO=/path/to/halo1.iso` set.

## What's left

| Item | State | Where |
|---|---|---|
| Mission HUD hooks (slots 657 to 663, 903, countdown, help/objective draw) | statically checked against the two discs and XBEs; integration pass in game not done | `game_h1::h1_hud_text` |
| `font` reader for Custom Edition | none; only resolves | `h1-assets` text |
| Halo 1 glyph mapping beyond the converted set | Halo 2's own glyphs stand in | [button-icons.md](../../../platform/input/button-icons.md) |
| Pickup text in the Halo 1 sandbox for weapons with no glyph or silhouette | shows the name | `h1_assets::text::multiplayer` |
