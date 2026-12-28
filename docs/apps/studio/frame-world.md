# Studio World and the Engine bench

Status: Partly built. The viewport draws the level and shows the paired game. Running game shows the paired game’s render passes and timings.
Code: `crates/apps/studio/src/viewport/level.rs`, `crates/apps/studio/src/play/engine.rs`, `crates/apps/studio/src/app/dock.rs` (`Panel::closable`), `crates/apps/studio/src/ui/play/recovery.rs`.
Switch: [Switches](../../runtime/switches.md).

[Back to The frame: Content, Chain, Bench](frame.md)

## One World

The World is one view that edits and plays. It shows the open map's game,
at rest while editing (`Play::drive_rest`, its simulation unmounted) and
running in Play. While no game shows the level, the renderer's own process
draws it with the same tools ([level-view.md](level-view.md)). Studio's
window itself draws no picture of the level. **Play**, **Walk here** and **Launch** mount
the simulation in the same game; **Stop** unmounts it and the World stays
the game's picture at the same camera (`Play::back_to_map`). **Play here**
in Block-out brings the test forward at the camera's ground point. The
Cinematics page's stage is the one view that draws before the game's first
frame: Studio's overlays alone, the cutscene's path and the playhead's
frustum, with no picture of the level under them
([cinematics.md](cinematics.md#camera-points)).

The World has one draw path, `ViewportView::draw` (`viewport.rs`): the
game's frame is the backdrop (`ui/game_view.rs`), and with the editor
camera's pose (`play::camera::Pose::camera`, the camera the game drew the
frame from) it draws every overlay and runs every tool on it:

| Over the game's picture | Where |
|---|---|
| Markers, volumes and captions, hidden behind the level | `viewport/picture_marks.rs`, depth from `viewport/picture_depth.rs` |
| Gizmo, G / R / S, the selection's bracket and label | `ViewportView::gizmo`, `viewport/modal.rs` |
| Add (Shift+A) and pie (Q, middle click) menus | `viewport/menus.rs`, `ui/viewport_menus.rs` |
| Tags dropped from the Browser, placed where the cursor meets the level | `ui::interact::drop_target` |
| Picks, Alt-click cycling, cluster and dot picks, double-click focus, sky hover | `viewport/tools.rs`, `ViewportView::focus_at` |
| Anything else the game drew under the pointer: its hover outline and label, a click opening its source ([world-pick.md](world-pick.md)) | `viewport/world_pick.rs` |
| Place, label, map text and volume tools; Encounters; Scatter and launchers | `viewport/tools.rs`, `viewport/encounters.rs`, `viewport/place_tools.rs` |
| Block-out: grid, built edges, gauges, picked brush and its tools | `viewport/blockout.rs` |
| BSP areas, edit mode, sculpt, the whole BSP | `viewport/bsp_area.rs`, `viewport/mesh_tool.rs`, `viewport/sculpt.rs`, `viewport/bsp_whole.rs` |
| Sun and moon handles, with the Light and Sky tools | `viewport/daylight.rs` |
| Layer overlays: live players, cinematics, decals, readiness, spots, encounters, game setup | `viewport/{mirror,cinematics,decals,readiness,spots_overlay,encounters,game_setup}.rs` |

Everything is drawn on the CPU through ImGui's draw list; Studio holds no
GPU picture of the level. The World edits while the game does not hold the
input and Studio sent the pose: the Free cam (Editor) and the Placed cam.
Only the Free cam flies: right button and WASD/QE, the wheel, middle-drag
pan, Alt-drag orbit; the moved pose goes to the game each frame it changes
(`Play::drive_camera`). The Spartan's view has no pose to aim tools from:
it shows the picture only, bar a Forge palette item placed by the game's
own camera sample.

With neither picture, the canvas shows the
[loading and recovery screen](game-view.md#the-worlds-loading-and-recovery-screen)
or the reason the picture is elsewhere (`PlayUi::world_note`). The World is
never blank: every state below draws the game's picture, one loading line
or a card with the one way forward, and a card offers no button that
cannot work.
`world.get` and the `world` field of `view.stats` report the source and
reason; `game.status`' `recovery` reports the screen and `world` the phase, map, attempt, host and reason.

| State | Action |
|---|---|
| No game set to start, and no picture from the renderer | **Enable Live World** starts the open level at rest, and why the renderer has none |
| Starting | the start's steps and time; after 8 s what it waits on |
| Restarting or reconnecting | why, the restart count and backoff, or how long the link is retried |
| Crashed, lost, failed, level not loaded or stopped | why, the code or signal; one primary action for the state (**Reconnect now**, **Reload level**, **Restart game**, **Start live view**), **Stop** while something runs, and **More** with the other way out, **Copy details**, **Open log** and **Open crash report**; the log's last lines and the crash report's frames under **Technical details**. The screen scrolls inside the World at any size |
| Connected on another level | **Open in ick** opens the running game's level in the editor |
| Game window open | **Snap back** returns the picture to the dock |
| A Halo 1 map read from its source | a card naming the map and the way to its live view ([below](#a-halo-1-map-read-from-its-source)) |
| No level the game can run, and no Halo 1 map | **No level to show**, no button |
| `world.source` set to `draft` (tests) | **The World is set to draft**; **Show the game** asks for the game again |

### A Halo 1 map read from its source

A Halo 1 map opened from a disc or folder is read only.
`ui/frame/level_panel.rs` uses the World layout. Level lists the placements
and Properties follows the selected row. Geometry, Characters and Camera
tracks show the source's tags. Characters lists actor variants (`actv`)
by their disc names. A map without actor variants has no character rows.
Perspective and Show control the picture. The game plays the level imported into the tag
store (`halo1_<map>`, [imports.md](imports.md)), so the World offers that
level (`App::halo1_way`, `ui::play::no_level_card`):

| The store and the content folder | The card's action |
|---|---|
| The store holds the level | **Open imported level** opens it (`Action::OpenStoreLevel`), and the live view starts on it |
| A conversion runs | **Show Games** shows it on the [Games](design/games.md) page |
| A Halo 1 source in the content folder holds the map | **Import Halo 1** converts it (`App::imports_convert`) and shows Games |
| No source in the content folder holds it | the card says where the disc goes, with no button |

`world.get`'s `halo1` reports the map and the way (`open`, `importing`,
`import`, `no_source`), and its `why` says the live view plays the imported
level. Tests: `studio::headless::tests::an_open_halo1_map_draws_a_card_in_the_world`,
`studio::app::tests::a_halo1_map_names_the_way_to_its_live_view`.

### World never closes

The World is the level's picture and the game's loading and recovery
screen. It is the document of the level's pinned tab. Moving or folding
the surrounding panes leaves the picture in place. File → Close level
closes the tab ([frame.md](frame.md#docking)).

A window built in a dock place ends on an item (`theme::settle_cursor`):
Dear ImGui's `End()` checks that a window does not end on a cursor set
past its content, and in Studio that check once aborted the whole app
through `__assert_rtn` under `dock_panel`. Dear ImGui's recoverable
errors are recovered, not asserted: the window logs each to the Console
naming its window, and a headless frame fails on one
([ui-quality-gate.md](ui-quality-gate.md#dear-imgui-errors);
`headless::frame_shots::a_recoverable_imgui_error_fails_the_frame_naming_the_window`).

**Beside the picture** the [Level pane](frame.md#the-level-pane) shares its
height with Properties. With a selection in view, dragging the foot
up leaves room for the filter, three tree rows and six rows below the
Properties heading when the window allows it (`ui/frame/docking.rs`).

**The foot of the picture** has one line of words at its left, the chip of
the tool in hand (`Hand::facts`, drawn by `kit::bar::facts`): what is picked,
then what is known of it. In the Geometry tool that is what is selected of
the whole level, or the one area a call opened on its own. The time-of-day
bar shows there with the Light and Sky tools. Block-out's refusals stack up
from above the chip.

**Editing modes** (the Geometry tool and Block-out) have their tools in the
World's own parts and draw none over the picture: Select, Move, Turn and Size
on the strip, Geometry's gestures and handles in its bar
(`ui/screens/world/geometry/`), and Block-out's shapes, its cuts and **Leave
block-out** on its pane (`ui/screens/world/blockout.rs`). A press on another
tool leaves Geometry. So does **Esc** with no area picked (an armed tool, an
edit mode, the selection and a picked area go first): it returns to the tab
before it, else the Outliner, and puts the pointer back to Select
(`App::leave_geometry`, `Action::LeaveGeometry`, `App::step_out`). Esc with
nothing selected leaves Block-out.
Esc in a text field drops its focus first; a second Esc leaves the mode.

With `game.settings {game_start: "play"}` (tests) the editor waits for
Play or an explicit launch. Where the renderer's process has no picture
either, the World says why and offers **Draw it with the game**.

**One editor camera.** Studio's viewport camera is the only editor
camera. The game is sent its pose and lens every frame it changes (outside Play it is the only camera: no
picker, [game-view.md](game-view.md#follow-the-open-map), "Cameras").
Flying over the game's picture moves this camera. Play and Stop do not
move it: after Stop the World is where the camera was before Play.

**One home per control.** The World's strip holds the editing tools and the
toolbar every way to play; nothing under them repeats a menu.

| Control | Its one home |
|---|---|
| Shading (Game, Flat, Lightmap, Collision), Presets, layers | **View** |
| Bake and the lightmaps | the **Light** tool (`ui::screens::world::light`) |
| The sun and the day | the **Sky** tool (`ui::screens::world::sky`) |
| Framing, fly speed, lens; in Play, Spartan or Free cam and who has the controller | the **View** list over the picture (`ui::screens::world::view`) |
| Start mode, the game's own overlays, session, bots, player | the World's right **Game** pane (`PlayUi::game_details`) |
| Taking control of the Spartan | a click on his picture; Escape gives it back |

The Lighting looks are the game renderer's own views, applied to whichever
picture the World shows (`scenario_edit::native_view::Lighting::debug_mode`, put in force
for the frame by `level_frame::Look::debug`):

| Look | What draws the level | Debug mode |
|---|---|---|
| **Game** | the world's programs, layers 1, 5, 7, 8, 15, 20 | `lit` |
| **Flat** | the same world, base colour unlit (`world.wgsl`, `level_world::encode_debug`) | `flat` |
| **Lightmap only** | the same world, lightmap alone | `lightmap` |
| **Texel density** | the same world as a colour ramp of lightmap texels a world unit | `lightmap_density` |
| **Collision** | the collision BSP (`level_frame::collision::CollisionStage`, the game's model pass) in place of the world | `lit` |

The choice also reaches the running game (`play::shading`), each time it
changes and again to each game Studio pairs: Game is `render.mode lit`, Flat
`flat`, Lightmap only `lightmap`, Texel density `lightmap_density`. A new game starts lit and is sent nothing
for Game. The game has no mode that draws the collision BSP's surfaces, so
Collision there is `lit` with every structure layer hidden
(`render.toggle structure.layer<N>`) and the Collision geometry overlay on
(`debug.view`), the BSP's edges as world lines; leaving it shows the layers and
turns off an overlay Collision turned on.

Shading sets the game's `render.mode`. The Light/Sky panel sends the 3D sky
and the whole cloud layer through `render.environment` (`play::env_sync`).
A map without a `clds` tag needs the whole layer before it can accept a
`clouds.<field>` edit. Studio puts `graphics.clouds` on for that layer, where the player's own
setting may hold it off (`env_sync::Sync::step_clouds_row`).

The 3D sky follows the clock under either Lighting setting
(`sky_draw::SkyDraw::encode_sky`). Retail keeps the level's baked lighting.
Dynamic lights the level from the moving sun and its cluster lights.

Neither the Draft nor the game at rest runs the simulation: the level, its placements and objects
stand at rest, with no AI, physics or scripts, until Play
([game-view.md](game-view.md#play-and-the-warm-game)).

A perspective `view.snapshot` from the World camera returns the displayed
game frame when available (`source: game`). A custom camera or an
orthographic projection uses Studio's offscreen path (`source: studio`).
It also uses the game's renderer. The world, the collision, the placed
objects and the sky model are stages of a
`level_frame::LevelFrame`, which `native_render::Renderer` draws on the UI's
own `wgpu` device (`viewport/level.rs`, `LevelView::applies`): layer 1 and
the world (or the collision) in the Opaque slot, the objects after them,
the later layers (5, 8, 20, 7, 15) in AfterLights, then the sky model, and
the graph's sun, clouds, sky bodies, shadows and post around them.

The sky model is the game's sky stage with no game
(`level_objects::host::HostSky`, a
`level_frame::SceneLayer`): the scenario's first sky, loaded once per map
with the game's loader and planned by its planner, its rows made from the
tags and the executable's constants in place of guest memory
([the sky with no guest](../../engine/native-render/objects/native-objects-sky-host.md)).
It shows while the Sky layer is on. The sky and the placed objects load
on a thread of their own (`viewport/level.rs`, `Loading`): the map reads
and the programs' compiles never hold the window, which keeps drawing
until they are in, as it does while their pipelines compile.

In the Game
look the world is the game's own layer 3: its material programs compiled
as the game compiles them, our lightmap bundle when
the BSP has one (else the sky groups with the sun the level's sky names),
the cascades with the structure's cutout casters
([level-world.md](../../engine/native-render/world/level-world.md)). One
upload serves every look: a look change uploads nothing.

The bake is the game's choice for the BSP (`level_light::relight::level_bake`
from the store's checkout and the data root); a finished background bake
re-reads it (`Session::retake_bakes`; nothing is held to re-read until the
native art is read, which takes the bake as it stands) and the world uploads
again. `view.stats` gives each BSP's `bake`
once the native art is read (`native.loaded`); before that it says
`loaded: false` and reads nothing. A BSP with no
bake of ours draws the no-bake path (the sky's own sun, live) at once, with
no wait on a bake.

Nothing else draws the level. What the game's renderer cannot draw is a
gap, never a stand-in, written `part: reason`.

Studio's offscreen pictures (`view.snapshot` with a camera of its own)
list every reason in `view.stats` (`native.gaps`, each BSP's `gap`); no
banner is drawn over the World, which is the game's picture.

| Part | Why | What is missing |
|---|---|---|
| world | a BSP in the Game look: the game's world compiles no material of it (`NativeWorld::gap`) | the material's templates |
| world | a BSP whose whole draw the renderer refused in the last frame, with its reason (`NativeWorld::gap`) | what the reason names |
| sky model | its load or its plan refused (no sky in the scenario, the executable's constants or stream formats did not read, a part's pipeline, a Halo 3 sky's family parts) | what the reason names |
| objects | a definition did not load or the planner refused a part or pass | what the reason names |
| object lighting | placements outside the lightmapped floor on a map with no sky sun | a level light |
| collision | the level's collision BSP did not read | |

In the Game look the placed objects are the game's object stage
(`HostObjects`, [native-objects-host.md](../../engine/native-render/objects/native-objects-host.md)):
each at rest with its definition's change colours. Layer 1 lays depth and
fills the accumulation target before layer 3 tests that depth for colour.
An animated material samples at the world's own clock, the time since it was
uploaded (`NativeWorld::at` gives it a moment instead). A draw with no clock
refuses the whole world.
After the lights, layer 2 draws overlays and layer 15 draws sorted parts.

Studio samples the highest lightmapped floor under each placement across
the loaded BSPs (`NativeLoad::level_light`). The Pose level rig uses the
texel and interpolated light direction. The map's sky sun supplies a
missing direction and lights placements with no floor sample. Moving a
placement or undoing an edit refreshes the samples.

Dynamic also applies
the live sun and its cascades. The game's shadow list picks the casters.
In Flat, Lightmap only and Collision the objects
draw through the game's model pass (`model_gpu::GpuModels`) in the frame's
debug mode.

The sun is the Environment's time of day (`Sun::Hour`, or `Sun::Angles` off
the day's path), read each frame, so dragging the sun or the time of day
moves the light, the sky and the clouds on the next frame. The clouds are
the layer in force (`sky_clouds::get`), the Lighting the paired game's
choice (the game's own, Retail, until one is chosen: `Engine::lighting_shown`), the fog the sky tag's. The map's sky
choice (**Original sky** or **3D sky**, the Sky tool) is in force in
the same process (`app::sky3d::put`), so the 3D sky's ring, planet and moon
draw in this frame under Dynamic, lit by the live sun, at the authored sun
as well as a moved one, and a sun behind the arch dims the level's direct
light and its shadows as in the game (`sky_bodies::eclipse` in the sun
block the world stage writes)
([the 3D sky](../../engine/native-render/notes/2026-12-07-3d-sky.md)).

The picture stays in the renderer's targets
(`Renderer::draw_hosted`) and `Viewport::render_over` copies its colour and
depth, GPU to GPU, under the edit view's glyphs, markers, selection,
overlays and gizmos.

The camera flies (right mouse, WASD) and the sun's
handle drags over this picture in every state: there is one view, Studio's
own, and Play is not needed for either. It is drawn at the pane's pixel size
(the pane's points times the display scale), the lens fitted to that aspect
(`level_frame::fit_aspect`), so nothing stretches. The lens is the Camera
menu's **Field of view**, 70 degrees across 4:3 by default, the measure
the game's `render.view` takes ([game-view.md](game-view.md#follow-the-open-map)).

A map with no native world draws no level, only the edit view's overlays.
The popped-out Game window draws through the main window's
`gfx::GfxContext`, the same frame. Lights, decals, decorators, water and the
HUD-side post are not drawn: the spike's table of what remains is in
[the level frame spike](../../engine/native-render/notes/2026-12-07-level-frame-spike.md).

Studio's picture beside the game's at one camera, by the agent API:

```sh
h2studio call view.camera '{"target": [x, y, z], "yaw": 30, "pitch": 15, "distance": 12}'
h2studio call view.snapshot '{"out": "/tmp/studio.png", "size": [1280, 720]}'   # picture.game, picture.sky, picture.view, picture.gaps
h2studio call game.camera '{"mode": "editor"}'                                  # the game's view on the editor camera
h2studio call game.snapshot '{"out": "/tmp/game.png"}'
h2studio call bench.compare '{"draft": "/tmp/studio.png", "game": "/tmp/game.png", "out": "/tmp/diff.png"}'
```

The local viewport smooths 3D edges with SMAA before drawing controls, labels,
and editing handles (`scenario_edit::render::Viewport::antialiased`). **Walk here** or
**Launch** starts simulation. Projection and lighting options affect the
picture. A launch failure preserves the editor camera and selection and puts
retry and details next to the run action. The trace and render comparison
remain under Controls.

The agent API can request a particular source using `world.source`. A gizmo
drag moves the placement in the open level either way, one undo step, as
`world.move` does. **Save** writes it with the level
([level-document.md](../../tools/scenario-edit/level-document.md)).

Block-out, the World's toolbar mode for grey-boxing a level with brushes
and terrain, is a design: [blockout.md](blockout.md).

## The game (Engine bench)

`play/engine.rs` holds what the paired game answered and
[Running game](design/running-game.md) shows it in `ui/screens/running/`.
Objects has a compact list of pass groups. Rendering shows the full tree.

| Rows | Read from the game | Shown |
|---|---|---|
| Pass groups | `render.passes` (`passes`: id, requested, scheduled) | a box each; a change is `render.pass.set` (`on` releases it), the game's private view override |
| Perf | `profile.capture {ticks: 30}` | `frame`, `busy`, then each phase (`cpu`, `submit`, `gpu-wait`, `render`, ...) as mean, p95 and max ms |

The game supplies the numbers through `render.passes` and `profile.capture`.
The agent API's switches wait for the link's next frame. Timing lists
the phases in the capture. Memory shows process usage, data arrays and
GPU memory.

## Engine pages

Session, Rendering and Objects are one screen about the running game, never
the open scenario ([design/running-game.md](design/running-game.md),
`ui/screens/running/`). A Game → Running game row or `shell.open {page}` opens it at
its part. What each part reads:

| Part | Read from the game | Shown |
|---|---|---|
| Session | `session.status`, `session.takeover_info`, `game.code`, `load.progress`, `host.memory`, `world.query` (players, skipped during a load) | map, mode, phase, tick, time on the map, a load's stage, process id, window, uptime, footprint, frame rate, tier and build, players |
| Rendering | `render.passes` and `profile.capture` (above), `host.memory.gpu` | the pass tree, the timing, and the GPU census under Memory (`_bytes` names as sizes) |
| Objects | `host.memory`, `world.pools`, one `world.query` page of 250, `world.object` of the selection | the object table, the selected object's fields, and under Memory the footprint against the soft limit (else hard, else peak), the probes and each data array's use against its capacity |

```text
part drawn / engine.live ──▶ wanted ──▶ Live::pump (once a frame, Play::engine_pump)
                                            │  one read per page in flight, every second
                                            ▼
                                   worker thread, own connection ──▶ game socket
                                            │  Done {nonce, id, answers}
                                            ▼
                         accept: dropped unless nonce and id are the ones asked
```

The reads live in `play/engine/live.rs` on `app.pairing.engine_live`:

- **Keyed by session.** The key is the game session's nonce
  (`play/session.rs`), not the socket. A new process at the same socket is
  a new nonce: the worker is replaced, everything shown is dropped, the
  selection is cleared, and a late reply of the old session is ignored.
- **One read at a time.** A page has at most one read in flight. A filter,
  page or selection changed meanwhile is read as soon as it answers.
- **A lost game ends the read.** After a call that got no answer, `run` makes
  no more of that read's calls. A call the game refused does not end it.
- **A load is no failure.** A call that timed out (`Failed::late`) or was
  refused with `LOADING` marks the page `loading`. It is in `failures`, never
  in `refused` or `failed`, and `session_view` puts what did answer over the
  last answers.
- **Read while shown.** A page is read only while it is drawn or
  `engine.live` is called for it. With no page shown for five seconds the
  worker ends and its connection closes. Nothing is read per frame on the
  window's thread.
- **States.** `offline` names the page under its glyph and offers the one
  way to get a game: **Start the game** on an open level, else **Choose a
  game**, which opens the status bar's game menu (`Fix::PairGame`);
  `waiting`, with how long the game has not answered (`Live::waited`);
  `failed` with the reason; `ready`. Each part of Objects keeps
  its last value and its own age when its call fails (a map load refuses
  `world.query`), and the failed calls are listed above it. A
  method the game lacks (`game.code` off `h2 play`) is named, not counted as
  a failure.
- **Objects filter.** Words naming a kind (`weapon`, `vehicle`, ...) go to
  `world.query` as `kind`, the rest as `tag` (part of the definition's
  name), so the filter covers every object, not just the page read. The page
  turns by 250.
- **Selection.** A row's id stays selected through refreshes, pages and
  filters, and is read with `world.object` each refresh, until it is cleared.
  Hold pauses the once-a-second
  refresh and keeps what is shown; a row chosen, a filter or a page is
  still read once (`Live::pump` reads a dirty gate, and a page with nothing
  read yet), and "Reading the object" shows only while that read is asked
  or under way.

`engine.live {page, filter?, offset?, select?, hold?}` answers what a page
shows and shows it, so an agent reads the same numbers. Only read methods
are called.
