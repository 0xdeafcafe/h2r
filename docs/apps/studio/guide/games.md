# Games

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/games.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Every disc and folder ick reads levels from, what is in each, and whether it opens. They are read where they are, and what is there is never changed.

**To open it:** **File > Games**; **Games** at the foot of Home; a disc, a folder or a .map dropped on the page.

## What is where

- **The list**: Each game, how many levels it has, and how it stands. The word at the end of a row is what it needs next
- **Levels**: The levels of the picked game, by their pictures
- **Log**: What its conversion said. The lines that went wrong are red
- **Details**: Where the game is, what it needs, and the level you picked
- **Left out**: What Halo 2 has no such thing for, by why
- **Search**: Finds a game, a level or a folder

## Things people do first

1. **Add a game**: Press **Add a game...** and pick the .iso, or drop it on the page. **Look in a folder...** lists every game in one.
2. **Open a level**: Pick its game and double-click its picture, or drag it onto the tabs over the page.
3. **Convert Halo or Halo 3**: Press **Convert** in its row, or `U`. It is done once, and you can work while it runs.
4. **Convert one level**: Pick its picture and press **Convert it**, or `U`.
5. **Start a level from one that is there**: Pick its picture and press `S`. The copy is yours, and the one it is from stays as it is.
6. **See what went wrong**: Press `N` for the next game that needs you. **Details** says why, and what to do about it.
7. **Copy in a missing file**: Press **Copy it in...** and pick the folder or the disc of Halo for Windows. ick checks the file first, then tries the level again.
8. **Tell ick where a disc has gone**: Press **Find** in its row. What was converted from it still opens until you do.
9. **Make room**: Press `D` and tick the converted levels you don't need. **Undo** has them back until ick needs the room. Or press **Keep them elsewhere...** in **Details** and pick a folder on a bigger disk.

## The first time

ick reads your disc once, level by level. **Getting ready** shows how far it is. A level that is read can be opened while the rest goes on, and **Do this first** puts one before the others. **Pause** stops it. **Tools > Settings** says when ick may do such work.

## What is kept

- **What was converted**: Stays when you take the game off the list or move the disc.
- **Your own levels**: Stay as they are when you press **Update** or **Do all again**.
- **What yours are made of**: A weapon, a vehicle or anything else that one of your levels or packages uses stays when the level it came with is deleted.
- **A conversion that stopped**: Keeps the levels that were done. **Try again** does those that failed.

## What the game can't do

- Halo and Halo 3 levels are not read as they are. They are made into Halo 2's own form first, and that copy is what opens.
- What Halo 2 has no such thing for is left out of them.
- The Multiplayer Map Pack has no pictures of its own for much of what it shows. Add your Halo 2 disc too.

## What ick can't do yet

- Stop a conversion part way, or run two at once. The second waits its turn.
- Open the levels of Halo 2 for Windows. They can be converted for the game to play, and that is all.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Cmd+O` | Add a game |
| `Up` | The game before, or the row of levels above |
| `Down` | The game after, or the row of levels below |
| `Right` | Go to its levels, or the next one |
| `Left` | The level before, or back to the games |
| `Enter` | The one thing the game needs next, or open the level |
| `U` | Convert the game, or update it |
| `S` | Start a level of your own from the one that is picked |
| `R` | Try again what failed |
| `N` | The next one that needs you |
| `L` | The conversion's log |
| `E` | Only what went wrong, in the log |
| `D` | Delete converted levels of the game |
| `Z` | Have deleted levels back |
| `Delete` | Take the game off the list, or delete the level that is picked |
| `Escape` | Back to the games, or show every one |

## Read next

- [Level](level.md): change one of the levels
- [Playing and trying](playing.md): play one
- [Packages](packages.md): where your changes are kept
