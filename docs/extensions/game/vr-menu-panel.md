# VR menu panel

Status: Headset verification pending.
Code: `crates/extensions/game-vr/src/menu_panel.rs` (`Panel`, `MenuPanel`, `Screen`, `drive`, `header`), `crates/extensions/game-vr/src/head_pose_server.rs` (`apply_post`), `crates/platform/vr-tuning/src/lib.rs` (`Menu`), `crates/engine/native-render/src/immersive.rs` (`latch_for_draw`), `ship/platform/quest/app/src/main/cpp/xr.c` (`draw_laser`, `xr_run`), `pose.c` (`cursor_step`, `carry_press`), `view.h` (`view_choose`), `gl.c` (`gl_draw_solid`, `gl_draw_cursor`), `pose_http.h`, `stream.c` (`stream_panel`, `stream_answered`). Tests: `game-vr` `menu_panel::tests` and `head_pose_server::tests::a_menu_is_a_panel_and_the_dominant_ray_on_it_is_the_pointer`, `native-render` `immersive::tests::only_the_main_menu_world_view_uses_tracked_eyes`, `ship/platform/quest/test/pose_http_test.c`, `pad_test.c` and `view_test.c`.

A menu in VR (the main menu, Pause, a dialog) is a flat panel standing in the
world, with the menu frame as its texture and a laser pointer from a
controller. A cutscene plays on the same kind of panel, larger and without the
laser. A head-locked quad is not used: it sits at the face and turns with
the head.

| Piece | Behaviour |
|---|---|
| Frame | Every menu draw is a floating frame (mode 0 of the render record): both eyes ride the retail camera and the pair is the panel's texture. The main menu draws this way like Pause (`latch_for_draw`); `menu.panel: false` returns it to the tracked eyes with no laser |
| Placement | `Panel::place`: `menu.distance_m` ahead of the head along its level heading (a head pitched up or down keeps its heading, straight up or down uses the head's up), `menu.drop_m` below the eye, upright, facing the head; `menu.width_m` wide, its height from the frame's aspect (the drawn eye including overscan and the inset mode's periphery) |
| Cutscene | `Panel::place_cinema` during a full-screen movie or while a scripted cutscene has no menu over it (`Screen::Cinema`): `menu.cinema_distance_m` ahead at eye height, `menu.cinema_width_m` wide, no laser (the header names a laser 0 thick, which the headset does not draw) and no pointer. Pause takes priority over a scripted camera. Intro, attract and credits movies cover the menu director and take priority even with `menu.panel` disabled |
| When | When a menu opens or a cutscene starts (`menu_panel::screen_now` turns from none), and when the headset's epoch changes, which is a Menu long press (0.7 s, [vr-head-look.md](vr-head-look.md#immersive-pose)). A frame of another shape or a width edit resizes it in place |
| Follow | A panel whose centre is more than `menu.follow_view_deg` from where the head faces for `menu.follow_delay_s` (1.5 s) glides to a fresh placement in the head's gaze over `menu.follow_glide_s` (0.4 s): the centre arcs around the viewer as the heading turns the short way round, easing at both ends. A glance back into view restarts the wait. Menus and cutscenes follow by the same rule (`MenuPanel::step`) |
| Space | The headset's LOCAL space, the space the head and hands are posted in. The headset draws the screen at the panel's pose and size in place of its own (`xr.c`, `scr_pos`), so the frame is its texture |
| Answer | The panel rides every immersive pose answer as `x-h2-panel: px,py,pz,qx,qy,qz,qw,width,height,ray_width_m,dot_m,hand` (`menu_panel::header`); no header unless the game shows a menu or plays a cutscene right now: the header is built from the state at the answer, not from the last accepted sample, so a rejected or late sample never carries a stale panel. A headset that stops or goes away drops the panel (`clear_immersive`, `menu_panel::reset`) |
| Hit | `xm_panel_ray` intersects the tracked aim with the front of the panel. Only a hit inside the rectangle has coordinates, measured from the top left in the range 0 to 1 |
| Pointer | The Quest draws and posts the same point for the right controller, or the left with `menu.dominant_left`. The other controller has no ray. A missing ray cannot hand focus to the Mac mouse |
| Click | A tracked release arms the dominant trigger. The last displayed point holds briefly as the trigger rises past release, then through a full press until release. Leaving the panel, tracking loss, a change of receiver or hand, a recentre or a glide cancels the hold |
| Laser | `draw_coloured_laser` turns the beam to face each eye. Its tip marks the cursor hot spot. The centre-eye distance sets the size in both eyes. `GameCursor::now` omits the desktop arrow during a panel session |
| Stick | Left-stick navigation hides the ray until the stick rests and the hand moves by `resume_deg` from its last stick position. A selects and B backs out |

## From aim to selection

The immersive answer pairs the panel with
`x-h2-cursor: generation,covenant,cursor_deg,smooth_ms,fast_dps,press_hold_ms,trigger_press,trigger_release,resume_deg,stick_threshold`.
The species flag is 1 for an Elite profile on controller 0. The Quest stores
the settings with the panel under the pose queue lock. A new generation
requires a picture with a pose ID at least as recent as the first answer
for that generation. The app's own controls suspend the game's ray.

`cursor_step` measures movement over the panel in degrees from the viewer.
At rest the exponential filter uses the predicted display interval and
`smooth_ms`. Its gain rises with the square of angular speed relative to
`fast_dps`, reaching direct tracking at that speed. A miss clears the
filter immediately. A partial squeeze times out after `press_hold_ms`.
The beam, both eyes and the posted point share the resulting coordinates.

The post echoes the generation in `cursor` and sends `pointers[2]` in
left, right order. Zero means no interaction. A post without `cursor`
uses the host ray (`Panel::hit`), including bench poses. A replaced or
retried press keeps its original UV and pose ID (`press_id`) while the
ray remains valid. The Mac accepts the current generation and hand only,
ignores repeat press IDs and keeps the press position until the pad read.
The [menu tap](ui-screens.md#pointer) walks focus and confirms the logical
row before sending A. The highlight travels back in video, so it can still
trail a fast sweep. A held press cannot move to another row with the hand.

## Cursor pictures and laser colour

The Quest opts into package art with `x-h2-cursor-art: 1` on immersive
pose posts. `CursorDelivery` sends the current set on the first live menu
answer of each connection and when the package revision or species changes.
The reply header is `x-h2-cursor-art: mode,r,g,b,rest_bytes`.

| Mode | Answer | Quest draws |
| --- | --- | --- |
| 0 | 204, no body | Built-in laser and `cursor-dot-{human,covenant}[-pressed].png` |
| 1 | 204, no body | Package laser and a white dot |
| 2 | 200, binary body | Package laser and Rest or Pressed from the set |

RGB is sRGB in bytes. In mode 2, the first `rest_bytes` of the body are
the Rest PNG and the remainder is Pressed. Each is at most 96 KiB.
The pose thread hands both to GL together. `gl_update_cursor` uploads them
once before either eye draws. The centre of each 128 px square is the hot
spot and its central 64 px span `cursor_deg`. If either image fails to
decode the headset logs the error and draws a dot. The four built-in PNGs
are embedded at CMake configure time and remain the default on connections
without package art. The headset's own overlay keeps its usual beam.

## Coming back

The headset's frame is chosen by `view_choose` (`view.h`) from the latched
picture's record, whether the newest pose answer was accepted
(`stream_answered`) and whether it named a panel in the last 500 ms
(`stream_panel`):

| Picture | Shown |
|---|---|
| none | nothing (an empty frame), never the flat screen |
| immersive | the immersive picture, at once |
| flat, the game has answered a pose of this run or named a panel | the flat screen, at the panel when the answer names one |
| flat, no answer yet, within 2 s of the session starting | nothing: the game's own frame from before it had the head again is not shown |

Cinema has a dark surround. Menus can float over passthrough. A menu
and a movie can share the same flat record format.

When a pose answer
changes the role before the video catches up, the headset waits for a
new picture or the end of the 400 ms grace period. Only the panel
geometry can linger. The pointer and laser require a fresh menu answer.

The panel and the rumble are read only from the answer to an immersive sample
(`answer_apply`, `view.h`): the game puts `x-h2-panel`, `x-h2-cursor` and `x-h2-rumble` on
those answers alone, so the answer to a POST with no sample between two samples
leaves them as they were. A refused answer clears them. The laser's ray against
the panel is `xm_panel_ray` (`xrmath.c`), tested on the fixture the game's
`Panel::hit` is tested on.

The session lifecycle is the OpenXR one (`xr_run`): STOPPING ends the session
and the loop keeps running; the next READY begins it again with the view
state, the screen position and the pointers reset; only EXITING or a lost
session ends the thread. `stream_start` and `stream_stop` clear the panel, the
answer and the rumble of the run before, so a return to the app never shows
the menu panel that was up when the headset came off. The headset posts its
pose only while the session is FOCUSED; the host takes the first sample, draws
immersive frames, and the headset switches with no input.

The layers rule holds: the HUD layer, the pickup bracket and the scope are not
drawn in a menu frame ([vr-head-look.md](vr-head-look.md#the-hud-layer-mac-side)).

## Tuning

`menu` in the `vr-tuning` item (`content/vr/tuning.vr.yaml`,
`vr_tuning::Menu`):

| Field | Default | Meaning |
|---|---|---|
| `panel` | true | the main menu is a panel; off, the tracked eyes and no laser |
| `distance_m` | 2.0 | metres ahead of the head |
| `width_m` | 1.6 | panel width |
| `drop_m` | 0.0 | below eye height |
| `dominant_left` | false | the laser from the left controller |
| `ray_width_m` | 0.004 | laser thickness |
| `cursor_deg` | 0.8 | approximate angular diameter of the visible motif |
| `smooth_ms` | 40 | smoothing time constant at rest, zero for direct tracking |
| `fast_dps` | 60 | degrees per second for direct tracking |
| `press_hold_ms` | 90 | maximum hold during a partial squeeze |
| `stick_threshold` | 0.35 | left-stick magnitude that takes over navigation |
| `resume_deg` | 0.65 | hand movement to resume pointing after stick use |
| `dot_m` | 0.025 | disc diameter for clients that only read the panel header |
| `trigger_press`, `trigger_release` | 0.6, 0.4 | click and release (release below press) |
| `follow_delay_s` | 1.5 | seconds out of view before the panel glides back |
| `follow_glide_s` | 0.4 | seconds the glide takes |
| `follow_view_deg` | 35 | the panel is in view within this angle of the head's facing |
| `cinema_distance_m`, `cinema_width_m` | 3.0, 5.0 | a cutscene's screen: metres ahead at eye height, and its width |
