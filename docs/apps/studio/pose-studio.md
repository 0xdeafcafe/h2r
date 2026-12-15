# The Pose page: pose a character and its face

Status: Partly built. No brow sliders, no thumbnails in the picker and no
save of a pose as an animation; the stage draws through the native preview
renderer, not the game's object draw.
Code: `crates/apps/studio/src/app/pose.rs` (`PoseStudio`, `App::pose_open`),
`crates/apps/studio/src/ui/pose_page.rs` (`draw`), `crates/apps/studio/src/api/pose.rs` (`pose.*`).
Tests: `crates/apps/studio/src/app/pose_tests.rs`, `crates/apps/studio/src/api/tests/pose_tests.rs`.
Switch: none.

The Pose page puts one character on a stage: pick a biped, vehicle or any
object whose model names an animation graph, turn its bones, open its mouth
by hand or by a sound's lip-sync curve, and see it drawn. **Tools > Pose**
opens it, a full-width page of the strip (`page:pose`). The pose is a
one-frame animation document on the graph's skeleton (`App::anim_new_pose`),
so every edit is one undo step of it and the Animation window's code poses,
samples and composes it; the page forks none of it.

## How it works

```
 Tools > Pose ─► page:pose ─► every map's characters (body, or the dialog)
                                   │ pose_pick(map, object): map shown read only
                                   │ pose_open(object)
                                   ▼
   object ─► hlmt ─► mode + jmad ──► one-frame AnimDoc (kept per map + object)
                                   │ keys at frame 0, one gesture per drag
                                   ▼
   Loaded::pose(doc, 0, overlay = mouth) ─► model-space bones ─► Portrait
                                                                (preview renderer)
```

| Step | Code |
|---|---|
| The picker lists every object of every map of the source whose model names a graph, read on a worker map by map (a progress line while it reads), a group per map with the shown map first, each by kind (bipeds, creatures, vehicles, weapons, then the rest) and name; the search matches name and kind. With no character the page body is this list, so no map needs opening first | `App::pose_catalog`, `pose_catalog::by_map`, `pose::characters_in` |
| A pick from another map shows that map in the Tags tool read only (a browse, never the editor's level), then opens the character | `App::pose_pick`, `App::browse_tags` |
| Opening makes (or finds again) the pose document for the map and object and frames the stage on the model's bounds | `App::pose_open` |
| A bone set is a key at frame 0; a dial or gizmo drag merges into one undo step | `App::pose_set`, `anim_edit::Gesture` (`begin_gesture`) |
| With the page in front and a character on it, Cmd+Z, Shift+Cmd+Z and Edit > Undo and Redo take the pose document's steps and nothing behind the page; each step is named for the menu (**Undo Rotate l_forearm**, **Undo Reset pose**, **Undo Mirror pose**, **Undo Apply pose "salute"**). The graph's tab in the Animation window never takes a pose step | `EditOwner::Pose`, `App::pose_title`, `AnimDoc::name_step`, `App::anim_step_serial` |
| Unkeyed bones are the model's rest; the mouth's overlay goes over the pose; worlds compose parent first | `Loaded::pose`, `App::anim_doc_pose_mouth` |
| The stage draws the posed model through a resident preview renderer; the picture is cached on (document, revision, mouth weight) | `pose::draw`, `scenario_edit::native_view::preview::Portrait` |

Pose documents stay out of the Animation window's drafts and unsaved list
(`Anim::posing`).

## Layout

| Column | Holds |
|---|---|
| Head | the [page head](design-standards.md#page-head): **Pose**, the character as its subtitle, **Choose character...**, **Reset pose**, **Mirror pose**; the last result is the stat line under it |
| Bones (240 px) | a [card](design-standards.md#cards) each: **Bones**, the Animation window's skeleton tree (`ui::anim::skeleton::Skeleton`); **Presets**, a name, **Save**, and a row per preset that applies it, taking the column's foot |
| Stage | **Front**, **Side**, **3/4**, **Frame**, **Rotate** \| **Move**, the posed character, its bone points and lines, the gizmo on the selected bone |
| Inspector (300 px) | a card each: **Bone**, the selected bone's **Yaw**, **Pitch**, **Roll** dials and **X**, **Y**, **Z** bars (local to its parent), **Reset bone**, **Mirror to** its opposite; **Face**, what drives the mouth, **Mouth**, **Sound...**, **Play**/**Stop**, **At**; **Stage**, backdrop (dark, mid, light) and light (camera, top, rim) |

Stage controls:

| Input | Does |
|---|---|
| Left drag | orbit; a click within 9 px of a bone point selects it |
| Right drag | orbit |
| Middle or Shift + left drag | pan |
| Wheel | pan (trackpad two-finger scroll) |
| Ctrl/Cmd + wheel, `=`, `-` | zoom |
| `F`, **Frame** | frame the character |
| **Front**, **Side**, **3/4** | ease to that view the short way round |

## Mirror

Halo models face +x with +y to their left, so the mirror plane is y = 0.
A bone's opposite is the bone whose name swaps the side word in the same
case: `l`/`r`, `left`/`right`, `lf`/`rt` as a token split at space, `_`,
`-` or `.`, or a run-in `Left`/`Right` prefix (`pose::opposite_name`).

| Part | Rule |
|---|---|
| Rotation | the target's model-space turn is the source's turn from its rest, reflected (`(x, y, z, w)` to `(-x, y, -z, w)`), on the target's rest; written back local to the target's parent |
| Translation | the source's move from rest, its y negated in the model frame |
| One bone (**Mirror to**, `pose.mirror {node}`) | copies onto its opposite; refused for a bone with none |
| Whole pose | swaps each pair and reflects each centre bone onto itself, one undo step |

## Presets

A preset is a named set of bone values, keyed by bone name, saved in
`<data root>/studio/pose-presets.json` (`pose::PRESETS_FILE`). Saving keeps
the posed bones only and is refused with none posed. Applying puts every
bone back to rest, then sets each preset bone the skeleton has (any case),
one undo step; the bones it lacks are named.

## Face

| Drive | When | The mouth |
|---|---|---|
| talk | the graph's own talk overlay (`face::find`, `Loaded::mouth`) | its frame 0 over the pose at the mouth's weight |
| jaw | no talk overlay, a jaw bone (`jaw_node`) | the schematic jaw turn at the weight |
| none | neither | does not move; a note says so |

The weight is the **Mouth** bar (0 closed, 1 open), or a sound's lip-sync
curve at **At**: the byte of its 30 Hz tick over 255, as the game reads it
(`App::face_weight`, the weight `sound.face` answers). **Play** plays the
sound through Studio's audio and moves **At** with it.

## Renderer

The stage and `pose.render` draw through the native preview renderer
(`Portrait`, the Lit debug mode): base maps, one key light from the light
choice, no game shaders. The game's own object draw
(`game-render` `native_objects_glue::host::HostObjects`,
[native-objects-host.md](../../engine/native-render/objects/native-objects-host.md))
cannot host the page yet. It lacks:

- a pose: `HostPlacement` carries one placement matrix, so objects draw at
  their rest pose, with no per-node matrices;
- the sorted (transparent) parts: layer 15 is left out and named;
- a light of its own: the lighting sample runs on guest memory, and the
  host gives the level's light or defaults read from `default.xbe`;
- a picture of its own: it draws into the viewport's level frame, not a
  standalone preview texture.

## Agent API

`pose.open`, `pose.get`, `pose.set`, `pose.reset`, `pose.mirror`,
`pose.undo`, `pose.presets`, `pose.preset.save`, `pose.preset.apply`,
`pose.mouth`, `pose.lipsync`, `pose.render`
([agent-api-pose.md](agent-api/agent-api-pose.md)). They
call the functions the page's controls call and share its state.

## Rules and limits

- A character is an object tag whose model names a graph that the object
  uses; an `hlmt` or `mode` alone is not listed.
- The mirror assumes a rest pose symmetric about y = 0.
- A talk overlay the graph inherits is not followed: the drive is none,
  with a note naming the inherited graph.
- Lip sync reads the sound's first permutation of its first pitch range.
- Brows have no slider: brow bones are posed with the dials.
- Undo and redo are the app's (Cmd+Z, Edit > Undo) and `pose.undo`; the
  head has no buttons for them.
- A pose is kept while Studio runs, per map and object; it is not saved as
  an animation.
- The list covers the source's maps (disc or maps folder); levels of the
  tag store (`h2 import` levels) are not listed.
- Showing another map's character changes what the Tags tool shows; the
  pose follows the map shown.

## Not verified

- The stage's look and feel on a retail biped (the tests use the invented
  stickman only).
- Lip sync against a retail sound and a graph with a talk overlay.

## Related

- [animation-editor.md](animation-editor.md): the skeleton panel and pose
  code the page reuses.
- [model-tab.md](model-tab.md): the Model tab's picture of the same models.
- [frame.md](frame.md): pages, the strip and the Tools menu.
