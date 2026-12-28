# Packages

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/packages.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

A package is a folder of your changes that go out together. Turn it off and the game is as it was. Here you see what is in it, undo a save, and share it.

**To open it:** **Saves to > Open package**; **New** in the Packages pane; **Open > A package** on Home; **Your packages** in the browser.

## What is where

- **What it changes**: A card for each thing the package changes, with the game's values beside yours
- **What it is made of**: Its items by kind
- **About**: Its picture, name, description and who made it
- **AI notes**: What an AI remembers of it: names, the style, what you turned down. Write your own there. They are never shared
- **Its history**: Opens History for this package
- **Saved entries**: Every save on its own, with who made it and what it changed
- **Levels**: What each level gets
- **Saves to**: Which package your next save goes into
- **Keep in Git**: The desktop controls for versions of an eligible package

## Things people do first

1. **Choose where saves go**: Press **Work on it**.
2. **Send it to a game**: Press **Send to a game** or `Cmd+Enter`.
3. **Undo a save**: In **History**, pick it and press **Undo it**.
4. **Move a change**: Pick it and press `M`. `O` turns it on or off.
5. **Hand it on**: Press **Export** for one file, or **Share** to put it on Live.
6. **Put its words right on Live**: Change its name, description or picture in **About**. Then press **Share** and **Update on Live**. What is in it stays as it is.

## What Cmd+S keeps

Every save goes into one package. If you chose none, it goes into **Unsorted**, which cannot be exported until you move the changes out.

- `Cmd+Z` takes back a step of what is in front of you. Each level, tag and picture has its own steps, and a save does not end them.

## What the game can't do

- Where two packages set the same thing, the one that loads last wins. `Alt+Up` and `Alt+Down` change the order.
- Some changes wait until the level is loaded again.

## What ick can't do yet

- Share a package built from your own disc. It stays on this Mac.
- Change what is in a package once shared. Sharing again adds another beside it.
- Change who made it once shared. Live keeps the credit it was shared with.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Package**

| Keys | What they do |
|---|---|
| `Cmd+Enter` | Send the package to a game |
| `5` | Review sharing on Live |
| `U` | Undo an edit in AI notes |
| `G` | Next kind of change |
| `T` | Switch between the model and the texture |
| `=` | Zoom in on the comparison |
| `-` | Zoom out of the comparison |
| `0` | Fit both pictures |
| `B` | Cycle between line, side by side and blink |
| `L` | Switch between pictures and a list |
| `4` | What the package is made of |
| `Up` | The change above |
| `Down` | The change below |
| `Left` | The card before, or the line between before and after |
| `Right` | The card after, or the line between before and after |
| `Shift+Up` | Pick up to the change above |
| `Shift+Down` | Pick down to the change below |
| `Cmd+A` | Pick every change shown |
| `Enter` | Open the change or move the dropped selection |
| `M` | Move the changes picked to another package |
| `O` | Turn the changes picked on or off |
| `Delete` | Take the changes or the item picked out |
| `Escape` | Pick no change or cancel a drop |
| `1` | What the package changes |
| `2` | The package's history |
| `3` | The levels the package reaches |
| `Alt+Up` | Load the package earlier |
| `Alt+Down` | Load the package later |

**Keep in Git**

| Keys | What they do |
|---|---|
| `Up` | The file above |
| `Down` | The file below |
| `S` | Put the file in the next commit, or take it out |
| `A` | Put every file in the next commit |
| `C` | Write the message |
| `Cmd+Enter` | Commit |
| `Delete` | Put the file back as it was |
| `B` | Make a branch |
| `R` | Read the project's folder again |

## Read next

- [History](history.md): undo one thing of many
- [Playing and trying](playing.md): try what is in it
- [Level](level.md): make something to put in
- [When something is wrong](wrong.md): when the game ignores it
