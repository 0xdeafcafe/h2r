# Model

Status: Partly built, in the desktop window and in the browser. One thing's
parts, its looks, what damage does to it, its shape and what it bumps into.
Looks, Damage, Shape, Bumps, playing and bringing clips, starting from a
thing in the game and bringing in a model work on both platforms. Desktop
can also build a model from pieces and drawn outlines. **Have one made**
shows why model generation is unavailable.
Code: `crates/apps/studio/src/ui/screens/model/` (`Model`), `crates/apps/studio/src/app/model_view.rs` (`App::model_setup_edit`), `crates/apps/studio/src/app/model_view/own_health.rs`, `crates/apps/studio/src/app/model_view/shape.rs` (`App::sync_shape`), `crates/apps/studio/src/app/model_view/bumps.rs` (`App::model_bumps`), `crates/apps/studio/src/app/model_view/blank.rs` (`App::start_model`), `crates/apps/studio/src/app/mesh_model.rs` (`App::bring_model`), `crates/apps/studio/src/app/model_view/laid.rs` (`App::model_materials`), `crates/apps/studio/src/app/model_damage.rs`.
Tests: `ui::screens::model`, `app::model_view`, `app::model_damage`, `api::anim::own_health_tests`, `api::anim::bumps_tests`, `api::anim::start_tests`, `api::anim::wrap_tests`, `api::anim::bench_tests`.
Switch: none.

```text
 [Looks|Damage|Shape|Bumps] Look [default] [+ New from this] Turret [base] Show Light
+--------------------------------------------------------------+  +----------------+
| the thing itself, the picked part outlined                   |  | the part       |
| lf_wheel  base  31.3 of 250 health                           |  |  its versions, |
+--------------------------------------------------------------+  |  as pictures   |
| Looks   add copy delete star                                 |  |  health        |
| Part      Health     default troop damaged gauss [patrol] +  |  |  made of       |
| hull      50%  125   base    base  base    base   base       |  |  hit by        |
| bumper    5%  12.5   base    None  base    base   base       |  |  damage        |
+--------------------------------------------------------------+  +----------------+
```

A model opens here, and a vehicle, weapon or character has it in the
document's menu, beside its **Form**. The left pane is
**Model**: parts, what is fitted, points, materials, bones, what it bumps into
and how it moves.

The right pane's heading follows what is picked. Looks names the part or
fitting point, Damage names the part and its selected step, and Shape shows
the number and kind of elements picked or the part in hand. Its tab is
always **Properties**.

| Size | Points |
|---|---|
| Foot pane | Starts at 304 high, or 184 with no model. Drag to resize |
| Looks Part and Health | 136, 88 |
| A look's column | 120, drags 80 to 240 |
| Damage Part, Health and New | 112, 96, 96 |
| Minor, Medium, Major and Destroyed | 144, 144, 144, 142 |
| Table heading and rows | 24 and 20 |
| A version's picture | 88 by 52, three across |
| Health tag over the picture | 20 high, its bar 40 by 4 |

## Looks

A **look** is a variant in the tag. It says which version of each part to
wear, or none, and what to fit.

| To | Do |
|---|---|
| Make one | **New from this**, or the plus at the end of the headings. It copies what the picture shows, takes a column and waits for its name |
| Name it | Press F2 on a heading or in the look’s Properties pane. Return keeps the name. Escape restores it. A blank or taken name leaves the draft open and shows the reason beside it |
| Change a part | Click a cell and pick, or pick the part and click a version's picture |
| Leave a part off | **None** |
| Copy some of it | Select cells, ⌘C, ⌘V in another look |
| Make it the usual one | The star |
| Fit something | The last rows are what the look carries: a turret, a pack, a helmet |
| Delete it | Delete. ick says what uses it first |

| Gesture | Does |
|---|---|
| Click a heading | The picture wears that look |
| Hover a version | The picture tries it on, and goes back when the pointer leaves |
| **Look** and **Turret** | Pick a look and what it carries on the bar. The light is at the right |
| **Show** | Open Wrap or Preview settings. Settings has Backdrop and Brightness. Time appears when something in its materials moves |
| Run | Starts or stops what moves by itself in the materials ([The object's light and time](../level-lights.md#the-light-of-an-objects-picture)) |
| Click a part or fitting in the picture | Picks its row and outlines the posed geometry |
| Click a shown point | Picks the point. The outline follows its fitting or marks the point itself |
| Right click a cell | Copy, paste, same in every look, only this version |
| Drag a version onto the picture | Puts it on |

The model draws a thin blue silhouette when the pointer is over a part or
fitting. The selected silhouette is thicker and washes the inside lightly in
blue. Pieces of the same fitting share one outline. The stroke dims where
opaque geometry covers it.

The posed outline is centred and fills about 88% of the limiting dimension
(`model_view::framing::fit`), including what the model carries. **F** frames
the selection, or the whole model when there is no selection. The offline
stock energy sword frames the hilt and reports that the blade is absent.
Brightness starts on **Auto** and stays fixed through the orbit. Drag to
set it by hand or press **Auto** to restore metering.

What the look carries is drawn on its point, with what it carries itself, and
goes when damage breaks it off. **Fitted**, in **Show**, leaves it out.

A look that something uses is not deleted at once. ick lists the things that
start with it, what the level has in it, its squads, and the collections,
characters and colours that name it. A click opens one. What starts with it
starts with the first look left; the others keep asking for it by name. Scripts
are not read.

A cell that is the same as the look you compare with is grey. **Only what
differs** hides the rows that match. A part with several versions and a chance
for each shows "3, by chance"; its chances are in the right pane.

## Damage

Each part has a share of the whole's health. A **step** says what happens when
the part is down to so much.

| Column | Holds |
|---|---|
| Health | Its share, or its points with **Show as** |
| New, Minor, Medium, Major, Destroyed | The version shown, when, and a spark if an effect plays |

| To | Do |
|---|---|
| See it | Click a part in the picture to hit it. **Hit with** and **Left** on the bar set the hit and the object's health. ⇧ click mends a part |
| Change a part's health | Type in its row. The others keep theirs |
| Change when | Drag the number in a cell |
| Put steps in order | Drag a cell by its words onto another step of its part. The two trade when they come, in one undo step. Only steps out of order can be dragged |
| See what is wrong | **Problems**, beside **Damage** at the foot, has a line for each warning. The line goes to its cell, and **Fix it** puts it right where the program can |
| Change what shows | Click the cell and pick |
| Change what else happens | Pick the cell. The right pane has the effect, where, the hurt it does, what breaks off, who is thrown out and what stops |
| Keep the wreck | **Keep what you see as a look** |
| Do several at once | Select the cells and type |
| Change every look at once | **Every look** on the bar. With it off, what a part shows changes in the look shown alone |

Looks that are alike share their versions on the disc. The first edit of one
gives it its own, in the same undo step (`crates/tools/tag-document/src/tag_doc/own_lists.rs`), so the
others stay as they are. That needs **Edit > Allow growing full blocks**, and
ick says so when it is off. When a step comes, and the health, are the
model's: they are the same in every look.

The hits on a model are forgotten when its level is opened again.

Gold cells are the steps each part is on now. The first row is the whole:
what happens when it has none left.

### A look with its own health

Health belongs to the model, so every look has the same. **Give this look its
own health**, in the look's menu and under Health in the right pane, copies the
thing and its model for it, named after the look. It opens on Damage.

| To | Do |
|---|---|
| Go back to it | **Open the one with its own health**, in the same places |
| Have the level use it | **Give it to the 3 on the level**, in the look's menu, or place it like anything else |
| Take it back | Undo. Once saved, take it out in Changes |

The copy starts with every edit the model has. What is changed in one after
that is not changed in the other. The package makes it, for the open level. A
tag of the level can't name it.

| It warns when | It offers |
|---|---|
| A step shows less damage than the one above it | Swap them |
| A step shows a version the part has not got | Pick one, or take the step out |
| The shares leave a part no health | Share it out evenly |
| A part has versions no step or look shows | Show them |

## Clips

At the foot, beside the tables. **Clips** plays what its graph has on the
model as it is dressed; one more can be laid over it. **Bring clips** makes
clips of another character's or weapon's graph on this one: pick the graph,
its clips, and see which bone moves which before they are made
([model-tab.md](../model-tab.md#porting)).

## Wrap

**Show** opens **Wrap** (`4`). The model and the flat picture share the width
above **Pieces**. **Pick** can split the model between Stretch and Squares.
A weapon has a separate comparison below its model, with the sheet beside both
([component-kit.md](../component-kit.md#what-a-picture-lies-on)). What is
picked or under the pointer in any view is lit in all of them.
In a weapon’s Wrap, hover **Preview in Studio** for the reason the running
game cannot show the edit. Save the changes and reopen the level to play
with them.

```
+------------------------------------------------------------------------------+
| Pick   Model   Wearing   Material   Sheet   Compare   Preview settings       |
+---------------------------+--------------------------------+-----------------+
| the model, as it is worn  | the picture, solid, with the   | This piece      |
|                           | faces that show it             | Worn in N places|
+---------------------------+                                | Check           |
| stretch   |   squares     | ---- a line, while two are --- | Pieces          |
| one model, a line between |      compared                  |                 |
+---------------------------+--------------------------------+-----------------+
```

| To | Do |
|---|---|
| Say what a press picks | **Point**, **Edge**, **Face** or **Piece** in **Pick**, `Shift` with `1` to `4`. What is picked goes along |
| Pick it | Click it in any view. Again goes to the next one there, and on **Face** to the whole piece first |
| Pick more, or less | `Shift` and click, on a card too |
| Pick what is in a box | Drag from beside it all, or `Shift` and drag from anywhere |
| See who else wears a place | Point at it: the others are lit at half, dashed. **Pick both** picks them |
| See how evenly it lies | Drag the line between **Stretch** and **Squares** |
| Change the checker size | **Each** takes 8, 16, 32 or 64 dots to a square. It is off while the model wears its own picture. The same choice is in **Preview settings** |
| Go through the pieces | `Tab`, or **Pieces**, a card for each |
| Go through what is wrong | `N`, or a row of **Check**, which lights and picks its faces |
| See another of its pictures | **Sheet** or `V`. **Compare** or `Shift+V` shows two with a line to drag. Both are in **Preview settings** when the bar is too narrow |
| See a dark one | **Brighter**, on screen alone |
| Paint on the picture | **Open the picture**, `Cmd+Down` |
| Wear another picture | Drop one on the model, where the material under the pointer takes it, or pick or drop one in **Picture** in Properties. One step of Undo. All with that material wear it (`App::wear_picture`) |
| Read a sharpness | In **Stretch**, point at a face for its dots to a unit, at a piece on the picture for what is wrong with it, or at the colours for what a shade means |

| To change how it lies | Do |
|---|---|
| Move what is picked | Drag it, or type **Across** and **Down**. Its edges come to whole pixels. `Shift` goes straight. What is not picked yet is taken up by the drag |
| Size it | Drag a corner of its box, or a side for one way. `Alt` lets a corner stretch |
| Turn it | Drag beside a corner. `Shift` goes by 15 degrees |
| **Mirror**, **Straighten** | The whole piece, left to right; the least turn that lines the edge that is picked up, or else its longest side |
| **Lay flat**, `U` | The picked faces again from the model, as sharp as the rest, cut where they bend past **Bends over** |
| **Cut here**, `C` | Cuts the piece along the edges that are picked, or round the faces. Nothing moves: what is cut off is a piece of its own, and **Lay flat** opens a cut that goes only part of the way |
| **Join**, `Shift+C` | The smaller piece comes to lie along the larger where they are one edge of the model, turned, sized and turned over as that needs. The edge it goes to is lit, dashed |
| **From ahead**, **From six sides**, **Round it** | The picked faces as one, seen from where they look to; each from the side it looks to; or as a label goes round a tin, cut open once. As sharp as the rest, and where there is room |
| **Pin**, `Shift+P` | What is picked stays where it lies: a move goes without it and the faces round it stretch, and **Lay flat** brings what it lays out to it. Again unpins it, and with nothing picked all of them |
| **Pack**, `P` | Every piece beside the others, and beside what the model's other materials show on the same picture, with 4 pixels between, at the size they are. When they don't fit so, the pane says what can be done. Those that share a place still do |
| **Even out**, `E` | Gives what is picked, or every piece with nothing picked, the sharpness **Make it** says, 1 being the usual here, and packs them again. The pane says when that needs more room than is free. The new places show as outlines first: `E` or Return keeps them, Escape leaves them |
| **Give this its own** | One of several on a place goes to where nothing lies. The pane says how much it needs and how much is free |

- Points, edges and faces go alone, and the faces beside them stretch after
  them (`app/model_view/laid/points.rs`). Corners in one place of the model and
  of the picture are one point while they are of one piece, so a seam stays
  one. One point is moved, and not turned or sized. **Mirror**,
  **Straighten**, **Pack** and **Give this its own** take the whole piece.
- A cut nothing was moved at has no place in the tags. The mesh flags it
  (`edge_flags::SEAM`), so it is kept while the level is open and is gone once
  the level is read again. One whose sides lie apart needs no flag.
- So is a pin (`uv_pinned` of the mesh's corners): it shows as a full square on
  the picture. What moves a whole piece says so when one of its points is
  pinned, and a join leaves the pinned piece where it is.
- **Lay flat** round pins fits each piece it makes to them by a move, a turn
  and a size, and with one pin by a move alone (`app/model_view/wrap_pins.rs`).
- **Bends over** starts at 66 degrees and **Gap** asks for four dots between
  the pieces Lay flat makes. The size of their square limits the gap.
- What finds room on the picture (**Pack**, **Even out**, **Lay flat**, **Give
  this its own**, **From six sides**) takes none that other materials of the
  model lie on, nor versions that are not shown
  (`app/model_view/laid/taken.rs`): their paint stays, so a piece laid there
  would show it. What is free is told without theirs.
- When **Pack** has no room for the pieces at their size, nothing is moved yet:
  **They don't fit**, at the top of the pane, says how wide each would be where
  they are and on a picture of their own (`app/model_view/wrap_edit.rs`,
  `Fits`). **Pack on its own picture**, or Return, does what **Give it its own
  picture** does and packs them there, in two steps of Undo. **Pack at** and
  the width packs them smaller where they are, so they look softer. **Leave
  it**, or Escape, leaves them. The first is not there when a picture of its
  own would give no more room.
- An edge both sides of which are in one piece is joined halfway between them.
  What a piece comes to lie on is not moved out of the way: **Pack** makes
  room.
- What is picked is found again by where it is once the model is drawn anew,
  and on another picture of the material.
- `G`, `R` and `S` move, turn and size what is picked with the pointer and no
  button held (`ui/screens/model/lay/hand.rs`, `Grab`), by the keys of every
  [run](../component-kit.md#a-run). `X` is across and `Y` down, a number is in
  dots, degrees clockwise or times, and Shift turns by 15 degrees and sizes by
  a tenth. The title over the picture says how far it went.
- A change is one step of Undo, over every part of the model its faces are in.
  A drag shows on the flat picture and is made when it is let go.
- **After a move**: **Your paint** moves with it. What the faces showed is
  painted where they go, on every picture of the material, in the same step
  of Undo, so the model looks as it did (`app/model_view/wrap_paint.rs`,
  [picture-document.md](../../../tools/bitmap-edit/picture-document.md#taking-pixels-along)).
  **Room round it** is how many rings of its colours go round it, 2 to begin
  with. **Stays** leaves the pictures as they are.
- **Also worn by** says first, before anything is moved, how many other models
  wear the pictures that would be painted, and whether the level itself does;
  their names are in its tip (`app/model_view/wearers.rs`). **Pack**'s tip says
  it too. They show what is painted for this one. It is not said with
  **Stays**, which paints nothing.
- **Give it its own picture**, under that, adds a copy of each picture that
  another material shows, on this model or elsewhere, to its bitmap, as it is
  painted, and the material shows the copy
  (`app/model_view/wrap_own.rs`). What is painted then shows on nothing else.
  It is one step of Undo, from the model, the material and the bitmap alike. A
  save writes the bitmap whole
  ([modeling.md](../../../tools/mesh-edit/modeling.md), "Adding images"). It
  is off, with why, when the material itself is on another model or on the
  level. The other of a weapon's two models can have it: it shows the copy too,
  and looks the same until the pieces are moved on one of the two.
- What other faces show is never painted over, those of versions that are not
  shown among them, and what was painted at the old place is left there. The
  status bar says how much was in the way. A picture that repeats over the
  model is no piece's own and is not painted.
- A picture painted in layers, open or in the package that takes the edits,
  keeps them: each goes along by itself, as finely as it is painted
  (`App::picture_as_if`, `App::picture_become`). Paint of a smaller copy's own
  stays where it is, and the status bar says so.
- A picture that can't be painted refuses the move before anything is
  changed, and says to have the paint stay.
- What is painted on a picture since goes back before the move does.
- The model and the flat picture show what is painted on the level's
  pictures, saved or not (`app/model_view/worn.rs`). Bumps kept as numbers
  are shown as the directions they stand for.
- The model is drawn from the level as it will be once it is saved
  (`App::painted_shown_map`): with what is edited in its materials and
  bitmaps, and with images a bitmap gained, laid where a save lays them. It is
  read again when one of those changes (`App::edits_now`), not with each
  stroke.
- The copies of a part that are drawn from further away go along, in the same
  step (`app/model_view/wrap_far.rs`). A face of one goes with the piece its
  middle lies on, and where several lie there with the nearest on the model.
  A copy another version of the part shows too stays as it is, and the pane
  says so. So it does of faces that lie where the near copy has none, when
  other paint has come there.
- A weapon can have two models, one in the player's hands and one everybody
  else sees. **In your hands** and **Held**, under **Model** on the bar or in
  **Its two models** in the pane, go from one to the other, and Wrap opens on
  the one in your hands. The other benches are about the held one, which has
  the looks. The one in your hands stands at rest
  (`ViewState::in_hands` in `app/model_view/bench.rs`).
- A piece moved on one of the two is not moved on the other, though both can
  wear one picture. **Match the held one**, or **Match the one in your
  hands**, lays the other as this one is, in one step, with its copies for
  further away (`app/model_view/wrap_held.rs`). Its faces go where those went
  that they lay on, found as for those copies. The pictures stay: what was
  moved took its paint along already.
- What is matched is what was moved since the level was opened. Where it lay
  before that is not known. The button is off, with why, when nothing was
  moved or the two wear different pictures, and a pinned point on the other
  refuses it.
- A weapon with one model has **Sheet** on the bar in that place: Colour,
  Bumps and Glow, whichever its material has, and **Compare**, which shows
  two of them on the sheet with a line to drag between. A picture that lies
  another way, such as a detail that repeats, is under **Sheet** in Preview
  settings.
- A shape in a file every level shares can be changed: a save gives the level
  a copy of its own. With no level open to edit, the pane says why nothing can
  be changed before anything is dragged.

| Check says | When |
|---|---|
| Stretched far off | A face's pixels are over twice as wide or as narrow as usual. Usual is the mean of the doublings, each face by its size |
| Faces with no place | They lie on a line or a point of the picture |
| Over the edge by N dots | A piece crosses the edge by half a pixel to a sixteenth of the picture, and the picture does not repeat |
| Faces on the same spot | A note: each covers most of the other, or they lie corner on corner. **both sides** when all that do are the left and the right of the model |
| Pieces that go round the picture | A note: they go past the edge farther than that, or the picture repeats |

- The page has panes of its own. What the model is made of starts put away,
  and the tables at the foot are the other benches'. The bars between the
  three views give more room, and with little of it the picture stands under
  the model, without the second one.
- Picking a part brings its first material, and picking a face brings its own.
- **Sheet** has the material's pictures that lie on the faces: base, detail,
  bump, glow. One that shows what is round the model is not among them.
- A model has one place on a picture for each corner. Every picture of a
  material uses it, and differs only in how often it repeats.
- A face that lies on a later copy of the picture is drawn on the first.
- The picture is shown solid, as its alpha is how much it shines, and a dark
  one is shown brighter (`app/model_view/bright.rs`). Neither is saved.
- What the model hides of a line or a tint is left out of its own picture
  (`app/model_view/depth.rs`), here and on Shape.

The reading is `crates/apps/studio/src/app/model_view/laid.rs`, what is said
of the pieces `app/model_view/laid/pieces.rs`, what a move is to their corners
and where there is room `app/model_view/laid/held.rs`, cuts and joins
`app/model_view/laid/points/seams.rs`, how faces lie as they are seen
`app/model_view/laid/points/project.rs`, the change of the
meshes `app/model_view/wrap_edit.rs`, the two models of a weapon
`app/model_view/wrap_held.rs`, the bench
`crates/apps/studio/src/ui/screens/model/lay.rs`.

## Shape

One part's points, edges and faces, in the picture itself, for a model of a
level that is open to edit. The rest of the model stands round it.

| Where | Has |
|---|---|
| The strip | Select, move, turn, size. Points, edges, faces. Pull out, bevel, bridge, cut. Raise, flatten, smooth. Measure, take a material |
| The bar | **Turn about** the middle, its foot or the model. **In steps**. **Both sides**. A brush's size and strength |
| Part | **Seen from** picks which copy is in hand |
| Properties | Place, the operation and its numbers, Material, This part, Smooth, Check |
| … by the operation, or a right click | Every operation, with **Slice**, **Mirror** and **Copy half** |

- A click on another part takes that one in hand. Its lines are the brighter
  ones, and it has the blue outline until something of it is picked. Then that
  has it. What the rest of the model hides of it is not drawn.
- **Cut** goes round faces with four sides. The game's shapes are all triangles:
  **Join triangles** first, or **Slice**, which cuts any face straight through.
- **Slice**, **Mirror** and **Copy half** go by a plane across X, Y or Z, through
  the middle of what is picked or of the model, and moved from there.
- An operation's numbers go on changing what was just done, until something
  else is done. After its key the first of them follows the pointer.
- **Both sides** does moves, turns, sizes and brush strokes on the other side of
  the model too. The other operations are done on one side.
- **Seen from** picks the copy for further away. It is drawn where the near one
  is while it is in hand.
- **Open the wrap**, by Material, goes to [Wrap](#wrap) on the material of the
  faces that are picked.
- **Check** says whether the part can be saved. A shape in a file every level
  shares can: a save gives the level a copy of its own, and Check says so.
- A model made of a file ([States](#states)) is saved in that file, which the
  package keeps (`app/modeling/own.rs`). What shots hit and what it bumps by
  are made from the shape again, so **Bumps** has nothing to change of the
  first. A file with bones can't take a changed shape back, and Check says so.

Every edit is one step of the map's Undo, and of the operations
[modeling.md](../../../tools/mesh-edit/modeling.md) lists
([model-editor.md](../model-editor.md) has how it is saved).

A part over 65,536 points or 65,535 corners can't be drawn. ick says so and keeps the
last shape that could.

## Bumps

What other things hit, drawn over the model at rest: balls, pills, boxes and
shapes for how it moves in one colour, and a skin for shots in another. Each
has a material and the bone it follows. It is what the look in the picture has,
so a version that is not worn is not there.

| To | Do |
|---|---|
| Pick one | Click its lines, or its row in **Bumps** at the foot |
| Move one it moves by | Drag an arm. Escape puts it back |
| Size one | **Across**, **Size**, **From**, **To** or **Bigger** in Properties |
| Say what it is made of | **Made of** in Properties. A skin's goes on all of it |
| Hang it on another bone | **Follows**. Every shape of the same body goes with it |
| Hide either kind | **How it moves** and **What shots hit** in the bar |
| Make the skin again | **Make from the shape**. **Faces** is the most each part has |

**Make from the shape** fills the skins the model has. What is drawn on a bone
without one goes to the nearest bone over it that has one, and a skin with
nothing drawn on it stays as it was. What each is made of stays. It is one step
of Undo.

| Stays as it was made | Why |
|---|---|
| The size and place of a packed shape | It is found through a table that is not made again |
| What a body weighs, and how it tips | They are not worked out from its shapes |
| How many shapes and skins there are | None is added or taken away |

## Keyboard

| Key | Does |
|---|---|
| 1 to 5 | Looks, Damage, Shape, Wrap, Bumps |
| Arrows | Move by cell |
| Return, typing | Opens the cell, picks by name |
| ⌘D | New look from this |
| `[` and `]` | The look before and after |
| H, ⌥H | Hides the part, shows them all |
| L, ⇧L | The next light, the one before. Not in Shape |
| T, ⇧T | What moves in its materials runs or stops, an eighth further. In Shape T alone. Damage has no button for it on the bar |
| F | Fits the part |
| Z | The game's light, or plain colours |

In Wrap:

| Key | Does |
|---|---|
| ⇧1, ⇧2, ⇧3, ⇧4 | A press picks points, edges, faces, pieces. In a weapon’s Wrap, 1 to 4 also work without Shift. Double-click the model or the flat picture for the whole piece |
| Click, ⇧ click, drag, ⇧ drag | Pick, add or take away, pick in a box, add what is in it |
| G, R, S | Move, turn, size with the pointer. X, Y keep it to a line |
| U, P, E | Lay flat, pack, even out |
| C, ⇧C | Cut along the edges that are picked, join them |
| ⇧P | Pin what is picked, or unpin it |
| Tab, N, with ⇧ back | The next piece, the next thing wrong |
| Q, V, ⇧V | The next look, the next picture, two at once |
| [, ] | Smaller or larger squares in Squares and Stretch |

In Shape:

| Key | Does |
|---|---|
| ⇧1, ⇧2, ⇧3 | Points, edges, faces |
| Q | Select |
| G, R, S | Move, turn, size with the pointer. X, Y, Z keep it to a line, with ⇧ to a plane. A number is typed. Return or a click keeps it, Escape takes it back |
| E, I, ⌘B, ⌘R, J, M, ⌥J | Pull out, inset, bevel, cut, bridge, merge, join triangles |
| K, ⇧M, ⇧K | Slice, mirror, copy half |
| ⇧D, X, ⌘X, ⌘T | Copy, delete, take the edges out, make triangles |
| ⌥N, ⇧N | Turn inside out, face outwards |
| A, ⌥A, ⌘I, L, ⌘=, ⌘- | Everything, nothing, the rest, what hangs together, more, less |
| Click, ⇧ click, double click | Pick, add, all the way round |
| Drag, ⇧ drag, ⌘ drag | Pick in a box, add, take away |
| ⌥ drag, middle drag, ⇧ middle drag, wheel | Turn the picture, turn it, move it, go nearer |

## States

The Model tree's **Points** group names the driver, gunner and other seat
roles beside the markers that the vehicle's seats use.

Drop a GLB, glTF or OBJ on the blank Model page, or choose **Bring in a
model**. The file preview shows the size, axes and changes before **Bring
it in** gives the object its model in one undo step.

| State | Shows |
|---|---|
| Nothing yet | Four 52-point choices in a stack up to 400 wide. The right pane lists each need and its status in a two-line, 44-point row. **Pick** can bring in a file, and **See** opens the linked physics model |
| Just brought in | The same list, with what came with the model ticked and a field on the rest. A copy of yours shows it until it is whole |
| Loading | The last picture, then the plain shape, then its pictures. Not built: the model is read before the page draws |
| A picture is missing | That part in plain grey. **Made of** in Properties takes another. Magenta is not built |
| Shared by other levels | **Edits apply to**, first in Properties while no part is picked: only here, everywhere on this map, or in every map ([click-to-edit.md](../click-to-edit.md#only-here-everywhere-on-this-map-in-every-map)). No mark stands on each value |
| No room for another look | The plus, **New from this** and **Duplicate** are off and say why |

**Start from one in the game** lists the things of its own kind on the level,
then the models by themselves. A thing you made from another gets a copy of
the model, with its looks and damage. One of the level's own has the same
model as the other, since a map file can't name a copy: a change to it changes
both, and ick says so. It starts with the look the other does, and it is one
step of Undo.

**Have one made** would use words or a picture. It is disabled on desktop and in the browser.
`make.kinds` reports no model generator. The right pane checks the actual model links,
including shots, movement, clips and seats where the object needs them.

The Properties of a vehicle with no model say how it drives. **Drives like**
names the level's vehicle that has the same speeds, turning, gears and grip,
and takes another: those are copied from it in one step of Undo, and its
seats, size and look stay. Each need says where what it has came from
(`app/model_view/blank.rs`, `drives.rs`). **Name** and **Kind** are off: both
are fixed when the thing is made.

**Bring in a model** asks for a `.glb`, `.gltf` or `.obj` and shows it where
the starting points were (`ui/screens/model/bring.rs`). Nothing changes until
**Bring it in**, which is one step of Undo.

| Row | Is |
|---|---|
| Size, Shape, Materials | From front to back, side to side and up; triangles and parts; how many |
| Up | Which axis of the file points up |
| One unit is | How long 1 is in the file |
| Bones of | A model whose bones and clips it gets, matched by name. Unset is its own |
| What is changed | A line for each thing changed to make it a model, or why it can't be one |

It is for a thing you made: one of the level's own can't name a model of a
package, and the row says so. What is made of the file and its limits are in
[structure-import.md](../structure-import.md#a-model-of-its-own).

**Build it here** puts a model together of pieces, on squares of the ground
where the starting choices were (`ui/screens/model/build.rs`, `app/model_build.rs`).
A piece is a part of a game model with its pictures, or an outline drawn on the
ground and pulled up. It is for a thing you made, as a file is. The browser
card says why it is disabled. In the browser **Take a piece** is off, as Extract reads the parts of the game's models, and boxes and drawn outlines work the same.

| In Properties | Does |
|---|---|
| **Pieces** | Those there are. A click picks one, the cross takes it out |
| **Take a piece** | Lists the level's models. **Parts of** the one picked are under it: a part, or **All of it** as one piece |
| **Add a box** | A box one unit across, in the middle. The page starts with one |
| **Draw one** | A click on the ground is a corner, on a square of the ground. Return or a click on the first corner closes it. Backspace takes the last corner out, Escape leaves it |
| The one picked | **Place**, **Turn**, **Size**, **Tall** for one that is drawn. **Another like it**, **Take it out** |
| **Build it** | Makes the model and goes to [Shape](#shape), as one step of Undo |
| **Not this** | Back to the starting choices. The pieces stay until another level is opened |

In the picture a click picks a piece and a drag moves the one that is picked
along the ground. A drag elsewhere turns the picture. F shows it whole, ⌘D
copies the piece, Delete takes it out.

| Limit | Is |
|---|---|
| Undo | None among the pieces: nothing of the level is changed until they are built |
| Parts | A piece is a part of the model, up to 16. The smallest after that are one part |
| Bones | One. Clips and bones come from a file ([Bring in a model](#states)) |
| A piece of the game's | The model has the disc's mark, and its package stays on this machine ([structure-pack.md](../structure-pack.md#built-from-your-disc)) |
| What is drawn | Is one plain colour until it is given a picture |

## Calls

`model.parts`, `model.read`, `model.setup.read`, `model.setup.set`,
`model.damage.read`, `model.damage.set`, `model.damage.hit`, `model.look.own_health`, `model.look.users`, `model.bumps.read`, `model.bumps.make`, `model.wrap.read`, `model.wrap.set`, `model.view`, `model.needs`, `model.start`, `model.file.read`, `model.file.take`, `model.build.parts`, `model.build`, `model.attachments`, `model.colors`, `model.check`,
`model.render`, `view.object_light`, `view.object_time`, `model.physics.shapes`, `model.physics.set`,
`model.collision_from_render`, `mesh.open`, `mesh.mode`, `mesh.select`,
`mesh.op`, `mesh.transform`, `mesh.stats`, `mesh.save`, `tag.set`,
`tag.block.add`.
