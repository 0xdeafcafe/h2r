# Animation documents: the graph, the clip, the rig and the mouth

Status: Partly built. Built: the graph (slice 1). Design: clip editing, the rig and lip sync (slices 2 to 4).
Code: `crates/tools/anim-edit/src/graph.rs` and `graph/` (`Graph`, `Edit`, `GraphDoc`), `crates/apps/studio/src/app/anim_graph.rs`, `crates/apps/studio/src/api/anim/graph.rs`.
Tests: `crates/tools/anim-edit/src/graph/tests.rs`, `crates/apps/studio/src/api/anim/graph_tests.rs`.
Switch: none.

What a creature, a weapon or a vehicle does is a graph: which clip plays
in which state, and how one state goes to the next. This page is the
documents behind an editor for it. They draw nothing.

```mermaid
flowchart LR
  G["Graph<br/>sets, states, transitions, events"] --> C["Clip<br/>keys per bone, layers"]
  C --> R["Rig<br/>IK, limits, parents, weights"]
  A["A line's audio"] --> M["Mouth<br/>face shapes as keys"] --> C
  C --> S["Save<br/>the animation package item"]
  G --> T["Save<br/>the tag's fields and lists"]
```

Every document lives in `anim-edit`: no files, clocks, threads or devices
in it, so a browser runs the same code. Studio adds the open map and the
undo steps.

## What there is

| Part | Where | What it does |
|---|---|---|
| Read a graph, every codec, pose and compose | `tags::anim`, `tags::anim_sample` ([animation.md](../../formats/tags/animation.md)) | the game's own data, decoded |
| A clip as sparse keys, with undo | `anim_edit::AnimDoc` | one key per bone, channel and frame, stepped, linear or smooth |
| Retarget and glTF import | `anim_edit::retarget`, `gltf_clips` | a clip onto another skeleton |
| The Animation window and `anim.*` | [animation-editor.md](../../apps/studio/animation-editor.md) | timeline, curves, gizmo, checks, Save to a package |
| Arms and legs that reach a point, a held hand, look, mirror | `app/pose_ik.rs` ([pose-studio.md](../../apps/studio/pose-studio.md)) | one pose, not a clip |
| A mouth curve from audio | `sound_edit::lipsync` | how far the jaw is open at each tick |
| A skin's strongest weights kept | `geometry-edit/src/grow.rs` | writes weights a mesh already has |
| Keys and curves | `key-curves` ([key-curves.md](../../formats/key-curves/key-curves.md)) | the one curve type |

## The slices

| # | Slice | Adds | Calls |
|---|---|---|---|
| 1 (built) | [The graph](#the-graph) | sets, states, overlays, transitions, damage and events, read and edited | `anim.graph`, `anim.graph.find`, `anim.graph.clip`, `anim.graph.edit` |
| 2 | [Clips](#clips) | insert, trim, loop, retime, mirror, layers, foot lock | `anim.clip.edit`, `anim.clip.layers` |
| 3 | [The rig](#the-rig) | chains with a pole, joint limits, parents, markers, weights | `rig.read`, `rig.set`, `rig.solve`, `rig.bind`, `rig.weights` |
| 4 | [The mouth](#the-mouth) | mouth shapes on the character's face, from a line | `anim.mouth.shapes`, `anim.mouth.auto`, `anim.mouth.keys` |

## The graph

```text
 mode ─ weapon class ─ weapon type       a set: combat · rifle · br
   ├─ actions       idle ──────────────► clip 12
   ├─ overlays      aim_still_up ──────► clip 40
   ├─ transitions   idle ─► crouch idle, through clip 132
   └─ damage        h_kill, from the front, head ──► clip 101
 clip ─ events      left foot at 11, sound 3 at 4
```

`Graph::read` reads a graph from any `Source`: something that gives bytes
at an address and the text of a name. `Set` is a weapon type's place and
prints as `combat:rifle:br`.

**Which set the game uses.** A state is looked for in the exact mode, then
in `any`; within each, the exact class, then `any`; within each, the exact
type, then `any` (`Graph::find`; the engine's search,
[animation-manager.md](../../engine/sim-anim/animation-manager.md#graph-lookup)).
Actions and overlays are searched apart.

**Damage** is by where the hit came from (front, left, right, back) and the
part hit (gut, chest, head, then each limb's two parts). The order is **V**:
the clips' own names on the disc's characters spell it.

**Frame events** are numbers. Four have words: 0 the primary key, 1 the
secondary key, 2 the left foot, 3 the right foot
(`crates/games/h1-assets/src/models/jmad/player.rs`). The rest read as
`event 10`.

| Edit (`Edit`) | What it does |
|---|---|
| `play` | a state, an overlay, a transition or a damage part plays another clip |
| `add_state` | a state or an overlay, with the mode, class and type it needs |
| `add_transition` | from a state to another, through a clip |
| `copy_set` | a weapon type's whole set under another name |
| `rename` | a mode, class, type, state or overlay; a state's transitions follow |
| `remove` | any of these, with the transitions out of it and those that would arrive nowhere |
| `add_event`, `move_event`, `remove_event` | a clip's frame, sound and effect events |
| `loop_from` | the frame a clip repeats from |

An edit names what it changes, never an entry's number, so a list that
the game keeps in name order can move under it. A batch of edits is one
undo step, all or none.

**Two hosts run the same edits** (`graph::apply` over `Host`):

| Host | Where | Undo |
|---|---|---|
| `GraphDoc` | the tag's bytes in memory: a browser, a test, a tool | its own. Untouched, or undone to the start, it gives back the bytes it was given |
| the open map's tag | `app/anim_graph.rs` over the tag document | the tab's, with the tag form's edits, and saved as they are |

`GraphDoc` writes in place where it can. A list that grows goes to the end
of the tag's bytes and the old one is left, so nothing else moves.

**Limits in Studio.**

- A list grows only with map growth on, and a new set's own lists cannot
  grow until the map has been saved with it. The refusal says so.
- A copied set must hold no damage or transitions, for the same reason.
- `anim.list` and the Animation window read the map as opened, so an
  unsaved change to the graph shows in `anim.graph` alone.

## Clips

`AnimDoc`'s tracks become `key_curves::Curve`: a rotation is a four-part
value put back on the sphere after sampling, and its keys are unwound so
each stretch goes the short way. Frames stay whole numbers when saved; an
edit may put a key between two.

| Edit | How |
|---|---|
| Insert, trim | time opens or closes at a frame; the pose at the cut is keyed first, so what is left does not change |
| Loop | the last frames blend into the first, over a length, with the root's travel kept |
| Retime | a `Curve<f64>` from the new time to the old |
| Mirror | each bone takes its opposite's motion, by the names `pose.mirror` pairs |
| Layers | a clip over a clip: add or replace, for some bones, with a `Curve<f32>` for how much |
| Foot lock | a foot's place is held from its contact to its lift, by the leg's chain |

Contacts are read from the foot events, or found where a foot is low and
slow.

## The rig

| Part | What it is |
|---|---|
| Chain | two bones or more, a target, a pole and how much. `pose_ik`'s two-bone solve moves here; longer ones reach by passes from each end |
| Limit | a cone and a twist for each joint, or a hinge. A solve stays inside |
| Parent | a bone that follows another for part of a clip, keyed on and off |
| Marker | a name, a bone, a place and a turn, as the model holds it |
| Weights | up to four bones a vertex, adding to one |

**Automatic weights** measure from each vertex to each bone along the
surface, not through the air, so a hand by a hip does not follow the leg.
Painting is add, take away, smooth and set, within a brush, for one bone,
the rest shared out so they still add to one.

## The mouth

The game plays one number for a mouth: how far the `talk` overlay is
blended ([rich-editors.md](../../apps/studio/rich-editors.md#sounds-and-facial-animation)).
A full face in a cutscene is a clip.

| Step | What |
|---|---|
| Shapes | a named pose of the character's own face bones: open, wide, round, closed, teeth on lip |
| From audio | each stretch of a line gets the shape that fits it, with a weight that rises and falls |
| Keys | one `Curve<f32>` for each shape, each key free to move |
| Out | the jaw curve for a line in play, and a face clip for a cutscene |

A character with only a jaw gets the jaw.

## Not verified

- What frame events from 4 up do. The disc's own use of them: 4 and 5 near
  the end of a step or a move, 9 at the start of a turn, 10 where a body
  falls.
- What a transition's `link` does. The definitions
  (`tag-defs-data/defs/jmad.txt`) call 0 no keyframe and 1 to 4 keyframe
  types A to D; an edit keeps what it does not name.
