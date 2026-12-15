# The editor's agent API: the Pose page

Status: Built. The page's gaps are in [pose-studio.md](../pose-studio.md#rules-and-limits).
Code: `crates/apps/studio/src/api/pose.rs` (`PoseApi`). Tests: `crates/apps/studio/src/api/tests/pose_tests.rs`, `crates/apps/studio/src/app/pose_tests.rs`.
Switch: none.

`pose.*` drives the Pose page ([pose-studio.md](../pose-studio.md)) through
the `app::pose` functions its controls call, on the same state, so what a
call sets the window shows. The index is [agent-api.md](agent-api.md).

## Methods

A character is an object tag of the map the Tags tool shows whose model
names a graph it uses; its pose is a one-frame document on the graph's
skeleton, so each edit is one undo step. `node` is a bone's name (any
case) or index.

| Method | Params | Reply |
|---|---|---|
| `pose.open` | `{character?}` | `{characters: [{tag, name, group, graph}], character: {tag, name, group, graph, bones} or null}` |
| `pose.get` | `{}` | `{character, bones, selected, mouth, can_undo, can_redo, view, notes}` |
| `pose.set` | `{node, rotation?, angles?, translation?, select?}` | `{node, changed, bone}` |
| `pose.reset` | `{node?}` | `{removed}` |
| `pose.mirror` | `{node?}` | `{wrote: [bone]}` |
| `pose.undo` | `{redo?}` | `{moved, can_undo, can_redo}`: the newest step of the graph's document, as the page's Undo and Cmd+Z take |
| `pose.presets` | `{}` | `{presets: [{name, from, bones}]}` |
| `pose.preset.save` | `{name}` | `{name, bones, path}` |
| `pose.preset.apply` | `{name}` | `{bones, missing}` |
| `pose.mouth` | `{weight}` | `{weight, drive, talk}` |
| `pose.lipsync` | `{sound, at_ms}` | `{weight, voiced, tick, ticks, byte, drive}` |
| `pose.render` | `{path?, size?, view?, backdrop?, light?}` | `{png, width, height, covered, notes}` |

- `pose.open` with `character` opens it and brings the page forward;
  opening it again finds the pose as it was left. Without it only the
  picker's list answers. An object whose model names no graph is
  `REFUSED`.
- `pose.get`: each bone is `{index, name, parent, depth, opposite,
  posed: {rotation, translation}, rotation, angles, translation, world}`
  in tree order; `rotation` is `[x, y, z, w]` and `angles` `[yaw, pitch,
  roll]` degrees, both local to the parent; `posed` says which channels
  are keyed (the rest are the model's rest); `world` is the posed
  model-space matrix. `mouth` is `{weight, drive, talk, sound, at_ms,
  ticks, byte}`; `drive` is `talk`, `jaw` or `none`.
- `pose.set` takes `rotation` or `angles` (not both) and/or
  `translation`. A bone the skeleton lacks and nothing to set are
  `REFUSED`.
- `pose.reset` puts one bone, or with no `node` every bone, back at rest
  in one step.
- `pose.mirror {node}` copies the bone onto its opposite (the name with
  the side word swapped); a bone with none is `REFUSED`. With no `node`
  the whole pose swaps sides and each centre bone reflects onto itself.
  The rule is in [pose-studio.md](../pose-studio.md#mirror).
- Presets live in `<data root>/studio/pose-presets.json`. Saving keeps
  the posed bones (`REFUSED` with none); applying starts from rest and
  sets each preset bone by name, one step; `missing` names those the
  skeleton lacks. An unknown preset is `REFUSED`.
- `pose.mouth`: `weight` is 0 (closed) to 1 (open); outside that is
  `INVALID_PARAMS`. `pose.lipsync` takes the weight from `sound`'s
  lip-sync curve at `at_ms` (`sound.face`'s weight); a tag that is no
  sound is `REFUSED`.
- `pose.render` draws the stage's picture through the native preview
  renderer to a PNG outside Git (default `<out>/pose/<name>.png`).
  `view` is `front`, `side` or `three_quarter`, framed on the character;
  `backdrop` is `dark`, `mid` or `light`; `light` is `camera`, `top` or
  `rim`. Each defaults to the stage's own. With no renderer `png` is
  null and a note says why.

## Tests

`pose.*` runs its examples in `every_method_in_methods_has_a_test` on the
invented stickman (`api::anim::tests::anim_map`), opened on the page first;
`pose.lipsync`'s example is refused there, as the map has no sound.
`api/tests/pose_tests.rs` checks the picker's list and the page in front,
the rest pose read back, a turn as one undo step and its redo, a bone and
the whole pose reset, the mirror refused for a bone with no side and the
whole mirror reflecting a turn about z, a preset saved under the data root,
listed and applied by name in any case, the mouth's weight and its
refusals, and a render (the PNG only where there is a GPU). The side
pairing and the mirror's maths are checked on an invented biped skeleton
in `app/pose_tests.rs`.

## Related

- [pose-studio.md](../pose-studio.md): the page.
- [agent-api-models.md](agent-api-models.md#model-poses): `anim.*`, the
  animation documents the pose is one of.
