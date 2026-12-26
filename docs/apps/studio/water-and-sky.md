# Water and sky for a new map

Status: Partly built. Both cores are built. No part of them is on Studio's screen or in a level.
Code: `crates/tools/water-edit` (`Waters::apply`, `Waters::lay`, `Laid::mesh`), `crates/tools/sky-edit` (`Sky::apply`, `Sky::at`, `Now::light`). Tests: `src/tests/` in each.
Switch: none.

An author puts water and a sky on ground they have made. Each is one document
with edits that undo, laid over the [ground](ground.md) and read by Studio's
view, the checks and the map's package. The rule that must hold: what a
document can say and the game cannot draw is told, never left out in silence.

| Document | Crate | Holds |
|---|---|---|
| `Waters` | `water-edit` | how the ground's water level looks, and every other body of water |
| `Sky` | `sky-edit` | the day, the sun, a picture or a gradient, layers before it, fog areas, rain, snow, lightning and wind |

Both crates open no file, start no thread and build for wasm.
[Placed water](water.md) and the [sky library](sky-library.md) are how a
running game takes water and skies, on any level.

## Water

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
crests), shine and optionally one of the game's own water materials by name.
The presets are `sea`, `lake`, `river`, `marsh`, `ice melt` and `plain`. A map
has up to 32 of its own, and one with a preset's name takes its place.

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

### Placed in a running game today

`Laid::rects(ground, most)` gives the level rectangles `water.add` takes. The
level is one. A lake is few, for the bank hides what runs on under it, and
none lies over other low ground or another rectangle. A map holds 64. A river
is refused: the game places level water only.

## Sky

```
 Sky ─► at(hour, seconds, picture) ─► Now ─┬─► colour(way)     what one sees
  ▲                                        ├─► light()         sun, moon, above, below, horizon
  └─ Op ◄─► the op that undoes             └─► panorama(rows)  all of it as one picture
  │
  ├─► air(hour, eye) ─► Air ─┬─► between(eye, place)  fog on one thing
  │                          └─► ramp(eye)            all of it as one fog for a view
  ├─► falls, strikes, flash, wind.at    rain, snow, lightning, wind
  ├─► dials(hour)            every number and colour, by name
  └─► today(), shows()       what a running game takes and draws
```

Ways are unit vectors, +x north, +y west, +z up. Azimuth goes from north
towards west. Colours are in linear light.

| Part of `Sky` | Holds |
|---|---|
| `day` | `Clock`: still at an hour, or a day of so many minutes. `Path`: an arc given by its noon and the hour it rises, or a sun that stands |
| `sun` | strength, colour, size, glow, and how far the air reddens it when it is low |
| `backdrop` | `Gradient` (top, middle, horizon, below) or `Picture` (a named panorama, turned, tinted) |
| `horizon` | whether ground hides what is under it; off for a map in space |
| `turn` | degrees the picture and the layers are turned; the sun, and a moon across from it, go by the day |
| `layers` | up to 32, the furthest first |
| `light` | changes to the light the sky gives |
| `fog`, `weather`, `wind` | the air |

| `Kind` of layer | Is |
|---|---|
| `Stars` | seeded; they come out as the sun goes down |
| `Moon`, `Planet` | a body at a place, or across from the sun. The sun lights the side to it. A moon lights the night |
| `Ring` | a Halo one stands on: narrow overhead, wide at its feet (**Test** `a_ring_is_narrow_overhead_and_wide_at_its_foot`) |
| `Clouds` | cover, height, drift, size, raggedness. The cover is the share of the sky that is cloud |
| `Far` | hills round the horizon, taken into the air |
| `Model` | a sky model or far scenery: placed, turned, sized, and held to the eye or to the map |

### Numbers over the day

A `Number` or a `Colour` is one value or a curve keyed by the hour
(`key-curves`). After the last key it goes on to the next day's first
(**Test** `a_keyed_number_goes_over_midnight_without_a_jump`). `Sky::dials`
lists each by name (`sun.strength`, `clouds.cover`, `mist.starts`) with its
range, unit and keys, and `Op::Number` and `Op::Colour` set one.

`Day::hour_at(way)` gives the hour a sun dragged along its path stands for,
and `Day::heights` the line of a day bar.

### Light

| Light | Comes from |
|---|---|
| sun | its colour, reddened by the air at its height, less what clouds take |
| moon | the first moon that is up: `light.moon`, its phase and the dark of the sky |
| above | the mean of the sky one sees, by how squarely it falls on level ground |
| below | what the ground gives back; the lower sky when there is no horizon |
| horizon | the sky's mean just over the horizon, for fog |

`light.above` and `light.below` replace the sky's own, and `light.strength`
scales them. `Light::casts` is the lamp with the shadow.

The sun, the time of day and the sky a map wears have one home in Studio,
`app::environment` (`tag_sun`, `preview_now`). It holds the document and
answers for it; no other tool keeps a sun.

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

## Fog, rain, snow and wind

| Part | Holds |
|---|---|
| `Fog` | everywhere, or a rectangle or outline with a floor and a ceiling; soft at its edge; its own colour or the sky's; where it starts, where it is full, how much it hides there; how low it lies |
| `Fall` (rain, snow) | amount, speed, size, share of the wind |
| `weather.dry` | up to 256 places neither falls: under a roof, in a cave |
| `Lightning` | strikes a minute, how bright, how far off, thunder. The same moment always has the same strikes |
| `Wind` | its way, speed and gusts. Clouds go its way at their own `drift` |

An eye in a fog area sees that fog all round. Where areas overlap, the first
in the list leads by its share and the rest fill what is left (**Test**
`the_first_fog_leads_and_the_rest_fill_what_is_left`).

## What the game draws

`water_edit::game::ROWS` and `sky_edit::game::ROWS` hold what a running game
draws of each part, how, and what is missing. `Waters::shows` and
`Sky::shows` give the rows a document needs, so Studio marks a part where the
author sets it. `Sky::today` gives what the game can be set to, in the names
`sky_light::environment::EnvDoc`, `sky_clouds::FIELDS` and
`sky_light::night::DIALS` have (**Test** `every_name_is_one_the_game_has`).

What the renderer and the simulation need for the rest:

| Part | Today | Needs |
|---|---|---|
| Shores, rivers, outlines | level rectangles (`water.add`) | the document's own mesh in the water pack: `level_packs::water_pack::Surface` holds any triangles; `water[0]` takes `waves`, `water[1]` takes `depth` |
| Colour, clarity, waves | a look of the level's own | a `water_pack::Look` made from a `Look`: `WATER_DIFFUSE`, `WATER_MURKINESS`, `REFRACTION_EXTINCT_DISTANCE`, `WAVE_HEIGHT` |
| Foam, flow | what the look paints, one scroll | foam and a scroll from vertex values |
| Floating, swimming, being under | placed water adds no volume ([water.md](water.md)) | the simulation's own water bodies (`sim-core::water`), and the view's fog, colour and sound from `Under` |
| Water in split views | no pass for it in multiview | a pass per view |
| A panorama, or a gradient on a map with no retail sky | Studio's content stage draws a panorama | a sky pass that draws either |
| Ring, planet, moon | on a level whose sky has them, as a 3D sky ([3D sky](../../engine/native-render/notes/2026-12-07-3d-sky.md)) | the same bodies on any map |
| Stars, distant ground, a sky model of the map's own | the level's art | a pass of stars, a far mesh and a model, before the level |
| Fog | one for a view, by distance and one plane (`frame_scene::view_fog::ViewFog`) | the view's fog set from `Air::ramp` at the eye |
| Rain and snow | the level's plates (`native-render/src/weather_scene.rs`) | the same plates from `Sky::falls`, and `Weather::falls_at` for dry places |
| Lightning | nothing | `Sky::flash` on the sun's light, `Strike::heard` for thunder |
| Wind | the fog layers' and the clouds' own | one value that waves, fog, rain and snow read |
| Keys over the day | the game walks its own day | the game reading each number at its hour |

## Not verified

- No water and no sky from these crates has been drawn in Studio or in a game. The tests measure them.
- The way `wind.x` and `wind.y` carry the game's clouds, against this document's wind (**S**: set a west wind in a game and watch).
- The strength of the sky's light against the game's own, for one sky.
- How the presets look. Their numbers are chosen.
- How deep a Warthog, a Ghost or a player gets through (**S**: drive one into deepening water in a game).
- How much time a river's query takes on a long one: it looks at every station.
- The rows of "What the game draws" are read from the code and its pages, not from a run.

## Related

- [Ground](ground.md), [placed water](water.md), [the water renderer](../../engine/native-render/water.md)
- [Sky library](sky-library.md), [time of day](time-of-day.md), [clouds, the sun and the fog](../../engine/native-render/lighting/clouds-sun-fog.md)
