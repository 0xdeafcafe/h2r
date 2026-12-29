# The ground tool: one height sheet, shaped and sent live

Status: Partly built. The core, the editor's Ground and Paint, their calls, the sending to a running game and the build into a map made by New map are written. What has not been seen on screen or in a game is under [Not verified](#not-verified).
Code: `crates/tools/ground-edit/src/lib.rs` (`Ground`, `Op`); in Studio, `app/terrain.rs`; in a build, `crates/tools/starter-map/src/ground.rs`. Tests: `crates/tools/ground-edit/src/tests/`, `app/terrain/tests.rs`, `api/tests/terrain_tests.rs`, `crates/tools/starter-map/src/ground_tests.rs`.
Switch: none.

A level's ground is one sheet of heights over the whole map. The crate
holds the sheet, does every change to it as one operation, and gives the
game and the level build what they need from it. It opens no file, starts
no thread and builds for the browser. The rule: an operation happens whole
or not at all, and its undo gives back the same ground to the bit.

## How it works

```
 Op ──► draft: new values, read from the ground as it is
          │
          ▼
        commit: drop what is locked or the same, check each block's range
          │
          ├──► Change.blocks ──► Ground::patch ──► world.patch.set (running game)
          ├──► Change.edit   ──► History (undo, redo)
          └──► the sheet
                 ├──► Ground::triangles(budget) ──► drawing, collision
                 ├──► rules, then hand paint    ──► weights in every patch
                 ├──► Ground::lakes             ──► water sheets
                 └──► Ground::climb, .relief    ──► what the brush says
```

### The sheet

| Part | Is |
|---|---|
| Block | one live patch of the game ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md), "Live terrain patches"): 32 units, 64 x 64 cells, at a whole lattice cell |
| Sample | a height at a cell's corner, in whole 1/512 of a unit; neighbouring blocks share the samples on their edge |
| Hole, lock | a bit a cell, a bit a sample. Nothing but `lock` changes a locked sample, or the hole and hand paint of a cell with a locked corner |
| Paint | a cell's share of each of up to 4 materials, adding up to 255 |
| Size | up to 256 blocks, the most patches the game keeps. A 160 x 160 level is 25 |
| Range | a block's lowest and highest are at most 128 units apart, as the patch holds. An operation past that is refused, naming the block |

Heights are whole numbers and the sums are plain arithmetic, so the same
operation gives the same bits on every machine.

### Operations

| `Op` | Does |
|---|---|
| `stroke` | a brush along a path: `raise` (below 0 digs), `smooth`, `flatten` (to a height, or with `lean`, how far up for each unit east and north, to a slope through where it began), `cut_out`, `noise`, `cliff`, `hole`, `paint`, `blend_paint` (runs the paint under it into the paint round it), `copy_paint` (lays what another place is made of, from `from`) |
| `ramp` | ground laid along a path with heights, with banks; can only cut or only fill |
| `stamp` | copies a circle or an outline onto another place: turned, turned over (`flip`), larger, taller, with a soft edge, holes and hand paint too |
| `mirror` | copies the left of a line onto the right, mirrored or turned half round. In the seam's band both halves blend, so they still match. A cave all on the left is dug on the right as well |
| `slice` | cuts along a line and moves its left up or down, the whole side or fading over a reach |
| `extrude` | pulls an outlined area up or down on walls, keeping its shape or level |
| `lock` | locks an area, or frees it |
| `water` | sets the level everything under is water. The ground stays |
| `cave`, `uncave` | digs a tunnel or a chamber under the ground, with its rock ([Caves](#caves)), or fills it in |
| `join`, `unjoin` | meets a mesh piece's open rim, or lets go |
| `paint` | sets the materials and the rules that lay them |
| `fill` | paints an area by hand, or gives it back to the rules |
| `erode` | rain cuts channels and lays down what it carries; loose slopes settle to their rest. Strength of each, and time in steps |
| `regenerate` | new ground from a seed and a style: `hills`, `canyon`, `coast`, `mesa`, `snow_ridges` |
| `resize` | another number of blocks, on any side ([Larger and smaller](#larger-and-smaller)). What stays is the same to the bit |

A stroke's weight comes from the distance to its path, so it does not
depend on how often the mouse was read. `Drag` uses that: each step works
out only what the newest part of the path reaches, and the drag ends as the
ground the whole stroke would give (**Test**
`a_drag_ends_as_the_whole_stroke_would`). A 6 unit dab looks at 625 of a
160 x 160 level's 103,041 samples and changes one to four blocks (**Test**
`a_six_unit_stroke_touches_only_its_blocks`).

A height sheet has no upright wall and no overhang. The steepest wall is
one cell wide, and a cave is rock of its own under the sheet, joined to it.

### Weather and new ground

Both work on an area or the whole map, and both are done in steps:

```
 Run::new(ground, op) ─► step ─► step ─► ... ─► finish: one Edit, one undo
                          │ Change.blocks go to the game after each
                          ├─ stop at any step: finish, and Run::op is the op so far
                          └─ cancel: the ground as it was
```

| | `erode` | `regenerate` |
|---|---|---|
| Steps | `time`, 1 to 400 (40) | 12 as the new shape comes up, then 20 to 40 of weather |
| Given | `rain` and `settle` 0 to 1, `rest` (the slope loose ground lies at, 34 degrees), `seed` | `style`, `seed`, `rise`, `scale`, `level`; each style has its own when they are left out |
| Stopped after n | the same op with `time` n | the same op with `stop` n |

In the pane `rain`, `settle` and `time` are **Rain**, **Heat** and **How
long**; the Erode brush goes on for longer the higher its strength. While
either runs, **Stop here** and Escape keep what is done and **Put it back**
gives it up (**Test** `weather_goes_on_as_long_as_it_is_told_and_can_be_put_back`).

Locked ground and joins stay, and so does hand paint; rules follow the new
shape. The change eases in over `soft` world units from the area's edge and
from anything that stays. `Op` on its own does every step at once and gives
the same ground (**Test** `steps_add_up_to_the_op_and_one_undo`).

| Style | Lays |
|---|---|
| `hills` | a winding valley with a stream bed, and hills either side with open ground between. One, by the valley near the middle, is clearly the highest. Each is long on one side and steep on the other, with up to two bands of rock there |
| `canyon` | high ground cut by a winding floor through the middle and right across, its walls two cliffs with a shelf between, and roads out of it on both sides at 14 degrees |
| `coast` | sea, headlands and coves. A headland ends in a cliff, often with a shelf in it, over a strip of beach 4 units wide, and may have a stack or two off it. A cove has up to 17 units of beach at 6 degrees and climbs gently inland. At least every 70 units (1.1 times `scale`) a way up breaks the cliffs. The sea is the ground's water level; a whole map without one is given it, a part of a map is not |
| `mesa` | a flat floor with flat-topped, steep hills, one in the middle, each with a ramp to its top at 15 degrees where there is the most room for it |
| `snow_ridges` | one great ridge near the middle with a summit and a pass, two arms that join it, spurs down from them, and smaller ridges apart from it, each its own length, height and way, with drifts between |

A cliff's edge stands out and in by uneven buttresses, with a cleft here and
there (`Shape::broken`).

A step of rain (`rain.rs`) works out all of its water at once:

```
 flood in from the edge ─► run down from the top ─► cut ─────────► lay down
 every place has a way     each sample's water      by how much    in pools, and
 out, and pools spill      goes to its lower        drains through where the water
                           neighbours and adds up   and how steep  is slow
```

| So | Test |
|---|---|
| Hillsides shed their water unmarked; a gully starts where enough of it meets, and grows downhill as others join it | `gullies_grow_downhill_and_are_wider_than_a_sample` |
| A cut is 2 to 8 samples wide to each side, more where more water runs | the same |
| Gentle ground stays as it was, even in heavy rain | `heavy_rain_leaves_gentle_ground_as_it_was` |
| What is cut from a slope lies at its foot | `rain_cuts_channels_down_a_slope_and_lays_ground_below` |

The seed makes some rock harder and leads the water a little aside, so
gullies wander and join and do not lie side by side. Settling lays every
triangle that is steeper than `rest` flatter about its own middle, then
irons out the ripples that leaves. It loses no ground.

To look at the styles, erosion and the hand tools without a game or a GPU:

```sh
cargo run --release -p ground-edit --example draw -- FOLDER          # every picture
cargo run --release -p ground-edit --example draw -- FOLDER canyon   # those with this in their name
```

It writes a JPEG a subject, with a person's height and a Warthog's length to
judge size by, and prints under each style how much is flat, how steep it
gets, and how much of it a car reaches. The car's 25 degrees and 2 units are
assumed.

### Paint

```
 bottom material ─► rule 1 ─► rule 2 ─► ... ─► hand paint ─► weights (add up to 255)
 everything else    each covers what is        covers all    Patch.materials,
                    under it by its strength   the rules     Patch.weights
```

| Part | Is |
|---|---|
| Materials | 1 to 4 for the whole ground, by the game's names (`ground/<name>`, [below](#what-it-is-made-of); `starter/<name>`, `shad:<tag path>`, `dev`). The first is everything else |
| Rules | up to 16, from the bottom up, each laying one material with its own strength where all its tests hold |
| Hand paint | kept apart from the rules, a share of a cell for each material. No rule changes it; taking it off (`paint` or `fill` with no material) shows the rules again |
| Hidden material | the ground as if it had never been painted with it; its rules and hand paint are kept |

The limit is four for the whole ground, not for each block: a patch holds
four, and the game blends paint over the edge of two patches only when both
name the same ones.

| Test (`By`) | Measures |
|---|---|
| `slope` | degrees from level |
| `height` | world height |
| `facing` | degrees between the way the ground falls and a direction. Level ground faces no way |
| `water` | world units from the water's edge, 0 in the water, up to 64. The water is the ground's own level, and the lakes, rivers and pools of the level ([water-and-sky.md](water-and-sky.md#in-the-editor)): `Ground::set_pools` says where they are |
| `curve` | how far the ground stands above what is some way round it: below 0 a hollow, above 0 a ridge |
| `noise` | seeded, -1 to 1 |

A test passes between `from` and `to`, either of which can be left out, and
`soft` is how wide each limit is. `ragged` breaks a rule's soft edges up
with noise.

A stroke works out again only the cells it can reach: its own, those a
`curve` test compares with them, and the land round any that became wet or
dry (**Test** `a_sculpting_stroke_repaints_only_round_itself`). `Work.painted`
counts them.

### What it is made of

`ground_edit::materials` lists the ground and the cliffs of the disc's
levels: a name (`ground/coagulation_grass`), a kind (grass, dirt, sand, snow,
rock), a sort of country (valley, coast, island, desert, snow, bare rock),
the map and the shader. Nothing a level scatters over its land, stands on it
or draws in the air is in it (**Test**
`a_ground_is_never_made_of_what_only_stands_on_it`).

A level's ground is one picture laid once over the whole level, times
pictures that repeat. Its alpha says which of those shows, so one shader can
be two or three materials:

```
 coag_ground ── base, once over Coagulation ── colour, and alpha: which shows
                 ├── coag_grass   60 times over ── ground/coagulation_grass
                 └── dirt_pebble  60 times over ── ground/coagulation_dirt
```

The first picture belongs to where it lies on that one level, so it cannot be
laid on other ground as it is. `surface_materials::ground` makes a square of
ground from it, 16 units across, that repeats:

| Step | How |
|---|---|
| Size | measured on the level's own faces: how far one turn of the texture reaches, the middle one by area (`laid`). A small picture's repeat is that over its count in the shader |
| Which part of the first picture | a stretch that lies on the land, shows mostly the wanted picture, and is as bright as the level's ground usually is |
| Others in the blend | kept, at three tenths of the square at most |
| The first picture's light and dark | a third of it kept (`PATCHES`). It has a texel or two to the unit, so up close, and again every 16 units, its patches are smears (**Test** `a_tile_keeps_little_of_the_level_s_own_patches`) |
| Edges | one end of the stretch runs into the other, and the small pictures repeat a whole number of times, so there is no seam |

The running game does this for a live patch, and the World's own picture
for the sheet ([level-view.md](level-view.md#the-ground)), reading the level
the material is from and not the one that is open
(`level_objects::ground::picture`). As soon as one of a set's materials is a
level's ground the whole set repeats every 16 units, and any other material is
repeated to fill that.

```sh
h2 playspace grounds                        # the size of each picture on its own level
h2 playspace grounds --out "$TMPDIR/grounds" snow   # and the squares of some, as pictures
```

### Looks

`Look::dress` gives a `paint` operation for one of six starts. Its materials
come from the list above, those of its own country first (`Look::offers`).
Of two of a kind the first is taken.

| Look | Needs | Uses when it is there |
|---|---|---|
| `grass_and_rock` | grass, rock where it is steep | dirt on banks and in hollows, sand at the water |
| `island` | the same, of Delta Halo's | the same |
| `sand` | sand | dirt in hollows, rock where it is steep |
| `desert` | the same, of a dry canyon's | the same |
| `snow` | snow | dirt on banks, rock on ridges and where it is steep |
| `forerunner_floor` | Forerunner floor | dirt in hollows, Forerunner wall where it is steep |

A new sheet wears `grass_and_rock` (`Look::FIRST`), so ground that is only
shaped has rock on its cliffs and sand at its water (**Test**
`a_new_sheet_wears_ground_until_it_is_told`). While it has that look, New
ground lays its style's own with it: hills keep it, a canyon and a mesa are
`desert`, a coast is `island`, snow ridges are `snow`. A look or a layer
someone chose stays (**Test**
`new_land_wears_its_own_country_until_a_look_was_chosen`). New map's Ground
has the same look from the start.

Without what it needs a look is refused, naming it. `Dress.missing` lists
what it went without. Hand paint stays, in the new material of its kind or
else the bottom one.

`h2 playspace slopes` measures where retail ground changes, for the looks'
limits: for each level's visible surfaces under open sky it gives how steep
each kind of ground is, and the slopes at which a steeper kind is a
quarter, half and three quarters of the two. Half is a rule's `from`; the
quarters are about a third of its `soft` apart.

| Question | Answer |
|---|---|
| Which ground counts | within 20 units across of a start, squad, weapon, vehicle or goal, from 10 below it up to 6 above. The rest is `beyond_area` |
| What kind is a material | its shader's name; when that says none, the names of its pictures; when they say none, the surface the game takes it for (`Said`). `said_by` tells which |
| A ground that blends kinds in one shader (`coag_ground`) | its area is shared evenly between them |
| Ground of stone by its surface alone | no kind (`no_kind_area`), and named on the screen |
| Built materials, and water | left out (`not_ground_area`) |

`materials` lists every one with its own slopes, surface and pictures. A
kind's limits go into a look only once grass, dirt, sand, snow and rock each
have ground of their own in the measurement.

```sh
h2 playspace slopes --out "$TMPDIR/ground-slopes.json"   # every level on the disc
h2 playspace slopes coagulation zanzibar                 # some, to the screen
```

### Triangles

Each block is two right-angled triangles, halved at the middle of the long
side as often as the ground needs. A sample is kept when it is off that
side by more than the tolerance, or when a finer kept sample needs it. The
two triangles at a side share the sample, in one block or two, so blocks
meet exactly at any detail.

| Budget | Value |
|---|---|
| Default | 16,000 triangles, 0.03 units |
| Most | 32,767, a level's collision surfaces (`collision_build::Limits::HALO2`) |
| Over it | the tolerance rises to the smallest that fits; `Built.tolerance` and `Built.worst` say what was lost |
| Refused | when the edges of holes and joins, which are exact, need more on their own; the costliest blocks are named |

The collision's tree has 30 to 50 levels at the default budget
([The depth of a tree](../../tools/mesh-edit/modeling.md#the-depth-of-a-tree)).

Drawing and collision read the same triangles (`Built::polygons`). The
live patches are always at full detail, so the running game and the built
level differ by up to `Built.worst`.

### Joins

A join is the open rim of a cave's mouth or a building. The cells it covers or
crosses leave the sheet, the ground round it eases to the rim's height, and
a strip of triangles fills the gap between the sheet's own samples and the
rim's own corners. The strip is worked out when it is asked for, so it
follows later strokes.

A structure from the library is placed on the ground with its measured rim:

| Step | Call |
|---|---|
| 1. Move the rim's corners to where the piece stands | the placer's own |
| 2. Meet it | `Op::Join { id, outline, blend }`, one for each closed rim; `outline` is the corners in world units, height included, either way round |
| 3. Draw and collide with the gap | `Ground::strips`, or `Built.strips`, beside the piece's own triangles |
| 4. Send the ground | `Change.blocks`, as for any operation. The live patch shows the covered cells as holes |
| Move it | undo the join, then join at the new place. Joining again under the same `id` moves the join and leaves the ground eased at the old place |
| Take it away | undo, or `Op::Unjoin { id }`, which closes the sheet and leaves the heights |

`Ground::joins` lists what is placed. A rim cannot cross itself, leave the
ground or take a cell another join has. The strip uses the rim's corners as
they are, so it meets the piece without a crack only when they are the
piece's own vertices.

The joins of a cave's mouths are named `cave/<cave>/<n>`. They come and go with
the cave, and `join` and `unjoin` refuse those names.

### Lakes

`Ground::lakes` gives each separate body of water: its outer shore and its
islands' shores where the level cuts the game's triangles, the greatest
depth and where, the area, and whether it runs off the map.
`Lake::simple` gives the shore with few corners, for dragging.

### Who can climb it

`Ground::climb` floods from the ground round the brush to its highest and
lowest places, over cells within a climber's slope or step, keeping half
its width clear. The numbers come from `blockout_build::Gauges::climbers`:
the player's and those of what drives on wheels or tracks from the base
map's tags, unless a game measured the vehicle (`measured.climb`). What
hovers has no slope in its tag: until it is measured the answer is "not
known", with what is missing.

### Who gets where

`Ground::way_off` floods the whole ground from the level's player starts, over
what the player climbs and down anything, and gives the place at the sheet's
edge it reaches. `Ground::slopes` counts the separate places a climber cannot
climb. Both go by the ground on foot: a jump is not counted, nor is what
stands on the ground, so a wall at the edge does not clear the warning. With
no player start on the ground there is no verdict.

## In the editor

Ground (T) and Paint (B) are two of the World's tools
([screens.md](screens.md), "The World's tools"). Both work on the same
sheet, one for each level.

With the pointer over the ground, Return dabs with Raise, Dig, Erode,
Paint, the paint eraser, Blend or Stamp. In Paint > Things, Return lays one dab of the
picked rocks or plants.

In Paint, each row shows a thumbnail, visibility and measured coverage.
Under them are the picked layer's own fields:

| Field | What it does | Where it shows |
|---|---|---|
| Material | Browse finds another, Open opens its shader where the level has it, Clear leaves the layer plain (`dev`) | everywhere |
| Texture size | how far one repeat reaches, 1 to 16 units. It goes to the nearest size that fits a square of ground (16 units) a whole number of times, so its edges meet | everywhere |
| Turn | quarter turns, for the same reason | everywhere |
| Sounds like | the global material of the built ground: grass, dirt, sand, snow or rock. Where two layers meet, all of that part is the one most of it shows. Until it is set, what the layer is a picture of | the built level |

A layer holds them as `times`, `turns` and `sounds`
(`ground_edit::Material`), left out of the file until they are set. A live
patch and Studio's picture know a material by its name alone, so there the
size and turn are the end of it, `ground/coagulation_grass?times=4&turns=1`
(`surface_materials::lay`, `Material::drawn`), and the picture is repeated and
turned to match (`level_objects::ground::picture::laid`). The build gives each
grain its own repeat (`starter_map::ground`, **Test**
`a_layer_is_built_in_its_own_size_turn_and_sound`).

**Plants on this layer** grows a set of small plants where the layer lies now
(`app::plants::layer`). **Grass blades** is the set, from this level or another;
**How thick** is how many cells of the ground have one, 100% being 3 to the
square unit. None grows under a floor that lies on the ground. They are the
level's own laid plants: the plant brush adds to them, the eraser takes them
off, and each change is one step of Undo (**Test**
`a_layer_grows_its_own_plants_as_thick_as_it_says_and_only_where_it_lies`).
Paint laid later has none until **How thick** is set again. The browser has no
plant palettes, so there both are off.

**Paint plants** opens the desktop Things brush on Plants. See
`ui/screens/world/paint.rs`, `paint/grass.rs` and `paint/things.rs`.

```
 pointer ──► viewport::terrain_tool ─┐
 panes   ──► ui::screens::world      ├──► app::terrain ──► Op ──► Ground
 calls   ──► api::terrain ───────────┘         │
                                               ├──► sources/<map>/terrain.json
                                               └──► play::terrain ──► world.patch.set
```

| Part | How it is |
|---|---|
| No sheet | A level from the disc has none: its ground is structure, and the pane says so. **Lay a ground sheet** puts a level one under all of it, at its lowest place, in the look [new ground wears](#looks). The structure stays, so the sheet lies with it. A map with a floor plate can give that up for it ([below](#what-stands-on-it)) |
| The file | `sources/<map>/terrain.json`: where the sheet is, and the steps that made it, not the heights. A map made by New map has it in its own package, where a build reads it (**Test** `a_map_made_here_keeps_its_ground_where_a_build_reads_it`); any other level has it in the package edits go to. The same steps give the same ground on every machine. It opens a few milliseconds a frame |
| A step | One drag, press or setting is one step of Undo. It counts once it is written: one that cannot be written is taken back. The steps a new level was made with (`made` in the file) are nobody's: Undo stops at the first thing a person did (**Test** `undo_stops_where_the_level_was_made`) |
| The game | Each block is one live patch. The changed ones go up to 16 in a call, one call at a time. Every 2 seconds the game's patches are listed, and what a map load dropped is sent again |
| No game | The picture shows the sheet's lines round the pointer, not its materials |
| The browser | The same tools. The page draws the sheet in the colours of its layers and keeps the file from visit to visit ([web-editor.md](../studio-web/web-editor.md#what-is-kept)). A map made there has its ground built in ([a map made here](../studio-web/web-editor.md#a-map-made-here)) |

### What stands on it

Starts, flags, items, vehicles and scenery that stand on the ground go up and
down with it (`app/terrain/stand.rs`, `scenario_edit::Session::carry`). One
stands on it when it is from 0.25 units under to 1 unit over it, with no floor
between; it keeps that distance. They move when a step is laid, undone or done
again, not while it is drawn. It is an edit of the level, and lasts when
the level is saved. It is no step of its own while Ground, Paint or Water is in
hand: it goes back and comes again with the step of the ground it belongs to
(`app/terrain/turn.rs`, **Test** `what_a_hill_carried_is_no_step_of_its_own`). AI squads' firing positions stay.

New map's **Empty** starts on a floor plate. A ground can take its place:

| Call | Does |
|---|---|
| `terrain.new {take_plate: true}` | lays the sheet where the plate's top is, takes the plate from the block-out, and stands what was on it on the ground |
| `terrain.take_plate` | the same for a ground that is there already, hills and all |
| `terrain.state` | `plate` names it: the lowest level floors at least 16 units a side |

A running game draws the plate until the map is built, so the sheet lies 0.02
units over it (**Test** `a_ground_takes_the_plates_place_and_what_stood_there_follows_it`).

### In the built map

New map's **Ground** has a sheet from the start
([editor-scenario.md](editor-scenario.md#new-maps)). `terrain.build` builds the
ground there is into the map, with the scenario as saved.
`blockout.build` builds it too, and starts the scenario again from the
template.

```
 terrain.json ──► triangles within the budget ──► structure BSP: drawn, solid
 materials    ──► squares from their levels   ──► grain and bumps, repeating
      │           (starter_map::ground)
      └─ tones, weights ──► one picture over all  ──► colour, and which grain shows
 sky.json     ──► sun and sky each place sees ──► its lightmap, with the brushes'
```

| Part | How it is |
|---|---|
| Two grains a face | the game's ground shader shows two pictures that repeat, blended by the alpha of a third that lies once over the map (`content_kit` `Material::Blend`). Faces go by the two materials that cover them most |
| Colour | in the picture that lies once over the map, as on the disc's levels: every material there by its share, the same whichever two a face has, so no edge of a face shows (`Ground::overs`, **Test** `every_pair_s_picture_has_the_colour_of_all_that_lies_there`) |
| Edges between materials | mixed texel by texel, 8 to the unit up to 2048 a side, and broken up by noise in bays and tufts |
| Grain | a square of ground with its colour taken out, so it is a mid grey from far off (`surface_materials::ground::grain`) |
| Bumps | one bump map for the whole ground, from all its grains (`surface_materials::ground::relief`): faces side by side are lit alike whichever two they have |
| Built again | a picture that did not change is not packed again (`content_kit::stage::bitmaps`), a level is read once however many materials are its own, and a square is kept |
| Light | the whole sheet is one chart, lit with what stands on it, so hills and buildings throw shadows on it (**Test** `open_ground_is_lit_as_one_with_what_stands_on_it`) |
| It stays here | the pictures are the disc's, so the map holds the mark and cannot be published, exported or sent to another machine ([structure-pack.md](structure-pack.md#built-from-your-disc)). The ground's own file has only the player's work in it, and is what others are sent to build the map from their own disc ([shared-recipes.md](shared-recipes.md)) |
| What was built | `sources/<map>/terrain-built.json` beside the ground. When the two are the same the game that runs the map needs no patches |

The built ground and the live one are never both there for long. In a game
that runs the map (`play/terrain.rs`, `play/terrain/lift.rs`):

```
 ground as built ──► nothing is sent
      │ it changes
      ▼
 every block goes as a patch ──► the game lists them all
      ▼
 collision again without the ground (edit.collision.commit)
 its parts are not drawn (render.toggle structure.cluster<C>.part<P>)
      ▼
 only what changes is sent, until the game loads a map
```

The parts are drawn again when the game loads another map. When a step fails
the built ground stays, and `built_stays` and the pane say why. A map built
again after the game loaded it is such a case: load it again.

The World's own picture does the same without being told the parts
([level-view.md](level-view.md#the-ground)).

### Ground's tools

| Tool | A press or drag | Held |
|---|---|---|
| Raise, Dig | shapes along the drag | Ctrl does the other, Shift smooths |
| Cut out | a trench along the drag, or a pit where one presses: walls and a level floor, or one as deep under the ground all along | |
| Cliff | the ground on the left of the drag goes up on a ragged wall and eases back over the soft edge | Ctrl drops it |
| Hole | takes the ground away along the drag, for a cellar or a lift. What is under it is the block-out's | Ctrl closes it, also from inside it (**Test** `a_hole_is_opened_and_closed_by_a_pointer_that_is_over_it`) |
| Cave | digs from where one goes in to where the drag ends: the opening, a tunnel with its rock, and a chamber, a wall or another opening ([below](#caves)). Going back along the drag shortens it | Ctrl fills in the stretch under the drag |
| Smooth, Roughen | evens out, or makes bumpy | Shift smooths |
| Flatten | brings to the height of the press, or the one in the pane, level or at an angle | Shift smooths, Option takes the height and slope under the pointer |
| Ramp | from its foot to its top | |
| Erode | wears down what is under the brush; Escape stops it | |
| New land | makes the ground under the brush anew, in a style and from a seed, eased into what is round it. There again makes another one in its place (**Test** `new_land_stays_under_the_brush_and_there_again_is_another_one`) | |
| Copy | the first press picks the ground, a drag places the copy: turned, mirrored, larger or taller as the pane says | Option picks other ground |
| Pull up | up, or down to push in | |
| Slice | a line: the ground on its left moves | |
| Mirror | a line: what is on its left is copied over the rest, with what stands on it ([Mirror](#mirror)) | |
| Water | sets the ground's water level: at the ground one presses, then up and down with the drag. In the water it goes on from the height it has | Ctrl takes the water away |
| Edge | a side or a corner of the sheet: outwards for more ground, inwards for less ([below](#larger-and-smaller)) | |
| Lock | keeps ground as it is | Ctrl lets it go |

`[` and `]` change the brush's size, with Shift its strength, and how wide the
next cave is. Shift held in
a drag keeps a line to every 15 degrees. `.`, or **Another one** in the pane,
does the last step again from the next seed where it has one: new land or
ground, weather, Roughen, Cliff, Cave. It is in the last one's place, still one step
of Undo, and **Put it back** gives the last one back.
**Mirror as I go** does each stroke on the other half as well. The pane also
has New ground and weather over the whole sheet, the water level, and the
checks: holes, whether a player walks off the edge, how many slopes each
vehicle cannot climb, and who goes in each cave. **In the
built map** says whether the map has the ground as it is. Its buttons are
**Build it in**, once the level is saved, and **Take the floor plate away**,
while there is one.

### Mirror

Mirror copies the ground on the left of its line, and what stands there, over
the other half: as in a mirror, or turned half round about the middle of the
line. **Takes along** and **Teams** in its pane turn the things and the change
of teams off, and **Volumes** and **Squads** take those along too.

```
 Mirror ─► Op::Mirror ─────► the ground and its caves     ground_edit
       ├─► copy_half ──────► placements, plants, flocks,  scenario_edit::Session
       │                     volumes and squads
       └─► terrain_along ──► water, buildings, block-out  app/terrain/along.rs
```

| What | On the other half |
|---|---|
| Weapons, vehicles, items, crates, scenery, machines, controls, lights, sounds, decals, creatures, plants | gone, and those of the kept half in their place, facing the other way round and as far over the ground |
| Starts, flags and bombs | the same, red's as blue's and blue's as red's. Other teams, and what is nobody's, stay whose they are |
| A teleporter, a territory or a hill all on the kept half | another one: its channel, its number or its hill is the next that is free. One on both halves stays one |
| A hill past the eighth | left out, and said: the game counts 8 |
| A lap's checkpoints | go on from the kept half's last, backwards in a mirror |
| A flag's area and label | go along |
| What stands within a quarter of a unit of a mirror's line, or of the middle of a half turn | stays, and is in both halves |
| What would be past the end of the ground sheet there | stays where it is, and is not copied |
| A flock | goes, with its area. One past the most the game runs in one place is left out, and said |
| A trigger volume, with **Volumes** | another box, with the name and `_b`, that kills where the first does. One of the other half goes, unless a script or another part of the map names it |
| A squad, with **Squads** | another one, with its starting locations, in a copy of its zone, with the name and `_b` and no order. A script still orders the first alone |
| A lake, a sheet of water | another one. One that is over the line, or a lake that is wet on both sides of it, stays one |
| A stream | another one. One over the line is cut there, and what is on the kept half goes |
| A structure, a building | half a turn stands any. A mirror stands one that is the same on both sides (**Test** `what_is_the_same_on_both_sides_stands_as_the_mirror_shows_it`), and names each it leaves out. The things a structure brought with it are its own, and the copy brings them when the map is built |
| A brush of the block-out | right after its own brush, so a cut takes from the same ones. A wedge lies along its other side in a mirror; a rock is only turned |
| A cave | dug on the other half in place of those there. One over the line stays, and one there is no room for is left out and said |
| A building, sheet of water or brush that would lie over its own copy | stays, and is in both halves |

A copy has no name for scripts, and a copied device is in its first one's
group. A second mirror on the same line puts each copy in the place of the last
one, under its name.

The ground, the level, its water, its structures and its block-out are
documents with steps of their own. Undo and Redo with Ground in hand take all
of them, in the order they were made, and a handle of the line takes the things to where it then is
(**Test** `a_mirror_takes_what_stands_there_along_and_one_undo_takes_both_back`,
`water_goes_along_with_the_ground_and_comes_back_with_it`,
`its_handles_take_the_things_to_the_new_line_and_escape_leaves_them`). In the
map's Undo the steps are one group (`app/together.rs`, **Test**
`the_maps_undo_takes_ground_things_and_water_as_one`). Where the ground is the
same on both halves already, the things still go, and are a step alone. A
document that was changed since keeps what it got at Undo, and the editor says
so. Structures show at once, and are in the map when it is built again
([structure-pack.md](structure-pack.md)).

### Larger and smaller

Edge drags the sheet's own edge by whole blocks (`app/terrain/edges.rs`,
`ground_edit::resize`). A press takes the nearest side, or the corner when a
second side is near, also from off the sheet. Nothing changes until the button
comes up: the new edge is drawn, the old one dashed, and beside the pointer is
how large it would be and what would go (**Test**
`a_side_dragged_out_is_one_step_and_nothing_changes_before_it_lets_go`).

```
 drag ─► Recipe::resized ─► Op::Resize {at, blocks}
                              │ the old ground where it was, to the bit
                              │ new land: on from the edge, evening out over 12 units
                              └► Op::Regenerate {area: outside the old sheet, laid_on}
                                 when the whole ground was made anew: the same
                                 style, seed and layout, a step a frame
```

| Part | Is |
|---|---|
| New land | hills go on as those hills, a coast as that coast, for the shape is laid out on the ground it was first made on (`Regenerate::laid_on`, **Test** `hills_go_on_as_hills`). Ground that was never made anew goes on as its edge is: level ground stays level. It wears the ground's rules, and paint by hand only where the whole edge had the same |
| `.`, Another one | other land past the edge, in the same step |
| What stands there | stays where it is, on a smaller sheet too. What would stand over nothing is counted |
| Cut off with the ground | a cave or a building's opening that is not all on what is left, by name. Undo gives it back (**Test** `undo_gives_back_the_ground_a_smaller_sheet_cut_off`) |
| Mirror as I go | the side across moves as far, so the middle of the map stays. Without it the middle moves by half of what is added |
| Limits | 1 block to 256, and some of the old ground stays |

`Edit` keeps the whole ground from before and after such a step, for each
sample and cell has another number. The level's lakes and rivers stay where
they are, and their shores are counted again on the new sheet
(`Ground::stands`). The running game's patches go by their place in the world,
so it is sent every block, and those that are gone are taken away at the next
list.

### Caves

The sheet has one height at a place, so a cave is rock of its own under it
(`ground_edit::cave`). One drag makes all of it, as one step of Undo:

```
 drag ─► Plan::cave ─► Op::Cave {path, width, height, room, rough, seed}
          how deep        │ rings of rock along the path, bands between them
                          ├─ ground over the roof ≥ 0.5 ──► floor, walls, roof
                          └─ less ──► a mouth: the walls go up to the ground,
                                      and their rim is a Join
```

| Part | Is |
|---|---|
| How deep | level from its opening while the hill ahead covers it, or else down at 20 degrees until there is ground for a roof. It dips under thin ground. **Deeper** takes it further down |
| Its far end | **Ends in**: a chamber, a wall of rock, or another opening. Where the drag comes out of a hillside it opens by itself, and ends there |
| Mouth | every stretch with too little ground over it. The ground meets its rim corner for corner, so there is no seam (**Test** `a_bend_and_a_shaking_hand_still_close`) |
| Rock | the first rock among the ground's layers, else what lies at the first opening (`Ground::rock`) |
| Refused, with why | a bend too tight for its width, a cave that meets itself or another, one that leaves the sheet, one with no opening or no roof |
| Afterwards | strokes and paint go on over it. New land and weather leave the ground over it as it is. Dug down to, its roof is named in the checks (`Ground::thin_roofs`) |
| Filled in | with Ctrl, the stretch under the drag. What is left on either side is a cave while it has an opening and a roof (**Test** `a_stretch_taken_out_of_the_middle_leaves_two_caves`) |

The last cave, or one that is pressed, has [handles](#handles). While Cave is
in hand the shape of each shows as lines, dashed where its walls run under the
ground.

**Checks** says who goes in each cave: the player and each vehicle, by its
width and height against the room between the walls, and by the steepest place
of the floor (`Dug::lets`). What has not been measured is said to be not known.

In a build (`starter_map::ground`) the rock is triangles of the structure as
the ground is: drawn, solid, and in the collision the AI's paths are made from
(`starter_map::navigation`), so they go in where the floor is no steeper than
they take. It wears the rock's picture and is lit with the rest, its floor by
what comes in at its mouths.

The level's picture shows a new cave at once: Studio sends its rock with the
blocks ([level-view.md](level-view.md#the-ground)).

The running game has no rock for a cave that is not in its map: it is sent the
ground closed over that one (`Ground::patches_with`) until **Build it in**, and
the checks say so.

A cave out of pieces is made with the block-out's floor, walls and roof, or a
`tunnel` or `cave` of a plan ([blockout.md](blockout.md)), with Hole or a
`join` where one goes in.

### Handles

What a tool just did has handles on it while that tool is in hand
(`app/terrain/grips.rs`). A drag of one does the step again from there, so
it is still one step of Undo, and Escape puts it back.

| After | Dots go over the level | Arrows go up and down |
|---|---|---|
| Raise, Dig, Cut out, Cliff | | the height of the stroke |
| Flatten | the way it rises, once it is not level | how steep it is |
| Ramp | its foot, its top | the height of each |
| Slice | the ends of the line | how far the side moves |
| Mirror | the ends of the line | |
| Pull up | where it is | how far it is pulled |
| Copy | where it is; the blue one on its rim turns it | |
| Water | | how high it stands |
| Cave | its opening, its far end and each point between; the wall, for its width; the chamber's wall | at its opening, how high it is; halfway along, how deep |

A cave's handles lie on the ground over it. It has them after other steps too,
once it is pressed, and there a drag is a step of its own (**Test**
`a_caves_handles_change_it_and_an_older_ones_are_a_step_of_their_own`). A
higher roof or a larger chamber takes the floor down where there is too little
ground over it (`Cave::under_roof`).

What it comes to stands beside the handle: a ramp's angle and rise, a line's
length and way, a turn. Shift turns and lays lines by 15 degrees. What stands
on the ground goes along. A place the ground cannot take is passed over: the
step stays as it last could be (**Test**
`a_handle_changes_the_step_it_is_on_and_escape_puts_it_back`).

### Paint's two sides

| Side | Lays |
|---|---|
| Ground | Up to 4 layers of [the disc's own ground](#what-it-is-made-of). The first is under all the rest; each other lies by its limits (slope, height), by hand, or both. Brush, eraser and fill work on the picked layer; Pick takes the one under the pointer. **Blend** runs the layers under it into each other. **Stamp** copies the paint of the place clicked first, and Ctrl click picks another (**Test** `blend_and_stamp_are_a_step_each_and_the_stamp_is_told_where_to_copy_from`). `1` to `6` take them in the order of the bar. **Start from** lays a look's layers ([Looks](#looks)) |
| Things | Up to 32 things from the palettes ([level-palettes.md](level-palettes.md)), mixed, with the scatter brush ([editor-scenario.md](editor-scenario.md#the-brush)). A thing the level lacks is listed with who has it. The Eraser takes laid [plants](editor-scenario.md#plants) off |

A layer's row shows its material, read off the disc once
([level-palettes.md](level-palettes.md#pictures)). **New layer** and
**Material** list the materials by picture, in groups by country, with a
search over names, kinds and levels. Layers cannot be put in another order.

The calls are `terrain.*`
([agent-api-extensions.md](agent-api/agent-api-extensions.md#ground-and-paint)).
`ground.*` is another feature, the AI ground.

## Not verified

- How the ring, the marks and the handles look on screen. No picture of them has been taken.
- A cave in a game: how its rock and its mouths look, how dark it is inside, whether a player and a Warthog go over the mouth without a catch, and whether the AI's paths go in. The tests check that ground and rock close, face inwards and build.
- A mirrored map with water, buildings, flocks and caves on it, on screen and in a game, and whether two streams that meet at the line look right there.
- Live ground past the bounds of the map a game runs: whether it is drawn and solid there before the map is built with it.
- How the materials look on a hill in a game, and that each reads (`h2 playspace grounds` checks all).
- The looks' limits (how steep is rock, how deep is a hollow) are chosen, not measured from retail levels, and no look has been seen in a game.
- How erosion and the styles look in a game. The tests count what they move.
- How New map's Ground looks: its hills are from numbers. What a player who climbs them finds at the sheet's edge is open air.
- A built ground in a game: its blend, its bumps (how steep they are is chosen, not measured) and how it meets the live patches, whose edges have no noise in them (`crates/tools/starter-map/tests/disc.rs` `a_new_map_is_ground_under_a_sky` builds one from the disc without a game).
- The built ground taken out of a running game. The calls are tested against an invented one (**Test** `the_ground_of_the_built_map_is_taken_out_of_the_game_solid_and_drawn`).
- An ick that starts beside a game running an older build of the map cannot tell, and hides parts by the newer one.
- How many surfaces the collision compiler splits on real ground, so how much of the 32,767 the default budget should leave.
- Whether a Warthog's and a Scorpion's engines carry them as far as their grip does, and what a Ghost climbs (**S**: drive each up ramps in a game).
