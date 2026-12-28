# Checks, bots and speed

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/checks.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Find out whether a level can be played before somebody else does. ick looks it over, plays it with bots, and times it.

**To open it:** **World > Playtest**; **Tools > Bots and training**; **Game > Profiler**; **Problems**, at the foot of the window.

## What is where

- **Problems**: What is wrong in all that is open, with what the running game says. A press goes there
- **Playtest**: In the World: starts, goals and ways through, for each kind of game
- **Level checks**: Whole levels played by themselves, with what broke and what mended
- **Bots and training**: Bots that learn a level, and matches between them
- **Profiler**: How long each frame of the game took, and why

## Is my level all right?

1. **Look at Problems**: Some rows have a button that mends them. **Tools > Check** looks again.
2. **Open Playtest**: It says which games the level is ready for, and what each lacks.
3. **Let bots play it**: Press **Play matches**. The picture then shows where they fight and die.
4. **Run the level checks**: Open them from **Playtest**. In a campaign level our bot, Clanker, plays through and stops where it can't go on.
5. **Go to a fault**: **Open in the level** shows the place. **Try it here** starts the game there.

## What the game says

While the game runs, its complaints about the level stand over the picture and in **Problems**. **View > Game text** turns them off. A script that stopped is marked at its line.

## Teach a bot

1. **Say what it learns**: Pick the level, the game and who it plays against under **Setup**.
2. **Start**: Press `P`. It plays rounds out of sight, and the line goes up as it gets better.
3. **Watch one**: `W` shows a round in the level.
4. **Keep it**: `Enter` keeps the bot of that step, and `G` puts it in your game. **Test match** plays two bots against each other.

## Is it fast enough?

1. **Record**: Open **Game > Profiler**, press `R`, play, and press `R` again.
2. **Find the bad ones**: `.` goes to the next frame that came late, and the list says what took the time.
3. **Compare**: `G` marks a recording as good, and `A` sets another against it.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Training**

| Keys | What they do |
|---|---|
| `P` | Start, pause or resume training |
| `X` | Stop training at the last finished step |
| `N` | Start a new run with the settings in Setup |
| `C` | Put the selected step in a test slot |
| `B` | Play or stop the test match |
| `W` | Watch a round from the selected step’s best try |
| `G` | Put the selected bot in the running game |
| `K` | Focus Name in Numbers |
| `Enter` | Keep the selected step’s bot when editing Name |
| `Y` | Undo the last Keep or Setup change |
| `Left` | Previous step on the graph |
| `Right` | Next step on the graph |
| `Up` | Select the step above in the table |
| `Down` | Select the step below in the table |
| `Home` | First step |
| `End` | Latest finished step |
| `Escape` | Follow the latest step |
| `Shift+F10` | Open the menu for the focused run, step or kept bot |

**Playtest**

| Keys | What they do |
|---|---|
| `P` | Play test matches on the open level |
| `X` | Stop the test matches |
| `W` | Show match results in the World |

**Superbounce**

| Keys | What they do |
|---|---|
| `P` | Try the level’s superbounce spots |
| `X` | Stop trying spots |
| `K` | Save which spots worked and which failed |
| `Space` | Play or pause the best flight |

**Profiler**

| Keys | What they do |
|---|---|
| `Y` | Undo the last recording edit while Recordings has focus |
| `Enter` | Open the focused recording or a cost’s longest frame |
| `R` | Start recording or stop and keep the recording |
| `S` | Turn function sampling on or off for the next recording |
| `H` | Hold or resume live readings |
| `K` | Keep the last 30 seconds |
| `O` | Open a recording, frame table or trace |
| `G` | Mark or unmark the last good recording for this level |
| `A` | Compare with the last good recording or stop comparing |
| `L` | Change the frame time budget |
| `1` | Show frame times |
| `2` | Show drawing passes |
| `3` | Show memory use |
| `D` | Ask the game for the next frame’s drawing passes |
| `C` | Change how costs are grouped |
| `J` | Go to the first object listed in this frame’s calls |
| `Left` | Previous frame |
| `Right` | Next frame |
| `Home` | First frame |
| `End` | Last frame |
| `,` | Previous hitch |
| `.` | Next hitch |
| `Escape` | Clear the frame selection, then return to the live game |
| `Shift+F10` | Open the actions for a recording or cost |
| `F2` | Rename the focused recording |
| `Delete` | Delete the focused recording or remove an external file from the list |
| `Backspace` | Delete the focused recording or remove an external file from the list |

## Read next

- [When something is wrong](wrong.md): what a message means
- [Level](level.md): mend it
- [Playing and trying](playing.md): play it yourself
