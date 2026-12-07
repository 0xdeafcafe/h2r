// The app's own in-headset UI: the menu on the left Menu button, the card
// shown without a stream, the stats overlay, and the pause when the headset
// comes off. xr.c calls the hooks below and holds none of its state; the
// state machines are ui_state.h, the pictures ui_draw.c, the game's side
// app_link.c. docs/extensions/game/vr-head-look.md, "The app's own menu".
#ifndef H2QUEST_UI_H
#define H2QUEST_UI_H

#include "pose.h"
#include "record.h"

#include <openxr/openxr.h>

/// After the session exists: makes the panel's and the stats overlay's swapchains.
int ui_init(XrSession session);
/// The instance is going: the swapchains go with it.
void ui_teardown(void);
/// A session state event. Taking the headset off or losing focus pauses the
/// game (once); a new run of the session starts the UI from nothing.
void ui_session_state(XrSessionState state);

struct ui_frame_in {
    struct h2_pad *pad;            // filtered in place: the menu takes the controllers
    const struct h2_hand *hands;   // [2], LOCAL
    const XrPosef *head;           // NULL when untracked
    XrSessionState state;
};
/// One frame, after the controllers were read: Menu taps open and close the
/// menu, a press does its row; while the menu is up the game gets no pad.
void ui_frame(const struct ui_frame_in *in);
/// The menu asked for a recentre (once per ask).
bool ui_take_recenter(void);
/// The menu is up: the game's pointers rest.
bool ui_open(void);
/// The newest latched picture (NULL for none) shown at `display_time` (XrTime
/// ns): the stats' fps, latency, decode time and bitrate come from here.
void ui_note_picture(const struct render_record *rec, XrTime display_time);
/// The menu's laser into one eye's pass.
void ui_draw_lasers(const int32_t viewport[4], const float eye_pos[3],
                    const float eye_quat[4], const float fov[4]);
/// The quads (menu or card, stats) for this frame's layers; returns how many
/// were written to `out`.
uint32_t ui_layers(const XrCompositionLayerBaseHeader **out, uint32_t cap,
                   XrSpace local, XrSpace view);
/// The render thread is leaving: pause the game if it is running.
void ui_on_exit(void);

#endif
