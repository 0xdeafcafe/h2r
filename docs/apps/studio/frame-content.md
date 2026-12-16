# Studio content and workspace controls

Status: Built. The bar's ribbons, drawer, chain, commands and package stack share the open workspace.
Code: `crates/apps/studio/src/ui.rs`, `crates/apps/studio/src/app.rs`.
Switch: [Switches](../../runtime/switches.md).

[Back to The frame: Content, Chain, Bench](frame.md)

## Surfaces and controls

The global bar groups workspace and content menus at the left. The search
button expands into the free space between the menus and game status.
Narrow windows keep the shortcut and shorten the status to **Game**.

Long package names use up to 180 points. Hover for the full name.
A violet selection fill distinguishes the active tool from hover. [Studio design standards](design-standards.md)

Surfaces get lighter toward the content, and two regions differ by a
surface step and a 1 pt line (`theme.rs`):

| Surface | Token | sRGB | Where |
|---|---|---|---|
| App background | `BG` | `#080A0E` | the swapchain clear, the empty dock, the gutter between panes |
| Chrome | `CHROME` (`BAR_BG`) | `#10141A` | the menu bar, the global bar, the home strip, the drawer's tab row |
| Sidebar, header | `SIDEBAR`, `HEADER` | `#161B23` | tag tree, outliner, inspectors, drawer body; a document's title band and lens bar |
| Canvas | `CANVAS` (`WindowBg`) | `#1D232D` | a document's body, a page |
| Card | `CARD`, `CARD_HEAD`, `CARD_LIGHT` | `#272F3B`, `#2D3643`, `#313B4A` | a raised section on the canvas, its 30 pt head band, its top light |
| Well | `INPUT` (`WELL`), `WELL_HOVER` | `#0D1015`, `#11151B` | inputs, number fields, search, waveforms, hex, code, the terminal, a picture stage, the viewports' clear |
| Overlay | `POPUP` (`OVERLAY`), `POPUP_HOVER` | `#2B3442`, `#364153` | popups, menus, combo lists, tooltips, toasts, the palette, dialogs |
| Raised control | `RAISED` (`CONTROL`), hover, press | `#303A49`, `#3A4658`, `#283140` | secondary buttons, combos, field buttons |

Lines are `LINE_SOFT` `#2A323F` (row and cell lines), `RULE` (`LINE`)
`#384354` (pane edges, splitters at rest, section rules), `RULE_STRONG`
(`LINE_STRONG`, `CONTROL_BORDER`) `#4D5B72` (card, control and well
borders, the scrollbar grab) and `CONTROL_BORDER_HOVER` (`LINE_HOVER`)
`#6F8099` (a border under the pointer, an overlay's border, a hot
splitter). Text is `TEXT` `#E8EDF4`, `DIM` `#AAB4C3`, `FAINT` `#8E9BAE`
(meta, AA on every surface but an overlay and a raised control, where meta
is `DIM`) and `DISABLED` `#5E6979`. Colour with meaning is in
[design-standards.md](design-standards.md#colour).

| Size | Value |
|---|---|
| Type | Inter: micro Medium 11 (chips, badges, key caps; `fonts.micro`), caption 12, body 13, body strong Medium 13 (the primary button, the selected tab and row, form section labels, card titles), head SemiBold 13, pane title SemiBold 15 (`Tags`, `Imports`, a dialog's title; `fonts.pane_title`), title SemiBold 18 (a page's or a document's, one per region), hero SemiBold 22 (one per screen); JetBrains Mono 12 for code, 13 for the terminal. |
| Icons | Lucide outline (`assets/fonts/lucide-subset.ttf`), merged into Inter at 13 for text; `Fonts.icons` through `theme::icon_size` at 16 (icon buttons, toasts); one glyph per meaning in `theme::icon` |
| Controls and rows | 26 high comfortable, 24 on Tag data, 22 compact (`theme::control_h`, `theme::row_h`). Row pitches are 30, 26 and 24 respectively. The global bar with its breadcrumbs 32 (`BAR`), document strip the height of one control, viewport strip and bench head rows 34 (`STRIP_H`), footer 36 (`DRAWER_ROW`), their ends padded 10 |
| Radius | 2 pt for Tag data wells and their focus rings (`FORM_R`), 5 pt for other controls, tabs, wells and the focus ring (`CONTROL_R`), 4 checkboxes (`CHECK_R`), 3 slider grabs, 6 child wells and tooltips (`CHILD_R`, `TOOLTIP_R`), 8 cards, popups, menus, combo lists and dialogs (`CARD_R`, `POPUP_R`), 9 chips and badges (`BADGE_R`, a pill), 5 scrollbars; panes and full-width list rows stay square |
| Cards | 12 apart (`CARD_GAP`), a 30 pt head band (26 compact, `CARD_HEAD_H`), body padding 12 × 10 (10 × 8 compact, `CARD_PAD`) |
| Spacing, comfortable | item [6, 4], inner [6, 4], window [10, 8], indent 16, section gap 14, toolbar pad x 8, raised command pad x 10 |
| Spacing, Tag data | item [6, 2], section gap 8, section insets [8, 6]. Other spacing follows comfortable |
| Spacing, compact | item [6, 2], inner [4, 2], window [8, 6], indent 14, section gap 8, toolbar pad x 6, raised command pad x 8 |
| Other spacing | every popup, menu, combo list, context menu and tooltip [10, 8] (`POPUP_PADDING`), compact table cells [5, 2] |

Two densities, chosen by the surface and never by a setting.
`theme::density(ui, Density::Compact)` returns a guard that pushes the
compact spacing and makes `control_h`, `row_h` and the primitives follow
it. The field sheet (the Tag data, Bytes, Live and Changes lenses and the
placement inspector), the Library's tag tree and results, tables and the
Problems list are compact; bars, panels, popups, dialogs and settings are
comfortable.

Every control keeps a 1 pt border that brightens under the pointer: the primitives paint theirs, and Dear ImGui's own frames, popups and bordered child windows draw theirs in `Border` (`RULE_STRONG`), as `theme::apply` sets; focus is a 2 pt accent ring inside the control ([control states](design-standards.md#control-states)). Native tabs have no face: a 2 pt accent bar marks the selected one. A disabled block is at 50 % (`DISABLED_ALPHA`). A bar that pushes its own padding gives it back to its popups and tooltips (`theme::popup_padding`), and `theme::float_shadows` shades every floating surface after the frame's last window: 10 rings of `SHADOW` `#030406`, the first at 30 %, each 1 pt wider and 0.5 up and 2 down.

The terminal font is JetBrains Mono, which draws box drawing, blocks,
arrows and geometric shapes, with the Symbols Nerd Font cut merged in for
the private-use rows (`theme::TERMINAL_SYMBOLS`).

`theme.rs` holds the primitives the controls draw through; marks are
strokes (`theme::chevron`), never filled triangles or `>` and `v` text.

| Primitive | Look |
|---|---|
| `button` | `Primary` is the violet face with Medium white text and an accent border, `Secondary` and `Danger` are raised and bordered, `Ghost` is a bare toolbar verb |
| `icon_button` | `control_h` square, dim glyph at rest, bright glyph on the selection fill when selected |
| `combo`, `field_button` | raised and bordered, text left at 8, a chevron at the right edge less 12; no arrow square. An open combo keeps its bright border. A combo's name is its preview (`All types`) |
| `checkbox` | a 16 pt box, a dark tick on a bright fill when on (brighter under the pointer, darker held), the label 8 after |
| `paint_face` | the one surface painter of every custom control: `Face::Bare`, `Raised`, `Primary` or `Well` in its `Press` state |
| `search` | the well with the search glyph, a ghost × while it has text |
| `number_f32`, `number_i64`, `number_hex`, `number_row_f32` | the well, the value left at 8; drag to change, Ctrl+click to type; a vector's fields carry X/Y/Z/W stripes |
| `tree_node`, `tree_row`, `fold`, `fold_count` | a chevron in a 16 pt gutter, the label at gutter + 4; hover and selection lifts. A row's label keeps its words before its note: the note shows only after the whole label, and a label or note that does not fit is the row's tooltip |
| `group_header` | Medium `DIM` text, then a 1 pt `RULE` to the right edge |
| `empty_state`, `empty_state_action` | centred in the pane: a faint glyph, the title, a dim hint wrapped at 280, one secondary button; no card |
| `kv`, `kv_link`, `key_hint` | label and value rows; key caps |
| `popup_style` | the overlay fill, the overlay border (`CONTROL_BORDER_HOVER`), `POPUP_R` and `POPUP_PADDING`, pushed around a popup's Begin |

Breadcrumbs and toolbar menus sit directly on their surface and gain a
fill on hover. Property values have their own surface inside the inspector.
The selected object's name leads the sheet, followed by labelled values
and expandable details. Inspector tabs collapse to a view picker when
space is tight.

The viewport groups test, placement, and editing controls on a single rail
at wide widths. This takes its direction from [Prometheus's live map and
placement workflow](https://connortumbleson.com/2025/02/03/halo-2-map-editor-prometheus/).
The tag browser and inline inspection draw on [Baboon](https://github.com/Zoephie/Baboon).

## Content

### Ribbons

The bar's three ribbons are one list each, with no group headings:

| Ribbon | Rows |
|---|---|
| **Maps** | Scenarios, New scenario..., Forge, Lightmaps |
| **Modes** | Game types, Skulls, Campaigns, Firefight, Siege, Rules script, Playlists |
| **Assets** | Tag library, Strings, Fonts, UI screens, HUD, Pose, Extract, Captures |

Each row shows its explanation, or why it is off, and the page in front
is marked ([frame.md](frame.md#menus)). Only Forge and Lightmaps need an
open scenario. **Game types** lists every game type, a row per `.rules`
file, with its presets under Presets on its page; a Firefight or Siege
row also has its map setup ([game-setup.md](game-setup.md#game-content)).
**Captures** holds Theater's clips. **Playlists** is drawn for a Live
admin alone, and is also under the bar's **Live** menu
([editor-play.md](editor-play.md#playlists)). The running game's pages
(Session, Rendering, Objects, VR) are **Game → Inspect**; Games and
Imports... are **File → Sources**.

The sky and water are the level's Environment tool's (**View →
Environment**, Shift+Cmd+L; the command bar finds **Place water**);
**File → New picture** holds the picture generator and its Codex
settings.

### Drawer

The footer (`ui/frame/footer.rs`) shares one vertical centre across its
tabs, counts and status slot. Tabs collapse to icons when the labels
would crowd the slot. The slot holds, from the right, running work (a
bar, the task, its share and `and n more`; a click opens Jobs), an
unseen error (kept until opened or dismissed; its context menu copies
it) and a quiet message or hint in the room left
([activity.md](activity.md)). Hover to see counts, every running task or
a full message.

Drawer-only panels use the footer as their tab strip, with dragging
and a context menu for docking. Imports stays in the footer. Mixed docks
keep their own strip.

Every panel has the same head, rows and empty state
([Drawer panels](design-standards.md#drawer-panels)); its tab and its head
show the same glyph and count.

| Panel | Head | Body |
|---|---|---|
| Console | **Log** with **Debug** and one Copy; beside it Terminal, Agent and Director as the pane's title tabs | the app log's rows; the view picked, a blank terminal with a hint and its cursor |
| Problems | the counts, the source filter with each source's rows, **Notes**, the skipped checks, **Check** | findings as rows, a repeated one folded under one row with its occurrences; a job's row adds **Open log**, **Reveal in Finder**, **Copy path** |
| Jobs | what runs and failed, **Run job…** | the tasks running in Studio under **Running in ick**, then jobs as rows (state glyph, name, state and time, a running one's share along its foot); the picked job's output beside them under its own head: **Log file**, **Stop**, **Show recent output**, one Copy |
| Game sync | what waits for the game, **Send**, **Reload map**, **Respawn now** | the game's settings, then sections of rows: one line while anything is unsaved (`3 unsaved edits → Reach BR`, **Open Changes**), what the game already holds, the edits waiting for it by effect. The unsaved edits and the packages' rows are the [Changes page](changes-page.md)'s |
| Imports | the converted counts, the game filter, search, **Problems only** | sources and maps; a picked map takes the panel's place under **‹ Maps** with **Open**, **Convert**, **Open log** ([imports.md](imports.md)) |
| Review | what asks for changes, the state filter with counts | items as rows; the open item beside them |

The panel groups repeated problems by source, check and severity. Expand
a group to open an individual location. The panel totals and
`problems.list` include every occurrence.

### Tag browser

The tag library is the sidebar at the window's left edge ([The tag library sidebar](frame.md#the-tag-library-sidebar)); its tree stands at that width (280 pt, 220 to 420), so the columns below fold to what fits.

The tag library's tag tree (`ui/library.rs`, the tree in `ui/tag_tree.rs`): every
tag of every map, by path, as a file tree. The unit is the tag path: a tag that
14 maps hold is one tag. A path splits on `\` and `/` into folders
(`scenarios > multi > lockout > lockout`), each folder with the count of the
tags under it.

A leaf has a coloured type glyph and a dim type suffix. A filter that already
names its type takes the place of the suffix. Writable tags in the open level
have brighter names. **Edited** marks changes to tag bytes. The tag library
also marks tags edited or supplied by enabled packages.

Only the open folders' rows are listed, and a list
clipper draws the ones on view, so 24 000 tags cost a screenful. A click opens
or closes a folder.

The rows are the Index's (`api::bench::library_tags`, the
filters of `library.list`).

The tag library lays out from the top left: the heading, the search and its
filters, then the rows, with no centred block (an index still building is
a heading and a wrapped line from the same corner). With no tag library, or
one still building, and no tag open, the list stays quiet and the bench
beside draws the Tags tab's one state ([editor-tags.md](editor-tags.md),
"Empty and first-run states"); with a tag open the list draws the same
words from its top left. **Set up tag library** opens Home on Set up tag
library (`App::frame.home_extract`); **Browse ascension's tags** opens
Scenario tags, which needs no library. The **Map filter** is a row of chips, one per picked map
(a click drops it), and a picker that adds one; with maps picked, **Only in**
keeps the tags those maps hold and no other map does, and **Shared by** keeps
the tags every picked map holds. Both read the Index's reach and are kept in
`App::frame.tags_home`, which `chain.layout` sets
([agent-api-workspace.md](agent-api/agent-api-workspace.md)). The search box
reads tokens: `bipd:` (a tag group and a colon) keeps that group, and
`map:name` keeps the tags that map holds (it may repeat); the rest is the name
search.

**View by** (Folders or Type) groups the rows by the tag path's folders, or
under each tag type's folder. A named type's folder shows its word with its
code as a faint caption beside it (**Biped  bipd**), and its tooltip gives
the code; a type with no word shows its lower-case code alone. Both the
library and the sidebar name a type from one table (`app/kinds.rs`
`GROUP_WORDS`, through `kinds::group_label`), after normalising the stored
group code to lower case, so `bipd`, `BIPD` and `bipd ` are one Biped folder.

Search words match a tag's name, its full path or its type (`ui/library.rs`
`ranked`). It reads the group code in any case (`BIPD`), the type word
(`Biped`) and Guerilla's file extension (`.biped`), as well as pasted paths
(`path.vehicle`, `tag:vehi:path`), and ignores `halo 2`/`h2`. While words are typed, **View by**
gives way to **Results** (List or Folders, `TagsHome::search_tree`, the
API's `results`), and List is the default:

| Results | While words are typed |
|---|---|
| Folders | The tree keeps only the matching tags. Every folder on a match's path is open; a folder with no match under it is gone. A folder can still be shut, and stays shut until the words change. Clearing the words gives back the folders open before (`ui/tag_tree.rs` `Folds`). The heading counts matches against the tags searched |
| List | A flat ranked list (View by Type gives it too): exact names, then exact paths and name prefixes, then the named type, then where in the path the words are, then tags the open level holds. The line above counts matches against the tags searched. Each result has its type word beside the name and its normalised code and folder under it. Up and Down move the selection, Enter opens it, and **Reveal in tree** opens its folders in the tree by folder. Once the words hold still for 0.4 s (`library::SETTLE`), the top match opens beside the list unless the tag in front is one of the matches, so the page never shows a tag the search left behind |

A click, double-click or Enter opens a tag in its editor
(`library::open_editor`), which is the field form for a type with no other;
with Alt it opens the fields (`library::open_fields`).

Bitmap and model
previews are on the [tag hover card](frame.md#tag-hover-card) and at the top of the tag
form, with Links beside the fields.

The fields are editable at once. The Bench head says which maps an edit
reaches on its write chip; **Tag actions** picks **This scenario only** or
**All scenarios**.

**Assets → Text** searches **Localized strings** in the open or browsed map
using `strings.list`. The page is a list and a detail, built from the
data-view kit ([design-standards.md](design-standards.md#data-views)): choose
a language, then click a row to see and edit its text in that language
(`ui/text.rs`). The page's one title is **Strings**, in the kit's page
header. From 720 pt wide the two sit side by side; narrower, the detail
goes under the list. Before a row is picked the list takes 65% of the
width (up to 820 pt), after it 45% (up to 560 pt). A key too long for the
Name column is cut before its last component (`theme::fit_key`:
`ge_territories…_3`), so keys that differ only at their end stay apart,
and the Name divider drags wider.

```text
wide
+--------------------------------------------------------------------------------------+
| 2 unsaved strings · 1 here, 1 elsewhere  Review 2 edits  [Save all]   Discard all…   |
| [Find words or a string name]                                                   [en] |
| 212 matches · lockout                                            1-200 of 212  < >   |
| Name            Text                    | ▤ flag_taken   ● Unsorted ·                |
| a_button_prompt Press (A) to start      |                 lockout  1 unsaved          |
| flag_taken      Taken by the en… unsaved|   [Save] [Revert draft] [Use game text…]   |
| ...                                     | [string] ui\mp_messages · 0x08000001        |
|                                         | ─────────────────────────────────────────── |
|                                         | ▾ Text                                       |
|                                         |   Language      English (en)                 |
|                                         |   Game text     Taken by the enemy           |
|                                         |   Package text  Grabbed by the enemy         |
|                                         |   Edit          [Stolen by the enemy ‹E100›] |
|                                         |   Preview       Stolen by the enemy (A)      |
|                                         |   Icons         U+E100 · A button            |
|                                         |   Length UTF-16 21 of 255                    |
|                                         |                 Icons…  Copy                 |
|                                         | ▾ Duplicate ids 1                            |
|                                         |   1 other tag holds the key in English: …    |
|                                         |   ui\mp_messages_ctf                         |
+--------------------------------------------------------------------------------------+
```

| Part | What it does |
|---|---|
| List | Name and Text, paged 200 at a time and clipped to the rows in view. A click selects a row (by tag and id). An overridden row's text is in the accent colour with **edited** at its right, a drafted one says **unsaved**, and the tooltip gives the game's own text. With no rows it says why: no strings in the language, or no matches with **Clear search**. A failed read is a red band with **Try again**; with no map open the page says so |
| Header | the string's name, `string` and its tag and id, then the write chip: the package the edit goes to (`patch_store::package_label`: **Unsorted** for `scratch`) and the map, with the count of this map's unsaved strings in that package. Save, **Revert draft** and **Use game text…** beside it, each off with its reason |
| **Save** | `strings.set`: writes the field as a line of the write target's `strings/<map>.yaml` (`scratch` when none is chosen). Off while nothing changed, while the text is over 255 UTF-16 units, or while the listing is another map's or package's. The game shows it after a map reload, which the bar counts and offers. A refusal shows under the field |
| **Revert draft** | drops the draft: the field goes back to what the game shows (the package's text where it has one). Off with no draft |
| **Use game text…** | asks first, naming the package, the language, the other tags that hold the key and change too, and the unsaved edit it drops; **Remove package text** then runs `strings.reset`, which takes the package's line out and the draft with it, and the map's own text shows again. Off where the package holds no text for the string |
| Game text, Package text | the map's own text, and the package's line (or **None**), icons as tokens |
| Edit | the field, icons as `‹E123›` tokens (its font has no glyph for them) |
| Preview, Icons | the field as the game draws it, each icon as the game font's glyph picture, and the icons it holds by code and name |
| Length | the field in UTF-16 units against the game's 255 (an icon is one, a character past U+FFFF two); over it, a red note says by how much |
| Duplicate ids | the other `unic` tags holding the key in this language (`strings.list`'s `shared`): Save and Use game text change it there too |
| **Icons…** | a picker of every private-use glyph the game font has, each drawn as the game's own glyph (`app::glyph_set`, from `font_edit::OpenFont::glyph_rgba`). Hover gives its code and, for the Xbox buttons, its name; a click inserts it at the field's cursor |
| **Copy** | puts the field's text on the clipboard |
| Unsaved text | a typed edit is a draft of the app, keyed by the map the listing read (`strings.list`'s `map`, the open scenario), language, string id and package, and stays through a switch; a text over the limit is drafted too, and stays a draft when saved. A draft staged (`strings.set {stage: true}`) or dropped (`strings.draft.discard`) elsewhere shows in the field at once. Changing the language, the map or the write target with drafts left behind asks **Save**, **Discard** or **Cancel** (Cancel keeps them); a save that fails keeps the question open with the reason. The banner above the search gives the full count and scope ("2 unsaved strings · 1 here, 1 elsewhere") with **Review 2 edits**, **Save all**, and **Discard all…** apart from them, which names the groups it would clear and asks first. Review lists each map, language and package whole with its count, and **Show**, **Save** and **Discard…**; Discard… names the group and count again and asks (**Keep** or **Discard 2 edits**). Quit, Restart and a map change ask about them too ([studio-flow.md](studio-flow.md), "Unsaved edits at every exit"). `strings.draft.*` reads and settles the same drafts ([agent-api-extensions.md](agent-api/agent-api-extensions.md)). File > Save and Cmd+S on the page write the drafts of the map, language and package it lists (`App::save_shown_strings`), off when that group has none; **Save all** writes every group. Each string write (the page, File > Save, `strings.set`, `strings.reset`, `strings.draft.save`) bumps a revision the page lists again on, so the field shows what the package now holds |
| Listing identity | Save, Use game text and the drafts use the map and package the listing read. Once the open map or the write target changes, the page lists again before it drafts or writes, and Save and **Use game text** are off with the reason meanwhile; `strings.set` and `strings.reset` refuse a `map` that is not open |

The list draws the same glyph pictures in place of `‹E123›`. The glyphs are
read from the open source's fonts folder (the font with the most icons); with
no fonts, or none for an icon, the list and preview draw an outlined box the
size of a glyph with `?` in it, its code `‹E123›` on hover (`ui::text::draw_runs`),
and the picker says why. The field keeps the token.

**Assets → Fonts** opens the Font editor on the open source's `maps/fonts`
([fonts.md](fonts.md)).

**Assets → Captures** opens the browser of the owner's films and
screenshots, the film player and the screenshot viewer ([films.md](films.md)).

To place editor text, choose **More → Add map text…** in the map viewport
and click a surface. Text opens **Map annotations** with that position. Save
the label to show it in the editor viewport. Search the annotations and select
one to edit it.

Studio keeps annotations per source map or authored map package in its local
data under `studio/map-text` (`app/map_text.rs`).

**Game → Inspect** holds the running game's pages (Session, Rendering,
Objects, VR); **Assets** holds UI screens and HUD; **Game → Pending
edits** is off with no level open.

A tag that maps hold in different contents is one tag with variants; a variant
is one asset of the store's catalogue, so files that differ only in what ties
them to their map are one variant (`app/graph.rs`, `Index::copies`); without a
current catalogue it is one file. Browsing by type is the Type filter. It is
Here on the tag library. A tag row drags onto the Scenario tab, which opens the
map to drop it there.

A tag's data lives in its Bench: the Tag data tab (the head with its path and
**Tag actions** (export, import), the fields and a **Resources** list), the Bytes lens (the
selected row's details, its element's bytes and the **Data and resources**
fold with each data and raw resource's size) and, in the sheet, **Tag actions**
(size) and **Links** (**Uses** and **Used by** with their fields). There is
no panel of tags by type and none of data and bytes (`Panel::Tags` and
`Panel::Bytes` are gone with their window ids `tags` and `tag-bytes`; the Bytes
lens is the window `bench-bytes`).

## Types and destinations

A node has one type and one destination, whatever address names it
(`NodeType::of`). A tag group the table does not list is Tag data.

| Mark | Type | Groups | Opens in |
|---|---|---|---|
| `L` | Level | `scnr`, `sbsp`, a map | World |
| `L` | Light | `ltmp`, `sky `, `fog `, `fpch`, `ligh` | Light |
| `P` | Placement | `place:` | World |
| `T` | Tag data | every other group | Tag data |
| `M` | Model | `hlmt`, `mode`, `coll`, `phmo` | Model |
| `H` | Material | `shad`, `stem`, `spas` | Material |
| `B` | Bitmap | `bitm` | Pixels |
| `S` | Sound | `snd!`, `lsnd`, `udlg` | Wave |
| `A` | Animation | `jmad` | Motion |
| `F` | Effect | `effe`, `prt3`, `PRTM`, `pmov`, `cont`, `deca`, `lens`, `MGS2`, `tdtl`, `egor` | Effect |
| `C` | Cinematic | `cine:` | Timeline |
| `U` | HUD | `nhdt`, `hudg`, `hud:` | HUD |
| `U` | Screen | `wgit`, `wgtz`, `wigl`, `skin`, `unic`, `screen:` | Screen |
| `R` | Script, rules | `script:`, `rules:` | Script |
| `K` | Package, patch | `pkg:`, `patch:` | Packages |
| `G` | Game, live object | `game:` | Engine |
| `X` | Raw resource | `raw:` | Bytes |

A tag's page shows its tabs, not its lenses: one kind tab, then
`data`, `bytes`, `live` and `changes` (`frame::tag_tabs`,
[tag-editing.md](tag-editing.md#tabs)). The kind tab is the link's
`primary` lens; a kind without one opens on Tag data. A type also has
lenses of its own (`own_lenses`, `lens_ok`): `mouth` on a
`snd!` or `udlg`, `rig` on a `mode`, `hlmt` or `jmad`, `light` on a map and on
the Light groups. `hud:<package>/<name>` and `screen:<package>/<name>` are
addresses of a package's own content, so it has a chain link; the chip says
`in its package` and its origin is `package`. A group with a space in it
(`sky `) is written as its eight hex digits by `fourcc_text`; `of_group` reads
both forms.

The bodies of the HUD, Screen, Timeline, Motion and Effect destinations, a
sound's Mouth lens and a level's Environment tool are designed in
[benches.md](benches.md), with the groups each takes. What every one of them
stands on is built: the registry above, the stage's Draft, Game and Diff
switch (`bench.stage`, `bench.compare`, `app::bench_stage`) and the reloads
of the game's host sources (`ui.reload`, `hud.kit.reload`).

## The chip

A reference in the window shows its type glyph and name. The API describes the same link as `[B] crate_diffuse > Pixels  23 maps  disc  changed by: none`.
Type and name, destination, reach (maps holding it, from the Index), origin
(`disc`, `map pack`, or both) and the packages that patch it. Reach is
`reach not read yet` while the Index builds and `not in the tree` for a
node it lacks. `changed by` is always none until scoped patches exist.

## The chain

`Chain` holds links and a cursor. A link is an address, the bench's lens and
selection when it was left, and the edit scope. The cursor is the link whose
bench shows; none is Here alone.

| Move | Does |
|---|---|
| open (`chain.open`) | replaces the links with that one (a pick in the tag library, Scenario tags, Cmd+K, Go to, a Problems row); `follow: true` hops instead |
| hop (`chain.open {follow}`, `Chain::hop`) | a click inside the bench (a reference's Open, a Links chip, a References row): adds a link after the cursor and drops the links past it. An address at or before the cursor moves the cursor back to it, its lens updated, and adds nothing. The chain keeps 12 links, the oldest dropping |
| back (`chain.back`) | the cursor to the link before, or to `to`; no link closes |
| forward (`chain.forward`) | the cursor one link on, until a hop drops what lay ahead |
| a click on a link | the cursor to that link |
| close (`chain.close`, `Chain::close`) | a middle-click or right-click Close on a link: drops it and the links past it; a cursor on or past it moves to the link before, or to Here |

## Peek and edit strip

`node.peek` reads what a click would open without moving the chain: type,
path, destination, reach and variants, whether the open level holds the node
(`here`), who changes it, the actions (`place` only for placeable groups),
and the edit strip. Space shows it as a card beside the pointer, opening
away from the nearer window edges (`chain_row::peek_card`,
`frame::peek_corner`; under the bar's left end when the pointer is off the
window): the type's glyph and the name with its type in words, the path,
then two columns of label and value (`frame::peek_rows`: Opens in, In,
Here, Changed by, An edit goes to; no In row while the library is not read
yet). Space or Esc closes it,
and so do any click and the pointer reaching another row or chip
(`frame::peek_stays`). A hover on a chain link shows the same facts as one
block of text (`peek_text`).

The edit strip marks level-only edits with a leading dot
(`This level: lockout  1 of 23`). A tag reached from the repository edits
every map that has it. A hop from a level-scoped bench keeps that scope.
Use `scope: repository` on `chain.open` to override it.

The strip names `scratch` when no package is chosen.

The bar draws up to three breadcrumbs (`app::crumbs::shown`). Older links
collapse into one `…` menu before the parent and current links. Each crumb
leads with its type's glyph and adds its kind word when the name matches
the preceding breadcrumb or level (`battle_rifle Bitmap`).

The drawn path ends at the underlined current link. Back and Forward walk
the full chain.

## Keys

| Key | Does (`shortcuts::TABLE`, everywhere) |
|---|---|
| Space | peek: the card of the chip or row the mouse is over (the bench in front's when none is); Space again, Esc, any click or the pointer on another row closes it. The chain does not move |
| Cmd+[ , Cmd+], mouse buttons 4 and 5, the tag head's two arrows | Back and Forward through what the Bench showed (`ui::frame::step`): along the chain first (`Chain::back`, `Chain::forward`), else through the tags visited in the open map (`NavAction::Back`, `NavAction::Forward`); nothing closes |

The chain row's links are the chips Space reaches today (`Frame::hovered`).

## Command bar

Cmd/Ctrl+K opens Go to anything (`ui::palette`; its rows come from
`command.list`, see [studio-redesign.md](studio-redesign.md)): a
modal panel centred a little above the middle of the window, no title bar,
at most 980 by 540 points. The search field and close button share a row.
Commands with arguments open a shorter form when the fields fit. **Run**
submits the command. **Back** returns to the same query and selection.
It is also Studio's one place to type to the agent: what it does not run
goes to the Agent panel's conversation
([studio-chat.md](studio-chat.md#one-bar)).

```
+----------------------------------------------------------+
| (search) big field                                    [x]|
| All  > Commands  # Tags  @ Objects ...      map › tab    |
+------------------------------+---------------------------+
| TAGS                      3  | [Open] [New tab] [Reveal] |
| [g] name  …\folder  [Shader] | [glyph] name              |
| COMMANDS                  2  | Shader · shad             |
| [g] name  detail      [Cmd+S]| full\path\of\the\tag      |
|                              | Map, Size, Used by        |
|                              | [ picture / waveform ]    |
+------------------------------+---------------------------+
| Enter open  Cmd+Enter new tab  ...  Tab section  Esc     |
+----------------------------------------------------------+
```

| Part | Is |
|---|---|
| Keys | The field has keyboard focus from the frame the bar opens (the request repeats until the field is active, because a window that is still sizing drops one), and again after a click or Tab, with the caret at the end so typing adds to the query (`keys::CaretEnd`). Esc closes from anywhere in the bar (in an argument form it steps back to the list); Cmd/Ctrl+K again closes; a click outside closes. Up, Down, Page Up, Page Down, Home and End move; Enter opens; Tab jumps a section. For a tag, Cmd/Ctrl+Enter opens it in a new tab, Cmd/Ctrl+Shift+E reveals it in Tags, Cmd/Ctrl+Shift+C copies its path and, for a sound, Cmd/Ctrl+Y plays or stops it (`keys::shortcut`). `verdict` and `Focus` hold the rules |
| Rows | `theme::ROW_H` high: the type glyph in its colour (`theme::type_glyph`; `palette::row_glyph`, the same in the preview and on the document's tab, a Recent row's its document's), the name with the matched letters in the accent colour, and at the right a chip with the type in words (`type_name`: a tag group's name from `kinds::group_label`, keeping the table's initialisms such as **AI dialogue globals** and **Structure BSP**, else the lower-case code; a level, project or place says so) or, for a command, its shortcut on a key cap. After the name, dim: a tag's folder, cut from the front so its end stays (`identity::elide_front`), with its map first when that is not the open one; any other row's detail. The selected row is filled |
| Filters | A chip for each prefix of `command.list` (`>` commands, `#` tags, `@` objects, `:` places, `=` values; **All**, or **Go to** in Quick open): the one the query starts with is lit, and clicking another swaps the prefix and keeps the words (`keys::Filter`). Chips wrap as needed. Spare space on the right shows the open map and front tab |
| Sections | A small dim header with the row count: Fields, Commands, Tags, Levels and projects, Places, Objects. A section next to others shows five rows and an `N more` row, the rest of that count. With more than one word, a row other than a field or a tag lists only when each word starts a word of its label, detail or shortcut (`app::commands::bar::starts_words`). When `command.list` stops at its limit, one line under the list says so (`palette::cut_note`), unless the Ask row is there; no section count claims more than it lists |
| Footer | Key hints (`theme::key_hint`) for the selected action, close and section, then shortcuts that fit the width. Errors replace the hints |
| Preview | The right 42% of the panel, for the selected row, read once the selection has held 0.15 s so typing and arrowing never wait on it. A tag: its name, type in words and group, full path, map, size, the maps that use it (`Index::reach`), and, by `tag_preview::peek_kind` as on the [tag hover card](frame.md#tag-hover-card), a picture (bitmaps, render models, objects; the bitmap an effect, decal or shader uses) or the sound's play toggle and waveform (`tag_preview::Sound`, which shows its length). A voice (`palette_pane::VoiceInfo`): its state, what is left to set up, the dataset's clips and minutes, and a few of its lines with their length. A package item (`palette_pane::ItemInfo`): its kind and, for a PNG bitmap, its picture. A level: its card's thumbnail and description, and `Open now` when it is the open one. A command: its description and shortcut. A picture or sound that is not read yet shows `Loading preview` for a frame, then reads (on the UI thread, once per row; the pane keeps the last one). The tag's size, picture and sound need the tag open in the shown map; a tag from another map shows its path, type and users, with `Open the tag to preview it` (opening it shows one of its maps) |
| Actions | Buttons above the scrolling preview wrap to the pane's width (`controls::action_off`, ids `palette-*`), each one Studio already does: **Open** (Enter's action; **Set up voice** for a voice with no dataset, **Open level**, **Run**, **Go to**, **Go to field** by kind), and for a tag **Open in new tab** (`Action::OpenTagBeside`, off until the tag is in the shown map), **Reveal in Tags** (`frame::open_in_tags`), **Copy path** and, for a sound, **Play sound** / **Stop sound** (`Sound::toggle`). **Open in new tab** and **Reveal in Tags** close the bar; the others keep it open |
| Ask row | **Ask the agent** with the query dim after it and an `Agent` chip (`Needs you`, off, while the agent waits on a question in Rush view), under its own **Agent** header, in All mode with a query (Go to has none). It comes first, so Enter sends, when the first row does not name the query or the bar was opened from the Agent panel; else it follows the results (`palette::ask_at` over `api::command::route`, [studio-chat.md](studio-chat.md#one-bar)). Its preview says where the text goes (the session's short id, or a new session) and what stands in the way (no sign-in, no Rush, the Agent panel's failure); its one action, **Send to agent** (`palette-ask`), sits at the preview's foot, under the heading and the text. With the Ask row first, the API's methods wait behind one **Show N API methods** row |
| Sending | After the Ask row sends (`App::send_to_agent`), the bar, sized to fit (`palette::sending_height`), shows the message (the first 280 bytes), how its send stands (`palette::send_line`: starting the session, sending, waiting for a sign-in, or not sent with Rush's words) and that the reply opens in the Agent panel, with **Open Agent panel** and **Close**. It closes itself once Rush takes the message |

## The test, read-only

Placements, cutscenes and live objects are nodes beside tags
(`app/places.rs`): `place:<map>/<list>/<index>` and `cine:<map>/<name>` from
the open level (its palettes, object names and the Cinematics tool's rows),
`game:object/<handle>` from the paired game's stream. Their chips read
`this level` or `live` for reach, and `level` or `game` for origin.

| Part | Reads | Method |
|---|---|---|
| Links column | the Index's edges, the open level's placements, the stream's objects, the cutscenes' calls | `node.column` |
| Content (the tag tree) | every tag path once, with reach (maps, variants and the maps per variant) and origin | `library.list` |
| Live lens | the paired game's object of a placement, a tag's objects, a level's counts | `bench.live` |
| Timeline | one cutscene's calls by track, a placement's calls lit | `bench.timeline` |

The Links column's edges are the table in the agent API's "The test,
read-only" ([agent-api-workspace.md](agent-api/agent-api-workspace.md#the-test-read-only)).
`library.list` offers `place` on a row the open level holds and `bring` on one
it lacks; neither acts yet. A tag's Bench head offers **New from this** and
**Bring into** (`ui/bring.rs`), two buttons that each open a popover: a path or
a donor map, **Count**, which counts the closure each map would get and what
blocks it, and **Write**, offered only when nothing blocks it (`tag.new_from`,
`tag.take`). The count reads as one status line (**Ready to write**, or the
first blocker), the whole count on hover; a write's result is a status-bar
line. The head keeps its two rows. The Live
lens has no acts either, and names what the stream lacks (an AI state, a
bitmap's binding, a sound's instances) as a method the game's agent API would
need.

J1 (one object to everything about it, and back) runs as socket calls in
`api::tests::bench_tests`: a placement's column, its tag, the tag's bitmap,
back along the chain, the cutscene with the placement's call lit, the Live
lens on the placement, the live object's own column, then Here. A hop from a
bench drops the links ahead of it (`Chain::hop`), so the walked branch is in
Back and Forward only until the next hop.

## Scoped patches

The edit strip reads `EDITED IN  package [x]  maps [..]  <summary>` and
`N changes  a live, b needs reload`; the chip's `changed by` reads
`pkg (maps)` (`frame::Edited`). A change made from the repository applies to
every map that has the tag; one made from a level, to that level, marked with a leading dot. The Patches list (`ui/patches.rs`) lists the write
target's patches with an on box, the op, the effect, the count over the
maps, a maps picker that shows the counts of each scope before one is
chosen, and Revert. It is the Patches drawer, the `changes` tab of a
package or place, and, folded, the foot of a tag's **Changes** lens: a
tag's `changes` tab is its Changes account, where a patch is a column of
a change ([tag-editing.md](tag-editing.md#changes)). The patch model is in
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches).

## The package stack

The global bar (`ui/package_bar.rs`) carries the package part of the frame:

| Control | Does |
|---|---|
| The package chip, `Package: <name> · <n>  • <k> unsaved`: the working package every save goes to (its tooltip adds the ID; **Unsorted** while none is chosen, as the pages' write chips say it, `patch_store::package_label`: the local package `scratch`, made on the first save; nothing asks first) | the menu lists the working package, **Unsorted**, the five packages written last, **All packages…** (the Changes page, `[K]`), **New package…**, **Save to ›** and **Open Changes** ([frame.md](frame.md#the-package-chip)) |
| The Changes page | the link page for `pkg:` addresses ([changes-page.md](changes-page.md)): local packages at the left, then **Now** for unsaved edits and package rows, **History** for the shown package's journal, **Against disc** (planned) and **Stack** for the load order. Its header holds **Import…** (reads a `.h2pkg`) and **New package…** |
| N changes wait on a reload | a package or patch turned on or off, or a patch whose op is `reload`, is not in the running game until its map is read again. **Reload map** reads it again and clears the count; it is off with no paired game |
| Import dialog | the archive's preflight, before anything is written: patches that apply, are skipped by their guard or lack their tag over this tree's maps, what it requires that is missing, and whether it replaces a package. **Import** writes it off in the set; it runs once ticked |

A toggle rebuilds only the maps the package's patches reach
(`App::changed_package`). `package.stack`, `package.move`,
`package.import.check` and `package.import` do the same without the window;
see [agent-api-workspace.md](agent-api/agent-api-workspace.md#packages).
The state is `app/package_stack.rs`; a patch toggle made on the Changes
page waits the same way (`App::patches_write`).
