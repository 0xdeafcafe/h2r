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
|  The guide ... | Getting started           steps, All of it |               |
|                |  what do you want to make? ten cards       | What's new    |
| disc    Games  |                                            |               |
+----------------+--------------------------------------------+---------------+
```

It is a document tab like any other, first in the row, and ⌘1 brings it back.
It has no panes beside it but the Library, while that is asked for (⌘L).
What each row does and when it shows is in [home.md](../home.md#home).

| Size | Points |
|---|---|
| The two outer columns | A pane's (`size::LEFT`, `size::RIGHT`), each scrolling on its own |
| Under 1000 wide | The right column goes under the middle one |
| What to carry on with | A picture up to 248 by 140, its words beside it where they have room |
| Getting started cards | Five across where they fit, two in the narrower column. Each card has one name line, one caption line and the same picture size |
| A row of the list | `start::WAS`, 22 high, seven before **N more**. The time stays on the right. Hover for the kind and details |
| The search over the list | 180, down to 72 |
| The foot of the left column | At the bottom, or under the rest where the column is too low |

## What each part does

| Part | Press | Else |
|---|---|---|
| Carry on | Opens what was open with its unsaved changes, its tabs and its camera | The picture does the same |
| Only the level | Opens the level without the documents and the layout it had | |
| A row | Picks it, and the top tells of it | Twice, Return or `1` to `5` opens it; Delete takes it off; right click has the rest |
| New | Starts one | ⌘N opens the whole list |
| Open | A level (⌘O), anything by name, a package, a file, a device | A file dropped anywhere on the window does what **A file from this computer** does |
| A card of what can be made | [Getting started](guide.md#getting-started) with it picked | Its picture comes from the disc or the kit |
| Getting started | What is left to do of the four steps | **Open** opens [the guide](guide.md) |
| Needs you | The button puts it right, or goes to it | A second, quieter answer under it |
| Running now | Goes to where it runs | The cross stops a level on its way |
| What's new | **Show me** opens it here, **Read** its page of the guide | The dot goes with a look |

Up and Down go through the list. Tab goes down the left column, then the
middle one and the right one. Every key of the page is in the table of
shortcuts under **Home**.

## States

| State | Shows |
|---|---|
| No disc | The four steps with the first of them open: a field a file can be dropped on, the two buttons, and what the disc folder holds. Good to know at the right. What needs a level is off in the left column and says why |
| Reading a new disc | How far it is in the place of the question, and a level's picture as soon as it can open. **Later** leaves it reading |
| Nothing opened before | Getting started with larger pictures, then up to three levels to start with |
| ick stopped by itself last time | "ick stopped before you closed it", with **Carry on** and **Start safe** |
| The last level's disc is gone | What is not where it was, and **Find it** |
| The list has nothing of what was asked | One line and one button: everything, or a search of every level and tag |
| Text was left unsaved | Each string in Needs you with **Put back**, and one row for all of them |
| Nothing needs you | The section is not there |

In a browser the same columns hold the disc or folder picker, the open
level with **Carry on**, and the Getting started cards. **Browse levels**
goes to the disc's levels on the same page. Maps made in the browser have
their own list.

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
