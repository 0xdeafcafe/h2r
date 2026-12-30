# People and events

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/people.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Put enemies and allies in a campaign level, birds and herds in any, and say what happens when. Your disc is never written to.

**To open it:** **Level > People and events > Squad**; **Level > People and events > Creature**; **Level > People and events > Event**.

## What is where

- **Squads**: Under the picture: every squad, its team, its people and when they come
- **Squad**: At the right: who they are, what they carry, how good they are and what they are told to do
- **Areas by zone**: Where they fight from, with the places they stand
- **Flocks**: Birds, fish and herds, and the box each stays in
- **Events**: Every event of the level as a row
- **Event**: The picked one: when it happens, only if what, and what it does

## Things people do first

1. **Make a squad**: Take **Squad**, press **New squad** and press the ground. **Member** adds one more.
2. **Say who they are**: Pick the character, the weapon and the team in **Squad**. **Compare the four skills** shows how each fights.
3. **Tell them where to go**: Give the area they defend, and the one they fall back to.
4. **Look for faults**: Press **Check**. It finds a squad with no start and an order with no place.
5. **Make something happen**: Take **Event** and press **New event**. Pick when: a player enters an area, a squad is dead, or time is up. Then add what it does.
6. **Add birds**: Take **Creature** and press the ground. Drag the box they stay in, and say where they come from and go.

## Watch them

Start the level with **Play**, or with **Game > Control > Run a mission with no picture**. **In the game** in the list then says where each one is and what he is doing. **Try** on an event starts the match again with that event alone.

## What Cmd+S keeps

The squads, areas, orders and flocks, in your package. Events are kept in a game type script named after the level.

## What the game can't do

- Characters walk only where the level says they can. On land and floors you made, build that first.
- A character has to be in the level. **Place** brings one in from another level.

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

- [Scripts of a level](scripts.md): the level's own instructions
- [Game types](game-types.md): waves on a multiplayer level
- [Playing and trying](playing.md): see them in the game
