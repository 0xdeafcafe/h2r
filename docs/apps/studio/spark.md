# Guilty Spark, who helps

343 Guilty Spark lives in the corner of the window. He comes out to give a hint
when its moment comes, to say what went wrong, to answer what he is asked and to
guide somebody through it one step at a time, hovering beside the real control,
and goes home after.

| Part | Where |
|---|---|
| How he moves, where he and his box go, the way in and out of his place, the beam, his pulse, when he makes a sound | `crates/tools/spark-motion` |
| How he looks, the stand-in ball, the layer he floats on | `crates/tools/spark-portrait` |
| All his words, the hints, the ready-made walks, when a hint may come, which page asks where his answers come from | `crates/tools/spark-guide` |
| What he finds in the guide, with no AI | `crates/apps/studio/src/app/guide/search.rs`, what there is to find in `guide/index.rs` |
| What he says now, the walk under way, the person's choices | `crates/apps/studio/src/app/spark.rs` |
| Which AI can answer for him, and getting one ready | `crates/apps/studio/src/app/spark/meets.rs`, `crates/apps/studio/src/ui/spark/meets.rs` |
| His model, read from the person's Halo 1, else from Halo 2 | `crates/apps/studio/src/app/spark_model.rs`, `spark_model/halo2.rs` |
| His sound, from there too | `crates/apps/studio/src/app/spark_sound.rs` |
| His box and its buttons, his place in the status bar and its menu, when he is drawn | `crates/apps/studio/src/ui/spark.rs` |
| His picture and the beam on the window | `crates/apps/studio/src/ui/kit/spark.rs` |
| The frames in which only he is drawn | `Win::float` in `crates/apps/studio/src/main.rs` |
| What is on screen | `crates/apps/studio/src/ui/kit/pointed.rs` |

## His place in the corner

The last cell of the status bar, against the window's edge, is his
(`status-spark`, `Studio::spark_cell`, `kit::bar::seat`): 32 wide, on every
page, in every colour of the bar and however narrow the window is. The other
cells are fitted before it, so none takes its room.

| Picture | When |
|---|---|
| `Icon::SparkIn`, filled, with his eye | He is in: put away, or nobody has to do with him |
| `Icon::SparkOut`, the outline alone | He is out |

| What is done | What it does |
|---|---|
| One press, or Return on it, while he is out | Puts him away: he keeps quiet, now and at the next start |
| The same while he is in, or looks out | He comes out and listens. Put away, he is back to the choice there was before (`Choices::before`) |
| The pointer comes within 70 points of it | He looks out of it, small, and looks at the pointer. Pressed there he comes out and listens |
| A right click, or the menu key | The three choices of **He speaks** in Settings (`lines::SPEAKS`, one list for both), **Ask him…** and **Settings for Guilty Spark** |

- Put away he gives no hint and opens no box for an error. Errors keep their
  own cell in the status bar and their line in the Console.
- Asked from Help or with Shift+F1 while he is away, he comes out for that
  question and goes home when his box closes.
- The menu on Spark himself has **Put him away**, which is the same press.
- Pressed twice he is away too, and so he is when he is thrown at the corner, or
  let go of within 80 points of it (`place::thrown_home`). One just put away
  looks out again once the pointer was elsewhere.

### Left alone

`Studio::spark_rests` sends him home once nobody had to do with him for 5
seconds: he says nothing, thinks of nothing, and the pointer is not on him. He
keeps his choice of how much he speaks, and comes out with the next hint. From a
page that had a place for him he goes straight home.

- Dragged somewhere he stays there until he is put away, or sent **Back to his
  corner**.
- In a picture of a page he does not rest.

### In and out of it

He starts in the middle of the cell, a quarter of his size and faint, rises
out of the bar and grows as he goes across to where he hovers
(`spark_motion::nest`). It takes half a second, quick at first and slower as he
arrives. Put away, he goes the same way back from wherever he is, beside a
control too.

- He comes out when a person's own window comes up
  (`Studio::spark_comes_out`), and each time he is brought back.
- The cell is where the bar drew it in that frame. It is empty from the first
  step out to the last one home.
- He is drawn over the bar and the page's edge, his portrait and its light at
  the size he has on the way.
- With Reduce Motion he is there, or gone, at once. So he is where he is only
  out of sight for a moment: in a game being played, while a video is made,
  under a menu or a dialog, or in a window behind another.
- A picture of a page (`shell.capture`, `shell.press`) begins with him out.

### The first time

Once he has arrived the first time ever, his box says who he is, and asks where
his answers are to come from. There are two, drawn alike, and neither is taken
unasked. `spark_guide::meet::scene` picks the page from what was pressed and
how the AIs stand. `App::spark_meets` follows that, once a frame.

```text
 the first time ──► first ── Use the guide ──────────────► his field
                      │ ▲ └─ Use Codex, where it is ready ─► connected
           Choose one │ │ Back                                  ▲
                      ▼ │                                       │
 Ask an AI instead ► choose ── a button ─► get ─► sign-in | asleep ─► model
                        ▲                                 │
                        └────────────── Back ─────────────┘
```

| Page | Says | Can be pressed |
|---|---|---|
| `first` | Who he is. **The guide** searches the guide and shows how. **An AI** chats, and can do things: it names the one that can answer already, else the three there are | **Use the guide**, **Choose one** or **Use Codex**, **Skip him**, and **Use another AI** where one is ready |
| `choose` | How each of the three stands | **Get Codex**, **Sign in** or **Use it**, as it stands; **Back** |
| `get` | It is being installed, and he looks for it | **Open the page again**, **Back**, **Use the guide** |
| `sign-in` | It is there, and signed out | **Sign in**, which opens the program's own, **Back**, **Use the guide** |
| `asleep` | Ollama is there, and does not run | **Back**, **Use the guide** |
| `model` | Ollama has no model that can do this | **Download**, with the model and its size over it, then **Stop**; **Back**, **Use the guide** |
| `connected` | Who answers from now on | Three questions, each asked at once, and his field |

- `Choices::answers` keeps it. It is the guide until the person takes an AI and
  that AI can answer.
- He notices by himself. The one they are getting ready is looked for every 3
  seconds, and only while his box waits (`Links::awaited`).
- The person's own choice under [Connections](assistant.md#connections) is the
  one he offers, and while it cannot answer no other does unasked. It changes
  when one they pressed for is ready, and never before.
- **Get Codex** opens its maker's page in the browser. ick installs nothing and
  has no sign-in of its own.
- It counts as said as soon as it is shown (`Choices::introduced`), whatever is
  pressed. Before anything is pressed it goes with the page it came on. No hint
  comes before it.
- **Skip him** is the press of his place.
- He waits until it is known who can answer, at most 4 seconds, so that he says
  one thing.
- Shift+F1 puts the keyboard into the box, and pressed again closes it. Tab
  goes down it, and Escape puts it away.

- It does not come to somebody who has chosen how he is, or who has a
  `spark.json` from before he said it.
- It waits while somebody types, drags or plays, and never opens over a dialog.
- An ick with no window, `--isolated` among them, does not say it by itself.
  `spark.introduce` opens it there.

## His model

`App::spark_model` reads him from the person's own disc, on a thread of its
own the first time he is drawn. The first that has him is taken.

| Order | Which disc or folder | Levels looked in |
|---|---|---|
| 1, Halo 1 | The one open, one ick found, `$H1_ISO`, `$H1_MAP_DIR` | c10, c20, c40, d20, d40 |
| 2, Halo 2 | The one open, the one kept for its shared maps (`App::halo2_sources`), those ick found, else `$H2_DISC` | 07a_highcharity, 08b_deltacontrol, then every other |
| 3, neither | The plain ball with an eye (`spark_portrait::ball`), made of numbers. Settings says why | |

| What | Halo 1 (`spark_model.rs`) | Halo 2 (`spark_model/halo2.rs`) |
|---|---|---|
| Model | `characters\monitor\monitor` | `objects\characters\monitor\monitor`, the best detail of each region's first look |
| Skin | The base map of the shader most of him has | The base map of the shader `monitor` |
| How much of a mirror he is | The red of his multipurpose map | The alpha of the skin |
| What glows | The green of that map | The parts with the shader `monitor_illum`, painted from a strip below the skin |
| Left out | His see-through parts | The glass over his eye, `monitor_lens` |
| What he mirrors | His shader's reflection cube | `chrome_reflections`, turned from the game's axes to the window's |

- Both have the axes and the size the poses are made for. In Halo 2 the glass
  over his eye has to lie at `spark_motion::monitor::EYE`, or the model is
  refused.
- While he is the ball he is read again when another disc is opened. While he
  is Halo 2's he is read again when a Halo 1 comes, and stays as he is where
  that one does not have him.
- He stays in memory: no model, texture, picture or sound of him is written,
  bundled or sent.

## How he looks

`spark_portrait::Portrait` draws him, lit, on a clear picture.

| Part | What it is |
|---|---|
| Key light | Warm white from over the left shoulder; his underside is nearly black |
| Rim | Cold blue on the edge away from the key |
| Metal | As much of a mirror as `Him::sorts` says in red: of his own reflection cube, a soft window and a glint |
| Sockets | Dark: what lies deep in him or faces inwards gets little light |
| Lights on him | The green of `Him::sorts` |
| Eye | A small white core, one crisp ring and blue glass. It narrows as he thinks |
| Light in him | Blue: on the metal round the eye, through every opening, and in the air round him, gone before his picture ends. It comes up while he talks or the pointer is on him, and has the eye's red |
| Something is wrong | He keeps his own shape and wears 2401 Penitent Tangent's colours: that monitor's red eye, a third of that red in and round him, duller metal with rust in patches, and no blue edge light. The values are measured from the `lens` tags and the metal of his model in Halo 2 |
| Shadow | A soft dark round behind him. It goes against the float |

The numbers are in `body.wgsl` and `finish.wgsl`. He is drawn at twice the
display's own pixels with four samples each and made small, and his picture
lies on whole pixels: what is less than a pixel of a move is in the picture.

## How he moves

`spark_motion::Body` takes where he should be, what he looks at and his mood,
and gives a pose. It has no clock and no chance in it: the same steps give the
same pose. He leans into turns and flies to his place. He floats for as long as
he is there: slow waves whose lengths do not divide, up to 4.6 points up and
down, and now and then a look round.

- He looks at the control he means, else at the pointer when it is near, else
  at the person.
- He moves only in a window that is in front. Behind another, or put away, he
  stops as he is.
- The system's Reduce Motion holds him still.

### His pulse

A blue ring goes out from him, fades and is followed by the next
(`spark_motion::pulse`). It is the effect he has in the game, `monitor glow
rings`, with its size and life and a look made of flat shapes in the code.
To have to do with him is to point at him or to have him speak.

| What | How much |
|---|---|
| Size | From 0.77 to 2.31 of his half height |
| One ring lasts | 1 to 1.5 seconds: in sight in 0.1, going for the last 0.8 |
| The next comes | 3 to 4 seconds after it, where the game has 1.25 to 1.45 |
| One comes at once | When he sets off to another place |
| Nobody had to do with him for a minute | None, but while he thinks or flies |
| Something is wrong | It is red, as the rest of him |

- It lies behind him and behind his box.
- There is none with Reduce Motion, on his way in or out, under the pointer,
  near a tip or his menu, or while somebody types or drags.
- It is drawn in the frames he floats in, and asks for none of its own.

### What the float costs

Dear ImGui builds and draws the whole window or nothing. So the window keeps
its last picture without him (`spark_portrait::layer::Layer`), and while
nothing else moves only he is drawn over it.

| Window | Whole frames a second | Him alone |
|---|---|---|
| At rest, in front | 10, as without him | up to 30 (`perf::keep_floating`, `Next::Float`) |
| Input, or something moves | full rate | none: he is drawn into each frame |
| Behind, minimised, or Reduce Motion | 10 | none |

One of him alone copies the kept picture to the window and draws his small
picture. No interface is built. The kept picture takes four bytes a pixel of
the window, and is let go when he is not there. The whole window is drawn at
full rate while he comes in sight, while he flies out of his place or home, and
while his light goes out, each about half a second. `ui.spark` in the profiler
is what he costs a whole frame, and `ui.spark.float` what one of him alone
costs.

## His sound

The sound he flies with in the game is read with his model, from the same disc,
and kept in memory, as he is: `sound\sfx\vehicles\monitor_move` in Halo 1, the
loop below `sound\vehicles\monitor\monitor_move` in Halo 2. The ball has none.
Where the disc has none, or it does not read, he is silent and Settings says why. `spark_motion::sound` says when a swell of it is heard, and
`crates/apps/studio/src/app/spark_sound.rs` cuts and plays it.

| When | How loud | How long |
|---|---|---|
| He is pressed, or begins to talk | 0.10 of the game's | 2.6 s |
| He flies to another place | 0.09 | 3.0 s |
| The pointer comes to him, at most once in thirty seconds | 0.04 | 1.8 s |

- He is silent while he only hangs there, and while he is dragged.
- It is played lower than on the disc (`sound::PITCH`), and what is shrill in
  it is taken off (`sound::DULL`).
- Six seconds at least lie between two, but for a louder one.
- Each swell comes out of nothing, goes back to it, and is cut from another
  part of the sound.
- Nothing is heard while another sound plays in ick, while a microphone is
  open, behind another window, or in an ick with no window.
- It has an audio output of its own for as long as it lasts.

## Beside what he means

For a step, and for what an agent has him show, he flies to the control and
hovers right beside it, anywhere in the window (`spark_motion::place::beside`).
His box is on his far side.

- The control is never covered. Of the places that fit he takes the one that
  hides the least of the others, and does not hop for a small gain. A button
  counts for more than a row: the choices beside the one he means stay in
  sight.
- His light beats, once in 1.6 s, and a blue light round the control beats
  with it (`Body::beat`, `beam::halo`). Reduce Motion holds both up.
- A thing with no room beside it, such as the level's picture, he shines on
  from the corner. So does a hint, which nobody asked for: he goes there once
  **Show me** is pressed.

## Where he is otherwise

`spark_motion::place::stand` puts him, his box and his light together. While
he says nothing he rests in the corner at the page's foot, or higher up that
edge where a button is in the corner (`place::rest`).

- He is whole, inside the page, and clear of the status bar, on his way there
  too, but for the way out of [his place](#his-place-in-the-corner) and home.
- His box is on the side of him away from what he means, so that his light
  does not cross it. Where the corner does not do, both go up the page or to
  its other side.
- He stays where he is while that place still does.
- His box opens once he is past it on his way (`Stand::crosses`), so that he
  never hides its words.
- A button whose middle is behind him takes its own press
  (`spark_motion::place::gives_way`). Over a long row or a picture, which can
  be pressed beside him, the press is his.
- In a page too small for all three his light stays in, and the line round the
  control says which it is.

## Dragged somewhere else

He goes with the pointer when he is dragged, anywhere in the window above the
status bar, and stays where he is let go. The place is kept with his other
choices as a part of the window across and down (`Choices::place`), so he has
it at the next start and in a window of another size, whole in it
(`spark_motion::place::put`).

- His box opens on a side of him that has room.
- He takes the press there, over a button too, so that he can be moved again.
- He still flies to a control he guides somebody to, and then back to that
  place. Dragged away from a control, he shines on it from where he was put.
- He still [visits](#a-visit) the assistant's panel. Dragged out of it, he
  stays out until that is closed (`Spark::shown_out`).
- **Back to his corner**, in his menu and in the one of his cell in the status
  bar, gives it up.

## A visit

A page can keep a place for him. The assistant's panel does before anything is
said in a conversation (`app.spark.visits`, set anew each frame), and he flies
there from wherever he hovers, as he flies anywhere, and grows to the size he
has there (`spark_motion::place::visit`). There is one of him: his corner is
empty meanwhile.

| He visits | He goes home |
|---|---|
| Nothing else wants him: he guides nobody, has no box open, no error to tell, was not asked for and does not still have to say who he is (`Spark::free`) | Somebody writes, presses a suggestion or sends |
| He is out and as talkative as he comes. Put away, or set to speak only of faults, he stays where he is | The conversation has something in it, or the panel goes |
| A document is in front, not a game being played | He is needed elsewhere |

The place moves with the panel, and he with it. With Reduce Motion he is
simply there. When he does not come the panel keeps no room for him and asks
the same without his words. Those are `spark_guide::lines::FIRST_LEVEL`,
`FIRST_TAG` and `FIRST_NOTHING`, and `FIRST_ALONE` without him.

## The beam

`spark_motion::beam::shine` gives a soft blue cone, a bright core that
shimmers, motes that drift in it and a pool where it lands. The outline round
the control is the link colour. It is worked out each frame from where the
control is, so it follows one that moves or scrolls, and goes out only once he
is in his place. Before he points, the
page, pane or fold it is in is brought to the front.

## Hints

There are 24, each with a page, a moment and one button
(`spark_guide::lines::HINTS`). One that shines on a control is due only while
that control is on the page and on. A hint comes once. None comes over a
dialog, or while somebody types, drags, plays or makes a video
(`spark_guide::pace::Busy`). Escape or one press puts it away.

A hint that came by itself goes by itself when what it says is no longer so
(`App::spark_holds`): a package was chosen, its page or tool was left, its
button was pressed or went off. One opened from Settings stays to be read.

He also says when a script did not compile, a save failed or the game
stopped: plainly, with the program's own reason.

## Asking him

Press him, or **Help > Guilty Spark** (Shift+F1).

### From the guide

The question is looked up in the guide, with no AI and nothing sent
(`App::spark_looks_up`). His box lists the best five at most under it.

| A row | |
|---|---|
| Its title | A walk's, a feature's, or a page of the guide and the heading or step |
| Under it | The one sentence that matched |
| **Show me** | Begins the walk, one of 14 (`lines::WALKS`) |
| **Open the guide** | Opens the page at that heading (`guide:tags/what-a-weapon-fires`) |

With nothing found he says so and offers **Ask an AI instead**. That one
question goes to the AI the person chose before. With none he shows `choose`,
and the question stays in his field.

#### How it finds

`guide::search::Index` holds every sentence of the guide's pages, every line of
`features.toml` and every walk with the words it is asked by. It is put together
once, on a thread of its own when his box first opens. The search field of
[the guide](design/guide.md#the-list-of-pages) is asked of the same index, in
the browser too.

| Asked | How it is met |
|---|---|
| Small words: how, do, I, my, make | Left out |
| `rockets`, `firing`, `rainy` | Compared by their stem |
| `snipr`, `rokets`, `libary` | A word nothing has is taken for the nearest: one letter off from four letters, two from eight, a swap counting as one |
| Words in any order | Each counts by how few sentences have it, and more in a title |
| Something else altogether | Nothing: the best answer has to have most of the question, or each of its words has to be some title's |

### From an AI

- With `Choices::answers` on an AI, the question goes to the person's own
  Claude, Codex or Ollama ([assistant.md](assistant.md)), to a conversation of its
  own. What the guide has on it and the names of the controls on the page go
  with it. No picture or sound goes. A question asked before ick knows whether one is
  connected waits until it does. An answer that ends in a `steps` block is followed
  as a walk.
- The steps are for what is on screen. When they are done he waits until the
  page they led to holds still and its level is open, then asks the same
  conversation for the next with the controls that are there now, at most 12
  times. A block opened with `steps last`, or an answer in words, ends it.
- What the assistant points at itself with `spark.show` does not end its turn:
  its answer is still followed.
- A step is followed as soon as it is written, while the assistant writes the
  next (`steps::whole`, `Tour::grow`). How many there are shows once all are.
- Where it is signed out, gone or gives no answer, he says which
  (`lines::without`) and lists what the guide has on the same question, with
  **Sign in** or **Use another AI**. The choice stays as it is.

#### How he answers at once

His conversations are started as quick ones (`Setup::quick`).

| What | How |
|---|---|
| The program | Started when his box opens (`App::spark_warms`), so a question doesn't wait for it. Nothing is said to it before a question. It ends with the box |
| What it is told | `lines::rules` once, in place of the program's own prompt: his manner, six examples and how to write steps. The person's settings, hooks, skills, added servers and the program's own tools stay out. ick's tools stay |
| The guide | The best three sections or walks for the question go with it (`index::told`, at most 3,600 letters), so it needn't look them up |
| The screen | At most 150 controls. When the walk goes on and most of them are still there, only what came and went |
| How hard it thinks | Little: `--effort=low`, `model_reasoning_effort` `low`, and `think` off in Ollama. The model stays the person's choice |
| Ollama | The model is loaded, and has read what every question begins with, when his box opens |

A message typed into one of his conversations in the Assistant's panel has the
whole assistant: the program starts again, with everything it has there.

**Go to chat** in his box opens the whole conversation in the Assistant. It
shows the person's own words and the steps as a plain list, never what ick
told the assistant with them (`Message::behind`). His conversations are left
out of the Assistant's list until **Show Guilty Spark's chats** at its foot,
or the same choice in Settings, is on.

A step waits until the person has really done it: the control was pressed or
typed in, something changed, a page opened or a control showed. **Back**,
**Skip** and **Stop** are always there. **Do it for me** runs the step's
command, where it has one.

## What is on screen

Every part of the kit offers a tooltip, and `kit::tips::offer` is where its
name, place and state are recorded. A control's id is its window and its name,
such as `strip/ground`. The level's picture is `level/the-level`, once there is one.

## The API

| Method | Does |
|---|---|
| `spark.look` | The controls on screen: id, name, what each does, why one is off |
| `spark.show` | Goes to `control` and says `words`; `step`, `of` and `done_when` are optional |
| `spark.say` | Says `words`, with nothing to point at |
| `spark.state` | What he says and points at, the page of [the first time](#the-first-time) that is open (`meeting`), where his answers come from (`answers`), what the guide gave to the last question (`found`), how much he speaks (`speaks`), whether he is out of his place (`out`), and whether the last `spark.show` was done |
| `spark.set` | How much he speaks: `speaks` is `on`, `faults` or `off`. Where his answers come from: `answers` is `guide` or `ai`, and `ai` is refused while none can answer. [Where he hovers](#dragged-somewhere-else): `place` is `[across, down]` of the window, each 0 to 1, or `corner`. All are kept |
| `spark.find` | What the guide has for `question`, as his box lists it. Nothing on screen changes |
| `spark.introduce` | Opens his introduction, wherever it did not come by itself. `state` opens one page of it, with `who`: `first`, `ready` (`first` with one signed in), `choose`, `get`, `sign-in`, `asleep`, `model`, `download`, `connected`, and his answers: `results`, `nothing`, `lost` |
| `spark.stop` | Puts his box and his beam away |

A `state` has stand-ins for the programs behind it until `spark.stop`, so that a
picture of any page can be taken on any computer. It is refused in a person's
own window.

An id that is not on screen is refused with the nearest ones. It is never
guessed.

## His words

All of them are in `crates/tools/spark-guide/src/lines.rs` and are ick's own:
no line of a game is in it. The useful thing comes first and is exact, the jab
is at most half a sentence, and it is never about the person. Where work could
be lost he is plain. A test holds each line to 170 letters.

## Settings

Settings > Assistant > Guilty Spark: **Answers from** (**The guide** or **An
AI**, with the one that answers under it), when he speaks, how often, whether he
points, whether he makes his sound, whether his conversations are listed, and
all 24 hints. **An AI** with none connected opens `choose` in his box.
They are kept in `<data>/studio/spark.json`.
