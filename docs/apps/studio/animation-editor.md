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

```
+---------------------------------------------------------------------------+
| Clip [combat:idle v]  Model [masterchief v]  Name [...]  Length [30]      |
| New animation  Duplicate  Retarget from...                                |
| Source clip · a preview: edits stay in this session until saved   (state) |
| [>] [|<] [>|] Loop [1x]  ===========o---------------  frame 12 of 29     |
| [undo][redo]  Move Rotate Scale                                           |
+------------------+--------------------------------------------------------+
| [Find a node   ] |                                                        |
| All Keyed Moving |              posed model + bone overlay                |
| v pelvis   R1 T1 |              gizmo on the selected node                |
|   v spine  R4    |                                                        |
|     head   R2    |                                                        |
| 24 nodes         |                                                        |
+------------------+--------------------------------------------------------+
| head · frame 12 · under spine                                             |
| Rotation    [yaw][pitch][roll]  ◆ Remove   keys                           |
| Translation [x][y][z]           ◇ Key      model rest                     |
| Scale       [s]                 ◇ Key      model rest                     |
| Key node  Key branch  Key pose  Copy pose  Paste pose  Clear node         |
+---------------------------------------------------------------------------+
| Timeline | Curves        rows = the skeleton's rows (search, fold)        |
+---------------------------------------------------------------------------+
| Checks  [Run checks]  codec · loop seam · feet, each row a jump           |
+---------------------------------------------------------------------------+
```

## Preview or saved

Nothing the window does writes a file until **Save** (Cmd+S, or
`anim.save`) puts the document into the edit target package. The line
under the picker says which it is (`DocStatus`, `app/anim/rig.rs`):

| State | Line | Meaning |
|---|---|---|
| `source` | Source clip · a preview | the graph's own clip, unedited |
| `edited` | Edited · in this session only | a source clip with session edits |
| `new` | New clip · in this session only | made by New, Duplicate, Retarget or Import |
| `saved` | Saved · package · path | the package item holds these keys |
| `edited_since_save` | Edited since saved | the package holds older keys |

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

Each row counts its keys (`R2 T1`). The timeline draws the same
rows, so a search narrows the timeline too. Picking a node in the
viewport unfolds its ancestors and scrolls its row into view.

## Pose inspector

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

## Shortcuts

While the window has focus and no field is being typed in:

| Key | Does |
|---|---|
| K | key the selected channel at the head |
| Shift+K | key the selected node |
| [ and ] | the track's previous and next key |
| Delete, Backspace | delete the selected keys |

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
