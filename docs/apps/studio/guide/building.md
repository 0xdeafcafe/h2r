# Building

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/building.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Make whole buildings out of pieces from the game, change one and stand it in a level. Nothing on your disc is changed.

**To open it:** **New > Building**; **Level > Land > Building**; `H` while a level is open.

## What is where

- **Buildings**: Under the picture: the style, how long, how high, and the pictures of what was made
- **Building**: At the right: its picture, size and name, and what can be done with it
- **What fits**: Pictures of the pieces that can go in one spot
- **Floors** and **Roof**: How high each floor is, and which roof is on it
- **Room**: Its name, length, width and height, and **Add room** for another
- **Openings and stairs**: Doorways, windows, stairs and ramps
- **Checks**: What is right and wrong with it, in sentences

## Things people do first

1. **Make some**: Pick a style, press **Make buildings**, then press a picture to take it in hand.
2. **Ask for more like it**: Press **More like this**.
3. **Add a doorway**: Press **Add an opening**, press a wall, then pick a picture.
4. **Add stairs**: Press **Add stairs**, press the wall they lead up to, then pick.
5. **Look inside**: Over the picture, pick **Inside** or **Cutaway** and a floor. The roof goes away while you work.
6. **Close the gaps**: Press **Fill open edges**, and a piece that fits goes on each.
7. **Stand it in the level**: Press **Place**. After a change the button says **Update**.

## What Cmd+S keeps

A list of its pieces and your changes. The shapes stay on your disc.

## What the game can't do

- A level can only draw so much. A big building uses a lot of it.

## What ick can't do yet

- Mix two styles in one building.
- Make up a wall or a floor the game does not have. A join that nothing fits is marked as a gap.
- Light a glowing strip. Light comes through openings, gaps in the roof and real lamps.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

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

## Read next

- [Geometry](geometry.md): change a wall
- [Level](level.md): add weapons
- [Playing and trying](playing.md): walk in
