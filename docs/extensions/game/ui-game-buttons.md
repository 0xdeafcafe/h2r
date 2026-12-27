# Sending the game's own buttons elsewhere

Status: Design. Nothing here is built.
Code: `crates/extensions/game-core/src/campaign_menu.rs` (the hook that does it for two buttons), `crates/extensions/game-core/src/ui_kit/links.rs`, `content/ui/links.yaml`.
Switch: none.

A row of a retail menu could open another screen because a package says so,
through one hook that is already in the build. No engine crate and no boot
code changes.

## The point

`SCREEN_REQUEST` (`0x149f49`) writes the request a loader is called with. It has
83 callers, and `0x149f1e`, the opener the menus use most, is one of them.
At its entry the hook has all that is needed:

| What | Where |
|---|---|
| The caller, which names the button | The return address, at `esp` |
| The player mask | Stack 0 |
| The window and the slot | Stack 1 and 2 |
| The loader of the screen | Stack 3 |

"The campaign picker first" (`campaign_menu.rs`) is a raw `before` there. It
sends the main menu's Campaign (return `0x2308d1`) to our picker by writing
stack 3 and stack 1, and Select Level's rows to the rally points by stack 3. A
package's link is the same write with the two addresses read from a file.

## The shape

```yaml
# content/ui/links.yaml, or a package's own
"game:19":
  row.0: { text: "Player profiles", open: video }
```

- The key is the port the Flow view shows (`row.0`). `game.flow` ties it to the
  code: a table of `(screen, row) -> (return address, loader)` is written from
  it, and only a pair in that table can be sent elsewhere.
- One new feature in `game-core` owns the hook, after `campaigns` in order, so
  the campaign picker keeps its two buttons.
- A match writes the loader of the target (`list_class::loader_of`, or the
  loader of a screen of the game) and leaves the window and the slot alone.
- `links::takes` says which screens may be a target, as it does for our own
  buttons. Studio's drag then works with no more than a new `Site`.

## What can go wrong

| Risk | Why | What answers it |
|---|---|---|
| One address, several rows | 27 addresses of `game.flow` serve 83 links: a table or a shared tail opens the screen | Tell them apart by the loader. Where two rows have one loader too, refuse both |
| The caller is hidden | A press through `0x149f1e` returns to `0x149f3f` in the hook | Read the return address of the outer call, further up the stack; one read per opener has to be proved |
| The screen needs its opener | Skulls, a map's page or a lobby read what the press before them prepared | The `needs` of `data::links` for ours. For the game's, only screens read to be free of it |
| The window is wrong | A dialog's rows are on window 3 or 1, the menus' on 5. A screen on the wrong stack opens under the one that is shown ([skulls-modes.md](skulls-modes.md)) | Keep the caller's window, and refuse a target that only works on another |
| The press does something first | Some write a choice, start a match or leave a lobby before the request | Those rows are refused, one by one, as they are read |
| The request is not used | A caller may call its loader by name and take only the rest from the request | Read each caller once; those that do are out |
| Messages | 36 links go to screens 7 and 8 through `0x19b527` and `0x19b5af`, each with an error's number | Out: the words belong to the error |
| Another player, another console | A guest's lobby follows the host's screens by state, not by a press | Only presses, never the state machine's screens |
| A snapshot | A screen of the package is in the stack when it is taken | Restore only where the same package is loaded: without it the screen has no code |

## What it would reach

Of the 251 links read in the game's code, 112 are a numbered row that opens a
screen that is not a message. That is the most this could free, before the
risks above take their share. A first slice of the main menu, Settings and the
Xbox Live menu is 11 links on 10 rows: Xbox Live opens one of two screens, a
condition of the game's to list as ours are.

## Alternatives

- **A hook on each list's press** (`SETTINGS_ROW_CHOSEN` and its like, where our
  features add their rows). It knows the row and runs before what the press
  does. It is one hook a list, and each list has its own function.
- **Another loader in the table of screens**: every way to that screen would
  change, not one button.
- **A tag**: none holds it ([ui-screen-links.md](../../retail/ui-screen-links.md)).
