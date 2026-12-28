# Game types

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/game-types.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Write the rules of a way to play, such as how points are won, then try it and play it. A game type is one file of your own, so the ones that came with the game stay as they are.

**To open it:** **New > Game type**; **Game > Game types > Rules script**; **Game > Game types > Game types**.

## What is where

- **Rules**: The text of the rules
- **Presets**: The ready-made ways to play it
- **Map setup**: What a map has for it
- **Options**: Settings from your text, as switches and numbers
- **Problems**: What is wrong, with a way to the line
- **Scenarios**: Small written tests of your rules
- **In the game**: Sending your rules to a running game

## Things people do first

1. **Start one**: Press **New** and pick a blank script, a built-in game type or an example.
2. **Change a setting**: Drag a number or flip a switch in **Options**.
3. **Get help typing**: `Ctrl+Space` lists what can go here. `Alt+Shift+F` tidies the text.
4. **Test it**: Press `F9` to run the scenarios.
5. **Play it**: Press `Cmd+Enter` to send it into the game.
6. **Write it elsewhere**: **Open in** gives it to VS Code, Zed or your own editor. Each save there comes back here.

## More ways to play

They are all in **Game > Game types**.

- **Skulls**: Which skulls are on, and what each does
- **Campaigns**: Missions of all three games, in an order of yours
- **Firefight**: Waves, drops and crates on a multiplayer map
- **Siege**: Phases, sites and gates on a multiplayer map

## What Cmd+S keeps

The `.rules` file, in your package. If another program changed the file, ick asks whose version to keep. **Export** makes a file of it, or a game variant.

## What the game can't do

- Time of day settings are seen only in a match with **Evolve** lighting.

## What ick can't do yet

- Edit a level's own instructions here. They are in **Level > Scripts**.
- In a web browser: show presets and map setup, or send to a game.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Cmd+S` | Save the script |
| `Ctrl+Space` | Completions |
| `Cmd+.` | Quick fixes |
| `F2` | Rename |
| `F12` | Go to the definition |
| `Alt+Shift+F` | Format |
| `Shift+Cmd+O` | Find a name the script declares |
| `Cmd+Enter` | Reload the script into the game |
| `F8` | The next problem |
| `Shift+F8` | The problem before |
| `F` | Show the whole level in the match preview |
| `Enter` | Open a declaration, run a scenario, follow an event or frame an objective |
| `Up` | Turn up in the match preview |
| `Down` | Turn down in the match preview |
| `=` | Zoom in on the level |
| `-` | Zoom out from the level |
| `F7` | Play this preset |
| `Delete` | Remove the focused preset |
| `Left` | Fold a declaration, turn left or move the clock back an hour |
| `Right` | Unfold a declaration, turn right or move the clock on an hour |
| `Alt+Enter` | Use the option and rerun the scenario |
| `Cmd+C` | Copy selected trace text or the whole run |
| `F9` | Run the script's scenarios |
| `Escape` | Close the menu |

## Read next

- [Playing and trying](playing.md): play a round
- [Level](level.md): give a map flags and hills
- [Packages](packages.md): share it
