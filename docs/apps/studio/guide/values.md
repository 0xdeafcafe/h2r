# Values of the game

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/values.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

How fast people run, how high they jump, how long a shield takes to come back. Change them in plain words, and see how full a level is. Your disc is never written to.

**To open it:** **Library > Globals**; `Cmd+K` and type globals; **Limits**, beside **Problems**.

## What is where

- **Values**: What each number does, in areas: running, jumping, falling, shields, difficulty, multiplayer
- **All fields** and **Bytes**: The same as the game keeps it
- **What it comes to**: The jump, the fall and the shield, drawn from the numbers
- **Limits**: How near the open level is to what the game holds, and what fills it

## Things people do first

1. **Find one**: Type `jump` or `shield` in **Find a value**.
2. **Change it**: Drag the number. The drawing changes with it.
3. **Try it**: With the game running it is so at once. Drop what you tried, or keep it.
4. **Put it back**: Press the disc's value beside it.
5. **See what fills a level**: In **Limits**, open a row that is nearly full and press a thing to pick it.

## Which levels it changes

These values are the whole game's. A change begins as **Every level**. A gold bar means this level has a value of its own, and then a change is for this level alone.

## Links to other things

A setting may point to a sound, a picture or another tag. Press it to search what can go there, with the likely ones first. Or drag its ring onto a row of the **Library** or a thing in the level.

## What the game can't do

- The original Xbox holds less than this game does. **Limits** has a column for each.
- The jump and the fall are worked out from the numbers. Try them in the game.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Cmd+C` | Copy the selected field's value (a list: its elements), or the fields picked with Cmd-click and Shift-click |
| `Cmd+X` | Cut the shown element of the selected list |
| `Cmd+V` | Paste onto the selected field, or review pasting copied fields onto its element |
| `Cmd+D` | Duplicate the shown element of the selected list |
| `Escape` | Cancel an edit or clear the row cursor |
| `Up` | Previous row or step up |
| `Down` | Next row or step down |
| `Left` | Fold, or go back along the row |
| `Right` | Unfold, or go along the row |
| `Enter` | Edit, commit or toggle a head |
| `Space` | Toggle a switch or play a sound |
| `Tab` | Edit the next row |
| `Shift+Tab` | Edit the previous row |
| `Alt+Enter` | Open the row menu |
| `Cmd+Backspace` | Reset to saved |
| `Alt+Cmd+Backspace` | Reset to disc |
| `Alt+Cmd+Up` | Previous section |
| `Alt+Cmd+Down` | Next section |
| `Shift+Cmd+B` | Show the form or the bytes |
| `Cmd+J` | Jump to a section or field |
| `Alt+Cmd+E` | What edits apply to: only here, this map or every map |
| `Cmd+G` | Next hit |
| `Shift+Cmd+G` | Previous hit |
| `Shift+=` | Add an element |
| `Backspace` | Delete the element, or clear the reference |
| `Alt+Up` | Move the element up |
| `Alt+Down` | Open the list of entries |
| `Alt+Shift+Down` | Move the picked entries down |
| `Alt+Shift+T` | Show or hide the entry table |
| `Alt+Shift+S` | Sort the table by name |
| `Alt+Shift+C` | Copy every entry |
| `Alt+Shift+V` | Paste at the end |
| `Alt+Shift+P` | Paste over the current entry |
| `Alt+Shift+O` | Open the entry alone |
| `Alt+Shift+B` | Show the entry in Bytes |
| `Alt+Shift+Delete` | Delete all entries |
| `Shift+/` | Every key |

## Read next

- [Tags](tags.md): the settings of one thing
- [Playing and trying](playing.md): try them
- [Packages](packages.md): one package for your changes
