# Halo 1 text: `ustr`, `hmt `, and their conversion to Halo 2

Halo 1 keeps its user-facing text in two tag groups. `crates/games/h1-assets`
(`src/text/`) reads them through the [`h1-map`](../assets/map-format.md) reader and
converts them to Halo 2 localized text ([localisation.md](../../../formats/tags/localization.md)):
string IDs, locale rows in the `matg` globals, one `unic` tag per Halo 1 list.

```
ustr / hmt  ──▶ tag_writers::locales::Locales ──▶ unic tags + English rows + matg descriptor
hmt         ──▶ rebuilt legacy hmt (HUD messages) ──▶ h1_runtime::h1_hud_text draws them
```

Evidence labels: **V** verified on the owner's retail disc by the ignored tests
`real_disc_every_string_list_decodes` (every `ustr` and `hmt ` on 10 campaign
levels, 13 multiplayer maps and `ui.map`, `$H1_ISO`) and
`real_disc_a30_converts_and_reads_back_through_halo_2`; **CE-V** checked on
Custom Edition maps (`dangercanyon`, `timberland`, `$H1_CE_DIR`) by
`custom_edition_text_reads_from_loc_map`; **E** an XBE address; **S**
unverified. No game text is in the crate or tests; tests build invented lists.

## `ustr`: unicode string list

A block of 20-byte elements (size, flags, offset, address, unused) over packed little-endian UTF-16 strings; the engine and the reader use the address field. **V** on 418 tags, 5,397 strings. Layout and the multiplayer padding rule: [reference](notes/2026-12-05-text-reference.md#ustr-unicode-string-list).

## `hmt `: HUD message text

A data reference to a UTF-16 blob, a block of 2-byte elements (type 0 text with a length, type 1 glyph) and a block of `0x40` messages that tile the elements in order. **V** on 34 tags, 400 messages. Offsets and element rules: [reference](notes/2026-12-05-text-reference.md#hmt--hud-message-text).

## The scenario's text references

The scenario's `ustr` (object names, help text) and `hmt ` (HUD messages) references sit at `scnr +0x574`, `+0x584`, `+0x594`. Table: [reference](notes/2026-12-05-text-reference.md#the-scenarios-text-references).

## Conversion to Halo 2

Halo 2 localized text is one structure per map: per language an index of
`(packed string ID, blob offset)` rows over a NUL-terminated UTF-8-like blob,
described by a descriptor in `matg` at `+0x188`; a `unic` tag is `0x34` bytes
whose nine `(start, count)` ranges select rows. Halo 1 has only English and
addresses lists by tag and index.

`h1_assets::text::convert` supplies rows to `tag_writers::locales::Locales`.
Each list becomes a `Converted` tag as in [models.md](../objects/models.md).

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

`h1_assets::text::scenario::LevelText` rebuilds level `ustr` and mission `hmt ` as `unic` lists under `h1\<source path>`; the base's English rows keep their indices, new rows append. Each list keeps its rows in source order (`LevelText::unic_payloads`); a level in the tag store carries them as the `unic`'s payload, which a build from the store mints again ([asset-store-levels.md](../asset-store-levels.md)). Legacy `hmt `, glyphs, interaction and pickup templates, weapon sprites, exit-vehicle and swap-powerup prompts and custom phrases each have a row with the XBE evidence: [reference](notes/2026-12-05-text-reference.md#campaign-integration).

## Multiplayer pickup text

Halo 2 chooses the interaction and item, then looks up the prompt string ID at `0x13925f`. `h1_assets::text::multiplayer::PickupText` builds a shared event `hmt ` from Halo 1's `hudg` templates, attaches it at `scnr +0x208` and binds the route IDs to the rebuilt item slots; `h1_runtime::h1_hud_text` expands the selected template. Field offsets and the sandbox picture rules: [reference](notes/2026-12-05-text-reference.md#multiplayer-pickup-text).

The pickup argument can name an [installed font glyph](../../../platform/input/button-icons.md#halo-1-weapon-glyphs) or a silhouette in the map. For U+E500 through U+E5FF, `h1_runtime::h1_hud_text::silhouettes` reads the matching row of the converted `hmt ` tag. The guest and [native overlay](../../../engine/native-render/ui/native-hud-overlay.md#glyphs) share the row's advance and offsets, and the overlay draws its ARGB4444 pixels. The map marker, row index, dimensions, byte count and cache key are checked before a row is used.

## Script control and the native HUD draw

Halo 1 campaign scripts control tutorial timing, including the cryotube
calibration. On these levels, `h1_runtime::h1_hud_text` skips Halo 2's automatic
lessons at `HUD_TRAINING_DRAW` (`0x1e6fe0`) unless the box has an explicit
scripted message. This applies across HUD and sandbox choices and to resumed
checkpoints. CE help and objectives keep their own visibility controls.

On solo Normal, the Pillar of Autumn shows health before the pod opens.
The shield and its warning mask stay hidden through target calibration.
The shield appears and blinks at the start of the charge test. The tracker
stays hidden until its lesson after the bridge.

`h1_assets::text::hud` maps the unit HUD names from each game to the
mission's component controls. `h1_runtime::h1_hud_text::controls` hides
the extra empty inventory panels while both shield and tracker are hidden.
Weapon widgets with the same names keep their own visibility rules.
Co-op and other difficulties skip the calibration controls.

Across all HUD styles, `h1_hud_text::mission_ink` gives scripted help and objectives a black one-pixel shadow. Help takes the mission's flash colour and opacity. Objectives keep their own colour and fade. Contextual prompts such as a vehicle exit use Halo 2's own prompt colours.

At `HUD_TEXT_SETUP` the fourth stack argument points to the face colour
(`0x13edbc` → `0x13ec70`) and EDI supplies the shadow (`0x13edd6`).
The substitution hook restores both caller locals after setup because
the countdown reuses them in the opposite order.

The exit prompt disappears when the rider starts leaving the seat.
`h1_hud_text::prompts::exit_subject` checks the unit's active exit action
(`0x1d`, tested at `0xeaba2`) because the parent and seat remain set
through the Pelican exit animation.

The scenario countdown uses `sim_script::natives::hud_timer` and the same HUD fields that `h1_runtime::h1_hud_text::timer` draws. The Maw's escape script reads `hud_get_timer_ticks` at the finish volume. A positive value starts the finale. Zero or less runs the timeout sequence.

Every HUD builtin slot (664 to 672 messages and timers, 657 to 663 controls, 903 `display_scenario_help`) has a native evaluator that `h1_campaign::scripts::hud::BUILTINS` checks by address and signature in the retail XBE. `h1_runtime::h1_hud_text` draws the selected message through Halo 2's legacy HUD path, with the countdown, help flashing and widget colours handled in its hooks. Slot table, evaluator addresses and draw path: [reference](notes/2026-12-05-text-reference.md#script-control-and-the-native-hud-draw).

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

A text tag is found in `loc.map` by its path. With no `loc.map` (the owner's
`h1pc` has none), it is the inline copy of the same group and path in a text
donor: the import's `--ce` folders' `ui.map`, then the Xbox disc's `ui.map`
(`h1_map::TextDonor`, `H1Map::resolve`).

In `h1pc`, `ui.map` holds 101 of each
PC level's 104 text paths, the HUD messages and pickup text among them; the
three it lacks (both `pause_game_options` and `var_kill_penalty`, under
`ui\shell\`) are Halo PC's own shell menu text, which the Xbox disc's `ui.map`
lacks too and no Halo 2 screen reads. They are not converted and not said: only
`import.log` names them (`H1Map::is_pc_menu_text`, `ResourceReport::menu_text`,
counted as `PC menu text` in the map's resource line). Any other text no source
has (a `ui\hud\` message) is said once per map (`H1Map::missing_text`) and not
converted; a level that reached one is named for reaching a tag nothing put.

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
| Mission HUD hooks (slots 657 to 663, 903, countdown, help/objective draw) | statically checked against the two discs and XBEs; integration pass in game not done | `h1_runtime::h1_hud_text` |
| `font` reader for Custom Edition | none; only resolves | `h1-assets` text |
| Halo 1 glyph mapping beyond the converted set | Halo 2's own glyphs stand in | [button-icons.md](../../../platform/input/button-icons.md) |
| Pickup text in the Halo 1 sandbox for weapons with no glyph or silhouette | shows the name | `h1_assets::text::multiplayer` |
