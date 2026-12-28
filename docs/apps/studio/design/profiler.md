# Profiler

Status: Built, in the desktop window, but for what [its list](#not-in-it-yet)
names. How long the running game's frames take, what ran in one, and what
took the time, with recordings to hold it against.
Code: `crates/apps/studio/src/ui/screens/profiler/` (`Profiler`), `crates/apps/studio/src/app/profiler.rs`, `crates/apps/studio/src/play/profiler.rs`, `crates/apps/studio/src/api/profiler.rs`, `crates/tools/perf-recording/src/lib.rs`.
Tests: `ui::screens::profiler`, `app::profiler`, `api::profiler`, `crates/tools/perf-recording/src`.
Switch: none.

```text
 [Frames|Drawing|Memory] | rec sample | hold keep open look    good [Against last good] [60 fps]
+------------+--------------------------------------------------+--------------+
| Recordings | 58 fps   mean 17.1 (+0.9)   longest 41 ...       | Frame 48211  |
|  The game  | . . . . . . . . . . . . . . . . . . 60 fps, 16.7 |  Worked      |
|  Coag 2  * | ||||||||||||#||||||||||||||||||#|||| 120 fps, 8.3|  1 game tick |
|  Coag      | GPU ||||||||||||||||||||||||||||||||             |  Calls       |
|            |--------------------------------------------------|  Counts      |
|            | Game      [tick        ][round it ]              +--------------+
|            | Renderer  [draw   ][encode ][ wait  ]            | Hitches      |
|            |--------------------------------------------------| Beside       |
|            | [Threads|Systems|Steps|Calls|GPU|Crates]         |  Studio      |
|            | Name          ms a frame   was   change  longest |  The game    |
+------------+--------------------------------------------------+--------------+
```

It is Game > Inspect > Profiler. The game is read while the page shows, while a
recording is made and while a call asks for it, and at no other time: reading
costs the game a little of what it measures.

| Size | Points |
|---|---|
| Recordings | Initially 488 tall when Beside Studio is visible |
| The frames | 35% of the document, capped at 144 with a selection. 49% without a selection |
| The GPU's frames | Up to 84 |
| The threads of a picked frame | Up to 136, scrolls |
| Costs | Resizable lower pane, initially 264 |

## Frames

A bar is a frame, the newest at the right. Frame numbers run along the bottom
and guides mark 33.3, 16.7 and 8.3 ms. **Line** chooses the rate a gold bar
misses. A red bar is a **hitch**, twice as long as the frames before it and
8 ms longer. The strip has the last 30 seconds.

| Gesture | Does |
|---|---|
| Press a bar or drag along the strip | Holds the strip and opens the frame by thread |
| Press a bar of a thread | Names it in the **Frame** pane |
| Double click a call | Goes to the object it was given |
| Double click a cost | Goes to its longest frame |
| Right click a cost | Its longest frame, sort by owner, its object, its tag, Copy |
| Press a column's title | Sorts by it. A row with no number stays last |

The game says how long each part of a frame took and not when it began, so the
bars of a thread stand end to end. The page says so above them. A trace has the
starts, and its bars are where they ran.

The **Costs** pane shows what took the time and compares means across recordings. The toolbar names
the reference recording, and the comparison column uses the same name. A bar extends left
of zero when the cost fell and right when it rose. Every row uses the same
scale. A blank comparison means the reference lacks that measurement.
**Frame** shows a single frame, where the system times include their calls.
**Hitches** keeps its own history. **Beside Studio** sits below the
recording list when process readings are available. Drag the divider to
resize it or press the heading to fold it. The table shows the last reading
while the strip is held or a saved recording is open.

The lists start with the largest cost in milliseconds per frame.

| List | Holds | Comes from |
|---|---|---|
| Threads | The parts of the frame, by thread | `profile.capture`, `phases` |
| Systems | The systems of the game tick | `sim.ledger` |
| Steps | What the game's thread does round the tick | `profile.counters` |
| Calls | Calls and copies the systems made | `profile.capture`, the longest of each frame |
| GPU | The stages of the picture | `profile.gpu` |
| Crates | The crates of the build | Sampled functions, in a build made with `--features perf` |

A list with nothing in it says why.

## Drawing

One frame's passes, asked for with **Look at one frame**: draws, vertices,
triangles, and the formats of the pictures drawn with. A pass has the GPU's mean
for its stages beside it. Triangles are counted from what the draws were given,
so a strip's joins count too.

## Memory

The game's memory over time, its own counts, the bytes of the renderer's targets
and its threads, read once a second.

## Recordings

**Record** keeps every frame it is told of until it is pressed again, for two
minutes at most. **Keep these frames** keeps the strip. Both are in
`studio/profiler` in the app's folder, a file each (`.h2perf`), named after the
level.

| Part | Does |
|---|---|
| **Last good** | Makes the shown one what its level's others are held against |
| **Against** | Last good, nothing, or one of the list. Every mean and cost has the change beside it |
| **Open a recording** | A recording, a table of frames (`.csv`) or a trace (`.json`), from anywhere |
| **Open a bench** | The folder an `h2 lab bench` left |

A file opened from another folder is only looked at: nothing is copied, and
Delete only takes it off the list. Open a local recording before deleting it so
Undo can restore the recording, reference and selected frame. Undo retains the
last recording edit.

**Hitches** keeps the last 200 of the running game by themselves, each with what
ran in it, after the strip has moved on and between runs.

**Beside Studio** has what Studio, the game and the level renderer take of a
core and of memory, and the frame rate of those that have one.

## Not in it yet

These numbers do not exist. The page leaves them out and never guesses one.

| Number | What stands in its way |
|---|---|
| When a part of a frame began | `profile.capture` has lengths only. A trace (`H2_TIMELINE`) has starts |
| Which GPU frame belongs to which frame | The two are counted apart, so the GPU's strip stands by itself |
| All that ran in a tick | A frame lists its eight longest systems, calls, copies and waits. The lists by mean have all systems |
| Time by thread in one frame | `host.threads` is a mean over a second |
| Time by crate in every build | Only sampled functions have a crate. The ledger's owner is the game's code or ours |
| GPU time of an object, a material or a tag | A stage is timed as a whole |
| Bytes of a tag's pictures | The game counts all pictures together |
| The level renderer's frame time | It says how many frames it drew, not how long one took |
| The frames between two reads | A window ends before the next begins. The status bar counts those missed |

A costly pass leads to **Rendering**, where it can be switched off, and not to
the thing it drew: a draw has no name.

## States

| State | Shows |
|---|---|
| No game | **Find slow frames** with **Open a recording**. Pick a frame time limit on the right before playing |
| Waiting | "Waiting for the first frames". A held game has none |
| The game does not say | Its own words |
| No GPU times | Why, over the GPU's strip, which stands empty |
| Reading a recording | "Reading the recording" |
| The game ends | The strip stays, and a recording under way is kept |

## Keyboard

| Key | Does |
|---|---|
| ⌥⌘P | Opens the page |
| R | Records, and stops |
| S | Samples functions in the next recording |
| H | Holds the strip, lets it go on |
| K | Keeps these frames |
| O | Opens a recording |
| D | Looks at one frame's drawing |
| G | Makes the shown one the last good one |
| A | Against the last good one, or nothing |
| L | The next line: 30, 60, 120 fps |
| 1, 2, 3 | Frames, Drawing, Memory |
| C | The next list of costs |
| Left, Right, Home, End | Along the frames |
| Comma, full stop | The hitch before, the hitch after |
| J | Goes to the object the frame's costliest call was given |
| Esc | Lets the frame go, then the recording |
| F2, Delete | Rename and delete, in **Recordings** |
| Y | Undo the last recording edit in **Recordings** |
| Return | Open a recording or select the longest frame for the focused cost |
| Shift F10 | Open actions for the current row |

## Calls

`profiler.status`, `profiler.show`, `profiler.watch`, `profiler.frames`,
`profiler.frame`, `profiler.costs`, `profiler.hitches`, `profiler.drawing`,
`profiler.memory`, `profiler.record`, `profiler.stop`, `profiler.keep`,
`profiler.recordings`, `profiler.open`, `profiler.compare`, `profiler.good`,
`profiler.rename`, `profiler.delete`, `profiler.go`.

`profiler.show` sets all the page can be set to. `profiler.watch` reads the game
with no page open, and `profiler.open` answers the id the others take:

```sh
h2 studio profiler.watch '{"seconds":30}'
h2 studio profiler.costs '{"by":"system"}'
h2 studio profiler.open '{"path":"/tmp/bench"}'
h2 studio profiler.compare '{"recording":"live","against":"file:/tmp/bench"}'
```

What the game itself answers is in
[agent-api-render.md](../../../extensions/agent/agent-api-render.md). How long
Studio's own window takes is [`studio.perf`](../agent-api/agent-api-perf.md).
