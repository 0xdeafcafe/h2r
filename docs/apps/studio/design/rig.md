# Rig

Status: Partly built. A character's bones: posing them,
changing them and matching another skeleton to them. Drawn with a marine. Bones
and Match are built, and Pose but for what [its list](#not-in-pose-yet) names.
Code: `crates/apps/studio/src/ui/screens/rig/` (`Rig`; `bench.rs` for Bones, `matching.rs` for Match), `crates/apps/studio/src/app/pose.rs`, `crates/apps/studio/src/app/pose_hand.rs`, `crates/apps/studio/src/app/rig/bones.rs`, `crates/apps/studio/src/app/rig/matching.rs`, `crates/apps/studio/src/app/anim/rig.rs`.
Tests: `ui::screens::rig`, `app::rig::bones`, `app::rig::matching`, `api::tests::pose_tests`, `app::pose_hand`, `app::pose`, `crates/apps/studio/src/headless/pose_page.rs`.
Switch: none.

```text
 [Pose|Bones|Match] | Snap Mirror Hold Save picture     Show | Preview settings | Light
+--+------------------------------------------------+  +--------------+
|to|                                                |  | l_upperarm   |
|ol|   the character, his bones over him,           |  |  place, hold |
|s |   rings on the picked one                      |  |  hands, face |
|  |                                                |  +--------------+
|  | l_upperarm  at rest                            |  | Light, scene |
+--+------------------------------------------------+  +--------------+
```

The left pane is **Bones**. Cmd+; focuses its search. A folded branch counts
its hidden bones. **Moved** shows bones away from their rest pose at the
current frame. **Keyed** shows bones with keys. Both keep ancestors in view.

| Size | Points |
|---|---|
| A joint | 12 across, 20 to hit |
| Turn rings | 96 across, whatever the zoom |
| Poses | 164 high with 100 × 72 thumbnails in a wide shelf |
| Match, its table | 604 wide and sized by its edge, the picture takes the rest and at least 240 |

## Pose

| Gesture | Does |
|---|---|
| Hover a bone | Names it and lights it in the tree |
| Click | Picks |
| Drag a ring | Turns on that axis. ⌘ snaps to 5 degrees |
| Drag a joint | With **Hold** on, a hand or foot goes there and the limb follows |
| ⌥ drag | The other side does the same |
| Double click a bone | Frame the bone |
| Right click | Back to rest, copy, paste, paste to the other side, lock, look at |
| Drop a pose on him | Apply all matching bones |

**Hands** curls each hand as one, takes the grips of the game's own clips and
turns every finger joint the open skeleton has. **Face** has jaw, brows, gaze
and blinks where the character supports them.

| Pose | Does |
|---|---|
| Click | He takes it |
| Hover | He tries it |
| Add | Keeps this one, named |
| Save (Cmd+S) or Add in Poses | Names the working pose and keeps it on the Poses shelf |
| Save as a clip | One frame, ready for [Animation](animation.md) |

**Show** holds the bone overlay, views and a link to **Light and background**.
The **Pose** bench puts light and background choices below the hands. Each
lamp there is a row: its colour, then its strength. The bones are lines with a
ring at each joint, filled once it is moved. The pose shelf uses compact rows when docked in a narrow pane.
**Turn about**, which follows the bone or the scene, **Look**, the variant he
is drawn in, and the light he stands in are on the bar. **Changes**, **Used
by**, **Uses** and **History** under **Properties** are his own tag's.
How a pose is kept, mirrored, lit and drawn is in
[pose-studio.md](../pose-studio.md).

### Not in Pose yet

| Part | What stands in its way |
|---|---|
| **Size** | the pose has no scale of its own |
| Joint stops | the tag has no confirmed limit for a finger |
| A weapon in his hand | the picture draws the character alone |
| Several bones picked, and a box | the app keeps one |
| A finer ring with Shift | the gizmo has one speed |

## Bones

Adds, renames, moves and links bones, and sets which a part of the model
follows. He stands at rest, and there are no **Poses**.

| Gesture | Does |
|---|---|
| **Add a bone**, A | One more under the picked bone. Its name takes the keys |
| Drag a ring or an arrow | Where the bone rests. What hangs from it goes with it, his skin stays |
| **Name**, F2 | Its name in every list that has it |
| **Hangs from** | Another bone takes it along. It stays where it stands |
| **Parts that go with it** | A part with no weights goes with this bone in place of its own |
| **Take it out**, Delete | The last bone added. ick names what still has it: a clip, a marker, a part, the skin |
| Right click | The same, about the bone under the pointer |

**In these models** lists every model that shares his body or his clips, since
their bones change with his. The status bar has how many more bones he has room
for. **Add a bone** says why when there is none. Undo is the map's here, and the
pose's in **Pose**.

What the game keeps, and where it has no room, is in
[animation-documents.md](../../../tools/anim-edit/animation-documents.md#bones).

The picture is of the map as it was opened. **Pose** draws him plainly while
his bones rest elsewhere than there, and a part given to another bone is still
drawn with the old one.

## Match

For a clip made on another skeleton. On the bar, **From** opens a `.glb` or a `.gltf` and
has the last eight opened, **Clip** picks one of the file's, and the player
plays it on him. Only the bones the clip moves are listed.

| Column | Holds |
|---|---|
| From | Its bones, in its own names |
| To | Ours, picked in a list |
| Because | The same name, the same place, or your choice |

| Gesture | Does |
|---|---|
| Click a row | Both bones light in the picture |
| Click a bone in the picture or the tree | Goes to its row |
| Drag from the tree to a row | Matches them |
| **Match by name and place** | Finds every bone again, whatever was picked by hand |
| K | Plays, and holds |

Rows with no match are gold, and **Only what is left** shows them alone. They
may be left out, or follow the free bone nearest to them (**Or follow**). A bone
of his given to another row is that row's, and the one that had it asks again.
What is picked by hand is kept for the next file with the same bones, for each
set of clips, and is no step of Undo: the mark beside **Goes to** puts it back.

| Property | Says |
|---|---|
| **Fits to** | A step as long as his legs are, or as long as it was |
| **Feet** | One that stands does not slide |
| **Hands** | They go where theirs went, so two that met still meet |
| **Walks by** | The clip carries him along, or he stays on the spot |
| **Clip** | Its name. `posing:wave` says how he stands when it plays |
| **Make the clip** | Adds it to the clips he has, in the package saved to. The same name makes the same clip again |

How the bones are found and the clip is carried across is in
[animation-documents.md](../../../tools/anim-edit/animation-documents.md#a-clip-from-another-skeleton).
A file dropped on the window starts a new level from it: **From** is the way in.

## In the browser

**Animate > Pose a character** opens the same screen
(`crates/apps/studio/src/app/browser/pose_page.rs`).

| Part | In a page |
|---|---|
| Who | The open level's characters, each by its kind's glyph (`crates/apps/studio/src/app/browser/pose_catalog.rs`). The page holds the tags of one level |
| Reading | He, a clip and a sound come from the disc a frame or two after they are asked for, and are asked for again until they are in (`crates/apps/studio/src/app/pose_ask.rs`) |
| His picture | The game's renderer, as in every picture of an object there, in the lamps picked (`crates/apps/studio/src/ui/browser/pose_picture.rs`). He is drawn plainly until it has him |
| Behind him | The studio, a colour or nothing. A sky and a level are read from the rest of the disc |
| Match | **Open a file** asks the browser for a `.glb` or a `.gltf`, and one dropped on the page with **Match** in front is opened too. The files are let go of when the page closes |
| Kept between visits | Poses, lights and the bones matched by hand |
| Ctrl+S | Asks what to call the pose |

## States

| State | Shows |
|---|---|
| On his way | "He is read from the disc", in a page |
| No bones | "This model has no bones" with **Take them from another** and **Add one** |
| Loading | The bones first, then the body |
| No face | The Face section says the skeleton has none |
| Too many bones to fit | The count in red, with the limit |
| Posed and not saved | "Not in the game until you save it as a clip" in the status bar |
| Match with no file | "No clip to match" beside him, with **Open a file** |
| Bones left in Match | How many, and what to do, at the left of the status bar |
| No bone of his is matched | Why under **Make the clip**, which is off, and he stands at rest |

## Keyboard

| Key | Does |
|---|---|
| R, G | Turn it, move it, [with the pointer](../component-kit.md#a-run): X, Y or Z, a number, Return keeps. On **Bones** too |
| V | Look at |
| M, Shift+M | Gives the other side the same, mirrors the pose |
| K | Keys it, with a clip open |
| P | It stays where it is |
| Up, Down | The bone above, the first below |
| Left, Right | The bone beside |
| `.` | Fits the picked bone |

The rest are in [pose-studio.md](../pose-studio.md#controls).

## Calls

`pose.open`, `pose.get`, `pose.set`, `pose.select`, `pose.reset`, `pose.ik`,
`pose.mirror`, `pose.mouth`, `pose.brow`, `pose.curl`, `pose.blink`, `pose.look`, `pose.presets`,
`pose.preset.save`, `pose.preset.apply`, `pose.preset.delete`, `pose.clips`,
`pose.clip.apply`, `pose.panel`, `pose.animation.save`, `pose.match`,
`pose.characters`, `pose.camera`, `pose.lights`, `pose.background`,
`pose.render`, `rig.bones`, `anim.nodes`, `anim.port`, `anim.retarget`, `anim.import`.
