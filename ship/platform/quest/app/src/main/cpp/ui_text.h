// A built-in 5x7 bitmap font and the pixel fills the menu draws with, on an
// RGBA8 buffer (straight alpha). No JNI, no Android text: the app is a
// native activity with no Java of its own to draw text with, a bitmap font
// runs the same on the host (where the menu is tested) and on the headset,
// and the menu's words are few and plain. Upper case, digits and the
// punctuation the menu uses; a lower case letter draws as its capital,
// anything else as a blank.
#ifndef H2QUEST_UI_TEXT_H
#define H2QUEST_UI_TEXT_H

#include <stddef.h>
#include <stdint.h>

/// A drawing target: `w` x `h` RGBA8 pixels, rows from the top.
struct ui_canvas {
    uint8_t *px;
    int w, h;
};

/// Width in pixels of `s` at an integer `scale` (a glyph is 5 wide, 1 gap).
int ui_text_width(const char *s, int scale);
/// Height of a line at `scale`.
int ui_text_height(int scale);
/// Draws `s` with its top left at (`x`, `y`); colour straight RGBA.
void ui_text_draw(struct ui_canvas *c, int x, int y, int scale, const uint8_t rgba[4], const char *s);

/// A filled rectangle, source-over onto what is there.
void ui_fill(struct ui_canvas *c, int x, int y, int w, int h, const uint8_t rgba[4]);
/// A filled disc, source-over.
void ui_disc(struct ui_canvas *c, int cx, int cy, int r, const uint8_t rgba[4]);
/// A rectangle's outline `t` thick.
void ui_outline(struct ui_canvas *c, int x, int y, int w, int h, int t, const uint8_t rgba[4]);

#endif
