# Whole levels, slicing and what fits

Status: Built. Nothing of it has been played in a running game.
Code: `crates/tools/structure-pack/src/{whole,slice,placed,played,joining,handmade}.rs`, `crates/tools/level-read/src/{wholes,elsewhere,pack}.rs`, `crates/tools/starter-map/src/{placed,takes,made}.rs`, `crates/tools/structure-import/src/limits.rs`, `crates/tools/join-pieces/src`, `crates/apps/studio/src/app/join/{pick,sides,work,asking,four,small}.rs`, `crates/apps/studio/src/app/whole_levels.rs`, `crates/apps/studio/src/app/standing/{slicing,count,blade,edges}.rs`, `crates/apps/studio/src/app/modeling/made.rs`; in the window `crates/apps/studio/src/ui/screens/world/{whole,slice,open_edges,takes,join}.rs`, `ui/screens/world/join/asks.rs`, `crates/apps/studio/src/viewport/{slice_tool,edges_tool,join_tool}.rs`. Tests: `whole_tests.rs`, `slice_tests.rs`, `placed_tests.rs`, `made_tests.rs`, `standing_tests.rs` beside them, and the window's in `crates/apps/studio/src/ui/screens/world/tests.rs`.
Switch: none.

A whole level stands in a map as one thing, as a structure of the
[pack](structure-pack.md) does. A slice cuts anything that stands there along
a flat plane into two things. Nothing is thrown away by itself: both parts
stay until a person deletes one.

```text
 a level, one row a structure BSP ─► structure.place ─► one thing in the map
                                                             │ structure.slice {ids, plane}
                                                             ▼
                                              ┌─ the part in front, same number
                                              └─ the part behind, a new number
                                                             │ moved, turned, copied, sliced, deleted
                                                             ▼
                              counted ─► fits ─► the map is built with them, marked
                                     └─► over ─► they stand there; not built until it fits
```

## Whole levels

| | |
|---|---|
| Key | `whole-<level>-<bsp>` (`whole::recipe`). A campaign level has one for each structure BSP |
| Brings | the ground, rocks, plants, water and everything drawn; all that stops things, seen or not; everything placed in it |
| Brought when asked | what a game is played with: where players start, flags and other objective places, weapons, vehicles. `played` on the placed thing: any of `starts`, `flags` and `weapons`, or true for all three. None at first, changed at any time |
| Stands on | the middle height of the places a game is played with (`whole::floor`), so its walked ground is at `at` |
| Things of another BSP | stay out (`level_read::pack::Level::elsewhere`) |

`structure.levels` lists them. The list is read once on a worker, a level at a
time, and read again when another disc is opened or a game is imported
(`App::whole_levels`).

A whole level needs no cut in the pack to be placed. It is read off the disc
and shown, and the build cuts it into the pack first
(`starter_map::placed::uncut`, `LevelsHere::cut`). The recipe travels in
`placed.toml`, so a shared map is cut from the receiver's own disc
([shared-recipes.md](shared-recipes.md)).

The recipe file has five cuts of its own of most of a level, without its
ground and cliffs. They are left out of `structure.pack` and of the desktop's
Library, so that a level is there once. A map that uses one builds as before.

### In the Library

**Levels** stands above **Structures** in the Library's **Pieces**.

```text
▾ Levels                    Whole
  ▾ Halo 2                     12
      Ascension
      Lockout                      ─► drag it into the picture
  ▾ Halo 2 campaign            14
    ▾ Outskirts            3 BSPs
        earthcity_1                ─► one part of it
  ▾ Halo 3                     37
      Blackout            Convert  ─► once, then it can be dragged
```

- A drag, a double click or **Place at view centre** stands it in the map as
  one thing. It is seen at once and built afterwards, as a structure is.
  While it is dragged it stands under the pointer as soon as it is read
  (`Standing::coming`), and its card has its size in metres.
- The rows come as they are read with a bar under them, and the window is not
  held up. Reading begins when the list is first open or searched.
- A search opens every heading it finds something under.
- **Convert** is the Games page's own ([other-games.md](other-games.md)).
- In Properties, **Comes along** has a tick each for the ground and cliffs,
  for weapons and vehicles, player starts, and flags and goals, with how many
  there are of the last three.
- Without **Ground and cliffs** only what was built stands there, in the same
  place: the land, plants, water and rocks go, solid faces and all, and so does
  an unseen wall with nothing of the building beside it
  (`structure_pack::whole::bare`, a recipe of its own; `structure.place`'s
  `ground`). What is ground is told by the materials' names
  (`structure_pack::matter`). Each part of a slice has its own tick.

### Levels of other games

A level [imported](other-games.md) from another game stands in a map the same
way (`level_read::elsewhere::Elsewhere`). It is opened as the game opens it,
off the store on this machine, and needs the player's Halo 2 disc for the
shared maps. A Halo 3 shader is drawn with its first layer's base picture
(`Halo3Paint`): its blends, bumps and tints are not brought.

The parts of an imported mission are named by its scenario's tag in the store
(`LevelEntry::structures`). Opening it would build its whole map, so that waits
until one of its parts is dragged in.

## Slicing

`structure.slice {ids, plane}` cuts each of `ids` in one undo step. `plane` is
a place in the map and the direction it faces: upright, level or leaning.

| | |
|---|---|
| Works on | structures, buildings, whole levels, and what an earlier slice left |
| In front | keeps its number |
| Behind | a new number, with the same choice of `played` |
| A thing the plane does not meet | is as it was, and is in `missed`. When it meets none the call is refused and there is no step |
| A face on both sides | is cut in two. Before the cut `slice_sides` (`preview`) counts it on both |
| A face that lies in the plane | goes with the part in front, once |
| A thing placed in the level | goes with the part its origin is in |
| Collision, ladders and glass | cut along with what is drawn |
| The edge | stays open. The cut is not closed |
| Middle | each part turns about its own, on a grid of 1/8 of a world unit. Neither moves when it is cut |

`placed.toml` keeps only the cuts. Each `[[placed]]` row has a `[[placed.cut]]`
for each one, `plane` (the direction and how far along it, in the structure's
own space) and `keep` (`front` or `back`), with the `middle` they left. The
new fields are written only when they are set, so a map without them has the
file it had.

The ground under a [building](building-tool.md) stays as it is when the
building is sliced and when a part of it moves.

### The Slice tool

**Slice** (`Shift+S`) comes after Size in the World's strip. The cut stands
through what is selected, across its longer side at first.

```text
        o  top: tilt
        │
   ─────┼─────o  end: turn      in front   blue
        │                       behind     orange
     middle: move
```

Everything else that stands in the map is darkened while the cut is in hand.

| In the pane | Does |
|---|---|
| Turn, Tilt, Moved by | the cut by number. Drags go by the snap steps |
| Upright | keeps it straight. A drag on the top handle turns it off |
| Everything selected | cuts all that is selected, not only the last one picked |
| **Slice** | cuts, and takes Move with the part in front selected |
| **Leave it** | leaves it whole and takes Select |
| The two sides | the solid faces of each and how wide it is |
| Limits | [what fits](#what-fits) |

| Key | Does |
|---|---|
| `G`, `R` | moves the cut, turns it, by the pointer or a number typed |
| `X`, `Y` | stands it across that axis, through the middle |
| `Return` | slices |
| `Esc` | leaves it whole |

The part behind is called what the thing is called with a number after it:
Blackout and Blackout 2. Several placed things are selected with **Cmd**-click, and are moved, turned, copied and deleted together.

The two parts of a door and its switch, or of a pair of teleporters, that a
slice parts work no longer together: each part brings what is in it.

## Open edges

An edge a slice left is open until another thing's edge runs along it. Two
parts that stand where they were cut have none. The open ones of what is
selected are drawn as gold lines, and are rows of **Open edges** in Properties
(`App::follow_openings`), the largest first.

```text
 a row ─► Bridge (another open edge is near) ─┐
       └► Fill   (nothing is)                 ├─► a try, in the picture only
                                              │     Return: kept, one undo step
                                              │     Esc: put back
                                              └──── Tab: the next edge
```

What is kept is a small thing of its own (`App::stand_handmade`): its faces,
solid, each wearing the material beside the edge, or another one of those in
**Surface**. It is a row in Level, and is moved, turned, copied, sliced and
deleted like any structure. It joins edges of two different things as well as
of one. It stays where it is when what it joins is moved.

| | |
|---|---|
| Near | within the size of the opening, and at least 4 world units (`LOOKED`) |
| Kept as | `[[handmade]]` in `placed.toml`, corners and materials by name |
| Needs | no **Allow unverified geometry writes**: no geometry of a map file is written, the map is built with it |
| `App::stand_handmade(name, faces)` | the one way in for any list of faces with materials |

## Joining by hand

Geometry has a Bridge and a Fill of its own ([bsp-editing.md](bsp-editing.md)),
apart from those of [open edges](#open-edges). They join edges of one room of
the built map. A build makes the structure again, so what was made by hand is kept
beside the map and stood in every build after.

```text
 Fill, Bridge ─► a face marked face_flags::BY_HAND
 Save the map ─► sources/<map>/made_faces.json: corners, picture places, shader path
 any build    ─► the same faces in the new structure, drawn and solid
```

- They stay where they were made. When a part is moved away, its bridge stands
  where it was until a person moves or deletes it.
- A saved change to one, or its deletion, is kept too (`Made::after`): a face
  is known again by where it lies, since a build cuts faces where rooms meet.
- What is cut of one stays one. The new sides of an extrusion do not.
- Any other change made in the Geometry tool, a moved corner of a level's
  wall or a deleted face, is lost with the next build.
- A map whose faces were made on something of the disc has the disc's mark
  while it has them (`Made::of_the_disc`).
- The file is only kept for a map package saved in the desktop Studio. A
  [shared map](shared-recipes.md) has none of them, and says so.

A save writes geometry only while **Allow unverified geometry writes** is on
([bsp-editing.md](bsp-editing.md#saving)).

## Join

What goes between two things that stand apart: a corridor between two halves
of levels, a ramp up to a platform. The person drags roughly over a bit of
each side, and either takes what goes straight across or has their own Claude,
Codex or Ollama make four to pick from. Shapes: `crates/tools/join-pieces`. In
Studio: `app/join.rs`, `app/join/`, `api/join.rs`, and the window below.

```text
 an area on each side ─► what each is joined to ─► a frame from edge to edge
                                                     │
                       straight across, no model ◄───┼───► four askings, two at a time
                                    │                       │ checked ─► no: once more, with why
                                    ▼                       ▼
                                  solid faces that meet both edges ─► one thing in the map, one step
```

### In the window

**Join** (`Shift+J`) comes after Slice in the World's strip. Nothing of the map
changes until **Keep it**.

| Step | In the picture | In the pane |
|---|---|---|
| Drag roughly over each side | the first is blue and the second orange, each with the edge that was found for it. Edges a slice left open are gold | the two areas by name, with **Let go** on each |
| Straight across | what goes between, see-through | how it meets each side, **Keep it**, **Leave it**, and what it takes of the map |
| Say what goes between | the points that go along are white | the words, a tick for each row that is sent, who is asked and who gets it, **Make four** |
| Wait | the first that comes in | a row for each of the four, the time so far, **Stop** |
| Go through the options | one at a time | a picture of each, **Previous** and **Next**, how the shown one meets each side, **Keep it**, **Ask again**, **Leave it** |
| Keep one | one thing, selected, with Select in hand | Properties: what it goes between, who made it, what was asked for, **Ask again** |

| Do | What happens |
|---|---|
| Drag again | redoes the side on that thing, or the nearer of the two. The other one stays |
| **Shift**-drag, **Control**-drag | adds to the side picked last, takes away from either |
| `[`, `]` | the option before, the next one |
| **Return** | keeps the one that is shown |
| **Escape** | one step back: stops those under way, then goes back to the words, then lets go of the side picked last |
| **Fill**, beside a side it stops short of | takes its floor on to that edge |

With nobody connected the pane leads with **Straight across**, and **From your
words** is a folded line under it with the way to the connections. **Make four**
is off, with the reason in its tooltip, until both sides are read, words are
there and the one who is asked can answer.

The sides, the words and the options stay when another tool is taken, and go
with the map they are of. What a kept one was made of is known until ick is
closed. A pane of glass is drawn as the rest is until it is kept.

`tour.stand_in {join}` puts the tool at each of these with nobody asked
([stand-ins](agent-api/agent-api-workspace.md#isolated-tour-stand-ins)).

### A rough area is enough

An area is a box, some points or some faces, in any mix. It says where, never
how much. One larger than the edge, smaller or off to one side gives the same
edge (`join_pieces::lip`).

| The area is on, or near | It is joined to |
|---|---|
| an open edge of a floor, as a slice leaves | the whole usable stretch of it |
| a floor that ends at a drop | that side's rim |
| an open edge with no floor | the opening |
| a wall | the wall, level with the other side |
| ground with no end near | the ground there |

Only an area that holds no face is refused: `Nothing to join to here`. So are
two that meet already, are straight above each other, or are more than 100
units apart.

### The shapes

They are given in the join's own frame: x from the first side's edge to the
second's, y to the left, z up. At most 80, each straight and convex.

| `what` | `from` and `to` run along | `size` |
|---|---|---|
| `floor`, `ramp` | the middle of its top | width, thickness |
| `roof` | the middle of its underside | width, thickness |
| `wall`, `window` | the middle of its foot | thickness, height |
| `beam` | its middle | width, height |

`slope` leans a wall or tips a roof. A `window` is glass, and opens the wall it
is in. A shape with no `material` wears what the two sides do, with the picture
at the size it has there.

An end within 0.25 of an edge is taken to it, and what goes past it is cut off
along it. What is still missing is a number for each side (`Meets`), said
beside the connection and never a refusal.

A shape is refused, with one sentence that says why, when it has a material the
level does not, is out of the space, or leaves no way across. Where both edges
can be walked, a player 0.7 high and 0.4 wide has to get from one to the other
over steps of 0.2 and slopes of 45 degrees (`join_pieces::walk`).

### Four askings

| | |
|---|---|
| Asked | the program the assistant is with, or one that is named, for [one answer](assistant.md#one-answer) each |
| Each its own way | plain, built as the two sides are, light, or with one strong part in the middle (`APPROACHES`) |
| At once | two, and one for Ollama |
| One that does not pass | is asked for once more with the reason. Then it says why |
| Stop | ends those that are not in. Those that are stay |
| Costs | a line in the month's ledger for each answer, of kind `join`. A sign-in is paid for already and counts as nothing; a key counts by a rough price (`ai::budget::PRICES`). Past the limit it asks first |
| Kept | `stand_handmade`: solid, each face with its own material, one undo step |

### What is sent

| Row | Is |
|---|---|
| always | the person's words, the sizes and height of the two edges, the space between |
| picture | the view. Off for Ollama, which is given none |
| edges | the points of both edges, at most 240 |
| around | the points of the level within the distance, at most 4 units and 400 points |
| materials | names, at most 120 |

A thing that stands in a map is of a disc or wears what is. Its edges, the
points near them and the view go only with a person's press of Make in the Join
window, and only the rows that are ticked (`references::access`,
`Media::JoinPoints` with `Send::WindowJoin`). Nothing else of a disc goes with
that press. The same call from the API or an assistant is refused with
`ai.disc_upload`. The picture's file is removed when the four are over.

### Its methods

`join.look`, `join.straight`, `join.check`, `join.make`, `join.result`,
`join.stop` and `join.keep`
([list](agent-api/agent-api-extensions.md#join)). An assistant makes shapes of
its own with `join.look`, `join.check` and `join.keep`, and sends nothing.
`join.look` gives how many points there are and none of them.

## What fits

A map with a whole level or a part in it is counted before it is built, beside
the window (`starter_map::takes`). Being over never refuses a place or a
slice. It stops the build, and the stage says which limit and by how much:
`It is not built until it fits. Solid faces: 40,000, 7,233 more than the
32,767 a map can hold`.

| Key | At most | Because |
|---|---|---|
| `solid_faces`: those of no placed object that stands apart | 32,767 | a surface is named in 16 bits with a sign (`collision_build::Limits::STRUCTURE`) |
| `solid_planes` | 32,768 | a plane is named in 15 bits, the sixteenth says which way it faces |
| `solid_edges`, `solid_corners` | 65,535 | 16 bits |
| `object_faces`: the most one placed object has | 8,191 | a body names a face of one in 13 bits (`tag_writers::instances::DEFINITION_SURFACES`). An object with more is parted, so this is never passed |
| `objects`: placed objects, each part of one by itself | 32,767 | a placement names its shape in 16 bits with a sign |
| `materials` | 65,535 | 16 bits |
| `rooms` | 512 | the most clusters of a structure |

The count and the build ask the same of the same triangles: which objects stand
apart, and how the structure's own faces are cut. The answers for the last four
scenes are kept, known by every solid triangle that went in
(`crates/tools/structure-import/src/memo.rs`), so a placed level is worked out
once.

`structure.limits` gives them all, and **Limits** in Properties and in the
Slice pane has a bar for the solid faces, the rooms and each limit that is
passed, amber when it is over. Drawn triangles have no limit of their own:
they are parted into rooms.

When the solid faces are too many for one structure, a level's placed objects,
which are most of what is solid in one, keep collision of their own
([Placed objects](structure-import.md#placed-objects)).
Only the walls, the floors and the ground of the level itself, a shape made by
hand and what stands in the map with no placed object share the 32,767. Two
copies of a level are two sets of objects.

The count gathers, joins and cuts the faces apart as the build does, and
leaves out what takes the time: the trees, the rooms, the light and the
pictures. A build counts once more before its long part
(`takes::refuse_too_much`).

| Not counted before the build | Where it is refused |
|---|---|
| the room the whole map has for its tags | `crates/formats/map/src/writer.rs`, `arena.rs` |
| rooms made by automatic portals | `structure_import::build` |
| rows of a scenario's lists, such as scenery | `scenario_edit`, as the things are brought |
| a placed object whose collision does not compile alone: its faces are the structure's, and the report has a note | `structure_import::build::apart` |

## In a browser

Slicing, open edges with Bridge and Fill, and their undo work on what stands in
the open map. So does **Join** straight across, between two things that
stand in the map: not the level itself, and with nobody to ask.

Whole levels are not listed: they are read off a whole disc on a
thread, and imported ones out of the store. The Library shows the recipe
file's own five cuts there.

## Not verified

- Anything in a running game.
- The room the objects' collision takes among a map's tags. Two objects of one
  shape have a collision each.
- That the count and the build agree to the last face on a disc's level.
- How a Halo 3 level's pictures look without their other layers.

## Related

[Ready-made structures](structure-pack.md),
[Structure import and export](structure-import.md),
[Editing the level's geometry](bsp-editing.md),
[Sharing a map](shared-recipes.md).
