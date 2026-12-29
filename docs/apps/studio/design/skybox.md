# Skybox

Status: Partly built. The document, the pieces, the build, the list, the calls
and the screen are written. What the browser has of it is in
[In the browser](#in-the-browser), and
[what the screen lacks](#what-the-screen-lacks) is listed.
Code: `crates/tools/sky-edit/src/doc.rs` (`Piece`, `Cut`), `crates/tools/skybox/src/` (`Shape`, `Opened`, `Scene`, `edit`), `crates/tools/workspace/src/skybox_item.rs`, `crates/apps/studio/src/app/sky_scene.rs`, `crates/apps/studio/src/api/skybox.rs`; the list `crates/tools/sky-edit/src/arrange.rs` and `turn.rs`, `crates/apps/studio/src/app/sky_list.rs`, `crates/apps/studio/src/ui/screens/world/sky/layers.rs`, `crates/apps/studio/src/viewport/sky_tool.rs`, `crates/apps/studio/src/api/skybox_list.rs`; one layer by its numbers and a sky taken in part `crates/tools/skybox/src/take.rs`, `haze.rs` and `game.rs`, `crates/apps/studio/src/app/sky_place.rs`, `crates/apps/studio/src/api/skybox_place.rs`; the screen `crates/apps/studio/src/ui/screens/skybox/`, `crates/apps/studio/src/app/sky_screen.rs`, `sky_outside.rs` and `sky_shelf.rs`.
Tests: `crates/tools/sky-edit/src/tests/pieces.rs`, `crates/tools/skybox/src/tests.rs`, `crates/tools/workspace/src/skybox_item_tests.rs`, `crates/apps/studio/src/app/sky_scene_tests.rs`, `crates/apps/studio/src/app/browser/sky_parts_tests.rs`, `crates/apps/studio/src/api/tests/skybox_tests.rs`, `crates/apps/studio/src/ui/screens/skybox/tests.rs`, `crates/apps/studio/src/app/sky_screen_tests.rs`.
Switch: none.

```text
 pick move turn size | Preview settings | > Run the day                   Show | Light | [Build]
+------------------+-------------------------------------------+-------------------+
| In this sky  + v |                                           | [Picked] [Sky]    |
| [search        ] |                                           |  picture    [swap]|
|  ring          o |                                           |  place  across  k |
|  clouds_hi     o |        the sky, looked round in           |         up      k |
|  peaks_e       o |                                           |         away    k |
|  Behind it all   |              [what is picked]             |  size   wide tall |
| ---------------- |                                           |  colour           |
|  ## o Overhead   |  +-------------+                          |  what it lights   |
|  ## o            |  | the other   |                          |  in a game        |
|  ## o Horizon    |  | picture     |                          |  [Clouds] [Fog]   |
+------------------+-------------------------------------------+-------------------+
| [The day] [Pieces of the game's skies]                                           |
|  Horizon   |=====<>=====|=====<>=====|          painted in its colour, all day   |
|  Moon      |     <>            <>                                                |
+----------------------------------------------------------------------------------+
```

One screen for a level's whole sky as a scene: mountains, cliffs, a ring,
planets, ships, cloud sheets and suns, each a piece standing far off. It is a
page of the open level (`Page::Sky`, `sky:<map>`), as its cinematics are. It
edits the level's sky document (`sky.json`), so the World's Sky tool, its undo
and its hour are the same ones: a layer added there is in the list here.

| Part | Code in `crates/apps/studio/src/ui/screens/skybox/` |
|---|---|
| The keys, the panes, the status bar | `mod.rs` |
| The bar over the picture | `tools.rs` |
| The picture, its marks and what a press takes hold of | `picture.rs`, over `app/sky_screen.rs` and `app/sky_outside.rs` |
| In this sky: the list, and the colours behind it all | `left.rs` |
| Picked and Sky: the numbers | `side.rs` |
| The day | `../world/day.rs`, over `app/day_rows.rs`: the World's Sky and Fog tools' too |
| Pieces of the game's skies | `library.rs`, over `app/sky_shelf.rs`; what reads them `app/sky_shelf/read.rs`, on a thread natively and a thing a frame in the browser |
| Ready-made looks | `../world/sky/looks.rs`, over `sky_edit::looks` and `app/looks.rs`; one that is pointed at `app/environment/level_look.rs` |
| The window that opens a sky | `open.rs`, over `App::sky_places` |
| What is done to the sky with a piece of the disc | `Deed` in `app/sky_scene.rs` |

| Size | Points |
|---|---|
| Left pane | 240 |
| Right pane | the window's usual |
| Foot: expanded day, pieces and compact day | 356, 300 |
| The other picture, in the corner | 252 by 168. Left out where the picture is less than 2.2 times as wide or 1.6 times as high |

Picked pieces have a square preview beside their source and actions.
The source note includes the library name when available and the picture
dimensions. For a piece drawn over the sky without additive blending,
**clear edge** means a border pixel is fully transparent. **Paint**
opens the picture and definition fields. The preview's menu holds keying,
visibility and order. Pick the Sun row, its track in The day or the sun in the picture to see
its time, position and colour on the right. F looks at it, the arrows turn
it and K keys its values at the current hour. The Sun row sits above Behind
it all and stays out of layer ordering. `skybox.select` takes `sun: true`
on its own and `skybox.list` reports the selection in `sun`.

## What a piece is

| Part | Holds |
|---|---|
| From | A cut of one of the game's skies by name (map, model, section, part, and which separate bit of it), or a mesh of the maker's own in the package |
| Place, turn, size | Units from where one stands, degrees, times. About the piece's own middle. Each may have keys |
| Stretch | Times along each of its own sides |
| Tint, strength | Over its picture. Each may have keys |
| Picture | Its own, or one of the maker's in its place |
| Faces | Whether it turns to the eye wherever it is put. A flat one looks straight at the eye |
| Held | To the eye, or to the level, which one walks about in before it |
| Haze, foot | How much of it the air takes in the colour that is behind it, all over and at its lower edge. Each may have keys |

A build paints the haze into the piece's own picture, so a game draws it. A
picture that repeats up a piece cannot be hazed at its foot alone: the build
says so and leaves the foot out (**Test**
`a_piece_whose_picture_repeats_up_it_has_no_haze_of_its_own_at_its_foot`).

A cut is written down as its name and never as its shape, so the document of a
level can be shared: whoever builds it cuts the piece from their own disc. A
cut also has the name of the shader it had, so a different disc is told apart
rather than drawn wrong.

## The list

The top is nearest. The game draws a sky without depth, so the order is what
hides what, and a sheet of cloud over a hill has to be above it in the list.

It is one list for the whole sky (`app::sky_list`), and the Sky tool, the
picture and this screen pick in the same one. A sky's clouds are its Clouds
layers ([one set of clouds](#one-set-of-clouds)). A level whose sky document has
none may have clouds with depth of the game's
([clouds-editor.md](../clouds-editor.md)): they are a row too though they are no
layer of the document. The renderer draws them over all of the sky, so theirs
is the first row and stays there. **Add** has one Clouds.

| Gesture | Does |
|---|---|
| Click, Shift click, Cmd click | Picks one, a run, one more |
| Drag a row | Moves it nearer or further in the order |
| Click its eye, Alt click | Hides it; hides all others |
| Double click | Renames it |
| Hover | Outlines it in the picture |
| Right click | Duplicate, turn round to the other side, split into its separate bits, only this, show in the sky it is from, remove |
| Drop from the Library | A piece at that place in the order, standing where the picture looks |

In the Sky tool a row's menu has nearer, further, the other side, hide, show
nothing else, show all, copy, paste, duplicate and remove, and the name is a
field under the list. Copied layers are text, so they go to another level or
another window. A piece's own mesh and a picture are only named in it: a row
says **left out** until the level's package has them.

| Rule | Test |
|---|---|
| A run goes from the row pressed before it, and Command takes one more | `a_run_goes_from_the_one_pressed_before_it`, `one_more_is_picked_and_let_go_of_with_command` |
| All that is done to the picked rows is one step of Undo | `the_list_is_picked_ordered_named_and_taken_from_in_steps_of_undo` |
| Copy, Cut, Paste, Duplicate and Delete are the sky's while its tool is in hand and something of it is picked | `the_levels_keys_are_the_skys_while_its_tool_is_in_hand` |

## One set of clouds

A sky has its clouds once: the Clouds layers of its document. Their cover,
height, colour, shape and wind are the numbers of both kinds a game draws.
With Sun picked, **Layer** chooses the cloud sheet on the left. **Speed**
shows metres per second (3.048 metres to a world unit). **Drifts towards**
changes the wind direction shared by all sheets. **Edit clouds** picks the
sheet and opens its settings on the right.

```text
 the Clouds layers of the sky
   │
   ├─► painted, on a part of its own over the dome ──► Lighting Retail,
   │   (`painted\clouds`)                              the original Xbox,
   │                                                   Clouds off
   └─► the map's `clds` tag, which stands in for it ─► Lighting Evolve
       (`Sky::depth`: height, wind, sun)
```

The painting gives their place, cover and colour under both, so the two are
the same clouds, and a game shows one or the other and never both
([clouds.md](../../../engine/native-render/post/clouds.md#one-kind-at-a-time)).

| Part | How |
|---|---|
| The dome | The sky without its clouds. Layers over the clouds in the list (a hill, a moon in front of them) are cut out of the clouds' picture, and layers under them are on the dome (`Now::layered`) |
| The clouds' part | A half ball a little inside the dome, before the pieces, with a picture of the clouds alone and their cover in its alpha (`skybox::build::CLOUDS`) |
| The tag | The body every sky's clouds have (`SkyClouds::sheet`) at the nearest layer's height, going with its wind, lit from where the sky's sun or moon is at the hour the level is built at. It lists the painted shader, and those of any cloud piece the sky took from one of the game's (`Sky::depth_source`) |
| A sky with no clouds to see at that hour | No such part and no tag |
| Where the build is | A map made here has both from its build. A level of the disc has the painted part from the package's item; one with a layer of its own from the game has that stand in for it, and one with none keeps them painted |
| A document that had clouds with depth beside its layers | Read into one: the painted clouds it had hidden for them are shown again, and one with none gets a Clouds layer of their cover and height |

In Studio's picture, here, in the World and in a level's, they are painted: the
picture is the document's, and depth comes with the build. The painted ones
stand still in a game, and what has depth drifts with the wind.

(**Test** `a_build_lays_a_sky_s_clouds_with_depth_over_its_painted_ones`,
`painted_clouds_are_a_part_of_their_own`,
`a_map_is_built_again_for_clouds_of_another_height`)

## Ways in

| From | Opens |
|---|---|
| The command pane, Level > Land > Skybox, ⌥⌘K | This screen (`App::open_skybox`) |
| A sky tag's menu, **Take apart in the level** | The same, with that sky over the open level in pieces (`App::sky_take`) |
| The Sky tool's Skies band, **Take the level's own apart** | The same, with the sky the level was made with |
| The Sky tool's **Open the Skybox** | This screen |
| In the browser, Level > Land > Skybox | This screen, as a tab after the level's |

## The Library

Pieces cut from the game's own skies, shown by their pictures: All, Hills,
Clouds, Moons, Ring, Built, Glows, Backdrops, Mine, in a list where they have no room side by side. Search takes the piece's
name and its level's. The skies are read the first time the pane is in front,
one after another, and the pieces show as they come. **Mine** has the meshes
of the package and an **Add a mesh** card, which takes a `.glb`.

A card has every picture of the piece's shader laid as the game lays it, by the
texture slot its binding names (`skybox::look::row_of`). It is drawn four times
as large and shrunk, so a ring thinner than a pixel is one line.

| Gesture | Does |
|---|---|
| Hover a picture | Shows its level, face count and source picture sizes. Once the source sky is ready the card turns around the piece |
| Drag into the picture | Stands it where it is dropped, at the distance and size it has in its own sky |
| Double click | Adds it where it stands in its own sky |
| Right click | **Add**, **Use for what is picked**, and the sky it is from |
| **Swap** at the right, then a press on a piece | Swaps that piece's shape and keeps its place, size and keys. Escape keeps the one there is |

The sun, stars, moon, ring, clouds and far hills of the Sky pane are layers of
the same list, under **Add**. They are painted together behind all pieces, in
their order: the clouds on a part of their own, the rest on the dome.

## The picture

Selected pieces share a blue outline around the union of their projected
meshes. The piece under the pointer has a thinner outline.

| Gesture | Does |
|---|---|
| Drag on nothing | Looks round, from the level; goes round the sky, from outside |
| Wheel | Narrows and widens the view; from outside, nearer and further |
| Click | Picks the nearest thing whose picture is not clear there; again, the one behind it |
| Drag a thing | Slides it round the eye at its own distance |
| Shift while dragging | Holds it level, so that it only goes round |
| Drag an arm, with Move in hand | Moves it one way |
| Drag, with Turn in hand | Turns it over, or a piece about its middle |
| Drag a square at its edge, or anywhere with Size in hand | Sizes it. With ⌥ at a piece's corner its shape goes |
| Drag the dashed ring round a moon | How far its glow goes |
| ⌥ while dragging | Leaves the thing and moves a copy |
| Wheel with a piece held, or with ⌘ | Takes it nearer or further, and keeps how large it looks |
| Double click | Looks straight at it |
| Escape while dragging | Puts it back |

With the clouds of the level's [`clds` tag](../clouds-editor.md#in-the-sky)
picked and nothing else, the marks are round them (`picture.rs`, `Clouds`):

| Mark | Drag |
|---|---|
| Inside the ring, or anywhere with Move in hand | Moves the clouds. The wheel takes them nearer or further, Shift keeps them as far off |
| A square of the ring, or anywhere with Size in hand | How large they are |
| The square on the dashed ring | How much of the sky they cover |
| The handle over the middle | How deep they are |
| The handle at the side | Where the wind takes them, and how fast |

The arrows move them too. Where the painted sky says where they are, only the
wind and the depth have marks, and a drag on a cloud says why it stays. Only
the picture from the level has these clouds in it: from outside the status bar
says so (**Test** `a_press_on_the_clouds_takes_the_mark_under_it_or_a_cloud`).

A drag is one step of Undo (`App::sky_hold`, `sky_pull`, `sky_let_go`): each
move works out the whole sky it wants from the one there was when it began and
sends what differs.

The toolbar switches between **From the level** and **From outside**.
**From the level** is the picture the World has, drawn by the game's own
renderer with nothing of the World's tools over it (`Viewport::bare`), from the
place **Standing at** names: the middle, or one of the level's starts. The
World has its own view back when another page is in front. Where there is no
picture of the level, the sky is there by itself.

**From outside** is Studio's own (`app/sky_outside.rs`): the pieces where they
stand, the paint on a ball round them and the level's size at the middle. The
one that is not large is in the corner, and **Make it large** there changes
them. What Studio's own picture leaves out is said at the top of it.
Studio's own pictures are made on a thread: the last one stands, with its
marks where they were, until the next is in.

## The day

The strip compares light on an unobstructed horizontal surface at midnight,
06:00, noon and 18:00. It samples the sky document at one exposure, without
moving the clock. The chips show colour and linear luminance. The selected
hour shows linear RGB and the static build keeps the clock's starting hour.
Level photographs need a separate render at each hour and stay disabled.

Press a chip or use Return to go there. Right-click it or use Shift+F10 to
pin the current time or restore the original hour. A ruler menu can replace
any chip. Expand Ground light or Wind to change individual curves. In the
settings for **Light on the ground**, the sun arc scrubs time. With playback
held, drag the sun to set its
angles or the wind arrow to set direction and speed. Arrows adjust the
focused control. The controls use the same sky document as World.

The pieces have a compact timeline under their shelf. Its title or the
**The day** tab opens the taller timeline with the ground light samples.
Picking the sun opens this view and puts Clouds and Fog under the backdrop
controls at the left. The inspector heading follows the picked sky part while
the pane keeps its **Picked** tab.
**The day** is the kit's [timeline](../component-kit.md#the-timeline)
over 24 hours. Its first track is the horizon's colour, the next are what is in
the sky, nearest first, and then what else has keys. A track is painted in the
colour its part has at each hour, and a key on it stands for all of that part's
keys at that hour. It is the [Fog tool's pane](fog.md#by-the-hour) with the
sky's rows first.

| Button | Does |
|---|---|
| Play, or Space | Lets the day run, or stand still |
| Key, or K | A key on the picked track |
| Layers | Adds the level's mists, and the parts of the sky that have no keys yet |
| The arrow before a name | A track for each number and colour of that part, with its own keys. A number's track has a line, and a key on it drags up for more |

| Gesture | Does |
|---|---|
| Click or drag the ruler | Sets the hour, here and in a paired game |
| Drag a key | Takes all of its part's keys at that hour to another. Two may change places |
| Double click a track, or K with one picked | A key there: what it is at that hour, on what already has keys, or on its colour and strength |
| Delete | Takes the picked keys out |
| Click a track's name | Picks that part of the sky |
| Right click | Goes there, puts a key there, takes the picked ones out |

While the day runs a key cannot be put down: each frame has another hour.

## Keys of the keyboard

They are the rows of `Context::Skybox` in `app/shortcuts.rs`. While the day or
the colours have the keyboard, the arrows, Delete, F, K, `,` and `.` are
theirs.

| Key | Does |
|---|---|
| Q, W, E, R | Picks, moves, turns, sizes |
| Arrows, with ⇧ | What is picked half a degree round or up; five |
| `[` and `]` | Nearer and further in the order |
| H, ⇧H | Hides what is picked, or shows it; shows nothing else, or all again |
| ⌘C, ⌘X, ⌘V, ⌘D | Copies, cuts, pastes and duplicates |
| ⌘M | To the other side of the sky |
| Delete | Takes it out |
| K | A key at this hour on where what is picked is and how large, or takes those away |
| `,` and `.` | A quarter of an hour back and on |
| F, Tab | Looks at what is picked; from the level or from outside |
| A | Pieces of the game's skies |
| ⌘O | Opens one of the game's skies |
| Escape | Puts a drag back, or lets go of what is picked |
| ⌘Z, ⇧⌘Z | Undo and again, in steps of a whole drag |

## What is picked

A number drags sideways, takes a sum when clicked, and has a diamond that puts
a key at the hour shown. A colour is the colour kit's field; with keys it is a
gradient over the day. With several pieces picked a number is what they share,
and a drag changes each by as much. **In the game** at the foot says what the
built sky does not do of this piece, in words (`App::sky_in_game`).

**Across**, **Up** and **Away** are where its middle is seen from the eye:
degrees from north by way of west, degrees up, units off. A painted layer has
no Away, and stars, clouds and hills have none of the three. **Wide** and
**Tall** are how large it is seen, in units for a piece and in degrees for a
moon, a planet and hills. All of a drag starts from what the layer was when it
began, so a corner that is taken too small and back has lost nothing.

| Rule | Test |
|---|---|
| A layer goes where its numbers say, with the same side to the eye | `a_layer_goes_where_its_numbers_say_it_is_seen`, `a_layer_is_put_and_sized_by_its_numbers_each_one_step` |
| A corner keeps the shape and an edge does not | `a_corner_keeps_the_shape_and_an_edge_does_not` |
| A drag is one step, from what the layer was | `a_corner_that_is_dragged_goes_from_what_the_layer_was` |
| A piece that faces the eye does so wherever it is put | `a_piece_that_faces_the_eye_keeps_the_same_side_to_it_wherever_it_is` |

**Sky**, the tab beside it, has the sky's own: what is behind it all, its turn,
the sun and what the hour gives the level. **Clouds** and **Fog** open the
World with the level's clouds picked, a layer of the sky or
[its tag's](../clouds-editor.md), or on the
level's fog (`env.tab fog`). With those clouds picked in the list, **Picked**
has their pictures, ready-made skies and numbers, as the World does.

The colours behind it all stand under the list, from overhead to the horizon,
as an upright bar with a mark for each. A mark is dragged to another height, a
double click on the bar adds one, up to 8 between the ends, and Delete takes one out.

## Ready-made looks

The first band of **Sky** here and of the World's Sky tool. A look sets the sky,
with its clouds, and fog in one step of Undo (`App::look_give`).

| Look | Sky | Its clouds | Air and mist |
|---|---|---|---|
| Clear noon | Clear day, at 12:00 | the clear day's | a thin haze, no mist |
| Golden dusk | Golden evening | the evening's | the sky's haze, no mist |
| Overcast | Clear day, grey | one deck, 95% cover | a grey haze, no mist |
| Storm | Storm, with its rain and lightning | the storm's | the sky's murk, no mist |

- Each card is the look over a small valley, with its clouds, and names
  the parts it sets. Its tip has each part by its name in its own list.
- One that is pointed at is in the level's picture: sky, light, clouds, air and
  mist, under Evolve, which giving it chooses. The level keeps its own. How
  bright its night is comes only with the press.
- The clouds come with the sky, once ([one set of clouds](#one-set-of-clouds)).
  A map made here gets their depth from its next build. A level of the disc that
  has a layer of clouds with depth has it made this sky's (`clouds::of_look`:
  its height, wind and sun); one with none has them painted.
- A ready-made look clears mist over the whole ground. Each mist that was
  placed stays, which the band says.
- A map saved as a file of its own takes none, since its fog has nowhere to be
  kept. The cards say so.

(**Test** `crates/tools/sky-edit/src/tests/looks.rs`,
`crates/apps/studio/src/app/looks_tests.rs`)

## Opening one of the game's

⌘O or the open button over the list opens a window with every level by its
picture under **All**, **Multiplayer** and **Campaign**, and the maker's own
under **Mine**. A press on one shows its sky from outside. Hovering over
a level previews its sky in the large picture. A double click uses the sky
as soon as the read finishes. Changing the search, tab or selection or
closing the window cancels that request. An empty search result clears
the selection. Its sky
model comes in as pieces, each part one, at their own places, over what colour
the level clears to. Any of the pieces may be left out, and its light and its
fog are each ticked to come or not. A row dragged out of the window puts only
that piece in. A sky tag has no sound and no wind: those are its level's.

| Button | Does |
|---|---|
| **Use for this level** | Puts it in place of the level's sky, one step of undo. What is not ticked stays the level's |
| **Add these pieces** | Puts them over what is in the level's sky, each where it was seen, one step of undo |
| **Add to my skies** | Keeps it under a name for any level. Nothing changes on this one |

**My skies** are the maker's own and not a level's or a package's
(`<data>/studio/my-skies.json`). One names the pictures and meshes in it, and
another level's package has to be given those (**Test**
`a_sky_is_kept_among_your_own_and_worn_again`).

## In a game

A build writes a sky tag with a model of its own: the painted dome first, then
its clouds, then each piece as a part with its game shader. A piece that is not tinted or
swapped keeps the very shader it had. One that is has a copy of it with its
picture replaced, so it blends, tiles and moves as before. The renderer draws
only a sky's transparent parts whose shader has a sky pass
(`crates/extensions/level-objects/src/sky.rs`), and every game sky's does.

A part made here, the painted dome or a mesh of the map's own, is on the
game's sky template. The clouds are a part of their own between the dome and the
pieces. A sky has its air in its picture, so its shader takes none
of the level's fog.

| Template | Past a level's fog of density 0.8 | A part made here uses it |
|---|---|---|
| `sky_one_alpha_env` | as it was painted | wherever the map has it. Eight of the disc's maps do not (Zanzibar is one), and a sky laid over those brings it from the tag tree (`Prepared::bring_template`) |
| `one_alpha_env`, for surfaces | a fifth as bright, over black | on such a map, where there is no tag tree. The build says so |

| Limit | Most |
|---|---|
| Pieces | 255 |
| Points, or corners in strips, in one group of pieces | 65,535; the build makes up to 16 groups |
| A picture | 2,048 on a side |

| Not drawn as the document has it | It needs |
|---|---|
| Keys on a piece: a built sky stands at the hour the level is built at | The sky draw taking a place, a tint and a strength for each part each frame, from the sky tag's animations or from the document |
| A piece held to the level, or one that goes slower than the eye while others go with it | A movement for each part; the tag has one for the whole sky |
| A piece that faces the eye, on a level whose sky does not go with it: it faces the level's middle | The same |
| Fog of the document on a level of the disc | The build writing the sky tag's fog |
| Light on a piece from the sun of the hour | A lit sky shader. The game's have their light painted in |
| A brighter alpha piece than its picture | The same: strength over 1 only brightens a glow |
| Where shadows baked for a level of the disc lie | A bake of its lightmap ("The level's light") |
| The hour's light, once built | The renderer reading the document each frame |
| The light's colour in Studio's own picture of a level of the disc: it has the document's way and strength in the colour of the level's tag. The built sky has the colour | The live sun taking a colour beside its angles |

## The level's light

A level of the disc takes the light of its sky: way, colour and strength go
into the sky tag, which is what **Dynamic** lighting lights the level by. What
**Retail** lighting draws was baked long ago, so the build multiplies the
baked colours by the new light over the old one, part by part, where they lie
in the map's file (`tags::relight`, `workspace::baked_light`): the pictures'
palettes, the corners' colours and the probes that things and people are lit
by. Shadows stay where they lie, and lamps on walls change with the rest.

**The level keeps its own light** leaves all of that as it is. The build says
so when it cannot change the baked light: a lightmap that is baked for the
level by its author, or a tag tree without the level in it.

A level made here is baked under its own sky and needs none of this.

## States

| State | Shows |
|---|---|
| No level is open | "Open a level to change its sky", and **Open** |
| The level has no sky document | Its own sky, read only, and **Change this sky** over the picture and at the left. **Picked** and **The day** only say that they are empty |
| A cut is not on this disc | Its row is red and says which map it is from; the build says so too, and leaves it out |
| Over the most | The count is red and **Build** says by how many |
| Building | The last picture stays |
| Changed since the build | A dot on **Build** |

The **History** pane lists the Sky tool's Undo and Redo steps, including
changes to the level's sky tags. The nearest change comes first. Press a
row to go back or forward through that change. The list shares its order
with the toolbar (`app/step_words.rs`, `app/map_undo.rs`).

## Calls

`skybox.library`, `skybox.open`, `skybox.pieces`, `skybox.add`,
`skybox.split`, `skybox.mesh`, `skybox.render`, `skybox.pick`,
`skybox.check`, `skybox.list`, `skybox.select`, `skybox.arrange`,
`skybox.turn`, `skybox.copy`, `skybox.paste`, `skybox.layer`, `skybox.put`,
`skybox.size`, `skybox.face`, `skybox.take`, `skybox.mine` and `skybox.view` ([the agent API](../agent-api/agent-api-extensions.md#skybox)),
and `level_sky.do` for each edit.

`skybox.view` brings this page in front and says where it looks from, its hand,
its pane and its window, which `shell.capture` has from the next frame.
`skybox.render` gives the picture alone, from anywhere.

## In the browser

The same files draw it, and the page keeps the sky document in the package saves
go to, Unsorted with none chosen, so closing the tab loses nothing
([viewport-desk.md](../../studio-web/viewport-desk.md#the-shell)).

| Part | In the browser |
|---|---|
| Colours, stars, moons, planets, hills and painted clouds, the day and its keys, the list, the numbers, the marks | As in the native window |
| A piece that is a mesh of the open package | Drawn. **Add a mesh** is off: h2studio checks one as it comes in |
| A piece cut from the game's skies | As in the native window. Its row says **being read** until the level it is from is in |
| The pieces of the game's skies, the window that opens one, the maker's own skies | As in the native window. The levels go by their names on the disc and have no pictures |
| A level with no sky document | Its own sky is not drawn, which the picture says. **Change this sky** takes it apart, and then it is |
| **Standing at** | The level's starts |
| The level in the picture | Its own surfaces by their textures, in the light of the hour ([viewport-desk.md](../../studio-web/viewport-desk.md#the-levels-art)) |
| The clouds of a level's `clds` tag | As in the native window, and kept in the package beside the sky. Those the game gives a level itself are shown and stay as they are ([clouds-editor.md](../clouds-editor.md#in-the-browser)) |
| **Build** | Builds [a map made here](../../studio-web/web-editor.md#a-map-made-here) under its sky. For a level of the disc it builds the package the sky is in on that level ([A package built](../../studio-web/web-editor.md#a-package-built)), then is **Download** until the sky or a package changes. It is **Stop** meanwhile |

The disc's worker sends the page the parts of a level that a sky needs
([Bytes read on demand](../../studio-web/web-editor.md#bytes-read-on-demand)).

| What | How |
|---|---|
| Reading a level | `app/browser/sky_parts.rs` (`Parts`), under the same `Skies` as natively. The work is done with no level open, then with each level it asked for open alone. What was cut stays in the `Cutter`, so a sky with pieces of many levels waits for one at a time |
| A piece whose level is on its way | In `Shown::reading`, and in no list of what is wrong. `Skies::landed` goes up as a level comes in, and the pictures are drawn again |
| Something done with it | `App::sky_do` keeps a `Deed` that has to read first, and does it once the level is in. It is one step of Undo, and one of a level that was closed is dropped |
| The shelf | One thing a frame while this page is in front, and what somebody waits for first |
| A level that does not open, or needs more than the page keeps | The piece is **left out**, with why. Opening the window of the game's skies tries its levels again |

## What the screen lacks

| It has no | Because |
|---|---|
| Groups of layers, and a lock | The document has neither |
| Painting on the sky | A painted layer is made of numbers. A picture of the maker's own is painted on the [Picture](picture.md) page |
| A softness for the shadows, and the wind's sound | The level's sky document has no number for either |
| A picture of a sky of the maker's own in the window that opens one | Its pieces are listed by name |

## Not verified

The screen in a real window, and in a browser. Any of it on a real disc: how a
built sky looks in a running game, and a disc level's baked light once
changed. The painted dome is a compressed picture of 2,048 by 1,024, so a dark
gradient may show bands. The library's kinds are guessed from the names of
shaders and the shape of a piece.
