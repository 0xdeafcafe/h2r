# Running game

Status: Built, in the desktop window.
What the running game says of itself: the objects alive in it, the passes of
its picture, its session and what it holds in memory. It is never the open
scenario.
Code: `crates/apps/studio/src/ui/screens/running/` (`Running`), `crates/apps/studio/src/play/engine/live.rs` (`Live`), `crates/apps/studio/src/play/render_passes.rs`, `crates/apps/studio/src/api/bench.rs`.
Tests: `ui::screens::running`, `play::engine::live`.
Switch: none.

```text
 [Objects|Rendering] | hold  < >                                  [ Find objects ]
+----------------+---------------------------------------------+----------------+
| Session        | rifle  [Go to it] [Open its tag] [Let it go]| Properties     |
| v Level        |          Tag preview from the disc          | v weapon.2     |
|   Ascension    | Object     Kind    ID        Position  Team | Pos  1, 2, 3.5 |
| v Process      | rifle      weapon  weapon.2  1, 2, 3.5    0 | Team         0 |
|   60.0 fps     +---------------------------------------------+----------------+
| v Game code    | Memory  Timing                              | Rendering      |
| v Players  2   | Process | Data arrays | On the GPU           |                |
+----------------+---------------------------------------------+----------------+
```

Game > Inspect has a row for each of its three page keys. They share one tab.

| Key | Opens |
|---|---|
| `objects` | The objects, with **Memory** in front below |
| `rendering` | The passes, with **Timing** in front below |
| `session` | The objects, with the **Session** pane in front |

**Memory** and **Timing** share a lower pane that starts 206 points high.
The **Passes** tab opens the **Rendering** pane beside the object table.

A part is read about once a second while it is drawn, and at no other time
([the reads](../frame-world.md#engine-pages)).

With no game too, the **Session** pane has **Mission without a picture**: a
campaign level run out of sight, its pace, and a look at it in the World, once
or one after another. **Put something in it** has the rows for a squad, the
picked object and a shot
([playtest.md](../playtest.md#a-campaign-level-with-no-picture)).

## Edits for the game

The **Edits for the game** pane lists what the game holds and what waits
for it. It opens from the command pane or from an issue about sending
edits. **Send**, **Reload level** and **Respawn** apply the edits according
to what they need. **Reload level** sits at the right of the toolbar. The
pane also holds the game's settings, host-only
confirmation and the two choices for a conflict. The unsaved-edits link
opens the package that gets your saves.

## With no game

The document offers one way to start or connect. Session names the level open
in Studio, if any. Properties offers filters that apply as soon as the game
connects. The Memory tabs describe the readings available during play.

| Then | Says | Button |
|---|---|---|
| No game, a level is open | Inspect this level in play | **Start the game** |
| No game, no level | Inspect a running game | **Choose a game** on this Mac or another device |
| A game is starting for something | What for ([level-view.md](../level-view.md#what-needs-the-game)) | |
| A game is starting | The step it is at | |
| Starting failed | What failed and why | **Start the game** or **Choose a game** |
| It was asked a moment ago | Waiting for the game to answer | |
| It has not answered for 3 s | For how many seconds it has not | **Choose a game** |
| It is busy with a level | The game is loading, and for how long it has been asked | **Choose a game** |
| It has said nothing at all for 60 s | For how many seconds it has not answered, and that it has most likely stopped | **Choose a game**, or Restart in the bar |
| It answered with a failure | The game does not answer, and why | **Choose a game** |

What was read stays on the page when the game stops answering, with its age
over it, and after 60 s with **Choose a game** beside it.

What the page and each pane say of the game has one line at their top, which is
empty the rest of the time, and nothing the game answers moves a button
([the rule](../component-kit.md#what-follows-the-running-game)). The buttons of
the selected object sit above its preview and the object table.

## While it loads a level

A game that loads a level is slow to answer, which is nothing wrong. Each part
keeps the last value the game gave for it, and **The game is loading: read 6 s
ago** stands over them. The age is that of the last read with nothing left out.

A game that says it is loading is said to load for as long as it says so. One
that says nothing at all is taken to be loading for 60 s (`HUNG`). After that
the page says **The game has not answered for 61 s**.

A line comes once the game has given its value: there are no dashes. A call that
fails with no load under way is said as a warning, without the call's name or the
system's code; the Log has the raw text (`plain::told`). What the game does not
offer is named by what it would have said, as in "This game does not say which
process it is".

## Objects

A live object picked in World or opened through `chain.open` opens this same
table. The Game view of a tag filters it by tag name and keeps the selected
object. Back returns to the previous tag view. A placement opens its live
object. Surface and pixel picks stay in the World's **Inspect** pane.

A page of 250 of the game's own table. **Find objects** looks through all of
them: a word that names a kind (`weapon`, `vehicle`) keeps that kind, the other
words are looked for in the tags' names. A column's title sorts the page that is
shown, and a row with nothing in the column stays last.

The object that is picked stays picked through searches and pages, and Properties
shows the object's main fields, its tag and **More properties** for further
readings. When available, a preview of its tag from
the disc appears above the list. Picking an object leaves the camera still. If the
object leaves, its last reading stays labelled until the selection, level or
paired game changes.

Memory below the table switches between the process, data arrays and GPU.
An array has a usage bar only when the game reports its capacity.

## Rendering

Beside Objects, **Rendering** shows which groups were requested and what
ran in the last frame. Select Rendering to see the full tree and Timing
for mean, 95th percentile and maximum frame and phase times.

The passes in the order they are drawn, each with how it stands and why it was
not drawn. Leaving one out changes the game's view of its frame and nothing
else: no package, no tag, nothing of the simulation. A pass the game draws
nothing without has no switches. A game that has drawn no frame since it was
asked lists its groups alone.

## Keys

| Key | Does |
|---|---|
| 1, 2, 3 | Objects, Rendering, the Session pane |
| Up, Down | The object or the pass beside the picked one |
| F | Find objects |
| Comma, full stop | The 250 objects before, after |
| H | Hold: stops the read once a second and keeps what is shown |
| J, Enter | Goes to the object in the World |
| T | Opens the tag it was made from |
| O, S | Leaves the pass out, draws it alone. Again puts it back. Enter is O |
| R | Draws every pass |
| Y | Undoes a pass change or reset in this session |
| C | Copies the id the agent API knows it by |
| Esc | Lets the picked one go |

A right click, or Shift F10, has the same on a row.

## For agents

`engine.live` reads and works Session, Rendering and Objects, `bench.engine`
the passes and the timing
([agent API](../agent-api/agent-api-workspace.md)). An agent and the page see
the same numbers.
