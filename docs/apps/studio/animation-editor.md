# The Clip screen: posing and keying a clip

Status: Built. What it draws and does not do is in [Limits](#limits). The drawing it follows is [design/animation.md](design/animation.md#clip).
Code: `crates/apps/studio/src/ui/screens/clip/` (the screen), `crates/apps/studio/src/app/anim/{bench,sheet,find,grab,rig,document}.rs` (what it shows and does), `crates/apps/studio/src/api/anim/view.rs` (`clip.view`, `clip.do`), `crates/tools/anim-edit` (the document). Tests: `ui/screens/clip/tests.rs`, `app/anim/{bench,sheet}_tests.rs`, `app/anim/{find,grab,rig}.rs`, `api/anim/rig_tests.rs`, `api/tests/anim_save_tests.rs`.
Switch: none.

A `jmad` opens on the Clip screen: one clip of the graph on a body that
wears it, over its keys. The screen, `clip.*` and `anim.*` share one set of
session documents (`app::anim`), so an agent and a person make the same
keys, and every edit is a step of the graph's Undo.

```text
 key  [x] Key as I go | both hold snap | On [marine]  Holding      Show | light | more
+-------------+--------------------------------------------------+--------------------+
| Clips Bones | Q |                                              | Properties         |
| search      | E |            him, his bones, the rings         |  At frame 28       |
| v pelvis 12 | W |                                              |  The clip          |
|   v spine 9 | R |  frame 28  0.93 s  r_upperarm                |  Used for          |
|     arm  14 |---+----------------------------------------------|  Size on the disc  |
|             | Timeline  Check 1                                |  Check             |
|             |  Moments      |left foot      |right foot        |                    |
|             |  Sounds           ####                           |                    |
|             |  Moves him    1.1 units on                       |                    |
|             |  v arm        o------o---------o                 |                    |
|             |     Turn      curves for X, Y and Z              |                    |
+-------------+--------------------------------------------------+--------------------+
```

```mermaid
flowchart LR
  P[a press, a drag, a key] --> B["app::anim::bench<br/>clip_act, clip_put"]
  A["clip.do"] --> B
  V["clip.view"] --> B
  B --> D["anim_edit::AnimDoc<br/>the keys"]
  B --> G["anim_edit::graph<br/>moments, sounds, goes round"]
  D --> S["sheet::rows<br/>the tracks"]
  G --> S
```

## What is picked

| Picked | By | Then |
|---|---|---|
| A bone | the tree, the picture, its track | the rings are on it, the numbers at the right are its own. Shift or Command picks another as well |
| Keys | the timeline | Copy, Delete, a drag and **Between keys** are about them |
| Nothing | Escape, a click beside him | K keys the whole body, M swaps the sides of the whole clip |

Something done with no key picked is done to the picked bones' keys at the
playhead.

## Turning and keying

| Tool | Key | A drag |
|---|---|---|
| Pick | Q | turns the picture |
| Turn | E | a ring turns the bone |
| Move | W | an arrow moves it. With **Hold** on (G), a hand or a foot goes to the pointer and its limb follows |
| Size | R | the cube makes it bigger or smaller |

- **Key as I go** (A) puts a key at the playhead. Off, the whole track
  changes by as much (`grab::shifted`), and a track with no key gets one at
  the start.
- **Both sides** does the same on the other side. Option turns it round
  while it is down, and Command does that for **Snap** (5 degrees).
- A drag is one step of Undo, however long it is (`Bench::drag`).
- A number typed at the right is a drag of the ring that ends at once.

A bone with no key shows where it stands from (`channel_value`):

| From | When |
|---|---|
| keys | the channel has keys, interpolated between them |
| nothing added | an overlay's channel without keys |
| the model's rest | a whole body clip's channel without keys |

## The timeline

It is the kit's ([component-kit.md](component-kit.md#the-timeline)).

| Track | Holds | Changes |
|---|---|---|
| Moments | what the game does at a frame: a foot down, key moments | ⇧K, or the menu. A drag moves one |
| Sounds, effects | what starts with the clip or at a frame of it. One the graph does not name yet is named with `allow_on_player`, without which the game starts it on no body a person plays | drop one on it from the Library |
| Moves him | how far the clip takes him | read only |
| A bone | a key wherever one of its channels has one | a drag moves all of them |
| Turn, Move, Size | the channel's numbers as curves, in degrees or model units | a drag moves a key or raises one number of it |

A key that is dragged over another leaves it alone until it is let go on it
(`sheet::Held`): the whole drag is made from the keys as they were. **Only
what is picked** lists the picked bones, keyed or not.

A menu on a bone has **Key it here**, **Mirror it**, copy and paste, paste to
the other side, **Only every other key** and **Clear**.
Cmd+; focuses the search in the left pane. A folded bone counts its hidden
descendants.

## The clips

**Clips** has the new ones, then the graph's own. **By use** groups clips
under their mode and weapon class. The counts come from the clips in each
group, and **Show all** expands groups with more entries. **By name** lists
the full names in alphabetical order. Cmd+; focuses the search. **From
another graph** lists the graph's parent tags. A press on a clip shows it.
The graph's clip and the element the navigation names
follow each other: a press names `animations[n]` (`NavAction::Go`), and an
element named elsewhere shows its clip (`grab::clip_of_path`).

An overlay is seen over another clip of the graph. The plus at the right of
a clip in the list puts it under.

A new clip with no key has four cards over him: pose him, start from
another clip, bring in a JMA, GLB or glTF, and act it out. A file dropped on
the window does what the third does. JMA must have the graph's bones and
parent order. The editor reads its local transforms at 30 frames a second.

The **Graph** keeps Clips and Bones in its left pane and the character in
Preview. **Holding** chooses a preview weapon. The graph reports its zoom
and counts the selected set's clips and transitions. Route properties show
the clip's travel and the other weapon classes where it is used.

## Preview or saved

Nothing here writes a file until **Save** (Cmd+S, or `anim.save`) puts the
document into the package edits are saved to. The status bar says when a
clip is not saved. `anim.read {doc}` answers the state (`DocStatus`):

| State | Meaning |
|---|---|
| `source` | the graph's own clip, unedited |
| `edited` | a clip of the graph with session edits |
| `new` | a new, copied, retargeted or imported clip |
| `saved` | the package item holds these keys and action placement |
| `edited_since_save` | the package holds older keys or an older action placement |

A save records the document's revision and, for new clips, how and when it
plays. Choose **Plays** before adding keys or layers. The choice and edits to
**Used for** each take one undo step. A key or playback edit marks the clip as
`edited_since_save`. Enter an action in **When** to save a new clip. The
game takes the saved clip when the package builds and the level loads.
The Clip screen opens the saved source from the enabled packages on the
graph's first visit. New clips appear in the Clips pane.

The retail clip's playback kind and travel track are shown in Properties.
Changing travel requires the package builder to write the travel data.

Keys are the clip's document and moments are the graph's, so a clip with
both changed is saved twice: Save takes the keys, and with none changed the
graph (`App::clip_hold`).

## In a browser

The browser's Studio has this screen, by the same code.

| Part | In a page |
|---|---|
| A clip's keys | read off the disc when the clip is first shown, so another one shows after a moment |
| Save | writes the clip into the package saves go to, which the page keeps. It is an `animation` item, as here |
| A clip the packages have | opens over the graph's own the first time the graph is shown (`App::clips_come_back` in `crates/apps/studio/src/app/anim/kept.rs`), and is played from there on a model too. Only `h2studio` builds it into the game |
| A clip that is not saved | is lost with the page or its map. The page says so before the map is left |
| Bringing a file in | the page's own picker, or a JMA, GLB or glTF dropped on it. A glTF whose data is in other files is not read |
| A sound of the clip | stands where it starts, with no length |

## Check

`app::anim::find` looks each time an edit ends. A press goes to the frame
and the bone, and a link puts it right.

| Found | Put right by |
|---|---|
| A foot slides while it is on the ground | holding it (`ClipEdit::FootLock`) |
| A foot goes into the ground | |
| A joint bends past its limit | bringing it back (`ClipEdit::KeepLimits`) |
| A bone jumps where the clip goes round | bringing its end round (`ClipEdit::Loop`) |
| A moment is outside the clip | moving it to the last frame |
| It is too big to save | keeping fewer keys |

## Keyboard

The Shortcuts page and the cheat sheet have them all, under Clip
(`app/shortcuts.rs`). Those of the timeline work in the picture too.

| Key | Does |
|---|---|
| K, ⇧K | a key here, a moment here |
| J, L | the frame with a key before, after |
| ⌘C, ⌘V, ⇧⌘V, ⌘D | copy keys, put them here, on the other side, once more here |
| 1 to 4, 0, F | from the front, the side, between, the back; as at first; fit |
| Z, ⇧Z | his light on or off, the next light ([level-lights.md](level-lights.md#the-light-of-an-objects-picture)) |
| T, ⇧T | what moves in his materials runs or stops, an eighth further ([level-lights.md](level-lights.md#what-moves-in-it)) |
| Arrows, in the picture | walk the bones |
| ⌘↓, ⌘↑ | his bones, his clips |

## Agent API

| Method | Is |
|---|---|
| `clip.view` | what is shown and picked, and the tracks. Its parameters change that |
| `clip.do` | anything a press does, by its name (`bench::Act`) |
| `anim.nodes {doc, query?, filter?}` | the rows of the tree |
| `anim.key_pose`, `anim.keys` | many keys at once, without what is picked |
| `anim.check` | what Check says, as `found`, and the measures under it |

Shapes are in [agent-api-models.md](agent-api/agent-api-models.md#model-poses).

## Limits

| Drawn or asked for | What there is |
|---|---|
| **Holding** | off: a weapon is not drawn in his hand |
| **Act it out** | off: the game does not record a character's bones |
| **Plays**, **Moves him** | said and not changed |
| Ends in | not there: nothing in the graph says it |
| **Look at**, a ruler over him | not there |
| JMA for a body | not read. GLB and glTF are |
| A new clip's moments, sounds and **Goes round to** | once it is saved and built into the graph |
| The start cards' **Start from another clip** | makes a copy, and leaves the empty clip in the list |
| A clip's name | not a step of Undo |
| A longer or shorter clip of the graph | its moments move as a second step of Undo |
| Playing it in the game | `game.preview` |

- Every edit of many tracks is checked before its first write: a key that
  would leave the clip, an unknown bone or a zero rotation refuses all of it.
- Turns show as degrees about X, Y and Z. Keys store quaternions, and a
  turn that is not changed is stored as it was.

## Related

- [design/animation.md](design/animation.md): the drawing, and what plays when.
- [model-tab.md](model-tab.md): playing and porting a model's clips.
- [animation-documents.md](../../tools/anim-edit/animation-documents.md): the document and its edits.
