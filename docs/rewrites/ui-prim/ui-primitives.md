# UI primitives: widgets a package composes from engine draw ops

Status: Design. Built: the overlay stage's fills, quads, text runs and clips, the floating menu (`floating:`, laid out in Rust), the host widget seam (`Host::replace_widget`, Skulls only), and in `ui-prim` all eleven base ops (`fill`, `quad`, `bitmap`, `nine-slice`, `text`, `line`, `model`, `clip`, `repeat` by count, over a list or round a circle, `anchor`, `effect`), the states and their samples, the data-point registry (`value`, `list`, `point`, `setter`, `action`), the layout function, the lowering and the native screen stack; the `primitives` package item and its builder (`workspace::primitives`); the loading screen draws through it ("The loading screen"). Not built: the Studio methods (`ui.render {primitive}` on the native GPU path, `ui.primitive.*`), the example primitives, `primitives:` in screen YAML and `kind: primitive` in HUD YAML, the stack's drive of the retail window stack, and the ports.
Code: `crates/rewrites/ui-prim/src/` (`doc.rs`, `expr.rs`, `layout.rs`, `lower.rs`, `points.rs`, `sample.rs`, `stack.rs`), `crates/tools/workspace/src/primitives.rs`, `content/ui/primitives/loading.yaml`, `crates/rewrites/render-bridge/src/native_hud/loading/screen.rs`, `crates/rewrites/frame-scene/src/overlay.rs` (`OverlayKind`, `OverlayMaterial`, `ClipRect`), `crates/rewrites/native-render/src/overlay.rs` and `ui_gpu.rs` (the plan and its draw), `crates/rewrites/render-bridge/src/native_hud.rs` (`Host::ui_custom_widget`, `Host::replace_widget`, `Host::ui_text`, `Host::ui_pass`), `native_hud/ui_overlay.rs`, `crates/extensions/game-render/src/hud_overlay.rs` (`place_menu`), `crates/extensions/game-core/src/ui_kit/` (`data.rs`, `floating.rs`, `card.rs`, `inject/`, `preview.rs`), `crates/rewrites/hud-kit-core/src/` (`model.rs`, `data.rs`, `records.rs`, `world.rs`), `crates/formats/content/src/package/`. Tests: `ui_prim::tests` (a table test per op), `loading::screen::tests` (the identity check), `render-bridge/tests/loading_differential.rs` (`package_loading_screen_matches_the_original_frame`, on the disc), `ui_kit::data` tests, `render-bridge/tests/native_hud.rs`, `hud-kit-core` tests.
Switch: none.

A UI primitive is a widget retail tags cannot express: a playback bar, a
radial, a strip of tabs, a table, a menu that follows a world point. A UI
package defines it in YAML from a small, fixed set of engine **base ops**
and **data points**, and places it on a menu screen or on the HUD. The
engine has one interpreter for every primitive; no primitive is written in
Rust per feature. The rule from [adding-ui.md](../../extensions/game/adding-ui.md), "Decisions",
holds: the package owns the layout, a feature hooks behaviour, and a press
reaches Rust only through a setter, a dialog callback or an action id.

```mermaid
flowchart LR
  P[package primitives/*.yaml<br/>parts, points, states] -->|doc check| D[ui_kit::primitive doc]
  S[screen YAML primitives: use, bind] --> D
  H[HUD YAML kind: primitive] --> D
  F[feature registers points<br/>value, list, point, setter, action] --> V[values this tick]
  D --> L[layout: doc + values to shapes<br/>one pure function]
  V --> L
  L --> C[ui.render, hud.render<br/>CPU preview]
  L --> O[overlay items<br/>Fill, Quad, TextRun, clip]
  O --> N[native-render overlay plan]
  L -->|press| A[setter or action id]
```

## Base ops

The engine's whole draw vocabulary for primitives. Each op lowers to items
the overlay plan already batches (`native_render::overlay`), so no op adds a
pipeline, a WGSL file or a pass ([native-menus-overlay.md](../native-render/ui/native-menus-overlay.md)).

| Op | Draws | Fields | Overlay item |
|---|---|---|---|
| `fill` | a flat rect | `rect`, `colour`, `alpha` | `Fill`, `Combiner::Flat` |
| `quad` | four free corners, flat or textured: a rotated rect, a ring segment | `corners` (four `[x, y]`: top left, top right, bottom right, bottom left) or `polar: [r0, r1, a0, a1]` about the parent's centre (radii in percent of half the shorter side, angles in degrees clockwise from up; the outer edge is the top edge, so a texture runs along the angle and from the outer to the inner radius), `colour`, `bitmap?`, `wrap` | `Quad` (`Combiner::Flat` without a bitmap) |
| `bitmap` | a bitmap tag's image in a rect | `bitmap: {tag, image}`, `rect`, `crop: [x0, x1]` (fractions, a meter), `turn` (degrees about its centre, a pointer), `shader?` (a tag shader, as retail HUD meters) | `Quad`, `OverlayTexture::Bitmap`, `Combiner::Texture` or `Program::Shader` |
| `text` | one line in a menu or HUD font | `text` (literal, string id or a `$point`), `format` (`int`, `percent`, `mm:ss`), `component` (`design.yaml`) or `font`, `colour`, `justify`, `fit` (`shrink` or `clip`) | `TextRun` from `Host::ui_text`'s glyph pages |
| `nine-slice` | a bitmap stretched round fixed corners: a panel, a pill | `bitmap`, `rect`, `edges: [l, t, r, b]` (texels, one canvas pixel to a texel; shrunk together when they overrun the rect), `colour`; the host gives the bitmap's size (`Host::bitmap_size`), a missing size is a gap | nine `Quad`s, one material |
| `line` | a segment with a width | `from`, `to`, `width`, `colour`; no length or no width draws nothing | `Quad`, `Combiner::Flat`, four corners |
| `clip` | its `parts` inside a rect only | `rect`, `parts` | `ClipRect::intersect` on the children |
| `repeat` | its `parts` once per item | `over` (a list point) or `count`, `step: [dx, dy]` or `around: {radius, from}` (radius in percent of half the shorter side, `from` in degrees clockwise from up, items evenly round the circle); `$index`, `$count`, `$item.<field>` in scope; a list no feature binds is a gap, not an empty list | none: structure |
| `anchor` | its `parts` in a box placed at a point | exactly one of `to` (a screen anchor: `top-left`, `top`, `top-right`, `left`, `centre`, `right`, `bottom-left`, `bottom`, `bottom-right`; the box's same edge sits flush on the parent's), `world: <point>` (a `point` data point; hidden while the feature reports it off screen, a gap while unbound; the box's top left sits on it) or `part: <id>` (an earlier part's rect, a gap when none has the id); `size` (the parent's by default), `offset` | none: structure |
| `model` | a model view in a rect | `view` (the point a feature registers for its objects and camera), `rect` | `ModelView`, its clip the rect |
| `effect` | an engine effect drawn through render targets | `name`, `rect`, `params` (the values the engine reads, retail's in the package) | what the effect's stage appends (Decisions on the base set, row 5) |

Every op takes `id` (for states, checks and the canvas) and `when`
(a state name or a `$point`; false hides it).

### Lengths and values

| Form | Meaning |
|---|---|
| `12` | canvas pixels on a menu, HUD pixels on the HUD |
| `50%` | of the parent rect's width or height |
| `$position` | a bound value point |
| `$position * 100% - 2` | `+ - * /` over the three above; nothing else |

A name the primitive does not declare is a doc check finding at its YAML
path (`parts.played.rect`).

## Data points

What a primitive reads and how a press leaves it. A primitive declares
each point's kind under `points:`; the screen or HUD that places it binds
each to a name a feature registers. A press reaches Rust only as a setter
or an action ([adding-ui.md](../../extensions/game/adding-ui.md), "Decisions", row 3).

| Kind | Carries | Direction | Feature side | Used by |
|---|---|---|---|---|
| `value` | a number, fraction, bool or string, per tick | read | `points::value(name, fn)` | `$name` in lengths, `text`, `when` |
| `list` | rows of named fields, per tick (the `card::bound` shape) | read | `points::list(name, fn)` | `repeat: {over}` |
| `point` | a screen point or a world point | read | `points::point(name, fn)` (`object_menu::follow` is the first) | `anchor: {world}` |
| `focus` | the focused item of a list | read; the list class moves it | none: the hosting list's row focus | `$item.focused`, states |
| `setter` | a value written back | write | `points::setter(name, fn)` | `input:` (`set:`, `by:`, `to:`) |
| `action` | an action id | write | the existing `act:` table | `input:` (`act:`), `open:` a screen or dialog |

The registry is `ui_prim::points` (`ui_kit::points` re-exports it): one
name has one owner whatever its kind, a read of an unregistered name is a
named `PointError::Unbound`, and `Points::frame()` reads every value, list
and point once into the `Frame` one layout reads (`Values`). The hosting
list gives a row's `focused` field.

A HUD primitive takes `value`, `list` and `point` only: the HUD has no
focus or press. A bound name no feature registers is a `ui.check` finding
(`ui.primitive.unbound`), never a silent no-op.

## States

A primitive has the screen states `rest`, `focus` and `disabled`, and per
item of a `repeat` the item states `item.rest` and `item.focus`. A state is
a set of field overrides by part id; `samples:` gives each state the values
`ui.render` and `hud.render` draw it with. A state's fields are parsed as
a part's are, so a bad field is refused at its path
(`states.focus.bar.parts.0.fill.shade`) and a part id no part has is a
doc check finding. `Primitive::in_state` applies a screen state; the
`item.*` states are baked into each `repeat over`, the focused row (its
`$item.focused` not 0) drawing the `item.focus` parts. `rest` is the doc as
written. A sample is a number, a string, a mapping (flattened to dotted
names, `range.in`) or a list of rows; `SampleValues::of(doc, state)` gives
a state's samples over `rest`'s.

```yaml
states:
  focus:      { track: { colour: item_blue } }
  item.focus: { label: { component: text.emphasis } }
samples:
  rest:  { position: 0.4, range: { in: 0.3, out: 0.45 }, marks: [{ at: 0.2, kind: kill }] }
```

## Where a primitive draws

| Placed on | In the tag | Claimed at | Overlay slot | Focus and press |
|---|---|---|---|---|
| A menu screen | one placeholder bitmap widget noted by its block (Decision 4), plus a list of `rows:` invisible rows when it has items to focus (Decision 5) | `Host::ui_custom_widget` and `replace_widget` at its sorted call; `ui_overlay` ends the run before it (`Gap::class("draw_custom")`) and `place_menu` places the part | `Ui` | the retail list class: rows, routes (Decision 3), A and B |
| The HUD | one placeholder `nhdt` bitmap widget among the HUD kit's records (`hud_kit_core::records`) | the HUD walk's quad for that widget (`hud_overlay::tag_quad`) | `Hud` | none |

On the HUD the placeholder keeps what the kit's records give
([hud-kit.md](../../tools/hud-kit/hud-kit.md), "Where the kit draws"): it hides with the HUD,
follows the HUD fit and split screen, and `hide_when_d` gates it.

### The HUD kit's elements as primitives

| HUD kit `kind` | As a primitive |
|---|---|
| `text` | `hud.text`: one `text` op in the HUD font |
| `meter` | `hud.meter`: `bitmap` with `crop: [0, $fill]` and the art's `shader` |
| `icon` | `hud.icon`: `bitmap` |
| `pointer` | `hud.pointer`: `bitmap` with `turn: $angle` |
| `gauge` | `hud.gauge`: `text` of the step's glyph (`font::ring`) |
| `message`, `prompt`, `training`, `banner`, `navpoint` | stay channels: the game draws them |
| `world-mark` | stays a world mark on the world-line pass (Open question 1) |

`hud.*` live in `content/ui/primitives/hud.yaml`. The HUD YAML keeps its
`kind:` names as shorthand for `kind: primitive, use: hud.<kind>`.

## How to add a UI primitive

1. **Check it is one.** Search `content/*/primitives/` for one that fits,
   and [hud-kit.md](../../tools/hud-kit/hud-kit.md): a mark on the level is a world mark.
2. **Create it.** `ui.primitive.new {package, id, from?}` writes
   `content/<pkg>/primitives/<id>.yaml` and its `[[item]] kind = "primitives"`
   in `package.toml`. A later package in load order may use it.
3. **Declare its points** under `points:`, each with its kind.
4. **Draw its parts** from the base ops; give `id` to any part a state or
   the canvas needs.
5. **Add its states and `samples:`**, one sample per state.
6. **Map its presses** under `input:`: buttons to `set:` or `act:`.
7. **Check and render.** `ui.check` or `check.run`, then `ui.render
   {primitive, state}` (or `hud.render`) at 4:3 and 16:9.
8. **Place it.** In a screen's `primitives:` block, or as a HUD element of
   `kind: primitive`, binding each point to a feature's name.
9. **Register the names** in the feature: `points::value`, `list`, `point`,
   `setter`; actions in the `act:` table.
10. **Preview it** on a running game: `game.preview {what: "ui", screen}`.

```yaml
# content/ui/primitives/timeline.yaml
primitive: timeline
size: [504, 12]
points:
  position: { kind: value }         # fraction 0 to 1
  range:    { kind: value, fields: [in, out], optional: true }
  marks:    { kind: list, fields: [at, kind] }
  time:     { kind: value }         # seconds
  seek:     { kind: setter }        # fraction 0 to 1
parts:
  - fill:   { id: track, rect: [0, 4, 100%, 4], colour: pale_blue }
  - fill:   { id: played, rect: [0, 4, $position * 100%, 4], colour: white }
  - fill:   { id: clip, when: $range, rect: [$range.in * 100%, 0, ($range.out - $range.in) * 100%, 12], colour: white, alpha: frame_dim }
  - repeat:
      over: marks
      parts:
        - bitmap: { id: mark, bitmap: { tag: 'ui\shell\bitmaps\tick', image: 0 }, rect: [$item.at * 100% - 2, 0, 4, 12] }
  - bitmap: { id: playhead, bitmap: { tag: 'ui\shell\bitmaps\playhead', image: 0 }, rect: [$position * 100% - 4, -2, 8, 16] }
  - text:   { id: clock, text: $time, format: "mm:ss", component: text.value, rect: [100% + 8, -2, 48, 16] }
input:
  left:  { set: seek, by: -0.02 }
  right: { set: seek, by: 0.02 }
  click: { set: seek, to: $hit.x }  # the hit fraction across the rect
states:
  focus: { track: { colour: item_blue } }
samples:
  rest:  { position: 0.4, time: 83, marks: [{ at: 0.2, kind: kill }] }
  focus: { position: 0.4, time: 83, range: { in: 0.3, out: 0.45 } }
```

The tick and playhead bitmaps are **S**: chosen from the disc census.

```yaml
# content/ui/screens/theater.playback.yaml (placing it)
primitives:
  bar:
    use: timeline
    at: [-252, -184]
    bind: { position: theater.position, range: theater.clip, marks: theater.marks, time: theater.time, seek: theater.seek }
```

## The example primitives

Each is package YAML on the base ops, with its checks clean and a sample per
state. The table names its file and what it binds; the timeline is above.

| Primitive | File | Points | Parts | Used by |
|---|---|---|---|---|
| `timeline` | `content/ui/primitives/timeline.yaml` | `position`, `range`, `marks`, `time`, `seek` | fills, a repeat of tick bitmaps, playhead, clock text | Theater's bar |
| `radial` | `content/ui/primitives/radial.yaml` | `sectors` (list: `text`, `act`), focus | `repeat around` of `quad polar` wedges and `text` labels | the Forge tool radial on LB ([forge-features.md](../../extensions/forge/forge-features.md)), Theater camera modes |
| `tabs` | `content/ui/primitives/tabs.yaml` | `tabs` (list: `text`), `current` (value), `pick` (setter) | `repeat step` of `text`, bright on `$item.focused`; LB and RB legend bitmaps | `forge.menu`'s strip, `theater.films` |
| `table` | `content/ui/primitives/table.yaml` | `rows` (list), `columns` declared in the use | header `text` per column, `repeat over rows` of `text` per column in a `clip`, a "+N" row | Map limits, `theater.playback`'s panel and scoreboard |
| `floating` | `content/ui/primitives/floating.yaml` | `at` (point), `actions` (list: `text`, `act` or `open`), focus | `anchor world` of a `nine-slice` panel and a `repeat` of `text` rows | Forge object actions, Theater player picks |

```yaml
# content/ui/primitives/radial.yaml
primitive: radial
size: [180, 180]
points:
  sectors: { kind: list, fields: [text, act] }
parts:
  - repeat:
      over: sectors
      around: { radius: 0, from: -90 }
      parts:
        - quad: { id: wedge, polar: [40, 90, $index * 360 / $count, ($index + 1) * 360 / $count], colour: pale_blue, alpha: frame_dim }
  - repeat:
      over: sectors
      around: { radius: 65, from: -90 }
      parts:
        - text: { id: label, text: $item.text, component: text.label, justify: centre }
input:
  a: { act: $item.act }
states:
  item.focus: { wedge: { colour: item_blue, alpha: 255 }, label: { component: text.emphasis } }
samples:
  rest: { sectors: [{ text: Extrude }, { text: Loop cut }, { text: Bevel }] }
```

```yaml
# content/ui/primitives/floating.yaml
primitive: floating
points:
  at:      { kind: point }
  actions: { kind: list, fields: [text, act, open] }
parts:
  - anchor:
      world: at
      parts:
        - nine-slice: { id: panel, bitmap: { tag: 'ui\shell\bitmaps\panel', image: 0 }, rect: [12, 0, 160, $count * 22 + 8], edges: [6, 6, 6, 6] }
        - repeat:
            over: actions
            step: [0, 22]
            parts:
              - text: { id: row, text: $item.text, component: text.label, rect: [20, 4, 144, 20] }
input:
  a: { act: $item.act, open: $item.open }
states:
  item.focus: { row: { component: text.emphasis } }
samples:
  rest: { at: [0, 0, 0], actions: [{ text: Edit, open: forge.coordinates }, { text: Delete, act: delete }] }
```

The panel bitmap is **S**. `$count` outside a `repeat` is the list's length.

## The native screen stack

`ui_prim::Stack` holds our screens bottom first. Each is a doc, the values
a feature gives it this tick, and a behaviour whose tick returns a
`Transition` (`Stay`, `Close`, `Open`, `Replace`). `Stack::draw` lays each
screen out and lowers it into one overlay list, bottom to top; a screen
that does not lay out is a gap and the rest still draw. The stack is not
yet wired to the retail window stack: retail screens still open, tick and
close through the guest's services.

## The loading screen

The campaign loading screen (retail screen 209, `0xd1`,
`ui\screens\misc\loading_screen\loading_screen`) is the first screen on the
primitives: `content/ui/primitives/loading.yaml`, a `primitives` item of the
`ui` package (checked by `h2 package check`) and baked into the binary
(`loading::screen::SOURCE`) until the game reads its primitives from the
loaded set (`workspace::primitives`).

```mermaid
flowchart LR
  Y[loading.yaml<br/>effect: loading.composite<br/>params: logo-offset, rings, bands] --> P[ui_prim::render]
  P -->|Shape::Effect| H[loading::screen host]
  H --> C[loading::plan_with<br/>bitmaps, rings, sweep, logo, bands,<br/>four composite fans]
  C --> O[overlay list]
```

| Retail tag holds | Retail draws | The package |
|---|---|---|
| a text widget (font 3, `stefan_iz_da_best`) and two bitmaps (`globals\loading_screen`, `...\loading_screen\sweep`) | none of them: the open (vtable `+0x48`) builds the pane, then `0x22e34b` zeroes the child list at `+0x14` and frees it | no text or bitmap parts |
| none | the scene pass's composite `0x289e0` ([native-menus-overlay.md](../native-render/ui/native-menus-overlay.md), "The loading screen in Rust") | one `effect` part, `loading.composite`, with the wordmark offset, the ring rows and the bands' table as `params` |

The behaviour stays in Rust (`loading/widget.rs`, `widget_update.rs`): the
progress step, the cache requests, error `0x22` and the acknowledgement
that returns to the menu. The two vtable getters in the close
(`0x230130`, `0x23012c`) are Rust reads of `+0x78` and `+0x74`. The other
33 guest call sites in those bodies call shared screen, widget, dialog,
session and cache services that other screens use too; they go when the
window stack, the dialogs and the cache queue are Rust.

**Identity.** The overlay list is everything the renderer draws from, so
the check compares lists item for item:

| Check | Against | Run |
|---|---|---|
| `loading::screen::tests::the_package_screen_draws_what_retail_draws` | `loading::plan` (proven against retail by the differential), 90 frames: five load stages, first frame or not, the whole canvas, a widget's view and an empty one, invented art with images missing or not | `cargo xtask test -p render-bridge` |
| `package_loading_screen_matches_the_original_frame` | retail `0x289e0` run by the interpreter on the XBE, with the disc's tutorial art | `H2_XBE=... H2_DISC=... cargo xtask test -p render-bridge -- --ignored package_loading_screen` |

## Studio and the agent API

| Need | Method | State |
|---|---|---|
| List primitives by package | `ui.primitive.list` | new |
| Create one | `ui.primitive.new {package, id, from?}` (`from` copies an existing one) | new |
| Read and edit fields | `ui.primitive.get {id}`, `ui.primitive.set {id, path, value}` (`parts.played.colour`) | new |
| Move and size a part on the canvas | `ui.select`, `ui.move`, `ui.set_rect` with `primitive: id` and a part id | extended |
| Catalogue | `ui.components` gains `primitives`: points, parts, states, the files using each | extended |
| Check | `ui.check`, `check.run`: the doc checks, `ui.primitive.unbound`, `ui.layout.*` on the shapes at 4:3 and 16:9 | extended |
| Render | `ui.render {primitive, state}` (alone, on a blank canvas) and `ui.render {screen, state}` (in place); `hud.render` for a HUD use | extended |
| See it live | `ui.stack` gains `kit.primitive.<id>`: rect, state, values drawn, shapes | extended |
| Preview on a game | `game.preview {what: "ui", screen}` and `{what: "hud"}`, with `samples:` or the feature's live values | extended |

The Studio UI Screens tool shows primitives in its Selected section: parts
as a tree, points with their bound names, and a state picker that draws
each sample. Methods are documented in [agent-api.md](../../apps/studio/agent-api/agent-api.md).

## Build slices

Each slice is one lane, code and its tests. Base first, ports last.

| # | Slice | Touches | Done when |
|---|---|---|---|
| B1 | **Built for all eleven ops** (`ui-prim`). Base ops: doc types and the one layout function (doc and values to shapes); shapes to `Fill`, `Quad`, `TextRun`, `ModelView`, effects and clips; `ui_kit::preview` draws the same shapes (not built) | `crates/rewrites/ui-prim/`, `ui_kit/preview.rs` | a table test per op against its overlay items; preview and host shapes equal |
| B2 | **Registry built** (`ui_prim::points`; the Game Setup gate is its first reader). Data points: the `points::` registry (value, list, point, setter, action); `focus` from the hosting list. Not built: actions joined to the `act:` table; `card::bound` joining it; `ui.primitive.unbound` | `ui_kit/points.rs`, `ui_kit/card.rs`, `api/ui_check` | an unregistered name is a finding |
| B3 | Menu seam: placeholder widget (Decision 4), focus rows (Decision 5), a registry behind `Host::ui_custom_widget` and `replace_widget` calling `place_menu` | `ui_kit/inject/`, `native_hud_glue.rs`, `hud_overlay.rs` | a test primitive's `Fill` lands between two runs in order |
| B4 | HUD seam: placeholder `nhdt` widget in the kit's records, claimed at its HUD walk quad, drawn in the `Hud` slot | `hud-kit-core/src/records.rs`, `game/src/hud_kit.rs`, `native_hud/hud_overlay.rs` | it hides with the HUD in the runtime tests |
| F1 | **Item kind built** (`Kind::Primitives`, client scope, `workspace::primitives` reads a set's). Package format: the `primitives` item kind, load order, `primitives:` in screen YAML, `kind: primitive` in HUD YAML, doc checks by YAML path | `formats/content/src/package/`, `ui_kit/data.rs`, `hud-kit-core/src/data.rs` | a sample package's primitive checks clean and an unknown op is refused |
| F2 | Studio and agent API: the methods above, the Selected section, docs | `apps/studio/src/api/`, `extensions/agent`, `docs/apps/studio/agent-api/agent-api.md` | method tests per row |
| E1 | `timeline` and `table` as package YAML | `content/ui/primitives/` | `ui.render` per state; table overflows to "+N" |
| E2 | `radial`, `tabs` and `floating` as package YAML | `content/ui/primitives/` | sector focus and press tables pass; `floating` matches `kit.floating` today |
| E3 | `hud.*`: the HUD kit's text, meter, icon, pointer and gauge as primitives | `content/ui/primitives/hud.yaml`, `hud-kit-core/src/data.rs` | the superbounce HUD renders the same in `hud.render` |
| P1 | Forge port: `forge.menu` on `tabs`, `forge.map-limits` on `table`, the tool radial on `radial` | `content/forge/`, `content/ui/screens/forge.*.yaml`, `forge_screens/menu.rs`, `map_limits.rs` | the hand-placed `forge.menu.tab.*` widgets are gone |
| P2 | Theater port: the bar on `timeline`, panel and scoreboard on `table`, the library on `tabs`; the film player installs the kit screens (Decision 2); `hud::rail_fraction`, the host page and its sprite go | `content/ui/screens/theater.*.yaml`, `theater_ui/`, `app/src/theater_overlay*` | the hand-placed `theater.panel.*` and `scoreboard.*` widgets are gone |
| P3 | Floating port: Forge's object actions on `floating` with `at: forge.selected`; `ui_kit::floating`'s Rust layout and `object_menu::place` go | `ui_kit/floating.rs`, `forge_screens/object_menu.rs`, `forge_glue/editing.rs` | `ui.stack` `kit.primitive.floating` matches the Forge tests |

## Rules and limits

- No primitive adds Rust, a pipeline, a WGSL file or a pass. A shape the
  base ops cannot carry is an open question on this page first.
- A new base op or data-point kind is an engine change on this page, never
  a feature's.
- A primitive never builds widgets at run time: the placeholder and rows
  are in the tag, and run time fills them.
- A primitive's pixels are the overlay's: it draws only with the native
  renderer.

## Decisions

| # | Question | Decision |
|---|---|---|
| 1 | How a new primitive such as the playback timeline is added | A UI package defines it: the engine has a small set of base draw ops and data points, and a package composes a new primitive from them, placed on a menu screen or on the HUD. No primitive is written per feature in the engine ("How to add a UI primitive"). |
| 2 | Films with no game screens (a dedicated host's film, `h2 theater play`) | Every film plays with the game's screens: the film player installs the kit screens, and the host page and its sprite are deleted. |
| 3 | How the radial takes focus | Up, Down, Left, Right step round the ring through the list's routes; no new input. |
| 4 | How the tag marks a host-drawn widget | A placeholder bitmap widget noted by its block, as `skulls_model::noted` does. |
| 5 | A table's row count | Fixed at build time by `rows:`; the overflow row shows the rest. |
| 6 | Where a floating menu's world point comes from | A named point feed the feature registers (`follow:`), the `point` data point. |

## Decisions on the base set

| # | Question | Decision |
|---|---|---|
| 1 | World marks | They stay HUD kit world marks on the world-line pass, depth tested; they are not UI primitives. |
| 2 | HUD flash and motion | A `flash:` state field naming a `hudg` record, and `ease:` on a value point, so `hud.*` primitives are package data only. |
| 3 | Expressions | `+ - * /`, `min`, `max` and `clamp`. |
| 4 | Where Theater's screens and uses live | Its own `content/theater` package, shipped with the feature. |
| 5 | Retail draws that go through render targets (the loading composite) | An `effect` op: the package places and orders it and gives its values; the engine draws it on the overlay's offscreen and hold items, with no new pipeline. |

## Not verified

- That a placeholder widget claimed by the host keeps the list class's
  focus and press for invisible rows.
- That a HUD walk quad can be claimed for a placeholder `nhdt` widget as a
  menu widget is.
- The tick, playhead and panel bitmaps on the disc.
- The timeline's hit rect at aspects other than 4:3.
- The loading screen's disc check (`package_loading_screen_matches_the_original_frame`) has not been run.

## Related

- [adding-ui.md](../../extensions/game/adding-ui.md): packages, retail edits, the decisions.
- [ui-screens.md](../../extensions/game/ui-screens.md): the UI kit and the floating menu.
- [ui-builder.md](../../extensions/game/ui-builder.md): pages, previews and checks.
- [hud-kit.md](../../tools/hud-kit/hud-kit.md): HUD elements and world marks.
- [native-menus-overlay.md](../native-render/ui/native-menus-overlay.md): runs on the overlay.
- [forge-firefight-ui-session.md](../../extensions/forge/forge-firefight-ui-session.md), [theater.md](../../live/theater-state/theater.md): the screens the ports change.
- [studio-redesign.md](../../apps/studio/studio-redesign.md): packages and load order.
