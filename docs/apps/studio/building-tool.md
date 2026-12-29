# The Building tool

Status: Built.
Code: `crates/apps/studio/src/app/building.rs`, `crates/apps/studio/src/app/building/job.rs` (`Job`), `crates/apps/studio/src/app/building/work.rs`, `crates/apps/studio/src/app/building/stand.rs`, `crates/apps/studio/src/app/building/stand/build.rs`, `crates/apps/studio/src/app/structure/made.rs`, in the browser `crates/apps/studio/src/app/building/cuts.rs` (`Cuts`), `crates/apps/studio/src/app/browser/building_work.rs` and `crates/apps/studio/src/app/browser/building_stand.rs`, `crates/apps/studio/src/api/building.rs`, `crates/apps/studio/src/ui/screens/world/building/` (`Building`), `crates/apps/studio/src/viewport/building_tool.rs` (`BuildingInput`), from single pieces `crates/apps/studio/src/app/building/rooms.rs` (`Rooms`, `InRooms`), `crates/apps/studio/src/app/browser/building_rooms.rs`, `crates/apps/studio/src/api/building/rooms.rs` and `crates/apps/studio/src/viewport/building_tool/rooms.rs`. Tests: `crates/apps/studio/src/app/building/rooms/tests.rs`, `crates/apps/studio/src/app/building/tests.rs`, `crates/apps/studio/src/app/building/tests/cutting.rs`, `crates/apps/studio/src/api/tests/building_tests.rs`, `crates/apps/studio/src/ui/screens/world/building/tests.rs`.
Switch: none.

The Building tool makes whole buildings out of the owner's disc, lets a
person change one, and stands it in a map. Four rules hold for every
building:

- Only the game's own faces. No box, slab or cap is ever made up; a join
  nothing fits stays marked as a gap.
- One style a building, from one level or levels built by the same hands.
- Light comes through openings, roof gaps and real lamps. A glowing strip
  is built unlit.
- The geometry is the owner's own disc's. What is cut stays on the owner's
  machine: none of it is sent or committed, and the tests use invented meshes.

| Page | Says |
|---|---|
| [Buildings from whole structures](../../tools/building-chunks/building-chunks.md) | how one is made, measured and changed (`building-chunks`), and `h2 building make` |
| [Pieces and modules of a level](../../tools/building-kit/building-pieces.md) | how a level is cut into single things and what fits an open edge (`building-kit`), and `h2 building report` |
| [Buildings from single pieces](../../tools/building-rooms/building-rooms.md) | rooms, open edges, what is offered, filling and the checks (`building-rooms`) |

There are two ways to build, with one hand, one file name, one Undo and one
way to stand in a level: change a whole structure, or put
[single pieces](#from-single-pieces) round named rooms.

## In Studio

`App::building` (`app/building.rs`) holds one building in hand, the cards
offered last and the steps for Undo. Reading a style, making an offer,
changing the building and looking for what fits all run on a thread of their
own, one at a time (`building/work.rs`), so the window goes on. The status
bar shows how far it is. **Stop** frees the tool at once; the level that is
being read off the disc is read to its end and kept for the next time.

| Call | Does |
|---|---|
| `building.styles` | the styles of the disc at hand (`level_read::chunks::styles`) |
| `building.offer {style?, seed?, count?, wish?, like?}` | tries 1,500 seeds and keeps the best as cards, fewer than `count` where the rest are too alike. The best so far show after 48, 144 and 336 tries, and one can be taken while the rest are made. A style none of whose first 240 tries hold together ends there and says why; `like` goes on from a card, or from the building in `hand`, or keeps the `shape` of that; `stop` ends it |
| `building.open {card}` or `{file}` | puts one in hand |
| `building.handles` | what can be pulled, which way and how far |
| `building.parts` | its storeys with the heights they can have, its roof, its openings and its stairs |
| `building.step {handle, times}` or `{handle, with}` | repeats or leaves out, or takes what fits; `{undo}` and `{redo}` step back and forth |
| `building.step {handle, height}` or `{handle, close}` | makes a storey that high; takes an opening or stairs away |
| `building.fits {handle}` | what else goes at a handle or for a part, with pictures |
| `building.fits {at, adds}` | the openings, or stairs, that go in the wall there |
| `building.checks` | what is right and wrong with it, in sentences |
| `building.place {at, turn?, id?}` | stands it in the open map |
| `building.save {name?}` | writes its file |
| `building.get {file?}` | the tool as it stands, with `hand.at` where the building in hand is shown, and a file's document |

Single pieces have calls of their own ([below](#from-single-pieces)).

A call that starts work waits up to five seconds for it. While it goes on,
the answer has `working`, and `building.get` gives what came of it.

A building's file is `sources/<map>/<name>.building.yaml` in the open
package. It names the structures and the steps, and holds no geometry.

### The tool

The Building tool (H) of [the World](design/world.md#tools) makes the same
calls.

| Where | What |
|---|---|
| Buildings, under the picture | The style, how long and how high, **Make buildings**, how far that is, and the cards. A press on a card takes it in hand |
| Building outline, at the left | Fold the building to hide or show its floors and open edges. Floor height is in world units, with metres in the tooltip |
| Building, at the right | Name, **Built like** and source, then Shape, the chosen floor and Checks. **Built like** opens the styles in Buildings. Open **More tools** on Shape for parts and files. F2 in **Name** edits the filename used on the next save. Return keeps it and Escape puts it back. A blank or taken name stays in the field with the reason beside it |
| Pieces that fit, under the picture | **What fits** opens the matching pieces for this handle or part. Filter by kind when more than one kind of change fits. Search by change, size or triangle count. A press takes one, in one step of Undo |
| Ends and wings | A row for each side, wing and open side: one less, one more, and **What fits** |
| Storeys and roof | Each storey's height, dragged or typed, and what other roof fits |
| Openings and stairs | **Add an opening**, **Add stairs**, and a row for each: take it away, and what else fits. The one under the pointer is marked on the picture |
| Checks | Each check in a sentence, right or wrong |
| In this level | The buildings the package has a file of. One that stands in the map comes in hand where it stands |
| The bar over the picture | **Outside** leaves the building in the World picture. **Inside** looks down into one storey and **Cutaway** shows its edges at an angle. The floor picker highlights that storey on the level. Carry, facing and snap position the building |

**Place** builds it into the map. Once it stands there the button is
**Update**. In More tools, **Place another** gives one more to put down.
**Seed** on Shape sets the starting number for **Show 12 more**. The next
offer uses that number and the building in hand. While carrying it over
the picture, the wheel turns it by the angle step, or five degrees with
angle snapping off. The status bar shows the face count against the
level limit and opens the outline at the building's open edges.

A building moved, turned or removed with the other tools takes its ghost with
it, so **Update** changes it where it stands.

Undo and Redo are the tool's while it is in hand: a card taken, a change or a
placing is one step. Escape stops the work that runs, then puts the tool
away.

### By hand

| To | Do |
|---|---|
| Make a storey higher or lower | Drag its height. The field goes only as far as its wall can be stretched, and one drag is one step of Undo |
| Add a doorway or window | Press **Add an opening**, then a wall. Pick one of the pictures |
| Add stairs or a ramp | Press **Add stairs**, then the wall they lead up to, over its foot. Pick one |
| Take one away | Press the button at its row. The wall beside it goes on there |
| Change the roof | **What fits** at Roof |
| Change the style and keep the shape | Tick **Of the one in hand** under the picture, pick a style and press **Make buildings**. A card then takes the building's place, with its name, where it stands |

All of it is the game's own walls and stairs, put in where they meet the
building all the way round ([how](../../tools/building-chunks/building-chunks.md#by-hand)).
Where nothing meets, the list is empty and the building stays as it is.

### On the picture

A building in hand is drawn as lines where it would stand, and goes with the
pointer until a press puts it down. Before the pointer has been on the picture
it stands on the ground in front of the camera. The camera goes to a building that comes in hand, once,
near enough that it fills the picture. The lines are yellow while a check fails.
The orange line is its foot on the ground. One that the level has just as it is
shows its foot and its arrows alone.

| Press or drag | Does |
|---|---|
| An arrow, dragged | Adds bays, storeys or stretches of wall, or takes them away, when it is let go. The label says how many |
| An arrow, pressed | Shows what else fits there |
| The building, dragged | Moves it |
| Elsewhere on the ground | Puts it there. A building of the map stays where it is |
| A wall, after **Add an opening** or **Add stairs** | Shows what goes in there. Escape leaves it |

### Standing one in a map

`building.place` is refused while any check fails. It then does the
following as one undo step:

1. writes the building's file
2. makes the ground sheet level round the building, and joins the two
3. builds the map again with the building in it, and opens it as it was seen

`building_chunks::footing` says how the ground meets a building. Round a
part with a floor of its own the ground stops, at a join
([ground](ground.md#joins)). Where the ground is the floor, it is made level
and runs through.

The ground eases to the foot over 3 units. A map with no ground sheet keeps
its own floor, and the call says so in `ground`.

The building stands as a structure of the pack does
([in a level](structure-pack.md#in-a-level)): `placed.toml` has its place and
a `[[building]]` row, `structure.placed` lists it, and `structure.place`
moves it or takes it away, with its joins. Its geometry is kept in
`studio/buildings` of the data directory, marked as made from the disc.
Another machine makes it again from the building's file.

With `id` the building in hand takes the place of one that stands there.
Others of the same file follow. The far end stays where it is while an end
is pulled.

## From single pieces

**Build from pieces** puts a building with one empty room in hand. From there
the pieces that fit an open edge are offered, and each one kept opens the
next edges. A piece is always one of the style's own
([pieces](../../tools/building-kit/building-pieces.md)), where its edge really
meets the open one.

```text
 begin ─> room_1, empty ─> a piece begins it ─> its open edges, gold
                                                   │ pick one
              fill the rest by the seed <─ keep <─ what fits it, best first
```

| Where | What |
|---|---|
| Building outline | The floors with their rooms and piece counts, **Outside**, **Light from openings**, and **Open edges** by room and side. A press picks it in the view |
| Building | Name, **Built like**, **Taken from**. Shape: floors, floor height, two sides match, broken up, seed, **Show 12 more**, **Fill open edges**. The picked room: size, floor, ways in, light. Checks |
| Pieces that fit | The offers for the picked edge or empty room, by kind and by name. A card shows the piece where it would go, and pressed again keeps it |
| The picture | What is kept, as solid as the level, and the piece in hand as a ghost. Gold lines for open edges with a dot at each corner, a blue line round the piece in hand with its name and how it fits, and the counts of the picked room |

| Key or press | Does |
|---|---|
| A gold edge, a piece | Picks it |
| A piece, dragged | Moves the building |
| Tab, Shift and Tab | The next piece that fits, or the one before |
| The wheel over the building | Turns the piece in hand to the next way it goes there. Elsewhere it is the camera's |
| Return | Keeps the piece, and picks the next open edge of the room |
| Delete | Takes the picked piece out |

What is offered is found in a few milliseconds of each frame
(`App::poll_rooms`), the level's own neighbour first, so the first pieces show
at once and the rest follow. Pieces that are the same but for where they
stood are one card.

| Call | Does |
|---|---|
| `building.begin {style?}` | begins one with an empty room |
| `building.pick {room}`, `{edge}`, `{piece}` or `{outside}` | picks it, and looks for what fits |
| `building.pieces {role?, count?}` | what fits, best first; `{piece, way?}`, `{next}` and `{turn}` choose the one in hand |
| `building.keep` | puts it where it is shown |
| `building.remove {piece}` | takes one out |
| `building.change {…}` | one thing of the shape or of a room |
| `building.fill` | closes the open edges; `{more}` makes 12 others, `{open}` takes one of them, `{stop}` ends it |

`building.open`, `building.step {undo}`, `building.checks`, `building.place`,
`building.save` and `building.get` work on either kind. `world.tool
{building_view, floor}` looks inside.

An open edge does not keep a building out of a level, and nor does a room
that cannot be walked to: those checks warn. It is refused with no piece in
it, and over the 32,767 triangles a level holds.

### Ready before it is opened

A style's levels are read one at a time, and the tool works with those that
are there. `building.get` has `reading`, how many of how many, and the pane
says the same; what fits grows as each arrives. `level_read::ready` reads a
level and keeps it in `buildings` of the cache folder:

| Call | Does |
|---|---|
| `ready::prepare` | one level's pieces and its whole structures, a file each. It returns at once for a level that is kept for this disc and these rules (`building_kit::keep::CUT`) |
| `ready::prepare_pack` | one level's structures into the player's pack |
| `ready::levels` | the levels there are to read |
| `App::building_wants` | the levels the tool waits for, to be read first |

A file is written whole or not at all, and two that want the same level wait
for one another rather than cut it twice.

## In the browser

Building from single pieces needs ick on a computer, and the button says so:
a page cannot keep a level's pieces.

For whole structures the tool, its panes, the building's file and its placing are the native ones.
Two things differ: how the structures come, and how the work runs.

A page's memory does not take a whole style's levels at once, so they are cut
one at a time in a worker of their own
([Buildings](../studio-web/web-editor.md#buildings)):

```text
 Make buildings ─> Cuts (building/cuts.rs) ─ cut level 1 ─> worker ─> kept in the browser
                     │  measures it, a structure at a time      │
                     ├─ level 1 is in ─> the first offers       └─ level 2 is cut meanwhile
                     └─ all are in ────> the whole style
```

| | |
|---|---|
| Before the first cut | The pane and the button's tooltip say how many levels are read, that each takes some minutes, that what is cut is built from the visitor's disc, stays in the browser and is never uploaded, and how much is kept where that was measured (`KEPT` in `app/browser/building_work.rs`). The button has the size |
| While a level is cut | How far it is, with **Stop**. Once the first buildings are made the rest has a line of its own, with **Stop cutting** and **Cut the rest** |
| The first offers | Are made of the first level that has structures. A card or a building made then goes on in the whole style as it is: later levels only add (`goes_on`). **Make others** uses what is there by then |
| A building's file | Names its structures and their levels, which are cut before the others (`Cuts::put_first`). It opens on those structures alone (`News::Own`) and can be pulled and changed. Another structure fits it once enough of the style is in: it is then made anew from the style (`building_widen`), with nothing to undo |
| Which structures a style has | The same whichever level was cut first: the levels are put together in the style's order, since of two structures that are alike the first is kept |

A job is a list of steps (`building::job::Job`), which the page runs for some
milliseconds a frame between two drawings. An offer tries 480 seeds there, one
a step, so the same seed number gives other cards than in `h2studio`.

**Save** keeps the file in the browser: in the package of
[a map made there](../studio-web/web-editor.md#a-map-made-here), else at
`packages/scratch/sources/<map>/<name>.building.yaml`. **Download** hands it
over. It names the structures and the steps, and holds no geometry. `h2studio`
lists it once it is in the `sources/<map>/` folder of a map.

**Place** stands it in a map made there, which the page builds again
(`app/browser/building_stand.rs`). A level of the disc takes none, and the
button says so. **Take it out** builds the map without it, and Undo puts it
back. The arrow tools and Delete do not reach a building there, since
`app::standing` is the native build's.

## Shared maps

A shared map holds no geometry of the disc: whoever receives it builds it
again from the recipes of its structures and the files of its buildings.
The sender's and the receiver's build must come out the same. So any commit
in `building-kit` that makes the same recipe cut or fit differently, or in
`building-chunks` that builds the same file differently, also raises
`starter_map::VERSION` (`crates/tools/starter-map/src/lib.rs`).

## Styles

Two styles have a name. Delta stone is `05a_deltaapproach` and
`05b_deltatowers`, the two levels built from the Delta temple's materials;
`08a_deltacliffs` and `08b_deltacontrol` use a handful of them. Forerunner
halls is `lockout`, `ascension` and `beavercreek`. Every other level whose
structures are known is a style of its own.

## Related

[Structures](structure-pack.md) (how a structure is found and cut out),
[Ground](ground.md), [Block-out](blockout.md),
[BSP editing](bsp-editing.md),
[space generator](../studio-director/space-generator.md).
