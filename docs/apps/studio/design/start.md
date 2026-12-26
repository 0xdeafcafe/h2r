# Start

Status: Planned. The page ick opens on: carry on with the last level, open or
make something, and what needs doing. Drawn in two states, in use and before a
disc is chosen.
Code: `crates/apps/studio/src/ui/workspace/get_started.rs`, `crates/apps/studio/src/app/home_attention.rs`, `crates/apps/studio/src/app/restore.rs`.
Switch: none.

```text
+-- 304 ---------+-----------------------------------------------------------+
| ick            | the ring                                              176  |
| the disc       | Levels   Learn   What's new                                |
| Start          +-------------------------------------------+---------------+
|  New, Open ... | last level, 356 x 200   name, what is     | Needs you 280 |
| Last open      |                         unsaved, Carry on |               |
|  documents     | Before that      172 x 97, four a row     | Running now   |
| [x] Show this  |                                           |               |
+----------------+-------------------------------------------+---------------+
```

Start has no panes beside it. It is a document tab like any other, first in
the row, and ⌘1 brings it back.

| Size | Points |
|---|---|
| Left column | 304, 24 inside |
| The ring | 176 high, its tabs 32 |
| Page edge, between columns | 24, 32 |
| Last level's picture, a recent one's | 356 by 200, 172 by 97, 16 apart |
| Needs you | 280 wide, a row 48 |
| A link row | 24 |

## What each part does

| Part | Click | Else |
|---|---|---|
| Carry on | Opens the level with its unsaved changes, its tabs and its camera | Return. Hover shows what will open |
| Open as on the disc | Opens the level with no package | |
| A level's picture | Opens it | Right click: open as on the disc, play it, show its files, take it off this list. Drag onto the tabs opens it behind |
| Every level | The Open dialog | |
| New, Open | Their dialogs | |
| Bring in | A file dialog, then **Bring in** | A file dropped anywhere on the page does the same |
| Connect a device | The Pair dialog | |
| Last open | Opens that document in its level | Hover card, as anywhere |
| Needs you | The button puts it right, or goes to it | Right click: not now |
| Running now | Opens Output on that job | |
| Learn, What's new | Lists of short pages, each a **Reading** tab | |
| Show this page | Off opens ick on the last level | |

Tab goes down the left column, then the level, the pictures and Needs you.
Arrows move in the pictures.

## States

| State | Shows |
|---|---|
| No disc | One question, a drop box and what was found on this Mac. New and Open are grey |
| Reading a new disc | A bar in the place of the question, the count of tags, and Coagulation's card as soon as it can open |
| Nothing opened before | Six levels to start with in the place of **Before that** |
| ick stopped by itself last time | **Carry on** says "ick closed by accident. Your changes are here." **Open as on the disc** is the safe way in |
| The last level is gone | Its picture stays, with "halo2.iso is not where it was" and **Find it** |
| Text was left unsaved | A row in Needs you: "4 strings were not saved" and **Put back** |
| Nothing needs you | The column has only Running now, or is empty |

## Calls

| For | Uses |
|---|---|
| Carry on | `get_started.read`, `get_started.continue` |
| Levels | `source.maps`, `source.open`, `maps.custom`, `doc.open` |
| Needs you | `get_started.read`, `problems.list`, `review.list`, `studio.update` |
| Running now | `job.list` |
| No disc | `content.sources`, `content.install`, `imports.list` |
