// A built-in 5x7 bitmap font and the pixel fills the menu draws with, on an
// RGBA8 buffer (straight alpha). No JNI, no Android text: the app is a
// native activity with no Java of its own to draw text with, a bitmap font
// runs the same on the host (where the menu is tested) and on the headset,
// and the menu's words are few and plain. Upper case, digits and the
// punctuation the menu uses; a lower case letter draws as its capital,
// anything else as a blank.
#ifndef H2QUEST_UI_TEXT_H
#define H2QUEST_UI_TEXT_H

#include <stdbool.h>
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


#ifndef UI_U
#define UI_U 2 // pixels to a unit of the game's 640 by 480 screen
#endif

// ---- the Halo 2 look ----
// Dialogs drawn as the retail Xbox ones are: the colours are
// content/ui/design.yaml's palette, the dim is the disc's overlay colour
// (`preview::SYNTHETIC_DIM`, crates/extensions/game-core/src/ui_kit/preview.rs),
// the geometry the dialog tags' (docs/extensions/game/ui-builder-dialogs.md).
// Everything is in the game's units (640 by 480 screen), `UI_U` pixels each.
extern const uint8_t UI_H2_HINT[4];  // hint_blue: titles, the legend, a status line
extern const uint8_t UI_H2_PALE[4];  // pale_blue: body text, a row's label
extern const uint8_t UI_H2_ITEM[4];  // item_blue: a row's value
extern const uint8_t UI_H2_WHITE[4]; // white: the focused row
extern const uint8_t UI_H2_ALERT[4]; // alert: a refusal

/// Text with the retail drop shadow (down and right, dark).
void ui_text_shadow(struct ui_canvas *c, int x, int y, int scale, const uint8_t rgba[4], const char *s);
/// The backdrop under a dialog and the panel art's edge glow, over the
/// rectangle (`x`, `y`, `w`, `h`) in pixels.
void ui_h2_dialog(struct ui_canvas *c, int x, int y, int w, int h);
/// A list row's bar (`settings_list_bkd`), lit when focused.
void ui_h2_row_bar(struct ui_canvas *c, int x, int y, int w, int h, bool focused);

/// One prompt of the legend: a button glyph (`A` `B` `X` `Y`, or 0 for words
/// only) then WORDS.
struct ui_h2_prompt { char glyph; const char *words; };
/// The legend as retail's footers read, `<glyph> SELECT  <glyph> BACK`,
/// right-justified to `right`, top at `y`, glyphs `scale` times the font's cell.
void ui_h2_legend(struct ui_canvas *c, int right, int y, int scale, const struct ui_h2_prompt *p, int n);

#endif
