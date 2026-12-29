# Animation

Status: Partly built. What plays when, one clip on a timeline, and a face for
a line. [Clip](#clip) is in, as [animation-editor.md](../animation-editor.md)
has it with its limits, and so is [Lips](#lips), as [lips.md](../lips.md) has
it with its limits. The graph and table show the routes read from the tag. Drawn with the marine’s
rifle clips, his grenade throw, Miranda's line and an empty clip.
Code: `crates/apps/studio/src/ui/screens/clip/`, `crates/apps/studio/src/ui/screens/lips/`, `crates/apps/studio/src/app/lips.rs`, `crates/apps/studio/src/app/anim.rs`, `crates/apps/studio/src/app/anim/player.rs`, `crates/apps/studio/src/app/lipsync.rs`, `crates/apps/studio/src/app/lipsync_face.rs`.
Switch: none.

```mermaid
flowchart LR
  G[What plays when] -->|double click a clip| C[Clip]
  R[Rig] -->|save as a clip| C
  S[Sound] -->|Lips| L[Lips]
  C --> T[one timeline]
  L --> T
```

## What plays when

The **Clips** pane lists clips by use. **In a seat** has the seats of the level's vehicles by name, and **Behind cover** the corner and bunker stands. **Doing**, **Holding**, and **Which** choose a mode, weapon class, and weapon type from the graph. They go to the set that plays the clip that is picked. Use **Graph** to see how states connect, **Table** to compare transitions, and **Clip** to edit the current clip.

| Part | Shows |
|---|---|
| State | Its name and the frame count of its local clip, when available |
| Connection | A transition between states. A destination in another mode includes the mode name |
| Table | From, Goes to, Clip and Lasts |
| Also plays | The current set's overlays with their local clip, frames, playback kind, moments and sounds |
| Preview and Properties | The selected local clip and the selected transition’s clip name and length |

Click a state, connection, transition row or overlay to see its local clip. Double-click a state to open its clip for editing. A reference to a parent graph is marked **Inherited clip**.

**Goes to** is the picked connection. **Starts** has when it is taken: the
game itself picks the state, so **When** only says what he is told to do.
**Waits for** ties it to a change point of the clip being left, A to D, which
is one undo step and says on which frames the clip has it
([what the tag holds](../../../tools/anim-edit/animation-documents.md#ways-between-states)).
A clip gets a change point in its **Moments**. **Joins** has the frame it
arrives at and the foot it is on, which are off: the tag has no place for
either. Ways to run fold into one **Move** group, and nodes stay where they are
dragged for as long as the graph is open.

Drag from a state's free output dot to the destination's free input dot,
then choose a **Clip** in **Goes through**. From the keyboard, select a
state and press Shift+A to choose its destination. Changing **Clip** on a
selected connection replaces the transition clip. Each edit is one undo
step and Save keeps it with the animation graph tag.

**Only what is missing** shows overlays with no clip or an unavailable reference. A reference to a known parent graph stays in the full list.

## Clip

The character in the middle, his bones at the left, the kit's one
[timeline](../component-kit.md#the-timeline) below. The bones, rings and tools
are [Rig](rig.md)'s.
Another clip that has him elsewhere is framed again, from the same side.

The bar has who wears the clip, the weapon in his right hand and the light he
stands in. What has no room is behind its arrow. **Preview settings** has the
clip under an overlay and the light's brightness. **Holding**
requires a character with a named hand marker. **Time** is the clock of what moves in the
materials. The lamp and Run stay on the bar.

| Track | Holds |
|---|---|
| Moments | Feet down, a hand letting go, where another clip can take over |
| Sounds, effects | What starts on which frame |
| Moves him | How far on he is |
| A bone | Its keys. Open it for its curves |

| Gesture | Does |
|---|---|
| Turn a bone, **Key as I go** on | Keys it at this frame |
| G, R, S | Move, turn or size the bone picked [with the pointer](../component-kit.md#a-run). A bone is one size every way, so S takes no axis |
| Q | Picks bones and changes nothing |
| C | **Hold**: a hand or a foot takes its limb along, or goes alone |
| Z | The light. With Move or Turn in hand and a bone picked it is an axis, as in the World |
| K | Keys the picked bones, or the whole body with none picked |
| Drop a sound or effect on the timeline | Starts it there |
| Double click Moments | Adds one there and asks what it is |
| Right click a track | Clear, copy keys, paste to the other side, only every other key |

| In **The clip** | Says |
|---|---|
| Plays | Whole body, on top of the rest, or in place of part of it |
| Goes round to | The frame it goes on from when it repeats. The game decides whether it does |
| Moves him | No, forward, forward and turning, or up as well |
| Ends in | Off: the game picks what he does next, and a clip has no place to say it |
| Used for | Each place it plays, as links. For a new clip, **Doing**, **Holding**, **Of the type** and **When**: picked from the names the graph has, or typed |

A clip is 1 to 18,000 frames, 30 a second. **Check** finds sliding feet, a jump
where it repeats, a joint past its limit and a moment outside the clip; a click
goes there.

## Lips

A line's sound opens with **Wave** and **Lips**. Lips shows the speaker's own
face, with the line under it as it is said. The left pane is **Lines**, by
scene or by speaker.

| Track | Holds |
|---|---|
| The line | Its wave |
| Words | Each word where it is said |
| Mouth shapes | The shapes each word needs |
| Mouth open | The curve the game plays, 0 to 100% |
| Looks at, Brows, Blinks | The rest of the face |

| Gesture | Does |
|---|---|
| **From the words** | Fits the words to the sound, then the shapes to the words |
| **From the sound** | Only how open the mouth is, from how loud it is |
| Drag a word, its edge | Its shapes stretch with it |
| Click a shape | Picks another from a grid of mouths |
| Drag the mouth curve | Changes it. Its keys are the timeline's |
| Type in **The words** | Fits again as you stop |

The game keeps how open the mouth is and the face's own tracks. A speaker with no
face still gets the curve, and Lips says that only the jaw will move.

## States

| State | Shows |
|---|---|
| A clip with no keys | Him at rest, and: pose him and press K, start from another clip, bring one in, act it out |
| No clips | "Nothing plays yet" with **Take them from another** and **New clip** |
| The clip is from another graph | A link mark. Changing it asks: everywhere, or a copy here |
| Working out the words | The words track fills from the left. You can go on |
| The words don't fit | The word is gold: "Not heard here" |
| No speaker known | "Who says this?" with a picker over the face |
| Too big | The size in red and **Keep fewer keys**, with a slider and the picture at that size |

## Keyboard

The timeline's keys, and:

| Key | Does |
|---|---|
| 1, 2 | Graph and Table, or Wave and Lips |
| ⌘↓ | Opens the picked clip |
| ⌘↑ | Back to what plays when |
| J, L | The key before, the key after |
| ⇧K | A moment here |

## Calls

`clip.view`, `clip.do`, `anim.list`, `anim.nodes`, `anim.read`, `anim.sample`, `anim.play`, `anim.new`,
`anim.duplicate`, `anim.import`, `anim.key`, `anim.key_pose`, `anim.keys`,
`anim.pose`, `anim.port`, `anim.retarget`, `anim.check`, `anim.save`,
`lips.view`, `lips.do`, `lips.lines`, `lipsync.read`, `lipsync.set`, `lipsync.auto`, `lipsync.face`, `sound.mouth`,
`sound.play`, `tag.set`, `tag.block.add`.

Needed: a call for the graph's lines.
