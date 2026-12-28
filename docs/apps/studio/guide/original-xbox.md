# For the original Xbox

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/original-xbox.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Make the map file of your level that Halo 2 from 2004 reads. Your project is not changed. Only a real console can show that a level plays on one, and none has played one of these yet.

**To open it:** **File > Export > Export map for the original Xbox (2004)**; **Preview as** in the bar over a level.

## What is where

- **Export map for the original Xbox (2004)**: Lists what the file leaves out and what it does another way, then asks where it goes
- **Original Xbox**: In Problems. The same list, kept up while you work. Each line opens the thing
- **Preview as**: Over the level. **Original Xbox** makes the file and plays that file, with everything of ick's off
- **640 by 480, 4:3**: Under it. The size and shape of the original's own picture

## Things people do first

1. **See what it gets**: Open Problems and press **Original Xbox**.
2. **Change what has to change**: A line under **Has to change** stops the export. It says what to do.
3. **Play the file**: Pick **Original Xbox** in **Preview as**, then press `F5`.
4. **Write it**: Choose **File > Export > Export map for the original Xbox (2004)**, then where it goes.
5. **Go back**: Pick **This game** in **Preview as**.

## The two files

- **The .map file**: The level. It has nothing of ick's in it
- **The .map.txt file**: What the level takes, and every line of the list. Keep it beside the map
- **Built from your disc**: Those words are in the .map.txt when the level holds geometry of your own disc. That map is for your own Xbox and for nobody else. To let others have the level, use **File > Export > Share map**

## The two ways the game finds a map

ick writes the file. It does not put it on a console, and it can't tell you how to change what a console runs.
- **In place of a map of the disc**: The game opens a map of its own by its file's name, from the maps folder of its disc. A file there under that name is the one it opens when that map is picked, with the old name and picture in the menu
- **The way the map pack came**: The game also reads maps a console has installed, one map to a package. The package has the map, a list record with its name and picture, and a signature
- **The signature**: Each console signs what it installs, with a key of its own. A package signed on one console is not good on another. ick has no console's key, does not ask for one, and makes no package for a console
- **Packages ick installs**: Those are for this build of the game. A console refuses them

## What to know first

- It is made for the game as it came on the disc, with no title update. An update checks the maps it knows more closely.
- A level may be as large as the game's own limits and no larger. The list shows how near you are.

## What ick can't tell you

- Whether a console loads the level, how fast it runs there, and how it looks and sounds on one. **Preview as** is our build of the original's code, not the console.
- Whether the game takes one level in place of another in every way: the file's name is what it goes by, and nobody has tried a new level there.
- What a title update makes of a map that is not on its list.

## Read next

- [Level](level.md): change what has to change
- [Playing and trying](playing.md): try it first
- [Packages](packages.md): keep and share the project
