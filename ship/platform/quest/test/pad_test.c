// Host test for pose.c: the pad's button packing (grip hysteresis, Menu
// tap, hold and chord), the edge accumulation of the newest-sample slot,
// and the immersive post's JSON (hand-aim-design.md section 5).
//
//   cc -Wall -Wextra -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/{pose,xrmath}.c ship/platform/quest/test/pad_test.c -lm -o "$TMPDIR/pad_test" && "$TMPDIR/pad_test"
#include "pose.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(c)                                                              \
    do {                                                                      \
        if (!(c)) {                                                           \
            fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__,  \
                    #c);                                                      \
            exit(1);                                                          \
        }                                                                     \
    } while (0)

#define MS 1000000ll

static bool step(struct pad_state *st, struct pad_in in, int64_t ms,
                 struct h2_pad *out) {
    return pad_step(st, &in, ms * MS, out);
}

// The capacitive touch rides beside the buttons: a finger resting on a
// control sets its bit and nothing else (no button, no edge).
static void touch_bits(void) {
    struct pad_state st = {0};
    struct h2_pad p;
    step(&st, (struct pad_in){.ltt = true, .lth = true}, 0, &p);
    CHECK(p.touch == (PAD_TOUCH_LTRIGGER | PAD_TOUCH_LTHUMB));
    CHECK(p.b == 0 && p.edge == 0);
    step(&st, (struct pad_in){.rth = true}, 16, &p);
    CHECK(p.touch == PAD_TOUCH_RTHUMB);
    step(&st, (struct pad_in){0}, 32, &p);
    CHECK(p.touch == 0);
}

static void grip_hysteresis(void) {
    CHECK(!pad_hysteresis(false, 0.59f));
    CHECK(pad_hysteresis(false, 0.6f));
    CHECK(pad_hysteresis(true, 0.41f)); // stays down above 0.4
    CHECK(!pad_hysteresis(true, 0.4f));
    CHECK(!pad_hysteresis(true, 0.1f));

    // a squeeze that wobbles around 0.5 presses once, not repeatedly
    struct pad_state st = {0};
    struct h2_pad p;
    float path[] = {0.3f, 0.55f, 0.61f, 0.55f, 0.45f, 0.55f, 0.39f, 0.5f};
    unsigned presses = 0;
    for (unsigned i = 0; i < sizeof path / sizeof *path; i++) {
        step(&st, (struct pad_in){.rg = path[i]}, i, &p);
        if (p.edge & PAD_RIGHT_GRIP)
            presses++;
    }
    CHECK(presses == 1);
    // both grips are buttons too (the chord and the hands read them)
    step(&st, (struct pad_in){.rg = 1, .lg = 1}, 100, &p);
    CHECK((p.b & (PAD_RIGHT_GRIP | PAD_LEFT_GRIP)) == (PAD_RIGHT_GRIP | PAD_LEFT_GRIP));
    CHECK(p.rg == 1 && p.lg == 1);
}

static void buttons_and_edges(void) {
    struct pad_state st = {0};
    struct h2_pad p;
    step(&st, (struct pad_in){0}, 0, &p);
    CHECK(p.b == 0 && p.edge == 0);
    step(&st, (struct pad_in){.a = true, .x = true, .lclick = true, .rt = 0.5f,
                              .lx = -0.5f, .ry = 0.25f}, 1, &p);
    CHECK(p.b == (PAD_A | PAD_X | PAD_LCLICK));
    CHECK(p.edge == p.b);
    CHECK(p.rt == 0.5f && p.lx == -0.5f && p.ry == 0.25f);
    // held: no new edge
    step(&st, (struct pad_in){.a = true, .x = true, .lclick = true}, 2, &p);
    CHECK(p.b == (PAD_A | PAD_X | PAD_LCLICK) && p.edge == 0);
    // release then press again: the edge is back
    step(&st, (struct pad_in){.x = true, .lclick = true}, 3, &p);
    CHECK(p.edge == 0 && !(p.b & PAD_A));
    step(&st, (struct pad_in){.a = true, .b = true, .y = true, .rclick = true,
                              .x = true, .lclick = true}, 4, &p);
    CHECK(p.edge == (PAD_A | PAD_B | PAD_Y | PAD_RCLICK));
}

// The index triggers are buttons at 0.6 / 0.4 and keep their analog value;
// the grips keep theirs for the game's triggers.
static void triggers_as_buttons(void) {
    struct pad_state st = {0};
    struct h2_pad p;
    float path[] = {0.3f, 0.55f, 0.61f, 0.55f, 0.45f, 0.55f, 0.39f, 0.5f};
    unsigned rpress = 0, lpress = 0;
    for (unsigned i = 0; i < sizeof path / sizeof *path; i++) {
        step(&st, (struct pad_in){.rt = path[i], .lt = path[i]}, i, &p);
        if (p.edge & PAD_RTRIGGER) rpress++;
        if (p.edge & PAD_LTRIGGER) lpress++;
        CHECK(p.rt == path[i] && p.lt == path[i]);
    }
    CHECK(rpress == 1 && lpress == 1);
    step(&st, (struct pad_in){.rt = 1}, 100, &p);
    CHECK(p.b == PAD_RTRIGGER && p.edge == PAD_RTRIGGER && p.rt == 1 && p.lt == 0);
    step(&st, (struct pad_in){.lt = 1, .rg = 0.5f}, 101, &p);
    CHECK(p.b == PAD_LTRIGGER && p.rg == 0.5f && !(p.b & PAD_RIGHT_GRIP));
}

static void menu_tap_hold_chord(void) {
    struct pad_state st = {0};
    struct h2_pad p;
    // tap: Start on release, once, and not recentred
    CHECK(!step(&st, (struct pad_in){.menu = true}, 0, &p));
    CHECK(!(p.b & PAD_START) && p.edge == 0);
    CHECK(!step(&st, (struct pad_in){.menu = true}, 300, &p));
    CHECK(!step(&st, (struct pad_in){0}, 400, &p));
    CHECK((p.b & PAD_START) && (p.edge & PAD_START));
    CHECK(!step(&st, (struct pad_in){0}, 416, &p));
    CHECK(!(p.b & PAD_START) && p.edge == 0);

    // hold: recentres once, at 0.7 s, and sends no Start on release
    CHECK(!step(&st, (struct pad_in){.menu = true}, 1000, &p));
    CHECK(!step(&st, (struct pad_in){.menu = true}, 1699, &p));
    CHECK(step(&st, (struct pad_in){.menu = true}, 1700, &p));
    CHECK(!step(&st, (struct pad_in){.menu = true}, 1716, &p));
    CHECK(!step(&st, (struct pad_in){.menu = true}, 3000, &p));
    CHECK(!step(&st, (struct pad_in){0}, 3016, &p));
    CHECK(!(p.b & PAD_START) && !(p.edge & PAD_START));

    // chord: left grip, then Menu is Back (held), never Start, never a
    // recentre however long it is held, and the left trigger stays quiet
    // until the grip is let go
    st = (struct pad_state){0};
    step(&st, (struct pad_in){.lg = 1}, 5000, &p);
    CHECK(p.b == PAD_LEFT_GRIP && p.edge == PAD_LEFT_GRIP);
    CHECK(!step(&st, (struct pad_in){.lg = 1, .menu = true}, 5100, &p));
    CHECK((p.b & PAD_BACK) && (p.edge & PAD_BACK) && !(p.b & PAD_LEFT_GRIP));
    CHECK(p.lg == 0); // the chord's grip is not the left trigger either
    CHECK(!step(&st, (struct pad_in){.lg = 1, .menu = true}, 6000, &p));
    CHECK((p.b & PAD_BACK) && !(p.edge & PAD_BACK));
    CHECK(!step(&st, (struct pad_in){.lg = 1}, 6016, &p));
    CHECK(p.b == 0 && p.edge == 0); // no Start, no White edge
    step(&st, (struct pad_in){0}, 6032, &p);
    step(&st, (struct pad_in){.lg = 1}, 6048, &p);
    CHECK(p.b == PAD_LEFT_GRIP); // the grip works again

    // Menu pressed first, grip after: a plain tap, not the chord
    st = (struct pad_state){0};
    step(&st, (struct pad_in){.menu = true}, 8000, &p);
    step(&st, (struct pad_in){.menu = true, .lg = 1}, 8050, &p);
    CHECK(!(p.b & PAD_BACK));
}

static struct h2_immersive sample(uint64_t id, uint32_t edge) {
    struct h2_immersive s;
    memset(&s, 0, sizeof s);
    s.head_q[3] = 1;
    s.id = id;
    s.pad.edge = edge;
    return s;
}

static void edges_survive_the_slot(void) {
    struct pose_slot slot = {0};
    struct h2_immersive out;
    CHECK(!pose_slot_take(&slot, &out));
    // two samples overwrite each other before one is sent: both taps ride
    struct h2_immersive a = sample(1, PAD_A), b = sample(2, PAD_B);
    pose_slot_put(&slot, &a);
    pose_slot_put(&slot, &b);
    CHECK(pose_slot_take(&slot, &out));
    CHECK(out.id == 2 && out.pad.edge == (PAD_A | PAD_B));
    CHECK(!pose_slot_take(&slot, &out));
    // a send that fails hands its edges to the next sample
    pose_slot_failed(&slot, &out);
    struct h2_immersive c = sample(3, PAD_X);
    pose_slot_put(&slot, &c);
    CHECK(pose_slot_take(&slot, &out));
    CHECK(out.id == 3 && out.pad.edge == (PAD_A | PAD_B | PAD_X));
    // ... or merges into one already waiting
    struct h2_immersive d = sample(4, PAD_Y);
    pose_slot_put(&slot, &d);
    pose_slot_failed(&slot, &out);
    CHECK(pose_slot_take(&slot, &out));
    CHECK(out.pad.edge == (PAD_A | PAD_B | PAD_X | PAD_Y));
    // once sent, the edge is spent: the next sample has only its own
    struct h2_immersive e = sample(5, 0);
    pose_slot_put(&slot, &e);
    CHECK(pose_slot_take(&slot, &out) && out.pad.edge == 0);
}

static int count(const char *hay, const char *needle) {
    int n = 0;
    for (const char *p = hay; (p = strstr(p, needle)); p += strlen(needle))
        n++;
    return n;
}

static void json_shape(void) {
    struct h2_immersive s = sample(7, PAD_A | PAD_START);
    s.time = 123456789012ll;
    s.epoch = 2;
    s.hands[0] = (struct h2_hand){.grip_q = {0, 0, 0, 1}, .grip_p = {-0.2f, 1.1f, -0.3f},
        .aim_q = {0, 0.5f, 0, 0.5f}, .aim_p = {-0.2f, 1.1f, -0.3f}, .ok = 3};
    s.hands[1] = (struct h2_hand){.grip_q = {0, 0, 0, 1}, .aim_q = {0, 0, 0, 1},
                                  .v = {1, 2, 3}, .w = {4, 5, 6}, .ok = 0};
    s.pad.b = PAD_A | PAD_START;
    s.pad.lx = -1; s.pad.ry = 0.5f; s.pad.rt = 1; s.pad.lg = 0.25f;
    s.pad.touch = PAD_TOUCH_LTRIGGER | PAD_TOUCH_RTRIGGER;
    char body[2048];
    int n = pose_json(&s, body, sizeof body);
    CHECK(n > 0 && (size_t)n == strlen(body));
    CHECK(strstr(body, "{\"mode\":\"immersive\",\"head\":{\"q\":[") == body);
    CHECK(count(body, "\"hands\":[{\"grip\":{\"q\":[") == 1);
    CHECK(count(body, "\"grip\":") == 2 && count(body, "\"aim\":") == 2);
    CHECK(count(body, "\"ok\":3") == 1 && count(body, "\"ok\":0") == 1);
    CHECK(strstr(body, "\"v\":[1.0000,2.0000,3.0000],\"w\":[4.0000,5.0000,6.0000]") != NULL);
    CHECK(strstr(body, "\"pad\":{\"b\":65,\"edge\":65,\"lx\":-1.0000,\"ly\":0.0000,"
                       "\"rx\":0.0000,\"ry\":0.5000,\"lt\":0.0000,\"rt\":1.0000,"
                       "\"lg\":0.2500,\"rg\":0.0000,\"touch\":5}}") != NULL);
    CHECK(strstr(body, "\"time\":123456789012,\"id\":7,\"epoch\":2") != NULL);
    // braces and brackets balance, and the body ends with the pad
    int depth = 0, sq = 0;
    for (const char *p = body; *p; p++) {
        depth += (*p == '{') - (*p == '}');
        sq += (*p == '[') - (*p == ']');
        CHECK(depth >= 0 && sq >= 0);
    }
    CHECK(depth == 0 && sq == 0);
    // a buffer too small is refused, not truncated
    char small[200];
    CHECK(pose_json(&s, small, sizeof small) == -1);
}


static void pointers(void) {
    struct h2_hand h = {.ok=3, .aim_q={0,0,0,1}};
    float sp[3]={0,0,-2}, sq[4]={0,0,0,1};
    struct h2_pointer p; bool trigger=false;
    pointer_step(&p, &trigger, true, &h, 0.6f, sp, sq, 4, 2);
    CHECK(p.valid && p.pos[0] == 0.5f && p.pos[1] == 0.5f && p.down && p.pressed);
    pointer_step(&p, &trigger, true, &h, 0.5f, sp, sq, 4, 2);
    CHECK(p.valid && p.down && !p.pressed);
    h.aim_p[0]=1; h.aim_p[1]=0.5f;
    pointer_step(&p, &trigger, true, &h, 0.5f, sp, sq, 4, 2);
    CHECK(p.valid && p.pos[0] == 0.75f && p.pos[1] == 0.25f);
    pointer_step(&p, &trigger, false, &h, 0.8f, sp, sq, 4, 2);
    CHECK(!p.valid && trigger);
    pointer_step(&p, &trigger, true, &h, 0.8f, sp, sq, 4, 2);
    CHECK(p.valid && p.down && !p.pressed);
    h.aim_p[1]=0; h.aim_p[0]=3;
    pointer_step(&p, &trigger, true, &h, 0.4f, sp, sq, 4, 2);
    CHECK(!p.valid && !trigger);
    h.aim_p[0]=0; h.aim_q[1]=1; h.aim_q[3]=0;
    pointer_step(&p, &trigger, true, &h, 1, sp, sq, 4, 2);
    CHECK(!p.valid);
    struct pose_slot slot={0}; struct h2_immersive a=sample(1,0), b=sample(2,0), out;
    a.pointers[0]=(struct h2_pointer){.valid=true,.pressed=true,.down=true,.pos={0.25f,0.75f}};
    a.press_id = 1;
    b.pointers[0]=(struct h2_pointer){.valid=true,.pos={0.75f,0.5f}};
    pose_slot_put(&slot,&a); pose_slot_put(&slot,&b);
    CHECK(pose_slot_take(&slot,&out) && out.pointers[0].pressed);
    CHECK(out.press_id == 1 && out.pointers[0].pos[1] == 0.75f && !out.pointers[0].down);
    pose_slot_failed(&slot,&out); pose_slot_put(&slot,&b);
    CHECK(pose_slot_take(&slot,&out) && out.pointers[0].pressed);
    CHECK(out.press_id == 1 && out.pointers[0].pos[1] == 0.75f && !out.pointers[0].down);
    pose_slot_clear_pointers(&slot); pose_slot_failed(&slot,&out); pose_slot_put(&slot,&b);
    CHECK(pose_slot_take(&slot,&out) && !out.pointers[0].pressed);
    char json[2048]; CHECK(pose_json(&a,json,sizeof json)>0);
    CHECK(strstr(json,"\"pointers\":[{\"pos\":[0.25000,0.75000],\"down\":true,\"pressed\":true},{\"pos\":null"));
}

static void immersive_menu_pointer(void) {
    struct h2_hand h = {.ok=3, .aim_q={0,0,0,1}};
    struct h2_pointer p; bool trigger=false;
    float eye[3]={0,0,0}, q[4]={0,0,0,1};
    float fov[4]={-0.7853981634f,0.7853981634f,0.7853981634f,-0.7853981634f};
    pointer_eye_step(&p,&trigger,true,&h,0.7f,eye,q,fov,2);
    CHECK(p.valid && p.pos[0] > 0.499f && p.pos[0] < 0.501f &&
          p.pos[1] > 0.499f && p.pos[1] < 0.501f && p.pressed);
    h.aim_p[0]=1; h.aim_p[1]=1;
    pointer_eye_step(&p,&trigger,true,&h,0.5f,eye,q,fov,2);
    CHECK(p.valid && p.pos[0] > 0.749f && p.pos[0] < 0.751f &&
          p.pos[1] > 0.249f && p.pos[1] < 0.251f && !p.pressed);
    pointer_eye_step(&p,&trigger,false,&h,1,eye,q,fov,2);
    CHECK(!p.valid && trigger);
    fov[0]=fov[1];
    pointer_eye_step(&p,&trigger,true,&h,0,eye,q,fov,2);
    CHECK(!p.valid && !trigger);
}

// A short fast run disappears when all three poses arrive during one POST.
// A proposed separate motion history retains only the last 100 ms in the
// current epoch, with a hard cap of eight; the normal slot still holds rest.
static void coalesced_swing_and_bounded_history(void) {
    struct pose_slot slot = {0};
    struct h2_immersive run[3] = {0}, out;
    for (int i = 0; i < 3; i++) {
        run[i].id = (uint64_t)i + 1;
        run[i].epoch = 7;
        run[i].time = i * 20 * MS;
        run[i].hands[1].ok = 3;
        run[i].hands[1].grip_p[2] = i == 0 ? 0 : -0.15f;
        run[i].hands[1].v[2] = i < 2 ? -3.0f : 0;
        pose_slot_put(&slot, &run[i]);
    }
    CHECK(pose_slot_take(&slot, &out));
    CHECK(out.id == 3 && out.hands[1].v[2] == 0);
    CHECK(out.motion_count == 2 && out.motion[0].id == 1 && out.motion[1].id == 2);
    CHECK(out.motion[0].hands[1].v[2] < -2.2f && out.motion[1].hands[1].v[2] < -2.2f);
    CHECK(out.motion[0].hands[1].grip_p[2] - out.motion[1].hands[1].grip_p[2] > 0.12f);
    char json[12288];
    CHECK(pose_json(&out, json, sizeof json) > 0);
    CHECK(strstr(json, "\"motion\":[{") != NULL);
    // Recentring invalidates the old coordinate frame.
    run[2].id = 4; run[2].epoch = 8; run[2].time += 20 * MS;
    pose_slot_put(&slot, &run[1]);
    pose_slot_put(&slot, &run[2]);
    CHECK(pose_slot_take(&slot, &out) && out.motion_count == 0);
    // A long gap cannot replay old motion.
    run[1].epoch = 8; run[1].id = 5; run[1].time = 100 * MS;
    run[2].id = 6; run[2].time = 201 * MS;
    pose_slot_put(&slot, &run[1]); pose_slot_put(&slot, &run[2]);
    CHECK(pose_slot_take(&slot, &out) && out.motion_count == 0);
    for (int i = 0; i < 12; i++) {
        run[2].id = 10 + i; run[2].time = (300 + i) * MS;
        pose_slot_put(&slot, &run[2]);
    }
    CHECK(pose_slot_take(&slot, &out) && out.motion_count == H2_MOTION_MAX);
    CHECK(out.motion[0].id == 13 && out.motion[7].id == 20);
    CHECK(pose_json(&out, json, sizeof json) > 0);
    CHECK(pose_json(&out, json, 64) == -1);


}

// A 1.6 x 0.9 m panel two metres away. Aim at the middle of
// the second 40-unit row of pointer_tap_tests::fixture, then flinch.
static void menu_aim(void) {
    struct cursor_settings cfg = {.generation=1, .size_deg=0.8f, .smooth_ms=40, .fast_dps=60,
        .hold_ms=90, .press=0.6f, .release=0.4f, .stick=0.35f, .resume_deg=0.65f};
    float panel[12] = {0,0,-2, 0,0,0,1, 1.6f,0.9f,0.004f,0.025f,1};
    float head[3] = {0};
    struct h2_hand hand = {.ok=3,.aim_q={0,0,0,1},.aim_p={0,0.075f,0}};
    struct h2_pad pad = {.lt=1};
    struct cursor_state state = {0};
    int64_t time = 0;
#define AIM() cursor_step(&state, &cfg, panel, head, &hand, &pad, time += 14 * MS)
    struct cursor_frame f = AIM();
    CHECK(f.point.valid && !f.point.down && fabsf(f.point.pos[1]*480-200) < 0.001f);
    CHECK(f.size_m > 0.027f && f.size_m < 0.029f);
    hand.aim_p[1] += 0.003f;
    f = AIM();
    CHECK(f.b[1] > 0.075f && f.b[1] < 0.0765f);
    // Settle back on the row centre, then move one row during the pull.
    hand.aim_p[1] = 0.075f;
    for (int i = 0; i < 30; i++) f = AIM();
    float lit = f.point.pos[1];
    pad.rt = 0.48f;
    hand.aim_p[1] = 0;
    f = AIM();
    CHECK(f.point.pos[1] == lit && !f.point.down);
    pad.rt = 0.9f;
    f = AIM();
    CHECK(f.point.pressed && f.point.down && f.point.pos[1] == lit);
    CHECK(fabsf(f.b[1] - (0.5f - f.point.pos[1]) * panel[8]) < 1e-6f);
    CHECK(fabsf(f.b[1] - hand.aim_p[1]) > 0.074f);
    struct h2_immersive post = sample(7, 0);
    post.cursor = cfg.generation;
    post.press_id = post.id;
    post.pointers[1] = f.point;
    char json[2048];
    CHECK(pose_json(&post, json, sizeof json) > 0);
    CHECK(strstr(json, "\"pos\":[0.50000,0.41667],\"down\":true,\"pressed\":true"));
    CHECK(strstr(json, "\"cursor\":1,\"press_id\":7"));
    CHECK(fabsf(f.b[1] - (0.5f - 0.41667f) * panel[8]) < 0.000005f);
    f = AIM();
    CHECK(!f.point.pressed && f.point.down);
    pad.rt = 0;
    f = AIM();
    CHECK(!f.point.down && fabsf(f.b[1]) < 1e-6f); // fast sweep, no lag
    pad.rt = 0.45f;
    hand.aim_p[1] = 0.075f;
    f = AIM();
    CHECK(fabsf(f.b[1]) < 1e-6f);
    for (int i = 0; i < 7; i++) f = AIM();
    CHECK(fabsf(f.b[1] - 0.075f) < 1e-6f && !f.point.down);
    hand.aim_p[0] = 0.81f;
    pad.rt = 1;
    f = AIM();
    CHECK(f.laser && !f.point.valid);
    hand.aim_p[0] = 0;
    f = AIM();
    CHECK(f.point.valid && !f.point.down);
    pad.rt = 0;
    hand.aim_p[1] = 0;
    pad.ly = 1;
    f = AIM();
    CHECK(!f.point.valid);
    pad.ly = 0;
    hand.aim_p[1] = 0.002f;
    f = AIM();
    CHECK(!f.point.valid);
    hand.aim_p[1] = 0.08f;
    f = AIM();
    CHECK(f.point.valid);
    hand.ok = 0;
    f = AIM();
    CHECK(!f.laser);
    hand.ok = 3;
    pad.rt = 1;
    f = AIM();
    CHECK(!f.point.pressed);
    panel[11] = 0;
    cfg.generation++;
    f = AIM();
    CHECK(!f.point.pressed);
    pad.lt = 0;
    f = AIM();
    CHECK(!f.point.down);
    pad.lt = 1;
    f = AIM();
    CHECK(f.point.pressed);
    cfg.generation++;
    f = AIM();
    CHECK(!f.point.pressed && !f.point.down);
#undef AIM
}

int main(void) {
    menu_aim();
    coalesced_swing_and_bounded_history();
    immersive_menu_pointer();
    pointers();
    grip_hysteresis();
    touch_bits();
    buttons_and_edges();
    triggers_as_buttons();
    menu_tap_hold_chord();
    edges_survive_the_slot();
    json_shape();
    printf("pad_test: ok\n");
    return 0;
}
