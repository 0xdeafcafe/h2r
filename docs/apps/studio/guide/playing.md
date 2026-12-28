# Playing and trying

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/playing.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Try what you made in the real game, inside ick. Walk about, launch a round, then go back to editing. Playing does not save or change your files.

**To open it:** **Play** in the toolbar over a level (`F5`); **Game > Play**.

## What is where

- **Play**: Starts the level's game. It is **Pause** and **Resume** while you play
- **Under the picture**: What the game is starting for, how far it is, and **Cancel**
- **The arrow beside Play**: **Walk here**, **Simulate**, a round or a mission, and **Without the package**
- **Played as**: The box after it. The game type, the bots and how well they play, and **Sandbox and loadout**
- **Stop**: Ends it and gives you the level back. **Restart the game** begins it again
- **Get in or take over**: Beside them. The vehicles and characters near you, to drive one or be one
- **View**: The player's eyes or a camera of your own, while you play
- **Session**: The running game's level and players, in **Game > Running game > Session**
- **Playtest**: What is wrong with a level, found without playing it

## Things people do first

1. **Walk about**: Press `F5`, then click the picture. `Shift+T` puts you where the pointer is.
2. **Get your mouse back**: Press `Esc`. If you drive or are somebody else, the first press gives that back.
3. **Freeze and look**: Press `F6`. `Shift+F6` brings the player to the camera.
4. **Play a round**: Pick a game type and bots in **Played as**, then **Launch a round** from the arrow beside **Play**.
5. **See one thing**: Press `Cmd+Enter` to show what is in front of you in the game.
6. **Drive something**: Look at it and choose **Game > Control > Get in or take over**, or pick it from the toolbar's list.
7. **Stop**: Press `Shift+F5`.

## Being somebody else

- **Get in**: Right click a vehicle in the level's list. You are at its wheel, wherever it stands. The game starts if it has to
- **Take over**: Right click a squad, or somebody under **In the game** in Squads. You are the one who is alive
- **What they can do**: `F7`, `F8` and `F9`, named under the picture. An Elite can cloak
- **Give it back**: Press `Esc`, or choose **Game > Control > Get out or give back**. Everybody in a vehicle gets out with you
- **On a controller**: Menu takes over what you look at. Menu again gives it back

## When a change shows

- Most values show at once. A thing you moved shows where it is when it next comes back.
- **Reload map** in the toolbar counts the changes that wait for the level to be loaded again. Press it when you are ready.
- **Game > Live editing > Send edits to the game** sends each change as you make it. **Game > Pending edits** lists what the game has not taken yet.
- **Game > Switches > Pause the game while I edit** holds it still while a change is in hand.

## Looking closer

- **Profiler**: What each frame spends its time on, in **Game > Profiler**
- **Rendering**: Each step of the picture, to leave out or draw alone
- **Objects**: Everything alive in the game, and its memory
- **Physics**: What moves, and what it is against
- **Captures**: Your films, screenshots and clips, in **Animate > Captures**

## What Cmd+S keeps

Playing itself keeps nothing. `Cmd+S` still saves what you have edited.

## When the game runs

- Looking at a level and changing it needs no game. It starts when you play, drive something or read what is live.
- It may start early while your Mac is idle, so that Play is quick. Turn that off with **Game > Start the game > Get the game ready early**.
- It ends when nothing has used it for a few minutes. The level stays where it was.
- **Game > Start the game > Start the game with the level** has it always there. It takes more memory.
- **Game > Running game > Session** shows the memory it takes, and the picture's.
- Matches of bots need no picture. **Playtest** in Bots and training plays them out of sight, as fast as your machine lets them. Press a match to go over it in the level. One that left a film shows every character, weapon and vehicle as it was, and can be watched while it is still being played.
- **Game > Control > Run a mission with no picture** runs a campaign level out of sight. **Session** says how fast it goes, and shows everybody in the level where they are. You can put squads into it there, drop an object or shoot at somebody.

## What the game can't do

- Some changes need the level loaded again, or the game started again. New bots come with the next start.
- The first build of the game takes a few minutes. You can work while it does.

## What ick can't do yet

- Hold back the mind of somebody you took over. They may still turn or walk by themselves.
- Push changes into a game somebody else started without asking first. It never ends that game either.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Escape` | Give back what you got into or took over, then the keyboard and mouse |
| `F7` | What who you took over can do: the first thing |
| `F8` | What who you took over can do: the second |
| `F9` | What who you took over can do: the third |

## Read next

- [Level](level.md): change what you found
- [Consoles, phones and headsets](devices.md): play on something else
- [When something is wrong](wrong.md): when the game will not start
