# How the game's menus open one another

Status: Reference. Read from the retail executable's code; not pressed through in a running game.
Code: `crates/apps/studio/src/app/ui_flow/game.flow` (every link, with its address).
Switch: none.

A menu's tag (`wgit`) has its pictures, words, lists and number. It does not
say where a row goes. That is in the code of each screen, which names the
loader of the screen it opens.

## A screen and its loader

- The shared UI tag's table gives each screen number its `wgit`
  (`UiGlobals::screens`, `Screen::screen_id` in `crates/formats/tags/src/ui.rs`).
- Every screen has a loader, a function of one shape: allocate (`0x1a47fd`), run
  the screen's constructor, push it (`0x147f6d`), `ret 4`. There are 116.
- The constructor passes the screen's number to the base constructor at
  `0x230451`, which calls `0x22f5ca`. That number is what ties a loader to a tag.
- `0x230154` swaps the definition for another form of the same screen, with the
  number in `edi`: 234 and 235, 219 and 237, 179, 220. The disc has no tag
  numbered 179 or 220.

## A press

| Value | Button | Value | Button |
|---|---|---|---|
| 0 | A | 3 | Y |
| 1 | B | 0xC | Start |
| 2 | X | 0xD | Back |

- A screen handles its own presses at `+0x28` of its table of functions. A
  screen without one goes back on B.
- A list's chosen row is behind the pointer at `+0x14` of the press. The list's
  function at `+0x50` gives a row's words, from a table of string IDs in the
  order of the rows: the way a row's number was tied to its words.
- A press opens a screen through `0x149f1e` or `0x149f49` with the loader.
- A press closes one with `0x14800c`, or with `0x22eeee` and then `0x22e957`.
- `0x2523b7` drops B: screens 182, 204, 209 and 231 wait and do not close by
  it.

## Messages

`0x19b527` opens a message with one button (screen 8) and `0x19b5af` one with
two (screen 7), each with the number of an error. The shared UI tag's error
table (`wigl` `+0x88`) has a flag for each; with bit 0 set `0x236716` takes
screen 240 instead.

## What opens by itself

| State | Read at | Opens |
|---|---|---|
| The menu's | `0x1483c3` | 9 with nobody signed in, 6 signed in, 186 on Xbox Live, 16 after a match |
| The party's | `0x19b1c9` | 14, 204, 210, 231 |
| Start in a level | `0x1493b1`, `0x14945a` | 18 in a campaign, 195 in a match |
| Y | `0x1496d3` | 26 in the menus, 28 in a level with the pause menu closed |
| Waiting for Xbox Live | `0x1487de` | 182 |
| Drawn over the others | `0x2b7372`, `0x2b73dd` | 27 over a menu, 192 for a notice |

## What nothing opens

No press, state or loader that was read leads to screens 1, 2, 17, 32, 33, 35,
48, 53, 184, 212, 239 and 241. Select level's number 17 is named in code, by a
form of the variants list that nothing opens. A path through data that is only
there while the game runs would not be seen by this reading.
