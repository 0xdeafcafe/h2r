# VR menu panel

Status: Built, not yet checked on a headset. The host side is tested; the headset side (`ship/platform/quest`) is tested on the host for its view choice (`view_test.c`) and compiles untested.
Code: `crates/extensions/game-vr/src/menu_panel.rs` (`Panel`, `MenuPanel`, `Screen`, `drive`, `header`), `crates/extensions/game-vr/src/head_pose_server.rs` (`apply_immersive_sample`), `crates/platform/vr-tuning/src/lib.rs` (`Menu`), `crates/engine/native-render/src/immersive.rs` (`latch_for_draw`), `ship/platform/quest/app/src/main/cpp/xr.c` (`panel_laser`, `draw_laser`, the view choice in `xr_run`), `view.h` (`view_choose`), `gl.c` (`gl_draw_solid`), `pose_http.h`, `stream.c` (`stream_panel`, `stream_answered`). Tests: `game-vr` `menu_panel::tests` and `head_pose_server::tests::a_menu_is_a_panel_and_the_dominant_ray_on_it_is_the_pointer`, `native-render` `immersive::tests::only_the_main_menu_world_view_uses_tracked_eyes`, `ship/platform/quest/test/pose_http_test.c` and `view_test.c`.

A menu in VR (the main menu, Pause, a dialog) is a flat panel standing in the
world, with the menu frame as its texture and a laser pointer from a
controller. A cutscene plays on the same kind of panel, larger and without the
laser. A head-locked quad is not used: it sits at the face and turns with
the head.

| Piece | Behaviour |
|---|---|
| Frame | Every menu draw is a floating frame (mode 0 of the render record): both eyes ride the retail camera and the pair is the panel's texture. The main menu draws this way like Pause (`latch_for_draw`); `menu.panel: false` returns it to the tracked eyes with no laser |
| Placement | `Panel::place`: `menu.distance_m` ahead of the head along its level heading (a head pitched up or down keeps its heading, straight up or down uses the head's up), `menu.drop_m` below the eye, upright, facing the head; `menu.width_m` wide, its height from the frame's aspect (the headset's eye extent) |
| Cutscene | `Panel::place_cinema` while the cinematic byte is set and no menu is up (`Screen::Cinema`): `menu.cinema_distance_m` ahead at eye height, `menu.cinema_width_m` wide, no laser (the header names a laser 0 thick, which the headset does not draw) and no pointer. A menu over a cutscene is placed afresh as a menu, and again as the cutscene when the menu closes |
| When | When a menu opens or a cutscene starts (`menu_panel::screen_now` turns from none), and when the headset's epoch changes, which is a Menu long press (0.7 s, [vr-head-look.md](vr-head-look.md#immersive-pose)). A frame of another shape or a width edit resizes it in place |
| Follow | A panel whose centre is more than `menu.follow_view_deg` from where the head faces for `menu.follow_delay_s` (1.5 s) glides to a fresh placement in the head's gaze over `menu.follow_glide_s` (0.4 s): the centre in a line, the heading the short way round, eased at both ends (`Panel::glide`). A glance back into view restarts the wait. Menus and cutscenes follow by the same rule (`MenuPanel::step`) |
| Space | The headset's LOCAL space, the space the head and hands are posted in. The headset draws the screen at the panel's pose and size in place of its own (`xr.c`, `scr_pos`), so the frame is its texture |
| Answer | The panel rides every immersive pose answer as `x-h2-panel: px,py,pz,qx,qy,qz,qw,width,height,ray_width_m,dot_m,hand` (`menu_panel::header`); no header unless the game shows a menu or plays a cutscene right now: the header is built from the state at the answer, not from the last accepted sample, so a rejected or late sample never carries a stale panel. A headset that stops or goes away drops the panel (`clear_immersive`, `menu_panel::reset`) |
| Hit | `Panel::hit`: the dominant controller's aim ray against the panel's plane; a hit inside the panel is a position in the frame, 0..1 from the top left; a ray that points away, runs along or lands outside is none |
| Pointer | `drive` returns the hand samples `input::pointer::set_hand_samples` takes, the path the PC cursor and the agent's pointers use. The dominant hand is the right, or the left with `menu.dominant_left`; the other hand has no ray. The headset's own `pointers` field is not read |
| Click | The dominant trigger: down at `menu.trigger_press`, up at `menu.trigger_release`; the rise is the press edge. The stick and the d-pad still navigate through the pad |
| Laser | The headset draws it from its own aim pose of the hand the answer names: a thin quad turned to each eye, to the panel's plane (or 1.5 m out when it points away), and a disc of `menu.dot_m` on the panel where it lands (`draw_laser`, `gl_draw_solid`) |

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

The panel and the rumble are read only from the answer to an immersive sample
(`answer_apply`, `view.h`): the game puts `x-h2-panel` and `x-h2-rumble` on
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

## The app's own screens

The Quest apps' menu and cards are Halo 2's dialogs. Two paths draw them:

| App | Path | When |
|---|---|---|
| Standalone game | `h2quest_ui_draw` (`quest-host/src/ui.rs`) calls `ui_kit::quest_screens::draw`, which builds a `ScreenSpec` and `DialogSpec`, runs `dialog_view` and `render_overlay` on the disc's own tags, bitmaps and fonts (`Disc::open_pack` on the app's `disc/` folder), crops the 640 by 480 canvas to the panel, lays the disc's overlay colour `{0,20,44,217}` under it and scales it two pixels a unit | the pack is on the headset |
| Both | `ui_draw.c`, `game_card.h`, `ui_text.c`: the same geometry in C with the app's 5 by 7 bitmap font and plain shapes | no disc (first launch before the push) and the streaming viewer, which has no disc |

`quest_ui.h` is the C side of the seam. The screens: the app menu is Quick
Options (screen 222: header layout 1, `setting_lists` rows, name and help
lines, footer layout 1), 604 by 410 units, 1.2 m wide; the status and game
cards are `error_dialog_large` (screen 240: panel [153 -273 -161 331], title
[93 -243 73 255], body from y 72, legend [-83 -243 -103 240]), 604 by 314 units.
The geometry of the C fallback is the same numbers, from
[ui-builder-dialogs.md](ui-builder-dialogs.md) ("What the retail dialogs
are", "Quick Options inside"); colours are `content/ui/design.yaml`; the
legend is `<glyph> SELECT  <glyph> BACK` ([ui-screens.md](ui-screens.md)).
In the menu A selects the hovered row and B closes it.

The C side passes its words in their own case (`game_card.h`'s `CARD_*`,
`ui_state.h`'s row labels); the bitmap font draws them in capitals, the disc's
font as written. A row that cannot be used keeps an unlit row's bar and has
its label and value in `pale_blue` (`content/ui/design.yaml`, the colour of
Quick Options' help line) in place of white; the app keeps the selection off it
(`ui_row_enabled`), and a focus past the last row lights none.

`quest_screens::tests::the_screens_draw_from_the_disc` draws every screen
from the disc (`disc/halo2.iso`, or `H2_DISC`) and, with `H2_QUEST_UI_OUT`
set, writes a PNG of each to that folder; nothing is kept in the repository.
`ship/platform/quest/test/ui_render.c` draws the C fallback to PNG.

Procedural: the C fallback; the dialog's frame is the disc's `dialog1` and
`dialog2` art only on the disc path. The disc path draws at the game's 640 by
480 units and scales two to one, so its type is as sharp as the game's.
The streaming viewer keeps the C fallback; it has no disc, and sending the
panel art from the Mac over the app link is not built.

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
| `dot_m` | 0.025 | dot diameter |
| `trigger_press`, `trigger_release` | 0.6, 0.4 | click and release (release below press) |
| `follow_delay_s` | 1.5 | seconds out of view before the panel glides back |
| `follow_glide_s` | 0.4 | seconds the glide takes |
| `follow_view_deg` | 35 | the panel is in view within this angle of the head's facing |
| `cinema_distance_m`, `cinema_width_m` | 3.0, 5.0 | a cutscene's screen: metres ahead at eye height, and its width |
