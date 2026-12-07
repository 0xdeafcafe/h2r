// Native check: cc -std=c11 -Wall -Wextra -Werror -I ship/platform/quest/app/src/main/cpp ship/platform/quest/test/view_test.c -o "$TMPDIR/view_test" && "$TMPDIR/view_test"
#include "view.h"

#include <stdio.h>
#include <stdlib.h>

#define CHECK(c) do { if (!(c)) { fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c); exit(1); } } while (0)

static enum view_kind choose(bool have, bool imm, bool answered, bool panel, uint64_t waited) {
    struct view_in in = {.have_record = have, .record_immersive = imm,
                         .answered = answered, .panel_fresh = panel,
                         .waited_ms = waited};
    return view_choose(&in);
}

// The return from a taken-off headset: no picture yet, then the game's own
// flat frame from before it had the head, then the immersive picture. The
// 2D screen is never shown on the way.
static void return_goes_straight_to_immersive(void) {
    CHECK(choose(false, false, false, false, 0) == VIEW_WAIT);
    CHECK(choose(false, false, true, true, 5000) == VIEW_WAIT);
    // A flat picture before the game has answered: wait, do not show it.
    CHECK(choose(true, false, false, false, 100) == VIEW_WAIT);
    CHECK(choose(true, false, false, false, VIEW_SETTLE_MS - 1) == VIEW_WAIT);
    // The immersive picture is shown at once, answered or not.
    CHECK(choose(true, true, false, false, 0) == VIEW_IMMERSIVE);
    CHECK(choose(true, true, true, false, 9999) == VIEW_IMMERSIVE);
}

// A menu or a cutscene is a flat picture with a panel: shown as soon as the
// newest answer names the panel, and not before the game has answered.
static void flat_screen_shows_for_a_panel_or_an_answer(void) {
    CHECK(choose(true, false, false, true, 0) == VIEW_FLOATING);
    CHECK(choose(true, false, true, false, 0) == VIEW_FLOATING);
    // A game that never answers still gets its screen after the settle time.
    CHECK(choose(true, false, false, false, VIEW_SETTLE_MS) == VIEW_FLOATING);
}

// The panel shows only while the newest answer is recent: a menu closed
// while the headset was off leaves nothing behind.
static void panel_goes_stale(void) {
    CHECK(!view_panel_fresh(1000, 0));
    CHECK(view_panel_fresh(1000, 1000));
    CHECK(view_panel_fresh(1000 + VIEW_PANEL_FRESH_MS, 1000));
    CHECK(!view_panel_fresh(1001 + VIEW_PANEL_FRESH_MS, 1000));
    CHECK(!view_panel_fresh(999, 1000));
    CHECK(view_now_ms() > 0);
}

// The panel outlasts its answer by the linger, so the flat frames still in
// flight when a cutscene ends do not jump to the screen's own place.
static void panel_lingers_after_its_answer(void) {
    CHECK(view_panel_stands(true, 1000, 0));
    CHECK(!view_panel_stands(false, 1000, 0));
    CHECK(view_panel_stands(false, 1000 + VIEW_PANEL_LINGER_MS, 1000));
    CHECK(!view_panel_stands(false, 1001 + VIEW_PANEL_LINGER_MS, 1000));
    CHECK(!view_panel_stands(false, 999, 1000));
    // A cutscene's end: immersive records show at once whatever the panel.
    CHECK(choose(true, true, true, false, 9999) == VIEW_IMMERSIVE);
    CHECK(choose(true, false, true, false, 9999) == VIEW_FLOATING);
}

int main(void) {
    return_goes_straight_to_immersive();
    flat_screen_shows_for_a_panel_or_an_answer();
    panel_goes_stale();
    panel_lingers_after_its_answer();
    puts("view_test: ok");
    return 0;
}
