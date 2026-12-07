#include "ui_draw.h"

#include <stdio.h>
#include <string.h>

static const uint8_t BG[4] = {12, 16, 24, 222};
static const uint8_t ACCENT[4] = {80, 190, 255, 255};
static const uint8_t WHITE[4] = {240, 244, 250, 255};
static const uint8_t DIM[4] = {150, 162, 178, 255};
static const uint8_t ROW[4] = {255, 255, 255, 22};
static const uint8_t HOVER[4] = {40, 112, 164, 235};
static const uint8_t WARN[4] = {255, 190, 90, 255};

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

static void panel(struct ui_canvas *c) {
    clear(c);
    ui_fill(c, 0, 0, c->w, c->h, BG);
    ui_outline(c, 0, 0, c->w, c->h, 3, ACCENT);
}

static void link_line(struct ui_canvas *c, int y, const struct ui_status *s) {
    char line[64];
    snprintf(line, sizeof line, "H2: %s", s->connected ? "CONNECTED" : "NOT CONNECTED");
    ui_text_draw(c, UI_ROW_X, y, 2, s->connected ? WHITE : WARN, line);
}

void ui_draw_menu(struct ui_canvas *c, const struct ui_menu *m, const struct ui_status *s,
                  bool cursor, float u, float v) {
    panel(c);
    ui_text_draw(c, UI_ROW_X, 20, 5, WHITE, "H2 QUEST");
    ui_fill(c, UI_ROW_X, UI_TITLE_H - 6, UI_ROW_W, 2, ACCENT);
    if (m->game_paused) {
        int w = ui_text_width("PAUSED", 3);
        ui_text_draw(c, UI_PANEL_PX - UI_ROW_X - w, 28, 3, ACCENT, "PAUSED");
    }
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        int y = UI_ROW_TOP + i * UI_ROW_STEP;
        bool hover = i == m->hover;
        ui_fill(c, UI_ROW_X, y, UI_ROW_W, UI_ROW_H, hover ? HOVER : ROW);
        if (hover)
            ui_fill(c, UI_ROW_X, y, 6, UI_ROW_H, ACCENT);
        char label[48];
        ui_row_label(m, i, label, sizeof label);
        ui_text_draw(c, UI_ROW_X + 22, y + (UI_ROW_H - ui_text_height(3)) / 2, 3, WHITE, label);
    }
    int y = UI_ROW_TOP + UI_ROW_COUNT * UI_ROW_STEP + 6;
    link_line(c, y, s);
    if (s->app_error && s->app_error[0]) {
        char err[64];
        clip(err, sizeof err, s->app_error, 46);
        ui_text_draw(c, UI_ROW_X, y + 22, 2, WARN, err);
    }
    if (cursor)
        ui_disc(c, (int)(u * UI_PANEL_PX), (int)(v * UI_PANEL_PX), 7, WHITE);
}

void ui_draw_card(struct ui_canvas *c, enum ui_card_kind kind, const struct ui_status *s) {
    panel(c);
    ui_text_draw(c, UI_ROW_X, 20, 5, WHITE, "H2 QUEST");
    ui_fill(c, UI_ROW_X, UI_TITLE_H - 6, UI_ROW_W, 2, ACCENT);
    int y = 130;
    if (kind == UI_CARD_STARTING) {
        ui_text_draw(c, UI_ROW_X, y, 3, WHITE, "CONNECTED TO H2");
        ui_text_draw(c, UI_ROW_X, y + 40, 3, DIM, "WAITING FOR THE FIRST PICTURE");
    } else {
        ui_text_draw(c, UI_ROW_X, y, 3, WHITE, "WAITING FOR H2 ON YOUR MAC");
        ui_text_draw(c, UI_ROW_X, y + 64, 3, DIM, "PRESS ANY BUTTON TO ASK THE");
        ui_text_draw(c, UI_ROW_X, y + 64 + 30, 3, DIM, "GAME TO SWITCH TO VR");
    }
    y = 330;
    link_line(c, y, s);
    char line[96];
    if (kind == UI_CARD_WAITING) {
        if (s->knock_age_ms == UI_NO_KNOCK)
            snprintf(line, sizeof line, "NOT ASKED YET");
        else
            snprintf(line, sizeof line, "ASKED THE GAME %llu S AGO",
                     (unsigned long long)(s->knock_age_ms / 1000));
        ui_text_draw(c, UI_ROW_X, y + 26, 2, DIM, line);
    }
    if (s->last_close && s->last_close[0]) {
        char why[64];
        clip(why, sizeof why, s->last_close, 34);
        snprintf(line, sizeof line, "LAST ERROR: %s", why);
        ui_text_draw(c, UI_ROW_X, y + 52, 2, WARN, line);
    }
    ui_text_draw(c, UI_ROW_X, 560, 2, DIM, "MENU BUTTON: APP MENU");
}

void ui_draw_stats(struct ui_canvas *c, const struct ui_stats *s) {
    clear(c);
    ui_fill(c, 0, 0, c->w, c->h, BG);
    ui_outline(c, 0, 0, c->w, c->h, 2, ACCENT);
    char line[48];
    if (!s->valid) {
        ui_text_draw(c, 14, 60, 3, DIM, "STATS...");
        return;
    }
    snprintf(line, sizeof line, "FPS %.0f", (double)s->fps);
    ui_text_draw(c, 14, 12, 3, WHITE, line);
    snprintf(line, sizeof line, "LATENCY %.0f MS", (double)s->latency_ms);
    ui_text_draw(c, 14, 44, 3, WHITE, line);
    snprintf(line, sizeof line, "DECODE %.1f MS", (double)s->decode_ms);
    ui_text_draw(c, 14, 76, 3, WHITE, line);
    snprintf(line, sizeof line, "BITRATE %.0f MBPS", (double)s->mbps);
    ui_text_draw(c, 14, 108, 3, WHITE, line);
}
