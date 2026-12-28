# The World

Status: Partly built. The frame, the Level pane, Select, Move, Rotate, Scale,
Place, Path, Volume, Ground, Paint, Water, Sky, Fog, Light, Building, Geometry,
Squad, Event, Creature, Sound, Decal, Camera and Measure are in.
[What each tool adds](../screens.md#the-worlds-tools) is where the next one goes.
Code: `crates/apps/studio/src/ui/screens/world/` (`World`, `hand::Hand`), `crates/apps/studio/src/app/world_tool.rs` (`WorldTool`), `crates/apps/studio/src/viewport.rs` (`ViewportView`).
Switch: none.

```text
 options of the tool in hand   [Perspective] [Show] | [light] [Retail]
 +--+------------------------------------------------------+   +--------------+
 |Q | the running game's picture                           |   | Properties,  |
 |G |                                                      |   | or the tool  |
 |R |                                                      |   | in hand      |
 |..|                                                      |   |              |
 |M | facts line                                           |   |              |
 +--+------------------------------------------------------+   +--------------+
```

The tool decides three things: the options bar, the right pane and what a
click does. Everything else stays put. The frame round it is
[the shell](shell.md).

## World shortcuts

While playing, the **Game** pane shows who has the keys, the gameâs
answers to edits, bots and what Stop keeps. **Next start** holds the
launch choices. See [the game view](../game-view.md#bots).

Shift+P takes Place and brings Pieces forward. Option+C opens Perspective
at the bar, with framing, flying speed, lens and connected camera modes.
In Squads, Creatures, Building and Events, **Show > Perspective** holds the same camera choices.
Option+V opens Show. Use a layer's menu to solo it or restore the other
layers. Placements can be hidden separately from their marks. Dragging a
placement over Show opens the list of drop targets. Drawing includes the
light, guide and visibility choices. Block-out owns its grid step.

The socket opens the same menus with `world.tool {"menu":"perspective"}`
or `world.tool {"menu":"show"}`. Middle click opens the selection menu at
the pointer. Add uses the ground hit there. A middle drag still pans.
Shift+N and Shift+O open the same precision controls.

On desktop, Place includes Launcher even with no piece in hand. With one
in hand it is there for a selected thing that pushes. Select
a lift or pad, aim at a landing place, choose Up or Forward and set an
apex or let the editor choose it. Aim writes the direction and impulse.
Changes to shared physics affect the other copies. The map and the
physics tag have their own undo steps. Scatter accepts a box, circle,
volume or flag, a palette entry or a copy of the selection. One thing
clears a brush mix. Paint pieces opens Paint.

## Tools

| Key | Tool | Right pane | Click | Drag |
|---|---|---|---|---|
| Q | Select | Properties | Picks; â§ adds, â takes away | On nothing, a box. On a thing, moves it over the ground |
| G R S | Move, Rotate, Scale | Properties | As Select | On an arrow, a ring or a square, along it |
| A | Place | Place | Places one | Places and turns it |
| P | Path | Path | Adds a point | Bends the curve |
| V | Volume | Volume | | Draws a box, then its height |
| T | Ground | Ground | One dab | One stroke |
| B | Paint | Paint | One dab | One stroke |
| W | Water | Water | Picks a sheet | A new sheet on the ground |
| K | Sky | Sky and weather | Picks the sun, a moon, clouds or a piece; again, what is behind it | Turns what **Drag turns** says |
| M | Fog | Fog and mist | | The ring, how far one sees. The arrow, how high the mist lies |
| L | Light | Light | Picks a light, or puts one where there is none | Moves it |
| H | Building | Building | Puts it down. On an arrow, shows what else fits there | Moves it. On an arrow, adds bays or storeys, or takes them away |
| Tab | Geometry | Geometry | Picks a point, edge, face or whole piece | A box or a lasso; on a handle, moves it |
| N | Squad | Squad | Puts a squad or a member | Moves it |
| J | Event | Event | Picks an area, a door, a squad | Draws an area |
| E | Creature | Flock | Picks a flock or a place of one, or puts a small one | Draws where a new flock stays. On a place, moves it |
| U | Sound | Sounds | Puts one, once it is picked at the right | |
| D | Decal | Decals | Puts one on the wall or the ground, once it is picked at the right | |
| C | Camera | Cameras | Picks a camera of the level's | On an arrow or a ring, moves or turns it |
| â§R | Measure | Properties | Sets where to measure from, then where to | |

- G, R and S move, turn and size what is selected at once, with the pointer
  over the picture and no button held. X, Y or Z keeps it to a line and a
  number is exact. Return or a click keeps it, Escape takes it back. The
  strip's button takes the tool alone.
- Holding any other tool's key uses it and gives the last one back on
  letting go.
- Letters are tools until the right button is held; then W A S D Q E fly and
  the wheel sets the speed. A [controller](../component-kit.md#a-controller)
  flies at any time.
- **Steer in 3D** in Properties flies the thing instead, with the camera
  ([Steer in 3D](../editor-scenario.md#steer-in-3d)).
- **Only here** in Properties, for one thing or one picked wall, gives it a
  copy of its tag to change alone, and **Back to shared** takes it away
  ([click-to-edit.md](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)).
- The keyboard cursor: arrows move it over the surface, Space presses the
  tool there.

## In every tool

| Gesture | Does |
|---|---|
| Double click | Opens the thing's tag. On a group, edits inside it |
| Right click | Open, go to it, play from here, copy, duplicate, delete, drop to the ground, group, swap for, find what uses it |
| Middle drag, wheel | Pans, zooms on the pointer |
| F, Home | Goes to the selection, to the whole level |
| Hover | A thin outline and its name after 400 ms |
| Z | Lights off and on |
| End | Drops the selection to the surface under it |
| Escape | The drag, then the selection, then the outlines of a tag's uses, then back to Select. With the pointer over the level it is the tool's, even while a pane has the keyboard |

| Dropped on it | Does |
|---|---|
| A piece or an object tag | Shows the real model on the surface under the pointer, then places it |
| A material | Shows on the surface under the pointer, then paints it |
| A picture | A decal |
| A sound, a light, an effect | Placed there, playing while it is dragged |
| A character or squad | A squad facing the camera |
| A mesh file | Opens **Bring in** |

**Show** ticks what is drawn over the picture: names, player starts, flags,
areas, lights, sounds, collision, rooms, walkable ground, respawns and the grid. A name's
arrow shows only that one.

During play, the bar shows the elapsed map time and mode when the connected
game reports its tick rate and current map.

**Show > Preview as** picks this game or the file the original Xbox gets ([xbox-export.md](../xbox-export.md#play-it-as-the-original-has-it)).

**Light** is one button: on, the game's lighting; off, plain. Beside it is
**Retail** or **Evolve**. There is nothing else to choose.

## Where a tag is used

**What uses it** in the Library and **Outline in the level** in a tag's Used
by pane put a frame round every placement the tag is in, straight or through
another tag. A frame shows through walls and is never too small to see.

| Part | Does |
|---|---|
| The status bar | **2 placements of blaster outlined**. A press stops them |
| Escape, with nothing picked | Stops them |
| **Stop outlining in the level** | The same, in the Used by pane |
| A pick, an edit | They stay, and follow what is added, deleted or undone |

## A place, typed

The status bar's **X Y Z** is where what is selected is, else where the pointer
meets the level, else where the view looks. A press opens a box on it
(`ui/screens/world/goto.rs`):

| Part | Does |
|---|---|
| The field | Three numbers, set apart by spaces, commas or their letters. Return goes there |
| **Go** | The same. Off until there are three numbers |
| **Go to what is selected** | Frames the selection |
| **Copy this place** | Puts the three numbers on the clipboard |

The view keeps the way it looks.

## Level pane

| Part | Does |
|---|---|
| Select box | Drag over the placement rows to select them together |
| Sky and weather | The arrow opens Fog and mist and the places where it stands |
| Level name | Folds the tree. A search still finds rows inside it |
| Show | Chooses the same marks as **Show** above the picture |
| Cinematics | Lists the levelâs scenes and opens the selected scene in Cinematics |
| Events | Lists events in the open script. Pick one to open its inspector and the events list |
| A placement's row | Its name and kind on one line. The name shortens first. Hover for both in full |
| Numbered placements | **One row for the same things** folds a series such as `palm_01`, `palm_02` under **palm** with its count, including variations of the same model. Expand it to pick one by its script name |
| A group's row | Its count lines up with the counts at every depth. **Filter > Only what the level has** hides empty groups. Water still to be read stays visible. Known empty kinds sit under **Not used here**. Open an addable empty kind for the same placement commands |
| Click, double click | Selects and leaves the camera, goes to it |
| The eye, on hover or keyboard focus | Hides it here. The crossed eye stays visible until it is shown again. The game still has it |
| Drag a row | Into a group; onto the World, a copy there |
| Drag a link dot | Sets the channel of an entrance from its exit, or assigns an existing device group. The drop is one undo step. Properties shows the picked entry's stored links |
| The house | Back out of a building or a group to the whole level |
| A group of hundreds | The first few, then **Show all 61** |
| Weapons and vehicles | Respawning items appear once, vehicles first, grouped by collection. **Show all** gives the total number of placements. Vehicles, Weapons and Equipment list only things placed directly |
| Item names | Level, Properties and the picture share one name. An unnamed item takes its collection name and the nearer flag base, or a number when the side is unclear. **Name** changes its display name for the open level. Clear it to restore the automatic name. Multiplayer spawns have no script-name field in the level file |
| Structure | Makes the ground, walls and built-in pieces what a press picks, until it is pressed again |
| Structure > Rooms | How many the part of the level the camera is in has, each with its faces: goes to it. The first three show until all are asked for (`app/level_structure.rs`) |
| Structure > Openings | How many gaps join one room to the next |
| Structure > Materials | What its faces wear, by the shader's name: opens it |
| A row under Structure > Built pieces | A [ready-made structure](../structure-pack.md#moved-by-hand) in the map: selects it. The last row says how far the map is with being built with them |
| Structure > Textures | Its count once they are read. Opens the level's pictures, to [recolour together](colour.md#change-many) |

## The tools' panes

### Select

**Select box** above the picture selects placements by their centres. Drag
once, holding Shift to add or Cmd to toggle. **Mirror** reflects the selected
placementâs direction across the world X axis, leaving its position alone.

Name and kind, then what it is, where it is, when it comes back, which games
it appears in and, for linked placements, its state in the running game. Many
picked at once show the values they share. The rest say "differ" and a typed
value goes to all. For a placement with a script name, edit **Name** and
press Return. The placement bandâs menu frames, deletes, drops, turns or steers
the selection and steps between placements of one kind. Right-click its
heading to open the same menu.

For a respawning item, **Gives** opens, finds or clears its collection.
**Counts as** chooses which game settings affect it. **Turn** shows the
heading in degrees. Pitch and roll appear when either is non-zero, and
in **Every field**. **On the ground** shares the placement toolâs gravity
setting. Turning it on drops the selection. **Counting from** controls
what starts the timer. The game stream does not identify a multiplayer
spawn by its collection, so its inspector cannot infer the live vehicle
from a matching model. For a linked object, **In the game** shows health
and distance moved. The stream identifies an empty vehicle, but does
not say which seat an occupant is in. **Every field** includes the other
live readings.

**Appears in** says which games a respawning item is there for: **Every
game**, or **Only these** with a tick for each kind of game. The heading
gives the count (`every game`, `all but 1`, `4 of 6`). Under a kind are the
game types that play with its weapons and vehicles, a package's own first.
Press a name to open that game type. After three names, **N more** opens the
list of them all. A game type joins the kind its script names with `type`,
or with `uses` when its own type is not one of these. A party game or
Firefight with no `uses` is under Slayer, so there is no row for them.

The level's file has four places for an item's kinds, and Capture the Flag
and Assault share one, so they share a row. It holds up to four kinds, every
game, or all but Capture the Flag and Assault. A choice of five others is
kept in the pane with the reason under it, and saved once another tick is
taken off. The last tick stays on. The same rows are in a Forge variant's
pane for scenery, crates and machines (`ui/appears_in.rs`), where the two
flag games are apart and any choice is saved.
The pane explains how game types follow the kinds named by their rules.
Press a game type's name to open it. Party games have no separate tick.

**Copy** puts the properties on the clipboard as text. **Paste** offers
the copied values one at a time for placements of the same kind in this
level. **Lock** keeps a read-only snapshot while the selection changes.
**Text** shows the values as lines. **Search properties** finds a level
summary value or a placement field by label or
file name, including fields in the closed **Every field** group. The Camera
tool draws the level's camera handles. The Cinematics overlay of shot points
and direction lines stays off the World picture unless a package cinematic is on display. A trigger volume has its box and what uses it.

The Volume tool offers **Add trigger** when nothing is selected and the
level has room for a trigger. If the level can grow and growth is off,
the tool offers **Allow growth**. Choose **Trigger** or **Kill** in the
kind or Add menu to put a box where the camera looks. Drawing on the
ground creates a trigger. **Box** moves the whole volume. Its heading holds **Go to it** and **Delete**.
**Faces** puts a square at each face centre. Drag one or choose a side,
enter a signed distance and press **Move face**. Positive goes outwards.
**Keep opposite** holds the far side still. Untick it to grow or shrink
both sides equally. Each length stops at 0.01 units. **Isolate** hides other
trigger outlines, and goes on with the first pick. The picked box is gold
with a square on each corner and its name over it, and its picked side is blue. With Volume in hand, `volume.select {"index":0,"focus":true,"face":1}`
picks the far face. Sides 0 to 5 are near, far, right, left, bottom and top.

The picture gives the box dimensions and the first linked event, with a
count of any others. The status bar names the chosen face. Tab cycles
through the faces. Return keeps a drag and Escape cancels it.

The plus beside **Used by** opens Events to link a trigger.
**Open event** in **Used by** opens the matching trigger, condition or action in the open
events script. **Other uses** lists kill and structure links by volume index,
including both BSPs of a switch. **Checks** says whether the box has a
usable shape and whether a player can reach the trigger. That follows the
bots' mesh of the level from the player starts, on foot: ground in the box
that no start gets to is a warning. It says it can't tell, and why, when
the ground has changed since the level was built, when no ground is in the
box, when the box moves with an object and when no player start stands on
known ground. Vehicles, superbounces and placed objects are not counted. A sound action
can use a named area as its source. **Sound** opens placed sound scenery,
whose reach is a sphere or a vertical cylinder. **Fog** opens the mist
document. Neither shape is stored on the trigger. Background sound, reverb
and atmospheric fog belong to structure clusters. Planar fog uses planes
and the level's fog palette. See `scnr.txt`, `sbsp.txt` and `fog_.txt` in
`crates/formats/tag-defs-data/defs/`.

A piece of the level itself is picked only while the **Structure** is what is
worked on (its row in the Level pane): what it is, its material as a tag field,
how often it stands, and **Go to it** and **Edit its shape**. A light, a decal or
the level's own water is picked at any time. So is a
[ready-made structure](../structure-pack.md#moved-by-hand): where it stands, its
turn, and whether the map is built with it yet.

With nothing selected the pane is about the level
(`ui/screens/world/properties/level.rs`):

| Band | What is there |
|---|---|
| At the top | Its name, to type, and what kind of level it is |
| Shown to players | What the game's lists say of it, to type, and its picture. A press on the picture [frames another](level-picture.md) |
| Mission | Campaign difficulty, player starts and any chosen starting location, then the level's English objective text. Long lines show in full on hover |
| Plays as | Multiplayer only. A tick marks each game type supported by the level's placements. The tooltip says what the others need |
| Limits | Solid faces and rooms of the selected structure, each a bar up to [the most there can be](#limits). Multiplayer also shows the level's weapons and vehicles that come back |
| What is in it, File | Size and drawn faces of the selected structure, scripts and cinematics of the level, and the map file. Closed at first |

### Sound and Decal

The pane lists the level's own with a search, then those of other levels. One
is taken in hand by a press, and each press in the picture puts one down until
Escape. **Rest on the ground** and the snap are in the options bar.

In the browser the pane has the level's own, with no pictures, and says that
those of other levels come in with a package. A decal put down there is a mark
in the picture until the level is
[saved and opened again](../../studio-web/viewport-desk.md#the-levels-sky-decals-and-plants).

### Camera

The bar switches between **Free cam** and **Look through it**. Pick a
level camera by name and set its preview lens beside it. In Free cam the
move and turn tools act on the picked camera. **Level picture** frames
the view. The camera inspector also holds **In the game** and **Name and
description** from the level picture pane.

The pane lists the cameras the level has of its own: its
[camera points](../cinematics.md#camera-points) that no script of its cinematics goes
to. A count links to Cinematics. The selected camera's pose and
**Look through it** sit above **Lens**. During framing, **Level picture**
shows the crop, **Cancel** and **Use this view**.

| To | Do |
|---|---|
| Pick one | Press its row in Level â Cameras or in the Camera pane, or pick it in the picture. All three share the selection |
| Try a lens | Change **Lens** in the Camera pane. Only the view changes. The value also appears in Perspective |
| Move it in 3D | Its arrows, or its ring with **Turn** in the options bar |
| Fly it | **Look through it**, or a double click on its row. The view is the camera then: what moves the one moves the other |
| Place it | **Put it where I look from**, or its numbers in the pane |
| Take the level's picture from it | **Take the level's picture** looks through it with [the frame](level-picture.md) up |

A drag, a flight or a number is one step of Undo, in the cinematics' history
([cinematics.md](../cinematics.md#undo)). Escape stops looking through it and
gives back the view there was, then lets go of it, then puts the tool away.

What the map holds of a camera is a name, a place and a turn. None is marked as
the one for the intro or the picture, and there is no lens. ick opens a
multiplayer level on the first (in the browser it frames the whole level), so
that one says **Opens here**. Whether the game shows a level's intro from it is
**Unverified**.

The document moves cameras and adds none: a level without any says so. While
the scripts are not read, the pane says that a cinematic's may be among them.
Code: `crates/apps/studio/src/app/world_cameras.rs`, `crates/apps/studio/src/viewport/camera_tool.rs`.

### Measure

Two presses are a line. It stays on the picture, with two plates beside it:

| Plate | Is |
|---|---|
| `5.04 units, 0.62 up` | Its length in world units, and how much higher the second place is than the first |
| `a jump reaches it, 0.6 of a doorway high` | The height beside a player's jump and a doorway. Over a jump it says how many: `3.2 jumps`. A level line is so many doorways wide |

The facts line has the same of the newest one in full, with metres. A jump is
the player's own from the disc (`Gauges::jump_velocity`) under the game's
gravity; when it can't be read the status bar says so and the plate leaves it
out. A doorway is 1 unit wide and high, as the
[smallest in the game's levels](../../studio-director/notes/2026-12-20-retail-interiors.md)
are. The places are where the surface is, off the grid.

Lines stay with any other tool in hand, until **Clear** in the options bar,
until Escape with Measure in hand, or until another level opens. Escape drops
one that is half done first. They are not saved.
Code: `crates/apps/studio/src/viewport/measure_tool.rs`.

### Place

The Library turns to **Pieces**. On desktop choose **All levels** or **This level** to narrow the palette,
including favourites and recent pieces. The same choice lists other games and gives access to Objects.
Pick a palette for its pictures or list, sort by name, or browse the
[structures of the player's own pack](../structure-pack.md#in-studios-library),
which are dragged onto the level. A press takes a piece in hand, a drag
carries it, and a right click keeps it as a favourite. In the level the piece
is seen where it will be before it is put down
([the ghost](../editor-scenario.md#the-ghost)).

The snap and its step come first in the options bar, then these ways, then the
way's own options.

| Options bar | Then |
|---|---|
| **One** | Click to place a piece. Drag left or right to turn it before release. Shift click keeps its height |
| **Along a path** | Takes the Path tool with the piece as what it lays |
| **Scatter** | A drag draws a box or a circle. Every point shows its piece, and **Place n** in the pane puts them down as one step of Undo |

**How it lands** sets where the piece rests, how much it leans with the
slope and how far it sinks. **Each one differs** sets the turn and the
smallest and largest size for pieces that can scale. The preview and the
placed piece use the same size and orientation. A card with the piece's
picture and **Place here** stands over the spot. Undo removes the whole
placement. The picture reports the last piece placed and the number put
down this session on the open level.

Hold Place or right-click **Any way round** for the other placement options.
The list menu beside **New path** switches between One, Along a path and Scatter.

**Level â Paths** lists the draft and the placed recipes. Pick one to
work on it and double-click to frame it. The Path pane groups the length,
count and budget with Place. Gold labels trim the ends of the curve. The
preview uses the chosen meshes and identifies pieces it cannot show.
[Path tool](../../../tools/path-array/studio-path-tool.md) covers spacing,
placement limits and which changes Undo can recover.

| Band of the pane | What is there |
|---|---|
| The piece | Its picture, size, triangles and the levels that have it. A press goes to the Library |
| How it lands | On the ground, with the slope, onto the marker near it. Scatter has its own ground and slope settings |
| Each one differs | Turn, tilt and roll; in a scatter, turn and size. **Pick from** takes the next piece from this piece only, or by chance from it and those like it that the level takes. The piece that was picked is kept, and comes back with **This piece only**. A scatter mixes pieces in its brush |
| Scatter | Box, circle, volume or flag, a number or so many by the area, how far apart, how far from what is there, **Shuffle** |
| More like this | One row of up to four pictures. A press takes that one |
| Limits | The level-wide count against the engine limit and, where known, the original Xbox limit |
| Launcher | With a placement selected, aim a lift or jump pad at a target |

A piece from another level is placed at once, by each of the three, and Save
puts it in this level's package
([From another map](../editor-scenario.md#from-another-map)). The game's
picture does not have its model, so the ghost shows it where it stands.

### Ground

The grid has Raise, Dig, Smooth, Flatten, Ramp, Roughen, Erode, Copy, Pull up,
Slice, Mirror and Lock. **More** holds Cut out, Cliff, Hole, Cave, New land,
Water and Edge. Without a ground sheet, choose **Edit geometry** for the
current structure or **Lay ground sheet** to make one.

Size, strength and soft edge are in the options bar.
`[` and `]` change the size, with â§ the strength. â digs and â§ smooths while
held.

A label at the brush gives the height and slope, and turns gold with "A
Warthog can't climb this" when that is so. **Whole ground** makes new ground
from a style and a seed, or wears down what is there; both run in steps and
Escape stops them. **Wear settings** on Whole ground sets the number of steps.
**In the built map** on Checks opens the build actions.

### Paint

The bar has Brush, Eraser, Fill, Blend, Stamp and Pick on `1` to `6`.
Blend and Stamp take the size, flow and edge of the brush. A dashed ring
shows where Stamp copies from.

**Layers** adds and removes layers, up to four. Each row shows a sample,
a name, the rule and the share of the whole ground sheet. The eye hides
a layer. Option-click a visible eye to hide the other layers. The base
always fills the unpainted ground. The selected
layer's material comes next, with Open, Browse and Clear in its field, then
**Texture size**, **Turn** by quarters, and **Sounds like** for feet, wheels and
shots in the built level. **Lies on its own** sets the slope and height
a layer takes without painting. A stroke stays over it. **More rules** shows how much
the rule covers. **Plants on this layer** has the
grass that grows where the layer lies and how thick it is, and opens the plant
brush. With no sheet, **Open Ground** leads to the tool that makes one.

### Water

**Sheet** draws a flat sheet; **Fill the ground** fills the hollow that is
pressed; **Stream** follows a path. Corners drag, a double click on an edge
adds one, Delete takes it away. The arrow in the middle is the height. The
eyedropper takes the look of the water that is pressed; the mirror copies the
picked water over a line. Looks are pictures: a calm lake, a rough sea and
shallows first. **All low ground** in the pane is one height for the whole map.
**Water of** picks whose water it is as it is added, with the default marked.
Its parts: [the Water tool](../water-and-sky.md#the-water-tool).

### Sky and weather

Skies as pictures, the day as a curve with the sun on it, clouds, weather,
the night and the air. Dragging the sun along the curve sets the hour. **Run the day**
plays it. **Clock** says whether it stands still, runs, or is a script's.

**More sky settings â Show day keyframes** opens the skyâs keys by the hour under the picture, as the
[Skybox](skybox.md#the-day) does. Its parts:
[the Sky tool](../water-and-sky.md#the-sky-tool).

### Fog and mist

Ready-made fogs as pictures, how thick the air is by distance as a curve over
its colours, and a list of the level's mists with the numbers of the picked
one. **The day** under the picture has their keys by the hour. Its parts:
[fog and mist](fog.md).

### Light

Colour, strength, reach, cone and pattern of the picked light, when it
shines, its flare, and what has changed since the last bake; two looks of the
level to go between, and the light of one room. The status bar
says how many places use the same light, since a change is for all of them.
Its parts: [the Light tool](../lighting-editor.md).

### Geometry

**Level structure** lists the parts on the left. The toolbar chooses
points, edges, faces or whole pieces, then an operation such as pull out, inset,
bevel, cut, divide, slice in half, bridge, fill, mirror, copy half,
weld, delete. The pane has the operation's numbers, the surface, the room and
the open BSPâs limits. **Wrap** sits below the picture. The number follows the pointer or is typed; Return keeps it,
Escape puts it back. An edge that opens the level to the void is red, with
**Not sealed** beside it, while the operation is still being tried. Its parts:
[the Geometry tool](../bsp-editing.md#the-geometry-tool).

### Building

**Buildings**, at the bottom, makes some in a style and shows them as cards.
The left outline lists floors and open edges. The right pane has the
shape, chosen floor and checks. **Pieces that fit** opens matching cards
below the picture. The building appears as lines over the ground until a
press puts it down. Its parts:
[the Building tool](../building-tool.md#the-tool).

### Colours

**Colours**, at the bottom, has the level's colours and its pictures, and
**Change many**, at the right, changes the ticked ones together. **Shows** over
the picture has before, now, or both with a line to drag. They are there
until **Keep** or **Put back** ([colour.md](colour.md#change-many)).

### Playtest

Whether the level can be played, game type by game type, with a link that adds
what is missing; what is wrong in it, each finding where it is; Map Review; and
the marks the last matches left, a switch each
([playtest.md](../playtest.md#level-readiness)). It is there while Playtest is in
front, with **Done** to put it away. Its tools open the matches and the
superbounces in [Bots and training](training.md). **Physics** opens the
Physics pane beside it.

### The level's picture

**Level picture** in the Level menu, and in the View menu over the picture, puts
a frame over the level in the shape the game lists it by, with the Picture pane
beside it: the game's own list and lobby with the level on them, and its name
and description ([level-picture.md](level-picture.md)). Escape puts the frame
away before it does anything else.

### Playing

During a game the **Game** pane opens on the right. In Select and in the
player's view, **Spartan** and **Free cam** switch cameras above the picture.
**Take controls** gives the game the mouse and keys. Escape gives them back
and restores the camera. In Free cam the other tools keep their own options.
The player sees the picture without the selected item's facts.

### Round

A round of a clanker's training, played back in the picture. It is under the
picture, so the tool in hand keeps its own pane
([training.md](training.md#watching-a-round)).

### Squads, events and creatures

An event reads as a sentence: when, only if, after, how often, do. The list
is at the bottom and the picked event in the right pane. Drag its **Do** rows
to order them. **Try this event** in the options bar tries this event alone. **Script**
shows the same events as text, and an edit in either shows in the other.
Each tool's parts and presses: [squads](../encounters.md#the-tool),
[events](../events.md#the-tool), [creatures](../creatures.md#the-tool).

## Limits

| Of | Most | From |
|---|---|---|
| Collision faces | 32,767 | `Limits::STRUCTURE`, `crates/tools/collision-build` |
| Rooms, openings between them | 512, 512 | `MAX_CLUSTERS`, `MAX_PORTALS`, `crates/engine/scene-extract/src/visibility/graph.rs` |
| Drawn corners, indices in one room | 65,535, 65,535 | `ROOM_CAP` |
| Ground blocks, painted layers | 256, 4 | `MAX_BLOCKS`, `MAX_MATERIALS`, `crates/tools/ground-edit` |
| Water sheets | 64 | `MAX_SURFACES`, `crates/formats/level-packs/src/water_authored.rs` |
| Weapons and vehicles that come back | 255; 100 on an Xbox | `Limits`, `crates/formats/map/src/limits.rs` |
| Scenery | 32,767; 2,000 on an Xbox | the same |
| Crates | 8,192; 1,024 on an Xbox | the same |

With nothing selected, Properties names the current BSP beside **Limits** on
levels with several structures. Picking another BSP changes its face and room
counts even when the Level tree lists all placements. The two equipment bars
compare the same multiplayer level total with the engine and Xbox limits.

## States

| State | Shows |
|---|---|
| Loading | The level from the renderer alone; the game starts behind it |
| Too much of something | The limit's bar turns gold at 90 in 100, red when full. The pane says which |
| A tool that can't work here | The pane says why and what to use: "Coagulation has no ground sheet. Its ground is structure." **Edit as geometry** |
| Something wrong with a thing | A red outline, its row in the Level pane, and a line in Problems with its fix |
| Part of an event a game can't do | A gold line in the event: "Squads run in campaign and Firefight" |

## Calls

| For | Uses |
|---|---|
| Picking, moving | `world.pick`, `world.move`, `scenario.select`, `scenario.set`, `scenario.group` |
| Placing | `palettes.list`, `place.scatter`, `path.tool`, `path.add`, `volume.add` |
| Ground, paint | `terrain.state`, `terrain.new`, `terrain.do`, `terrain.cave`, `terrain.resize`, `terrain.adjust`, `terrain.again`, `terrain.stop`, `terrain.look`, `terrain.tool`, `terrain.build`; `palettes.list` and `place.scatter` for things |
| Water | `level_water.state`, `level_water.do`; `water.tool`, `water.add`, `water.set`, `water.looks` for water placed on a level of the disc |
| Sky | `level_sky.state`, `level_sky.do`; `sky.list`, `sky.set`, `env.set`, `env.sun`, `clouds.set` for the sky a running game wears |
| Fog | `fog.state`, `fog.preset`, `fog.air`, `fog.mist`, `fog.place`, `fog.order`, `fog.view` |
| Light | `light.list`, `light.edit`, `light.place`, `light.new`, `lighting.bake`, `world.lighting` |
| Geometry | `bsp.whole.build`, `bsp.whole.op`, `bsp.whole.shape`, `bsp.whole.drag`, `bsp.whole.paint`, `bsp.whole.check`, `bsp.mesh.snip`, `bsp.mesh.save` |
| Building | `building.styles`, `building.offer`, `building.open`, `building.get`, `building.handles`, `building.parts`, `building.step`, `building.fits`, `building.checks`, `building.place`, `building.save` |
| Squads | `encounters.list`, `encounters.edit`, `encounters.check`, `encounters.live` |
| Events | `events.list`, `events.select`, `events.edit`, `events.try` |
| Creatures | `creature.list`, `creature.kinds`, `creature.select`, `creature.edit`, `creature.tool` |
| Playtest, Round | `playtest.static`, `playtest.run`, `playtest.simulation`, `map.review`, `view.layers`; `train.watch`, `playtest.watch` |
| In the game | `game.play`, `game.possession` (`get_in` for a placed vehicle), `game.need` |

## Not verified

- Not built: the box drag on nothing, the ghost of a carried structure, Group
  and Mirror, a row of a group's own, how deep a piece sinks in Place, and
  Rooms, Buildings, Events and Cinematics in the Level pane.
- Geometry has no operation that makes a room or a doorway, and says nothing
  of a room's sound.
