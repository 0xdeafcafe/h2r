// From ship/platform/quest, link the real Rust policy to the C pad sampler:
// rustc --edition=2024 --crate-type=staticlib ../../../crates/apps/quest-host/src/lib.rs -o "$TMPDIR/libscreen.a"
// cc -std=c11 -Wall -Wextra -Werror -I app/src/main/cpp -I third_party/openxr/include test/game_screen_test.c app/src/main/cpp/{xrmath,pose}.c "$TMPDIR/libscreen.a" -lm -o "$TMPDIR/game_screen" && "$TMPDIR/game_screen"
#include "game_screen.h"
#include "xrmath.h"

#include <assert.h>
#include <math.h>
#include <string.h>

// The viewer and standalone app must place an upright screen at the same
// heading for the same LOCAL pose, including the straight-up fallback.
static void placement(struct quest_screen *screen) {
    struct h2_pad pad = {0};
    struct quest_placement out = {0};
    assert(quest_screen_step(screen, NULL, false, false, true, QUEST_LOADING,
                             &pad, &out) == QUEST_HIDDEN);
    XrPosef heads[] = {
        {{0, 0, 0, 1}, {0, 1.65f, 0}},
        {{0.5f, 0.5f, -0.5f, 0.5f}, {1, 2, 3}},
        {{0.3f, -0.2f, 0.1f, sqrtf(0.86f)}, {-3, 1, 4}},
    };
    for (size_t i = 0; i < sizeof heads / sizeof heads[0]; ++i) {
        const XrPosef *head = &heads[i];
        assert(quest_screen_step(screen, head, true, true, true, QUEST_LOADING,
                                 &pad, &out) == QUEST_WAIT);
        float pos[3], rot[4], actual_pos[3], actual_rot[4], p[3], q[4];
        memcpy(p, &head->position, sizeof p);
        memcpy(q, &head->orientation, sizeof q);
        memcpy(actual_pos, &out.pose.position, sizeof actual_pos);
        memcpy(actual_rot, &out.pose.orientation, sizeof actual_rot);
        xm_screen_ahead(p, q, 2.4f, pos, rot);
        for (int j = 0; j < 3; ++j) assert(fabsf(pos[j] - actual_pos[j]) < 0.0001f);
        for (int j = 0; j < 4; ++j) assert(fabsf(rot[j] - actual_rot[j]) < 0.0001f);
    }
}

struct sample {
    int64_t t;
    struct pad_state state;
    struct quest_placement out;
    struct h2_pad pad;
};

static void step(struct quest_screen *screen, struct sample *sample, struct pad_in in) {
    bool recenter = pad_step(&sample->state, &in, sample->t++, &sample->pad);
    bool menu = sample->state.menu && !sample->state.chord;
    assert(quest_screen_step(screen, NULL, menu, recenter, true, QUEST_ACTIVE,
                             &sample->pad, &sample->out) == QUEST_RUN);
}

static void controls(struct quest_screen *screen) {
    struct sample sample = {0};
    struct pad_in in = {.ry = 0.85f, .lx = -0.7f, .rth = true};
    step(screen, &sample, in);
    assert(sample.pad.ry == in.ry);
    in.menu = true;
    step(screen, &sample, in);
    assert(sample.pad.ry == 0);
    in.menu = false;
    step(screen, &sample, in);
    assert(sample.pad.edge & PAD_START);
    assert(sample.out.game_width == 3.36f);
    in.menu = true;
    step(screen, &sample, in);
    sample.t += PAD_RECENTRE_HOLD_NS;
    step(screen, &sample, in);
    assert(fabsf(sample.out.game_width - 3.76f) < 0.0001f && sample.pad.ry == 0);
    assert(sample.pad.touch == PAD_TOUCH_RTHUMB && sample.pad.lx == in.lx);
    in.menu = false;
    step(screen, &sample, in);
    assert(!sample.pad.edge && !sample.pad.b && sample.pad.ry == 0);
    in.ry = 0;
    step(screen, &sample, in);
    in.ry = -0.75f;
    in.lg = 1;
    in.menu = true;
    step(screen, &sample, in);
    assert((sample.pad.b & PAD_BACK) && sample.pad.ry == in.ry);
    struct quest_placement out = {0};
    struct h2_pad pad = {.b = PAD_X, .edge = PAD_X};
    assert(quest_screen_step(screen, NULL, false, false, true, QUEST_RETRYABLE,
                             &pad, &out) == QUEST_RETRY);
    pad.edge = PAD_B;
    assert(quest_screen_step(screen, NULL, false, false, true, QUEST_FAILED,
                             &pad, &out) == QUEST_QUIT);
}

int main(void) {
    struct quest_screen *screen = quest_screen_new();
    placement(screen);
    controls(screen);
    quest_screen_free(screen);
    quest_screen_free(NULL);
}
