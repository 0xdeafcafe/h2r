# The Clouds editor: the `clds` tag in 3D

Status: Partly built. Not yet seen in a window: no build has run it, so the picture, the handles' feel and the tiles' looks are unchecked.
Code: `crates/apps/studio/src/ui/clouds_editor.rs` (`window`, `tab`, `body`), `app/clouds_render.rs` (`CloudPreview`, `render_png`), `app/clouds_view.rs` (`Orbit`, `camera`, `Gizmo`, `grab_at`, `drag`), `app/clouds_style.rs` (`STYLES`, `apply`), `app/clouds.rs` (`set_fields`, `set_layer`, `open_editor`), `api/world.rs` (`clouds.style`, `clouds.render`). Tests: the unit tests in `app/clouds_view.rs`, `app/clouds_style.rs` and `app/clouds_render.rs`; `api/tests/env_tests.rs` (`clouds_style_shapes_the_clds_tag_and_render_draws_it`).
Switch: none.

The map's cloud layer is its `clds` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag").
The Clouds editor shows that layer in 3D through the game's own cloud
march, lit by the map's sun at the hour. You shape it by dragging the
layer and its handles, by picking a style tile, and by dragging bars and
swatches. Every change is a tag edit through `app::clouds`: one undo step
per drag, live on a paired game through `edit.batch`, and written into the
tag's `content/sky` source by **Save**
([light-lens.md](light-lens.md), "Clouds and the world as tags").

## Layout

```
┌ Clouds ─────────────────────────────────────────────────────────────────────┐
│ example  clds sky\clouds\example · tags/example.clds.yaml     [Undo] [Save] │
│ ┌──────┐┌──────┐┌──────┐┌──────┐┌──────┐┌──────┐┌──────┐┌──────┐            │
│ │ ▒▓▒  ││ ▓█▓  ││ ════ ││ ▒═▒═ ││ ·∘·∘ ││ ~ ~  ││ ████ ││      │            │
│ └──────┘└──────┘└──────┘└──────┘└──────┘└──────┘└──────┘└──────┘            │
│  Cumulus  Nimbus  Stratus Strato-  Alto-   Cirrus Overcast Clear            │
│                           cumulus  cumulus                                  │
│ ┌──────────────────────────────────────────────────┐ ┌ Body ──────────────┐ │
│ │                    ●  top (depth)                │ │▓▓▓▓▓▓░░░░ Cover    │ │
│ │          ┌──────────\─────────┐                  │ │▓▓░░░░░░░░ Density  │ │
│ │         /  ▒▒▓▓▒  ──→ wind   /│                  │ │Flat ▓▓▓▓▓ Towering │ │
│ │        ┌──────────────────┐  ●  end (stretch)    │ │Billows▓▓░ Wisps    │ │
│ │  side ●│  ▓▓▒▒▓▓▒▒▓▓▒▒▓   │ /                    │ │Towers▓░░░ Decks    │ │
│ │ (size) │    the volume    │/                     │ │▓▓▓░░░░░░░ Softness │ │
│ │        └────────●─────────┘                      │ │…                   │ │
│ │                 bottom (base)                    │ ├ Light ─────────────┤ │
│ │   · · · · · · ground grid · · · · · · · · ·      │ │■ Sun  ■ Sky        │ │
│ │          empty sky: drag left/right = cover      │ │▓▓▓▓░░ Sunlight     │ │
│ └──────────────────────────────────────────────────┘ │▓░░░░░ Shafts       │ │
│                                                      ├ Painted tones ─────┤ │
│                                                      │■ Shadow ■ Mid ■ Lit│ │
│                                                      └────────────────────┘ │
│ [Play wind] [Reset view]  Drag the top up or down: the layer's depth        │
└─────────────────────────────────────────────────────────────────────────────┘
```

There are three bands, always in the same places:

- **Styles** run along the top. Each tile is a small live picture of its
  style under this map's light.
- **The picture** fills the middle. The handles are drawn over it.
- **Body, Light and Painted tones** run down the right as bars and
  swatches.

The foot holds the wind's play, the view's reset and a line that says what
the pointer is over, or the last refusal. No row is a number box. A bar's
fill is its value, its number shows only while it is dragged, and a
double-click on it types an exact one
([design-standards.md](design-standards.md), "Visual tools").

## How it opens

| From | What opens it |
|---|---|
| The Environment tool's Clouds section | drawn inline, stacked for the column (`ui::clouds_editor::inline`): the styles wrap, the picture is the column's width, the side's bars, the wind and the light follow; **Open in a window** opens the window |
| The inspector's Clouds panel | **Open the Clouds editor** (`ui::light_sky::editor_button`) |
| A double-click on the clouds in the viewport | `ViewportView::focus_at` calls `clouds::open_editor`. A single click, and `view.pick {select: true}`, only pick the clouds for the inspector and leave the editor and the open tool alone |
| A `clds` tag in Tags | its **Clouds** tab (`fields::rich::TAG_VIEWS`, drawn by `ui::clouds_editor::tab`). The tab edits only the open map's own tag |

The window, the tab and the Environment section share one state,
`TagsUi::clouds`. While the window is open, the tab and the section say so
rather than drawing the editor a second time.
`EnvState::clouds_editor` holds whether the window is open.

## The picture

`app::clouds_render::CloudPreview` holds a `native_render::clouds::Clouds`
and its offscreen targets. Each frame it clears the colour to a plain sky
and the depth to the far plane, then runs `Clouds::apply` for the editor's
camera, the layer in force and the sun, as the game's frame graph does.

- **The layer** is `sky_clouds::get()`, the state the game's cloud pass
  reads (the loaded layer with the session's overrides over it). The tag's
  value is put there first (`clouds::sync`), so the picture, the viewport
  and the game's pass read one layer.
- **The sun** comes from `sky_pick::lights`: the map's sky sun at the hour
  as `Sun::Fixed`, else the layer's own `fallback_sun` as `Sun::Fallback`
  (`clouds_render::sun_for`), the two the game's pass tells apart.
- **The sky colour** comes from `sky_colour`, from the sun's height.
- **The sky's light** is the layer's own `ambient`. The map's painted sky
  is not drawn here, so the clouds take their sky light the way the game
  does where its sky cube is not drawn.

The march draws a quarter of the pixels each frame and blends in the rest
from its history, so a still picture takes `SETTLE` (12) frames. The editor
draws one frame per UI frame until the picture settles; a new layer, sun,
camera or size starts it again. `clouds.render` draws all 12 frames, reads
the picture back and writes it as a PNG.

**Play wind** advances the march's clock, so the weather drifts with the
layer's `wind`.

Everything drawn over the picture (the ground grid, the volume's edges,
the wind's arrow, the handles) is built by `clouds_view::overlay` inside
the picture's rectangle: lines are cut at its edge, a handle or an arrow's
head outside it is dropped, and the draw list's clip rectangle is the
picture's, inline and in the window. `nothing_drawn_over_the_picture_lies_outside_it`
tests it from every side and zoom.

The camera (`clouds_view::camera`) is the game's own `RenderCamera`. It
orbits the middle of the slab above the map's origin at `framing` (the
slab's depth or the clouds' size, times 2.8, inside the march's reach).
Right-drag or middle-drag turns it and the wheel zooms. During a drag the
camera keeps the layer it started from, so the handle stays under the
pointer.

## In the viewport

Every cloud edit (`clouds::put`: a drag, a bar, a tile, undo, `clouds.style`,
the cover slider) puts the edited layer in the process-global cloud state
(`clouds::publish`, `sky_clouds::set`) in the same call, with no engine
process.

The World viewport reads that state: under the level frame the graph's own
clouds pass draws the layer in force (`Look::clouds`, `sky_clouds::get`); on the
older path, after it draws the level it runs the game's cloud march over its colour and depth
(`clouds_render::Overlay::over`, `Viewport::depth_texture`), lit by the
map's sun at the hour, and draws on while the picture settles. A map's
`clds` tag is put in force when the map or its tags change
(`clouds::sync`).

The level-frame viewport reads the same state through the frame graph's
clouds pass: its `Look::put_in_force` writes `sky_clouds::set`, so its host
puts `sky_clouds::get()` in `Look::clouds`.

## Handles

`clouds_view::Gizmo` is a box in the wind's frame. It is `shape_size`
across the wind and `stretch` times that along it, from `altitude` up by
`thickness`. Its centre sits where `offset` puts the origin's clouds. A
press is tested against the handles first (within 10 px, the wind arrow's
tip first), then the box (`Gizmo::hit`), then the sky. Each drag is
computed from the layer it started from (`drag`), so it never drifts.

| Grab | Drag | Fields |
|---|---|---|
| the volume | across the ground | `offset.x`, `offset.y`: the clouds follow the pointer |
| the volume with Shift | up and down | `altitude` |
| top | up and down | `thickness` |
| bottom | up and down | `altitude` and `thickness`, with the top kept |
| side | out and in | `shape_size` |
| end | out and in | `stretch` |
| the arrow's tip | across the layer's top | `wind.x`, `wind.y` |
| empty sky | left and right | `coverage`, 400 px for the whole range |

`offset` is the clds field that slides the weather across the ground: the
march samples the weather at the point plus `offset` plus the wind's
drift.

## Styles

`app::clouds_style::STYLES` holds the cloud genera. Each is a set of values
for the 17 `SHAPE` fields: cover, base, depth, density, opacity, cloud type,
billows or wisps, towers or decks, stretch, curl, detail, softness, the two
noise tiles and the cirrus's amount, height and stretch. Every style sets
all 17, so a style replaces the last one whole.

A style keeps the layer's light, wind, offset and reach. **Clear** sets
only the cover and the cirrus to none. Lengths are world units at the scale
of the shipped maps' layers.

| Tile | Name | The look |
|---|---|---|
| Cumulus | `cumulus` | separate billowed heaps |
| Nimbus | `cumulonimbus` | tall dense towers with an anvil's cirrus |
| Stratus | `stratus` | a low flat sheet |
| Stratocumulus | `stratocumulus` | a broken low deck |
| Altocumulus | `altocumulus` | small high puffs |
| Cirrus | `cirrus` | high thin streaks |
| Overcast | `overcast` | one thick deck |
| Clear | `clear` | no cloud |

A tile click is `clouds_style::apply`: one undo step through
`clouds::set_layer`. The tile whose shape the layer has exactly is outlined
(`matching`). The tiles' pictures are drawn by one march at 112 by 64, one
stale tile per frame, and copied into each tile's own texture.

## Interfaces

- `clouds.style {name?}`: puts a style on the tag. Without `name` it lists
  the styles.
- `clouds.render {path, size?, yaw?, pitch?, zoom?, style?}`: writes the
  picture as a PNG.

Both are in [agent-api-workspace.md](agent-api/agent-api-workspace.md).
Edits go through `app::clouds::set_fields` and `set_layer`, then
`sky_tags::write_root_at`, which writes the spans of the root around the
painted block.

## Rules and limits

- A map with no `clds` tag shows where the tag would live and **Add
  clouds**. Nothing else is drawn.
- `offset` follows the painted block in the root. A map whose `clds` tag
  was built before the field existed is not read (`sky_clouds::tag::read_root`,
  `app::clouds::find`): the editor says to build the map again.
- The picture has no painted sky, terrain or sky cube. It shows the layer's
  shape and its light, not the map's whole frame. The viewport's clouds
  test against the viewport's depth, which is the native world's depth
  rule only where the level is drawn by the native pass.
- `clouds.render` answers `NO_GPU` with no adapter.

## Not verified

- Every part of the editor in a window: the picture, the handles under the
  pointer, the tiles and the bars.
- The march on Studio's UI device, which is not the game's.
- That the picture matches the game's own frame for the same layer and
  sun (the sky cube's light is not drawn in the picture).
- The viewport's clouds in a window: their look and the settle over a
  camera move.

## Related

[clouds.md](../../engine/native-render/post/clouds.md) (the march and the
tag), [light-lens.md](light-lens.md) (the Clouds group and the save),
[rich-editors.md](rich-editors.md) (tag views).
