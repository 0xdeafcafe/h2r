# Water and sky for a new map

Status: Partly built. Studio keeps, edits, draws and builds both documents, through `level_sky.*` and `level_water.*`. The World screen's Water and Sky tools make and change them.
Code: the documents `crates/tools/sky-edit` (`Sky::apply`, `Sky::at`, `Now::light`) and `crates/tools/water-edit` (`Waters::apply`, `Waters::lay`, `Laid::mesh`); in Studio `crates/apps/studio/src/app/environment/` (`level_docs.rs`, `level_sky.rs`, `level_water.rs`) and `crates/apps/studio/src/api/level_sky.rs`, `level_water.rs`; the Water tool `crates/apps/studio/src/app/pools.rs`, `crates/apps/studio/src/viewport/pool_tool.rs` and `crates/apps/studio/src/ui/screens/world/water.rs`; the Sky tool `crates/apps/studio/src/ui/screens/world/sky.rs`; the picture `crates/tools/level-picture/src/dress.rs`; the build `crates/tools/starter-map/src/sky.rs`; the game's water `crates/formats/level-packs/src/water_sheets.rs` and `crates/extensions/level-water/src/sheets.rs`. Tests: `src/tests/` in the two documents' crates, `*_tests.rs` beside Studio's files and in `api/tests/`.
Switch: none.

An author puts water and a sky on ground they have made. Each is one document
with edits that undo, laid over the [ground](ground.md) and read by Studio's
view, the checks and the map's package. The rule that must hold: what a
document can say and the game cannot draw is told, never left out in silence.

| Document | Crate | Holds |
|---|---|---|
| `Waters` | `water-edit` | how the ground's water level looks, and every other body of water |
| `Sky` | `sky-edit` | the day, the sun, a picture or a gradient, layers before it, fog areas, rain, snow, ash, lightning and wind |

Both crates open no file, start no thread and build for wasm.
[Placed water](water.md) and the [sky library](sky-library.md) are how a
running game takes water and skies, on any level.

## The water

```
 Waters ─► lay(ground) ─► Pools ─┬─► Laid::mesh   triangles: depth, shore, waves, foam, flow
   ▲                             ├─► at, sunk, ford, parts   what it does to the map
   └─ Op ◄─► the op that undoes  ├─► Laid::rects  what water.add places today
                                 └─► Laid::notes  what the author should know
```

| Water | Drawn by | Stands at | Reaches |
|---|---|---|---|
| the level | `ground_edit::Op::Water` sets its height; `Level` how it looks | one height for the map | all ground below it, and `past` units beyond the map |
| `Rectangle` | dragging it out, and turning it | `z` | its sides, over ground or none |
| `Outline` | up to 512 corners | `z` | its corners, over ground or none |
| `Lake` | a click and a height | `z` | the ground water from that place runs to |
| `River` | up to 256 bends, each with a width | its own height all the way down | half its width either side |

The level's height stays in the ground, because paint rules and new coasts go
by it.

### Lakes

Water runs along the lines the game's own triangles have, so the shore is
where the drawn ground comes out of it. A hollow as low with ground between is
another lake (**Test** `a_lake_fills_its_own_hollow_and_no_other`).

`lake::brims(ground, at, least)` gives the heights at which it runs over: into
the next hollow, then the one after, and last off the map. A height handle can
hold at each (**Test** `brims_are_where_a_lake_runs_over`).

### Rivers

```
 bends ─► smooth middle, a station every 0.75 units
       ─► from the mouth up: height = bed + deep, or the water below it when that is higher
       ─► evened out over 3 units, never raised
       ─► ends where it meets the level, a lake or a shape
       ─► speed: the same water passes every station
```

It never runs uphill, and stands behind a hump until it is over it (**Test**
`a_river_stands_behind_a_hump_until_it_is_over_it`). It lies on the ground as
it finds it. `river::dig` gives ground ops, cuts only, for a bed that goes
down all the way with both banks above the water (**Test**
`a_river_in_its_bed_runs_down_to_the_sea`). Lay the river again after them.

### Notes

| `Note` | Says |
|---|---|
| `Dry` | it is wet nowhere |
| `RunsOff {at}` | a lake reaches the edge of the ground |
| `LowBank {places, most}` | the ground beside a river is lower than its water; `river::dig` mends it |
| `TightBend {at}` | a river bends more sharply than it is wide |

### Looks

`Look` has a colour, clarity (how deep the bed is seen), waves (height,
length, speed), ripples, foam (width at the shore, how much, how much on
crests), shine, where its shore comes from (`shore`: `measured`, `made` or
`none`, [water.md](water.md#the-shore)) and optionally one of the game's own
water materials by name.
The presets are `sea`, `lake`, `river`, `marsh`, `ice melt`, `shallows`, `plain` and
`halo 3 water`. A map has up to 32 of its own, and one with a preset's name
takes its place.

In the game a sheet mirrors the sky that is over it: the level's document, once
the game has it. On a level that keeps its own it is a painted day sky, or
Last Resort's for `halo 3 water`.

The mirror is the mean of 12 degrees of sky a texel, and the same under the horizon
as over it, so calm water shows no outlines (`level_sky::mirrored`). It is
written again whenever the sky or the water changes. A level that a build opens
again, or that is closed, before that is done has it drawn to the end in the
background (`level_docs::Owed`).

`halo 3 water` is the game's `halo3` water style
([water.md](../../engine/native-render/water.md#presets)) in these numbers. A
sheet draws through that style, so its waves, foam on crests, colour, depth and
shine are Last Resort's: nothing is seen through it. Its maps come from the
Halo 3 levels you imported, and are made in code without one.

### The surface

| `Vertex` | Is |
|---|---|
| `depth` | water over the ground, below 0 under the bank |
| `shore` | distance to the shore, below 0 on land |
| `waves` | share of the look's wave height: 0 at the shore and in shallows, 1 in the open |
| `foam` | how much lies there, most at the shore |
| `flow` | world units a second; in a river fastest in the middle |
| `uv` | half a texture a unit; in a river across and against its run |

Level water begins as a few triangles, and each is halved across its longest
side with its neighbour until it is small for how near the shore is: 0.75
units by it, 8 in the open, larger past the map. No crack is left, and the
sheet ends under the bank (**Test**
`a_lake_has_no_cracks_and_ends_under_the_bank`). `most` holds the triangles
down by a coarser shore.

### What it does to the map

| Call on `Pools` | Answers |
|---|---|
| `at(ground, p)` | the body there, its height, depth and flow; the highest where two overlap |
| `sunk(ground, things)` | for each thing: dry, wading or under, and how deep |
| `over(ground, eye)` | the water an eye is under: its `Under` has the fog, colour, sound and whether one drowns |
| `ford(ground, p, who)` | whether `who` gets through there |
| `parts(ground, who, least)` | the parts of the map `who` gets about on, and whether water cuts what would be one |
| `Laid::extent(ground)` | its size, deepest place and area |

`Wader.ford` and `Climber.slope` come from measurements. Without them the
answer is `None` with what is missing (**Test**
`a_ford_is_judged_only_when_it_is_known`). A Warthog's are not known.

### As level rectangles

`Laid::rects(ground, most)` gives the level rectangles `water.add` takes. The
level is one. A lake is few, for the bank hides what runs on under it, and
none lies over other low ground or another rectangle. A map holds 64. A river
has no level height and is refused. Studio gives a game the meshes instead
([What the game draws](#what-the-game-draws)).

## The sky

World shows the hour, sun direction and whether the sky is kept for this
level. Sky lists the source tag with the presets. Day contains the clock
and Clouds sits above Fog. Run the day and Stands still each take one step
of Undo. An arrow press on the day line starts a new step after a drag.

```
 Sky ─► at(hour, seconds, picture) ─► Now ─┬─► colour(way)     what one sees
  ▲                                        ├─► light()         sun, moon, above, below, horizon
  └─ Op ◄─► the op that undoes             └─► panorama(rows)  all of it as one picture
  │
  ├─► air(hour, eye) ─► Air ─┬─► between(eye, place)  fog on one thing
  │                          └─► ramp(eye)            all of it as one fog for a view
  ├─► falls, strikes, flash, wind.at    rain, snow, ash, lightning, wind
  ├─► dials(hour)            every number and colour, by name
  └─► today(), shows()       what a running game takes and draws
```

Ways are unit vectors, +x north, +y west, +z up. Azimuth goes from north
towards west. Colours are in linear light.

| Part of `Sky` | Holds |
|---|---|
| `day` | `Clock`: still at an hour, or a day of so many minutes. `Path`: an arc given by its noon and the hour it rises, or a sun that stands |
| `sun` | strength, colour, size, glow, and how far the air reddens it when it is low |
| `backdrop` | `Gradient` (top, horizon, below, and up to eight stops between, each a colour at so many degrees up) or `Picture` (a named panorama, turned, tinted) |
| `horizon` | whether ground hides what is under it; off for a map in space |
| `turn` | degrees the picture and the layers are turned; the sun, and a moon across from it, go by the day |
| `layers` | up to 32, the furthest first |
| `light` | changes to the light the sky gives |
| `fog`, `weather`, `wind` | the air |

| `Kind` of layer | Is |
|---|---|
| `Stars` | seeded; they come out as the sun goes down |
| `Moon`, `Planet` | a body at a place, or across from the sun. The sun lights the side to it, or it has the `phase` it is given. `edge` is how soft its rim is, `dark` the colour of its dark places. A moon lights the night, and `lights` says how much of that goes to the ground, to the clouds and into the haze |
| `Ring` | a Halo one stands on: narrow overhead, wide at its feet (**Test** `a_ring_is_narrow_overhead_and_wide_at_its_foot`) |
| `Clouds` | cover, height, drift, size, raggedness. The cover is the share of the sky that is cloud |
| `Far` | hills round the horizon, taken into the air |
| `Piece` | scenery that is a shape: a part of one of the game's skies by name, or a mesh of the map's own, placed, turned, sized and stretched. The [Skybox screen](design/skybox.md) sets them (**Test** `a_piece_goes_by_its_numbers_and_by_the_turn_of_the_whole_sky`) |

`Sky::follows` is how much the whole sky goes with the eye. A sky of pieces
over one plain colour (`Backdrop::Plain`) has no painted dome
(`Sky::is_painted`).

A body can have a halo of its own colour (`Halo`). The colours of the gradient
run into each other with no crease at a stop and none brighter than the two it
is between (`Rise`, **Test** `tests/gradients.rs`). Clouds draw out into
streaks (`stretch`, `along`) and tear into wisps (`wisps`), and `moonlit` is
how much of a moon's colour they take on the side to it (**Test**
`tests/moments.rs`).

### Numbers over the day

A `Number` or a `Colour` is one value or a curve keyed by the hour
(`key-curves`). After the last key it goes on to the next day's first
(**Test** `a_keyed_number_goes_over_midnight_without_a_jump`). `Sky::dials`
lists each by name (`sun.strength`, `clouds.cover`, `mist.starts`) with its
range, unit and keys, and `Op::Number` and `Op::Colour` set one.
`Sky::turn_dial` gives the op for a value at an hour: a key there for one
with keys, the whole day for one without. `Sky::flip_key` puts a key at an
hour or takes it away (**Test**
`a_dial_with_keys_takes_a_value_at_an_hour_and_one_without_takes_it_all_day`).

`Day::hour_at(way)` gives the hour a sun dragged along its path stands for,
and `Day::heights` the line of a day bar.

### Light

| Light | Comes from |
|---|---|
| sun | its colour, reddened by the air at its height, less what clouds take |
| moon | the first moon that is up: `light.moon`, its phase and the dark of the sky. White moonlight is blue on the ground and a coloured moon gives its own colour, or `light.moon_colour` does |
| above | the mean of the sky one sees, by how squarely it falls on level ground |
| below | what the ground gives back; the lower sky when there is no horizon |
| horizon | the sky's mean just over the horizon, for fog |

`light.above` and `light.below` replace the sky's own, and `light.strength`
scales them. `Light::casts` is the lamp with the shadow.

The sun, the time of day and the sky a map wears have one home in Studio,
`app::environment` (`tag_sun`, `preview_now`). It holds the document and
answers for it; no other tool keeps a sun.

In the browser the page draws the same dome, fog and light over the level's
grey shape, and a picture comes from the page's file picker
([viewport-desk.md](../studio-web/viewport-desk.md#the-picture)).

### Pictures

A `Panorama` is twice as wide as high. Column `u` is azimuth `180 - 360u`
degrees and row `v` elevation `90 - 180v`, as
`crates/tools/content-kit/src/stage/sky.rs` reads one.

| Call | Does | Test |
|---|---|---|
| `mend_seam(degrees)` | takes the difference of the two sides off evenly; nothing is blurred | `a_mended_seam_meets_and_the_rest_stays` |
| `mend_poles(degrees)` | evens each row near a pole, down to one colour at it | `a_mended_pole_is_one_colour` |
| `paint(stroke)` | a brush sized in degrees, as wide at a pole as at the horizon, over the seam | `a_brush_is_as_wide_at_a_pole_and_over_the_seam` |
| `sun()` | the brightest patch, when one stands out | `the_sun_of_a_picture_is_found_and_a_dull_sky_has_none` |
| `Now::panorama(rows, with_sun)` | draws a sky of layers to a picture, to paint on | `layers_drawn_to_a_picture_look_the_same` |

Each edit gives the `Patch` it replaced, and `put` swaps it back. The
document names a picture; its pixels are kept beside it by the caller.

## Fog, rain, snow, ash and wind

| Part | Holds |
|---|---|
| `Fog` | everywhere, or a rectangle or outline with a floor and a ceiling; soft at its edge; its own colour or the sky's; where it starts, where it is full, how much it hides there, how much of the light on it it gives back; how low it lies |
| `Fall` (rain, snow, ash) | amount, speed, size, share of the wind |
| `weather.dry` | up to 256 places neither falls: under a roof, in a cave |
| `Lightning` | strikes a minute, how bright, how far off, thunder. The same moment always has the same strikes |
| `Wind` | its way, speed and gusts. Clouds go its way at their own `drift` |

An eye in a fog area sees that fog all round. Where areas overlap, the first
in the list leads by its share and the rest fill what is left (**Test**
`the_first_fog_leads_and_the_rest_fill_what_is_left`).

## In the editor

```
 level opens ─► level_docs::follow ─► sources/<map>/sky.json, water.json
                                          │
 level_sky.do / level_water.do ─► Op ─► document ─► undo step (Step::LevelSky, Step::LevelWater)
                                          │
              ┌───────────────────────────┼──────────────────────────┐
        Studio's picture          the package, half a second     a running game,
     (level-view, viewport)        after the last change         once they rest
```

| File in `sources/<map>/` | Is |
|---|---|
| `sky.json` | the `Sky` |
| `sky/<name>.png`, `sky/<name>.glb` | the pictures and the meshes it names |
| `sky-worn.json` | what the map was last built with; the build writes it |
| `water.json` | the `Waters` |
| `mood.json` | the mood the level has, and its locks ([level-mood.md](level-mood.md#kept-with-the-level)) |
| `fog.toml` | the mist of a map made here ([fog-document.md](../../tools/scenario-edit/fog-document.md#on-a-map-made-here)) |
| `fog-built.toml` | the mist in its built map; the build writes it |

The folder is the open map's own package, or for a level of the disc the
package edits go to. There the sky is an item of kind `skybox` as well
(`level_docs::give_level`), so the game puts it in the level when it loads it.
While the package lacks a file the sky names there is no item, and `problem`
says which file. A file that does not read is named (`problem`) and never
written over (**Test** `a_file_that_does_not_read_is_said_and_not_written_over`).

| Rule | Test |
|---|---|
| A drag is one undo step, and written once it pauses | `a_drag_of_one_control_is_one_step_and_adding_a_layer_is_its_own`, `a_drag_is_written_once_it_pauses_and_each_level_keeps_its_own` |
| A failed document write keeps its draft for the next save. A build waits for its source files to be written successfully | `a_failed_water_write_keeps_the_water_and_sky_for_the_next_save` |
| All changes of a call go in, or none | `all_of_a_call_goes_in_or_none_and_undo_takes_it_back_in_the_package_too` |
| While a level has a sky of its own, the time, the sun handle and the sun's strength change that sky | `the_time_bar_and_the_sun_handle_change_the_sky_and_the_game_gets_what_it_can` |
| All ground under the ground's water level is under water, with no document too | `all_below_the_ground_s_water_level_is_under_water_with_no_document` |
| The ground's paint has a shore round each body once it rests, and the built ground is dark where it is wet. `terrain.json` says where they stand (`pools`), for the build | `a_lake_paints_its_own_beach_and_takes_it_along`, `ground_is_dark_in_a_pool_and_just_round_it` |
| A level with no height sheet takes rectangles and outlines, and names the lakes and rivers left out | `a_level_with_no_height_sheet_has_pools_and_no_lakes_or_rivers` |
| **Build** of a map made here puts its sky in; `built` says whether the open map wears it | `a_map_made_here_wears_its_sky_and_says_whether_it_is_built_in` |
| A map built under its sky has that light in it, so the environment file sets no sun and no strength over it. The file is written again when the built map is read | `a_build_under_a_sky_puts_the_environment_file_right` |
| A sky has one set of clouds, its Clouds layers. A build paints them on a part of their own and lays the `clds` tag that stands in for it under Lighting Evolve ([one set of clouds](design/skybox.md#one-set-of-clouds)) | `a_build_lays_a_sky_s_clouds_with_depth_over_its_painted_ones`, `painted_clouds_are_a_part_of_their_own` |
| A level of the disc has its sky as an item of the package, for as long as all of its files are there | `a_level_of_the_disc_has_its_sky_as_an_item_of_the_package` |
| Its light is in the sky tag, so the environment file leaves it out | `a_level_of_the_disc_has_its_light_once_in_the_tag_or_in_the_file` |

The calls are in [the agent API](agent-api/agent-api-extensions.md#sky-and-water-of-a-level).

## The Water tool

**Water** in the World's strip makes these bodies and changes them. The
options bar has the three ways to make one, then the eyedropper and the
mirror. The keys 1 to 5 take them in that order while the pointer is over the
picture.

| Way | Gesture on ground with no water | Makes |
|---|---|---|
| **Sheet** | drag | a `Rectangle` between the corners, an eighth of a unit over the surface the drag began on, including a raised ground sheet. Its size stands beside it while it is dragged |
| **Fill the ground** | press in a hollow | a `Lake` there, as high as the hollow holds before it runs over |
| **Stream** | press for each bend, from its source down; Return or a double click ends it | a `River`. Delete takes the last bend back, Escape all of them |

The last two are off, with why, on a level with no ground sheet.

| Tool | Gesture | Does |
|---|---|---|
| **Take a look** | press on water | the picked water has the look of that one. With none picked, the next water made has |
| **Mirror** | drag a line | a copy of the picked water on the other side of the line, as high and with all that is set of it. Its flow goes as a mirror shows. The copy is picked |

Neither moves the water it is pressed on. Each is one step of Undo.

| Gesture on water | Does |
|---|---|
| Press | picks it, and its numbers are in the pane |
| Drag what is picked | moves it |
| Drag a corner or a bend | moves that one. A rectangle keeps its turn and the corner across |
| Double click an edge | another corner, or a bend. A rectangle becomes an `Outline` |
| Drag the arrow over its middle, or Shift and the wheel | its height. A lake's arrow holds at each height it would run over at |
| Delete | the picked corner, else the water |
| Escape | lets go of the gesture, then of what is picked, then puts the tool away |

Places go by a sixteenth of a unit. Each drag has its own Undo step.
Shift-wheel adjustments are separate from drags. The tool
changes these bodies, the rectangles of [water.md](water.md) and the ground, and
Undo and Redo take the changes of all three in the order they were made
([Undo](environment-state.md#undo)).

| In the pane | Has |
|---|---|
| The picked water | Its name, over three tabs: **Look**, **Shape** and **Under it** |
| **Look** | [How it looks](#how-it-looks), with **Water of** ([Halo 1, Halo 2 or Halo 3](#water-of)) |
| **Shape** | Height, place, size, turn, flow and what the ground beneath allows. The size, place and turn of a rectangle placed with [`water.add`](water.md) too |
| **Under it** | How far one sees under water and the colour there, the looping sound of the level heard there, whether things float and whether it drowns |

Pick existing water under **Water** in **Level**. **All low ground** is
available on a ground sheet. Pick built-in water for its style controls.
The toolbar removes a selected sheet or body.

What a gesture makes of a body is `app::pools`, with no screen. **Tests:**
`app::pools`, `one_drag_on_the_ground_is_a_sheet_of_water`,
`a_sheet_of_water_has_its_numbers_and_takes_a_look_from_its_picture`.

Things float in Halo 3's water where **Float on it** is on, and its flow
carries them. An eye under it sees the fog and the colour
([water.md](../../engine/native-render/water.md#volumes)). The sound and the
drowning are kept in `water.json`; the game does neither. Halo 1's and Halo
2's water does none of these. The level view does not fog, so that a sea's
bed can be worked on.

### How it looks

| In **Look** | Does |
|---|---|
| Words, and **Set it** or Return | "rough and dark": a look, or a change to the one it has |
| The cards | a press gives the look to the picked water, or to all water of the level's own with **All water in this level**. A press on the one it has brings it back as it came. With nothing picked, the next water made has it |
| **How strong** | from plain still water (0) to the whole look (1) |
| **Mix in**, and its share | a second look blended in |
| **Goes with the mood** | the level's [mood](level-mood.md) says how the water looks. While it does, the strength and the mix are the mood's and are off here. It is the lock of the mood's Water row |
| A row for each part | its number, a lock, and an arrow back once it was changed by hand |
| **Keep as new** | a look of the level's own, made of the numbers of this one |
| **Original Xbox** | what goes across |

A look belongs to the map: all water with that look changes with it. A locked
part stays whatever is picked, and a part changed by hand stays when the
strength or the mix changes. How each look was picked and the locks are kept in
`mood.json` with the mood (`Held` in `app/water_look.rs`); the look itself is in
`water.json`. Each press or drag is one step of Undo.

Water the level came with has a style and a shore only, set under
[`water.set`](water.md), so neither a look nor a mood changes it, and the pane
says so. Its open sea is one water, with the foam along its beach.

The blend and the words are `water_edit::dress`. **Tests:** `dress`,
`app::water_look`, `api::tests::level_water_tests`.

### Water of

Any level can have the water of any of the three. `Body::of` and `Level::of`
(`water_edit::Halo`) say whose a sheet, a lake, a stream or the low ground is,
and the game draws it with that Halo's own preset
([water.md](../../engine/native-render/water.md#sheets)). A document says
nothing for Halo 3's, which is what water is until it is told otherwise. New
water of every kind starts as the Halo picked last, a rectangle and flooded low
ground too. With none picked it starts as Halo 3's, or as Halo 1's on a level
from Halo 1 (`Halo::usual_on`), and the tip of that one says so (a placed sheet's list marks it **(default)**).

| Water of | Has | Off in the pane, with why |
|---|---|---|
| Halo 1 | a tint, ripples that cross | Clear to, waves, foam, shine |
| Halo 2 | ripples over what is under it | Colour, Clear to, waves, foam, shine |
| Halo 3 | all of it | |

| Where | What it changes |
|---|---|
| **Water of** on the options bar | water about to be made. It is remembered for every level (`water-of.json`) |
| **Water of** in the pane | the picked water. A rectangle of [`water.add`](water.md) and water the level came with have **Original** too, as they were made. Water the level came with has **Default** as well, which goes by the lighting ([water.md](water.md#styles)) |
| **All water in this level** ticked | a pick is for all of it and for what is made next, as one step of Undo (`App::water_all_is`) |
| "halo 3 water" in the search, `level_water.of` | the same |

Water the level came with is part of it, its open sea too
([water.md](water.md#the-levels-own-water)), and the status line says when its
list is short. A look that is drawn with one of the
level's own materials has no Halo of its own; a pick for all of the water sets
such a look back to its numbers. The row **Water** in the level's list says
whose it is when all of it is one's.

**Tests:** `crates/tools/water-edit/src/tests/halos.rs`, `app::water_of`,
`a_sheet_of_another_game_s_water_is_flat_and_has_that_game_s_maps`; the walk
`lay_the_water_of_any_halo`.

## The Sky tool

**Sky** in the World's strip. Its pane is **Sky and weather**. The options bar runs the day, sets the time and
says what a drag turns; the sun has its handle in the picture. The pane has
five tabs, or one list of them, **Show**, where it is too narrow for all five:

| Tab | Has |
|---|---|
| **Mood** | The whole look in one pick: hour, light, clouds, fog, weather, wind, water, sound and picture, how strong it is and a second one mixed in ([level-mood.md](level-mood.md#the-tab)) |
| **Weather** | A weather in one pick or in words, how much of it, the time of day, and a row for each thing it set ([sky-weather.md](sky-weather.md#the-weather-tab)) |
| **Clouds** | The clouds of the level, whichever kind it has, with the same cards, numbers and marks ([clouds-editor.md](clouds-editor.md#two-homes)) |
| **Sky** | **Skies**, a press of which applies a whole sky; **Sun**; **Behind it all**, the backdrop and the colours from the top to the horizon; **In the sky**, the authored sky's [layers](design/skybox.md#the-list); **Night**; the day's keyframes, the world it stands on, its light and exposure. The way to the Skybox is here too |
| **Air** | **Fog** and the way to the Fog tool ([full editor](design/fog.md)), **Wind**, rain, snow, ash and lightning in full, and the air of the game's own light |

Under the bands, while the day or the light of the level is not saved, **Save** and
**Put back**, and **As the game has it** while anything is changed.

**Show day keyframes** opens a pane under the picture with a row for the horizon, for each part of the
sky and for what else has keys, midnight to midnight. It is the
[Skybox's pane](design/skybox.md#the-day), and a button in it adds the mists.

A level with no sky of its own has what it was made with in place of its own
sky's parts: **Sun**, **Ring, planet and moon**, **Clouds** and **What it stands
on** ([light-lens.md](light-lens.md#sections)). Its day is the one the game's
environment has, and a script that moves the sun is said.

| Rule | Test |
|---|---|
| A sky and an hour are each a press, and each a step of Undo | `a_level_gets_a_sky_a_day_and_fog_from_the_pane_and_undo_takes_each_back` |
| The key beside a number puts a key at this hour or takes it away. What has keys is off while the day runs | `the_day_is_dragged_and_a_number_takes_keys_over_it` |
| What is added goes behind what is nearer: stars, then bodies, clouds, hills | `what_is_added_goes_behind_what_is_nearer` |
| A level with no sky of its own has the parts it was made with | `a_level_with_no_sky_of_its_own_has_the_parts_it_was_made_with` |
| The night is changed, put back, and put back to what is saved | `the_night_is_changed_put_back_and_reverted_from_the_pane` |
| `env.tab`, Content > Sky and Level > Lightmaps open the band they ask for | `a_part_that_is_asked_for_opens_in_the_tool_that_has_it` |
| Every number the document has is in the pane with words of its own | `every_dial_of_every_preset_has_words` |
| Which look of the game draws what falls is said under it, once the sky has some | `each_look_of_the_game_is_said_of_what_the_sky_has` |

Fog in a part of the map, or low down, is drawn by no game and has no control. The places
rain is kept from are the API's to put down. Pieces are added by
the [Skybox screen](design/skybox.md)'s Library.

### In the picture

With the tool in hand (`crates/apps/studio/src/viewport/sky_tool.rs`):

| Gesture on the open sky | Does |
|---|---|
| Click | Picks the nearest thing there, and again the one behind it: pieces, then what is painted, the sun, and the clouds of the level's `clds` tag. The pane goes to its numbers |
| Shift click, Cmd click | Picks a run of the list, one more |
| Drag | Turns what **Drag turns** says: the sun, the whole sky but the sun, or what is picked. The Clouds tab has **From the level** and **From outside** in its place ([the bar](sky-weather.md#the-bar-over-the-picture)) |
| Shift while dragging | Round, and no higher or lower |
| Escape while dragging | Puts it back |

| What | A drag of the sun or of what is picked |
|---|---|
| A sun that goes across | The hour |
| A sun that stays in one place | Its place |
| A moon that goes with the sun | How far behind it it is |
| A body or a piece that stays | Its place, or the key of this hour. A piece goes round the eye at its distance |
| The ring, streaks of cloud | The way they lie, round only |
| Stars, hills, heaps of cloud | Refused, and said: they turn with the whole sky |

| Rule | Test |
|---|---|
| A drag is one step of Undo, and Escape puts it back | `one_drag_over_the_sky_turns_it_and_escape_puts_it_back`, `a_drag_over_the_sky_is_one_step_and_escape_puts_it_back` |
| A click goes through what is there | `a_click_picks_the_nearest_and_again_what_is_behind_it` |

## In Studio's picture

`level_picture::dress::Dressing` is what a map wears over the level's own
picture, in the World (`level-view`) and in Studio's viewport alike:

| Part | Is | Left out |
|---|---|---|
| `Dome` | the whole sky as one picture: its backdrop, sun, layers and pieces. The picture a build would give the level (**Test** `a_map_made_here_shows_the_dome_a_build_would_give_it`). Pieces are cut from the open disc (`app::sky_scene`) | clouds that drift |
| `Haze` | the fog at the eye as one ramp by depth | fog that stands beside the eye's area |
| `Pool` | each body of water's own mesh, and each [placed](water.md) rectangle, with its ripples and waves under the light of the level's sky, its foam too. The foam is thin and broken, by the [game's own rule](../../engine/native-render/water.md#the-shore). How deep it is at a pixel comes from the picture behind it, so a level with no height sheet is seen into and foams at its shore too. From under it, the water between the eye and its top hides what is above | waves that move; anything but the sky in its mirror (a plain day's where the map has no sky of its own); a placed rectangle's look and [style](water.md#styles), which the game alone draws |

A map that already wears its sky has no dome drawn over it (**Test**
`a_map_built_under_its_sky_has_nothing_set_over_it`). The light on the ground
and the objects is the lightmap's, so it changes with a build. The World shows
the sheets of its rain or snow ([weather.md](weather.md), "In the picture");
Studio's viewport does not, and lightning is not drawn. A drag draws a smaller dome and fewer
triangles of water, and the whole follows when it rests.

## What the game draws

A map made here after a build, and a level of the disc whose package has a sky:

| Part | Retail | Evolve | Missing |
|---|---|---|---|
| Backdrop, sun, stars, moon, planet, ring, hills | yes, painted on the dome (`skybox::build`, `content_kit::stage::sky`) | yes | they stand still |
| Clouds | yes, still | yes, still | drift |
| Pieces (`Piece`) | yes, parts of the sky's model ([design/skybox.md](design/skybox.md), "In a game") | yes | they stand still, and no light falls on them |
| Light of the sun and the sky | yes, in the lightmap and the sky's light; on a level of the disc the baked light changes colour and its shadows stay ([design/skybox.md](design/skybox.md), "The level's light") | yes | |
| Fog | one over the whole map, by distance | the same | fog areas: the view's fog set from `Air::ramp` at the eye |
| A day that runs | no, the hour it was built at | yes, by the game's own path of the sun | the painted sky does not go with it; the document's path; numbers read at their hour |
| Rain, snow, ash, and the wind that leans them | Halo 2's own flat sheets, as an original Xbox draws them ([weather.md](weather.md)) | in the air, from the document itself | |
| Lightning, thunder and the weather's sound | no: Halo 2 has none of its own | yes | |
| Water: level, lakes, rivers, rectangles, outlines | yes, their own mesh with shore, foam, flow and waves | yes | nothing in split screen |
| Being in Halo 3's: floating, its flow, its fog | yes | yes | |
| Being in it: drowning, its sound | no | no | [below](#what-the-renderer-and-the-simulation-need) |

A build draws the dome from the document and packs it. Studio keeps the last
four it drew, so a build after another change does not draw it again
(`starter_map::sky::dress`, **Test** `a_sky_that_did_not_change_is_drawn_once`).
A sky with pictures of its own is drawn each time.

While a game runs, Evolve can also take the sun's place and strength, a day
that runs and the night's light of a document
(`Sky::today`, in the names of `sky_light::environment::EnvDoc` and
`sky_light::night::DIALS`, **Test** `every_name_is_one_the_game_has`). `today`
also has a cover for the clouds, which no game reads. Water is the same on
every level.

`water_edit::game::ROWS` and `sky_edit::game::ROWS` hold this list.
`Waters::shows` and `Sky::shows` give the rows a document needs, so Studio
marks a part where the author sets it.

### What the renderer and the simulation need

| Part | Needs |
|---|---|
| Drowning and the sound under water | a rule and a loop for a player whose head `sim_bridge::level_water::is_underwater` finds under it |
| Fog under water that nothing floats in | a volume for the eye alone: the one test is the simulation's |
| Water in split views | a pass per view |
| Ring, planet, moon and pieces that move | the sky draw taking a place, a tint and a strength for each part each frame |
| Fog areas | the view's fog (`frame_scene::view_fog::ViewFog`) set from `Air::ramp` |
| Wind | one value that painted clouds, waves and fog read too |
| Keys over the day | the game reading each number at its hour |

## Not verified

- No water and no sky from these documents has been looked at in Studio or in a game. The tests measure them, and "What the game draws" is read from the code.
- Whether a smooth sky shows bands once the map's bitmap is packed.
- What a paired game does while water is dragged on it: it loads its world again at each rest.
- The strength of the sky's light against the game's own, for one sky.
- How the presets look. Their numbers are chosen.
- How deep a Warthog, a Ghost or a player gets through (**S**: drive one into deepening water in a game).
- How much time a river's query takes on a long one: it looks at every station.

## Related

- [Ground](ground.md), [placed water](water.md), [the water renderer](../../engine/native-render/water.md)
- [Sky library](sky-library.md), [time of day](time-of-day.md), [clouds, the sun and the fog](../../engine/native-render/lighting/clouds-sun-fog.md)
