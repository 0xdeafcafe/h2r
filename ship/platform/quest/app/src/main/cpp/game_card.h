// Pure layout, also exercised in test/game_card_test.c.
#ifndef H2QUEST_GAME_CARD_H
#define H2QUEST_GAME_CARD_H

#include "ui_text.h"
#include <stdbool.h>
#include <string.h>

#define CARD_W 960
#define CARD_H 400

// `held` says what the game waits for, `error` why it can't start.
static inline void game_card(struct ui_canvas *c, const char *held, const char *error, bool retry) {
    static const uint8_t bg[] = {8, 18, 32, 255}, accent[] = {92, 216, 255, 255},
        white[] = {232, 244, 255, 255}, line[] = {44, 76, 100, 255};
    ui_fill(c, 0, 0, CARD_W, CARD_H, bg);
    ui_fill(c, 0, 0, 8, CARD_H, accent);
    ui_text_draw(c, 46, 38, 4, accent, "H2  /  STANDALONE");
    ui_text_draw(c, 46, 100, 6, white, *error ? "CANNOT START GAME"
                 : *held ? "WAITING FOR YOUR COMPUTER" : "LOADING GAME");
    bool failed = *error != 0;
    if (failed || *held) {
        if (!failed) error = held;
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
        if (failed)
            ui_text_draw(c, 46, 339, 3, accent,
                     retry ? "A OR X   RETRY       B OR Y   QUIT" : "B OR Y   QUIT");
    } else {
        static const char *const rows[][2] = {
            {"LEFT STICK", "BROWSE MENUS"},
            {"A / B", "SELECT / BACK"},
            {"TAP MENU", "START"},
            {"HOLD MENU", "RECENTER SCREEN"},
            {"KEEP HOLDING", "RIGHT STICK UP/DOWN TO RESIZE"},
        };
        for (size_t i = 0; i < sizeof rows / sizeof *rows; ++i) {
            int y = 174 + 40 * (int)i;
            if (i == 2) ui_fill(c, 46, y - 10, CARD_W - 92, 1, line);
            ui_text_draw(c, 46, y, 3, accent, rows[i][0]);
            ui_text_draw(c, 355, y, 3, white, rows[i][1]);
        }
    }
}
#endif
