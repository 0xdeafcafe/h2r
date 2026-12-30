# Sky, weather, fog and light

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/sky.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Choose the hour, the weather, what is in the sky, the mist on the ground and the lamps. Your disc is never written to.

**To open it:** **Level > Land > Sky** (`K`); **Level > Land > Fog** (`M`); **Level > Land > Light** (`L`); **Level > Land > Skybox**.

## What is where

- **Sky**: The sky tool's pane: the day, the weather, the sun, the moon and the clouds
- **Mood**: One pick for the whole look, with twelve to pick from and those you keep
- **Weather**: Clear, rain, a storm, snow, ash and more, each by its picture
- **Fog**: How far one sees, and every mist of the level in a list
- **Light**: The level's lamps and how they shine
- **Skybox**: What stands far off, piece by piece
- **The light button**: The game's lighting on or off, with **Retail** or **Evolve** beside it

## Things people do first

1. **Change the hour**: In the sky tool, drag the sun over **The day**.
2. **Pick the weather**: Press a picture under **Weather**. Or type what you want, such as `a storm at dusk`, and press **Set it**.
3. **Keep a part of it**: Lock the wind or the clouds, and the next weather leaves them alone.
4. **Set it by hand**: How much rain, how often lightning strikes, how thick the clouds are and which way they go.
5. **Set the fog**: Take **Fog**, then drag the ring in the picture nearer or further.
6. **Lay mist**: Press `2` for a box, `3` for a round or `4` for an outline, and drag on the ground. `5` fills a hollow, and `B` paints it thicker.
7. **Add to the sky**: Open **Skybox** and add hills, moons, ships or clouds. Take pieces out of any sky of the game.
8. **Move a lamp**: Take **Light** and drag it. Press where there is none to put one.

## Change all the colours together

**Level > Change colours together** moves the sky, the water, the lights and the textures at once: a warmer level, or a greyer one. Look at before and after side by side, then keep it.

## A level of your own needs its light baked

Baking works out how light falls and bounces. Press **Bake** in **Level > Lightmaps**. A draft is quick, and only the rooms you changed are done again. A level from the disc has its light already.

## What Cmd+S keeps

The sky, weather, fog, mist and lamps you changed, in your package.

## What the game can't do

- **Fog** says beside a mist what the game leaves out of it. `G` shows it as the game has it.
- A built sky stands still at the hour the level was built at.
- Clouds have depth in **Evolve**. **Retail** draws the same ones painted flat.
- **Retail** lighting was worked out long ago, so its shadows stay where they are.
- A level for the original Xbox gets the old kind of rain and snow in place of yours.

## What ick can't do yet

- Promise the game looks like the picture. Check there.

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

**Fog tool (over the viewport)**

| Keys | What they do |
|---|---|
| `1` | The level's air and mist |
| `2` | Mist in a box |
| `3` | Mist in a round |
| `4` | Mist in an outline |
| `5` | Fill a hollow with mist |
| `B` | Thicken mist with the brush |
| `Shift+B` | Thin mist with the brush |
| `[` | A smaller brush |
| `]` | A larger brush |
| `Up` | Raise the mist's ceiling |
| `Down` | Lower the mist's ceiling |
| `Shift+Up` | Raise it ten times as far |
| `Shift+Down` | Lower it ten times as far |
| `K` | Key what changed in the mist |
| `,` | A quarter of an hour back |
| `.` | A quarter of an hour on |
| `H` | Show only this mist, or all |
| `G` | The mist as the game has it, or all of it |
| `Shift+G` | The level without fog, or with it |
| `Enter` | Close the outline |

## Read next

- [Level](level.md): things on the ground
- [Water](water.md): lakes and streams
- [Material](material.md): shine
- [Playing and trying](playing.md): see it
