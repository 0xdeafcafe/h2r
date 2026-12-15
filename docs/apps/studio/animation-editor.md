# The Animation window: rig and pose authoring

Status: Built. The model drawn is the preview renderer's (`app::anim::texture`), not the game's; events and root movement are counted, not edited.
Code: `crates/apps/studio/src/ui/anim.rs` (`draw_graph`, `rig`), `ui/anim/{skeleton,pose,checks,edit}.rs`, `app/anim/rig.rs`, `api/anim/rig.rs`. Tests: in-source (`app/anim/rig.rs`, `ui/anim/{skeleton,pose,checks}.rs`), `api/anim/rig_tests.rs`, `api/tests/anim_save_tests.rs`.
Switch: none.

Selecting a `jmad` in the Tags tool opens the Animation window: a clip of
the graph posed on the model that uses it, its keys on a timeline, and the
tools to pose and key it. The window and `anim.*` share one set of session
documents (`app::anim`), so an agent and the window make the same keys,
and every edit is a step of the graph's tab (Cmd+Z, `doc.undo`).

## Layout

```text
 Clip [suspension:left:back] Create   Source clip   Preview   Undo Redo  Move Rotate Scale
 Play  Step  Loop  1x  ────────────●───────────────────────────────────────  frame 8 of 29
 ┌──────────────────┬───────────────────────────────────────────┬─────────────────────────┐
 │ Find a node      │                                           │ hull            3 keys │
 │ All Keyed Moving │                                           │ Frame 8 · root         │
 │ ▾ hull           │              Posed model                  │ Rotation          Key  │
 │   bumper         │           and transform gizmo             │  [yaw] [pitch] [roll]  │
 │   ▾ suspension   │                                           │ Translation       Key  │
 │      left        │                                           │  [ x ] [ y ] [ z ]    │
 │      right       │                                           │ Scale            [ s ] │
 │ 15 nodes         │                                           │ Key node  Branch  More │
 └──────────────────┴───────────────────────────────────────────┴─────────────────────────┘
 Timeline   Curves   Checks        Source   Keys
   hull              ◆───────────────│──────────◆
   suspension            ◆───────────│───────────────────◆
```

**Clip** searches the graph and open drafts. The clip and the Animations
table's element follow each other: picking a source clip makes the
navigation name `animations[n]` (`NavAction::Go`), and an element the
navigation names there picks its clip (`ui/anim.rs` `clip_of_path`). **Create** holds Name,
Length, New animation, Duplicate and Retarget. **Preview** chooses a model
or an overlay base when available. Drafts have a **Placement** menu.

The animation dock reserves space for tracks before sizing the preview.
The model fits the canvas using its projected bounds. Below 914 points
**Skeleton** and **Pose** share one column. Below 560 they open as popovers.

**Source** gives reduction tolerances and import notes. **Keys** holds
copy, paste, delete, time scaling and interpolation. The timeline rows
scroll independently of the pose.

## Preview or saved

Nothing the window does writes a file until **Save** (Cmd+S, or
`anim.save`) puts the document into the edit target package. The status beside the picker gives the state.
Hover for the package and save details (`DocStatus`, `app/anim/rig.rs`):

| State | Line | Meaning |
|---|---|---|
| `source` | Source clip | the graph's own clip, unedited |
| `edited` | Unsaved changes | a source clip with session edits |
| `new` | New · unsaved | made by New, Duplicate, Retarget or Import |
| `saved` | Saved | the package item holds these keys |
| `edited_since_save` | Unsaved changes | the package holds older keys |

A save is recorded with the document's revision; any later edit, undo
included, makes it `edited_since_save`. The game takes the saved clip
when the package builds and the map loads. `anim.read {doc}` answers the
same `status`.

## Skeleton

`skeleton_rows` (`app/anim/rig.rs`) orders the nodes depth first,
children in index order. A node whose parent link is out of range is a
root. Nodes on a parent cycle follow as roots.

The search matches every
word in the name (any case) or `#index`; **Keyed** and **Moving** keep
nodes with a key, or with a channel of two keys or more. A match lists
its ancestors dimmed, and a search ignores folding so a match always
shows.

The filters carry counts when space permits. **Show all** clears the
filters. Deep indentation stops before it crowds the label. Compact rows
show the total with channel counts on hover.

Each row counts its keys (`R2 T1`). The timeline draws the same
rows, so a search narrows the timeline too. Picking a node in the
viewport unfolds its ancestors and scrolls its row into view.

## Pose inspector

The selected node heads the column with its key count. Select a channel
name to target its track and gizmo. **Key node** keys the selection.
**More** holds Copy pose, Paste pose and Clear node.

The selected node's channels at the head, in the document's own
coordinates (an overlay's are deltas). `channel_value` gives each and
says where it comes from:

| From | When |
|---|---|
| keys | the channel has keys (interpolated between them) |
| adds nothing | an overlay channel without keys (identity) |
| model rest | a base channel without keys, the selected model's node default |
| no model | a base channel without keys and no model using the graph (identity) |

Typing or dragging a field keys the channel at the head; a drag is one
step. **Key** pins a channel at the value it shows; **Remove** deletes
the key at the head. **Key node**, **Key branch** (the node and every
node below) and **Key pose** (every node) key all three channels with
the values shown, one step each (`pose_values`, `key_values`). **Copy
pose** holds the keyed channels at the head; **Paste pose** keys them at
the head. **Clear node** deletes every key of the node.

## Curves

In **Curves**, choose a node, channel and axis. Click a key to select it
or click empty space to scrub. Double-click empty space to insert a key
at the nearest frame. An occupied frame selects its key and keeps its
value.

Only the chosen axis takes the pointer value. The others come
from the animation at that frame, or from the pose inspector's unkeyed
values on an empty track. Rotations follow the plotted angle across
the 180° boundary. A new key inherits the preceding interpolation.

Drag a key vertically to change its value, or drag a smooth tangent to
change its slope. In **Timeline**, drag keys horizontally to change their
timing. Each drag is one undo step.

Escape restores the original keys during a drag. Undo or an external
edit clears stale selections and drags. See `crates/apps/studio/src/ui/anim/edit.rs`.

## Shortcuts

Pose and stepping shortcuts require document focus. Track shortcuts
ignore repeats and yield to text entry, popups, active controls and
game input.

| Key | Does |
|---|---|
| K | key the selected channel at the head |
| Shift+K | key the selected node |
| Cmd/Ctrl+K | open command search without keying the pose |
| [ and ] | the track's previous and next key |
| Delete, Backspace | delete selected keys with the pointer over the timeline or curve plot |

## Checks

**Run checks** runs `anim.check` on the document: per node codec
quantisation, the loop seam (first against last frame) and named feet
under the ground. Errors under 0.1° and 0.001 do not list. The seam is a
warning while Loop is on and a note otherwise.

Each row selects its node
(and scrubs to the foot's frame). A result is marked stale once the keys
change.

## Agent API

| Method | Window |
|---|---|
| `anim.nodes {doc, query?, filter?}` | the skeleton's rows |
| `anim.key_pose {doc, frame, nodes?, channels?, model?}` | Key node / branch / pose, K |
| `anim.keys {doc, op, from, to?, by?, at?, nodes?, channels?}` | timeline delete, move, copy and paste over many tracks |
| `anim.read {doc}` `status` | the saved-state line |

Shapes are in [agent-api-models.md](agent-api/agent-api-models.md#model-poses).

## Rules and limits

- Every multi-track edit is checked before its first write: a key that
  would leave the clip, an unknown node or a zero rotation refuses the
  whole edit and the document is unchanged.
- A shifted or copied key replaces one already on its frame.
- Rotations show as yaw, pitch and roll for editing only; keys store
  quaternions, and an unedited value round-trips.
- Event keys and root movement are not edited here (studio-redesign.md,
  "The animation editor").

## Not verified

- The look of the posed model against the game's own renderer: the
  window's picture is the preview renderer's.

## Related

- [studio-redesign.md](studio-redesign.md#the-animation-editor): the
  editor's design and slices AN1 to AN4.
- [model-tab.md](model-tab.md): playing and porting a model's clips.
- [agent-api-models.md](agent-api/agent-api-models.md#model-poses).
