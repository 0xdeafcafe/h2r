# What the running game says is wrong

Status: Partly built. The lines, the Problems rows and the scripts' lines are there. What the game does not say is listed under [What the game leaves out](#what-the-game-leaves-out).
Code: `crates/apps/studio/src/app/game_says.rs`, `crates/apps/studio/src/ui/screens/world/said.rs`, `crates/apps/studio/src/ui/kit/said.rs`, `crates/apps/studio/src/ui/problems.rs`, `crates/apps/studio/src/ui/screens/script/mod.rs` (`stopped`).
Tests: in those modules, `crates/apps/studio/src/app/problems_tests.rs`, `crates/apps/studio/src/app/world_show.rs`.
Switch: none.

While a game runs the level that is open, ick writes what the game says is
wrong with it over the level's picture, lists it in Problems, and marks the
line where a script stopped. The words are
[game-errors](../../tools/game-errors/game-errors.md)'.

## Reading the game

A thread of its own (`follow`) asks the paired game for `session.status`,
`log.read` from the last line read, and `hs.faults` from the last stop read,
once a second with a two second limit. The drawing thread only takes the
answers. It never keeps a game awake: it ends with the pairing and while the
session is paused, and tries again five seconds after a failure.

| The game | What ick keeps |
|---|---|
| begins the same level again | what the log said, as the game says most things once; not the scripts that stopped |
| opens another level | what was said since its load began |
| is another game | nothing |
| stops | everything, until the next run |

Nothing shows unless the game's level is the one that is open.

A tag id is looked up in the open level's tags: its name, every placement of
it, and its place when there is one alone. An id the level has no tag for
stays a number.

## Over the level

The lines stand at the foot of the picture above its caption, the newest at
the bottom, no more than two fifths of its height and never more than seven.
Each is as wide as its words, so the picture beside it takes a press.

| Do | It |
|---|---|
| Point at a line | keeps it, and joins it to the one thing it is about |
| Press it | selects what is placed, opens the script at the line, or opens the tag |
| Return on it | opens the tag of what is placed |

**Game text** at the bar's right end has Off, Errors and Everything, while a
game runs the level and the bar has room. **Show > Game text** always has it,
and **View > Game text** (Alt+T) turns it off and on. Errors leaves out what
the program itself lacks. The choice is kept in
`<data>/studio/world-show.json`.

## In Problems and the scripts

The rows have the source `game`, **Running game**, with the columns Times and
First seen. First seen is the level's clock when ick first read the line,
blank when the game gives no tick rate. What the program lacks is a note, so
it does not raise the count on the tab. `problems.list {"source":"game"}`
answers the same rows ([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

On the Scripts page the words a script stopped at have the mark of a mistake,
with why. The game counts atoms in the text it runs, so the place is moved to
the text as it is typed, and there is no mark once those words were typed over.

## What the game leaves out

These are not shown, because no line of the game's says them with the thing
they are about:

| Not known | Who would say it |
|---|---|
| Who in a squad had nowhere to stand, and that nobody was placed | `actor_place` in `crates/engine/sim-ai/src/spawn.rs` |
| Which object was not made, and that the object table is full | `crates/engine/sim-objects/src/object_new/mod.rs` |
| Which marker, function input, engine sound or animation an object lacks | `crates/engine/sim-bridge/src/sim_post_pose.rs` |
| An object moved out of the world | `crates/engine/sim-objects/src/transforms.rs` |
| Where a pool was full | `note` in `crates/engine/sim-effects/src/drops.rs` |
| When a script stopped, and the value it was given | `hs::vm::Fault` |
| Which of several placements a line is about, and repeats | `log_once` in `logging` |
