// cc -Wall -Wextra -Werror -I app/src/main/cpp test/game_card_test.c app/src/main/cpp/ui_text.c -o "$TMPDIR/game_card" && "$TMPDIR/game_card"
#include "game_card.h"
#include <assert.h>
#include <stdlib.h>

static bool text_after(struct ui_canvas c, int x, int y) {
    for (int j = y; j < y + 21; ++j)
        for (int i = x; i < c.w; ++i)
            if (c.px[4 * (j * c.w + i) + 2] > 200) return true;
    return false;
}

int main(void) {
    struct ui_canvas c = {calloc((size_t)CARD_W * CARD_H, 4), CARD_W, CARD_H};
    assert(c.px);
    game_card(&c, "", "", false);
    for (int i = 0; i < 5; ++i) {
        int y = 174 + 40 * i;
        assert(text_after(c, 355, y)); // every control has a visible action
        assert(!text_after(c, CARD_W - 46, y));
    }
    assert(text_after(c, 750, 334)); // size control
    game_card(&c, "", "Missing disc. Run push-game.sh.", true);
    assert(text_after(c, 530, 339)); // retry and quit
    char reason[256];
    memset(reason, 'x', sizeof reason);
    reason[255] = 0;
    game_card(&c, "", reason, false);
    assert(text_after(c, 810, 170 + 4 * 29));
    assert(!text_after(c, 300, 339)); // quit alone
    assert(!text_after(c, 900, 170));
    game_card(&c, "", "Error\n\n  two lines", true);
    assert(text_after(c, 45, 199));
    assert(!text_after(c, 45, 228));
    game_card(&c, "Waiting for a file", "", false);
    assert(text_after(c, 45, 170));
    assert(!text_after(c, 45, 339)); // nothing to press while it waits
    free(c.px);
}
