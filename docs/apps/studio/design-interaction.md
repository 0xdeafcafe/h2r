# Studio interaction

Status: Built. Studio shares menu, focus and motion rules across its pages.
Code: `crates/apps/studio/src/ui/controls.rs`, `crates/apps/studio/src/theme.rs`.
Switch: none.

| Guide | Covers |
|---|---|
| [Design standards](design-standards.md) | Pane layout, colour and field rows |
| [Shared controls](design-tools.md) | Control sizes and tool layouts |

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
| Controls | 26 high, 8 horizontal padding. Tag data controls 24 high. Compact data controls 22 high, 6 horizontal padding |
| Rows | Global bar 32 high, 10 at each end. Viewport rail 34 high, 8 at each end |
| Spacing | 6 between ordinary controls, 2 between segments. Group divider 1 × 16 with 6 on each side |
| Focus | A 2 pt inset accent outline follows the control’s radius |
| Baseline | Plain text beside a control sits on the control's text line: a painted control up to 28 pt high gives its line the baseline a framed widget gives (`theme::press_box`), and a row that starts with plain text calls `align_text_to_frame_padding`. A link beside a heading is centred on the heading's line |
| Radius | Tag data wells and their focus rings have square corners. For the other controls, see [Surfaces and controls](frame-content.md#surfaces-and-controls) |
| Floating surfaces | Menus, combo lists and tooltips have 10 × 8 pt padding and the same 1 pt bevel as dialogs |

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
| Closing | **Escape** closes it, in the frame the key is pressed (`controls::popup_anchor::AnchoredPopup`, returned by every popup's Begin: `begin_popup_below` and `begin_placed`, which the menu, dropdown, context menu and pane-dot helpers go through; a dropdown's list closes the same way in `theme::combo_face`). A body with an Escape of its own sees the key first, and a text field in it (a filter) keeps the key. Dear ImGui's own cancel does not close a popup in Studio: before this, only bodies that handled the key themselves closed |

`controls::menu`, `drop_menu`, `field_menu`, `ribbon` and the pane menus
do this for every menu they draw. A site with its own popup opens it with
`controls::open_popup_below` (which keeps the last item as the anchor)
and begins it with `controls::begin_popup_below`, or places the popup and
begins it with `controls::begin_placed` (never Dear ImGui's own
`begin_popup`, which Escape would not close). A button drawn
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
page layout: its [page head](design-standards.md#page-head), then its controls and body. Opening it again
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
| Column | The work area less 24 pt each side, at most 1400 pt, centred. Leave 28 pt between blocks, growing to 52 pt on a tall page | `HOME_MARGIN`, `HOME_MAX_W`, `HOME_GAP`, `HOME_GAP_TALL`, `HOME_TALL` |
| Masthead | Set ick in SemiBold 36 beside a hairline and the kit name in tracked capitals. Omit the kit name if it would wrap. Show the small portrait here whenever the banner has other artwork | `BRAND_H`, `TRACKING` |
| Hero | Square, full width. The level's picture full bleed (`welcome::cover`), darkened and softened (`welcome::backdrop`), under a scrim dark at the words' side, framed again at the right from 720 pt. Without a level picture, use the portrait from 640 pt and a poster below that. A 3 pt rail and the eyebrow in the banner accent, the name in SemiBold 34, at most two lines each of name and description, the words at most 560 pt wide. One primary action | `HERO_*` |
| Card | Whole rows only, at most two, with **More levels…** in the heading for the rest. A square card with a 16:9 picture on top (at rest a step darker, whole under the pointer), its name in Medium and its line in caption. A caption pill shows when the level was last open. Mark the open level with the accent border | `CARD_*` |
| Poster | Lit top to deep foot of its tone, a sheen at the top left, a ring's arc, the kind's glyph at 26 % and the name in SemiBold 20 with a shadow. White on both its tones keeps 4.5:1 (the module's test holds it) | `POSTER_*`, `POSTER_NAME_SIZE` |
| Tile | A square tile carries a 34 pt badge with an 18 pt icon, a Medium title, a chevron and a caption. Tiles share the tallest tile’s height. Cut long captions with an ellipsis and balance the rows with `welcome::balanced` | `TILE_*`, `RIBBON_INKS` |
| Heading | Tracked faint capitals in caption, then a hairline to the column's edge, or to a caption link in the accent at its end | `TRACKING` |
| Notice | `controls::notice` above the hero, never amber body text | `INFO`, `INFO_SOFT` |
| Needs attention | One line and a repair action per problem above the hero. Use the failed band for errors and the stale band for updates. Keep the Home tab mark unchanged | `controls::repair_band`, `ViewState::Failed`, `ViewState::Stale` |

## Control states

Commands use `theme::paint_face` (`Face`, `Press`) and darken on press.
Tag data wells keep the control fill and brighten their border through
`theme::form_well`. A disabled control keeps its place at 50 % opacity,
takes no hover and keeps the arrow cursor. Other controls show the hand.

| Face | Rest | Hover | Held | Selected | Border |
|---|---|---|---|---|---|
| Bare (ghost command, tool, tab, menu) | none | the surface's hover (`#262E3A` on the canvas) | the surface's press (`#212833`) | `#2E2D55`, hover `#38366A`, held `#272649` | none |
| Raised (secondary, danger, field button, combo) | `#303A49` and a 1 pt drop edge below | `#3A4658` | `#283140`, no drop edge | as rest | `#4D5B72`, `#6F8099` under the pointer, held or open |
| Primary (one per pane, Medium white text) | `#6250E0` and the drop edge | `#6F5CEB` | `#5443C4` | as rest | `#9B8AFF` (the accent), `#AEA2FF` under the pointer |
| Well (chip, filter chip) | `#303A49` | `#3A4658` | `#283140` | `#2E2D55`, hover `#38366A` | `#4D5B72`, `#6F8099` under the pointer |
| Field in a kind editor (`theme::quiet_fields`) | `#303A49` | `#3A4658` | `#283140` | as rest | `#4D5B72`, `#6F8099` under the pointer |
| Tag data well | `RAISED` | as rest | as rest | as rest | 1 pt `LINE_STRONG`, brightening to `LINE_HOVER` |
| Checkbox | well, `#4D5B72` border | `#262E3A`, `#6F8099` border | `#212833` | tick on `#AAB4C3`, `#E8EDF4` under the pointer, `#8E9BAE` held | as rest |

A bare control's hover and press follow the surface it is drawn on
(`theme::Surface`: `fill`, `hover`, `press`, `stripe`), set once by the pane
with `theme::surface(ui, Surface::X)`, a guard built like `density`; with
no guard it is the canvas. Selection is the same on every surface.

| Surface | Fill | Hover | Press | Stripe |
|---|---|---|---|---|
| Chrome | `#10141A` | `#1A2029` | `#151A22` | none |
| Sidebar | `PANE` | `#364153` | `#303A49` | `FRONT_PANE` |
| Canvas | `#1D232D` | `#262E3A` | `#212833` | `#232A35` |
| Card | `#272F3B` | `#313B4A` | `#2C3542` | `#2B3340` |
| Overlay | `FRONT_PANE` | `#364153` | `#303A49` | none |

Keyboard focus is a 2 pt accent ring inside the hit area on any of them,
in place of its border; a primary button's is `#E8EDF4`, as violet on
violet would vanish. Text inputs and number fields keep the well and take
the ring while editing.

A ring a page draws for a cursor of its own (the Games page's rows, Tag
data's [row cursor](tag-editing.md#keys)) comes with a key press and goes
with any mouse click: a ring that stays after a click reads as a stuck
focus. The row a click picked stays the cursor's, so the next key moves
on from it.

A number field is a text box (`theme::number_box`): one click puts the
caret in with the value selected, ready to type: Enter, Tab or a click
away commits, Escape puts the value back, and Up and Down step it by one,
ten with Shift. A press dragged sideways past 3 pt (`theme::SCRUB_SLOP`)
scrubs the value instead, the pointer an east-west arrow (Shift ten times
faster, Alt a tenth); Escape during the drag puts back the value it
started from. The wheel never changes it. A whole drag or one committed
typing is one undo step (`theme::number_settled`).

A disabled control explains why on hover, even while it is greyed.
In [New scenario](editor-scenario.md#new-maps), mark the name as required
and keep the example in the field's faint hint ink. Show the first missing
step under the starters and in the **Build map** tooltip.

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

A read-only value (`theme::read_only`) has the not-allowed cursor,
no scrub handle and no choice chevron. Tag data keeps the lined well
and value ink. Elsewhere the value appears as faint text without a frame.

Shared drawing lives in `crates/apps/studio/src/theme.rs`, `theme/type_glyph.rs`, `theme/tool_glyph.rs`, `ui/controls.rs` and `ui/controls/visual.rs`. [Frame controls](frame.md#controls)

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
