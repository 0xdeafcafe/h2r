# Level

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/level.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Make a level of your own, or change one from your disc. Your disc is never written to. Your changes are kept in a package, a folder of your own.

**To open it:** **New > Level**; **File > New > New...** and choose Level; **File > Open > Open a level...**.

## What is where

- **The picture**: The level itself. Press a thing to pick it
- **The tool strip**: One letter each, such as Select, Move, Place and Paint
- **Level**: Every kind of thing in the level, with how many there are
- **Properties**: What is picked, or the settings of the tool in hand
- **Show**: What is marked in the picture, such as names, player starts, volumes, collision and where bots can walk
- **Playtest**: Whether the level can be played, and what is missing

## Things people do first

1. **Look round**: Hold the right mouse button and fly with `W`, `A`, `S` and `D`. `F` or a double click goes to a thing.
2. **Move something**: Press it and drag. Or press `G`, then `X`, `Y` or `Z`, type a number and press `Enter`.
3. **Add something**: Drag a weapon from **Library > Objects** onto the ground. Or press `Shift+A` over the picture and pick from the list.
4. **Copy it**: `Cmd+D` makes another. `End` drops it to the ground.
5. **Change just this one**: Press **Only here** in **Properties**. It gets a copy of its own, and the others like it stay as they are.
6. **Put two levels together**: Drag a whole level from **Library > Levels** into yours. Press `Shift+S` to cut it in two, and delete the part you do not want. **Bridge** in **Properties** joins the edge to the next one. For more than a bridge, press `Shift+J` and drag roughly over a bit of each side: **Straight across** joins them, and with an assistant connected you can say what goes between and pick from four.
7. **Take it back**: `Cmd+Z` undoes. `Delete` removes what is picked.

## Getting about

- **Up and down**: `E` and `Q`, while the right button is held
- **Faster**: Hold `Shift`. The wheel sets the speed while you fly, and goes nearer when you do not
- **Round a thing**: Hold `Alt` and drag
- **Sideways**: Drag with the middle button
- **A controller**: Flies the camera too. **View** over the picture says who has it while you play

## What Cmd+S keeps

Your changes, in your package.

- **A map file**: **File > Export > Export map for this game...**
- **A level others can build**: **File > Export > Share map**. It holds none of the game, so they need their own disc.

## What the game can't do

- A level holds only so many of each thing: 255 weapons and vehicles that come back, and an Xbox only 100.
- A full list grows to make room for one more. Turn **Tools > Write rules > Allow growing full blocks** off, and it stays as big as the disc made it.
- A level holds 32,767 solid faces. Two whole levels are often more: nothing is refused, and it is built once it fits. **Limits** in **Properties** says how many are over.

## What ick can't do yet

- Make a new copy of one of the level's own models. A change to it changes every one.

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

**Viewport (under the mouse or focused)**

| Keys | What they do |
|---|---|
| `Left` | Nudge left |
| `Right` | Nudge right |
| `Up` | Nudge forward |
| `Down` | Nudge back |
| `PageUp` | Nudge up |
| `PageDown` | Nudge down |
| `Shift+Left` | Turn left |
| `Shift+Right` | Turn right |
| `Shift+Up` | Pitch up |
| `Shift+Down` | Pitch down |
| `Shift+PageUp` | Roll right |
| `Shift+PageDown` | Roll left |
| `Shift+T` | Put the player under the cursor (a game running) |
| `Shift+A` | Add menu at the cursor |
| `Shift+D` | Duplicate the selection and grab it |
| `1` | Paint: the bar's first tool, and Water's |
| `2` | Paint: the bar's second tool, and Water's |
| `3` | Paint: the bar's third tool, and Water's |
| `4` | Paint: the bar's fourth tool, and Water's |
| `5` | Paint: the bar's fifth tool, and Water's |
| `6` | Paint: the bar's sixth tool |

**Scene list**

| Keys | What they do |
|---|---|
| `Up` | The placement above |
| `Down` | The placement below |
| `Home` | First visible placement |
| `End` | Last visible placement |
| `PageUp` | A page of placements up |
| `PageDown` | A page of placements down |
| `Shift+Up` | Extend to the placement above |
| `Shift+Down` | Extend to the placement below |
| `Cmd+A` | Select all visible placements |
| `Enter` | Frame the selection |

## Read next

- [People and events](people.md): enemies, birds and events
- [Geometry](geometry.md): change walls and floors
- [Sky, weather, fog and light](sky.md): the time of day and the air
- [Checks, bots and speed](checks.md): whether it can be played
- [Playing and trying](playing.md): try what you made
