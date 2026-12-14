// Pure layout, also exercised in test/game_card_test.c.
#ifndef H2QUEST_GAME_CARD_H
#define H2QUEST_GAME_CARD_H

#include "ui_text.h"
#include <stdbool.h>
#include <string.h>

// The large dialog (error_dialog_large, screen 240) at two pixels a unit:
// panel [153 -273 -161 331] is 604 by 314, title [93 -243 73 255], body from
// y 72 (19 units a line), legend [-83 -243 -103 240] right-justified. Colours
// and the dim as ui_draw.c's header says.
#define CARD_W (604 * UI_U)
#define CARD_H (314 * UI_U)

// The words, in their own case: the bitmap font draws them in capitals, the
// disc's font as written (quest_game.c passes the same strings to it).
#define CARD_TITLE_FAILED "Cannot start game"
#define CARD_TITLE_LOADING "Loading game"
#define CARD_BODY_LOADING "Playing from local storage.\nNo computer or stream needed."
#define CARD_RETRY "Retry"
#define CARD_QUIT "Quit"
#define CARD_START "Start"
#define CARD_RECENTER "Hold to recenter"

static inline void game_card(struct ui_canvas *c, const char *error, bool retry) {
    const int ox = 273, oy = 153; // the panel's corner in game units
#define GX(x) (((x) + ox) * UI_U)
#define GY(y) ((oy - (y)) * UI_U)
    memset(c->px, 0, (size_t)c->w * c->h * 4);
    ui_h2_dialog(c, 0, 0, CARD_W, CARD_H);
    bool failed = *error != 0;
    ui_text_shadow(c, GX(-243), GY(93), 4, failed ? UI_H2_ALERT : UI_H2_HINT,
                   failed ? CARD_TITLE_FAILED : CARD_TITLE_LOADING);
    int y = GY(72);
    if (failed) {
        // Keep long system paths inside the card. Logcat retains the full error.
        for (int i = 0; i < 5 && *error; ++i) {
            char row[48];
            size_t n = strcspn(error, "\n");
            if (n >= sizeof row) {
                n = sizeof row - 1;
                size_t split = n;
                while (split && error[split] != ' ') --split;
                if (split) n = split;
            }
            memcpy(row, error, n);
            row[n] = 0;
            ui_text_shadow(c, GX(-243), y + i * 19 * UI_U, 3, UI_H2_PALE, row);
            error += n;
            error += strspn(error, " \n");
        }
    } else {
        ui_text_shadow(c, GX(-243), y, 3, UI_H2_PALE, "Playing from local storage.");
        ui_text_shadow(c, GX(-243), y + 19 * UI_U, 3, UI_H2_PALE, "No computer or stream needed.");
    }
    if (failed && retry)
        ui_h2_legend(c, GX(240), GY(-83), 3, (struct ui_h2_prompt[]){{'A', CARD_RETRY}, {'B', CARD_QUIT}}, 2);
    else if (failed)
        ui_h2_legend(c, GX(240), GY(-83), 3, (struct ui_h2_prompt[]){{'B', CARD_QUIT}}, 1);
    else
        ui_h2_legend(c, GX(240), GY(-83), 3, (struct ui_h2_prompt[]){{'S', CARD_START}, {'S', CARD_RECENTER}}, 2);
#undef GX
#undef GY
}
#endif
