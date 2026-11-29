# UI primitives: engine widgets a package can use

Status: Design. The floating menu (`floating:`), the host-drawn widget seam (Skulls only) and the overlay stage's fills, quads and text runs are built; the `timeline`, `radial`, `tabs` and `table` blocks, the shared primitive seam and the ports are not.
Code: `crates/extensions/game/src/ui_kit/data.rs` (`ScreenDoc`, its blocks and checks), `ui_kit/floating.rs`, `ui_kit/card_screen.rs`, `ui_kit/inject/`, `ui_kit/preview.rs`, `crates/rewrites/render-bridge/src/native_hud.rs` (`Host::ui_custom_widget`, `Host::replace_widget`, `Host::ui_pass`), `native_hud/ui_overlay.rs`, `crates/extensions/game/src/hud_overlay.rs` (`place_menu`), `crates/rewrites/frame-scene/src/overlay.rs`, `crates/rewrites/native-render/src/overlay.rs`. Tests: `ui_kit::data` tests, `render-bridge/tests/native_hud.rs`.
Switch: none.

A UI primitive is a widget the engine draws that retail tags cannot express:
a world-anchored menu, a timeline, a radial. A package declares one as a
block of a screen's YAML, the same way `cards:` and `floating:` are
declared; the engine turns the block into tag widgets and draws them in the
overlay stage, in the guest's sorted order. The rule from
[adding-ui.md](adding-ui.md), "Decisions": the package owns the layout, a
feature hooks behaviour, and a press reaches Rust only through a setter, a
dialog callback or an action id.

```mermaid
flowchart LR
  Y[package screen YAML<br/>timeline: radial: tabs: table: floating:] -->|ScreenDoc check| I[ui_kit::inject<br/>wgit widgets]
  I --> G[game list class<br/>focus, press, sort]
  G -->|sorted call| H{Host::ui_custom_widget}
  H -->|retail widget| R[ui_overlay run<br/>place_menu]
  H -->|primitive widget| P[primitive shapes<br/>Fill, Quad, TextRun]
  P --> O[FrameScene::overlay<br/>native-render overlay plan]
  R --> O
  F[feature feed<br/>bind: name] --> P
  P -->|act: / set:| A[feature action or setter]
```

## The two kinds of primitive

| Kind | Drawn by | Used when | Precedent |
|---|---|---|---|
| Composed | retail widgets (text, bitmap, list) the kit places and moves | every part is a retail widget at a place the kit computes | `floating:` (`floating::Menu::layout`, `list_class::move_list`), `cards:` (`card_screen::screen`) |
| Host-drawn | one placeholder widget in the tag, claimed at its sorted call and drawn as overlay items | a part has no retail widget: a bar with marks, a ring, a shaded range | the Skulls model picture (`skulls_model::gpu::replace_widget`, [skulls.md](skulls.md), "The model picture") |

A host-drawn primitive keeps the guest's order: `ui_overlay` ends the run
before a widget the host claims (`Gap::class("draw_custom")`), the host
places the primitive's part with `hud_overlay::place_menu`, and the next run
starts after it. Its items are `OverlayKind::Fill`, `Quad` and `TextRun`,
which the overlay plan already batches (`native_render::overlay`), so no
primitive adds a pipeline or a WGSL file
([native-menus-overlay.md](../graphics/native-menus-overlay.md)).

## The primitive set

| Primitive | Block | Kind | Forge | Theater | Floating menu |
|---|---|---|---|---|---|
| Floating menu | `floating:` | composed (built) | object actions | player and camera picks over the view | is it |
| Timeline | `timeline:` | host-drawn | none | the playback bar and its rail | none |
| Radial | `radial:` | host-drawn ring, composed labels | the F16 tool radial on LB ([forge-features.md](forge-features.md)) | camera modes | a radial variant of the object actions |
| Tabs | `tabs:` | composed | the Forge menu's strip (`forge_screens::menu::strip`) | the film library's tabs | none |
| Table | `table:` | composed | Map limits | the film panel and the scoreboard (`theater.playback`) | none |

What stays where it is:

| Need | Already covered by |
|---|---|
| A mark or label on the level (gizmo, link end, selection) | HUD kit world marks (`hud_kit_core::world`, `hud_kit_world`), [hud-kit.md](hud-kit.md) |
| An arrow and distance over an object | HUD kit navpoints (`forge.nav.target`) |
| A budget meter in a menu | the retail meter widget, read by the overlay |
| A status line with live values | a text widget with a substitution unit ([adding-ui.md](adding-ui.md), "What goes where") |

### Floating menu

Built ([ui-screens.md](ui-screens.md), "The floating menu"). The anchor's
source is Forge's alone (`Editor::menu_point`, `object_menu::follow`). The
primitive gains `follow:`, a named point feed, so any feature can anchor a
menu to its own thing.

```yaml
floating:
  anchor: world
  follow: forge.selected      # a point feed the feature registers
  offset: [12, 0]
  actions:
    action.0: { text: "Edit", open: forge.coordinates }
    action.1: { text: "Delete", act: delete }
```

| Part | Draw | Data point |
|---|---|---|
| The list | the game's skin-0 list, moved each UI update (`list_class::offset_list`) | `follow:` feed: a world point, projected by `floating::project` |
| A press | the list class | `act:` (an action id) or `open:` (a screen) |

### Timeline

A bar across a rect with a played part, a playhead, marks and a shaded
range. One host-drawn widget.

```yaml
timeline:
  at: [-252, -184]
  size: [504, 12]
  bind: theater.track          # read-only feed
  marks: [kill, bookmark]      # mark kinds this screen shows
  seek: theater.seek           # a setter: fraction 0 to 1
  step: 5                      # seconds per Left/Right
states:
  playing: { focus: 0, timeline: { at: 0.4, range: [0.3, 0.45] } }
```

| Part | Overlay item | From the feed |
|---|---|---|
| Track | `Fill` in the component's colour (`design.yaml`, `timeline`) | length |
| Played part | `Fill`, focus colour | position |
| Clip range | `Fill` at `alpha.frame_dim` | in and out marks, or in to playhead |
| Jump progress | `Fill` from departure to target | jump target |
| Marks | `Quad` of a retail tick bitmap (**S**: a disc bitmap is chosen from the census), one per mark | marks by kind and time |
| Playhead | `Quad` | position |
| Time | `TextRun` in the menu font (`Host::ui_text`) | position, length |

A press: Left and Right call the setter by `step:`, A is the screen's own row
action, a click calls it with the hit fraction (the window's hit rect,
`app::theater_overlay::Timeline`, comes from the primitive's rect).

### Radial

A ring of up to eight sectors around a point, one label each, the focused
sector lit. The ring is host-drawn; the labels are retail text widgets the
kit places on the ring.

```yaml
radial:
  anchor: centre               # FLOATING_ANCHORS, or world + follow:
  radius: 90
  sectors:
    sector.0: { text: "Extrude", act: extrude }
    sector.1: { text: "Loop cut", open: forge.loop-cut }
```

| Part | Draw | Data point |
|---|---|---|
| Ring and sectors | `Fill` wedges (triangle fans as `Fill` corners) | sector count, focus |
| Labels | retail text widgets at the sector centres | `text:` |
| Focus | the list class's row focus, one row per sector | the stick (Open question 3) |
| A press | the list class | `act:` or `open:` |

### Tabs

A strip of tab names above a list, LB and RB glyphs at its ends, the current
tab bright. Composed: the kit emits the bright and muted text pair per tab
that `forge.menu` and `theater.films` lay out by hand.

```yaml
tabs:
  at: [-228, 180]
  bind: forge.menu.tab          # the current tab, read
  set: forge.menu.tab           # a setter: LB, RB, Left, Right
  items:
    tab.0: { text: "Options" }
    tab.1: { text: "Map variants" }
```

| Part | Draw | Data point |
|---|---|---|
| Names | `text.emphasis` and `text.label` widgets, widths from `text_fit` | `items:` |
| Bumpers | legend glyph widgets at the ends | none |
| Current | the muted or bright one emptied | `bind:` feed |
| A press | LB, RB, Left, Right on the class | `set:` setter |

### Table

Columns and rows of text bound to a feed. Composed: the kit expands it into
the text widgets `theater.playback` places one by one
(`theater.panel.*`, `scoreboard.*`).

```yaml
table:
  at: [19, 170]
  rows: 8
  pitch: 20
  bind: theater.scoreboard      # rows of cells, read
  columns:
    name:  { width: 145, component: text.emphasis }
    score: { width: 42, component: text.value, justify: right }
```

| Part | Draw | Data point |
|---|---|---|
| Header | one text widget per column | `columns:` names |
| Cells | `rows` by columns text widgets | `bind:` feed: row cells by column id |
| Overflow | the last row shows "+N" | feed row count |

## How to add a UI primitive

1. **Pick the kind.** Composed if every part is a retail widget; host-drawn
   otherwise. Search `ui_kit/` and `hud_kit_core` first: a world mark or a
   navpoint is a HUD kit element, not a primitive.
2. **Declare the block.** Add the field to `ScreenDoc` in
   `ui_kit/data.rs` with its doc struct, and its checks beside `floating`'s
   (each finding names the YAML path, `timeline.seek`). A screen has one
   primitive block at most, as `cards` and `floating` are exclusive today.
3. **Lay it out once.** One pure function from the block and the feed's
   value to shapes (`ui_kit::primitive::<name>::shapes`): fills, quads and
   text with canvas rects. `ui_kit::preview` draws the shapes on the CPU and
   the host turns the same shapes into a `frame_scene::Overlay` part, so the
   preview and the game cannot drift (the rule `hud_kit_core::world::edges`
   follows for world marks).
4. **Emit the widgets.** `ui_kit::inject` writes the composed widgets, or the
   placeholder widget for a host-drawn one, into the screen's `wgit`.
5. **Claim it (host-drawn only).** Register the placeholder in the primitive
   registry `Host::ui_custom_widget` reads; `Host::replace_widget` builds the
   part from the shapes and places it with `hud_overlay::place_menu`.
6. **Name its data points.** A read-only feed under `bind:` (a feature
   publishes it, as `card::bound` serves cards), and presses only as `act:`,
   `open:` or `set:`.
7. **Report it.** `ui.stack` gets `kit.<name>` (as `kit.floating`: rect,
   focus, values shown); `ui.components` lists it.
8. **Test it.** A table test of the pure shapes per state, a data check
   test per finding, and a `render-bridge` test that the claimed widget ends
   its run and its part lands in order.

## How a package uses one

1. Add the block to a screen YAML in the package (`content/<pkg>/screens/`),
   with a sample per state under `states:` (as `point:` samples a floating
   menu).
2. `ui.pick {screen, state}` and `ui.render` show it with the sample;
   `ui.check` and `check.run` run its checks at 4:3 and 16:9.
3. A feature that serves the feed registers it by the `bind:` name; one
   that takes the press registers the `act:` or `set:` name. A name no
   feature registers is a `ui.check` finding, not a silent no-op.
4. `pair.preview` shows it on a running game.

### What Studio exposes

| Surface | Primitive support |
|---|---|
| YAML keys | `floating:` (`follow:` added), `timeline:`, `radial:`, `tabs:`, `table:`; per-state samples under `states.<state>.<block>` |
| `ui.components` | a `primitives` key: each block's fields, its component names in `design.yaml` and its specimen screen (`design.timeline` ...) |
| `ui.pick`, `ui.render`, `ui.sheet` | draw the block from its state sample through `ui_kit::preview` |
| `ui.widgets` | lists the composed widgets and the host widget with its shapes |
| `ui.select`, `ui.move`, `ui.set_rect` | move and size the block's rect (`at`, `size`) on the canvas |
| `ui.stack`, `ui.screen` (game) | `kit.<block>`: rect, focus, values drawn |
| `ui.check`, `check.run` | the block's data checks, `ui.layout.*` on its shapes, and `ui.primitive.unbound` for a `bind:`, `act:` or `set:` no feature registers |
| `ui.consistency` | the block's components against `design.yaml` |

## Build slices

Each slice is one Sonnet lane, code and its tests. The ports come last.

| # | Slice | Touches | Done when |
|---|---|---|---|
| P1 | Primitive seam: shapes type, `ui_kit::primitive` module, a registry behind `Host::ui_custom_widget` and `replace_widget` that builds a part and calls `place_menu`; Skulls moves onto the registry | `ui_kit/`, `native_hud_glue.rs`, `hud_overlay.rs`, `skulls_model/gpu.rs` | a test primitive's `Fill` lands between two runs in order |
| P2 | Data points: `bind:` feed registry and `set:` setter registry beside `act:`; `ui.primitive.unbound` check | `ui_kit/data.rs`, `ui_kit/card.rs` (`bound` joins it), `api/ui_check` | an unregistered name is a finding |
| P3 | `tabs:` composed, its checks, preview and inject | `ui_kit/data.rs`, `inject/`, `preview.rs`, `design.yaml` | a sample tabs screen renders and checks clean |
| P4 | `table:` composed, its checks, preview and inject | as P3 | a sample table renders and overflows to "+N" |
| P5 | `timeline:` host-drawn on P1, its checks and preview | `ui_kit/primitive/timeline.rs`, `design.yaml` | shapes per state match the preview; the overlay test places it |
| P6 | `radial:` host-drawn ring and composed labels on P1 | `ui_kit/primitive/radial.rs` | sector focus and press tables pass |
| P7 | `floating:` `follow:` point feeds; `object_menu::follow` becomes the first feed | `ui_kit/floating.rs`, `forge_screens/object_menu.rs` | the doc check names an unknown feed |
| P8 | Studio and agent API: `ui.components` primitives, state samples in `ui.pick`, `kit.<block>` in `ui.stack`; docs in [agent-api.md](../editor/agent-api.md) | `apps/studio/src/api/`, `extensions/agent` | method tests per block |
| P9 | Forge port: `forge.menu` on `tabs:`, `forge.map-limits` on `table:`, the tool radial declared on `radial:` | `content/ui/screens/forge.*.yaml`, `forge_screens/menu.rs`, `map_limits.rs` | the hand-placed `forge.menu.tab.*` widgets are gone |
| P10 | Theater port: `theater.playback` panel and scoreboard on `table:`, the library on `tabs:`, the bar on `timeline:`; the rail's `hud::rail_fraction` and the host page's `playback_page::bar` go | `content/ui/screens/theater.*.yaml`, `theater_ui/`, `app/src/theater_overlay*` | the hand-placed `theater.panel.*` and `scoreboard.*` widgets are gone |
| P11 | Floating menu port: Forge's object actions on `follow: forge.selected`; `object_menu::place` and `follow` folded into `ui_kit::floating` | `forge_screens/object_menu.rs`, `forge_glue/editing.rs` | `ui.stack` `kit.floating` unchanged in the Forge tests |

## Rules and limits

- No primitive adds a pipeline, a WGSL file or a render pass. A shape the
  overlay's `Fill`, `Quad` and `TextRun` cannot carry is an open question
  on this page first ([native-menus-overlay.md](../graphics/native-menus-overlay.md)).
- A primitive never builds widgets at run time: the widgets are in the
  tag, and run time moves, hides and fills them.
- A host-drawn primitive's pixels are the overlay's, so it draws only with
  the native renderer; there is no guest draw to fall back to.

## Open questions

| # | Question | (a) | (b) |
|---|---|---|---|
| 1 | Where does the playback timeline live while no screen is up? | a UI primitive on a transparent screen held open for the whole film | a HUD kit element kind drawn by the host on the overlay's `Hud` slot, which breaks the HUD kit's "draws nothing itself" rule |
| 2 | Films with no game screens (a dedicated host's film, `h2 theater play`) | keep the host page (`Theater::host_page`, a `ScreenSpec` on the window's sprite) for them | the film player installs the kit screens too, and the host page and its sprite path are deleted |
| 3 | How the radial takes focus | the stick's direction picks a sector (Halo 3), a new raw-stick data point | Up, Down, Left, Right step round the ring through the list class's routes, no new input |
| 4 | How the tag marks a host-drawn widget | a placeholder bitmap widget noted by its block, as `skulls_model::noted` does | a flag our inject writes in an unused widget field (**S**: a free field is found in the `wgit` layout) |
| 5 | A table's row count | fixed at build time by `rows:`, the overflow row shows the rest | host-drawn, rows at run time from the feed |
| 6 | Where a floating menu's world point comes from | a named point feed the feature registers (`follow:`) | the opening effect carries an object handle and the kit projects the object itself |

## Not verified

- That a placeholder widget claimed by the host keeps the list class's focus
  and press for a radial's labels.
- The tick and playhead bitmaps on the disc.
- The timeline's hit rect at aspects other than 4:3.

## Related

- [adding-ui.md](adding-ui.md): packages, retail edits, the decisions.
- [ui-screens.md](ui-screens.md): the UI kit and the floating menu.
- [ui-builder.md](ui-builder.md): pages, previews and checks.
- [hud-kit.md](hud-kit.md): HUD elements and world marks.
- [native-menus-overlay.md](../graphics/native-menus-overlay.md): runs on the overlay.
- [forge-firefight-ui-session.md](forge-firefight-ui-session.md), [theater.md](theater.md): the screens the ports change.
- [studio-redesign.md](../editor/studio-redesign.md): packages and load order.
