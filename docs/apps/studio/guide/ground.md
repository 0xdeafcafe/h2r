# Ground and paint

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/ground.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Shape the land, and paint it with grass, rock, trees and animals. Each drag is one step, `Cmd+Z` takes it back, and your disc is never written to.

**To open it:** **Level > Land > Ground** (`T`); **Level > Land > Paint** (`B`).

## What is where

- **The tools**: At the top of the Ground pane. The one in hand says at the bottom what a drag does
- **The brush**: **Size**, **Strength** and **Soft edge** over the picture. `[` and `]` change the size, with `Shift` the strength
- **The handles**: The dots and arrows on what you just made. Drag them to change it: it is still one step
- **Whole ground**: New ground, rain over all of it, and the height of the water
- **Paint**: The ground's layers, and **Things**: rocks, trees, bushes, grass, animals, people and what they left. **Blend** softens an edge, **Stamp** copies paint from one place to another. A layer has its own **Texture size**, **Turn** and **Sounds like**

## Things people do first

1. **Make a hill**: Press `T` and drag with **Raise**. Hold `Ctrl` to dig and `Shift` to smooth.
2. **Make a cliff**: Take **Cliff** and drag along its foot. The ground on the left goes up.
3. **Cut a way through**: Take **Cut out** and drag a trench, or **Ramp** and drag from the foot to the top.
4. **Dig a cave**: Take **Cave** and drag from where one goes in, into the hill. Drag out of the other side and it is a tunnel. `Ctrl` and a drag fills it in.
5. **Fill a lake**: Take **Water**, press where the shore should be, and drag up or down.
6. **Let rain at it**: Under **Whole ground**, press **Wear it down**. **Stop here** keeps what it has done, **Put it back** gives it up.
7. **Try another one**: Take **New land** and press. Press `.` for another one in its place.
8. **Do the other half**: Take **Mirror** and drag a line through the middle. Weapons, goals, water, buildings and caves go along, and red and blue change over.
9. **Plant it**: Press `B`, open **Things**, pick a few and drag. **Slope** and **Height** say where they may stand.

## Can I have more room?

- Take **Edge** and drag a side or a corner of the ground outwards. The new land goes on as the rest does.
- Drag it inwards for less. What would go is said beside the pointer, and `Cmd+Z` gives it back.

## Do I have to paint it?

- No. The ground has rock where it is steep, grass where it is flat, and sand where it meets water, and it follows as you shape it.
- Pick another look in **Paint**: an island, a desert, snow. What you paint by hand stays over it.

## What Cmd+S keeps

The ground is kept as you go. Save keeps the things on it. **Build it in** in the Ground pane puts the ground in the map: until then only a game that is running shows it. A new cave shows in the game once it is built in.

## What the game can't do

- Ground has one height at each place. A **Cave** is rock of its own under it, and an overhang is a piece from the block-out.
- Ground has at most four layers.
- Ground is at most 256 blocks of 32 by 32 units.

## What ick can't do yet

- Turn a building into its mirror image. **Mirror** leaves one out that has another shape on each side: set **Copies** to **Turned half round** and it goes along.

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

- [Water](water.md): lakes and streams
- [Level](level.md): place things on it
- [Geometry](geometry.md): walls and floors
- [Sky, weather, fog and light](sky.md): the light it stands in
