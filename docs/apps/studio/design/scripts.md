# Scripts

The source uses 12-point monospace text on an 18-point line pitch. Line numbers take 48 points and diagnostic marks take 24.

Status: Built, in `h2studio` and in the browser ("In the browser").
Code: `crates/apps/studio/src/ui/screens/script/mod.rs` (`Scripts`), `crates/apps/studio/src/ui/screens/script/text.rs` (the text), `crates/apps/studio/src/ui/kit/code.rs` (how it is drawn), `crates/apps/studio/src/app/scripts/nav.rs` (search, links, drafts), `crates/apps/studio/src/app/scripts.rs` (`ScriptAction`), `crates/apps/studio/src/app/script_edit.rs` (the compiler), `crates/apps/studio/src/app/external/text.rs` (every script as one text), `crates/apps/studio/src/app/browser/scripts.rs` (the browser's files).
Switch: none.

```text
 Check   Revert   Insert…   Open in…  |  [Folder] At level start > main   [Put in test] [Compile into level]
+-------------------+  +------------------------------------------+  +-------------------------------+
| [ Search        ] |  |  1  (script startup void main            |  | In the game | Properties      |
| v Globals       1 |  |  2    (begin                             |  | [] main                       |
|     count   short |  |  3      (helper)                         |  | Runs once, when the level     |
| v Scripts       2 |  |  4      (sleep_until                     |  | starts                        |
|   | helper static |  |  5        (volume_test_objects zone      |  | v Script                      |
|     main  startup |  |                    +------------------+  |  |  Kind              startup    |
|                   |  |                    | zone      volume |  |  |  Nodes                  15    |
|                   |  |                    +------------------+  |  | v Refers to                 3 |
|                   |  |                                          |  |  [] helper           script   |
|                   |  |                                          |  | v Used by                   0 |
| 1 to save         |  |                                          |  |                               |
+-------------------+  +------------------------------------------+  +-------------------------------+
| Calls | Problems 1 | Expression | Recordings 3 | Working copy                                              |
|  ! It goes nowhere: no object is named "door"                       | 12:9                          |
+----------------------------------------------------------------------------------------------------+
 (sleep_until <boolean>)                          Ln 4, Col 9   1 problem   Not in the level yet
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

The suggestion list starts with names that fit the parameter. Other matches
from the level have their own heading. The icons along the bottom filter the
list by kind, and Return inserts the selected name. Renaming a squad or
trigger volume in the Level outliner can also update references in both
script editors.

World Undo takes the placement rename and its script edits together.

When the level's own text of a script changes under changes made here, a band
over the text asks: **Keep mine** or **Take the level's**.

## The bar

The folder beside **Open in…** opens **Script commands**. The path beside
it names the current group and definition. Pick either part of the path
to clear the search and show the definition in the list. **Compile into
level** appears when the text changes. **Checked** means the compiler
accepted this version of the text.

| Tool | Does | Off when |
|---|---|---|
| Script commands > Add script… | Asks a name and what starts it, and compiles one with nothing in it into the level | The scripts do not read. **Create** also needs a name that is free, and **Edit > Allow growing full blocks** |
| Script commands > Back | Shows the one before | It is the first |
| Check | Asks the compiler, and changes nothing. The answer comes up in Problems | Nothing is shown |
| Revert | Lets the changes go | There are none |
| Insert | Finds a script, a global, a function or a name of the level and puts it in at the cursor, a call with its first argument selected | Nothing is shown |
| Script commands > Ask AI… | Sends the script and what to change to the assistant ([assistant.md](../assistant.md#ask-ai)) | Nothing is shown |
| Open in | Writes every script to a working copy and opens it in VS Code or Zed | The scripts do not read |
| Put in test | Saves, and loads the level again in the running test | No test of this level runs |
| Compile into level | Compiles it into the open level as one step of **Undo**, which on this page takes back what was compiled last. Saving the level writes the file | There are no changes |

## The panes

| Pane | Has |
|---|---|
| Properties | What it is and when it runs, the source and its draft status, the nodes it takes, the number of free nodes, what it **refers to** (a name that goes nowhere has a warning that says why) and what it is **used by**. A press follows either |
| Functions | Every function of the game, by what it is for: what it takes and answers, and in its tooltip where its name comes from. A press puts it in at the cursor; **Up**, **Down** and **Return** do the same from the search. The last group, folded, is those with [no name](#the-names-of-the-functions) |
| Problems | The compiler's words about the text as it was checked; else the language's as it is typed, with names that go nowhere. A press goes to the place. A check that finds nothing says what saving takes |
| Calls | The selected definition between its callers and the scripts or globals it refers to. A name opens the definition. A line opens the expression in its caller. Use the arrows and Return, or drag the background to see more. Source links are disabled when a draft differs from the level. **Script commands > Back** returns to the previous selection. |
| In the game | The 180-point-high picture carries the level's name. **Scripts** shows sampled threads and **Watch** shows scalar globals. Pick a value to open the matching definition. **Add expression…** opens the Expression pane for a single evaluation. |
| Expression | An expression sent explicitly to the running game and its answer |
| Recordings | The level's recorded movements: which scripts play it, its length and each event. **Play it** moves the first player in the running game. It is there when the level has any |
| Working copy | What an outside editor changed, its problems, and **Save to the level**. It is there while a working copy of this level is open |

**In the game** reads `hs.threads` and `hs.globals` at tick boundaries while
the pane is visible. The second sample has its own tick if it differs.
**Hold values** (H) freezes the readings while the game continues.
Stale readings are marked. Changing the level or pairing clears them.

The selected definition and its references come first. Expand **Other
scripts** and **Other globals** to see the rest, or search across all
sampled names. Pick a column heading to sort scripts by name, state or
wake tick. Pick it again to reverse the sort, and a third time for slot order.

A thread's [signed wake tick](../../../formats/hs/hs_vm.md#threads)
distinguishes Finished (−1), Dormant (−2), Suspended (other negative
values), Ready (zero or due), and Sleeping (a future tick). A positive
wake with no sample tick reads Scheduled. Hover for the slot and raw
wake tick. A missing slot says nothing about completion.

The readings cannot locate a statement in a draft or tell
whether a particular condition passed. See `app/script_sample.rs`,
`ui/screens/script/running.rs` and `ui/screens/script/calls.rs`.

## While the level runs

The head of **In the game** puts the script shown into the running test of this
level, which is not loaded again
([script-swap.md](../../../formats/hs/script-swap.md)). Everything else in the
level goes on.
Code: `crates/apps/studio/src/app/script_swap.rs`, `crates/apps/studio/src/ui/screens/script/live.rs`.

| Part | Does |
|---|---|
| Update the game | Puts the text in as it is typed, and saves nothing |
| On save | **Compile into level** and **Save to the level** put it in as well |
| As I type | What is typed goes in after a pause of 0.7 seconds, once it compiles |
| If it is running | **Start again** runs the new text from its top. **Finish first** lets the old one end |
| The line under them | What became of each script, or why it did not go in. **Put in test** then loads the level again with it |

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
| Ask AI | Not there: the assistant is a program on the computer |
| Put in test, In the game, Expression, **Play it** in Recordings | Live readings, playback and evaluation require desktop Studio. The browser keeps the level picture, references and call map. |
| Working copy | Not there: a page cannot follow a file on the computer |
