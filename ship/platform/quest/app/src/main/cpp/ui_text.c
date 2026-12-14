#include "ui_text.h"

#include <ctype.h>
#include <string.h>

// Seven rows a glyph, the low five bits of each, bit 4 the leftmost column.
struct glyph { char c; uint8_t rows[7]; };

static const struct glyph FONT[] = {
    {'A', {0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11}},
    {'B', {0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E}},
    {'C', {0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E}},
    {'D', {0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E}},
    {'E', {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F}},
    {'F', {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10}},
    {'G', {0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F}},
    {'H', {0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11}},
    {'I', {0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E}},
    {'J', {0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C}},
    {'K', {0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11}},
    {'L', {0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F}},
    {'M', {0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11}},
    {'N', {0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11}},
    {'O', {0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E}},
    {'P', {0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10}},
    {'Q', {0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D}},
    {'R', {0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11}},
    {'S', {0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E}},
    {'T', {0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04}},
    {'U', {0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E}},
    {'V', {0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04}},
    {'W', {0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A}},
    {'X', {0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11}},
    {'Y', {0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04}},
    {'Z', {0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F}},
    {'0', {0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E}},
    {'1', {0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E}},
    {'2', {0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F}},
    {'3', {0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E}},
    {'4', {0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02}},
    {'5', {0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E}},
    {'6', {0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E}},
    {'7', {0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08}},
    {'8', {0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E}},
    {'9', {0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C}},
    {'.', {0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C}},
    {',', {0x00, 0x00, 0x00, 0x00, 0x0C, 0x04, 0x08}},
    {':', {0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00}},
    {'-', {0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00}},
    {'/', {0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10}},
    {'%', {0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03}},
    {'(', {0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02}},
    {')', {0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08}},
    {'!', {0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04}},
    {'?', {0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04}},
    {'+', {0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00}},
    {'\'', {0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00}},
    {'>', {0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08}},
};

static const uint8_t *glyph_rows(char c) {
    c = (char)toupper((unsigned char)c);
    for (size_t i = 0; i < sizeof FONT / sizeof *FONT; i++)
        if (FONT[i].c == c)
            return FONT[i].rows;
    return NULL;
}

int ui_text_width(const char *s, int scale) {
    int n = (int)strlen(s);
    return n ? (n * 6 - 1) * scale : 0;
}

int ui_text_height(int scale) { return 7 * scale; }

/// Source-over of straight RGBA `src` onto the pixel at `d`.
static void over(uint8_t *d, const uint8_t src[4]) {
    unsigned sa = src[3];
    if (sa == 255) {
        memcpy(d, src, 4);
        return;
    }
    unsigned da = d[3];
    unsigned oa = sa * 255 + da * (255 - sa); // times 255
    if (oa == 0) {
        memset(d, 0, 4);
        return;
    }
    for (int i = 0; i < 3; i++)
        d[i] = (uint8_t)((src[i] * sa * 255 + d[i] * da * (255 - sa)) / oa);
    d[3] = (uint8_t)(oa / 255);
}

void ui_fill(struct ui_canvas *c, int x, int y, int w, int h, const uint8_t rgba[4]) {
    for (int j = y < 0 ? 0 : y; j < y + h && j < c->h; j++)
        for (int i = x < 0 ? 0 : x; i < x + w && i < c->w; i++)
            over(c->px + ((size_t)j * c->w + i) * 4, rgba);
}

void ui_disc(struct ui_canvas *c, int cx, int cy, int r, const uint8_t rgba[4]) {
    for (int j = cy - r; j <= cy + r; j++)
        for (int i = cx - r; i <= cx + r; i++)
            if (i >= 0 && j >= 0 && i < c->w && j < c->h &&
                (i - cx) * (i - cx) + (j - cy) * (j - cy) <= r * r)
                over(c->px + ((size_t)j * c->w + i) * 4, rgba);
}

void ui_outline(struct ui_canvas *c, int x, int y, int w, int h, int t, const uint8_t rgba[4]) {
    ui_fill(c, x, y, w, t, rgba);
    ui_fill(c, x, y + h - t, w, t, rgba);
    ui_fill(c, x, y + t, t, h - 2 * t, rgba);
    ui_fill(c, x + w - t, y + t, t, h - 2 * t, rgba);
}

void ui_text_draw(struct ui_canvas *c, int x, int y, int scale, const uint8_t rgba[4], const char *s) {
    for (; *s; s++, x += 6 * scale) {
        const uint8_t *rows = glyph_rows(*s);
        if (!rows)
            continue;
        for (int r = 0; r < 7; r++)
            for (int col = 0; col < 5; col++)
                if (rows[r] & (0x10 >> col))
                    ui_fill(c, x + col * scale, y + r * scale, scale, scale, rgba);
    }
}

// ---- the Halo 2 look ----

const uint8_t UI_H2_HINT[4] = {173, 195, 216, 255};
const uint8_t UI_H2_PALE[4] = {99, 148, 193, 255};
const uint8_t UI_H2_ITEM[4] = {143, 177, 207, 255};
const uint8_t UI_H2_WHITE[4] = {255, 255, 255, 255};
const uint8_t UI_H2_ALERT[4] = {255, 158, 143, 255};

void ui_text_shadow(struct ui_canvas *c, int x, int y, int scale, const uint8_t rgba[4], const char *s) {
    const uint8_t dark[4] = {0, 6, 20, (uint8_t)(rgba[3] * 160 / 255)};
    int d = scale > 2 ? scale / 2 : 1;
    ui_text_draw(c, x + d, y + d, scale, dark, s);
    ui_text_draw(c, x, y, scale, rgba, s);
}

void ui_h2_dialog(struct ui_canvas *c, int x, int y, int w, int h) {
    // the overlay colour's fill the game puts under every dialog
    static const uint8_t dim[4] = {0, 20, 44, 217};
    ui_fill(c, x, y, w, h, dim);
    // dialog1/dialog2: an edge glow, peak alpha 87, mean 10, gone a few units in
    for (int i = 0; i < 6 * UI_U; i++) {
        uint8_t glow[4] = {UI_H2_HINT[0], UI_H2_HINT[1], UI_H2_HINT[2], (uint8_t)(87 - 87 * i / (6 * UI_U))};
        ui_outline(c, x + i, y + i, w - 2 * i, h - 2 * i, 1, glow);
    }
}

void ui_h2_row_bar(struct ui_canvas *c, int x, int y, int w, int h, bool focused) {
    // alpha.frame_dim (110 of 255) for a row's frame at rest, full when focused
    const uint8_t rest[4] = {UI_H2_PALE[0], UI_H2_PALE[1], UI_H2_PALE[2], 110 * 60 / 255};
    const uint8_t lit[4] = {UI_H2_PALE[0], UI_H2_PALE[1], UI_H2_PALE[2], 150};
    ui_fill(c, x, y, w, h, focused ? lit : rest);
    if (focused) {
        const uint8_t edge[4] = {UI_H2_HINT[0], UI_H2_HINT[1], UI_H2_HINT[2], 255};
        ui_outline(c, x, y, w, h, 2, edge);
    }
}

static void glyph_colour(char g, uint8_t out[4]) {
    // The Xbox face buttons, as the font's own glyph colours draw them.
    static const uint8_t a[4] = {106, 190, 60, 255}, b[4] = {220, 60, 50, 255},
        x[4] = {60, 120, 220, 255}, y[4] = {240, 200, 50, 255}, start[4] = {120, 140, 170, 255};
    memcpy(out, g == 'A' ? a : g == 'B' ? b : g == 'X' ? x : g == 'S' ? start : y, 4);
}

void ui_h2_legend(struct ui_canvas *c, int right, int y, int scale, const struct ui_h2_prompt *p, int n) {
    const int r = 7 * scale / 2 + 1, space = 6 * scale;
    int total = 0;
    for (int i = 0; i < n; i++)
        total += (p[i].glyph ? 2 * r + space : 0) + ui_text_width(p[i].words, scale) +
                 (i + 1 < n ? 2 * space : 0);
    int x = right - total, mid = y + ui_text_height(scale) / 2;
    for (int i = 0; i < n; i++) {
        if (p[i].glyph) {
            uint8_t col[4];
            glyph_colour(p[i].glyph, col);
            const uint8_t ring[4] = {0, 6, 20, 150}, ink[4] = {255, 255, 255, 255};
            ui_disc(c, x + r + 1, mid + 1, r, ring);
            ui_disc(c, x + r, mid, r, col);
            char s[2] = {p[i].glyph, 0};
            ui_text_shadow(c, x + r - ui_text_width(s, scale) / 2, mid - ui_text_height(scale) / 2, scale, ink, s);
            x += 2 * r + space;
        }
        ui_text_shadow(c, x, y, scale, UI_H2_HINT, p[i].words);
        x += ui_text_width(p[i].words, scale) + 2 * space;
    }
}
