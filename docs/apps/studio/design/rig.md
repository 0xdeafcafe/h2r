# Rig

Status: Planned. A character's bones: posing them, changing them and matching
another skeleton to them. Drawn with a marine.
Code: `crates/apps/studio/src/app/pose.rs`, `crates/apps/studio/src/app/pose_ik.rs`, `crates/apps/studio/src/app/anim/rig.rs`.
Switch: none.

```text
 [Pose|Bones|Match] | Turn about [The bone] snap mirror hold | Look [default_nrl]   Show | light [Retail]
+--+------------------------------------------------+  +--------------+
|to|                                                |  | l_upperarm   |
|ol|   the character, his bones over him,           |  |  place, hold |
|s |   rings on the picked one                      |  |  hands, face |
|  |                                                |  +--------------+
|  | l_upperarm  at rest                            |  | Poses        |
+--+------------------------------------------------+  +--------------+
```

The left pane is **Bones**: the tree, with a number for a bone's keys while a
clip is open. **Moved** and **Keyed** show only those.

| Size | Points |
|---|---|
| A joint | 12 across, 20 to hit |
| Turn rings | 96 across, whatever the zoom |
| Poses | 216 high |
| Match, its table | 604 wide, the picture takes the rest |

## Pose

| Gesture | Does |
|---|---|
| Hover a bone | Names it and lights it in the tree |
| Click, box, ⇧ click | Picks |
| Drag a ring | Turns on that axis. ⌘ snaps to 5 degrees, ⇧ is finer |
| Drag a joint | With **Hold** on, a hand or foot goes there and the limb follows |
| ⌥ drag | The other side does the same |
| Double click a bone | Picks it and everything below |
| Right click | Back to rest, copy, paste, paste to the other side, lock, look at |
| Drop a weapon on a hand | He holds it |
| Drop a pose on him | He takes it. ⌥ drop only for the picked bones |

**Hands** curls each hand as one. **Face** has the jaw, brows, blink and where
he looks, for characters whose skeleton has a face.

| Pose | Does |
|---|---|
| Click | He takes it |
| Hover | He tries it |
| Add | Keeps this one, named |
| Save as a clip | One frame, ready for [Animation](animation.md) |

Lights, background, camera and pictures of a pose are in **Show**. A picture
goes to [Pictures](screens.md).

## Bones

Adds, renames, moves and links bones, and sets which a part of the model
follows. A bone clips use can't be deleted until they let go of it: ick lists
them.

## Match

For a clip made on another skeleton.

| Column | Holds |
|---|---|
| From | Its bones, in its own names |
| To | Ours, picked in a list |
| Because | The same name, the same place, or your choice |

| Gesture | Does |
|---|---|
| Click a row | Both bones light in the picture |
| Click a bone in the picture | Goes to its row |
| Drag from the tree to a row | Matches them |

Rows with no match are gold and come first with **Only what is left**. They may
be left out. **Fits to**, **Feet** and **Hands** say how to fit another height.
The picture plays the clip as you match. The matches are kept for the next file
with the same bones.

## States

| State | Shows |
|---|---|
| No bones | "This model has no bones" with **Take them from another** and **Add one** |
| Loading | The bones first, then the body |
| No face | The Face section says the skeleton has none |
| Too many bones to fit | The count in red, with the limit |
| Changed and not saved | "Not in the game until you save it as a clip" in the status bar |

## Keyboard

| Key | Does |
|---|---|
| E, W, R | Turn, move, size |
| X, Y, Z then a number | Turns it by that much |
| K | Keys it, with a clip open |
| M | Mirrors the pose |
| Up, Down | The bone above, the first below |
| Left, Right | The bone beside |
| `.` | Fits the picked bone |

## Calls

`pose.open`, `pose.get`, `pose.set`, `pose.select`, `pose.reset`, `pose.ik`,
`pose.mirror`, `pose.mouth`, `pose.brow`, `pose.look`, `pose.presets`,
`pose.preset.save`, `pose.preset.apply`, `pose.animation.save`,
`pose.characters`, `pose.camera`, `pose.lights`, `pose.background`,
`pose.render`, `anim.nodes`, `anim.port`, `anim.retarget`, `anim.import`.
