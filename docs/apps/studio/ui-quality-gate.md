# Studio's UI quality gate

Status: Built. The gate runs in `cargo xtask test -p studio -E 'test(/headless::gate/)'`; the pixel goldens of the spec's release evidence are not built (see "Not verified").
Code: `crates/apps/studio/src/headless/gate.rs`, `crates/apps/studio/src/layout_check.rs`, `crates/apps/studio/src/probe.rs`, `crates/apps/studio/src/api/shell_capture.rs`
Switch: none.

Every panel of the window declares what it shows in four fixtures, and every
workspace is drawn with each of them at two sizes and two scales. Geometry
checks on the drawn frame fail the test on an overlap, a cut-off widget or
an action out of reach.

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

| Check | Fails when |
|---|---|
| overlap | two labelled widgets of a window partly cover each other, neither holding the other |
| clipped | a widget is cut by its window's content edge where the window does not scroll that way, or by the screen |
| unreachable | a widget lies wholly outside its window or the screen where nothing scrolls it into view, or a window with no scrollbar and no wheel has content past its edge (Dear ImGui draws none of it, so the window's overflow is the evidence) |
| fix reachable | a panel's state offers a command and its button is not among the drawn widgets |
| level menu | the document strip lacks **Open level**, or a duplicate trigger appears in the frame |

The checks are `layout_check::check` over what `probe` recorded (Dear
ImGui's test-engine hooks; each window's content rectangle and scroll
range). The gate's `the_geometry_checks_find_what_a_broken_frame_draws`
draws an overlap, a cut button and an overflowing window and requires all
three, so a silent probe cannot pass.

Two widgets overlap when they share more than the theme's item
spacing (8 by 6), because a selectable's hit area grows by half of it on
each side. `KNOWN` in the gate lists findings not yet fixed, each with its
reason; a finding not listed fails, and a listed one that no longer occurs
fails until it is removed.

## Capture through the API

`shell.capture {size?, scale?, frames?, out?, menu?}` draws the open state through
the same `Headless` the gate uses, writes the PNG and answers the windows
drawn and the findings ([agent-api.md](agent-api/agent-api.md)). Under
`h2-editor --serve` it draws as the gate does. In the window a second Dear
ImGui context cannot run, so the call waits for the window's own next frame
(`app/window_capture.rs`, `Win::draw_frame`): that frame is drawn into a
texture of its own at the window's size, covered or not, and written as the
PNG (answer `{path, size, source: "window", scope, tool}`, no findings). The
serve capture draws with the
serve loop's game link (`Api::lend`), so the menu and status match the real
link, and it never starts a game of its own (`PlayUi::auto_start` is off).

For a command ribbon, pass `menu` as `content`, `rules` or `engine` to the
serve capture. The menu opens in the offscreen context for that picture
only. The window refuses this option. Choose either `menu` or `chat`.

## Not verified

- Pixel goldens of the editor chrome (owned synthetic assets, changed
  pixels and rects in a diff report) and the focus path in a diff.
- The 1024 x 700 rule that the tree collapses to a drawer before the
  centre drops below 480 px.
- Content canvases (viewport, previews) are not compared: the gate checks
  their frame, not their picture.
