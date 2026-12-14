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

// A POST with no sample between two samples gets an answer with no panel and no
// rumble: it must not drop the panel the samples' answers placed.
static void a_bare_ack_keeps_the_panel(void) {
    struct answer_state st = {0};
    float panel[12] = {0, 1.6f, -2, 0, 0, 0, 1, 1.6f, 0.9f, 0.004f, 0.025f, 1};
    uint16_t rumble[2] = {7, 9}, none[2] = {0, 0};
    answer_apply(&st, true, true, true, panel, rumble, 1000);
    CHECK(st.answered && st.panel_valid && st.panel_at_ms == 1000 && st.rumble[1] == 9);
    answer_apply(&st, true, false, false, panel, none, 1100); // the bare ack
    CHECK(st.answered && st.panel_valid && st.panel_at_ms == 1000 && st.rumble[0] == 7);
    CHECK(st.panel[2] == -2);
    // The next sample's answer is the truth: a menu closed drops the panel.
    answer_apply(&st, true, true, false, panel, none, 1200);
    CHECK(!st.panel_valid && st.panel_at_ms == 1200 && st.rumble[0] == 0);
    // A refused answer clears everything.
    answer_apply(&st, true, true, true, panel, rumble, 1300);
    answer_apply(&st, false, true, false, panel, none, 1400);
    CHECK(!st.answered && !st.panel_valid && st.panel_at_ms == 0 && st.rumble[1] == 0);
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

static const float menu[12] = {0, 1.5f, -2, 0, 0, 0, 1, 1.6f, 0.9f, 0.004f, 0.025f, 1};
static const float cinema[12] = {0, 1.6f, -3, 0, 0, 0, 1, 5, 3, 0, 0, 1};

static void held_panels_do_not_hold_pointers(void) {
    struct view_panel panel = {0};
    CHECK(!view_panel_step(&panel, VIEW_WAIT, 0, 100, menu));
    CHECK(!view_panel_step(&panel, VIEW_FLOATING, 1, 105, NULL));
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 2, 110, menu));
    CHECK(panel.interactive && panel.data[11] == 1);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 3, 120, NULL));
    CHECK(!panel.interactive && panel.data[7] == menu[7]);
    CHECK(!view_panel_step(&panel, VIEW_FLOATING, 4, 111 + VIEW_PANEL_LINGER_MS, NULL));
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 5, 600, cinema));
    CHECK(!panel.interactive && panel.data[7] == cinema[7]);
    CHECK(!view_panel_step(&panel, VIEW_IMMERSIVE, 6, 610, menu));
    CHECK(!view_panel_step(&panel, VIEW_FLOATING, 7, 620, NULL));
}

static void a_repeated_picture_waits_for_a_new_panel_kind(void) {
    struct view_panel panel = {0};
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 8, 100, cinema));
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 8, 112, menu));
    CHECK(!panel.interactive && panel.data[7] == cinema[7]);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 9, 125, menu));
    CHECK(panel.interactive && panel.data[7] == menu[7]);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 9, 135, cinema));
    CHECK(!panel.interactive && panel.data[7] == menu[7]);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 10, 150, cinema));
    CHECK(!panel.interactive && panel.data[7] == cinema[7]);
    // The next decoded frame still belongs to the movie. Its header
    // is temporarily absent, then a menu answer arrives before a new frame.
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 11, 162, NULL));
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 11, 174, menu));
    CHECK(!panel.interactive && panel.data[7] == cinema[7]);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 12, 184, menu));
    CHECK(panel.interactive && panel.data[7] == menu[7]);
}

static void recenter_preserves_size_drop_and_heading(void) {
    struct view_panel panel = {0};
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 1, 1000, menu));
    const float old_head[3] = {0, 1.6f, 0}, new_head[3] = {1, 1.8f, 2};
    const float left[4] = {0, 0.70710678f, 0, 0.70710678f};
    view_panel_recenter(&panel, old_head, new_head, left);
    CHECK(view_panel_step(&panel, VIEW_FLOATING, 1, 1010, NULL));
    CHECK(!panel.interactive);
    CHECK(fabsf(panel.data[0] + 1) < 1e-5f && fabsf(panel.data[1] - 1.7f) < 1e-5f);
    CHECK(fabsf(panel.data[2] - 2) < 1e-5f && panel.data[4] == left[1]);
    CHECK(panel.data[7] == menu[7] && panel.data[8] == menu[8]);
    CHECK(!view_record_current(31, 32, 5));
    CHECK(!view_record_current(32, 32, 5000));
    CHECK(!view_record_current(0, 32, 5));
    CHECK(view_record_current(0, 32, VIEW_SETTLE_MS));
    CHECK(view_record_current(33, 32, 5));
    CHECK(view_record_current(0, 0, 5));
}

static void broken_answers_do_not_reach_the_display(void) {
    float invalid[12];
    CHECK(view_panel_valid(menu) && view_panel_valid(cinema));
    for (int i = 0; i < 12; ++i) {
        memcpy(invalid, menu, sizeof invalid);
        invalid[i] = NAN;
        CHECK(!view_panel_valid(invalid));
    }
    memcpy(invalid, menu, sizeof invalid);
    invalid[6] = 0;
    CHECK(!view_panel_valid(invalid));
    invalid[6] = 1;
    invalid[7] = -1;
    CHECK(!view_panel_valid(invalid));
    struct answer_state st = {0};
    const uint16_t rumble[2] = {4, 6};
    answer_apply(&st, true, true, true, invalid, rumble, 10);
    CHECK(st.answered && !st.panel_valid && st.rumble[1] == 6);
}

static void the_atlas_is_not_the_eye(void) {
    const uint16_t left[4] = {0, 0, 1600, 1800}, right[4] = {1600, 0, 1600, 1800};
    const uint16_t invalid[4] = {3400, 0, 1600, 1800};
    CHECK(view_eye_rect(right, 4000, 1800));
    CHECK(!view_eye_rect(invalid, 4000, 1800));
    // The extra 800 columns are insets. The original eye was 2400 x 2250.
    float aspect = view_screen_aspect(left, 4000, 1800, 1.5f, 1.25f);
    CHECK(fabsf(aspect - 2400.0f / 2250.0f) < 1e-5f);
    CHECK(aspect == view_screen_aspect(right, 4000, 1800, 1.5f, 1.25f));
    CHECK(view_screen_aspect(invalid, 3840, 1920, 1, 1) == 1);
    CHECK(view_screen_aspect(left, 0, 0, 1, 1) == 1);
}

int main(void) {
    return_goes_straight_to_immersive();
    flat_screen_shows_for_a_panel_or_an_answer();
    panel_goes_stale();
    a_bare_ack_keeps_the_panel();
    panel_lingers_after_its_answer();
    held_panels_do_not_hold_pointers();
    a_repeated_picture_waits_for_a_new_panel_kind();
    recenter_preserves_size_drop_and_heading();
    broken_answers_do_not_reach_the_display();
    the_atlas_is_not_the_eye();
    puts("view_test: ok");
    return 0;
}
