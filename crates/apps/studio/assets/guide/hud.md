# HUD and menus
Move and change what is drawn flat over the game, such as the shield bar and rounds, and the game's menus. See it in every shape of screen. Your disc is never written to.

opens: *New > HUD or menu*; *Tag > HUD*
keys: ui-screens
next: picture = draw a new icon; packages = share it; playing = see it in the game

## What is where
- *Pieces*: Every picture and text, as a list
- *HUDs*: The level's HUDs, and those of every other map
- *The picture*: The screen as the game lays it out
- *Properties*: Where the picked piece is and how it looks
- *State*: Pretend shield, rounds and grenades
- *Checks*: Pieces that overlap, fall off the screen or do not fit
- *Placement*: The rules pieces are placed by, and how sure each is
- *Now, Before, Game, Difference*: Compare your change

## Things people do first
1. *Move a piece*: Drag it, or use the arrow keys. `Shift` with an arrow moves ten times as far.
2. *Check split screen*: Press *Full*, *Half* or *Quarter*. Each has its own places.
3. *See every screen shape*: Press *Every shape*, or `4`.
4. *See what was there*: Hold `B`.
5. *Compare in the game*: Press *Hold it in the game*, and *Let go* when done.

## What Cmd+S keeps
The pieces you changed, in your package. A package's own extra fields are written to their file as you make each change. A map picked in *HUDs* is kept with *Save map as*, in a file of its own.

## What the game can't do
- A HUD picture cannot be resized. It is as big as its image.
- It places some things itself, such as a menu's title or a message.

## What ick can't do yet
- Draw a piece's turns, its movement over time or its text size.
- Show the blips on the radar.
- Show the colours worked out for teams.
- Read your rounds or grenades from the running game.
