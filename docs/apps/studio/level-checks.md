# Level checks

Status: Partly built. The pages draw the evidence the runner records. The check files can omit trigger positions, pictures and retail physics measurements.
Code: `crates/apps/studio/src/app/play_check.rs` (runner and reports), `crates/apps/studio/src/ui/screens/level_checks/mod.rs` (pages).
Tests: `crates/apps/studio/src/headless/walks/level_checks.rs`.
Switch: none.

World > Playtest > Level checks opens a ledger of installed Halo, Halo 2 and
Halo 3 levels. The Halo 2 disc and the imported tag store supply the level
names. Saved reports stay available when their source is away.

## Pages

| Page | Evidence and actions |
|---|---|
| Levels | Rows show the last result, the check groups and what broke or mended. Pick a game and level group, then run one level, the selection, what failed or the whole group. While a run is active, Stop keeps the results it has written. |
| Fault | Select a check to frame its recorded place in the level picture. Read its expectation, observation and any saved pictures. Open in the level stands the World's camera a few metres off the place, looking down at it. It picks the placed thing the check was about, or the one that stands there, and marks the place with the check's words until something else is picked. The game is not started. Try it here starts the game at the recorded place. |
| Physics | Pick a player or vehicle trial. Compare recorded Halo 1 physics with the same trial under Halo 2 or Halo 3 physics. The mover field identifies which physics produced a measurement. The speed and height plots use recorded ticks and show single samples as dots. |
| Campaign | Inspect reached triggers, stopping places, script waits, crashes and cutscenes that the report contains. Show the route frames the reported places from above. Pick a cutscene to view the pictures saved with its result. |

What is wrong with a level goes on to more lines in its column, and the row
grows with it. Shift-click adds a row to the selection. Return on a level row opens its
saved report. The plots accept drag and Left or Right to inspect ticks.

Mark as known saves a local mark beside the report. Undo and Redo on Level
checks apply to that mark.

## Reports and pictures

`play_check.start` starts the same private runner as
[`h2 play-check`](../cli/play-check.md). `report.json` describes the active
run. The level files retain the last reported observation for each check.
A run of one group leaves the other groups in place.

A missing check reads **Not checked** in the table and **Not checked yet** on its page. A physics measurement in the
Halo 1 column comes from the requested Halo 1 movement path. The page
shows missing mover evidence separately.

The ledger reports playability from enough recorded checks. Match and
campaign completion require their own recorded verdicts. The camera
frames report positions through the existing level view.

Pictures referenced by a check are read from within the report folder.
Without a saved picture, a recorded position can still open in the real
level. A manual retry starts a fresh game at the recorded position.

## Agent API

| Method | What it does |
|---|---|
| `shell.open` with `{"page":"level-checks"}` | Opens the ledger. |
| `play_check.show` | Shows `levels`, `fault`, `physics` or `campaign`. A named game, level and check select a saved result. |
| `play_check.start`, `play_check.state`, `play_check.stop` | Start, read and stop the runner. `levels` takes several qualified names. Campaign runs take a difficulty. |
| `play_check.open`, `play_check.visit` | Open a saved fault or trial in World. `play:true` starts the game on the level. |
| `play_check.picture` | Shows a recorded picture by index. A null index returns to the level view. |
| `play_check.scrub` | Moves to a tick relative to the start of the selected physics trial. The optional `compare` selects Halo 2 or Halo 3 physics. |
| `play_check.route` | Frames the selected campaign's reported places from above. |
| `play_check.known` | Mark or clear a known fault, with a step on the editor's undo stack. |

`tour.play_checks {"on":true}` in `h2studio --serve --isolated` supplies
private stand-in reports. The isolated controls exercise report navigation,
selection, start, stop and known marks without a game process.
