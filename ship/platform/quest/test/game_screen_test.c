// cc -std=c11 -Wall -Wextra -Werror -I app/src/main/cpp test/game_screen_test.c app/src/main/cpp/{xrmath,pose}.c -lm -o "$TMPDIR/game_screen" && "$TMPDIR/game_screen"
#include "game_screen.h"

#include <assert.h>

static void stable_anchor(void) {
    struct game_screen s = {0};
    float pos[] = {0, 1.65f, 0}, q[] = {0, 0, 0, 1};
    assert(!game_screen_place(&s, false, NULL, NULL));
    assert(!game_screen_place(&s, false, pos, (float[]){0, 0, 0, 0}));
    assert(game_screen_place(&s, false, pos, q));
    assert(s.position[0] == 0 && s.position[1] == pos[1] && s.position[2] == -2.4f);

    // Sitting down and turning to the side do not drag an existing screen.
    pos[1] = 1.1f;
    q[1] = q[3] = sqrtf(0.5f);
    assert(game_screen_place(&s, false, pos, q));
    assert(s.position[1] == 1.65f && s.position[2] == -2.4f);
    assert(game_screen_place(&s, true, NULL, NULL));
    assert(game_screen_place(&s, false, (float[]){NAN, 0, 0}, q));
    assert(s.pending && s.position[2] == -2.4f);
    assert(game_screen_place(&s, false, pos, q));
    assert(!s.pending && fabsf(s.position[0] + 2.4f) < 0.0001f);
    assert(s.position[1] == pos[1] && fabsf(s.position[2]) < 0.0001f);
    assert(s.orientation[0] == 0 && s.orientation[2] == 0);
    pos[1] = 1.7f;
    assert(game_screen_place(&s, false, pos, q));
    assert(s.position[1] == 1.1f);
}

static struct h2_pad sample(struct game_screen *s, struct pad_state *state,
                            struct pad_in input, int64_t time) {
    struct h2_pad pad;
    bool recenter = pad_step(state, &input, time, &pad);
    game_screen_input(s, state->menu && !state->chord, recenter, &pad);
    return pad;
}

static void touch_controls(void) {
    struct game_screen s = {0};
    struct pad_state state = {0};
    int64_t t = 0;
    struct pad_in in = {.ry = 0.85f, .lx = -0.7f, .rth = true};
    assert(sample(&s, &state, in, t++).ry == in.ry);
    in.menu = true;
    assert(sample(&s, &state, in, t++).ry == 0);
    in.menu = false;
    assert(sample(&s, &state, in, t++).edge & PAD_START);
    assert(game_screen_width(&s) == 3.36f);
    in.menu = true;
    sample(&s, &state, in, t);
    t += PAD_RECENTRE_HOLD_NS;
    struct h2_pad pad = sample(&s, &state, in, t++);
    assert(s.size_step == 1 && pad.ry == 0 && pad.lx == in.lx && !pad.edge);
    assert(pad.touch == PAD_TOUCH_RTHUMB);
    for (int i = 0; i < 10; ++i) {
        assert(sample(&s, &state, in, t++).ry == 0);
        assert(s.size_step == 1);
    }
    in.ry = 0.5f;
    sample(&s, &state, in, t++);
    in.ry = 1;
    sample(&s, &state, in, t++);
    assert(s.size_step == 1); // hysteresis requires a return to centre
    for (int sign = 1; sign >= -1; sign -= 2) {
        for (int i = 0; i < 8; ++i) {
            in.ry = 0;
            sample(&s, &state, in, t++);
            in.ry = (float)sign;
            sample(&s, &state, in, t++);
        }
        assert(s.size_step == sign * 2);
        assert(fabsf(game_screen_width(&s) - (sign > 0 ? 4.16f : 2.56f)) < 0.0001f);
    }
    in.menu = false;
    pad = sample(&s, &state, in, t++);
    assert(!pad.edge && !pad.b && pad.ry == 0); // no Start and no camera jump
    in.ry = 0.1f;
    sample(&s, &state, in, t++);
    in.ry = -0.75f;
    in.lg = 1;
    in.menu = true;
    pad = sample(&s, &state, in, t++);
    assert((pad.b & PAD_BACK) && pad.ry == in.ry && !s.adjusting);

    s.retry_buttons = PAD_X;
    pad = sample(&s, &state, (struct pad_in){.x = true, .b = true}, t++);
    assert(pad.b == PAD_B && pad.edge == PAD_B);
    sample(&s, &state, (struct pad_in){0}, t++);
    pad = sample(&s, &state, (struct pad_in){.x = true}, t++);
    assert(pad.b == PAD_X && pad.edge == PAD_X);
}

int main(void) {
    _Static_assert(sizeof(struct h2_pad) == 44, "quest-host Pad including touch");
    stable_anchor();
    touch_controls();
    assert(game_card_input(true, true, PAD_A) == GAME_RETRY);
    assert(game_card_input(true, true, PAD_X) == GAME_RETRY);
    assert(game_card_input(true, false, PAD_X) == GAME_WAIT);
    assert(game_card_input(true, false, PAD_B) == GAME_QUIT);
    assert(game_card_input(true, true, PAD_Y | PAD_A) == GAME_QUIT);
    assert(game_card_input(false, true, PAD_Y) == GAME_WAIT);
}
