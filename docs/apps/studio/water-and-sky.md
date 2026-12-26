# Water and sky for a new map

Status: Partly built. The water core is built; the sky, fog and weather documents are design. No part of it is on Studio's screen or in a level.
Code: `crates/tools/water-edit` (`Waters::apply`, `Waters::lay`, `Laid::mesh`). Tests: `crates/tools/water-edit/src/tests/`.
Switch: none.

An author puts water and a sky on ground they have made. Each is one document
with edits that undo, laid over the [ground](ground.md) and read by Studio's
view, the checks and the map's package. The rule that must hold: what a
document can say and the game cannot draw is told, never left out in silence.

| Document | Crate | Holds |
|---|---|---|
| `Waters` | `water-edit` | how the ground's water level looks, and every other body of water |
| `Sky` (design) | `sky-edit` | a picture or layers, over the time of day |
| `Air` (design) | `sky-edit` | fog areas, rain, snow and wind |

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

## Sky (design)

```
                 ┌─ Picture: one panorama, imported or painted
 Sky ─ one of ───┤
                 └─ Layers: gradient, sun, moon, ring, planets, stars, clouds, distant ground
       │
       ├─ at(hour): every number is Keyed over the day (`key-curves`)
       └─► light: sun way and colour, sky and ground colour ─► the map's lights
           fog colour at the horizon                       ─► fog areas that follow the sky
```

| Part | Is |
|---|---|
| Picture | twice as wide as high. Column `u` is azimuth `180 - 360u` degrees and row `v` elevation `90 - 180v`, as `content-kit`'s stage reads one (`crates/tools/content-kit/src/stage/sky.rs`) |
| Seam | the first and last columns are blended over a chosen angle, and the rows next to a pole are averaged round it, more the nearer they are |
| Painting | a brush has a size in degrees on the sky, so a stroke is as wide at a pole as at the horizon and runs over the seam |
| Its light | the brightest patch is the sun, which the author can move; the rest averages to sky and ground colour |
| Layers | each with its own strength and a key track per number. A body's picture is art of the game or of the map, named as `sky_light::preset::Art` names it |
| Distant ground | a ring of hills from a seed or a picture's strip, at a distance, coloured into the horizon |

A sky of layers is written as a `sky_light::preset::SkyPreset` for what that
holds. The sun, the time of day and the sky a map wears stay with Studio's
`app::environment` (`tag_sun`, `preview_now`): it asks this document what the
hour looks like, and the lighting tool goes on asking it.

## Fog, rain, snow and wind (design)

| Part | Holds |
|---|---|
| Fog area | everywhere, a box or an outline with a floor and a ceiling; colour of its own or the sky's; from, to and most for distance; base and fall-off for height; how far its edge is soft |
| Rain, snow | how much, drop or flake size, fall speed, how much the wind takes it, the areas that are dry (under a roof) |
| Wind | its way, speed and gusts; one for the map. Waves, clouds, rain and snow take it unless they have their own |

Where fog areas overlap, the one named first in the list leads by its share
and the rest fill what is left.

## What the game draws

| Part | Today | Needs |
|---|---|---|
| The level, a lake, a flat shape | yes, as level rectangles in a look of the level's own (`water.add`) | the document's own mesh in the water pack: `level_packs::water_pack::Surface` holds any triangles |
| A river | no | the same; `water[0]` takes `waves`, `water[1]` takes `depth` |
| Colour, clarity, waves | the look's, not the document's | a `water_pack::Look` made from a `Look`: `WATER_DIFFUSE`, `WATER_MURKINESS`, `REFRACTION_EXTINCT_DISTANCE`, `WAVE_HEIGHT` |
| Foam at the shore | only where a look paints it from a map | foam from a vertex value, or a shape map made for the surface |
| Flow | one scroll for a look | a scroll for each vertex along `flow` |
| Floating and swimming | no: placed water adds no volume ([water.md](water.md)) | the simulation's own water bodies (`sim-core::water`) from `floats`, height and depth |
| Water in split views | no pass for it in multiview | a pass per view |
| A panorama as the sky | in Studio's content stage only | a sky stage in the game that draws one |
| Gradient, sun, ring, planet, moon | on a level whose sky has them, as a 3D sky ([3D sky](../../engine/native-render/notes/2026-12-07-3d-sky.md)) | the same bodies on a map with no retail sky |
| Stars and a moon's disc apart from the level's art | no | a star layer and a disc |
| Clouds | yes, with their shadow under Dynamic light | cover that also dims the sun |
| Distant ground | no | a far mesh drawn after the sky and before the level |
| Fog by distance and one plane | yes, one for a view (`frame_scene::view_fog::ViewFog`) | areas: the view's fog blended from those the eye is in |
| Rain and snow | the level's weather plates only (`native-render/src/weather_scene.rs`) | the same plates from this document |
| Wind | the fog layers' and the clouds' own | one value that all of them read |

Studio shows this list from the crate, so a part the game cannot draw is
marked where the author sets it.

## Not verified

- No water from this crate has been drawn in Studio or in a game. The tests measure it.
- How the presets look. Their numbers are chosen.
- How deep a Warthog, a Ghost or a player gets through (**S**: drive one into deepening water in a game).
- How much time a river's query takes on a long one: it looks at every station.
- The rows of "What the game draws" are read from the code and its pages, not from a run.

## Related

- [Ground](ground.md), [placed water](water.md), [the water renderer](../../engine/native-render/water.md)
- [Sky library](sky-library.md), [time of day](time-of-day.md), [clouds, the sun and the fog](../../engine/native-render/lighting/clouds-sun-fog.md)
