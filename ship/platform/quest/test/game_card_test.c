// cc -Wall -Wextra -Werror -I app/src/main/cpp test/game_card_test.c app/src/main/cpp/ui_text.c -o "$TMPDIR/game_card" && "$TMPDIR/game_card"
#include "game_card.h"
#include <assert.h>
#include <stdlib.h>

static bool text_in(struct ui_canvas c, int x, int x1, int y) {
    for (int j = y; j < y + 21; ++j)
        for (int i = x; i < x1; ++i)
            if (c.px[4 * (j * c.w + i) + 1] > 125 && c.px[4 * (j * c.w + i) + 3] > 100) return true;
    return false;
}

static bool text_after(struct ui_canvas c, int x, int y) { return text_in(c, x, c.w, y); }

int main(void) {
    // the large dialog at two pixels a unit: title y 93, body from y 72, legend y -83
    struct ui_canvas c = {calloc((size_t)CARD_W * CARD_H, 4), CARD_W, CARD_H};
    assert(c.px);
    const int body = (153 - 72) * UI_U, legend = (153 + 83) * UI_U;
    game_card(&c, "", false);
    assert(text_after(c, 40 * UI_U, (153 - 93) * UI_U)); // the title
    assert(text_after(c, 40 * UI_U, body));
    assert(text_in(c, 400 * UI_U, 513 * UI_U, legend));   // the legend's right end
    game_card(&c, "Game files missing. Run just quest-run on your Mac, then press A.", true);
    assert(text_in(c, 400 * UI_U, 513 * UI_U, legend));   // A RETRY  B QUIT
    assert(text_in(c, 330 * UI_U, 400 * UI_U, legend));
    char reason[256];
    memset(reason, 'x', sizeof reason);
    reason[255] = 0;
    game_card(&c, reason, false);
    assert(text_in(c, 40 * UI_U, 513 * UI_U, body + 4 * 19 * UI_U)); // five rows of it
    assert(!text_in(c, 40 * UI_U, 513 * UI_U, body + 5 * 19 * UI_U));
    assert(!text_in(c, 300 * UI_U, 440 * UI_U, legend)); // B QUIT alone, at the right
    assert(text_in(c, 460 * UI_U, 513 * UI_U, legend));
    game_card(&c, "Error\n\n  two lines", true);
    assert(text_in(c, 40 * UI_U, 513 * UI_U, body + 19 * UI_U));
    assert(!text_in(c, 40 * UI_U, 513 * UI_U, body + 2 * 19 * UI_U));
    free(c.px);
}
