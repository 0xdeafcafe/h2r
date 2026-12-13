// Pure layout, also exercised in test/game_card_test.c.
#ifndef H2QUEST_GAME_CARD_H
#define H2QUEST_GAME_CARD_H

#include "ui_text.h"
#include <stdbool.h>
#include <string.h>

#define CARD_W 960
#define CARD_H 400

static inline void game_card(struct ui_canvas *c, const char *error, bool retry) {
    static const uint8_t bg[] = {8, 18, 32, 255}, accent[] = {92, 216, 255, 255},
        white[] = {232, 244, 255, 255}, soft[] = {161, 188, 212, 255};
    ui_fill(c, 0, 0, CARD_W, CARD_H, bg);
    ui_fill(c, 0, 0, 8, CARD_H, accent);
    ui_text_draw(c, 46, 38, 4, accent, "H2  /  ON HEADSET");
    ui_text_draw(c, 46, 100, 6, white, *error ? "CANNOT START GAME" : "LOADING GAME");
    bool failed = *error != 0;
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
            ui_text_draw(c, 46, 170 + i * 29, 3, white, row);
            error += n;
            error += strspn(error, " \n");
        }
    } else {
        ui_text_draw(c, 46, 190, 4, white, "PLAYING FROM LOCAL STORAGE");
        ui_text_draw(c, 46, 247, 3, soft, "NO COMPUTER OR STREAM NEEDED");
    }
    ui_text_draw(c, 46, 339, 3, accent, failed ?
                 (retry ? "A  RETRY       B  QUIT" : "B  QUIT") :
                 "TAP MENU FOR START     HOLD MENU TO RECENTER");
}
#endif
