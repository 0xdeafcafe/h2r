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
    const char *label = s->card == UI_CARD_WAITING ? "H2 OFFLINE - GAME CONTROLS DISABLED"
                      : s->card == UI_CARD_STARTING ? "H2 CONNECTED - WAITING FOR VIDEO"
                      : s->card == UI_CARD_STALLED ? "NO NEW PICTURE - CHECK THE GAME"
                      : "H2 CONNECTED";
    ui_text_draw(c, UI_ROW_X, y, 2, s->card == UI_CARD_NONE ? WHITE : WARN, label);
}

void ui_draw_menu(struct ui_canvas *c, const struct ui_menu *m, const struct ui_status *s,
                  bool cursor, float u, float v) {
    panel(c);
    ui_text_draw(c, UI_ROW_X, 20, 5, WHITE, "H2 QUEST");
    ui_fill(c, UI_ROW_X, UI_TITLE_H - 6, UI_ROW_W, 2, ACCENT);
    if (m->game_paused && !m->offline) {
        int w = ui_text_width("PAUSED", 3);
        ui_text_draw(c, UI_PANEL_PX - UI_ROW_X - w, 28, 3, ACCENT, "PAUSED");
    }
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        int y = UI_ROW_TOP + i * UI_ROW_STEP;
        bool enabled = ui_row_enabled(m, i);
        bool hover = enabled && i == m->hover;
        ui_fill(c, UI_ROW_X, y, UI_ROW_W, UI_ROW_H, hover ? HOVER : ROW);
        if (hover)
            ui_fill(c, UI_ROW_X, y, 6, UI_ROW_H, ACCENT);
        char label[48];
        ui_row_label(m, i, label, sizeof label);
        ui_text_draw(c, UI_ROW_X + 22, y + (UI_ROW_H - ui_text_height(3)) / 2, 3, enabled ? WHITE : DIM, label);
    }
    int y = UI_ROW_TOP + UI_ROW_COUNT * UI_ROW_STEP + 6;
    link_line(c, y, s);
    if (!m->offline && s->app_error && s->app_error[0]) {
        char err[64];
        clip(err, sizeof err, s->app_error, 46);
        ui_text_draw(c, UI_ROW_X, y + 22, 2, WARN, err);
    }
    if (cursor)
        ui_disc(c, (int)(u * UI_PANEL_PX), (int)(v * UI_PANEL_PX), 7, WHITE);
}

// At scale 3 the text column fits 33 characters. The coloured band
// always carries the next action or what the viewer is waiting for.
void ui_draw_card(struct ui_canvas *c, const struct ui_status *s) {
    const char *title, *first, *second, *action;
    char elapsed[64] = "", retry[48];
    bool warn = false;
    if (s->card == UI_CARD_STALLED) {
        title = "NO NEW PICTURE";
        first = "CHECK H2 ON YOUR MAC.";
        second = "IF A LEVEL IS LOADING, WAIT.";
        action = "LEFT MENU > RECONNECT";
        snprintf(elapsed, sizeof elapsed, "WAITING FOR VIDEO FOR %u S", s->age_s);
        warn = true;
    } else if (s->card == UI_CARD_STARTING) {
        title = "CONNECTED TO H2";
        first = "WAITING FOR THE FIRST PICTURE.";
        second = "";
        action = "STARTING VIDEO...";
    } else {
        switch (s->knock) {
        case UI_KNOCK_SENDING:
            title = "CONTACTING H2";
            first = "KEEP THE USB CABLE CONNECTED.";
            second = "";
            action = "WAITING FOR A REPLY...";
            break;
        case UI_KNOCK_ACK:
            title = "H2 RECEIVED YOUR REQUEST";
            first = "ON YOUR MAC, CHOOSE SWITCH TO VR";
            second = "IF H2 ASKS. CHECK VR HEADSET IN";
            action = "WAITING FOR VIDEO...";
            snprintf(elapsed, sizeof elapsed, "REQUEST RECEIVED %u S AGO", s->age_s);
            break;
        case UI_KNOCK_UNREACHABLE:
        case UI_KNOCK_UNCONFIRMED:
            title = s->knock == UI_KNOCK_UNREACHABLE ? "CANNOT REACH H2" : "NO CONFIRMATION FROM H2";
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
            title = "PLAY FROM YOUR MAC";
            first = "1. OPEN H2 ON YOUR MAC.";
            second = "2. CONNECT QUEST BY USB.";
            action = "PRESS A TO ASK FOR VR";
            break;
        }
    }
    panel(c);
    ui_text_draw(c, UI_ROW_X, 20, 5, WHITE, "H2 QUEST");
    ui_fill(c, UI_ROW_X, UI_TITLE_H - 6, UI_ROW_W, 2, ACCENT);
    ui_text_draw(c, UI_ROW_X, 114, 3, warn ? WARN : WHITE, title);
    ui_text_draw(c, UI_ROW_X, 184, 3, WHITE, first);
    ui_text_draw(c, UI_ROW_X, 224, 3, WHITE, second);
    if (s->card == UI_CARD_WAITING && s->knock == UI_KNOCK_ACK)
        ui_text_draw(c, UI_ROW_X, 264, 3, WHITE, "DISPLAY SETTINGS IF IT DOESN'T.");
    ui_fill(c, UI_ROW_X, 326, UI_ROW_W, 72, HOVER);
    ui_text_draw(c, UI_ROW_X + 20, 352, 3, WHITE, action);
    if (elapsed[0])
        ui_text_draw(c, UI_ROW_X, 430, 2, DIM, elapsed);
    if (s->card == UI_CARD_WAITING && s->last_close && s->last_close[0] &&
        s->knock != UI_KNOCK_ACK && s->knock != UI_KNOCK_SENDING) {
        char why[64];
        clip(why, sizeof why, s->last_close, 48);
        ui_text_draw(c, UI_ROW_X, 476, 2, DIM, why);
    }
    ui_fill(c, UI_ROW_X, 542, UI_ROW_W, 2, ACCENT);
    ui_text_draw(c, UI_ROW_X, 572, 2, DIM, "LEFT MENU OPENS THE APP MENU");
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
