# Studio screens

Every page uses the shell's docks and document. The last registrations
in `ui/screens/mod.rs` cover Structure, source items, Forge and documents
without their own screen (`ui/frame/docking.rs`).

Code: `crates/apps/studio/src/ui/shell/` (`Screen`, `Studio::screen`), screens in
`crates/apps/studio/src/ui/screens/`.
Switch: none.

One frame draws the window. A screen says what it has, and draws only what is
inside: never a window, a pane's title, a tab, a splitter or a bar.

```text
+--------+---+----------------------------------+----------+
| Left   | s | tools                    tools() | Right    |
| pane() | t +----------------------------------+          |
|        | r | document              document() +----------+
|        | i |                                  | Below    |
|        | p | strip()                          |          |
|        +---+----------------------------------+          |
|        | Foot                                 |          |
+--------+--------------------------------------+----------+
| hint                                       status()      |
+----------------------------------------------------------+
```

## The trait

| Method | Gives | Left out |
|---|---|---|
| `id` | the key its panes' places and sizes are kept under | needed |
| `shows` | whether it draws a `Page` (`app/shell/view.rs`), with what is open; one screen may draw several | needed |
| `document` | the middle, over all of `cx.room` | needed |
| `panes` | a `Pane` for each: id, name, icon, place, starting size, keys. Those of one place share it as tabs, in this order | no panes |
| `pane` | the content of the pane asked for, under its title | nothing drawn |
| `starts_on` | the pane in front at a place until another is picked | the first there |
| `note` | what a pane's tab says after its name: a count | the name alone |
| `bars` | which of the next two it has | neither |
| `tools` | the bar over the document: what can be done to it, left to right | not called |
| `strip` | the upright bar at the document's left: the tools the pointer can take in hand | not called |
| `status` | what the next press does, and cells of the [status bar](frame.md#the-status-bar) | nothing said |
| `beside` | whether a page of it can stand beside another document ([frame.md](frame.md#two-documents-at-once)), on the link `App::drawn_link` | it cannot, and says so |
| `rest` | the document in the half that is not in front: only seen, and changing nothing the front has | nothing drawn |
| `pressed` | what a status cell with `acts` does, called the frame after the press | nothing |

`Cx` is what each drawing method is handed:

| Field | Holds |
|---|---|
| `ui` | Dear ImGui, for the kit's calls. The cursor is at the room's top left |
| `room` | the size to fill, in points |
| `focused` | this part has the keyboard: pass it to a row's `selected` |
| `page` | the page in front |
| `app`, `actions` | the app, and the commands to run after the frame. A change to a document is an `Action`, so it is one undo step |
| `gpu` | for pictures and 3D views |
| `studio` | state shared across the window |
| `show_pane(id)` | brings one of the screen's panes in front |

The window's title, menus, toolbar (Back, Save, Undo, Play), document tabs and
status bar are the shell's. A screen adds nothing to them but `status`.

## Panes several screens have

Level, Library and Package stand beside every document. Each is one
`SharedPane` (`ui/shell/mod.rs`), listed in `shared()` in `ui/screens/mod.rs`,
which keeps its own scroll and search from one document to the next.

| Method | Gives |
|---|---|
| `pane` | its id, name, icon, place and size. No screen has a pane of the same id |
| `beside` | whether it stands beside a page |
| `note` | what its tab says after its name |
| `draw` | its content, under its title |

At the left they come after the Level pane or the screen's own, and stand beside
a page with no screen too. The window's own panes (Problems, Output, Changes, Limits, Review, Console) come
last at the foot of every page ([Docking](frame.md#docking)).

A pane's `place` and size are where it starts. The user can move, size, close
or put it away, and the shell keeps that for each screen's `id`: `cx.show_pane`
brings one back wherever it is.

## Adding a screen

`ui/screens/shortcuts.rs` is the smallest whole one: a list, a pane that
narrows it, a tool, a status line and its tests.

1. Write `ui/screens/<name>.rs` with a struct that holds the screen's own
   state, and `impl Screen` for it.
2. Add it to `all()` in `ui/screens/mod.rs`, to the browser build's too when
   it names only what that build has
   ([viewport-desk.md](../studio-web/viewport-desk.md#the-shell)).
3. Delete the old panel: its file, its field on `Studio`, its arm in
   `ui/frame.rs` or `ui/tool_pages.rs`, and its line in
   `ui/kit/raw_counts.txt` and `ui/kit/untold_counts.txt`. Move its tests to
   the screen.
4. Correct the docs that describe the page.

## The World's tools

The World (`ui/screens/world/`) has one tool in hand (`App::world_tool`). Each
is a `Hand` in `hand.rs`; the strip shows those of `hand::all()` in the order
of `WorldTool::ALL`, so a tool that is not written has no button.

| Method | Gives | Left out |
|---|---|---|
| `tool`, `icon`, `name`, `does` | which `WorldTool` it is, and its button and tooltip | needed |
| `options` | its part of the bar over the picture, up to `cx.room[0]` | an empty bar |
| `panes`, `pane` | its panes. The first at the right is in front when it is taken | Properties |
| `facts` | the chip at the picture's foot: a name, and what is said of it | no chip |
| `status`, `pressed` | what the next press does, and cells | needed; nothing |
| `has_others`, `others` | the fly-out behind the corner mark, as `MenuRow`s | none |
| `taken`, `put_away`, `frame`, `drawn` | what the picture keeps: arm it, put it down, each frame before the picture and after it | nothing |
| `arms` | the tag it has armed the picture with itself, so that this does not take Place | none |

1. Write `ui/screens/world/<tool>.rs` with a struct and `impl Hand`, and add it
   to `hand::all()`.
2. Its key is the `Command::Take` row in `app/shortcuts.rs`.
3. Whether it can be taken, and why not, is `App::world_tool_off`.

Work that is no tool's (block-out, Firefight, Siege, a playtest) is an
`Aside` of `ui/screens/world/aside.rs`: a pane that is there while it is in
front, whatever tool is in hand. When Physics or the block-out is put away
from the front, another that is still there takes its place.

What Place, Sound and Decal put down is `app.world.piece`: `tag:<class>:<path>`, or
`kind:<block>` for a new entry of a block (`world_tool::block_piece`). The
list of pieces is `world::pieces::draw`.

`world.tool` takes a tool as its button does and reads what is in hand, with
every written tool, its key and why it is off
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

`app.world.structure` says the structure is what is worked on
(`App::work_on_structure`): only then does a press pick the ground, a wall or a
built-in piece ([world-pick.md](world-pick.md)). The Structure row of the Level
pane turns it, a cell of the status bar shows it, and it ends with Escape or
with a tool that does not arrange.

Properties (`world/properties.rs`) is about what is selected:

| Selected | Shows |
|---|---|
| nothing | the level: its name, what players are shown of it, its game types and how near its limits it is, then its parts, what is in it and its file ([design/world.md](design/world.md#select)) |
| a piece picked in the picture | what it is, its material as a tag field, and its buttons |
| placements, one or several | their shared fields, where they stand, when they come back, their game types and what the running game says of them ([editor-scenario.md](editor-scenario.md#properties)) |
| a trigger volume | its box, and what uses it |
| a picked face or pixel | the hit in the Inspect pane beside the picture |

## Rules and limits

- Everything is drawn with `ui::kit` ([component-kit.md](component-kit.md)).
  `raw::screens_draw_through_the_kit` fails on a raw call in a new file.
- Every feature of the old page is still reachable, and by keyboard alone.
- No file access, thread or platform call in a screen: it also runs in the
  browser build. Work of that kind is the app's.
- A pane that has nothing to do with what is open is left out of `panes`. One
  that is only empty stays, and says what it is for (`feedback::empty`).
- A pane's content scrolls by itself when it is taller than the pane. One with
  a fixed head draws its own `touch::scroll` under it, `cx.room` less the head
  (`touch::still` for a sheet that pans in its own way).
- A document narrower than 352 points or lower than 160 is never made: the
  panes give way first.
- Tests find a screen's parts by window: `screen-<id>` is the document,
  `pane-<id>-<pane>` a pane, `tools-<id>` and `strip-<id>` its bars and `##status-row` the
  status bar, as in `pane-shortcuts-places>###place-all`.

## Evidence

- `[code]` `ui/shell/places.rs` tests the rectangles; `ui/screens/shortcuts.rs`
  tests the example through a headless window.
