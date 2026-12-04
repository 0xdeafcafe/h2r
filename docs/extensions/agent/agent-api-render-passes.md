# Agent API: the render pass tree and its private switches

Status: Built (R1 of the Studio render workbench). Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.
Code: `crates/rewrites/native-render/src/pass_tree.rs`, the walk in `crates/rewrites/native-render/src/frame_graph.rs`, the methods in `crates/extensions/game-core/src/hot_glue.rs` (`add_pass_methods`), names in `crates/extensions/agent-proto/src/hot.rs`.
Switch: none. The overrides start empty and are never saved.

"Which pass made this change?" is answered by drawing the frame without one
pass at a time. `render.passes` lists what the frame graph ran; `render.pass.set`
skips one op or one pass group in the walks that follow; `render.pass.reset`
puts everything back.

```
frame graph walk ----> Recorder (id, view, eye, slot, reads, writes, bypass)
   ^                        | publish at the walk's end
   | decide(id, pass)       v
Overrides  <--- render.pass.set / reset          pass_tree::latest
                                |                        |
                                +---- render.passes -----+
```

| Method | Access | Params | Does |
|---|---|---|---|
| `render.passes` | read | none | the newest walked frame as a tree (below). The first call asks the renderer to record for five seconds and answers `tree: null` with a `note`; call again. |
| `render.pass.set` | act | `{id, mode}` | `mode` is `off`, `solo` or `on` (`on` releases the id). `id` is an op's id or a pass group (`pass.post`). A mandatory op, or an id the last frame did not run, is refused with `INVALID_PARAMS` and its reason. |
| `render.pass.reset` | act | none | releases every override |

## The tree

`render.passes` answers `{frame: {frame, tick}, tree, passes, unscheduled, overrides, ops}`.

| Node | Fields |
|---|---|
| `tree.views[]` | `id` (`v0`), `view`, `slots[]` |
| `slots[]` | `id` (`v0/opaque`), `slot`, `ops[]` in the walk's order |
| `tree.frame_ops[]` | the graph's own clears and copies (not under a view) |
| op | `id`, `kind` (`stage`, `clear`, `copy`), `order`, `name`, `view`, `eye`, `slot`, `pass`, `reads`, `writes`, `mandatory`, `requested`, `effective`, `bypass_reason`, `bypass` |
| `passes[]` | one per pass group: `id`, `about`, `requested`, `toggle_on` (the `render.toggle` state), `ops` (the ids it ran), `scheduled` |
| `unscheduled[]` | the groups no op of the last frame belonged to, each marked with its reason |

- **Ids** are stable between frames of one scene: `v<view>/<slot>/<name>#<n>`
  for the n-th run of a stage name in that view and slot; `frame/clear#<n>`
  and `frame/copy#<n>` for the graph's commands. The ocean's mirrored draw of
  a stage is its own op, in the slot `<slot>~mirror`. A two-eye draw lists
  each op once per eye (`eye` 0 and 1, the same id); an override applies to
  both.
- **Post ops** are individual ops: each screen effect (`post: screen effect`)
  and the glow (`post: glow`) is its own stage, in group `pass.post`.
- **`reads`** are the targets the stage samples in place; **`writes`** are
  the colour and depth attachments bound when it ran.
- **`requested`** is what an override (the op's own, else its group's) asks;
  **`effective`** is `drawn` or `skipped`, with the reason in
  `bypass_reason` (an override, or a `render.toggle pass.*` that is off).

## The rules

| Rule | Effect |
|---|---|
| Off | the op, or every op of the group, is skipped |
| Solo | while any id is solo, only the solo ids (and the ops of a solo group) draw; every other optional op is skipped |
| Off beats solo | an op that is off, or in an off group, never draws |
| Mandatory | an op that belongs to no pass (the world, the opaque objects' depth, the clears and copies) always draws, and `render.pass.set` refuses it by name: stages after it read what it leaves |
| Bypass | a skipped stage records nothing. The stages draw in place on the bound colour and depth, so both keep their contents: an identity pass, nothing is cleared or copied in its place |

The overrides act on every walk of the renderer, the displayed frame and
private captures (`render.view`, `render.capture`), like the `pass.*`
toggles, which they sit beside: a pass group's own toggle stays what
`render.toggle` says, and the tree reports it as `toggle_on`.

They never touch the sim, a package, a tag or the scene: a skipped stage is
a stage the walk does not record, so `sim.hashes` are the same with the
overrides held or released. Freeze and step are not part of this page.

## Limits

- A stage whose result a later stage samples from another target (the object
  shadows' map) is skipped on its own, and the later stage reads that target
  as it was left. An op that samples a skipped producer shows the producer's
  stale contents, not an identity of it.
- The tree is the newest walk of the displayed frame. It is not kept for a
  frame in the past.

See also: [Pass toggles](agent-api-edit.md#pass-toggles), [Studio's Render
passes panel](../../apps/studio/game-view.md#render-passes).
