# The frame: Content, Chain, Bench

Studio opens at Home on the first launch. Choose **Tag Repository**, **Content Packages**, or **Maps**. Maps opens a sourced map or starts a scenario from a template. **Workspace → Home** brings the page forward while the map and its edits remain open.

An open workspace has a global bar, a viewport or tag browser, the **Chain**
of links, the **Bench** for the selected item, and the **Drawer** for
supporting tools. A hop adds a link without closing documents.

The words, one each across the window and the guide:

| Word | Means |
|---|---|
| Content | everything the Repository holds: the tags of every map |
| Package | a set of edits or new content that goes in a map pack (the write target) |
| Tag | one file of the tree, by path and type |
| Scenario | a level's `scnr` tag, the root of the level |
| Resources | cache data that no tag owns |

| Part | Scope | State |
|---|---|---|
| Global bar | global | **Go to…** (Cmd+K), **Workspace**, **Content**, **Engine**, **Writes to**, reload status, and the game session. `chain.get` reports the write target, the waiting count and the game under `global`. |
| Chain | your path | one chip, the open scenario's name (**Scenarios** when none is open) with ▾, which is the level picker; then the links opened after it (`ui/chain_row.rs`); navigation only |
| Here | the level, or the Repository | the scenario viewport, or the Content tag tree |
| Bench | one asset | the active editor. Tag forms include a preview, fields, References and Where used |
| Drawer | global and open map | Library, Map tags, Patches, Problems, Generate, Console |

## The window

```text
+---------------------------------------------------------------+
| Go to…  Content ▾  Engine ▾  Writes to scratch ▾       Preview |
| Courtyard ▾                                                   |
+-----------------------------------------+---------------------+
| Start round  Find placements…  BSPs ▾  | Inspector           |
| Select  Move  Rotate  Add placement…  | Courtyard           |
|                                         |                     |
|              Scenario viewport          | Spawns and settings |
|                                         |                     |
+-----------------------------------------+---------------------+
| Library   All patches   Problems   Generate   Console         |
+---------------------------------------------------------------+
```

**Workspace** controls pane position and visibility. Dock the viewport or
tag browser on either side, hide the viewport or Inspector to give the other
pane the full width, and lock the layout to keep the current arrangement.
The map and repository each remember their panel position, visibility, and
lock. While the layout is editable, drag the map divider to set the viewport
to 75, 50, or 20 percent.

The viewport's share follows what is in front of the Bench
(`app::bench_share`); a share the user sets beats it, per class.

| Class | In front | Here | Bench |
|---|---|---|---|
| World | Here, a placement, the level's scenario or structure, a brush, a cinematic | 75 % | 25 %, at least 360 pt |
| Form | a tag with no editor of its own, a string table, the Fields, Bytes, Live and Patches lens of any tag | 50 % | 50 % |
| Editor | the primary lens of a bitmap, material, model, sound, animation, HUD or screen; a package, the game | 20 %, hidden under 260 pt | 80 % |

A drag or click of the divider, the backtick key and `chain.layout {here}`
set the share of the class in front only (`bench_share::set_user`); it holds
for that class until Workspace resets the layout. The floors apply after the
share: the Bench is at least 360 pt, Here at least 260 pt or hidden. The
divider jumps when the class changes. The session keeps the set slots as
`"split": {"world": 75, "form": 50, "editor": 20}`.

Global UI and HUD editors and the package stack use the full width
of the work area. The Drawer uses the space above its row when it is open.


| Bench shows | When |
|---|---|
| the link's editor | the chain has a link in front (`bench_of`) |
| an editor with no address yet (variants, playlists, screens, HUD, textures, voice, Forge, a source asset, a package) | it is the document in front; the chain goes back to Here (`sync::off_chain`), except when the bench in front opened it: a HUD link's HUD tool, a screen link's UI Screens (`sync::brought_by`) |
| the level's lenses (Playtest, Cinematics, Scripts, Live) | at Here on a level |
| a bench of [benches.md](benches.md) (design) | its destination's link is in front |
| how to fill it | nothing open |

**Content → Map tags** opens the tags used by the current map. **Content →
Tag Repository** opens the global browser while the map stays open. Use
**Workspace → Return to map** to go back to the scenario. Cmd+L opens or
closes the map tag list in the map workspace and the Library elsewhere.

The chain and the app stay in step (`App::sync_bench`, once a frame): one
placement picked in Here is a hop to `place:` from Here; clearing the pick
takes a placement's bench back to Here; a tag link shows the open level's
copy, else the first map in reach, read only.

`chain.layout {here?: 75|50|20, drawer?: "library"|"map-tags"|"patches"|"problems"|"generate"|"console"|""}`
sets the divider (for the class in front) and the drawer; `chain.get`
answers them as `layout`, with `here_by: "user" | "kind"` saying who set the
share.

## Controls

Every control of a bar, a header, a strip or the drawer row is one of
these kinds, drawn by its helper in `ui/controls.rs`. One kind has one look
and one meaning; nothing else on those rows is clickable.

| Kind | Looks like | Means | Helper |
|---|---|---|---|
| Breadcrumb, tab, segmented control | dim text; the selected item in full with a 2 pt accent bar under it. Breadcrumbs are split by a faint stroked chevron | follow the editor path or pick a view | `breadcrumb`, `crumb_separator`, `tab`, `segmented` |
| Action | a verb on a raised, bordered button; a lesser verb is a ghost button. The scenario run action is the pane's one accent-filled button | do it now | `action`, `ghost`, `primary_action_off` |
| Menu, dropdown | a ghost button, the text and a stroked chevron. Editor values fill their field column as a raised field button | opens a list | `menu`, `field_menu`, `menu_pill` |
| Picker | a ghost button ending in **…** | opens a dialog; never `< x >` arrow rows | `picker` |
| Status read-out | text, no frame; not clickable. One that opens something is a menu | says a state | `readout` |
| Toggle | a checkbox or a switch | on or off | `toggle`, `switch` |
| Tool | an icon or a label, dim at rest, the soft accent fill while active. Icon tools also show a tooltip; one that opens a list has a small chevron | select a viewport editing tool | `named_tool`, `tool` |

A label cut to fit ends in **…** (`controls::fit_text`), with the whole
text as its tooltip; the gate reads it as cut, not as a picker.

| Rule | |
|---|---|
| One lens | a segmented control of one option is not drawn (`controls::segmented`): a lone lens is no tab bar |
| Off actions | an action that cannot be done now is greyed with its reason in a one-line tooltip (`controls::action_off`), as **Duplicate** and **Delete** in the placement picker with nothing picked |
| Say it once | a header names each fact once: the kind after an id only when it differs from it, and a level's own node says `this level` without its origin `level` (`place_facts`) |
| World text | overlay text stays inside the picture and clears adjacent labels. Scale guides stack their labels with leader lines |
| Off options | a segmented option that cannot be picked is greyed and says why in a one-line tooltip (`segmented_off`, `Some(reason)` per option) |
| Names | fixed controls have distinct names. Breadcrumb labels come from the project and their position gives them context |
| Actions | never in the middle of a navigation row: a row of tabs holds tabs only |
| Global bar | **Go to…**, **Content**, **Engine**, and controls for where edits go. The session menu holds the Engine bench, game controls, aim selection and sending edits. |
| Chain row | shares the global bar's row, after a hairline: the open scenario's name or **Scenarios**, followed by breadcrumbs. The current breadcrumb is underlined |
| Bench header | view tabs, with a picker at narrow widths. Tag actions (**New from this**, **Bring into**) sit in a separate row. Tag identity and metadata appear in the form |
| Drawer row | its tabs, then the status read-out at the right |
| Chips | a chip in a list says only what the row's place does not: inside a group of one type there is no type chip (`controls::row_chip`, `check_chips`). The placement picker, the Library with a Type chosen and command-bar results of one kind leave it out |
| Folded rows | one tag placed many times is one placement row, `frag_grenade ×8` (`outliner::folds`); it opens to the numbered placements, and a click on it selects them all |

The UI gate and frame shots run `controls::check` and `controls::check_chips`.
They check that labelled chrome uses a control kind, follows that kind's
marks, and has a distinct name. Type chips must add information to their group.

The gate also fails World overlay text that overlaps other text or runs off
the picture (`controls::check_overlay`), and a kind listed with nothing in
it (`  (0)`) while **Show empty kinds** is off (`controls::check_empty_kinds`).
It fails a duplicate ID too: Dear ImGui's count of items sharing the hovered
item's ID (`Headless::id_conflicts`, `controls::check_id_conflicts`). Players
run with `io.ConfigDebugHighlightIdConflicts` off, so the gate is the check.
A map's ID is its game and name (`here-h1-beavercreek`), as two games share names.

The scenario picker (`ui/chain_row.rs`) names the open scenario. It reads **Scenarios** when no level is open and lists **Content** followed by the available levels.

It groups the levels under Halo 2
campaign (in play order), Halo 2 multiplayer, Halo 1 campaign, Halo 1
multiplayer and Shared / UI, the title as the text and the file name dimmed. It
is 420 points wide and as tall as its rows need, up to 80 % of the window, then
scrolls. The level's scenario is the chip itself, so the row does not repeat it as a link; a click on the open level in the menu goes back to its scenario. Picking a level opens it, and the scenario, the root of the level, is the tag the tree selects.

## Opening a level

The scenario viewport frames the open map and takes the full height of its pane.
The initial split gives it 75 percent of the editing width. Select, Move,
Rotate, Add placement and Overlays sit in its toolbar. More opens secondary tools.
**Run mission** or **Start round** starts the test from the scenario. The session
menu in the global bar carries pause, resume and stop controls across tabs.

The camera opens on the level's play space, framed tight from open air,
as Sapien's game window does (`Session::opening_bounds`,
`Camera::frame_play_clear`):

| | Opening a level | **Frame all**, **Frame map** (Home) |
|---|---|---|
| Bounds | the box the starting locations, netgame flags and netgame equipment mark (every placement when there are under 4 of those), less the 4 % at each end of each axis, padded 4 units across and 1 up and down: the rock, sky and backdrop round a level do not widen it | `Session::play_bounds`: the whole structure; the placements' box when it is over 2 times narrower |
| Fewer than 4 placements | the structure's vertices less the 1 % at each end of each axis | the placements' |
| Angle | starts 25 degrees down, with the top of the picture 5 degrees above the horizon so the sky shows. The camera looks along the shorter side turned 15 degrees, putting the longer side across the picture | yaw 45 degrees, 35 degrees down |
| Fill | the box's side corners to 1.5 of the half-width (past the edges), its height to the half-height, whichever first | its corners to 0.92 of the picture |
| Code | `App::fit_level_camera` | `App::frame_level_camera`, `camera::fit_bounds` |

Both use `Camera::fit_view`, which bisects the distance. `Session::open_named`
starts the camera on the opening bounds before the viewport fits to its aspect.
The viewport tries eight directions at each pitch, from 25 to 85 degrees down in
12-degree steps. It can back off to gain height above the surrounding cliffs,
up to 1.5 times the distance of the first fit.

The eye is clear when neither side of a BSP face crosses the first 60 % of the
line to the target. For placement visibility, only the front faces of opaque
triangles block sight, matching the viewport's face culling. The camera looks
0.4 units above each placement and takes the first clear view with 3 in 4
placements unobstructed in the picture.

It can also bring a blocked eye inside a room (`Camera::clear_eye`). If no view
reaches 3 in 4, it keeps the clear position with the most placements visible.

The opening view fits again when the structure arrives after the placements
and when the picture changes shape, until the camera is moved. Around the level
the backdrop is the map's fog colour when it has fog ([editor-scenario.md](editor-scenario.md),
"The map's sun and fog"). The
picture runs flush to the pane's left, right and bottom edges under a 32 pt
strip (8 pt in, 4 pt above and below its row).

**Find placements** or Cmd/Ctrl+F opens the searchable list of placements and
volumes over the viewport. Use **Switch BSP** in the BSP menu to frame another
BSP. Double-click a BSP row or a surface to enter geometry editing.

**New tag…** in the Tag Repository creates a tag source scoped to all maps.
**New map tag…** in the viewport’s **More** menu scopes it to the open Halo 2
map. **New screen tag…** in UI Screens offers screen groups for the main menu.
**New HUD tag…** offers HUD groups for the map open in the HUD editor. All four
open the same type and path picker (`ui/new_tag.rs`). Studio writes a tag source
with schema defaults into the selected package and opens its source tab.
Choose a package when no edit target is set. Add any required references and
assets in the package before building it into a map.

The Inspector shows what is under selection. With the selection clear, the
Scenario view shows level properties, counts, scripts and cinematics.

Open **BSPs → Draw BSP switch volume…** and draw the trigger in the viewport.
In the selected volume's Inspector, use **Link BSPs** to choose the source
and destination in scenario order.

Adding the link is one undo step. See
[trigger volumes](editor-scenario.md) and
[`volume.link_bsp`](agent-api/agent-api-pairing.md).

## Surfaces and controls

Studio uses warm dark surfaces (R > G > B in every neutral) and one warm
accent for the current tool, current tab, focus and the primary action.
Green, amber, red and blue always have a word beside them.

| Surface, dark to light | `theme::` | rgb | Used for |
|---|---|---|---|
| Canvas | `BG` (`CHROME`, `BAR_BG`, `STATUS_BG` alias it) | 27,25,24 | swapchain clear (`theme::clear_colour`), empty dock space, menu bar, bar, chain row, drawer row, the gutter between panes |
| Well | `INPUT` | 29,27,26 | text input, number field, search, checkbox box, preview, terminal, code; only inside a pane |
| Pane | `PANEL` | 37,35,33 | every pane, a card on the canvas |
| Popup | `POPUP` | 46,43,41 | popup, menu list, tooltip, toast, palette |
| Raised | `RAISED`, `RAISED_HOVER`, `RAISED_PRESS` | 52,49,46 / 61,58,54 / 70,66,62 | secondary button, combo, field button, card on a pane |

Lines are `RULE` (section and table lines inside a pane) and
`RULE_STRONG` (popup borders, scrollbar grab); wells have a 1 pt
`CONTROL_BORDER`. Text is `TEXT`, `DIM` (labels, unselected tabs, icons
at rest) or `FAINT` (placeholders, counts, units). Rows lift with opaque
fills, pre-mixed because the renderer blends in linear light: `HOVER`,
`PRESS`, `SELECT` (the accent at 10 %) and `SELECT_HOVER`, so hover and
selection never stack; a selected list row adds a 2 pt accent bar.

`ACCENT_SOFT` fills an active tool. States are `OK`, `WARN`, `ERROR` and
`INFO`, each with a `*_SOFT` fill for banners and chips; red is only for
something that failed or will destroy work. `MODAL_DIM` dims behind a
modal, `SCRIM` sits under text on the viewport and `SHADOW` colours a
floating thing's shadow. The test `palette_contrast` holds the contrast
ratios on `PANEL` and `POPUP`, and `ui_colours_come_from_the_theme` keeps
colour literals in `theme.rs`.

| Size | Value |
|---|---|
| Type | Inter: caption 12, body 13, body strong Medium 13 (the primary button, the selected tab and row, form section labels, card titles), head SemiBold 13, title SemiBold 16, hero SemiBold 22 (one per screen); JetBrains Mono 12 for code, 13 for the terminal. Wrapped text goes through `theme::paragraph` at a pitch of 1.45 times its size (19 for 13 pt, 17 for 12 pt) |
| Icons | Lucide outline (`assets/fonts/lucide-subset.ttf`), merged into Inter at 13 for text; `Fonts.icons` through `theme::icon_size` at 16 (icon buttons, toasts), 20 (Home's cards), 22 (an empty state's tile); one glyph per meaning in `theme::icon` |
| Controls and rows | 26 high comfortable, 22 compact (`theme::control_h`, `theme::row_h`); form rows 30 or 24 apart; the one bar row (global bar and chain row) 32 (`BAR`), viewport strip and bench head rows 34 (`STRIP_H`), drawer row 30 (`DRAWER_ROW`), status bar 22, their ends padded 10 |
| Radius | controls, tab hover and the segmented thumb 7, check box 5, child wells 8, segmented track 9, popup 10, menu rows 6, scrollbar 5, slider grab 6, pill half its height, panes 0 |
| Spacing, comfortable | item [8, 6], inner [8, 6], window [16, 14], indent 18, section gap 20; button pad x 14 / 12 / 10 (primary, secondary, ghost) |
| Spacing, compact | item [8, 4], inner [6, 4], window [12, 10], indent 16, section gap 12; button pad x 12 / 10 / 8 |
| Other spacing | popup [6, 6], cells [6, 3] (every table is compact) |

Two densities, chosen by the surface and never by a setting.
`theme::density(ui, Density::Compact)` returns a guard that pushes the
compact spacing and makes `control_h`, `row_h` and the primitives follow
it. The field sheet (the Fields, Bytes, Live and Patches lenses and the
placement inspector), the Library's tag tree and results, tables and the
Problems list are compact; bars, panels, popups, dialogs and settings are
comfortable.

Wells (inputs, combos, number fields, the checkbox box) have a 1 pt
`CONTROL_BORDER`; buttons of every kind and field buttons have none. A
focused well's border turns accent, with a 3 pt ring (`FOCUS_RING`, the
accent at 18 %) outside it; keyboard focus on a button draws the ring
only.

The terminal font is JetBrains Mono, which draws box drawing, blocks,
arrows and geometric shapes, with the Symbols Nerd Font cut merged in for
the private-use rows (`theme::TERMINAL_SYMBOLS`).

`theme.rs` holds the primitives the controls draw through; marks are
strokes (`theme::chevron`), never filled triangles or `>` and `v` text.

| Primitive | Look |
|---|---|
| `button` | `Primary` accent fill, `Secondary` raised, `Ghost` no fill until hovered, `Danger` a ghost in red; no border |
| `icon_button` | `control_h` square, dim glyph; the soft accent fill when on |
| `combo`, `field_button` | raised (a combo also bordered), text left at 8, a chevron at the right edge less 12; no arrow square. A combo's name is its preview (`All types`) |
| `checkbox` | a 16 pt box, the accent with a stroked check when on, the label 8 after |
| `search` | the well with the search glyph, a ghost × while it has text |
| `number_f32`, `number_i64`, `number_hex`, `number_row_f32` | the well, the value left at 8; drag to change, Ctrl+click to type; a vector's fields carry X/Y/Z/W stripes |
| `tree_node`, `tree_row`, `fold`, `fold_count` | a chevron in a 16 pt gutter, the label at gutter + 4; hover and selection lifts |
| `group_header` | SemiBold text, then a hairline to the right edge |
| `empty_state`, `empty_state_action` | centred in the pane: a faint glyph, the title, a dim hint wrapped at 280, one secondary button; no card |
| `kv`, `kv_link`, `key_hint`, `plate_text` | label and value rows; key caps; caption text on a scrim over the viewport |
| `popup_style` | the popup fill, the strong border and the popup padding, pushed around a popup's Begin |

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

The Repository's tag tree (`ui/library.rs`, the tree in `ui/tag_tree.rs`): every
tag of every map, by path, as a file tree. The unit is the tag path: a tag that
14 maps hold is one tag. A path splits on `\` and `/` into folders
(`scenarios > multi > lockout > lockout`), each folder with the count of the
tags under it, each tag with its type as a dim suffix (not when a Type is
chosen: every row is of it).

Only the open folders' rows are listed, and a list
clipper draws the ones on view, so 24 000 tags cost a screenful. A click opens
or closes a folder.

The rows are the Index's (`api::bench::library_tags`, the
filters of `library.list`).

Search returns ranked matches with the tag type and path. Reveal in tree
opens a result's folders and selects it. Bitmap and model previews are
available from a result and at the top of the tag form.

A tag opens in its field form, with a route into the dedicated editor for
supported types. References and Where used expand inside the form. When a shared tag is
opened for editing, choose the scenario or all maps that use it before
changing fields.

**Content → Text** searches **Localized strings** in the open or browsed map
using `strings.list`. Choose a language and click a result to copy its text.

To place editor text, choose **More → Add map text…** in the map viewport
and click a surface. Text opens **Map annotations** with that position. Save
the label to show it in the editor viewport. Search the annotations and select
one to edit it.

Studio keeps annotations per source map or authored map package in its local
data under `studio/map-text` (`app/map_text.rs`).

**Engine** opens VR, UI screens and HUD tools. Go to includes those destinations,
the Text workspace, and New scenario and New cinematic.

A tag that maps hold in different contents is one tag with variants; a variant
is one asset of the store's catalogue, so files that differ only in what ties
them to their map are one variant (`app/graph.rs`, `Index::copies`); without a
current catalogue it is one file. Browsing by type is the Type filter. It is
Here on the Repository and the Drawer's first tab (**Library**, Cmd+L).

A tag's data lives in its Bench: the Fields lens (the header with its path, the
export and import bar, the fields and a **Resources** list), the Bytes lens (the
selected row's details, its element's bytes and the **Data and resources**
fold with each data and raw resource's size) and, in the inspector, the
**About this tag** fold (map, path, size, **Uses** and **Used by**). There is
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
| `T` | Tag data | every other group | Fields |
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

A tag also has the lenses `fields`, `bytes`, `live` and `patches` after its
`primary` lens, and a type its own (`own_lenses`, `lens_ok`): `mouth` on a
`snd!` or `udlg`, `rig` on a `mode`, `hlmt` or `jmad`, `light` on a map and on
the Light groups. `hud:<package>/<name>` and `screen:<package>/<name>` are
addresses of a package's own content, so it has a chain link; the chip says
`in its package` and its origin is `package`. A group with a space in it
(`sky `) is written as its eight hex digits by `fourcc_text`; `of_group` reads
both forms.

The bodies of the HUD, Screen, Timeline, Motion and Effect destinations, a
sound's Mouth lens and a level's Light lens are designed in
[benches.md](benches.md), with the groups each takes. What every one of them
stands on is built: the registry above, the stage's Draft, Game and Diff
switch (`bench.stage`, `bench.compare`, `app::bench_stage`) and the reloads
of the game's host sources (`ui.reload`, `hud.kit.reload`).

## The chip

One line for any reference: `[B] crate_diffuse > Pixels  23 maps  disc  changed by: none`.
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
| open (`chain.open`) | replaces the links with that one (a pick in the Library, Map tags, Cmd+K, Go to, a Problems row); `follow: true` hops instead |
| hop (`chain.open {follow}`, `Chain::hop`) | a click inside the bench (a reference's Open, a Links chip, a References row): adds a link after the cursor and drops the links past it. An address at or before the cursor moves the cursor back to it, its lens updated, and adds nothing. The chain keeps 12 links, the oldest dropping |
| back (`chain.back`) | the cursor to the link before, or to `to`; no link closes |
| forward (`chain.forward`) | the cursor one link on, until a hop drops what lay ahead |
| a click on a link | the cursor to that link |

## Peek and edit strip

`node.peek` reads what a click would open without moving the chain: type,
path, destination, reach and variants, whether the open level holds the node
(`here`), who changes it, the actions (`place` only for placeable groups),
and the edit strip. A hover on a chain link shows the same card
(`peek_text`).

The edit strip's scope is unmistakable (`Scope`): a tag reached from an open
level edits that level only (`This level: lockout  1 of 23`), and the row
draws it in the warning colour; a tag reached from the repository edits
every map that has it. A hop from a level-scoped bench stays level-scoped;
The row draws the chip, then at most three crumbs (`app::crumbs::shown`):
past three, the oldest collapse into one `…` menu, then the parent and the
current link. Each crumb leads with its type's glyph; a name equal to the
one before it, or to the chip's, carries its kind word (`battle_rifle Bitmap`).
Links past the cursor are not drawn (Back and Forward still walk them), and
the current one is always drawn and underlined.

`scope: repository` on `chain.open` overrides. With no package chosen the
strip names `scratch`.

## Keys

| Key | Does (`shortcuts::TABLE`, everywhere) |
|---|---|
| Space | peek: the card of the chip the mouse is over (the bench in front's when none is); Space again or Esc closes it. The chain does not move |
| Cmd+[ , Cmd+] | back and forward along the chain (`Chain::back`, `Chain::forward`); nothing closes |

The chain row's links are the chips Space reaches today (`Frame::hovered`).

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
it lacks; neither acts yet. The edit strip of a tag offers **New from this** and
**Bring into** (`ui/bring.rs`): a path or a donor map, **Count**, which lists
the closure each map would get and what blocks it, and **Write**, offered only
when nothing blocks it (`tag.new_from`, `tag.take`). The Live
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
every map that has the tag; one made from a level, to that level, drawn in
the warning colour. The Patches window (`ui/patches.rs`) lists the write
target's patches with an on box, the op, the effect, the count over the
maps, a maps picker that shows the counts of each scope before one is
chosen, and Revert. The patch model is in
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches).

## The package stack

The global bar (`ui/package_bar.rs`) carries the package part of the frame:

| Control | Does |
|---|---|
| **Writes to `<package>` ▾** | names the package every edit is written to. With none chosen it is the local package `scratch`, made on the first write; nothing asks first. The menu lists the local packages, `scratch (default)`, **New package…** and **Package stack: n of m on** (the menu is as wide as its longest row), which opens the Packages bench (`[K]`) |
| Packages bench | the stack in load order: a box per package (`core` and `ui` are always on), Up and Down, Export, how many of its patches are on, and which fields it overrides or is overridden in (the later package wins). **Import…** reads a `.h2pkg` |
| N changes wait on a reload | a package or patch turned on or off, or a patch whose op is `reload`, is not in the running game until its map is read again. **Reload map** reads it again and clears the count; it is off with no paired game |
| Import dialog | the archive's preflight, before anything is written: patches that apply, are skipped by their guard or lack their tag over this tree's maps, what it requires that is missing, and whether it replaces a package. **Import** writes it off in the set; it runs once ticked |

A toggle rebuilds only the maps the package's patches reach
(`App::changed_package`). `package.stack`, `package.move`,
`package.import.check` and `package.import` do the same without the window;
see [agent-api-workspace.md](agent-api/agent-api-workspace.md#packages).
The state is `app/package_stack.rs`; a patch toggle made in the Patches
window waits the same way (`App::patches_write`).

## One World

The scenario viewport keeps showing the open map while Studio's game starts.
It shows the game's frames once they match this scenario. Opening geometry
or entering Block-out brings the local editor forward while the test keeps
running. **Play here** in Block-out brings the test forward at the camera's
ground point.

The local viewport smooths 3D edges with SMAA before drawing controls, labels,
and editing handles (`scenario_edit::render::Viewport::antialiased`). **Run mission** or
**Start round** starts simulation. Projection and lighting options affect the
picture. A launch failure preserves the editor camera and selection and puts
retry and details next to the run action. The trace and render comparison
remain under Controls.

The agent API can request a particular source using `world.source`. A gizmo
drag goes through `world.move` either way and writes the placement's position
to the open scenario in the selected package, or scratch when no package is
selected.

Block-out, the World's toolbar mode for grey-boxing a level with brushes
and terrain, is a design: [blockout.md](blockout.md).

## The game (Engine bench)

`play/engine.rs` holds what the paired game answered and
`ui/engine.rs` shows it in the Bench window (`ui/bench.rs`), beside Render passes, which keeps the pass tree:

| Rows | Read from the game | Shown |
|---|---|---|
| Pass groups | `render.passes` (`passes`: id, requested, scheduled) | a box each; a change is `render.pass.set` (`on` releases it), the game's private view override |
| Perf | `profile.capture {ticks: 30}` | `frame`, `busy`, then each phase (`cpu`, `submit`, `gpu-wait`, `render`, ...) as mean, p95 and max ms |

The rows are the game's answers, not Studio's measures, so they are the
numbers `h2 agent render.passes` and `h2 agent profile.capture` print. They
are read about every two seconds while the bench is drawn or `bench.engine`
is read, and the agent API's switches wait for the link's next frame.
Memory, sim and gpu rows of the concept's table need game methods whose
shape is not fixed yet; the bench shows the phases the capture names.
