# VR menu panel

Status: Built, not yet checked on a headset. The host side is tested; the headset side (`platform/quest`) compiles untested.
Code: `crates/extensions/game-vr/src/menu_panel.rs` (`Panel`, `MenuPanel`, `drive`, `header`), `crates/extensions/game-vr/src/head_pose_server.rs` (`apply_immersive_sample`), `crates/platform/frame-types/src/vr_tuning.rs` (`Menu`), `crates/rewrites/native-render/src/immersive.rs` (`latch_for_draw`), `platform/quest/app/src/main/cpp/xr.c` (`panel_laser`, `draw_laser`), `gl.c` (`gl_draw_solid`), `pose_http.h`, `stream.c` (`stream_panel`). Tests: `game-vr` `menu_panel::tests` and `head_pose_server::tests::a_menu_is_a_panel_and_the_dominant_ray_on_it_is_the_pointer`, `native-render` `immersive::tests::only_the_main_menu_world_view_uses_tracked_eyes`, `platform/quest/test/pose_http_test.c`.

A menu in VR (the main menu, Pause, a dialog) is a flat panel standing in the
world, with the menu frame as its texture and a laser pointer from a
controller. A head-locked quad is not used: it sits at the face and turns with
the head.

| Piece | Behaviour |
|---|---|
| Frame | Every menu draw is a floating frame (mode 0 of the render record): both eyes ride the retail camera and the pair is the panel's texture. The main menu draws this way like Pause (`latch_for_draw`); `menu.panel: false` returns it to the tracked eyes with no laser |
| Placement | `Panel::place`: `menu.distance_m` ahead of the head along its level heading (a head pitched up or down keeps its heading, straight up or down uses the head's up), `menu.drop_m` below the eye, upright, facing the head; `menu.width_m` wide, its height from the frame's aspect (the headset's eye extent) |
| When | When a menu opens (`input::pointer::menu_up` rises) and when the headset's epoch changes, which is a Menu long press (0.7 s, [vr-head-look.md](vr-head-look.md#immersive-pose)). A head turn never moves it. A frame of another shape or a width edit resizes it in place |
| Space | The headset's LOCAL space, the space the head and hands are posted in. The headset draws the screen at the panel's pose and size in place of its own (`xr.c`, `scr_pos`), so the frame is its texture |
| Answer | The panel rides every immersive pose answer as `x-h2-panel: px,py,pz,qx,qy,qz,qw,width,height,ray_width_m,dot_m,hand` (`menu_panel::header`); no header when no menu is up |
| Hit | `Panel::hit`: the dominant controller's aim ray against the panel's plane; a hit inside the panel is a position in the frame, 0..1 from the top left; a ray that points away, runs along or lands outside is none |
| Pointer | `drive` returns the hand samples `input::pointer::set_hand_samples` takes, the path the PC cursor and the agent's pointers use. The dominant hand is the right, or the left with `menu.dominant_left`; the other hand has no ray. The headset's own `pointers` field is not read |
| Click | The dominant trigger: down at `menu.trigger_press`, up at `menu.trigger_release`; the rise is the press edge. The stick and the d-pad still navigate through the pad |
| Laser | The headset draws it from its own aim pose of the hand the answer names: a thin quad turned to each eye, to the panel's plane (or 1.5 m out when it points away), and a disc of `menu.dot_m` on the panel where it lands (`draw_laser`, `gl_draw_solid`) |

The layers rule holds: the HUD layer, the pickup bracket and the scope are not
drawn in a menu frame ([vr-head-look.md](vr-head-look.md#the-hud-layer-mac-side)).

## Tuning

`menu` in the `vr-tuning` item (`content/vr/tuning.vr.yaml`,
`frame_types::vr_tuning::Menu`):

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
