# Scripts of a level

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/scripts.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Every level has its own instructions: when a door opens, who comes, what is said. Read them, change them, and watch them run. Your disc is never written to.

**To open it:** **Level > Scripts**.

## What is where

- **The list**: At the left, by what they are for: a mission, an encounter, a cinematic
- **The text**: In the middle. Type in it as it stands
- **Help**: At the right: what the word at the cursor does, and what it needs
- **Running**: What each script of the running level does now
- **Problems**, **Uses**, **Calls**: Under the text: mistakes, where a name is used, and which script calls which

## Things people do first

1. **Find one**: Type a word of it in the search. Lines that have it are listed too.
2. **Follow a name**: Hold `Cmd` and press it, or press `F12`. A squad or a door is picked in the level.
3. **Write**: `Ctrl+Space` lists what can stand there. `Cmd+.` mends a mistake it knows.
4. **Check it**: `Cmd+Enter`. **Update the game** then puts it into the running level, with no need to load it again.
5. **Rename**: `F2` changes a name everywhere it is used.
6. **Stop on a line**: `F9` sets a stop. `F10` goes over the next call, `F11` into it, and `F5` carries on.
7. **Look at a value**: Type it under **Expression** with the game running.

## Recorded walks

Some scripts play a walk that was recorded. **Recordings** lists them, plays one, and checks that it still reaches where it should. While the game runs, you can record one of your own.

## In VS Code or Zed

**Source** writes the scripts to a file and opens it there. What you save comes back, once it has no mistake.

## What Cmd+S keeps

The scripts you changed, in your package.

## What the game can't do

- The disc has no comments and no names of files, so none are shown.
- A script that waits for something keeps waiting. Update it, and it starts from its top.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Cmd+Enter` | Check the selected script |
| `Ctrl+Space` | Complete a name |
| `Cmd+.` | Use the fix offered for a mistake |
| `F2` | Rename the thing named, everywhere |
| `F12` | Go to the definition |
| `Alt+Shift+F` | Format |
| `F9` | Set a stop on the line, or take it off |
| `F5` | Let the held script carry on, or play |
| `F10` | Step to the next call |
| `F11` | Step into the script it calls |
| `Shift+F11` | Step out to the script that called it |
| `Left` | Fold a group or move left in Calls |
| `Right` | Unfold a group or move right in Calls |
| `Up` | Previous result or call |
| `Down` | Next result or call |
| `PageUp` | Previous page of results |
| `PageDown` | Next page of results |
| `Enter` | Open a definition or follow the selected call |
| `H` | Hold or resume the sampled values |

## Read next

- [People and events](people.md): squads and events, with no script
- [Game types](game-types.md): the rules of a match
- [When something is wrong](wrong.md): when the game stops
