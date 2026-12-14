// What the menu, the status card and the stats overlay look like, drawn
// into an RGBA8 canvas (ui_text.h) in the Halo 2 look (the "Halo 2 look" in
// ui_text.h): blue dialog panel, hint-blue titles, a lit row. Pure; the host
// test draws them and reads pixels back, test/ui_render.c draws them to PNG.
#ifndef H2QUEST_UI_DRAW_H
#define H2QUEST_UI_DRAW_H

#include "ui_state.h"
#include "ui_text.h"

/// The stats overlay's texture.
#define UI_STATS_W 320
#define UI_STATS_H 150
/// Its size in the head's space, metres.
#define UI_STATS_M_W 0.32f

/// What the screens say about the link, as the app knows it.
struct ui_status {
    enum ui_card_kind card;
    enum ui_knock knock;
    unsigned age_s; // time waiting for a picture or since the last knock
    const char *last_close; // why the last connection ended, "" none
    const char *app_error;  // the game's refusal of the last menu request, "" none
};

/// The menu panel. `cursor` draws the pointing hand's dot at (`u`, `v`).
void ui_draw_menu(struct ui_canvas *c, const struct ui_menu *m, const struct ui_status *s,
                  bool cursor, float u, float v);
/// The card shown while there is no picture.
void ui_draw_card(struct ui_canvas *c, const struct ui_status *s);
/// The stats overlay.
void ui_draw_stats(struct ui_canvas *c, const struct ui_stats *s);

#endif
