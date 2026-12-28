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

```text
 add join | Doing [combat] Holding [rifle] Which [any rifle] | play     Show | [Graph|Table]
+--------------------------------------------------------------+  +-----------+
| [patrol: idle]<--19--[ idle ]==13==>[ Move            ]      |  | Preview   |
| [crouch: idle]<--15--[      ]<--22--[ front <-> back  ]      |  +-----------+
|                         ^ \          [ left <-> right  ]     |  | the way   |
| [land_hard]--15---------/  8-->[walk_front]                  |  | between   |
+--------------------------------------------------------------+  |           |
| Also plays   throws a grenade  57  whole body  lets go at 35 |  |           |
+--------------------------------------------------------------+  +-----------+
```

The left pane is **Clips**, by use: what he is doing, then what he holds.
**By name** is the plain list. A weapon that has no clips of its own uses
**any**, and the tree says so in grey.

| Box | Is |
|---|---|
| A clip | Its name, its frames, a picture of its middle frame |
| A group | Clips that swap with each other: any way he runs |
| A line | He can go from one to the other. The number is how many frames it takes; "now" is none |

| Gesture | Does |
|---|---|
| Click | Selects a clip or a line. The preview plays it |
| Double click | Opens the clip |
| Drag from a clip's edge | A line to where you drop it. ick offers clips that would fit, or a plain blend |
| Drag a clip from the Library | Adds it, asking when it plays |
| Drop a clip on a clip | Takes its place |
| Drag a box | Moves it. Where boxes stand is kept with the package |
| Right click | Open, replace, take out, use for other weapons, find every use |

**Also plays** lists what sits on top of the rest or takes over for a moment.
**Table** has everything as rows, which is quicker for filling gaps. **Only
what is missing** shows what a weapon like this usually has and this one does
not.

| Size | Points |
|---|---|
| A clip's box | 144 by 106 |
| Dot grid | 16; boxes snap to 8 |
| Also plays | 204 high |

## Clip

The character in the middle, his bones at the left, the kit's one
[timeline](../component-kit.md#the-timeline) below. The bones, rings and tools
are [Rig](rig.md)'s.

**Preview settings** picks who wears the clip, the clip under an overlay, the
light and its brightness. **Time** is the clock of what moves in the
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
| Goes round | It repeats |
| Moves him | No, forward, forward and turning, or up as well |
| Used for | Each place it plays, as links |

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
