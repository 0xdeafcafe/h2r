# Studio component kit

Every control in ick comes from one kit. This page describes how
each part looks, its size, and what it does under the pointer, the keyboard
and a drag. Sizes and colours are named in `tokens.rs`: a screen uses the names.
The kit's own page is Tools > Component kit.
Code: `crates/apps/studio/src/ui/kit/`, colours in `crates/apps/studio/src/theme.rs`.
Switch: none.

| Guide | Covers |
|---|---|
| [Interaction](design-interaction.md) | Menus, popups, words and motion |
| [Design standards](design-standards.md) | Pane layout and colour |
| [Screens](screens.md) | The frame, and writing a screen in it |
| [Tag fields](tag-fields.md) | What each field type edits |
| [Screens](design/screens.md) | What is built from the parts, and where each file goes |

## Rules for every part

- A screen never draws a control itself. It asks the kit for one. Only the
  3D picture's own overlays draw outside it.
- A screen never works out a position. It puts things in the kit's
  [containers](#containers).
- Every part has the same eight states: rest, hover, pressed, focused,
  selected, changed, disabled and busy. The Kit page shows them all.
- Every part answers the pointer and the keyboard, and does the same thing
  for both.
- Every interactive part gives a named tooltip through the kit. The kit
  records missing names for its checks.
- One gesture is one undo step: a whole drag, a whole stroke, one typed value.
- Nothing the running game answers moves a row or a button
  ([What follows the running game](#what-follows-the-running-game)).

## Containers

`ui/kit/layout.rs` holds what a page is arranged with. A page says what
sticks to an edge, what fills the rest, what goes down a column and how much
is kept clear. The container works out the places, so the same page fits
any window size.

| Container | Use it for |
|---|---|
| `Dock` | Bars and panes that stick to the top, bottom, left or right, and `fill` for the rest |
| `Column` | One thing under another, with one `gap`; `inset` keeps a group clear of the sides |
| `across` | Cells in one row |
| `flow` | Buttons, tags and chips that go on to the next line |
| `tiles` | Equal cards or pictures, as many beside each other as fit |
| `Area::stick` | One thing in a corner or in the centre, over a picture |
| `Area::scroll`, `Area::scroll_across` | Content taller or wider than its room |
| `Dock::top_column` | Reserve the height used by a column and leave the rest for the page |
| `Column::beside`, `Column::cards` | Fit the tallest neighbour in each row of columns or wrapping cards |
| `flow_height`, `tile_columns` | Measure the same wrap or column count before placing the contents |
| `Area::inset` | Anchor a part inside padded edges |
| `Area::two_lines` | Centre a body line and caption together |
| `Area::overlay`, `Area::overlay_controls` | Draw over the base area or give controls their own input region |

A length is one of three: `Len::Is` a size from the tokens or the width of
its words, `Len::Rest` what the others leave (with a least), or `Len::Part`
a share between two lengths.

```rust
let mut page = Dock::new(ui, Area::here(ui, cx.room));
page.top(size::TOOLBAR, |bar| self.tools(cx, bar));
page.left(Len::Part { share: 0.25, least: LEFT.1[0], most: LEFT.1[1] }, |pane| self.list(cx, pane));
page.fill(|rest| {
    rest.pad(Pad::all(space::EDGE)).scroll(ui, "##body", |column| {
        column.gap(space::EDGE);
        column.put(|width| self.head(cx, width));
        column.put(|width| self.form(cx, width));
    });
});
```

Three checks keep pages to this. `ui/kit/placed_counts.txt` has the
number of direct ImGui cursor reads and writes in each page, and it may
only fall. Numeric constants and text editing caret positions are outside
this count. The headless walk of every page and menu fails when a control is
drawn past the edge of its container. `cargo xtask studio-match` measures
each page against its drawing.

## Sizes

The grid is 4 points. Tools have a 2 pt gap in the main toolbar and pane bars, and 4 pt in document bars.
A screen can supply a changing pane heading with `Screen::pane_title`. The tab keeps its short name and stable ID.
A right pane can set `Pane::top_height` to reserve its initial height above a lower pane. A saved split takes precedence.

| Part | Points |
|---|---|
| Title, menu, toolbar | 28, 24, 28 |
| Document tab | 22 and a 2 line under the row; as wide as its name, the one in front with its pin and cross after it |
| Options bar, pane tools | 28 |
| Pane title, pane tabs, status bar | 24 |
| Pane search | A 22 point field within a 4 point inset. Use `Dock::search` above pane content |
| Pane commands | Grey icons on the document toolbar face. Menu tools are 36 points wide and show a small down arrow beside the icon. Active tools have a link-blue border |
| Section bar, table head | 24 |
| Menu row | 28 (`size::MENU_ROW`). A rule between groups takes 11: 5 above it, 1, 5 below |
| Row of a drop-down list | 26 (`size::PICK_ROW`) |
| List or dense table | 20. `Row::subtitle` uses 44 for two lines |
| Tree | 22, indent 16 a level with a reduced indent when the pane is narrow |
| File and shortcut tables | 24 for `TableRow::Standard` and `TableRow::Binding`. Use the same height for clipping and selection |
| Home | 28 section with 12 at both ends, 22 links and recent work, 44 setup steps with a green tick for completion |
| Games | 36 desktop, 40 compact |
| History | 52 event with 68 × 40 picture, 24 save point, 44 ruler in a 60 band |
| Status message | `size::MESSAGE_ROW` reserves 24, with 8 between icon and text. A wrapped explanation grows with its contents |
| Form row | 22, with a 20 high field or segmented switch centred in the row. The whole row lights up under the pointer |
| Field, combo, button | 20 |
| Dialog button | 24 high, 80 wide or more |
| Tool button | 24 square, 16 icon |
| Tool strip | 32 wide |
| Tile of a pane's grid of tools | 52 high, four across, 20 icon over its name |
| Layer | 44 high with its eye, a 32 picture, its name over what lays it, its share |
| Small picture | One of many in a square: a frame, a side, one that was made. The one that is worked on has a blue edge |
| Font specimen | 56, preview at native scale between 14 and 48 high (`tile::Strip`) |
| Bake queue and Upscale | 56 with a 76 × 44 picture for baking, 44 with a 36 square and status for Upscale |
| Picture AI | Dashed Add tile 44 high. `feedback::picture_job` uses 420 × 54, padding 12 and a 24 bottom inset |
| Tick box | 14, and the whole row takes the click |
| Key plate | 16 high with a 1 edge and 4 padding each side. ⌘K spans 27.5. Binding cells use 14 high and a minimum width of 32 |
| Keyboard | Six rows of 44 high keys, 4 gaps, 12 above, 16 at the sides and below. Short windows use 20 high keys |
| Tooltip | 6 by 3 inside a 1 edge |
| Tag form | label 208 less 8 for each rail, value 440 |
| Property pane | label 100, or as wide as the longest name of a group drawn in `form::names_whole`, value to the edge, 8 for its mark |
| Preview settings | 22 high, label measured across the group, field to the shared right edge |
| Left pane, right pane | 240 (200 to 480), 304 (240 to 560) |
| Gap between panes | 4 |
| Inside a field, a word, a pane, a dialog | 4, 8, 8, 16 |
| Smallest click target | 20 high and as wide as its row or column |

### Bars that stay put

A pane or page with sides (tabs, modes, lenses) has one bar for all of them.
Going between the sides changes what is below the bar. What the sides share
keeps its rectangle on it.

```
 pane head   | 4 | sides, or one list of them | 4 | tools | 4 |
 search row  | the search, on every side                       |
 page bar    | 4 | shared | the side's own ...  ... shared | 4 |
```

| Rule | How |
|---|---|
| What every side has comes first, or at the right end | The switch, then shared tools, then the side's own |
| A tool that does not apply to a side stays and is off | `.off(Some("why"))`. It goes only when nothing stands after it |
| A list that is empty, being read or in error keeps its bar and search | Draw the search before any early return |
| The switch folds into a list on every side at the same width | `tabs::choice` with the same room on each side. Both forms use the ids `ID-0` and on |
| Words that change with state come last, or keep one width | The width of the widest word it can hold |
| Controls are 20 or 24 high, a search 22, and share a middle | `bar::centred`, `size::field`, `size::TOOL`, `size::PANE_FIELD` |
| The right inset is the left one | `bar.rs` measures the right end and keeps `bar::PANE_INSET` after it |

`PaneHead` (`ui/kit/pane_head.rs`) draws a pane's head with those places:
`show` with its search row, `bar` where the list draws its own. A side
cannot move the tools, because their room is given once for all sides.

Tests hold a bar to this with `steady::hold`
(`crates/apps/studio/src/ui/screens/steady.rs`): it presses every side both
ways at 1100 and 1600 points wide and compares the rectangles.

## Type

| Style | Size, line | For |
|---|---|---|
| Text | 12, 16 | Everything |
| Strong | 12, 16 semibold (600) | Section names, the open level |
| Small | 11, 14 | Second lines, key plates, axis numbers |
| Heading | 16, 20 semibold (600) | A page's own name, once |
| Title | 28, 36 light | Start only |
| Code | 12, 18 JetBrains Mono | Scripts, bytes, console |

Selawik Regular, Semibold and Semilight set all interface text, as the
drawings do. Inter stands behind it for the characters it has not got.
`theme.rs` sets each face's em size separately from the line height.

`theme/typography.rs` uses the framebuffer scale for glyph density.
Advances stay fractional. Studio aligns each glyph to device pixels
after layout, so the linear sampler reads the centre of each texel.
The font coverage follows the frame's appearance and target format.
Switching appearance refreshes the glyphs in each window's atlas while
keeping the font IDs and row heights.

## Colour

The person chooses **Dark**, **Light** or **As the computer is set** in
**Settings > Appearance**, **View > Theme** or the command pane (`/theme`).
Dark is the default. `theme/appearance.rs` holds the preference separately
from the palette used by the current frame. The next frame takes the new
colours before drawing any controls. The desktop keeps `h2studio.theme`
beside the person's `h2studio.ini`. The browser keeps `h2r.studio.theme`
in local storage. System uses dark if the host reports no preference.

| Role | Dark | Light |
|---|---|---|
| Window, pane, document, popup | `2d2d30 252526 1e1e1e 1b1b1c` | `efeff2 f8f8fa ffffff fdfdfe` |
| Field, its outline, decorative rule | `333337 434346 3f3f46` | `ffffff 787984 c9cad1` |
| Text, label, quiet, off | `f1f1f1 d0d0d0 a0a0a0 7a7a7a` | `101014 303038 535660 62636b` |
| Active tool, focused pane and primary button | `007acc` | `007acc` |
| Selected, selected elsewhere | `2a76c9 3f3f45` | `006cba cddff1` |
| Focus and links, value fill | `55aaff 1f4a6b` | `005596 c9e5fa` |
| Changed, warning, good, bad | `4ea6ea e8c15a 7cc36e e8685c` | `005995 795300 206329 a32920` |
| Playing, nothing open | `ca5100 68217a` | `b14400 68217a` |
| Pane tab in front, its words | `0097fb` | `005fa8` |
| Tooltip, its edge | `424245 4d4d50` | `f7f7f9 cccedb` |
| Form rails | `3f7fb5 5c9a50 b98a3a 8a6fc0` | `236595 397030 83580c 674398` |

`theme/palette.rs` pairs each built swatch with its light colour and
neighbour for contrast. Use `theme::ink` for the interface, `look_colour`
for ImGui style slots and `value_ink` or `touch::fill_value` for pixels,
team colours and user swatches. Keep an icon, word or mark beside colour.
The World grid and model and picture surrounds stay dark. Diagrams,
scripts and forms take the document palette. The kit stores a separate
icon sheet per appearance, with reversed artwork on blue in Light.
Pose thumbnails include the resolved backing, bone and joint colours in
their cache key. Use the stage guide colours for marks over dark previews
and the document colours for captions outside them.

Every face is one flat colour, as in Visual Studio 2012: no gradient, no light
top line, no shadow under a bar, a button, a node or a tooltip, and no coloured
bar down the side of a card. Menus, drop-downs and dialogs alone cast a soft
shadow. A gradient shows values (the colour picker, a colour ramp, the sky
through a day) and is drawn nowhere else. Controls, caption badges and status
plates have square corners. A status dot retains its circular mark.

## Live values

The native debug build adds **Tools > Component kit > Look > Live values**.
The colour and number fields write `<data>/studio/look-values.txt`, where
`<data>` is Studio's data root (`--data` or the default). The page shows
the path. **Copy as code** puts the changed Rust consts and their source
locations on the clipboard. **Reset all** removes the file. The built
palette applies when the file is absent. An explicit colour overrides the
same built swatch in either theme. Resetting it restores the chosen palette.

The file takes one case-sensitive `name = value` per line in UTF-8, up to
64 KiB. Colours are RGBA arrays in display sRGB with channels from 0 to 1. Sizes and gaps
are numbers in points. Blank lines and `#` comments are ignored. The last
valid assignment of a name takes effect.

```text
theme.ACCENT = [0.2, 0.6, 0.9, 1]
size.FORM_ROW = 30
size.FIELD = 22
space.ICON = 6
```

A worker checks the modification time every 200 ms and wakes the window
after a change, with a target of 250 ms from save to display. The worker
reads and writes the file off the frame thread. A bad line appears by
number on the page and in the log while the good lines still apply.
The [agent API](agent-api/agent-api-methods-editor.md#live-values) lists
the same names, their built values and any file problems.

| Live value | Where it applies |
|---|---|
| The `theme.*` and `kit.*` colour rows | Dear ImGui style and the kit's shared paint helpers. Equal built RGBA swatches share one override. For example, `theme.RULE` also colours `WELL_HOVER` and `RAISED`. |
| `size.BUTTON`, `space.WORD` | Default button and checkbox heights in the button kit, and the inset beside a plain button's word. |
| `size.FORM_ROW`, `size.FIELD`, `size.FORM_LABEL_W` | Tag forms and the kit's form rows, fields and name column. The row stays at least as tall as the field. Its field inset (`FORM_FIELD`) is half the room left over. Nested rows take their indent out of the name column. |
| `size.ROW` | The row height of kit lists, trees and tables, including scrolling, hit targets and keyboard movement. |
| `size.TOOLBAR` | The main toolbar, document toolbars and the frame's toolbar spacing. Tool buttons keep their own size. |
| `space.EDGE`, `space.ICON`, `space.TAB` | The shared kit's edge padding, icon gaps and tab insets. The edge gap also separates names and fields in the tag form. |
| `theme.TIGHT`, `theme.GAP`, `theme.EDGE`, `theme.GROUP_GAP` | Dear ImGui padding, spacing and indent, and controls using the active density. |
| `theme.SCROLLBAR_W` | Dear ImGui scrollbar width. |

The editor lists every supported token. Each token keeps its built
const for fixed layouts and for release and browser builds. The compiled
measurements include screen-owned geometry, such as the World physics
strip, Voice tiles, picture grids and the rows of tag dialogs.
Those screens own whole layouts around the measurements. The kit's
fixed card text, timeline and picture overlays, and positioned
comparison specimens keep their authored geometry. Font and icon sizes,
pane-tool heights, colours already mixed
before the shared paint call, and drawing paths that bypass it also
keep their built values. Release and browser builds compile out the
file worker, lookups, editor and methods.

The registry and file worker live in `ui/kit/look_values.rs`. Kit tokens
live in `ui/kit/tokens.rs`, and the Dear ImGui style and density live in
`theme.rs`.

## Drawing and implementation

One CSS pixel in `ick.css` is one Studio point. The tables use the final
rule for each selector and the combinations in `Ick.pm`. The real column
records geometry and paint in the source. It does not claim a pixel
comparison. Locations start in `crates/apps/studio/src/ui/kit/`.
Dimensions include borders. Colour pairs run from top to bottom. Unless a
row specifies a state, the part inherits its parent’s ink and has no
separate hover, press, focus or disabled face.

### Frame and type

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `*` `body` `.app` | Bounds and ground | Border box, 1440 × 900, window, text, clipped | Viewport work area, same colours, adapts to size | `../shell/chrome.rs:60` |
| `.a` `.r` `.c` `.sp` `.g4` `.g8` | Flow | Absolute, centred row, column, spare space, 4 and 8 gaps | Screen coordinates, same line, cursor advance, available width, 4 and 8 | `tokens.rs:236` |
| `.d` `b` `.cap` `.el` | Words | Dim, weight 600, 11/14, ellipsis | Dim, Selawik Semibold, 11 on 14, fit to measured width | `touch.rs:279` |
| `body` | Baseline in a centred row | 12 on 16, line top 2, 3, 4 in 20, 22, 24 | Text top 4, 5, 6 for a 12 point ImGui line. Baseline adds the active font ascent. Snap glyph positions to device pixels after adding fractional advances | `../../theme/typography.rs` |
| `.big` `.st1` `.code` | Face and line | Semibold 16/20, Light 28/36, Mono 12/18 | Selawik Semibold 16, Selawik Semilight 28, JetBrains Mono 12, lines 20, 36, 18 on the sheet | `page/sheet.rs:71` |
| `.title` `.lights` | Height, padding, window controls | 28, left 12 right 4, gap 8, 12 circles 8 apart, dim, 2d2d30 | 28, host reserves its control area, 8 before the mark elsewhere, 4 at right, dim, same face | `../shell/chrome.rs:84` |
| `.menu` | Bar, headings | 24, 4 inset, 2d2d30, 20 high words with 8 each side and .01 em tracking | 24, 4, same face, 20, 8, .12 per letter | `menu.rs:528` |
| `.menu.alt` `.menu .o` | Underline and open heading | Underline offset 2 with Alt, popup and 1 line | Alt or Option and keyboard navigation reveal marked letters. Open face 1b1b1c with 3f3f46 rule | `menu.rs:528` |
| `.bar` `.body` | Row and pane spacing | 28, side 4, gap 2, 2d2d30. Body gap 4 and inset 4 except foot | Same bar, body starts 4 below tools, inset 4 left and right, dock gaps 4 | `bar.rs:44`, `../shell/docks.rs:359` |
| `.auto` `.auto .o` | Folded panes | 24, sides 8, gap 12, 4 underline changes line to accent | 20 label above 4 rule, gap 12, link and accent when open | `tabs.rs:289` |
| `.status` `.play` `.none` | Height, gaps, faces | 24, sides 8, gap 24, white. 007acc, ca5100, 68217a | 24, 8, 12 each side between labels, same three faces. Short widths drop low priority facts | `bar.rs:199`, `tokens.rs:145` |

### Artwork and buttons

Art bounds below are geometric extents before antialiasing. A shape
with no stroke uses its filled path. One point rules snap to framebuffer pixels (`../../theme.rs:6702`).
Scale each path coordinate and its
stroke by the box side divided by 16. The transparent part of the view
box belongs to the drawing. A larger target does not stretch the art.

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `svg` | Box and raster | 16 view box, fields and tabs 14, bars 16, tiles 20 | Direct SVG passes at 10, 12, 14, 16, 20 and 24. At 2× these take 20, 24, 28, 32, 40 and 48 texels, with a transparent pixel around each | `icon.rs:55`, `icon.rs:252` |
| `.mi .ic` `.t` | Ink in 16 | Save 14 × 14, Play 11 × 13, Ground 16 × 14, all filled | Same paths, centred in a 20 column or 24 button | `icon_art.rs:58`, `icon_art.rs:94`, `icon_art.rs:102` |
| `.v .ar` | Down in 14 | Triangle 8 × 4.5 in 16 | 7 × 3.94, filled, no outline | `icon_art.rs:122` |
| `.sr` | Search in 14 | Circle radius 4.3, stroke 1.7, handle 2.4 in 16 | Outer ring 9.01 across, stroke 1.49, handle 2.10, combined bounds about 12.25 square | `icon_art.rs:112` |
| `.pt .i` `.tab` | Pin and Close in 14 | Pin 8 × 13 with 1.4 stem, cross spans 9 on each axis with 1.7 stroke in 16 | Pin 7 × 11.38, stem 1.23. Cross including butt ends 8.93 square, stroke 1.49 | `icon_art.rs:118`, `icon_art.rs:120` |
| `.t` `.t.o` `.t.h` `.t.p` | Tool | 24 square, transparent 1 edge, selected 007acc, hover 3f3f46, pressed 0061a3 | 24 with 4 around 16, same states. Compact 20 with 14 | `button.rs:296`, `button.rs:351` |
| `.t.fo` `.t.x` `.t.m` | Keyboard, disabled, more | 1 link border plus 1 outline, greyscale 35%, 5 corner inset 1 | Two 1 rules, grey atlas at 35%, bottom right triangle | `button.rs:181`, `button.rs:368`, `icon.rs:296` |
| `.sepv` `.seph` `.grip` | Rails | 1 × 16 or 16 × 1 in 46464a, margin 4. Grip 5 × 16 dotted 5f5f64, pitch 4, sides 2 | Same separator dimensions plus the bar gap. Grip occupies 9 | `bar.rs:100`, `bar.rs:112`, `bar.rs:145` |
| `.strip` | Tool column | 32, 4 inset, no gap, right rule | 32 with 24 tools, 1 line | `bar.rs:69` |
| `.b` `.b.big` | Height, padding and type | 20, sides 8, gap 4. Large 24, sides 12, minimum 80, regular 12/16 | 20 or 24. Natural widths add 18 or 26 including border, plus 14 and 4 for an icon | `button.rs:99` |
| `.b.h` `.b.p` `.b.fo` `.b.x` | Face and edge | 404046 with 555558. Hover 4a4a52 with 6a6a70. Press 007acc. Focus double link. Off window, line, off text | Same faces and states, outer focus rule extends 1 | `button.rs:157` |
| `.b.prim` `.b.bad` `.lk` | Action colours | 007acc, hover 1c97ea, press 0061a3. Red a5382e with c9584c. Link 55aaff | Same colours, white action text. Link underlines on hover and turns white when held | `button.rs:145`, `tokens.rs:150` |
| `.seg` `.seg.w` `.seg .o` | Choices | Height 20, field and 1 field line, sides 8 or equal widths with 4, selected pane, white, inset link | 20 face and target, shared 1 separators, selected pane with link edge. Natural width with 8 sides or equal widths with 4 | `tabs.rs:205` |
| `.t.tg` `.b.tg` | Latched | 252526 with link edge | Tool switch uses 252526 and 55aaff. Word choices use the segmented switch | `button.rs:263`, `tabs.rs:205` |

### Panes, menus and fields

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `.pn` `.pt` `.pt.o` | Title | 24, inset 8 and 2, 2d2d30, focus 007acc with white words | 24, same insets and faces. Controls 20 square | `pane.rs:81` |
| `.pt u` | Dots | 5 high, 6 margins, 4 pitch, 46464a or 59a8de | 5 high, 6 margins, pitch 4, focus lightens dots | `pane.rs:145` |
| `.pb` `.pl` | Body and tools | Pane, 1 line, clipped below tools. Tools 28, sides 2, gap 0, dim label margins 8 and 4 | Dock frame starts under title. Bars and search occupy the start of the scroll child. Tools 28, 2, 0. Word padding 4 either side | `../shell/docks.rs:562`, `bar.rs:431` |
| `.ft` `.ft .o` | Pane choices | 24, sides 8, line 22, selected pane, link, 1 line except top | 24, 8, 22, selected 252526 with 0097fb words and no edges, hover 3e3e40, keyboard steps | `tabs.rs:251` |
| `.tabs` `.tab` `.tab.o` `.tab.idle` `.tab.h` | Documents | 22 over 2 accent, gap 4, sides 8, active right 4. Active 007acc, idle line, hover 1c97ea | 22 plus 2, 4 gap, 14 icons. Every tab has room for its pin and close, seen in front and on hover. The tab in front and the line under the strip are one colour: accent in the group with the keyboard, 3f3f46 in another. Hover 1c97ea. No size depends on the state | `tabs.rs:91`, `tabs.rs:164` |
| `.db` `.db label` | Document tools | 28, sides and gap 4, 1 bottom line, dim, left 4 | 28, 4 inset, bottom line. Document groups use 4 between tools, labels have 4 padding | `bar.rs:26`, `bar.rs:338` |
| `.pop` | Edge and elevation | 1b1b1c, 1 square 3f3f46, black 60% shadow at 0,4 blur 12 | 1 horizontal and 5 vertical inset including edge. The first and last rows' hit box and highlight take the 4 inside the edge, sampled shadow around window, modal edge 4a4a50 | `menu.rs:140`, `../../theme.rs:2006`, `../../theme.rs:5218` |
| `.mi` `.mi .ic` `.mi .n` | Row | 28, left 4, icon column 20, gap 8, right 8, dim key with 24 extra left | 28, a drop-down's 26. Icon at 6 and centred, text x 32, key gap at least 32. Submenu arrow box 12 | `menu.rs:287` |
| `.mi.h` `.mi.x` | Pointer, keyboard, disabled | Hover 3e3e40, disabled 7a7a7a and icon 35% | Focus and hover 3e3e40 (cbd4e2 in light) from edge to edge, drag or press accent with white. Disabled has no highlight and no action | `menu.rs:309` |
| `.ms` | Divider | 1 in 3a3a3e, margins 5 vertically, left 28, right 0 | 11 total, x 28 to inner right edge | `menu.rs:510` |
| `.v` `.v .fill` `.v .u` `.v .in` | Value | 20, field and 1 field line, 4 padding and gap, fill 1f4a6b, dim unit at end, inner height 18 | Text at 5, 18 inside edge, range fill behind text, unit reserved on right | `field.rs:214`, `field.rs:737` |
| `.v.ax` `.v .ar` | Ends | 2 axis line, arrow at right | Axis colour at left, 14 arrow or action in 18 pitch | `field.rs:126`, `field.rs:334`, `field.rs:836` |
| `.v.h` `.v.fo` `.v.x` `.v.e` | States | 3f3f46 with 6a6a70 hover, 55aaff with 1 outer focus, window with line and off text, error e8685c | Same face and borders. Invalid edge stays red inside focus. Text input owns selection and cursor | `field.rs:87` |
| `.ck` `.ck.o` `.ck.h` `.ck.x` `.ck.mix` | Check | 14, field with 8a8a8f. Checked 1b6fae with 3f93cf, hover link, off window with 555558, mixed 6 square | 14 inside row, white tick stroke 1.8, 6 mixed mark. Label gap 8, unlabelled target 20 | `field.rs:158`, `../../theme.rs:3381` |
| `.sr` `.sr.fo` | Search | 24, full width, 8 left, 4 right and gap, line, dim, link edge and text on focus | 24 with 9 and 5 including border. 14 magnifier changes to clear. Count and clear reserve their width | `field.rs:581`, `bar.rs:255` |

### Forms, rows and tables

Preview settings use `form::Settings`. The group measures its longest
name and sets the same field edges for every row. It follows the pane's
inset, and a group with tools keeps a slot beside the fields. A preview
bar can open the same rows from its **Preview settings** button.

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `.sec` `.sec .n` | Section | 24, 4 inset and gap, 2d2d30 with 1 edge 333338, semibold title and regular dim count | 24 band, 4, same face and edge, hover 3e3e40, keyboard fold | `form.rs:241`, `form.rs:285` |
| `.fs` `.f` `.f>.l` `.f.L` `.f>span.r` | Inspector | Vertical inset 4, 22 row, 100 right label or left with L, 8 gap, stretching value, 4 right | Container supplies inset. Right label in 100, field at 108 with 1 above and below, left names in forms. Tall controls extend the row | `form.rs:107`, `form.rs:154` |
| `.f>.mk` `.mk.y` `.mk.g` | Change | 8 square, 77777c edge, text or gold fill, 4 from value | 8 visible, 12 hit area, 16 reserved beside field including margins, text or gold | `form.rs:178` |
| `.form` `.fm` `.fm>.l` `.fm>.w` `.fm>.k` | Tag layout | Outer 4,8,8,0. Minimum 22, vertical 1, line 20, label 208 less depth, value 440, dim note after 8 | Form starts at caller cursor. Field y + 1, 208 less 8 per rail, up to 440, note gap 8. A narrow sheet can stack | `form.rs:209`, `form/sheet.rs` |
| `.fm.ed` `.fm.gd` | Change bar | 2 wide at −5, top and bottom 2, info or gold | 2 in the label lead, 2 clear above and below, info or gold | `form.rs:55` |
| `.lv` `.lv.a1` `.lv.a2` `.lv.a3` `.lv.a4` | Nesting | 4 outer margin, 3 rail and 5 inset. 3f7fb5, 5c9a50, b98a3a, 8a6fc0 | 8 per level, rail 3, four colours. Inner rail differs from its parent | `form.rs:307`, `tokens.rs:45` |
| `.crumb` | Navigation | Gap 2, words padded 4 | Clickable words with 12 separator space. Middle folds into a 32 menu at narrow widths | `form.rs:453`, `form.rs:508` |
| `.list` | Nested list | 2b2b2f, 1 field line | 1 frame, 22 pt rows in the picker or side, 5 × 12 grip | `list.rs`, `list/title.rs` |
| `.rw` `.rw .ar` `.rw .n` | Row | 20, 4 gap, 16 arrow, 16 icon | [List columns](#list-columns) keep the value flush right and the action in its own square | `row/grid.rs`, `row.rs` |
| `.rw.h` `.rw.i` `.rw.o` `.rw.x` | States | 2f2f33 hover, idle 3f3f46, selected 2a76c9, white and e6f1fd, off text with 45% art | Same, press uses selected ink. Disabled rows suppress hover and focus. Read-only data can remain selectable | `row.rs:13`, `row.rs:46` |
| `.rw.hd` `.hdr` | Small heading | 20 dim, 8 sides. Window and 1 line for hd | Group label 20 in the name column. Sortable column headings use the taller table head | `row.rs:322` |
| `.tb` `.tb th` | Table and heading | Collapsed, full width, 24, sides 8, regular label, window, 1 line right and below except outer right | Full width, 24, 8, same ink and rules. Sort indicator 12. Hover and press use row colours | `row.rs:384` |
| `.tb td` `.tb .R` | Data | 20, 8 sides, 1 right 2e2e31, last cell ellipsis and no rule. R aligns right | 20, 8, shared 1 internal rule. Values fit then align right. Right-aligned values are dim at rest and white when selected | `row.rs:425`, `row.rs:474` |
| `.tb tr.o` `.tb tr.i` | Selection | Blue with white, idle grey | Whole row 2a76c9 and white, idle 3f3f46. Editable grids retain a separate active cell | `row.rs:22`, `grid.rs:809` |
| `.scr` `.scr i` | Scrollbar | 12 field, thumb inset 2, 686868 | 12 square track, ImGui thumb, hover 9e9e9e, active efebef. Sheet fixes the sample thumb at 8 × 20 | `../../theme.rs:1375`, `../../theme.rs:1411`, `page/sheet_states.rs:418` |

### Pictures, overlays and specialist controls

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `.view` `.ov` `.ov .o` | Viewport | Clipped cover, 141416, full overlay, constant selection strokes | Stage clips to allocated picture, 141416 ground. Tools project marks into screen space | `stage.rs:115`, `../../theme.rs:507` |
| `.glass` | Plate over a picture | 2d2d30 with 1 line | `bar::plate`, `touch::plate`: same face and edge | `bar.rs:296`, `tokens.rs:168` |
| `.chip` | Picture facts | 24, sides 8, gap 12 | 24 plate, 8 sides and 12 between facts in the sample | `page/sheet.rs:302` |
| `.tip` | Tooltip | Padding 6 by 3, 424245, words f1f1f1, 1 edge 4d4d50 | Same face, padding and edge, optional 104 × 66 image | `tips.rs:456`, `../../theme.rs:5218` |
| `.kc` `.kh` | Shortcut plate and hint | 11/14, 4 sides. Plate popup with 555558 edge. Hint semibold document ink on text | Plate inset 5 including 1 edge. Hint 14 high, padding 4, after 300 ms | `tips.rs:518`, `keys.rs:307` |
| `.th` `.card.o` | Picture and caption | 1a1a1c cover, line, selected 1f3b57 with link border and outer 1 | Cover preserves aspect. 1 frame, double selection edge, caption 34 including 16 and 14 lines | `card.rs:43`, `card.rs:101`, `card.rs:150` |
| `.note` `.lkk` | Notes and links | Label with 8 inset. Link 24, gap 8, link ink | Pane inset 8. Start link 22 or 44 with second line | `pane.rs:170`, `start.rs:115` |
| `.lay` `.lay.o` `.lay.on` | Layer | 44, gap and padding 8, bottom 303033. Idle 3f3f46, selected 1f3b57 | 44 with 32 image, 8 spacing, 1 bottom line and two selection strengths | `tile.rs:217`, `tile.rs:253` |
| `.q` `.bt` `.bt.o` `.bt.h` | Tool grid | Four equal columns, 4 gaps and 4 by 8 padding. Tiles 52, selected 1f3b57 with link border, hover field hover | Caller chooses column count. 52 with 20 icon, 4 gap, 14 caption, same spacing and state colours | `tile.rs:16`, `tile.rs:55` |
| `.cl` `.cl.o` `.cl.x` | Clip | 11/14, sides 4, black 47% rule. Picked white then 50% white inset. Faint 45% | 18 inside 20 track, 4 padding, same edges and opacity. Keys 9, ruler 20 | `timeline.rs:33`, `timeline.rs:1439` |
| `.nd` `.nd.o` `.nd.e` | Node | Window with 46464c line, 4 foot. Selected double link, error bad | 16 grid, same face, link outline and error priority. Faint at 45% | `graph.rs:1054` |
| `.nh` `.nr` `.nv` | Node contents | 24 header, 333337, 1 bottom, 4 inset and gap, semibold. Rows 20, sides 8, gap 4. Values dim, 4 before | 24 and 20 at unit zoom, 16 title icon, 4 and 8 insets, dim value. Small zoom hides text | `graph.rs:1054`, `graph.rs:1108` |
| `.np` | Port | Circle 10 at y + 5, rim 2, document centre | 10 visible, rim 2, 20 hit box, wire 1.5 at rest | `graph.rs:25`, `graph.rs:1002` |

### Comparison sheet

| Component | Property | Drawing | Real | File and line |
|---|---|---|---|---|
| `.sys` `.panel` | Sheet and panel | 1440, document, inset 32 and 40, panel window with 1 line | 1440 × 4540, 1360 content, 314 × 338 pane example including surround | `page/sheet.rs:30`, `page/sheet_panes.rs:28` |
| `.sys h1` `.sys h2` `.sys h3` `.sys p` | Hierarchy | 28/36, 16/20 after 32 gap and 1 line plus 12, 12/16 strong with 16 and 8 gaps. Prose 760 maximum, 8 below | Explicit section positions, 13 after rule, 760 opening prose, kit fonts and wrapping | `page/sheet.rs:19`, `page/sheet.rs:71` |
| `.st` `.st th` `.st td` `.st tr` | Specimen table | Full width, headings dim regular with 4 below, cells padded 6 vertically and 8 right, 1 bottom 2a2a2d | 1360 × 777, headings 20, six state columns, 21 specimen rows with 6 each side vertically plus 1 line | `page/sheet_states.rs:75` |
| `.call` `.dim-v` `.dim-h` `.numb` | Drawing annotations | ffd36b on 1e1e1ee0 at 11/14 with 4 sides, 5 brackets with 1 rule, numbered circles 20 | Reference annotations only. No interactive counterpart or extra overlay in the capture | `page/sheet.rs:30` |

## Motion

| Thing | Time |
|---|---|
| Hover on, off | 0, 80 ms |
| Tooltip | after 500 ms, whole at once |
| Menu, popup, drop-down, and the highlight in them | 0 |
| Section folds | 100 ms |
| Pane docks | 120 ms |
| Camera to a thing | 250 ms |
| Progress shows | after 300 ms |
| Notice | 4 s, stays under the pointer |

With **Reduce motion** on, all of them are 0 except the waits.

Menu headings show access keys while Alt or Option is down or the bar has
keyboard focus. Press a heading and drag to a command to choose it on
release. With a menu open, crossing to a sibling heading opens that menu.
The pointer can travel diagonally towards the near edge of a submenu.
Disabled commands keep their explanation and cannot take the highlight.

## Pointer

| Gesture | Does |
|---|---|
| Hover | Shows the hover face at once and the tooltip after 500 ms. The next tooltip in the same group shows at once. A row of a menu or a list has its sentence in the status bar at once, and no tooltip |
| Click | Selects, and gives that pane the keyboard |
| Double click | Opens the thing: a tag in a tab, a name for renaming, a group for editing inside it |
| Right click | Selects what is under the pointer if it was not selected, then opens its menu |
| Shift click, ⌘ click | Extends the selection, adds or removes one |
| Drag a selection box | Selects intersecting items. Shift adds, Cmd/Ctrl toggles, and the view scrolls at its edge |
| Drag past 3 points | Starts a drag. Less than that is still a click |
| Middle drag, wheel | Pans, zooms on the pointer. The wheel never changes a value |
| Escape during a drag | Puts everything back |

The pointer's shape says what a press would do: arrow, hand, text, move,
resize, scrub, brush or not allowed.

Extract tags, Changes to commit in Versions, and convertible level cards
in Games support a selection box and actions on the picked items. Start
a box in the spacing around level cards so the cards can still be carried
to the tab strip. Open and recent-document pickers, branch and commit
pickers, reference and tag fields, and audition lists pick one item at a
time.

## Drag and drop

Anything with a name can be dragged from any list, tree, picker, tab or tag
reference. What is dragged follows the pointer as a small card: picture, name
and, for several things, a count.

| While dragging | What shows |
|---|---|
| Over a place that takes it | That place gets a blue outline, and one line beside the card says what a drop does, such as `Place here` or `Use as model` |
| Over a place that can't | The not-allowed pointer and the reason |
| Carrying a field's link ring | A gold wire runs from the well. Compatible tags and linked fields light up, and Library folders show how many tags fit |
| Between rows | A 2 point line where it lands |
| Near an edge of a list | The list scrolls |
| Held 600 ms over a closed group or a tab | It opens |
| Option or Ctrl held | A target that supports copying inserts a copy and the card shows a plus |

| Dragged | Onto the World | Onto a field | Onto a tree or list | Onto the timeline |
|---|---|---|---|---|
| Object tag | Shows the real model under the pointer, resting on the surface, then places it | Fills a reference that takes its kind | Moves it into the group | Adds an actor |
| Material or bitmap | Paints the surface under the pointer, shown before the drop | Fills the reference | Moves it | Nothing, and says so |
| Picture file from the Mac | A decal on that surface | A new bitmap, then the reference | Imports it | A title card |
| Sound | A sound that plays from there | Fills the reference | Moves it | A clip at that time |
| Animation | Plays on the character under the pointer | Fills the reference | Moves it | A clip on that actor |
| Effect | Placed there and played once | Fills the reference | Moves it | A clip at that time |
| Squad or character | Places it, facing the camera | Fills the reference | Joins that squad | Adds an actor |
| Light | Placed there and lit during the drag | Nothing, and says so | Joins that group | A light track |
| Level | Opens it there. On the strip of open documents it opens too | Nothing | Nothing | Nothing |
| Document tab | Splits the view at the side it is dropped on | Nothing, and says so | Nothing, and says so | Nothing, and says so |

The [link field](link-fields.md) takes a tag from a Library row, a tab,
a linked field or a thing in the level.

## Keyboard

- One pane has the keyboard. Its title is blue, and one part inside it has a
  2 point ring.
- **Tab** and **⇧Tab** move between parts. Arrows move inside one: rows, tabs,
  a grid, the choices of a combo. When a focused row goes, the ring moves
  to the next surviving row, or to the previous row at the end of the list.
- **⌃Tab** moves between open documents. **⌥1** to **⌥4** go to the panes at
  the left, the right, below that and the foot, **⌥0** to the document and
  **⌥F6** to the next of them.
- **Space** switches or selects. **Return** opens or commits. **Escape** backs
  out of the active drag, edit, popup or selection. Hiding the ring and
  returning the keyboard from a side pane to the document happen on the
  same press as the page action. Closing a whole page requires the
  document to have the keyboard (`interact::pane_escape` and
  `interact::page_escape`).
- Typing in a list jumps to the name. **F2** edits a focused, editable
  name through `kit::rename`. **Return** keeps the draft and **Escape**
  restores the saved name. A blank or unavailable name shows its reason
  beside the field and retains the typed words for correction.
- **The menu key**, or **⇧F10**, opens the same context menu as a right
  click, beside the item. On close the keyboard returns to its opener
  through `kit::focus`.
- `ui/interact/navigation.rs` steps through the rows a filter leaves, in
  their displayed order. Store the pick by its key. Up and Down move one
  row, Page Up and Page Down move by the visible height, Home and End go to
  the ends. A search box can lend movement keys to its results while Home,
  End and modified text selections stay in the box.
- Left and Right step along tabs. Home and End go to the first and last
  available tabs. The ring follows the choice, including a document
  brought out of the overflow list.
- A double click in text selects a word. A third click selects the whole
  field, including lines outside the view (`field::triple_click`).
- In the World, a keyboard cursor moves over surfaces with the arrows, and
  Space presses the tool at it, so brushes and placing need no mouse.

Lists and grids use `kit::selection` for the box gesture, including
package and capture cards. It applies the modifiers held at the start to
the selection at the start, and restores that selection on Escape.

### Hold ⌥ for shortcuts

Holding **⌥** alone for 300 ms puts a small label on every control in view that
has a shortcut. A toolbar's label is under its icon, a tool strip's beside
it, and a row's at its right. None covers an icon, a word or another label
(`ui/kit/keys/under.rs` reads the words from what the frame has drawn): one that
has no room there moves along or over its part, and one that has none at all is
on the card below instead. A part that writes its own keys, as a row of Home
does, gets no label (`keys::wrote`), and the tabs of a strip show their key once,
on the last. The menus' letters are underlined. Letting go, or pressing anything else, hides them. The labels
come from the shortcut table, so they are right after a key is changed. Keys a
part answers only while it has the ring (`Bound::Focused`: Return, Space, the
arrows) are shown on that part alone.

Every other key that works where the keyboard is stands on one card at the
foot of the window (`ui/kit/works.rs`), under the name of its place, the
nearest first: a pane's own keys, then those that work everywhere. A label the
card would cover is on the card instead. While text is typed the card has the
field's keys and the few the window still answers. The shell offers the rows
(`interact::offer_keys`, from `shortcuts::here`), in the browser only those the
browser runs (`ui/browser.rs`); a menu that is open shows its own keys, so there
is no card over it.

## Tree rows

`Row::tree(depth, open)` keeps its disclosure, icon, name and right-aligned count in kit columns. Open first-level branches are raised. Deeper levels have progressively darker faces in the dark theme. Existing visibility and other row actions appear in the trailing slots on hover or focus.

Scrolling containers collect the open tree's geometry and paint its guides between the row faces and labels. For virtualized trees, `row::tree::clipped` takes the depth, disclosure and selection of every open row and submits widgets for the visible range. The last direct child ends its parent's guide, and the guide to each picked row uses the link colour. Guides are one device pixel wide at either display scale.

The Level tree reserves a trailing gutter for `row::links::Links`. Gold connectors join the selected row to the rows it references, and a triangle marks each end beyond the scroll clip. The document supplies the targets and checks a drop before it submits the edit. The inspector uses the same relationships for its **Links** section.

## List columns

`ui/kit/row/grid.rs` sets the columns for lists and trees. Start the list at
the same edge as its search and toolbar. Use `Rows::scroll` with `rooted()`
for a single fixed root and `actions()` if any row has an action, including
one outside the visible range.

| Column | Position |
|---|---|
| Arrow | 4 pt in from the edge, 16 more at each depth, blank on a leaf |
| Icon | Starts 4 pt after the arrow's 16 pt square. In a flat list, and on a fixed root, it starts 4 pt in from the edge |
| Name | Starts 4 pt after the icon. Standalone rows without an icon start 8 pt from the edge |
| Value | One line, 8 pt in from the right at every depth. A count (up to 40 pt) is kept whole. Longer words are cut to what the name leaves, and the tooltip holds them |
| Action | At the right edge. The eye appears on hover or keyboard focus, with the value to its left, and stays crossed out while hidden |

Findings keep a 32 pt severity column. The Problems pane assigns 45% to
the message and 28% to the location. Menus uses 44% and 25%. Material
uses 330 and 190 pt, scaling down below 880 pt. The action takes the
remaining space. Pass the same `findings::Layout` to `findings::head_for`
and `Finding::show_in` to keep headings, rules and cells aligned.

A group of properties has 4 pt over its first row and 8 pt under its last
(`ui/kit/form.rs`, `band_with`). `ui/kit/audit.rs` compares the columns of the
painted rows, allowing for the depth of the arrow, icon and name.

## Tooltips

A tooltip is one plain line in one weight and one ink, as in Visual Studio 2012
(`tips::said`): no title, no key plate, no gradient and no shadow.

| Part | Its tooltip |
|---|---|
| On, with a key | `Save the level (⌘S)`: what it does, or its name, then its keys as the system writes them |
| Off | `Building: open a level first`: its name, then why |
| With more to say | The same line, and its limits, unit or longer explanation wrapped under it in the same ink |
| With its words on it in full, no key, no limits and on | None. The status bar says what it does (`Tip::written`) |

Buttons with words, segments and every kind of tab say that their words are on
them. Words cut short with a … are not in full (`tips::cut_short`), so the
tooltip has them. A name on a card keeps the last of what it says in brackets
(`words::fit_name`): `Boulder (…giant)`.

A row of a menu, a drop-down or a list has no tooltip, which would lie over
its neighbours. The status bar says what it does, or why it is off, while it is
pointed at (`Tip::row`, `tips::row_said`). A list's row leads with its whole
name, which the list may have cut. A menu row's shortcut is at the right of the
row and nowhere else. In a dialog, which lies over the status bar, and for a row
with a picture, the tooltip stands beside the row.

A tooltip is opaque and stands at the pointer's lower right, 4 clear of its part:
under it, else over it, else at its side (`tips::place`). In a popup it stands beside the whole popup. Only a
part 240 or more both ways, a picture or a page, has it by the pointer.

A tag reference's tooltip adds a picture and the full path. `tips::last` adds context to the last item,
including a marker over the 3D picture.

The words say what the thing does and its unit or range, and never repeat its
name. They are one line of at most 90 characters with no full stop at the end.

A part takes a `Tip` or its name and explanation. When the page has extra
context, `tips::told`, `tips::told_key` and `tips::says` add it to the item.
`tabs::segmented_tips` gives each choice its own explanation.
`menu::rich::menu_key` names the key that opens a detailed menu, and
`view_head::page_header_told` gives each header command its explanation
and shortcut.

The words on the control are the tip's name. A control that shows only an
icon or a value starts `does` with a name and a colon: `Search: shows only the
maps with these letters`. A value bar adds its range, and a control that is off
adds why.

A control names a key only where the shortcut table's row does the same thing.
The key is given as a `Bound`, never spelt in the words, so it follows the table
and shows while Option is held: under a tool, beside one in a strip of tools, at
the right inside a wide field, and once for a name and its field. An empty state's button takes one through
`feedback::empty_keyed`.

## The parts

| Part | Click | Drag | Keys |
|---|---|---|---|
| Button | Runs on release, if still over it | Off it cancels | Space, Return |
| Button in red (`Tone::Danger`) | The same. Only for what Undo does not bring back | | |
| Tool button with more | Runs. Held 300 ms opens its others | Down into them picks one | Down opens |
| Checkbox and flag row | Anywhere on the row switches it | Down a flag list switches each row passed to the same value | Space toggles. Arrows move through the shown flags to the fold |
| Combo | Opens its list under the field, or over it where there is no room, at least as wide as the field, with the current choice ticked and in view. `Combo::along` fills it as far as what it names has come, as a number's box fills. The arrow has its own square at the right. More than 12 choices have a search over them, and more than 16 scroll | Straight into the list picks on release | Arrows change, Return picks, Esc closes, a letter goes to the next choice that starts with it |
| Web link (`button::web_link`) | Opens the page in the browser; its tooltip is the address | | Return |
| Menu bar | Opens a menu; the pointer over another title then opens that one | Down into the menu picks on release | F10 opens the first, ⌥ and an underlined letter that one; Left and Right step |
| Menu row with a menu | Pointing at it opens its menu beside it | Down into the menu picks on release | Right opens, Left closes; a pick closes every menu |
| Find box | Opens the command pane, and is lit while it is open; the typing happens there. A right press has **Paste and search**, and a tag dropped on it lists what uses it | | ⌘K |
| Status cell | Goes to what it names, when it lights under the pointer. One for running work holds a bar | | |
| The status bar's last cell (`bar::seat`) | A picture with no words, 32 wide against the window's edge. `bar::status_with_seat` fits the other cells before it. A right press opens its menu | | Return, and the menu key |
| Text of several lines (`field::area`) | Edit or select text. A read-only box still allows copying | Selects text | Return begins a line. Tab leaves the field, or types a tab when the editor accepts literal tabs |
| Script text (`code::editor`) | Edits the source under the syntax overlay | Selects source | The editor handles completion and checking. Escape closes completion or leaves the editor |
| [Dialog](#dialog-commands) (`dialog::Dialog`) | Close cancels. Double-clicking a row takes it | Only the body scrolls | Return runs the main action. Escape cancels. Tab stays inside |
| Mixed-content table (`row::Table`) | Rows can select across columns, and cells can hold other kit parts | The table can expose its column dividers for resizing | Reach the row or cell controls with Tab |
| Cursor canvas (`control_canvas`) | Places the click target. Right-click offers picture actions | Moves the hot spot or accepts a picture | Arrows nudge, Return replaces |
| Live menu (`control_preview`) | Chooses a menu item on screen or at the same hit in either eye | Aims the laser | Arrows move and adjust, Space presses, Escape closes choices |
| Button pictures (`control_tiles`) | Selects a picture in the grid or comparison table | Accepts a replacement on the selected set | Arrows pick, Return replaces, P listens, Escape cancels |
| Number | Selects the value, ready to type sums such as `12*3` | Sideways scrubs. Shift is a tenth, ⌥ ten times | Up and Down step |
| Vector | As a number | On one axis, or on the label for all | Tab goes x, y, z |
| Colours by their height (`colour::Upright`): an upright bar in them, with a mark for each beside it | On a mark picks it, for the colour field under it. A double click on the bar asks for one there | A mark that moves goes up and down | Up and Down a degree, Delete takes it out |
| Colour | Opens the [picker](design/colour.md#the-picker) beside its window. The pin docks it at the page's side, where it follows the next colour that is pressed | Onto another colour copies it | Return opens; arrows step the part last pressed, Return keeps, Escape puts back |
| Gradient | Opens the picker with its stops | Onto another gradient copies it, stretched to that one's length | Tab goes through the stops, A adds one, Backspace takes it out |
| Slider | Jumps there | Follows; double click resets | Arrows, Home, End |
| Tag reference | The path opens the picker; the open icon opens the tag | Out of it carries the tag; onto it sets it. One that cannot be changed is its icon, its path and the open icon, with no box | Return opens the picker, ⌘Return opens the tag, Delete clears |
| Number field | Types a value | Left and right changes it, Shift finer, Option coarser; the fill shows where it sits in its range, from nothing where the range goes both ways, and what rounds to nothing never reads -0 (`number::bar_span`, `number::fixed`) | Arrows step, Return keeps, Escape puts back. For several things that do not agree it says **differ**, and any number typed is a change |
| List of entries | A row selects; Shift and Command add rows | The dots reorder, with a line where they land; onto another list copies | ⌘C, ⌘V, ⌘D, Insert, Delete, ⌥ with arrows moves |
| Property row | On the name selects the row | The changed mark onto another row copies the value. A row nothing changes, one with a `Shown` in it or `Property::fixed`, has no mark | Return edits. F2 edits an editable name |
| Value that is only shown (`field::Shown`, `bar::said` on a bar) | Nothing: it is dim words with no box, and its tooltip says why nothing changes it | | |
| How near a count is to its most (`field::Limit`) | Nothing: a bar behind the number and the most at its right, gold at nine in ten, red when full | | |
| What a thing has of a list (`button::has`) | Nothing: a tick and a name, dim with no tick, and no box round it | | |
| Value that opens what holds it (`Shown::opens`): a curve, a template | Opens it. It has a field's box | | Return |
| Section | Anywhere on its bar folds it. `form::band_with` has a note after its name and tools at its right | Reorders list entries | Left and Right fold |
| Tile | Takes the tool | | Space |
| Layer | Selects. The eye only hides it | | Space |
| Small picture | Works on it | | Left and Right go to the ones beside it |
| Picture strip | Opens it | | Up and Down open the one beside it |
| Tree and list row | Selects. The triangle only folds. It may have a small picture of what it is in the place of its icon (`Row::picture`), and a tick before all else, which a press on the row flips (`Row::tick`). How it stands may be an icon at its right that is not pressed, with its words in the tooltip (`Row::sign`). The head of a tree is bold (`Row::strong`), and a tall row may have a third line (`Row::third`). A name may have dim words after it for whose it is. Its left edge is blue for a change to every level and gold for a change to one (`Row::change`); `row::legend` says which is which under a list | Moves or carries | Arrows, Space, Return, F2 |
| What a search found | Its cross empties the search. Its rows stand under the name of their group | | Esc closes, Up and Down walk |
| Table | Selects a row; a heading sorts. `row::table_row_with` has an icon in its first cell | A heading's edge sizes it; a heading moves it | Arrows by cell |
| Message (`feedback::message`, `feedback::explain`) | An icon for how bad it is and its words: one line, or as many as it needs | | |
| Limit (`feedback::meter`) | How much of a limit is used: a bar 4 high across the middle of its cell, blue, gold from 80%, red when it is used up. Its words are beside it | | |
| Fault (`feedback::fault`) | What is wrong in bold beside its icon, why it matters dim under it, and its buttons side by side | | Each button's own |
| List of what the running game has (`live::list`), and the place of what it says (`live::note`, `live::above`) | As a list row. The note takes no press; its tooltip has all of it. [Neither moves what is under it](#what-follows-the-running-game) | | |
| State (`feedback::state`) | How the thing before it stands, in a thin box: **Sent**, **Waiting**. It takes no press and no key; its tooltip says why | | |
| Finding: what is wrong, where, and the link that puts it right. One for several folds | Selects, a double click goes there; the link puts it right. A heading sorts | | Return goes there, Tab to the link; Left and Right fold |
| Levels: how many errors, warnings and notes a list has | Lists that level or leaves it out | | Space |
| Lines of a log | Picks a line, Shift a run of them | Picks a run | Up, Down, Home, End and Page keys move the pick. Shift extends it. Select All picks the log. Copy takes the pick or the whole log. Escape clears the pick |
| Table with a choice in each row: `row::ChoiceRow` and `Combo::cell`. A row that still asks for its choice is gold | On the choice opens its list, elsewhere selects the row | Into the list picks where it is let go | Return selects, then Tab goes to the choice; Up and Down step it |
| [Grid](#the-grid) | Picks a cell, Shift a box of them; a picked cell opens. A heading wears its column | A number changes; elsewhere it picks a box; a heading's edge sizes it | Arrows by cell, Shift with them, Return or typing opens, F2 names a heading, ⌘C, ⌘V, Delete |
| [Bytes](#the-bytes) | Picks a byte, Shift a range; a double click opens what is there | Picks a range | Arrows by byte, Shift with them, hex digits type over, Tab by field, Return opens, ⌘C, ⌘V |
| Document tab | Shows it; middle click closes. Double click keeps a preview's tab, and fills the window with any other or puts the panes back | Reorders, or splits the view | ⌃Tab |
| Pane title | Focuses. Double click fills the window and puts it back | Docks at any edge, with the new place shown first | ⌥ and its number |
| Pane tools (`bar::pane_tools`) | One row under a pane's title: what acts on what is picked at the left, what acts on all of it at the right. `bar::said` puts dim words among them | | Tab |
| Tools of a bar (`bar::tools`) | What does not stand whole in the left end is left out, and an arrow after the rest opens all of it under the bar | | Tab |
| Strip of tools (`bar::strip`) | What does not stand whole in its height is left out, and an arrow under the rest opens the others beside it. The arrow is lit while one of them is in hand | | Tab |
| Inset (`pane::inset`) | The pane's 8 points round words and buttons that are not rows | | |
| Two documents side by side (`Pin::Half`) | A title over each: its cross, or a double click, shows one alone. A part that is only seen is drawn in `keys::seen`, where no key and no button reaches it; it still scrolls | | |
| Splitter | Double click gives both sides their usual size | Sizes, and catches at usual sizes | Arrows when focused |
| Graph node | Selects, Shift adds. Double click its title renames it, its picture opens it | Moves the picked ones | Tab goes along the lines, arrows move, F fits, ⇧A adds, Delete |
| Graph dot | | Joins two nodes; off a joined one, takes the line away; onto nothing, adds a node there | |
| Graph line | Selects; double click bends it | A bend moves | Delete takes it away |
| [Timeline](#the-timeline) | Goes there, or picks | Moves, trims, scrubs | Space, K, J, L, `,` and `.` |
| [Strip of bars](#the-strip-of-bars) | Picks a bar | Picks as it goes | Left and Right a bar, Home, End |
| [Sweep of places](#the-sweep) | Picks the place | Moves it, and answers the drag as one | Left and Right a place, Home, End |
| Stage: a picture looked round | Answers where, so a screen can pick what is there | Turns it; the wheel goes nearer | Arrows turn, `+` and `-` go nearer and further |
| Second picture (`inset::Inset`): the same thing from somewhere else, in a corner of a large one, with its name over it | Its button makes it the large one | Turns it, as a stage | |
| Flat picture (`easel::Easel`): one that is painted on | Answers the pixel, for the tool in hand | The tool's; with Space or the middle button it moves the picture | The wheel zooms on the pointer; `+` and `-` zoom, the arrows move it. A screen with no tool in hand moves it on a drag (`View::slide`). `Mark::Wires` draws lines one pixel wide over it, `Mark::Rim` a line 2 wide or in dashes, `Mark::Wash` faces in one tint, `Mark::Tints` faces in colours, `Mark::Dots` points 3 across, or 7 when they are picked, `Mark::Line` the line that is being drawn |
| [What a picture lies on](#what-a-picture-lies-on) | | | |
| Curve value: its line and its number | On the line opens the curve under it | On the number scales the whole curve; Shift finer | Return opens, Up and Down scale |
| A day as a line (`day::DayLine`): the sun's height over the hours, on a sky as light as it is then | Sets the hour | Sets the hour, by five minutes | Left and Right a quarter of an hour |
| Fog as a curve (`haze::HazeLine`): how much is hidden by distance, over its colour, with a dashed line at how far you see | On a handle, takes it | Moves where a fog starts, or where it is full and how much it hides; the dashed line moves all of it | The arrows move the handle in hand; Shift is finer |
| [Over a picture](#over-a-picture) | | | |
| Small card: a pane's picture, its name and a note | Picks it | | Return |
| Picture with one line below it (`Card::swatch` or `Card::named_swatch`) | Picks it | | Return |
| Card to choose by (`Card::choice`): a small picture, a name and what it does, in one row | Chooses it | | Return |
| Card of a set (`Card::member`): a card with a box at its right that shows membership | The card picks it, the box puts it in or takes it out | | Return on the card, Space on the box |
| Card of hardware (`Card::drawn`): the same, with a [device's picture](#devices) in the place of its icon | Picks it | | Return, and the screen's own number |
| Level by its picture (`card::Shot`): the picture cut to 16 by 9 and never stretched, its name as a link, a small dim line; `alone` is the picture by itself, `pick` is one of a grid to pick from, on a face that says whether it is picked, with a tag in the picture's corner | Opens it | | Return |
| Game (`things::Thing`) | Picks it. The action at the right runs its next step | The tooltip holds the path and any details that do not fit beside the name and state | Return runs the next step |
| The heads of those columns (`things::heads`), and a group's name with a note (`things::group`) | | | |
| How something stands (`things::Dot`): good, busy, waits, care, bad or off. The words beside it say the same | | | |
| Banner (`things::Banner`): what is going on or went wrong, how far, a line about it, a note and its buttons | The buttons do it | | Tab |
| Level card (`things::Level`): its picture, its name and its state. `things::Grid` says how many stand side by side, by the longest name, so that a name is not cut while there is room | Picks it | | Return |
| Link row (`start::Link`) with an icon and its keys on the right | Runs it | | Return |
| Section line of a page (`start::section`, `section_note`, `section_link`): a title on a band, with a note, a link or tools at the right | The link does it | | Tab |
| What waits for an answer (`start::Want`): an icon, its words, a note, its button and a second, quieter one | The button does it | | Tab |
| Under way (`start::Running`): its words, how far, a bar, and a cross when it can be stopped | Shows it; the cross stops it | | Tab |
| Getting started card (`card::topic`): a picture with one name line and one caption line. A picture and the plain face occupy the same space | Opens its guide | | Return |
| Recent work (`start::Was`) with a thumbnail, name and time. Wider rows add the package and what changed | Picks it | The tooltip includes the kind and full details | Return, Up and Down |
| A step (`start::step_open`): its number or a tick, its words, and what it asks for under them | | | |
| What is new (`start::news`): its name, a line, one link and a dot until it was looked at | The link does it | | Tab |
| Words that tell how (`prose::say`, `head`, `step`, `notes`, `names`): a paragraph with names in bold and keys in caps, a heading, a numbered step, notes in a box, names with what they are | | | |
| A table of keys (`prose::keys`): the keys that do it, and what they do | | | |
| A first step (`prose::step_cards`): a picture, its number or tick, what is done and one button; the next one stands out | The button goes there | | Tab |
| Something to make (`prose::make_cards`): a picture, its name and a line, **Read** and **Try it** | Picks it; the links open its page and its editor | | Tab |
| What opens, or is needed (`prose::thing`): an icon, a name and a note, under it where there is no room beside it | | | |
| A few to take one of, in a narrow box (`offer::offers`): each its name, how it stands and one button, with a line between. A spinner or a bar says that it is on its way | The button goes there | | Tab |
| The splash (`splash::Splash`, 620 by 330) | | | |
| [History](design/history.md) entry (`moment::Moment`) with a thumbnail or icon, a sentence, who and when. A dot marks work waiting or unsaved and a gold diamond marks a save point | Picks it | Right click opens its actions | Return, Up and Down |
| Before and after (`compare::Compare`): a picture with a line across it, side by side, or one after the other. `Sight` keeps the line and the zoom, `Ghost` is the box of a thing that moved. The divider starts at 44%. Each source covers its own well, with a 4 pt gap in side-by-side mode. Fit shows the full source. `show_labeled` can place names at the bottom | Changes the one that is up, with reduced motion | The line; near, the picture | Left and Right the line; `+`, `-` and `0` the zoom |
| Two waves on one scale (`compare::waves::waves`), each with **Play** | Plays from there | | Return |
| A text before and after (`compare::text::lines`), in two columns or one | A fold opens its lines | | Return |
| A value before and after (`delta::Delta`): its name, both, a small bar for a number with a scale, and its own **Restore value**. 28 high | The button does it | | Tab |
| One of two ways (`either::Either`): how it is and how it was, each with a picture | Picks one | | Return |
| The strip of time (`when::When`): a mark for each thing done, days, save points, and the current position. 44 high in a 60 pt band | Goes there | Follows | Left and Right, Home, End |
| Key or curve point | Selects | Moves; Shift holds one axis | Arrows; K adds a key |
| Brush in the World | One dab | One stroke | `[` and `]` size, ⇧ with them strength |
| Gizmo | Selects its axis | Moves on it; ⌘ snaps | G, R, S, then X, Y, Z and a number |

### The game's own pictures

A card for a kind of thing, not for one thing, has the game's own picture
(`game_art::GameArt`). It is read off the person's disc on a worker the first
time a card asks (`App::game_art`, `app/object_pictures/kinds.rs`) and kept with
the pictures of the Library in the cache folder. In the browser the page's
worker reads it and the browser keeps it
([web-editor.md](../studio-web/web-editor.md#the-games-pictures)). Where the game
has each, and how it is cut and framed, is `crates/tools/tag-pictures`
(`art.rs`). None is in the repository, a package or the build.

| Kind | Picture | From |
|---|---|---|
| Sound | Two loudspeakers | `player_profile\edit_profile`, 2 |
| Voice line | A headset with its microphone | the same, 3 |
| HUD | The Chief's helmet | the same, 1 |
| Film | A television with subtitles | the same, 5 |
| Game type | The seven game types' marks | `variant_settings\edit_variant`, 3 |
| Vehicle, weapon | The Warthog, the battle rifle | their models, drawn as the Library's are |
| Colours | The Warthog's paint | `warthog\bitmaps\chassis` |
| Level, building, sky | Coagulation, Zanzibar, a dark sky | the pictures of levels in the menus |

With no disc, and while one is read, the card has its kind's small icon in the
middle of the plain face. A card of one vehicle, weapon or
picture has that until its own picture is there, never another's
(`GameArt::of`).

### Steps

A script read as steps, over its text. The page says what the steps are and does
what is asked, so a level's scripts and the game types draw theirs alike. Code:
`crates/apps/studio/src/ui/kit/steps.rs`, `crates/apps/studio/src/ui/kit/step_card.rs`.

| Part | Is |
|---|---|
| `views` | The bar's **Text**, **Events** |
| `over` | The steps over the text, with a header between them and an edge to drag |
| `StepList` | The cards and the buttons that add one. It keeps the step in hand |
| `Asked` | What the page is to do: put a value, take a step out, add one |

### Steps past a stop

`held::steps` is the bar's **Carry on**, **Step over**, **Step into** and **Step
out**. The page gives the reason they are off, which is their tooltip. Code:
`crates/apps/studio/src/ui/kit/held.rs`.

## Choices

`choice.rs` holds what a person picks by looking. The short film pages use all of them.

| Part | What it is | Height |
|---|---|---|
| `Card`, `cards` | A picture with its name under it, in rows across a pane. One out of sight is not drawn. A drag off it carries it | Picture and 22 |
| `Line` | A name, what it does under it, and its key at the right | 44 |
| `Shape` | The shape of a picture in its own proportions | As given |
| `Said` | One take of a line: play, its loudness, its length | 28 |
| `Film` | A video in a list: how far it is, or **Play** and where the file is | 66 |
| `frames` | Pictures side by side in time. Those not made yet are dark | As given |
| `spoken` | The words that are said over the foot of a picture, the one said now in gold | A line of title text each |

## The grid

Cells in columns that say one thing of many rows: a model's looks and its
damage. Code: `crates/apps/studio/src/ui/kit/grid.rs`. The page keeps a
`Cells` (the cursor, the box picked, what is open) and gives a `Grid` its
headings and a way to ask for a cell; the grid answers one `GridHit` and
changes nothing.

| Part | Rule |
|---|---|
| Answer | One for the whole box: the page stores it on every cell of `Cells::picked` in one undo step |
| Cell | Words, a dim note at its right, a mark at its edge. It takes words, one of a list, or nothing |
| List | Opens under the cell with a search; Return picks the first that fits. In a cell with a number, or that takes one, a number typed there is stored |
| Number | Dragged, from end to end in 200 points, Shift ten times finer; answered once, when let go |
| `ON_NOW` | The fill of a cell that says what the picture shows |
| Gold edge | Something is wrong with the cell; its tooltip says what |
| Held columns | The first ones stay while the rest go along |
| Tab | One stop, the cursor's cell. Up from the first row is the headings |
| Keys | The page leaves its own bare keys alone while `Cells::has_keys` |

## The bytes

The bytes of anything, each in an ink its page gives. Code:
`crates/apps/studio/src/ui/kit/hex.rs`. The page keeps a `Caret` (the byte it
is on, the range picked, which digit is next) and gives a `HexGrid` a way to
read bytes and to say how one looks; the grid answers one `HexHit` and
writes nothing.

| Part | Rule |
|---|---|
| Row | An offset of six digits or more, 16 bytes or 8, then their letters |
| Ground | Picked, then found (gold), then changed (blue) |
| Caret | The outlined byte. The line under it is the digit typed next |
| Tab | Goes by field while there is one, then on to the next part of the window |
| `hex::width` | How wide it is, for a page that shares its room out |
| `hex::colours` | What each ink is, two to a row |

## Devices

`kit::device::Model` is the picture of a device wherever one is shown: a card,
the Devices page and the VR page.

| Part | Takes | Draws |
|---|---|---|
| `Model::new(kind, code).plate(ui, fonts, at, [w, h], bright)` | The kind of device and its exact model code | Its picture whole, in its own proportions, on a flat lighter plate; `bright` under 1 for one that is away |
| With no picture of that very model | | The maker's mark on the same plate. Never another model's picture, and never a drawing |
| `stages::line(ui, id, stops, width)` | A name, a time and a `Mark` for each stage | Something under way as a line of ticks. In a narrow place only the stage that matters has its words |
| `Button::big()` | | The one large button of a page |

Sides: 112 on the Devices page (64 where it is narrow), 20 in a menu and the
toolbar. Where each picture comes from is in
[Devices](design/devices.md#a-devices-picture).

## Over a picture

`marks::Over` (`crates/apps/studio/src/ui/kit/marks.rs`) draws on a stage's
picture, in places from 0 to 1. None of it takes a click: the stage says where
that was, and `bones_at` and `on_handle` say what is there.

| Mark | Is |
|---|---|
| `outline` | 2 points of accent round what is picked, 1 of grey round what the pointer is over |
| `bones`, `points` | `tokens::BONE`, `tokens::POINT`. A point says its name when the pointer is near, or it is picked |
| `skeleton` | A character's bones, each a long white diamond from the joint that turns it, 1.25 thick. A joint is 7 across and 20 to hit, filled once it has moved. The picked one is in the accent |
| `landmarks` | Points a camera found, joined in their order with a ring round each: white, or gold and dashed where they are a guess |
| `handle`, `held` | A diamond 10 across on a line to what turns to it, 20 to hit. A gold square round a hand or a foot that stays |
| `mesh` | The mesh worked on: its edges in `tokens::MESH_EDGE` and one pixel of the screen wide, those of what stands round it in `tokens::MESH_AROUND`, a face picked in `tokens::MESH_FACE`, an edge picked 2 thick and a corner 7 across in the accent, the edge under the pointer in the link's blue |
| `wash`, `dashed`, `dots` | Faces filled in one colour, so that the picture shows through. The lines round what else lies where the picked faces do, in dashes of 4. Points that are picked, 7 across |
| `arms`, `rings` | Three arms or rings in the axes' colours, 2 thick and 14 to hit, the one taken in gold. Arrows move, square ends size. `arm_at` and `ring_at` say which is there |
| `trace`, `square` | A line through places, broken where one is out of sight: a way something goes, or dashed the edge of what fades. A square to pull a size by |
| `boxed`, `brush`, `measure`, `lines` | The box being dragged, a brush's edge where it lies, a gold line with its length on the plates a flat picture's distances have, beside the part of it that shows, and lines in a colour of their own: `tokens::BUMP_BODY` for what a thing moves by, `tokens::BUMP_SKIN` for what shots hit. `off_lines` says how near they are to a place |
| `said` | A line about what is picked, after an icon, in a chip at the foot on the left |
| `divide`, `level`, `scale`, `title` | Two pictures of one thing with a line between them, 3 wide and 14 to hit: upright with the name of each at its top, or level with the name of the lower one on it. `on_line` and `on_level` say whether the pointer takes it, `along` and `down` where to. On an easel the lower picture is `easel::Mark::Under`. What a picture's colours go from and to, in a chip at the foot on the left. What it is a picture of, at the top on the left |
| `health` | 20 high: a name, a bar 40 by 4, what is left. Green over half, gold under. They never lie on each other |
| `hint`, `facts`, `count` | Flat chips: what a press does at the top left, what is picked at the foot, how big it is at the right |

## A run

G, R or S moves, turns or sizes a thing with the pointer and no button held.
`run::Run` (`crates/apps/studio/src/ui/kit/run.rs`) has its keys, over the
value `mesh_edit::Modal`, so they are the same wherever something is taken:

| Where | What begins it | Keeps it to |
|---|---|---|
| The [World](editor-scenario.md#blender-keys) (`viewport::modal`) | G, R, S, the pie, and X, Y or Z with a tool in hand | The world's X, Y, Z |
| [Rig](design/rig.md) | G and R, and X, Y or Z with a tool in hand | The bone's, or the scene's. A held hand goes by the scene's |
| [Clip](design/animation.md#clip) | G, R, S, and X, Y or Z with Move or Turn in hand | The bone's. A held hand goes by the scene's |
| A model's [Wrap](design/model.md) | G, R, S | X across, Y down |

| Key, once it runs | Does |
|---|---|
| X, Y, Z | Keeps it to that axis; the same key frees it. On a bone Shift leaves that one axis alone |
| A number, `-`, `.`, Backspace | An exact amount |
| Another of G, R, S | Goes over to that, from where the thing stood |
| Return, or a click | Keeps it, in one step of Undo |
| Escape, or the right button | Takes it back |

It has every key until it is over, and what began it is not read twice. A click
ends it as the button comes up, so what lies under the pointer is not picked as
well. `run::Carry` is one on what stands in a picture with a camera: it makes
the matrix that a drag of the handles would have. The foot of the window says
`run::HOW`. A model's Shape and the level's mesh read its axes and its number
by `run::axes` and `run::typed`.

## A flat picture

`card::picture` supplies the square backing, border, crop and texture
placement. It also draws fixed-height loading and failure surfaces.
The About and Problems photo uses `card::captioned::Captioned` for the
same fitted picture with a caption band.

`Flat` (`crates/apps/studio/src/ui/kit/flat.rs`) is a picture with parts that
are taken hold of: a HUD, a menu. The page describes the parts (a box in the
picture's pixels, a name, why it can't move or be sized), keeps a `View` (the
zoom, the pan, whether it snaps) and does what each `Hit` asks.

| Hit | From |
|---|---|
| `Pick` | A press, Tab, Escape. Again on the same place picks the part beneath |
| `Put` | A drag of the part or of a grip: whole boxes as it goes, `done` with the last |
| `Nudge` | An arrow, with Shift by ten; with Option it sizes. `again` while the key is held |
| `Open`, `Menu` | A double click or Return; a right press |

A drag snaps to the edges and middles of the other parts, of the frames and of
the picture. The wheel and a pinch zoom, a middle drag or Space pans, F fits
and 0 shows its own size.

## What a picture lies on

`Unwrapped` (`crates/apps/studio/src/ui/kit/unwrap.rs`) draws how a picture
is laid on a model, over that picture on an `easel::Easel`. The page reads it
with `bitmap_edit::unwrap::Unwrap`
([picture-document.md](../../tools/bitmap-edit/picture-document.md#how-it-lies-on-a-model)),
gives the lines in the picture's pixels, and puts `marks` on its easel.

| In `Ways`, kept by the page | Its switch, in `tools` and `pick_tools` |
|---|---|
| `lines`, `every` | The outline, round each piece or round every face |
| `look` | The picture, squares in its place, or each face coloured by its stretch |
| `picks`, `whole` | A press picks a face, or the whole piece it is in |

A page where a press picks a face anyway leaves `pick_tools` out.

Its lines are one pixel of the screen wide however near the picture is
(`touch::hair`). What is picked has a tint (`tokens::MESH_FACE`) and a white
line 2 wide round it. What the pointer is on, here or on the model, is gold
(`MESH_UNDER`). `shares` is what else lies where the picked faces do: half the
tint, with a dashed line. The page draws the same on its model with
`marks::Over::wash` and `lines`.

`PieceCard` (`crates/apps/studio/src/ui/kit/piece.rs`) cuts each wrap
piece out of its picture. The compact card measures 44 × 62. Vehicle
cards use 68 pt of art with two lines for name, coverage, face count and
sharpness. Weapon cards use 46 pt of art with a single sharpness caption
in a 65 pt row. A count at the top right shows how many pieces share
the same place. Above 600 faces the picture shows their bounding box.
A press picks the piece. The stretch ramp measures 128 × 10 in the
main view and 110 × 10 in the second weapon view.

## The timeline

One part, in Effect, Clip, Lips, Cinematic, Sound and Skybox. A screen gives it tracks and
says what may be dropped. It never draws its own.

```text
 28 tools    start play end repeat  Speed | key snap split | [Clips|Curves] [Seconds|Frames]      fit
 20 ruler    4.90 of 13.70 s    |0 s   |1 s  ===range===  V playhead              |end, dark after it
 20 track    > icon name  note  |[ clip      ][ clip     ]    <> key       |mark
```

| Size | Points |
|---|---|
| Names | 196 by default, 160 for sound and 126 for `Span::film`. The rail drags 120 to 480 by their edge, in the ruler or at any track; a double click puts them back |
| A track, a clip in it | 20, 18. Film uses 24, 22 |
| A curve or a wave opened | 40, drags 20 to 160 |
| A key | 9 inside a 10 pt square |
| Ruler | Lines 8 and 4 high, names at least 40 apart |
| The name's strip of a clip with a waveform | 14, over the waveform |
| A clip with a picture | Its track is as tall as the screen says (74 on Cameras). The picture fills it, with the name and the note at its foot |
| Fade and trim ends | 6 wide inside the clip |

| Colour | Track |
|---|---|
| `3a668f` | Camera |
| `4a7343` | A character or thing moving |
| `80632f` | Speech and words |
| `2f7067` | Sound and music |
| `8a5230` | Effects |
| `746a2a` | Light |
| `8a3c36` | Script and events |
| `5a5a63` | Titles |
| `66508c` | The face |
| `4d5f87` | A part of a model |

A clip with no length is a moment, and its name is beside it. A track's
curves have one colour, or one each: X, Y and Z of a turn or a place. A track of
a colour is painted in it along its lane (`Track::washes`).
Keys are gold diamonds, a picked one white. The playhead is one white line
through every track. Picked clips have a white edge.

| Gesture | Does |
|---|---|
| Click, drag the ruler | Goes there, scrubs the picture and the sound |
| ⇧ drag the ruler, I, O | Sets the range that plays and repeats |
| Click a clip, box, ⇧ click | Picks |
| Drag a clip, its end, its top corner | Moves, trims, fades. It catches on clips, keys, the playhead and whole seconds; ⌘ lets go |
| ⌥ drag | Copies |
| Drag to another track | Goes there, if that track takes it |
| Double click a clip | Opens what it plays |
| Double click a track's empty part | A key or a clip there |
| Click a name, its triangle | Picks the track, opens it |
| Drag a name | Reorders |
| Hover a name | Mute, only this, lock |
| Wheel, ⌘ wheel, middle drag | Up and down, zooms on the pointer, pans |
| Right click | Split, trim to here, copy, paste, delete, close the gap |

A timeline of a day (`Clock::Hours`) counts from 0 to 24 and has the hour at the
right of the names.

A `Span::sweeping` timeline is for sound. A clip there has its waveform
(`Clip::wave`) under a strip with its name.

| On sound | Does |
|---|---|
| Drag over a waveform or an empty lane | Picks a stretch of time (`Span::stretch`) on every track it passes |
| Click there | Puts the playhead there and picks the clip |
| Drag an end of the stretch, ⇧ click | Takes that end, or the nearer one |
| Drag the strip | Moves the clip, and up or down to another track (`Span::rows`) |
| Left, Right | The playhead or the picked clips by 0.01 s. With ⇧, the end of the stretch |
| Escape | Puts back what is in hand |

| Key | Does |
|---|---|
| Space | Plays and stops |
| Home, End | The start, the end |
| `,` and `.` | One frame back, one on; ⇧ is ten |
| J, L | The key or edge before, after |
| K | A key on the picked track |
| ⌘B | Splits at the playhead |
| Up, Down | The track above, below |
| Left, Right | The clip before, after |
| ⌥ with arrows | Moves what is picked by a frame |
| M | Mutes the track |
| F | Fits what is picked; ⇧F all of it |

**Curves** shows the picked tracks' curves together, with numbers at the left.
Drag a point; its handles show when it is picked. Smooth, straight, held and
eased are in the right click menu.

Time shows as the screen's own: seconds for Effect, Sound and Cinematic, hours of a day for Skybox (`Clock::Hours`), frames for a
Clip, milliseconds for one frame in the Profiler. The game runs 30 a second and
everything lands on one of them but there.

## Empty document area

The document area uses a centred column up to 576 points wide. `start::Quick` draws a 36 point command search field and 32 point actions, with their key caps. `Shot::recent` puts a level picture over its name and caption inside one border. Cards and actions wrap in a narrow document or scroll when they are taller than it.

## The strip of bars

One value a frame, the newest at the right, with named lines across. Code:
`crates/apps/studio/src/ui/kit/chart.rs`. The page keeps which bar is picked.

| Bar | Means |
|---|---|
| Its own colour | Under the first line |
| Gold | Past the first line |
| Red | The page marked it: a hitch |
| A red cap | It goes past the top |
| A shade behind it | Some before it are missing |

With more values than there is room for, a bar is the longest of those it stands for,
and its tooltip says of how many. Values are in ms (`Chart::show`), or in a unit the
page names (`Chart::show_in`: the physics pane's speeds).

## What follows the running game

The game answers when it likes, also between the press of a button and its
release. So its contents and status, never moves what is under it.
Code: `crates/apps/studio/src/ui/kit/live.rs`.

| What changes | Rule | Part |
|---|---|---|
| How many rows it has | The list has a height of its own and scrolls. With no rows a line in the same room says so | `live::list` |
| How many rows, with nothing under the list | It has what is left of the pane | `live::list`, `live::rest` |
| A message: it did not answer, a value is old, a thing has left | One line at the top of the pane, empty when there is nothing to say. Of several it shows the worst, says how many more there are, and has them all in its tooltip | `live::above`, `live::note` |
| A part that comes and goes: a load, what a thing touches | It has its room all the time | `live::room` |
| A number not read yet | Its line stands and says so: **Not read**, **not reported** | |
| A chart with no bars yet | It stands empty | |
| Fields that differ from thing to thing | They are last, under the buttons | |
| A word in a bar: **Measuring, 9 s left** | It is last in the bar | |

What you do may move things: a fold, another choice, a thing picked or let go.
So may a game that starts or stops, and the first answer of a page that said
there was none.

Tests: `ui::kit::page::live` draws a list with 0, 1 and 30 rows, with and
without a note, and finds the buttons under it at one place. Each pane that
follows the game has such a test of its own.

## The plot

`plot::Canvas` and `plot::Stroke` paint sampled traces for the kit plot,
function curves, sculpt falloff and Director pace. Screens supply values
and their domain-specific marks. Sound and tag previews share the signed
peak band in `waveform::Band`. Its playback painter draws the selection
and playhead over the same bounds.

One measure against steps or time, as a line with round values at its left. Code:
`crates/apps/studio/src/ui/kit/plot.rs`. The page keeps which point is picked;
Left, Right, Home and End go along it. `Plot::show_steps` numbers the steps,
labels the selected sample and scrubs while held. `plot::Legend` identifies
the line, uncertainty band and extra samples when present.

| Mark | Means |
|---|---|
| The line and its dots | The measure. With no room for a dot a point, only the last has one |
| The band | How far either way each point may be off |
| Small grey dots | What else was measured there: a step's tries |
| A gold dot | The page marked it |
| A named line | Even, or a goal |

A plot has one scale. Two measures are two plots, or a switch over one.

## The sweep

Places one after another in a plane, each facing a way, seen from the side: what a
camera passes as the one it follows looks from straight down to straight up. Code:
`crates/apps/studio/src/ui/kit/sweep.rs`. The page gives the places and keeps which is
picked; the part keeps only the drag.

| Mark | Means |
|---|---|
| A dot with a short line | A place, and the way it faces |
| White, larger | Picked |
| Red | Something is wrong with it |
| Green | Its position between two places |
| A gold cross | 0, 0, with its name |

A press picks a place and a drag moves it, in the fit of the press until it is let go.
Left, Right, Home and End go from place to place, Up, Down and the wheel on through
them, and Shift with an arrow moves the one picked by a tenth of the step between two
lines.

## The controllers

Both controllers of a headset, with what each button does beside it. Code:
`crates/apps/studio/src/ui/kit/pads.rs`. A press on a button or on its words
answers by its place in the list the page gave, and the page keeps what is
picked.

| Button | Means |
|---|---|
| Filled, blue | Picked |
| Filled, gold | It waits for a press on the controller |
| A white edge on its words | It was changed |

Where both do not fit side by side, the right one stands under the left.

## Tag forms

- One value column. Every field starts and ends at the same place, 440 wide:
  numbers, choices, references, flags and colours. Several numbers in one
  field share its width equally.
- A number's unit sits at the right inside its box: °, ° a second, units,
  units a second, seconds. A field with a known range fills as it rises.
- A coloured rail down the left holds a section or a list together. A list
  inside a list has its own rail inside the first, 8 further in, and takes 8
  off the label, so the values stay in line. The path at the top says the same in words (Warthog,
  Vehicle, Seats, warthog_d), stays while the form scrolls, and each step is
  a click back. A right click on a step, or the menu key or ⇧F10 on it, lists
  the ones beside it, where the screen gives it a list (`form::crumb_row`).
- Flags use a bordered list (`ui/kit/flags.rs`), with the whole row to
  click and two to a line where their names fit. Up to ten named flags
  are shown together. A longer list starts compact, with up to eight named flags
  in definition order. Every named flag that is on or changed is included,
  even when that takes more than eight. The vehicle form asks for six
  names and each seat for four, with the same rule for active or changed
  flags. Turning one off keeps it in place
  until the list is opened or closed, or the tag is left.
- **Show all** opens the list and the count beside it includes every bit
  that is on. **Show fewer** restores the compact view. Unnamed bits sit
  at the end of the open list. Both states share the same top edge.
- The open list has a search well. It marks matching words in the flags
  and accepts bit numbers such as `bit 7`. A letter starts a search from
  the focused list if Studio leaves the key free. Return flips the only
  match or moves to the first of several. Escape clears the search, then
  closes the list. The flag rows and fold stay on the same arrow path.
- A reference fits its kind's icon, short name, open, pick and clear on
  one line. The tooltip and drag carry the full path. Pointing at it also
  shows the picture, facts and what uses it.
- A data field uses the same value well. A fallback byte preview uses muted
  ink after the size. String data opens a searchable list below the well.
  A field or list with an editor shortcut keeps its tool at the trailing edge.
  [Tag data fields](tag-fields.md#data-fields)
- A position with a direction (a camera, a marker, a bone, a joint) has **Steer in 3D**. It
  shows the thing from outside and through it; rings turn it and a drag or a
  controller moves it. Return keeps it, Escape goes back. The rig is
  `ui/kit/steer.rs`: it is drawn over a stage, answers how far it was moved
  or turned, and holds no value of its own. Tab goes to the thing and to a
  knob on each ring, and the arrows do what a drag does; Shift is finer. A
  thing that turns only some ways has only those rings (`Rig::turns`).
- Its dialog takes a [controller](#a-controller) from the pictures under it.
- A changed field has a blue bar at its left and its old value after it. A
  click on the old value puts it back.

### A controller

One part flies every picture (`ui/kit/pad.rs`): the World, Cinematic, the
Preview, Model, the clip and the rig, Effect, Material, Picture and Lips.

| Input | Does |
|---|---|
| Left stick | Ahead, back and to the sides; in a picture that does not slide, nearer and further |
| Right stick | Looks round |
| Triggers | Down and up |
| Bumpers | Slower and faster |
| A, or Cross | Goes to what is picked, or shows it whole |

- The picture in the part of the window with the keyboard has it, else the
  one that had it, else the first (`pad::Turns`). None has it while a menu or
  a dialog is open: **Steer in 3D** reads it for itself, there and in the World
  (`steer::pad`).
- Its buttons are listed at the picture's bottom right while it is used and
  for 4 seconds after.
- A stage answers it with the mouse: `StageHit::turn` and `nearer` have both,
  `slid` and `picked` are the controller's. `Stage::show_as` says what it does
  to the picture (`pad::Does`), or that it has nothing to do with it.
- `src/pads.rs` fills Dear ImGui's gamepad keys while something asks
  (`pad::want`), in the native build with Studio's window in front. A game
  reads the controller itself, so while one is being played on this machine
  the controller is the game's; one at rest or paused leaves it to Studio.
  The browser build has none.
- While a game is played in Studio's window with the Free cam, the controller
  flies the camera until it is handed over, by Menu (Options, Start), by the
  View list over the picture or by the command pane
  ([Input](game-view.md#input)). The card then always shows who has it and
  which button hands it over (`pad::share`).
- A stick sends no window event. One at rest is looked at with the frame that
  is drawn every 100 ms anyway, and one that is over draws every frame
  ([redraw](agent-api/agent-api-perf.md#redraw)).

### Lists of entries

A tag block has one title bar and the fields of one entry in the same
box (`ui/kit/list/title.rs`, `fields/block_bar.rs`). The name folds the
box. **Add** and **More** stay on the right. **More**, a right click on
the bar and a row's context menu offer the list and entry commands.

| Entries and space | Where to pick |
|---|---|
| None | The title says **None** and has **Add**. No body |
| One | The number and name are plain text |
| 2–40, at least 720 pt wide, outside other entries | A 226 pt side beside the fields. Drag its edge to resize it for this list. It stays in view, scrolling after 12 rows |
| Longer, narrower or inside an entry | The title holds a searchable drop-down, previous and next arrows and the position. The fact gives way first, then the position, then the name shortens with its full text on hover |

Resizing keeps the pick. An edit that crosses 40 keeps the layout until
the next opening. On the side, a wheel gesture stays with the list. A new
gesture at the end can scroll the page.

- Up and Down change entries, Tab goes to the first field. Type on the
  side to jump by name. Enter or Alt+Down opens the drop-down.
- The drop-down uses the kit combo's search (`ui/kit/field.rs`). It opens
  at the current entry, at least 440 pt wide where space allows, with up
  to nine rows. Only visible rows need names. Searching reads more entries
  each frame and shows the matches so far, with their count. A plain
  number puts that entry first. Arrows, Page Up, Page Down, Home and End
  move the highlight. Enter picks, Escape leaves the fields alone.
- Both places use the rows in `ui/kit/list.rs`. Each shows the index,
  name and one fact. Click to pick and close. Shift extends a range
  through matches and Command or Ctrl toggles an entry, keeping the
  picker open. The title says how many are picked.
- Drag a grip in the unfiltered order to reorder the selection, or drop
  on a compatible list's title to copy. Moving or deleting entries
  updates index fields in the same undo step. Sorting the table leaves
  the stored order alone.
- The HUD's Pieces pane uses `BlockList::show_rows` with its own tools
  and scrolling list.

### String IDs

A name the game matches by (a seat's label, a marker, an animation) is a string
ID field (`crates/apps/studio/src/ui/kit/string_id.rs`). Typing finds names in
use; a new one is offered as **New string**. The field says how many places use
the name (**used by 9**). Its open icon shows the editor, which lists every name
with where it came from and its count, shows what uses it, and renames or merges
it everywhere at once ([string-ids.md](string-ids.md)).

The page gives the field the names that fit a text and hears what was asked:
use this one, make this one, open it. The field keeps what is typed, one for a
page of them (`Typing`).

### Picking a tag

The picker opens beside its field and starts in the search box.

- Results show as pictures or as a list, whichever was used last. Models turn
  slowly while pointed at. Sounds play while pointed at. Effects run.
- The kind menu lists only the kinds the field takes. A field that takes
  several starts on the kind it holds.
- **Matches**, **In this level**, **Recent** and **Favourites** are tabs. A tag
  from another map or game says so, and **Use** brings it in with all it needs.
- Pointing at a result shows it in the World at once. Escape puts back what
  was there.
- **None** clears the field. **Open** opens the tag and changes nothing.


### Everywhere, or only in this map

A tag belongs to every map that uses it. With a level open, an edit can also
belong to that level alone.

- **Edits apply to** says which: **Everywhere on this map** or **In every map**.
  It opens on the last choice for that level, and the choice is a menu, never a
  dialog. **Only here**, first in it, is for one thing on the level
  ([click-to-edit.md](click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)).
- A value set for one level has a gold bar and says what it is everywhere else.
  A blue bar is a change everywhere. Clicking the grey value takes the level's
  own value away again.
- The Library lists every level's tags, the open level's or the changed ones.
  A tag with values for this level has a gold dot in each.
- The row's menu moves one value from the level to everywhere, or back.

## Command pane

| Control | Behaviour |
|---|---|
| Cmd/Ctrl+K or Cmd/Ctrl+P | Opens a focused search under the toolbar. What was used last comes first, then [what the page wants](command-pane.md#with-no-words) |
| Search | The [command index](command-pane.md) ranks every kind in one list. Type a prefix to narrow it |
| Up, Down | Move one row |
| Page Up, Page Down | Move one screenful |
| Home, End | Mark the first or last row |
| Return or click | Open the row or run its command |
| Right-click | Show applicable actions and their keys |
| Cmd/Ctrl+Return or Cmd/Ctrl+click | Open a tag beside the front tab |
| Alt+Return | Show the tag in the Library |
| Tab | Search the tag's fields |
| Cmd/Ctrl+U | List the tags that use it across levels |
| Backspace in an empty field | Leave the tag and restore the previous search |
| Shift+Cmd/Ctrl+C | Copy the path |
| Cmd/Ctrl+Y | Play or stop a sound |
| Escape or click outside | Close the results. Escape from an argument form returns to the list |

`find::CommandPane` lays out only the visible rows of `Found`. The
[dialog](#dialog-commands) fits the list up to 860 × 520 pt. Each row
has an icon, a name with the matching letters picked out, a short kind
and location, and a shortcut for commands. Rows have no tooltip.

A ready picture takes space on the right. With no picture the list fills
the width. One line below the results gives the keys, the reason the
marked action is off or an error.

## What a conversation is made of

| Part | What it is |
|---|---|
| `markdown::show`, `markdown::show_as` | A text with heads, lists, tables, quotes, code and links. Half a text reads as what it is becoming, so one that grows never jumps. `show_as` sets the size and the line, and how many letters have come, the last of them still fading in. `markdown::code` is a code box alone, with its copy button |
| `talk::composer`, `talk::Say` | The box a message is typed in, three to ten lines tall, in a frame with the labels over it and a row under it. Return sends, Shift+Return begins a line, Escape leaves it and keeps the words. `talk::go` is Send or Stop |
| `talk::labels` | What goes along, in rows. Under the pointer the icon of one is a cross. A press takes it off. A picture shows itself, 72 by 48 |
| `talk::yours` | A message of the owner's, blue, as wide as its words and at most 310, at the right. It takes a press and a menu |
| `talk::Work`, `states::live` | What works now: the ring, one line that gives way to the next, and the seconds. Under it the last steps with what came of each, which are read and not pressed |
| `states::acts` | What can be done with an answer, quiet until it is pointed at. One that cannot be done is off with its reason. Where there is no room for the words the icons stand alone |
| `states::waits` | A message that waits its turn, over the box |
| `states::Choose` | An answer to a question, with its number and the key that picks it. A round mark where one is picked, a square one where several are |
| `states::Chat`, `states::Mark` | A conversation in a list: a dot or the ring, its name, what it is about and when, and a second line. Its dots button and the menu key open one menu |
| `states::who` | One who can answer, how it stands, and the one button that gets it ready |
| `states::newest` | Goes to the end of what is read further up, and says how much came |
| `talk::Gist`, `talk::steps`, `talk::step`, `talk::raw` | The line that is left of it, the steps under it on a rail, and one step's request as it was sent |
| `talk::card`, `talk::asks`, `talk::says`, `talk::actions` | A ground with a coloured top edge: a question or a warning, its words, and its buttons, which go under each other where there is no room |
| `talk::change_card`, `talk::head`, `talk::pair`, `talk::foot` | A change: what was changed, the picture before and after with a line to drag between them (`Wipe`), and what may be done with it |
| `talk::change` | A value before and after, under where it is |
| `talk::welcome`, `talk::suggestion` | What an empty conversation asks, and one thing to ask |
| `talk::picture`, `talk::large` | A picture among the words, at most 180 tall and never stretched, and the same one large |
| `motion::ring`, `motion::dots`, `motion::shine` | What turns while something works. Each asks for a frame only while it is in sight, and stands still with Reduce Motion |
| `motion::rise`, `motion::Ways`, `motion::Swap` | A thing that rises into place or folds shut, how far each of a page's things is on its way, and one line that takes the place of another |

The [assistant](assistant.md#the-panel) is made of them.

## Live previews

A tag's preview is the running game on a small test ground, not a picture. It
follows each edit as it is typed. Its light is the game's own, with
**Lit** and **No light** beside each other. Parts that replace each
other are one choice (**Turret**: chaingun, gauss, rockets, none); parts that only
come and go (wheels, a windscreen) have a tick each. The preview's tabs depend on the tag.

| Tag | Preview |
|---|---|
| Vehicle | **Drive**: click the picture and you are in it, with the real physics and readouts for speed, gear and wheels. E gets out, Escape gives the keyboard back |
| Biped | **Walk** as it, with its own weapons and speed |
| Weapon | **Fire** at targets at set distances, with damage and spread shown |
| Render model | **Materials**: the model with its textures; point at a part to find its shader. Region and detail choices |
| Model | **Damage**: shoot it, or slide its health down, and watch each part go through its states. Variants side by side |
| Collision and physics models | The shapes over the model, and a drop test |
| Effect, particle | Plays in a loop, at a chosen size and surface |
| Sound | Plays, near and far |
| Animation graph | The creature moves through the graph, the live state lit |


## Dialog commands

Use `kit::dialog::Dialog` in `src/ui/kit/dialog.rs` for every modal.
Keep the full ImGui label, including its stable ID. A caller supplies the
open flag, content and action. The flag also drives `shell.dialog` where
the screen exposes it. Returning true closes the dialog. A failed write
returns false and keeps the inputs for correction.

```rust
Dialog::new("Rename###rename").lead("Rename *Cairn*.").show(ui, &mut open, |d| {
    d.body(|| d.input("Name", "new-name", tip, "Name", &mut name, error.as_deref()));
    let off = name.trim().is_empty().then_some("Enter a name first");
    match d.action("rename", "Rename", false, off) {
        Some(true) => save(&name),
        answer => answer.is_some(),
    }
});
```

| Part | Layout and behaviour |
|---|---|
| Frame | Centred, 480 pt wide by default, 560 with `.report()`, 672 with `.creation()` and 760 with `.preview()`. The work area leaves 16 pt clear on each side. The square edge is 1 pt with a soft shadow. |
| Head | 32 pt high (28 for reports), 12 pt semibold title, Close at the right. The title, lead, body and footer note share a 16 pt inset. Stars in the lead mark a name in semibold. |
| Body | `body` scrolls between the fixed bands. Use `search`, `list` and `pick` together. Plain picks use 28 pt rows up to 252 pt of content. Edit rows use 36 pt. New, Open and report bodies start 12 pt below the head. New has a 156 pt rail with 36 pt rows. Open pairs 36 pt rows and 48 × 28 pictures with a 12 pt divider gap and a 312 pt preview. `editable_list` keeps the `new_row` name and any refusal together in the first row. `well` holds custom rows. |
| Form | `form` uses `form::dialog_row` for right-aligned labels in 104 pt, an 8 pt gap and full-width 24 pt fields on a 32 pt pitch. Starter pictures use 144 × 84 pt. `dialog::Choice` opens up to eight choices in place and longer lists in a grouped, searchable picker. `input` shows a refusal after leaving the field or trying to submit. `ask` adds a warning icon. `preview` places the selection and its detail side by side. `split_preview` adds a draggable divider for interactive previews. `panel` gives Saved entries and Keep the package in Git room for their tools and scrolling views. |
| Work | `working` estimates time left from completed steps and otherwise shows elapsed time. `progress` accepts a job’s own status line. `background` lets the user dismiss a job while it runs. Only **Stop** interrupts it. |
| Foot | A 48 pt band with a top rule. Reports reserve one extra point for the rule. `note` at the left, then a group at the right with the main action first, other actions and **Cancel** last. `action`, `actions` and `buttons` use the same layout. A destructive button has a red outline. An unavailable main action shows its reason beside the button and in its tip. |

The first input or search takes focus. Arrows move the selection while
the search keeps the caret. Return runs the enabled main action unless a
child popup owns the key. Escape or Close cancels. Tab stays in the modal
and focus returns to its opener on dismissal. A nested page can take
Escape to go back one step.

The Kit page has live short and long pickers, a form, a rejected name,
a destructive question, progress and a preview. Sizes and colours come
from `kit/tokens.rs` and the live values sheet.

## Checks

`every_studio_modal_uses_the_dialog_part` scans all Studio Rust sources,
including the kit, for a second modal entry point. Menus anchored to a
control use the popup parts.

`headless/system_sheet.rs` contains two checks. `studio_component_sheet_2x`
renders the kit at 2× and writes `studio-frame-shots/system-2x.png` under
the system temporary directory. Four strips meet at section boundaries.
Compare at native size with `system.png`. Both images are 2880 × 9080.
The fixture uses the kit’s fallback icons for missing photographs and a
sample ground behind the plates. The timeline and graph use live controls.

`studio_kit_layout_matches_drawing_at_both_scales` reads ImGui item rectangles
and the image quads in the window draw list at 1× and 2×. It checks button
padding, tool spacing, the width and pitch of consecutive rows, the menu
icon gutter, the trailing search icon, table headings, data rows and
both form columns.

The other 2× fixtures use the same directory and keep the 1× files.

| Test | Capture |
|---|---|
| `studio_menus_2x` | `menus-<menu>-1440x900-2x.png` for each heading |
| `studio_tag_page_2x` | `tag-page-1440x900-2x.png` and `tag-page-900x640-2x.png` |
| `studio_list_states_2x` | `card-states-2x.png` and `thumb-row-states-2x.png` |

- `studio_widgets_draw_through_the_kit` in `source_scan.rs` reports the file
  and line of each raw Dear ImGui widget call outside `ui/kit`. It ignores
  comments, quoted samples and test code. Native and browser sources
  follow the same rule.
- `ui/kit/raw.rs` counts raw strokes, words, progress bars, same-line
  placement and next-item widths. Each line in `ui/kit/raw_counts.txt`
  gives the file's remaining count and its reason. The count may only fall.
- `only_a_ramp_of_values_is_drawn_as_one` in the same file names the files that
  may draw one colour running into another, and `no_face_has_two_colours`
  refuses a pair of colours for a face in `tokens.rs` and `theme.rs`.
- `the_kit_and_screens_share_one_palette` checks the kit too. It rejects
  literal colour arrays, constructors and direct ImGui colour calls.
  `ui/kit/raw_colour_counts.txt` records the remaining data arrays and
  their reasons. Each count can only fall. `every_role_has_light_paint_and_contrast`
  checks the Light pairs and the kit's surfaces, text and ImGui slots.
- The kit owns headings and text styles (`words`), child panes and lists
  (`pane::window`), and popup surfaces (`popup_anchor`). The legacy theme
  count records modal callers that share those implementations through
  re-exports. Screen settings use measured `form::Settings` or `Property`
  rows. The bar's `ActionGroup` measures buttons and wraps them at the pane edge.
- Give a caller-supplied tooltip where the control is drawn, or name its
  source on that line with `// tip:`. `ui/kit/told.rs` tracks these call sites.
- A box means that a value can be changed. `ui/kit/never.rs` checks for
  empty choices and fields that can never be edited. Draw these with
  `field::Shown`. A field that is temporarily unavailable keeps its box.
- The headless checks also review folds, child windows and colours outside
  the tokens.

- A test walks the Kit page by keyboard and fails on a part that can't be
  reached.
- The Kit page's picture is taken for every state after each change to a part.
