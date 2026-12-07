// What the menu, the status card and the stats overlay look like, drawn
// into an RGBA8 canvas (ui_text.h): dark translucent panel, white text, one
// accent. Pure; the host test draws them and reads pixels back.
#ifndef H2QUEST_UI_DRAW_H
#define H2QUEST_UI_DRAW_H

#include "ui_state.h"
#include "ui_text.h"

/// The stats overlay's texture.
#define UI_STATS_W 320
#define UI_STATS_H 150
/// Its size in the head's space, metres.
#define UI_STATS_M_W 0.32f

#define UI_NO_KNOCK UINT64_MAX

/// What the screens say about the link, as the app knows it.
struct ui_status {
    bool connected;      // a /eyes connection is live
    bool have_picture;
    uint64_t knock_age_ms; // since the game was last asked to switch, UI_NO_KNOCK for never
    const char *last_close; // why the last connection ended, "" none
    const char *app_error;  // the game's refusal of the last menu request, "" none
};

/// The menu panel. `cursor` draws the pointing hand's dot at (`u`, `v`).
void ui_draw_menu(struct ui_canvas *c, const struct ui_menu *m, const struct ui_status *s,
                  bool cursor, float u, float v);
/// The card shown while there is no picture.
void ui_draw_card(struct ui_canvas *c, enum ui_card_kind kind, const struct ui_status *s);
/// The stats overlay.
void ui_draw_stats(struct ui_canvas *c, const struct ui_stats *s);

#endif
