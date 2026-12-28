# Guilty Spark, who helps

343 Guilty Spark hovers in the corner of the page. He gives a hint when its
moment comes, says what went wrong, answers what he is asked and guides
somebody through it one step at a time, with his beam on the real control.

| Part | Where |
|---|---|
| How he moves, his eye, the beam, the stand-in ball | `crates/tools/spark-motion` |
| All his words, the hints, the ready-made walks, when a hint may come | `crates/tools/spark-guide` |
| What he says now, the walk under way, the person's choices | `crates/apps/studio/src/app/spark.rs` |
| His model, read from the person's Halo 1 | `crates/apps/studio/src/app/spark_model.rs` |
| His place, his box and its buttons | `crates/apps/studio/src/ui/spark.rs` |
| His picture and the beam on the window | `crates/apps/studio/src/ui/kit/spark.rs` |
| What is on screen | `crates/apps/studio/src/ui/kit/pointed.rs` |

## His model

`App::spark_model` reads the render model `characters\monitor\monitor` and
its base maps from the Halo 1 that is open, else one ick found, else
`$H1_ISO` or `$H1_MAP_DIR`, on a thread of its own the first time he is
drawn. The levels looked in are c10, c20, c40, d20 and d40. It stays in
memory: no model, texture or picture of him is written, bundled or sent.

It is drawn on a clear picture by `scenario_edit::native_view::preview::Ghost`
and only when he has turned. The light in his eye is drawn over it, so it can
narrow, flicker and go red. The model's reflection and glow maps are not used.

With no Halo 1, or none that has him, he is a plain ball with an eye made of
numbers (`spark_motion::monitor::ball`), and Settings says why.

## How he moves

`spark_motion::Body` takes where he should be, what he looks at and his mood,
and gives a pose. It has no clock and no chance in it: the same steps give the
same pose. He bobs and drifts, leans into turns, and flies to his place.

- He looks at the control he means, else at the pointer when it is near, else
  at the person.
- He moves at 30 frames a second at most (`perf::keep_slow`), and only in a
  window that is in front. He settles and then asks for no frames.
- The system's Reduce Motion holds him still.
- `ui.spark` in the profiler is what he costs a frame.

## The beam

`spark_motion::beam::shine` gives a soft blue cone, a bright core that
shimmers, motes that drift in it and a pool where it lands. The outline round
the control is the link colour. It is worked out each frame from where the
control is, so it follows one that moves or scrolls. Before he points, the
page, pane or fold it is in is brought to the front.

## Hints

There are 24, each with a page, a moment and one button
(`spark_guide::lines::HINTS`). One that shines on a control is due only while
that control is on the page and on. A hint comes once. None comes over a
dialog, or while somebody types, drags, plays or makes a video
(`spark_guide::pace::Busy`). Escape or one press puts it away.

He also says when a script did not compile, a save failed or the game
stopped: plainly, with the program's own reason.

## Asking him

Press him, or **Help > Guilty Spark** (Shift+F1).

- With the person's own Claude or Codex connected
  ([assistant.md](assistant.md)), the question goes to a conversation of its
  own with his manner, six examples and the names of the controls on the page.
  No picture or sound goes. An answer that ends in a `steps` block is followed
  as a walk.
- Without one, a ready-made walk is found by the question's words
  (`spark_guide::ask`), 12 in all. Else he gives the guide's page and how to
  connect an assistant.

A step waits until the person has really done it: the control was pressed or
typed in, something changed, a page opened or a control showed. **Back**,
**Skip** and **Stop** are always there. **Do it for me** runs the step's
command, where it has one.

## What is on screen

Every part of the kit offers a tooltip, and `kit::tips::offer` is where its
name, place and state are recorded. A control's id is its window and its name,
such as `strip/ground`. The level's picture is `level/the-level`.

## The API

| Method | Does |
|---|---|
| `spark.look` | The controls on screen: id, name, what each does, why one is off |
| `spark.show` | Shines on `control` and says `words`; `step`, `of` and `done_when` are optional |
| `spark.say` | Says `words`, with nothing to point at |
| `spark.state` | What he says and points at, and whether the last `spark.show` was done |
| `spark.stop` | Puts his box and his beam away |

An id that is not on screen is refused with the nearest ones. It is never
guessed.

## His words

All of them are in `crates/tools/spark-guide/src/lines.rs` and are ick's own:
no line of a game is in it. The useful thing comes first and is exact, the jab
is at most half a sentence, and it is never about the person. Where work could
be lost he is plain. A test holds each line to 170 letters.

## Settings

Settings > Assistant > Guilty Spark: when he speaks, how often, whether he
points, whether questions go to the person's assistant, and all 24 hints.
They are kept in `<data>/studio/spark.json`.
