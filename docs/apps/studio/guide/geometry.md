# Geometry

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/geometry.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Change the shape of the level itself: its walls, floors and openings. Work on it in the same picture as the rest of the level. Your disc is never written to, and `Cmd+Z` takes a change back.

**To open it:** **Level > Land > Geometry**; `Tab` while a level is open.

## What is where

- **The tool strip**: **Geometry** changes the surface. **Ground** and **Paint** change the land
- **The picture**: Press a point, an edge, a face or a whole piece to pick it
- **Geometry**: The pane at the right, with what can be done to what is picked
- **Level**: Press **Structure** to pick walls and floors instead of the things on them
- **Block-out**: A mode for building a rough shape out of plain brushes

## Things people do first

1. **Pick a whole piece**: With **Geometry** in hand, press `4` and click it.
2. **Move it**: Drag the handle on what is picked.
3. **Pick many**: Press `B` for a box, or `C` to paint over them.
4. **Move gently**: Press `O`, and a move draws along what is near.
5. **Build on it**: With a face picked, pull it out, set a smaller one into it, cut a doorway through the wall, or close an opening.
6. **Change what it is made of**: Pick a material, then press `P` over a face.
7. **Set how a room sounds**: **Ambience** is what one hears in it, and **Sounds like** what a step on the floor does.
8. **See that it fits**: **Checks** says what the game would refuse.
9. **Shape the land**: Press `T` for **Ground**. It has a page of its own.

## What Cmd+S keeps

Your changes to the shape, in your package. Turn on **Tools > Write rules > Allow unverified geometry writes** first: until then the shape is not saved. It is off each time ick starts, because no game has yet checked every shape ick can make.

## What the game can't do

- A level has at most 32,767 faces that things can bump into.
- A level holds at most 512 rooms. A room is a part of the level the game draws as one.
- Painted ground has at most four layers of material.

## What ick can't do yet

- Make a new room with **Geometry**. **Building** makes whole buildings with rooms in them.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Level**

| Keys | What they do |
|---|---|
| `Alt+Left` | Back |
| `Alt+Right` | Forward |
| `Cmd+C` | Copy the selected placements |
| `Cmd+X` | Cut the selected placements |
| `Cmd+V` | Paste at the cursor |
| `Cmd+D` | Duplicate the selection |
| `Delete` | Delete the selection |
| `Backspace` | Delete the selection |
| `End` | Snap the selection to the ground |
| `Escape` | Step out: the tool, edit mode, then the selection |
| `Q` | Select |
| `G` | Move with the pointer: X, Y or Z, a number, Return keeps |
| `R` | Rotate with the pointer: X, Y or Z, degrees, Return keeps |
| `S` | Scale with the pointer: X, Y or Z, a factor, Return keeps |
| `Shift+S` | Slice: a flat cut through what is selected, Return slices |
| `Shift+J` | Join: what goes between two areas you drag over |
| `A` | Place |
| `P` | Path |
| `V` | Volume |
| `T` | Ground: raise, dig, smooth and cut the land |
| `B` | Paint: rocks, plants, animals and what the ground is made of |
| `[` | A smaller brush |
| `]` | A larger brush |
| `Shift+[` | A weaker brush |
| `Shift+]` | A stronger brush |
| `.` | Ground: another one of what you just made, from the next seed |
| `W` | Water |
| `K` | Sky |
| `M` | Fog and mist |
| `L` | Light |
| `Tab` | Geometry: the level's own surface |
| `H` | Building: whole buildings, made and pulled into shape |
| `N` | Squad |
| `E` | Creature: flocks and herds, and how they go about |
| `J` | Event |
| `U` | Sound: one with a place of its own |
| `D` | Decal: a mark on a wall or the ground |
| `C` | Camera: the cameras the level has of its own |
| `Shift+R` | Measure: a ruler between two places |
| `X` | After G, R or S: along X |
| `Y` | After G, R or S: along Y |
| `Z` | The game's lighting off and on. After G, R or S: along Z |
| `Alt+X` | Gizmo in local or world axes |
| `F` | Frame the selection |
| `Home` | Frame the level |
| `Shift+F` | Forge: edit the map as a variant |
| `Shift+B` | Block-out mode |
| `Alt+B` | Block-out brush list |
| `Shift+C` | Block-out cut brush |
| `Alt+P` | Block-out plan tool |
| `O` | Select objects mode |
| `Shift+G` | Edit area geometry mode |
| `Shift+N` | Snap and nudge settings |
| `Shift+O` | Precision settings |
| `Shift+P` | Place: show the pieces |
| `Shift+V` | Draw a trigger volume |
| `Alt+V` | World: Show |
| `Alt+C` | World: Perspective |
| `Alt+T` | World: what the running game says is wrong |
| `I` | Inspect a face or object in the game |
| `Alt+G` | Build AI ground |
| `Alt+L` | Path tool: repeat pieces along a curve |
| `Shift+L` | Choose a BSP or turn Follow me on or off |
| `Shift+M` | Add map text |
| `Shift+Cmd+N` | New level tag |
| `Shift+Cmd+E` | Export the map |
| `Shift+Cmd+L` | The Sky tool |

**Edit mode**

| Keys | What they do |
|---|---|
| `Tab` | Leave edit mode |
| `4` | Select whole pieces |
| `O` | Soft edit: a move draws along what is near |
| `B` | Select with a box |
| `C` | Select by painting over it |
| `P` | Paint the texture under the pointer |
| `1` | Pick points |
| `2` | Pick edges |
| `3` | Pick faces |
| `G` | Move |
| `R` | Turn |
| `S` | Size |
| `E` | Pull out new faces |
| `I` | A smaller face inside |
| `Ctrl+B` | Round an edge off |
| `Ctrl+R` | Cut a loop round it |
| `X` | Delete |
| `Delete` | Delete |
| `Ctrl+X` | Take out and close up |
| `M` | Join points |
| `F` | Fill a hole |
| `Shift+D` | Duplicate |
| `Ctrl+T` | Cut faces into triangles |
| `Alt+J` | Join triangles into squares |
| `A` | Pick all |
| `Alt+A` | Pick nothing |
| `Ctrl+I` | Pick everything else |
| `Ctrl+L` | Pick what is joined to it |
| `Ctrl+=` | Pick more round it |
| `Ctrl+-` | Pick less |
| `L` | Pick what is joined to it |
| `Shift+N` | Turn faces outwards |
| `Alt+N` | Turn faces round |

## Read next

- [Level](level.md): place things on it
- [Ground and paint](ground.md): the land
- [When something is wrong](wrong.md): when a map will not build
