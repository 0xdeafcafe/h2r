# VR head look

Status: Built.
Code: `crates/platform/input/src/head_look.rs` (`set`, `current`), the
glue in `crates/extensions/game-vr/src/head_look_glue.rs` (the `head-look`
feature and the agent methods), the application in
`crates/engine/render-bridge/src/scene_step.rs` (`game_record`,
`head_turned`). Tests: `head_look.rs`, `head_look_glue.rs`,
`head_look_turns_only_its_own_game_view` in `scene_step.rs`, the
`turned` tests in `crates/platform/frame-types/src/camera.rs`.
Switch: `head-look` (on by default, `H2_FEATURES=-head-look`), listed
in [switches.md](../../runtime/switches.md).

VR head look is a view-only (yaw, pitch) offset that turns the camera
the game draws for one local player, and nothing else. The game's own
camera record keeps the controller's view, so aim, movement, vehicles
and netcode behave as with no head at all; with no producer speaking,
the drawn camera is the game's own, bit for bit. Producers today: the
agent API's `render.head`. A headset over the network is another
producer of the same offset.

```mermaid
flowchart LR
  P["a producer (render.head)"] --> A["input::head_look<br>four atomics, clamped"]
  A -->|"published each view"| G["head-look render row<br>At::View, ObserveBefore"]
  G --> S["scene_step::game_record<br>RenderCamera::turned"]
  S --> D["the drawn camera: gather, fog,<br>shadow casters, present take it"]
  S -.->|"never writes"| R["the game's own camera record"]
  R --> N["aim, movement, vehicles, netcode"]
```

## How it works

### The offset

`input::head_look` holds the offset in four process-wide atomics, no
lock: a producer writes, the glue reads once a view. `set` names the
player and poses the offset, `add` accumulates for the stored player,
`recenter` zeroes it (a headset recalibrated to looking straight) and
stays enabled, `clear` drops it (the producer is gone). `current` is
`None` until a producer speaks, and stays `Some` across `recenter`
(enabled at (0, 0)).

| Constant | Value | Meaning |
|---|---|---|
| `YAW_LIMIT` | `FRAC_PI_4` (45°) | how far the drawn camera may yaw either way |
| `PITCH_LIMIT` | `FRAC_PI_6` (30°) | and pitch, up positive |

A non-finite angle leaves everything unchanged. Angles are radians in
the world frame: yaw about +z from +x towards +y, pitch up positive.

### The row

`head_look_glue` registers the presentation-only `head-look` feature.
Its one render row, at each view's start (`At::View`, `ObserveBefore`),
publishes `input::head_look::current()` to the frame step
(`scene_step::set_head_look`), so an offset set mid-frame applies from
the next one. The row reads no guest memory and writes none.
`H2_FEATURES=-head-look` leaves the row out and clears any published
offset: the drawn camera is the game's own, whatever a producer set.

### The turn

`scene_step::game_record` turns the extracted camera of the offset's
own game view with `RenderCamera::turned` (yaw about the world's +z
from +x towards +y, then pitch about the turned camera's right, up
positive) before the gather camera, the view opening, the fog block,
the shadow casters and the present metadata are taken from it, so the
portal flood, the GPU cull inputs and the marks all see the turned
camera consistently. The step records what it turned
(`scene_step::head_applied`), cleared each scene.

| View | Turns |
|---|---|
| the offset's player's game view | yes |
| the texture camera's view (its index carries `VIEW_BIT`, 0x80) | no |
| a playerless view (`player` is `u8::MAX`) | no |
| another player's view | no |

An offset at (0, 0) turns nothing.

### Beside the other turns

`touch_look` writes the player's facing through the player-control
record and the camera follows it. Co-op's `coop_look` turns the same
views through its own copy of the guest record, for co-op prediction.
Each is unknown to the other: the offsets compose.

### The present-rate refresh

A head moves faster than the game ticks, so the drawn camera turns again
at every present (`native-render/src/head_present.rs`): the head's motion
since the scene sealed, clamped to `head_present::MARGIN` (10°), turns
each game view of the head's player after the blend built the camera
table (`Renderer::draw`). The genuine frame and the made frames between
ticks both draw the freshest pose. The gather covers it because
`game_record` widens the gather lens by the same margin
(`camera::margin_camera`) before the portal flood runs, and the marks
follow: the cameras the frame drew with carry the turn to
`display_rate::marks_present`, on a made frame and on a genuine one the
head turned itself. `render.stats`' `display_rate.head_moved` counts the
views so turned.

### The display rate

VR play draws each sealed frame once: the VR data directory's Frame Rate
row is 30, so the display-rate loop is off (`render.stats`'
`display_rate.rate_hz` 0, `frame_scene::pace::Rate::Off`), and the headset
gets a picture per tick. The loop stays off in VR:

| Reason | Where |
|---|---|
| Scenes further apart than 45 ms are not blended, so below about 22 fps the loop draws nothing between them | `frame_scene::blend::MAX_GAP`, `plan_for` |
| The eye stream's readback rides on a sealed frame; a display frame goes to the window only | `FrameOwner::swap`, `frame_writer::readback` |
| A stereo draw takes 32 to 44 ms of the render thread, over a 72 Hz slot, and a display frame in progress delays the next sealed frame's draw | [the render-thread note](notes/2026-12-05-vr-render-thread.md) |
| The headset reprojects the last picture to the display's pose, inside the overscan margin, and a blended frame shows the world a tick late | "The HUD layer (Mac side)", "Live projection" |

The game draws once per 30 Hz tick, which a 90 Hz display shows three times
each and a 72 Hz one does not divide. The app asks the runtime for 90 Hz by
name when its session begins (`xr.c`, `request_display_rate`:
`XR_FB_display_refresh_rate`, 72 Hz when 90 is not in
`xrEnumerateDisplayRefreshRatesFB`) and logs `xr: display refresh rate` with
the rate before and after.

### The window's edge

What a producer asks past the window turns into the player's own facing:
`head_look_glue`'s tick row takes the excess of the raw request over the
clamped one and writes it to the player-control record exactly as touch
look does (`touch_glue::turn`; the look locked, or no record, and the
excess is dropped), and the request spends it
(`input::head_look::absorb`). The body only ever follows the head
outwards: a head returning into the window brings no body back with it,
and the view comes home to the body the recenter way. Within the window
nothing the game simulates reads the head; past its edge the body turns,
aim and all, exactly as a controller turn does.

### The headset producer

`H2_HEAD_POSE=<port>` starts the pose server
(`crates/extensions/game-vr/src/head_pose_server.rs`) on loopback inside
the game: `GET /` answers a self-contained WebXR page
(`head_pose_page.html`, embedded, no build step) that a headset browser
runs, and `POST /pose` is a producer speaking to the accumulator: the
head's `{dyaw, dpitch}` motion since the last POST every animation frame
(the page maps the headset's axes to the game's and calibrates its first
pose as looking straight; a motion, not an absolute pose, so the
window's edge spends the excess turn by turn instead of re-taking the
same absolute excess every tick), `{recenter: true}` a recalibration
(the page's Recenter button, or the controller's trigger in-session),
`{stop: true}` the producer gone.

The page is the player too: its Enter VR button starts the stream, the
immersive session and the drawing in one (`GET /eyes` over WebCodecs,
one eye per lens; the Video button is the flat preview of the same
stream).

The native Quest app (`ship/platform/quest/`, the OpenXR + MediaCodec player) is the
headset's player in place of the page: the eye wire (`GET /eyes/wire`,
["The eye wire"](#the-eye-wire)) in place of `/eyes`, the same `/pose`
motions, the pair on a floating screen in passthrough. On USB,
`adb reverse tcp:<port> tcp:<port>` on the headset puts the page at
`http://localhost:<port>/`, a secure context, so the immersive session
starts; `H2_HEAD_POSE_ADB=1` has the game make the reverse mapping
itself and open the page on the headset (`head_pose_adb.rs`), and keep
the mapping: adbd drops reverses when the USB link resets or the headset
sleeps, so a `head-pose-adb-route` thread checks `adb reverse --list`
whenever no eye stream (`/eyes` or the eye wire) has been open for 2 s (at most every 2 s)
and re-adds a missing mapping, one log line when it does. Two mappings
are kept (`head_pose_adb::routes`): the pose server's own port, and the
Quest app's port 8771 (`H2QUEST_PORT`, `stream.c`) onto the server when
the server listens elsewhere (`adb reverse tcp:8771 tcp:8765` for
`H2_HEAD_POSE=8765`). (The intent and
the DevTools forward stay at boot only; the decision is
`should_reassert`), and
forward the browser's DevTools socket to the machine's 9222 when the
browser's own remote debugging toggle is on (`chrome://inspect`
watches the page live). The page also reports its own transitions
(session, decoder, drawing) to `POST /report`, one line in the game's
log each, for the parts of a session that cannot be read from inside
the headset. Over
WLAN, `H2_HEAD_POSE_LAN=1` binds every interface and the page plays
from `http://<the mac>:<port>/`, not a secure context: the flat preview
and the pose loop, no WebXR. A
reader thread applies each pose straight to the atomics: the view turns
at the next present and the tick's overtake lands as any producer's
would.

#### `h2 vr`

`h2 vr [--level MAP] [--range] [--no-adb] [<h2 play arguments>]`
(`crates/apps/cli/src/vr_cmd.rs`) is `h2 play` with the VR defaults
filled in: `--data <app data>/data-vr`, `H2_HEAD_POSE=8765`,
`H2_HEAD_POSE_ADB=1` and `H2_AGENT=<cache>/agent.sock`; a variable
already set, or a `--data` given, wins. The disc is found as `h2 play`
finds it (an argument, then `H2_DISC`). Before the game starts it asks
`adb devices` (8 s at most) and stops with a message for a missing adb,
no headset, an unaccepted USB prompt or an offline headset; `--no-adb`
skips the check and the route. The Quest app's route (8771 onto 8765) is
the route keeper's, above.

The session's motion recording is saved as `vr-<unix s>` in
`vr-recordings/` (as `vr.record.save {name}`) every 30 s, when the run
ends and on Ctrl-C (the window closes, then the save), in the process,
so it needs no agent socket. Nothing recorded saves nothing and says so.

##### Switching from `h2 play`

The Quest app knocking while `h2 play` runs offers VR with no restart
(`crates/extensions/game-core/src/vr_headset.rs`). Plugging the headset in
shows nothing: the dialog opens only when the player presses a button or
trigger on a Quest controller while the h2 Quest app is open in the
headset and not connected. A windowed player game
(not a replay, the lab takeover's `accept`) polls `adb devices` every 2 s.
`adb` is the PATH's, else `platform-tools` under `ANDROID_HOME`,
`ANDROID_SDK_ROOT` or `~/Library/Android/sdk`, else `/opt/homebrew/bin` or
`/usr/local/bin` (`vr_headset::adb_path`): a game started from Finder, the
Dock or a LaunchAgent has no shell PATH. The `adb` calls of the head-pose
routes (`game-vr` `head_pose_adb.rs`) use the same lookup. The lookup runs
every poll, so installing adb mid-run switches the watcher over. With no
adb on a Mac the watcher reads macOS's USB registry instead
(`/usr/sbin/ioreg -p IOUSB -l -w0`, `vr_headset::parse_ioreg`): each
device with `"idVendor" = 10291` (0x2833, Meta) is listed in
`vr.headset`'s devices with `adb: false`, its serial the `USB Serial
Number` (else `kUSBSerialNumberString`, else `usb-<locationID>`). With no
adb there is no route for a knock, so such a headset asks nothing; the
watcher logs that once. Off a Mac, with no adb found the watcher logs
where it looked, once, and ends.

While a headset is in state `device` on adb and VR is off, the watcher
keeps a knock listener on `127.0.0.1:8772` (`vr_headset::KNOCK_PORT`) and
sets `adb -s <serial> reverse tcp:8772 tcp:8772` for it; it drops the
listener when the last headset detaches or VR turns on. The Quest app
(`ship/platform/quest`, `stream_knock`) sends one `POST /knock` to its own
8772 when a controller button or trigger is pressed while its `/eyes` is
not connected, at most once per 3 s. A knock is the event the
`vr.on_headset` setting decides on (`vr_headset::decide`):

| `vr.on_headset` | A knock |
|---|---|
| Ask (default) | opens the dialog below |
| Always | switches, no question |
| Never | nothing |

A knock also does nothing while the headset service is open (`h2 vr`,
`vr.stream.start`, an earlier switch), for a headset switched to this run,
or while a question is up.

The dialog is a Large dialog of ours built as the lab takeover's is
(`lab_takeover`, [ui-builder-dialogs.md](ui-builder-dialogs.md)): title
VR HEADSET, body "Headset detected. Switch to VR?", four rows, A Select and
B Back. It opens over the menus or gameplay once a level or the menus run,
and holds the campaign pause latch while up, as the pause menu does
([settings-menu-screens.md, "What pausing means"](../../formats/settings/settings-menu-screens.md#what-pausing-means-local-static)).

| Row | Does |
|---|---|
| Switch to VR | switches this once |
| Always switch | sets `vr.on_headset` to Always, then switches |
| Not now (and B) | nothing; the next knock asks again |
| Don't ask again | sets `vr.on_headset` to Never |

The dialog takes only a fresh press (`ui_kit::input::HeldLatch`): a button
or d-pad direction held as it opens (a jump's A) is dropped until released
and pressed again, so a held A never chooses Switch to VR. The pads' held
state comes from the menu pointer's input tap at each guest read
(`ui_kit::input::pad_read`).

The Display page's VR Headset row sets it back
([settings-menu.md](../../formats/settings/settings-menu.md#video-screen)).

A switch (`head_look_glue::switch_to_vr`, off the game thread) opens the
headset service and the stereo eyes as `vr.stream.start` does (port 8771,
`opened_by` `vr.headset`), adds the `adb reverse` routes on that headset's
serial as `H2_HEAD_POSE_ADB` does (`head_pose_adb::add_routes`; the route
keeper holds them for the run, with `adb -s <serial>` so a second device
on adb does not stop it, `head_pose_adb::restore_commands`), then starts the Quest app with `adb -s
<serial> shell am start -n com.h2recomp.quest/android.app.NativeActivity`
(`head_pose_adb::launch_app`; an `Error` line from `am`, an app not
installed, fails the switch by name). The launch is skipped when
`pidof com.h2recomp.quest` finds the app running, as it is after a knock:
it reconnects to 8771 on its own. A detach leaves VR running; the
route keeper adds the routes again on the reattach, and that headset is
not asked about again until the game restarts.

`vr.headset` reads the devices, the setting, the dialog and whether the
knock listener is up (`listening`); `vr.headset.answer {choice}` answers
the dialog and `vr.headset.knock {serial}` feeds a knock through the same
decision, with no headset or app
([agent-api-input.md](../agent/agent-api-input.md#vrheadset-vrheadsetanswer-and-vrheadsetknock-the-quest-app-knocking)).

##### The weapon range

`--range` plays the weapon range map: the `range` template
(`content/new-map/range.yaml`) built by `starter_map::build`, the code
Studio's `map.new {template: "range"}` runs, over the disc's
`coagulation`. `h2 vr` builds it with no Studio (`starter_serve.rs`):
the base and the shared caches are read from the disc (the first
argument, else `H2_DISC`), and the map is saved as
`<data>/range-map/coagulation.map` with a stamp (the build version, the
template's text and the disc's name, size and modification time). A
missing or stale stamp rebuilds it. The run sets `H2_MAP_DIR` to that
directory and boots `--level coagulation`, as Studio's play does for a
map it holds, so for the run the game's `coagulation` is the range. An `H2_MAP_DIR` already set is replaced for the run.

| Part | Is |
|---|---|
| Floor | three plates, 20.48 u wide, 61.44 u long, lit by the sun and sky fill; walls 0.64 u high along the sides, 0.96 u behind the spawn, 2.56 u at the far end |
| Spawn | four Slayer spawns at the south end, facing down the range, around the origin |
| Round | Slayer with no time limit (setting 10 is 0) and no score to win (setting 2 is 0), so the round never ends and the game never drops to the main menu: `h2 vr` writes the record (`GameVariant::stock(GameType::Slayer)`, `portable::export`) to `<data>/range-map/range.h2variant` and passes it as `--game-variant`; a `--game-variant` the caller gives is kept instead |
| Bench | a block 0.6 u deep, 9.6 u across the lane and 0.34 u high (about a metre), 2 u ahead of the spawn |
| Weapons | the template lists every multiplayer weapon the base's tag list holds that a player picks up (14: battle rifle, SMG, magnum, shotgun, sniper rifle, rocket launcher, brute shot, plasma pistol, plasma rifle, brute plasma rifle, needler, carbine, beam rifle, energy sword) as netgame equipment, and the game does not spawn it. `h2 vr` makes the weapons itself (below) |
| Targets | at 10, 25 and 45 u from the spawn, a wall between two pillars each |
| Cover and vehicle | four crates a Forge session can move; a Warthog at 51 u (a multiplayer map needs a vehicle) |
| Enemies | none: a multiplayer map has no squads, and the Firefight kit's `place_squad` places into a Firefight game's zones, which this Slayer game has none of |

Once gameplay starts, `h2 vr` places the weapons through the agent API in
the same process (`vr_cmd::keep_bench`): `edit.tags {group: weap}`, then one
`sim.spawn` per `weap` tag the map holds, in name order (the range map has no tag names, so by datum), on the
bench (`range::bench_places`: x 2.3, top at z 0.34, 0.6 u apart along y
centred on the lane, the first at the player's left, closer together only
when the list would not fit the 9.6 u of bench). A watcher thread then asks
`world.query {kind: weapon}` every 10 s and makes a weapon again
(`range::respawn_plan`) for each place whose object is not lying within 0.5 u
of it: multiplayer cleans weapons off the floor after about 30 s, and a
weapon in a player's hand is not listed, so it counts as taken. It stops when
the game's socket closes.

If the map cannot be built (no disc, a base missing a tag), `h2 vr` says
why and plays the campaign level below instead.

`--range --level MAP` plays that campaign level (`06b_floodzone` is the
one whose tag list holds the most `weap` tags: 37; 05a_deltaapproach and
03b_newmombasa hold 35) and in gameplay uses the agent API in the same
process: `edit.tags {group: weap}`, `world.query` for the player's
position and yaw, then `sim.spawn` for each weapon and `sim.ai.place` for
the enemies. Every weapon tag, once by name in name order, lies in one
row 2 units ahead, 0.6 apart, centred and facing the way the player
does; the first is at the left. Up to four enemy squads, one per
character and Covenant first, are placed 15 to 25 units ahead, two actors
each. The terminal prints the weapons left to right and the enemies placed:
the game has no label to draw in the world. The plan (`weapon_list`,
`weapon_places`, `enemy_places`) is pure, in `vr_cmd/range.rs`.

#### Enabling VR on the running game

`vr.stream.start {port?, lan?}` opens the same service with no restart and
turns the stereo eyes on (`head_look_glue.rs`, `head_pose_server::open`);
the default port is 8771, the one the Quest app dials. The same port and
interfaces again is success; another is a refusal naming the open one; a
port another process holds is `UNAVAILABLE` naming it. `vr.stream.stop`
(`head_pose_server::close`) ends the accept thread and frees the port, ends
every open `/eyes` and `/audio` stream, and clears the held pose, hands and
pad; the stereo switch returns to `H2_HEAD_STEREO`. The game process, its
map and its session are untouched. A connection that posted poses and
closes (an `adb reverse` socket closes with the cable) releases the input
at once when it was the last one posting, so a pulled cable does not wait
out the one-second hold; a headset reconnecting on a new connection keeps
its pose. `vr.stream.status` answers what is open.

### The reticle

The game projects the reticle's place through its own camera; the drawn
view is turned, so without care the reticle would mark the aim's place
in the game's view, not in the turned one. `render_aspect`'s Canvas
carries the view's own camera and the turned one (from
`scene_step::head_applied`, whose last row is the view whose HUD is
laying out), and a tracked point's fit is shifted by
`ui_layout::turned_point`: the point's ray out of the game's camera,
drawn far along itself through the turned one, lands where the aim now
sits on screen. The far-along rule is a direction, not a place: a
target's parallax at close range is not kept.

### The stereo draw

`H2_HEAD_STEREO` draws the player's view once per eye
(`native-render/src/stereo.rs`): the view's camera as the frame drew it
(the head-look turn already on) becomes two, the positions offset
±[`stereo::IPD`] / 2 (64 mm) along the camera's right: the same view
through the same lens, the separation a present-time concern, not a
camera one. `Renderer` keeps two eye targets (made at the first stereo
draw, rescaled with the window); `Renderer::draw` walks the whole frame
once per eye on its own target (`frame_graph::walk_eyes`), so the
frame's whole-target ops (the guest's internal clears, the full-target
edge pass) cannot reach across the seam; the made frames and the
head-look refresh come with it, as they draw through the same path. The
present composes the two into the window's halves: a blit whose
`dst_rect` (`gfx::blit`) maps the eye into its half, scaled, the rest
of the destination kept. Each eye also draws the ops outside the game
views (the HUD, the UI, movies, the fade) with no disparity, so they sit
on the screen's plane; a frame with no game view (a movie, a menu
without a scene) draws whole on both eyes. The first game view is the one that draws
twice; a split-screen game with stereo is not built.

Eye-independent work is done once a draw, on the first eye's walk: the
sun's cascades and the local-light faces (both from the eyes' cover and
the draw's one light offer, `local_shadows::take_offer`), the object
shadows' sun tiles and the particle kernels. Drawing both eyes in one
multiview pass is
[stereo-single-pass.md](../../engine/native-render/stereo-single-pass.md):
the device, the eye block and the two-layer target are built, and no
stage draws through them yet.

### Immersive cameras

With a headset pose held (`native_render::immersive::set_pose`, an
`ImmersivePose`: head and both eyes in LOCAL space, recentred origin,
OpenXR axes, metres), the stereo draw places the eyes from the headset
instead of deriving them (`native-render/src/immersive.rs`, `stereo::active`,
`frame_graph::walk_eyes`).

| Piece | Rule |
|---|---|
| Eye camera | the base camera times the tracked eye: XR x, y, -z are the base's right, up, forward; position = base + metres / 3.048; orientation = the tracked quaternion's axes in that basis, so roll and lean are kept |
| Eye height | the eye's height over the base camera is the head's height over the recentre origin (`head_pose_server::unorigin`), so the pose server limits it: `eye_lift_for` holds it between `eye_height.below_m` under the camera (0.67 m: the retail standing camera, 0.64 u, less the crouching one, 0.42 u, at 3.048 m a unit, so the eye stops at a crouched unit's eye height) and `eye_height.above_m` over it (0.5 m). A head past a limit moves the head, both eyes and the hands by the same lift, so what the hands do against the head is unchanged. The limit is read from the standing camera, so a unit already crouched may see its eye as low as the crouch height under it. The unit itself is not moved toward the head: the body follows the head's yaw and pitch only (`head_look_glue::overtake`) |
| Lens | `projection_xy = [2/(r-l), 2/(u-d), (r+l)/(r-l), (u+d)/(u-d)]` over the four field-of-view tangents; the retail near, far and W-depth and the guest viewport are kept |
| Targets | each eye its own size, the headset's per-eye extent (`set_sample`, default 2064x2208, a Quest 3's recommended extent, `frame_types::vr_resolution::RECOMMENDED_EYE`): the stream's eye (capped by `eye_cap`) times the tuning's `stream.render_scale` (1.4 by default; "Frame budget"), squeezed back to the stream's eye on the way out ("Foveated encoding"), independent of the window; the window preview blits them into its halves |
| One pose per present | `Renderer::draw` latches the sample once (`immersive::latch_for_draw`) for both eyes |
| Head look | bypassed while a pose is held: the eyes carry the head (`game_record` turns nothing, `head_present::turned` is zero) |
| Gather | `game_record` gathers once through `immersive::cover`, one camera whose frustum holds both eyes' frusta and origins (set back until both sit inside), widened by the head margin; the cover holds every corner ray of both eyes for any base pitch (a test pins it). Its portal flood runs with pools scaled to the cover's tangent window (`flood::Limits::for_window`: nodes, queue, vertices, regions up to the 512 clusters, windows), because retail's pools (256 nodes, 128 regions, 512 windows) are sized for the 70 degree camera and drop the deeper clusters of a view several times wider. The guest's visibility struct `V` keeps its own 128 regions and 512 windows, so what reads `V` (the particle selection) sees the first of them |

### Culling

Every decision a frame makes about what is in view, and the camera it
reads while a headset pose is held. Two volumes serve them: the gather's
cover, taken when the scene is built from the pose latched then and
widened by the head margin (`HEAD_MARGIN`, 10 degrees) for the turn
until the present, plus the reprojection margin (below); and the walk's cover (`immersive::WalkEyes::cull`, made once a draw by
`immersive::begin_eye_draw` in `frame_graph::walk_eyes`, beside the
unwidened cover the cascades fit, and read through
`immersive::cull_camera_or`), the cover of the eyes as drawn (their
tracked poses and overscanned fields) widened by the reprojection margin.
Each cover's near plane goes through the nearer eye
(`immersive::cover`, never nearer than `COVER_NEAR_FLOOR`), so nothing
between the eyes and the retail near distance is cut.

| Decision | Camera |
|---|---|
| BSP clusters, portal flood, window frusta, the object list, placements, the decorator grid's view frustum (`visibility::game_sections_with`) | the gather's cover |
| The guest's visibility struct `V` (the particle selection, `0x00174420`), written by `one_frame::main_vis::publish` | the gather's cover's regions and windows, capped at V's 128 regions and 512 windows (guest memory, not widened) |
| Nearby shadow casters (`nearby_casters::extract`, `scene_step::caster_camera`) | the gather's cover; flat play keeps the view's camera |
| The world's parts chosen on the CPU (`native_world_glue::display_section_parts`, the `select` camera `scene_step::game_record` hands `native_world::draw_scene`) | the gather's cover |
| The world's GPU frustum cull (`WorldPass::record`) and the decorators' (`DecoratorPass::encoded`) | the walk's cover |
| The fixed stage's and the guest parts' cull (`GpuWorld::prepare`, `select_parts`, `culled_selection_draws`), the layer cull (`culled_layer_draws`) and the decorator dispatch (`culled_decorators`) | `GpuWorld::cull_frustum`: the walk's cover for an eye's camera (`immersive::cull_camera_for`), the camera's own for any other; the occlusion test keeps the eye's view projection |
| Their occlusion test against the depth pyramid | the walking eye's camera (`immersive::walking_camera`, the eye or scope ring being drawn): the pyramid is that eye's depth, and its rows are the eye camera's with no display factor |
| The sun's cascades (`GpuWorld::sun_frame`) | the walking eye's camera: the cascades are fitted to the depth slices that eye's pixels pick |
| The object list (`objects::object_set_explained` in `visibility::game_sections_with`; counted in `vr_cull.objects_*`) | the gather's cover through each cluster's window frusta (mode 0). The list's room is retail's capacity times the flood's pool scale (`scene_step::headset_object_capacity`), so a wide cover does not drop later clusters' objects (`objects_list_full`). Mode 1's sphere clip reads the guest's retail view sphere |
| The models' instance cull (`model_gpu::prepare`: bodies, markers) | the walk's cover for an eye's camera (`immersive::cull_camera_for`) |
| Object LOD and fade distance (`native_scene_lists::setup::projected`) | the midpoint of the gather's eyes (`immersive::gather_origin`), set by the player view's gather; other views keep the retail camera's position. The pixel size still reads the retail projection rows |
| Lights' passes, particles, ribbons, reflections | the eye's camera from the walk's camera table: a light's choice ranks by the eyes' projected size and no frustum drops a light, and the rest draw with that camera |
| The sun tiles' offscreen count (`shadows::offscreen`) | the two drawn eyes' own frusta, unwidened: it counts casters drawn only for their shadow (`SunWork::sun_tiles_offscreen`) and drops none |
| Weather plates, nearby decals (`decals::extract_clusters`) | the gather's clusters: they take no frustum of their own |
| The world's part rejects (`vr_cull.parts_rejected`) | frustum only: the parts are static structure and placement geometry with fixed bounds, not skinned or animated parts |
| Decorator distance (`in_range`) and sun tile size (`view_diameter`) | the sealed camera's position: a distance measure, not a view test |

The reprojection margin. The headset shows each picture at a head pose
newer than the one it was drawn from (timewarp, 60 to 100 ms on the
Quest), which reveals the area just past the drawn frustum. The margin
is the head's angular speed times `cull.latency_ms`, within
`cull.floor_deg` and `cull.ceiling_deg` (`vr_tuning::Cull`;
`content/vr/tuning.vr.yaml`; 133 ms, 2 and 25 degrees: the headset's
100 ms and one 33 ms sim tick, the age a sealed scene reaches):
`immersive::reprojection_margin`. The speed is the turn between the
last two published poses (`immersive::HeadSpeed`, read at `set_sample`
from `Sample::received_at`), held at its peak and let go over 150 ms, so
a flick keeps its margin through the pause after it. `begin_eye_draw`
widens the walk's cover by it (`camera::margin_camera_clamped`, which
holds a large margin short of 88 degrees a side instead of refusing it),
and `game_record` adds it to `HEAD_MARGIN` for the gather, so the
clusters, portals and objects listed hold what the eyes turned that far
would show. The cull cover contains both eyes' frusta exactly, whatever
their asymmetric fields and eye separation (`cover`, pinned by
`the_cover_holds_both_asymmetric_eye_frusta_to_their_corners`).

No headset test reads the retail camera: it is the unit's eye, which
hand aim turns with the hand, not where the head looks. Flat play reads
the view's own display lens for every row.

The layer cull (`LayerViewPass::camera`) is never set, so the layers
draw the gathered clusters whole.

Vehicle chase camera. The base is the retail aim camera, except while
the player's director is the following camera (director callback
`0x0023cbb0`, `DirectorKind::Following`: the third-person camera the
game installs behind a vehicle; read in `scene_step::chase_camera` from
`engine::camera_mode::CAMERAS + user * CAMERA_LEN + 0xc`, published by
`immersive::set_chase`). Then the eyes follow behind the vehicle like the
retail chase camera: `immersive::chase_base` is its position and its
heading only, levelled (+z up, no pitch or roll; the head supplies
those). The view is the chase camera's heading plus the head's.

Head swing. While a pose is held and the view is the chase camera, the
recentred head yaw (`head_pose_server::head_yaw` of `recentred`) past a
15 degree deadzone (`chase_look.deadzone_deg`), times `chase_look.k` (0.3),
is the swing (`head_pose_server::chase_swing`). Each tick
`head_look_glue::chase_swing` turns player 0's aim by the swing's change
(`chase_swing_step`), the same player-control write a controller turn
makes, so the retail chase camera swings round behind the aim as it does
for the right stick. It is an offset, not a rate: the head back inside
the deadzone, the view leaving the chase camera or the pose ending asks
for 0, and the aim turns back by what it took. The flat head-look
request is never set. The Pogo chase camera is a host camera, not this
director, and is not levelled.

| Head yaw | Swing |
|---|---|
| inside 15 deg | none |
| 60 deg left | 0.3 x 45 = 13.5 deg left |
| back to centre | the aim turns back |

Tests: `immersive::tests` (the four asymmetric edge rays map to the clip
edges, eye separation, roll, lean, the cover holds both frusta, a box
inside either drawn eye but outside the retail camera, or nearer than the
retail near, is kept by the walk's cover, the chase
base is the levelled heading, the eye extent);
`head_look_glue::tests` (on foot the pose leaves the facing alone; in a
chase camera nothing inside the deadzone, `K * (yaw - dead)` signed
beyond it, spent once per change, turned back on leaving).

### HUD in the headset

With a pose held, the retail HUD art is kept and drawn on a head-locked
plane, the reticle stands at the firing ray's world point, and a scope
zooms only inside its ring while the weapon is zoomed (`native-render/src/immersive.rs`,
`ui_fit::place_hud`, `game::hud_overlay::OverlayPass::record`,
`game::aim_hit`).

| Piece | Rule |
|---|---|
| Plane | `hud.width_deg` x `hud.height_deg` (70 x 55.8 degrees, 4:3), `hud.distance_m` (0.6 m, the owner's pick) ahead of the head and facing it. The size is an angle: its metres are `2 * distance * tan(angle / 2)` (`Hud::width_m`, `Hud::height_m`), so the HUD covers the same part of the view at any distance. `hud_plane` puts its four corners through each eye's pose and field of view into that eye's clip rectangle, so the two eyes see the disparity of a surface at that distance (64 mm IPD at 0.6 m: 0.107 clip units at 45 degrees) |
| Strength | retail's colours are drawn as the game gives them, and the art's alpha is lifted by `hud.alpha_gain` (1.5, held at 1) in `ui_fit::place_hud` (`lift_alpha`), for the plane and the HUD layer alike, so translucent retail art reads in a headset; a gain of 1 is retail's own alpha. The Halo 2 look (art, layout, colours) is unchanged |
| Placement | `walk_eyes` sets both eyes' `HudPlacement` (`set_hud`) and the eye being walked (`set_eye`); the overlay stage reads `hud_placement()` and moves the items of the HUD slot with `place_hud`: the 640x480 canvas lands on the plane's rectangle (`HudPlacement::fit`), composed after the HUD group's own fit, clips moved with their items. The fade and UI slots stay full-eye |
| Reticle | the widget at the centre anchor is marked (`OverlayItem::reticle`, set in `hud_native::draw_widget`). `reticle_ndc` projects the shot's landing point (`immersive::AimPoint`: the shot's origin, its assisted direction and the distance to the first hit; a miss, `f32::INFINITY`, is the direction alone) through each eye, and `HudPlacement::reticle_shift` moves the art from the plane's centre to it: the reticles converge at the hit distance, and at infinity they coincide. The point is not on the retail camera's ray: the shot starts at the unit's eye, not the camera, and the assist bends it |
| Floating | no pose means no `HudPlacement` (`hud_placement()` is `None`): the overlay pass is the same code path and draws what it drew before |
| Layered | in a layered frame ([The HUD layer](#the-hud-layer-mac-side)) the plane carries only the reticle and the tracked markers; the panels are on the HUD layer |

Aim hit. `game::aim_hit::shot` is the shot the player's unit fires at its
next simulation step, and `aim_hit::point` casts it and hands the landing
point to `immersive::set_aim_point` (`head_look_glue`'s tick row, only with a
pose held; hand aim's row sets it again after it writes the facing, so the
point is never one tick behind). The shot:

| Part | Source |
|---|---|
| Origin | the unit's sight point (`0x000cafc0`, `weapon_origin::eye`), the shot's own origin, not the camera's position |
| Direction | the player control's facing (`E+0x10/+0x14`, `aim_hit::facing_dir`): what the action carries into the unit's aiming vector (`unit +0x168`) at the next step. The unit's aim itself still holds the previous step's, which is why the reticle was a tick behind the camera |
| Assist | with a shot-assist target in the unit (`Unit::SHOT_ASSIST_TARGET`, `+0x1c8`) and a primary score above 0 (`Unit::SHOT_ASSIST_SCORE`, `+0x1e4`), the direction is blended toward the target's point by the score and normalised (`aim_hit::blend_toward`), as the shot aim `0x001a4c00` blends the obstruction ray and the target (`sim_players::seats::aim::blend_shot`). The target's point is its unit eye, else its position |
| Cast | the ray the shot aim casts at `0x001a4ed7` through collision entry J `0x001697c0`: delta the direction times the float at `0x0045dd60`, flags the immediate at `0x001a4ece`, the unit's root handle's low word ignored; read-only through `sim_collision_bridge::queries::query::trace` (the planner `collision.trace` runs), so the simulation sees nothing |

With no unit, or a cast the planner declines (a logged `aim_hit` error), the
reticle stands `hud.aim_stub` (30 world units) along the shot's own ray from its origin (`aim_hit::landing`), the ray the sim fires along, never the retail camera's: each eye then sees the point with the parallax of a point on that ray. Only with no pose and no shot (`immersive::aim_point`) does it stand along the retail camera's ray. The
blend is our reading of `0x1a4c00`, not the shot itself: the shot's own
target point (`0x1a6a80`) and bend clamp are not ported, so a prediction that
misses the fired shot is a bug in `blend_toward`'s inputs, not a second aim.

#The aim casts (`aim_hit::cast`) look past a hit nearer than `NEAR` (0.25 world units): the unit's held weapon is not in the cast's ignore list and sways in and out of a ray from the hand or eye, which made one held ray alternate between a 0.03 and a 9 unit hit.

### The pickup cue

Code: `crates/extensions/game-vr/src/pickup_cue.rs` (the candidate, the
occlusion cast), `strings::is_prompt` in
`crates/engine/render-bridge/src/native_hud/strings.rs`,
`ui_fit::prompt_lift`, `immersive::place_pickup`,
`game::hud_overlay::pickup_bracket`. Agent API: `pickup` in
[`vr.rig`](../agent/agent-api-input.md).

Retail writes the weapon prompt ("Hold X to pick up ...") as the
messages routine's first line (`0x0024cf66`; `0x00191e42` picks it,
`0x0024ca1d` writes it, `0x00191976` -> `0x0024c98c` shows it). Its place
is the canvas's top left, (48, 96) of 640 by 480. On the headset's plane
or the HUD layer that is 19 degrees left of and 10 above where the head
faces, in glyphs 1.3 degrees tall: drawn, and not read.

| Piece | Rule |
|---|---|
| Which line | `strings::is_prompt`: the string draw's caller is the messages routine's first-line draw (`0x0024d2f8`, the wrapper `0x0001fa30` called from `0x0024d2f3`) and the routine's own tests (`0x0024d085`..`0x0024d0a0`) fall through the objective (`+0x1390`, its time `+0x1394`) and the help text (`+0x138c`, gated by the byte at `+1` of `[0x00510c98]`) to the user's prompt (`+0x444` shown, text `+0x220`). `StringRun::prompt` marks it and `hud_native::build_string` sets `OverlayItem::prompt` on its runs and shadows |
| Where it is read | `ui_fit::place_hud` lifts the HUD slot's prompt items as one block ([`prompt_lift`](#the-pickup-cue)): `PROMPT_SCALE` (1.6) larger, centred across the canvas, top at `PROMPT_TOP` (0.6 of the height, under the reticle at 0.5), never wider than 0.9 of the canvas, its clip the whole canvas. It runs before the plane's fit, so the layer (identity fit) and an unlayered eye plane both get it; a layered eye draws none of it (the layer holds the panels) |
| Never dropped | a prompt the string layout refuses (`lay_out`'s named causes) draws nothing: `native_ui_overlay_string_prompt_refused` counts it beside the gap's log line, and `..._prompt_drawn` counts the draws (`render.stats`) |
| The bracket | one `[ ]` of the HUD font (`PICKUP_BRACKET_HEIGHT` by `PICKUP_BRACKET_GAP` canvas pixels) in the HUD text colour at the item's point in each eye (`immersive::place_pickup`: the one world point through each eye's pose, so the eyes part by the item's disparity; `HudPlacement::pickup_at` in canvas pixels). It is a tracked marker (`OverlayItem::marker`), so a layered eye keeps it and the layer has none. The prompt line is its label: no second string |
| The item | `pickup_cue::candidate`: the weapon named by the user's interaction record (`[0x004ed284] + user * 0x94 + 0x80`: kind word, object datum at `+4`; kinds 1 and 7 are the held-X primary pickup, E `0x00151961`..`0x00151971`) while the prompt shows. It is the record the prompt's picker reads (`0x00191d9a`), so the bracket and the prompt name one item. Run each tick by the head-look row |
| Focus | `pickup_cue::Focus`: the marked item changes only after a different candidate has stood for `FOCUS_TICKS` (2) ticks in a row; a candidate that blinks back starts the count over, and no candidate (the prompt gone, the item invalid) ends the focus at once. One step a tick, in the sim's ticks; the bracket's copy is in `pickup_cue` and the hand's is in `hand_interact::State` (a snapshot section), both fed the same candidate |
| Label | `PickupCue::label`: `Take X`, or `Swap Y for X` with the unit's slots full (`Y` its held weapon), in the bracket's label slot: the HUD font, `PICKUP_LABEL_HEIGHT` (20) canvas pixels, centred `PICKUP_LABEL_GAP` under the bracket and part of its tracked marker. It shows while the left hand is within `hand_interact::NEAR_M` (35 cm) of the item's reach point and both weapons are named; the retail prompt line is then not drawn (`ui_fit::hide_prompt`, after the lift, only while a bracket stands in an eye). With no hand near, or a weapon without a name, the label is retail's prompt. `X` and `Y` are the weapon tags' name strings (`weap +0x28c`) read from the loaded map's strings table (`pickup_cue::weapon_name`: `smg` is "SMG", `battle_rifle` "Battle Rifle") |
| Hidden | `immersive::cue_hidden`, in this order: a UI screen, a fade, a zoom (a scope's ring or the weapon's zoom), then an occluded item: `pickup_cue::occluded` is a cast from the unit's sight point to the item that hits a wall more than `OCCLUSION_MARGIN` (0.4) short of it. A point behind both eyes or past the clip box is `behind`. Hidden at once, restored from the current candidate |

Not done: the bracket is not depth-tested per pixel against the scene; a
wall hides it through the tick's cast, so a thin occluder that covers part
of the item shows the whole bracket. The names are the tags' identifier
strings, not the localised text retail's prompt shows (no Rust reader of the
guest's string lookup `0x0013925f` exists), so a label reads in English only.

Tests: `ui_fit::hud_place_tests` (the prompt is lifted on the layer and a
plane, another line is not, a wide line is held to the canvas),
`strings::tests::the_messages_first_line_is_the_prompt_only_when_the_routine_picked_it`,
`ui_fit::hud_place_tests` (`a_labelled_pickup_hides_only_the_prompt_line`),
`immersive::tests` (the bracket per eye, the hide rules),
`pickup_cue::tests` (the two-tick focus, the label text, the strings table's names), `hud_native` `a_plain_strings_runs_...`.

### Dual wield

With a left weapon (`Unit::LEFT_WEAPON_INDEX` names a weapon in the unit's
slots) the reticle is drawn twice. The left shot uses the admitted left
controller direction in local play while hand aim is live and the
local player's current unit and left weapon match. Network sessions and
desktop play use the game's aim. A lost hand, changed weapon or closed
gate restores the game's aim.

Each prediction casts from its weapon's own position (`origin::position`);
`aim_hit::left_shot` and `aim_hit::left_point` provide the left cast. Hand
aim writes that point with `immersive::set_aim_point_left` beside the right
point. `hud_placements_dual` projects both per eye
(`HudPlacement::reticle_left`), and the overlay copies reticle items by the
difference of the two shifts (`ui_fit::add_second_reticle`). One weapon has
one reticle. Two weapons show one point for each weapon's aim.

Markers. A navpoint's arrow and outline and a waypoint marker are guest
quads (`OverlayKind::Navpoint`, `Waypoint`); `HudTagQuad::tracked` marks
them and `hud_native::draw` sets `OverlayItem::marker` on their items. The
HUD holds no world point for them (the guest projects the point and draws
the quad at the projection), so the placement unprojects the item's retail
screen centre through the retail aim camera (`RenderCamera::ray`) and
each eye sees that world direction (`HudPlacement::marker_shift`,
`ui_fit::place_hud`): the marker holds its world direction as the head
moves, at no disparity. A marker the game drew outside `MARKER_INNER` of
its view (0.9 clip) is an arrow pinned to the screen's edge for a target
off the view, and stays on the plane. The depth of the point is not in
what the HUD draws, so a near marker's disparity is the infinite one.

Scope. A ring exists only while the weapon is zoomed by retail's zoom
level and no cinematic plays. `head_look_glue`'s tick row reads the unit's
zoom byte (`aim_hit::zoomed`: `unit +0x241`, `0xff` off, 0 or more zoomed)
and the cinematic byte (`aim_hit::cinematic`) into
`immersive::set_zoomed` and `note_cinematic`; `scopes_in` returns no ring
unless zoomed and not in a cinematic. The camera's narrowed field alone
never makes a ring (a narrower field-of-view row narrows it too);
`zoom_of` only gives the magnification, read against the unzoomed 70
degree horizontal view. `scopes` is the ring per eye (`scope.ring_deg`
about the reticle's world point, `scope_at` at the `AimPoint`), so the
reticle stays at each ring's centre, and `Scope::lens` the eye's lens
magnified by the zoom about that centre: inside the ring the zoomed lens,
outside the unzoomed eye (`seen`). `walk_eyes` draws each eye unzoomed,
then, for a zoomed view, walks the frame again on scratch targets through
`Scope::camera` and composes that walk over the eye inside the ring only:
the blit's `BlitOptions::ring` ellipse (`Scope::texels`: the ellipse and
its bounding box in the eye's texels) discards outside it and the rest of
the eye keeps its unzoomed image. The HUD and reticle are in both walks at
the eye's own placement, so the ring shows them where the eye does.

The lens and the dimmed world. The ring is a lens `scope.ring_deg` (9
degrees, 18 across) about the hand's aim point, in both eyes. While it
exists the world outside it is drawn dimmed: after the lens is composed,
`draw_scope` blits the eye again with `BlitOptions::shade` (black over the
eye outside the ellipse, `Scope::brightness`): the world keeps full
brightness inside the lens's edge and eases to `scope.dim` (35 percent)
over `scope.feather` (0.35) lens radii outside it. No new pipeline: the
blitter's pipeline for the destination's format has a shaded variant (alpha
blend), and the shader returns the black with that alpha outside the ring.

The scope's art. Retail draws the scope's picture (a reticle-anchor widget,
`OverlayItem::reticle`) over the whole view, which in a headset is a screen
in front of the face. With a scope on the eye being walked
(`immersive::eye_scope`, set per eye by `set_scopes`),
`hud_overlay::OverlayPass::record` calls `ui_fit::confine_scope_art` after
`place_hud`: a reticle item wider or taller than `Scope::art_half` (the lens
times `scope.art_scale`, 1.25, so its rim stands just around the lens) is
scaled about its own centre to fit it; a crosshair already smaller stays.
Layers rule 3a holds: `layers_for` puts no HUD layer in a scoped frame, so
the single picture is each eye's own, art included.

The zoom label. A text run in the HUD slot names the magnification
(`immersive::zoom_label`: "2x", "8x", one decimal when not a whole number
to the tenth) in the lens's lower-right (`Scope::label_box`:
`scope.label_right`, `scope.label_bottom`, `scope.label_height` of the
lens's half-extents), inside the rim so the dimming does not reach it. It is
laid out in engine font `scope.label_font` (6, the HUD's message font) from
the disc's fonts (`hud_overlay::scope_label`, `add_scope_label`: the glyphs
go into the overlay's glyph pages, the run after the plane's fit) in the
user's HUD text colour (`head_look_glue::view_state` reads it from the guest
with `superbounce_font::hud_colour` into `immersive::set_hud_colour`; the
label is white, with a log line once, when it cannot be read).

Backdrop. A fill in the HUD slot that covers 90 percent or more of the
canvas on both axes is a backdrop of the flat screen, not HUD art;
`ui_fit::place_hud` sets its alpha to 0 so the plane shows only the art.

### The scope as a sight

Raise a scoped gun until its eyepiece is near an eye and lined up with it,
and that eye sees the zoomed view down the barrel through a lens at the
eyepiece. The other eye, and the rest of the eye's view, stay as they are.
The lens is a [`Scope`](../../../crates/engine/native-render/src/immersive.rs)
(`native_render::sight`), so it is drawn the zoom ring's way, not by a
pipeline of its own.

| Piece | Where | What |
| --- | --- | --- |
| Per-weapon data | `content/vr/sights/*.sight.yaml` (`SightSpec`) | the eyepiece's centre and look axis in the weapon root's frame (the grips' units), its radius in metres, the zoom, `engage_m` and `release_m` |
| Shared tunables | `sight` of the tuning item (`vr_tuning::Sight`) | `enabled`, `align_full_deg`, `align_zero_deg`, `lens_scale`, `min_iris`, `floor` |
| Eyepiece pose | `hand_pose::placed_root` | the root frame the newest extract drew at the hand; the eyepiece is `root.point(p)`, the axis `root.vector(axis)` |
| Engagement | `sight::engagement` | distance term (1 within `engage_m`, 0 at `release_m`, smoothstep between) times alignment term (1 within `align_full_deg` between the axis and the eye-to-eyepiece line, 0 at `align_zero_deg`); an eye in front of the eyepiece is 0 |
| The lens | `sight::sight_scope` | the ring at the eyepiece's clip point, its radius the eyepiece's size at its depth, opened from `min_iris` to 1 of it with the engagement; `look` is the axis's clip point, `zoom` the spec's, `dims` false |
| Into the walk | `immersive::scopes` calls `sight::over` | an engaged eye's scope is the sight's; an unengaged eye keeps its zoom ring or none |

The lens maps `ndc' = c + zoom * (ndc - look)`: the barrel's direction
stands at the ring's centre whatever the eye's own direction, so the view
down the barrel is seen through the eyepiece from off its axis too
(`Scope::lens`; a zoom ring has `look` equal to its centre and is unchanged).
Each eye is its own engagement, so the lens opens in one eye, as the gun
is raised to it, and the other sees the plain view. The fade is the iris
opening with the engagement, not a blend: the blit has no alpha.

Cost is bounded. A lens costs one more walk of the eye on the scratch
targets, only for an eye that has one. `draw_scope` makes that walk at
`sight.lens_scale` of the eye's size (`RenderScale::scaled_by`, never below
the guest's own size) and samples it linearly into the ring. A sight puts no
dimming around its ring (`Scope::dims`), so the second blit a zoom ring
makes is skipped. A frame with a scope has no HUD layer
(`layers_for`, as for a zoom ring).

A weapon with no `sight` item has no lens: `sight::spec_for` takes the
weapon in the right hand (`hand_pose::grip_status`) by its tag path. The
shipped items are the battle rifle (2x), the sniper rifle (5x), the
carbine (2x) and the beam rifle (5x). A new scoped weapon is one more item
in `sight::ITEMS` and one in `content/vr/sights`. The items are compiled
in, as the table of measured grips was; they are not yet a package item
kind (`vr-grip` and `vr-tuning` are). The eyepiece positions are
estimated from the grip table, to be measured against the drawn model with
`vr.rig`.

The retail scope's art (the reticle widget the guest draws when the weapon
is zoomed) is confined to the ring (`confine_scope_art`) while the weapon is
zoomed by its button. The sight does not zoom the weapon: that is
simulation state, which the sight never touches, so a sight alone shows the
lens and the zoom label, and the retail reticle stands at the aim point
inside it.

### The main menu, Pause and cinematics

The main menu's 3D backdrop uses the retail director's position and
orientation. The view hook in `head_look_glue` reads the active game mode,
and `scene_step::game_record` stamps the VR main-menu world scene for
display interpolation while simulation ticks are stopped. The immersive
menu smooths the director camera at the draw timestamp with a 50 ms time
constant, including at the default 30 Hz stream rate.

Map, BSP, load and view changes cut at the new scene. A camera that moves
more than `MAX_MOVE` or turns past 120 degrees between scenes also cuts
(`frame_scene::blend::camera_jumped`).

The main menu opens on a floating screen like Pause
([vr-menu-panel.md](vr-menu-panel.md)). With `menu.panel` disabled, the
main menu's world uses both tracked eyes on the smoothed director camera,
with their translations, rotations and asymmetric headset lenses. The
record uses mode 1 with `FLAG_MAIN_MENU`. Both modes bypass the hand aim
rig, vehicle chase anchor and gameplay HUD.

A floating screen (mode 0) keeps the director's lens and centres the
stereo pair on the camera at the measured eye separation. The headset
projects the finished picture onto the panel.

With inset foveation, the
centre patch is a crop of that picture, including subtitles and fades.
This keeps a single copy of the UI across the inset boundary and replaces
stale insets on loading frames. The draw latches one mode for both eyes
and the stream record.

At frame start `head_look_glue` reads the full-screen movie wrapper
(`movies_glue::playing`). Intro, attract and credits movies take priority
over the scene behind them, even without a world view.

Scripted cutscenes
use the same cinema screen. Pause over a scripted shot uses the menu
screen until it closes. See [Coming back](vr-menu-panel.md#coming-back)
for the headset's handling of late answers, recentering and resume.

A cutscene is a theatre: the scripted camera, never the head, on the flat
screen, and nothing the head places is added to it.
`immersive::presentation` is the one rule for what a draw shows.

| Piece | Rule |
|---|---|
| Switch | `immersive::note_cinematic` reads retail's cinematic byte each tick through `Theatre::step`: in on the first reading, out only after the byte has been clear for `THEATRE_HOLD_S` (0.5 s), so a script that stops one cutscene and starts the next a tick later does not cut between the screen and the immersive picture. The held value is the one `cinematic()` answers, so the draw (`latch_for_draw`), the gather's eyes (`pose_eyes`) and the panel header (`menu_panel::screen_now`) cannot disagree |
| Draw | a flat draw (`drawn_cinematic`) is treated as the main-menu world is (`frame_graph::walk_eyes`): no HUD plane, reticle, markers, scope, pickup bracket or HUD layer in the eyes, so the retail letterbox, fades and subtitles draw as the game lays them out and nothing sits over the shot at a head-relative depth. The record is mode 0 with no HUD flag |
| Headset | the screen stands on the panel the game names; the last panel is kept `VIEW_PANEL_LINGER_MS` (400 ms, `view_panel_stands`) after the answers stop naming one, so flat frames still in flight when the cutscene ends stay on the screen rather than jumping to the headset's own screen place |

Tests: `immersive::tests` (the theatre's hold, the presentation rule, a noted byte held, the plane's disparity at 2 m, head-locked, the
canvas fit, reticle convergence at a hit distance and none at infinity,
the reticle shift, the scope zooms inside its ring only, the ring's
texels and box, the lens (18 degrees across) following the hand's ray in each
eye with the world dimmed to `scope.dim` outside it and eased in, the zoom
label per magnification and standing inside the lens, a scope per eye only while zoomed (and none unzoomed or in
a cinematic, centred on the reticle in both eyes), cinematic eyes on the
game camera with the IPD only, a marker at its world
direction per eye and holding it as the head turns, an edge marker or none
staying on the plane, no placement when floating); `ui_fit::hud_place_tests`
(only the HUD slot moves, a full-canvas fill has alpha 0, scope art is
confined to the lens and a small crosshair is left); `aim_hit::tests` (the ray from the aim and
reach, the zoom level byte, a degenerate aim casts nothing, a hit's fraction and a miss's
infinity); `render_bridge::native_hud::hud_overlay` (only navpoint and
waypoint quads are tracked).

### The HUD layer (Mac side)

A layered immersive frame draws the HUD's panels once, mono, into a
1280 x 960 target of their own (`native_render::hud_layer`, the canvas at
2x) instead of onto each eye's plane, and the stream carries that target
beside the eyes as lossless tiles. The headset shows it as a quad in VIEW
space ([The HUD layer in the app](#the-hud-layer-in-the-app)), so the
panels follow the head at display rate while the world picture reprojects.
The reticle and the tracked markers stay in the eyes
(`OverlayItem::reticle`, `::marker`), placed per eye as above.

| Piece | Rule |
|---|---|
| When | `immersive::layers_for(LayerFacts)`: layered unless a fade (any `ViewSlot::Fade` item), a UI screen (any `ViewSlot::Ui` item: the pause menu, a dialog, a movie, the pointer), a scope (`scopes` has a ring) or no game view draws. `walk_eyes` reads the overlay stages (`Stage::overlay`) and the scene's overlay list, sets `immersive::set_layered`, and clears the target (`hud_layer::clear`). In those frames the HUD draws into the eyes on its plane as without the layer, and the record's HUD flag is clear |
| Drawing | the overlay stage (`hud_overlay::OverlayPass::record`) draws the same list twice on the first eye's walk (`immersive::hud_layer_eye`): the eye's copy keeps the reticle and markers (`ui_fit::only_for(HudPass::Eye)`, the other HUD items given an empty clip), the layer's copy keeps the other HUD items at the canvas (`ui_fit::place_hud` with the identity fit, which also zeroes a full-canvas backdrop fill, then `HudPass::Layer`). The second eye's walk draws only its copy |
| Alpha | the overlay's blends write the colour as before and the alpha as coverage (`OverlayGpu::set_coverage_alpha`: `coverage_blend` makes the alpha channel source-over, and every item writes alpha), so the target holds colour premultiplied by alpha over a transparent clear. Only the layer's own target takes it: an offscreen pass of the list (the motion sensor's blips, filter and mask, `prepare_offscreens`) keeps the blends and colour masks the game gave it, because the alpha written there would be read back as coverage by the sensor's composite and cover its whole 64 x 64 window with a black box. The composite's alpha is the offscreen's, zero, so its light lands with alpha 0 (colour above alpha) and the compositor adds it, as the flat HUD's `ONE, INVSRCALPHA` pass does |
| Readback | `Renderer::read_eyes_async` reads the layer's target through a pipelined reader of its own, beside the eyes' read, and answers once with both (`Join`); the answer sees the rows as `immersive::take_answered_hud`. A failed HUD read answers with the eyes and no HUD (the record's flag is then clear) |
| Record | `render_record` version 3: the flags word at body offset 2, bit 0 `FLAG_HUD`, is set when the frame has the layer. The UUID's last byte is 3; the headset reads version 3 only |
| Tiles | `head_eyes::hud_tiles`: 64 x 64 tiles (20 x 15), diffed against the last HUD sent. The diff runs where the units are stamped (`head_eyes::stamp`), in the order the headset gets them, so a frame the encoder replaced never leaves a hole. A unit carries the changed tiles (an emptied tile as a transparent one); a key unit, a refresh unit (the eye wire's recovery) and the first unit after a frame with no layer carry every non-empty tile with the full flag set, so a client that joins or skips to a key is whole. A unit with nothing changed has no HUD SEI. Each tile is a QOI file (`head_eyes::qoi`) of the target's own pixels, colour premultiplied by alpha in sRGB-encoded bytes (the flat HUD's blend space), unchanged: a pixel with alpha 0 and colour is added light and survives |
| SEI | a second NAL of the unit, type 6, payload type 5, UUID `h2recomp-hud` 00 00 00 01, inserted ahead of the first slice and emulation-prevented. After the UUID: flags u8 (bit 0 full), reserved u8, tile count u16, then per tile x u16, y u16 (pixel origin in the canvas), length u32, the QOI file; little-endian. `quest/app/src/main/cpp/record.h` ("the HUD layer") is the reader |

Tests: `immersive::tests` (the layer rule, the layers outlast the walk, an
answer's HUD is taken once), `ui_fit::hud_place_tests` (an eye and the
layer split the HUD slot's items), `ui_gpu::tests` (the coverage blend),
`head_eyes::hud_tiles::tests` (only changed tiles, a key is whole, a frame
with no layer resets, premultiplied pixels (and added light) in a QOI file, the SEI round trip and
position, and the bytes the headset's own builder writes,
`the_headsets_fixture_is_this_encoder`), `head_eyes::qoi::tests`,
`head_eyes::tests` (units stamped with tiles in order), `render_record::tests`
(the flag, version 1 bodies still read).

## The eye stream

The pose server serves the presented frame as one Annex-B stream (HEVC for the headset, H.264 for the preview page):
`GET /eyes` on `H2_HEAD_POSE`
(`crates/extensions/game-vr/src/head_pose_server.rs`), the encoder and
ring in `crates/extensions/game-vr/src/head_eyes.rs`. The stream is the
stereo pair as the window composes it, whether or not `H2_HEAD_STEREO`
is on. With a headset pose held (`native_render::immersive::present()`)
the stream is the two eye targets side by side, left eye at x = 0 and
right at x = `eye_w`, each its target squeezed to the stream's eye; with
`stream.foveation: inset` (the default) each eye is a wide periphery and
the two centre insets ride in a column right of the eyes (about 4108x1916 at the default 20 degree margin;
"Inset foveation"); with `warp` the frame is the two eyes alone (about
2580x2760 an eye, from `stream.eye_cap`; "Foveated encoding"). The
window keeps showing what it shows. Without a pose it is the window's
frame.

The frame writer's readback is the tap
(`crates/extensions/game-vr/src/frame_writer.rs`): when a client is on
the stream, the sealed frame's `native_render::Readback` carries a
second asker for it beside a capture's and `H2_BOOT_GFX`'s, answered on
the render thread, which hands the frame to `head_eyes::frame`. The frame owner answers it from
`Renderer::read_eyes` (the eye targets blitted 1:1 into one offscreen
side-by-side texture and read back) while a pose is held, and from the
window like the other askers otherwise; a capture and `H2_BOOT_GFX`
always read the window. With no client the tap is one relaxed load
per sealed frame, and the stream starts when the client connects.

The preview is encoded by a sidecar `ffmpeg`, the movie transcode's own
precedent for a user-owned encoder (`crates/formats/movies`): raw RGBA
rows (halved on the way in) on its stdin and Annex-B back on its stdout,
libx264 ultrafast at 6 Mbps, high profile, a key frame every 30 and the
headers repeated ahead of each one, split into access units by their
delimiters. The immersive stream is encoded in process on macOS (see
"The immersive profile") and goes through the sidecar only as the
fallback. The module sits behind the `head-eyes` feature (on with
`gpu`); a build without it, or a machine with neither `ffmpeg` nor
VideoToolbox, or an encoder that failed, answers 501.

The immersive sidecar sends Annex-B HEVC through FFmpeg's packet tee.
A flushed frame-length row arrives before the corresponding bytes.
The reader publishes a picture after reading exactly that length, so a pause within a picture never exposes a partial chunk to the headset.

Encoded frames collect in a ring capped at 8 MiB that
drops its oldest entries first. A ring holding more than six units
(`head_eyes::BACKLOG`) jumps to its newest key unit, dropping the
frames before it, so a slow client reads the live edge instead of a
growing backlog (a ring with no key unit in it keeps all, since
dropping a delta frame breaks the picture until the next key).
`GET /eyes` writes one access unit per HTTP chunk, starting from the
pinned key unit, and reads the ring as it fills: the preview page's
stream, and `questsim`'s (`/eyes?profile=immersive`, the immersive
encode with its SEIs, at the default rate). The Quest app reads the eye
wire instead.

### The eye wire

`GET /eyes/wire` with `upgrade: h2-eye-wire/1` is answered `101 Switching
Protocols`, and the socket then carries `h2-eye-wire/1` messages both ways
(`crates/extensions/game-vr/src/eye_wire.rs`, the connection in
`head_pose_server/eye_wire_serve.rs`, pacing in `vr_tuning::pacing`, on the game's
clock by `head_pose_server/eye_feedback.rs`;
the app's side `ship/platform/quest/app/src/main/cpp/eye_wire.c`, `stream.c`,
`codec.c`). The framing names no transport: the HTTP upgrade only opens
the socket over `adb reverse`, and a LAN or USB-accessory transport starts
at the first message. The reasoning and the evidence are in
[the eye wire note](notes/2026-12-07-eye-wire-protocol.md).

Every message is an 8-byte header and a payload, little-endian:

| Offset | Field |
|---|---|
| 0 | kind u8 |
| 1 | flags u8 (0) |
| 2 | reserved u16 (0) |
| 4 | payload length u32 (at most 16 MiB) |

| Kind | Way | Payload |
|---|---|---|
| `HELLO` 0x01 | game to app | version u16 (1), codec u8 (1 HEVC), bit depth u8 (8), caps u32 (bit 0 LTR), session u64, the game's clock u64 ns, frame rate u32, reserved u32 |
| `FRAME` 0x02 | game to app | seq u64 (per connection), frame id u64, pose id u64, encoder epoch u32, flags u16 (bit 0 key, 1 refresh, 2 LTR, 3 HUD follows), slice count u16, unit bytes u32, record length u16, reserved u16, pose received / encoded / sent u64 ns (the game's clock), LTR token u64; then the render record's body (`render_record::encode_body`, its version in its first byte) |
| `HUD` 0x04 | game to app | seq u64, the HUD layer's tile payload (`record.h`'s layout); after its `FRAME`, before its slices |
| `SLICE` 0x03 | game to app | seq u64, index u16, reserved u16, offset u32, then that range of the Annex-B unit: whole NAL units packed to 64 KiB, a longer NAL cut at the limit |
| `PING` 0x05 | game to app | id u32, reserved u32, the game's clock u64 ns; every 250 ms |
| `HELLO` 0x81 | app to game | version u16, caps u16 (bit 0 Main10 decode, bit 1 partial frames), display Hz f32 (0 unknown), the app's clock u64 ns |
| `RECEIVED` 0x82 | app to game | seq u64, first byte and last byte off the socket u64 ns |
| `DONE` 0x83 | app to game | seq u64, outcome u8 (0 shown, 1 decoded and superseded, 2 no input buffer, 3 decoder error, 4 skipped awaiting a refresh), 7 reserved, queued / decoded / latched / display u64 ns (0 where it never got there) |
| `RECOVER` 0x84 | app to game | last good seq u64, want a key u8, 7 reserved |
| `PONG` 0x85 | app to game | id u32, reserved u32, the ping's time u64, received and answered u64 ns (the app's clock) |
| `STATS` 0x86 | app to game | shown a second f32, display Hz f32, shown u64, dropped u64 |

An unknown kind is skipped whole; a payload longer than its fields is read
up to them, so a later version can append. The app's clock is
`CLOCK_MONOTONIC`, the clock its `XrTime` runs on; the game's is
`eye_wire_serve::wire_now_ns`.

The app takes a decoder input buffer at `FRAME` and reads each `SLICE`
straight into it (`codec_frame_begin`, `codec_frame_at`), then queues it at
the last slice under a unique PTS mapped to the wire sequence (`codec_frame_end`): one copy
off the socket, no splitter. The first frame is a key one, which
configures the decoder. VideoToolbox makes one slice NAL a frame (it has
no HEVC slice setting), so the decoder gets the whole unit and
`BUFFER_FLAG_PARTIAL_FRAME` is not used.

| Concern | Rule |
|---|---|
| Window | at most two frames on the link without a `RECEIVED` (`pacing.window`) |
| Clock | NTP's offset and round trip from each `PING`/`PONG`, keeping the least round trip of the newest 16 (`eye_wire::ClockSync`); a `RECEIVED` time maps onto the game's clock with it (until the first pong, the receipt's arrival stands in) |
| Rate | The live session adjusts in place. A streak of 18 slow delta receipts (over 20.83 ms one way) or decoder reports (over 25 ms from input queue to decoder output) cuts the rate by 15%. The two streaks are independent. A calm second and 18 healthy receipts restore 5%, up to the configured rate. The floor is 20 Mbit/s (`vr_tuning::pacing::Pacer`; every number is the tuning's, `pacing`). |
| Stale on the game | a ring of three or more units waiting (`pacing.stale_frames`) is dropped whole and the encoder asked to recover; any unit after a gap that is neither a key nor a refresh is dropped, until one is (`eye_wire_serve::run`) |
| Stale in the app | A busy decoder gets another chance at each slice and up to 6 ms at the end. On failure the app sends `DONE` 2 and `RECOVER`. Only a key or refresh resumes decoding. A missing decoder requires a key. The GL thread shows the newest picture and reports superseded pictures as `DONE` 1. |
| Recovery | `head_eyes::request_recovery`: a refresh P frame from an acknowledged long-term reference (`ForceLTRRefresh`) where the session took `EnableLTR`, else a key (`ForceKeyFrame`), at most one key per 100 ms (`pacing.key_gap_ms`). A request inside that interval waits until it expires. The app repeats unanswered requests after 250 ms. Each decoded frame's LTR token goes back to the encoder (`head_eyes::ltr_decoded`, `AcknowledgedLTRTokens`) |
| Keys | the first frame of a connection or an epoch, a feed gap of 250 ms, and recoveries; no periodic key (`hevc_units::KEY_INTERVAL` 0) |
| End | no `RECEIVED` for two seconds, a newer client (the same one-viewer ticket as `/eyes`), the encoder giving up, or no key within `EYES_KEY_TIMEOUT` (5 s) while none is pending (`key_wait_over`); a stream with no unit for `EYES_SILENT` (3 s) gets a new session and key |

The game's `HELLO` names the stream's bit depth (8 or 10) and the app's
names whether it decodes Main10 ("Ten-bit stream"); the framing is the
same at either depth. A key frame is read whole before it is queued, so
`codec.c` reads its SPS profile and rebuilds the decoder on a change of
depth.

The Quest keeps the pose connection open between samples. It reads each
response through one buffer and carries button presses forward until the host
accepts the request. A stalled pose response reconnects the pose socket.
A quiet video connection can wait through loading.

### Latency

The shown picture's pose is old by the time it is displayed: the sum of
the stages below, then the app's `predictedDisplayTime - record.time_ns`
log line. Every stage that holds frames is one frame interval of the
game's rate (50 ms at 20 fps), so the design keeps none in a queue.

| Stage | Where | Frames held |
|---|---|---|
| Pose to the next draw | the renderer latches the pose at the start of each draw for the draw's mode (`native_render::immersive::latch_for_draw`), then latches again just before the eye passes are recorded (`immersive::relatch`): the newest sample of the same extent, encoded eye, projection generation and overscan replaces the first, and a wide shot's face keeps its own. The draw carries the pose it drew, so the render record and the timewarp read it. A post that lands mid-draw waits for the next | up to one draw, average half |
| Eyes first | the render thread queues the eye stream's compose, NV12 pass and read straight after the eye walk (`frame_owner::FrameOwner::read_eyes`), before the window's present; the mirror's drawable wait and blit come after, on the CPU and on the GPU queue | 0 |
| Zero copy (macOS) | when the in-process encoder's sink lends a pool buffer's IOSurface (`RowSink::surface`, an IOSurface-backed `'420v'` NV12 buffer, or `'x420'` P010 for the Main10 session), the NV12 pass writes rows at the copy pitch and the same submission copies them into the surface's two planes, wrapped as Metal textures (R8 and RG8 unorm for NV12, R16 and RG16 uint for P010: the copy moves the samples' bytes) (`gfx::surface::nv12_planes`, `Nv12Pass::convert_into`). The read is done when that submission is (`PipelinedReader::start_surface`): no staging copy, map or CPU row copy, and the same ring, tag order and stamps as a mapped read. A sink that lends none, a device that cannot wrap one (not Metal, no unified memory: off for that depth for the process, said once in the log) or `H2_VR_EYE_READBACK=1` takes the readback below (`native_render::zero_copy`) | 0 |
| Readback | `Renderer::read_eyes_async` queues the copy behind the draw and tags it with the draw's pose id. An NV12 read given a `RowSink` (the in-process encoder's pool buffer, [the in-process encoder](#the-in-process-encoder)) has the worker write the mapped rows into it with no `Vec`; otherwise the worker copies them unpadded into one. A `gfx-readback` worker (`gfx::readback::PipelinedReader`, 3 staging buffers, bookkeeping in `gfx::inflight::Ring`) watches every read in flight: a read whose mapping is ready is handed over without waiting for an older one, and a read with an older pose id than one already handed over is answered with an error (dropped as stale). A pose id below the newest seen starts a new run of ids (a reconnected headset, `vr.replay`, `vr.pose.set`), so the order restarts there and the reads still in flight from the old run go untagged. Answers run on a `gfx-readback-answer` thread, so the pack and encoder hand-off never delay the next mapping. When all staging buffers are busy, the renderer drops the read before composing the eyes or converting to NV12 | 0 (the render thread does not stall) |
| Thread priority | the render thread, the `gfx-readback` worker and its answer thread, `head-eyes-encode`, `head-eyes-read` and the `head-pose-serve` threads that write the stream run at `QOS_CLASS_USER_INTERACTIVE` (`background::raise_current`); none is lowered | 0 |
| Encoder inbox | One raw frame waits for the encoder. While an immersive unit waits for the socket, a newer raw frame replaces that slot and takes over recovery requests and feed gaps. Encoded deltas keep their reference chain. | 1 replaceable |
| In-process encoder | The encoder thread calls `VTCompressionSessionCompleteFrames` immediately after each submission. Moving the flush to another thread can stall output. | 1 encoding |
| ffmpeg and VideoToolbox | `-flags +low_delay` and `-max_ref_frames 1`; without low delay the sidecar holds about 4 frames between stdin and stdout | 0 (4 without the flag) |
| Unit end | the immersive FFmpeg sidecar sends each encoded packet's length on a control pipe, then the Annex-B bytes on stdout. The reader sends the picture as soon as all of its bytes arrive (`head_eyes::packet_pipe`) | 0 |
| Ring and socket | `TCP_NODELAY` on the served sockets; at most two frames on the link without a receipt; three units waiting are dropped and the encoder recovers ("The eye wire") | 0 |
| App reader | each slice is read straight into the decoder's input buffer, which is queued at the frame's last slice (`stream.c`, `codec.c`) | 0 |
| MediaCodec | `low-latency`, realtime priority, the Qualcomm low-latency and decode-order keys; an SPS with `max_dec_frame_buffering` 1 | 0 to 1 |
| Output to texture | only the newest decoded buffer is rendered per `updateTexImage`; older ones are released unrendered (`codec.c`) | 0 |
| Pose post | the app posts the newest sample with `TCP_NODELAY` and one write for head and body (`stream.c`) | 0 |

The game measures the first half itself. While a client is on the
stream it logs once a second, from the pose-received instant of each
frame's pose:

```
head eyes: latency, pose received to (ms, median/p95 over N frames): drawn A/B submitted A/B gpu_done A/B mapped A/B fed A/B encoder_in A/B encoded A/B sent A/B; frame F (pose P): d/s/g/m/f/i/e/s; zero-copy Z of N frames; encoder slot replaced R frames, ring skipped S units, eye frames skipped E
```

`drawn` is the renderer's late latch of the frame's pose (the pose is found
by id, so the render record carries the pose the picture was drawn from,
not a newer one that arrived during the readback), `submitted` the eye
passes and the stream's compose and NV12 pass all submitted
(`immersive::note_eyes_submitted`), `gpu_done` the GPU finishing them
(`Queue::on_submitted_work_done`, tagged with the pose id by
`gfx::readback::PipelinedReader::set_observer`, seen on the readback
worker's poll, so up to its 1 ms wait late), `mapped` the staging buffer's
map callback (the same instant on the zero-copy route), `fed` the read's
hand-over (the answer thread's turn), `encoder_in` the encoder thread's
submit, `encoded` the unit leaving the encoder, `sent` its chunk on the
socket (`head_eyes::latency`). `drawn` to `submitted` is the render thread
recording the eyes, `submitted` to `gpu_done` the GPU finishing them,
`gpu_done` to `mapped` the driver's map, `mapped` to `fed` the row copy and
the hand-off, `fed` to `encoder_in` the inbox. A stage is clamped to no
earlier than the one before it, and a frame without a stamp (a ring-full or
untagged read) leaves that column null. `vr.stream.status` `timing` has the
same stages as `draw`, `record`, `gpu`, `readback`, `copy`, `encode_queue`,
`encode_work` and `send`, with `zero_copy_frames`. The numbers behind the
sidecar options are in
[the latency note](notes/2026-12-03-eye-stream-latency.md); the expected
savings of the late latch, eyes first, zero copy and the thread priorities
are in [the pipeline note](notes/2026-12-07-eye-pipeline-latency.md).

The decoder output thread waits in MediaCodec and releases the newest
ready picture to SurfaceTexture without waiting for an XR frame. It can
hand off two pictures before the next latch. If XR pauses, it waits for
space and discards superseded decoder outputs when rendering resumes.
Only the GL thread updates the texture and matches the pose by timestamp.

The app measures its half the same way. Once a second `codec.c` logs
`codec: 1 s rx R fed F dropped D | out O skipped K shown N | recv->queued,
queued->out (max), out->shown, recv->shown (max) ms | unit age at recv`:
the unit complete off the socket, queued into MediaCodec, its picture
dequeued by the decoder output thread, and latched by the GL thread, with the
pose's age when its unit arrived (against its `XrTime` on
`CLOCK_MONOTONIC`). `xr.c`'s `pose age` line adds the wait for display.
The [Quest texture counters](../../../ship/platform/quest/README.md) report
the fresh-picture rate and gaps between texture updates.
The host's completed windows are also available through the read-only
`vr.stream.metrics` Agent API; its bounded history exposes only host stages
through socket-write completion and does not measure Quest decode or XR
presentation ([Agent API](../agent/agent-api-input.md)).
`stream.c` logs why each eye wire connection ended and how long it
lived (`wire: connection closed`); the game logs `head pose: eye wire ended: <reason>`
(`head pose: /eyes ended` for `/eyes`). A silent
stream is waited out (up to 45 s, `SILENCE_MAX_MS`) rather than treated as closed.

### Performance profile

`vr.stream.status` carries a `perf` block beside `timing`: what the encoder,
the wire, the frame cadence and the process did over the last completed
once-a-second window. Types `VrStreamPerf` and its parts in
`crates/extensions/agent-proto-vr/src/perf.rs` (every field `#[serde(default)]`,
a figure nobody can measure is `null`, never zero); the producer is
`crates/extensions/game-vr/src/stream_perf.rs`, closed once a second by
`head_eyes::latency::line` and read at each status call.

| Group | Fields | Source |
|---|---|---|
| `encoding` | `codec`, `eye_width`/`eye_height` (half the encoded picture's width), `target_mbps` (immersive; the rate the pose server's window set), `actual_mbps`, `bytes_per_frame_p50`/`p95`, `keyframes` (window) and `keyframes_total`, `encoder_queue_depth` (render records waiting for their unit) | `head_eyes::sent` per unit, `head_eyes::target_mbps` |
| `wire` | `protocol` (`h2-eye-wire/1`), `clock_offset_ms`, `clock_rtt_ms`, `one_way_ms`, `app_queue_ms`, `decode_ms`, `display_ms`, `pose_to_photon_ms` (p50/p95 over the last second), `in_flight`, `window`, `rate_mbps`, `ltr`, and totals `recoveries`, `keys_asked`, `dropped_mac`, `dropped_headset`, `superseded` | `eye_wire_serve::run` from `RECEIVED`, `DONE` and `PONG`, `stream_perf::wire` |
| `transport` | `sent_bytes_per_s`, `route` (`usb`: the client is on loopback, as `adb reverse` arrives; `lan`: any other peer), `send_backlog_bytes` (the ring), `send_stalls` (writes of 50 ms or more, window and total), `ack_rtt_ms` p50/p95 (a frame's write to its `RECEIVED` arriving), `pose_to_photon_ms`, `client_decode_ms`, `client_display_ms`, `client_fps`, `client_display_hz`, `client_displayed`, `client_dropped` | `eye_wire_serve::run`, `stream_perf::acked`, the app's `STATS` |
| `frames` | `game_fps` (frames the readback fed the stream), `stream_fps` (units on the socket), `headset_fps` (receipts a second, or the headset's own `fps`), `display_hz`, `dropped_per_s` (encoder inbox replaced plus ring drops), `skipped_per_s` (ring skips plus eye frames skipped), `repeated_per_s`, and the interval between units on the socket: `interval_mean_ms`, `interval_stddev_ms`, `interval_p50_ms`, `interval_p99_ms`, `interval_p99_minus_p50_ms` | `IntervalStats` |
| `process` | `cpu_percent`, `guest_`/`render_`/`encoder_`/`sender_cpu_percent` (threads named `guest`, `render`, `head-eyes-*`/`*encode*`, `head-pose-serve`; `thread_role`), `hot_threads` (the eight busiest), `resident_bytes`, `gpu_ms` (the `gpu` stage's median, not the GPU's busy time) | Mach `thread_info`/`task_info` (`stream_perf/process.rs`), macOS only |

CPU figures are the use since the previous status call, so the first call has
none, and a status polled at 2 Hz reads half-second averages.
`wire.pose_to_photon_ms` measures pose time to predicted display on the headset clock.
`transport.pose_to_photon_ms` estimates that interval from the `total` median plus the headset's reported decode and
display times, absent until the app reports them.

The app's `STATS` (once a second) fills `client_fps`, `client_displayed`
and `client_dropped`; its `DONE` times fill `client_decode_ms` and
`client_display_ms`. `display_hz` comes from OpenXR's predicted display
period, independent of fresh pictures shown. `repeated_per_s` stays
`null` without a count of repeated frames. Studio's VR page shows these
([game-view.md](../../apps/studio/game-view.md#enable-vr)).

### One frame at a time

`vr.stream.frames {since?, limit?}` answers each eye frame by itself
(`game_vr::stream_frames`, rows `VrFrameRow` in
`crates/extensions/agent-proto-vr/src/frames.rs`). A window's median hides the
one frame in twenty that was late; a row says where that frame was.

| Part | Rule |
|---|---|
| Begun | when the readback hands the frame over (`latency::fed`), with the stamps it has: `drawn`, `submitted`, `gpu_done`, `mapped`, `fed`. A frame drawn from no pose, or an old one, has no row, as in the latency line |
| Filled in | `encoder_in`, `encoded`, `sent` by the encoder and the sender; `received`, `queued`, `decoded`, `displayed` and `pose_to_photon_ms` from the headset's `RECEIVED` and `DONE`, on the game's clock (`ClockSync`, out by half of `clock_rtt_ms` at most) |
| Ended | `shown`, `superseded`, `busy`, `refused`, `skipped` by the headset; `replaced` in the encoder's inbox; `too_old` or `orphaned` by the sender |
| Answered | in order, once its end is known; one nobody reports on, a second after its last stamp, with `end` null |
| Kept | 2048 rows. `next` is the `since` of the next call, `missed` the rows a slow reader lost |

`agent_proto_vr::judged` reads rows and a refresh rate and says which pictures
came late and why, for Studio's VR page and any other reader:

1. a frame between the two pictures that was let go is the reason;
2. else the gap is followed back from the panel, stamp by stamp, to the hop
   where most of it opened;
3. else the gap is there before the first stamp, so the game began no frame.

A client that reports nothing (`/eyes`) is judged at the socket, and the answer
says so (`at`). A frame the renderer skipped at its cap of two eye frames has no
row: it was never read back. `eye_frames_skipped` counts those.

### Measuring without a headset

`vr.stream.measure {seconds?, refresh_hz?, link_ms?, link_mbps?, decode_ms?,
turn_deg?, still?, eye?, stop?}` runs the whole stream into a stand-in for the headset
(`game_vr::stand_in`, params in `crates/extensions/agent-proto-vr/src/measure.rs`).
The stand-in posts a head that turns `turn_deg` to each side every four seconds,
takes `/eyes/wire` over the loopback in the app's own messages, and reports on
each frame. With `still` it posts no head, so a recording (`vr.replay`) moves
it, the same for each run. It opens the headset service when none is open and
closes it after.
It refuses while anything takes the stream.

| What | How true it is |
|---|---|
| Game and encoder, up to `sent` | measured: the same threads, sizes and pacing a headset gets |
| Link, decoder, panel | pretended: `link_ms` for every frame, its bytes at `link_mbps`, `decode_ms`, and the next refresh at `refresh_hz`. All are 0 unless given, so a plain run is the best any headset could see |
| Rate steps | the pacer's own, answering the pretended times |
| Eye size | `eye`, a Quest 3's 1680 x 1760 unless given; `vr.pose.set` asks for a smaller one |

`vr.stream.frames` says `stand_in` while it runs. A pacing value set with
`vr.tuning.set` holds from the next frame, so two runs compare two settings.

### Eye frames in flight

The GPU holds at most two eye frames at once (`native_render::eye_flight::CAP`).
The render thread records an eye frame much faster than a big stereo draw
finishes, and each queued frame holds its upload arena and command buffers.

| Step | Where |
|---|---|
| take a place before the eye walk | `Renderer::draw`, `InFlight::try_begin` |
| give it back when the GPU finishes the walk | `Queue::on_submitted_work_done` drops the `Ticket` |
| both places taken: skip the eye walk, present the last eyes again | `Renderer::draw`, `eye_flight::note_skipped` |
| the skipped frame's eye read answers an error; the stream drops it | `FrameOwner::swap` |

The render thread never waits on the GPU, and it does not poll the
device for the tickets: every `Queue::submit` polls and runs the
callbacks that are due (wgpu-core `Queue::submit`), so a finished walk's
ticket is back by the render thread's next submit. A poll outside
`gfx::turn` would also take the device's snatch lock between the
window's presents ([graphics.md](../../platform/gfx/graphics.md#the-devices-turn)).
`eye_frames_skipped` in `vr.stream.status` timing and `vr.stream.metrics`
counts the skipped draws in the window. The `head eyes: latency` line ends
with `eye flight held mean/max ms`: how long tickets were out, from the
draw to the GPU finishing its walk. A steady skip count with held times
near the GPU stage means the GPU is behind the draw rate: lower VR
Resolution. Held times far past it mean something else holds the GPU or
the device's locks (a thread waiting inside `device.poll`, another
process's GPU work).

The latency stages measure frames drawn from a live pose. A frame that
redraws a pose older than `latency::STALE_POSE` (500 ms: the headset is
off or the app paused) is not measured, so the draw stage does not climb
while no poses arrive; with no frames measured the panel's timing ages
(`window_age_ms`) and the rates fall to zero.

## Immersive pose

The Quest app also posts the full tracked pose, for the immersive
camera. It is a view input only: the pose never goes through
`head_look` or `overtake`, so the player's facing, aim and the sim are
the same with tracking on or off
(`head_look_glue::tests::immersive_tracking_leaves_the_player_facing_alone`).

After `xrWaitFrame` the app locates the VIEW space and both eyes in
LOCAL at `predictedDisplayTime` and posts, newest sample only, on one
persistent connection (`ship/platform/quest/app/src/main/cpp/xr.c`, `stream.c`):

```json
{"mode":"immersive",
 "head":{"q":[x,y,z,w],"p":[x,y,z]},
 "eyes":[{"q":[..],"p":[..],"fov":[l,r,u,d]}, {..}],
 "extent":[w,h], "time":<XrTime ns>, "id":<n>, "epoch":<n>,
 "shown":<frame id>,
 "origin":{"yaw":<rad>,"p":[x,y,z]},
 "hands":[{"grip":{"q":[..],"p":[..]}, "aim":{"q":[..],"p":[..]},
           "v":[x,y,z], "w":[x,y,z], "ok":3}, {..}],
 "cursor":<panel generation or 0>, "press_id":<original press pose id or 0>,
 "pointers":[{"pos":[u,v],"down":false,"pressed":false},
             {"pos":null,"down":false,"pressed":false}],
 "pad":{"b":<bits>, "edge":<bits>, "lx":f,"ly":f,"rx":f,"ry":f,
        "lt":f,"rt":f,"lg":f,"rg":f,"touch":<bits>}}
```

Metres, quaternions x y z w, fov angles in radians (left and down
negative). `extent` is the headset's per-eye swapchain size, the size
the eye targets should be rendered at. Menu held 0.7 s recentres: the app captures the head's
position and heading as `origin` and bumps `epoch` (the stick clicks are
the game's crouch and zoom). `hands[0]` is the left hand, `hands[1]` the right. Each pose is an
OpenXR grip and aim action space located in LOCAL at
`predictedDisplayTime`, with `v` (m/s) and `w` (rad/s) the aim space's
velocity. `ok` is 3 when position and orientation are valid and the grip
is tracked too; a lost hand posts `ok` 0 with identity rotations and
zero positions and velocities. The pad's sticks are -1..1 (up positive),
triggers and grips 0..1. `pad.b` holds the buttons now and `pad.edge`
the presses since the last sample that reached the game (the app ORs a
replaced or failed sample's presses into the next), so a tap cannot
vanish in the newest-sample-only slot (`pose.c`, `pose_slot_put`).

The Quest app's pose post also carries `shown`, the `frame_id` of the picture
on display; the host does not read it (nothing turns the rig from the head, so
nothing needs the rig yaw a picture was drawn under).

The Quest app suggests bindings for Oculus Touch and enables the Touch Plus
and Touch Pro profiles when the runtime advertises their OpenXR 1.0 instance
extensions. Each profile binds the same sticks, buttons and hand poses.

| Bit | Value | Control | Halo 2 action (Xbox, Default layout) |
|---|---|---|---|
| 0 | 1 | right A | jump (A) |
| 1 | 2 | right B | reload, use, pick up (X) |
| 2 | 4 | left X | flashlight (White) |
| 3 | 8 | left Y | change grenade type (Black) |
| 4 | 16 | left grip | none on its own: its `lg` is grenade / left weapon (left trigger) unless the squeeze is a grab; the Back chord and hand grabs read the bit |
| 5 | 32 | right grip | none on its own: its `rg` is fire (right trigger) unless the squeeze is a grab; hand grabs and Grunt carry read the bit |
| 6 | 64 | Menu tap | Start |
| 7 | 128 | left grip + Menu | Back |
| 8 | 256 | left stick click | crouch (left click) |
| 9 | 512 | right stick click | zoom (right click) |
| 10 | 1024 | left index trigger | switch weapons, hold to pick up (Y) |
| 11 | 2048 | right index trigger | melee (B) |

The wire names controls, not actions; `headset::BINDINGS` (`crates/platform/input-hands/src/headset.rs`)
is the one map from controls to actions, and the
[control mapping](../../platform/input/input.md#headset-controllers-cratesplatforminput-hands-headsetrs-handsrs) lists it.

`lt`, `rt`, `lg` and `rg` carry the index triggers and grips as 0..1; the
game reads `rg` as fire and `lg` as the left trigger, and the index
triggers through their bits. Grips and index triggers press at 0.6 and
release at 0.4 (`pad_hysteresis`). Start is sent when Menu is released
after a tap: one sample with the bit set and in `edge`. Held 0.7 s,
Menu recentres and sends no Start. Left grip then Menu is Back for as
long as Menu is held, with the left grip's bit silent until the
grip is released; Menu pressed first is a plain Menu. The app
(`ship/platform/quest/app/src/main/cpp/pose.c`, `xr.c`) reads the
controllers each frame after `xrSyncActions`; with no focus the sample
is not sent and the Mac sees silence.

On a menu panel the Quest draws and posts the same dominant-hand hit.
The Mac accepts the point and trigger edge for the active panel generation
on an admitted pose. Clients that omit `cursor` use the Mac's hand ray.
B goes back. Leaving the panel or disconnecting clears the ray.
See [VR menu panel](vr-menu-panel.md#from-aim-to-selection) for filtering,
press positions and the `x-h2-cursor` answer.

The answer to each post may carry `x-h2-rumble: <left u16>,<right u16>`;
the app applies it to the controllers' motors every frame it lasts
(amplitude over 65535) and stops them when the header is absent
(`stream_rumble`, `apply_rumble`).

`head_pose_server::parse_immersive` refuses non-finite
numbers, zero quaternions and inverted fovs with a 400.

`head_pose_server::latch` keeps the newest sample: a lower epoch (from
before a recentre) is dropped, within an epoch only a higher `id` lands,
a higher epoch always lands. `{stop: true}` clears it.
`head_pose_server::immersive_pose() -> Option<ImmersivePose>` is the
read for the stereo cameras; units stay metres (the renderer applies
the inverse of `origin` and the metres-to-game-units scale).
### Hands and pad

The same post carries both controllers and the Touch buttons, one sample, one
clock with the head (`hand-aim-design.md` section 5):

```json
 "hands":[{"grip":{"q":[..],"p":[..]}, "aim":{"q":[..],"p":[..]}, "v":[x,y,z], "w":[x,y,z], "ok":3}, {..}],
 "pad":{"b":<bits>, "edge":<bits>, "lx":f,"ly":f,"rx":f,"ry":f,"lt":f,"rt":f,"lg":f,"rg":f,"touch":<bits>}
```

Both are optional (an older headset posts neither). `hands[0]` is the left
hand; poses are LOCAL at `predictedDisplayTime`; `v` is m/s and `w` rad/s in
LOCAL; `ok` bit 0 is position valid, bit 1 orientation valid. A hand with a
zero quaternion or any non-finite number (a controller asleep or out of
tracking) is taken as untracked (`ok` 0, identity pose), so the head and pad
still land (`parse_immersive`). A non-finite head, eye or pad number is a
400. The app reads each answer's status and `content-length` body, logs a
refusal, and reconnects when an answer never comes (`pose_loop`), so one
dead connection cannot freeze the head.

| Server step | Code |
|---|---|
| Latch | with the head's: a sample the latch drops (older id, earlier epoch) stores no hands and no pad state |
| Recentre | `head_pose_server::recentred_hands`: the head's `unorigin` on grip and aim, the yaw also on `v` and `w` |
| Store (drawing) | `input_hands::hands::set_at`; `input_hands::hands::current()` as posted, `at(instant)` carried on by `p + v dt` and `exp(w dt/2) * q` for at most 50 ms; silent for `HELD_FOR` (1 s) reads `None`. The gun's per-draw placement and `vr.hands` read it; nothing in the sim does |
| Admit (sim) | `input_hands::hand_admit::submit(0, Sample)`: head, hands, grips and right stick as one sample keyed `(epoch, id)`, read only by the tick ([Admitted inputs](#admitted-inputs)) |
| Pad | `input_hands::headset::Headset::push`; the backend `HeadsetPads` is the game's port 0 pad |
| Answer | the 204 (200 when sending cursor pictures) carries `x-h2-rumble: <left u16>,<right u16>`, the motors the game last set, on every immersive answer, and, while a menu is up or a cutscene plays, `x-h2-panel` with `x-h2-cursor` for an interactive menu ([vr-menu-panel.md](vr-menu-panel.md)) |

`pad.b` and `pad.edge` use one mask per Touch control (`input_hands::headset::bit`, matching `pose.h` on the headset); the masks and what each control does are the table under [the pad](#hands-and-pad) above and `headset::BINDINGS`.

Sticks are -1 to 1 with +y up; `lt`, `rt`, `lg`, `rg` are the index triggers and grips, 0 to 1 (the game reads `rg` as fire and `lg` as its left trigger, analog 0 to 255). A lost hand posts `ok` 0 with identity rotations and zeros; `v` and `w` are the aim space's. The headset reads `x-h2-rumble` as two u16s and takes an answer without it as 0,0.
The poster keeps the newest sample only, so a tap can vanish: `edge` is the OR
of presses since the last sample actually sent, and the Mac holds an edge
press on until the game has read the pad once (`state_read`). A stale
sample's `edge` is still kept even when its state is dropped. Silent for a
second, the pad reads neutral. Read and inject through `vr.hands` and
`vr.hands.set` ([agent-api-input.md](../agent/agent-api-input.md)). What the
hands and sticks do to the aim is [Hand aim](#hand-aim).

With no headset, `vr.pose.set` posts a whole sample (head, eyes, hands, pad),
`vr.capture` writes the eye targets as PNGs, and `vr.rig` reads the gates, the
hand and aim rays, the aim point and its source, the gun's transform and the eye
cameras ([agent-api-input.md](../agent/agent-api-input.md#vrposeset-vrcapture-and-vrrig-the-rig-without-a-headset)).

### Hand aim

On foot, with the right controller posted and a headset pose held, the right
hand's aim ray sets the game's look (`hand_aim_glue.rs`; the arithmetic is
`input_hands::hand_aim`). The shot goes where the held gun is seen to point
([Aiming from the gun](#aiming-from-the-gun)). The feature is `hand-aim`, on by default; it acts only while
hands are posted.

```
tick row (after touch_glue and the head-look overtake):
  H = gun's ray in the world: camera + rig * muzzle_p / 3.048, along rig * gun_forward
  P = first hit of H (aim_hit::cast: the firing ray's planner and flags), or the ray's end
  d = normalise(P - eye)         eye = the unit's eye, the shot's own origin
  write E yaw = atan2(d.y, d.x), E pitch = asin(d.z), clamped to E+0x80/+0x84 (touch_glue::face)
```

| Topic | Rule |
|---|---|
| Convergence | a hit of the hand ray is the aim point exactly, so the shot from the eye passes through the point the hand points at at any range (a wall at 1, 10 or 100 m: within 1 cm per metre of range; `hand_aim::tests::the_shot_from_the_camera_hits_where_the_hand_ray_hits_at_any_range`), and a steady wall is never lagged. A hit that jumps by more than `jump_ratio` (2) either way between ticks eases in 1/d over `jump_tau` (30 ms), one or two frames; a miss (sky, beyond reach) is low-passed in 1/d (`converge_tau`, 80 ms) and converges at the shot's reach. The distance is floored at 0.2 world units (`min_distance`, 0.6 m) so a gun poked at a wall does not cross the eyes |
| Hand filter | `hand_aim::DirFilter`, a One Euro filter on the aim direction, one cutoff for all three components: 2 Hz at rest (`min_cutoff`; 40 percent of it while zoomed, [Zoomed aim](#zoomed-aim)) rising by `beta` (3) Hz for each radian a second the hand turns, from the larger of this tick's angular speed and its smoothing (`d_cutoff`, 1 Hz), so a turn that starts is not lagged and a tremor is smoothed. Each tick moves the output the fraction `1 - exp(-2 pi cutoff dt)` toward the hand: the exact step of a first-order low-pass, so the output never passes the hand (no overshoot, no spring back), nothing moves the aim but the hand, and the same motion at another tick rate gives the same curve. Tests: `hand_aim.rs` `the_filter_follows_a_step_without_overshoot`, `a_steady_turn_is_not_lagged_and_stops_on_the_hand`, `the_filter_does_not_depend_on_the_tick_rate` |
| Rig heading | the heading the eyes face. Seeded from the game's yaw when hand aim turns on; the right stick turns it (the head never does); a change of the game's yaw that hand aim did not write and that is larger than `hand_aim.absorb_eps` (20 degrees: a teleport, a respawn, a scripted turn) turns it by the same amount (`HandAim::step`); smaller ones (aim assist's pull, turn limits) are overwritten by the next write and never turn the view |
| Body facing | the sim does not clamp the control's yaw, but the unit's aim is: retail's aim clamp (`cba50`, `unit_update::clamp`, limits record flag bit 5) turns the aim into the body's frame and limits its yaw, and the facing update (`e01d0`) turns the body toward the control's facing at its own rate. A head or hand 90 degrees or more from the rig would show as a lagging body or a clamped shot. After writing the facing, the row sets the unit body's forward to that yaw at once (`hand_aim_glue::face_body`, level, perpendicular to the body's up), so the aim stays inside the body's frame and the arms and the third-person model face the shot. Test: `the_yaw_and_body_follow_a_head_at_any_offset_from_the_rig` (0, 90, 170 and -170 degrees) |
| Eyes | `immersive::base_camera` takes the retail camera's position at the rig heading, level (with no rig, at the retail camera's own heading, still level: the unit's aim pitch never reaches the base); the head supplies pitch and roll, so an eye's world pitch is the head's and nothing else, and `immersive::eye_camera` holds it to ±89° (`EYE_PITCH_LIMIT`) so the view never flips. Tests: `head_pitch_over_a_pitched_unit_never_passes_vertical`, `a_composed_pitch_is_held_to_89_degrees`. The retail camera is then the gun's line, so the reticle, markers and scope are seen along it (`immersive::sight_camera`) |
| Right stick | turns the rig at a rate, x only (`hand_aim::StickTurn`); the game reads a centred right stick (`headset::adjusted`). Dead zone 0.15, the rest rescaled; 2.1 rad/s (120 degrees a second) at full deflection; stick right turns right. The rate is the deflection now: no momentum, no spring-back. While the deflection falls (a pull back toward centre) the rate is cut at once by the deflection over the deflection where the fall began; held steady, or pushed out again, it is the stick's own rate. A push the other way turns nothing until `hand_aim.turn_grace` (125 ms) has passed since the stick last pushed the first way, whether it crossed past centre or rested at it first, so a release flick never turns back; a push the same way again is never held. Time is the tick's `dt` (the game tick, never the host frame), so the same stick path turns the same angle at any tick rate, within a tick. Tests: `hand_aim.rs` `a_steady_push_*`, `a_falling_deflection_*`, `past_centre_*`, `a_release_flick_*`, `the_stick_turn_does_not_depend_on_the_tick_rate`. The stick drives yaw only; pitch is the hand's |
| Left stick | walks where the head looks: rotated by (walk heading minus aim heading) before the game reads it. The walk heading trails the head with a 5 degree dead band (`hand_aim.walk_deadband_deg`, `walk_heading`), so small head motions never swing it. The body does not turn after the hand. `hand_aim.walk_by: hand` leaves the stick along the hand that aims |
| Head | never turns the rig: the view moves only by the player's own head and the right stick (`StickTurn`), so the world does not rotate under a player who looks to the side and holds. The head sets the move direction instead: the left stick is rotated by the walk heading minus the aim heading (`Output::rotate`, the row above), so the player walks where the head points while the rig stays fixed. Tests: `hand_aim.rs` `a_head_held_ninety_left_never_turns_the_rig_and_the_walk_follows_it`, `the_output_rotation_is_head_minus_aim` |
| Off | no hands or an unusable right hand, no headset pose, a vehicle seat, a chase camera, a cinematic, or look locked: the rig and the pad adjustment are released and today's behaviour returns; turning on again reseeds |
| Gun | drawn at the right hand ([The gun at the hand](#the-gun-at-the-hand)); the arms are rigid with it |
| Determinism | the game's input is the pad (centred right stick) and the yaw/pitch write, both ahead of the action, from the admitted inputs ([Admitted inputs](#admitted-inputs)); the hand ray's cast is read-only (its own `CollisionWorld`); with no hands posted nothing is written. A snapshot is refused while hand aim is live (the admission state is outside the pad record) |

Not built here (a later stage of the design): a VR aim-assist level.

#### Aiming from the gun

The trigger controller steers the weapon. A free off hand can steady a gun
that has a support palm. Both hands follow the weapon's posed grip. The
convergence ray starts at the physical muzzle.

| Topic | Rule |
|---|---|
| Muzzle | `input_hands::gun_aim::Gun::from_grip` turns the weapon's `barrel.tip` (relative to `grip.p`, in the barrel's axis and roll) into metres in the controller's frame. The tick reads the held weapon's tag name (`hand_aim_glue::held_gun`) and its stock grip (`hand_pose::stock_or_typical`), and the ray starts at `grip.p + R * muzzle` (`gun_aim::muzzle`) with the fist's orientation `R`. A weapon with no muzzle point (the unmeasured ones, [Editing the grip live](#editing-the-grip-live)) keeps the controller's aim pose as the origin. A live `vr.grip.set` moves the drawn fist, not this offset |
| Two hands | A free, tracked left grip within `hand_aim.fore_grip_in_m` (8 cm) of the authored palm gives full right-to-left aim. Its influence eases to zero at `fore_grip_out_m` (16 cm). Acquisition tests the trigger controller's frame and the held frame. The BR, carbine, shotgun, sniper, beam rifle, brute shot and sentinel beam settle over 45 ms. A weapon in the left slot or a hand claimed by a world interaction prevents support. |
| Shoulder | The rocket launcher and fuel rod have a stock contact. It sits at the right `arm_ik.shoulder_in_head` offset in the head's level yaw frame. The orientation sets the trigger palm and muzzle about that pivot. Their supported orientation has a 120 ms time constant. |
| Draw | The tick filters the supported orientation once. Both eyes use it with the latest grip and head position. A free trigger hand takes its latest controller orientation. The draw applies its head-relative rotation limits before placing a shoulder contact. |
| Reticle and assist | unchanged: the assist boost stays on in VR, and the reticle is the cast of the shot the facing makes (`aim_hit::point`), so it stands at the assisted hit point |
| Determinism | `gun_aim::HeldAim` steps from admitted poses and elapsed game ticks. Losing support or changing grips clears its orientation history. The render path only reads it. |

Tests: `gun_aim.rs` `the_barrel_ray_starts_at_the_muzzle_and_runs_beside_the_controllers`,
`the_barrel_axis_and_roll_turn_the_muzzle_offset`,
`a_hand_on_the_barrel_aims_along_the_line_between_the_hands`,
`the_line_is_not_used_without_a_long_gun_a_free_hand_or_a_hand_on_the_barrel`,
`the_hand_leaving_the_barrel_eases_the_aim_back_a_little_at_a_time`;
`hand_aim_glue.rs` `the_shot_starts_at_the_muzzle_and_runs_along_the_two_hand_line`.

Why the reticle, the bullet and the gun agree. The bullet leaves the unit's
eye along the facing hand aim writes, bent by the assist; the reticle is the
cast of that same shot (`aim_hit::point`), seen from each eye; the gun is
drawn at the hand whose ray chose the facing. The hand ray and the eye ray
meet at the hit point `P` (the convergence above), so the muzzle, the reticle
and the bullet's landing are the one point `P` unless the assist bends the
shot, and then the reticle shows the bend.

### Admitted inputs

The tick reads no renderer state and no clock. Hand aim's facing, shot and
gestures are a function of the inputs admitted for the tick and the sim's
own state (`input_hands::hand_admit`, `hand_aim_glue::tick`):

| Input | Source |
|---|---|
| Head, hands, grips, right stick | `hand_admit::Sample`s posted by the pose server (`apply_immersive`, one per latched post) and `vr.hands.set` (`submit_next`, after everything posted); `Admission::step(tick, drain(0))` per seat |
| Order | samples sort by `(epoch, id)`; a key at or below the newest admitted (a duplicate, or a late arrival) is dropped; the rest are admitted in key order. Silent for `HELD_TICKS` (30 ticks) the producer has gone: the held head and hands read `None` and the next sample is admitted whatever its key |
| Hands and head | the newest admitted, as posted: no extrapolation (`hands::at` is for drawing only) |
| Gestures | `Gestures::step` on every admitted sample at the tick's own time (`hand_admit::tick_time`, 30 ticks a second); `Headset::note_gestures` records detections for diagnostics |
| Recentre | a new origin clears an in-progress melee swing or reload flick. Held grips and the melee cooldown carry across the origin change |
| Time | the game tick (`[GAME_TIME]+8`); `dt` is the ticks since the last live step over 30. A tick that goes back (undo, restore) or a change between in-game and menu forgets the latched admission and releases the aim; a second run on one tick does nothing. Outside a game the row counts its own runs |
| Camera position | seat 0's current observer and camera override in guest memory, selected using the sim's local-user map (`view_records::seat_camera_origin`). The same source, split lens and override readiness rules build the render camera; a missing seat, unreadable or invalid camera releases aim. No render record is read |
| Zoom | the unit's zoom level byte (`aim_hit::zoomed`) with retail's camera ratio (`input::touch_look::zoom`, set by the `0x187130` hook before the field of view setting applies): 1 unzoomed. The eye walk's scope ring is not read, so a restyled or suppressed ring cannot change the aim |
| Chase camera | player 0's director callback is the following camera (`CAMERAS + 0xc`), read from guest memory |
| Cinematic, look lock, seat, eye, reach, assist target | guest memory, as before |

What stays outside the sim: the headset pad's analog state still reads the
newest posted sample with a wall-clock staleness guard (`HELD_FOR`), and
hand aim's pad adjustment expires on a wall-clock guard (`PAD_HELD_FOR`);
both only neutralise a producer that has gone. Pinned by
`crates/platform/input-hands/tests/hand_aim_stock.rs` (the stock facing and
gesture ticks for one trace) and `hand_aim_glue::tests` (equal facing,
gestures for reordered, duplicated and thinned posts, with the
renderer's scope state changed).

### Hand interactions

A hand's reach for a world object is one recorded command per seat, hand and
tick (`input_hands::hand_command`), made from the tick's admitted inputs, so the
same admitted inputs give the same commands and results however the samples
were posted. Its callers are the [hand pickup](#hand-pickup) and the Grunt
carry ([vr-grunt-carry.md](vr-grunt-carry.md)), which resolve seat 0's left
hand each tick; hand aim admits with `step_masked` so a hand either owns fires
no gesture.

| Part | Contract |
|---|---|
| Command | `Commands::make(seat, tick, &Admitted, target)` (left) and `make_side(side, ..)` (either hand; the right grip is `Admitted::right_grip`, posted with the sample): hand, the sim's proposed `Target` (datum and generation), the grip edge (each hand's admitted grip against the previous tick's: a press and release inside one tick make no edge), the grip pose quantised (`QPose`: 1 cm and a smallest-three `u32` quaternion), validity (position tracked and finite), and the admitted sample's `(epoch, id)` |
| Authority | `Authority::resolve(&[Command], &dyn World)` once a tick, before the tick's collision queries, in `(seat, hand, sequence)` order (the stable tie-break: the lower seat takes a contested target). It checks, in order: the tick (the same tick again is ignored, an older one is `Late`), the hand is free, a target, a pose within `MAX_LOCAL_REACH` (1.5 m) of the origin, the generation is current (`Stale`), nobody else holds the target (`Claimed`), `World::legal` and `World::reach` (`TooFar`, `Obstructed`: the sim's sweep from the player at canonical scale). Every result is a `Record` in a ring of `LOG_CAP` |
| Ownership | a hand is `Free`, `Reload`, `Biped`, `Shield` or `Swap`. A held hand refuses a second grab (`Owned`); `claim_reload` takes a free hand for the gun grip, which wins over a world grab; `claim_swap` takes a free hand for a weapon retail has already detached (the checks of a grab less reach and sweep); `expire` ends a hold with no velocity (a timeout, a cancel). `Authority::owned(seat)` is the hands holding a world interaction |
| Gestures | `Admission::step_masked(tick, batch, owned)` feeds an owned hand's samples to no gesture: no melee run, no right-hand flick, no left grab, and the hand's history clears so it rearms from neutral at release. The other hand keeps its gestures. A reload owner keeps its own |
| Tracking loss | the last valid pose is held for `FREEZE_TICKS` (3) ticks (`Frozen`), then the hold ends gently (`Released { gentle: true }`, no velocity). A grip held through the loss has no new edge, so a grab needs a fresh press |
| Release | the velocity (m/s, recentred frame) from the oldest and newest of the last `HISTORY` (3) accepted poses, clamped to `MAX_RELEASE_SPEED`. A new epoch (a recentre) clears the history; `reset_history` does it for a snap turn or teleport |
| One authority | the pickup, the Grunt carry and the shield share one `Authority` and one `Commands` per seat (`game::hand_authority`). A feature keeps `commands` and `authority` fields (its unit tests drive them alone); in the game its tick body runs inside `hand_authority::lend`, which swaps the shared pair into those fields and back, so no second copy exists. `Commands::make_side` makes a hand's grip edge once a tick: a second feature's command the same tick sees the same edge. Each feature resolves with `Authority::resolve_for(&[its owners], ..)` and ends its holds with `expire_for`: a hand held by another owner is skipped, and a grab refused for `NoTarget` leaves the hand open to the next feature the same tick. The tick order (the pickup in the hand-aim row, then the carry before the game tick) is the stable order of simultaneous claims; the first claim wins. Hand aim masks gestures by `hand_authority::owned()`. One snapshot section (`hand_authority`) saves the pair; the features' own sections hold the pair they were last handed back, empty in the game |
| Clears | `clear_seat` (death, a vehicle) and `clear_all` (a level transfer) release holds and reservations. `Authority` and `Commands` are `Serialize` for snapshots |

Pinned by `input_hands::hand_command::tests` (cadence, duplicate, late and
reordered samples, two seats on one target, stale grips, recentre, tracking
loss, clears, gesture suppression).

### Hand pickup

Code: `crates/extensions/game-vr/src/hand_interact.rs` (the state, the scene,
the glue), `input_hands::hand_command` (commands and authority),
`input_hands::headset::Headset::hold_pickup` and `hold_fire_off`. Agent API: `interact` in
[`vr.rig`](../agent/agent-api-input.md). Switch: `hand-interact` (on; `H2_FEATURES=-hand-interact` turns it off)
([switches](../../runtime/switches.md)).

The left grip within `GRAB_M` (15 cm) of the weapon the [pickup cue](#the-pickup-cue)
marks takes it. `hand_aim_glue`'s tick row admits the tick's samples
(`step_masked` with the authority's owned hands), then runs
`hand_interact::drive`: the fixed point after the tick's admission and before
the next tick's collision queries, reading only the admitted inputs and the
sim's state. Nothing runs without the headset's view (the rig heading hand
aim set, the retail camera), on foot, outside a cinematic.

| Step | Rule |
|---|---|
| Offer | the marked weapon (`pickup_cue::candidate` through the [focus hold](#the-pickup-cue): the interaction record's item while its prompt shows). The command proposes it; `Scene` answers the authority: the datum's generation is the handle's salt, `legal` is true only for a left hand and the very target retail marked (any other target is `Illegal`: a mismatch is refused, another item is never taken), `reach` is the grip's world place (`camera + hand_aim::gun_frame_at_scale`) within `GRAB_M` of the item's origin (`TooFar`) and the sim's own cast from the unit's eye meeting no wall first (`pickup_cue::occluded`, `Obstructed`). The grab-reload (a left press at the right hand, `fired.reload`) wins: no offer |
| Take | an accepted grab holds the retail pickup, Xbox X held (`Headset::hold_pickup`, re-asked every tick), so the take or swap, dual legality, ammunition and drop are retail's own for exactly its candidate. The hold ends when the target is in a weapon slot, the left grip is released, tracking is lost for over 3 ticks, the candidate stops naming the target (another item is marked: nothing else is taken) or after `PICK_TICKS` (24). B also supplies the normal Xbox X action |
| Toss | a right grip held at the accepted grab arms a toss. If the swap detached exactly one weapon (in the unit's slots before, not after), the right hand claims it (`Owner::Swap`, `claim_swap`) for up to `TOSS_TICKS` (8): each tick the weapon is placed at the right grip's place (`Call::ObjectSet` through the agent calls queue) with zero velocity, so it rides the hand. A release leaves it with the velocity of the last 3 accepted poses, rig space to world, capped at `MAX_RELEASE_SPEED` (12 m/s), written to the object and its Havok motions; a timeout or a tracking loss sets it down at the hand with none; a weapon that is no longer live is dropped from the hold. A free-slot pickup, or a swap with the right grip open, arms nothing: retail drops the old gun as it does for the button |
| State | `State` (the grab and the toss; the commands and authority are the shared pair, above) is a snapshot section (JSON). Death, a vehicle and a level (the tick running backwards) clear it |

| Focus | `State::focus` keeps the marked item through the two-tick hold. `Marked::retail` says whether it is retail's own candidate this tick: while a rival has stood fewer than two ticks it is not, and `legal` (and a grab in flight) refuse it, so a hand never takes an item retail would not |
| Reach point | `Marked::grip` is the weapon's grip marker (`pickup_cue::grip_world`: the marker named `grip` in the weapon model's render groups, `origin::named_marker`, in the weapon's world pose) when its model has one, else its origin; `Scene::distance_m` measures `GRAB_M` and `NEAR_M` to it. The occlusion cast still aims at the origin |
| Label | `State::step` makes `Out::label` from the scene's names while the left hand is within `NEAR_M` of the reach point and it is tracked (`Take X`; `Swap Y for X` with `SLOTS_CARRIED` (2) weapons held, `Y` the held one); `drive` keeps it for the cue (`label_for`) |
| Grip role | a grip is a grab or a trigger, decided at the squeeze's press from reach and kept to the release ([Grips](../../platform/input/input.md#grips-grab-or-trigger)). `drive` tells the headset whether the marked weapon is within `NEAR_M` of the left grip (`set_near(Source::Pickup, Hand::Left, ..)`); `hand_aim_glue` then admits `left_grip` and `left_tap` only for a left squeeze that began near, so a squeeze away from weapons throws the grenade (or fires the left weapon dual wielding) and takes nothing, and a squeeze near one takes it and throws nothing. The right grip the toss reads is the raw one: a toss holds it, firing or not |
| Fire gate | while a toss holds the old gun (`Toss` from the take to its release or timeout) `Out::hold_fire` is set and `drive` asks `Headset::hold_fire_off` each tick: fire (the right grip) reads released (`Pulses::no_fire`, two ticks like the pickup hold, counted in game ticks), so the gun just taken does not fire; the left trigger and every button are untouched. A free-slot take or an open right grip arms no toss and no gate |

Not done: the pile choice by hand (the hand offers only the marked item) and
left-Y dual pickup. The grip marker's name (`grip`) is the design's, not yet
read off a disc weapon: a model without it reaches for its origin. The release
velocity is written in world units a tick, as the sim's object velocity is;
the distance a thrown gun flies is to be checked live.

Tests: `hand_interact::tests` (grab takes the marked item, mismatched target
refused, a changed candidate lets go, far and walled-off refused, a swap
conserves both guns, free slot and open right grip arm nothing, capped
release, eight-tick timeout, tracking loss, a gone weapon, buttons alone
ask nothing, determinism and a snapshot round trip, clears),
the focus (`the_focus_moves_after_two_ticks_and_ends_with_the_candidate`, `a_held_focus_that_is_not_retails_candidate_is_not_taken`), the labels (`a_near_hand_names_the_take_and_a_far_one_leaves_the_prompt`, `the_label_is_deterministic`), the fire gate (`the_new_gun_does_not_fire_while_the_toss_holds_the_old_one`) and the grip marker (`the_hand_reaches_for_the_grip_marker`),
`input_hands::hand_command::tests` (`claim_swap`, `expire`, the right command),
`headset::tests` (the pickup hold leaves the button alone; the fire gate releases only the right trigger).

### Jackal shield

A dead Jackal's shield becomes a salvage item the left hand wears beside a
one-handed gun. The pure part is `crates/extensions/game-vr/src/shield_hand.rs`
(a function of the admitted inputs and a `Scene` the glue reads from the sim);
the hold is `Owner::Shield` in `input_hands::hand_command`. The retail facts are in
[the retail facts note](notes/2026-12-03-vr-hands-retail-facts.md), section 4:
the shield is a region and damage section of the Jackal's model, not a weapon.

| Step | Rule |
|---|---|
| Salvage | a `Death` with `had_shield` (the `shield` region present, not the `shieldless` variant) asks one `Spawn` with the section's `Charge`; the Jackal's datum handle is kept, so a Jackal is salvaged once however often the death is reported. The glue makes one item of the shield weapon, and calls `State::spawned(jackal, item)` |
| Take | the nearest item within `FOCUS_M` (0.30 m) of the left grip is offered; a left grip press within `GRAB_M` (0.15 m), unobstructed, takes it (`Authority::resolve_for`, `Owner::Shield`); `Out::equip` puts it in the left weapon slot |
| Refusals | `Left hand occupied` (the left slot holds a weapon, or the hand holds something), then `Sidearm needed` (the right gun is two-handed or absent); the prompt is `Out::prompt`, the authority logs `Rejected(Illegal)` |
| Worn | the grip, a fresh press and a lost hand do not end the hold: `hand_command` ignores the edges for `Owner::Shield` and `lost_ticks` counts the lost ticks. The wrist is the left grip's last valid pose |
| Field | up while worn, tracked within `FREEZE_TICKS` (3) and charged (`Out::field_up`, `State::field_up`); lost longer it is suspended (lowered), regained it stands again from the next valid pose |
| Block | `State::block(scene, shot)`: the shot (rig metres, unit direction) meets the plane at the accepted wrist pose (`zone_of`); the zone is `Centre`, `Rim` (inside the edge by `rim`), `Notch` (the cut-out), `Miss` (off the ellipse) or `Rear` (from behind, when the rear does not block). Centre and rim block and spend the charge; the others pass whole. `Block::at` is the distance along the shot, for the glue to compare with the world's own hit (first intersection wins) |
| Energy | integers (milli-units, ticks): `Charge::absorb` holds up to the energy and returns the overflow to the wearer; a hit waits `hit_delay`, a depletion `depleted_delay`, then `capacity / recharge_ticks` a tick; a depleted field holds nothing until full. Every item's charge advances each tick, so the depletion and the wait persist across a drop and a pickup |
| Drop | left Y (`Scene::drop`, the glue's edge): `Out::drop` gives the item and the hand's place; `Authority::expire` frees the hand |
| Clear | death and a vehicle release the hold; a level clears the items and the salvage ledger; an item the sim no longer lists ends the hold; `State` is serde for the snapshot |

The draw (render side, `native_render::hand_pose::shield` and the first
person's extract, `render-bridge` `setup/viewmodels.rs`). The shield is the
left weapon slot's item, so its model row is the dual-wield left gun's row:
the same stage, no new pipeline.

| Draw rule | Where |
|---|---|
| Feed | the sim lane registers `shield::set_feed(fn() -> ShieldState)`; `ShieldState` is `held`, `charge` (0..1), `down`, `hit_tick`, and `tick` (the tick it is of). Without a feed nothing is held |
| Placement | a held shield is placed by `hand_pose::current_shield_grip`: the left controller with the item's mirrored grip, whatever its authored `left_gun`; with a lost hand it keeps the right gun's transform, as a left gun does. One extract makes the rows, so both eyes draw the one pose |
| Hidden when down | `held && down` skips the left weapon's parts (`ShieldState::draw` is `None`) |
| Charge | the energy shader's object function names (`functions::names`) are given `ShieldDraw::parameter` (`functions::drive`): the charge, raised towards 1 by the flash. Which function name the shader reads is the tag's; every name it asks reads the one value |
| Hit flash | `FLASH_TICKS` (6) from `hit_tick`, linear from 1 to 0 |

Static read of the Jackal model's damage info (`objects\characters\jackal\jackal.hlmt`,
05a repository copy; `shield_hand::Section`). `hlmt +0x60` is one element
(0xf8 bytes); its section block is at `+0xbc` (count) with 0x38-byte
elements. The Jackal has three, in order `body`, `head`, `shield`:

| Section | `+4` flags | `+8` word | `+0xc` vitality | `+0x10` on |
|---|---|---|---|---|
| body | 0xe | 0x100 | 0 | zero |
| head | 0xc | 0x180 | 0 | zero |
| shield | 0x5 | 1 | 0 | zero |

The same offsets read sensibly on other models (elite body 1.0, grunt head
0.1 at `+0xc`). So the shield section authors no vitality, no recharge delay
and no recharge time: `Values` is not in the tag, and `Section::capacity`
names that gap. The damage info's other floats (`+0x2c` 40.0, `+0x3c` 1.0,
`+0xd4` 1000.0) are not shield numbers. The bipd's own shield (`+0xf0`)
is the unit shield, which the Jackal's shield does not use.

Open before the glue can make an item (each needs the owner or a probe):

| Value | Status |
|---|---|
| `Values` (capacity, delays, recharge) | not authored by the tag; the owner sets them, or the section is treated as unlimited |
| The Jackal's charge at death | none to read, for the same reason |
| Death swaps `shield` to `inactive`, and a weapon appears | no probe saw it: the death leaves the region bytes alone and drops only the pistol |
| `Outline` (centre, ellipse, rim, notch) and the front | Studio: the `target_shield` marker and the `shield` permutation, `model.render` |
| `rear_blocks` | probed: false (a rear hit reaches the body) |
| The overflow rule | not reached by a probe: no series emptied the shield |

Not done: the glue (reading deaths, making the item from
`objects\weapons\melee\jackal_shield\jackal_shield`, the left-slot equip, the
left Y edge, the shot hook that calls `block`, the `hand_authority::lend`
registration), the sim feed registration, the controller pulse, and the feature switch; the draw takes the left slot's item row, so a shield that is a region of the Jackal's model (not a weapon) needs its own row. The
glue waits on the values above.

Tests: `shield_hand::tests` (salvage once and with its charge, unread values,
take and keep after the grip, the refusals by name, far and walled off,
block and pass by zone and by wrist turn, depletion with overflow and the
recharge delays, drop and pickup keeping the depletion, tracking loss,
a vanished item and death, determinism and the snapshot),
`shield::tests` (hidden when down, charge drives the parameter, the flash lasts its ticks), `functions::tests` (`a_driven_shield_reads_the_charge...`), `input_hands::hand_command::tests` (`a_worn_shield_outlives_the_grip_and_a_lost_hand_until_it_is_dropped`).

### Hands at rest

The owner rests the controllers in odd places (a lap, hanging at the side),
and hand aim would throw the gun and the shot about with them.
`input_hands::hand_rest::HandRest` is the state machine, stepped once a tick in
`hand_aim_glue` from the right hand's grip position, linear and angular
velocity and the head's position (`vr_tuning` `rest`):

| State | Rule |
|---|---|
| Counting | the hand is still (speed under `still_mps` 0.08 m/s and turning under `still_dps` 12 deg/s), low (grip at or under the waist line, `waist_below_head_m` 0.6 m below the head) and not raised (grip not above the line by `raise_above_waist_m` 0.10 m): the time adds up; anything else zeroes it |
| At rest | the count reaches `dwell_s` (0.5 s) |
| Leaves rest | at once, on the tick: the grip rises above the line by the margin, turns faster than `raise_dps` (40 deg/s) or moves faster than `leave_mps` (0.2 m/s, above the still speed so a hand's tremor does not end it); the dwell is needed again to rest |

The gun blends between the hand's pose and retail's viewmodel over `blend_s` (0.15 s) at both edges, so rest does not pop: `hand_pose::set_gun_blend` draws the gun's transform that fraction of the way to the retail one (`blend_to_retail`), and on entering rest the gun stays at its last hand pose while the blend runs (`input_hands::hand_rest::blend_step`). At rest the glue treats the hand as absent: hand aim is released
(`release`), so retail's own lowered first-person pose holds the gun, the
head-look row aims and sets the reticle (`rig_active` is false), and the
left hand's pickup and the Grunt carry see no rig. Tests:
`input_hands::hand_rest::tests` (the dwell, a move or a raise restarting it, leaving
on one tick by raising, turning or swinging, a tremor staying at rest,
a pose that is not a number).

### Soft snap

Near an enemy the aim the game uses leans toward it, as a spring, and lets
go smoothly when the hand moves away (`input_hands::hand_snap`, called from
`hand_aim_glue::tick` after `HandAim::step`). The written yaw and pitch
bend, so the bullet goes where the reticle is.

| Topic | Rule |
|---|---|
| Candidate | the unit's shot-assist target (`aim_hit::assist_target`: `Unit::SHOT_ASSIST_TARGET` with a score above 0), which retail picks by the weapon's autoaim angle and range; no target, no lean. Its eye (or position) is the point |
| Pull | `hand_snap::pull(angle)`: the angle is between the raw hand aim and the target from the unit's eye; `snap.pull_gain` (1.15) times a smoothstep that falls from 1 at the centre to 0 at `snap.cone_deg` (6 degrees), held at 1, 0 beyond. Measured from the raw hand aim, not the leaned one, so leaning does not tighten the pull |
| Friction | while the raw aim is inside the cone the aim follows only part of the hand's angular motion: `friction_gain(angle)` is `snap.friction_gain` (0.55) at the centre, easing by smoothstep to 1 at the edge, so the reticle lingers on a target the hand sweeps over. The motion held back is a lag added to the aim; it relaxes with a 0.3 s time constant (`snap.friction_relax`) and is held within the cone, so the aim never parts far from the hand. No target, or outside the cone, gain 1 |
| Spring | per axis, a critically damped spring on the lean toward `pull * (target - raw)`, `TIME_CONSTANT` 80 ms, integrated exactly per tick: no overshoot from rest, and the lean decays to 0 the same way once the target is gone or the hand leaves the cone |
| Zoomed | `step_zoomed`: the cone is `snap.zoom_cone_scale` (1.5) times wider (9 degrees) and the spring `snap.zoom_pull_scale` (1.5) times quicker, a soft lock ([Zoomed aim](#zoomed-aim)) |
| Per hand | `SoftSnap` is one hand's spring; hand aim holds the right hand's, reset when hand aim releases |
| Retail's bend | the right shot keeps the shot aim's blend toward the target by the assist score; a left shot directed by its controller clears that right-side aim bend |

### Limits on the gun

The hand frame is bent back toward the head's frame before the gun is placed,
so the arms never roll upside down, point behind the head or sit inside it
(`input_hands::hand_limits::limit_gun`, in LOCAL; `hand_limits::gun_frame` is
`hand_aim::gun_frame` through it, used by the tick and by `draw_hand`, which
reads the head from `immersive::latch`). Each limit is a smooth clamp
(`soft_limit`): the value passes unchanged until a knee below the limit,
eases onto it with no corner, and holds it.

| Limit | Constant | Rule |
|---|---|---|
| Aim | `limits.aim_max_deg` 110, knee 15 | the aim stays within 110 degrees of the head's forward; past that it is turned back toward it, the up turning with it |
| Roll | `limits.roll_max_deg` 70, knee 15 | the roll about the aim, from the head's up, stays within 70 degrees either way (a gun turned 180 degrees is drawn at 70) |
| Eyes | `limits.eye_radius_m` 0.18, knee 0.04 | the grip stays outside a sphere around the eyes, pushed out sideways (straight above or below, along the head's gaze) |
| Ceiling | `limits.grip_above_eye_m` 0.10, knee 0.04 | the grip stays below eye height plus 0.10 m; the ceiling is applied first, then the sphere, so a push out never lifts the grip over it |

The shot's ray (`limit_ray`, into `Frame::aim_q`) stays the unclamped hand's
unless it points behind the head: past `limits.ray_max_deg` (90 degrees, knee 10) of
the head's forward it is turned back the same way. The gun and the ray
therefore agree except where the gun would be drawn somewhere the hand is
not.

### Zoomed aim

While the weapon is zoomed (the sim's magnification, [Admitted inputs](#admitted-inputs),
put in `Frame::zoom` by `hand_aim_glue::tick`) the
hand moves the aim less, so the magnified view is precise and the player
moves the hand further to move the aim less.

| Topic | Rule |
|---|---|
| Gain | `hand_aim::zoom_gain(zoom)`: 1 unzoomed, else `1 / zoom` held to `[`hand_aim.zoom_gain_min`, `hand_aim.zoom_gain_max`]` (1/6 to 1/2): 2x gives a half, 4x a quarter, 6x and above a sixth |
| Applied | in angle space on the smoothed hand direction (`HandAim::zoomed_aim`): each tick's turn of the hand (azimuth, elevation) counts `gain` times, the rest accumulating in an offset between the aim and the hand. The aim is the hand plus that offset, cast and written as before; the gun stays at the hand's own pose |
| Entering | the offset starts where it was (0 unzoomed), so the aim stays put the tick zoom begins and then moves by the gain |
| Leaving | the offset decays with `ZOOM_RELEASE_TAU` (0.4 s) while unzoomed, so the aim returns to the hand with no jump |
| Smoothing | the One Euro slow cutoff is `ZOOM_CUTOFF_SCALE` (0.4) of its value, steadying the narrower view |
| Soft snap | `hand_snap::step_zoomed`: the cone (for the pull and the friction) `snap.zoom_cone_scale` wider and the spring `snap.zoom_pull_scale` quicker ([Soft snap](#soft-snap)) |

Tests: `input_hands::hand_aim::tests` (the gain per magnification, the aim moving
by the gain of the hand's turn at 2x to 12x and by 1 unzoomed, continuity
entering and leaving, a steadier zoomed aim), `input_hands::hand_snap::tests`
(the zoomed cone and quicker pull).

### The gun at the hand

| Input | Frame and units |
|---|---|
| Right weapon | Slot 0 is the weapon object at the unit’s held inventory index (`Unit::held_weapon`). The first-person row with that owner and flag bit 0 supplies posed node 0. Crossing the two weapons preserves their identities. |
| Retail grip | `hand_pose::measured_grip` resolves the full weapon tag path. Each of the 20 disc defaults supplies the idle fist in root-local world units, matched without case and with either slash; the silenced SMG takes the SMG's (`ALIASED_WEAPONS`). The physical muzzle is a separate point where a marker exists. The authored node scale applies to both points. A weapon with no entry (the gravity hammer and the spiker, `UNMEASURED_WEAPONS`, and any other `weap`) takes `hand_pose::typical_grip`: the median fist of the measured guns (`hand_pose.typical_fist_cm`, -1, -4, -3 cm), not node 0, which is the fist on only half the models. `game::vr_grip_package` test `every_carried_weapon_has_a_grip_entry` fails for a host weapon in neither set. With no weapon row, the camera frame at `hand_pose.grip_in_camera` supplies the grip. |
| Live grip | `vr.grip.set` pins one contact for the weapon in the right hand ([Editing the grip live](#editing-the-grip-live)). |
| Controller | `input_hands::hand_limits::gun_frame` applies the [head-relative limits](#limits-on-the-gun), then converts the grip position from LOCAL metres using rig yaw and world scale. The retail camera origin is added once. Aim orientation supplies forward and roll. |
| Eyes | Each LOCAL eye already contains the head pose. `immersive::eyes_at_scale` maps each eye through the rig base once. The present uses the same latched headset sample to suppress the flat head-look turn. |

```text
posed weapon root R + local grip G  ->  rigid source frame S
trigger grip or shoulder pivot + aim ->  target frame W
X = W * inverse(S)                  ->  posed nodes and draw rows
physical muzzle                     ->  X * posed muzzle
```

`native_render::hand_pose::place` places the measured fist at the trigger grip or shoulder-derived grip
and aligns the barrel direction with aim. The physical bore keeps its
offset from the fist. The guest supplies the locked animation each frame.
The transform moves the skinned palette before layer 1 and layer 3 copy it.

| Part or state | Draw |
|---|---|
| Two-handed weapon | The off hand takes the fore-grip: where the retail animation holds it on the gun ([Arms from the hands](#arms-from-the-hands)). |
| Body parts | `base` is always collapsed. An arm the IK poses draws whole, shoulder to fingers; the `*_upperarm` of an arm it does not pose (`Side::is_body`, IK off, no three named bones, an untracked off hand on a one-handed gun) is collapsed, and that forearm ends a little short at the elbow. A fp arms model whose nodes are not named `base`, `l_/r_` `upperarm`, `forearm`, `hand` is not posed. |
| Arm override | `Hide` and `HideUntracked` collapse the selected arm nodes to one point. The left set is `l_*` (graph flag `0x20`). The Chief’s left region also contains right fingers. The private pose feeds the inverse bind, blends and section remaps. |
| Dual wield | Each gun follows its controller by weapon identity, so crossing hands preserves ownership. The left gun uses its own mirrored grip. Its transform moves the authored left-arm nodes before inverse bind and blending. With left tracking lost or `LeftGun::WithRight` set, the left gun and arms use the right placement. The local player's left shot and reticle take their direction from the admitted left controller ([Dual wield](#dual-wield)). |
| Look-down body | Drawn by default (`own_body.enabled: true`) as the player's own body under the headset ([The own body](#the-own-body)); `enabled: false` shows retail's look-down row instead. Releasing the right hand restores the retail body and rows together. |
| Muzzle flash | `particle_set::first_person_camera` moves births through the inverse of the extract’s transform. Tracers start at the simulated muzzle. |
| Hand samples | The tick enables hand aim. The draw samples both hands and the head together (`hand_aim_glue::draw_hand`: `right` and `left` each `None` unless both pose bits are valid; `head` the headset in the same frame, for the arms' shoulders). A sample with an unusable right hand releases placement. An absent left hand beside a tracked right one is `ok` 0 in the sample and leaves the right gun alone. |

| Projection of a part with auxiliary depth | Rows |
|---|---|
| Placed part in an eye view | `object_program_gpu::aux_at_eye` uses the drawn eye’s four view-projection rows times the retail toggle scale. The homogeneous scale preserves screen position and the clip range keeps first-person depth. |
| Flat or retail part | The draw uses the guest auxiliary projection, rebased to the drawn camera when the retail pose is blended. |

The auxiliary draw carries its sealed placement flag with the part. The
eye walker supplies its eye flag with the view inputs. Lit objects and
model lights read both flags from the draw.

The contact measurements, marker directions, arm weights and dual-slot
evidence come from the [retail XBE and disc tags](notes/2026-12-03-first-person-rig-facts.md).
The retail facts the hand interactions rest on (a plasma stuck to a biped, the AI grenade throw, moving a living biped, the Jackal shield) are in the [VR hands note](notes/2026-12-03-vr-hands-retail-facts.md).

### Arms from the hands

Each arm of the first-person arms model is a two-bone chain
(`*_upperarm`, `*_forearm`, `*_hand`; `Side::from_node_name`) solved from a
shoulder the head sets to its hand (`native_render::hand_pose::arms`). It is
render only, in the first-person extract
(`render-bridge` `native_scene_lists/setup/viewmodels.rs`, `pose_arms`): the sim never sees it.

```text
head (DrawHands::head, else the retail camera)
  -> body heading (arms::Torso) -> shoulders (arm_ik.shoulder_in_head),
                                  kept arm_ik.shoulder_behind_eye behind the eye plane
hand target (below)            -> two-bone solve: bone lengths from the posed nodes,
                                  elbow on the pole's side
upper arm, forearm, hand+fingers each move rigidly; nodes go back to retail
space, so the placement's X still takes them to the hand
```

| Piece | Rule |
|---|---|
| Body heading | `arms::Torso::step`, once an extract in `hand_pose::current_grip`: the head's yaw, leaned `hand_lean` of the way toward the tracked hands' midpoint (not past square, none within `hand_lean_min` across the floor). The heading holds while that aim is within `heading_dead_deg`, then turns at `heading_rate_dps` to the dead zone's edge, and is never more than `heading_max_lag_deg` behind the head. The first extract of a hold takes the aim at once. Render-side state, one per hold (`Layers::torso`). |
| Shoulders | With the own body drawn, each arm roots at the body's shoulder socket: its upper arm node where the body hangs this extract, after `torso_back` and `torso_down`, so the shoulders ride the torso with the body's yaw, not the head (`BodyRig::shoulders`, `arms::Scene::shoulders`; the body is posed before the arms in `viewmodels::extract`). With the body off, or no arm node on the unit, `arm_ik.shoulder_in_head` (forward, out, up) in the heading's frame at the eye, then pushed back along the head's forward until `shoulder_behind_eye` behind the eye plane: at any pitch a shoulder is behind both eyes, never in view (`arms::shoulder`). `vr.body` reports each root and its source (`shoulders`, `shoulder_sources`). |
| Reach shift | From the head's shoulder only: past `reach_shift_from` of the arm's reach the shoulder moves toward the hand, up to `reach_forward` toward it and `reach_raise` up at full reach, still behind the eye plane (`arms::reach_shoulder`). A body socket stays put. |
| Bone lengths | The posed distances shoulder to elbow and elbow to wrist of the arms model's own nodes this frame. |
| Solve | `arms::solve_two_bone`: a target past `max_reach` of the arm's length stretches the bones by up to `stretch_max`; past that, from the head's shoulder the free wrist stops on the shoulder-target line; from a body socket the hand leads and the solved arm, still bent by `max_reach`, follows it by what it fell short. On an authored supported gun, a pinned wrist translates the solved arm by the remaining distance so fingers keep contact. The same rule applies inside the shortest fold. |
| Pole | `elbow_pole` (forward, out, up) in the body frame, plus `pole_raised`, `pole_across` and `pole_behind` by how far the hand is above its shoulder, across the midline and behind the shoulder, in arm lengths; then turned by `pole_bias` toward the hand's own down, so a rolled wrist turns the elbow with it (`arms::pole`). The drawn pole follows the wanted one over `pole_smooth_s` and never turns faster than `pole_max_dps`, so the elbow never flips in a frame (`Torso::follow_pole`). |
| Forearm twist | The hand's twist about the forearm, against the retail hand's turn on its forearm, goes `forearm_twist` onto the forearm (`arms::twist_about_forward`); the rest stays at the wrist. |
| Confidence | The least of: the stretch (fading from `fade_stretch_from` of the stretch range, 0 when clamped), the hand behind the shoulder's plane (0 at `fade_behind`), and the wanted pole's turn rate (from `fade_pole_from_dps` to `fade_pole_to_dps`); falling over `fade_out_s`, rising over `fade_in_s` (`arms::confidence`, `Torso::follow_confidence`). The upper arm is drawn shrunk toward the elbow by it and collapses onto the elbow below `collapse_below`; the forearm and hand always draw (`Posed::confidence`). |
| Gun hand | The right hand, and a dual-wielded left hand, stay where the retail animation holds them on their gun, which the placement puts at the controller. Each arm follows its own gun. |
| Off hand, two-handed | An authored support palm qualifies at any wrist span. The left wrist and fingers snap to their retail animated grip when support aim engages, when the wrist comes within `fore_grip_reach`, or when the free left hand is untracked. A rifle grip edit offsets the animated wrist. For a shoulder weapon the target is the authored contact minus the actual skeleton’s wrist-to-palm vector, measured from its left finger roots. This seats a hanging Elite hand on the same launcher contact as the Chief’s. The wrist follows its controller after release. Guns without a support palm keep the close-wrist presentation snap within `two_hand_span`. |
| Off hand, free | At the left controller: the wrist `wrist_from_grip` from the grip, the retail hand's turn in the camera carried by the controller and turned by `free_hand_turn_deg` (about the hand's forward, left and up; `arms::free_hand`). An untracked off hand on a one-handed gun is not posed. |
| Arm override | A `Hide` arm (or `HideUntracked` with the left untracked) is not posed and stays collapsed. |

The retail animation plays on top as layers (`arms::Layer`). Each is the
retail frame in the retail camera's frame against its rest, a follower that
settles over `layer_settle_s`: a quick motion (fire recoil, melee, grenade
throw, weapon switch) shows; a held pose becomes the rest and fades out. The
motion is weighted and capped at `layer_max` of travel; the gun's turn is also
capped at `gun_layer_max_deg` (`arms::limit_turn`), so a recoil, melee or
switch kicks the gun but its barrel stays within that of the aim ray.

| Layer | Retail frame | Laid on | Weight |
|---|---|---|---|
| Gun | each gun's weapon root, not its grip, so a live grip edit is no motion; the motion is turned into the grip's frame by the grip's offset from the root | the placed gun about its tracked grip (`arms::layer_gun`); the arms, muzzle and `last_gun` move with it | `gun_layer` |
| Off hand | the `l_hand` node | the free hand at its controller | `hand_layer` |

Reload, pump and fore-grip motions need no layer: the hands ride the gun.
`arm_ik.enabled: false` turns the IK and the layers off. The tests are
`hand_pose::arms::tests` (reach, the over-reach clamp, the pole and its
hand-place terms, the smoothed pole, the heading's dead zone, rate, lag and
lean, the reach shift, the forearm twist, the confidence and the collapsed
upper arm, the shoulders, the fore-grip, dual wield, the layers) and
`hand_pose::tests::an_arm_the_ik_poses_draws_its_upper_arm_and_the_base_stays_hidden`.

### The own body

While the gun is at the hand the player can see their own body looking
down: the unit's own render model, the one its third-person biped draws,
moved under the headset with its helmet and third-person arms hidden
(`render-bridge` `native_scene_lists/setup/viewmodels/own_body.rs`,
`native_render::hand_pose::body`). Render only: the row and the pose live
in the extract's private scratch, and nothing reaches the sim. It is on
by default (`own_body.enabled: true` in `content/vr/tuning.vr.yaml`).

```text
unit's render model (hlmt +4) + unit's world nodes (body +0x116)
  -> first-person row: over retail's look-down row, else after the rows
  -> place: neck on the pivot the headset's head turns on, less
     torso_back along the heading and torso_down, upright, turned to
     the body heading
  -> fold: head + neck onto the collar, each IK arm onto its shoulder
  -> near clip: the triangles with a vertex within near_eye of the eye
  -> private pose -> palette -> the object's permutation of each region
  -> the walk skips the folded parts (helmet, arms) and draws each
     part's unclipped triangles -> first-person view
```

| Piece | Rule |
|---|---|
| Model | The unit's own render model (its `hlmt`'s `+4`): the Chief's `objects\characters\masterchief\masterchief` (regions `arms`, `body`, `helmet`, `legs`), the Arbiter's `objects\characters\elite\elite`. Retail's look-down body (`fp_body`, the representation's `matg +0x138/+0x13c` element `+0xc`) is not drawn: the Chief's is one section of 819 vertices, the pelvis and the legs, with no torso, and from an eye above its neck its pelvis hides its legs. |
| Rig | Read once with the model (`native_first_person_load::body_rig`, `NativeSet::body_rigs`): each node's part and parent, and the skin, every section's vertices with their node indices taken through the section's node map (a section with no vertex nodes on its `rigid_node`, as the palette draws it) and kept in each node's rest frame (`BodyRig::new`); and each drawn part's own vertices, the ones its indices name (`BodyRig::add_part`). A node's part is its name's (`BodyPart::from_node_name`: `neck` and an Elite's `neck1` are the neck, a `horselink` is a leg; a converted Halo 1 model's 3ds Max Biped spelling, `bip01 head` or `bip01 l upperarm`, reads as `head` and `l_upperarm`) unless a head is above it (then it is the head's: an Elite's jaws) or an arm or leg is (then that limb's: fingers, unnamed nodes). A model with no `head` or `neck` node has no rig and draws no body. |
| Row | `own_body::read_row`: the model and the unit's world node matrices (body `+0x116`, `+0x114 / 0x34` of them), the model's node count (`mode +0x48`) the unit's and at most 64, the most a row holds. `own_body::write_row` writes it as retail writes its look-down row at `0x0016621f` (the unit as owner, flag 0, the nodes) over that row when the guest wrote one (`vr.body` `row: replaced`), else after the rows (`own`), the row count at least past it, and only once the body has posed. |
| Regions | The row draws as the third-person object does: `sections::prepare` gives a first-person row of the owner's own render model, flag 0, the object's permutation of each region (body `+0x118/+0x11a`, a region with none draws nothing) at the finest tier the render allows (`finest_lod`); retail's rows take permutation 0 of every region. |
| Load | A body model the set has not loaded writes no row: `own_body::wanted` hands it to `frame_draw`, which asks the loader (`Host::want`), and the arms and gun draw meanwhile. An ask is never repeated while the worker has not answered it, nor during a map load; one the worker answered that is still not in the set goes once more, at most `MOST_SENDS` (2) sends in all (`native_first_person_load::send_again`), with a warning once. A model the worker left out (always warned, `native_first_person` target) is refused for the load (`own_body::refuse_model`) rather than asked again. `vr.body`'s `load` shows the loader's state. |
| Pose | The sim's unit nodes: the legs walk and crouch with the unit's own locomotion and crouch animation. |
| Place | The head is a rigid body that turns on the neck: the eyes sit `eye_from_neck` (`[forward, up]`) from the neck node in the head's frame, from the unit's first-person camera, which retail stands on the unit's vertical axis at the biped's standing camera height (`bipd +0x218`, the Chief's 0.64): up, that height over the neck node's rest place; forward, the axis ahead of the neck node (`BodyRig::eye_from_camera`, `own_body::pose_body`), else the tuning's `eye_forward` (0.0295, 9 cm) and `eye_above` (0.0361, 11 cm): the Elite, whose standing camera (0.62) is below its neck node. Each frame the neck pivot is the eye less that offset turned with the headset's head (`body::neck_pivot`), and one rigid move hangs the body's neck node from it (`body::place`), its height taken `follow_height` of the way from the unit's own neck, turned about the vertical from the unit's forward (body `+0x70`) to the arms' body heading ([`hand_pose::body_anchor`](#arms-from-the-hands)): upright, the body's yaw alone. The tuning's `torso_back` hangs the whole body that far behind the pivot along the heading and `torso_down` that far below it (0.08, 24 cm, and 0.03, 9 cm, by default, so looking 60, 80 and 89 degrees down the eye never sees into the body: under 1% of the view is back faces of the level of detail the draw draws, and at 80 the chest, belt and feet are in view; the disc test `body_tests` checks 60 and 80 for the Chief and the Elite; read each frame, so `vr.tuning.set` moves the body at once). Looking down turns the eyes forward and down about the pivot, past the collar, so the view meets the chest's front, the belt and the legs, not the neck's opening or the shoulders' tops. |
| Folded | The head (and all under it) and the neck; each arm on a side the first-person arms draw (`Placement::arm_drawn`). A folded node has no axes and scale 0 (`body::pose`). The head and neck sit on the collar (`BodyRig::collar_of`): of the skin vertices they share with the torso, the mean place in the frame of the torso node most hang on (the Chief's `spine1`), or, for a model whose neck shares no skin with the chest (the Chief's), the mean of the chest's vertices in triangles that touch the neck (`BodyRig::seam_collar`). An arm sits on its upper arm's joint. Skin a folded node shares with a drawn node tapers to that point; skin of folded nodes alone collapses to it. |
| Hidden parts | A part more than half of whose skin weight hangs on folded nodes (`BodyRig::folded_parts`: the helmet, the head, the third-person arms and the straps that join them to the chest) is not drawn: the walk skips it (`Drawn::folded_parts`). The torso, the belt and the legs draw. |
| Dropped triangles | The set loads a body model's parts without every triangle with a vertex more than half on the head and neck, or, outside the arms' own parts (`BodyRig::arm_part`), on them and the arms (`BodyRig::drops`, `native_first_person_load::BodyDrops`): such a vertex would sit on a folded node with no axes and shade black, and the neck's ring drew as a dark funnel into the collar. Outside the arms' parts, a vertex standing above the head node in the rest pose (`BodyRig::rises`, the rig's `ceiling`) goes with them: armour rising beside the head, above the eye. Each part's skin is then the vertices of the triangles it keeps (`BodyRig::set_cells`), so its fold and its `vr.body` bounds are what it draws. The set loads a body model only as the own body. A strip part's subparts drawn as a list by a record without bit 9 keep their indices. |
| Every part | The own body's records draw every part of their sections: the walk clears a record's bit 6, the guest's subpart mask for the unit's own pose and camera (`viewmodels::OWN_BODY_MASKED`), before the item walk, and the near clip chooses the triangles. `vr.body` gives each part not drawn its `why` (`body::part_why`). |
| Near clip | The body is never moved for the eye: the pivot fixes where it hangs. The set loads each body part's triangles one subpart each (`native_first_person_load::BodyDrops::set_cells`, `BodyRig::set_cells`), in place of the part's own subparts, and draws a strip part's triangles as decoded. Each extract skins each drawn part's section vertices with the posed nodes and keeps the triangles none of whose vertices is within `near_eye` (0.066, 0.2 m) of the eye (`BodyRig::near_clip`); the walk draws those alone (`Subparts` over the cells, for the part's layer 3 and its items), the whole part when it cut none, and never a record's own subpart choice. A part of more than 65535 triangles is not clipped. `vr.body` counts the cut triangles (`clipped`, per part too), and its `nearest_drawn` is the nearest drawn vertex outside `near_eye`. |
| Draw | Its rows are the world's: the gun's `X` does not move them (`placement_of`), and it blends in world space as the third-person object does. |
| Failure | A body that does not pose writes nothing. A first-person extract that fails with a body drawn and no model missing refuses that body for the load (`own_body::refuse_drawn`, a gap): the next frames draw the arms and gun without it. |
| Off | `own_body.enabled: false`: retail's look-down row, if any, is hidden during placement. A Halo 1 player's model has Halo 1 shaders, which the first-person pass does not draw. |
| Seen | Each first-person extract runs the step and records what it read, posed and drew (`body::Report`), the gun at the hand or not: with the hand away it reads the row, reports the model and asks the loader for it (outcome `no_hand`), writes nothing, and a guest read that fails then does not fail the view. [`vr.body`](../agent/agent-api-input.md#vrbody-the-own-body-as-the-extract-posed-it) answers it, each part with its region, permutation, fold, whether it drew, and its bounds in eye space. |

##### Look-down tuning knobs

Read each frame: `vr.tuning.set` changes the picture at once, for comparing
look-down options in captures. Every default keeps the picture without them.
The cuts apply in the near clip's cells (`BodyRig::near_clip_cut`, `body::Cut`),
so they cost no reload. `vr.body` reports each as read (`chest_cut`,
`draw_arms_tp`, `upper_arm`). The own body draws no third-person weapon (its
row is the unit's render model alone), so there is no weapon knob.

| Knob | Default | Effect |
|---|---|---|
| `own_body.chest_cut` | 0 (off) | Skips the body's triangles whose every vertex stands higher than the neck pivot less this many world units. Large: belt and legs only. Small: a chest plate |
| `own_body.draw_arms_tp` | true | false never draws the third-person arm parts (`BodyRig::arm_part`) |
| `arm_ik.upper_arm` | true | false collapses the first-person upper arms at once (`arms::pose_with`, the `collapse_below` path), leaving forearms and hands |
| `own_body.only` | false | Debug: true draws the own body alone, without the first-person arms and gun (`viewmodels::extract`), so a capture shows what the body draws |

The unit's own render model is the source: the sim poses it with the
unit's own node matrices, so its legs are the sim's animation with nothing
extra; it holds the torso, the belt and the legs; and it is drawn through
the first-person pass, whose private records, lighting and section remaps
it shares with the arms. The biped's own object stays suppressed from its
owner's view (`sections::suppressed`).

The tests are `hand_pose::body::tests` (the node names and inherited
parts, the skin in rest frames, the neck pivot under the turned head
and the body hung upright from it facing the heading, `torso_back` and
`torso_down`, the eye's offset
from the camera height, skin above the head node, a part's skin from
its kept triangles, the folds onto the neck and shoulders, shared skin
tapering with no spike, the near clip's cut triangles with nothing
moved, `follow_height`, a body with no neck, the collar and the
head folded onto it, the parts folded away, the vertices dropped with
their triangles, the folded skin left out of the clearance, each part's
region and eye-space bounds, the pivot and sternum in eye space, the
sternum and the nearest drawn vertex of the level of detail the draw
draws, the finest every region has),
`viewmodels::own_body::tests` (the row is the unit's own render model and
world nodes, written after retail's rows or over its look-down row in the
scratch alone; no row with no model, no nodes or too many; a refused body
stays refused for its load; with the gun away from the hand the model is
reported and asked for and nothing is written),
`sections::tests::the_own_body_row_draws_the_objects_permutations_and_retails_rows_permutation_zero`
and, with the disc, `native_first_person_load::body_tests`
(`the_retail_look_down_bodies_fold_their_head_and_arms_and_clear_the_eye`:
the `fp_body` rigs; `the_third_person_bipeds_draw_their_torso_belt_and_legs_and_fold_their_head_and_arms`:
the Chief's and the Arbiter's bipeds, the eye from the biped's camera
height, each part's region, fold and eye-space bounds and the vertices
above the eye by node printed, the helmet, head and arms folded, the torso and
legs drawn below the eye and the feet reached, the vertices the near
clip cuts printed by node, region and eye-space place; posed for
a head level and 60 and 80 degrees down, the neck pivot lies behind the
eye along the view and no drawn vertex comes within 0.15 m, and at 60 and
80 the near clip cuts fewer than 20 triangles, the sternum and the belt
lie within 45 degrees of the view (and at 80 the feet), and the nearest
drawn torso vertex is the chest's front; no drawn triangle
has a vertex mostly on a folded node; the head's skin sits on the
collar; `the_first_person_arms_root_at_the_bodys_shoulder_sockets`: at
60 and 80 degrees down each first-person upper arm roots within 0.02 of
its body socket and no arm vertex comes within `near_eye`), and
`arms::tests::the_arms_root_at_the_bodys_shoulder_sockets_and_a_far_hand_leads`.

### The middle finger

The free left hand flips off the Covenant, and they react.

Code: `crates/extensions/game-vr/src/middle_finger.rs` (the detector, the
reaction choice, the glue), `crates/engine/native-render/src/hand_pose/fingers.rs`
(the finger pose), `ship/platform/quest/app/src/main/cpp/{xr,pose}.c` (the touch
bits). Numbers: `middle_finger` in the tuning item. Switch: `middle-finger`
(on; `H2_FEATURES=-middle-finger` turns the gesture, the pose and the
reaction off).

Tests: `middle_finger::tests`, `hand_pose::fingers::tests`,
`input_hands::headset::tests::the_capacitive_touch_reaches_the_bits_the_host_decodes`,
`ship/platform/quest/test/pad_test.c`.

```text
left Touch controller --post--> Headset pad {lg, lt, lx, ly, b, touch}
  -> hand_aim_glue tick -> middle_finger::drive -> Detector
        grip released + index on the trigger + thumb on a control, held hold_s
        and the left hand free
  -> hand_pose::set_middle_finger(held) -> finger weight (blend_in_s / blend_out_s)
        -> fingers::blend on the left hand's finger bones (render only)
  -> Started, in a solo campaign -> select(range, view, species)
        -> next tick: ai_berserk (0x275b20) per actor, then the tick
```

| Piece | Rule |
|---|---|
| Fingers | the grip at or under `grip_max` (0.35: the grip sits under the middle finger); the index finger on the left trigger (`touch::LEFT_TRIGGER`, or the trigger pulled to `trigger_min`); the thumb on the stick, the thumb rest, X or Y (`touch::LEFT_THUMB`, or X or Y held, or the stick pushed to `stick_min`). A headset app that sends no touch bits still works through the analog and buttons |
| Hold | the three together for `hold_s` (0.25 s) starts it; releasing any, or the left hand becoming busy, ends it that step; the hold starts over |
| Free hand | the left controller is posted and usable, the player is a biped on foot, the unit holds no left weapon (no dual wield, slot `+0x213`), no two-hand support is engaged on the right gun (`gun_aim::held().orientation`), and the hand authority owns neither hand's interaction |
| Pose | while held the left hand's finger bones blend to frame 30 of the SMG's `first_person:dual:sprint:var0` over `blend_in_s` (0.12 s) and back over `blend_out_s` (0.15 s); only the 15 `l_*_low`, `_mid`, `_tip` bones change, each taking the pose's local rotation under its blended parent and keeping its own bone length. Shown only with the free hand at the controller (not on a gun, not dual wielded) |
| Reaction | living Grunts and Elites of another team than the player's within `range_wu` (20 world units, 61 m) of the camera and `view_deg` (50) of where the head faces (`select`): an Elite is sent to charge, a Grunt to panic. Both go through retail's `ai_berserk(ai, true)` (the guest function `0x275b20` the HaloScript builtin calls, `ai` naming one actor, `engine::hs_runtime::ai`). A berserking actor is scary to the Grunts around it (`matg` `berserking_actor_scariness`), which is what retail's own scare check turns into a Grunt's panic. There is no line-of-sight test and no revert: the actor stays berserk as a script's call would leave it |
| Solo only | the reaction is made only in a solo campaign (`SessionKind::Local`, the campaign, no Live rule refusing): it writes actors' state through a guest call, so co-op, lockstep, networked sessions and films never make it. The pose is the renderer's alone and shows in any session |

The pose is the cut sprint animation of the SMG. The single-wield SMG graph
(`any:any:any`) has no `sprint` overlay; its dual-wield set
(`any:dual:any`) binds `sprint` to `first_person:dual:sprint:var0`.

That clip is type 2 (a replacement overlay), 45 frames, codec 4, with 37
rotation channels and one translation. Frames 25 to 44 hold the pose: the `l_middle_*` bones at 12,
20 and 14 degrees from rest while the index, ring and pinky `_low` bones sit
at 76 to 78 degrees and their `_mid` bones at 80, the thumb at 73 and 57.
The battle rifle, needler, plasma rifle, shotgun, sniper rifle and rocket
launcher graphs each have a `sprint` overlay too; they were not read.
Reproduce: `H2_ISO=disc/halo2.iso cargo xtask probe fp-sprint-pose ascension 'smg\smg' first_person:dual:sprint:var0 30`.

The headset app posts `pad.touch` (bit 0 the left index on its trigger, 1 the
left thumb on a control, 2 and 3 the right's) beside the analog values
(`input_hands::headset::touch`; `pose.c` writes `"touch":N`). It binds
`trigger/touch`, `thumbstick/touch`, `thumbrest/touch` and the face buttons'
`touch` on each Touch profile, so the APK must be reinstalled for the touch
bits to arrive; until it is, the gesture runs on the analog trigger and the
buttons. A recorded pose (`vr_record`) carries no touch bits.

### Editing the grip live

The stock grip is a `vr-grip` item of the `content/vr` package, one YAML a
weapon (`vr_grip::VrGripDoc`, `workspace::vr_grip`): the contact (`grip.p`),
the muzzle (`barrel.tip`), the barrel axis and roll, and the arm policies.
Optional `grip.support` holds the measured left `retail_palm`, its artist-adjustable `offset`, the aim filter time constant
`settle_s` in seconds and an optional `shoulder` contact. Points are root-local
world units. Studio edits the contacts in centimetres.

The package holds the 20 weapons of the measured table
(`hand_pose::MEASURED_WEAPONS`, `defaults.rs`), generated from it, and each
item converts to `hand_pose::measured_grip` bit for bit
(`game::vr_grip_package` test `the_packaged_items_are_the_measured_table_bit_for_bit`;
`regenerate_the_measured_items --ignored` rewrites the files). The items change
no map.

The map loader reads `content/vr` from the checkout `h2 play` was built from
(`native_map::checkout_path`, so a game started from any directory finds it) at each load
(`vr_grip_package::install`) and makes each item the stock of its weapon
(`hand_pose::set_packaged_grips`, `hand_pose::stock_grip`), so a Studio Save is
the stock on the next load, with no rebuild: the watcher builds nothing for
`content/vr`. Studio started away from a checkout edits a copy in the data
folder's `vr` (`content::own_vr`), and the game reads the files changed there
over the package's. A weapon with no item, or a package that is missing or does not
read, keeps `hand_pose::measured_grip` and is logged once as a gap that names
the weapons.

`vr.grip.set` pins a different contact for the weapon in the right hand while
the game runs, with no rebuild, restart or map change. The table lives in
`native_render::hand_pose` (`edit.rs`):

| Part | Rule |
|---|---|
| Resolve | The map loader publishes each `weap` tag path with its datum once per load (`hand_pose::publish_weapons`). A call names the map, the full path and optionally the datum; each must match what the load holds. |
| Pin | A first-person extract reads the table once (`hand_pose::pin_grip`), before both eyes walk its rows. The edit draws only for its map, its load and its datum; another load or weapon draws the stock grip. |
| Generation | Each accepted set or reset takes the next generation; 0 is stock. A call's `base` must be the generation in force, or it is `stale_generation` and the last good grip stands. A new load drops the edit and takes a generation. The extract notes the generation it drew (`vr.grip` `applied`, `vr.rig` `gun.grip_generation`). |
| Lease | The session must be a solo game (`SessionKind::Local`) that no Live rule refuses. The weapon must already be in the right hand: the call never equips. |
| Shot | The live pin moves the drawn trigger contact. The convergence ray reads the stock support and muzzle (`game::vr_grip` test). |

Studio drags the contact through the one game session
([the grip edit](../../apps/studio/game-view.md#the-grip-edit)).

`vr.fit {on: true}` gives the edit to the player's left hand (`game_vr::vr_fit`,
driven by the hand-aim tick). The left trigger, held, moves the gun: its contact
goes the other way by as much as that hand goes in the drawn gun's frame
(`input_hands::gun_aim::in_root`), pinned under the same lease. X tells the
client where the left hand is on the gun, and Y that the last step is to go
back.

While it is on, the left hand neither steadies the gun nor makes a
gesture, and those three buttons do nothing else outside a menu
(`Headset::hold_fitting`). It lapses three seconds after the last call.

### Tuning is content

The numbers that shape how VR feels are data, not constants: the `vr-tuning`
item of the `content/vr` package (`tuning.vr.yaml`), read as
`vr_tuning::VrTuning`. The shipped file states every value the
engine had as a constant, so a package that leaves a field out, or has no item,
runs unchanged.

| Section | What it tunes | Read by |
|---|---|---|
| `hud` | the HUD plane's distance and size, the reticle's stand-in distance, and the headset's HUD layer quad (`layer_fov_deg`, `layer_distance_m`) | `native_render::immersive`; the layer's pair rides in the render record (below) |
| `scope` | the zoomed lens: ring, dimming, feather, art scale, label font and box | `native_render::immersive`, `frame_graph`, `game::hud_overlay` |
| `hand_aim` | convergence, the right stick's dead zone, rate, step, grace, the aim filter, the zoomed gain, the walk heading's dead band, the left hand's hold on a long gun's barrel | `input_hands::hand_aim`, `input_hands::gun_aim` |
| `rest` | hands at rest: the dwell, the still, leave and raise thresholds, the waist line | `input_hands::hand_rest` |
| `middle_finger` | [the middle finger](#the-middle-finger): the hold, the finger thresholds, the blend times, the reaction's range and view | `game_vr::middle_finger`, `native_render::hand_pose` |
| `snap` | the soft snap's cone, pull, friction, spring and zoom scales | `input_hands::hand_snap` |
| `limits` | how far the gun and grip may go from the head | `input_hands::hand_limits` |
| `haptics` | the pitch band, gate, rumble tones and floor | `input::haptics` |
| `bench` | the desktop test headset's eye separation and field of view | `game_vr::head_pose_server` |
| `chase_look` | a chase camera's deadzone and swing | `game_vr::head_pose_server` |
| `eye_height` | how far the eye may go under and over the unit's camera, metres (`below_m`, `above_m`), and how much higher than it a head at the recentre height is (`lift_m`, 0) | `game_vr::head_pose_server::eye_lift_for` |
| `cull` | the reprojection latency and the floor and ceiling of the cull margin | `native_render::immersive` (`reprojection_margin`) |
| `hand_pose` | the grip's place with no weapon root, the fist of a weapon with no grip | `native_render::hand_pose` |
| `arm_ik` | the arms' IK: the shoulders, the body heading's dead zone, rate, lag and lean, the elbow pole, its hand-place terms, bias and smoothing, reach and stretch, the shoulder's reach shift, the forearm twist, the upper arm's fade, the two-handed span and fore-grip reach, the free wrist, the retail layers' weights, settle time and travel ([Arms from the hands](#arms-from-the-hands)) | `native_render::hand_pose::arms` |
| `own_body` | the own body: on or off, the neck under and behind the eye, how much height it follows, the near-eye radius and a node's reach ([The own body](#the-own-body)) | `native_render::hand_pose::body` |
| `menu` | the menu panel's distance, width, drop, the laser's hand, thickness and dot, the trigger's click levels, whether the main menu is a panel, how a panel follows the gaze, a cutscene's screen | `game_vr::menu_panel`, `native_render::immersive::latch_for_draw` ([vr-menu-panel.md](vr-menu-panel.md#tuning)) |
| `stream` | `foveation`: `inset` (default) or `warp` ("Inset foveation"); `overscan_deg`: the margin drawn past the headset's fov (20; `warp` is sized for 12); for `warp`, `render_scale` (the eye's drawn size over its encoded size, "Frame budget") and `eye_cap` (the largest encoded eye at VR Resolution 100, 2064x2304); for `inset`, `inset_deg` (40), `inset_ppd` (18), `periphery_ppd` (8), `periphery_scale` (1.8) and `inset_feather` (0.15); `ten_bit`: the stream is HEVC Main10 (true, "Ten-bit stream") | `game_vr::head_pose_server::draw_sample` |
| `controls` | the Touch input each action is on, on foot, in a vehicle and with a weapon in each hand ([input.md](../../platform/input/input.md#headset-controllers-cratesplatforminput-hands-headsetrs-handsrs)) | `input_hands::headset::state_with` |
| `pacing` | the eye stream's sender: `window` (2 frames on their way), `link_limit_ms` (20.833), `decode_limit_ms` (25), `over_frames` (18), `step_down_percent` (85), `step_up_percent` (105), `calm_s` (1), `min_mbps` (20), `max_mbps` (0: by VR Resolution), `stale_frames` (3), `key_gap_ms` (100) ([The eye wire](#the-eye-wire)) | `game_vr::head_pose_server::eye_wire_serve`, `game_vr::head_eyes::default_mbps` |
| `grunt_throw` | a thrown Grunt's speed cap and gain, its spin, the throw assist's cone, share, maximum and range, the hand's pulses | `game::grunt_carry_glue` ([vr-grunt-carry.md](vr-grunt-carry.md#throw)) |

Each reader calls `vr_tuning::get()` where it uses a value, so a change reaches
it at its next tick or frame. The map loader installs the package's item with
the grips (`game::vr_tuning_package::install`, the same folder and the same
point as `game::vr_grip_package`): a package with no item, or one that does not
read, leaves the defaults and logs the cause once. The `vr-tuning` builder
(`workspace::vr_tuning`) refuses a file with an unknown field, a wrong format,
or a value a reader would divide by.

`vr.tuning` answers the tuning in force; `vr.tuning.set` puts a whole tuning
(fields left out take their defaults) or `{reset: true}` in force while the game
runs, in a solo game only (the same lease as the grip edit), and an unusable
value is refused with nothing changed. A saved edit to the YAML takes the next
map load.

Determinism: the item has client scope. Every field shapes one player's input
(the aim the player's own controller writes) or what that player sees and
feels, and the simulation reads none of them, so peers may differ. A value the
simulation reads does not belong here; it belongs in an item of sim scope.
The one exception is `grunt_throw`: the carrying player's glue reads it at a
release to set the thrown body's velocity and spin, so a match whose players
carry Grunts shares one package.

The headset's HUD layer takes its size and distance from the render record, not
a constant of the app: `hud.layer_fov_deg` and `hud.layer_distance_m` are the
floats at offset 180 of the record body (version 5, 240 bytes), and the app sizes
the quad from the record of the picture it shows (`hud_quad_valid`, then
`hud_width_m`, `hud_height_m` in `hud_layer.h`). A record whose pair cannot
size a quad shows no HUD layer.

Tests: `vr_tuning` `the_defaults_are_the_constants_they_replaced`
and the parse tests; `input` `vr_tuning_reaches` (a changed value reaches the
hand-aim, snap and gain readers); `game::vr_tuning_package` (the repo item
equals the defaults, an installed item reaches the reader);
`game_vr::vr_tuning` (the live set and reset); `render_record` fixture and
`ship/platform/quest/test/record_test.c` (the layer quad in the record).

### World scale

One process-wide scale (`frame_types::world_scale`) sets how many metres a
world unit stands for: `3.048 x scale`, scale 1 by default, 0.5 to 2. Both
places that turn tracked metres into world units read it: the eyes' offsets,
the IPD and the head's motion (`immersive::eye_camera`), and the hand's
position in the aim ray (`input_hands::hand_aim`). Above 1 the world looks bigger
(a smaller IPD and less head and hand travel in world units); below 1,
smaller. Retail's scale 1 can read as close and cramped in a headset.

| Control | Rule |
|---|---|
| `vr.scale`, `vr.scale.set {scale}` | read and set it live, clamped ([agent-api-input.md](../agent/agent-api-input.md)) |
| `vr.fit` | the left hand moves the hold with the headset on ([Editing the grip live](#editing-the-grip-live)) |
| `vr.grip`, `vr.grip.set`, `vr.grip.reset` | read the grip table, pin or drop the right weapon's grip contact live ([Editing the grip live](#editing-the-grip-live)) |
| `vr.world_scale` setting | percent, 50 to 200, default 100, no menu row; the setting store applies it at launch and on each change (`render_glue::render_options`), `settings.set` works while playing |

Only the headset's eye and hand mapping changes. Sim distances, the HUD's
own metres and the flat view do not.

### The immersive profile

The eye wire and `GET /eyes?profile=immersive` (`questsim`) select the
headset's encode (`head_eyes::Profile::Immersive`); bare `/eyes` stays the page's
preview above (x264, H.264). The encoder then takes the full frame, both
eye targets side by side, cropped to even sizes and not halved.

#### The in-process encoder

On macOS the encode is a `VTCompressionSession` in the game's process
(`head_eyes/vt.rs`, plain C FFI to VideoToolbox, CoreMedia and CoreVideo)
instead of a pipe to ffmpeg, which cost a 14 MB write and ffmpeg's own copy
into VideoToolbox on every frame (fed to sent 40 to 50 ms). The encoder
thread (`head_eyes::encoder::run`) takes the newest frame from the inbox
and encodes a `CVPixelBuffer` from the session's own pool (IOSurface-backed,
420v, limited range) without another copy.

The readback writes that buffer itself, so no `Vec` of the picture exists
on this path:

| Step | Where |
|---|---|
| The live session lends its pool (`vt::Session::lend`, kept in `head_eyes::LENDER` until the session drops) | encoder thread |
| The frame writer asks `head_eyes::landing()` for a `gfx::readback::RowSink` and a slot, and gives the sink to the `Readback` (`with_eyes_sink`) for an NV12 read | render thread |
| `Renderer::read_eyes_async_into` hands the sink and the read's size to `PipelinedReader::start_buffer_into` | render thread |
| On the mapping the `gfx-readback` worker calls `RowSink::take` with the mapped bytes: a pool buffer is borrowed, locked and filled per plane at its own stride (`gfx::readback::copy_nv12`, `copy_strided`), and left in the slot as `head_eyes::Landed`; the answer carries an empty `Vec` | `gfx-readback` |
| `head_eyes::frame_in` takes the picture from the slot (`Pixels::Landed`); the encoder passes it to `vt::Session::encode_picture` | answer thread, encoder thread |

The sink declines (the rows then stay in the `Vec`, as before) for a size
other than the session's, a short read, or an exhausted pool. With no live
session (the ffmpeg sidecar, the preview, an RGBA read for `vr.capture`) no
sink is given, and the rows are a `Vec`. A landed picture whose session was
replaced by a new size is dropped, not encoded.

| Setting | Value (`head_eyes/hevc_units.rs::properties`) |
|---|---|
| Codec, profile | HEVC, Main10 over P010 by default (`stream.ten_bit`, "Ten-bit stream"), Main over NV12 when it is off; level chosen by the encoder |
| Encoder specification | hardware encoder enabled, low-latency rate control |
| Real time, reordering, delay | RealTime true, AllowFrameReordering false, MaxFrameDelayCount 0 (best effort) |
| Frames inside | One. The encoder thread flushes each picture before submitting another. A dropped picture retires its own pose. The next submission retries its forced key, refresh or reference acknowledgements. A retried refresh carries the whole HUD. |
| Rate | AverageBitRate follows the configured and feedback-limited Mbps. ExpectedFrameRate is 72. `vt::EncodeClock` advances presentation timestamps by actual submission time, capped at two refresh intervals after a pause. `vt::Session::set_rate` changes rate without a restart. |
| Key picture | the first frame, the first after a feed gap of 250 ms, and a recovery the session cannot answer with a refresh (ForceKeyFrame); no periodic key (`KEY_INTERVAL` 0, MaxKeyFrameInterval unset), so no once-a-second burst |
| Long-term references | EnableLTR, optional: where the encoder takes it, each sample's `RequireLTRAcknowledgementToken` rides the wire as the `FRAME`'s token, the decoded ones come back as `AcknowledgedLTRTokens` on the next frame, and a recovery is a `ForceLTRRefresh` P frame instead of a key (`head_eyes::feed_direct`, `prepare`) |
| Speed, references | none set: the encoder's own quality and reference choices stand (RealTime, no reordering and MaxFrameDelayCount 0 keep it low-latency) |
| Refused properties | only the essential ones fail the session; a refused optional property (MaxFrameDelayCount, which some encoders answer with OSStatus -12900, the frame rate, the colour tags) is logged once and the session carries on |
| Colour | BT.709 primaries and matrix, sRGB transfer, on the session and on each buffer |

The output callback frames each sample as the headset already reads it
(`hevc_units::annexb_unit`): the access-unit delimiter (type 35) first, on a
key picture the VPS, SPS and PPS from the sample's format description, then
each length-prefixed NAL behind a four-byte start code.

A contiguous CoreMedia sample is read in place. A split
sample uses a copy. The ring stores the record and HUD beside the unit,
so the wire writes the headers and payloads together with `write_vectored`
without copying the video into slice packets. A new size or encoder epoch makes a new session; a new rate
does not.

The fallback is the sidecar below. When the session cannot be made, a
property it needs is refused, or a frame fails (an earlier build saw every
session in the game's process answer kVTVideoEncoderMalfunctionErr after its
first frame, `docs/engine/native-render/notes/2026-12-01-vt-poisoned-in-game.md`),
the encoder thread logs `head eyes: direct VideoToolbox unavailable (<why>);
falling back to the ffmpeg sidecar` once and runs the sidecar for the rest of
the process. The sidecar also stays the preview's encoder and the only one
off macOS. The HEVC SPS's VUI colour is whatever VideoToolbox writes from the
session's colour tags; the sidecar's bitstream filter forced it, so the first
run on the headset checks the stream's VUI.

#### The sidecar

The immersive sidecar encodes with VideoToolbox HEVC (`hevc_videotoolbox`,
Main profile, `head_eyes::default_mbps` (150 Mbps at the default VR Resolution of 125, stepped down by the eye wire's rate when the link or decoder falls behind; each step restarts the sidecar); the encoder picks the level and tier):
`-realtime 0 -prio_speed 1 -bf 0 -flags +low_delay -max_ref_frames 1`, no lookahead, a
key every 72 frames, an access-unit delimiter (HEVC type 35) ahead of every
frame from `hevc_metadata=aud=insert`, `-fps_mode passthrough`, `-f hevc`.
`-thread_queue_size 1` goes ahead of `-i`: ffmpeg's demuxer thread otherwise
reads up to 8 whole frames (14 MB each) ahead of the encoder, a queue of the
oldest frames behind the encoder thread's newest-wins inbox
(`head_eyes::encoder::INBOX`), so a busy encoder showed as fed-to-sent delay
instead of as a replaced frame. With one slot the stdin write blocks while the
encoder is busy and the stale frame is the one the inbox replaces. The
encoder's other latency options are in the
[latency note](notes/2026-12-03-eye-stream-latency.md).
`-realtime 0` sustained 72 fps at 3840x1920 on the first bench (103 fps for
HEVC, 107 for H.264, against 59 for H.264 with `-realtime 1`); the numbers
at the stream's own sizes are in the bench note's "HEVC at 150 Mbit/s"
section ([the bench note](notes/2026-12-02-immersive-encoder-bench.md)).

The elementary stream's SEI encoder reads HEVC's
two-byte NAL headers (`render_record::Codec`): the AUD is type 35, the
parameter sets 32 to 34, a slice 0 to 9 or 16 to 21, the IDR 16 to 21, and
the SEI NALs are prefix SEI, type 39 (`0x4e 0x01`).

The immersive sidecar takes NV12 (`-pix_fmt nv12`, no scale filter), 1.5
bytes a pixel against RGBA's 4: a 4128x2304 frame at 72 fps is 1.0 GB/s down the
pipe, where RGBA is 2.7. The renderer converts on the GPU: a readback asks
for `native_render::EyeFormat::Nv12`, and `Renderer::read_eyes_async` runs
the side-by-side stream texture through the compute pass `gfx::nv12::Nv12Pass`
(`crates/platform/gfx/src/nv12.rs`, `nv12.wgsl`: one invocation per 4x2
encoded pixels, each read through the foveation warp, luma bytes packed in
words, chroma from each 2x2 block's mean colour), and reads its storage buffer through the same pipelined reader as
the RGBA read (`PipelinedReader::start_buffer`). The answer is told the
format it got. The pass takes a width that is a multiple of four and crops an
odd last row; any other size, a readback `vr.capture` also asks of, the
test card and the window's frame all come as RGBA, and the encoder converts
those on the CPU with `gfx::nv12::reference`, the version the pass is
tested against (within one code value), so the sidecar's input stays NV12.

#### Ten-bit stream

The in-process encoder streams HEVC Main10 by default, the VR tuning's
`stream.ten_bit` (read live: `vr.tuning.set` switches it on the next
frame, the session is remade at the other depth and its first picture is a
key). Eight-bit limited range has 219 luma codes, and the foveation warp's
bilinear squeeze lands between them, so a dark scene or a sky ramp bands;
ten bits has four times the steps (Y 64 to 940, Cb and Cr 64 to 960), the
same BT.709, sRGB-transfer, limited-range tags.

| Step | What |
|---|---|
| Choice | `head_eyes::wants_ten_bit`: `ten_bit` on, the in-process session is the encoder (the sidecar takes NV12, so it stays 8-bit), VideoToolbox has not refused Main10, and the headset has not asked for 8-bit (`hevc_units::stream_depth`) |
| Read | `native_render::EyeFormat::P010`: `Nv12Pass::convert(.., Depth::Ten)` writes each sample as a little-endian `u16` holding its 10-bit code shifted left six (`nv12.wgsl`, `Params.ten`), 3 bytes a pixel; the CPU version is `gfx::nv12::reference_at(.., Depth::Ten)` (within two codes) |
| Land | `Picture::fill` writes the rows into a `kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange` pool buffer (`gfx::readback::copy_p010`); a pool of the other depth takes none of a read, which then arrives as a `Vec` and remakes the session |
| Encode | `vt::Session::new(.., ten_bit)` asks `kVTProfileLevel_HEVC_Main10_AutoLevel`; the SPS's `general_profile_idc` is 2 |
| Mac refuses Main10 | the log says `head eyes: VideoToolbox refused HEVC Main10 (...); streaming 8-bit Main` once, the frame is lost and the stream is 8-bit from the next |
| Headset cannot decode it | the app's eye wire `HELLO` leaves out the Main10 bit when no hevc decoder lists Main10; when configure, start or the input queue fails on Main10, the app logs `codec: HEVC Main10 cannot be decoded here` and reconnects with a `HELLO` without it. The game waits up to 500 ms for that `HELLO` before its first session (`eye_wire_serve::APP_HELLO_WAIT`) and sets the depth from it (`head_eyes::set_client_eight_bit`), so it stays 8-bit until a headset connects with the bit. `questsim`'s `/eyes?profile=immersive&ten=0` asks the same |

On the headset `codec.c` reads the SPS's profile from each key unit: a
unit whose profile differs from the running decoder's rebuilds the decoder
(a change of bit depth is not followed in place), and Main10 is configured
with `profile` 2. `limits.c` logs whether any hevc decoder lists Main10
(`decoder ...: HEVC Main10 listed`); one that lists none makes the app ask
for 8-bit at once. The decoder writes a 10-bit surface that the external
OES sampler converts to RGB at full precision, so the 10-bit steps reach
the eye with no 8-bit step in between.

An immersive frame read as RGBA (`vr.capture` asked the same frame) is the
eyes as drawn; `head_eyes::stream_pixels` warps it with
`gfx::nv12::reference_warped`, so the stream keeps its size.
The preview stream stays RGBA.

A feed gap past 250 ms ends the sidecar and the next frame
starts a new one, so the first unit after a gap is an IDR.

### Frame identity

On immersive `/eyes`, every access unit carries the frame's render
record as a UUID SEI NAL ahead of its first slice
(`crates/extensions/game-vr/src/render_record.rs`): the NAL is an HEVC prefix
SEI (type 39, header `0x4e 0x01`), payload type 5, a 16-byte UUID (`h2recomp-render` and a version byte, 5)
and a 240-byte little-endian body (version 5, mode, flags (bit 0: HUD layer,
bit 1: immersive main menu), epoch, frame id, pose
id, XrTime in ns, the head pose, both eyes' poses and four fov angles,
both eye rectangles, the foveation's four parameters, the HUD layer quad's field of view and distance,
both insets' rectangles (zero: no inset) and windows and the feather ("Inset foveation"); the offsets are on `render_record::encode_body`),
emulation-prevented like any NAL. The sidecar emits one unit per frame
fed and no B-frames reorder them, so the units take the records of the
frames fed, in order. `head_eyes::Entry::elementary` inserts SEIs for
`/eyes`. The eye wire sends the record body in `FRAME` and tile bytes in
`HUD` directly from the ring entry. The headset reads the body
with `record_decode` (`ship/platform/quest/app/src/main/cpp/record.c`);
`codec.c` maps each frame's PTS to its wire seq and, after each
`updateTexImage`, finds the picture's record by the SurfaceTexture
timestamp (`codec_latched_record`).

### The app's submission

The Quest app opens the eye wire (`GET /eyes/wire`,
`ship/platform/quest/app/src/main/cpp/stream.c`) and configures the decoder
(`video/hevc`, `c2.qti.hevc.decoder` by name, `KEY_LOW_LATENCY` set; the
low-latency decoder variant stops at 70 Mbps) for
6192x3456 at most (the decoder's `max-width`, `max-height`; the stream is about 5160x2760) with BT.709 limited-range colour keys (`codec.c`). Each frame, after `updateTexImage`, `xr.c` reads
the latched picture's render record (`codec_latched_record`) and submits
by its mode:

| Record | Submission |
|---|---|
| mode 1, epoch equal to the app's | `gl_blit_eye` (`gl.c`) draws each eye's record rect over that eye's half of the swapchain image: a full-viewport quad, no screen in the world. The fragment shader un-warps the rect with the record's foveation ("Foveated encoding") and lays the eye's inset over its centre ("Inset foveation"). The two `XrCompositionLayerProjectionView`s carry that record's eye poses and fovs, in LOCAL space |
| mode 1, another epoch | the picture is dropped, once-logged; the frame ends with no layer: black |
| mode 0, or no record | the floating screen: a world-locked quad per eye, placed 2.4 m along the view's level OpenXR forward axis when it appears or recentres (`xrmath.c`, `xm_screen_ahead`) |
| mode 1 with the record's `hud` flag (flags bit 0, record v2) | the projection layer as above, then one `XrCompositionLayerQuad` after it: VIEW space (`g_view`), pose (0, 0, -`rec.hud_distance_m`) m (`hud.layer_distance_m`, 0.6 m shipped, the owner's pick; 1.2 m was the first pick, past arm's reach, and 0.6 and 0.9 m were felt as too close with a quad sized in metres: the quad is sized by angle now, `hud.layer_fov_deg`, so a nearer quad is a smaller one), `hud_width_m(rec.hud_fov_deg, rec.hud_distance_m)` x `hud_height_m(...)` (`hud_layer.h`: the width that spans `hud.layer_fov_deg`, the game camera's 70 degrees horizontal shipped, at that distance, 1.68 x 1.26 m, the canvas's 4:3; both numbers ride in the render record, and a record whose pair cannot size a quad (`hud_quad_valid`) shows no HUD; the headset's field is about 100 degrees, so the corners stay in view), both eyes, flags `HUD_LAYER_FLAGS` (`BLEND_TEXTURE_SOURCE_ALPHA`, not `UNPREMULTIPLIED_ALPHA`: the compositor makes `src + dst * (1 - alpha)`). It reads the HUD swapchain, a 1280x960 `GL_SRGB8_ALPHA8` image set. Without the flag, or in a floating or dropped frame, no quad is submitted |

An immersive frame is the whole view: its projection layer carries no
source-alpha blend flag and no passthrough layer lies under it, and the
environment blend mode is OPAQUE (chosen from the runtime's list, not its
first entry). Everything the picture does not cover is therefore black,
and the swapchain image is cleared black before each blit. The floating
screen keeps passthrough and the alpha blend.

### The HUD layer in the app

The quad holds the HUD of the picture shown. `codec_frame_hud` keeps each
wire `HUD` payload by frame id, separate from the decoder input.
`codec_update_texture` latches the
picture and applies every payload up to its frame id, in order, to a
1280x960 canvas (`hud_apply`: a `full` payload clears first, each tile is
a QOI file at a pixel origin, decoded by `qoi_decode`, each pixel through `hud_layer_pixel`: colour
premultiplied in linear light for the sRGB swapchain, which decodes it to linear
before it blends; opaque, clear and added light, colour above alpha, are kept
as drawn), so a unit the decoder dropped still lands its tiles.
`xr.c` uploads the canvas to the HUD swapchain image it acquires,
whole, when that image is behind the canvas's generation (the swapchain
rotates its images), rows flipped for GL. A held picture is resubmitted
with the same canvas. `ship/platform/quest/test/record_test.c` pins the SEI,
QOI, canvas, the quad's angle, the layer flags, the swapchain format and the pixel rule; `ship/platform/quest/sim/questsim.c` writes the canvas as
`<out>-hud.pam`.

### Overscan

A picture is shown 100 to 150 ms after the pose it was drawn from, so a
head turn moves the view past the picture's edge. The stock policy in
`crates/platform/xr-projection/src/lib.rs` widens the headset's field of
view by 20 degrees per side (the VR tuning's `stream.overscan_deg`, live through `vr.tuning.set`) and caps the angles at 85 degrees.

The pose server publishes one stereo sample with the recentred eye
cameras, LOCAL-space stream pose, extent and projection generation. The
renderer latches the sample once for both eyes. The asynchronous
readback carries the exact sample into the frame's render record.

`overscan_extent` grows the recommended eye extent by the stock ratio of
widened to recommended tangent spans. Then `eye_extent` fits it inside
`eye_cap`, the tuning's `stream.eye_cap` (2064x2304 at VR Resolution 100,
2580x2880 at the default 125), for the stream. Live projection changes keep that stock extent
so iterating on the projection keeps the encoder's dimensions.

The compositor reprojects the view from the pose the picture was
rendered at to the pose at display time, so head motion between the
game's render and the display is timewarped rather than waited out; the
frame ends at the current predicted display time. A picture the codec
holds over a refresh is submitted again with the same record poses.
The swapchain is the runtime's recommended per-eye extent, twice as
wide for the pair, and the app reports that extent in the immersive
post.

`ship/platform/quest/sim/run.sh` reads the same record from the stream
(`record.c`) and, for an immersive picture, writes what each eye's
swapchain image gets (the rect blit) and prints the record's poses;
a floating picture is drawn as the screen.

### Live projection

The agent can set the overscan margin for the next accepted pose or
reset it to the tuning's `stream.overscan_deg`. The reply gives the selected margin and the
projection generation in the latest accepted sample.

```sh
h2 agent vr.projection.set '{"overscan_degrees":8}'
h2 agent vr.projection.set '{"reset":true}'
```

The macOS development module runs just the stereo projection math.
Start the host with the trusted absolute artifact directory described in
[switches.md](../../runtime/switches.md). Use the same directory with
`scripts/build-xr-projection` and give each build a new positive generation.

```sh
scripts/build-xr-projection 1
h2 agent vr.projection.reload '{"generation":1}'
h2 agent vr.projection
h2 agent vr.projection.revert '{"generation":0}'
```

The host validates the candidate's version, size and stereo output.
Invalid output in either eye recomputes both eyes with a known-good
policy. Reload and revert take effect at the next accepted pose.

The ABI covers scalar angles and fixed-size arrays. The host retains
ownership of the poses, transport, encoder and renderer. Load only
trusted development modules because their code runs in the host process.

[Projection API](../agent/agent-api-input.md#vrprojection-live-headset-projection)

### Colour and the test card

Colour is one chain, each link named and tested:

| Link | Value | Where |
|---|---|---|
| Game readback | sRGB-encoded RGBA8 (`Rgba8Unorm` sink, the same values the flat window shows) | `gfx::presenter::SINK_FORMAT` |
| RGB to YUV | the compute pass: full-range input used as it is, BT.709 matrix (Kr 0.2126, Kb 0.0722), limited range (Y 16 to 235, Cb and Cr 16 to 240; four times that at ten bits, "Ten-bit stream"), chroma from each 2x2 block's mean; the sidecar's `-pix_fmt nv12` runs no filter | `gfx::nv12` (`Nv12Pass`, `reference`) |
| Encoder tags | `-colorspace bt709 -color_primaries bt709 -color_trc iec61966-2-1 -color_range tv` | `immersive_args` |
| SPS VUI | `hevc_metadata` writes `colour_primaries=1 transfer_characteristics=13 matrix_coefficients=1 video_full_range_flag=0`, whatever the encoder wrote | `IMMERSIVE_BSF` |
| Decoder | `color-standard` 1 (BT.709) and `color-range` 2 (limited) in the MediaFormat, so a decoder that ignores the VUI converts the same way | `codec.c` |
| Sampling | the external texture arrives as RGB; the shader decodes the sRGB curve exactly (`c / 12.92` below 0.04045, `((c + 0.055) / 1.055)^2.4` above), not `pow 2.2` | `gl.c` |
| Swapchain | `GL_SRGB8_ALPHA8`: the store re-encodes, so the round trip is the identity | `xr.c` |

`head.testcard {on}` (agent API, `crates/extensions/game-vr/src/head_testcard.rs`)
sends a known card through the real encoder in place of the eyes, at the
size the eyes were read at, each eye the same picture: a white one pixel
border (the frame's true edge), a 16-step grey ramp, the eight colour
patches (red, green, blue, cyan, magenta, yellow, white, black), a gamma
check (a solid grey of encoded value 188, which is 50% linear light, beside
one pixel black and white lines that average to the same; they match on
screen only when the path decodes sRGB exactly), and four gratings of one,
two, three and four pixel period. `ship/platform/quest/shot.sh <dir> [name]`
takes a headset screenshot (the capture service `com.oculus.metacam`) and
pulls it into `<dir>`. Compare: patch values and the ramp's steps show the
matrix and range, the gamma pair the transfer, the gratings and the border
the resolution the headset actually resolves. The screenshot is the
compositor's picture, so it also carries the lens correction and the
JPEG's loss: compare ratios and hues, not single codes.

```
h2 agent head.testcard '{"on":true}'    # {"on": true, "was": false}
ship/platform/quest/shot.sh /tmp/card card   # -> /tmp/card/card.jpg
h2 agent head.testcard '{"on":false}'
```

### Resolution

The stream's size limit is the decoder's and the encoder's. The Quest 3's
`c2.qti.hevc.decoder` takes up to 8192x8192, 4096x2304 at 210 fps, 160 Mbps
and level 6.2 (High tier, profile Main); its low-latency variant stops at
70 Mbps, so the app asks for the normal one by name. `eye_cap` (about 2580x2760
per eye, 5160x2760 side by side by default; HEVC level 6.2 allows 35.65 million
luma samples and the app's decoder frame, `codec.c`, takes 8192x4608) is the encoder's: `hevc_videotoolbox` on an
M1 Max encodes about 9.5 million pixels a frame at the rates in the
[bench note](notes/2026-12-02-immersive-encoder-bench.md) ("HEVC at 150
Mbit/s"), and the sidecar's pipe, which carries NV12 (1.0 GB/s at 72 fps, where
RGBA's 2.7 GB/s was past the 2.4 GB/s the pipe moved) and no longer runs
swscale, is not a limit ahead of it.
One session encodes both eyes as one picture, and that is the stream's
limit on an M1 Max only if `encode_work` (`vr.stream.status` timing: `encode` is `encode_queue`, the wait to be submitted, plus `encode_work`, submit to unit out) is high: the bench puts the encoder at about 10 ms a frame, so an `encode` of 33 ms was most likely a frame delay of 1 holding each frame for the next submit. The M1 Max has two media engines; a session per eye (each
2064x2208, one per engine) would use both, but it is a wire change, not
a setting. It needs a second ring and unit stream per eye with the render
record and HUD SEI on each, a second `MediaCodec` and GL texture per eye
in the app (`codec.c` and `stream.c` hold one decoder, one ring and one
texture as globals), and a pairing rule so the headset shows a left and a
right of the same game frame. The Quest 3 runs two hardware HEVC decoders
at this size only if its decoder limits report two instances, which the
app's decoder log line does not yet say. Not built; one decoder per eye is
the design to take (stitching one picture back from two would put a copy
on the headset's GPU for nothing), and the owner needs a new APK for it.
The Quest stream stays within the decoder's 160 Mbit/s ceiling. The game
feeds 20 to 40 frames a second, below the 72 Hz the stream is sized for;
the headset reprojects between pictures.

Pixels per degree at the centre follow from the drawn extent over the
tangent span of the widened fov. For a 110 degree eye (tangent span 2.86)
the headset's own recommended 2064 pixels are about 12.6 per degree at the
centre; widened by 12 degrees a side (span 4.71), the stream's 2580 pixels
leave about 9.6, and the foveated eye, drawn at 3612, keeps about 13.4 (below;
[the sweep](notes/2026-12-07-vr-centre-sharpness.md)); inset foveation
keeps 18 in the centre at a 20 degree margin ("Inset foveation").
The headset panel's quoted 25 per degree is its optical centre, which the
recommended render does not reach either. Past the cap more pixels need a
faster encode (10-bit Main10 is the other open step), not another decoder.

The app logs each avc and hevc decoder's limits once at start
(`ship/platform/quest/app/src/main/cpp/limits.c`, `MediaCodecList` and
`VideoCapabilities`): the widest and tallest size, whether 4096x2304 and
72 fps are supported, the frame rate it holds at that size, the bitrate
ceiling and the highest level constant. Read them with
`adb logcat -s h2quest | grep decoder`; the size cap and the level are
chosen against those lines.

The VR Resolution row (Settings > Video > Graphics, `graphics.vr_resolution`,
`H2_VR_RESOLUTION`, 50, 75, 100 or 125 percent, default 125) scales the
headset's recommended per-eye extent (2064x2208 on a Quest 3) and the `eye_cap`
by the same percentage (`head_pose_server::eye_extent`, `eye_cap`), and the
default bitrate by its square (150 Mbit/s at 125, 96 at 100, held to 40 to 150). It is live; the rate follows at the next
encoder restart. 125 is the bench's 150 Mbit/s case.
`vr.stream.status` `timing` breaks a frame's time into stages
([agent-api-input.md](../agent/agent-api-input.md)).

### Foveated encoding

The `warp` mode (`stream.foveation: warp`), and the periphery of the
`inset` mode ("Inset foveation"). A rectilinear eye spends its pixels evenly in the tangent, so the wide
overscanned edges get far more pixels per degree than the centre (about
6.5 times as many at 67 degrees). The stream moves them to the centre, as
ALVR and Virtual Desktop do: each eye is drawn larger than the stream's
eye, squeezed into it before encoding, and un-warped by the headset as it
draws. The encoded size (`eye_cap`, a tuning value) and the 150 Mbps stay as they are.

```
 drawn eye (2890 wide)          encoded eye (2064 wide)
 |edge | ramp |  centre  | ramp | edge|      |e|ramp| centre |ramp|e|
 |1 px per 4  |   1:1    |      |     |  ->  | |    |  1:1   |    | |
```

Each axis is a separable odd curve `y = F(x)` from the drawn eye to the
encoded one, both -1 to 1 across the eye (`crates/platform/gfx/src/foveation.rs`,
`Axis`):

| Drawn `abs(x)` | Slope `dy/dx` | Drawn pixels per encoded pixel |
|---|---|---|
| 0 to `CENTRE` (0.4) | `scale` | 1 |
| `CENTRE` to `CENTRE + ramp` | falls linearly from `scale` to `scale / EDGE_RATIO` | 1 to 4 |
| past the ramp, to 1 | `scale / EDGE_RATIO` | `EDGE_RATIO` (4) |

`scale` is drawn over encoded pixels on that axis (the VR tuning's
`stream.render_scale`, rounded to even sides by `render_extent_at`; the
tables below are worked at `gfx::foveation::RENDER_SCALE`, 1.4, unless a table says otherwise. At 1 or less
the eye is drawn at the encoded size and sent unwarped), and the ramp's width is what
makes `F(1) = 1` (0.438 for the stock numbers). The slope is continuous, so
there is no seam, and the ramp's quadratic inverts in closed form.

| Piece | Where |
|---|---|
| Sizes | `head_pose_server::draw_sample`: `encoded` is the stream's eye (`eye_extent` of `overscan_extent`), `extent`, the eye targets, is `render_extent_at(encoded, vr_tuning::get().stream.render_scale)` |
| Squeeze | `Renderer::read_eyes_async`: `immersive::stream_warp` builds the `Warp`; `nv12.wgsl` reads each encoded pixel at `F⁻¹` of its position, bilinear within its eye, in the NV12 pass itself (no extra pass); the answered draw's `warped` names it |
| CPU version | `Warp::sample`, `gfx::nv12::reference_warped`: the GPU pass is tested against it, and it squeezes an immersive frame read as RGBA |
| Carriage | the render record's last 16 bytes: scale x, scale y, centre, edge ratio (f32), so the headset always un-warps with the frame's own parameters; a scale of 1 or less is no warp |
| Un-warp | `record_fov_axis` and `record_fov_forward` (`record.c`); `gl.c`'s fragment shader samples the rect at `F(t)` (`fovForward`, uniforms `uFovX`, `uFovY`); the floating screen passes the identity |

At the centre of a 110 degree eye widened by a 12 degree margin (what
`warp` is sized for; the default margin, 20, is inset foveation's; 12 degrees a side,
tangent span 4.71; the stream's eye is 2580 wide at VR Resolution 125),
pixels per degree are the drawn extent over the span, and the edge's are the
centre's times `1 + tan^2` of the edge angle (67 degrees):

| | Drawn eye | Encoded eye | Centre px/degree | Edge (67 degrees) px/degree |
|---|---|---|---|---|
| no warp | 2580 | 2580 | 9.6 | 63 |
| foveated (1.4) | 3612 | 2580 | 13.4 | 22 |

At 20 degrees a side (span 7.46) the same stream gives 6.0 and 8.4 centre;
[the sweep](notes/2026-12-07-vr-centre-sharpness.md) tabulates margins,
scales and sizes. The levers are `stream.render_scale` (GPU time by its
square, at most 1.8: the stock warp cannot close above 1/0.55),
`stream.overscan_deg` and `stream.eye_cap`.

Along the whole span the density stays at or above the centre's. The
cost is the draw: two eyes of 3612x3864 or so, about twice the pixels of
the encoded pair (about 32 ms of GPU time and 32 ms of encode by the model, about
31 frames a second; [the sweep](notes/2026-12-07-vr-centre-sharpness.md)). `vr.capture` reads the eyes as drawn, not squeezed; the
test card goes out at the encoded size with no warp.

Tests: `gfx` `foveation::tests` (round trip within half a pixel, monotonic
and continuous with a continuous slope, the centre 1:1, bad parameters the
identity), `nv12::tests` (`the_warped_reference_keeps_the_centre_one_to_one`,
`the_gpu_warp_matches_the_warped_reference_within_one_code`), `game`
`render_record::tests::the_foveation_round_trips_through_the_sei`, and
`ship/platform/quest/test/record_test.c` (`fov_tests`: the same knots, `F(1) = 1`,
a ramp value, monotonic, the identity cases).

### Inset foveation

The default (`stream.foveation: inset`). One planar view per eye at the
centre's density costs its square across the whole widened field: a 20
degree margin and 18 pixels a degree is about 8 frames a second
([the sweep](notes/2026-12-07-vr-centre-sharpness.md)). Inset foveation
draws each eye twice from the same pose: a periphery over the headset's
field and margin at low density, and a centre inset at high density.

| View | Field | Density | Drawn | Encoded |
|---|---|---|---|---|
| Periphery | the eye's fov widened by `overscan_deg` (the draw pose's) | `periphery_ppd` (8) where the inset ends, so 7.1 at its centre and more further out | 3022x3450 at the default 20 degree margin, 1908x2086 at 12 | squeezed by the stock warp at `periphery_scale` (1.8) to 1678x1916, 1060x1158 at 12 |
| Inset | `inset_deg` (40) across and up about the eye's forward axis, cut to the headset's own fov (`gfx::foveation::inset_fov`) | `inset_ppd` (18) at its centre | 752x752 | one to one |

Sizes at VR Resolution 125, a 110 degree eye; the densities are the
tuning's at the default row (125) and scale with the row. `eye_cap` and
`render_scale` are `warp`'s and do not apply here. Both views are planar
through one pose, so the inset is a sub-window of its eye's view: the
headset lays it over the eye's centre by the tangents alone, and the
projection layer is submitted with the eye's own pose and fov, so the
compositor's timewarp moves both as one picture.

```text
 drawn atlas (stream texture)            encoded frame (4108x1916)
 +---------+---------+-------+           +------+------+-------+
 | left    | right   | inset |  752      | left | right| inset |
 | 3022x   | 3022x   | left  |    ->     | warp | warp | left  |
 | 3450    | 3450    +-------+           |      |      +-------+
 |         |         | inset |  752      |      |      | inset |
 |         |         | right |           |      |      | right |
 +---------+---------+-------+           +------+------+-------+
```

| Piece | Where |
|---|---|
| Sizes | `head_pose_server::inset_plan`: `gfx::foveation::InsetPlan::new` from the drawn fov, the inset window and the tuning; the periphery shrinks until the drawn atlas is at most 8192 wide (`MAX_SIDE`) |
| Draw | `Sample::inset` (`native_render::immersive::InsetViews`: both windows and the inset size). `frame_graph::walk_insets` runs after the eyes' walks inside the same two-eye draw: the eyes' pose with each fov replaced by the window (`ImmersivePose::with_eye_fovs`), the HUD placements, reticle, markers, pickup and scope placed through the inset's lens, the eyes' probe cubes shared, the cull narrowed to the insets (`immersive::narrow_eye_cull`), the HUD layer left to the eye's walk (`immersive::set_inset_walk`). Where the device draws multiview both insets are one `stereo_run` walk, otherwise one walk each |
| Pack | `Renderer::compose_eyes` blits the eyes and the inset column into the stream texture; `gfx::foveation::Warp` (`with_inset`) and `nv12.wgsl` warp the eyes and copy the insets one to one in the same NV12 pass |
| Carriage | render record v5: each inset's rect in the picture, its window (radians) and `inset_feather` (`render_record::InsetRecord`), set from the frame's layout (`head_eyes::set_layout`); the layout can change live, frame by frame |
| Compose | `record_eye_inset` (`record.c`) turns the windows into the eye's 0..1 coordinates; `gl.c`'s shader samples the periphery through the un-warp, then blends the inset over it by `insetWeight` (`record_inset_weight`): 1 inside, a smoothstep over the outer `inset_feather` of its half-width, 0 outside; each sample is clamped half a texel inside its rect |

What the insets cost: one more pass over every stage at the inset's size
(752x752 is 0.57 million pixels an eye, about 1.2 ms by the 1.07 ms per
megapixel model), plus each extra walk's per-walk work, which the
measured model does not split out (taken as 1 ms a walk). Plans made once
per two-eye draw (sun tiles, cascades, volume grids) are not made again,
and the probe cubes are the eyes'. With multiview the insets add one
walk, without it two. The default (20 degree margin) models at 27 to 28
ms of GPU time and 18 ms of encode, 36 to 38 frames a second, where
`warp` at that margin gives 8 for a 16.8 pixel-a-degree centre; at a 12
degree margin, 13 to 14 ms and 10 ms
([the sweep](notes/2026-12-07-vr-centre-sharpness.md), "Inset foveation").
`foveation: warp` wants `overscan_deg: 12` with it (the stream it was
sized for).

`vr.capture` crops an inset frame's eyes (the periphery) out of the
atlas; the test card goes out at the encoded eyes' size with no inset.
A wide shot's faces draw no insets.

Tests: `gfx` `foveation::tests` (`the_inset_is_centred_on_the_forward_axis_and_cut_to_the_lens`,
`the_inset_plan_meets_the_densities_it_is_given`,
`a_plan_too_wide_for_the_texture_shrinks_its_periphery`,
`the_inset_column_is_copied_one_to_one_beside_the_warped_eyes`,
`the_inset_model_adds_the_walks_and_the_pixels`), `nv12::tests`
(`the_reference_copies_the_insets_one_to_one`,
`the_gpu_inset_atlas_matches_the_reference_within_one_code`), `game-vr`
`render_record::tests::the_inset_round_trips_through_the_sei`,
`head_eyes::tests::an_inset_layout_names_the_eyes_and_the_insets`,
`vr_capture::tests::a_view_names_its_half_of_the_side_by_side_frame`,
`vr_tuning` `the_stream_foveation_is_inset_by_default_and_warp_stays_a_choice`,
and `ship/platform/quest/test/record_test.c` (`inset_tests`: the fixture's
insets, the window in the eye, the weight inside, outside and across the
feather).

### Frame budget

The stream's rate is the slowest of three stages that now overlap across
frames: the GPU draw, the readback, and the encoder.

| Stage | Where | Per frame at VR Resolution 125 | Overlaps the next frame |
|---|---|---|---|
| Draw, compose, NV12 | one GPU queue; `Renderer::read_eyes_async_into` queues the readback behind it and returns | `gfx::foveation::gpu_ms_at`: 2 ms plus 1.07 ms per drawn megapixel (the player's 31 ms for 27 million at scale 1.4), so about 17 ms at scale 1, 31 ms at 1.4 | yes, the render thread never waits; the readback ring (`PipelinedReader::RING`, 3) drops a read, not a frame, when full |
| Readback | `gfx-readback` and `gfx-readback-answer` threads | the map and the row copy, 1 to 2 ms | yes, 3 reads in flight |
| Encode | `vt::Session` | the hardware's latency for a 2580x2688 eye pair, about 30 ms | one frame inside, so the rate bound is the latency (31 frames a second) |

In `warp` mode `stream.render_scale` (`vr_tuning::Stream`, default 1.4; 1.8 is the most the stock warp closes at) sets the
GPU row; in `inset` mode the drawn pixels are the periphery's and the
insets' (`gfx::foveation::inset_gpu_ms`, "Inset foveation").
`gfx::foveation::scale_for_budget` is the model's pick for a frame
budget; at 72 Hz (13.9 ms) it is 1 at VR Resolution 125 (the encoded size
alone is about 17 ms) and about 1.1 at 100. A raised scale buys centre
sharpness (see [the sweep](notes/2026-12-07-vr-centre-sharpness.md)) at the square of the
scale in GPU time. The expected times at 72 Hz are in
[the frame budget note](notes/2026-12-04-vr-frame-budget.md).

The render thread's own time per stereo draw (about 44 ms with a pose,
32 ms without, in the player's session) is ranked in
[the render-thread note](notes/2026-12-05-vr-render-thread.md): wgpu's
encode at each submit, then stage recording, then waits on the device's
locks against the window's present, which `gfx::turn` keeps out of the
encode ([graphics.md](../../platform/gfx/graphics.md), "The device's
turn"). In that session the guest thread, not the render thread, set the
frame rate.

## The app's own menu

The Quest app has a UI of its own (`ship/platform/quest/app/src/main/cpp/ui.c`,
state in `ui_state.h`, pictures in `ui_draw.c`). It draws no text with Android:
the app is a native activity with no Java, so a built-in 5x7 bitmap font
(`ui_text.c`, upper case) fills RGBA bitmaps that go to OpenXR quad layers like
the HUD canvas, and the same code runs in the host test.

| Piece | Behaviour |
|---|---|
| Menu | The left Menu button's tap (no longer the game's Start) opens and closes a 0.8 m panel, 1.4 m ahead where the head looked, world-locked; the controller laser points, the trigger selects. While it is up the game gets no pad. The hold still recentres |
| Rows | Pause or Resume game, Recenter, Reconnect, Stats on or off, Quality (Auto, Sharp, Fast), Game menu (the game's own pause menu: a Start edge and `POST /app {op: menu}`, which a game Studio holds takes as its one Start press), Back to flat screen, Quit app |
| Offline | The card shows USB setup and the A button shortcut. Reconnect becomes Ask to switch to VR. The game controls dim and ignore presses. Recenter, Stats and Quit still work |
| Switch request | A controller press sends the knock. HTTP 204 confirms receipt only. The card points to the Mac for the switch prompt and the Display setting. No route or missing confirmation shows troubleshooting and the retry countdown |
| Video | The card waits for a new picture on this connection, including video without a pose record. After five seconds with no new picture it suggests checking for a level load or selecting Reconnect. A fresh picture clears the card |
| Reconnect | Interrupts the selected eye socket even during a silent read. The reader connects again. No reconnect carries over to another socket |
| Stats | A small head-locked quad: pictures per second, the pose's age at display (one way), the decoder's time, the stream's Mbit/s |
| Pause | `POST /app {op: pause}` on the pose server (`app_control.rs`, agent method `vr.app`) holds the campaign's pause latch (`CampaignPause`) from a hook before the UI update. The headset coming off or the app losing focus pauses once; the game is resumed only by the Resume row, and coming back opens the menu on it. Outside a campaign there is nothing to hold and the panel says so |
| Quality | Auto is the shipped `stream` block, Sharp draws at `render_scale` 1.8, Fast at 1.0 with a smaller eye cap and margin (`app_control::Quality::stream`), put in force like `vr.tuning.set` |
| Flat | `flat` closes the headset service, as `vr.stream.stop` |

## Sound

`GET /audio` on the pose server (`crates/extensions/game-vr/src/head_audio.rs`)
streams the game's final mixed output to the headset, which has no
sound of its own.

```
mixer -> dsound output thread -> tap_samples -> head_audio::feed -> ring
                              \-> device (unchanged)          |
                                   serve thread <-- wakes per block
                                        |  frame: seq, frames, s16le
                                   Quest audio.c -> AAudio (low latency)
```

- **The tap.** Boot's sample tap (`dsound::Output::tap_samples`, the one
  `audio.meter` reads) also calls `head_audio::feed` with each rendered
  block: interleaved stereo `f32` at the rate `Output::tap_rate` names (the
  mixer's rate the output started at, never the device's: the sink
  resamples to that after the tap), wide spatial frames already folded to
  stereo (`stereo_of`, `audio::objects::downmix`). Desktop playback is the device path
  and is not touched. With no client attached the feed returns before it
  copies anything.
- **The ring.** A lock-free ring (`audio::sink`, 250 ms) between the
  tap's thread and the serving thread; each block wakes the server, so a
  block (256 frames, about 5 ms at 48 kHz) is on the wire as it is mixed.
- **The wire.** The response head names the format (`x-h2-format:
  s16le`, `x-h2-channels: 2`, `x-h2-rate`, the tap's rate: no
  resampling on the Mac), then frames of `u32 LE seq` (rising by one),
  `u32 LE frames`, `4 * frames` bytes of PCM, at most 20 ms each. The
  body is not chunked; `TCP_NODELAY` is set. Samples are `clamp(-1, 1) * 32767` (NaN is silence).
  A ring past 150 ms (a stalled client) drops its oldest audio down to
  60 ms before the next frame, a backstop above the player's own limit.
  The newest client takes the stream and ends an older one; a change of
  the mixer's rate ends the connection and the client reconnects. 503
  when no audio output is mixing (a clock-only run).
- **The player.** `ship/platform/quest/app/src/main/cpp/audio.c`, started from
  `main.c`'s render thread beside the eye stream, connects to the same
  loopback port as `stream.c` (adb reverse) and reconnects the same way.
  `audio_buf.c` (no Android dependency) has the two parts that matter:
  the parser, which rebuilds frames from reads of any size (the header
  and a sample may split across `recv`s; fields are decoded
  little-endian by hand), and a jitter buffer. The AAudio stream
  (`LOW_LATENCY`, shared, `PCM_I16`, data callback) opens at the head's
  rate; if the device keeps another rate the buffer resamples (linear).
  The callback pulls from the buffer, which holds about 50 ms: silence
  until it has filled to that, an underrun fades the last sample out over
  up to 2 ms and fills again, and past 90 ms queued it drops whole 5 ms
  blocks back to 50 ms with a short crossfade at the seam. Once a second
  the app logs the fill, under- and overruns (with the second's change)
  and frames lost by sequence.
- **Tests.** `ship/platform/quest/test/audio_test.c` (cc line in its header)
  covers the parser (byte order, every chunking, bad sizes, sequence
  gaps) and the buffer (priming, underrun, overrun, resampling);
  `head_audio.rs` tests pin the framing, the s16 clamp and that the head's
  rate is the rate fed.

A setting to mute the desktop output while the headset plays is not
built.

## Interfaces

| Side | Who | What |
|---|---|---|
| producer | `render.head`, `render.head.current` ([agent-api-render-checks.md](../agent/agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes)) | set, recenter, read |
| producer | the pose server's page, `POST /pose` (`H2_HEAD_POSE`) | add (the head's motion), recenter, clear |
| producer | `GET /eyes` on the pose server (`H2_HEAD_POSE`) | the presented frame as Annex-B HEVC (the preview profile H.264) |
| producer | `GET /audio` on the pose server (`H2_HEAD_POSE`) | the game's mixed output as s16le stereo PCM ([Sound](#sound)) |
| consumer | the page's own transitions, `POST /report` (`H2_HEAD_POSE`) | one line in the game's log |
| consumer | the `head-look` render row | publishes to `scene_step::set_head_look` |
| consumer | `scene_step::game_record` | turns the view, records `head_applied` |
| consumer | `Renderer::draw` (`head_present`) | turns by the motion since the seal |

## Rules and limits

- View-only within the window. Nothing simulated reads the offset; the
  game's camera record keeps the controller's view. Past the window the
  body follows the head (above), as a controller turn does.
- Off means off. `H2_FEATURES=-head-look` and a silent producer both
  draw the game's own camera, bit for bit.
- The clamp is the whole range: no producer turns the view past ±45°
  yaw or ±30° pitch (`input::head_look::current`), and the present-rate
  turn past the seal past ±10° (`head_present::MARGIN`).
- The reticle keeps marking the aim: a tracked point the game
  projected through its own camera is reprojected through the turned
  one (`ui_layout::turned_point`, `render_aspect`'s Canvas), within the
  view; an aim the turn throws out of the view keeps its place.

## Evidence

- **Code** `crates/platform/frame-types/src/camera.rs`
  (`RenderCamera::turned`): yaw then pitch as above; position, lens
  and viewport unchanged.
- **Test** `head_look_turns_only_its_own_game_view` (`scene_step.rs`):
  the offset's own game view turns; the texture view, a playerless
  view, another player's and a menu's keep their cameras.
- **Test** `head_look.rs`: `set_clamps_to_the_limits`,
  `the_request_is_raw_and_the_view_clamps_it`,
  `recenter_zeroes_but_stays_enabled`, `clear_disables`,
  `non_finite_is_ignored_by_set_and_add`.
- **Test** `head_look_glue.rs`:
  `the_published_offset_keeps_its_player_and_angles`,
  `the_excess_is_what_the_window_holds_back`,
  `a_disabled_producer_reports_disabled`.
- **Test** `head_present.rs` (`native-render`): the motion since the
  seal turns the sealed view, clamps to the margin, and no live offset
  turns nothing; `camera.rs`'s `the_margin_lens_holds_the_turned_frustums_edges`.
- **Code** `crates/extensions/game-core/src/coop_look.rs`: the co-op
  prediction turns the same views through its own copy of the guest
  record; the two offsets never meet.
- **Run** An Ascension local game through the pose server's own route
  (`POST /pose`, the path a headset takes): a 0.30 rad pose holds the
  aim bit-identical while the view turns; a 1.5 rad pose turns the body
  by the 0.715 excess (`overtaken` 0.715, the view back at the window's
  edge); a pose changed between seals draws at a present
  (`display_rate.head_moved`); a recenter zeroes the offset and the
  body keeps its turn.
- **Run** An Ascension local game, offset 0.35 rad yaw: the game's view
  record bit-identical before and after (`render.view.current`), the
  offset applied to view 0 of player 0 (`render.head.current`), the
  sim's per-tick digests flowing unchanged (`sim.hashes`), the capture
  at the offset differing from the one without it well beyond the
  same-window drift (`render.compare`), and the first-person weapon
  keeping its world pose right of centre while the view turned left:
  controller-locked arms.

## Not verified

Whether the gather margin keeps the edges of the turned view filled at
the clamps (±45° yaw, ±30° pitch) over a long play, the reticle's
reprojected place in one, and the stereo pair's parallax and halves in
a run.

The own body has not been seen in a headset: how the third-person body
looks from the eye with the shipped neck offsets and near-eye radius, and
the straps folded with the arms, are unchecked.

## Related

- [agent-api-render-checks.md](../agent/agent-api-render-checks.md#framescene-checks-compare-capture-scene-parity-hashes):
  `render.head` and `render.head.current`.
- [input.md](../../platform/input/input.md#on-screen-touch-controls-touchrs-ios):
  `touch_look`, the opposite turn - it writes the facing and the
  camera follows.
- [live-coop-live.md](../../live/coop/live-coop-live.md#154-prediction):
  the drawn-look prediction (`coop_look`), which turns the same views
  by its own offset.
- [switches.md](../../runtime/switches.md): the `head-look` feature
  row.
