# Agent API: render checks and residual work

Status: Built. Part of the [agent API](agent-api.md); the other `render.*` methods are in [agent-api-render.md](agent-api-render.md).

### FrameScene checks: compare, capture, scene, parity, hashes

The checks the native renderer's slices gate on
([framescene.md](../../engine/frame-scene/frame-scene.md), sections 9 and 12). Host
methods; types in `crates/extensions/agent-proto-render/src/render.rs` and
`crates/extensions/agent-proto/src/sim/hashes.rs`, logic in
`crates/extensions/agent-proto-render/src/compare.rs`, `crates/extensions/game-render/src/render_agent.rs` and
`crates/extensions/agent/src/sim/hashes.rs`, host glue in `game::agent_methods`,
`agent_frames`, `d3d_diag`, `d3d_glue` and `scene_glue`. Tested in
`crates/extensions/agent` over synthetic images, the frame recorder's rig and the
sim report's tally.

```sh
h2 agent frame compare off/frame-03000.png on/frame-03000.png --diff d.png  # no game
h2 agent render.spawn_view '{"index": 0}'
h2 agent render.capture '{}'
h2 agent render.spawn_view '{"reset": true}'
h2 agent render.view '{"eye": [12.5, -3, 2.2], "yaw": 1.57, "pitch": -0.2, "fov": 70}'
h2 agent render.capture '{}'
h2 agent render.view '{"reset": true}'
h2 agent render.capture '{"tick": 9000}'
h2 agent render.capture '{"pass": 3}'          # the next tick's frame, pass 3
h2 agent render.capture '{"lighting":"retail"}' # latest sealed scene, private draw
h2 agent render.capture '{"lighting":"dynamic","tick":42}' # use the first reply's tick
h2 agent render.capture '{"lighting":"relight-off","tick":42}' # installed lamp, same scene
h2 agent render.scene '{"dump": true}'
h2 agent render.object '{"id": "scenery.e591027a"}'   # or a bare "0xe3d00161"
h2 agent render.particles '{"filter": "ripple"}'       # particle systems held, with ranges
h2 agent render.pick '{"x": 0.5, "y": 0.5}'            # what is under the crosshair
h2 agent render.pick '{"x": 640, "y": 300, "unit": "pixels"}'
h2 agent render.flares '{"lens": "needle"}'            # lens flare entries, tests and reflections
h2 agent render.first_person                          # the arms and weapon: models, loads, parts, why not drawn
h2 agent render.effects '{"kind": "ribbon"}'           # contrails, light volumes, plates per view
h2 agent render.target '{"engine_texture": 17}'        # the scene snapshot the hologram samples
h2 agent render.target '{"target": "scene_colour", "stage": "layers", "nth": 3}'
h2 agent sim.hashes '{"from_tick": 3000}'
h2 agent render.parity '{"arm": true}'
```

| Method | Access | Params | Result |
|---|---|---|---|
| `render.compare` | read | `{a, b, diff?}`: two PNG paths, and where to write a difference image | `{size: [w, h], differing, max_channel, mean, first: [x, y] \| null, within_bar, diff?}` |
| `render.spawn_view` | act | `{index, yaw_offset?}` or `{reset: true}` | `{index, count, position: [x,y,z], yaw}` or `{reset: true}` |
| `render.view` | act | `{eye: [x,y,z], yaw, pitch, fov?}` or `{reset: true}` | `{eye, yaw, pitch, fov}` or `{reset: true}` |
| `render.view.live` | connection | `{eye: [x,y,z], yaw, pitch, fov?}` | `{eye, yaw, pitch, fov}` |
| `render.flycam` | act | `{on?: bool, speed?}`: `{}` reads | `{on, speed, eye?, yaw?, pitch?, fov?}`: the pose while on |
| `render.view.current` | read | `{seat?}` | `{eye: [x,y,z], yaw, pitch, fov, private?}` |
| `render.head` | act | `{player?, yaw, pitch}` or `{reset: true}` | `null` |
| `head.testcard` | act | `{on: bool}` | `{on, was}` |
| `render.head.current` | read | none | `{enabled, player, yaw, pitch, yaw_limit, pitch_limit, overtaken_yaw, overtaken_pitch, applied: [{view, player, yaw, pitch}]}` |
| `render.capture` | read | `{tick?, pass?, lighting?, game_id?, gi?}` | `{path, tick, present, pass?, lighting?, scene_hash, source?}` |
| `render.scene` | read | `{dump?}` | `{sealed, map_epoch, frame, tick, hash, cut, views, counters, stalled, entries?, carried?, carried_census?, carried_activation?, carried_checkpoint?, first_person_visibility_first_mismatch?, dump?, display_frame?, private_frame?}` |
| `render.census` | read | `{reset?, pages?, top?}`: start again after answering; count reads per 4 KiB page from now on (`true`) or stop (`false`); at most `top` pages (default 16) | `{frames, reads, per_frame, off_thread, live_reads, rows: [{step, region, reads, bytes, per_frame}], pages_armed, pages?: [{page, region, reads}]}` |
| `render.object` | read | `{id, view?}`: an id as `world.object` takes it, or a bare `0x` handle | `{id, handle, frame, tick, view, outcome, stopped_at?, reason?, stages}` |
| `render.particles` | read | `{filter?, limit?, sprites?}`: a case-insensitive substring of the `prt3` path; at most `limit` systems (default 50); `sprites: true` adds each system's sheet and sprite table with each window's edges | `{total, systems: [{index, prt3?, datum, template, blend, live, births, drawn, stage?, skipped?, invisible, size, alpha, colour, age, normalized_age, bbox, nearest?, origin?, behind_surface?, sheet?, flags?, sequence?, sprites?}], surface_parts?}` |
| `render.sun_tiles` | read | `{png?}`: also write each tile's atlas region as a PNG | `{frame, atlas_edge, tiles: [{id, handle, definition, rect, sphere, towards_light, strength, redrawn, mesh?: {triangles, bounds, longest_edge, far_vertices, dropped_far_triangles}, path?}]}` |
| `render.pick` | read | `{x, y, unit?, view?, limit?, lights?, transparents?}`: a window point, pixels or `0..1` fractions; `lights: true` also names the dynamic lights that lit it; `transparents: true` also lists the non-opaque structure parts the ray crosses | `{frame, view, window, origin, direction, hits: [{kind, distance, point, cluster?, instance?, bsp?, material?, part?, triangle?, bary?, vertices?, shader?, parts?, id?, handle?, definition?, tested}], lights?: [{n, position, layer, contribution, rgb, source?}], transparents?: [{cluster?, instance?, part, layer, shader?, distance, point, behind_opaque, toggle}], notes?}` |
| `world.pick` | read | `{x, y, unit?, view?, radius?}`: a window point as `render.pick` takes it; `radius` the window pixels round a light or flare that pick it (12) | `{frame, view, window, origin, direction, hit?, under, notes?}`: each a record `{id, key, kind, label, distance, point, hidden?, bsp?, cluster?, instance?, part?, triangle?, material?, shader?, transparent?, toggle?, handle?, definition?, source?, placement?, owner?, marker?, tested}` |
| `render.lights.mask` | read | `{n}`: a light's number (`light.skip<N>`) | `{n, position, path, width, height, lit, skipped}`: a PNG, white where light `n` left colour in the next frame that walks |
| `render.flares` | read | `{view?, lens?}`: a view `0..4`; a substring of the lens tag's name | `{on, frame, array_frame, current_view?, count, query_set, read_set, entries: [{index, view, class, owner, first_person, active, datum, lens?, lens_flags, position, byte, visibility, area, slots: [{set, ended, state, count?}], last_pass?: {frame, stopped?, visibility, own, brightness, reflections: [{index, brightness, radius, colour}], skipped, late_glow}}], passes: [{view, frame, lenses, reflections, late_glows}], dropped?, sky_sun?: {source, live_submits, tag_submits, moved_lights, direction}}`; `sky_sun` says which sun placed the sky's flares: `source` `live` when the sky lights that are the tag's sun were turned to the noted live sun for the submit, else `tag` |
| `render.first_person` | read | none | `{seen, frame, outcome, detail?, missing?: {model, model_path?, load?}, instances: [{object, definition, definition_path?, model, model_path?, load?: {asked, tried, sends, loaded, pending, failed?, worker, phase?, tag?}, nodes, sections, parts: [{section, part, layer, shader, drawn, why?}], parts_drawn}], layers: [{layer, items}], submitted}` |
| `render.effects` | read | `{view?, kind?, limit?}`: a view's index in the sealed frame; `ribbon`, `quad`, `light_volume`, `reflection` or `weather_plate`; at most `limit` items (default 100) | `{frame?, total, items: [{view, index, kind, owner?, bitmap, bitmap_name?, image, blend, blend_name, flags, map_flags, depth_tested, vertices, position, colour?, bitmap_size?, bitmap_mean?, drawn, refused?, plate?: {scroll, drawn_scroll, size, tint, window}}]}` |
| `render.target` | read | `{target?, engine_texture?, stage?, nth?}`: exactly one of `target` and `engine_texture` | `{path, width, height, format}` |
| `render.parity` | act | `{arm: true}` | `render.compare`'s fields plus `tick` |
| `sim.hashes` | read | `{from_tick?, max?}` | `{rows: [{tick, gameplay, arena?}], dropped, resets, truncated?}` |

- **`render.compare`.** Reads both files (any PNG colour type, decoded to
  8-bit RGBA) and compares the colour channels; alpha is not compared
  (frames are written opaque). `differing` counts pixels with any channel
  off by more than 2; `max_channel` is the largest difference of one
  channel; `mean` the mean absolute difference over every channel of
  every pixel; `first` the first differing pixel in row order, `null`
  when none. `within_bar` is the parity bar: `max_channel <= 8` and
  `differing` at most 0.01% of the pixels (one in 10,000). With `diff`,
  the difference image goes there (directories made): differing pixels
  in red, brighter the further off; pixels off by 1 or 2 in dark blue;
  the rest the first image at a quarter brightness. Errors are
  `INVALID_PARAMS` with `data.error` naming the kind: `size_mismatch`
  (with `data.a` and `data.b`, each `[w, h]`), `read` or `write` (with
  `data.path`). The decode runs on the game thread; `h2 agent frame
  compare A B [--diff D]` runs the same function in the CLI with no
  socket and exits 1 outside the bar.
- **`render.spawn_view`.** Selects a player starting location from the
  loaded scenario by its zero-based index. The eye is 0.64 world units
  above the start, looking along its facing. `yaw_offset` turns it in
  radians. The reply includes the number of starts and the eye position
  and heading used for the picture. The method answers after a frame drew the
  private view with no stage waiting on its map's resources: just after a
  map loads, the objects, sky or world may still be loading
  (`render_bridge::frame_wait::held`), and those frames do not count. A following `render.capture {}`
  takes the next tick's frame. The camera stays selected until reset or
  the next game activation. A new selection interrupts a pending request.
  An invalid index gives `INVALID_PARAMS`, a missing or unreadable start
  gives `UNAVAILABLE`, and a session that draws no world frames times out.
  `crates/extensions/game-render/src/agent_spawn_view.rs` shares Theater's
  playerless world view in `spectator_view.rs`.
- **`render.view`.** Places the same private camera at an explicit eye
  in world units. `yaw` is the heading about +z in radians, from +x
  towards +y; `pitch` is up from level, within ±1.55. `fov` is the
  horizontal lens in degrees, 5 to 150 (a lens under 5, as radians would be, is refused); without it the view keeps the
  drawn view's own lens and the reply gives `fov: null`. The reply
  echoes the pose drawn, with `yaw` wrapped into 0 to 2π. It answers,
  as `render.spawn_view` does, after a frame drew the view with no stage
  waiting on its map's resources, and a following
  `render.capture {}` takes the next tick's frame from that eye. The
  camera is drawn only while the scenario it was placed in is loaded.
  It replaces the game's view record for the frame
  (`spectator_view::draw_world_view`), so all the game draws for the
  view follows it: the guest's visibility, the ocean's reflection and
  the planar mirrors' world, objects and sky, which `render.target
  {target: "game:0x15", stage: "ocean_mirror"}` reads from that eye.
  `render.view` and `render.spawn_view` select one camera: either
  replaces the other, and a pending request answers `INTERRUPTED` when
  it is replaced, reset (by either method) or released by the next game
  activation. Missing, non-finite or out-of-range params, or `reset`
  with a pose, give `INVALID_PARAMS`; no loaded scenario gives
  `UNAVAILABLE`. Types: `ViewParams` and its `check` in
  `crates/extensions/agent-proto-render/src/render.rs`.
- **`render.view.live`.** Moves the eye view `render.view` placed to a new
  pose, at once. It is answered on the connection when it arrives (as
  `session.methods` lists a connection read: no game boundary, no claim),
  so a client can send it every display frame. The move selects the new
  pose as the private view, which the guest's next frame draws, and
  publishes it to the render thread, which draws the newest scene at it
  on every display frame, at rest and in play
  ([frame-scene.md](../../engine/frame-scene/frame-scene.md), section 7,
  "The live camera"). It takes the params of a pose `render.view` takes,
  keeps the placed view's scenario and is never waited for a drawn frame.
  `UNAVAILABLE` when no eye view is placed (none, a start from
  `render.spawn_view`, or released): place one with `render.view` first;
  `INVALID_PARAMS` for a reset or a bad pose. `render.view {reset: true}`,
  a map change and `render.flycam` end it. Studio's editor camera sends
  `render.view` once and `render.view.live` for every move after.
- **`render.view.current`.** Reads the pose of the view the game draws for
  local player `seat` (0 to 3, default 0), at the tick boundary, in
  `render.view`'s conventions: `eye` in world units, `yaw` the heading
  about +z from +x towards +y wrapped into 0 to 2π, `pitch` up positive
  (within ±1.55), `fov` the horizontal lens in degrees. The reply also
  carries the usual `at` stamp. A user who sees a rendering fault in their
  own game gives the coordinator this pose, and `render.view` with its
  `eye`, `yaw`, `pitch` and `fov` (not `at` or `private`) draws the same
  view in a test boot. The pose comes from the seat's view record in the
  game's view table (`spectator_view::drawn_view`: the render camera's
  position, forward and vertical lens, the lens converted to horizontal);
  yaw and pitch derive from the forward vector (`CurrentView::looking`).
  While a `render.view` or `render.spawn_view` camera is selected and its
  scenario is loaded, the reply is that camera's pose with `private: true`
  (its lens is the one given, else the game view's); `private` is absent
  otherwise. No view record for the seat (no world loaded, a cinematic,
  a seat without a screen) gives `UNAVAILABLE`; a `seat` outside 0 to 3
  or unknown params give `INVALID_PARAMS`. A Theater camera is not
  reported: the reply is the underlying game view. Types:
  `CurrentViewParams` and `CurrentView` in
  `crates/extensions/agent-proto-render/src/render.rs`, the method in
  `crates/extensions/game-render/src/agent_spawn_view.rs`. The private camera is a spectator view: a pose replayed from the player's eye also draws that player's own body, which can cover part of the picture.
- **`render.flycam`.** Turns the local player's own view into a free
  camera the player flies, to frame a shot that a following
  `render.capture` or `render.view.current` then names. It works in any
  live game, the campaign included, not only Theater. `{on: true}` starts
  the camera at the view the game draws for seat 0 (the private
  `render.view` camera's pose if one is selected, which it replaces), with
  that view's lens; `{on: false}` gives the view back to the player;
  `{}` reads the state. `speed` is a multiple of Theater's free camera
  (0.05 to 50, default 1) and is kept while the game runs. The reply is
  `{on, speed}` and, while on, the pose in `render.view`'s conventions
  (`eye`, `yaw`, `pitch`, `fov`). Starting needs a drawn view and a loaded
  scenario (`UNAVAILABLE` otherwise); a bad `speed` or unknown params give
  `INVALID_PARAMS`.

  The player's own input flies it:

  | Control | Pad | Keyboard and mouse (default bindings) |
  |---|---|---|
  | Move, strafe | left stick | W A S D |
  | Look | right stick | mouse |
  | Up, down | right and left trigger, or A and the left stick's click | left mouse button and G (the triggers), Space and Ctrl |
  | Boost (4x) | either bumper | F or R (Shift when bound to Black or White in the bindings file) |
  | Speed x2, x0.5 | D-pad up, down | arrow up, down |
  | Leave the camera | B | the key bound to B |

  A D-pad press steps the speed within 0.05 to 50, as `speed` does. The B
  that ends the flight is kept from the game until it is let go, so the
  unit doesn't melee. Player one's pad reaches the gate through the
  keyboard merge, whose face buttons and bumpers are bits too
  (`HostPadState::from_gamepad`), so A and the bumpers act on an Xbox pad.

  While it is on the game is handed neutral pads (`agent_flycam::gate`,
  added to the input manager after the debug menu's, so an open menu keeps
  the pad), so the unit stands still, and `render.view.current` reports the
  camera with `private: true`. The movement is Theater's free camera:
  `spectator_view::Pose::fly`, which `ReplayCamera::control` uses for its
  free mode too, at Theater's 6 world units and 2 radians a second.
  `render.view` or `render.spawn_view` (either replaces the camera),
  `render.view {reset: true}`, a map change or a new game turn it off, and
  the camera is drawn only while the scenario it started in is loaded.

  Paused, the camera keeps moving: the step runs on each input sync over
  the wall time since the last (at most 0.1 s), not on a game tick. A pause
  that holds the game thread (`session.pause`, and `host.pause` as the
  window applies it) draws no new frame, so the picture changes when the
  game next draws one: `host.step` for one tick, or a resume. The setup is
  pause, fly, `host.step`, `render.capture`.

  Mouse motion over a held game is unread: it lands as one turn on the
  game's next pad read, or is dropped once it has waited a second.

  Types: `FlycamParams` and `FlycamReply` in `crates/extensions/agent-proto-render/src/render.rs`; the
  method in `crates/extensions/game-render/src/agent_spawn_view.rs`, the
  camera and its gate in `crates/extensions/game-render/src/agent_flycam.rs`.
  The debug menu's View page has **Free camera**, **Camera speed** and
  **Teleport to camera** (`sim.state.set` to the camera's eye and facing).
- **`render.head`.** Turns the drawn camera of local player `player`
  (0 to 3, default 0) by a view-only head-look offset: `yaw` and
  `pitch` in radians, in `render.view`'s conventions (yaw about +z from
  +x towards +y, pitch up positive), stored clamped to ±45° and ±30°.
  `{reset: true}` zeroes the offset, keeping the player; it takes no
  other params. The offset turns only what the game draws
  ([vr-head-look.md](../game/vr-head-look.md)): the aim, movement and
  netcode keep the controller's view. The method answers `null` at the
  tick boundary, so a scene's views agree on one pose. Missing `yaw`
  or `pitch`, a non-finite angle, a `player` outside 0 to 3, or `reset`
  with other params give `INVALID_PARAMS`. Types: `HeadParams` and its
  `check` in `crates/extensions/agent-proto-render/src/render.rs`, the method
  in `crates/extensions/game-vr/src/head_look_glue.rs`.
- **`head.testcard`.** Sends a known colour, grey and resolution card through the real eye encoder in place of the eyes while a headset is on the `/eyes` stream, at the size the eyes were read at; `{on: false}` returns the eyes. The card and how to read a headset screenshot against it: [vr-head-look.md, "Colour and the test card"](../game/vr-head-look.md#colour-and-the-test-card). In `crates/extensions/game-vr/src/head_look_glue.rs`.
- **`render.head.current`.** Reads the head-look offset a producer set
  and what the last scene did with it: `enabled`, `player`, the
  offset's `yaw` and `pitch` (already clamped), the clamps `yaw_limit`
  and `pitch_limit`, `overtaken_yaw` and `overtaken_pitch` (what the
  window's edge has turned into the player's own facing so far), and
  `applied`, one row per game view the last scene turned (`view`,
  `player`, `yaw`, `pitch`), in the order the views opened; empty when
  no scene has drawn. `enabled` is false and the angles 0 before any
  producer speaks; after a recenter the offset is enabled at (0, 0).
  Types: `HeadCurrent` and `HeadAppliedView` in
  `crates/extensions/agent-proto-render/src/render.rs`, the method in
  `crates/extensions/game-vr/src/head_look_glue.rs`.
- **`render.capture`.** With `lighting: "retail" | "dynamic" |
  "relight-on" | "relight-off"` (the lights alone; `evolved` and `vibey` read as
  `dynamic`) or `options: {lighting, reflections, anti_aliasing, ...}` (each a
  row's value name, `lighting` `retail` or `dynamic` with the
  knobs it sets, and the knobs `shadows`, `lightmaps`
  named apart over it, [graphics-options.md](../../engine/native-render/post/graphics-options.md),
  "Internal knobs"; a row left
  out is the setting's value, a bad name is `INVALID_PARAMS`, and `options`
  also excludes `pass` and `game_id`), the native
  renderer draws a sealed scene into a private target. The reply's
  `options` names the rows asked for, and `render.frame`'s and
  `render.stats`' frame stats name the `options` each frame was drawn with. The default is
  the latest sealed scene. An explicit `tick` selects that exact scene
  tick, up to 240 ticks ahead of the latest seal. The draw uses the
  resolution shown for that particular present, including a frame the
  backend showed from its 1x reference, on the display's own grid when
  `RenderScale::replayable_display` accepts it (3440x1440 and 5120x1440
  included; `docs/engine/native-render/post/high-resolution.md`). The answer includes the tick,
  present, summary hash, lighting and a fresh PNG path. The most recent
  successful private capture retains its scene for another request with
  the same tick. A failed original Swap gives `UNAVAILABLE` with
  `reference present failed` for that scene. Other retained ticks stay
  available. Pass both paths to `render.compare` to compare the modes
  while play continues.
  A renderer reset releases the retained scene. A missing private
  renderer or an unreplayable scene gives `UNAVAILABLE`. Combining
  `lighting` with `pass` gives `INVALID_PARAMS`. The override applies
  only to the private draw. The relight modes require a run started with
  either reconstruction selected and a matching installed bake. Each
  successfully recorded world stage counts selected ranges that bind a page
  whose baked states differ.
  Zero such ranges across the whole frame gives `UNAVAILABLE` with
  `no native world range in this scene uses the installed lightmap`.
  `lighting` in a successful reply echoes the requested state.
  See the [three-render comparison](../../engine/native-render/lighting/relighting-review.md).
  Tests: `private_captures_draw_the_same_pinned_scene_with_each_requested_mode`
  and `retained_stage_uses_the_current_private_attachments_on_every_draw`.

  Before the first game tick, `render.capture {}` takes the next sealed
  present, including a campaign loading frame. Empty swaps pass over the
  request. The reply gives the present number and a tick of zero if the
  game has yet to tick. The PNG is `frames/capture-<pid>-<seq>-boot.png`.

  Once the game ticks, without `lighting`, the frame is taken for game tick `tick` (as `at.tick`
  counts it; default the next one, at most 240 ahead). The frame of a
  tick is the present that follows it: the first present after the tick
  has ended. `tick` in the answer is the last tick that ended before that
  present, which is later than the one asked for when the game ran two
  ticks in one frame; `present` numbers it as `H2_BOOT_GFX`'s
  `frame-N.png` does. Without `pass`, the image is the frame as the native
  renderer presented it, at the presenter's size (the window's drawable,
  or the resolution setting's size headless), before the display's gamma
  ramp. The sealed frame of that present carries a readback
  (`crates/extensions/game-vr/src/frame_writer.rs`); the frame owner reads
  the presenter back right after presenting it
  (`crates/engine/native-render/src/frame_owner.rs`) and writes
  `frames/capture-<pid>-<seq>-tick-<tick>.png` under the cache directory.

  | Run | Whole-frame capture |
  |---|---|
  | `h2 play` (window) | yes |
  | `h2 serve`, `h2 run` with `H2_BOOT_GFX=<dir>` | yes, on a headless GPU (`H2_BOOT_GFX_EVERY=never` writes no other PNGs) |
  | `h2 serve`, `h2 run` without it, light hosts, sim mode | `UNAVAILABLE`: no renderer |

  The capture answers `UNAVAILABLE` when its selected tick's present sealed no frame or when the mailbox replaced
  the frame before the frame owner drew it (it keeps up to 8 frames a capture reads back; frame-scene.md, section 6); ask again.

  With `pass`, the frame recorder (`render.frame`) is armed at the end of the tick
  before and reads that pass back at 1x as `render.frame`'s `snap` does
  (the file is the snapshot's); it replaces a `render.frame` arming not
  yet done, and one made while it waits makes it answer `INTERRUPTED`. `scene_hash` is the sealed scene's
  summary hash at that present (from `render.scene`'s source); `null`
  with no source registered. The answer waits for the
  frame (up to the agent's 300-tick limit for deferred answers); a
  paused game holds it. A new `render.capture` replaces one still waiting,
  which answers `INTERRUPTED`.

  A capture reads back only its selected frame. Capture does not wait for
  unresident scene content (framescene.md 9.2).

  For a Live gallery capture, pass the capture session's `game_id` after
  selecting a spawn view. The method waits for a whole frame that draws
  that view at or after the requested tick. The result includes
  `source: {game_id, map_id, map, camera, digest}`. The game resolves the
  draw's cache alias to the installed package's full `MapId` and base map name.

  `camera` gives the world-space `position`, `forward` and `up` the renderer
  uses. `digest` is the SHA-256 of the exact PNG the display writer saves.
  The Live CLI adds the capture permit when it submits the image.
  `game_id` cannot be combined with `pass` or `lighting`.
- **`render.object`.** Why one object is or is not drawn in the last
  sealed frame, by the stage of the native gather that decided it. Types
  in `crates/extensions/agent-proto-render/src/render.rs`
  (`RenderObject`, `RenderObjectStage`, `object_stage`); the source is
  `crates/extensions/game-render/src/render_object.rs` (`game_render::render_agent::set_object_source`),
  reading the guest's state now and the frame's verdicts from
  `render_bridge::object_ledger`, a page the object stage and each view's
  gather write while a frame builds and the seal publishes. `id` is a
  `world.object` id (`scenery.e591027a`, `player.0`) or a bare handle
  (`0xe3d00161`), which also reaches objects `world.query` does not list;
  `view` names the view (`game:0:0`); without it the answer is for the main player view, the lowest-keyed game view that is not a texture camera's copy (a copy's index carries `0x80`, as `game:255:128`), and `"all"` answers that view and lists every view's own answer in `views`.
  `outcome` is `drawn` (an instance with opaque parts), `partial` (an
  instance whose parts draw in other layers' items only) or `not_drawn`;
  then `stopped_at` is the first failing stage and `reason` its text. A
  ledger page of another frame than the sealed scene (a frame sealed
  between the two reads) answers without verdicts and says so in
  `reason`: ask again. `stages`, in the order an object passes them, each
  `{stage, verdict, detail, data?}` with `verdict` `pass`, `fail`,
  `info` (read, not a test) or `unknown` (the frame carries nothing):

  | `stage` | What it reads |
  |---|---|
  | `state` | The live guest state of the handle (`fail` when the slot is free or holds another salt): header flags (`0x10` deleted), body flags (bit 0 hidden), parent, definition and its render model, the origin (body `+0x64`), the bounding sphere (`+0x30`, `+0x3c`) and the scenario placement. A cinematic's animated objects keep their origin where it was made; their nodes, not the origin, place them, so `world.object`'s `pos` can read `(0, 0, 0)` for a drawn object. |
  | `cluster` | The header's cluster against the view's visible clusters (`info`); `data` has `visible_cluster_list` (the reached cluster indices) and `start_cluster` (the walk's start, `0xffff` for none), so a probe can replay the view. |
  | `object_list` | The view's object list. A `fail` names the cause: culled by the view's clip (portal windows, the view sphere or none) from which cluster, with the sphere tested; dropped by a full list; dropped by the first-partition type flag; the view's no-objects flag; or not referenced by any of the reached clusters (nothing tested it). The causes come from `scene_extract::visibility::objects::object_set_explained`. `data` carries `visible_cluster_list` and `start_cluster` as in `cluster`. |
  | `records` | What the object stage did with a listed object: left to another stage (the first-person owner, Forge's parked control), no render records (`NoRecords`: suppressed by it or an ancestor being deleted or hidden, no render model, LOD opacity 0 from the model's own distances (hlmt disappear distance `+0x28` tested before begin-fade `+0x2c`, as `0x0004baf0`; never its pixel size), or no permutation or region selected; or records that belong only to its attachments), left out because the stage returned before any object (no object load for the map, the loader finished without models, the models still loading) or because the held marker replaced it, extraction refused (stale pose, function overlay, any other named refusal), model not resident, the builder's refusal, or the instance made with its sections, parts and where they draw. |
  | `parts` | The instance's opaque (layer 3) parts in the scene; with none, the stage's cause, including each part the stage dropped and why. `data.list` has one row per part: `section`, `part`, `layer`, `shader` and `template` by tag name (`shader_datum` the datum), `implementation` (the index the record picked), `layer3_implementations` (how many the pass declares), the picked implementation's `vertex_shader`, its texture `stages` (`stage`, `source`: `bitmap`, `default`, `lightmap`, `engine:N`, `unset` or `none`; `bitmap` by tag name; `bound`) and the engine `inputs` it reads with where each lands. `every_stage_bound` is false when a stage has nothing to bind (an `unset` slot, or a bitmap the map does not hold); the stage then `fail`s and `parts_with_unbound_stage` counts those parts. The material is resolved from the loaded map's tags as the native load resolves it (`crates/extensions/game-render/src/render_object_shaders.rs`); the GPU's own bind is not read, and a map whose tags do not read gives `error` and a null `every_stage_bound` for the part. |
  | `lighting` | What the object is lit with (`info`; `unknown` when the instance carries no lighting): `sample_point` (body `+0x30`, the bounding sphere's centre, which `0x0003dfe0` samples; `origin` is body `+0x64`, which the sample never reads), `cinematic` (body `+4` bit 24, `object_uses_cinematic_lighting`) and `source` (`scene_block` or `sample`), `arm` (which arm of `0x000d4080` builds a sampled record: `level` where a game's level source lights the objects, `engine::render::level_light`, with its name in `level_source` (a Halo 3 level's probes); `halo1` on a level whose `ltmp` carries Halo 1's marker, `engine::render::object_lighting::light::halo1`; else `default`), the lights the instance draws with (`ambient`, `primary_colour`, `primary_direction`, `secondary_colour`, `secondary_direction`: the lighting's `+0x10`, `+0x30`, `+0x3c`, `+0x48`, `+0x54`), the lightmap sample (`+0x1c`), the colour slots (`colour_count`, `colour_slots`, `implementation_byte`), and the scene block's lights read now (`scene_block`: ambient, both lights, falloff). `sun_receive` (the Dynamic launch's live-sun term is compiled into lit passes) and `direct_share` (the share of the record that term scales by the shadow). `scene_block_copied` says whether the lighting's `+0x10..+0x64` equals the block's `+0x1c..+0x70`, which a cinematic-lit object must; the detail names a mismatch and an all-zero light (an object that draws black). `ray` is the last lighting sample of this handle (a root; `engine::sim_lightmap::object::trace`), null before one: `unlit` (why the structure counts as unlit), per direction `queries` (each collision query: `hit`, the `object` hit, and the `structure` walk of `0x0014ac60`: `kind`, `leaf`, `plane`, the run's `cluster` and `run_count`, `section_resident`, `plane_matches`, the `triangle` that holds the hit), `resolved`, `sampler` (`0x000d1e10`'s EAX: 0 or 3 a texel, 1 no lightmap page) with the sampled `light` and `albedo`, `sky`, `sampled`, and `reason`, where it stopped. A ray whose hit was lit by a lightmap page has `page`: the `page`, `palette` and lightmap `uv` it read, `0x000d2f90`'s `result`, the retail page's `page_light`, our bundle's `bundle_light` (null where the bundle did not answer) and `from` (`bundle` or `retail_page`); the detail names the page and which light stood. `light_source` says where the record's light comes from (`frame_scene::LightClass`): `sample` (its own), `root_sample` (an attachment, its root's), `structure_light` (body `+0xd0`, the active structure's light `structure_light`) or `scene_block`; `holds_sample` is body `+0xc1` bit 0 (a lit record is never sampled again); `bundle` has `installed` (a bundle light is installed for the BSP) and `answering` (it answers now: the Lightmaps row is Rebaked). An object with no instance in the view but one in its first-person view (the first-person owner) reads that instance's lighting, and `instance_view` names the view (`first_person:0:0`; null otherwise). `sample_point` (body `+0x30`, the bounding sphere's centre, which `0x0003dfe0` samples; `origin` is body `+0x64`, which the sample never reads), `cinematic` (body `+4` bit 24, `object_uses_cinematic_lighting`) and `source` (`scene_block` or `sample`), the lights the instance draws with (`ambient`, `primary_colour`, `primary_direction`, `secondary_colour`, `secondary_direction`: the lighting's `+0x10`, `+0x30`, `+0x3c`, `+0x48`, `+0x54`), the lightmap sample (`+0x1c`), the colour slots (`colour_count`, `colour_slots`, `implementation_byte`), and the scene block's lights read now (`scene_block`: ambient, both lights, falloff). `sun_receive` (the Dynamic launch's live-sun term is compiled into lit passes) and `direct_share` (the share of the record that term scales by the shadow). `scene_block_copied` says whether the lighting's `+0x10..+0x64` equals the block's `+0x1c..+0x70`, which a cinematic-lit object must; the detail names a mismatch and an all-zero light (an object that draws black). `ray` is the last lighting sample of this handle (a root; `engine::sim_lightmap::object::trace`), null before one: `unlit` (why the structure counts as unlit), per direction `queries` (each collision query: `hit`, the `object` hit, and the `structure` walk of `0x0014ac60`: `kind`, `leaf`, `plane`, the run's `cluster` and `run_count`, `section_resident`, `plane_matches`, the `triangle` that holds the hit), `resolved`, `sampler` (`0x000d1e10`'s EAX: 0 or 3 a texel, 1 no lightmap page) with the sampled `light` and `albedo`, `sky`, `sampled`, and `reason`, where it stopped. |
  | `first_person` | Present when the view's first-person view (`first_person:<player>:<view>`) holds instances keyed by the handle: the first-person owner's arms and VR own body, or a held weapon's first-person model (`info`). `data.instances` has one row per instance: `role` (`own_body` when its model is the one `vr.body` reports, else `first_person_model`), `model`, `definition`, `sphere_centre`, `sphere_radius`, `parts`, and `lighting` with the fields of the `lighting` stage's copy (`owner`, the record whose light it is; `ambient`, both lights and directions, `sample`, the colour slots, `direct_share`). Every instance is lit from its first-person row's lighting owner's record (`setup::viewmodels`), so a unit's arms and own body carry the same words: `same_lighting` (null with one lit instance) says whether they do, and the detail names a difference. Code: `first_person_stage` in `crates/extensions/game-render/src/render_object.rs`. |
  | `gpu` | What the objects stage's encode did with the object's draws, from the tap in `crates/engine/native-render/src/object_tap.rs`. The ask arms the handle (`object_tap::arm`); nothing is recorded for any other object, and arming another handle drops the records. The first ask answers `unknown` (`data.was_armed` false); ask again after a frame has encoded the pass. Then `pass` when a draw made packets, `fail` when every draw was dropped (and, when no earlier stage failed, `stopped_at` is `gpu`). `data.draws` has one row per planned draw of the object in the view: `pass` (`objects:view0:opaque`, `:late`, `:mirror` on a mirror or probe replay; `:plan` for a draw whose plan was refused, `:held` for a pass held for a pipeline not yet resident, and `:planned` for a part the scene holds that no encode made a packet for, all before the encode). The rows are one whole frame: every encode of every pass and view adds to the set, and the next scene frame replaces it, `outcome` (`encoded`, `dropped` or `planned`) and `reason`, `target` (texels), `part` (the index in the model's lit set; a `planned` row's, the index in its section), `section` and `section_part` (the part as the `parts` stage names it, `s<section>p<section_part>`: a `planned` row is met by the draw of the same section, part and implementation), `implementation`, `program`, `buffer`, `packets`, `ranges` (`[first_index, index_count]` per packet), `base_vertex` (0: indexed packets read from vertex 0), `part_indices`, `palette` (`[first, count]` rows in the scene's node palette), `cull`, `front_face`, `depth_write` and `depth_compare` (the pipeline's own, as the encode builds it on the pass's depth format; a draw held before any encode reports the plan's), `blend`, `alpha_test`, `color_writes`, `stencil` and `stipple`. When a draw has uniforms, `pixel_argb` holds packed 0xAARRGGBB colours for c0 and c1, each with slots 0–7 and the final combiner at slot 8. `fitted_light` reports the sky fit marker in the uploaded light record, including zero direct light. `ambient_fill` says the program supplies the missing ambient weight on that draw. Both fields are absent without uniforms. Types: `RenderObjectGpu`, `RenderObjectGpuDraw`. Layer draws use `objects:view0:layerN` with the handler number, including `objects:view0:layer15` for sorted transparency. Main and replay draws can share a part. The `parts` stage lists only opaque layer 3. |

  With `render.scene {"dump": true}` an instance with no parts has a
  `no_parts` string in the scene file's `instances` row, the same cause
  as `parts`. The ledger keeps one frame; a map change clears it.
- **`render.target`.** One render target of the next frame that walks, as a
  PNG under the game's `frames` directory (`target-<pid>-<n>.png`, always
  RGBA8; `format` is the texture's own, `Rgba8Unorm` for every frame-graph
  colour target). Types in `crates/extensions/agent-proto-render/src/render.rs`
  (`RenderTargetParams`, `RenderTargetReply`); the reader is
  `crates/engine/native-render/src/target_tap.rs`, answered by the frame
  walk (`frame_graph.rs`, `Walk::tap`), and the source is
  `crates/extensions/game-render/src/render_target.rs`
  (`game_render::render_agent::set_target_source`). The call waits for that frame in
  wall time (30 s, not ticks: a headless game ticks far faster than the
  render thread draws) and replaces an earlier `render.target` still
  waiting. It fails at once with the reason when the frame ends without
  the `stage` run asked for, and after 5 s when no frame has walked at all
  (`target_tap::NO_WALK_AFTER`: no renderer is drawing).

  | Params | Reads |
  |---|---|
  | `{engine_texture: 17}` | the scene snapshot (`snapshot_gpu`, the guest's `0x000352e0` copy, 320x240 at render scale 1) as the frame took it last, at the frame's end; an error if no sorted handler took one. Other engine textures are refused |
  | `{target}` | a frame-graph target at the frame's end: `scene_colour`, `previous_display`, `game:<n>` (entry `n` of the game's table, decimal or `0x`) or `game:<n>:<level>` |
  | `{target, stage, nth?}` | the same target right after the `nth` run (from 0) of the stage named `stage` (`Stage::name`, as `render.frame` lists the entries), so a layer's own output is read before later stages draw over it |
  | `{target: "game:0x15", stage: "ocean_mirror"}` | the ocean's reflection target after the mirror drew the world and objects in it (Reflections Planar or Full; `frame_graph::mirror::MIRROR_STAGE`), before its sky; `stage: "sky_reflection"` reads it after the sky, the whole of what the water samples |

  Depth targets and non-RGBA8 formats are refused by name. The snapshot is
  one scratch texture per target copy, so an engine-texture read at the
  frame's end shows the last snapshot the frame made; read the target
  after the stage to see the colour a snapshot was taken from.

  ```sh
  h2 agent render.target '{"engine_texture": 17}'
  # {"path":".../frames/target-4242-1.png","width":320,"height":240,"format":"Rgba8Unorm"}
  ```

- **`render.particles`.** The particle systems of the set the game last
  published to the frame graph, in draw order, with what their particles
  hold. Types in `crates/extensions/agent-proto-render/src/render.rs`
  (`RenderParticlesParams`, `RenderParticles`, `RenderParticleSystem`); the
  source is `crates/extensions/game-render/src/render_particles.rs`
  (`game_render::render_agent::set_particles_source`), computed on request on the CPU
  from the published set (`native_render::particle_ranges` evaluates size,
  alpha and colour as the update's `evaluate` does). A set with no particle
  is not published, so it answers `total: 0`. `total` counts the set before
  the filter and limit.

  | Field | Meaning |
  |---|---|
  | `prt3`, `datum` | the `prt3` tag's path (absent when the map does not name it) and datum |
  | `template`, `blend` | the shader template's name; the `Blend` (`Alpha`, `Additive`, `MultiplyAdd`, `Glass`, `AdditiveTint`, `AlphaTest`, `AlphaTint`, `Distortion`) |
  | `live`, `births` | particles the system holds this frame (the set is the frame's particles alone); those at age 0 |
  | `drawn`, `stage`, `skipped` | whether the particle stage draws the system (`stage: "particles"`, slot 9 after lights), else why not: no particle, or `pass.particles.distortion` off. The GPU's own refusals (capacity, sprites) are in `render.stats`' `effects.particles` |
  | `invisible` | particles whose size or alpha is not above zero |
  | `size`, `alpha` | `{min, max}` of the walk's size (world units) and alpha, alpha before the pack clamps it |
  | `colour` | `[r, g, b]` `{min, max}` as drawn, 0 to 1 |
  | `age`, `normalized_age` | `{min, max}` seconds, and over lifetime |
  | `bbox` | `[min, max]` corners around the particles' world positions |
  | `nearest` | distance from the main view's camera to the nearest particle; absent with no sealed scene |
  | `origin` | where the system was born in the world (its effect location's emitter origin, `particle_set::System::born`): the point the draw's side test reads for all of its particles. Absent where the walk gives none (a location riding with the camera, a pogo layer) |
  | `behind_surface` | particles the main view sees through a surface, a transparent structure part that the list draws before the effects. With an `origin` it is 0 or `live`, as the segment from the eye to the origin crosses one; without, it counts the centres whose segment does. The tested point first moves 0.05 world units towards the eye. Only the opaque depth hides those particles; the rest of `live` are hidden by the surfaces too ([native-particles.md](../../engine/native-render/objects/native-particles.md#surfaces-in-front)). This is the CPU copy of the draw's per-particle side test (`native_render::surface_depth::behind_surface`). Absent when the view gives its particles no surfaces, and for first-person systems |
  | `surface_parts` (top level) | the transparent structure parts that the main view's particle stage last used as surfaces; absent with Soft Particles off or with no surface before the effects |
  | `sheet`, `flags`, `sequence` | with `sprites: true`: the sheet's `[width, height]` in texels; the definition's flags in hex (`particle_system`'s `RANDOM_SEQUENCE`, `NO_BLEND`, `FIXED_WINDOW` and the rest); `[first, random pick, sequences]` |
  | `sprites` | with `sprites: true`: the sprite table in order, each `{sequence, frame, frames, window, registration, texels, edge, edge_alpha, peak}`: its place in the table (`frames` the sequence's own count), `(u0, u1, v0, v1)` and the registration in the sheet's uv, the window in level-0 texels (inclusive), and the largest `max(r, g, b) * a` and alpha on its left, right, top and bottom edges and the largest inside (`native_render::particle_set::sprite_edges`). An edge well above 0 draws the quad's boundary as a hard line |

  A range with no value reads 0 to 0. The effect tag a system came from is
  not known to the renderer, so there is no effect path.

  ```sh
  h2 agent render.particles '{"filter": "hyperspace_ripple"}'
  h2 agent render.particles '{"filter": "energy smoke", "sprites": true}'
  h2 agent render.particles '{"filter": "energy smoke"}'   # behind_surface: particles seen through glass
  ```

- **`render.sun_tiles`.** The object shadows' tiles in the last frame that
  planned any: where each sits in the depth atlas, whose shadow it is, the
  light it was drawn along, and the shape of the caster mesh drawn into it.
  Read-only, from CPU state the object-shadow stage publishes
  (`native_render::sun_tap`, `frame_graph::shadows`); the source is
  `crates/extensions/game-render/src/render_sun_tiles.rs`
  (`game_render::render_agent::set_sun_tiles_source`), types in
  `crates/extensions/agent-proto-render/src/render.rs` (`RenderSunTilesParams`,
  `RenderSunTiles`, `RenderSunTile`, `SunTileMesh`). It answers an error
  until a frame has planned a tile (Shadows Off, the Dynamic lighting or no
  caster plans none). `sphere` is the skinned mesh's, which the tile is
  fitted to. Each request keeps the stage measuring the casters' meshes for
  its next 240 plans, so `mesh` is absent on the first answer and present on
  the next, for the tiles of those plans.

  | Field | Meaning |
  |---|---|
  | `frame`, `atlas_edge` | the sealed frame the plan was made for; the atlas's side in texels |
  | `id`, `handle`, `definition` | the planner's key (scene view in the high 32 bits, object handle in the low); the caster's handle, as `world.object` names it; its object definition datum |
  | `rect` | `[x, y, width, height]` in atlas texels |
  | `sphere`, `towards_light`, `strength` | the caster's bounding sphere (centre, radius), the unit vector the tile is drawn along (towards the light) and its final strength |
  | `redrawn` | the tile was cleared and drawn this frame, not kept from an earlier one |
  | `mesh.triangles`, `mesh.bounds`, `mesh.longest_edge` | the caster mesh as drawn: its triangle count, its box in tile space (x and y -1..1 and z 0..1 across the sphere; `[min, max]`) and its longest edge in world units |
  | `mesh.far_vertices`, `mesh.dropped_far_triangles` | vertices of the drawn mesh beyond 1.5 radii of the sphere (none while the guard holds), and the triangles `sun_casters::skin_within` left out for one |
  | `path` | with `png`, the tile's atlas region as a grey PNG, white the cleared far plane |

  A bound far outside -1..1 in x or y, or a `longest_edge` several radii
  long, is a triangle skinned wrongly: its depth draws as a straight stripe
  across the tile. `png: true` waits for the next frame that walks and reads
  the whole atlas back (64 MB), so it is slow; the files are named
  `sun-tile-<pid>-<n>-<id>.png` under the game's cache dir (`frames/`),
  where `h2 lab` copies them.

  ```sh
  h2 agent render.sun_tiles '{"png": true}'
  ```

- **`render.census`.** The frame step's guest reads that its `FrameWorld`
  snapshot did not answer: every read a reader running over
  `render_bridge::sim_view::SimOwned` makes outside the sim's objects and
  players, counted by `engine::read_census` under the frame-ledger step
  open on the reading thread (`engine::frame_ledger::current_step`) and
  the region the address lies in. Types in
  `crates/extensions/agent-proto-render/src/render.rs` (`RenderCensusParams`,
  `RenderCensus`); the answer is `game_render::render_agent::census_reply`
  ([sim-render-split.md](../../engine/sim-bridge/sim-render-split.md),
  "The read census").

  | Field | Meaning |
  |---|---|
  | `frames` | frames the ledger began since the census started (`reset`, or the process) |
  | `reads`, `per_frame` | every row's reads, and over `frames` |
  | `rows[].step` | the frame-ledger step (`sim_frame_<step>_ns`'s name: `draw_view`, `gather`, `attachments`, ...), `none` outside every step |
  | `rows[].region` | `image` (the executable's code, data and globals, below `0x00600000`), `arena` (the game-state arena behind `0x004e6080`), `physical` (read through `0x80000000`: resident geometry and vertex streams), `other` (tag data and the heaps) |
  | `rows[].bytes` | bytes those reads asked for |
  | `off_thread` | reads on a thread other than the frame step's (the render thread's planning); zero is the goal |
  | `live_reads` | frame readers that found no `FrameWorld` installed (`frame_world::live_reads`), since the process started |
  | `pages` | with pages armed, the most-read 4 KiB pages, most first |

  Each read costs two relaxed atomic adds; armed pages add a short lock,
  so arm them for a measurement and disarm after.

  ```sh
  h2 agent render.census '{"reset": true, "pages": true}'
  # ... let 300 frames run ...
  h2 agent render.census '{"pages": false}'
  ```

- **`render.pick`.** What is under one point of a view in the last sealed
  frame, nearest first. Types in `crates/extensions/agent-proto-render/src/render.rs`
  (`RenderPickParams`, `RenderPick`, `PickHit`, `PickPart`); the source is
  `crates/extensions/game-render/src/render_pick.rs` (`game_render::render_agent::set_pick_source`).
  `x` and `y` are window pixels from the top left, or fractions of the
  window when both are at most 1 (`unit` says which when it matters:
  `pixels` or `fraction`). The window is the one the UI is drawn at
  (`render.stats`' `ui.output`). `view` is a view key; without it the
  main player view, as `render.object` chooses it. The view is taken to
  fill the window. The ray uses `RenderCamera::ray` with the display lens.
  When an editor moves the private eye between seals, game view zero
  uses the live position and orientation as the display does. The lens
  and the list of objects still come from the sealed scene.

  | `kind` | Tested against | Fields |
  |---|---|---|
  | `structure` | the triangles the native world draws, opaque and transparent parts, both faces (`native_render::world_pick`, through `render_bridge::native_world::pick_structure`); the nearest hit of each part | `cluster` or `instance` (a placement), `bsp`, `material` (index into the BSP's materials), `part`, `triangle`, `bary` (the point's barycentric weights in the triangle), `vertices` (the triangle's three vertex indices in its section's vertex stream, in `bary` order), `shader` (the tag's name), `parts` |
  | `object` | the bounding sphere of each object in the view's gather list (`tested: "bounding_sphere"`); deleted and hidden ones are left out | `handle` and `id` (the same `0x` handle, which `render.object` and `world.object` take), `definition` (the tag's name), `cluster` (as the guest holds it) |

  The structure is the drawn world, not the collision BSP: the pick names
  what is on screen with the shader it is drawn with, which the collision
  BSP's material index cannot. `parts` lists the native draw parts of the
  hit's cluster or placement whose shader is the hit's, as
  `{layer, part, toggle}`: layers 3 and 15 from the world, the other
  layers from the view's layer passes. `toggle` is the `render.toggle`
  name that hides that part (`structure.cluster7.part2`), so a pick that
  names a wrong-looking surface can be checked by hiding it. An object's
  region and permutation are not read. `notes` says what could not be
  tested (no resident world yet, objects left out). A sphere is wider than
  its model, so an object hit nearer than a wall may be only the sphere in
  front of it.

  **Which lights lit the point.** `lights: true` (and
  `render.lights.mask`) arms the light probe
  (`native_render::light_probe`, `game_render::render_agent::set_lights_source`, the
  game's `render_lights.rs`). The next frame that walks draws each
  light's own packets a second time into a scratch target of the view's
  colour format, cleared to black, over the view's depth read-only
  (`RunPass::probed` in `native_lights_glue.rs`): the same pipelines,
  groups, scissors and discards, so what lands there is that light's
  contribution alone. A pick reads the one texel under the point from
  each light and layer; a mask reads the whole target for the one light.
  Disarmed no stage asks for anything and nothing is made. The call
  answers a few frames later, from the renderer thread (30 s limit).

  `lights` is `[{n, position, layer, contribution, rgb, source?}]`,
  brightest first: `n` is the number `light.skip<N>` takes and the
  `native_lights` log line gives, `position` its origin, `layer` 12
  (diffuse) or 13 (specular), `rgb` the colour the light's draws left
  over black, as the target stores it, and `contribution` that colour's
  Rec. 709 luminance. `source` is `glow` for a glowing object's light
  (Lighting Dynamic,
  [glow-lights.md](../../engine/native-render/lighting/glow-lights.md)) and absent for the game's own lights. A light that left nothing at the point is not listed, so a
  wall that is lit up to a straight line shows as the light whose
  `render.lights.mask` has that edge.

  A light's runs in the frame (the
  receivers of a shadow sequence) add up on their layer. The point is
  taken as a fraction of the display target, so the view must fill the
  window (as for the ray). Draws that write depth or stencil are left out
  and counted in `notes`; the target's format must be an 8-bit RGBA or
  BGRA or `Rgba16Float`. A frame with no light stage answers `lights: []`.

  ```sh
  h2 agent render.pick '{"x": 640, "y": 300, "unit": "pixels", "lights": true}'
  # lights: [{"n":3,"position":[4.2,-1.0,2.6],"layer":12,"contribution":0.31,
  #   "rgb":[0.35,0.29,0.22]}, ...]
  h2 agent render.lights.mask '{"n": 3}'    # {"path": ".../lights-<pid>-<seq>.png", "lit": 48210, ...}
  ```

  `transparents: true` tests the ray against every structure part drawn
  in layer 15 (the world's sorted transparents) and in the frame's other
  non-opaque structure layers (the view's layer passes except 1 and 3:
  5, 7, 8, 20 and the like), with the triangle test the opaque pick uses
  (`native_render::world_pick::pick_where`, through
  `render_bridge::native_world::pick_parts`). The answer's `transparents`
  lists each crossed part, nearest first, beyond `limit` and including
  parts behind the opaque hit:
  `{cluster | instance, part, layer, shader, distance, point,
  behind_opaque, toggle}`. `behind_opaque` is true when the nearest opaque
  structure hit is nearer. `toggle` is the `render.toggle` name that
  hides the part; a part in two layers is two entries with the same
  toggle, and the toggle hides the part in every layer. A layer-15 part
  with no layer-pass item is listed once, as 15. The pass's blend mode is
  not carried: the scene's layer items hold none.

  ```sh
  h2 agent render.pick '{"x": 0.5, "y": 0.5, "transparents": true}'
  # transparents: [{"cluster":4,"part":9,"layer":15,"shader":"levels\a30\shaders\volume_light",
  #   "distance":7.1,"point":[...],"behind_opaque":false,"toggle":"structure.cluster4.part9"}, ...]
  h2 agent render.toggle '{"name": "structure.cluster4.part9", "on": false}'
  ```

  ```sh
  h2 agent render.pick '{"x": 0.5, "y": 0.5, "limit": 3}'
  # hits[0]: {"kind":"structure","distance":12.4,"cluster":7,"part":2,"material":5,
  #   "shader":"levels\a30\shaders\wall","parts":[{"layer":3,"part":2,
  #   "toggle":"structure.cluster7.part2"}], ...}
  h2 agent render.toggle '{"name": "structure.cluster7.part2", "on": false}'
  ```
- **`world.pick`.** The one thing seen under a point of a view and what is
  behind it, each a pick record naming its source: what Studio's World
  hover and click ask ([world-pick.md](../../apps/studio/world-pick.md)).
  Types and the ordering in `crates/extensions/agent-proto-render/src/world_pick.rs`
  (`WorldPickParams`, `WorldPick`, `PickRecord`, `PickId`, `compose_picks`);
  the source is `crates/extensions/game-render/src/world_pick_agent.rs`,
  registered in the game's `agent_methods.rs` (gpu builds). It reads on
  the call, nothing per frame.

  | `kind` | From | Source fields |
  |---|---|---|
  | `cluster`, `instance` | `render.pick` with `transparents`: a structure hit, or a non-opaque part the ray crosses (`transparent`) | `bsp`, `cluster` or `instance` (placement), `part`, `triangle`, `material`, `shader`, `toggle` |
  | `water` | the same, for a part the water renderer draws (`render_bridge::native_world::water_parts`) | as above |
  | `object` | `render.pick`'s sphere hit | `handle`, `definition` |
  | `light` | an active light of the guest's array whose origin is within `radius` window pixels (`lights_agent::picked_lights`) | `handle`, `definition` (the `ligh`), `source` (`placed`, `object`, `effect`), `placement`, `owner`, `marker` |
  | `flare` | an active lens flare entry within `radius` (`render.flares`' entries) | `definition` (the lens) |
  | `decal` | a decal quad of the last sealed frame | `cluster`, `definition` (the bitmap) |
  | `sky` | nothing seen | `bsp` |

  `hit` is a seen light or flare when there is one (not more than 0.25
  behind the nearest opaque surface), else the nearest record, else the
  sky. `under` is the rest, seen ones nearest first, then the `hidden`
  ones behind the opaque hit. `id` is the record's two-word pick ID
  (word 0: kind code in bits 24..32, the BSP in 16..24, the part in 0..16;
  word 1: the owner, a water placement with bit 31 set), the texel layout
  of an `Rg32Uint` pick target; `key` is the same as
  `kind:xxxxxxxx:xxxxxxxx`. Effects and particles are not picked.

  ```sh
  h2 agent world.pick '{"x": 0.5, "y": 0.5}'
  # hit: {"kind":"light","label":"Light · temple_beam (placed light 3)","key":"light:05000000:e9800005",
  #   "definition":"levels\a30\lights\temple_beam","source":"placed","placement":3, ...}
  # under: [{"kind":"cluster","label":"Cluster 4 · bsp 0 · wall shader", ...}]
  ```
- **`render.flares`.** The lens flare array (`0x0051f40c`,
  [d3d-visibility.md](../../graphics/d3d-visibility.md)): every in-use
  entry, with its occlusion test and what its view's last flare pass made
  of it. Types in `crates/extensions/agent-proto-render/src/render_flares.rs`;
  the source is `crates/extensions/game-render/src/render_flares.rs`
  (`game_render::render_agent::set_flares_source`), over the array as the last frame
  left it (`scene_extract::flares` on `game::flare_store`'s render copy:
  between frames the guest's region holds the simulation's bytes, which
  have no entries), the native query's slots
  (`render_bridge::native_flare_query::readings`) and the pass's record
  (`render_bridge::flare_pass::last_walk`).

  An entry is one submitted flare: `lens` the lens tag (`datum` its
  handle, `lens_flags` its byte at `+0x28`), `view`, `class` (0 to 3 the
  draw pass walks, 4 the sun's, 5 the water's), `owner` the key's owner
  field (an object attachment's object index), `position` the point it was
  submitted at, and `active` whether it was submitted this frame (an
  inactive one is freed by the next read). `byte` is the visibility the
  reader carried from a test two frames back (`visibility` the same as
  `0..1`), `area` the last test quad's expected count in pixels. `slots`
  holds the entry's test in each of the three sets: `ended` the set's
  bitmap bit, `state` `none`, `pending` (the GPU count is not back) or
  `counted` with `count`, the samples that passed the depth test.
  `query_set` is the set this frame's test writes, `read_set` the set the
  reader takes. `last_pass` is the entry in its view's last flare pass:
  `stopped` where the callback drew nothing (`no_lens`, `no_reflections`,
  `hidden`: its visibility, a linked entry's folded in, was 0), the
  `visibility` and own visibility it read, the `brightness` its
  reflections scale, each reflection made (`index` in the lens's list,
  `brightness`, `radius`, `colour`), the ones passed over (`skipped`) and
  whether it went on the late glow list. `passes` sums each view's last
  pass; `dropped` is the query's `scene_dropped_flare_*` counters.

  A flare that should show and does not: no entry (nothing submitted it:
  the object is not in the gather, or the submit rejected it), `byte` 0
  with `counted` slots of 0 (the test quad is behind the depth it was
  counted against), `pending` slots that never count, or `last_pass`
  stopped, or its reflections at zero brightness.

  ```sh
  h2 agent render.flares '{"view": 0, "lens": "sentinel"}'
  ```

- **`render.first_person`.** What the native first-person draw holds on its
  newest frame (`render_bridge::native_first_person::last`), with the
  loader's state and the tag paths added when asked. Types in
  `crates/extensions/agent-proto-render/src/render_first_person.rs`; the
  source is `crates/extensions/game-render/src/render_first_person.rs`
  (`game_render::render_agent::set_first_person_source`).

  `outcome` is `drawn` when the frame submits parts. A camera that hides
  a posed viewmodel reports `hidden` with its reason in `detail`
  (`forge_monitor` for the Forge editing seat).

  Other outcomes include
  `no_host` and `no_pose` (the pose
  gather `0x0003d2c0` left no model, `detail` names the gate, the names of
  `first_person_gather_<why>` in `render.scene`); `unresident` (a model the
  view draws is not loaded; `missing` is that model with its `load`, and
  `detail` the extract's error); `sections`; `stale_set`;
  `pipelines_warming`; `nothing_drawn` (the view held no part the host
  kept). Each `instances` entry identifies one object's parts in a render
  `family` (`translated` or `halo3`). A model can have parts in both.
  `object` is the owner's handle. `definition` and `model` are tag datums
  with paths when the map names them. `load` gives the loader state as in
  [`vr.body`](agent-api-input.md). `nodes` counts scene nodes for translated
  instances and model nodes for native instances (zero when unavailable).
  `sections` lists section indices and `parts_drawn` counts accepted parts.

  Each part gives `shader`, its `shader_path` when available, and
  `auxiliary_depth`. Translated parts have `layer` 3. Native family parts
  omit `layer` and report their own admission even if another owner draws
  the same model. `drawn` means the host kept the part for submission.
  `why` identifies a missing model, missing family part or skipped pass.
  `layers` counts the other translated layers. `submitted` totals the
  draws across all passes, including native parts when layer 3 is empty.

  For a finite, nonempty skinning `palette`, `matrices` counts the
  section's transforms and `first` gives the first 3×4 matrix with
  translation in the last column. `min` and `max` bound the matrix
  origins in world space before display interpolation. Mesh vertices
  can extend beyond these bounds. `axis_lengths` gives the shortest and
  longest basis vector across the palette. Compare those lengths between
  arms and held models when investigating scale or stretching.

  Native parts expose `change_colours` as four RGB triples in shader order.
  Compare the arm part's first two triples with the live primary and secondary
  palette values from [player.appearance](agent-api-sim.md#the-appearance-playerappearance).
  Held models have their own colour slots.

  Arms that do not show: an instance whose `model_path` is the arms you
  expect (the Elite's `halo1\characters\elite\fp\fp`) with `load.failed`
  or `load.loaded` false (the model never loaded); no instance with that
  path (the representation the pose gather read names other arms: read
  `definition_path` of the owner and the arms the globals' element names);
  `parts` empty or all `drawn` false (a part filter or a pipeline).

  ```sh
  h2 agent render.first_person
  ```

- **`render.effects`.** The contrail ribbons, effect quads, billboards
  (light volume samples, lens flare reflections) and weather plates of
  the last sealed frame's views, as the ribbon stage draws them. Types in
  `crates/extensions/agent-proto-render/src/render_effects.rs`; the source is
  `crates/extensions/game-render/src/render_effects.rs`
  (`game_render::render_agent::set_effects_source`). Particles are
  `render.particles`'.

  Each item names its `view` (its index in the sealed frame, as
  `render.scene`'s `views` list them), `kind`, `owner` (a ribbon's or
  quad's effect datum index), the bitmap (`bitmap`, `bitmap_name`,
  `image`, and `bitmap_size` and `bitmap_mean` once the game registered
  it), the blend (`blend`, `blend_name`), the material's `flags` and
  `map_flags`, `depth_tested`, the vertex count, the first vertex's
  `position` and `colour`, and whether the stage draws it (`drawn`, with
  the `refused` reason when not). A weather plate adds `plate`: each
  layer's `scroll` as the game gives it and `drawn_scroll` as the stage
  draws it (in `[0, 1)`), the layers' `size`, the `tint`, the sheet's
  `window`, the element's two depth words (`extent`) and the view depth
  in world units the sheet stands at (`depth`, from
  `native_render::weather_scene::placed`; absent when the placement
  refuses the plate). The plate fades in over what lies further than
  `depth`, full by `extent[1]` ([native-particles.md](../../engine/native-render/objects/native-particles.md#weather));
  `pass.weather` skips the plates alone ([agent-api-edit.md](agent-api-edit.md),
  "Pass toggles"). An item in the wrong view draws under
  that view's camera: a projectile's ribbon or glow belongs to the game
  view, not the first person's.

  ```sh
  h2 agent render.effects '{"kind": "light_volume", "limit": 20}'
  ```

- **`render.scene`.** Map activation or snapshot load clears the last
  scene and any private capture pin immediately. `sealed` stays false
  until a frame on the new timeline seals. The last sealed `FrameScene`
  comes from the source the frame step registers (`game_render::render_agent::set_scene_source`, in boot's
  `scene_glue` over `render_bridge::scene_step`): whether
  one has been sealed, its map epoch, frame, tick, summary hash and cut
  reasons; per view (`key` is `kind:player:view`, `game:0:0`, the first
  person's `first_person:0:0`) whether it
  cut, its clusters, instances, parts, rows, guest-selected lights
  (`lights`), all light candidates including those selections
  (`lights_candidates`), candidates with both constant sets and any
  required projection (`lights_with_constants`), shadow maps (its
  lights that cast their shadow), its lights by each layer their passes
  draw (`light_layers`, `"10"` to `"14"`), the items of its typed layer
  draws by layer (`layer_items`) and those the guest still draws
  (`layer_remainder`), the
  instances the guest still draws (`remainder`), its parts by how they
  draw beyond their material (`part_flags`: `stencil_mark`, `strip`,
  `subparts`, `aux_depth`, `fade`, `shader_flag`,
  `structure_parameters`, `target_uncopied`;
  framescene.md, slice 3), its model decorator draws (one per
  placement), their instances and the draws the guest still draws
  (`decorators`, `decorator_instances`, `decorator_remainder`;
  native-decorators.md), its late passes when they ran (framescene.md,
  slice 5): `fog` (layer 16) and `water` (layer 6), each `{draws, items,
  materials, parts, drawn, kept, device_words}` (whether the layer's own
  gate held, its items in the list, the materials and parts the native
  stage draws, whether the stage took the layer, the items the guest
  still draws, the device fog words of 7 that read), and `post`,
  `{colour, late, view_kind, screen_effects, screen_effects_gated,
  colour_pass, effects, functions}` (`render_screen_effects`' arguments
  and gates, whether the colour pass ran, the screen effects drawn under
  it, and `functions`: every screen-effect entry of the scenario, drawn
  or not, as `{entry, datum, indices, inputs, values}`, its two scenario
  function indices (65535 for none), their state inputs and their
  values; an entry draws when either value is not 0); each
  absent when its draw did not run in the view; `carried`, its ops by
  slot from the scene sink's last frame (empty without
  `frame-scene.sink`, and for a first-person view), and `camera_use`
  counts the retained guest draws for that scene and game view,
  including its overlay. `screen` is pretransformed or passes screen
  positions through, `view` has the view's verified projection block
  and viewport, and `unknown` covers the other draws. The map is
  empty for other view kinds or without a retained matching scene.
  For a game view, `visibility_clusters` counts the visible clusters,
  `structure_clusters` the subsequent BSP structure list and
  `visibility_objects` the view's object list; `visibility_source` is
  `rust` for every game view
  ([native-visibility.md](../../engine/native-render/world/native-visibility.md)). Per view
  `visibility_start` is the cluster the portal flood began from (null when the
  eye is outside every BSP leaf) and `eye_outside` is true then: the view
  gathers the clusters in its frustum, with no flood ("The outside mode"). All four
  are absent if extraction cannot read the main gather at layer 3.
  A zero is a successfully read empty list. With `{"dump":true}`, the scene
  file has the BSP cluster IDs in `cluster_gathers[i].visible`, the
  object handles in `.objects` (the guest's order, or ascending when
  `.source` is `rust`) and `.structure` for `views[i]`. Its `mode` is 0
  for a portal flood, 1 for a sphere and 2 for the potentially visible
  set. The view's `clusters` range selects the
  layer-3 IDs from the top-level `clusters` array. `views[i].camera` gives
  the vertical FOV in radians, guest projection terms and viewport.
  `first_person_visibility_first_mismatch` identifies the first differing
  first-person slot count, handle, record count or record in replay order.
  Its counters are `scene_first_person_visibility_checked`, `_equal`,
  `_differ`, `_declined_unread` and `_declined_layout`.

  `atmosphere` is the last game view's screen fog call (`0x00025d50`,
  [retire-d3d-fog-quad.md](../../graphics/retire-d3d-fog-quad.md)):
  `calls` (it advances while game views draw), `setup` (`skipped` for
  the fog byte, `none`, `quad` for modes 2 and 3, `strip` for the depth
  ramp of modes 1, 4 and 5, `plate` for the weather plate's composite),
  the block's `mode`, `density`, `colour`, the `near` and `far` ramps'
  start and end, `clip_far`, the strip's `ramp` bitmap datum, and
  `placed`, whether a stage was placed (`render_bridge::native_fog_quad::last`).
  Absent before a game view has drawn.

  `stalled` names the native stages that queued nothing in the sealed
  frame although its views gave them work: a stage that waits for good,
  or returns early, draws nothing without an error, and this is where it
  shows (`agent_proto::stalled_stages`, a pure function over the reply's
  views and counters). The counters carry the frame's stage census:
  `frame_stage_<name>` counts the frame's stages by `Stage::name` (lower
  case, other characters `_`), and `frame_stages_counted` is 1 when the
  census is of this scene's frame (boot's `scene_glue::note_sealed`, at the
  render glue's seal). Without it `stalled` is empty.

  | Stage | Work that expects it |
  |---|---|
  | `world` | a view other than the first person's with a cluster |
  | `objects` | such a view with two or more instances (one may be the player's own unit) |
  | `first_person` | a first-person view with an instance |
  | `decorators` | a view with a decorator draw the guest does not keep |
  | `lights` | a view with a light whose passes draw a layer (`light_layers`) |
  | `fog`, `water` | a view whose late layer's gate held with items |

  A stage can show for its first frames after a load, until its resources
  publish; one that stays is stalled. The waits that bound a load are in
  [native-renderer.md](../../engine/native-render/native-renderer.md#map-resource-lifetime).

  The top-level `counters` include
  `scene_guest_lens_fit_applied`, `_networked`, `_other_caller`,
  `_unchanged` and `_last_caller` (the displayed camera hook's calls by
  outcome), `scene_guest_lens_ocean_widened` and `_retail`, and the byte
  arms' `scene_light_frusta_*` and `scene_visibility_setup_*`
  ([native-visibility.md](../../engine/native-render/world/native-visibility.md#the-shadow-arms)). They also include
`override`). They also include
  (`scenes_sealed`, `scenes_unsealed`, `scene_views`, `scene_no_camera`,
  `scene_refused_writes`, `scene_layers`, `scene_layer_items`,
  `scene_layer_remainder`, `scene_layers_unread` (layer draws whose list
  did not read). The grid producer reports
  `scene_decorator_grid_compared`, `_differ` and `_native`.

  The decorator stage reports
  `scene_decorator_views`, `scene_decorator_views_native`,
  `scene_decorator_items_skipped`, `scene_decorator_draws_unready`,
  `scene_decorator_draws_state` and `scene_decorator_views_declined`
  (native-decorators.md),
  `scene_fog_views`, `scene_fog_gate_held`, `scene_fog_drawn`,
  `scene_fog_parts` and the same four for `scene_water_` (late layers
  written, of those whose gate held, those the native stage took, and
  the parts it took), `scene_post_views`, `scene_post_colour`,
  `scene_post_effects` and `scene_post_unplaced` (post calls whose words
  did not read, and colour passes or screen effects with no post call of
  their view; slice 5), `scene_effect_views`, `scene_effect_systems`,
  `scene_effect_unseen`, `scene_effect_system_updates`,
  `scene_effect_stopped`, `scene_effect_sorted_draws`,
  `scene_effect_layer_items`, `scene_effect_contrails_queued`,
  `scene_effect_contrail_draws`, `scene_effect_light_volumes`,
  `scene_effect_lightning` (these four: contrail channels the view's
  walk queued and contrail rows drawn, light volume and lightning rows
  whose handler ran), `scene_effect_sprites_pushed`,
  `scene_effect_sprites_glow` and `scene_effect_sprites_refused_<cause>`
  (the sprite leaf `0x0004f7e0` those rows reach: billboards pushed to
  the view, of those the ones drawn with the rasterizer's glow for a
  layer with no bitmap, and calls that drew nothing by cause; a light
  volume row that draws nothing shows here, not in
  `scene_effect_light_volumes`) (the main view's effects update: views run,
  active particle systems walked, of those the ones outside the view's
  visible clusters, particle systems given their per-view update, views
  that stopped at a system they do not read, sorted particle locations
  drawn, and scene list 0's particle items left undrawn; a running game with particles in view has the
  second above zero, and `layer_plan_15_particle_walk_taken` follows
  `scene_effect_sorted_draws`;
  [native-particles.md](../../engine/native-render/objects/native-particles.md), "The per-view
  update"), and from `d3d::scene_stage`
  `scene_stages_<stage>`, the scene stages queued to the render thread,
  and `scene_dropped_<stage>`, those it could not record after the guest
  skipped their items, for `world` and `objects` (framescene.md, slice
  2) and `fog` and `water` (slice 5). The counters
  `layer_plan_{6,16}_refused_<cause>` count fog and water batch refusals.
  Item causes are `build`, `handler`, `record`, `object`, `subparts`, `material` and
  `order`. View causes include `stencil_view`, `palette_view`,
  `fog_words_view` and the water stage's `target_view`.
  The water loader counts refused placement parts by `placement_rows_load`,
  `rigid_program_load` and `placement_streams_load`.
  Sorted range admission reports `native_{fog,water}_walk_examined`,
  `walk_suppressed`, `walk_refused_inputs`, `walk_refused_resume` and
  `walk_refused_reservation` under each stage. The counters
  `scene_submitted_flares_reference_draws` and
  `scene_submitted_flares_display_draws` accumulate flare ranges as
  `GfxBackend::commit_external` appends them to each copy's command
  stream. Private replays also contribute. These counters are available
  with frame statistics and the residual census disabled. The corresponding
  `scene_submitted_sky_{reference,display}_draws` count committed sky strips.
  A strip the extraction refuses panics by name; GPU reservation and
  replay outcomes appear under `native_sky_*` in the frame counters.
  `scene_kept_ui_<kind>_<cause>` counts UI draws that do not draw from the
  scene's overlay, totals since start
  ([retire-d3d-menus.md](../../graphics/retire-d3d-menus.md#what-is-kept)).
  `post_colour_calls`, `post_colour_glows`, `post_screen_effect_calls`,
  `post_screen_effect_ended` and `post_screen_effect_loading` count the post
  bodies; an uncovered call panics, `post: <cause>`.
  The BSP layer plan's outcomes by layer,
  `layer_plan_<layer>_taken` and `layer_plan_<layer>_refused_<cause>`,
  object items' causes named `object_*` (`render_bridge::native_layers`;
  framescene.md, slice 4), and the cut world layers' items left to their guest draw,
  `scene_kept_<site><layer>_<kind>_<cause>` (site empty or `alt`, kind
  `world`, `object` or `unreadable`; layers 1, 2, 3, 5, 6, 7, 8, 16, 17 and 20; causes in
  [native-world-walk.md](../../engine/native-render/world/native-world-walk.md)); a later slice adds
  `scene_held_draws`). With the [scene sink](../../engine/frame-scene/frame-scene.md#slice-6-the-renderer-owns-game-view-frames)
  enabled, the device files
  each guest D3D op by the frame's slot (`opaque`, `after_opaque`,
  `after_lights`, `transparents`, `after_post`, `overlay`, `outside`)
  for both the original renderer and the frame owner. `carried` describes
  the last recorded frame:
  `slots`, each slot's `{draws, binds, clears, copies, uploads,
  samples}` (slots with none left out), `side_targets`, each surface
  other than the scene's presented colour and its depth that a game
  view's ops name, `{aux, width, height, format, depth, ops}` (`ops` by
  slot), and `readbacks` and `readbacks_outside`, the guest's reads of
  what was drawn in and outside a game view by kind (`surface`,
  `depth`, `mirror`, `pixel_count`); and the counters add
  `scene_carried_frames`, `scene_carried_draws`, `scene_carried_ops`,
  `scene_side_target_frames` (frames that named a side target in a
  game view), `scene_readback` and `scene_readback_<kind>` (in a game
  view, since the start). The frame step's publish adds
  `publish_native` and the kept frames by cause, `publish_kept_<slot>`,
  `publish_kept_untracked`, `publish_kept_border_<cause>`,
  `publish_kept_display`, `publish_kept_host` and `publish_failed`, and
  `publish_blit_native` for a published frame that drew the back buffer's blit
  ([retire-d3d-display.md](../../engine/render-bridge/display.md#the-final-display));
  each appears once it has counted. `carried_census` keeps transient uses across
  all recorded frames. `frames` counts sink presents from one and
  `game_frames` counts those with guest D3D ops in a game view.
  `targets` groups game-view side surfaces by `width`, `height`,
  `format`, `depth`, `slot` and `operation`. Operations distinguish
  attachment binds and clears, the source and destination of a copy,
  uploads, snapshots, in-place samples and depth samples. `reads`
  groups guest readbacks by `slot` and `kind`, including the overlay
  and outside slots. Each row gives its `count`, `first_frame` and
  `last_frame`. Compare counts at two boundaries to isolate a window.
  On a direct level boot, `carried_activation` records the loaded map, its
  activation present, sink frame and a snapshot of process counters. A row
  whose `last_frame` exceeds `carried_activation.frame` occurred after loading.
  `carried_checkpoint` freezes the census corpus at original Swap 3000.
  It contains `present`, `sealed`, optional `inventory` and optional
  `counters`. It appears once the device has submitted the boundary.
  `sealed` records whether the active map already had a sealed scene.
  The original census supplies an `inventory` with the same schema as
  `carried_census` for original Swaps 1 through 3000 inclusive.
  A device or ordinal gap leaves that inventory absent. When the display
  worker completes Swap 3000, `counters` preserves its `scene_window_*`
  readings for the interval after level activation through that Swap.
  Missing or late activation, a second game start within the interval,
  or a missing original or worker ordinal leaves the checkpoint without
  counters. Later game activity does not modify the frozen values.
  A threaded GPU sink also reports `scene_window_*` counters from one device.
  `start` is its original Swap at activation and `through` is the last
  completed Swap. The interval excludes `start` and includes `through`.
  `owner_enabled` is 1 when this device selects a native frame owner.
  `gaps` counts missing or out-of-order joins. `games` counts completed
  frames that entered a game view or issued a game-view operation.
  `owned` and `ordinary` count those game frames by actual display path.
  `failed` counts failed presentations across the interval. `stage_drops`
  includes guest-side and worker-side stage drops. For game frames,
  `unresident` counts omitted instances and `unknown_residency` counts
  frames without a complete observation. `palette_views` counts game-view
  entries sampled for native map-palette residency. `palette_pending_frames`
  counts game frames where a view entered with a known incomplete palette.
  `palette_unknown_frames` counts game frames where a view lacked a valid
  palette observation or game work had no recorded view entry. Each frame
  retains observations from every split view. The current map's
  `scene_palette_definitions` counts distinct scenario object palette
  definitions. Each is in one of `scene_palette_pending`,
  `scene_palette_no_model` (an explicit null model reference),
  `scene_palette_failed`, `scene_palette_partial` or
  `scene_palette_resident`. Resident means every drawable model part
  has its uploaded geometry and its layer-3 material implementations.
  These gauges appear after a valid palette manifest is available.
  `read_surface`, `read_depth`,
  `read_mirror` and `read_pixel_count` count guest requests in game views.
  `flare_queries` counts original game-view reports installed by the
  owner. `unmatched_flare_frames` counts owned frames where that number
  differed from the original requests on the same Swap. Each read of
  these counters covers a single completed interval, even when the
  worker is drawing a later frame. The guest continues running.
  `configured_scale_<bucket>` counts the raster setting used on each
  completed original Swap. `physical_scale_<bucket>` counts the scale
  of its presented image relative to that original surface's guest
  extent. `game_physical_scale_<bucket>` counts that same observation
  for game-view originals. Buckets use `1x`, `4x` or the other observed
  integer factor. `unknown` counts missing observations. Empty buckets
  are omitted. These histograms also appear in the frozen checkpoint.
  The per-frame `aux` number appears only under `carried.side_targets`.
  The cumulative census is available on the census-only path. Rendering
  workers omit this extra scan. Both paths count
  `scene_carried_game_frames`, the guest presents with a D3D op inside
  a game view. With an installed frame owner, `scene_owned_presented`
  counts successful native presentations and `scene_owned_declined`
  counts presentations that take the ordinary backend path, including
  frames outside game views. `scene_owned_flare_queries` counts
  game-view pixel reports whose native result the owner installed.
  `scene_owned_candidates` counts sealed game frames paired with their
  guest presents and checked by the display worker. For each rejected
  candidate the worker records the first cause. `scene_owned_barriers`
  counts frames whose original commands had to run before Swap, for example
  for a guest read. `scene_owned_mismatches` counts disagreement between
  the seal and the queued commands or Swap parameters.
  `scene_owned_target_refusals` counts missing physical attachments and
  frames the physical backend cannot reproduce at the active scale or mode.
  On a scaled display, `scene_owned_scaled_whole` and
  `scene_owned_scaled_fractional` count owned frames on whole-number and
  fractional grids, and `scene_owned_scaled_refused_<reason>` counts the
  scaled owner's refusals by their first reason: `grid` (an axis
  minifies or passes the scale limit), `two_copies`, `busy`, `sealed`,
  `history` (1x Dynamic with older pixels), `targets`, `live_views`,
  `samples` and `stages` ([framescene.md](../../engine/frame-scene/frame-scene.md),
  slice 8, "Fractional grids").
  The private renderer reports its own publication queue in
  `scene_private_published`, `scene_private_taken`, `scene_private_replaced`
  and `scene_private_waiting`. In paced mode a newer seal can replace an
  unread private scene. In locked mode at most two scenes wait and each
  reaches the reader. These counts describe capture availability.
  With the sink and a render worker, `scene_residency_frames` counts
  presents where the worker observed a draw, a committed scene stage,
  an owned frame or a failure. `scene_unresident` counts distinct
  object handles per present whose dropped work lacked the planned
  GPU model, geometry buffer or material program.
  `scene_residency_unknown_frames` counts frames with an unclassified
  drop, a skipped guest packet or a worker failure. The counters appear
  after the first observation. A post-load zero requires a positive
  frame delta and zero growth in both omission counters. Private
  captures have no effect. Legacy refusals can keep their guest draws.
  Check native ownership across the same game views to measure native
  coverage.
  The raw `scene_readback_pixel_count` includes these requests.
  Compare raw and native counts at the same recording boundaries
  to identify requests that still need the reference.
  Both carried records are absent until the sink records a frame.
  Without the option the sink counters are also absent. With
  `frame-scene.census` in `H2_FEATURES`, `entries` is the entry census
  (`render_bridge::entry_census`; framescene.md, slice 4), totals since
  the start: `by_entry`, keyed by guest entry (`layer.<site>.<layer>`
  with site `scene`, `alternate`, `first_person`, `light`,
  `object_shadow` or `other`, the late passes' fog and water calls
  being `layer.scene.16` and `layer.scene.6`; `light_passes`,
  `object_shadow`, `screen_effects`, and under it `colour_pass` and
  `screen_effect`), each `{calls, d3d_draws, seed_steps,
  effects_seed_steps, seed_unmatched, animation_gets,
  particle_updates}`: the guest draws handed to the D3D backend under
  the entry, the steps of the shared random seeds `+0` and `+4`, calls
  whose seed was not a run of steps, and calls of
  `animation_resource_get` and of the particle systems' per-view update
  under it. Entries nest and each counts what is under it.
  `unbalanced` counts entries whose exit never ran and exits with
  nothing open; `draws_counted` is false when no D3D draw counter is
  registered. Without the option `entries` is absent. With `dump`, the whole scene is written as JSON
  under the cache directory (`scenes/scene-<frame>-<tick>.json`) and
  `dump` names the file. With no source
  registered: `UNAVAILABLE`, "no scene has been built".
- **`render.parity`.** `{"arm": true}` requests one game frame from the
  sealed scene's private renderer and the D3D display. The sink retains
  the original guest draws while armed. A frame that already admitted
  a typed stage before arming gives way to the next complete guest
  frame. The reference readback uses the ordinary display surface,
  before gamma, at its display scale. The reference requires Retail display
  lighting. a Dynamic display returns `UNAVAILABLE` because its scaled shadow
  maps use a different filter from the sealed renderer's baseline. The
  worker draws that present's sealed inputs on fresh targets at the
  observed scale. Smaller auxiliary levels retain their guest dimensions.
  The reply carries the sealed scene's `tick` and the pixel comparison
  returned by `render.compare`. The comparison covers the carried
  guest commands. Pixel parity of a typed substitution needs a separate
  reference run exercising that stage.
  The request completes at a tick boundary after both render paths
  finish. A new arming interrupts one still waiting. Unavailable
  inputs or a missing reference or private renderer give `UNAVAILABLE`.
  When the scaled display also fails to show its final 1× fallback,
  the matching capture and parity request report the failed Swap. A
  later Swap can still supply its own image.
  A request that receives no game frame within the deferred request
  limit times out. `{"arm": false}` gives `INVALID_PARAMS`.
- **`sim.hashes`.** The running game's post-tick digests in the rows sim
  mode writes to its report as `state_hashes_v1` (sim.md §6): `tick`,
  `gameplay` (16 hex digits) and, under `impl.sim.arena-hash`, `arena`
  (the game-state arena's hash). Boot's `agent-frames` tick observer
  computes them as sim mode does (the same digest function and the same
  `impl.sim.metrics-projection` switch) on every tick where the players
  can be read, on any run with an agent socket, rendered or not. It keeps
  the last 108,000 rows (an hour of ticks, about 2.6 MB), dropping the
  oldest (`dropped` counts them); a tick before the last, or more than 30
  after it (a new map, a snapshot load), starts the series again
  (`resets`). `from_tick` and `max` pick rows; `truncated` says more
  matched. Compare two launches row by row:

  ```sh
  diff <(jq -c '.rows[]' off-hashes.json) <(jq -c '.rows[]' on-hashes.json) | head
  ```

### Lightmap source of the world draws

`lighting.state` ([agent-api.md](agent-api.md#lighting-where-each-bsps-lightmaps-come-from))
says what each BSP's world draws its lightmaps from, so a check of the
Lighting row (and the `lightmap.source` param over it) reads what the
frame drew, not only what the loader took.

| Field | Read it as |
|---|---|
| `bsps[].source` | what the loader took: `bundle`, `stale` or `retail` |
| `bsps[].installed`, `refused` | whether the world bound that bundle (`ProgramSet::install_bundle`) and why not. A refused bundle draws nowhere, so the rows change no world pixel |
| `drawn` | the last frame walk's world draws of lightmapped parts by the light their lightmap stage drew (`ProgramSet::lit_batch_pick`, counted in `GpuWorld::selection_packets` and `record_spans`, closed at the next walk's start: `bundle_world::DRAWN`) |

The Lighting row picks the lightmap set (Retail: retail's;
Dynamic: ours); `render.param lightmap.source` 1 or 2 forces retail's or
ours over it ([graphics-options.md](../../engine/native-render/post/graphics-options.md),
"Internal knobs").

| Lightmap set, lighting | `drawn` holds |
|---|---|
| Retail's (Lighting Retail, or `lightmap.source` 1), lights not Dynamic | `retail` |
| Ours, Lighting Dynamic (or Retail with `lightmap.source` 2) | `bundle` where `installed`, else `retail` |
| Any set, Lighting Dynamic | `bundle_live` where `installed`, else `sky` (`retail` only for a batch the sky term cannot draw, named as a gap); a mirror's or probe face's world counts as `bundle` (a reflection keeps the baked shade) |

```sh
h2 agent lighting.state | jq '{bsps: [.bsps[] | {bsp, source, installed, refused}], drawn}'
h2 agent settings.set '{"key":"graphics.lighting","value":"dynamic"}'
h2 agent lighting.state | jq .drawn   # a frame later: bundle > 0 and retail 0 on a bound BSP
h2 agent render.param '{"name":"lightmap.source","value":1}'
h2 agent lighting.state | jq .drawn   # retail's pages under the same lights
h2 agent render.param '{"name":"lightmap.source","value":0}'   # back to the row's
```

A private capture (`render.capture` with `lighting`) is a walk of its
own, so `drawn` read after one may be the capture's or the display's
next walk. Set the rows with `settings.set` and read `drawn` from the
display's frames.
