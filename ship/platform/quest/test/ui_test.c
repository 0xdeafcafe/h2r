// Native check: cc -std=c11 -Wall -Wextra -Werror -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/ui_draw.c ship/platform/quest/app/src/main/cpp/ui_text.c ship/platform/quest/test/ui_test.c -o "$TMPDIR/ui_test" && "$TMPDIR/ui_test"
#include "app_link_proto.h"
#include "ui_draw.h"
#include "ui_state.h"
#include "ui_text.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c); exit(1); } } while (0)

/// The centre of row `i` as a point of the panel.
static void row_centre(int i, float *u, float *v) {
    *u = 0.5f;
    *v = (float)(UI_ROW_TOP + i * UI_ROW_STEP + UI_ROW_H / 2) / UI_PANEL_PX;
}

static void hit_testing(void) {
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        float u, v;
        row_centre(i, &u, &v);
        CHECK(ui_hit(u, v) == i);
    }
    // between two rows, above the first, below the last, beside, off the panel
    CHECK(ui_hit(0.5f, (float)(UI_ROW_TOP + UI_ROW_H + 1) / UI_PANEL_PX) == -1);
    CHECK(ui_hit(0.5f, 0.02f) == -1);
    CHECK(ui_hit(0.5f, (float)(UI_ROW_TOP + UI_ROW_COUNT * UI_ROW_STEP + 8) / UI_PANEL_PX) == -1);
    float u, v;
    row_centre(0, &u, &v);
    CHECK(ui_hit(2.0f / UI_PANEL_PX, v) == -1);
    CHECK(ui_hit(-0.1f, v) == -1);
    CHECK(ui_hit(u, 1.0f) == -1);
    CHECK(ui_hit(1.2f, v) == -1);
    // every row fits on the panel
    CHECK(UI_ROW_TOP + (UI_ROW_COUNT - 1) * UI_ROW_STEP + UI_ROW_H < UI_PANEL_PX - 60);
}

static void the_pointing_hand(void) {
    bool off[2] = {false, false}, left[2] = {true, false}, right[2] = {false, true};
    bool both[2] = {true, true}, none[2] = {false, false}, lt[2] = {true, false};
    CHECK(ui_pick_hand(off, none) == -1);
    CHECK(ui_pick_hand(left, none) == 0);
    CHECK(ui_pick_hand(right, none) == 1);
    CHECK(ui_pick_hand(both, none) == 1);     // the right by default
    CHECK(ui_pick_hand(both, lt) == 0);       // the one pulling its trigger
    CHECK(ui_pick_hand(both, (bool[2]){true, true}) == 1);
}

static enum ui_action press_row(struct ui_menu *m, int row) {
    float u, v;
    row_centre(row, &u, &v);
    // a frame of hovering, then the trigger, then it is let go
    struct ui_in in = {.on_panel = true, .u = u, .v = v};
    ui_step(m, &in);
    in.trigger = true;
    enum ui_action a = ui_step(m, &in);
    in.trigger = false;
    CHECK(ui_step(m, &in) == UI_NONE);
    return a;
}

static void the_menu_opens_and_closes_on_menu(void) {
    struct ui_menu m = {.hover = -1};
    CHECK(!m.open);
    // closed: a trigger over where a row would be does nothing
    float u, v;
    row_centre(UI_ROW_QUIT, &u, &v);
    CHECK(ui_step(&m, &(struct ui_in){.on_panel = true, .u = u, .v = v, .trigger = true}) == UI_NONE);
    CHECK(ui_step(&m, &(struct ui_in){.menu_tap = true}) == UI_NONE);
    CHECK(m.open);
    CHECK(ui_step(&m, &(struct ui_in){.menu_tap = true}) == UI_NONE);
    CHECK(!m.open);
}

static void a_row_acts_on_the_press_edge_only(void) {
    struct ui_menu m = {.open = true, .hover = -1};
    float u, v;
    row_centre(UI_ROW_RECONNECT, &u, &v);
    struct ui_in in = {.on_panel = true, .u = u, .v = v, .trigger = true};
    // a trigger already held as the menu opened is not a press
    struct ui_menu held = {.hover = -1};
    ui_step(&held, &(struct ui_in){.menu_tap = true, .trigger = true});
    CHECK(held.open);
    CHECK(ui_step(&held, &in) == UI_NONE);
    // pressed once, then held: one action
    CHECK(ui_step(&m, &(struct ui_in){.on_panel = true, .u = u, .v = v}) == UI_NONE);
    CHECK(m.hover == UI_ROW_RECONNECT);
    CHECK(ui_step(&m, &in) == UI_DO_RECONNECT);
    CHECK(ui_step(&m, &in) == UI_NONE);
    CHECK(ui_step(&m, &in) == UI_NONE);
    // off the panel: no hover, no press
    in.on_panel = false;
    in.trigger = false;
    ui_step(&m, &in);
    in.trigger = true;
    CHECK(ui_step(&m, &in) == UI_NONE);
    CHECK(m.hover == -1);
}

static void the_rows_do_their_work(void) {
    struct ui_menu m = {.open = true, .hover = -1};
    // Pause then Resume: the label follows
    char label[48];
    ui_row_label(&m, UI_ROW_PAUSE, label, sizeof label);
    CHECK(!strcmp(label, "PAUSE GAME"));
    CHECK(press_row(&m, UI_ROW_PAUSE) == UI_DO_PAUSE);
    CHECK(m.game_paused && m.open);
    ui_row_label(&m, UI_ROW_PAUSE, label, sizeof label);
    CHECK(!strcmp(label, "RESUME GAME"));
    CHECK(press_row(&m, UI_ROW_PAUSE) == UI_DO_RESUME);
    CHECK(!m.game_paused);
    // Stats toggles
    CHECK(!m.stats_on);
    CHECK(press_row(&m, UI_ROW_STATS) == UI_DO_STATS);
    CHECK(m.stats_on);
    ui_row_label(&m, UI_ROW_STATS, label, sizeof label);
    CHECK(!strcmp(label, "STATS: ON"));
    CHECK(press_row(&m, UI_ROW_STATS) == UI_DO_STATS);
    CHECK(!m.stats_on);
    // Quality cycles Auto, Sharp, Fast, Auto
    CHECK(m.quality == UI_Q_AUTO);
    CHECK(press_row(&m, UI_ROW_QUALITY) == UI_DO_QUALITY && m.quality == UI_Q_SHARP);
    ui_row_label(&m, UI_ROW_QUALITY, label, sizeof label);
    CHECK(!strcmp(label, "QUALITY: SHARP"));
    CHECK(press_row(&m, UI_ROW_QUALITY) == UI_DO_QUALITY && m.quality == UI_Q_FAST);
    CHECK(press_row(&m, UI_ROW_QUALITY) == UI_DO_QUALITY && m.quality == UI_Q_AUTO);
    CHECK(m.open);
    // Reconnect and Quit leave it up; the rest close it
    CHECK(press_row(&m, UI_ROW_RECONNECT) == UI_DO_RECONNECT && m.open);
    CHECK(press_row(&m, UI_ROW_QUIT) == UI_DO_QUIT && m.open);
    CHECK(press_row(&m, UI_ROW_RECENTER) == UI_DO_RECENTER && !m.open);
    m.open = true;
    CHECK(press_row(&m, UI_ROW_FLAT) == UI_DO_FLAT && !m.open);
    m.open = true;
    CHECK(press_row(&m, UI_ROW_GAME_MENU) == UI_DO_GAME_MENU && !m.open);
    // every row has a label
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        ui_row_label(&m, i, label, sizeof label);
        CHECK(label[0] != 0);
    }
}

static void quality_words_round_trip(void) {
    for (int q = 0; q < UI_Q_COUNT; q++)
        CHECK(ui_quality_parse(ui_quality_name((enum ui_quality)q)) == (enum ui_quality)q);
    CHECK(ui_quality_parse("ultra") == UI_Q_AUTO);
    CHECK(ui_quality_parse(NULL) == UI_Q_AUTO);
}

// The pause decision: the headset coming off or the focus going pauses the
// game once; nothing here ever resumes it; coming back opens the menu.
static void pausing_for_the_user(void) {
    struct ui_auto a = {0};
    // focused: nothing
    struct ui_auto_out o = ui_auto_step(&a, true, true, false);
    CHECK(!o.send_pause && !o.open_menu);
    // the headset comes off: one pause, however many looks
    o = ui_auto_step(&a, false, true, false);
    CHECK(o.send_pause && !o.open_menu);
    for (int i = 0; i < 5; i++) {
        o = ui_auto_step(&a, false, true, false);
        CHECK(!o.send_pause && !o.open_menu);
    }
    // back with the game paused: the menu opens, no resume, no second pause
    o = ui_auto_step(&a, true, true, true);
    CHECK(!o.send_pause && o.open_menu);
    o = ui_auto_step(&a, true, true, true);
    CHECK(!o.send_pause && !o.open_menu);
    // and the next removal pauses again
    o = ui_auto_step(&a, false, true, false);
    CHECK(o.send_pause);
}

static void pausing_edge_cases(void) {
    // no stream: nothing to pause
    struct ui_auto a = {0};
    CHECK(!ui_auto_step(&a, false, false, false).send_pause);
    // the game is already paused (the user did it): not sent, and the return opens no menu
    struct ui_auto b = {0};
    CHECK(!ui_auto_step(&b, false, true, true).send_pause);
    CHECK(!ui_auto_step(&b, true, true, true).open_menu);
    // a pause the game refused (not paused on return): no menu
    struct ui_auto c = {0};
    CHECK(ui_auto_step(&c, false, true, false).send_pause);
    CHECK(!ui_auto_step(&c, true, true, false).open_menu);
}

static void offline_menu(void) {
    struct ui_menu m = {.open = true, .offline = true};
    CHECK(press_row(&m, UI_ROW_PAUSE) == UI_NONE && !m.game_paused);
    CHECK(press_row(&m, UI_ROW_QUALITY) == UI_NONE && m.quality == UI_Q_AUTO);
    CHECK(press_row(&m, UI_ROW_FLAT) == UI_NONE && m.open);
    CHECK(press_row(&m, UI_ROW_GAME_MENU) == UI_NONE && m.open);
    CHECK(press_row(&m, UI_ROW_STATS) == UI_DO_STATS && m.stats_on);
    char label[48];
    ui_row_label(&m, UI_ROW_RECONNECT, label, sizeof label);
    CHECK(!strcmp(label, "ASK TO SWITCH TO VR"));
    CHECK(press_row(&m, UI_ROW_RECONNECT) == UI_DO_KNOCK && !m.open);
}

static void cards(void) {
    struct ui_link link = {0};
    CHECK(ui_card_pick(&link, 1000000) == UI_CARD_WAITING);
    CHECK(ui_link_age_ms(&link, 1000000) == 0);
    link.knock_ms = 1200;
    CHECK(ui_link_age_ms(&link, 1400) == 200);
    CHECK(ui_link_age_ms(&link, 1199) == 0);
    CHECK(ui_knock_ack("HTTP/1.1 204 No Content", 23));
    CHECK(!ui_knock_ack("HTTP/1.1 204", 12));
    CHECK(!ui_knock_ack("HTTP/1.1 2040", 13));
    CHECK(!ui_knock_ack("HTTP/1.1 400 Bad Request", 24));

    link = (struct ui_link){.opened_ns = 9000000000};
    CHECK(ui_card_pick(&link, 9001) == UI_CARD_STARTING);
    CHECK(ui_card_pick(&link, 9001 + UI_STALL_MS - 1) == UI_CARD_STARTING);
    CHECK(ui_card_pick(&link, 9001 + UI_STALL_MS) == UI_CARD_STALLED);
    // A retained picture from the old connection cannot hide a stalled one.
    ui_link_shown(&link, link.opened_ns - 1, 15000000000);
    CHECK(ui_card_pick(&link, 15001) == UI_CARD_STALLED);
    ui_link_shown(&link, link.opened_ns + 1, 15000000000);
    CHECK(ui_card_pick(&link, 15001) == UI_CARD_NONE);
    CHECK(ui_card_pick(&link, 15001 + UI_STALL_MS) == UI_CARD_STALLED);
    ui_link_shown(&link, 20000000000, 21000000000);
    CHECK(ui_card_pick(&link, 21001) == UI_CARD_NONE);
}

static void stats_window(void) {
    struct ui_stats s = {0};
    // 30 pictures in a second, 1 MB: 8 Mbit/s
    uint64_t bytes = 5000;
    for (int i = 0; i < 61; i++) {
        uint64_t now = 10000 + (uint64_t)i * 1000 / 60 * 1; // 60 Hz XR frames
        if (i % 2 == 0)
            bytes += 1000000 / 30;
        // a new picture every second XR frame; repeats keep the retained one
        ui_stats_note(&s, now, 100 + (uint64_t)(i / 2), 41.0f, 3.5f, bytes);
    }
    CHECK(s.valid);
    CHECK(s.fps > 28.0f && s.fps < 32.5f);
    CHECK(s.mbps > 7.0f && s.mbps < 9.5f);
    CHECK(s.latency_ms == 41.0f && s.decode_ms == 3.5f);
    // a repeated id does not count
    struct ui_stats r = {0};
    ui_stats_note(&r, 1000, 7, 1, 1, 0);
    ui_stats_note(&r, 1100, 7, 1, 1, 0);
    CHECK(r.frames == 1);
}

static void the_wire(void) {
    char b[200];
    CHECK(app_request_json(APP_PAUSE, UI_Q_AUTO, "unmount", b, sizeof b) > 0);
    CHECK(!strcmp(b, "{\"op\":\"pause\",\"why\":\"unmount\"}"));
    CHECK(app_request_json(APP_QUALITY, UI_Q_FAST, "menu", b, sizeof b) > 0);
    CHECK(!strcmp(b, "{\"op\":\"quality\",\"quality\":\"fast\",\"why\":\"menu\"}"));
    CHECK(app_request_json(APP_FLAT, UI_Q_AUTO, NULL, b, sizeof b) > 0);
    CHECK(strstr(b, "\"op\":\"flat\""));
    CHECK(app_request_json(APP_MENU, UI_Q_AUTO, "menu", b, sizeof b) > 0);
    CHECK(!strcmp(b, "{\"op\":\"menu\",\"why\":\"menu\"}"));
    CHECK(app_request_json(APP_STATUS, UI_Q_AUTO, "menu", b, 8) == -1);
    // what app_control.rs's Status serialises as
    const char *ok = "{\"paused\":true,\"held\":true,\"available\":true,\"quality\":\"sharp\"}";
    struct app_reply r = app_parse_reply(ok);
    CHECK(r.ok && r.paused && r.held && r.available && r.quality == UI_Q_SHARP && !r.error[0]);
    const char *bad = "{\"paused\":false,\"held\":false,\"available\":false,\"quality\":\"auto\","
                      "\"error\":\"no campaign is running to pause\"}";
    r = app_parse_reply(bad);
    CHECK(r.ok && !r.paused && !r.available);
    CHECK(!strcmp(r.error, "no campaign is running to pause"));
    CHECK(!app_parse_reply("nope").ok);
    const char *http = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello";
    const char *body;
    CHECK(app_http_split(http, strlen(http), &body) == 200);
    CHECK(!strcmp(body, "hello"));
    const char *bad_req = "HTTP/1.1 400 Bad Request\r\n\r\nwhy";
    CHECK(app_http_split(bad_req, strlen(bad_req), &body) == 400);
    CHECK(app_http_split("garbage", 7, &body) == -1);
}

static size_t lit(const struct ui_canvas *c, int x, int y, int w, int h) {
    size_t n = 0;
    for (int j = y; j < y + h; j++)
        for (int i = x; i < x + w; i++) {
            const uint8_t *p = c->px + ((size_t)j * c->w + i) * 4;
            if (p[0] > 200 && p[1] > 200 && p[2] > 200 && p[3] > 200)
                n++;
        }
    return n;
}

static void drawing(void) {
    CHECK(ui_text_width("AB", 3) == 11 * 3);
    CHECK(ui_text_width("", 3) == 0);
    uint8_t *px = malloc((size_t)UI_PANEL_PX * UI_PANEL_PX * 4);
    struct ui_canvas c = {px, UI_PANEL_PX, UI_PANEL_PX};
    struct ui_menu m = {.open = true, .hover = UI_ROW_STATS, .game_paused = true};
    struct ui_status st = {.card = UI_CARD_NONE,
                           .last_close = "", .app_error = ""};
    ui_draw_menu(&c, &m, &st, false, 0, 0);
    // translucent dark panel, an opaque accent border
    CHECK(px[(100 * UI_PANEL_PX + 8) * 4 + 3] > 150 && px[(100 * UI_PANEL_PX + 8) * 4 + 3] < 255);
    CHECK(px[(100 * UI_PANEL_PX + 8) * 4] < 40);
    CHECK(px[(100 * UI_PANEL_PX + 1) * 4 + 3] == 255);
    // each row's label has white pixels; the hovered row is the accent's blue, not the idle grey
    for (int i = 0; i < UI_ROW_COUNT; i++)
        CHECK(lit(&c, UI_ROW_X + 22, UI_ROW_TOP + i * UI_ROW_STEP, 360, UI_ROW_H) > 80);
    const uint8_t *hov = px + (((size_t)(UI_ROW_TOP + UI_ROW_STATS * UI_ROW_STEP + 4)) * UI_PANEL_PX + 560) * 4;
    const uint8_t *idle = px + (((size_t)(UI_ROW_TOP + UI_ROW_RECENTER * UI_ROW_STEP + 4)) * UI_PANEL_PX + 560) * 4;
    CHECK(hov[2] > idle[2] + 40);
    // the cursor dot lands where it is asked
    size_t before = lit(&c, 300, 300, 20, 20);
    ui_draw_menu(&c, &m, &st, true, 310.0f / UI_PANEL_PX, 310.0f / UI_PANEL_PX);
    CHECK(lit(&c, 300, 300, 20, 20) > before + 50);
    // an error from the game is on the panel
    st.app_error = "no campaign is running to pause";
    ui_draw_menu(&c, &m, &st, false, 0, 0);
    int ey = UI_ROW_TOP + UI_ROW_COUNT * UI_ROW_STEP + 6 + 22;
    size_t warn = 0;
    for (int j = ey; j < ey + 14; j++)
        for (int i = UI_ROW_X; i < UI_ROW_X + 560; i++) {
            const uint8_t *p = px + ((size_t)j * UI_PANEL_PX + i) * 4;
            if (p[0] > 200 && p[1] > 150 && p[2] < 120)
                warn++;
        }
    CHECK(warn > 50);
    // the cards
    st.card = UI_CARD_WAITING;
    st.app_error = "";
    st.last_close = "cannot reach the video port";
    for (int knock = UI_KNOCK_NONE; knock <= UI_KNOCK_UNCONFIRMED; knock++) {
        st.knock = (enum ui_knock)knock;
        ui_draw_card(&c, &st);
        CHECK(lit(&c, UI_ROW_X, 184, UI_ROW_W, 22) > 100);
        CHECK(lit(&c, UI_ROW_X, 352, UI_ROW_W, 22) > 100);
        CHECK((lit(&c, UI_ROW_X, 264, UI_ROW_W, 22) > 100) == (knock == UI_KNOCK_ACK));
    }
    st.card = UI_CARD_STARTING;
    ui_draw_card(&c, &st);
    CHECK(lit(&c, UI_ROW_X, 114, UI_ROW_W, 22) > 100);
    st.card = UI_CARD_STALLED;
    st.age_s = 12;
    ui_draw_card(&c, &st);
    CHECK(lit(&c, UI_ROW_X, 114, UI_ROW_W, 22) == 0); // title turns amber
    CHECK(lit(&c, UI_ROW_X, 352, UI_ROW_W, 22) > 100);
    m.offline = true;
    ui_draw_menu(&c, &m, &st, false, 0, 0);
    CHECK(lit(&c, UI_ROW_X, UI_ROW_TOP, UI_ROW_W, UI_ROW_H) == 0);
    CHECK(lit(&c, UI_ROW_X, UI_ROW_TOP + UI_ROW_RECONNECT * UI_ROW_STEP, UI_ROW_W, UI_ROW_H) > 80);
    // the stats
    uint8_t *spx = malloc((size_t)UI_STATS_W * UI_STATS_H * 4);
    struct ui_canvas sc = {spx, UI_STATS_W, UI_STATS_H};
    struct ui_stats ss = {.valid = true, .fps = 71.6f, .mbps = 88.0f, .latency_ms = 43, .decode_ms = 3.2f};
    ui_draw_stats(&sc, &ss);
    CHECK(lit(&sc, 14, 12, 290, 130) > 200);
    ss.valid = false;
    ui_draw_stats(&sc, &ss);
    free(spx);
    free(px);
}

int main(void) {
    hit_testing();
    the_pointing_hand();
    the_menu_opens_and_closes_on_menu();
    a_row_acts_on_the_press_edge_only();
    the_rows_do_their_work();
    quality_words_round_trip();
    pausing_for_the_user();
    pausing_edge_cases();
    offline_menu();
    cards();
    stats_window();
    the_wire();
    drawing();
    puts("ui_test: ok");
    return 0;
}
