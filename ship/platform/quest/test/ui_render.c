// Renders every screen the Quest apps draw for themselves to PNG, over a
// stand-in world, so the look can be judged without a headset.
// Host build (not cargo):
//   cc -std=c11 -Wall -Wextra -Werror -I ship/platform/quest/app/src/main/cpp \
//      ship/platform/quest/app/src/main/cpp/ui_draw.c ship/platform/quest/app/src/main/cpp/ui_text.c \
//      ship/platform/quest/test/ui_render.c -o "$TMPDIR/ui_render" && "$TMPDIR/ui_render" <out dir>
#include "app_link_proto.h"
#include "game_card.h"
#include "ui_draw.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t crc_table[256];

static uint32_t crc(uint32_t c, const uint8_t *p, size_t n) {
    for (size_t i = 0; i < n; i++)
        c = crc_table[(c ^ p[i]) & 255] ^ (c >> 8);
    return c;
}

static void chunk(FILE *f, const char *type, const uint8_t *d, uint32_t n) {
    uint8_t h[8] = {(uint8_t)(n >> 24), (uint8_t)(n >> 16), (uint8_t)(n >> 8), (uint8_t)n};
    memcpy(h + 4, type, 4);
    fwrite(h, 1, 8, f);
    if (n) fwrite(d, 1, n, f);
    uint32_t v = crc(crc(0xFFFFFFFFu, (const uint8_t *)type, 4), d, n) ^ 0xFFFFFFFFu;
    uint8_t t[4] = {(uint8_t)(v >> 24), (uint8_t)(v >> 16), (uint8_t)(v >> 8), (uint8_t)v};
    fwrite(t, 1, 4, f);
}

/// An RGB PNG with stored (uncompressed) deflate blocks: no zlib needed.
static int write_png(const char *path, const uint8_t *rgb, int w, int h) {
    FILE *f = fopen(path, "wb");
    if (!f) return -1;
    for (uint32_t i = 0; i < 256; i++) {
        uint32_t c = i;
        for (int k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320u ^ (c >> 1) : c >> 1;
        crc_table[i] = c;
    }
    size_t raw = (size_t)h * (1 + (size_t)w * 3);
    uint8_t *z = malloc(raw + raw / 65535 * 5 + 64), *r = malloc(raw);
    for (int y = 0; y < h; y++) {
        r[(size_t)y * (1 + w * 3)] = 0;
        memcpy(r + (size_t)y * (1 + w * 3) + 1, rgb + (size_t)y * w * 3, (size_t)w * 3);
    }
    size_t o = 0;
    z[o++] = 0x78; z[o++] = 0x01;
    uint32_t a = 1, b = 0;
    for (size_t i = 0; i < raw; i++) { a = (a + r[i]) % 65521; b = (b + a) % 65521; }
    for (size_t i = 0; i < raw; i += 65535) {
        size_t n = raw - i < 65535 ? raw - i : 65535;
        z[o++] = i + n >= raw;
        z[o++] = (uint8_t)n; z[o++] = (uint8_t)(n >> 8);
        z[o++] = (uint8_t)~n; z[o++] = (uint8_t)(~n >> 8);
        memcpy(z + o, r + i, n);
        o += n;
    }
    uint32_t ad = b << 16 | a;
    z[o++] = (uint8_t)(ad >> 24); z[o++] = (uint8_t)(ad >> 16); z[o++] = (uint8_t)(ad >> 8); z[o++] = (uint8_t)ad;
    fwrite("\x89PNG\r\n\x1a\n", 1, 8, f);
    uint8_t ihdr[13] = {(uint8_t)(w >> 24), (uint8_t)(w >> 16), (uint8_t)(w >> 8), (uint8_t)w,
                        (uint8_t)(h >> 24), (uint8_t)(h >> 16), (uint8_t)(h >> 8), (uint8_t)h, 8, 2};
    chunk(f, "IHDR", ihdr, 13);
    chunk(f, "IDAT", z, (uint32_t)o);
    chunk(f, "IEND", NULL, 0);
    free(z); free(r);
    return fclose(f);
}

/// The panel over a stand-in world (a sky-to-ground gradient and a grid), the
/// way the compositor blends it: straight alpha, sRGB bytes.
static void save(const char *dir, const char *name, const struct ui_canvas *c) {
    uint8_t *rgb = malloc((size_t)c->w * c->h * 3);
    for (int y = 0; y < c->h; y++)
        for (int x = 0; x < c->w; x++) {
            int k = 70 + 60 * y / c->h;
            int grid = (x / 80 + y / 80) & 1 ? 12 : 0;
            uint8_t bg[3] = {(uint8_t)(k * 6 / 10 + grid), (uint8_t)(k * 8 / 10 + grid), (uint8_t)(k + grid)};
            const uint8_t *p = c->px + ((size_t)y * c->w + x) * 4;
            for (int i = 0; i < 3; i++)
                rgb[((size_t)y * c->w + x) * 3 + i] = (uint8_t)((p[i] * p[3] + bg[i] * (255 - p[3])) / 255);
        }
    char path[512];
    snprintf(path, sizeof path, "%s/%s.png", dir, name);
    if (write_png(path, rgb, c->w, c->h)) { perror(path); exit(1); }
    printf("%s\n", path);
    free(rgb);
}

int main(int argc, char **argv) {
    const char *dir = argc > 1 ? argv[1] : ".";
    uint8_t *px = malloc((size_t)UI_PANEL_W * UI_PANEL_H * 4); // the largest canvas
    struct ui_canvas c = {px, UI_PANEL_W, UI_PANEL_H};
    struct ui_status st = {.card = UI_CARD_NONE, .last_close = "", .app_error = ""};
    struct ui_menu m = {.open = true, .hover = UI_ROW_STATS, .stats_on = true, .game_paused = true};
    ui_draw_menu(&c, &m, &st, true, 0.55f, 0.37f);
    save(dir, "menu", &c);
    m.game_paused = false;
    m.hover = UI_ROW_PAUSE;
    st.app_error = "no campaign is running to pause";
    ui_draw_menu(&c, &m, &st, false, 0, 0);
    save(dir, "menu-error", &c);
    st.app_error = "";
    m.offline = true;
    m.hover = UI_ROW_RECONNECT;
    st.card = UI_CARD_WAITING;
    ui_draw_menu(&c, &m, &st, false, 0, 0);
    save(dir, "menu-offline", &c);

    st.last_close = "cannot reach the video port";
    static const struct { const char *name; enum ui_card_kind card; enum ui_knock knock; unsigned age; } cards[] = {
        {"card-first-launch", UI_CARD_WAITING, UI_KNOCK_NONE, 0},
        {"card-contacting", UI_CARD_WAITING, UI_KNOCK_SENDING, 0},
        {"card-received", UI_CARD_WAITING, UI_KNOCK_ACK, 7},
        {"card-unreachable", UI_CARD_WAITING, UI_KNOCK_UNREACHABLE, 30},
        {"card-starting", UI_CARD_STARTING, UI_KNOCK_NONE, 0},
        {"card-stalled", UI_CARD_STALLED, UI_KNOCK_NONE, 12},
    };
    for (size_t i = 0; i < sizeof cards / sizeof *cards; i++) {
        st.card = cards[i].card;
        st.knock = cards[i].knock;
        st.age_s = cards[i].age;
        ui_draw_card(&c, &st);
        save(dir, cards[i].name, &c);
    }

    struct ui_canvas g = {px, CARD_W, CARD_H};
    game_card(&g, "", false);
    save(dir, "game-loading", &g);
    game_card(&g, "Game files missing. Run just quest-run on your Mac, then press A.", true);
    save(dir, "game-error-retry", &g);
    game_card(&g, "The game's data is not on the headset.", false);
    save(dir, "game-error-quit", &g);

    struct ui_canvas s = {px, UI_STATS_W, UI_STATS_H};
    struct ui_stats ss = {.valid = true, .fps = 71.6f, .mbps = 88.0f, .latency_ms = 43, .decode_ms = 3.2f};
    ui_draw_stats(&s, &ss);
    save(dir, "stats", &s);
    free(px);
    return 0;
}
