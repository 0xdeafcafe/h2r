# Game types
Write the rules of a way to play, such as how points are won, then try it and play it. A game type is one file of your own, so the ones that came with the game stay as they are.

opens: *New > Game type*; *Game > Game types > Rules script*; *Game > Game types > Game types*
keys: script
next: playing = play a round; level = give a map flags and hills; packages = share it

## What is where
- *Rules*: The text of the rules
- *Presets*: The ready-made ways to play it
- *Map setup*: What a map has for it
- *Options*: Settings from your text, as switches and numbers
- *Problems*: What is wrong, with a way to the line
- *Scenarios*: Small written tests of your rules
- *In the game*: Sending your rules to a running game

## Things people do first
1. *Start one*: Press *New* and pick a blank script, a built-in game type or an example.
2. *Change a setting*: Drag a number or flip a switch in *Options*.
3. *Get help typing*: `Ctrl+Space` lists what can go here. `Alt+Shift+F` tidies the text.
4. *Test it*: Press `F9` to run the scenarios.
5. *Play it*: Press `Cmd+Enter` to send it into the game.
6. *Write it elsewhere*: *Open in* gives it to VS Code, Zed or your own editor. Each save there comes back here.

## More ways to play
They are all in *Game > Game types*.

- *Skulls*: Which skulls are on, and what each does
- *Campaigns*: Missions of all three games, in an order of yours
- *Firefight*: Waves, drops and crates on a multiplayer map
- *Siege*: Phases, sites and gates on a multiplayer map

## What Cmd+S keeps
The `.rules` file, in your package. If another program changed the file, ick asks whose version to keep. *Export* makes a file of it, or a game variant.

## What the game can't do
- Time of day settings are seen only in a match with *Evolve* lighting.

## What ick can't do yet
- Edit a level's own instructions here. They are in *Level > Scripts*.
- In a web browser: show presets and map setup, or send to a game.
