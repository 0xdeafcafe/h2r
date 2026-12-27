# Sending the game's own buttons elsewhere

Status: Partly built. Seven buttons of the main menu, Settings and the Xbox Live menu can be sent; the other presses of the game stay.
Code: `crates/extensions/game-core/src/ui_kit/data/game_links.rs` (the buttons, and the file), `crates/extensions/game-core/src/ui_kit/game_links.rs` (the hook), `crates/tools/workspace/src/game_links.rs` (the package item), `crates/apps/studio/src/app/ui_flow/sites.rs` (Studio's map).
Switch: `game-links`.

A row of a retail menu opens another screen while a package that says so is on.
With no such package no hook is made and nothing differs from retail.

## A package's file

```toml
# package.toml
[[item]]
kind = "links"
source = "links.yaml"
maps = "all"
```

```yaml
# links.yaml: the screen the button is on, and its row there
"game:6":
  row.2: { text: "Split screen", open: video }
```

[Studio's map of the menus](../../apps/studio/design/menu-flow.md) writes both:
drag the button's line. `text` is for the map. A file that names another
button, or a screen that button can't open, stops the package's build with the
place in the file. The last package that is on and names a button has it.

The game reads the files as it boots, so a package turned on takes hold with
the next start. The item has client scope: it changes no map, and a player
without it is in the same game.

## The buttons

| Screen | Button | Row | Can it be sent |
|---|---|---|---|
| Main menu, `game:6` | Campaign | `row.0` | No: the press opens our campaign home already. Send [that link](ui-screens.md#links) |
| | Xbox Live | `row.1` | Yes, for a player with an account in use |
| | Xbox Live, account asked for | `row.1:account-asked` | No: the press picks the account for that screen first, and the menu waits for the answer |
| | Split screen | `row.2` | Yes |
| | System link | `row.3` | Yes |
| | Settings | `row.4` | Yes |
| Settings, `game:19` | Player profiles | `row.0` | Yes |
| | Game variants | `row.1` | Yes |
| Xbox Live, `game:186` | Quickmatch | `row.0` | No: the press makes a party, and the party opens the lobby |
| | OptiMatch | `row.1` | Yes |
| | Custom game | `row.2` | No: as Quickmatch |

What a press does before it asks for its screen still happens: Split screen
sets the kind of game, wherever it goes.

A button goes to a screen of ours that needs nothing from the press before it
(the free goals of `data::links::MENUS`), or to one of three of the game's:
Settings, Player profiles and Game variants. The rest of the game's screens are
set up by the press that opens them, and are refused.

## The hook

`SCREEN_REQUEST` (`0x149f49`) writes the request a loader is called with. At
its entry the stack has all that is needed:

| What | Where |
|---|---|
| The caller, which names the button | `esp` |
| The player mask, the window, the slot | `+4`, `+8`, `+0xc` |
| The loader of the screen | `+0x10` |
| The caller of `OPEN_SCREEN` (`0x149f1e`), when the request returns to `0x149f3f` | `+0x38` |

A press is one of `BUTTONS` when its return address and its loader are
(`game_links::pressed`). The two rows of Settings are one call and are told
apart by the loader. OptiMatch asks through the opener most menus use, which
hides who called it, so the outer return address is read too.

A match writes the loader of the target over the one that was asked for
(`game_links::send`), and nothing else: the window, the slot and the player are
the press's own. A target whose class is not built leaves the press as it was,
with a warning in the log.

The hook runs after the `campaigns` feature's, which keeps its two buttons.
`workspace::serve::rewrite` hands the packages' buttons over before the game's
features are added, on the desktop and in the browser alike, and
`game_links::install` adds the feature only when there are some.

## Tests

| Test | What it holds |
|---|---|
| `with_no_package_nothing_differs_from_retail` | The hook plan is the one without this module, and no request is written to |
| `one_button_is_sent_and_the_others_are_left` | Only the loader of that one press changes |
| `rows_that_share_a_call_are_told_apart`, `no_two_buttons_make_the_same_call` | Every button has a call of its own |
| `a_press_behind_the_opener_is_told_by_who_called_it` | Another press through `OPEN_SCREEN` is left alone |
| `a_packages_links_count_only_while_it_is_on` | A package that is off sends nothing |
| `a_links_item_changes_no_map` | No map is built for it |

## The rest of the game's presses

Of the 251 links read in the game's code, 112 are a numbered row that opens a
screen that is not a message. Each is read before it joins `BUTTONS`:

| Risk | Why | What answers it |
|---|---|---|
| One address, several rows | 27 addresses of `game.flow` serve 83 links: a table or a shared tail opens the screen | Tell them apart by the loader. Where two rows have one loader too, refuse both |
| The caller is hidden | A press goes through an opener | Read the outer return address; the depth is proved for each opener |
| The screen needs its opener | Skulls, a map's page or a lobby read what the press before them prepared | The `needs` of `data::links` for ours, and `SCREENS` for the game's |
| The window is wrong | A dialog's rows are on window 3 or 1, the menus' on 5. A screen on the wrong stack opens under the one that is shown ([skulls-modes.md](skulls-modes.md)) | Keep the caller's window, and refuse a target that only works on another |
| The press does something first | Some write a choice, start a match or leave a lobby before the request | Those rows are refused, one by one |
| Messages | 36 links go to screens 7 and 8 through `0x19b527` and `0x19b5af`, each with an error's number | Out: the words belong to the error |
| Another player, another console | A guest's lobby follows the host's screens by state, not by a press | Only presses, never the state machine's screens |
| A snapshot | A screen of ours is in the stack when it is taken | Restore only where that screen is built |
