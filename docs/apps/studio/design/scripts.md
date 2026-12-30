# Scripts

The source uses 12-point monospace text on an 18-point line pitch. Line numbers take 48 points and diagnostic marks take 24.

Status: Built, in `h2studio` and in the browser ("In the browser").
Code: `crates/apps/studio/src/ui/screens/script/mod.rs` (`Scripts`), `crates/apps/studio/src/ui/screens/script/text.rs` (the text), `crates/apps/studio/src/ui/screens/script/extras.rs` (what only the desk has), `crates/apps/studio/src/ui/kit/code.rs` (how it is drawn), `crates/apps/studio/src/app/scripts/nav.rs` (search, links, drafts), `crates/apps/studio/src/app/scripts.rs` (`ScriptAction`), `crates/apps/studio/src/app/script_edit.rs` (the compiler), `crates/apps/studio/src/app/external/text.rs` (every script as one text), `crates/apps/studio/src/app/browser/scripts.rs` (the browser's files).
Switch: none.

```text
 [Text|Events] | [main] Edited | Carry on  Step  Step in  Step out    ! 1 mistake | Run this script | find split ...
+-------------------+  +------------------------------------------+  +-------------------------------+
| [ Search        ] |  | [ e1_red ] < > 1 of 5  Aa  Whole name  x |  | Help | Running | Level | ...   |
| > Mission       4 |  |  1  (script startup void main          |:|  | +---------------------------+ |
| v Encounter 1  12 |  |  2    (begin                           |:|  | |  the thing's picture      | |
|     e1_main       |  |  3 o    (ai_place e1_red)              |:|  | +---------------------------+ |
|     e1_door Line 9|  |  4 >    (sleep_until                   |:|  | e1_red        4 Elites        |
|   > 8 static      |  |  5        (<= (ai_living_count e1_red) 2)|  | v ai_living_count             |
|     scripts       |  |              3 alive                   |:|  |   Who     A squad, or one in it |
| > Globals      31 |  |                                        |:|  | v Used on this level  31 times |
| 1 to save         |  | Swapped in place at tick 90   [Update the game] [On save|As I type]            |
+-------------------+  +------------------------------------------+  +-------------------------------+
| Problems 1 | Uses 5 | Calls | Expression | Recordings 3                                               |
|  ! It goes nowhere: no object is named "door"                       | 12:9                          |
+----------------------------------------------------------------------------------------------------+
 (sleep_until <boolean>)                   Ln 4, Col 9   1 mistake   Not in the level yet   Tick 1,204
```

A level's scripts and globals, read out of the level by the game's own
executable. **Level > Scripts** opens them in a tab of the level's. Comments,
layout and the source's file names are not in a level, so none are shown. What
the data is and how it is read, compiled and linked is in
[rich-editors.md](../rich-editors.md#scripts).

## The list

| Part | Does |
|---|---|
| Search | Names first, then lines of the text, each hit with the line that has it. **Up**, **Down** and **Return** move through them |
| Group by > Purpose | Groups name prefixes by mission, encounter, cinematic, objective, dialogue and music. Other scripts fall back to kind. Left folds a group and Right expands it. |
| Group by > Kind | Groups by when each script runs. Globals have their own group. A press shows the definition. |
| 8 static scripts | The static scripts of a group, once it has three. The row lists and folds them |
| Line 9, with an icon | What a script of the running level is doing: on that line, or held there |
| A mark on a row | It has changes that are not in the level |
| Not in the level | Changes to something this version of the level does not have. A press copies the text, the bin lets it go |

## The text

It is typed in where it stands: there is no other mode to go into. What is typed
stays here, script by script, until it is saved to the level, and while other
scripts are shown. Each definition keeps its own source undo history.

| In the text | Does |
|---|---|
| A `(`, a name or **Ctrl+Space** | The list of what can stand there |
| The pointer over a name | What it is, what is wrong with it, and where a press with **Cmd** held goes |
| **F12** or **Cmd** and a press | Shows the script or global, selects the named thing in the level, or opens the tag |
| **Cmd+.** | Quick fixes at the cursor, including the nearest level name for a misspelling |
| **Cmd+Return** | Check |
| **Cmd+F**, **Cmd+H** | Find or replace within this definition |
| **Cmd+Z**, **Shift+Cmd+Z** | Undo or redo a source edit while the text has the keyboard |
| **Option+Shift+F** | Format the definition |
| A gutter arrow | Fold or expand the body while keeping the original line numbers |

| **F2** | Renames the script, global, squad or trigger volume under the cursor ("Renaming") |
| **F9**, or a press left of the line number | Sets a stop on the line, or takes it off |
| The folded overview at the right edge | The whole text, small. A press goes there |

A definition in a level with more than 60 has its group folded until it is
shown. A mistake says what is wrong on its own line, with the first fix as a
button.

The suggestion list starts with names that fit the parameter. Other matches
from the level have their own heading. The icons along the bottom filter the
list by kind, and Return inserts the selected name. Renaming a squad or
trigger volume in the Level outliner can also update references in both
script editors.

World Undo takes the placement rename and its script edits together.

When the level's own text of a script changes under changes made here, a band
over the text asks: **Keep mine** or **Take the level's**.

## Events

**Events** shows the script as steps, with the same text under them. A step is
a reading of its lines by [script-steps](../../../tools/script-steps/script-steps.md),
and a change to it is an edit of that text and one step of its undo.
Code: `crates/apps/studio/src/ui/screens/script/events.rs`, `crates/apps/studio/src/ui/kit/steps.rs`, `crates/apps/studio/src/ui/kit/step_card.rs`.

| Part | Does |
|---|---|
| When, Wait, Do, Then | What starts it, what it waits for, what it does and what it starts |
| A name or number in a step | Picks another from the level, in a list to search. A number is typed, a time in script ticks |
| A part in brackets of code | Goes to it in the text |
| 3 steps that load things early | Folds and opens the calls that read models ahead of time |
| **Do**, **Wait** | Adds a step under the one in hand, with its gaps marked |
| Something dragged from **Level** | Fills the part it is dropped on, or the first part of the step that takes it. Dropped on the row at the end it makes a step |
| **Up**, **Down**, **Delete** | Goes along the steps, and takes one out |

A script that does not read says so and has no steps. A global has none.

## Finding

The finder opens with **Cmd+F** or the tool on the bar, and looks through every
script and global as it is typed.
Code: `crates/apps/studio/src/ui/screens/script/find.rs`.

| Part | Does |
|---|---|
| **Return**, **Shift+Return**, the arrows | Goes to the next or the one before, in whichever script has it |
| Aa, Whole name | Matches capitals, and leaves out longer names and comments |
| Replace, Replace all | Changes the texts, not the level. Replace all is one step of undo over every script it changed (`App::scripts_replace`), taken back from any of them. When one of the texts changed after it, Undo says which |
| In | This level, or the script shown |

**Uses** lists every place the name under the cursor stands, with what the call
there does. While the finder is open it lists what was found. A press goes to it.

## Renaming

**F2** on a squad or a trigger volume opens a field over the name. It says how
many uses change, and **Rename** changes the level's thing and all of them as
one step of the level's undo (`App::rename_with_scripts`). A name another thing
has is refused with the reason. Other things are renamed on their own page.

On a script or a global it changes the name in the level's tables, every script
that uses it and every text being written, as one step of the scripts' undo
(`App::rename_definition`, `crates/apps/studio/src/app/script_many.rs`). What is
written in a draft stays, with the name changed in it. A comment is left as it
is.

A squad, an order or an AI trigger of the level can name a script to run or to
ask. They take the new name too, in the same step, which is then one of the
level's undo and is taken back or put again from either page
(`App::rename_script_in_level`). The field says how many: "Renames the script
and its 5 uses in 3 scripts, and changes 2 squads and 1 order in the level".
The agent API has it as `script.rename`.
Code: `crates/apps/studio/src/ui/screens/script/rename.rs`.

## Help

**Help** follows the cursor.
Code: `crates/apps/studio/src/ui/screens/script/help.rs`, `crates/apps/studio/src/ui/screens/parts/level_things.rs`.

| Part | Has |
|---|---|
| The picture | The squad's character, or where the thing is in the level, its name and what it is |
| Placed at, uses | Where a script places it, and how often it is named. Both are a press away |
| The call | What it does, what each value is and what it gives back. The words are there for the usual calls, and for the rest when a script listing is read |
| Used on this level | How many times, with one of them. **Go to it** shows it |
| Near it | Other calls of the same purpose |

## Things from the level

**Level** lists what a script can name: volumes, squads, flags, named objects and
sounds, near what this script names, only those it uses, or all. A press shows
its picture. A drag carries it into a step, and Return puts it in the step in
hand or at the cursor.
Code: `crates/apps/studio/src/ui/screens/parts/level_list.rs`.

## The bar

The name of the script shown goes to the list with its search ready.
**1 mistake** opens Problems; **Checked** means the compiler accepted this
version of the text. **Split** shows a second script beside this one, and the
half with the keyboard is the one the panes and the bar are about.
**Compile into level** is on the strip under the text while it has changes.
The other commands are in the menu at the end of the bar.

| Tool | Does | Off when |
|---|---|---|
| Run this script | Starts it from its top in the running level, as it is typed, and shows **Running** | A global or a script that only another starts (`static`, `stub`, `command_script`) is shown, or no test of this level runs |
| Add script… | Asks a name and what starts it, and compiles one with nothing in it into the level | The scripts do not read. **Create** also needs a name that is free, and **Edit > Allow growing full blocks** |
| Back | Shows the one before | It is the first |
| Check | Asks the compiler, and changes nothing. The answer comes up in Problems | Nothing is shown |
| Revert | Lets the changes go | There are none |
| Insert | Finds a script, a global, a function or a name of the level and puts it in at the cursor, a call with its first argument selected | Nothing is shown |
| Ask AI… | Sends the script and what to change to the assistant ([assistant.md](../assistant.md#ask-ai)) | Nothing is shown |
| Open in VS Code, Open in Zed | Writes every script to a working copy and opens it there | The scripts do not read |
| Put in test | Saves, and loads the level again in the running test | No test of this level runs |
| Compile into level | Compiles it into the open level as one step of **Undo**, which on this page takes back what was compiled last. Saving the level writes the file | There are no changes |

## The panes

| Pane | Has |
|---|---|
| Properties | What it is and when it runs, the source and its draft status, the nodes it takes, the number of free nodes, what it **refers to** (a name that goes nowhere has a warning that says why) and what it is **used by**. A press follows either |
| Functions | Every function of the game, by what it is for: what it takes and answers, and in its tooltip where its name comes from. A press puts it in at the cursor; **Up**, **Down** and **Return** do the same from the search. The last group, folded, is those with [no name](#the-names-of-the-functions) |
| Problems | The compiler's words about the text as it was checked; else the language's as it is typed, with names that go nowhere. A press goes to the place. A check that finds nothing says what saving takes |
| Calls | The selected definition between its callers and the scripts or globals it refers to. A name opens the definition. A line opens the expression in its caller. Use the arrows and Return, or drag the background to see more. Source links are disabled when a draft differs from the level. **Back** returns to the previous selection. |
| Running | The level's picture or the player's view, the scripts that run with what each waits for and its line, and the values watched ("While the level runs"). **Add expression…** opens the Expression pane for a single evaluation. |
| Expression | An expression sent explicitly to the running game and its answer |
| Recordings | The level's recorded movements: which scripts play it, its length and each event. **Play it** moves the first player in the running game. It is there when the level has any |
| Working copy | What an outside editor changed, its problems, and **Save to the level**. It is there while a working copy of this level is open |

**Running** has what `hs.threads` and `hs.globals` say at tick boundaries, which
the page reads while it is in front. The second sample has its own tick if it differs.
**Hold values** (H) freezes the readings while the game continues.
Stale readings are marked. Changing the level or pairing clears them.

A script held by a stop comes first. **Finished or not started** and **Other
globals** are folded. Pick a column heading to sort scripts by name, by what
they wait for or by line. Pick it again to reverse the sort, and a third time
for slot order.

A thread's [signed wake tick](../../../formats/hs/hs_vm.md#threads)
distinguishes Finished (−1), Not started (−2), Suspended (other negative
values), Running (zero or due) and Sleeping (a future tick). Hover for the
slot and raw wake tick. A missing slot says nothing about completion. See `app/script_sample.rs`,
`ui/screens/script/running.rs` and `ui/screens/script/calls.rs`.

## While the level runs

The strip under the text puts the script shown into the running test of this
level, which is not loaded again
([script-swap.md](../../../formats/hs/script-swap.md)). Everything else in the
level goes on.
Code: `crates/apps/studio/src/app/script_swap.rs`, `crates/apps/studio/src/app/script_debug.rs`, `crates/apps/studio/src/ui/screens/script/run.rs`, `crates/apps/studio/src/ui/screens/script/marks.rs`.

| Part | Does |
|---|---|
| Update the game | Puts the text in as it is typed, and saves nothing |
| On save | **Compile into level** and **Save to the level** put it in as well |
| As I type | What is typed goes in after a pause of 0.7 seconds, once it compiles |
| Let a running script finish first | In the menu. The old text ends before the new one runs. Otherwise the script starts again from its top |
| The words at the strip's left | What became of each script, or why it did not go in. **Put in test** then loads the level again with it |

The text shows what the game last said of its lines. A line has no mark when
the game says nothing of it, or when it was typed over since the game took the
script.

| On a line | Means |
|---|---|
| A green bar | It is behind the line the script is on |
| An amber line | The script waits on it, or is **Held here** |
| A red mark | A stop |
| Words at its end | What its calls last answered, such as `3 alive` |

A stop holds the game before the call that starts on its line, and the page
goes there. The game's own limits on stops are in
[agent-api-input.md](../../../extensions/agent/agent-api-input.md).

| Key | Does |
|---|---|
| **F5** | **Carry on**, to the next stop |
| **F10** | **Step**, to the next call of this script |
| **F11** | **Step in**, to the script this call runs |
| **Shift+F11** | **Step out**, to where this script was called |

**Watch** lists the globals this script uses and what is typed under them: a
global's name, or a call as a script has it. A call shows what it last came to
when a script made it. Nothing is run for the list, so one no script has made
reads **Not said yet**.

A text that does not compile is never sent. A level that is loaded again has
the scripts that were compiled into it, so what was only typed is not in it.

## The names of the functions

The game's executable lists its functions without names. A level's scripts name
the ones they call, and a multiplayer level calls next to none, so the names
come from several places, the surest first. **Names**, at the top of the pane,
says how many each gives.

| From | Read |
|---|---|
| This level's scripts | With the level |
| Every other level of the disc, and the Map Pack's | Once, in the background, when the first level with scripts opens (`app/scripts/names.rs`). Kept in Studio's cache under `studio/script-names`, by the disc and the pack |
| ick's own additions | Built in |
| Halo 1's list | A table checked against the executable |
| A script listing (`hs_doc.txt`) | When one is picked under **Names**, from the owner's copy, and never kept |
| The game's code | A table checked against the executable. A script may spell it another way |

Which names there are, how many, and how they are checked is in
[haloscript.md](../../../formats/hs/haloscript.md#where-a-name-comes-from).
A read that misses a level is used and not kept, so the next start tries again;
one that finds no disc says so, with **Read the maps again**.

## With nothing to show

| When | The page |
|---|---|
| The game's executable is not beside the level | Says what is missing and every place it looked, with **Look again** |
| The level has no scripts | Says so, with **New script** |
| Nothing has the words searched for | The list says so, with **Clear the search** |

## In the browser

The same page, over the visitor's disc: Tools > Scripts, or
**Find**. The page asks for the game's executable and the level's script
tables when it opens, and says it is reading until they are here
(`App::sync_scripts`).

| Part | In the browser |
|---|---|
| Compile into level | Compiles into the open level. File > Save into the package keeps the level with it, and until then closing the level warns |
| Open in | **Download them** gives every script and global as one `.hsc` file. **Bring a file back**, or a `.hsc` dropped on the window, compiles what the file changes or adds as one step of **Undo**. What it left out stays in the level, and a file of another level's scripts is refused |
| Names from the other levels, in Functions | Read when the list first shows, part of a level a frame, with how far it is under **Names** (`app/browser/script_names.rs`). Another tab or page in front holds the read. The names stay until another disc is opened, and are read anew at the next visit |
| A listing, in Functions | Picks a `.txt` listing, or takes one dropped on the window. It is there for this visit |
| Ask AI | Off, and its tooltip says that the assistant is a program on the computer |
| Text, the finder, Uses, **Split**, Rename, Help, the Level pane, Properties, Functions, Problems, Calls, Recordings | The same. The Level pane puts a name in at the cursor, and a squad has the level's picture in place of its own |
| **Text / Events**, **Run this script**, the four steps, stops, **Update the game** with **On save** and **As I type**, **Put in test**, Running, Expression, the tick in the status bar | Not there: a page cannot reach a running game, and Events is worked at the desk (`ui/screens/script/browser.rs` stands for `extras.rs`) |
| **Play it** in Recordings | Off, and its tooltip says that a page cannot reach a game |
| Working copy | Not there: a page cannot follow a file on the computer |
