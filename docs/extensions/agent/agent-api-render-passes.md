# Agent API: the render pass tree and its private switches

Status: Built (R1 of the Studio render workbench). Part of the [agent API](agent-api.md), which holds the wire, the method index and the rules.
Code: `crates/engine/native-render/src/pass_tree.rs`, `crates/engine/native-render/src/debug_mode.rs` (`render.mode`), `crates/engine/native-render/src/sun_live.rs` (`render.sun`), the walk in `crates/engine/native-render/src/frame_graph.rs`, the methods in `crates/extensions/game-core/src/hot_glue.rs` (`add_pass_methods`), names in `crates/extensions/agent-proto/src/hot.rs`.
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
| `render.mode` | act | none lists; `{name}` sets; `{name: null}` or `{name: "lit"}` resets | `{mode, projection, modes: [{name, projection, about, why?}]}`: the view's debug mode (below) |
| `render.sun` | act | all optional: `yaw`, `pitch` (degrees; null: the tag's), `scale` (at least 0), `sweep: {from, to, seconds}` (degrees), `reset` | `{tag: {yaw, pitch} or null, live: {yaw, pitch, scale, sweeping}, cycle: {running, period_minutes, hour}}`: the live sun and the day/night cycle (below) |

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

## The view's debug mode

`render.mode` draws the frame as geometry instead of lit
([Studio's Views](../../apps/studio/inspect.md#views)). Like a pass switch it
is private and unsaved, and the sim does not see it.

| Mode | Projection | Draws |
|---|---|---|
| `lit` | `full` | the game as it draws it (the default) |
| `wireframe` | `preview` | triangle edges (barycentric, in the fragment shader) over the frame dimmed to a quarter |
| `normals` | `preview` | the shaded normal as a colour |
| `depth` | `preview` | the view's linear depth, near is bright |
| `overdraw` | `preview` | red is the write count times 16 (255 reads 15 and over) |
| `lightmap` | `lighting_art` | the lightmap alone |
| `lightmap_density` | `lighting_art` | lightmap texels a world unit, a log ramp blue to red, the texel grid near the camera |
| `lightmap_seams` | `lighting_art` | as `lightmap`; the seam lines are Studio's findings |
| `lights` | `lighting_art` | refused by name (`why`): no light count is summed into a view yet |

In a mode other than `lit` the world's fixed pass (`world.wgsl`) draws every
batch in place of its material program, the objects' fixed pass
(`models.wgsl`) takes the mode through the frame uniform's `depth.w`
(`DebugMode::code`), and `overdraw` clears the colour before the world's
first pass and counts with an additive, depth-free pipeline of the same
shaders. Later stages (layers, transparents, fog, effects, post) still draw
over it. An unknown or refused name answers `INVALID_PARAMS` and changes
nothing.

## Limits

- `wireframe` takes a triangle's corner from the vertex's index
  (`vertex_index % 3`): its edges are exact where the triangle list does not
  share vertices, and partial on welded meshes.

- A stage whose result a later stage samples from another target (the object
  shadows' map) is skipped on its own, and the later stage reads that target
  as it was left. An op that samples a skipped producer shows the producer's
  stale contents, not an identity of it.
- The tree is the newest walk of the displayed frame. It is not kept for a
  frame in the past.

See also: [Pass toggles](agent-api-edit.md#pass-toggles), [Studio's Render
passes panel](../../apps/studio/game-view.md#render-passes).

## The live sun

`render.sun` overrides the world sun's direction and strength for the view
(`native_render::sun_live`). `GpuWorld::sun_frame` reads it every frame: the
tag's direction goes through `sun_live::direction`, and `sun_live::scale`
goes in the sun block's own strength word (`SunBlock::scaled`, `split.w`),
which multiplies the direct light and leaves the Glamour boost's strength and
warmth (`light.w`) as they were. With nothing set the block is the tag's, bit
for bit. It is private like a pass switch: no tag, scene or sim state
changes, and `reset` gives the tag's sun back. A map load or a checkpoint
revert (`native_map_work::reset`, through the lights' `retire_map`) clears
the override, the sweep and the scale (`sun_live::retire`), so a level starts
from its own sky.

| Param | Does |
|---|---|
| `yaw`, `pitch` | degrees, z up, yaw about z from +x; a missing one keeps the tag's; null clears it. Setting `yaw` stops a sweep. The pitch is held to 0 (the horizon) to 90 (the zenith): a lower one sits on the horizon, it does not flip over it |
| `scale` | the sun's strength multiplier (default 1) |
| `sweep` | the yaw runs linearly from `from` to `to` over `seconds` of game time from the call (30 ticks a second, counted from the scene's tick: `sun_live::note_tick`), then holds at `to`; a pause stops it and a replay sweeps the same; the pitch stays the override's or the tag's |
| `reset` | the tag's direction at scale 1 first, then the other params apply |

`tag` is the sky's own sun (null until a frame has drawn a world with one);
`live` is the sun drawn now. The `sun.yaw`, `sun.pitch` (degrees; NaN, their
default, is the tag's) and `sun.scale` params of `render.param` write the
same state; `render.sun` does not update their listed values.

### The day/night cycle

Two more params run the sun round a 24-hour day on the game's ticks
(`native_render::sun_cycle`, declared in `game_core::hot_glue`'s
`declare_cycle_params`):

| Param | Default | Does |
|---|---|---|
| `sun.cycle_period` | 0 | minutes of game time a day takes; 0 is off. A new period carries on from the hour the cycle is at |
| `sun.cycle_start` | 12 | the hour (0 to 24) the cycle stands at from the tick it is set |

While the period is above 0 the cycle wins over `yaw`, `pitch` and a sweep:
`sun_live::direction` draws `sun_cycle::pose` of the hour and
`sun_live::scale` multiplies by its daylight (0 at night). The day's shape:

| Hour | Yaw | Pitch | Daylight |
|---|---|---|---|
| 06:00 sunrise | 0 | -10 (held on the horizon) | 0, full 12 degrees higher |
| 12:00 noon | 90 | 90 | 1 |
| 18:00 sunset | 180 | -10 | 0 |
| 00:00 midnight | 270 | -90 | 0 |

The yaw runs 15 degrees an hour; the pitch is `-10 + 100 sin(pi (h - 6) / 12)`,
held to -90..90. Between 06:00 and 18:00 it is Studio's Sun strip time at
`(h - 6) / 12`. `render.sun` answers `cycle` with the hour now. A pause
stops the cycle; a map change keeps it running from the hour it was at.
A map's script drives the sun with the `sun_*` builtins
([haloscript.md](../../formats/hs/haloscript.md)) while the period is 0.
