# Adding UI: screens, lists and setting rows as tag data

Status: Design. The `ui` package, retail tag edits, injected `wgit` tags and the Studio and agent API methods named below are built; screens that read their rows and values from retail data points, and the migration in the second half, are not.
Code: `content/ui/` (the package), `crates/formats/content/src/package/` (manifest, load order), `crates/apps/boot/src/packages.rs`, `crates/tools/workspace/src/screens.rs` and `skins.rs` (package build), `crates/extensions/game/src/ui_kit/inject/`, `ui_kit/retail_edits/` and `ui_kit/skin.rs` (tags), `crates/apps/studio/src/api/` (`ui_check.rs`, `ui_export.rs`, `preview/`). Tests: `workspace::screen_tests`, `workspace::skin_tests`, `ui_kit::inject::tests`, `ui_kit::retail_edits::tests`, `ui_kit::skin::tests`, `api::ui_check::tests`.
Switch: none.

Custom UI is a content package. A screen, a list or a setting row is tag
data in the maps the game reads its UI from: a `wgit` screen of ours on a
retail screen's class, or an edit to a retail screen's tag. Values that
come from Rust reach the screen through a data point the retail class
already reads (the setting definitions, the level lists, the content
list, the string table). Rust builds and checks the tags, serves the
data and answers the editor; the game's own UI code runs the screen.

```mermaid
flowchart LR
  Y[content/ui/ package<br/>screens/*.yaml, retail-edits/*.yaml,<br/>settings/*.yaml] -->|PackageRewrite| M[maps: mainmenu, shared,<br/>single_player_shared]
  R[Rust data feeds<br/>settings store, levels,<br/>variants, Live HLE] -->|retail data points| G
  M -->|wgtz, wgit, goof, sily, wigl| G[retail screen classes<br/>in the game]
  S[Studio: ui.*, package.*] --> Y
  S -->|pair.preview| G
```

## What goes where

| You want | Write | The class that runs it | Where its data comes from |
|---|---|---|---|
| a retail screen moved, a block copied, a string changed, more rows shown | a retail edit, `content/ui/retail-edits/<screen>.yaml` | the retail screen's own | its tag |
| a settings page | `sily` setting definitions and a `goof` page (the `settings` item, below) | the variant editor's lists and `low_level_settings` (screen 223) | the setting getter and setter (`0x2373be`) |
| a list of maps | slots of the UI level data | the map lists | `globals +0x178`, its multiplayer levels block (`0x19c5f0`) |
| a list of game variants | built-ins in `goof +0x28`, saved variants | the variant pickers (`mp_variant_select`) | the content list at `[0x51ea14]`, filed by `0x217080` |
| a question or a message | an entry in the error table, `wigl +0x88` | the one- and two-button dialogs (screens 8 and 7) | the table entry's string ids (`0x23661f`) |
| text that changes at run time (a name, a count) | a string with a substitution unit | any text widget | the unit's handler (`0x22d2ee`, table `0x470200`) |
| a new screen's look | `content/ui/screens/<name>.yaml` on a retail template | the template's class (Open question 1) | as the rows above |

The tag says how a screen looks and which string ids it shows. What a
row's press does and where a list's rows come from is the class's
([settings-menu.md](settings-menu.md), "Screens, panes, lists (Local)"). So a
new screen picks the retail class whose rows come from the data you
can feed, and the YAML only places and skins it.

## How to add new UI

### 1. Open the package

`content/ui/` is the always-on `ui` package. A mod's UI is a package of
its own that comes later in the load order
([studio-redesign.md](../editor/studio-redesign.md), "Identity,
dependencies and load order").

| Step | Studio | API |
|---|---|---|
| list the set in load order | the **Packages** root | `package.list` |
| make a package | the **Packages** root | `package.new {id, name}` |
| open the `ui` package | the **Packages** root, `ui` | `package.read {id: "ui"}` |
| list our screens and retail screens | the UI Screens tree | `ui.screens` |

### 2. Change a retail screen

A retail edit names the screen tag, its map, a pane and ordered edits
(`set_rect`, `hide`, `duplicate`, `set_string`, `set_image`,
`set_list_rows`, `set_list_skin`;
[ui-in-maps.md](ui-in-maps.md), "Retail edits as data").

1. Show the screen: `ui.pick {retail: "<tag>"}`.
2. Edit it: `ui.select`, `ui.move`, `ui.set_rect`, `ui.hide`,
   `ui.duplicate`, `ui.set_string`, `ui.set_skin` (the canvas does the
   same by drag).
3. Write the file: `ui.export_edits {path: "content/ui/retail-edits"}`.
4. List it: `package.item.add {id: "ui", item: {kind: "screen-edits",
   source: "retail-edits/<screen>.yaml", maps: ["mainmenu"]}}`.

### 2b. Put a list's scroll arrows elsewhere

A list draws its scroll arrows at its skin's offsets, so a list that
wants them elsewhere is on a skin whose offsets put them there: a retail
skin, or a skin of ours.

1. Write `content/ui/skins/<name>.yaml`: `name` (the new tag's path),
   `from` (the skin it copies), `arrows` (`up` and `down`, top-left
   offsets from the list's left and top) and, when it must be a given
   number, `index` (`ui_kit::skin`).
2. List it: `package.item.add {id: "ui", item: {kind: "skin", source:
   "skins/<name>.yaml", maps: ["mainmenu"]}}`. The build adds the skin
   after the map's own, so its index is the map's skin count at that
   point (the build stops, naming the count, when `index` differs).
3. Point the list at it: `ui.set_skin {skin: <index>}` on the screen
   shown, then `ui.export_edits` (a `set_list_skin` edit), or write
   `set_list_skin` in the screen's retail edit file by hand.

### 3. Add a screen

A screen of ours is a `wgit` cloned from a retail template of the same
map and listed in that map's `wgtz` under an id from `0x4000` up
([ui-in-maps.md](ui-in-maps.md), "How it works").

1. Write `content/ui/screens/<name>.yaml`: `screen`, `kind`, `layout`,
   `backing`, `states`, `widgets`, `rows`
   ([ui-builder-yaml-editor.md](ui-builder-yaml-editor.md), "Screens in
   YAML"). Rows that list data name their source (`source: levels`,
   `source: variants`, `source: settings.<page>`) instead of fixed rows.
2. Name the template whose class runs it: `class: <retail screen tag>`
   (Open question 1).
3. Add it to the `screens` item's `inputs` in `content/ui/package.toml`
   (`package.item.set`), and save edits made in Studio with `ui.save`.

### 4. Add a setting row

A setting is a `sily` tag: a setting number, title, capitals title, help
and a block of options (default flag, value, label)
([variants.md](../editor/variants.md), "The schema"). A page is a `goof`
page listing `sily` references. The retail editor lists a page's
settings and opens `low_level_settings` on one; its press goes through
the setter.

1. Add the row to `content/ui/settings/<page>.yaml`, by hand or with
   `ui.setting.add {page, key, title, feed, options, default}`. A row has
   a number from `0x1000` up, a `feed`, its labels and its values. The
   package build (the `settings` item) writes a `sily` per row and a
   `goof` page per file ([ui-in-maps.md](ui-in-maps.md), "Setting pages
   as data").
2. Name where the value lives in `feed`: `ext.<field>` (the record's
   extension block), `record.<n>` (a retail setting of the record that
   retail has no row for), `store.<key>` (a `settings::Store` setting) or
   `list.<source>.<slot>` (a row of a list, below). A feed that is
   nothing is a named error when the pages load.
3. Bind the page's screen to it (`source: settings.<page>`).
4. The value: the setter and getter hooks (`setting_feed::guest`) hand a
   number of ours to `setting_feed::Feed`, which reads and writes the
   record's bytes or the store, so the page, `h2 settings` and the record
   agree.

#### The setter and getter

| | Address | In | Out |
|---|---|---|---|
| setter | `0x2373be` | EAX the setting number, EBX the value, ESI the 0x130-byte record | nothing; plain `ret`, no stack arguments |
| getter | `0x2374f0` | EAX the setting number, EDI the record | EAX the value; ESI is kept; plain `ret` |

Both look the number up in the descriptor table at `0x470828` (`0x70`
entries). A number outside `0..0x70`, or a null entry, leaves the setter
doing nothing and the getter answering 0, so a number of ours (`0x1000`
and up) never reaches a retail descriptor. The hooks (`SETTING_SET`,
`SETTING_GET`) answer a number the feed owns and continue to the retail
body for every other. A press that changes a value reaches Rust only
through this setter (decision 3, Open question 3).

#### Rows that vary

A page's rows are fixed when the package is built, but a script's options
and marks change with the record. A `lists:` entry in the page file is a
repeat over a list the feed answers: `max` slots numbered from `number`,
each a `sily` of `choices` options (the values `0..choices`, the index of
the row's choice), fed by `list.<source>.<slot>`. A `ListSource`
(`setting_feed::lists`) gives the rows for the record being edited:
title, help, choice labels and the index chosen. Slot `n` is its row `n`;
a slot past its rows has no row. `script_options` is the first source: the
options of the rules script the record's block names.

#### Open a settings page from a row

A row of one of our list screens opens a page of ours with
`ui::Row::page(label, page_id)`, `page_id` being the page file's `page_id`.
Its press is `Chosen::Page(page_id)`, which `list_class::open_page` carries out
as the variant editor's rows do: `0x2c83e6(page_id, window, slot, 1 <<
player)` (stdcall, `ret 0x10`), with the pressing screen's own window and
slot, so the retail page screen opens above it and B returns to it. No
screen has such a row yet: the page screen draws no text for a page's
named string ids (slice 3, "Left"), so Video's Graphics row opens a screen
of ours that lists the same file's rows
(`video_screen::GRAPHICS_SCREEN`, `graphics_options::page`,
`content/ui/settings/graphics.yaml`, whose page id is
`video_screen::GRAPHICS_PAGE`).

The page screen finds the page by `page_id` in the main menu map's `goof`
(`0x236a3a`), and a game's maps have no `goof`, so the `settings` item names
`maps = ["mainmenu"]` and the row does not open its page in a game
(`open_page` says so in the log). Opening one from the pause menu needs the
page in that map's own `goof`; `inject::settings::read_facts` refuses a map
with none.

### 5. Feed a value from Rust

| Data | Retail point | Our feed |
|---|---|---|
| a setting's value | getter and setter (`0x2373be`) | `settings::Store`, `variants::ext` |
| maps of a category | UI level data slots (`0x19c5f0`, filled as `0x19be00` fills a `patch.lvl` slot) | map pack, mods, Halo 1 maps (`map_slots`, `map_select`) |
| campaign levels | the UI level data's campaign blocks (`+0x0`, `+0x8`) | `campaigns::extend`, `campaign_cards` |
| game variants | the content list (`0x217080`, `[0x51ea14]`) and `goof +0x28` | `community_variants`, `game_variants`, rules bundles |
| a dialog's words | the error table (`wigl +0x88`, `0x23661f`) | entries written at package build |
| a name, count or status | a substitution unit's handler | the handler's own source (gamertag, map name, counts) |
| friends, invites, downloads | the Live HLE's enumerations (`XFindFirstContent` `0x33080a`, the friends list) | `live_hle` |

A feed writes data the class reads. It does not draw, does not build
widgets and does not register a screen.

### 6. Check, render and preview

| Step | Method | Shows |
|---|---|---|
| layout checks | `ui.check {screen?}`, `check.run` | fit, overlap, safe area, legend, focus, missing glyphs (`ui.draw` for a state that does not draw) |
| every state on one sheet | `ui.sheet`, `ui.consistency` | the screen's states side by side |
| one picture | `ui.render {out}` | the screen drawn on the CPU from the disc's tags |
| package checks | `package.check` | malformed edit files, missing inputs |
| in a running game | pair, drive with the game's `ui.press`, then `pair.preview {what: "ui", target: "<screen>"}` | `ui.audit`'s active surface, `ui.stack`, a capture |

A content lane's report attaches the render paths, the `ui.check`
output and the `pair.preview` result
([h2-studio-content skill](../../.claude/skills/h2-studio-content/SKILL.md)).

### 7. Art for a new screen

A screen shows our own art in its slot, not a retail picture standing in.
The jobs live in `content/ui/art/generate.yaml`; `scripts/ui-art-generate.py`
queues them in Studio.

| Step | Do | Result |
|---|---|---|
| 1 | Add a job to `content/ui/art/generate.yaml`: `id`, `title`, `uses` (the retail picture it replaces), `bitmap` and `image: new` (with `like`), `references` (the slot's retail neighbours, for style), `prompt` (the look, never a game's logo or asset by name), `style` (a name in `styles:` for a look other than the manifest's, as the Settings pane pictures' `blueprint`), `review.note` | one job per picture |
| 2 | Start Studio with `H2_IMAGEGEN=codex` and `H2_IMAGEGEN_CODEX_MODEL=gpt-6.2-astra` ([switches](../runtime/switches.md)), then run `scripts/ui-art-generate.py <id>` | `image.generate {review}` runs; the picture is a pending item |
| 3 | Review it in Studio's Review panel ([Reviewing agent work](../editor/editor-guide-content.md#reviewing-agent-work)) | Accept, Comment or Discard |
| 4 | Accept | the picture is written to the slot as one Textures undo step and saved with the map |
| 5 | Export the accepted art to `content/ui/art/<id>.png` and list it in the bitmap's `bitmap-images` item in `content/ui/package.toml` | the package build appends it to the retail bitmap |
| 6 | Comment, then run the script again | the job regenerates with the comment added to its prompt |
| 7 | Point the screen's `art` or `icon` at the new image, then `ui.render` and `ui.check` ([6](#6-check-render-and-preview)) | the slot shows our art |

The script skips a job whose review is accepted or still open. A job
with `blocked:` is skipped until its bitmap is named. `--dry-run` prints
the jobs. No Studio method reports its image source, so the script checks
its own environment and the first answer's `generator`
(`image.generate` in [agent-api-media.md](../editor/agent-api-media.md#generating-images)).

Images added to a retail bitmap. A `bitmap-images` item
(`crates/tools/workspace/src/bitmap_images.rs`) names the retail bitmap
(`tag`), the retail image the new ones are shaped like (`like`, default 0)
and the PNGs in `inputs`, in order. The build fits each PNG to that
image's size and format (`workspace::fit`, the fit Studio previews with),
encodes it with `assets::encode`, and appends it after the bitmap's own
images. An image's index is the retail count plus its place in the list,
so it stays put while the list only grows at the end.

Read the retail
count from the tag (`h2 tag mainmenu <bitmap> bitm`, the images block's
count), not from the panes that use it: a bitmap can end in blank 4 by 4
images no pane shows.

| Bitmap | Item's `tag` | Retail images | `like` | Ids, in order |
|---|---|---|---|---|
| Xbox Live pane pictures | `ui\screens\game_shell\xbox_live\xbox_live_main_menu\xbox_live` | 8 | 2 | `live-clankermatch`, `live-coop`, `live-forge`, `live-firefight`, `live-browser`, `live-mods`, `live-custom-games` |
| Xbox Live hub plates (512 by 256) | `ui\screens\game_shell\xbox_live\xbox_live_main_menu\xbox_live` (the item after the pictures) | 15 (the 8 and the 7 pictures above) | 7 | `live-plate-bulletin`, `live-plate-roster` |
| Settings pane pictures | `ui\screens\game_shell\settings_screen\settings` | 3 | 1 | `picture-video`, `picture-voice` |
| Select Game pane pictures | `ui\screens\game_shell\mp_game_select\mp_games` | 9 | 0 | `picture-party-games`, `picture-firefight`, `picture-siege` |
| Menu icons | `mp_games2` | 11 | 0 | `icon-firefight`, `icon-clankers`, `icon-clankermatch`, `icon-halo1`, `icon-filters`, `icon-quick-options`, `icon-video`, `icon-voice`, `icon-siege`, `icon-forge`, `icon-party-games` |
| Skull bases | `difficulty_options` | 4 | 3 | `skull-base-silver`, `skull-base-gold` |

A bare `tag` name finds the one bitmap of the map that ends so; two that
do is an error naming both. The build's report lists each appended image
(`Report::images`: bitmap, id, index).

The game reads the indices from `game::ui_art`, which lists the same ids
in the same order. The Xbox Live panes pick images 8 to 13 of the
`xbox_live` bitmap (`custom_games::PANE_PICTURES`, built from
`ui_art::xbox_live_image`; table in
[bots-clankermatch.md](bots-clankermatch.md), "Pane pictures"). A test in
the workspace crate (`the_ui_package_lists_the_art_the_game_reads`) fails
when `content/ui/package.toml` and `ui_art` differ, and a disc test
(`ui_kit::preview::retail_tests::the_art_tables_count_the_retail_images`)
when a retail count in `ui_art` is not the disc's.

A missing PNG is a build error naming its path. The one exception: while
`content/ui/art/` holds no `.png` file at all, the item is skipped, and the
build's report names it (`Report::skipped`). Once the directory holds any
PNG, every listed PNG is required. Until the images exist, an index past
the bitmap's image count leaves the pane on the Custom Game picture, so
nothing draws a missing image.

Skulls take two jobs, a silver base and a gold base, then one composite
per skull: its glyph on the base's forehead. Studio has no call that
pastes one image on another (`image.edit` is generative), so the composite
is a package build step (slice 5 above) and the manifest's `composites`
block lists what it takes.

### The Xbox Live hub

The hub (screen 186, `xbox_live_main_menu`) has three designs as retail
edit files, rendered from Studio before one ships. Each design has a file
per pane (`xbox_live_main_menu.yaml`, `.pane1.yaml` to `.pane3.yaml`; the
panes share their blocks, so the edits are the same) under
`content/ui/retail-edits/`.

| Design | Directory | Plate art (index) | What it changes |
|---|---|---|---|
| A, bulletin plate (default) | `live-hub-a/` | `live-plate-bulletin` (15) | news plate swapped, bulletin title and date, a status line of counts, the Q hint as one line, eight rows |
| B, setup sheet | `live-hub-b/` | none | five rows, a MATCHMAKING sheet (last playlist, search state), the picture moved, no plate |
| C, roster | `live-hub-c/` | `live-plate-roster` (16) | news plate swapped for three friend rows (name and activity), the bulletin under it, eight rows |

A is listed in `content/ui/package.toml`. To ship B or C, list its four
files in place of A's.

The plates are `bitmap-images` of the pane bitmap after its six pictures
(`ui_art::XBOX_LIVE_PLATES`). The edits name new strings (`hub_*`) whose
text the map does not hold.

Each file's `shows` gives the sample text Studio draws, and the game's
code writes the real text at run time. B's Matchmaking picker is
`kit.picker.mode`, a screen of ours.

Render one: open `mainmenu`, pick the hub, `ui.apply_edits`, `ui.render`
([agent-api.md](../editor/agent-api.md)).

```sh
h2 studio shell.open '{"map":"mainmenu"}'
h2 studio ui.pick '{"retail":"ui\\screens\\game_shell\\xbox_live\\xbox_live_main_menu\\xbox_live_main_menu"}'
h2 studio ui.apply_edits '{"file":"content/ui/retail-edits/live-hub-a/xbox_live_main_menu.yaml","art":{"15":"content/ui/art/live-plate-bulletin.png"}}'
h2 studio ui.render '{"out":"$OUT/live-hub-a.png"}'
```

### Gaps in Studio and the API

| Step | Missing | Method it needs |
|---|---|---|
| make a screen | no method creates a screen doc in a package | `ui.screen.new {package, name, kind, layout, class}` |
| add a list's rows | `ui.setting.add` writes one row; nothing writes a `lists:` entry or shows what a list feeds | `ui.setting.list {page, key, source, max, choices}`, `ui.data {source}` |
| a list's source | rows are fixed in YAML; no preview of fed rows | `ui.pick {screen, source: <sample>}` |
| open the screen in game | `pair.preview` reads a screen but does not open it | `ui.open {screen}` on the game's API |
| see the fed data | no read of what a feed wrote | `ui.data {source}` on the game's API |

## Migration

### Inventory

Runtime classes (`list_class::ListClass` and its adopters), custom
draws and rows added to retail lists by hooks. About 92 files use
`list_class::`.

| # | Piece | File | What it does |
|---|---|---|---|
| 1 | `ListClass`, `LAYOUTS`, `LOADERS` | `crates/extensions/game/src/list_class.rs`, `list_class/game_list.rs` | copies the Controls vtables, adopts screens, fills rows |
| 2 | screen-tag served copy | `list_class.rs` (`copy_tag`, `served_tag`, `0x22f871`) | gives a class a tag copy where no injected tag exists |
| 3 | row datum count | `layout_glue.rs` (`0x1a480d` hook, `array_count`) | sizes a class's rows |
| 4 | Video, Voice screens | `layout_glue.rs:640-670`, `video_screen.rs`, `fov_row.rs`, `voice_settings.rs` | profile settings on Controls (39) or screen 200 |
| 5 | Settings list rows | `video_screen.rs` (screen 19 list hook) | adds Video and Voice to Settings |
| 6 | Player Settings rows | `pause_menu.rs` (`Settings(mode)`) | adds Video and Voice in the pause menus |
| 7 | Controls extra rows | `speaker_row.rs`, `pad_speaker.rs` | speaker, lightbar, trackpad, Fall Assist rows on 39 and 200 |
| 8 | `KitScreen` | `ui_kit/screen.rs` (`class()`) | the class every declared list screen runs on |
| 9 | settings dialog | `ui_kit/settings.rs` | the shared settings page: Firefight, Halo 1 options, Quick Options, More Options, Clanker options |
| 10 | value picker | `ui_kit/picker.rs` | `kit.picker`, `.game`, `.mode`, `.map-variant` |
| 11 | dialog classes | `ui_kit/dialog_tag.rs` (`register`, `by_vtable`, `by_loader`, `served`) | our dialogs over retail dialog tags |
| 12 | cards, carousel | `ui_kit/card_screen.rs` | `kit.cards`, campaign cards |
| 13 | floating menu | `ui_kit/floating.rs` | Forge object actions over the 3D view |
| 14 | campaign picker | `campaign_menu.rs`, `campaign_menu/` | Halo 1 and our campaigns' list and options |
| 15 | co-op screens and Live row | `coop_live.rs` | host screen, friends, join |
| 16 | Forge screens | `forge_screens.rs`, `forge_screens/`, `forge_controls.rs` | object menu, Properties, Tools, Link, questions, Forge menu, Waves pages |
| 17 | join link dialog | `join_link/dialog.rs` | Live join by link |
| 18 | lab questions | `lab_takeover.rs` | consent to a lab job |
| 19 | map select | `map_select.rs` | categories, then maps |
| 20 | mods screens and Live row | `mods_screen.rs`, `mods_screen/` | Mod Downloader list, pack, detail |
| 21 | pause Game Setup | `pause_change_map.rs`, `pause_change_map/setup.rs` | GAME MENU row; setup, categories, types, rules, Quick Options, Clankers |
| 22 | sign-in and account | `signin_screen.rs`, `account_screen.rs`, `signin_keyboard.rs` | recovery code, new account, gamertag |
| 23 | campaign skulls | `skulls_screen.rs`, `skulls_menu.rs` | skulls page between difficulty and level |
| 24 | multiplayer skulls | `skulls_mp_row.rs`, `skulls_mp.rs` | seventh row on screen 178 and its page |
| 25 | skull model picture | `skulls_model.rs`, `skulls_model/` | `ui_custom_widget`: a lit skull model drawn by the host |
| 26 | Theater | `theater_ui/pages.rs`, `theater_ui/pause_screen.rs` | films, film detail, Theater pause menu |
| 27 | More Options | `variant_page.rs` | row on screen 178 and the extension-block page |
| 28 | Quick Options | `variant_quick/` | the lobby's Quick Options page |
| 29 | Firefight options | `firefight/options.rs` | wave set, teams, lives |
| 30 | Halo 1 options row | `h1_options_row.rs`, `h1_options.rs` | row on Game Setup and its page |
| 31 | Clanker screens | `clankers.rs`, `clanker_card.rs` | Clanker options, player card |
| 32 | browser filters | `custom_games/browser_filters/` | the custom games browser's filter page |
| 33 | lobby mode picker | `lobby_tabs/` | GAME MODE on X |
| 34 | back channel | `ui_back.rs` | recreates the opener on B for our pages |
| 35 | baked YAML | `ui_kit/data` (`build.rs`, `ui_baked.rs`) | the game parses our YAML at run time |
| 36 | render special cases | `render-bridge/src/native_hud/ui_overlay/list.rs` (`retail_table`, `draw_runtime_class`), `native_hud.rs` and `native_hud_glue.rs` (`ui_custom_widget`), `ui_overlay.rs` (`draw_custom`) | draw what 1 and 25 add |

### Each piece as tag data

| # | Retail class it moves to | Data from Rust |
|---|---|---|
| 1, 2, 3 | none: removed once 4 to 34 are ported | - |
| 4, 5, 6, 7 | a settings tree on the variant editor's lists and `low_level_settings` (Open question 2) | `sily` rows for our setting numbers; getter and setter fed from `settings::Store` |
| 8 | the template's class (`class:` in the YAML) | per screen, below |
| 9 | the variant editor's settings list and `low_level_settings` | `sily` pages; getter and setter fed from `settings::Store` and `variants::ext` |
| 10 | `low_level_settings` (screen 223, 240 in a game) | the `sily` options of the setting, or a source list |
| 11 | the one- and two-button dialogs (screens 8, 7, 240) | error table entries (`wigl +0x88`) written at package build |
| 12 | the campaign level select | campaign blocks of the UI level data (`campaign_cards` already adds cards) |
| 13 | Open question 4 | - |
| 14 | the campaign level select and its difficulty list | campaign blocks of the UI level data |
| 15 | the Live friends list and its invite | the Live HLE's friends enumeration; co-op host settings as a `sily` page |
| 16 | `low_level_settings` and the settings tree for Properties, Tools, Map limits, Waves pages; dialogs for the questions | `sily` pages per object kind; getter and setter fed from the Forge document |
| 17, 18 | the two-button dialog | error table entries; the answer is the dialog's press (Open question 3) |
| 19 | the map list | UI level data slots, one category per list (Open question 5) |
| 20 | the Content Download screen (**S**: that its list reads the Live HLE's content enumeration) | the Live HLE's content enumeration (`0x33080a`) |
| 21 | the lobby's Game Setup, Change Map, Change Rules, Quick Options, opened from GAME MENU | the lists above; GAME MENU's row as a retail edit plus its action id (Open question 3) |
| 22 | `dialog_live_password` (screen 21) and the retail keyboard | the Live HLE's logon asks for the code (**S**: that the retail passcode path takes six digits) |
| 23, 24 | the settings tree: one `sily` per skull, On/Off | getter and setter fed from the profile's skulls (`skulls::ABOUT`) |
| 25 | a model scene block (`0x4c`, pane `+0x2c`) in the skulls screen's tag (Open question 6) | the focused row's skull, through the scene's model reference |
| 26 | Open question 4 | the film library |
| 27, 28, 29, 30, 31 | the settings tree | `sily` pages; getter and setter fed from `variants::ext`, `settings::Store`, the Clanker store |
| 32 | the settings tree | `sily` rows; values from the browser's filter store |
| 33 | `low_level_settings` | a `sily` setting for the mode |
| 34 | retail back (`0x2300ea`) | none: retail screens close themselves |
| 35 | none: the game reads the tags | - |
| 36 | none: retail lists draw from their skins | - |

**Scroll arrows.** The arrows sit at the list skin's offsets
(`0x24bda2`), for every list, retail or a runtime class
(`ui_overlay::list::arrows`). A screen that wants them elsewhere uses a
skin whose offsets put them there: a retail skin, or a `skin` tag the
package adds and the list's skin index names (`set_list_skin`, "2b"
above). A runtime class keeps the skin its layout names until its
screen is ported.

### What gets deleted

| Once | Game (`crates/extensions/game/src`) | render-bridge (`crates/rewrites/render-bridge/src`) |
|---|---|---|
| slice 5 | `skulls_model.rs`, `skulls_model/`; `native_hud_glue.rs` `ui_custom_widget`, `replace_widget` for skulls | `Host::ui_custom_widget`, `Gap::class("draw_custom")`, the custom check in `claim_list` and the refresh |
| each port | the screen's `Rows` impl, its `ListClass::with_rows` call, its row hooks (`before`/`after` on retail row text and row chosen), its `Page` glue | nothing |
| slice 10 | `list_class.rs`, `list_class/`, `ui_kit/screen.rs` `class()`, `ui_kit/dialog_tag.rs` registry (`register`, `by_vtable`, `by_loader`, `served`), `card_screen.rs`, `floating.rs`, `ui_back.rs`, `layout_glue.rs` `array_count` and the class registrations, `ui_kit/data` baking (`ui_baked.rs`), `ui_audit.rs` and `ui_watch.rs` uses of `by_vtable` | `ListReader::retail_table`, `Gap::class("draw_runtime_class")` and its test |

Kept as tooling: `ui_kit::page`, `spec`, `view`, `preview`, `layout`,
the checks, `inject`, `retail_edits`, Studio's `ui.*` methods.

### Slices

Each slice is one Sonnet lane: port, delete what it frees, update the
docs it names, prove with tests on invented tags.

| # | Slice | Needs | Done when |
|---|---|---|---|
| 1 (built) | Scroll arrows as skin data: `set_list_skin` op, a package `skin` item, `ui.set_skin`; the arrows hook, `ui_list_arrows` and `ListClass::scroll_arrows` are gone | - | `retail_edits::tests` set a skin; no `ListArrows` in render-bridge |
| 2 | **Built.** The `settings` item kind: `content/ui/settings/<page>.yaml` to `sily` tags and `goof` pages in `inject::settings`; `ui.setting.add` | - | `inject::settings_tests` find our `sily` in an invented `goof` |
| 3 | **Feed, hooks and list point built; ports not.** `content/ui/settings/graphics.yaml` is the Graphics page (built, [graphics-options.md](../graphics/graphics-options.md)); Video's Graphics row shows its rows on a screen of ours until the page screen draws a page's text. `setting_feed::Feed` (our setting numbers over `settings::Store`, the record and `variants::ext`), the setter and getter hooks (`setting_feed::guest`), the list data point (`lists:`, `setting_feed::lists`); `content/ui/settings/more-options.yaml` is More Options' rows. Left: the category row on screen 178, text for the page's named string ids, hiding a list's unused slots, the ports of More Options (27) and Quick Options (28), and deleting `variant_page.rs` and `variant_quick/page.rs` (Not verified) | 2 | the page's rows come from `goof`; `h2 settings` and the record agree in a test (`setting_feed::tests`) |
| 4 | Port the settings pages: Firefight (29), Halo 1 options (30), Clankers (31), browser filters (32), mode picker (33), skulls (23, 24), co-op host settings | 3 | each screen's `ListClass` and row hooks are gone |
| 5 | Skull pictures as bitmaps: generate the silver and gold bases, composite each skull's icon in the package build, set them on the skull screens; delete `skulls_model` and `ui_custom_widget` | 4 | no `draw_custom` gap in render-bridge |
| 6 | Video, Voice, Controls rows, Player Settings (4 to 7) | 3, Q2 | `layout_glue.rs:640-670`, `pause_menu.rs` rows, `speaker_row.rs` rows are gone |
| 7 | Level and variant lists: map select (19), pause Game Setup (21), campaign picker and cards (12, 14), variant pickers (10) | Q3, Q5 | maps and variants show from the UI level data and the content list |
| 8 | Dialogs on the error table: lab (18), join link (17), Forge questions; sign-in code on screen 21 (22) | Q3 | `dialog_tag::register` has no callers |
| 9 | Live lists: co-op friends and join (15), mods (20) on the friends list and Content Download | 8 | the Live menu rows are retail edits |
| 10 | Forge (16), Theater (26), floating menu (13) | 4, Q4 | no `ListClass::with_rows` callers |
| 11 | Delete `list_class`, the dialog registry, the baked YAML, `retail_table` and `draw_runtime_class` | 1 to 10 | `git grep list_class::` finds nothing |

## Rules and limits

- A screen of ours runs on one retail class, named in its YAML. It shows
  only what that class's rows and data points can show.
- A setting number of ours sits past retail's and is unique across
  packages; `package.check` refuses a clash.
- Retail edits keep every block index retail code finds by place
  ([ui-in-maps.md](ui-in-maps.md), "Rules and limits").

## Not verified

- That the retail page screen (`0x2c7e5b`, opened by `0x2c83e6(page, window, slot, 1 << player)`, "Open a settings page from a row") lists a `goof` page of ours on a live run, and what text a named string id of ours resolves to at run time (the lookup needs the map's string table). The call's order and stdcall form are read from the lifted code at its call site `0x2b7706`; the first live open is the check.
- That the page screen can hide a slot, so a list's unused slots may show until its row count is a data point.
- That a script's Quick Options marks, which the lobby's dialog sets on the lobby's variant through its own queue, fit a settings page.
- That `low_level_settings` and the variant editor's settings list show
  `sily` settings past retail's numbers, and which getter reads them.
- That a level slot of ours can carry a category the map list shows apart.
- That the Content Download screen's list reads the Live HLE's content
  enumeration.
- That `dialog_live_password` accepts a six-digit code.
- That a model scene block on a screen of ours draws its model in the
  native renderer.

## Decisions

| # | Question | Decision |
|---|---|---|
| 1 | What does a new screen run on? | Its UI (layout, widgets, text, art) is defined in a content package. A new feature may hook a custom screen class in Rust for its behaviour where that fits; the class reads its layout from the package and never builds widgets itself. |
| 2 | Where do profile settings (Video, Voice, Controls extras) live? | A settings tree like the variant editor's, fed from `settings::Store`. |
| 3 | How does a press reach Rust? | Through a data point only: a setter, a dialog's retail callback, or a retail action id we read. |
| 4 | Forge, Theater and the floating menu | New UI primitives built in the engine (the native menu overlay and its widgets) and exposed to the UI kit, so packages can use them. |
| 5 | Map categories (Halo 2, Map Pack, Mods, Halo: CE) | A pane per category: a retail edit giving the map list more panes. |
| 6 | The skull picture | A static bitmap per skull in the ui package: two generated base pictures (a silver skull, a gold skull) made with Studio's image generation (`imagegen`, Codex on astra), each skull's own icon composited on top at build time. No model draw and no custom widget. |

## Related

- [ui-in-maps.md](ui-in-maps.md): the injection and retail edits.
- [ui-builder.md](ui-builder.md), [ui-builder-yaml-editor.md](ui-builder-yaml-editor.md): the YAML and the checks.
- [community-gametypes.md](community-gametypes.md): `goof` and `sily`.
- [map-pack-playing.md](map-pack-playing.md): the UI level data.
- [ui-classes.md](../formats/ui-classes.md): the retail classes and the error table.
- [studio-redesign.md](../editor/studio-redesign.md): packages and the load order.
