# Studio content and workspace controls

Status: Built. The bar's ribbons, panes at the foot, chain, commands and package stack share the open workspace.
Code: `crates/apps/studio/src/ui.rs`, `crates/apps/studio/src/app.rs`.
Switch: [Switches](../../runtime/switches.md).

[Back to The frame: Content, Chain, Bench](frame.md)

## Surfaces and controls

The global bar groups workspace and content menus at the left. The search
button expands into the free space between the menus and game status.
Narrow windows keep the shortcut and shorten the status to **Game**.

Long package names use up to 180 points. Hover for the full name.
A blue selection fill distinguishes the active tool from hover. [Studio design standards](design-standards.md)

The frame follows the [four surfaces](design-standards.md#colour) in
`theme.rs`. The menu bar, global bar, document strip and footer use
`CHROME`. The page uses `CANVAS`, with `PANE` for the columns, inspector
and the panes at the foot and `RAISED` for controls.

| Detail | Treatment |
|---|---|
| Front pane, popup or dialog | `POPUP` from the [kit palette](component-kit.md#colour) |
| Pane edge | 1 pt `LINE_STRONG` along the top and left, 1 pt `CHROME` along the bottom and right |
| Between regions | A 1 pt hairline. Keep the splitter's hit area wider than its line |
| Within a pane | `LINE_SOFT` for row and cell lines, `RULE` under a section title |
| Controls | 1 pt `CONTROL_BORDER`, brightening to `CONTROL_BORDER_HOVER` |
| Text | `TEXT` for values and `DIM` for labels. Use `DIM` for secondary text on front panes and controls and `FAINT` elsewhere |
| Code and terminal backgrounds | The chosen palette's wells and cards |
| Picture and model surrounds | Dark in both appearances |

| Size | Value |
|---|---|
| Type | Selawik Regular 11 for captions and badges, 12 for body text. Selawik Semibold 12 for strong text and pane titles, 16 for page titles. Selawik Semilight 28 for the large title. JetBrains Mono 12 for code, with a 16 pt line in the terminal. See [the kit](component-kit.md#type) |
| Icons | Lucide outline (`assets/fonts/lucide-subset.ttf`), merged into Selawik at 12 for body text. `Fonts.icons` through `theme::icon_size` at 16 (icon buttons, toasts); one glyph per meaning in `theme::icon` |
| Controls and rows | Heights are 26 comfortable, 24 on Tag data and 22 compact (`theme::control_h`, `theme::row_h`). With a gap the pitches are 30, 28 and 26 respectively. Flush lists use the row height. The global bar is 32 high (`BAR`), the viewport strip and bench head rows 34 (`STRIP_H`). Bar ends have 12 pt of padding |
| Radius | Use the [corner roles](#corner-roles) in `theme.rs` |
| Heads | Pages and panels have a 56 pt head and a 12 pt left inset |
| [Dialogs](component-kit.md#dialog-commands) | 480 pt wide or 760 with a preview, fitted to the window. A 32 pt head with Close and a 48 pt foot stay in place. The body scrolls between them. The title, lead and controls start 16 pt in. The main action comes first and Cancel last |
| Cards | 8 pt apart (`CARD_GAP`). A single rule separates the 30 pt head (26 compact) from the body. The body has 12 × 8 pt padding |
| [Spacing](design-standards.md#spacing) | Items and cells [8, 4], inner spacing [4, 4], windows and popups [12, 8], indent 16, section gap 8, toolbar and raised command sides 8 |
| Tag data | Section insets [8, 8]. Element tables add 4 pt above and below a 24 pt control for a 32 pt pitch |

The surface chooses the density. Tag data uses `Density::Form` for
24 pt wells with a `PANE` fill and 1 pt `LINE` border on a 28 pt pitch. Dense lists and trees use
`Density::Compact`. Bars, panels and dialogs use comfortable controls.

`theme::apply` sets the frame borders. Keyboard focus draws a 2 pt ring
inside the control and the active tab has a 2 pt accent underline.
`theme::popup_padding` restores the inset inside a flush bar.
`theme::float_edges` finishes each popup's bevel after the last window
closes.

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
| `tree_node`, `tree_row`, `fold`, `fold_count` | [List columns](component-kit.md#list-columns) keep a square for the arrow and centre each glyph. Counts and values sit flush right. The tooltip keeps the full label and detail |
| `group_header` | Medium `DIM` text, then a 1 pt `RULE` to the right edge |
| `empty_state`, `empty_state_action` | centred in the pane: a faint glyph, the title, a dim hint wrapped at 280, one secondary button; no card |
| `kv`, `kv_link`, `key_hint` | label and value rows; key caps |
| `popup_style` | Overlay fill and border, container radius and `POPUP_PADDING` at Begin |

Breadcrumbs and toolbar menus sit directly on their surface and gain a
fill on hover. Property values have their own surface inside the inspector.
The selected object's name leads the sheet, followed by labelled values
and expandable details. Inspector tabs collapse to a view picker when
space is tight.

The viewport groups test, placement, and editing controls on a single rail
at wide widths. This takes its direction from [Prometheus's live map and
placement workflow](https://connortumbleson.com/2025/02/03/halo-2-map-editor-prometheus/).
The tag browser and inline inspection draw on [Baboon](https://github.com/Zoephie/Baboon).

### Corner roles

Every surface takes its radius from one role constant in `theme.rs`, in points:

| Role | Constant | Radius | Examples |
|---|---|---:|---|
| Control | `CONTROL_R`, `FRAME_R`, `FORM_R`, `CHECK_R`, `CHILD_R`, `GRAB_R` | 3 | Buttons, tabs, checks, native and Tag data wells, child wells, slider grabs |
| Full-width row | `ROW_R` | 3 | Tree, list and pane rows |
| Container | `CONTAINER_R`, `CARD_R`, `POPUP_R`, `PANE_R` | 4 | Cards, pictures, Home tiles, menus, popups, toasts, panes |
| Tooltip | `TOOLTIP_R` | 4 | Native and painted tooltips |
| Pill | `BADGE_R`, `SCROLLBAR_R`, `pill_r` | Half height | Chips, badges, meters, progress bars, scrollbars |

Use the [same role](design-standards.md#corners) for the face, border and focus ring.
For a vertical pill use half its width. A picture inside a card follows the container,
allowing for the inset of the picture. Keep the 1 pt bevel around the pane and popup corners.

## Content

### The panes at the foot

Six panes belong to the window (`ui/shell/window_panes.rs`). They dock under
the document of every page, one in front and the rest as tabs. Problems,
Changes and Review count their findings, edits and pending reviews. Put
away, their names sit at the window's edge and a press slides one out over
the page ([Docking](frame.md#docking)). Chat and the side Assistant share
the same [conversation](assistant.md#the-panel). Running work, errors and
messages appear in the [status bar](frame.md#the-status-bar).

The dock draws each pane's title and tabs. Under the title every pane has one
row of tools (`kit::bar::pane_tools`), its lists and an empty state that says
what fills it ([Foot panes](design-standards.md#foot-panes)).

| Pane | Tools | Body |
|---|---|---|
| Problems | errors, warnings and notes as switches with their counts, the source, a search and **Check again** | findings as rows, a repeated one folded under one row with its occurrences; what a row is about at its end as a link, **Copy**, **Copy path** and **Show in Finder** in its menu |
| Output | **Run a job…**, the job filter, **Open log** for a bake, Copy and **Stop** while it runs. The Copy tool's menu has **Log file** | work running under **Running in the window**, followed by two-line **Jobs** rows. Bake steps show elapsed time, state and result. Select a step to open its place in the log |
| Changes | Save on an unsaved row | Unsaved edits and saved edits waiting for the game to reload |
| Review | Back to the queue and **History** | Work awaiting a verdict. A row opens the review with the same owner controls as in History |
| Console | **Game**, **Terminal**, **Log** and **Director**. The Game shows the connected game, Copy and Clear | HaloScript queries, a terminal, the app log, or the [Director](director.md)'s run |
| Chat | **Conversations**, new conversation, **Connections** and **Settings** | Conversations, responses and the message box shared with the side Assistant |

**Original Xbox** in the **Check again** menu keeps the check for the
original console on ([xbox-export.md](xbox-export.md)). All its rows show
when **Original Xbox** is the selected source. The same menu offers repairs
for structure assignments and details on skipped checks when available.

A level check tests player starts against the structure and instance collision.
Pick a blocked start to frame it. **Move it out** looks for nearby ground clear
of collision, other starts and placed object bounds, moves it as one undo
step and checks again. **Show both** selects scenery with a shared script
name. **Show the gap** frames a disconnected area from the level readiness
report, and **Show me** a drop with no way back up on foot. The check reads
the walkable floor on its own thread, so these join the list a moment later
while the pane shows. See `app/problems/level.rs`.

| Finding | When | Its link |
|---|---|---|
| N lights changed since the last bake | a level made here, for each BSP out of date. The lights are counted from the last whole bake this session saw, against the level as saved. With no count the row says the baked light is out of date | **Bake this area** bakes that BSP at the quality picked in Light. It is a job, not an edit: Undo has nothing to take back |
| NAME is changed and not in a package | a tag of the open level has an unsaved change (`app/problems/unpackaged.rs`) | **Add to PACKAGE** saves that tag alone to the package edits go to. The save is a change in History |

Problems groups what repeats by source, check and severity. Expand
a group to open an individual location. The totals and
`problems.list` include every occurrence.

### Tag browser

The [Library](frame.md#the-library) is the pane that lists them; its rows fold to what fits its width.

Its tag tree (`ui/library.rs`, the tree in `ui/tag_tree.rs`): every
tag of every map, by path, as a file tree. The unit is the tag path: a tag that
14 maps hold is one tag. A path splits on `\` and `/` into folders
(`scenarios > multi > lockout > lockout`), each folder with the count of the
tags under it.

A leaf has its class's icon, its name and, in the folders of paths,
its kind in words at the right. A tag
that can be written in the open level is bright and the others are dim. A
`*` marks a tag edited here or supplied by an enabled package.

Only the open folders' rows are listed, and a list
clipper draws the ones on view, so 24 000 tags cost a screenful. A click opens
or closes a folder.

The rows are the Index's (`api::bench::library_tags`, the
filters of `library.list`).

The Library lays out from the top left: the sides and whose tags, the search and its tools,
then the rows, with no centred block (an index still building is
a heading and a wrapped line from the same corner). With no tag library, or
one still building, and no tag open, the list stays quiet and the bench
beside draws the Tags tab's one state ([editor-tags.md](editor-tags.md),
"Empty and first-run states"); with a tag open the list draws the same
words from its top left. **Set up tag library** has Home ask
for the disc (`App::frame.home_extract`); **Browse ascension's tags** lists
the open level's, which needs no library.

**Tags of chosen levels...** in the filter's menu opens a searchable list of the
levels, any number of them on: **No other level has them** keeps the tags those
levels hold and no other does, and **Each of them has them** keeps the tags
every picked level holds. Both read the Index's reach and are kept in
`App::frame.tags_home`, which `chain.layout` sets
([agent-api-workspace.md](agent-api/agent-api-workspace.md)). The search box
reads tokens: `bipd:` (a tag group and a colon) keeps that group, and
`map:name` keeps the tags that map holds (it may repeat); the rest is the name
search.

**By folder** and **By class** in the filter's menu group the rows by the tag
path's folders, or under a folder for each class. A named class's folder shows
its word (**Biped**) and its tooltip gives the code; a class with no word shows its lower-case code alone. A
type is named from one table (`app/kinds.rs`
`GROUP_WORDS`, through `kinds::group_label`), after normalising the stored
group code to lower case, so `bipd`, `BIPD` and `bipd ` are one Biped folder.

[**Objects**](design/tags.md#objects) groups tags by their owners and
the parts they play. A filter keeps an object visible when one of its
parts matches. The owner is a heading alone if its own tag is filtered
out. `ui/library/objects.rs` draws the rows from `app/graph/objects.rs`.

Search words match a tag's name, its full path or its type (`ui/library.rs`
`ranked`). It reads the group code in any case (`BIPD`), the type word
(`Biped`) and Guerilla's file extension (`.biped`), as well as pasted paths
(`path.vehicle`, `tag:vehi:path`), and ignores `halo 2`/`h2`. While words are typed, the
Tags menu offers **As a list** and **In folders**. Both
use `TagsHome::search_tree` (the API's `results`). The list is the default.

| Arranged | While words are typed |
|---|---|
| Objects | Branches open to show matching objects and parts. Clearing the search restores the previous folds |
| In folders | The tree keeps only the matching tags and counts them against the tags searched. Every folder on a match's path opens. A folder stays shut if you close it, until the search changes. Clearing the search restores the open folders (`ui/tag_tree.rs` `Folds`) |
| As a list | A flat ranked list (By class gives it too): exact names, then exact paths and name prefixes, then the named type, then where in the path the words are, then tags the open level holds. The line above counts matches against the tags searched. Each result has its folder at the right, cut from its start. Up and Down move the selection from the search too, Enter opens it, and **Go to the open tag** opens its folders in the tree |

A click, double-click or Enter opens a tag in its editor
(`library::open_editor`), which is the field form for a type with no other;
with Alt it opens the fields (`library::open_fields`).

Bitmap and model
previews are on the [tag hover card](frame.md#tag-hover-card) and at the top of the tag
form, with Links beside the fields.

The fields are editable at once. The Bench head says which maps an edit
reaches on its write chip; **Tag actions** picks **This scenario only** or
**All scenarios**.

**Tag → Strings** opens the words of the open level, and the labels on its map
([Strings](design/strings.md)).

**Tag → Fonts** opens the fonts of the open source's `maps/fonts`
([fonts.md](fonts.md)).

**Animate → Captures** opens the owner's films, screenshots and clips, a film
on its timeline and a screenshot large ([Captures](design/captures.md)).
What is read and played is in [films.md](films.md).

**Game → Inspect** holds the running game's pages (Session, Rendering,
Objects, VR); **Assets** holds UI screens and HUD; **Game → Pending
edits** is off with no level open.

A tag that maps hold in different contents is one tag with variants; a variant
is one asset of the store's catalogue, so files that differ only in what ties
them to their map are one variant (`app/graph.rs`, `Index::copies`); without a
current catalogue it is one file. Browsing by type is the Type filter. It is
Here on the Library. A tag row drags onto the Scenario tab, which opens the
map to drop it there.

A tag's data lives in its Bench: the Tag data tab (the head with its path and
**Tag actions** (export, import), the fields and a **Resources** list), its bytes
([bytes-lens.md](bytes-lens.md)), with the data and raw resources and their sizes, and, in the sheet, **Tag actions**
(size) and **Links** (**Uses** and **Used by** with their fields). There is
no panel of tags by type and none of data and bytes (`Panel::Tags` and
`Panel::Bytes` are gone with their window ids `tags` and `tag-bytes`).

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
sound's Mouth lens and a level's Sky tool are designed in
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
| open (`chain.open`) | replaces the links with that one (a pick in the Library, Cmd+K, Go to, a Problems row); `follow: true` hops instead |
| hop (`chain.open {follow}`, `Chain::hop`) | a click inside the bench (a reference's Open, a Links chip, a References row): adds a link after the cursor and drops the links past it. An address at or before the cursor moves the cursor back to it, its lens updated, and adds nothing. The chain keeps 12 links, the oldest dropping |
| back (`chain.back`) | the cursor to the link before, or to `to`; no link closes |
| forward (`chain.forward`) | the cursor one link on, until a hop drops what lay ahead |
| a place picked in the list beside **Back** | the cursor to that link |
| clear (`Chain::clear`) | **Clear history** in that list: drops every link but the one showing |
| close (`chain.close`, `Chain::close`) | drops a link and the links past it; a cursor on or past it moves to the link before, or to Here |

## Peek and edit strip

`node.peek` reads what a click would open without moving the chain: type,
path, destination, reach and variants, whether the open level holds the node
(`here`), who changes it, the actions (`place` only for placeable groups),
and the edit strip. Space on a tag opens the shared [tag preview](frame.md#tag-hover-card).
On other links, Space opens the facts card beside the pointer, opening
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
| Space | peek: the card of the chip or row the mouse is over (the bench in front's when none is); Space again, Esc, any click or the pointer on another row closes it. The chain does not move. On Tag data an outlined row takes Space first ([Keys](tag-editing.md#keys)); with no row outlined Space peeks |
| Cmd+[ , Cmd+], mouse buttons 4 and 5, the tag head's two arrows | Back and Forward through what the Bench showed (`ui::frame::step`): along the chain first (`Chain::back`, `Chain::forward`), else through the tags visited in the open map (`NavAction::Back`, `NavAction::Forward`); nothing closes |

## Command pane

Cmd/Ctrl+K, Cmd/Ctrl+P and the title's find box open one search over
everything (`ui/palette.rs`, the kit's
[command pane](component-kit.md#command-pane) on the rows of
`command.list`). What it does not run goes to the assistant
([assistant.md](assistant.md#the-command-pane)).

```
+---------------------------------------------------------------+
| Command pane                                               ×   |
| (search) warthog                                   34 matches |
| Everything  Tags #  In this level @  Fields :  Commands >  .. |
+---------------------------------------+-----------------------+
| Tags                               12 |                       |
| [i] warthog.vehicle   objects\..   ⏎  |       picture         |
| [i] warthog.model     objects\..      |                       |
|     9 more                            | warthog.vehicle       |
| In this level                       2 | objects\vehicles\..   |
| [i] Warthog, Blue base   (1, 2, 3)    | Vehicle · vehi · 4 KB |
| Commands                            1 | Used by 14 tags       |
| [i] Drive the Warthog           ⌘D    | ⏎   Open              |
|                                       | ⌘⏎  Open beside       |
|                                       | ⇥   Search inside it  |
|                                       | ⌘U  List what uses it |
+---------------------------------------+-----------------------+
| ↑↓ Move   Esc Close   ⌘K Command pane          [Open] [Cancel] |
+---------------------------------------------------------------+
```

| Part | Is |
|---|---|
| Rows | `palette/rows.rs` turns each row of `command.list` into the kit's result: a tag by its file name (`battle_rifle.weapon`), its folder after it, with its level first when that is not the one shown; a field by its lists and its label, its value after it; a command with its place and its keys. One that is off says where it is and why |
| Keys | Return opens or runs. A tag also takes ⌘Return (beside the front one, `Action::OpenTagBeside`), ⌥Return (shown in the Library, `take_reveal`), Tab (its fields alone, `command.list`'s `in`), ⌘U (the tags that use it, `users_of`), ⇧⌘C (its path) and, for a sound, ⌘Y. One of another level opens, but not beside, and cannot be searched inside |
| Out | Escape goes back from a form, then from inside a tag, then closes; Backspace with nothing typed also leaves a tag, and what was typed before is put back; ⌘K or ⌘P again, or a click outside, closes (`palette::verdict`) |
| Find box | A press opens the pane empty. Its right-click menu has **Paste and search**, with the first line of what was copied. A tag dropped on it opens the pane on the tags that use it (`PaletteUi::open_users`). They come from the Index: while it is being read the pane says how far it is, and lists them when it is done |
| Cut | `command.list` is asked for 200 rows a time. When it stops there the count says **The best 200** |
| Side | The picked result's picture and facts (`palette/wells.rs`), read once it has held 0.15 s so typing and arrowing never wait on one. A tag: its type and size, the levels it is in, how many tags use it (`Index::reach`, `Index::users`) and, by `tag_preview::peek_kind` as on the [tag hover card](frame.md#tag-hover-card), a picture, an effect's birth or the sound's waveform. A voice: its state, what is left to set up, and a few lines of its dataset. A package's picture item: the picture. A level: its card's picture and description |
| Form | A method with arguments opens a page with a field for each (`palette/form.rs`): Return runs it, **Back** or Escape returns to the same words and pick |
| Assistant | **Ask the assistant**, with what is typed. It comes first, so Return sends, when the first row does not name the text; else last (`palette/ask.rs` `place` over `api::command::route`). Its side says which conversation the text goes to. The pane closes and the assistant comes out. Words that nobody takes wait in its box |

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
**Bring into** (`ui/bring.rs`), two buttons that each open a dialog: a path or
a donor map, **Count**, which counts the closure each map would get and what
blocks it, and **Write**, offered only when nothing blocks it (`tag.new_from`,
`tag.take`). The count reads as **Ready to write** over its first lines, or as
what blocks it, a line each; a write's result is a status-bar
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
every map that has the tag; one made from a level, to that level, marked with a leading dot.

A package's patches are rows of [its page](design/package.md#what-it-changes). A tag's
Changes pane has each patch as the change it makes, and turns it on and off
([tag-fields.md](tag-fields.md#changes)). The patch model is in
[tag-workspace.md](../../tools/workspace/tag-workspace.md#patches).

## The package stack

The toolbar's **Saves to** box (`ui/package_bar.rs`) and the package page carry the package part of the frame:

| Control | Does |
|---|---|
| **Saves to**: the working package every save goes to (its tooltip adds its ID, its changes and the unsaved edits; **Unsorted** while none is chosen, as the pages' write chips say it, `patch_store::package_label`: the local package `scratch`, made on the first save; nothing asks first) | the menu lists the working package, **Unsorted**, the five packages written last, **All packages...**, **New package...**, **Save to** and **Open package** ([frame.md](frame.md#saves-to)) |
| The package's page | Packages at the left in load order, with **New** and **Import**. The centre shows what this package changes and what it is made of. **Its history** opens History for the package. |
| N changes wait on a reload | a package or patch turned on or off, or a patch whose op is `reload`, is not in the running game until its map is read again. **Reload map** reads it again and clears the count; it is off with no paired game |
| **Where saves go** and **Move to a package** | **New package…** is the first row. Selecting it turns that row into the name field. Move filters the other packages by name. A double click on an existing package chooses it |
| Import dialog | the archive's preflight, before anything is written: patches that apply, are skipped by their guard or lack their tag over this tree's maps, what it requires that is missing, and whether it replaces a package. **Import** writes it off in the set; it runs once ticked |

A toggle rebuilds only the maps the package's patches reach
(`App::changed_package`). `package.stack`, `package.move`,
`package.import.check` and `package.import` do the same without the window;
see [agent-api-workspace.md](agent-api/agent-api-workspace.md#packages).
The state is `app/package_stack.rs`; a patch toggle made on the package's
page waits the same way (`App::patches_write`).
