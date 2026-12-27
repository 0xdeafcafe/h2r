# Skybox

Status: In progress. The document, the pieces, the build, Studio's picture of
the sky in the level, the list with what is done to it, and the calls are
written. The Sky tool has the list until the screen is.
Code: `crates/tools/sky-edit/src/doc.rs` (`Piece`, `Cut`), `crates/tools/skybox/src/` (`Shape`, `Opened`, `Scene`, `edit`), `crates/tools/workspace/src/skybox_item.rs`, `crates/apps/studio/src/app/sky_scene.rs`, `crates/apps/studio/src/api/skybox.rs`; the list `crates/tools/sky-edit/src/arrange.rs` and `turn.rs`, `crates/apps/studio/src/app/sky_list.rs`, `crates/apps/studio/src/ui/screens/world/sky/layers.rs`, `crates/apps/studio/src/viewport/sky_tool.rs`, `crates/apps/studio/src/api/skybox_list.rs`; one layer by its numbers and a sky taken in part `crates/tools/skybox/src/take.rs`, `haze.rs` and `game.rs`, `crates/apps/studio/src/app/sky_place.rs`, `crates/apps/studio/src/api/skybox_place.rs`.
Tests: `crates/tools/sky-edit/src/tests/pieces.rs`, `crates/tools/skybox/src/tests.rs`, `crates/tools/workspace/src/skybox_item_tests.rs`, `crates/apps/studio/src/app/sky_scene_tests.rs`, `crates/apps/studio/src/api/tests/skybox_tests.rs`.
Switch: none.

```text
 Open  Add | move turn size | [From the level|From outside]  eye | 14:30 ===o===== play | Show [fog light level] | undo | Build
+--------------+-----------------------------------------------+------------------+
| In this sky  |                                               | mountain_east    |
|  sun_glow  o |                                               |  picture   [swap]|
|  ring      o |          the sky, looked round in             |  tint      [####]|
|  clouds_hi o |                                               |  strength  1.00 k|
|  peaks_e   o |              [gizmo on the piece]             |  place  x y z   k|
|  dome      o |                                               |  turn   x y z   k|
| ------------ |                                               |  size, stretch  k|
| Library      |                                               |                  |
|  [ ][ ][ ]   |                                               | in the game: yes |
+--------------+-----------------------------------------------+------------------+
| keys   0    3    6 .  9    12 .  15   18 .  21   24                             |
+---------------------------------------------------------------------------------+
```

One screen for a level's whole sky as a scene: mountains, cliffs, a ring,
planets, ships, cloud sheets and suns, each a piece standing far off. It opens
from the World's Sky pane, from a sky tag and from the command pane. It edits
the level's sky document (`sky.json`), so the Sky pane, its undo and its hour
are the same ones: a layer added there is in the list here.

| Size | Points |
|---|---|
| Left pane | 260, drags 200 to 420 |
| Right pane | 300, drags 260 to 460 |
| A row of the list | 24 |
| A picture in the Library | 76 square, 3 across at 260 |
| Keys strip | 88, drags 24 to 240 |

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
picture and this screen pick in the same one. The level's clouds with depth
([clouds-editor.md](../clouds-editor.md)) are a row of it though they are no
layer of the document. The renderer draws them over all of the sky, so theirs
is the first row and stays there. **Add** has them beside the painted clouds.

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

## Ways in

| From | Opens |
|---|---|
| The command pane, Level > Skybox, ⌥⌘K | The Sky tool with the list in view (`App::open_skybox`) |
| A sky tag's menu, **Take apart in the level** | The same, with that sky over the open level in pieces (`App::sky_take`) |
| The Sky tool's Skies band, **Take the level's own apart** | The same, with the sky the level was made with |

## The Library

Pieces cut from the game's own skies, shown by their pictures: All, Hills,
Clouds, Bodies, Ring, Built, Glows, Domes, Mine. Search takes the level, the
shader and the kind. **Mine** has the meshes brought in and an **Add a mesh**
tile, which takes a `.glb`.

| Gesture | Does |
|---|---|
| Hover a picture | Turns it round, and says its level, its size and its triangles |
| Drag into the picture | Stands it where it is dropped, at the distance and size it has in its own sky |
| Double click | Adds it where it stands in its own sky |
| Drag onto a piece | Swaps that piece's shape and keeps its place, size and keys |

The sun, stars, moon, ring, clouds and far hills of the Sky pane are layers of
the same list, under **Add**. They are painted together on the dome behind all
pieces, in their order.

## The picture

| Gesture | Does |
|---|---|
| Drag on nothing | Looks round, from the level; goes round the sky, from outside |
| Wheel | Narrows and widens the view; from outside, nearer and further |
| Click | Picks the nearest piece whose picture is not clear there; again, the one behind it |
| Drag a piece | Slides it round the eye at its own distance |
| Shift while dragging | Holds it level, so that it only goes round |
| Drag an arrow, a ring, a box of the gizmo | Moves it one way, turns it, sizes it |
| Alt while dragging | Leaves the piece and moves a copy |
| Wheel with a piece held | Takes it nearer or further, and keeps how large it looks |
| Double click | Looks straight at it |

**From the level** stands at a start of the level with the level drawn before
the sky, and **eye** goes to the next start. **From outside** draws the sky
from a distance with the level's own size at its middle.

## Keys of the keyboard

| Key | Does |
|---|---|
| W, E, R | The gizmo moves, turns, sizes |
| Arrows, with Shift | One degree round or up; ten |
| `[` and `]` | One place further or nearer in the order |
| H, Alt H | Hides what is picked; shows all |
| Cmd D, Delete | Duplicates; removes |
| K | A key on the numbers that were changed last, at the hour shown |
| `,` and `.` | To the key before and after |
| Space | Runs the day |
| F, Tab | Looks at what is picked; from the level or from outside |
| Cmd Z, Shift Cmd Z | Undo and again, in steps of a whole drag |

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

With nothing picked the pane has the sky's own: what is behind it all, whether
it goes with the eye, its turn, and what the hour gives the level: the light's
way, colour and strength, over a picture of the level lit by it.

## Opening one of the game's

**Open** lists every level by its picture. Its sky model comes in as pieces,
each part one, at their own places, over what colour the level clears to. Any
of the pieces may be left out, and its light and its fog are each ticked to
come or not. A sky tag has no sound and no wind: those are its level's.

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
each piece as a part with its game shader. A piece that is not tinted or
swapped keeps the very shader it had. One that is has a copy of it with its
picture replaced, so it blends, tiles and moves as before. The renderer draws
only a sky's transparent parts whose shader has a sky pass
(`crates/extensions/level-objects/src/sky.rs`), and every game sky's does.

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
| The level has no sky document | Its own sky, read only, and **Change this sky** |
| A cut is not on this disc | Its row is red and says which map it is from; the build says so too, and leaves it out |
| Over the most | The count is red and **Build** says by how many |
| Building | The last picture stays |
| Changed since the build | A dot on **Build** |

## Calls

`skybox.library`, `skybox.open`, `skybox.pieces`, `skybox.add`,
`skybox.split`, `skybox.mesh`, `skybox.render`, `skybox.pick`,
`skybox.check`, `skybox.list`, `skybox.select`, `skybox.arrange`,
`skybox.turn`, `skybox.copy`, `skybox.paste`, `skybox.layer`, `skybox.put`,
`skybox.size`, `skybox.face`, `skybox.take` and `skybox.mine` ([the agent API](../agent-api/agent-api-extensions.md#skybox)),
and `level_sky.do` for each edit.

## Not verified

Any of it on a real disc: how a built sky looks in a running game, and a disc level's baked light once
changed. The painted dome is a compressed picture of 2,048 by 1,024, so a dark
gradient may show bands. The library's kinds are guessed from the names of
shaders and the shape of a piece.
