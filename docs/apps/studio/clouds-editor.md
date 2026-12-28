# The clouds' pane: the `clds` tag, by eye

Status: Partly built. Nothing here has been seen in a window.
Code: `crates/apps/studio/src/ui/screens/world/sky/volume.rs` (`Volume`), `volume/dials.rs` (`BANDS`), `volume/pictures.rs` (`Pictures`), `app/clouds_style.rs` (`STYLES`, `apply`), `app/clouds_hands.rs` (`CloudGrip`, `CloudMarks`), `app/clouds_render.rs` (`CloudPreview`, `render_png`), `app/clouds_view.rs` (`look_up`, `camera`), `app/clouds.rs` (`set_fields`, `set_layer`, `show_now`, `set_hidden`, `open_editor`), `app/environment/level_clouds.rs` and `app/browser/clouds.rs` (the browser's), `api/world.rs` (`clouds.style`, `clouds.render`). Tests: beside each of them; `api/tests/env_tests.rs` (`clouds_style_shapes_the_clds_tag_and_render_draws_it`, `the_clouds_are_dragged_in_the_sky_and_hidden_from_it`); `ui/screens/world/tests.rs` (`a_level_is_given_clouds_and_a_ready_made_sky_from_the_pane`).
Switch: none.

A level's clouds with depth are its `clds` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag"):
the clouds its sky paints, drawn as air. A sky shows one kind or the other and
never both ("One kind at a time" there). A map made in Studio, and any level
given a sky with clouds in it, has its clouds in that sky and not here
([one set of clouds](design/skybox.md#one-set-of-clouds)): there this pane is
not in the Sky tool, and an edit of the tag is refused with where they are.
Their pane is part of the World's Sky tool. The level's own picture is where
a change is judged, so the pane shows the change there while you make it, and
keeps small pictures of what the change is from and to.

Every change is a tag edit through `app::clouds`: one undo step a drag, live
on a paired game, and written into the tag's `content/sky` source by **Save**
([light-lens.md](light-lens.md), "Clouds and the world as tags").

```
┌ Sky ─ Clouds ───────────────────┐
│ ┌─────────────┐ ┌─────────────┐ │  the least and the most of the number
│ │  ▒▓▒   ▒▒   │ │ ▓▓█▓▒ ▒▓█▓  │ │  under the pointer, before and after
│ └─────────────┘ └─────────────┘ │  in a drag, else saved and now
│  As it is saved  Now            │
│ v Ready-made            Cumulus │
│ ┌───────┐ ┌───────┐ ┌───────┐   │  under the pointer: in the level
│ │ ▒▓▒   │ │ ▓█▓   │ │ ~▒ ~  │   │  pressed: kept
│ └───────┘ └───────┘ └───────┘   │
│ v Hour by hour            14:20 │
│ ┌────┐ ┌────┐ ┌────┐ ┌────┐     │  pressed: the level goes there
│ └────┘ └────┘ └────┘ └────┘     │
│ v Shape               2 changed │
│   Cover            55 %       < │  the mark puts it back
│   Size          1,800 units     │
│ > Height and wind               │
│ > Light                         │
│ [ Save ] [ Put back ] [ Remove ]│
└─────────────────────────────────┘
```

## How it opens

| From | What opens it |
|---|---|
| The clouds' row in the Sky tool's list | `sky/layers.rs`, for `Item::Volume` |
| The Sky tool's Clouds band, on a level with no clouds in a sky of its own | `sky.rs`, `Part::Clouds` |
| A double-click on the clouds in the viewport | `clouds::open_editor`: the World, with the clouds picked. A single click, and `view.pick {select: true}`, only pick them and leave the open tool alone. Where the clouds are the sky's, the nearest Clouds layer of it is picked |
| A `clds` tag in Tags | **Sky** opens the clouds pane for the open level's cloud tag. Other tags open in **Form** (`ui/screens/tag/mod.rs`) |

`Volume` holds the folds, the drag and the pictures. Each screen that draws
the pane keeps one of its own.

## Before and after

Two pictures stand over everything (`Volume::beside`).

| While | Left | Right |
|---|---|---|
| nothing goes on | as it is saved | now |
| the pointer is on a number | its least | its most |
| a number is dragged | as it was when the drag began | now |

The left one, held, is in the level until it is let go of. A number that does
nothing at the moment has no least and most.

## Ready-made

`clouds_style::STYLES` holds nine styles. The one under the pointer is in the
level until the pointer leaves (`clouds::show_now`), and nothing is changed by
that. A press keeps it (`clouds_style::apply`, one undo step). The card of the
one the level has is marked while its shape is exactly that
(`clouds_style::matching`).

| Card | `clouds.style` name | The look |
|---|---|---|
| Cumulus | `cumulus` | separate heaps with clear sky between them |
| Nimbus | `cumulonimbus` | tall dense towers under high streaks |
| Torn | `torn` | ragged wisps, thin enough for a moon to light through |
| Stratocumulus | `stratocumulus` | a broken low deck |
| Altocumulus | `altocumulus` | small high puffs |
| Cirrus | `cirrus` | high thin streaks |
| Stratus | `stratus` | a low flat sheet |
| Overcast | `overcast` | one thick deck |
| Clear | `clear` | no cloud |

Each sets all 24 of the `SHAPE` fields, so one replaces the last whole. It
sets `own_place`: a ready-made sky has its clouds where it puts them, not
where the painted sky has them. It keeps the light, the wind, the slide
and the reach, which are the level's. **Clear** sets the cover and the high
streaks to none and `own_place`, and keeps the rest.

A level with a sky of its own that stands still lights the clouds by that sky.

## Hour by hour

Eight pictures show the clouds from dawn to midnight, each under the sun or
moon of its hour. A press takes the level there (`environment::set_hour`).
The tag has one set of numbers for the whole day: the hour colours them, and
none of them is kept by the hour. On a map whose script moves the sun the
cards are off, and say so.

## Two homes

A level has one kind of clouds. `app::clouds_home` says which, and the tab, the
marks and the agent work on that one:

| The level has | The clouds are | What they cannot have |
|---|---|---|
| a sky of its own | its nearest Clouds layer, painted on the sky | depth: Thickness, Edges, High streaks and Far off are off and say why |
| none | the `clds` tag, clouds with depth | |

A card gives either its cover, height, size, raggedness and streaks. **Before and
after** and **Hour by hour** are pictures of clouds with depth, so a painted
layer has neither.

## The numbers

Seven bands hold the numbers and colours (`dials.rs`): Shape, Height and
wind, Light, Edges, High streaks, Colours by hand and Far off. A row says
what it does in its tip, takes a drag or a typed number, and has a mark that
puts it back as it is saved. A band's head counts the rows that are changed.

Five fields have no row: `offset` (a drag in the sky), and `full_res`,
`sky_depth` and the two angles of the sun a map
without one falls back to, which are changed in the source.

Some rows stand for more than one field:

| Row | Sets |
|---|---|
| Cover | `coverage`, and the light its weather lets through (`clouds::set_cover`) |
| Size | `shape_size`, `detail_size` and `weather_size` together, so a larger cloud is the same cloud (`clouds_hands::sized`) |
| Blow towards, Speed | `wind`, turned about: the march adds the wind to where it reads the weather, so the clouds go against it (`clouds_hands::blows`, `blown`) |
| Solid | `opacity` where the layer has one, else `density`: the march goes by the first |

Over a sky with painted clouds these stand in for them: the painting says where
they are, how thin they are and what colour, and the layer gives them their
form. **Place**, first in Shape, is off then, and Cover, Size and the rest of
what the painting has are off and say why. **Give them their own shape** and a
tick at **Place** set `own_place`: they go by their own numbers, and the painted
ones stay out of the sky.

A line over the bands says what keeps a change from being seen: the game's
lighting at Retail, clouds that are hidden, or numbers a running game holds
over the tag. It says too where the level's own sky lights the clouds
(`own_light::now`): its sun or moon then goes over **Sunlit side**,
**Sunlight** and **Shade**, in the level and in the pictures of now.

## In the sky

`app::clouds_hands` has the marks a picture draws round the clouds and what a
drag on them does. The picture asks for them with its eye and the way it
looks (`App::cloud_marks`). They lie flat on the clouds' base where that way
meets it, so they are as large to the eye as a cloud there.

| Grip | Drag | Fields |
|---|---|---|
| `Body`, a cloud | where the pointer goes; level, it goes round the eye and no nearer | `offset` |
| `Body` with the wheel | nearer or further, as large to the eye as before | `altitude`, `thickness`, `density`, the three sizes, `offset` |
| `Size`, a square of the inner ring | out and in | the three sizes, and `offset`, so the cloud under the marks stays |
| `Cover`, on the outer ring | out for more | `coverage` and its light |
| `Depth`, the end of the stem | up and down | `thickness` |
| `Wind`, the arrow's tip | the way they go, longer for faster | `wind` |

`clouds_hold` begins a drag, `clouds_pull` and `clouds_wheel` go on with it
and `clouds_let_go` ends or undoes it. Each step is worked out from the layer
the drag began on, so it does not drift. Clouds the painted sky places cannot
be moved, sized or given a cover, and `clouds_hold` says so. A sky's own clouds
have the same marks without the stem, for they have no depth.

The Skybox screen draws the marks and takes the drags
([skybox.md](design/skybox.md#the-picture), `ui/screens/skybox/picture.rs`).
World's picture has the same marks while the Clouds tab is in front
(`viewport/cloud_marks.rs`, `viewport/daylight.rs`): the blue ring is the cover,
the white one the size, the stem the thickness and the gold arrow the wind.
Escape puts a drag back. **Test** the walk
`change_the_clouds_by_card_and_by_mark`.

The eye on the clouds' row takes them out of every picture here and leaves
the level as it is (`clouds::set_hidden`).

## The pictures

`CloudPreview` runs the game's own cloud pass over a plain sky, for
`SETTLE` (12) frames of one camera: the pass draws a quarter of the pixels a
frame and takes the rest from its history. `Pictures` keeps a texture for
each card and draws one again when its layer or its sun changes, at most one
a frame. The two at the top are drawn at once.

- **The camera** stands on the ground and looks up at the clouds, 50 degrees
  round from the sun, with the horizon at the foot (`clouds_view::look_up`).
- **The light** is that of the hour (`clouds_render::by_day`): the sun by its
  height, and the moon at night.
- **The sky** behind is one colour by the sun's height (`sky_colour`). The
  level's painted sky is not there, so a layer it places is drawn by its own
  cover instead, and the pane says so.

`clouds.render` writes a larger one as a PNG. Its camera goes round the
middle of the slab over the map's origin (`clouds_view::camera`), which shows
the shape of the layer from the side.

## In the viewport

Every edit (`clouds::put`) puts the layer in the process-global cloud state
(`clouds::publish`, `sky_clouds::set`) in the same call, with no engine
process. The level frame's graph draws the layer in force with the game's own
clouds pass (`Look::clouds`, `sky_clouds::get`). A map's `clds` tag is put in
force when the map or its tags change (`clouds::sync`).

`clouds::show_now` stands over that for as long as it is asked for each
frame. It writes nothing, so a ready-made sky that was only looked at leaves
no undo step and nothing to save.

With no native world no level frame is drawn, and no clouds with it.

## In the browser

The pane, the marks in the sky, the ready-made skies and the cover on the time
bar are the same files. Where the clouds are kept is not: a page cannot write
`content/sky`, so they are a document of the level's beside its sky
(`app/environment/level_clouds.rs`, `app/browser/clouds.rs`).

```text
 the open map's clds tag, else the game's own for it ──> shown, and stay
 tags/<map>.clds.yaml of the package saves go to    <──> shown and changed
```

| The level | In the browser |
|---|---|
| has clouds from the game (`clouds::shipped`, the items of `content/sky`), or a `clds` tag | They are shown. The numbers, the ready-made skies and the drags are off, and a line says why. **Hour by hour** works |
| has none | **Add clouds** gives it the usual ones, and every edit works |
| is a map made here ([web-editor.md](../studio-web/web-editor.md#a-map-made-here)) | They are its sky's own ([one set of clouds](design/skybox.md#one-set-of-clouds)). The Skybox's **Build** gives them their depth in the map |
| has some the page keeps | They are there when it opens. **Put back** goes to the clouds it opened with, or was given |

- There is no **Save**: a change is written once it rests, as an item of kind
  `tag` at `sky\clouds` for that level alone, and a build of the package puts it
  in the map: the Skybox's **Build**, or `h2studio`. A map has one such tag, which is why a level that
  has clouds already is given no others.
- Each edit, adding them and taking them out are steps of the level's own Undo,
  and Redo has them too (`Step::LevelClouds`).
- A file that does not read is left as it is, and the pane says why.
- The page's picture draws them by the game's own pass
  ([viewport-desk.md](../studio-web/viewport-desk.md#the-picture)). Where a
  level's sky paints clouds these stand in for, the page paints those whole and
  draws none of these (`level_clouds::in_the_painting`): that picture has one
  kind too.

## Interfaces

- `clouds.style {name?}` puts a ready-made sky on the tag. Without `name` it
  lists them.
- `clouds.render {path, size?, yaw?, pitch?, zoom?, style?}` writes a picture
  of the clouds as a PNG.

Both are in [agent-api-workspace.md](agent-api/agent-api-workspace.md).

## Rules and limits

- A map with no `clds` tag has **Add clouds** and nothing else. A map made here
  has no such button: its clouds are layers of its sky.
- `offset` follows the painted block in the root. A map whose tag was built
  before the field existed is not read (`sky_clouds::tag::read_root`,
  `app::clouds::find`), and the pane says to build the map again.
- A picture has no terrain, painted sky or sky cube. It shows the clouds'
  shape and light, not the level's whole frame.
- `clouds.render` answers `NO_GPU` with no adapter.

## Not verified

- Any of the pane in a window, and what its pictures cost on Studio's device.
- The clouds in a browser: how they look, and what they cost a frame.
- That a picture has the clouds as bright as the level's own frame has them:
  the sky cube's light is not in it.

## Related

[clouds.md](../../engine/native-render/post/clouds.md) (the march and the
tag), [light-lens.md](light-lens.md) (the save), [water-and-sky.md](water-and-sky.md)
(the Sky tool), [design/skybox.md](design/skybox.md) (the list).
