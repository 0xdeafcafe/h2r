# Menu flow

Status: Built.
Code: `crates/apps/studio/src/app/ui_flow.rs` (the graph), `crates/apps/studio/src/app/ui_flow/game.flow` and `crates/apps/studio/src/app/ui_flow/ours.flow` (the links that were read), `crates/apps/studio/src/app/ui_flow/sites.rs` (the links in the files), `crates/apps/studio/src/app/ui_flow/paths.rs`, `crates/apps/studio/src/app/ui_flow/check.rs`, `crates/apps/studio/src/app/ui_flow/layout.rs`, `crates/apps/studio/src/app/ui_flow/in_game.rs`, `crates/apps/studio/src/ui/screens/ui_flow/mod.rs` (`FlowView`), `crates/apps/studio/src/api/ui_flow.rs` (`flow.*`).
Switch: none.

Flow is the first view of the menus' workspace: every screen of the game and
of ours as a node, with a line from each button to the screen it opens. The
workspace's frame, its tree and its Properties are the same for all its views.

```text
Flow Screens Design | [ Find a screen ] Fit Unfold Tidy                 Checks Export
+-- Start -------+   +-- Main menu --------------+
| [Start screen] |-->| +----------+              |   +------------+
| [Choose a    ] |   | |Main menu |  Campaign o--|-->| Campaign   |
| [ profile    ] |   | | picture  |  Xbox Live o-|-->| 6 screens  |
+----------------+   | +----------+  Settings o--|-->+------------+
+-- Nothing opens these --+                      |
```

## What is known of a link

Each link keeps where it was read. The map never makes one up: a press nobody
has read is an open end, drawn as a hollow red dot and counted.

| How | Drawn | Where it is read |
|---|---|---|
| Game's code | Grey | `game.flow`, with the instruction's address |
| Tag | Green | `game.flow`, with the tag's field |
| Our Rust | Gold | `ours.flow`, with the file and a line of it |
| Screen's file | Blue | The `links:` and `open:` of the screen's own file, `content/ui/links.yaml` for a button of ours on a screen with none, and the package's `links.yaml` for one of the game's, as they are edited |
| Assumed | Grey, broken | `game.flow`, with why it is assumed |

Properties shows the source screen, the press and row, where it goes, how the link is known, and its address or file when one is recorded.

How the game's own were read is in
[ui-screen-links.md](../../../retail/ui-screen-links.md). They were read from
the code, not pressed in a running game. A test holds every line of
`ours.flow` against the file it names, so a link whose code moved fails the
test until it is read again.

A button that opens one screen or another by a condition has a line for each:
**Co-op Campaign** and **Co-op Campaign (guest)**.

A button that does something where it is, and one that only goes back, has no
line. A screen where B goes back has a dim **B Back** dot; its line would go to
whatever opened it.

## The map

The legend sits 12 points from the lower left of the canvas. The Checks tip
includes the number of unknown routes. The opener, selected screen and first
destination have 196, 186 and 180 points of width respectively. Other
destinations offer **Show buttons** with a count. Folded areas use 196 points. A screen's name comes
from the same table in the tree, the map and Properties. The main menu lists
Campaign once, in its original row, with the destination from the active
package. The original route stays in the source graph for inspection.

- An area is a frame round its screens. Areas lie from left to right by how
  many presses they are from the start of the game, and so do the screens in
  one. The map starts with Main menu open. A selection unfolds its own area,
  arranges its neighbours around it and lights the links in and out. **Show
  buttons** expands a distant screen. **Show all routes** reveals the other
  outcomes of a conditional press. The Animation drawer stays closed in Flow.
- A double press on a folded area unfolds it, and one on a frame's title folds
  it. **Unfold** opens the whole map. An incoming dot takes a press once a
  link joins it. To send a link to a screen with no opener, drop it on the
  screen's card.
- **Nothing opens these** holds the screens no start, press or moment of the
  game leads to, each with its picture, under the start. Samples have an area
  of their own: they show the kit's parts.
- A page that Rust draws with no file (Video, Voice, the pause menu's Game
  Setup) is a node with no picture, and says so.
- A node's picture is the screen's real one, asked for while the node is in
  sight. The pointer over it shows it large.
- A node can be dragged. **Tidy** puts it back.

| To do | Press |
|---|---|
| Pick a screen, here and in the tree | Click it |
| Open it in Design | Double click it |
| Walk along the links | The arrows: right to what it opens first, left to what opens it, up and down to the next one there |
| See what is picked, or the whole map | F |
| Go to a screen by name, in any area | Type in the search, then Return for each next one |
| See what a link is | Click its line, or its dot |

Choosing a button in Properties keeps its source selected. The row shows
the press and leads to its evidence, condition and destination preview.
Use the arrow, **Go where it goes** or the destination picture to follow it.
For an editable game link, the package and when the change applies are below.
Use `menus.set` with `view` set to `flow`, the menu's `screen` and the
`button` from `flow.graph` to inspect a branch directly. The second row
of Settings is `row.1`. A null button clears the inspection.

## The ways between two screens

Pick one screen, then another with Shift. The way with the fewest presses is
lit and its names stand over the map; Properties lists the others, the
shortest first, with every press of the one that is on. **Walk it** plays the
way in the workspace's preview, each screen with its own opening and closing.

A way goes through a screen once. B back to a screen that opened it is a step
too, when no button goes there. A search that finds more than it lists says so
(`paths::between`).

## Sending a button elsewhere

A line that a file holds can be dragged from its dot to another screen of
ours, and so can seven of the game's own. Let go over nothing, or press **Send it elsewhere** in Properties, and a
list of the screens it can go to opens. The edit is a step of Undo and is saved
in the screen's file, in `content/ui/links.yaml` or in a package
(`EditAction::SetOpen`).
Return in the search field chooses the first matching destination. When a
row has keyboard focus, Return chooses that row.
Undo and Save are of the link while it was the last edit, whichever screen is
shown (`App::ui_sink`).

| Link | Can it be sent elsewhere |
|---|---|
| An entry of `links:`, and each condition of it | Yes, to a screen the game can open from there ([ui-screens.md](../../../extensions/game/ui-screens.md#links)). Another says what it needs |
| A settings row's `open:` | Yes, to a menu with a file |
| The object menu's `open:` | Yes, between its two pages |
| A sample's, or a made screen's | Yes, to any screen of ours |
| A Forge property's | No: its page shows that property alone |
| `picker`, `keyboard` and `act` | No: Rust does them by those names |
| What our Rust opens | No: Properties says why, and names the file |
| Xbox Live, Split screen, System link and Settings on the main menu, Settings' two rows, OptiMatch | Yes, by a package: see below |
| Another of the game's | No: the game's code names the screen, and no tag holds it. Those that were read say what stops them |

The list's first row makes a new screen by the title that is typed. The game
has no code for one, so only samples and other made screens can open it. It is
written at once (`made::make`), and Undo takes back the link to it, not the
file.

### A button of the game's

The game sends these elsewhere while a package that says so is on
([ui-game-buttons.md](../../../extensions/game/ui-game-buttons.md)). The line is
kept in the `links.yaml` of the package edits go to, Unsorted when none is
chosen (`App::ui_links_home`); a look at the map makes no package. An edit that
is not saved stays with the package it was made for.

A line that is sent is blue, and **Send it where the game does** takes it out
of the package. The game reads its packages as it starts, so a saved line shows
in the next game.

## In the game

**Open it in the game** opens a screen in the game that runs, with its file as
it is edited here, saved or not: on a line it is the screen the line goes to.
The screen opens as a press would open it, for player one
(`play::menu_open`: the game's `ui.reload`, then its `ui.open`). What the game
says is in the log.

| It is off | Why |
|---|---|
| No game is paired, or it is loading | Nothing to open it in |
| The game is in a level | A screen opens on the main menu |
| A screen that needs what the press before it gets ready | It would open with nothing in it. It says what it needs |
| One of the game's own, but for Settings, Player profiles and Game variants | The press that opens it sets it up |
| Forge's pages and the pause menu's | They open while a match is played |

## Checks

| Finding | What it is |
|---|---|
| Goes to a screen that isn't there | A file or a table names a screen there is none of |
| Nothing opens it | It can't be come to from the start of the game or from any moment of it. Samples are left out |
| No way back | B does nothing on it and no button leaves it |
| Not known where it goes | An open end |

## Export

**As a picture** writes what is unfolded as an SVG, with names and lines and
without the game's pictures. **As JSON** writes what `flow.graph` answers.

## API

`flow.graph {area?}`, `flow.path {from, to, most?}`, `flow.check`,
`flow.link {from, button, to | new}` and `flow.open {screen?}`
([agent-api-extensions.md](../agent-api/agent-api-extensions.md)). `flow.link`
makes the edit the drag makes, and `flow.open` is **Open it in the game**.

## In the browser

The map, the ways, the checks and the exports are the same; an export is a
download. A link is set in the visitor's copy of the screen's file, and one of
the game's in the visitor's package. A new screen is refused with the reason: it
is a file of the checkout. No game runs beside the page to open a screen in.
