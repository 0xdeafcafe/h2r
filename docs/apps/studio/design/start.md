# Home

Status: Built. The page ick opens on: where you were, the ways in, what needs
you and what can be made. Drawn in three states: in use, before a disc is
chosen, and after something went wrong.
Code: `crates/apps/studio/src/ui/screens/home/` (`page.rs` puts the columns beside one another, `left.rs` the ways in, `was.rs` where you were, `disc.rs` the question where the disc is, `waits.rs` the right column, `parts.rs` the steps and the cards, `levels.rs`, `browser.rs` the page in a browser), `crates/apps/studio/src/ui/kit/start.rs` (its parts), `crates/apps/studio/src/ui/guide.rs` (the ten topics, the steps and the news), `crates/apps/studio/src/app/work.rs` (what was open), `crates/apps/studio/src/app/home_attention.rs`, `crates/apps/studio/src/app/restore.rs`; the splash: `crates/apps/studio/src/splash_window.rs`, `ui/splash.rs`, `ui/kit/splash.rs`. Tests: `ui/screens/home/tests.rs`, `app/work_tests.rs`, `headless/frame_sidebar_shots.rs`.
Switch: none.

```text
+-- LEFT --------+--------------------------------------------+-- RIGHT ------+
| New         ⌘N | Where you were   [All Levels Tags ...] [ ] | Needs you   5 |
|  Level ...     |  248 x 140   what it is, what was changed  |  what, button |
| Open        ⌘O |              Carry on   Only the level     |               |
|  A level ...   |  row  row  row            34 more          | Running now 1 |
| Read           +--------------------------------------------+               |
|  The guide ... | Getting started           steps, Open      |               |
|                |  ten cards, five across                    | What's new    |
| disc    Games  |                                            |               |
+----------------+--------------------------------------------+---------------+
```

It is a document tab like any other, first in the row, and ⌘1 brings it back.
It has no panes beside it but the Library, while that is asked for (⌘L).
What each row does and when it shows is in [home.md](../home.md#home).

| Size | Points |
|---|---|
| The two outer columns | 240 and 304 including their dividers. Each scrolls independently |
| Bands and links | Bands are 28 high. The left links are 24 high, with a 16 icon at 12 and text at 36. Shortcuts end 12 from the right |
| Under 1000 wide | The right column goes under the middle one |
| What to carry on with | A 248 by 140 picture inset 12, then a 16 gap. The title, last visit and up to three lines of changes stand over the buttons. The words move below the picture in a narrow pane |
| Getting started cards | Five across where they fit, else as many as show their words whole, with a picture 46 square before a card fewer. Four at 1440 with the Library out. Cards are 62 high with 8 around the grid and 4 between cards. A 56 by 46 picture sits 8 from the words |
| A row of the list | 40 high, seven before **N more**. A 48 by 28 thumbnail, name over kind, changes, place (104) and time (88). The time stays on the right |
| The search over the list | 180, down to 72 |
| The foot of the left column | 65 high at the bottom, or below the links in a short window |

## What each part does

| Part | Press | Else |
|---|---|---|
| Carry on | Opens what was open with its unsaved changes, its tabs and its camera | The picture does the same |
| Only the level | Opens the level without the documents and the layout it had | |
| A row | Picks it, and the top tells of it | Twice, Return or `1` to `5` opens it; Delete takes it off; right click has the rest |
| New | Starts one | ⌘N opens the whole list |
| Open | A level (⌘O), anything by name, a package, a file, a device | A file dropped anywhere on the window does what **A file from this computer** does |
| A card of what can be made | [Getting started](guide.md#getting-started) with it picked | A kit icon stands in for a missing render |
| Getting started | Progress through the four steps until all four are complete | **Open** opens [the guide](guide.md) |
| Needs you | The button puts it right, or goes to it | A second, quieter answer under it |
| Running now | Goes to where it runs | The cross stops a level on its way |
| What's new | **Show me** opens it here, **Read** its page of the guide | **All of it** opens the change list |

Up and Down go through the list. Tab goes down the left column, then the
middle one and the right one. Every key of the page is in the table of
shortcuts under **Home**.

## States

| State | Shows |
|---|---|
| No disc | The first step opens with a path field and **Choose…** for a file or folder. Discovered games appear below it. A valid path adds **Use it**. Good to know at the right. What needs a level is off in the left column and says why |
| Reading a new disc | The progress bar replaces the question. The first available level has an Open button. **Later** leaves it reading |
| Nothing opened before | Up to three starter levels with 132 by 74 pictures, then Getting started |
| One recent level | The full picture, the last visit and the buttons. No row repeats it |
| ick stopped by itself last time | "ick stopped before you closed it", with **Carry on** and **Start safe** |
| The last level's disc is gone | What is not where it was, and **Find it** |
| The list has nothing of what was asked | One line and one button: everything, or a search of every level and tag |
| Text was left unsaved | Each string in Needs you with **Put back**, and one row for all of them |
| Nothing needs you | The section is not there |

In a browser the same columns hold the disc or folder picker, the open
level with **Carry on**, and the Getting started cards. **Choose…** in the
first step offers disc images, game folders, map files and packages.
**Browse levels**
goes to the disc's levels on the same page. Maps made in the browser have
their own list. **Delete…** names the selected level in a confirmation
dialog. **Keep it** or Escape leaves the level in the list.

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
| The list | `get_started.read` (`work`), `get_started.open`, `get_started.forget` |
| Levels | `source.maps`, `source.open`, `maps.custom`, `doc.open` |
| Needs you | `get_started.read`, `problems.list`, `review.list`, `studio.update` |
| Running now | `job.list` |
| No disc | `content.sources`, `workspace.extract`, `content.install`, `imports.list` |
