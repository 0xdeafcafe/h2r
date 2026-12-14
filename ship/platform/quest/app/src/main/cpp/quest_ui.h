// The Rust host's drawing of the app's own screens with the disc's dialog art
// and fonts (crates/apps/quest-host/src/ui.rs, crates/extensions/game-core/src/ui_kit/quest_screens.rs).
// Only the standalone app, which links quest_host, has it; without the pack's
// disc it returns -1 and the caller draws its plain version (game_card.h,
// ui_draw.c). Keep in step with `UiScreen` in ui.rs.
#ifndef H2QUEST_QUEST_UI_H
#define H2QUEST_QUEST_UI_H

#include <stdint.h>

struct h2q_screen {
    uint32_t kind;          // 0 the menu (Quick Options), 1 a dialog (the large dialog)
    uint32_t focus;         // the lit row; past the last row, none
    uint32_t disabled;      // bit i: row i cannot be used, its text is dimmer
    uint32_t row_count;     // up to 8
    uint32_t prompt_count;  // up to 3
    const char *title, *body, *status, *name, *about; // UTF-8, may be NULL
    const char *rows[8];    // "Label" or "Label: Value", in the words' own case
    const char *values[8];  // unused, for growth
    uint8_t prompt_glyphs[3]; // 'A' 'B' 'X' 'Y' or 'S' for the Menu button
    const char *prompt_words[3];
};

/// Draws into `out` (`w` by `h` RGBA8, straight alpha, rows from the top), the
/// panel centred and transparent around it. 0 drawn, -1 no disc art, -2 too small.
int h2quest_ui_draw(const char *files, const struct h2q_screen *screen, uint8_t *out,
                    uint32_t w, uint32_t h);

#endif
