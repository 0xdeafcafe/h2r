| Column | The work area less 24 pt each side, at most 1400 pt, centred; 28 pt between blocks, growing to 52 pt on a tall page (`welcome::tallness`) | `HOME_MARGIN`, `HOME_MAX_W`, `HOME_GAP`, `HOME_GAP_TALL`, `HOME_TALL` |# Studio design standards

## References

| Reference | Detail to carry into Studio |
|---|---|
| Assembly, `assembly-sheet.webp`, panels 2, 5 and 6 | A quiet dark frame, a distinct active document, a narrow status strip and one aligned value column |
| Baboon, `baboon-sheet.webp`, panels 2, 4 and 6 | A coloured shape beside each type name and path. Viewport title left, Camera and View menus right, layers in a checkbox list |
| Foundation, `foundation-hr-foundation.jpg`, scenario inspector | Field help beside labels, units beside values, Open and Clear beside references, element commands on the block header, writable tags distinguished in the tree |
| Reach Sapien, `hr-sapien.jpg`, hierarchy, properties and game window | Group instances by kind, put selection fields directly below the list and keep pointer and camera coordinates along the viewport edge |
| [Guerilla blocks and elements](https://c20.reclaimers.net/general/intro/#blocks-and-elements) | Keep element commands on the expanded block. Identify the current element by name and zero-based index, including its parent path in a nested list |
| [Bungie's world editor Grognok](https://www.bungie.net/7/en/News/article/10315) | Keep the scene central to authoring. Studio uses its running game for World and lets an author pin it alongside a tag |

### What stays visible

The document identifies the asset and where edits go. Its primary view
keeps the space between navigation and the selected item's properties.
Move occasional actions such as creation and retargeting into a menu
before shrinking the work surface.

In [Motion](animation-editor.md), the skeleton selects a node, the canvas
shows the pose, and the inspector changes that node. The timeline stays
under all three. When only one side column fits, switch it between
Skeleton and Pose without moving the playhead.

## Shared components

Choose a density for the panel with `theme::density`. The panel owns the
inset, controls own their hit areas and groups own the gaps between
items. All dimensions are in logical points.

Use `controls::action_group` to wrap a row of commands. A standalone
command uses `ButtonKind::draw`, or `draw_sized` for a fixed column.
Both share the focus ring and disabled appearance. Every text field
being typed in carries the same 2 pt accent ring inside its frame, drawn
once a frame for whichever field has the keys (`theme::active_field_ring`),
so focus stays visible between caret blinks and moves no text.

The primary action
has a filled face. Destructive commands use an explicit verb in red.
Use `controls::action_off` for a disabled command with a reason.

| Component | Use | Examples |
|---|---|---|
| `theme::inset_pane` | A column of controls with one inset on all sides | Motion skeleton, pose and tracks, History, command preview |
| `theme::panel_pane` and `panel_body` | A scrolling control column or body below pinned tools. Both keep the pane inset and room for four lines of content | Jobs, Review, Playlists |
| `theme::fixed_pane` | A flush canvas or a scrolling region inside a padded column | Motion viewport, skeleton rows |
| `controls::dialog` | A picker or confirmation with a pinned title and a scrolling body | sky presets, restore changes |
| `controls::auto_dialog` | A form that sizes to its contents and manages its own edits and close logic. It stays centred for its first four frames while its size settles, then holds still so a drag keeps. A content-sized form uses it, not a fixed `dialog` size. A form that can outgrow a short window scrolls its body and keeps its footer and blocking reason in view | Edit target, new map, field pickers, lightmaps |
| `controls::field_column` and `field_row` | Measure labels and units together. Stack the value underneath if it would be narrower than 120 pt. A data view uses `section_column` ([Data views](#data-views)) | Exposure, Play setup |
| `controls::action_group` | Wrap before an item crosses the edge. Use the button methods for commands and `item` for a measured chip, menu or switch. Pass its width without the gap | Key tools, Forge, Game setup, command preview |
| `controls::list_row` and `ListRow` | Give a choice one full-width hit area, its label `row_inset` (the control inset, 8 or 6) in from the fill on every state and on the row's centre line. Use `keep_open` for a picker with a separate Apply step | History, Play setup, Physics, Forge |
| `controls::option_row` | Size a menu or combo option from its text. Keep the full ID and the list row pitch at either density | Rules, Play, models, voices and VR |
| `controls::list_heading_space` | Reserve one row in a scrolling list for a heading with custom paint | Cmd+K sections |
| `controls::card`, `card_filling` and `card_filling_above` | Hold one group of controls that belong together on a panel ([Cards](#cards)) | Pose |
| `controls::dock::column`, `rail` and `corner` | Dock a column on the sidebar surface with its inner hairline, fold it to a 28 pt rail of icons, pin a bar in a corner of a stage ([Docked columns and stage corners](#docked-columns-and-stage-corners)) | Pose |
| `controls::scrub_bar` and `transport` | Scrub through frames or a sound in a 28 pt well; Play, Loop, the readout and the speed before it ([Scrub bar](#scrub-bar)) | Animation, Pose |
| `controls::thumb_row` | A two-line row with a 36 pt picture, a meta line, chips and a trailing command ([Thumb row](#thumb-row)) | the components page |
| `theme::group_header` and `controls::section_tabs` | Separate a group of controls or switch inspector pages | Pose channels, Environment |

`theme::Space` supplies the sizes. Read them through `theme::space()` at
draw time. For a list with thumbnails, give the row, height limit and
clipper the same pitch. Leave the thumbnail column in place while images
load.

| Dimension | Comfortable | Compact |
|---|---:|---:|
| Pane inset, horizontal × vertical | 10 × 8 | 8 × 6 |
| Row pitch and control height | 26 | 22 |
| Horizontal × vertical gap | 6 × 4 | 6 × 2 |
| Section gap | 14 | 8 |
| Horizontal inset for a secondary button | 10 | 8 |

Give each control area one inset. A pane supplies it even when the host
strip has zero padding. Draw the first heading or button directly at the
content origin. Use a flush pane for a nested list that shares those edges.

Picker dialogs open centred in the work area with 16 pt clear on each
side. The 40 pt header holds the 15 pt semibold title and a close button.
Its left edge lines up with the body, which has 16 × 14 pt padding and
uses comfortable controls. A 1 pt border follows the 8 pt corners.

The body scrolls under the header on small screens. Escape and the close
button dismiss the dialog without applying a choice.

Use `controls::dialog_width` to fit inputs and lists before a form's first
layout. Give the field picker and its list clipper the same row pitch.
When a picker opens inside a form, Escape dismisses just the picker.

Unsaved changes and the edit target require an explicit answer. Both
keep Cancel and Escape and omit the title bar close button.

Every unsaved-changes prompt (a tool's own, the pending-edits list, Skulls and
Campaigns' New and Open) puts its buttons in one order: Cancel, Discard,
then the save. Enter alone runs the save, outside a text field, and the
save button carries the focus ring so the key's target shows
(`controls::enter_pressed`, `theme::enter_ring`). Over one row the list's
save names the action ("Save and close").

While a new map builds, the dialog disables Cancel and stays open until the job ends.
Closing the lightmap queue leaves its jobs running.

`ui/controls/actions.rs`, `form.rs`, `list.rs`, `pane.rs` and `page.rs` test
wrapping, label widths, pane edges, row pitch and the data-view layouts. Use `shell.capture` at 1024 × 700 and
at a wider size to check the whole editor, including its layout findings.

### Inspect the native kit

The headless [Studio API](agent-api/agent-api.md) renders the real widgets
with sample values in `ui/controls/catalogue.rs`. Capture both densities
when changing shared controls. The catalogue exercises selection, list
rows, switches, form columns, wrapping commands, disabled actions,
status colours and the data-view kit at 260, 440 and 900 pt, with what it
replaces, without starting a game or changing a document. The kit runs
below the first fold, so capture it tall.

```sh
h2 studio shell.capture '{"components":"comfortable","size":[1000,2400]}'
h2 studio shell.capture '{"components":"compact","size":[1000,2400]}'
```

Check the same controls in a working editor. The catalogue tests the
shared styles. The enclosing editor owns its available width, overflow
and what happens after a command.

## Data views

Every data view (level details, sky, environment, the tag editor and the
rest) is built from one kit, laid out as the transform editor lays out a
placement: a header, folds, one measured label column per section, and
the section's commands under its values. The kit lives in
`ui/controls/page.rs` (header, section, states), `ui/controls/form.rs`
(rows) and `ui/controls/pane.rs` (value bars).

```
wide (900 pt)
◆ ivory_tower_dusk_overcast_sky      ● ivory_tower · This map  3 unsaved  [Save] [Revert]
[sky] scenarios\skies\ivory_tower\ivory_tower_dusk_overcast_sky
──────────────────────────────────────────────────────────────────────────────────────
▾ Identity
  Name         Ivory Tower, dusk
  Size  bytes  1,234,567,890,123
▾ Lighting and fog 3
  Exposure     ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━  0.50 EV
  Fog start  m [ -5.0 ]
               Fog start must be 0 m or more.
               Reset section   Copy values   Paste values

narrow (260 pt)
◆ ivory_tower_dusk_ov…
[sky] scenarios\…\dusk_sky
● ivory_tower · … 3 unsaved
[Save] [Revert]
────────────────────────
▾ Identity
  Name    Ivory Tower, dusk
  Render model used at
  a distance
  A sentence long enough
  to wrap.
```

| Part | Call | How it holds at any width |
|---|---|---|
| Header | `controls::page_header`, `PageHead` | Type glyph and title in the title font, the write chip and commands at the right, the type chip and path under them, then a rule. Where the title would keep less than 160 pt, the chip and commands take a wrapping row under the path. A docked tool whose dock head names it passes no title: its header is the path line, then that row. The title is cut at its end and the path in its middle; both are whole on hover |
| Page column | `controls::page_column` | A page whose data has a readable width (a table of names, the Package page at 760 pt) keeps its header, rows and data in one column that wide at most, from the left, so the commands end where the data ends. A table row is `theme::row_h` high, as its head is |
| Write chip | `PageHead::write`, `WriteChip` | See below |
| Section | `controls::page_section` | The transform editor's fold with a faint count. A long title is cut, count kept, whole on hover. The open state follows the section's id, not its title |
| Label column | `controls::section_column` | The widest label and unit of the section, held to 45 % of the width. A longer label stacks its own value under it instead of pushing every value aside |
| Editable field | `controls::field_row` | Value beside its label, or under it where the value would be narrower than 120 pt |
| Read-only field | `controls::fact_row` | The value wraps in its column. A word, path or number wider than the column breaks after `,` `.` `/` `\` `_` or `-`, so nothing is cut |
| Value bar | `controls::value_row` | The name goes above the bar when it is wider than the column or leaves less than 60 pt of bar. Numbers group their thousands past 9999 (`125,000.0 lx`) |
| Field note | `controls::field_note` | Under the value, from the value column: why a value is invalid in `theme::ERROR`, where it came from in dim |
| Commands | `controls::action_row` | From the value column, wrapping back to it; from the left edge where the value column has no room |
| State | `controls::view_state`, `ViewState` | See below |

### The Sheet row

A data view that shows named values, the tag form first, lays each one out
on one grid (`ui/controls/sheet.rs`, drawn by `fields::Cx::label` and
`Cx::tail`):

```
▌ │ Label ......... ? │ number 96 │ unit                         │ ⋯ 24
▌ │ Label ......... ? │ value: the room up to 280 │ unit         │ ⋯ 24
▌ │ Label ......... ? │ wide: the room up to 560                 │ ⋯ 24
```

| Part | Rule |
|---|---|
| Change bar | 2 pt in the gutter left of the grid's edge, the row's full height: amber for Unsaved (the draft differs from Saved), accent for Edited (a package changes it), amber for a choice value nothing names; none otherwise. `tag.data` answers the same `mark` |
| Label | The section's column, only as wide as its widest label needs with its `?` (`Grid::fitted`): at least 96 pt, at most 200 on a page, 180 on a page under 1100 pt, 132 in a side panel (440 pt or narrower). A longer label is cut at its end, whole on hover; never wrapped beside its control |
| `?` | At the label column's right edge while the row is under the pointer or selected; where the control stands under a wrapped label, at the row's right before the menu, after the label. Hover shows the field's help, storage and range, path, offset and length, its Disc and Saved values and an eye where the preview reads the field; a click pins it |
| Control | One x for every control, after the label column, and three widths (`sheet::Size`, `sheet::width`): a number is 96 pt (`sheet::S`); a run of two or three numbers (bounds, a point) is that many 96 pt boxes 4 apart, on the single numbers' grid; every other value (a choice, a switches well, a name, a colour) takes the room up to 280 (`sheet::VALUE`); a reference, a curve or data the room up to 560 (`sheet::WIDE`). No control runs the page's width. A row with less room beside its label than its class's least (96, 160, 200: `sheet::min_room`) puts its control under the label, and a side panel always puts a wide one there; the label then wraps |
| Unit | 6 pt after the control (`Grid::unit_at`, `sheet::UNIT_GAP`), faint, kept before the row's menu, so each unit reads beside its value. An HDR colour's multiplier sits there |
| `⋯` | The row menu at the right edge, on hover: Copy value, Copy path, copy and paste fields, Reset to saved, Reset to disc, View as (a float run), Show in Bytes. A right-click on the label opens it too |
| Notes | Under the control, from its x: a refused input in the error tone, a reversed range in amber. Each row is one group, so the next row starts under its tallest part at any scale |

A section head is one centre line: the title in the medium font, a
hairline, the faint count and `⋯` (**Copy section**) at the right.

Values in a data view's rows draw quietly (`theme::quiet_fields`,
`Face::Field`): the input fill and no border at rest, the border under
the pointer. A value that cannot change draws read only
([Control states](#control-states)).

### The tag document grid

Every part of a tag document stands on one grid (`ui/tags/grid.rs`, its
constants public for a tab's own content to fit to): six docked bands,
one left edge, one row height, one gap scale, the Sheet row's label and
value rules, and the aside's one width.

```text
 EDGE 12                                                              EDGE 12
A│▣ sound_name  snd!  (● Package: Unsorted ▾)  3 unsaved              ‹ › │ Ask  Tag actions ▾  Save│ HEAD_H 56
 │  sound › weapons › … › sound_name ⎘                                                            │
B│Wave   Tag data   Bytes   Live ●   Changes ● 3                     [Overview|VR poses]        ⟩│ TABS_H 32
C│(the tab's tools: Find a field, filters)                                                       │ TOOLBAR_H 34
D│Sound › Flags                                                                                 ⎘│ PATH_BAR_H 28
E├─ outline 200 ─┬1┬──────────────── form ──────────────────┬1┬──── aside 320 ────┐  one top edge
 │Outline      ⋯ │ │▌Label ..... ? │ value ≤ 280 │ unit │ ⋯ │ │Preview ────────── ⟩│
 │▾ Sound     13 │ │▌Label ..... ? │ value ≤ 280 │      │ ⋯ │ │ well, Links        │
F│Flags · 2 selected       ! 1 problem       ● Live edits   Halo 2 · 4.2 KB · 3 maps                │ STATUS_H 24
```

Folded, the aside is a rail 28 wide (`layout::RAIL`) at the right edge,
a grip from the form, which takes the rest:

```text
├─ outline 200 ─┬1┬──────────────────────── form ──────────────────────────┬1┬28┐
│Outline      ⋯ │ │▌Label ..... ? │ value ≤ 280 │ unit │                 ⋯ │ │ ⟨│  unfold
│▾ Weapon    61 │ │▌Label ..... ? │ value ≤ 280 │      │                 ⋯ │ │ ◉│  preview (a sound: its player)
│               │ │                                                      │ │ ⋔│  Links
│               │ │                                                      │ │ ≡│  History
└───────────────┴─┴──────────────────────────────────────────────────────┴─┴──┘
```

| Measure | Value | Name |
|---|---|---|
| The edge, left and right | 12 | `grid::EDGE` |
| Head, one row of commands | 56 (+34 for a second row under 560 wide) | `HEAD_H`, `HEAD_ROW2_H`, `HEAD_TWO_ROWS_UNDER` |
| Tabs | 32 | `TABS_H` |
| Toolbar | 34 | `TOOLBAR_H` |
| Path bar | 28 | `PATH_BAR_H` |
| Status bar | 24 | `STATUS_H` |
| A grip between panes | a 1 pt line, a 7 pt target | `GRIP`, `GRIP_HIT` |
| Gaps | 8 in a row, 2 between rows, 12 between section cards | `GAP`, `ROW_GAP`, `SECTION_GAP` |
| Aside, folded | 320 (400 wide), rail 28 | `ASIDE`, `RAIL_W` |

| Band | Rule |
|---|---|
| Edge | `grid::EDGE`. The head's kind tile, the first tab's words, the toolbar's first control, the first crumb's text, the outline's text, the field labels and the status bar's first fact stand on it; hover fills hang into the edge left of it, and a field's change bar takes the gutter (`grid::GUTTER`, 8 pt). Every band and pane window takes it as its horizontal padding |
| A, head | `ui/frame/tag_header.rs`. Left, on the title's centre line: the kind tile (32, corner 8), the title, the kind chip (`snd!`; `· Halo 1` for another game's tag), the package chip (`● Package: <name> ▾`, its dot amber while unsaved, green once saved into the package; **Read only** with an eye glyph when nothing can change, the reason on hover) and **3 unsaved**, which opens Changes. Under them, the path cut in its middle (whole on hover) and Copy. Right: Back and Forward (a right-click lists the page's history), a divider, Ask, **Tag actions** and **Save** (64 wide, the primary button while there is something to save). Under 900 wide Ask and Tag actions are icons; under 720 the path drops its middle crumbs and the kind chip drops; under 560 the commands take a second row |
| B, tabs | `ui/frame/tag_tabs.rs`. Underline tabs from the edge, 20 between them, the selected one's words in text colour over a 2 pt accent line: the kind tab, then **Tag data**, **Bytes**, **Live** and **Changes** (`frame::tag_tabs`). Changes carries an amber dot and the unsaved count; Live a green dot while a game takes edits (blue while one is on its way). At the right: the fold of the side panel, the drawer's buttons on a narrow page, and a kind tab's views as a segmented switch (a weapon's **Overview** and **VR poses**) |
| C, toolbar | The tab's own tools: on Tag data Find a field (280 at most), the **Changed** and **Unnamed** chips, **Compare** as a segmented control, hairlines between the groups, open and fold all at the right (`tags::toolbar`) |
| D, path bar | The selected field's crumbs and **Copy path** at the right, or the kind name alone in `FAINT` while nothing is selected. Under 1100 **Jump to** leads it. The last crumb is plain emphasised text, never a tab's underline |
| E, body | Panes with no inset, a 1 pt grip between two (a 7 pt target), each pane's first row on one top edge. The outline 200 (240 on a wide page) only where a tag has two places to go among its sections and lists; the form; the aside 320 (400 on a wide page) |
| Aside | Its head on the top edge: its first part's title (**Preview**, **Sound** for a sound), a hairline and the fold `⟩` at the right (`tags::aside_head`). Folded, a rail of `layout::RAIL` 28 (`tags::aside_rail`): `⟨` at its top, then one icon for each part (the preview or a sound's player, Links, History), a section gap under `⟨`; any of them opens it. Alt+Cmd+0, the fold on the tab row and `tag.view {aside_folded}` fold and open it. The fold is the user's, kept in the layout's file (`[Studio][Frame]`, `frame::aside_ini`) for every tag |
| F, status bar | `ui/tags/status.rs`, `##bench-status`. Left the selected field in words (`Parts 0 › Value`; on the Bytes tab with its offset and size), middle the problems' count, right the live state in a word with its sentence on hover (`tag_header::delivery`; a click opens Live), then the format, the size and the maps holding the tag. Under 720 wide the format and the size drop |
| Rows | `grid::row()`: a control's height at the density drawn, 22 in the field sheet. Sheet rows ([The Sheet row](#the-sheet-row)); section heads are one centre line |

No hint, count or selection stands anywhere the grid does not put one:
a count belongs to its section head or outline node, and a row or node
is selected only when the author selected it.

The page's key words come from one table, `ui/tags/keys.rs`
(`keys::TAG_PAGE`): each command's tooltip says its keys from there
(`keys::tip`), so a menu, a button and the help never disagree.

### The write chip

A page that writes has one write chip in its header, first among its
commands. A tag page says it in its head's package chip ([The tag document
grid](#the-tag-document-grid)), with the same dots and words. It is the only place a view says where an edit goes and
whether it is written: no view draws its own **Saved** or save wording
beside it.

| Chip | Says | When |
|---|---|---|
| `WriteChip::To` with `unsaved > 0` | Amber dot, `package · scope` (a tag page: `Package: <name>`), **3 unsaved** | Changes not yet written |
| `WriteChip::To` with `unsaved == 0` | Faint ring, `package · scope` (a tag page: `Package: <name>`) | The document matches its file |
| `WriteChip::ReadOnly(why)` | Eye glyph, **Read only**; `why` on hover | Nothing here can change. The page turns Save off with the same reason |

`unsaved` comes from comparing the document with its file, never from a
flag that can go stale. The package is named by `patch_store::package_label`: the
local `scratch` package is **Unsorted**. The scope names who the write reaches (**This
map**, **All scenarios**), so two views that write to different places
never show the same chip. A tag page names the package alone: where its
saves apply is the Save receipt's **Applies to** ([tag-editing.md](tag-editing.md#save-and-live)).

### States

A view that is not simply ready says which state it is in and offers the
next valid step. No view is a blank pane or a button greyed without a
reason.

| State | Look |
|---|---|
| `Loading`, `Empty`, `NoMatches`, `NoSource` | In place of the content: glyph, bold title, dim hint and one action, centred. A page with its own mark passes it (`view_state_marked`) so its empty states show the shape of its tab |
| `Failed` | A band above what still shows: red rail and glyph on the soft red fill, the cause and an action |
| `Offline`, `Stale` | The same band in amber |
| `ReadOnly` | The same band in blue |
| Notice | `controls::notice`: the same blue band under a glyph of its own, for something to know rather than something wrong (Home's safe start, recovered text, the install) |

A band's action sits at its right while its text keeps 180 pt, else under
the text.

| Pattern | Rule | Examples |
|---|---|---|
| One empty state a page | Panes that wait on the same missing thing ask once, in the centre or the widest pane; the others are quiet (`State::quiet`) | Playlists, Review, Tags' Set up Tags..., Art bible |
| A pick needs a row | Ask to select only while a row is listed. With no rows the list's state is the page's, and the detail pane says nothing | Game content, Captures, Review |
| An empty rail gives way | An inspector with nothing to show until an item exists gives its rail to the centre, which takes it back when the item does | Campaigns, Captures |
| Title and hint | `what` splits at its first `. ` or `: ` into a bold title and a dim hint that starts with a capital (`states::split_what`). A page that shares its state with others names itself under its own glyph (`states::draw_page`) | Engine pages |
| A sentence wraps | A sentence in a side pane is `controls::note` or a band, never an unwrapped line; the consequence comes first. A status line is cut at its end, never in its middle, with the whole line on hover | Firefight, Siege, the playlist presets, the footer |
| Commands are not reasons | A reason names the controls in the window. Shell commands go whole under **More**, to copy; method names stay in the API's answers | No h2, Preview in game |
| Results under the form | What arrives late (a scan, discovery) goes below the fields, which stay put; a pane that may scroll keeps its scrollbar gutter | Devices |

### What the kit replaces

The catalogue draws each of these beside the kit so the difference is
visible.

| Don't | Do |
|---|---|
| A fixed label width that cuts the label (`row_label` with a constant) | `section_column` and a row that stacks |
| A value cut with an ellipsis | `fact_row`, which wraps |
| **Error** in red with no cause or next step | `view_state` with the cause and an action, or `field_note` under the field |
| A **Saved** word or badge of the view's own | The header's write chip |

## Cards

A card (`ui/controls/card.rs`) is one group of controls that belong
together, raised on its panel, so a panel's groups never run together on
one fill.

```text
┌──────────────────────────────────────────┐
│ ▾ Title  12                  [Act] [Act] │  head band, CARD_HEAD
├──────────────────────────────────────────┤  RULE
│  body, CARD_PAD in                       │  CARD
└──────────────────────────────────────────┘  1 pt LINE_STRONG, radius 8, drop edge
```

| Part | Rule |
|---|---|
| Head band | `CARD_HEAD_H` (30, 26 compact). The title in SemiBold 13, cut with … to the room; a faint count after it (`CardHead::count`); ghost commands anchored right (`CardHead::acts`, the drawer's `Act`), the index of the one pressed returned |
| Fold | `CardHead::fold`: a chevron before the title, and the band left of the commands is one hit area. Folded, the card is its band alone |
| Body | A window of its own inside `CARD_PAD` (12 × 10, 10 × 8 compact), as tall as what it holds; `card_filling` takes the pane's height left, for a body ending in a list that scrolls, and `card_filling_above` the height left but what the cards under it take (Pose's Skeleton above its Face card). On the frame a card as tall as its body first appears, its band and frame are not drawn as its body is laid out and measured, so it never shows as an empty box and its content is never held back a frame |
| Between | `card_gap()` (12). The first card in a pane stands at its top |

## Docked columns and stage corners

A page with a stage between side panels docks them (`ui/controls/dock.rs`).

| Part | Rule |
|---|---|
| Column | `dock::column`: the `SIDEBAR` surface, its body `EDGE` (12) in and scrolling on its own, a 1 pt `LINE` down the edge that faces the stage. While its body is taller than the column, the foot keeps a 28 pt gutter of its own under the body (a hairline across its top), with a down chevron while more is below, so the cue covers no control. The gutter stays while the body overflows, so the body's height holds from frame to frame |
| Rail | `dock::rail`: the column folded to 28 pt, its parts as `icon_tool`s one under another, the one shown selected |
| Corner bar | `dock::corner`: controls pinned 8 pt in from a corner of the stage on the overlay surface with a 1 pt `LINE_STRONG` edge, growing away from the corner as they change; its rectangle comes back so the stage keeps clicks on it off the picture |

## Scrub bar

`controls::scrub_bar` (`ui/controls/scrub.rs`) is a `WELL` 28 pt tall:
frame ticks (every fifth taller, thinned under 4 pt apart) or a waveform
(brighter where played) inside, a range in `SELECT_HOVER`, marks as 1 pt
`ACCENT` lines, and the playhead a 1 pt `TEXT` line with a 9 pt grab.
`controls::transport` puts Play, the Loop switch, the readout and the
speed menu before it on one line, and says which was used
(`TransportHit`).

## Thumb row

`controls::thumb_row` (`ui/controls/list.rs`) is a 44 pt list row: an
optional 36 pt picture (a texture, or a glyph on the well), the title,
a dim meta line with chips after it, and an optional trailing icon
button. Both lines are cut with … to the row.

## Page head

Every page of the strip that draws its own page (Session, Rendering,
Objects, Devices, Imports, Pose, Extract and the tool pages) opens with
one head, `controls::page_head` (`ui/controls/page_head.rs`):

```text
┌ band: control height + 2 × 8 pt ──────────────────────────────────────┐
│ ◆ Title  subtitle                    [Filter|ing]  [Search]  [Action] │ ← centre line
└───────────────────────────────────────────────────────────────────────┘
───────────────────────────────────────────────────────────────────────── rule
  12 converted · 2 failed                                       stat line
```

| Part | Where |
|---|---|
| Band | fixed height (`band_h`: one control and 8 pt above and below), the same on every page |
| Glyph, title | the title face, their line box centred on the band's centre line |
| Subtitle | dim, on the title's baseline; static words only (the character, the map, the device picked) |
| Filter, search, commands | at control height, centred on the line, from the right edge (`Band::filter`, `Band::search`, `Band::acts`) |
| Rule | under the band, then an 8 pt gap before the body |

The head holds only what stays put while the page is open: its title,
subtitle and actions. A count, a share or a state that changes (Imports'
converted counts, Extract's tags and picks, Pose's last result, Devices'
build state) is the body's stat line (`controls::stat_line`) at the top of
the body, so nothing in the head moves when a number does. A filter's
segments carry their words, not their counts.

`controls::page_head::tests::page_heads_centre_every_part_on_one_line`
opens each of these pages and holds every part's centre and both
baselines to the line within 0.5 pt, and the band's line at the same
height on every page.

## Drawer panels

The five drawer panels (Console, Problems, Jobs, Game sync, Review)
share one shape, built from `ui/controls/drawer.rs`. The Imports page and
the Outliner's tree use the same head and rows ([frame.md](frame.md#the-outliner)). A panel
draws a head, then a body of rows under section heads, or its one empty
state.

```text
⚠ Problems (3)  3 errors          [All 4|Checks 1|UI 3|HUD 0]          Notes ◯  [↻ Check]
──────────────────────────────────────────────────────────────────────────────────────────
 Checks 1 ─────────────────────────────────────────────────────────────────────────────
▌⚠  Image missing                                                        UI · screen/0
 ▸ ⚠  Bitmap too large                                       Checks · 4 occurrences
    ✦  stage · Sun › Intensity: 1 → 2.5      spillway only · live   [Maps…] [Revert] [◯]
```

| Part | Call | Rule |
|---|---|---|
| Mark | `drawer::mark` | The panel's glyph, count and the count's tone. The footer tab and the head both read it, so they never disagree |
| Head | `drawer::head` | The mark's glyph in the accent, the title in Medium, the count in the footer's pill. Then, in reading order, the summary, the filter, a search; the commands end at the right edge. A part that does not fit starts a line of its own. `Head::end` rules the head off across the pane |
| Summary | `Head::summary` | Passive counts, dot separated, each in its tone (`3 errors · 1 warning`) |
| Filter | `Head::filter` | One well of text segments, the current one raised, each with its row count. Segments that do not fit become a menu (**Source: UI 3 ▾**). Segment ids are `{id}-{i}` |
| Commands | `Head::actions`, `Act` | Buttons, switches and passive notes at the right edge. One primary at most |
| Section | `drawer::section`, `section_note` | A row-high head inside the body: the title in Medium dim, the faint count, a hairline. A note at the hairline's right end says what the rows reach together (`1 map · 2 skipped`), never the count again |
| Row | `drawer::Row` | `row_h` high, square, the control inset. A glyph in its tone, the title (cut, whole on hover), a faint detail at the right. A detail that is a name cuts with `Row::meta_fit(theme::fit_key)` so its distinctive end shows; a filter's words are marked in the title (`Row::marks`). Hover fill under the pointer; selected is the select fill with a 2 pt accent rule at the left. A row that folds others has a chevron in a glyph column of its own; the rows it folds are indented one glyph column, so their glyphs and titles line up under its own (`Row::note` puts a faint word, a count or a mark, after a title). A running job's row fills a 2 pt bar along its foot to its share, or sweeps it with no share ([activity.md](activity.md)) |
| Row controls | `Row::trailing`, `RowHit::trailing`, `RowHit::end` | A row's own controls (a switch, **Revert**, **Review**) sit at its right in room the row leaves; the row's hover covers them |
| Empty | `drawer::empty` | One state for the panel, centred in the body: glyph, bold title, a dim hint naming the next step and at most one button |

| Pattern | Rule | Examples |
|---|---|---|
| Two panes side by side | Both heads share a height, so their rules line up. A pane that shows one of several views heads them as its title (`drawer::head_tabs`): the glyph, then the views, the current one Medium with the accent underline, its first word where a title starts | Console's Log and Terminal |
| A list and its item | The list's rows on the left and the item beside them where the item is a glance, a hairline between (`drawer::beside`) so the list's scrollbar stands against it. A full page gives the list a column of its own (a third of the page, 300 to 480 pt) and the item the rest, the list's first row standing for the whole (the game's sources) while no item is picked | Review and Jobs; Devices and Imports |
| One Copy | A log has one Copy button at the head's right: **Copy 3 lines** while lines are picked, else **Copy all**. Its right edge stays put as its words change. A click on the one row picked, or Escape, lets the pick go | Log, a job's output |
| Rows touch | Log rows have no gap between them, so a picked run is one band. A log's time is meta: the text's face, faint, right-aligned | Log, a job's output |
| Words, not ids | A row names its thing as a person would: a patch by its tag, the field's label path and the change, its id in the tooltip. The row's meta (where it applies, a map's code) sits in the faint slot at its right, by its controls | the Changes page, Imports |
| A blank terminal | While its program has printed nothing, the pane shows the terminal glyph, its name and what to do; an unfocused cursor stays a hollow box | Console's Terminal |

The footer's tab for an open panel has the accent glyph, the Medium label
and the accent underline; its count is the head's pill. Code:
`ui/frame/footer.rs`, `ui/problems.rs`, `ui/review.rs`, `ui/console.rs`,
`ui/console/jobs.rs`, `ui/console/log.rs`, `ui/patches.rs`,
`ui/play.rs` (`patches_window`), `ui/imports_page.rs`, `ui.rs`
(`log_window`).

## Toolbar controls

| Element | Treatment |
|---|---|
| Frame | Solid fills. Panes and full-width rows are square; controls round at 5, cards and popups at 8. Bars `#10141A`, sidebars `#161B23`, the canvas `#1D232D`, cards `#272F3B`, wells `#0D1015`, popups `#2B3442`, raised buttons `#303A49`, internal rules `#384354` ([surfaces](frame-content.md#surfaces-and-controls)) |
| Text | Values `#E8EDF4`, ordinary labels `#AAB4C3`, units and counts `#8E9BAE`, which keeps 4.5:1 on every surface but popups and raised buttons, where they are `#AAB4C3`. Give the primary verb Medium weight |
| Interaction | Bare commands at rest. Hover and press are the surface's (`#262E3A`, `#212833` on the canvas). A persistent tool or view uses `#2E2D55`, then `#38366A` on hover and `#272649` while pressed. See [Control states](#control-states) |
| Accent | `#9B8AFF` on the active document, the selected tree row’s 2 pt leading rule, keyboard focus and the selected footer icon |
| Documents | The active document uses Medium type and an accent underline. Hover adds neutral fill. Keep the type glyph and show **All scenarios** in amber for shared edits. The tag header carries the destination. **+n** lists tabs that do not fit |
| Scenario tools | Keep one rail of icons at the outer edge of the tool panel: Outliner, Environment, Geometry, Playtests and Simulations, Scripts, Cinematics. A tool is the scenario's own; a tag type never gets a tool (its tags open in the one editor). Use a quiet 32 point glyph that takes its type colour on hover or selection with the tool's name as its tooltip, and name the tool shown in the panel's head. Mark the tool shown with a 2 pt accent bar at the icon's left edge. The viewport is the editor: the panel is narrow, drags wider and folds to the rail |
| Pages | **Home** stays pinned first, followed by **World**, **Scripts** and **Cinematics** while a level is open, with the link pages open (VR, Session, Rendering, Objects, Devices, Captures, Packages, Strings, Fonts). Collapse inactive words to icons before cutting the active document name. Each destination has its own silhouette, the same in the strip, the menu that opens it, the page's header and its empty states (`theme::type_glyph::address`, `fonts_page`, `strings_page`, `tags_home`, `app::commands::catalogue`, `controls::view_state_marked`): a clapperboard for Cinematics, a play triangle for Playtest. An icon alone keeps its word as its tooltip and its control's hidden name |
| Navigation | Selected lenses, drawer tabs and inspector section tabs (`controls::section_tabs`) use the same 2 pt accent underline and Medium label as documents, the underline whole above the hairline. The Scenario home has one rail of tools; no tab row stands in its panel. A menu ends in a stroked ▾, a picker in … |
| Chat | One conversation, the Console's **Chat** tab: a Rush session on the user's own account ([studio-chat.md](studio-chat.md)). No second chat panel, model picker or key field; a missing sign-in is one card whose buttons run Rush's sign-in |
| Settings | A checkbox shows a tick. A switch moves its thumb; its label sits 5 pt after the track and the switch keeps 8 pt clear after the label, so a label never reads as the next control's (`controls::switch`). In a toolbar a setting is a toggle button with its word inside, lit while on (`controls::toggle_button`), not a switch between two words. Disabled controls retain their place and expose the reason when available |
| Viewport | Title on the left. Camera, View and More are rich menus ([Menus](#menus)): Camera groups framing, fly speed and mode; View the shading, presets, settings and every layer; More the tools that did not fit, by group. Add placement is a tile menu |

## Picture framing

A fixed-size picture (the UI Screens and HUD previews, 640 by 480) is framed the same way in every editor (`ui::controls::framing`):

| Part | Rule |
|---|---|
| **Fit \| 100%** | Fit shows the whole picture, aspect kept, as large as the room under the toolbar allows. 100% draws a picture pixel to a point. Editors open in Fit |
| **Zoom** bar | Beside the segments. Its number is the scale shown (`75%`); a drag sets a pixel scale from 25% to 300% |
| Placement | Centred on each axis where the picture is smaller than its room. Larger, it scrolls in a pane of its own under the toolbar, which stays in view |
| Toolbar | Wraps before a control that would cross the pane's edge (`action_group`); no control is cut |

## Type glyphs

Use the same glyph in the tag tree, path, inspector header and document tabs. Paint the glyph alone. Each common type has a distinct silhouette, and the type name or FourCC remains available when hues are hard to distinguish.

Placement glyphs use their marker family’s colour from `crates/formats/game-markers/src/look.rs`.

| Kind | Glyph shape | sRGB |
|---|---|---|
| Biped, character | People | `#D55E00` |
| Scenario, structure BSP | Folded map | `#009E73` |
| Model, render model | Package | `#56B4E9` |
| Weapon | Crossed swords | `#E69F00` |
| Vehicle | Car | `#0072B2` |
| Scenery | Mountain | `#DBDBDB` |
| Sky, fog, weather | Stars | `#56B4E9` |
| Shader | Stacked layers | `#009E73` |
| Bitmap | Picture | `#F0E442` |
| Sound, sound scenery, dialogue | Speaker | `#CC79A7` |
| Crate | Box | `#DBDBDB` |
| Equipment / item collection / projectile | Shield / tray / crosshair | `#E69F00` |
| Device, machine, control | Cog | `#009E73` |
| Collision, physics | Focus brackets | `#CC79A7` |
| Animation | Four arrows | `#E69F00` |
| Cinematics | Play | `#56B4E9` |
| Game types (the bar's menu, Home) | Flag | `#E69F00` |
| Light, lightmap | Eye | `#F0E442` |
| Effect / decal | Bolt / palette | `#D55E00` / `#CC79A7` |
| HUD, UI, globals | Sliders | `#56B4E9` |
| Strings / unclassified tag | Scroll / file | `#DBDBDB` / `#B8B8B8` |
| Player start / objective flag | People / flag | `#56B4E9` |
| Netgame equipment / starting equipment | Bolt / knife | `#E69F00` |

## Inspector

| Row | Layout |
|---|---|
| Level | The Scenario tab names the level and the tool tab names the tool. In **Outliner**, keep the hierarchy visible: the level is a card of a thumbnail, its name, one summary line and two lines of description, with the map's facts under Level details ([editor-scenario.md](editor-scenario.md#the-level-card)). The footer holds Console, Problems, Jobs, Game sync and Review |
| Hierarchy | Give each kind a coloured glyph and count. Align Name, Type and Team in the expanded list. For an unnamed placement, dim the type or palette name in the Name column and append its index in caption text. Bound the list height so selected properties stay close. The tree is one scroll region: a block's table does not scroll on its own. A selection made elsewhere opens its block and scrolls into view once. Properties scroll in their own pane under a pinned heading |
| Identity | The title and its detail line (kind, block and index: `Netgame flags #0`) wrap; the tools move under a title too long to share their row. Other surfaces name a placement with the same title (`app::props::title`) |
| Scenario tags | One scroll region of drawer kit rows: no list inside it scrolls on its own. With nothing narrowing it, lead with **Recent**, **Edited** and **This level**, then fold every other type under **All types**. A group header carries its chevron, type glyph, name, faint count and total size; its rows are in by one glyph column, names bright, sizes faint in the total's column, one mark in its tone. Keep filter chips on one line with a searchable **+N** picker. A picked tag is edited under the list, beside the World, never on another page. Narrow columns keep scope on the hover card so the name stays readable |
| Scalar | Align label, unit and value across rows. The label carries the schema help as its tooltip; the unit (**wu**, **deg**) shows once, faint, at the label column's end. A dim label is the map's value; an edited one is bright with an accent square that puts the map's value back. A selection that differs reads **Mixed**. See [Properties](editor-scenario.md#properties) |
| Transform | Position and rotation each have three inline fields. Axis letters identify each component alongside its colour. Keep units outside editable numbers. A facing has a dial beside its number |
| Reference | Show the type glyph and path. The path opens the picker. **Open** follows the target and **Clear** removes the reference. Keep read-only navigation available. Every reference row keeps the trailing menu's slot, so Open and Clear hold their columns whether set, cleared or off. A reserved zero reads `Unused (0)`, shown only, with no Clear; a tag the map lacks is a red well with its kind, id and **Copy** |
| Tag fields | A tag element's fields are Sheet rows in the side-panel form ([The Sheet row](#the-sheet-row)): a 132 pt label column, S and M controls beside it while they fit, L controls under it |
| Links | A name repeated in a list is shortened before its distinguishing note (the field). Identical links are one row with ×N. A group's total shows once, on its chip |
| Block | A filled header names the list and counts its elements. Its commands sit at the header's right end in one order on every list: **Add**, **Duplicate**, **Delete**, **↑**, **↓** as icon squares, then **…** for the rest (insert, clipboard, move to an index). Two to eight elements are tabs; longer lists step and list. An open element has a leading rail and a line naming the nested selection and where a list change is kept. A list opens as its kind was last left |
| Tree state | Neutral label tints distinguish writable and read-only tags. Mark changed tags in text as well. The selected row retains its blue rule |
| Colour | Type colours belong to glyphs. Axes and meters can use data colours. Labels, field wells and block outlines stay neutral |

## Visual tools

Every tool and editor page is built from the controls below
(`ui/controls/visual.rs`, re-exported from `ui::controls`; the painting in
`theme.rs` and `theme/tool_glyph.rs`).

### Rule 1: no number boxes

| Rule | Meaning |
|---|---|
| 1. A value is set by direct manipulation | Drag the thing itself in the viewport (a face to extrude it, an edge to bevel it, the sun on its ball), or a visual control (a bar's fill, a dial, a swatch, the sky bar), or pick a preset tile |
| No number input box | No `input_float`, `input_int` or labelled slider as a page's control |
| No `label: 0.500` readout | A number is a hint: faint, under the pointer or while dragging |
| Typing is secondary | A double-click on the control types an exact value in place. There is no separate field for it |
| No row for a value that is not there | A control with no value is not drawn. A section with none shows one quiet line, or waits |
| A colour is one swatch | A red, green and blue triple is never three rows |

**Exception: the Tag data page.** A tag's raw **Tag data** view keeps its
dense rows of name and typed value with number boxes, as Guerilla and
Bonobo lay tags out. Rule 1 covers every other page. Its rows are Sheet
rows ([The Sheet row](#the-sheet-row)): a label column as wide as the section needs with `?`,
every value at one width (the room up to 280 pt), the unit in its own
column after it and the row menu at the right edge, so every control
starts at one x on any page; an empty list is one quiet line, and three or more
fold behind **Show empty (n)**; an open list has a strip of element
chips whose menu inserts, copies, pastes, moves and deletes
([editor-tags.md](editor-tags.md), "The form").

### The controls

| Value or choice | Control | `ui::controls` |
|---|---|---|
| A command | Icon in a grouped toolbar; its name and key are its tooltip: `Extrude (E)` | `icon_toolbar`, `icon_tool`, `ToolItem` |
| A mode (vertex, edge, face) | Icons in one well, the current one raised | `icon_modes`, `icon_segmented` |
| A page's sections | Icon tabs; each shows its name when the row has room for all of them, else the current one only (the others carry theirs as a tooltip), with the accent underline | `icon_tabs` |
| A boolean | Icon toggle, or a switch where it needs its words | `icon_toggle`, `switch` |
| A small enum | Text segments, or tiles where the choice has a look. Segments that do not fit their width become one labelled menu (**Speed: 24 min ▾**) | `theme::segmented`, `controls::choice`, `thumbnail_grid` |
| A length, strength or ratio | A bar: the fill is the value, the short label sits inside, the number in the text colour in its own well at the right, which the fill never runs under. A native slider carries no text on its thumb either: `theme::slider_f32` puts its value in the same well | `value_bar`, `count_bar` |
| An angle | A dial: a compass for a heading, a knob over 270 degrees otherwise | `dial` |
| A direction | A ball seen from above: zenith in the middle, horizon on the rim | `direction_ball` |
| A range | One bar, two handles | `range_bar` |
| A curve | A mini graph; dragging along it scrubs | `mini_curve` |
| A colour | A swatch that opens its picker | `swatch` |
| A time of day | The day's sky as a bar with the sun on its arc | `sky_bar` |
| A choice that changes the look | Tiles that show it (sky, time, clouds, falloff) | `thumbnail_grid`, `sky_thumb` |
| The last operation's options | A card by the viewport, shown only while there is one | `last_op`, `last_op_head` |
| One of many like things (a BSP's clusters) | A grid of cells: its short name over a 4 pt bar of its size against the biggest, a caption over the grid naming what the bars measure, the cells spread evenly over their rows so none is stranded alone. Click goes there, hover shows it in the World | `size_cell`, `size_share` |
| A kind or state | A filled badge: glyph and one word, for a selection or an exceptional state | `mark_badge` |
| A passive count or fact (`39 built-in`) | An outlined badge in the dim ink, no fill, so it never outweighs a control beside it; a row of them wraps each whole | `count_badge` |
| A type or source in a header | An outlined caption chip, as the write chip is outlined. On a line of controls it centres on their text line | `theme::badge` |

```
 icon_modes   icon_toolbar (groups, hairline between)      mark_badge
 [• | / | ▣]  (↥)(◰)(◣)(┃)(▦) │ (→←)(⊙)(▨)(⧉) │ (🗑)(⌫)     [👁 Visual]

 value_bar               dial        direction_ball   sky_bar
 [Width ▓▓▓▓▓░░░░ 0.25]   ( ◜◝ )       (  ·☀  )        [night ╱ dawn ☀ noon ╲ dusk night]
        ^ number only      Sharp        drag the         drag the sun along the day
          on hover/drag                 light round
```

| Property | Value |
|---|---|
| Icon | 16 pt in a `control_h` square. Lucide where the cut has the shape; a drawn `ToolGlyph` where it has not (mesh, sky, weather). One glyph, one meaning |
| Bar | `control_h` high, 120 to 220 wide, never the pane's width. Label 6 pt in from the left; the number right, faint, only on hover or drag |
| Fill | `#3E3E3E`, `#4A4A4A` under the pointer, the accent at 42 % while dragged, with a 2 pt handle at the value |
| Dial | 40 pt face, caption under it, the number in its middle on hover or drag |
| Density | Labels one or two words. Sections are icon tabs, not a scrolling form. Options show after or while a tool is used, never before |
| Tooltip | One line, 90 characters at most: the name, then the key in brackets |

### Custom editors

A custom editor (mesh tools, Environment, sound, music, lipsync,
cinematics, fonts, effects, encounters, model setup, main menu, HUD) is
designed for its subject. A lane's report carries the page's ASCII mockup
and the page matches it.

| Bar | Meaning |
|---|---|
| The subject is the centre | Geometry, a sky, a waveform, a face, a timeline, a glyph, an effect graph takes the middle of the page and is edited directly |
| Controls sit round it | Compact, grouped and iconic: a rail or strip of tools, the options in a card by the subject |
| A deliberate layout | One mockup a page, kept in the page's doc. No form that scrolls |
| Polish | Hover and press states on everything, even spacing and alignment, visible feedback while dragging |
| An empty state | With nothing to edit the page shows what to do, and the one action that starts it |
| Number boxes | None. Only the raw Tag data page has them |

### Geometry kinds

Wherever geometry is hovered, selected or edited it shows which kind it
is (`app/geometry_kind.rs`, colours in `theme::geo`): on the selection's
outline, the viewport's hover label, the badge on the selection chip and
in the mode toolbar, and the agent API's `geometry` field.

| Kind | `geometry` | Badge | Glyph | Outline |
|---|---|---|---|---|
| Visual: what is drawn | `render` | **Visual** | Eye | `#FF991A` |
| Collision: what is touched | `collision` | **Collision** | Focus brackets | `#CC79A7` |
| Visual whose edit also rebuilds collision | `both` | **Visual + collision** | Layers | `#FF991A` with a `#CC79A7` line round it |

The last-operation card says **Also rebuilds collision** when the edit
touches both. The collision view (visual alone, collision over it,
collision alone) is an icon switch beside the badge
([bsp-editing.md](bsp-editing.md#visual-or-collision)).

## Editor words

Studio is a map editor. The engine it runs for the World is **the live
view**, never a game, a test or a launch it was not asked for. Code:
`play::preparing`, `Play::link_view`, `PlayUi::preview_header`,
`PlayUi::world_note`, `App::panel_state` (`Panel::Game`).

| Moment | What Studio shows |
|---|---|
| A level opening, the live view starting | The footer's activity element shows `Opening <level> · <stage>` with a bar that fills by the stages read, and **Cancel**, after 750 ms of reading ([activity.md](activity.md)). The work area stays clear. Once the read finishes the World shows `Preparing the live view of <level>…` until the first frame ([loading.md](loading.md), "The World while a level loads"). The bar's link and the Game panel keep the same quiet line. No loading screen, percentage number or engine map name (`mainmenu`) |
| Play booting | The same quiet line; no loading screen. Stop returns the preview at once and the game stays loaded, paused |
| It failed | A centred explanation with **Restart** in the empty World; the bar's link reads `Live view couldn't start` with why. With no `h2` binary found (`launch::NO_H2`) the one action is **Locate h2…** instead of **Restart** |
| A Halo 1 map read from its disc | A card names the map, read only, and the way to a live view: **Open imported level**, **Import Halo 1** or **Show Imports** ([frame-world.md](frame-world.md#a-halo-1-map-read-from-its-source)); never **Enable Live World**, which cannot start on it |
| Someone else's engine | Found but not paired, and said so: `Engine found · unpaired`, `Engine on <map> · unpaired`, `N engines found · unpaired` |
| The live view on another level | `Live view of <map>` with **Open in ick** |
| Off | The session menu reads `No live view`. The empty canvas offers **Enable Live World** when automatic startup is off |
| An engine build that lacks calls | One quiet line under the session menu's rows (`play::notes::missing_line`), e.g. `This engine build can't take live edits: moves, deletes and respawns stay in Studio until you rebuild it`. The features it lacks are named in plain words in its tooltip; method names live only in the agent API (`link.unavailable`) |
| The engine did not answer | One line, `The engine didn't answer`, with **Retry**. Repeated timeouts stay one line; no method name, code or duration |
| Rows and lines | A row whose reason is a missing capability is hidden, not greyed; a greyed row keeps a short plain reason. The menu's lines are one per kind, the newest wins (`play::notes::Notes`) |
| Engine detail | Socket paths, the command line, the engine's log path, its exit code and "linked to the engine at …" go to the Log (`App::log_debug`), not the status line, a pill or a chip |

| The word | Say | Keep **map** for |
|---|---|---|
| What is open in the editor | **World** for the workspace and **Scenario** for the content being edited, as in **Scenario tags** and **New scenario tag…** | The `.map` cache file, a map source, the Maps page and the selected level |

The agent API keeps its method and param names (`map.*`, `map`, `maps`).

The verbs the owner chose keep their names: **Walk here**, **Launch**,
**Stop** and **Stop preview** are the owner's own starts.

## Geometry

| Element | Logical points |
|---|---|
| Type | Inter 13, captions 12. Bundled Lucide outlines for type glyphs and commands |
| Controls | 26 high, 8 horizontal padding. Compact data controls 22 high, 6 horizontal padding |
| Rows | Global bar 32 high, 10 at each end. Viewport rail 34 high, 8 at each end |
| Spacing | 6 between ordinary controls, 2 between segments. Group divider 1 × 16 with 6 on each side |
| Focus | A 1 pt inset accent outline follows the control’s radius |
| Baseline | Plain text beside a control sits on the control's text line: a painted control up to 28 pt high gives its line the baseline a framed widget gives (`theme::press_box`), and a row that starts with plain text calls `align_text_to_frame_padding`. A link beside a heading is centred on the heading's line |
| Radius | Controls, tabs, chips, wells and the focus ring 4; checkboxes 3; popups, menus, combo lists and tooltips 6; scrollbars 5. Panes and full-width list rows square |
| Floating surfaces | Popups, menus, context menus, combo lists and tooltips: padding 10 × 8 in every window, a 1 pt border and a 6 pt soft shadow below |

## Menus

Every menu draws one row, `theme::menu_row`: the bar dropdowns and
viewport popovers as rich menus (`ui/controls.rs` `rich_menu`,
`rich_rows`, `rich_row`), and every other menu item, a right-click menu's
or a ⋯ menu's, as a `theme::MenuEntry` (or `theme::menu_item`). A row is
44 pt tall (30 without an explainer) and reads left to right:

```text
+--------------------------------------------------------------+
| GROUP LABEL                                                  |
| [icon]  Title                                   Cmd+D  [✓]   |
|         One line saying what it does                         |
| [icon]  Setting                                     (o  )    |
|         What it changes                                      |
| [icon]  Option                                  Value ▾      |
+--------------------------------------------------------------+
```

| Part | Rule |
|---|---|
| Icon | 16 pt in a 28 pt column, dim at rest; a type glyph keeps its type's ink |
| Title and explainer | the title in text ink, one caption line under it in dim ink. A row that cannot be used fades its icon and title and says why in place of its explainer, in unfaded `#A0A0A0`. A cut title or explainer has the whole text as its tooltip |
| Right side | the key chord in dim ink at the text size, from the shortcut table (`app::shortcuts::text`, so it cannot drift) and in the Mac's glyphs, `⇧⌘T` (`theme::key_glyphs`); a submenu's chevron; a check for a toggle; a switch for a setting (picking it flips the setting and the menu stays open); a value with ▾ for a row that opens a list of its own over the menu |
| Current | the place or choice in effect has the selected fill and a 2 pt accent rule at its left |
| Danger | a destructive command (Delete, Remove, Clear, Discard) draws its icon and title in the error ink (`MenuEntry::danger`) |
| Off | greyed, with its reason as the tooltip ([Control states](#control-states)) |
| Groups | small caps faint labels (`theme::menu_group`) and 1 pt rules (`theme::menu_rule`) |
| Width | as wide as its widest title and explainer, 240 pt at least and 420 pt at most with the popup padding |
| Tiles | a short set of things to add is a tile menu (`rich_tiles`, `theme::menu_tile`): 104 × 76 pt tiles, three to a line, the type glyph at 24 pt in its ink over the name; the explainer is the tooltip. **Add placement** is one |

Controls that are not commands (the fly speed bar, Camera's mode
segments, the snap and nudge steps) sit under a group label of the same
menu, aligned with the rows' titles.

Maps, Modes and Assets use the same command ribbon
(`ui/controls/ribbon.rs`): each group a 300 pt column of rich rows under
its heading, with a distinct icon tint. A group with no name has no
heading; the three ribbons are one such list each, as the owner laid
them out. The groups and rows come from the command catalogue (`app/commands/catalogue.rs`, [frame.md](frame.md#menus)),
which also gives their order in `shell.menus`.

A row explains the command or why it is off. The ribbon marks the current page. An
explanation is at most 44 characters, the column's room (the catalogue's
test holds it). When width runs short, the columns wrap as units.

### Popups open beside their button

A popup a button opens (a ▾ menu or dropdown, a filter menu, **Tag
actions**, a ⋯ row menu, a picker's list, a toolbar ▾ button, a top bar
menu) never covers that button. Dear ImGui opens a popup at the mouse;
Studio places it against the button instead
(`ui/controls/popup_anchor.rs`, `place`):

```text
  [ Filter ▾ ]                       [ More ▾ ]     left half: left edges level
  +-----------------+       +------------------+    right half or near the
  | Changed only    |       | ...              |    right edge: right edges
  +-----------------+       +------------------+    level; 2 pt gap below
```

| Case | Rule |
|---|---|
| Room below | under the button, 2 pt gap (`POPUP_GAP`) |
| No room below | above it, its bottom edge 2 pt over the button, held as it grows or shrinks |
| Room on neither side | the side with more room; the popup is capped to it and scrolls |
| Across | left edges level; right edges level when the button's centre is in the viewport's right half or a left-aligned popup would cross its right edge |
| Edges | kept 4 pt inside the viewport's work area |
| Width | never narrower than the button; a caller's own size bounds still hold |

`controls::menu`, `drop_menu`, `field_menu`, `ribbon` and the pane menus
do this for every menu they draw. A site with its own popup opens it with
`controls::open_popup_below` (which keeps the last item as the anchor)
and begins it with `controls::begin_popup_below` (or calls
`popup_anchor::place_next_popup` before a Begin of its own). A button drawn
on a draw list with its own hit test opens with
`controls::open_popup_from` and its rectangle. A helper that draws
layout items after its button wraps them in
`popup_anchor::keep_last_item`, so the button stays the anchor.

The bar's game link pill opens its menu under it with right edges level
(`controls::next_popup_under_right`), and the Maps and VR scene pickers
open under the Maps ribbon's button (`chain_row::popup_at`). A page can
open the pill's menu with a state's button (`Fix::PairGame`).

A right-click menu opens beside the item it belongs to, by the same
rule (`controls::context_menu`): a tab's under the tab, a row's under the
row. These stay at the mouse: a right click on empty space, the viewport's
key menus (Add, the pie, Tool), and lists a menu's row opens (More's
tool lists, View's grid steps, a package's Rename…), which open where
that row was. Modals are centred ([Views are anchored](#views-are-anchored)); a tool is a page ([A tool is a tab](#a-tool-is-a-tab-a-modal-only-asks)).

### A tool is a tab; a modal only asks

A tool or an editor (Make, the image editor, the model editor, History,
Clouds, the keyboard shortcuts, New picture, Generate lightmaps) opens as one page of the strip, with the
page layout: its [page head](#page-head), then its controls and body. Opening it again
brings the same tab forward; its state is kept while another tab is in
front. Nothing that is a place to work opens as a window over the frame
([frame.md](frame.md#tool-pages)).

A modal only asks, and blocks until answered:

| Stays a modal | Examples |
|---|---|
| Save, Discard or Cancel | unsaved edits on close or open, Quit |
| A destructive confirm | Revert, Reset, Overwrite, Replace, Restore |
| A one-field prompt | Rename, Save to scenario, New game type script |
| A pick from a short list | a tag, a colour, a bitmap, a built-in variant |
| The OS file picker | Open, Import, Export |

A new tool gets a `LinkPage` and its `tool:<key>` address, never a
window; a new modal goes through `controls::dialog` or `auto_dialog`.

### Views are anchored

Nothing in Studio drifts. Every window is one of four kinds, each held to
a place it is re-placed at every frame:

| Kind | Held to | How |
|---|---|---|
| Pane, and a tool's page | a region of the frame's docking layout; a tool is a page of the strip ([A tool is a tab](#a-tool-is-a-tab-a-modal-only-asks)) | `frame::pinned`, `frame::pane` (`PANE` flags) |
| Overlay (toolbar, chip, tool panel, peek card, completion list) | a named corner or edge of its host rect, a fixed offset in | `controls::anchored_window(ui, name, host, Anchor::TopRight, offset, flags)` |
| Modal (it asks) | the main window's centre | `controls::dialog`, `auto_dialog`, `theme::dialog_surface` |
| Toast | the bottom-right corner, one stack | `controls::toast_window` |

Tooltips and popups follow [Popups open beside their button](#popups-open-beside-their-button).

```
host rect
┌──────────────────────────────────────┐
│TopLeft           Top         TopRight│
│                                      │
│Left             Centre          Right│
│                                      │
│BottomLeft       Bottom    BottomRight│
└──────────────────────────────────────┘
```

The offset points inward from the anchor. The pivot is the anchor's
fraction (0, 0.5 or 1 on each axis), so a window grows away from its
anchor: anchored right grows left, anchored bottom grows up.

`ui/controls/anchored.rs` holds the helpers. `Host` is the rect a window
hangs off (`Host::main` for the main window's work area, `Host::rect`,
`Host::point` for a caret or a field). `anchored_window` sets the next
window's position every frame with the anchor's fraction as its pivot,
and adds `ANCHORED` (`NO_MOVE | NO_SAVED_SETTINGS | NO_DOCKING |
NO_COLLAPSE`); the caller chains size, `opened` and `build`, never
`.position` or `.flags`. Modals (`dialog_surface`) re-centre every frame
and take `NO_MOVE`.

The layout file can't bring an old place back: `lib.rs::context` drops its
`[Window]` sections on load (`anchored::without_window_places`).

Left movable, and why (`MOVABLE` in `anchored.rs`):

- `crates/apps/studio/src/web/shell.rs`: the browser build's panels dock into its own dock space,
  which is their region; a user may float or redock them.
- `headless/`: the test harness's own test windows.

The checks, in `anchored.rs`'s tests:

- `anchored_views_leave_no_free_window` scans `src/` and fails on any
  `ui.window(` outside a test module that is not wrapped by `pinned(` or
  `pane(` and not in `MOVABLE`, and on a `MOVABLE` entry with nothing
  left to allow.
- `anchored_views_keep_their_offsets_as_the_window_resizes` and
  `anchored_views_hold_in_studios_frame_as_it_resizes` resize the headless
  window between frames and check every anchored window keeps its offset.

### Menu bars

The menus of the global bar (Maps, Modes, Assets, Live, the Package menu
named for the write target, and the status pill) and of the World toolbar
(More, Camera, View and the others beside them) act as one menu bar, as on
macOS. A bar's drawing holds a `controls::Bar` (`ui/controls/menu_bar.rs`);
every `menu`, `drop_menu` and `status_menu` drawn meanwhile is a member.

| Input | Result |
|---|---|
| Pointer over a member while a sibling is open | The member opens and the sibling closes; no click |
| Pointer over a member while none is open | The member takes its hover look and shows a one-line tooltip of what it holds (at most 90 characters, no full stop) |
| Left or Right with a member open | The neighbour opens, wrapping at the ends; not while a text field has the keyboard |

Menus outside a bar (inspector values, a panel's own dropdowns) are not
members and keep click to open.

## Home

Home is the one page drawn to be looked at before it is worked in
(`theme/welcome.rs`, [home.md](home.md#home)). It keeps the frame's
surfaces and type and adds a picture, a poster and a tile; it never shows
a lone glyph in place of a picture.

| Part | Rule | Tokens |
|---|---|---|
| Column | The work area less 24 pt each side, at most 1400 pt, centred; 28 pt between blocks | `HOME_MARGIN`, `HOME_MAX_W`, `HOME_GAP` |
| Masthead | Set ick in SemiBold 36 beside a hairline and the kit name in tracked capitals. Omit the kit name if it would wrap. Show the small portrait here whenever the banner has other artwork | `BRAND_H`, `TRACKING` |
| Hero | Square, full width. The level's picture full bleed (`welcome::cover`), darkened and softened (`welcome::backdrop`), under a scrim dark at the words' side, framed again at the right from 720 pt. Without a level picture, use the portrait from 640 pt and a poster below that. A 3 pt rail and the eyebrow in the banner accent, the name in SemiBold 34, at most two lines each of name and description, the words at most 560 pt wide. One primary action | `HERO_*` |
| Card | Whole rows only, at most two, with **More levels…** in the heading for the rest. A raised card with a 16:9 picture on top (at rest a step darker, whole under the pointer), its name in Medium and its line in caption. A caption pill on the picture says when; the open level has the accent border | `CARD_*` |
| Poster | Lit top to deep foot of its tone, a sheen at the top left, a ring's arc, the kind's glyph at 26 % and the name in SemiBold 20 with a shadow. White on both its tones keeps 4.5:1 (the module's test holds it) | `POSTER_*`, `POSTER_NAME_SIZE` |
| Tile | A raised card: a 34 pt badge of its accent at 16 % with the icon at 18 pt, the title in Medium, a chevron, what it opens in caption under them, and a wash of the accent at its top left. All tiles of a grid share the tallest's height, and a tile given less room ends its words with an ellipsis; the rows are as even as they fall (`welcome::balanced`) | `TILE_*`, `RIBBON_INKS` |
| Heading | Tracked faint capitals in caption, then a hairline to the column's edge, or to a caption link in the accent at its end | `TRACKING` |
| Notice | `controls::notice` above the hero, never amber body text | `INFO`, `INFO_SOFT` |
| Needs attention | One line and a repair action per problem above the hero. Use the failed band for errors and the stale band for updates. Keep the Home tab mark unchanged | `controls::repair_band`, `ViewState::Failed`, `ViewState::Stale` |

## Control states

Every control draws one surface for its state through `theme::paint_face`
(`Face`, `Press`). Pressing is always darker than hovering, so a press
reads as a press. A disabled control keeps its place at 50 % opacity, takes
no hover and keeps the arrow cursor; any other control under the pointer
shows the hand.

| Face | Rest | Hover | Held | Selected | Border |
|---|---|---|---|---|---|
| Bare (ghost command, tool, tab, menu) | none | the surface's hover (`#262E3A` on the canvas) | the surface's press (`#212833`) | `#2E2D55`, hover `#38366A`, held `#272649` | none |
| Raised (secondary, danger, field button, combo) | `#303A49` and a 1 pt drop edge below | `#3A4658` | `#283140`, no drop edge | as rest | `#4D5B72`, `#6F8099` under the pointer, held or open |
| Primary (one per pane, Medium white text) | `#6250E0` and the drop edge | `#6F5CEB` | `#5443C4` | as rest | `#9B8AFF` (the accent), `#AEA2FF` under the pointer |
| Well (chip, filter chip) | `#0D1015` | `#262E3A` | `#212833` | `#2E2D55`, hover `#38366A` | `#4D5B72`, `#6F8099` under the pointer |
| Field (a value in a data view's rows, `theme::quiet_fields`) | `#0D1015` | `#262E3A` | `#212833` | as rest | none at rest, `#6F8099` under the pointer |
| Checkbox | well, `#4D5B72` border | `#262E3A`, `#6F8099` border | `#212833` | tick on `#AAB4C3`, `#E8EDF4` under the pointer, `#8E9BAE` held | as rest |

A bare control's hover and press follow the surface it is drawn on
(`theme::Surface`: `fill`, `hover`, `press`, `stripe`), set once by the pane
with `theme::surface(ui, Surface::X)`, a guard built like `density`; with
no guard it is the canvas. Selection is the same on every surface.

| Surface | Fill | Hover | Press | Stripe |
|---|---|---|---|---|
| Chrome | `#10141A` | `#1A2029` | `#151A22` | none |
| Sidebar | `#161B23` | `#1F2631` | `#1A2029` | `#1A2029` |
| Canvas | `#1D232D` | `#262E3A` | `#212833` | `#232A35` |
| Card | `#272F3B` | `#313B4A` | `#2C3542` | `#2B3340` |
| Overlay | `#2B3442` | `#364153` | `#303A49` | none |

Keyboard focus is a 2 pt accent ring inside the hit area on any of them,
in place of its border; a primary button's is `#E8EDF4`, as violet on
violet would vanish. Text inputs and number fields keep the well and take
the ring while editing.

A number field is a text box (`theme::number_box`): one click puts the
caret in with the value selected, ready to type: Enter, Tab or a click
away commits, Escape puts the value back, and Up and Down step it by one,
ten with Shift. A press dragged sideways past 3 pt (`theme::SCRUB_SLOP`)
scrubs the value instead, the pointer an east-west arrow (Shift ten times
faster, Alt a tenth); Escape during the drag puts back the value it
started from. The wheel never changes it. A whole drag or one committed
typing is one undo step (`theme::number_settled`).

A disabled control always says why: hovering it shows the reason as its
tooltip, even while it is greyed.

| Control | Takes its reason from |
|---|---|
| A control or block (button, tool, tab, field) | `theme::off(ui, why)`, `theme::off_if(ui, cond, why)` |
| A menu item | `theme::menu_item(ui, label, key, selected, why)` |
| A catalogue row (bar menus, Content, command bar) | its `when` and `catalogue::off` |
| A system menu item (macOS) | `State::why`, set as the item's tooltip |

Nothing calls `begin_disabled` or passes a bare `false` as a menu item's
enabled flag outside `theme.rs`. The test
`theme::off_tests::every_disabled_site_says_why` scans the crate's sources and
fails on any such call, and `native_rows_say_why_when_off` checks the menu
tables. A reason is a short sentence in sentence case with no full stop.
It names what is missing or what to do first: "Open a scenario first",
"Needs a game running", "Nothing to undo". `shell.menus` answers each off
item's `why`.

A value that cannot change is read only (`theme::read_only`), never an
input that refuses: its text faint, no frame and no hover, no scrub, and the not-allowed cursor over it. A field button in the scope
draws no face and no chevron.

Shared drawing lives in `crates/apps/studio/src/theme.rs`, `theme/type_glyph.rs`, `theme/tool_glyph.rs`, `ui/controls.rs` and `ui/controls/visual.rs`. [Frame controls](frame.md#controls)

## Colour

Forerunner steel, Covenant light: blue-slate surfaces
([frame-content.md](frame-content.md#surfaces-and-controls)), one violet
for what is the user's, plasma cyan for what the machine is doing. Hue
always means something; none is decoration (`theme.rs`).

| Means | Token | sRGB | Soft fill (16 % on the canvas) |
|---|---|---|---|
| Yours: selection, focus, the primary verb, an edited value, a link | `ACCENT`; `ACCENT_BRIGHT` for accent text on an overlay, a raised control or a selection | `#9B8AFF`; `#AEA2FF` | `ACCENT_SOFT` `#2F314F` |
| The primary verb's face, a value bar's fill | `PRIMARY`, hover, press; its label `PRIMARY_INK` | `#6250E0`, `#6F5CEB`, `#5443C4`; `#FFFFFF` | |
| Selection, on every surface | `SELECT`, hover, press; `FILTER_MARK` behind matched text | `#2E2D55`, `#38366A`, `#272649`; `#4D477E` | |
| Working: progress, a spinner, training, generating, the agent, a job in flight | `ACTIVITY` | `#2DD4E8` | `ACTIVITY_SOFT` `#203F4B` |
| Done, connected, kept, saved | `OK` | `#3DD68C` | `OK_SOFT` `#22403C` |
| Needs attention, unsaved, over a limit | `WARN` | `#F5B942` | `WARN_SOFT` `#403B30` |
| Failed, refused, destroys work | `ERROR` | `#FF6B5E` | `ERROR_SOFT` `#412F35` |
| A neutral notice, read-only, a refusal that protects the owner | `INFO` | `#5AA9FF` | `INFO_SOFT` `#27384F` |
| A destructive dialog's Enter target | `DANGER_FILL`, hover, press | `#C93B30`, `#CF4136`, `#A82F26` | |

Text on a soft fill is `TEXT`; only its glyph or dot takes the state
colour. Every state colour and the accent are 4.5:1 or more as text on the
chrome, sidebar, canvas and card (`theme.rs` `palette_contrast`).

`game_markers::look::ui` holds the marker hues lifted for the UI: each
lifted where it is under 4.5:1 on a card, with a soft fill for a kind chip
or tile. The [type glyphs](#type-glyphs) still draw in the marker hues. A
type hue colours a glyph, a kind chip or the Bytes legend, never a surface
or a line of text.

| Family | UI ink | Soft fill |
|---|---|---|
| Sound, collision, physics, decal | `PINK` `#D988B4` | `#3F3545` |
| Bitmap, light | `YELLOW` `#F0E442` | `#434631` |
| Model, sky, HUD, UI, globals, cinematics | `SKY` `#56B4E9` | `#273D4F` |
| Shader, scenario, BSP, device | `GREEN` `#1DB88A` | `#1D3E3E` |
| Weapon, equipment, animation, game type | `ORANGE` `#E69F00` | `#413925` |
| Vehicle | `BLUE` `#3D9BDB` (a glyph only: 4.4:1 on a card) | `#23394C` |
| Biped, character, effect | `VERMILION` `#F07A2B` | `#43332D` |
| Scenery, crate, strings, unclassified | `STEEL` `#C9D1DC` | `#3C424D` |

The Bytes view's eight roles have an ink each, 4.5:1 or more on the well;
`theme::bytes_cell(ink)` is a hex cell's tint for the role, the ink at
32 % on the well, for `TEXT` digits.

| Role | Token | Ink |
|---|---|---|
| number | `BYTES_NUMBER` | `#5C8FDB` |
| enum, flags | `BYTES_CHOICE` | `#9E73D9` |
| string id | `BYTES_TEXT` | `#59B885` |
| reference | `BYTES_REFERENCE` | `#E6944D` |
| block, data | `BYTES_POINTER` | `#D96679` |
| data bytes | `BYTES_PAYLOAD` | `#7AB3BD` |
| padding | `BYTES_PAD` | `#747C88` |
| unknown | `BYTES_UNKNOWN` | `#BFB859` |

## Motion

A frame is drawn only while something changes: an animation asks for
frames while it runs and stops when it ends. Nothing loops at rest. With
the system's Reduce Motion on (`accessibilityDisplayShouldReduceMotion`,
read once a second) every duration is 0 and the looping forms are still.
The timings are the constants `theme::ANIM_*`, in seconds.

| What | Motion | Time |
|---|---|---|
| Hover fill on rows, ghost buttons, tabs | fade in, fade out | 0.08, 0.14 (`ANIM_HOVER_IN`, `_OUT`) |
| A press | lands at once, lets go over 0.08 | 0, 0.08 |
| A selection moving in a list, an error on a field | none: at once | 0 |
| A tab's underline, a segmented pill | slides to the new place, ease-out cubic | 0.16 (`ANIM_MOVE`) |
| A switch's thumb and track | slides and cross-fades | 0.12 (`ANIM_SWITCH`) |
| A fold's chevron | turns; the body appears at once | 0.10 (`ANIM_FOLD`) |
| A popup, a menu | fades in and rises 4 pt; closes at once | 0.09 (`ANIM_POPUP`) |
| A tooltip | opens 0.4 s into a hover, fades in; a neighbour's within 0.3 s swaps in at once | 0.4, 0.09 (`TOOLTIP_DELAY`, `ANIM_POPUP`, `TOOLTIP_SWAP`) |
| A preview's picture or waveform | fades in over its skeleton, same rectangle | 0.12 (`ANIM_PREVIEW`) |
| A load's spinner (`states::loading`) | shows only once the load has run 0.15 s: a short load never flashes it | 0.15 (`states::LOADING_SHOW`) |
| A keyboard focus ring | fades in | 0.08 (`ANIM_FOCUS`) |
| A toast | slides in 12 pt and fades; fades out | 0.16, 0.20 (`ANIM_TOAST_IN`, `_OUT`) |
| A determinate bar | eases to each new value | 0.12 (`ANIM_PROGRESS`) |
| An indeterminate bar, a spinner, a live dot | a 30 % `ACTIVITY` sweep, 8 trailing dots, alpha 1 to 0.55 | 1.2, 0.9, 1.6 a cycle (`ANIM_SWEEP`, `_SPIN`, `_PULSE`) |
| A finished job | its fill turns `OK`, holds, fades | 0.6, 0.2 (`ANIM_DONE_HOLD`, `_FADE`) |

The three looping forms run only while what they report runs and its row
is on screen.

### How the controls move

`theme::motion` holds one value per key, a `u32`: the item's ImGui id, or
a strip's id for its underline or pill.

| Call | Does | Starts at |
|---|---|---|
| `fade(key, on, rise, fall)` | linear 0 to 1 while `on`, back to 0 | 0 |
| `slide(key, target, dur)` | ease-out cubic to `target`, from where it is when the target moves | its target: nothing moves on first sight |
| `item_states(hovered, held)` | the last item's hover and press, for painters with no `Ui` | rest |

- A key no frame touches for two frames is dropped, so a control that
  scrolls back into view starts at rest.
- Two callers that give one key different targets in a frame make it
  snap from then on, never animate forever.
- One step is at most 1/30 s: the first frame after an idle wait does not
  finish an 80 ms hover in one jump.

The shared controls draw through it:

| Control | What eases |
|---|---|
| `paint_face` (buttons of every kind, icon, toggle and rail buttons, chips, field buttons, map cards, menu rows) | fill and border, rest to hover to press; the drop edge goes as it is pressed |
| button, icon, tool, search and menu-button labels | ink, `DIM` to `TEXT` |
| `tree_row`, `tree_node`, folds, the drawer's `Row` | row fill, hover and press |
| tabs (`tab_face`, the drawer's strip) | hover fill and ink; the underline slides (`slid_span`) |
| segments (`theme::segmented`, `drawer::segments`) | underline or pill slides under the labels (`Layers`) |
| a menu row's switch | knob slides, track fills (`ANIM_SWITCH`) |
| checkbox, combo, splitters | fill, border, rule |
| field rows (`fields::hierarchy::row_backdrop`), Bytes cells | hover fill, cell outline |

### Hover

- A clickable control shows the hand cursor (`press_box`).
- Stacked rows tile: `row_press_box` reaches each row's hit box down over
  the item spacing to the next row at the same pitch, and a tree node or
  a field row holds its hover over that spacing, so the pointer never
  falls between rows.
- Moving within an item keeps its look steady.

### The idle rule

`Studio::frame` ends with `theme::fade_floating` and `motion::settle`:
while any value is between rest and target it asks for the next frame
(`perf::keep_drawing("motion")`); a settled frame asks for nothing and the
window idles. Headless captures snap every ease
(`motion::force_reduced(Some(true))`) so a picture is never mid-fade.

### Preview slots

A preview that loads (the tag hover card's picture and waveform, the Tags
gallery's thumbnails) is laid out at its final size from the first frame,
so its card never changes shape (`theme::preview_slot`).

| Part | Look |
|---|---|
| Slot | the hover card's 4:3 at the card's width, a bitmap fitted and centred in it; a 56 pt waveform band |
| Skeleton, until read | the input well, the kind's glyph faint in its middle |
| Media | fades in over the skeleton; ready on first sight, shown at once |
| A read that stalls its frame | waits one frame, so the skeleton shows first |

Measured by `headless::flicker` (still pages compared pixel by pixel, a
pointer swept across rows, the idle rule, a card's rectangle).
