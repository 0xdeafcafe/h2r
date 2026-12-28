# Game types

Status: Built. In a browser it has all three lenses, without the game
([In a browser](#in-a-browser)).
Code: `crates/apps/studio/src/ui/screens/game_type/mod.rs` (`GameType`), `crates/apps/studio/src/ui/kit/code.rs` (the drawn text), `crates/apps/studio/src/app/rules_edit.rs` (`RulesEditor`), `crates/apps/studio/src/app/rules_edit/form.rs`, `crates/apps/studio/src/app/rules_edit/cases.rs`, `crates/apps/studio/src/app/rules_edit/said.rs`, `crates/apps/studio/src/api/game_type_script.rs` and `crates/apps/studio/src/api/game_type_steps.rs` (its calls).
Switch: none.

```text
 [Match|Script|Map setup] [Text|Events] on kill Edited  |> |> |> |>      Restart match  Find Split ...
+-------------+-------------------------------------+--------------------+
| Outline     |  7  on kill(victim, killer) {       | Help Running Level |
|  Events     |  8      if killer != none {         |  Properties ...    |
|   on kill   |  9          score(killer, kill_p    |                    |
|  Options    |                +-----------------+  | score(player, n)   |
|  Functions  |                | kill_points int |  | Gives points to a  |
|             |                +-----------------+  | player             |
|             +-------------------------------------+                    |
|             | Updated in place     Update  Auto v | v Named on       3 |
+-------------+-------------------------------------+--------------------+
 Step 3 of 4   1 gap to fill   Ln 9, Col 24   Last restart 14:02, a new option   Saves to rules/slayer.rules
```

A game type is one `.rules` file. It opens here from **Game > Game types**, from
a package and from **Open**. **Match** and **Script** share the open file and Save. The API and saved
workspaces call them `presets` and `rules`.

Match puts the preset list and
test levels on the left, options on the right, and the level and starting
light between them. Preset rows show the game type's icon, the name and
the description. With no preset, Options shows the game type's own values
and offers **New preset**. The test level list starts with **Find a level** and
its rows show a 64 × 36 point picture when available.

**Flags** toggles the match markers. **View** frames the level or an objective.
Capture the Flag opens close behind a team's flag stand, looking across the
level to the other team's flag. The base chip jumps to the other stand and the
camera chip switches between perspective and overhead.

The desktop clock shows the same area at midnight, dawn, noon and dusk, with
midnight at both ends. Drag the clock or use Left and Right when focused to set
the whole starting hour. The starting hour uses Evolve light in the preview.
**Map setup** keeps the level's
own settings separate ([game-setup.md](../game-setup.md#game-type-page)).
With a level open, it is off for a game type that needs nothing of the map.

## The bar

| Tool | Does | Off when |
|---|---|---|
| Text, Events | The script alone, or the handler the cursor is in as [steps](#events) over it | |
| The handler's name | A list with a search, of every name the script declares. **Edited** stands beside it while the file is behind | |
| Carry on, Step over, into, out | Shown while a match has the script | Always: a handler runs whole in one tick, so nothing is held. The tooltip says so |
| Restart match | Starts the match again on the same level with the same options and players | No match has the script |
| Find | Finds and replaces in the script | |
| Split | Shows another place of the script beside this one. Both are the same text | |
| … > New game type | A dialog: the blank script, the built-in game types and the examples, with the text of the picked one beside them | |
| … > Open script, Export | Opens a `.rules` file. Writes the script as a file, or a game variant of it | The variant: the script does not build |
| … > Builds, or its problems | Shows **Check** | |
| … > Run scenarios | Plays them all and shows **Scenarios** | No matches to test |
| … > Format | Lays the script out the standard way. One that does not parse stays as it is, and it says why | |
| … > Rename | Asks for the new name over the text, then changes every use | |
| … > Back | Returns to where the last jump left | Nothing was jumped from |
| … > Auto, In place, Restart | How a changed script goes in ([below](#in-the-game)) | |
| … > An editor | VS Code, Zed or your own editor, and whether changes here go to its file | In a browser |

New and Open over a script with unsaved changes ask Save, Discard or Cancel.
Save, Undo and Play are the window's own.

## The script

The source uses 12-point monospace text on an 18-point line pitch, with 48 points for line numbers and 24 for diagnostics. **Outline** searches declarations on the left. Left folds a span into
one row and Right expands it. The gutter arrows use the same folds.

Visible lines keep their original numbers and remain editable. A jump to
a hidden line reveals it.

**Options** writes script defaults, independently of the preset picked
in Match. **Map labels** in Options shows the current level's menu picture
when available and counts matching flags for recognised labels. These
counts do not establish whether an entire game type can run.
**Host requirements** lists the capabilities the script asks for and
whether a host can grant each one.

| Where | Shows or does |
|---|---|
| Typing a name or a `.` | The list of what can go there, the likeliest first, with the picked one's documentation under it. In a string that wants a tag, the paths of the open map's |
| Under the pointer | What a name is and does. On an underlined part, the problem first |
| Beside a line | Its number and, in a separate gutter, the severity of its worst problem |
| After a line, faint | The names of a call's arguments, a setting read out, what a handler costs |
| After the `rules` line | **Check** shows that pane, **Run in game** reloads |
| **F12** or **Cmd** and a click on a name | Goes to the declaration or opens the named thing in the level |
| **Cmd+.** | Offers quick fixes, including a replacement for a misspelled level name |
| The list at the left | The script's handlers, functions, options, map labels, variables, and its HUD and waypoints, each with its line |
| Every use of the name at the cursor | Marked, while the text has the keyboard |
| **Cmd+F**, **Cmd+H** | Find or replace within the script |
| **Cmd+Z**, **Shift+Cmd+Z** | Undo or redo a source edit while the text has the keyboard |

The language is `rules::ide`, shared with VS Code and Zed through
`h2 rules lsp`. Studio adds names from the open level, including unsaved edits.
Matching names that fit the parameter come first. The icons below the list
filter by kind, and Return inserts the selected name.

Two bands come over the text when there is something to answer. One asks for a
new name. The other shows when the file changed on disk and the script has
unsaved changes: **Keep mine** or **Take the file's**.

## Events

**Events** shows the handler or the function the cursor is in as steps, with
the same text under them. A step is a reading of its lines by
[rules-steps](../../../tools/rules-steps/rules-steps.md), and a change to it is
an edit of that text and one step of its undo. The cards, the lists and the keys
are the kit's ([Steps](../component-kit.md#steps)), as on a level's scripts.
Code: `crates/apps/studio/src/ui/screens/game_type/events.rs`.

| Part | Does |
|---|---|
| When, If, Else, For each, Set, Do | What starts it, what it asks, what it goes over, what it changes and what it does |
| A name in a step | Picks another, from what the language offers at that place in the text |
| A number, a time, words | Typed. A time is seconds, or ticks with a `t` |
| A sum or a call inside a step | Goes to it in the text |
| **Do**, **Ask** | Adds a step under the one in hand, with its gaps marked |
| Something dragged from **Level** | Fills the place it is dropped on. A label the script declares goes in by the script's name for it |
| A line at a card's foot | What the step last did, while the match has this text |

The status bar counts the steps and the gaps to fill. A script with a gap does
not build, so it is not sent to a match. A function that is one expression says
it has no steps.

## Help and Properties

Both follow the cursor.
Code: `crates/apps/studio/src/ui/screens/game_type/side.rs`.

| Pane | Has |
|---|---|
| Help | The thing of the level with its picture and **Show in level**, the call the cursor is in, what the name is and does, where it is declared, and every line that names it |
| Level | What the open level has to name. With no level open, the names of the one the running match is on, read from its files |
| Properties | The declaration the cursor is in: what it is, its lines and the most it costs. Under it the whole script: name, version, what a tick costs, size and file |

## Options

**Script defaults** has a row for each `option` line. The selected option
shows its description, numeric range where applicable and a link to its
declaration. The first option appears until a selection is made.

| Declared as | Is |
|---|---|
| `int` | A slider between its ends that also takes a typed number. One with more than 100 values between them is a number field |
| `time` | The same, in seconds |
| `bool` | A switch |
| An `enum` of the script | A list of its names |

**Time of day** has a row for each of three lines of the script's `settings`.
Each one's first value is the map's own, which takes the line out.

| Row | Line | Takes |
|---|---|---|
| Hour | `time_of_day` | As the Map, or an hour |
| Sun moves | `day_night` | On, off |
| A day lasts | `day_length` | As the Map, or minutes. Off until the sun moves |

They are seen in a match whose Lighting is Evolve.

A change rewrites that one value of the text, so the script, its comments and
its layout stay. A drag is one step of Undo. A changed row has the mark of a
change and what the saved file has, which a press puts back. The mark drags to
another option, which takes the value when it can.

A press on an option name goes to its line. **History** lists the steps made through these controls and offers
Undo and Redo for them. The text editor handles its own typing history.

## Check

| Band | Says |
|---|---|
| Its name | Whether it builds, verifies and fits the budget |
| What a tick costs | The worst tick against the budget, and each handler's part. A press goes to the handler |
| What it holds | Its size and its variables against their limits |
| What a variant starts with | The settings and the Quick Options it names |

**Copy its SHA-256** copies the name a host knows the build by.

## Script problems

A row each, errors first: what, where and in which handler. A press goes to
it. The last column puts it right when the language knows how, and the row's
menu has every fix there is.

## Scenarios

A scenario is a match in a file: who plays, what happens at which tick, and
what must come of it
([`expect`](../../../formats/rules/rules-engine-security.md#security-and-usability)). The pane
lists `scenarios/<script>_<name>.json` beside the script's file, and a built-in
game type's own. With no matches the pane offers **Save script** for
an unsaved file, **Show problems** if the saved script fails to build,
or **Keep a match** to make its first test.

| Part | Does |
|---|---|
| Run them all | Plays each on the fake game. No disc and no running game is needed |
| Keep a match | Asks a name and a seed, plays a minute of a match between invented players, and keeps it as a scenario that expects what it came to |
| A row | Passed, failed and how many missed, did not run, or not run yet. A press shows what it printed, two presses run it. Under the pointer it has its own run button |
| A miss, under its row | What came out and what should have. A press goes to the line of the script it came from |
| What it printed | Every tick's calls, as `h2 rules run` prints them, beside the list where there is room. Lines are picked and copied |

The event strip depicts the simulated calls in trace order. A known
source location links back to the script. The pictures describe the
simulation, not a recording of play.

When a single wrong score is resolved by a unique points option, the
editor marks the award's line and underlines the incorrect number. The
diagnostic band beneath the line shows the exact replacement.
**Use option** (Option+Return) checks the source, scenario, type and
binding again and reruns the scenario. It changes one award in one undo
step only if the corrected replay passes. Changes to the source clear
the suggestion.

A run of an older text says "before the last change". The tab says how many
failed.

## In the game

The pane **Running** is at the right, beside the script.
Code: `crates/apps/studio/src/ui/screens/game_type/game.rs`, `crates/apps/studio/src/app/rules_edit/live.rs`.

| Part | Does |
|---|---|
| The strip under the text | How the script stands with the match, the button that puts it in, and when it goes in by itself. It says why the button is off |
| Run it in a match | Starts ick's own game on the open level with the script in it and seven Normal bots, or the bots picked in Play. With a game paired it is **Update the game**, and sends the script |
| On save, As I type | A save sends it, or what is typed goes in after a pause of 0.7 seconds, once it builds, and nothing is saved |
| How, in the bar's … menu | **Auto** keeps the match going when the script's variables and options are the same, and starts it again when they are not. **In place** never restarts, **Restart** always does |
| Match, Map labels, over the picture | The match with its score and options, or the labelled things of the level as the match sees them |
| Restart match, on the page's bar | Starts the match again on the same level with the same options and players, with the script as it is here |
| The picture | ick's own game, as it plays. A press goes there to play |
| The score | A row a team with who plays in it, or a row a player in a game without teams |
| What ran last | The last thing each handler did in the match and how long ago. A press goes to the line that did it |
| The first row | **Updated in place** and what changed, **The match started again** and why, or why the game refused |
| Options | The script's options. One that is moved changes the match at once and restarts nothing, and takes nothing else that was typed along |

A script that does not build is never sent, and the match goes on with what it
has. In place keeps the scores, the players and every variable. A restart plays
the same level, players and settings again from the same options block.

The status bar says **Match running** while the match has this script, and
**Last restart 14:02** with why once it was started again. A press there shows
the pane.

The picture is the game's own frame, so it shows what the player there sees. The
agent API of a live match has no call that points its view at an object
(`theater.camera` is a saved film's), so there is no **Follows the flag** here.

### What each line did

Code: `crates/apps/studio/src/app/rules_edit/watch.rs`.

While the match has the very text that is open, the text says what the match
does with it. The game is asked twice a second (`rules.watch`) and keeps what
happened in between.

| Where | Says |
|---|---|
| A bar beside a line | It ran in the last ten seconds. A line that did something in the game is also washed green, with a play mark |
| The end of a `let` line | The value it last had, in the script's words: `Blue`, `true`, `3` |
| The end of a `for each` line | How many it went through |
| Beside a line that did something | "Ran 3 s ago. Blue got 3." |

A match on an older build of the game has no `rules.watch`. The line each
handler left off at is then lit, from `rules.state`'s `ran`.

| Row | Says |
|---|---|
| What the game says | Which script runs and its version, whether it is the text open here, what stopped it, what its last tick cost, the calls it has yet to make |
| The map lacks what the script needs | Each label or tag the start gate missed |
| Calls the game refused | The newest first, with the tick |

The game is asked once a second while the pane is in view (`rules.state`).

## States

| State | Shows |
|---|---|
| The script does not compile | Options says why, with **Go to the problem**. Its rows are back when it does |
| No options | How to write one |
| Nothing is wrong | "Nothing is wrong with the script" |
| No scenarios | "No scenarios try this script yet", with **Keep a match**. A script with no file is asked to be saved first |
| No game | "No game plays it yet", with **Run it in a match**, or why it cannot |
| A game that does not answer | Its reason, under the last reload |
| Not saved | A dot on the tab. The status bar says where Save writes, and that a script from elsewhere is saved as a copy |

## Keyboard

The panes are on ⌥ and a number, as on every screen.

| Key | Does |
|---|---|
| ⌘S | Saves, and updates the match when that is on |
| ⌘Return | Updates the match, or starts one |
| ⇧⌘O | Finds a name. Up, Down and Return pick one |
| F8, ⇧F8 | The next problem, the one before |
| F9 | Runs the scenarios |
| ⌃Space | What can go here |
| ⌘. | The fixes at the cursor |
| Up, Down, Return, Tab | Picks from the list and puts it in |
| F2 | Renames |
| F12 | Goes to where the name is declared |
| ⇧⌥F | Formats |
| Escape | Closes the list, then leaves the text. It never takes typing away |

F8 and F9 work from the panes too.

## Calls

Every action has a call on the same script
([the methods](../agent-api/agent-api-methods-scripts.md)).

| Of the screen | Call |
|---|---|
| New, Open, Save, Format | `rules.open`, `rules.save`, `rules.format` |
| The text | `rules.get {text: true}`, `rules.set` |
| The list, the hover, the fixes | `rules.at`, `rules.fix` |
| Events | `rules.steps`, `rules.step` |
| Rename | `rules.rename` |
| Options, Time of day | `rules.options`, `rules.option.set`, `rules.setting.set` |
| Check, Script problems | `rules.get` |
| Scenarios | `rules.scenarios`, `rules.scenarios.run`, `rules.scenarios.keep` |
| Update the game | `rules.reload` |
| On save, As I type, the lines that ran | `rules.live` |
| What the game says | `rules.get`'s `reload` and `game` |
| Open in | `rules.external` |
| The lenses | `game_type.lens` |

## In a browser

The browser's Studio has this screen over the same `RulesEditor`, whose files
go through `hostfs`.

| Part | In a browser |
|---|---|
| The script, its list at the caret, Options, Check, Script problems, Scenarios | the same |
| Save | `rules/<name>.rules` in Unsorted, which the page keeps. A new script never takes the place of one of its name |
| Source | a `.rules` file of the visitor's own, or one of the scripts the page keeps |
| Export | downloads |
| Open in | off: a page starts no program |
| Run it in a match, **Run in game** over the text, In the game | not there: no game is on the line (`ui/screens/game_type/game_browser.rs`). The key that reloads the script says so |
| Presets | the same forms. **Import** takes a `.h2variant` from the page's picker or a drop, **Export** downloads one, and **Play it** is off. A preset of a script based on the game's own menus shows the names Studio knows without the disc's main menu, and the pane says so (`preset_sources` in `crates/apps/studio/src/app/game_setup/presets.rs`) |
| Map setup | the same editors of Firefight and Siege, in this lens and beside the level. Save writes the open map's variant in the package saves go to ([game-setup.md](../game-setup.md#in-a-browser)). **Test my waves** is off; **Walk phases** runs in the page |

## Not here

A level's own scripts are the Script screen's
([rich-editors.md](../rich-editors.md#scripts)). The trial of a web editor for
the text (`rules-web`) is [rules-editor.md](../rules-editor.md)'s.
