# The shell

Status: Planned. The frame every ick screen stands in: what each part does,
and what it shows when nothing is open, while the game runs and when it fails.
Code: `crates/apps/studio/src/ui/frame.rs` (`draw`), `crates/apps/studio/src/app/dock.rs` (`Panel`), `crates/apps/studio/src/app/commands/catalogue.rs`.
Switch: none.

```text
 28 title      window buttons, the document's name            [Search or run anything]
 24 menu       FILE EDIT VIEW LEVEL TAG GAME ANIMATE TOOLS WINDOW HELP
 28 toolbar    back forward | new open save save-all | undo redo | play [as] pause stop rebuild      Saves to [package]
  4
    left 240 | 4 | document                                            | 4 | right 304
                   24 tabs
                   28 options of the tool in hand        view choices
                   32 strip | the document
                   4
                   bottom pane, 184 to start
 24 folded panes  Problems  Output  Changes  Review  Console  Chat
 24 status
```

The parts, their sizes and their gestures are the
[component kit](../component-kit.md)'s. What each screen is for is in
[screens.md](screens.md).

## Title and menu

| Part | Click | Double click | Right click | Drop |
|---|---|---|---|---|
| Title row | Moves the window by a drag | Zooms the window | The path of the document, to show any folder of it | A level, tag, picture, sound or mesh file opens **Bring in** |
| Search box | Opens the command pane, as ⌘K does | | Paste and search | A tag searches for what uses it |
| Menu | Opens. While one is open, the next opens on hover | | | |

⌥ alone, tapped, puts the keyboard on the menu and underlines its letters.
The Mac's own menu bar carries the same rows. **View > Menu bar** hides the
window's.

## Toolbar

| Part | Click | Held, or its arrow | Calls |
|---|---|---|---|
| Back, Forward | Where you were: document, place and selection | A list of the last 15 | `chain.back`, `chain.forward` |
| New | The New dialog | Level, tag, picture, game type, cinematic, voice, package | `shell.dialog` |
| Open | The Open dialog | The last 10 | `shell.dialog` |
| Save, Save all | Into the package shown at the right | | `doc.save`, `package.stack` |
| Undo, Redo | One step of the document in front | The steps by name; a click goes back to that one | `doc.undo`, `doc.redo` |
| Play | Plays the level in front as the box beside it says | From here, from the start, in the headset, set-up | `game.play`, `game.start` |
| Plays as | Game type and bots in one list, last used first | | `game_type.preset.list`, `bots.add` |
| Pause, Stop | | | `game.pause`, `game.stop` |
| Rebuild | Builds the engine crates that changed, then carries on in the same place | Rebuild all | `game.rebuild` |
| Saves to | Packages, last used first, and **New package** | | `package.target` |

A part that can't run is grey and says why, a button in its tooltip and a menu
row in the status bar: "Open a level first".

## Document tabs

| Gesture | Does |
|---|---|
| Click, middle click | Shows it, closes it |
| Double click | Keeps a preview's tab. On any other it fills the window with the document, and puts the panes back |
| Right click | Close, close others, close saved, copy its path, show in Library, show it at a side of the document or alone again |
| Drag along the row | Reorders |
| Drag to a side of the document | Splits the view there: the page in front beside the one dropped ([Two documents at once](../frame.md#two-documents-at-once)) |
| Drag out of the window | A window of its own, for a second screen |
| A thing dragged onto a tab | Opens it after 600 ms, so the drop can go inside |

A star means changed and not saved. The arrow at the end lists every open
document by name.

## Panes

| Gesture | Does |
|---|---|
| Click its title | Gives it the keyboard; the title turns blue |
| Double click its title | Fills the window, and puts it back |
| Drag its title | Docks at any side or beside any tab, shown first |
| Pin | Folds it to its edge. Pointing at its name there shows it over the document |
| Close | Puts it away. **View** has every pane |
| Edge | Sizes it. Double click gives the usual size |

The left pane's first tab is what is in the document in front, and is named for
it: Level, Model, Bones, Clips, Lines, Cinematic. Library and Package follow, and
stay as you change document. A page with a pane of its own there starts with it
in front, and the Library behind (`Shell::starts` in `ui/shell/docks.rs`).

⌥1 is the left pane, ⌥2 the right, ⌥3 the bottom, ⌥0 the document. F11 folds
every pane away and back. What is open where is kept for each kind of document.

## Status bar

| Colour | Means |
|---|---|
| Blue | Editing |
| Orange | You have the controls of the game, or the session is paused. Escape gives back the controls. A paused session shows its tick when available |
| Violet | Nothing is open |

The left says what the tool in hand does and with which keys, or what is
wrong with the value under the pointer. The right shows facts and links.

| Fact | Click |
|---|---|
| X, Y, Z | Type a place to go to ([world.md](world.md#a-place-typed)) |
| 60 fps | Opens the Profiler |
| Controller port and picture interval | During play, the input port and average interval at the measured picture rate |
| Game running | Its log, its restart, and where it runs |
| 2 jobs | Opens Output |

The game's cell says how it is in a few words (`play/in_short.rs`), and its
tooltip says why:

| It says | When |
|---|---|
| Game not running | A game is neither running nor starting |
| Starting the game, Connecting to the game | Until it takes edits. What the link still asks it is no news |
| Loading the level | It loads |
| Game running, Game paused | All is well |
| The game is busy, Looking for the game | It has not answered for a while |
| The game takes no edits | It will not, until something changes. The tooltip says what |
| A game is running Coagulation, The game is on Coagulation | One that is not joined, or is on another level |
| The game did not start, The game stopped answering | It failed |

## Keyboard

| Key | Does |
|---|---|
| ⌘K | Command pane |
| ⌃Tab, ⌃⇧Tab | Next and last document, by last used |
| ⌘1 | Home |
| ⌘N, ⌘O, ⌘S, ⇧⌘S, ⌘W | New, open, save, save all, close |
| ⌘Z, ⇧⌘Z | Undo, redo |
| F5, F6, ⇧F5 | Play, or walk from here while the level's game is up; pause; stop |
| ⌘B | Rebuild |
| ⌘F, ⌘; | Search the pane that has the keyboard, or the page; search the left pane |
| F11 | Every pane away, and back |
| ⌥ held | Shows the key of every control in sight |
| Escape | One step back: the drag, the edit, the popup, the tool, the selection |

A tool strip's label stands beside its tool. A bar's stands on the lower half
of its control.

## States

| State | Shows |
|---|---|
| Content ready, nothing open | A blank tab strip and five lines in the middle: Find anything, Open a level, New level, Start page and the shortcut labels. Library stays usable |
| A document loading | Its tab at once, then its picture as soon as the renderer has it. A line says what is loading and how far, after 300 ms |
| The game starting | Everything works. Play is grey with "The game is starting" |
| The game stopped by itself | The picture stays, dimmed, with what happened, **Start it again** and **Show the log**. Edits are kept |
| No disc folder | Home shows the one step: choose the folder |
| A wide window | The document takes the room. The panes keep their width |
| Under 1200 wide | The right pane folds to its edge |

Calls: `shell.state`, `shell.panel`, `shell.tabs`, `shell.menus`,
`shell.front`, `shell.dialog`, `game.status`, `problems.list`.
