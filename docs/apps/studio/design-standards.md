# Studio design standards

Status: Built. Pages and panels share a grid and a four-step surface palette.
Code: `crates/apps/studio/src/theme.rs`, `crates/apps/studio/src/ui/tags/grid.rs`.
Switch: none.

| Guide | Covers |
|---|---|
| [Shared controls](design-tools.md) | Control sizes, toolbar layout and visual tools |
| [Interaction](design-interaction.md) | Menus, control states and motion |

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

[Shared components](design-tools.md#shared-components).

### Spacing

| Logical points in `theme.rs` | Use |
|---|---|
| 4 (`TIGHT`) | Glyph to text, paired controls, lines and gaps between form rows |
| 8 (`GAP`) | Sides of controls, rows and chips, bar buttons, regular gaps, clearance between sections and below heads |
| 12 × 8 (`WINDOW_PADDING`) | One inset per pane, card, menu or dialog body |
| 12 (`EDGE`) | Outer bar edges and gallery gutters |
| 16 (`GROUP_GAP`) | Group separation, indentation and dialog safe margins |
| 24 (`PAGE_MARGIN`) | Page margins, wide hero padding and gaps between page sections |

Keep flush surfaces at zero and seams and bevels at 1 pt.
Centre type in its target, including 6.5 pt each side of a 13 pt line in a 26 pt control.

### Corners

Choose the radius by [role](frame-content.md#corner-roles) in `theme.rs`.
Use the control radius for buttons, tabs, checkboxes, inputs and lined wells,
including child wells. Carry the same shape through the fill, border and focus ring.
Full-width rows use the row radius, while a row presented as a card uses the container radius.

Containers include pictures, cards, menus, combo lists, popups, dialogs and toasts.
Follow the pane radius around the outer bevel. Keep chips, badges, meters and scrollbars
pill-shaped in each comparison. Tooltips keep a soft edge even in the square comparison.

Use the temporary [`H2_SHAPE` switch](../../runtime/switches.md#tools) to compare
`round`, `even` and `square` at the same density and window size.
Without a recognised value, each surface keeps its default corners.

### Inspect the native kit

[Inspect the native kit](design-tools.md#inspect-the-native-kit).

## Data views

Level details, sky and environment views measure a label column for
each section. The tag form uses [one column across all sections](#the-sheet-row).
The kit lives in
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

The tag form uses one grid across all sections
(`ui/controls/sheet.rs`, `fields::Cx::label` and `Cx::tail`).

```text
▾ Weapon                                    3 fields   1 changed  ⋯
───────────────────────────────────────────────────────────────────
  Spread                    [    1.00 °]                          ⋯
  Mode                      [Auto   v]                            ⋯
▌ Mass                      [   0.85 kg]        was 1.20     ↺    ⋯
```

| Part | Rule |
|---|---|
| Change bar | A 2 pt bar in the 8 pt gutter. Amber marks Unsaved or an unknown choice, accent marks Edited. `tag.data` reports the same `mark` |
| Label | A 220 pt column, 180 below 720 pt of form width. Nested indents come out of this column. Regular 13 in `DIM`, bright on changed and selected rows. A cut label appears in full on hover |
| Help | A 1 pt accent outline marks the cursor row. Its description, storage, range and Disc and Saved values sit on one line beneath the toolbar ([Keys](tag-editing.md#keys)) |
| Control | Starts 12 pt after the column. A number takes 96 pt, a name, text, colour or short run up to 280, a reference, switch grid, curve or data up to 560. Each row checks the space up to the 8 pt gap before reset. If its control needs more room, the label wraps and the control starts below it |
| Choice | Use segments for up to four named options. Fit a longer list's dropdown to the longest name and current value, including 32 pt for the left inset and faint chevron. Stop at the column edge or 280 pt, whichever comes first |
| Well | Control radius (2 pt by default), `PANE` fill and a 1 pt `LINE` border |
| Well state | Use `LINE_HOVER` on hover, selection or editing |
| Value | Set values use `TEXT`. Zero, defaults and empty values use `DIM`. Numbers align right in 12 pt Mono with the unit in `FAINT` inside the right edge. Other values use Regular 13 |
| Note | Live and comparison notes use spare space before the actions. Refused input and reversed ranges appear below the control |
| Actions | Two fixed 24 pt slots at the right. Only changed editable rows show reset. Every row shows `⋯` in `FAINT`, rising to `TEXT` on hover or selection. A right-click anywhere on the row also opens the menu |

Each root struct starts with a 26 pt title row on the canvas, with a
hairline underneath. A small fold chevron precedes the 13 pt SemiBold
title. At the right sit the faint 12 pt field count, the changed count
in `ACCENT_BRIGHT` and a quiet `⋯` menu for [section commands](editor-tags.md#the-form).

The rows have an 8 pt inset on all sides of the run.
Each 24 pt control has a 4 pt gap to the next row, a 28 pt pitch.
The foot opens unnamed, reserved and padding rows.

The fold control adds “section” to the title in its accessible name.
The **Weapon section** toggle is distinct from the **Weapon** type
filter in the sidebar.

### The tag document grid

Every part of a tag document stands on one grid (`ui/tags/grid.rs`, its
constants public for a tab's own content to fit to): six docked bands,
one left edge, one row height, one gap scale, the Sheet row's label and
value rules, and the aside's one width.

```text
 EDGE 12                                                              EDGE 12
A│▣ sound_name  snd!  (● Package: Unsorted · Lockout only ▾)  3 unsaved              ‹ › │ Ask  Tag actions ▾  Save│ HEAD_H 56
 │  sound › weapons › … › sound_name ⎘                                                            │
B│Wave   Tag data   Bytes   Live ●   Changes ● 3                     [Overview|VR poses]        ⟩│ TABS_H 32
C│(the tab's tools: Find a field, filters)                                                       │ TOOLBAR_H 34
 │Description · storage · range · Disc · Saved                                                      │ HELP_H 20
D│Sound › Flags                                                                                 ⎘│ PATH_BAR_H 28
E├─ outline 200 ─┬1┬──────────────── form ──────────────────┬1┬──── aside 320 ────┐  one top edge
 │Outline      ⋯ │ │▌Label .....   │ [    1.00 °]  │ ↺  │ ⋯ │ │Preview ────────── ⟩│
 │▾ Sound     13 │ │▌Label .....   │ [Auto   v]  │      │ ⋯ │ │ well, Links        │
F│Flags · 2 selected       ! 1 problem       ● Live edits   Halo 2 · 4.2 KB · 3 maps                │ STATUS_H 24
```

Folded, the aside is a rail 28 wide (`layout::RAIL`) at the right edge,
with up to 800 pt for the form on the left.

```text
├─ outline 200 ─┬1┬──────────────────────── form ──────────────────────────┬1┬40┐
│Outline      ⋯ │ │▌Label .....   │ [    1.00 °]  │    │                 ⋯ │ │ ⟨│  unfold
│▾ Weapon    61 │ │▌Label .....   │ [Auto   v]  │      │                 ⋯ │ │ ◉│  preview (a sound: its player)
│               │ │                                                      │ │ ⋔│  Links
│               │ │                                                      │ │ ≡│  History
└───────────────┴─┴──────────────────────────────────────────────────────┴─┴──┘
```

| Measure | Value | Name |
|---|---|---|
| The edge, left and right | 12 | `grid::EDGE` |
| Head, one row of commands | 56 (+34 for a second row under 572 wide) | `HEAD_H`, `HEAD_ROW2_H`, `HEAD_TWO_ROWS_UNDER` |
| Tabs | 32 | `TABS_H` |
| Toolbar | 34 per line | `TOOLBAR_H` |
| Tag data help | 20 | `HELP_H` |
| Path bar | 28 | `PATH_BAR_H` |
| Status bar | 24 | `STATUS_H` |
| A grip between panes | a 1 pt line, a 7 pt target | `GRIP`, `GRIP_HIT` |
| Form gaps | 8 in a row, 4 between rows, 8 between sections | `GAP`, `ROW_GAP`, `SECTION_GAP` |
| Aside gaps | 4 between rows, 8 below the head | `ASIDE_ROW_GAP`, `ASIDE_SECTION_GAP` |
| Aside, folded | 320 (400 wide) plus spare room, rail 40 | `ASIDE`, `RAIL_W` |

| Band | Rule |
|---|---|
| Edge | The head's kind tile, first tab, toolbar, first crumb, leftmost pane and status bar start at `grid::EDGE`. Each section title row spans the form. Inside the section's 8 pt inset, an 8 pt gutter holds the change bar |
| A, head | `ui/frame/tag_header.rs`. Left, on the title's centre line: the kind tile (32, corner 8), the title, the kind chip (`snd!`; `· Halo 1` for another game's tag), the package chip (`● Package: <name> · <scope> ▾`, its dot amber while unsaved, green once saved into the package; **Read only** with an eye glyph when nothing can change, the reason on hover) and **3 unsaved**, which opens Changes. Under them, the path cut in its middle (whole on hover) and Copy. Right: Back and Forward (a right-click lists the page's history), a divider, Ask, **Tag actions** and **Save** (64 wide, the primary button while there is something to save). Under 912 wide Ask and Tag actions are icons; under 732 the path drops its middle crumbs and the kind chip drops; under 572 the commands take a second row |
| B, tabs | `ui/frame/tag_tabs.rs`. Underline tabs from the edge, 16 between them, the selected one's words in text colour over a 2 pt accent line: the kind tab, then **Tag data**, **Bytes**, **Live** and **Changes** (`frame::tag_tabs`). Changes carries an amber dot and the unsaved count; Live a green dot while a game takes edits (blue while one is on its way). At the right: the fold of the side panel, the drawer's buttons on a narrow page, and a kind tab's views as a segmented switch (a weapon's **Overview** and **VR poses**) |
| C, toolbar | The tab's own tools: on Tag data Find a field (280 at most), the **Changed** and **Unnamed** chips, **Compare** as a segmented control, hairlines between the groups, open and fold all at the right (`tags::toolbar`) |
| D, path bar | The selected field's crumbs and **Copy path** at the right, or the kind name alone in `FAINT` while nothing is selected. Under 960 **Jump to** leads it if the outline has at least two destinations. The last crumb is plain emphasised text, never a tab's underline |
| E, body | The panes share one top edge, with a 1 pt grip and a 7 pt drag target between them. The outline takes 200 pt (240 wide) when there are two places to go. Tag data takes up to 800 pt from the left. The open aside takes spare width after the second pane |
| Aside | Its head on the top edge: its first part's title (**Preview**, **Sound** for a sound), a hairline and the fold `⟩` at the right (`tags::aside_head`). Folded, a rail of `layout::RAIL` 40 (`tags::aside_rail`): `⟨` at its top, then one icon for each part (the preview or a sound's player, Links, History), a 36 pt step between icons; any of them opens it. Alt+Cmd+0, the fold on the tab row and `tag.view {aside_folded}` fold and open it. The fold is the user's, kept in the layout's file (`[Studio][Frame]`, `frame::aside_ini`) for every tag |
| F, status bar | `ui/tags/status.rs`, `##bench-status`. Left the selected field in words (`Parts 0 › Value`; on the Bytes tab with its offset and size), middle the problems' count, right the live state in a word with its sentence on hover (`tag_header::delivery`; a click opens Live), then the format, the size and the maps holding the tag. Under 720 wide the format and the size drop |
| Rows | [Sheet rows](#the-sheet-row) use 24 pt lined wells on a 28 pt pitch in Tag data. A 26 pt title row and a hairline start each section |

The [summary](tag-fields.md#tag-data-summary) leads the scrolling form
with the tag's facts and totals. Section counts sit on the section head
or outline node. Only a row or node the author selects is highlighted.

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
| `WriteChip::To` with `unsaved > 0` | Amber dot, `package · scope`, **3 unsaved** | Changes not yet written |
| `WriteChip::To` with `unsaved == 0` | Faint ring, `package · scope` | The document matches its file |
| `WriteChip::ReadOnly(why)` | Eye glyph, **Read only**; `why` on hover | Nothing here can change. The page turns Save off with the same reason |

`unsaved` comes from comparing the document with its file, never from a
flag that can go stale. The package is named by `patch_store::package_label`: the
local `scratch` package is **Unsorted**. The scope names who the write reaches (**This
map**, **All scenarios**), so two views that write to different places
never show the same chip. A tag page shows `Package: <name> · <scope>`
and shortens the package name first to keep the scope visible
([tag-editing.md](tag-editing.md#save-and-live)).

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

A card (`ui/controls/card.rs`) groups controls on the pane's own face.
A single rule separates its untinted title from the body.
Keep this group flat. A card with its own face uses the container radius.

| Part | Rule |
|---|---|
| Head | `CARD_HEAD_H` is 30 pt, or 26 pt in compact views. Put the count after the title and anchor ghost commands at the right |
| Fold | With `CardHead::fold`, the title and chevron share a hit area up to the commands. Folding leaves the head visible |
| Body | `CARD_PAD` gives 12 × 8 pt at every density. Use `card_filling` for a scrolling list or `card_filling_above` to reserve space for the next group |
| Between | `card_gap()` leaves 8 pt between groups. The first starts at the top of the pane |

## Docked columns and stage corners

Dock the columns beside the stage with `ui/controls/dock.rs`. Use the
[panel colours](#colour) and a 1 pt hairline at each join. Each pane
has a 1 pt bevel with light top and left edges and dark bottom
and right edges.

| Part | Rule |
|---|---|
| Column | `dock::column` uses a 12 × 8 pt inset. Align the 56 pt head with its neighbours. When the body scrolls, reserve a 28 pt gutter below it and show a down chevron while more remains below |
| Rail | One rail everywhere (`theme::RAIL_W`, `RAIL_ICON`, `RAIL_STEP`, `RAIL_INSET`, `RAIL_BG`): 40 pt wide on the chrome surface, 32 pt tabs at a 36 pt pitch from 4 pt down, a 16 pt glyph dim at rest and in its colour on hover, a 2 pt accent bar at the left edge of the one shown, a hairline down the edge that faces the page. `dock::rail` folds a column to it (Pose), `docking::dock_rail` holds the World's tools, the tag library's strip (`LibraryState::STRIP`) and the tag page's folded aside (`tags::layout::RAIL`) are it too |
| Corner bar | `dock::corner` places controls on the lighter front face 8 pt from the stage corner. Grow away from the corner and keep clicks inside its rectangle off the picture |

## Scrub bar

[Scrub bar](design-tools.md#scrub-bar).

## Thumb row

[Thumb row](design-tools.md#thumb-row).

## Page head

[Home](design-interaction.md#home) opens with its own masthead. The other full-width link
pages (Session, Rendering, Objects, Devices, Games, Imports, Pose,
Extract and the tool pages) share the standard `controls::page_head`
(`ui/controls/page_head.rs`).

The page, sidebar, inspector, outline and
drawer use the same 56 pt head and 12 pt left inset. Centre their first
row 28 pt below the top edge. A document with wrapped commands adds a
row below the first.

```text
┌ 56 pt ────────────────────────────────────────────────────────────────┐
│ ◆ Title  subtitle                    [Filter|ing]  [Search]  [Action] │ ← centre line
└───────────────────────────────────────────────────────────────────────┘
───────────────────────────────────────────────────────────────────────── rule
  12 converted · 2 failed                                       stat line
```

| Part | Where |
|---|---|
| Band | `band_h()` takes `grid::HEAD_H` from `ui/tags/grid.rs` at every density |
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
checks every standard head. Each part is centred within 0.5 pt of the
line, the two baselines agree within 0.5 pt and the line sits at the
same height on each page.

## Drawer panels

Console, Problems, Jobs, Game sync and Review use `ui/controls/drawer.rs`.
A hairline separates the drawer from the page above it and from the footer
below. Each pane has the [pane bevel](#colour) and the pane in front
has a lighter face.

Start each title 12 pt in and centre it in a 56 pt head. Align the rules
under neighbouring heads and leave 8 pt before the body. The Imports
page and [Outliner](frame.md#the-outliner) share these rows.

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
| Row | `drawer::Row` | `row_h` high, with the row radius and control inset |
| Row controls | `Row::trailing`, `RowHit::trailing`, `RowHit::end` | A row's own controls (a switch, **Revert**, **Review**) sit at its right in room the row leaves; the row's hover covers them |
| Empty | `drawer::empty` | One state for the panel, centred in the body: glyph, bold title, a dim hint naming the next step and at most one button |

A drawer row has a glyph in its tone, a title and a faint detail at the right.
Show the full title on hover and mark filter matches with `Row::marks`.
Keep the distinctive end of a name with `Row::meta_fit(theme::fit_key)`.
Use the hover fill under the pointer and the select fill with a 2 pt left accent for selection.

Give the fold chevron its own column. Indent children one glyph column so their glyphs
and titles line up with the parent. Use `Row::note` for a faint word, count or mark after
the title. A running job fills a 2 pt bar along the foot of the row or
[sweeps it](activity.md) when its share is unknown.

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

[Toolbar controls](design-tools.md#toolbar-controls).

## Picture framing

[Picture framing](design-tools.md#picture-framing).

## Type glyphs

[Type glyphs](design-tools.md#type-glyphs).

## Inspector

Use the pane face beside the page canvas, with a 1 pt hairline between
them. The inspector and outline share the [page head](#page-head)
measurements of 56 pt high and 12 pt in. Give the front pane the lighter
face and keep the bevel neutral.

| Row | Layout |
|---|---|
| Level | The Scenario tab names the level and the tool tab names the tool. In **Outliner**, keep the hierarchy visible: the level is a card of a thumbnail, its name, one summary line and two lines of description, with the map's facts under Level details ([editor-scenario.md](editor-scenario.md#the-level-card)). The footer holds Console, Problems, Jobs, Game sync and Review |
| Hierarchy | Align Name, Type and Team in the expanded tree. Give each kind a glyph and count, and each unnamed placement a dim type or palette name with its index. Scroll the tree as one list and reveal a selection made elsewhere once. Keep Properties in a separate scrolling pane below it |
| Identity | The title and its detail line (kind, block and index: `Netgame flags #0`) wrap; the tools move under a title too long to share their row. Other surfaces name a placement with the same title (`app::props::title`) |
| Scenario tags | One scroll region of drawer kit rows: no list inside it scrolls on its own. With nothing narrowing it, lead with **Recent**, **Edited** and **This level**, then fold every other type under **All types**. A group header carries its chevron, type glyph, name, faint count and total size; its rows are in by one glyph column, names bright, sizes faint in the total's column, one mark in its tone. Keep filter chips on one line with a searchable **+N** picker. A picked tag is edited under the list, beside the World, never on another page. Narrow columns keep scope on the hover card so the name stays readable |
| Scalar | Align label, unit and value across rows. The label carries the schema help as its tooltip; the unit (**wu**, **deg**) shows once, faint, at the label column's end. A dim label is the map's value; an edited one is bright with an accent square that puts the map's value back. A selection that differs reads **Mixed**. See [Properties](editor-scenario.md#properties) |
| Transform | Position and rotation each have three inline fields. Axis letters identify each component alongside its colour. Keep units outside editable numbers. A facing has a dial beside its number |
| Reference | Show the type glyph, name, kind and an inset `↗` in one well. The name opens the picker and the arrow follows the target, even on a read-only tag. Put **Clear** in the row menu. Show a reserved zero as `Unused (0)` and mark a missing target with a red border and a reason |
| Tag fields | [Sheet rows](#the-sheet-row) share a label column and stack only the controls that need more room |
| Links | A name repeated in a list is shortened before its distinguishing note (the field). Identical links are one row with ×N. A group's total shows once, on its chip |
| Block | A filled header names the list and counts its elements. Its commands sit at the header's right end in one order on every list: **Add**, **Duplicate**, **Delete**, **↑**, **↓** as icon squares, then **…** for the rest (insert, clipboard, move to an index). Two to eight elements are tabs; longer lists step and list. An open element has a leading rail and a line naming the nested selection and where a list change is kept. A list opens as its kind was last left |
| Tree state | Neutral label tints distinguish writable and read-only tags. Mark changed tags in text as well. The selected row retains its blue rule |
| Colour | Type colours belong to glyphs. Axes and meters can use data colours. Labels, field wells and block outlines stay neutral |

## Visual tools

[Visual tools](design-tools.md#visual-tools).

### Rule 1: no number boxes

[Rule 1: no number boxes](design-tools.md#rule-1-no-number-boxes).

### The controls

[The controls](design-tools.md#the-controls).

### Custom editors

[Custom editors](design-tools.md#custom-editors).

### Geometry kinds

[Geometry kinds](design-tools.md#geometry-kinds).

## Editor words

[Editor words](design-interaction.md#editor-words).

## Geometry

[Geometry](design-interaction.md#geometry).

## Menus

[Menus](design-interaction.md#menus).

### Popups open beside their button

[Popups open beside their button](design-interaction.md#popups-open-beside-their-button).

### A tool is a tab; a modal only asks

[A tool is a tab; a modal only asks](design-interaction.md#a-tool-is-a-tab-a-modal-only-asks).

### Views are anchored

[Views are anchored](design-interaction.md#views-are-anchored).

### Menu bars

[Menu bars](design-interaction.md#menu-bars).

## Home

[Home](design-interaction.md#home).

## Control states

[Control states](design-interaction.md#control-states).

## Colour

Use four solid steel-blue surfaces from `theme.rs`. Keep colour for
selection, the active tab and states such as unsaved, warning, error
and live. Keep pane edges and title bands neutral.

| Surface | Token | sRGB | Regions |
|---|---|---|---|
| Chrome | `CHROME` | `#10141A` | Menu bar, global bar, document strip, footer and the rails (`RAIL_BG`) |
| Page | `CANVAS` | `#1D232D` | Document body and page behind the panes |
| Pane | `PANE` | `#28313E` | Sidebar, outline, inspector, drawer and floating panels |
| Control | `RAISED` | `#303A49` | Buttons and raised controls |

The front pane, popovers and dialogs use `FRONT_PANE`, halfway between
the pane and control faces. Give each pane and dialog a 1 pt
bevel with `LINE_STRONG` along the top and left and `CHROME` along the
bottom and right. Use a 1 pt hairline between regions, including below
each bar and above the footer. The bevel follows the [corners](#corners).

The [frame controls](frame-content.md#surfaces-and-controls) use the
same layout at each density. Tag data uses 24 pt lined wells
on a 28 pt pitch.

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
or tile. The [type glyphs](design-tools.md#type-glyphs) still draw in the marker hues. A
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

[Motion](design-interaction.md#motion).

### How the controls move

[How the controls move](design-interaction.md#how-the-controls-move).

### Hover

[Hover](design-interaction.md#hover).

### The idle rule

[The idle rule](design-interaction.md#the-idle-rule).

### Preview slots

[Preview slots](design-interaction.md#preview-slots).
