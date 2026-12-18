# Studio tools and shared controls

Status: Built. Studio uses one set of controls for pages and tools.
Code: `crates/apps/studio/src/ui/controls.rs`, `crates/apps/studio/src/theme.rs`.
Switch: none.

| Guide | Covers |
|---|---|
| [Design standards](design-standards.md) | Pane layout, colour and field rows |
| [Interaction](design-interaction.md) | Menus, control states and motion |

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
| `controls::field_column` and `field_row` | Measure labels and units together. Stack the value underneath if it would be narrower than 120 pt. A data view uses `section_column` ([Data views](design-standards.md#data-views)) | Exposure, Play setup |
| `controls::action_group` | Wrap before an item crosses the edge. Use the button methods for commands and `item` for a measured chip, menu or switch. Pass its width without the gap | Key tools, Forge, Game setup, command preview |
| `controls::list_row` and `ListRow` | Give a choice one full-width hit area, its label `row_inset` (the control inset, 8) in from the fill on every state and on the row's centre line. Use `keep_open` for a picker with a separate Apply step | History, Play setup, Physics, Forge |
| `controls::option_row` | Size a menu or combo option from its text. Keep the full ID and the list row pitch at either density | Rules, Play, models, voices and VR |
| `controls::list_heading_space` | Reserve one row in a scrolling list for a heading with custom paint | Cmd+K sections |
| `controls::card`, `card_filling` and `card_filling_above` | Hold one group of controls that belong together on a panel ([Cards](design-standards.md#cards)) | Pose |
| `controls::dock::column`, `rail` and `corner` | Dock a column on the sidebar surface with its inner hairline, fold it to a 40 pt rail (the one rail, `theme::RAIL_W`), pin a bar in a corner of a stage ([Docked columns and stage corners](design-standards.md#docked-columns-and-stage-corners)) | Pose |
| `controls::scrub_bar` and `transport` | Scrub through frames or a sound in a 28 pt well; Play, Loop, the readout and the speed before it ([Scrub bar](#scrub-bar)) | Animation, Pose |
| `controls::thumb_row` | A two-line row with a 36 pt picture, a meta line, chips and a trailing command ([Thumb row](#thumb-row)) | the components page |
| `theme::group_header` and `controls::section_tabs` | Separate a group of controls or switch inspector pages | Pose channels, Environment |

`theme::Space` supplies the sizes. Read them through `theme::space()` at
draw time. For a list with thumbnails, give the row, height limit and
clipper the same pitch. Leave the thumbnail column in place while images
load.

| Dimension | Comfortable | Form (Tag data) | Compact |
|---|---:|---:|---:|
| Pane inset, horizontal × vertical | 12 × 8 | 12 × 8 | 12 × 8 |
| Control height | 26 | 24 | 22 |
| Row pitch with vertical gap | 30 | 28 | 26 |
| Horizontal × vertical gap | 8 × 4 | 8 × 4 | 8 × 4 |
| Section gap | 8 | 8 | 8 |
| Horizontal inset for a secondary button | 8 | 8 | 8 |

Give each control area one inset. A pane supplies it even when the host
strip has zero padding. Draw the first heading or button directly at the
content origin. Use a flush pane for a nested list that shares those edges.

Picker dialogs open centred in the work area with 16 pt clear on each
side. Centre the 15 pt semibold title and close button in a 56 pt head.
The title and body start 12 pt in. The body uses comfortable controls,
8 pt of vertical padding and the same square bevel as a pane.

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
button. The meta line ends in … when space runs out. The Outliner,
sidebar, list and thumb rows use `theme::fit_key` for names. It keeps
the last component, as in `plasma_sc…_lower`, or cuts through the
middle when that component alone is too wide.

## Toolbar controls

| Element | Treatment |
|---|---|
| Frame | Use the [four surfaces](design-standards.md#colour) and square pane edges. Keep full-width rows and field wells square. Buttons have a 5 pt radius |
| Text | Values `#E8EDF4`, ordinary labels `#AAB4C3`, units and counts `#8E9BAE`, which keeps 4.5:1 on every surface but popups and raised buttons, where they are `#AAB4C3`. Give the primary verb Medium weight |
| Interaction | Bare commands at rest. Hover and press are the surface's (`#262E3A`, `#212833` on the canvas). A persistent tool or view uses `#2E2D55`, then `#38366A` on hover and `#272649` while pressed. See [Control states](design-interaction.md#control-states) |
| Accent | `#9B8AFF` on the active document, the selected tree row’s 2 pt leading rule, keyboard focus and the selected footer icon |
| Documents | The active document uses Medium type and an accent underline. Hover adds neutral fill. Keep the type glyph and show **All scenarios** in amber for shared edits. The tag header carries the destination. **+n** lists tabs that do not fit |
| Scenario tools | Keep one rail of icons at the outer edge of the tool panel: Outliner, Environment, Geometry, Playtests and Simulations, Scripts, Cinematics. A tool is the scenario's own; a tag type never gets a tool (its tags open in the one editor). Use a quiet 32 point glyph that takes its type colour on hover or selection with the tool's name as its tooltip, and name the tool shown in the panel's head. Mark the tool shown with a 2 pt accent bar at the icon's left edge. The viewport is the editor: the panel is narrow, drags wider and folds to the rail |
| Pages | **Home** stays pinned first, followed by **World**, **Scripts** and **Cinematics** while a level is open, with the link pages open (VR, Session, Rendering, Objects, Devices, Captures, Packages, Strings, Fonts). Collapse inactive words to icons before cutting the active document name. Each destination has its own silhouette, the same in the strip, the menu that opens it, the page's header and its empty states (`theme::type_glyph::address`, `fonts_page`, `strings_page`, `tags_home`, `app::commands::catalogue`, `controls::view_state_marked`): a clapperboard for Cinematics, a play triangle for Playtest. An icon alone keeps its word as its tooltip and its control's hidden name |
| Navigation | Selected lenses, drawer tabs and inspector section tabs (`controls::section_tabs`) use the same 2 pt accent underline and Medium label as documents, the underline whole above the hairline. The Scenario home has one rail of tools; no tab row stands in its panel. A menu ends in a stroked ▾, a picker in … |
| Chat | One conversation, the Console's **Chat** tab: a Rush session on the user's own account ([studio-chat.md](studio-chat.md)). No second chat panel, model picker or key field; a missing sign-in is one card whose buttons run Rush's sign-in |
| Settings | A checkbox shows a tick. A switch moves its thumb; its label sits 5 pt after the track and the switch keeps 8 pt clear after the label, so a label never reads as the next control's (`controls::switch`). In a toolbar a setting is a toggle button with its word inside, lit while on (`controls::toggle_button`), not a switch between two words. Disabled controls retain their place and expose the reason when available |
| Viewport | Title on the left. Camera, View and More are rich menus ([Menus](design-interaction.md#menus)): Camera groups framing, fly speed and mode; View the shading, presets, settings and every layer; More the tools that did not fit, by group. Add placement is a tile menu |

## Picture framing

A fixed-size picture (the UI Screens and HUD previews, 640 by 480) is framed the same way in every editor (`ui::controls::framing`):

| Part | Rule |
|---|---|
| **Fit \| 100%** | Fit shows the whole picture, aspect kept, as large as the room under the toolbar allows. 100% draws a picture pixel to a point. Editors open in Fit |
| **Zoom** bar | Beside the segments, with its label outside the fill. Its number is the scale shown (`75%`). A drag sets a pixel scale from 25% to 300% |
| Placement | Centred on each axis where the picture is smaller than its room. Larger, it scrolls in a pane of its own under the toolbar, which stays in view |
| Toolbar | Wrap before a control that would cross the pane's edge (`action_group`). Keep each label beside its bar (`ActionGroup::labelled_bar`). UI Screens gives playback a row of its own and lets the timeline shrink first |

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

**Tag data** keeps the [summary](tag-fields.md#tag-data-summary) and
sections in one left-aligned scrolling form up to 800 pt wide.
Spare width goes to the open aside. The summary uses a pane face, a
26 pt title row and a hairline. Up to six square, lined tiles wrap
above the change and field counts.

The form keeps number boxes for direct editing. Its
[Sheet rows](design-standards.md#the-sheet-row) share one grid across sections.
Only a control that needs more room than its column goes below its label.

Three or more empty lists fold behind **Show empty (n)**.
See [The form](editor-tags.md#the-form) for element controls.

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
| Bar | `control_h` high, 120 to 220 wide, never the pane’s width. Inset the label 8 pt from the left and the number 8 pt from the right. Keep the number visible in its own well |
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
