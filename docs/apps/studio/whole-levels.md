# Whole levels, slicing and what fits

Status: Built. Nothing of it has been played in a running game.
Code: `crates/tools/structure-pack/src/{whole,slice,placed,played,joining,handmade}.rs`, `crates/tools/level-read/src/{wholes,elsewhere,pack}.rs`, `crates/tools/starter-map/src/{placed,takes,made}.rs`, `crates/tools/structure-import/src/limits.rs`, `crates/apps/studio/src/app/whole_levels.rs`, `crates/apps/studio/src/app/standing/{slicing,count,blade,edges}.rs`, `crates/apps/studio/src/app/modeling/made.rs`; in the window `crates/apps/studio/src/ui/screens/world/{whole,slice,open_edges,takes}.rs`, `crates/apps/studio/src/viewport/{slice_tool,edges_tool}.rs`. Tests: `whole_tests.rs`, `slice_tests.rs`, `placed_tests.rs`, `made_tests.rs`, `standing_tests.rs` beside them, and the window's in `crates/apps/studio/src/ui/screens/world/tests.rs`.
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
- The rows come as they are read with a bar under them, and the window is not
  held up. Reading begins when the list is first open or searched.
- A search opens every heading it finds something under.
- **Convert** is the Games page's own ([other-games.md](other-games.md)).
- In Properties, **Comes along** has a tick each for weapons and vehicles,
  player starts, and flags and goals, with how many there are.

### Levels of other games

A level [imported](other-games.md) from another game stands in a map the same
way (`level_read::elsewhere::Elsewhere`). It is opened as the game opens it,
off the store on this machine, and needs the player's Halo 2 disc for the
shared maps. A Halo 3 shader is drawn with its first layer's base picture
(`Halo3Paint`): its blends, bumps and tints are not brought.

An imported campaign level has to be opened once to tell its parts apart, so
the list takes longer over those.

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

## What fits

A map with a whole level or a part in it is counted before it is built, beside
the window (`starter_map::takes`). Being over never refuses a place or a
slice. It stops the build, and the stage says which limit and by how much:
`It is not built until it fits. Solid faces: 40,000, 7,233 more than the
32,767 a map can hold`.

| Key | At most | Because |
|---|---|---|
| `solid_faces` | 32,767 | a surface is named in 16 bits with a sign (`collision_build::Limits::STRUCTURE`) |
| `solid_planes` | 32,768 | a plane is named in 15 bits, the sixteenth says which way it faces |
| `solid_edges`, `solid_corners` | 65,535 | 16 bits |
| `materials` | 65,535 | 16 bits |
| `rooms` | 512 | the most clusters of a structure |

`structure.limits` gives them all, and **Limits** in Properties and in the
Slice pane has a bar for the solid faces, the rooms and each limit that is
passed, amber when it is over. Drawn triangles have no limit of their own:
they are parted into rooms.

The count gathers, joins and cuts the faces apart as the build does, and
leaves out what takes the time: the trees, the rooms, the light and the
pictures. A build counts once more before its long part
(`takes::refuse_too_much`).

| Not counted before the build | Where it is refused |
|---|---|
| the room the whole map has for its tags | `crates/formats/map/src/writer.rs`, `arena.rs` |
| rooms made by automatic portals | `structure_import::build` |
| rows of a scenario's lists, such as scenery | `scenario_edit`, as the things are brought |

## In a browser

Slicing, open edges with Bridge and Fill, and their undo work on what stands in
the open map. Whole levels are not listed: they are read off a whole disc on a
thread, and imported ones out of the store. The Library shows the recipe
file's own five cuts there.

## Not verified

- Anything in a running game.
- That the count and the build agree to the last face on a disc's level.
- How a Halo 3 level's pictures look without their other layers.

## Related

[Ready-made structures](structure-pack.md),
[Structure import and export](structure-import.md),
[Editing the level's geometry](bsp-editing.md),
[Sharing a map](shared-recipes.md).
