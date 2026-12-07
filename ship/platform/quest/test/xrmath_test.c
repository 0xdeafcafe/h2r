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

// The laser's ray against the panel is the game's `Panel::hit`: the same
// place in the frame (0..1 from the top left) for the same ray.
static void panel_ray_hits_where_the_game_does(void) {
    const float spos[3] = {0, 1.6f, -2}, squat[4] = {0, 0, 0, 1};
    float a[3], b[3], hit[3], uv[2];
    bool on;
    const float level[4] = {0, 0, 0, 1};
    // Straight at the centre.
    const float p0[3] = {0, 1.6f, 0};
    xm_panel_ray(p0, level, spos, squat, 1.6f, 0.9f, a, b, hit, &on, uv);
    CHECK(on && fabsf(uv[0] - 0.5f) < 1e-5f && fabsf(uv[1] - 0.5f) < 1e-5f);
    CHECK(fabsf(b[2] + 2) < 1e-4f);
    // A hand 0.4 m right and 0.2 m up of the centre, aiming straight ahead:
    // right of centre is u above 0.5, up is v below 0.5.
    const float p1[3] = {0.4f, 1.8f, 0};
    xm_panel_ray(p1, level, spos, squat, 1.6f, 0.9f, a, b, hit, &on, uv);
    CHECK(on && fabsf(uv[0] - 0.75f) < 1e-5f && fabsf(uv[1] - (0.5f - 0.2f / 0.9f)) < 1e-5f);
    // Off the right edge: not on the panel.
    const float p2[3] = {0.9f, 1.6f, 0};
    xm_panel_ray(p2, level, spos, squat, 1.6f, 0.9f, a, b, hit, &on, uv);
    CHECK(!on);
    // Aimed away: no hit, the laser a short way out.
    const float back[4] = {0, 1, 0, 0};
    xm_panel_ray(p0, back, spos, squat, 1.6f, 0.9f, a, b, hit, &on, uv);
    CHECK(!on && fabsf(b[2] - 1.5f) < 1e-4f);
    // A panel turned a quarter (its front toward -X... +X per +Z turned), the
    // hand looking at it along the same turn.
    const float s = sqrtf(0.5f);
    const float qpanel[4] = {0, s, 0, s}, ppos[3] = {-2, 1.6f, 0};
    const float qhand[4] = {0, s, 0, s}; // -Z turned to -X
    const float ph[3] = {0, 1.6f, 0};
    xm_panel_ray(ph, qhand, ppos, qpanel, 1.6f, 0.9f, a, b, hit, &on, uv);
    CHECK(on && fabsf(uv[0] - 0.5f) < 1e-4f);
}

int main(void) {
    projected_screen();
    panel_ray_hits_where_the_game_does();
    tilted_view_keeps_the_screen_level();
    held_recentre_does_not_follow_the_head();
    puts("xrmath_test: ok");
    return 0;
}
