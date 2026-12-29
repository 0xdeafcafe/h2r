# Globals and Limits

Status: Partly built. The Values page, the Limits pane and their agent API are written; no game has been measured against the worked out numbers.
Code: `crates/tools/game-values/src/` (the pure parts), `crates/apps/studio/src/app/globals.rs`, `crates/apps/studio/src/app/limits.rs`, `crates/apps/studio/src/ui/screens/tag/values/`, `crates/apps/studio/src/ui/shell/window_panes/limits.rs`. Tests: in those files, and `crates/apps/studio/src/headless/walks/assets/globals.rs`.
Switch: none. Desktop only: the browser shows the globals as their fields.

A globals tag opens on **Values**: what each number does, in plain words and
in areas. **All fields** and **Bytes** beside it are the raw forms. The
**Limits** pane, beside Problems, says how near the open level is to what the
original Xbox and this game hold.

## Areas

`game_values::areas::PARTS` has the tree at the left. A test looks every path
up in the tag definitions.

| Part of an area | What it is |
|---|---|
| Group | rows under one heading, all in one tag; a folded one holds values that never differ from level to level |
| List | the same rows for each element, picked at the left of the page |
| Difficulty | `difficulty::GROUPS`: one row for the four fields of a value, times or a percentage |
| Armour | what each kind of armour takes of each kind of damage |

Not all of it is in the globals. A group names the tag that holds it (`Home`),
its heading says so, and an edit is of that tag.

| Home | Tag | Holds |
|---|---|---|
| `Globals` | `matg` | running, crouching, falling, difficulty, materials |
| `Multiplayer` | the `mulg` the globals name | what a multiplayer game adds |
| `Biped` | the body a player spawns as: the campaign's Chief or Arbiter, or on a multiplayer level its Chief and its Elite. The first is shown and a change goes into each | the jump |
| `Model` | that body's model, each one's on a multiplayer level | shield and health |
| `Fall` | the damage the globals name for a fall | how much a fall does |

## The page

| Part | Does |
|---|---|
| A row | Drag, type or step the number. Esc puts a drag back. |
| `disc 2.25`, `was 2.25` | What a changed value was. Press it to put the value back. |
| Gold | The value is this level's own. An edit starts as **Only this level**; the head's scope switches to every level ([one level](editor-tags.md#everywhere-or-one-level)). |
| What it comes to | The jump, the fall and the shield drawn from the values, or a bar per difficulty for the row picked |
| Find a value | Every row with the words, whichever area it is in |

Every edit is one undo step and shows in Changes. Names out of the map's own
list (a material's parent and armour) are shown here and changed in All fields.

### Falls

The globals hold a fall as distances and as landing speeds. The game reads the
speeds (`crates/engine/sim-objects/src/biped/post/probe.rs`), so the page edits
the speed, and `motion::fall_edit` writes the drop that reaches it in the same
step. `motion::drop_of` is `speed² / (2 × 4.171)`. On the disc's speeds that
is 4.6, 7.7 and 10.8 units, where the file's distances say 6, 10 and 14.

### Measure it in a game

`probe.move` ([agent API](../../extensions/agent/agent-api.md)) returns a row per tick, with
position, velocity, health and shield. Use a level of your own, on flat ground, with no network game.

| Worked out | Call | Read |
|---|---|---|
| Jump, 1.14 units | `probe.move {"player":0,"ticks":120,"steps":[{"buttons":["a"],"ticks":1}]}` | the greatest `position[2]` less `initial.position[2]` |
| Fall, 4.6, 7.7 and 10.8 units | `sim.state.set {"player":0,"pos":[x,y,z+D],"exact":true,"health":1,"shield":1}`, then `probe.move {"player":0,"ticks":200,"steps":[{"ticks":1}]}` | D just under 4.6 leaves shield and health whole and just over it does not; harm stops growing at 7.7; 10.8 kills. The last row with `airborne` true has the landing `velocity[2]`: 6.205, 8.011 and 9.479 downwards |

`x, y, z` is `initial.position` of the jump. `D` is the height above it.

## Limits

`game_values::limits` is the one list: what, the original Xbox, this game, how
it is counted, what one too many does, and the source line. Properties, Place,
Problems, an Xbox export (`crates/tools/workspace/src/xbox.rs`) and the pane
read it. The numbers are the engine's own constants, and what a running game
fills is read from [the table its pools are made from](../../engine/pool-sizes/pool-sizes.md),
so no number is written twice.

| Where | Shows |
|---|---|
| Limits pane | every limit, fullest first, with the Xbox column and this game's |
| What uses it | what uses the row that is picked; pressing a row picks those things in the level, **Pick the last N** picks the ones too many |
| Problems | one line for all that is over |
| World and the status bar | the fullest, from nine in ten |
| Place | a bar for what is in hand, and how many more fit |

**While it plays** is read only when asked. **Play and measure** starts the
game, or takes the one ick started, and reads `sim.pools`, `world.pools` and,
for the sounds, `audio.voices`. Before that the rows say what each keeps, and
"as the original" for one that is not raised. After it, this game's column is
the running game's own answer, so a game started with `H2_POOLS=original` shows
the original's sizes. The game keeps no mark of the most marks on walls or
sounds it had at once: those two rows have the count of that moment.

## Agent API

`crates/apps/studio/src/api/globals.rs`; params and results are in
[the tag methods](agent-api/agent-api-methods-tags.md).

| Method | Does |
|---|---|
| `globals.areas`, `globals.read` | the areas, and an area's values with what they were |
| `globals.set`, `globals.back` | set a value or put it back, one undo step |
| `limits.list`, `limits.pick`, `limits.measure` | the pane's rows, its picks, and Play and measure's reading of a running game |

## Not verified

- The jump and the three drops in a running game.
- What reads the globals' fall distances: nothing in this repository does.
