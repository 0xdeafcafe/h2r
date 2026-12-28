# Studio's UI quality gate

Status: Built. The gate runs in `cargo xtask test -p studio -E 'test(/headless::gate/)'`; the pixel goldens of the spec's release evidence are not built (see "Not verified").
Code: `crates/apps/studio/src/headless/gate.rs`, `crates/apps/studio/src/headless/narrow_pages.rs`, `crates/apps/studio/src/layout_check.rs`, `crates/apps/studio/src/probe.rs`, `crates/apps/studio/src/api/shell_capture.rs`
Switch: `H2_STUDIO_NO_GPU` (see "No renderer").

Every panel of the window declares what it shows in four fixtures, and every
workspace is drawn with each of them at two sizes and two scales. Geometry
checks on the drawn frame fail the test on an overlap, a cut-off widget, an
action out of reach, a widget outside its panel, a label cut off or a widget
squeezed under the minimum width. A gate that cannot draw fails.

```
Panel (32) x Scenario (4)          Workspace (tool + scope)
  fixtures(panel)  ->  Kind (ready, empty, loading, error, stale)
        |                                   |
        v                                   v
  App built per scenario  ->  Headless at size x scale  ->  frames
                                                              |
                          probe: windows + labelled widgets <-+
                                   |
                       layout_check::check  ->  findings
```

`studio_commands_use_the_shared_controls` also checks the field editors,
native panels and web shell for direct ImGui button and checkbox calls.
This covers commands inside popups that the fixtures leave closed.

## Fixtures

| Scenario | App state | Long label |
|---|---|---|
| empty | no source, no game | none: the copy of each empty state |
| loaded | the invented map open | a map name the document tab must shorten |
| error | a source that does not read | the same long file name |
| lost session | loaded, a game paired, then the link lost | the same long file name |

`fixtures(panel)` is an exhaustive `match` on [`Panel`](../../../crates/apps/studio/src/app/panel_state.rs):
a panel added without fixtures does not compile. Each entry is the `Kind`
`App::panel_state` answers in that scenario. The gate checks each against the
real state, and that a state other than `Ready` has its line, so no panel is
blank.

## Sizes and checks

| | Values |
|---|---|
| Compact | 1024 x 700 |
| Normal | 1440 x 900 |
| Scale | 1x, 2x (the font atlas follows) |
| Workspaces | every `ToolKind` in its scope, Project and Package; together they show every panel |
| Narrow pages | the game setup pages at 900 x 640 and 1280 x 800, 1x (`game_setup_pages_fit_their_panes_at_900_and_1280`): Playlists on the default lineup, Skulls with a changed set, Campaigns with three games' missions and one inspected; overlap, clipped, unreachable, outside, narrow and text-cut, in the page's own panes |

| Check | Fails when |
|---|---|
| overlap | two labelled widgets of a window partly cover each other, neither holding the other |
| clipped | a widget is cut by its window's content edge where the window does not scroll that way, or by the screen |
| unreachable | a widget lies wholly outside its window or the screen where nothing scrolls it into view, or a window with no scrollbar and no wheel has content past its edge (Dear ImGui draws none of it, so the window's overflow is the evidence) |
| outside | a widget of a child window is cut or hidden by a panel around it that cannot scroll that way (the child is wider or taller than its panel) |
| text-cut | a widget is narrower than the text its label shows (the label before `##`, measured in the body font). Words the kit shortened on purpose, with a …, say so (`touch::cut_to`, `touch::name_of`, `probe::cut_last_item`): then what is left must fit, measured in the font it is drawn in, and the widget's tooltip must have the words in full. A part that draws no name at all (a picture, a piece on a canvas) is held to the tooltip alone. A name on two lines reports its first (`probe::shown_last_item`), and a rail icon's label is its glyph |
| narrow | a widget is under 12 points wide (`MIN_WIDTH`) and less than 48 high, so a field or button shows nothing usable; a part the kit says is as thin as it should be (below) and Dear ImGui's own `#` parts are left out |
| fix reachable | a panel's state offers a command and its button is not among the drawn widgets; a quiet panel (`State::quiet`) is left out, as the panel beside it asks |
| level menu | the document strip lacks **Open level**, or a duplicate trigger appears in the frame |

The checks are `layout_check::check` over what `probe` recorded (Dear
ImGui's test-engine hooks; each window's content rectangle and scroll
range). `layout_check::check` finds overlap, clipped and unreachable, and
`shell.capture` answers those. `check_items` finds outside and narrow;
`check_text` finds text-cut from label widths the gate measures in one
frame drawn after each size and scale's frames.

| Broken example (gate test) | Must find |
|---|---|
| `the_geometry_checks_find_what_a_broken_frame_draws` | an overlap, a cut button, an overflowing window |
| `the_item_checks_reject_a_broken_panel` | a label wider than its button, a 6-point field, a button of a 400-point child across the edge of its 240-point panel (a button wholly past the edge is clipped before it reports, so the probe never sees it); a tidy panel beside them has no findings |

`layout_check::tests` holds the same cases as rectangles. A silent probe or
a check that finds nothing cannot pass.

Each frame screen (`headless/frame_shots.rs`, `shot`) also runs `check` and
`check_items` and fails on any finding. It does not run the text check,
because a measuring frame between two shots would change the state the next
shot draws.

Two widgets overlap when they share more than the theme's item
spacing (8 by 6), because a selectable's hit area grows by half of it on
each side. `KNOWN` in the gate lists findings not yet fixed, each with its
workspace and reason; a finding not listed fails, and a listed one that no
longer occurs fails until it is removed. Each workspace is a test of its own,
so they run at once, and `every_workspace_has_a_test` fails on one left out.

What a timeline draws stands where its time says: a clip of four points is a
short clip, and two keys on one another are two keys at nearly one time. The
kit says so of its keys, its clips and the edge of its names
(`touch::exact`, `probe::exact_last_item`). So does every handle that sizes
something: the splitter between two panes or beside a list, the dock's
divider and the edge of a grid's column. The overlap of two such
parts, narrow and text-cut leave them alone. Every other check still holds
for them.

A Menu Flow port straddles the edge of its own card. The overlap check
allows the port over its card or preview and still checks it against other
cards and controls.

Flat picture targets follow the document's layer bounds, so they can be small
or overlap. Their names appear in tooltips. The layout check treats those
targets like timeline parts. HUD Checks still measure opaque pixels, text
and placement in the rendered HUD.

## Narrow pages

Pages the workspaces do not reach in the state a review found them cut
are drawn at 900 x 640 and 1280 x 800 (1x) by `headless/narrow_pages.rs`,
each with the geometry, text and control checks scoped to its own
windows, one PNG each beside the frame screens:

| Test | Draws | Also asserts |
|---|---|---|
| `captures_fits_its_kinds_order_and_search_when_narrow` | Captures (`captures`) | |
| `ui_screens_keeps_its_pictures_and_its_properties_in_their_panes` | UI screens with one picked (`screen-ui-screens`, `pane-ui-screens`) | |
| `environment_shows_every_daylight_speed` | Environment on the invented map (`level-light`) | |
| `the_strip_names_every_destination_when_it_folds_to_glyphs` | the document strip with every link page open | each link page's control carries its word, shown or hidden |

## Dear ImGui errors

Dear ImGui's recoverable user errors (a window or child that ends on a
cursor set past its content, a missing pop, an `End` too many) are
recovered, never asserted, and never shown in ImGui's own error tooltip
(`crate::imgui_errors::install`, from `settle` for every context). The
context's error callback keeps each with the window ImGui was in.

| Where | What an error does |
|---|---|
| The window (`Studio::log_imgui_errors`) | an error line in the Console, `Dear ImGui error in window '<name>': <words>`, once a session for each window and message |
| A headless frame (`Headless::build`) | the frame fails with the same line, so every headless test fails on one |
| The browser build | ImGui's debug log (its ImGui has no callback to set) |

The walk below also fails when a part of the kit it draws has no name for its
tooltip, or a control of the old panels has no tooltip. It names every such
control at its end, each with the first page that drew it. The pages in `UNTOLD`
are left out of the second check.

The fix for the cursor error is an item after the last cursor move
(`theme::settle_cursor`, a `dummy`), or content sized to what it holds.

`headless/imgui_clean.rs` walks the window at 1440 x 900 and 900 x 640:
every workspace, level tab (the Cinematics document among them), document,
link page (Pose and the tools) and Home, a tag on each of its tabs (its
kind tab, Tag data, Bytes, Live, Changes), and every menu of the bar with
each submenu shown. On each page it opens every menu and picker the page
draws (`controls::Kind::Menu`, `Kind::Picker`), each once a size. A failure
names the page, the control open and the window.

| Test | Reads |
|---|---|
| `every_page_menu_and_popup_draws_with_no_imgui_error` | the invented map and its weapon |
| `disc_every_tag_kind_and_tab_draws_with_no_imgui_error` | lockout from `disc/halo2.iso` (or `$H2_DISC`), a tag of each kind with its own tab; it passes without a look when there is no disc |

## No renderer

The gate and the frame screens draw through `gate::renderer`. When
`Headless::new` finds no GPU adapter, the test fails with the error. On a
machine that has no adapter, set `H2_STUDIO_NO_GPU=1`: the tests then print
`UI QUALITY GATE NOT RUN` with the error and stop without drawing. A run with
the variable set is not evidence that the UI passes.

## Capture through the API

`shell.capture {size?, scale?, frames?, settle?, out?, menu?}` draws the open state through
the same `Headless` the gate uses, writes the PNG and answers the windows
drawn and the findings ([agent-api.md](agent-api/agent-api.md)). Under
`h2studio --serve` it accepts the first current sketch. `settle: true` waits for the [whole picture](level-view.md#who-reads-the-picture). In the window a second Dear
ImGui context cannot run, so the call waits for the window's own next frame
(`app/window_capture.rs`, `Win::draw_frame`): that frame is drawn into a
texture of its own at the window's size, covered or not, and written as the
PNG (answer `{path, size, source: "window", scope, tool}`, no findings). The
serve capture draws with the
serve loop's game link (`Api::lend`), so the menu and status match the real
link, and it never starts a game of its own (`PlayUi::auto_start` is off).
Every serve capture draws on one device, the one `view.snapshot` uses.

For an open menu, pass its title as `menu` (`file`, `level`, ...) to the
serve capture. The menu opens in the offscreen context for that picture
only. The window refuses this option. Choose either `menu` or `chat`.

## Not verified

- Pixel goldens of the editor chrome (owned synthetic assets, changed
  pixels and rects in a diff report) and the focus path in a diff.
- The 1024 x 700 rule that the tree collapses to a drawer before the
  centre drops below 480 px.
- Content canvases (viewport, previews) are not compared: the gate checks
  their frame, not their picture.
