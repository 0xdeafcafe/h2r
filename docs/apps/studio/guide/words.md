# Words, fonts and buttons

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/words.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Change what the game says, the letters it says it in, its cursor, and the pictures of a controller's buttons. Your disc is never written to.

**To open it:** **Tag > Strings**; **Tag > Fonts**; **Tag > Cursors and buttons**.

## What is where

- **Strings**: Every text of the game by its list, with a language beside it
- **Fonts**: A sheet of every letter, one letter large, and a line of yours on the game's screen
- **Cursors and buttons**: The menu's cursor, the pointer in a headset and the button pictures

## Things people do first

1. **Change a word**: In **Strings**, type part of what the game says, then type over it.
2. **Change it in every language**: Pick a language and do the same. The game shows the one its player chose.
3. **See where it is used**: The row says which screens and levels have it.
4. **Draw a letter again**: In **Fonts**, pick it and press `Enter`. `B` paints and `E` rubs out.
5. **Bring a font in**: Press **Import** and choose a font file. ick draws the game's letters from it.
6. **Make a cursor**: In **Cursors and buttons**, press `N` for a set of your own, put in a picture and drag the spot that points.
7. **Try it**: Press `2` for the headset, or hold `Space` for a press.

## What Cmd+S keeps

The words, letters, cursors and button pictures you changed, in your package.

## What the game can't do

- A letter the font does not have shows as nothing. Draw it first.
- A long text may not fit its place. **Menus and HUD** says so under **Checks**.

## Its keys

`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.

**Fonts**

| Keys | What they do |
|---|---|
| `1` | The sheet of characters |
| `2` | The character picked, large |
| `3` | Your line on the game's screen |
| `S` | Show or hide the sheet |
| `Left` | The character on the left, or the mark a pixel left |
| `Right` | The character on the right, or the mark a pixel right |
| `Up` | The character or the font above, or the mark a pixel up |
| `Down` | The character or the font below, or the mark a pixel down |
| `PageUp` | The characters a page up |
| `PageDown` | The characters a page down |
| `Home` | The first character |
| `End` | The last character |
| `,` | The character before |
| `.` | The character after |
| `Enter` | Paint the character picked, or the pixel under the mark |
| `Delete` | Clear the pixel under the mark |
| `Escape` | Back to the sheet |
| `B` | Paint with the brush |
| `E` | Rub out |
| `[` | A smaller brush |
| `]` | A larger brush |
| `F` | All of it in sight |
| `0` | The screen at its own size |
| `=` | Nearer |
| `-` | Farther |

**Cursors and buttons**

| Keys | What they do |
|---|---|
| `1` | Edit the cursor |
| `2` | Try it in the headset |
| `3` | Edit the button pictures |
| `N` | Copy the picked set and name it |
| `F2` | Rename your set |
| `Delete` | Delete your set |
| `Tab` | Move to the next control |
| `Left` | Move the hot spot or selection left, or adjust the menu |
| `Right` | Move the hot spot or selection right, or adjust the menu |
| `Up` | Move the hot spot up, or pick the set, button or menu row above |
| `Down` | Move the hot spot down, or pick the set, button or menu row below |
| `Enter` | Replace the picture, keep a name or choose a menu item |
| `Space` | Hold the cursor down on the menu |
| `B` | Show both eyes or one |
| `C` | Compare all button sets or see one |
| `P` | Listen for the button that presses the picked control |
| `Escape` | Stop listening, cancel a name or close menu choices |
| `Shift+F10` | Open the actions for a set, cursor or button |

## Read next

- [Menus and HUD](hud.md): where the words stand
- [Sound](sound.md): what is said aloud
- [Packages](packages.md): where it is kept
