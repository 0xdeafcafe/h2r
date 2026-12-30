# Ready-made structures

Status: Partly built. The recipe file, the finder, the cut, the ground line, closing holes, collision, the things that come along, the split into pieces, the picture sheets, the pack, placing its structures in a level, their list in Studio's Library, moving, turning and removing them by hand in the World, and the refusals that keep all of it on the player's machine are built. None of it is checked in the window with a level open.
Code: `crates/tools/structure-pack/src/recipe.rs` (`Recipes`), `crates/formats/content/src/disc_mark.rs`, `crates/apps/studio/src/app/disc_mark.rs`, `crates/tools/structure-pack/src/find.rs` (`find`, `choose`, `stand_alone`, `number`), `crates/tools/structure-pack/src/shell.rs`, `crates/tools/structure-pack/src/settle.rs` (`settle`, `settle_moved`), `crates/tools/structure-pack/src/take.rs` (`take`), `crates/tools/structure-pack/src/rim.rs` (`rim`), `crates/tools/structure-pack/src/foot.rs` (`foot`), `crates/tools/structure-pack/src/close.rs` (`close`), `crates/tools/structure-pack/src/cap.rs` (`cap`), `crates/tools/structure-pack/src/snap.rs` (`snap`), `crates/tools/structure-pack/src/joint.rs` (`of`, `Joint`), `crates/tools/structure-pack/src/hang.rs`, `crates/tools/structure-pack/src/collide.rs` (`collide`), `crates/tools/structure-pack/src/along.rs` (`along`), `crates/tools/structure-pack/src/pieces.rs` (`pieces`), `crates/tools/structure-pack/src/pack.rs` (`Packed`, `Index`), `crates/tools/structure-pack/src/placed.rs` (`Placements`), `crates/tools/starter-map/src/placed.rs` (`Pack`, `load_placed`), `crates/tools/starter-map/src/build.rs` (`place_structures`, `write_again`), `crates/apps/studio/src/api/structure.rs`, `crates/apps/studio/src/app/structure_shelf.rs`, `crates/apps/studio/src/app/standing.rs` (`Standing`, `Stage`), `crates/tools/scenario-edit/src/session/stood.rs` (`Stood`), `crates/tools/structure-pack/src/sketch.rs` (`Sketch`), `crates/apps/studio/src/viewport/structures.rs`, `crates/apps/studio/src/ui/screens/world/properties/structure.rs`, `crates/apps/studio/src/ui/screens/world/structures.rs`, `crates/apps/h2-tools/src/structures_pack.rs`, `crates/tools/structure-pack/src/volume.rs`, `crates/tools/structure-pack/src/matter.rs`, `crates/tools/level-read/src/building.rs` (`level`, `lit`), `crates/tools/level-read/src/structures.rs` (`level`, `drawn`), `crates/apps/h2-tools/src/structures_cmd.rs`, `crates/apps/h2-tools/src/structures_sheet.rs`, `crates/tools/level-read/src/looks.rs`. Tests: each module's own, `crates/tools/structure-pack/src/find_tests.rs` and `crates/tools/structure-pack/src/cap_tests.rs`.
Switch: none.

A base, a tower or a bridge is cut whole out of one of the game's levels, to
be placed in another map. Four rules hold everywhere:

- The repository holds words and numbers only: which level, which volume, what
  it is called. The geometry is read from the owner's disc each time.
- Only the game's own faces. Nothing is cut down to a box or made up.
- A person judges and names each structure. The finder only proposes.
- Every edge the cut makes is recorded, so none is taken for one that was
  open already.

```
disc map ─► level-read decodes it ─► Level: faces, rooms, collision, everything placed
                                     │
             find ─► proposed.toml and picture sheets ─► a person keeps, names, corrects
                                     │
     recipes/structures.toml ─► take ─► faces, cut edges, placed objects
                                  │
                      rim, foot, close ─► open edges, ground line, holes closed and left
                                  │
                collide, along, pieces ─► what is solid, what comes with it, its walls and roofs
                                  │
             h2 structures pack ─► <data>/packages/disc-structures, marked
                                  │
  sources/<map>/placed.toml ─► structure.place ─► the map built with them, marked
```

## The recipe file

`crates/tools/structure-pack/recipes/structures.toml` is compiled in. It has a
`[[level]]` row for each level and a `[[structure]]` row for each structure.

```toml
[[structure]]
key = "example-1"
name = "Watchtower"
level = "example"
style = "forerunner"
kind = "tower"
tags = ["tall", "look out"]
state = "named"
ground = 2.5
front = 90
placements = [14, 15]
cut = [{ prism = [[0, 0], [8, 0], [8, 6], [0, 6]], from = 2.4, to = 14 }]
leave = { materials = ["banner"] }
capped = true
```

| Field | What |
|---|---|
| `key` | Lower-case letters, digits and `-`. It never changes once a map uses the structure |
| `name` | What the library shows |
| `part_of` | The `key` of the structure it is a part of, on the same level |
| `level`, `bsp` | Where it is; `bsp` is the structure BSP, 0 when left out |
| `style` | `human`, `covenant`, `forerunner` or `flood` |
| `kind` | `base`, `building`, `tower`, `bridge`, `platform`, `wall`, `room`, `props`, `level` (most of a level) or `rock` (natural rock that stands by itself). The library's groups |
| `tags` | Lower-case words the library finds it by, besides its name, level, style and kind |
| `state` | `proposed` (the finder's) or `named` (a person kept it) |
| `ground` | The height the ground met it at |
| `front` | The way its front faces, in degrees from +x towards +y |
| `keep_ground` | Ground inside the volume comes along |
| `placements` | The placed objects that come along. Without it, those mostly inside the volume do |
| `cut` | The volume: everything inside any of its parts |
| `leave` | What stays behind though it is inside: `placements`, words in `materials`, `volumes` |
| `capped` | Every flat side of the cut is covered where something was solid, and not only where a hole is left |
| `close` | Openings to cover: `at`, a place in one, and `with`, a place on the flat side of the level to cover it with |
| `note` | Anything a person should know |

What nobody could stand in, walk on or take cover behind has no row, however
well it is cut:

| Not kept | How to tell |
|---|---|
| A tower of the backdrop | No door, a few plain sides, and only ever seen from afar |
| A bare slab: a hull plate, a plank, a stretch of pier | One flat piece with nothing on it |

Lengths are world units (3.048 m), +z up. A part of a volume is one of:

| Part | Fields |
|---|---|
| Prism | `prism`: a convex outline, counter-clockwise from above; `from`, `to`: heights |
| Box | `centre`, `size`, `turn` in degrees about its upright axis |
| Rooms | `rooms`: whole clusters, by number |
| Flat sides | `flats`: a place on each flat side of a room; the whole of that side is the part |

A level's row has a `title`, its usual `style`, and three optional word lists:
`ground` for material names that are terrain there, `built` for names that are
not, and `rock` for natural rock that stands by itself, such as an arch. `Recipes::problems` says what is wrong with a file, a line each.

### Cutting by hand

A structure that the finder offers only in the whole is cut out with a row of
its own.

1. Start from the part's row in `parts.toml`, or read the outline off the
   level's sheet. Give it a prism for each stretch, from above. Prisms that
   share a side are one volume.
2. Leave `placements` out, so that the objects mostly inside come along.
3. Set `capped = true`, which covers the walls and floors the cut goes
   through.
4. Run `h2 structures show <LEVEL> --move`. It moves each side to the corner,
   doorway or change of material close by that leaves least open, keeps that
   where fewer holes are left than before, and writes the rows to
   `moved.toml`. Copy the cut from there. The ground line stays as the row has
   it.
5. Look at the picture. For an opening covered with the wrong thing, add
   `close = [{ at = [...], with = [...] }]`.

## Finding structures

```sh
h2 structures find [LEVEL...] --out <DIR> [--most <N>] [--no-pictures] [--disc <ISO>]
h2 structures show [LEVEL...] --out <DIR> [--move] [--no-pictures] [--recipes <FILE>] [--disc <ISO>]
```

`find` looks at each structure BSP four ways:

| Look | How | Kinds |
|---|---|---|
| Standing | Seen from above in cells of 0.25: built faces that rise a unit or more. Cells a small gap apart are one mass | building, tower, bridge, platform, wall |
| Rooms | `pathfind::interior::cut`: roofed rooms, cut at their doorways | room |
| Props | Placed objects in a room that stand close together | props |
| Rock | As for standing, with only what the level's `rock` words name | rock |

Every mass is proposed whole, however wide, and again in its parts:

```
zanzibar-3          the whole mass
├─ zanzibar-3-1     neighbours made of the same things, together
│  ├─ zanzibar-3-1-1
│  └─ zanzibar-3-1-2
└─ zanzibar-3-2     a part on its own
```

| A mass is parted | How |
|---|---|
| Where it is narrow | Less than `neck` across. A long narrow stretch between two parts is a part itself |
| At a doorway | A portal of a door's size is a line nothing crosses |
| Where it narrows between two wide places | To less than `saddle` of the narrower one |
| Into its rooms | When it is wider than `wide` and mostly roofed |

A drop between walkways is not part of the mass. A yard walled all round is,
when its floor is near the foot of the walls. A part that is nearly all of its
whole is not proposed again.

### Parts that stand alone

A part is offered only when a map maker can use it by itself. `stand_alone`
looks at each part after its cut is made and its holes are closed:

| A part stands alone when | Or |
|---|---|
| Its openings are [joints](#joints): a doorway, the end of a walkway, or a floor | It is only in the whole: it was cut through the middle of a building |
| No more than 1 unit round is open besides | It is only in the whole |
| It has 4 joints or fewer | It is only in the whole |
| 85% of its area holds together | It is only in the whole |

The good parts of a part that is taken out are its whole's. A structure with
no part that stands alone is offered whole. `report.txt` has a line for each
part taken out, with why.

A part's volume is cut straight across where its neighbour begins, and each
side that cuts anything is then moved to a corner, a doorway or a change of
material close by, when that leaves less open (`snap`).

| Kind | What makes it one |
|---|---|
| bridge | It joins two parts, can be walked on, and has room or nothing under it |
| wall | Long and thin |
| tower | Taller than it is long |
| platform | Low and flat |
| level | `level` of all that is built is in it, and `level` of the places players use. Its name is "Whole" and the level's |

Backdrop is what players only look at. It is numbered apart, after the rest,
and only whole:

| Backdrop | When |
|---|---|
| A shell | No start, item, vehicle or control is in it, and seen level from eight ways round, `backs` of what shows is the back of a face |
| Far off | It is more than `far` from every one of those |
| Out of reach | Most of it is more than `reach` from every one of those, and one straight line or nothing holds it to the rest |
| A stem | It goes on down for `stem` or more below where players go, and covers less than `thin` of the structure |

The last two come off the structure they are on. Its recipe leaves them behind
with `flats` in `leave`, or ends above them.

A mass that is mostly roofed rooms is never backdrop: rooms are seen from
inside. Two proposals that are nearly the same height, area and materials are
one, with the others counted. `--most` is how many of a level are kept, 24
unless it is given, as many parts of each, and a third as many of its
backdrop. The largest are kept, and `report.txt` lists the rest. The lengths
are in `find::Settings`.

`matter` tells terrain, plants, water and sky from what someone made, by the
material's name. Streets, roads and pavements are ground, so a town is parted
where they run. Beams of light drawn in the air are never part of anything.

The folder must be outside the Git checkout: the pictures are the game's
geometry.

| File | What |
|---|---|
| `proposed.toml` | The proposals as recipe rows, to copy into the committed file (`find`) |
| `parts.toml` | The parts offered only in the whole, as rows to cut by hand from (`find`) |
| `moved.toml` | The rows shown, their cuts moved to the level's own edges where that leaves fewer holes (`show --move`) |
| `<level>-<bsp>.png` | The level from above with every volume outlined and numbered, then two pictures of each structure |
| `each/<key>.png` | The same two pictures, larger |
| `report.txt` | Each level's proposals with their sizes, holes, collision, pieces and what comes along, and each one left out |
| `holes.txt` | Each hole left open: where, how long, what was there and why nothing closes it |
| `materials.txt` | What each material was taken for, by area (`find`) |

| Picture | What it shows |
|---|---|
| From the front | What someone standing there sees of the structure alone, each material in its own texture's average colour. A material with holes in its picture is drawn whole |
| From higher up | Green where ground met it, red round each hole still open, orange round each joint, blue the level's own pieces that close one |

`--no-pictures` writes the lists alone, which takes a fraction of the time.

`show` draws the rows of a recipe file the same way, just as they are, to
check a volume that was changed by hand.

## The cut

`take` keeps what is inside the volume and says what it did.

| Face | What happens |
|---|---|
| In a room, across a side of the volume | Split there. Position, normal, texture and lightmap coordinates are interpolated (`Taken::lightmap`, for a level read with `building::lit`) |
| Of a placed object | The object comes whole or not at all. One partly inside is listed in `straddling` |
| Ground, plants, water, sky | Left behind. Ground is counted, and comes along with `keep_ground` |

Two faces that share an edge are split at the same point to the bit, so the
cut opens no seam. Each edge a split made is a `CutEdge` with the volume and
the side of it that cut. An edge with the structure on both sides, where two
volumes meet, is not a cut edge.

## The ground line

`foot` measures where the level's ground went into the structure, and where
the two shared an edge. It is never drawn round the outline.

| Result | What |
|---|---|
| `line` | Every stretch ground met. Empty for what hangs in the air |
| `rims` | The stretches that close into a way round: the join for new ground |
| `loose` | Those that do not, with where and why |
| `bare` | Floor inside that was the ground itself and stayed behind |

A proposal's `ground` is the middle height of the line.

The rims, `loose` and `bare` are for the pack. A structure settled for a new
building (`Extent::Drawn`) has only `line` and `grounded`, and no collision
or things. `snap` asks only which open edges the ground meets, and gives up
a place as soon as it leaves as much open as there was.

## Holes

`rim` finds every edge with no face of the structure on its other side.

| Edge | What becomes of it |
|---|---|
| Ground meets or hides it | Nothing: new ground does the same |
| Round a doorway | It stays open, for another room to join |
| Open in the level too | Nothing |
| The cut made it, or something left behind was there | A hole |

`close` closes a hole with whole pieces of the same level, as `building_kit`
fits them. A hole counts as closed only when nothing is open round it.

`cap` then covers what the cut left open through something solid. It looks at
each flat side of the cut by itself:

```
 cut wall   ███      ███        solid between the wall's two faces: covered
            ███      ███
 corridor   ███ open ███        nothing solid there: it stays open, a joint
            ████████████
 ground     ~~~~~~~~~~~~        the ground closes the foot
```

| What covers it | How it is chosen |
|---|---|
| A flat side of the level, laid as often as it takes and cropped to the section | The nearest in size, of the material most of the opening's edges have |
| The flat side at `with` | The recipe's `close` names it |

Outlines that run off at another side of the cut, at the ground or over half
a unit are closed there. The ends of any other all lie in the flat side of
the cut, so it is closed straight along that when all of this is so:

| What | Why |
|---|---|
| The ends are no more than `RUN` (4 units) apart, and nearer than the outline between them is long | The two belong to one outline |
| The line between them crosses no other outline | Nothing else stands there |
| What it goes round then is solid, or a way through something solid | An end closed the wrong way round says that a room is solid |

A corridor closed so stays the way through it is, and what is solid round it
is covered. An outline that still does not close is left out, and the rest of
the section is covered without it. Where it is over half a unit both ways it
may be a corridor, so what is solid round it stays open too.

A hole beside something left behind, and not beside the cut, is covered the
same way when it lies in one upright or level plane.

Any hole that is left is listed, with what was there and why:

| `holes.txt` says | What helps |
|---|---|
| No piece fits, or those that fit leave as much open | A cut along a corner or a doorway |
| Its outline does not close: it ends so far from the next | The cut moved off the thin or half-hidden face there |
| Its outlines run through each other | The cut moved off two walls that overlap |
| No flat side of the level can be laid over it | `close` with a place on a larger flat side |

## Joints

A joint is an opening that another piece can join at. `joint::of` makes one
from a section's open edges, and gives nothing when they are not in one plane,
square across or level, or do not close. New ground may close the foot of an
upright one.

| Kind | What | Size, across and up |
|---|---|---|
| `doorway` | A doorway of the level, or a section no larger | Up to 2 x 1.7 |
| `bridge` | The end of a walkway or a corridor | Up to 5 x 5 |
| `storey` | Level, between one floor and the next | Any |
| `bay` | A section through a building that goes on | Larger than a bridge's |

Each has a name of its own in the structure (`doorway-1`), the middle of its
foot, the way out, its size and its open edges, which may be several outlines:
a wall has two sides. `Joint::fits` is a quick test of whether two could meet.
An opening that is a joint is not counted as a hole.

## Collision

A structure keeps the level's own collision, not one made from its picture,
so the ramp over a stair, the ladder and the low rail stay as they are.

| Solid face of the level | What happens |
|---|---|
| Of a placed object that comes along | It comes whole |
| Inside the volume, near a face of the structure | Kept, split at the volume's sides |
| Of ground, plants or water | Left behind and counted, unless `keep_ground` |
| Inside the volume, near nothing of the structure | Left behind and listed in `apart`: most are the walls that keep players in the level |

Each keeps its shader and its flags (two-sided, invisible, ladder, breakable).
A piece that closes a hole is solid as it is drawn: a piece has no collision
of its own.

| Problem | What |
|---|---|
| `open` | How much of what is drawn has nothing solid behind it |
| `through` | Where that is, faces within a unit of each other together: how large, the box round it, its material and its object. The report lists the largest eight |
| `open_objects` | The placed objects that are not solid at all |

## What comes along

Something placed in the level comes along when it is inside the volume, or
just past a side of it, and near a face of the structure.

| Comes along | Stays |
|---|---|
| Doors, lifts and switches | Where players start, flags, hills and bomb places |
| Teleporters | Weapons, equipment and vehicles |
| Scenery, crates, sounds and lights | Trees, bushes and rocks, listed in `nature`, unless `keep_ground` |
| Decals on a face of the structure | Decals on anything else |

Ladders are in the collision. Each thing keeps its tag, place, turn, size and
the other fields of its row. Two problems are listed: a teleporter whose
other end is somewhere else (`one_ended`), and a door, lift or switch in a
device group with one that is left behind (`parted`).

## Pieces

`pieces` splits a structure into walls, floors, roofs, stairs and the rest,
each with its role and its open edges, as
[`building-kit`](../../tools/building-kit/building-pieces.md) reads a whole level. Each piece says
which faces of the structure it is made of, and `loose` counts those in none.

## The pack

```sh
h2 structures pack [LEVEL...] [--only <KEY>] [--data <DIR>] [--disc <ISO>]
```

`pack` cuts every structure of the recipe file, proposed or named, and writes
them as one package of the data directory (`level_read::pack`). Studio lists it
with the player's other packages, and adds to it by itself: a rock laid with
the brush is cut when it is built in ([editor-scenario.md](editor-scenario.md#rocks)).
One that Studio cut has no picture until `pack` builds it again. The two hold
`<data>/packages/disc-structures.lock` while they write.

| File of `<data>/packages/disc-structures/` | What |
|---|---|
| `package.toml`, `package.lock` | The package, with `built_from_disc = true` |
| `structures.h2s` | The list: each structure's recipe, size, triangles, holes, collision and what comes along (`Index`) |
| `structures/<key>.h2s` | One structure: faces, materials, collision, things and ground line (`Packed`) |
| `pictures/<key>.png` | What someone standing before it sees |
| `textures/<hash>.png` | The materials' own pictures, each once however many levels use it. A material whose shader tests its picture's alpha, as leaves and gratings do, is marked `cut_out` in the structure's own file |

A structure is kept on its own: its middle at the origin, the ground at height
0 and its front facing +x. `Packed::structure` gives its faces to
[`building-kit`](../../tools/building-kit/building-pieces.md), for its walls, floors and roofs.

| Run | What it does |
|---|---|
| With no level or key | Builds the whole pack, and removes what the recipe file no longer has |
| With levels, or `--only` | Builds those and leaves the rest as it is. A pack an older build cut is started again, with those alone |

A structure that a level of the player's own uses is built too, when it is not
in the recipe file: the level brings its recipe. The same disc and recipes
give the same bytes, and the list is in the recipe file's order whichever way
the pack was built. The command prints each structure's size, triangles, holes
closed and left, joints, materials with no picture, and what is wrong with its
collision. A folder inside a Git checkout is refused.

A pack or a building that an older build kept without something it needs, such
as `cut_out`, says so and is not drawn (`pack::FORMAT`). ick
cuts the pack again from the disc in the background, or `h2 structures pack` at once. A building is made again when it is next placed with the
Building tool.

## In Studio's Library

With a level open, the Library's **Pieces** have a group of their own for the
pack.

```
▾ Structures  From your disc
  Style  [All styles       ▾]
▾ Bases
  ┌──────┐ Coagulation base
  │  pic │ 52 × 47 × 22 m
  └──────┘ Coagulation / No joins
▸ Towers
  ...
```

| Do | What happens |
|---|---|
| Search | Finds by name, level, style, kind and `tags`, every word at once |
| Drag one onto the level | It stands where it is let go, on the ground or a wall, its front to the camera to the nearest 15 degrees, and is selected. The map is then [built with it](#moved-by-hand) |
| Hold it by a free opening of its size | The opening stands out in the picture with its width and height, both structures are named, and the picture and the status line say what letting go does (`ui/screens/world/joining.rs`). It is the same answer the drop uses. Escape puts it back |
| Style | Restrict the search to Human, Covenant, Forerunner or Flood |
| Click a cut or press Return | Focus the Library on structures and inspect the cut's source, dimensions, collision, holes and accompanying objects in Properties |
| Joins to | Choose an opening when the cut has several. The first match appears in Properties, with structures standing in the level listed first |
| Show joins | Show or hide the matching openings table under the picture. The Place menu holds the grid step, ground and random turn options while browsing structures |
| Select a matching opening | Inspect the other cut in the Library. Kind and size agree within 0.001 world units. Pressing it places nothing |
| Snap matching doorways | On by default. A structure let go by a free opening of the same kind and size turns and stands against it. The message says which one it joined, and whether the open edges of both lie on each other. Look at the floor and the clearance yourself. Off leaves it where it is let go |
| Back to pieces | Leave the structure shelf and return to the other pieces without placing anything |
| Place at view centre | Stand it at the camera target in one undo step. Position and Turn show where it will stand and become editable after placement |
| Rest on one | Its triangles, level, size and kinds of opening |

| Why it can't be dragged | What to do |
|---|---|
| No pack | ick makes it [in the background](home.md#in-the-background), without the library's pictures. `h2 structures pack` makes it at once, with them |
| The map was not made by New map | Open one that was |
| No disc is open | Open your Halo 2 disc |
| Forge mode is on | Turn it off |

`App::structure_shelf` keeps the list and the pictures, and reads them again
when the pack is built again.

## Moved by hand

A structure in the map is picked, moved, turned and removed as any other
thing is. The picture follows at once. The map is built with it afterwards.

```
a drop, the gizmo, the pane, Undo
        │
        ├─► the picture: the structure where it is to stand, seen through
        ├─► placing.toml
        └─► 1.2 s with no other change, no unsaved edits ─► the build ─► the map opens anew
```

| Do | What happens |
|---|---|
| Click it, or its row under **Structure** in the Level pane | Selects it. Another click there, or **Alt**-click, picks what is behind it, its own walls too |
| **G**, **R**, or a drag on an arrow or the ring | Moves it, turns it about its upright. It has no other turn and no scale |
| Position and Turn in Properties | The same, by number |
| **Cmd**-click | Adds it to what is selected, or takes it out. What is selected moves, turns and goes together |
| **Shift+S** | [Slices](whole-levels.md#the-slice-tool) what is selected |
| **Shift+J** | Takes [Join](whole-levels.md#join): what goes between two areas you drag over |
| **Cmd+D**, **Delete** | Another one beside it, takes it away |
| **Cmd+Z** | One step for each drag, typed number, drop, copy and removal, in one order with the map's other edits ([click-to-edit.md](click-to-edit.md#undo-save-and-live-apply)) |

| In the picture | What it is |
|---|---|
| See-through faces with pale edges | A structure where the map is not built with it yet |
| A red box | Where the map still has one that was moved or removed |
| A blue silhouette | The structure under the pointer. The selected structure has a thicker line |

Properties has a part called **In the map**, and the Level pane a row, that
say how far the map is (`Stage`):

| It says | When |
|---|---|
| It is built into the map | Nothing waits |
| Building the map again, 12 s | The build runs. The bar goes by how long the last one took |
| ... once more with what changed since | Something moved during the build. That build is not written, and another follows |
| Built again once its edits are saved | The map has unsaved edits. **Save and build** is there and over the picture |
| Built once you stop playing, the World is in front, or the rocks are built in | Opening the map anew would be in the way |
| Built once the ground has stopped changing | A building of the player's own moved, and the ground is opening or being worked on |
| The map was not built, and why | **Try again**, and **Use my pack's cut** when the pack cuts one another way than the map has it |

The build runs beside the window, and nothing of the map is locked. It asks
before it writes (`App::structures_wanted`): a map that was edited or whose
structures moved in the meantime is left as it is. The map that opens
afterwards is seen from the same place, with the same structure selected. Undo
of the structures goes on past it; that of the placements begins anew, as with
every map that opens.

A [building of the player's own](building-tool.md#standing-one-in-a-map) takes the
ground with it: just before the build the ground lets go of it where it stood
and meets it where it stands. The ground goes back if that build is not
written. What the Building tool or the rocks of the brush build into the map
meanwhile is taken over as it is, in every step of Undo.

`structure.place` makes the same changes through the API, and its change is one
step of Undo when the map is open.

## In the browser

The browser's Studio has the same shelf, the same Properties and the same
moving by hand. It cuts the pack a level at a time, when the person presses
that level in the Library under **Structures of your disc**.

```text
 Library: a level is pressed ─► worker of its own: h2w_structures_cut ─► that level's part of the pack
                                                                           │
   IndexedDB "h2studio-from-your-disc", store "structures" ◄───────────────┤ all of it, by structures_key
   Studio's files, /data/packages/disc-structures ◄────────────────────────┘ all but the textures

 a change settles ─► the page adds the textures of the levels used ─► the map's build, in its worker
```

| Part | Where |
|---|---|
| Cutting one level, and the list of those that are there | `crates/tools/level-read/src/pack_levels.rs` (`cut_level`, `gather`) |
| The worker's half | `crates/apps/h2-web/src/structures.rs` |
| The page's half: the worker, what is kept, Stop | `web/src/halo2/studio/structures.ts` |
| The pack as Studio sees it | `crates/apps/studio/src/app/browser/structure_cuts.rs` |
| The list of the levels | `crates/apps/studio/src/ui/screens/world/structure_cuts.rs` |
| The map built with them | `App::start_place_structures` in `crates/apps/studio/src/app/browser/made_maps.rs` |

- Nothing is cut or kept until a level is pressed. One cut runs at a time, and
  **Stop** ends it with nothing kept.
- What is kept is marked "built from your disc" and each file has the
  [mark](#built-from-your-disc). It goes by the map's bytes, the recipes and
  the cutter, so another disc's levels are cut again. It is in no download and
  in no request.
- A level that was kept is there again when the disc is opened. With another
  disc open the shelf is emptied.
- The lists, shapes and pictures of all the levels together take an eighth of
  Studio's memory at the most (`structures_too_big`). One that does not fit is
  refused with both sizes.
- A shape is read a frame at a time, as the page has no thread for it.
- A map is built again only while it has no edits that are not saved, as on a
  computer. A map changed while it is built is not written: it is built once
  more with what changed. **Stop** leaves it as it was, and **Try again** in
  Properties builds it.
- Not measured: how long a level takes to cut, and how much of it is kept.

## In a level

A map made by New map keeps which structures stand in it and where. Its own
structure is built again with them each time that changes.

```
sources/<map>/placed.toml   which, where, and the recipe of each
        │
the pack ─► its faces and collision, stood in place ─┐
the map's own brushes or mesh ──────────────────────┴─► one structure BSP ─► marked map
        │
its doors, lights and the like ─► rows of the map's scenario
```

| Call | What it does |
|---|---|
| `structure.pack` | Lists the pack: key, name, tags, size, triangles, holes left, what comes along, a picture |
| `structure.placed` | Lists what stands in a map, buildings of [the Building tool](building-tool.md#in-studio) with their `file`, and what the last build left out |
| `structure.place` | Adds, moves and removes any number of them in one build. The ground follows a building that is moved or removed. `renew` takes the pack's cut of those that stand there |
| `structure.levels`, `structure.slice`, `structure.edges`, `structure.join`, `structure.limits` | [Whole levels, slicing, open edges and what fits](whole-levels.md) |

`placing.toml`, beside it, has the same form. It is there while the structures
are to stand another way than the map is built with, so that closing the map
loses nothing, and goes once the map is built. `structure.placed` gives it as
`waiting`. A build outside the window reads `placed.toml` alone.

`placed.toml` has a `[[placed]]` row for each one (`id`, `key`, `at`, `turn`
and the things it brought) and the `[[structure]]` recipe of each key. `at` is
the middle of the structure at the height of the ground, in world units; `turn`
is the way its front faces, in degrees from +x towards +y. A part of a sliced
one has its cuts there too ([whole-levels.md](whole-levels.md#slicing)).

| In the built map | How |
|---|---|
| Faces | Joined to the map's own as one scene, and built as [an imported mesh](structure-import.md#structures-of-the-pack) is |
| Materials | The base map's shader of the same path, else the pack's picture, cut out where the level's shader cuts it out |
| Collision | The structure's own, not its drawn faces |
| Things | Added once. They move with the structure and go with it. One the map maker has moved or deleted is theirs and is left alone |
| A thing whose tag the map does not have | Left out, and listed in `report.json` under `placed_structures` |
| Doors and switches | In a device group of the map's with its power on. A lift's group begins at 0 |
| Teleporters | Each structure's pair has a channel of its own |
| Light | Flat until the lighting is baked |

`blockout.build` and `structure.import` with its placements kept build the map
with them too. A new map written over a package of the same name has none. A
structure that the pack has cut another way than the map is refused, so a map
never changes shape by itself.

A structure is in a map only once the map has been built, marked and saved:
`structure.place` refuses a package with unsaved edits, writes the marked map,
then `placed.toml`. There is no unsaved map with one in it for a way out to
miss. Taking the last one away builds a map with nothing of the disc's
geometry in it, and no mark.

## Built from your disc

The [local picture pack](design/upscale.md#local-files) uses this mark on its manifest, index, selection and every file of pixels. It stays outside the package stack and Xbox export.

A pack of structures is the disc's own geometry, so it stays with the player
who built it. Each file of it with geometry or a list in it begins with a
mark, 48 bytes that no other file has (`content::disc_mark::MARK`). A picture
has the mark in a chunk of its own and still opens as a picture. The package's
manifest says `built_from_disc = true`. The mark is in the bytes, so a copy, a new name or
another package keeps it: a package with one marked file in it is refused as
the pack itself is. A map built with a structure in it holds the mark too, and
so does one built with ground: its pictures are made from the levels' own
([ground.md](ground.md#in-the-built-map)). So does one with a thing taken
from a converted Halo 1 or Halo 3 level ([other-games.md](other-games.md)).

So does a geometry patch in a package that gives the disc's own geometry
instead of copying it from the player's map: what Studio reads in the patch
decides it, not the kind of edit, and one with collision compiled again (a
sculpted level, an edited collision model) always has the mark
([modeling-targets.md](../../tools/mesh-edit/modeling-targets.md)). A map
saved whole has it by the kind of edit, and before a save the open level is
refused so too (`App::open_map_stays`).

A level's document with lines of a map's own script in it is the disc's in part
([level-document.md](../../tools/scenario-edit/level-document.md#the-scripts)).
It is text, so it has the mark as words in a comment on its first line
(`disc_mark::WORDS`), and the map built with it has the mark as other maps do.
Which scripts count is said in one place, `ScriptsDoc::of_the_disc`.

A `.glb` that Studio writes of a level or a model of the disc
(`structure.export`, Extract) has the mark in a chunk of its own at the end,
which other programs skip (`disc_mark::seal_glb`). Extract's `.obj` has it as
its first line, a comment with `disc_mark::WORDS` (`disc_mark::seal_obj`), as the
one `h2 collision --obj` writes does. Both
read back as any mesh does. A map whose structure is imported from one holds the
mark (`starter_map::Mesh::of_the_disc`), and so does the copy of the mesh in
the map's package, a model brought in from one
(`structure_import::model::keep`), and one built of pieces of the game's models
(`App::built`). A map New map made exports its own structure without one,
as do the pieces of a block-out.

| Way out | A marked file or map | Code |
|---|---|---|
| Live: publish a package or a map | Refused by the client before anything is sent, and by the server | `live_proto::packages`, `cmd-live/src/live_maps.rs` |
| Live: any file sent to its store | Refused by the server as it arrives | `live-server/src/content.rs` |
| A lobby: the mods a joining player downloads | Left out of the list, and the host is told | `cmd-live/src/live_mods.rs` |
| Cloud saves | Left out, and the player is told; the server refuses it too | `cloud-saves`, `live-server/src/cloud_saves.rs` |
| Studio: export a package | Refused | `package_doc::exportable`, `package_doc/archive.rs` |
| Studio: Export map, `structure.export`, `tag.export` | Refused for the whole map | `studio/src/app/disc_mark.rs` |
| Studio: Extract | Structures and models are refused; sounds, bitmaps and text are written | `App::extract_stays` |
| Studio: live edits to a game on another machine | Refused, over the lab and over `tcp://` | `Play::map_refusal` |
| `h2 lab put` | Refused | `h2-lab-client/src/client.rs` |
| `h2 lab sync` | Refused when a file in any commit it would send is marked | `transfer::check_marks` |
| The player's own headset or Xbox | Allowed, with the mark; an export for the original Xbox has it in the words beside the map ([xbox-export.md](xbox-export.md)) | `Way::OwnDevice` |
| Save and Save as on this machine | Allowed, with the mark | `App::save_map_as` |

A `tcp://` game counts as the player's own when it is on this machine (a
headset over USB is) or at the address in `H2_XBOX`. A map that can't be read
to look for the mark is not sent. The mark is found in the middle of a file,
and in a PPF or IPS patch that cuts it into records.

**What a player can share** is the recipe: which structure, and where it
stands (`sources/<map>/placed.toml`), with the map's own brushes or mesh. They
are words, numbers and the player's own work. The built map is not: it has the
geometry in it, so it is refused as the pack is. File > Share map makes the
recipe, and whoever is given it builds the structures and the map from their
own disc ([shared-recipes.md](shared-recipes.md)).

**What the mark does not stop.** It stops accidents and normal use. It does
not stop someone who edits the bytes on purpose, packs a file into a zip first
or sends one by a program of their own. A `git push` is not looked at.
Another program that opens a marked `.glb` or `.obj` and writes it again leaves
the mark out, Blender among them. The first line of an `.obj` can be deleted by
hand. A mesh with no mark is taken as the player's own: that it is, is their
word.

## Rules and limits

- The crate reads no file and starts no thread, and builds for wasm32.
- A prism is upright, so a structure under an overhang of another needs its
  own `to` height or a `leave` volume.
- A mass is parted as seen from above, so two floors of one building are one
  part. A person cuts those by hand in the file.
- A change that makes the same recipe cut or close differently raises
  `starter_map::VERSION` and `building_chunks::stock::CUTTER`: a shared map is
  cut again by who receives it. A corrected cut in the recipe file does not.
- An object of the level comes whole or not at all, so a beam that runs
  through two structures goes with the one it is mostly in.
- A material whose name says nothing is taken as built. The level's `ground`
  and `built` words correct it.

## Not verified

- How well the default lengths fit the disc's levels.
- That each level's materials are told apart rightly.
- How near a solid face must be to be the structure's (`collide::ITS_OWN`).
- How a door or a lift that a structure brought behaves in a running game.

## Related

[Buildings from the game's own pieces](building-tool.md),
[Structure import and export](structure-import.md),
[Whole levels, slicing and what fits](whole-levels.md),
[Retail interiors](../studio-director/retail-interiors.md),
[Retail ground](../studio-director/retail-ground.md).
