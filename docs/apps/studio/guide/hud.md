# Menus and HUD

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/hud.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

See every menu and HUD at any size and in any language, find where each button leads, and move, reword and animate what is on them. Your disc is never written to.

**To open it:** **New > HUD or menu**; **Tag > Menus and HUD**; **Tag > HUD**.

## What is where

- **Flow, Screens, Design**: Where a press leads, the screen as a player sees it, and its pieces
- **Screens**: Every menu and HUD, by where a player meets it
- **Size, Split screen, Language**: What everything is drawn at. A warning marks one with a fault
- **Pieces**: Every picture and text of the one that is open
- **Kit**: Whole layouts to put a screen of ours on, small parts to add to a screen or a HUD, and every icon with what it is for
- **Properties**: What the picked piece says, where it is and how it looks
- **State**: Pretend shield, rounds and grenades
- **Checks**: Words cut off, pieces that meet or fall off the screen
- **Animation**: How each piece moves as a screen opens, closes or is pressed
- **Strings**: The words of the screen, or of the whole level

## Things people do first

1. **Move a piece**: Drag it, or use the arrow keys. `Shift` with an arrow moves ten times as far.
2. **Change what it says**: Double-click a text and type over it.
3. **See it in German, or on a phone**: Pick them over the picture. Press `A` for every size at once.
4. **Put a fault right**: Press its red mark, and pick what to do.
5. **See how far apart things are**: Press `M`, or hold `Option` over another piece.
6. **Go through the menus**: Press `P`, then the arrows and `Return`.
7. **Put an icon on it**: Find it under **Kit > Icons** and drag it onto the picture.
8. **Add a label or a note**: Drag it from **Kit > Parts** onto one of our screens, then double-click its words. With a HUD of a package open it has counters, meters and lines for that.
9. **See what was there**: Hold `B`.

## What Cmd+S keeps

The pieces and words you changed, in your package. A package's own extra fields are written to their file as you make each change. A map picked under **HUD** is kept with **Save map as**, in a file of its own.

## What the game can't do

- A HUD picture cannot be resized. It is as big as its image.
- It places some things itself, such as a menu's title or a message.
- How a HUD moves is in its code. You see examples of it here.

## What ick can't do yet

- Draw a piece's turns or its text size.
- Show the blips on the radar.
- Show the colours worked out for teams.
- Read your rounds or grenades from the running game.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

| Keys | What they do |
|---|---|
| `Enter` | Open a screen, try a view, use a Kit item, choose a placement or edit words |
| `Left` | Follow a link back, choose the previous placement or move left |
| `Right` | Follow a link, choose the next placement or move right |
| `Up` | Previous button, Kit item or string, or move a piece up |
| `Down` | Next button, Kit item or string, or move a piece down |
| `Escape` | Cancel a drag or icon preview, clear the selection or finish playing |
| `G` | Show or hide the safe area |
| `A` | Compare all sizes |
| `I` | Switch between words and string IDs |
| `1` | Show the HUD for one player |
| `2` | Show the HUD for two players |
| `3` | Show the HUD for three players |
| `4` | Show the HUD for four players |
| `F` | Fit the picture or map |
| `0` | Show the picture at its own size |
| `P` | Play the menu locally |
| `Backspace` | Go back while playing |
| `Space` | Play or pause the animation |
| `PageUp` | Preview the previous screen |
| `PageDown` | Preview the next screen |
| `S` | Snap pieces into line |
| `O` | Show piece outlines |
| `M` | Measure gaps and distances |
| `L` | Show layers apart |
| `B` | Hold to see the picture before edits |
| `H` | Take a clean game picture for the HUD or return to the plain background |
| `Tab` | Next piece or field. In Strings choose a language, a use or a button to insert |
| `Shift+F10` | Open the focused row's menu |

## Read next

- [Words, fonts and buttons](words.md): every text, the fonts and the buttons
- [Picture](picture.md): draw a new icon
- [Packages](packages.md): share it
- [Playing and trying](playing.md): see it in the game
