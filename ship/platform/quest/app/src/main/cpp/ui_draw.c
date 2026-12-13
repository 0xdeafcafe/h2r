#include "ui_draw.h"

#include <stdio.h>
#include <string.h>

// Where the numbers come from. Units are the game's 640 by 480 screen, y up
// from the centre, UI_U pixels each; a unit's x is drawn at x + 273 and its y
// at 205 - y (menu) or 153 - y + 48 (a card), the panel's own corner.
//
// Colours: content/ui/design.yaml palette (hint_blue, pale_blue, item_blue,
// white, alert); the dim under every dialog is the disc's overlay colour,
// preview::SYNTHETIC_DIM {0,20,44,217}; the panel's glow is dialog1/dialog2's
// measured alpha (peak 87, mean 10), docs/extensions/game/ui-builder-dialogs.md,
// "What the retail dialogs are". Text has the retail drop shadow, an unfocused
// row is 55 % (docs/extensions/game/ui-screens.md, "The preview"), the
// legend reads `<glyph> SELECT  <glyph> BACK` (ui-screens.md, "The footer
// holds the legend").
//
// The menu copies Quick Options (screen 222, ui-builder-dialogs.md, "Quick
// Options inside"): header layout 1 [190 -253 170 30], the variant-name line
// [163 -224 143 0] (white), the help line [143 -224 123 270] (pale blue),
// list skin 2 from (-254, 87) with 26-unit rows, hilite at (-12, -4), footer
// layout 1's second rectangle [-178 -200 -198 259].
//
// A card copies error_dialog_large (screen 240): panel [153 -273 -161 331],
// header layout 2: title [93 -243 73 255], body from y 72, legend [-83 -243
// -103 240], right-justified.
//
// Not measured (the art is on the disc, not in the repo): the shape of the
// row bar and its lit state, and the dialog's corner pieces ul_07/br_07,
// which are left out.

#define U UI_U
/// A menu unit's x and y to pixels.
#define MX(x) (((x) + 273) * U)
#define MY(y) ((205 - (y)) * U)
/// A card's: the large dialog sits in the middle of the canvas.
#define CARD_TOP ((410 - 314) / 2)
#define CX(x) MX(x)
#define CY(y) ((CARD_TOP + 153 - (y)) * U)
/// Text at cell scale 3: 21 px high, 9 units a character; the title's 4.
#define BODY 3
#define TITLE 4
#define UNFOCUSED_ALPHA 140

static void clear(struct ui_canvas *c) {
    memset(c->px, 0, (size_t)c->w * c->h * 4);
}

/// `s` cut to `max` characters, with `...` when it was longer.
static void clip(char *out, size_t cap, const char *s, size_t max) {
    size_t n = strlen(s);
    if (max >= cap)
        max = cap - 1;
    if (n <= max) {
        memcpy(out, s, n + 1);
        return;
    }
    memcpy(out, s, max);
    out[max] = 0;
    if (max >= 3)
        memcpy(out + max - 3, "...", 3);
}

static void with_alpha(uint8_t out[4], const uint8_t rgb[4], int a) {
    memcpy(out, rgb, 3);
    out[3] = (uint8_t)a;
}

/// The legend's right end in a menu (layout 1's second rectangle) and a card.
#define MENU_LEGEND_X MX(259)
#define MENU_LEGEND_Y MY(-178)
#define CARD_LEGEND_X CX(240)
#define CARD_LEGEND_Y CY(-83)

void ui_draw_menu(struct ui_canvas *c, const struct ui_menu *m, const struct ui_status *s,
                  bool cursor, float u, float v) {
    clear(c);
    ui_h2_dialog(c, 0, 0, c->w, c->h);
    ui_text_shadow(c, MX(-253), MY(190), TITLE, UI_H2_HINT, "H2 QUEST");
    // the variant-name line: the link, white
    const char *link = s->card == UI_CARD_WAITING ? "H2 OFFLINE"
                     : s->card == UI_CARD_STARTING ? "H2 CONNECTED, WAITING FOR VIDEO"
                     : s->card == UI_CARD_STALLED ? "NO NEW PICTURE, CHECK THE GAME"
                     : "H2 CONNECTED";
    ui_text_shadow(c, MX(-224), MY(163), BODY, s->card == UI_CARD_NONE ? UI_H2_WHITE : UI_H2_ALERT, link);
    // the help line: a refusal, or what the menu is
    char err[64];
    if (!m->offline && s->app_error && s->app_error[0]) {
        clip(err, sizeof err, s->app_error, 46);
        ui_text_shadow(c, MX(-224), MY(143), BODY, UI_H2_ALERT, err);
    } else {
        ui_text_shadow(c, MX(-224), MY(143), BODY, UI_H2_PALE,
                       m->offline ? "GAME CONTROLS ARE OFF WITHOUT H2." :
                       m->game_paused ? "THE GAME IS PAUSED." : "CHOOSE AN OPTION.");
    }
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        int y = UI_ROW_TOP + i * UI_ROW_STEP;
        bool enabled = ui_row_enabled(m, i);
        bool hover = enabled && i == m->hover;
        ui_h2_row_bar(c, UI_ROW_X, y - 4 * U, UI_ROW_W, UI_ROW_H, hover);
        char label[48];
        ui_row_label(m, i, label, sizeof label);
        uint8_t col[4];
        with_alpha(col, hover ? UI_H2_WHITE : UI_H2_PALE, hover ? 255 : enabled ? UNFOCUSED_ALPHA : 70);
        // label at the skin's [23 10 0 255]: 10 units in from the item
        ui_text_shadow(c, MX(-254 + 10), y + (UI_ROW_STEP - ui_text_height(BODY)) / 2 - 2 * U, BODY, col, label);
    }
    ui_h2_legend(c, MENU_LEGEND_X, MENU_LEGEND_Y, BODY,
                 (struct ui_h2_prompt[]){{'A', "SELECT"}, {'B', "BACK"}}, 2);
    if (cursor)
        ui_disc(c, (int)(u * UI_PANEL_W), (int)(v * UI_PANEL_H), 7, UI_H2_WHITE);
}

void ui_draw_card(struct ui_canvas *c, const struct ui_status *s) {
    const char *headline, *first, *second, *action;
    char elapsed[64] = "", retry[48];
    bool warn = false;
    if (s->card == UI_CARD_STALLED) {
        headline = "NO NEW PICTURE";
        first = "CHECK H2 ON YOUR MAC.";
        second = "IF A LEVEL IS LOADING, WAIT.";
        action = "LEFT MENU > RECONNECT";
        snprintf(elapsed, sizeof elapsed, "WAITING FOR VIDEO FOR %u S", s->age_s);
        warn = true;
    } else if (s->card == UI_CARD_STARTING) {
        headline = "CONNECTED TO H2";
        first = "WAITING FOR THE FIRST PICTURE.";
        second = "";
        action = "STARTING VIDEO...";
    } else {
        switch (s->knock) {
        case UI_KNOCK_SENDING:
            headline = "CONTACTING H2";
            first = "KEEP THE USB CABLE CONNECTED.";
            second = "";
            action = "WAITING FOR A REPLY...";
            break;
        case UI_KNOCK_ACK:
            headline = "H2 RECEIVED YOUR REQUEST";
            first = "ON YOUR MAC, CHOOSE SWITCH TO VR";
            second = "IF H2 ASKS. CHECK VR HEADSET IN";
            action = "WAITING FOR VIDEO...";
            snprintf(elapsed, sizeof elapsed, "REQUEST RECEIVED %u S AGO", s->age_s);
            break;
        case UI_KNOCK_UNREACHABLE:
        case UI_KNOCK_UNCONFIRMED:
            headline = s->knock == UI_KNOCK_UNREACHABLE ? "CANNOT REACH H2" : "NO CONFIRMATION FROM H2";
            first = "CHECK H2 IS OPEN ON YOUR MAC.";
            second = "ALLOW USB DEBUGGING IF ASKED.";
            unsigned gap = UI_KNOCK_GAP_MS / 1000;
            if (s->age_s < gap) {
                snprintf(retry, sizeof retry, "TRY AGAIN IN %u S", gap - s->age_s);
                action = retry;
            } else {
                action = "PRESS A TO TRY AGAIN";
            }
            warn = true;
            break;
        default:
            headline = "PLAY FROM YOUR MAC";
            first = "1. OPEN H2 ON YOUR MAC.";
            second = "2. CONNECT QUEST BY USB.";
            action = "PRESS A TO ASK FOR VR";
            break;
        }
    }
    bool press_a = strncmp(action, "PRESS A", 7) == 0;
    clear(c);
    ui_h2_dialog(c, 0, CARD_TOP * U, 604 * U, 314 * U);
    ui_text_shadow(c, CX(-243), CY(93), TITLE, warn ? UI_H2_ALERT : UI_H2_HINT, headline);
    // the body, from y 72, in font 1's pale blue; 19 units a line
    int y = CY(72);
    ui_text_shadow(c, CX(-243), y, BODY, UI_H2_PALE, first);
    ui_text_shadow(c, CX(-243), y + 19 * U, BODY, UI_H2_PALE, second);
    if (s->card == UI_CARD_WAITING && s->knock == UI_KNOCK_ACK)
        ui_text_shadow(c, CX(-243), y + 38 * U, BODY, UI_H2_PALE, "DISPLAY SETTINGS IF IT DOESN'T.");
    // the status line, above the legend
    int sy = CY(-83) - 38 * U;
    if (!press_a)
        ui_text_shadow(c, CX(-243), sy - 19 * U, BODY, UI_H2_HINT, action);
    if (elapsed[0])
        ui_text_shadow(c, CX(-243), sy, BODY, UI_H2_HINT, elapsed);
    if (s->card == UI_CARD_WAITING && s->last_close && s->last_close[0] &&
        s->knock != UI_KNOCK_ACK && s->knock != UI_KNOCK_SENDING) {
        char why[64];
        clip(why, sizeof why, s->last_close, 48);
        ui_text_shadow(c, CX(-243), y + 57 * U, BODY, UI_H2_PALE, why);
    }
    if (press_a)
        ui_h2_legend(c, CARD_LEGEND_X, CARD_LEGEND_Y, BODY,
                     (struct ui_h2_prompt[]){{'A', s->knock == UI_KNOCK_NONE ? "ASK FOR VR" : "TRY AGAIN"},
                                             {0, "MENU OPTIONS"}}, 2);
    else
        ui_h2_legend(c, CARD_LEGEND_X, CARD_LEGEND_Y, BODY,
                     (struct ui_h2_prompt[]){{0, "MENU OPTIONS"}}, 1);
}

void ui_draw_stats(struct ui_canvas *c, const struct ui_stats *s) {
    clear(c);
    ui_h2_dialog(c, 0, 0, c->w, c->h);
    char line[48];
    if (!s->valid) {
        ui_text_shadow(c, 20, 60, 3, UI_H2_PALE, "STATS...");
        return;
    }
    snprintf(line, sizeof line, "FPS %.0f", (double)s->fps);
    ui_text_shadow(c, 20, 12, 3, UI_H2_HINT, line);
    snprintf(line, sizeof line, "LATENCY %.0f MS", (double)s->latency_ms);
    ui_text_shadow(c, 20, 44, 3, UI_H2_HINT, line);
    snprintf(line, sizeof line, "DECODE %.1f MS", (double)s->decode_ms);
    ui_text_shadow(c, 20, 76, 3, UI_H2_HINT, line);
    snprintf(line, sizeof line, "BITRATE %.0f MBPS", (double)s->mbps);
    ui_text_shadow(c, 20, 108, 3, UI_H2_HINT, line);
}
