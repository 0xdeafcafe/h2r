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
| `render.mode` | act | none lists; `{name}` sets; `{name: null}` or `{name: "lit"}` resets | `{mode, drawn, projection, modes: [{name, projection, about, why?}]}`: the view's debug mode (below) |
| `render.sun` | act | all optional: `yaw`, `pitch` (degrees; null: the tag's), `scale` (at least 0), `sweep: {from, to, seconds}` (degrees), `reset` | `{tag: {yaw, pitch} or null, live: {yaw, pitch, scale, sweeping}}`: the live sun (below) |
| `render.environment` | act | Optional `exposure` sets the Dynamic target, day and night stop ranges and rate. The night range contains the day range. Other optional fields include `sky` (`original` or `3d`), `preset` (a sky preset's name) and `edits` (the owner's per-body edits over it, `sky_light::selection`; `edits` alone is over the map's own preset), resolved on the loaded sky by the one resolution a map load and Studio use (`level_light::sky_selection`); not with `bodies`; a preset that needs a part the loaded sky lacks, or that cannot be drawn, is refused before anything is put, and a preset with no `sky` switches the 3D sky on; the preset's air (atmosphere dials, eye, cloud layer) is one removable overlay over the map's own look, `bodies` (the 3D sky's bodies, `sky_light::sky3d` JSON, or `"survey"`: the bodies the camera's sky model of the loaded level reads as (this map load's parts of the model the last view drew), as Studio's `env.sky` survey reads them (`native_render::sky_paint::surveyed`), refused naming why when it reads none), `clouds` (an object of `sky_clouds::FIELDS` values over the default layer, or null for no layer), and `reset: true` (alone) to drop the held sky below, and `parts: true` (read-only, with any other field or alone) to add the sky's part trail to the answer (below) | `{sky, held, bodies, bodies_wanted, clouds, compose}`: the sky choice, `held` (whether the sky given is held for this map's loads), the number of bodies in force, the number asked for (a body whose part the camera's sky does not offer is asked for and not in force), whether a cloud layer is in force, and `compose`, the values the 3D sky's air runs on this frame (`native_render::sky_compose::report`): `sky_3d`; `tint` (null outside the live light) with `dome` (the painted dome's share), `w` (what the sky passes read: the dome's with the 3D sky, else 1), `zenith_now`, `zenith_authored` and `zenith_ratio` (the model's zenith luminance under the live and the authored sun), `to_sun`, `authored_sun`, `haze`, `hue`; `luts` with `by` (who planned the sky LUTs last: `dynamic` or `plan_sky`), `dynamic_frames`, `sky_frames` and `sky_left_to_dynamic` (frames the sky alone found Dynamic's in force); `seen`, what the draw threads read as they ran: `sky_3d`, `tint`, `dome`, `block_w` (the apply block's row 0 w), `screen_fog_in` and `screen_fog_drawn` (the sky's screen fog constant as the guest made it and as drawn, rgba 0 to 1) `fog_of` (a material fog's colour, last), and `plate` (whether the other setup's fan is the weather plate `0x0003a5c0`, which has no ramp and, at the dome's share 0, is not drawn), `fog_other_in` and `fog_other_drawn` (the other setup's fog ramp, the rasterizer's bitmap at stage 2, which the final combiner takes as the fog's colour and coverage: its strongest texel as the map has it and as drawn, 0 at night under the 3D sky; for a plate its final constant 0 and that times the share). Every value is checked before any is put (`game_core::hot_glue::environment_call`). The 3D sky follows the live sun under every Lighting setting. A private render override: the sim never sees it. A `sky`, `preset`, `edits` or `bodies` given is held for the running game over the map's saved environment (`level_light::sky_light_package::Hold`), so `map.reload {}` brings the level up under it: its preset in force at the load, its far items loaded with the level. It is held until `reset: true` (which puts the saved environment back at once) or a load of another map; the user's `environment/<map>.json` is never written. With no map loaded nothing is held (`held: false`). With `parts: true` the answer also has `sky_parts`, one entry per sky model the map load began (`model`, `donor`, `active`, `committed`, and `parts`: each sky part `native_objects_glue/sky.rs::offer_paints` looked at, `{section, part, shader, kind (ring, planet, moon, sun, far or none), drawn (a layer-15 pass or a stored sky mesh draws it), offered (body, far_survey, mesh or skipped), why}`; `why` names the skip: not drawn, no material or shader name, not named for a body and replaced by no far item, picture missing or undecodable, no paint for its body), `far` (`models`: per sky model each far item of the preset in force, `{name, replaces, placed}`; `refusals`: `sky_paint::far_refusals`, the lines the load logs, such as a far item no sky of the level paints), `sky_active` (the camera's sky model) and `sky_parts_dropped` (parts past the trail's 1024 bound). The trail is recorded at offer time (`sky_paint::note_part`) and cleared at each map load (`sky_paint::begin_map`) |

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

The overrides act on every walk of the renderer, so on what
`render.capture` writes too, like the `pass.*` toggles, which they sit
beside: a pass group's own toggle stays what
`render.toggle` says, and the tree reports it as `toggle_on`.

They never touch the sim, a package, a tag or the scene: a skipped stage is
a stage the walk does not record, so `sim.hashes` are the same with the
overrides held or released. Freeze and step are not part of this page.

## The view's debug mode

The first debug view of a session loads the world again with the maps the
view needs. Until that world draws, the frames are the lit ones and the
answer's `drawn` is `false`: ask again before taking a picture.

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

- `wireframe` asks the GPU where in its triangle each pixel is
  (`SHADER_BARYCENTRICS`). A GPU without that takes a triangle's corner from
  the vertex's index (`vertex_index % 3`), which fills most triangles of a
  mesh whose triangles share vertices.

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
| `yaw`, `pitch` | degrees, z up, yaw about z from +x; a missing one keeps the tag's; null clears it. Setting `yaw` stops a sweep; setting either stops the time of day. The pitch runs from -90 (the nadir) to 90 (the zenith): below the horizon the sun fades out over its disc and the moon takes over ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night") |
| `time` | the time of day, clock hours (noon 12; wraps at 24): the sun goes where the map's world (its `wrld` tag) has it at that hour, the moon opposite. Null clears it (the tag's sun or the angles). It drops `yaw`, `pitch` and a sweep. A fixed world ignores it and says so once |
| `speed` | the clock's speed, clock hours a game second (default 0, the time stands); it counts game ticks, so a pause holds it |
| `real` | true: the clock runs at the world's own day length (`day_length_hours`) |
| `orbit_day` | days since the authored day (null: 0); each midnight the clock runs through adds one. Under the 3D sky the moon goes round the planet by it ([3D sky](../../engine/native-render/notes/2026-12-07-3d-sky.md), "3a. Scale and the day") |
| `moon` | `{on, strength, colour: [r, g, b], offset}`: the moon's dials (`moon.*`); `strength` null is the world's |
| `night` | `{floor, dials}`: the night sky's least light (`night.floor`) and every night dial by name (`moon.*`, `night.*`, `ring.shine`; `moon.strength` null is the world's) |
| `scale` | the sun's strength multiplier (default 1) |
| `sweep` | the yaw runs linearly from `from` to `to` over `seconds` of game time from the call (30 ticks a second, counted from the scene's tick: `sun_live::note_tick`), then holds at `to`; a pause stops it and a replay sweeps the same; the pitch stays the override's or the tag's |
| `reset` | the tag's direction at scale 1 first, then the other params apply |

`tag` is the sky's own sun (null until a frame has drawn a world with one);
`live` is the sun drawn now, with `time` (null with none set), `speed`,
`orbit_day` and `light`: what casts, `{by: sun | moon, yaw, pitch, weight,
seen}` (weight its strength over the tag's sun before `scale`; seen the
share of the sun's disc the ring's arch and the 3D sky's bodies leave
uncovered; null until a frame has drawn).
`world` is the map's (`kind`, `latitude`, `tilt`, `day`,
`day_length_hours`, `axis`, `ring_shadow`) and `night` the moon's and the
floor's dials. The `sun.yaw`, `sun.pitch` (degrees; NaN, their default, is
the tag's), `sun.scale`, `sun.time` (NaN), `sun.time.speed`,
`sun.time.real`, `moon.on`, `moon.strength`, `moon.colour`, `moon.offset`
and `night.floor` params of `render.param` write the same state;
`render.sun` does not update their listed values.
