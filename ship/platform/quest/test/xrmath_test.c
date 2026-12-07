// Native check: cc -std=c11 -Wall -Wextra -Werror -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/xrmath.c ship/platform/quest/app/src/main/cpp/pose.c ship/platform/quest/test/xrmath_test.c -lm -o "$TMPDIR/xrmath_test" && "$TMPDIR/xrmath_test"
#include "xrmath.h"
#include "pose.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(c) do { if (!(c)) { fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c); exit(1); } } while (0)

static void projected_screen(void) {
    const float fov[4] = {-0.8f, 0.8f, 0.8f, -0.8f};
    const float yaws[] = {0, 0.7f, -1.2f, 3.14159265f, -2.4f};
    const float positions[][3] = {{0, 1.6f, 0}, {3, -2, 7}, {-4, 0.5f, -6}};
    for (size_t i = 0; i < sizeof yaws / sizeof *yaws; i++) {
        float q[4] = {0, sinf(yaws[i] / 2), 0, cosf(yaws[i] / 2)};
        for (size_t j = 0; j < sizeof positions / sizeof *positions; j++) {
            float pos[3], rot[4];
            mat4 m;
            xm_screen_ahead(positions[j], q, 2.4f, pos, rot);
            xm_screen_mvp(positions[j], q, fov, 0.05f, 100, pos, rot, 3.36f, 1.68f, m);
            CHECK(m[15] > 0);
            CHECK(fabsf(m[15] - 2.4f) < 1e-5f);
            CHECK(fabsf(m[12] / m[15]) < 1e-5f);
            CHECK(fabsf(m[13] / m[15]) < 1e-5f);
            CHECK(m[0] > 0 && m[5] > 0); // local right and up stay right and up
            CHECK(fabsf(pos[1] - positions[j][1]) < 1e-6f);
        }
    }
}

static void tilted_view_keeps_the_screen_level(void) {
    const float yaw = 0.9f, pitch = 0.6f;
    float q[4] = {cosf(yaw / 2) * sinf(pitch / 2),
                  sinf(yaw / 2) * cosf(pitch / 2),
                  -sinf(yaw / 2) * sinf(pitch / 2),
                  cosf(yaw / 2) * cosf(pitch / 2)};
    const float view[3] = {2, 1, -3};
    float pos[3], rot[4];
    xm_screen_ahead(view, q, 2.4f, pos, rot);
    CHECK(fabsf(pos[0] - (view[0] - 2.4f * sinf(yaw))) < 1e-5f);
    CHECK(fabsf(pos[2] - (view[2] - 2.4f * cosf(yaw))) < 1e-5f);
    CHECK(pos[1] == view[1] && rot[0] == 0 && rot[2] == 0);
}

static void held_recentre_does_not_follow_the_head(void) {
    struct pad_state state = {0};
    struct h2_pad pad;
    struct pad_in input = {.menu = true};
    float q[4] = {0, 0, 0, 1};
    float view[3] = {0, 1.6f, 0}, screen[3], rot[4], held[3];
    CHECK(!pad_step(&state, &input, 0, &pad));
    CHECK(pad_step(&state, &input, PAD_RECENTRE_HOLD_NS, &pad));
    xm_screen_ahead(view, q, 2.4f, screen, rot);
    memcpy(held, screen, sizeof held);
    for (int i = 1; i <= 5; i++) {
        view[0] += 0.1f;
        if (pad_step(&state, &input, PAD_RECENTRE_HOLD_NS + i * 10000000ll, &pad))
            xm_screen_ahead(view, q, 2.4f, screen, rot);
        CHECK(memcmp(held, screen, sizeof held) == 0);
    }
}

int main(void) {
    projected_screen();
    tilted_view_keeps_the_screen_level();
    held_recentre_does_not_follow_the_head();
    puts("xrmath_test: ok");
    return 0;
}
