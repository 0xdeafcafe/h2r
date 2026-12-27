# Start

Status: Built. The page ick opens on: carry on with the last level, open or
make something, and what needs doing. Drawn in two states, in use and before a
disc is chosen.
Code: `crates/apps/studio/src/ui/screens/start/` (`side.rs` the left column, `levels.rs`, `waits.rs` what needs an answer, `disc.rs` the question where the disc is, `learn.rs` Learn and What's new), `crates/apps/studio/src/ui/kit/start.rs` (its parts), `crates/apps/studio/src/app/home_attention.rs`, `crates/apps/studio/src/app/restore.rs`; the splash: `crates/apps/studio/src/splash_window.rs`, `ui/splash.rs`, `ui/kit/splash.rs`. Tests: `ui/screens/start/tests.rs`, `headless/frame_sidebar_shots.rs`.
Switch: none.

```text
+-- 304 ---------+-----------------------------------------------------------+
| ick            | the ring                                              176  |
| the disc       | Levels   Learn   What's new                                |
| Start          +-------------------------------------------+---------------+
|  New, Open ... | last level, 356 x 200   name, what is     | Needs you 280 |
| Last open      |                         open, Carry on    |               |
|  documents     | Before that      172 x 97, four a row     | Running now   |
| [x] Show this  |                                           |               |
+----------------+-------------------------------------------+---------------+
```

It is a document tab like any other, first in the row, and ⌘1 brings it back.
It has no panes beside it but the Library, while that is asked for (⌘L).
What each row does and when it shows is in [home.md](../home.md#home).

| Size | Points |
|---|---|
| Left column | 304, 24 inside; 240 in a window under 1100 |
| The ring | 176 high, its tabs 32; 120 in a window under 620 high |
| Page edge, between columns | 24, 32 |
| Last level's picture, a recent one's | 356 by 200, 172 by 97, 16 apart |
| Needs you | 280 wide, a row 48; under the levels where they would have less than 520 |
| A link row | 24 |

## What each part does

| Part | Click | Else |
|---|---|---|
| Carry on | Opens the level with its unsaved changes, its tabs and its camera | The picture does the same. Hover shows the check |
| Only the level | Opens the level without the documents and the layout it had | |
| A level's picture | Opens it | Right click: open, show its files, take it off this list |
| Every level | The Open list | |
| New, Open | What can be made; the Open list | |
| Bring in | A file dialog | A file dropped anywhere on the window does the same |
| Connect a device | Devices | |
| Last open | Opens that document in its level | Hover card, as anywhere |
| Needs you | The button puts it right, or goes to it | |
| Running now | Opens Output | A level on its way can be stopped |
| Learn, What's new | The guide's pages and the changes on the web, the shortcuts | |
| Show this page | Off opens ick on the last level | |

Tab goes down the left column, then the level, the pictures and Needs you.

## States

| State | Shows |
|---|---|
| No disc | One question, a field a file can be dropped on, and what the disc folder holds |
| Reading a new disc | A bar in the place of the question, the count of maps read, and the first level's card as soon as it can open |
| Nothing opened before | Six levels to start with in the place of **Before that** |
| ick stopped by itself last time | "ick closed by accident. Your changes are here." with **Carry on** and **Start safe** |
| The last level's disc is gone | Why, **Carry on** off, and **Find it** |
| Text was left unsaved | Each string in Needs you with **Put back**, and one row for all of them |
| Nothing needs you | The column has only Running now; with neither the levels take its room |

## The splash

A window with no frame, 620 by 330, in the middle of the screen: Cortana
before the ring, the name, what is being read, the version and a bar at its
foot. It shows for a plain start while the disc is opened and the disc folder
is looked at, in the place of the main window, which comes up when it goes.

| | |
|---|---|
| Goes | when the first look is in, after 0.7 s at least and 8 s at most; at once on any key or click |
| Shows | the file being opened, then the first thing under way (`App::activity`) with how far it is |
| Is not shown | by a start that names what to open (`--map`, `--tool`, ...), by `--serve` and `--screenshot` |
| If it cannot open | the main window shows at once, and the reason is printed |

An agent that attaches while it shows can call and capture as usual: the main
window is there, only hidden.

## Calls

| For | Uses |
|---|---|
| Carry on | `get_started.read`, `get_started.continue` |
| Levels | `source.maps`, `source.open`, `maps.custom`, `doc.open` |
| Needs you | `get_started.read`, `problems.list`, `review.list`, `studio.update` |
| Running now | `job.list` |
| No disc | `content.sources`, `workspace.extract`, `content.install`, `imports.list` |
