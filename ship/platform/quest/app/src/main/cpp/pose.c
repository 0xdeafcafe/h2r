// pose.h's host-testable half: the JSON, the newest-sample slot and the
// pad's button logic.
#include "pose.h"
#include "xrmath.h"

#include <stdio.h>
#include <math.h>
#include <string.h>

static int hand_json(const struct h2_hand *h, char *out, size_t cap) {
    return snprintf(out, cap,
        "{\"grip\":{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f]},"
        "\"aim\":{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f]},"
        "\"v\":[%.4f,%.4f,%.4f],\"w\":[%.4f,%.4f,%.4f],\"ok\":%d}",
        h->grip_q[0], h->grip_q[1], h->grip_q[2], h->grip_q[3],
        h->grip_p[0], h->grip_p[1], h->grip_p[2],
        h->aim_q[0], h->aim_q[1], h->aim_q[2], h->aim_q[3],
        h->aim_p[0], h->aim_p[1], h->aim_p[2],
        h->v[0], h->v[1], h->v[2], h->w[0], h->w[1], h->w[2], h->ok);
}

int pose_json(const struct h2_immersive *i, char *out, size_t cap) {
    char l[400], r[400];
    if (hand_json(&i->hands[0], l, sizeof l) >= (int)sizeof l ||
        hand_json(&i->hands[1], r, sizeof r) >= (int)sizeof r)
        return -1;
    const struct h2_pad *p = &i->pad;
    char ptr[2][128];
    for (int h = 0; h < 2; h++) {
        const struct h2_pointer *v = &i->pointers[h];
        char pos[64];
        if (v->valid) snprintf(pos, sizeof pos, "[%.5f,%.5f]", v->pos[0], v->pos[1]);
        else snprintf(pos, sizeof pos, "null");
        snprintf(ptr[h], sizeof ptr[h], "{\"pos\":%s,\"down\":%s,\"pressed\":%s}",
                 pos, v->down ? "true" : "false", v->pressed ? "true" : "false");
    }
    int n = snprintf(out, cap,
        "{\"mode\":\"immersive\","
        "\"head\":{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f]},"
        "\"eyes\":["
        "{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f],\"fov\":[%.5f,%.5f,%.5f,%.5f]},"
        "{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f],\"fov\":[%.5f,%.5f,%.5f,%.5f]}],"
        "\"extent\":[%u,%u],"
        "\"time\":%lld,\"id\":%llu,\"epoch\":%u,"
        "\"origin\":{\"yaw\":%.6f,\"p\":[%.5f,%.5f,%.5f]},"
        "\"hands\":[%s,%s],\"pointers\":[%s,%s],\"cursor\":%u,\"press_id\":%llu,"
        "\"pad\":{\"b\":%u,\"edge\":%u,\"lx\":%.4f,\"ly\":%.4f,\"rx\":%.4f,\"ry\":%.4f,"
        "\"lt\":%.4f,\"rt\":%.4f,\"lg\":%.4f,\"rg\":%.4f,\"touch\":%u}}",
        i->head_q[0], i->head_q[1], i->head_q[2], i->head_q[3],
        i->head_p[0], i->head_p[1], i->head_p[2],
        i->eye_q[0][0], i->eye_q[0][1], i->eye_q[0][2], i->eye_q[0][3],
        i->eye_p[0][0], i->eye_p[0][1], i->eye_p[0][2],
        i->eye_fov[0][0], i->eye_fov[0][1], i->eye_fov[0][2], i->eye_fov[0][3],
        i->eye_q[1][0], i->eye_q[1][1], i->eye_q[1][2], i->eye_q[1][3],
        i->eye_p[1][0], i->eye_p[1][1], i->eye_p[1][2],
        i->eye_fov[1][0], i->eye_fov[1][1], i->eye_fov[1][2], i->eye_fov[1][3],
        i->extent[0], i->extent[1],
        (long long)i->time, (unsigned long long)i->id, i->epoch,
        i->origin_yaw, i->origin_p[0], i->origin_p[1], i->origin_p[2],
        l, r, ptr[0], ptr[1], i->cursor, (unsigned long long)i->press_id,
        p->b, p->edge, p->lx, p->ly, p->rx, p->ry, p->lt, p->rt, p->lg, p->rg, p->touch);
    if (n <= 0 || (size_t)n >= cap) return -1;
    if (i->motion_count > H2_MOTION_MAX) return -1;
    if (i->motion_count) {
        n--; // replace the root brace
        int k = snprintf(out + n, cap - (size_t)n, ",\"motion\":[");
        if (k < 0 || (size_t)k >= cap - (size_t)n) return -1;
        n += k;
        for (unsigned j = 0; j < i->motion_count; j++) {
            const struct h2_motion *m = &i->motion[j];
            char a[400], b[400];
            int al = hand_json(&m->hands[0], a, sizeof a);
            int bl = hand_json(&m->hands[1], b, sizeof b);
            if (al < 0 || bl < 0 || al >= (int)sizeof a || bl >= (int)sizeof b) return -1;
            k = snprintf(out + n, cap - (size_t)n,
                "%s{\"id\":%llu,\"time\":%lld,\"hands\":[%s,%s],\"left_grip\":%s}",
                j ? "," : "", (unsigned long long)m->id, (long long)m->time,
                a, b, m->left_grip ? "true" : "false");
            if (k < 0 || (size_t)k >= cap - (size_t)n) return -1;
            n += k;
        }
        k = snprintf(out + n, cap - (size_t)n, "]}");
        if (k < 0 || (size_t)k >= cap - (size_t)n) return -1;
        n += k;
    }
    return n;
}

// A coalesced edge must take its original target, even after release.
static void carry_press(struct h2_immersive *to, int h, struct h2_pointer from, uint64_t id) {
    struct h2_pointer *p = &to->pointers[h];
    if (p->valid && !p->pressed && from.pressed) {
        memcpy(p->pos, from.pos, sizeof p->pos);
        p->pressed = true;
        to->press_id = id;
    }
}

void pose_slot_put(struct pose_slot *slot, const struct h2_immersive *s) {
    uint32_t edge = slot->carry;
    if (slot->pending)
        edge |= slot->s.pad.edge;
    if (s->cursor != slot->s.cursor || s->epoch != slot->s.epoch)
        pose_slot_clear_pointers(slot);
    for (int h = 0; h < 2; h++) {
        if (!s->pointers[h].valid) slot->pointer_generation[h]++;
        if (slot->pending && slot->s.pointers[h].pressed) {
            slot->pointer_carry[h] = slot->s.pointers[h];
            slot->carry_id = slot->s.press_id;
        }
    }
    struct h2_motion history[H2_MOTION_MAX];
    unsigned count = 0;
    if (slot->pending && slot->s.epoch == s->epoch && slot->s.id < s->id &&
        slot->s.time <= s->time && s->time - slot->s.time <= H2_MOTION_WINDOW_NS) {
        for (unsigned j = slot->s.motion_count >= H2_MOTION_MAX ? 1 : 0; j < slot->s.motion_count && count < H2_MOTION_MAX - 1; j++) {
            struct h2_motion m = slot->s.motion[j];
            if (m.id < slot->s.id && m.time <= slot->s.time &&
                s->time - m.time <= H2_MOTION_WINDOW_NS) history[count++] = m;
        }
        history[count++] = (struct h2_motion){.id = slot->s.id, .time = slot->s.time,
            .hands = {slot->s.hands[0], slot->s.hands[1]},
            .left_grip = (slot->s.pad.b & PAD_LEFT_GRIP) != 0};
    }
    slot->s = *s;
    slot->s.motion_count = count;
    memcpy(slot->s.motion, history, count * sizeof history[0]);
    memcpy(slot->s.pointer_generation, slot->pointer_generation, sizeof slot->pointer_generation);
    for (int h = 0; h < 2; h++) {
        carry_press(&slot->s, h, slot->pointer_carry[h], slot->carry_id);
        slot->pointer_carry[h].pressed = false;
    }
    slot->s.pad.edge |= edge;
    slot->carry = 0;
    slot->pending = true;
}

bool pose_slot_take(struct pose_slot *slot, struct h2_immersive *out) {
    if (!slot->pending)
        return false;
    *out = slot->s;
    slot->pending = false;
    return true;
}

void pose_slot_failed(struct pose_slot *slot, const struct h2_immersive *lost) {
    for (int h = 0; h < 2; h++) {
        if (lost->pointer_generation[h] != slot->pointer_generation[h]) continue;
        if (slot->pending) {
            carry_press(&slot->s, h, lost->pointers[h], lost->press_id);
        } else if (lost->pointers[h].pressed) {
            slot->pointer_carry[h] = lost->pointers[h];
            slot->carry_id = lost->press_id;
        }
    }
    if (slot->pending)
        slot->s.pad.edge |= lost->pad.edge;
    else
        slot->carry |= lost->pad.edge;
}

bool pad_hysteresis(bool down, float v) {
    return down ? v > PAD_GRIP_RELEASE : v >= PAD_GRIP_PRESS;
}

bool pad_step(struct pad_state *st, const struct pad_in *in, int64_t now,
              struct h2_pad *out) {
    memset(out, 0, sizeof *out);
    st->lgrip = pad_hysteresis(st->lgrip, in->lg);
    st->rgrip = pad_hysteresis(st->rgrip, in->rg);
    st->ltrig = pad_hysteresis(st->ltrig, in->lt);
    st->rtrig = pad_hysteresis(st->rtrig, in->rt);

    uint32_t b = 0, pulse = 0;
    if (in->a) b |= PAD_A;
    if (in->b) b |= PAD_B;
    if (in->x) b |= PAD_X;
    if (in->y) b |= PAD_Y;
    if (in->lclick) b |= PAD_LCLICK;
    if (in->rclick) b |= PAD_RCLICK;
    if (st->rgrip) b |= PAD_RIGHT_GRIP;
    if (st->ltrig) b |= PAD_LTRIGGER;
    if (st->rtrig) b |= PAD_RTRIGGER;
    if (!st->lgrip)
        st->left_grip_spent = false;
    if (st->lgrip) b |= PAD_LEFT_GRIP;

    bool recentre = false;
    if (in->menu && !st->menu) { // pressed
        st->menu = true;
        st->menu_since = now;
        st->recentred = false;
        st->chord = st->lgrip; // left grip held first: Back, not Start
        if (st->chord)
            st->left_grip_spent = true;
    }
    if (st->menu) {
        if (in->menu) {
            if (st->chord) {
                b |= PAD_BACK;
            } else if (!st->recentred && now - st->menu_since >= PAD_RECENTRE_HOLD_NS) {
                st->recentred = true;
                recentre = true;
            }
        } else { // released
            if (!st->chord && !st->recentred) {
                b |= PAD_START; // a tap: one sample of Start
                pulse |= PAD_START;
            }
            st->menu = false;
            st->chord = false;
        }
    }

    if (st->left_grip_spent)
        b &= ~PAD_LEFT_GRIP;
    out->b = b;
    out->edge = ((b & ~st->prev) | pulse);
    st->prev = b & ~PAD_START;
    out->lx = in->lx; out->ly = in->ly; out->rx = in->rx; out->ry = in->ry;
    out->lt = in->lt; out->rt = in->rt; out->lg = in->lg; out->rg = in->rg;
    if (st->left_grip_spent)
        out->lg = 0; // the chord's grip is not also the left trigger
    out->touch = (in->ltt ? PAD_TOUCH_LTRIGGER : 0) | (in->lth ? PAD_TOUCH_LTHUMB : 0) |
                 (in->rtt ? PAD_TOUCH_RTRIGGER : 0) | (in->rth ? PAD_TOUCH_RTHUMB : 0);
    return recentre;
}

static float displacement_deg(const float a[2], const float b[2],
                              const float panel[12], float distance) {
    float metres = hypotf((a[0] - b[0]) * panel[7], (a[1] - b[1]) * panel[8]);
    return atan2f(metres, distance) * 57.2957795f;
}

struct cursor_frame cursor_step(struct cursor_state *s, const struct cursor_settings *cfg,
                                const float panel[12], const float head[3],
                                const struct h2_hand *hand, const struct h2_pad *pad, int64_t time) {
    struct cursor_frame frame = {0};
    float trigger = panel[11] == 0 ? pad->lt : pad->rt;
    if (!cfg->generation || hand->ok != 3 || !(trigger >= 0 && trigger <= 1)) {
        *s = (struct cursor_state){0};
        return frame;
    }
    float raw[2], hit[3];
    bool inside;
    xm_panel_ray(hand->aim_p, hand->aim_q, panel, panel + 3, panel[7], panel[8],
                 frame.a, frame.b, hit, &inside, raw);
    frame.laser = true;
    if (!inside) {
        // Never smooth across a miss or carry a pull in over an edge.
        *s = (struct cursor_state){0};
        return frame;
    }
    float distance = hypotf(hypotf(hit[0] - head[0], hit[1] - head[1]), hit[2] - head[2]);
    bool fresh = s->generation != cfg->generation || time <= s->time ||
                 time - s->time > H2_MOTION_WINDOW_NS;
    if (fresh) {
        *s = (struct cursor_state){.generation = cfg->generation};
        memcpy(s->uv, raw, sizeof raw);
    }
    float dt = fresh ? 0 : (float)(time - s->time) * 1e-9f;
    s->time = time;

    // Leave the stick in charge until a deliberate movement from rest.
    if (hypotf(pad->lx, pad->ly) >= cfg->stick) {
        s->scrolling = true;
        memcpy(s->rest, raw, sizeof raw);
    } else if (s->scrolling &&
               displacement_deg(raw, s->rest, panel, distance) >= cfg->resume_deg) {
        s->scrolling = false;
    }
    if (s->scrolling) {
        memcpy(s->uv, raw, sizeof raw);
        s->armed = s->down = false;
        s->hold_until = 0;
        return (struct cursor_frame){0};
    }

    // Stop at the last displayed point as the trigger crosses release.
    // A half pull times out. A full pull holds through to release.
    if (trigger <= cfg->release) {
        s->armed = true;
        s->down = false;
        s->hold_until = 0;
    } else if (s->armed) {
        if (!s->hold_until) s->hold_until = time + (int64_t)(cfg->hold_ms * 1e6f);
        if (!s->down && trigger >= cfg->press) {
            s->down = true;
            frame.point.pressed = true;
        }
    }
    if (dt > 0 && !s->down && time >= s->hold_until) {
        // Exponential at rest, smoothly opening to exact tracking on a
        // sweep. Measure in panel metres so aspect cannot bias one axis.
        float speed = displacement_deg(raw, s->uv, panel, distance) / dt;
        float gain = fminf(1, speed / cfg->fast_dps);
        float slow = cfg->smooth_ms > 0 ? -expm1f(-1000 * dt / cfg->smooth_ms) : 1;
        float alpha = slow + (1 - slow) * gain * gain;
        for (int i = 0; i < 2; i++) s->uv[i] += alpha * (raw[i] - s->uv[i]);
    }
    frame.point.valid = true;
    frame.point.down = s->down;
    memcpy(frame.point.pos, s->uv, sizeof s->uv);
    mat4 basis;
    xm_pose_model(panel, panel + 3, basis);
    for (int i = 0; i < 3; i++)
        frame.b[i] = panel[i] + (s->uv[0] - 0.5f) * panel[7] * basis[i]
                              + (0.5f - s->uv[1]) * panel[8] * basis[4 + i];
    distance = hypotf(hypotf(frame.b[0] - head[0], frame.b[1] - head[1]), frame.b[2] - head[2]);
    frame.size_m = 2 * distance * tanf(cfg->size_deg * 0.00872664626f);
    return frame;
}

void pointer_step(struct h2_pointer *out, bool *trigger, bool active,
                  const struct h2_hand *hand, float value,
                  const float screen_pos[3], const float screen_quat[4],
                  float width, float height) {
    memset(out, 0, sizeof *out);
    bool old = *trigger;
    *trigger = pad_hysteresis(old, value);
    if (!active || hand->ok != 3 || !(width > 0) || !(height > 0)) return;

    // The same space and basis as the screen draw. OpenXR aim is the
    // negative Z column of the controller's pose.
    mat4 aim, screen;
    xm_pose_model(hand->aim_p, hand->aim_q, aim);
    xm_pose_model(screen_pos, screen_quat, screen);
    float denom = 0, numer = 0;
    for (int i = 0; i < 3; i++) {
        denom -= aim[8 + i] * screen[8 + i];
        numer += (screen_pos[i] - hand->aim_p[i]) * screen[8 + i];
    }
    if (!isfinite(denom) || denom >= -1e-6f) return;

    float t = numer / denom;
    if (!isfinite(t) || t <= 0) return;

    float x = 0, y = 0;
    for (int i = 0; i < 3; i++) {
        float delta = hand->aim_p[i] - t * aim[8 + i] - screen_pos[i];
        x += delta * screen[i];
        y += delta * screen[4 + i];
    }
    float u = 0.5f + x / width, v = 0.5f - y / height;
    if (!isfinite(u) || !isfinite(v) || u < 0 || u > 1 || v < 0 || v > 1) return;
    *out = (struct h2_pointer){
        .pos = {u, v}, .valid = true, .down = *trigger, .pressed = *trigger && !old,
    };
}

void pose_slot_clear_pointers(struct pose_slot *slot) {
    for (int h = 0; h < 2; h++) slot->pointer_generation[h]++;
    memset(slot->pointer_carry, 0, sizeof slot->pointer_carry);
    memset(slot->s.pointers, 0, sizeof slot->s.pointers);
}

void pointer_eye_step(struct h2_pointer *out, bool *trigger, bool active,
                      const struct h2_hand *hand, float value,
                      const float eye_pos[3], const float eye_quat[4],
                      const float fov[4], float depth) {
    float l=tanf(fov[0]), r=tanf(fov[1]), u=tanf(fov[2]), d=tanf(fov[3]);
    mat4 eye;
    xm_pose_model(eye_pos, eye_quat, eye);
    float centre[3];
    // The record eye is the source camera for the displayed, unwarped
    // image. At depth, its asymmetric FOV spans the full eye texture.
    for (int i=0; i<3; i++)
        centre[i]=eye_pos[i]+depth*((l+r)*0.5f*eye[i]+
                                   (u+d)*0.5f*eye[4+i]-eye[8+i]);
    bool valid = isfinite(l) && isfinite(r) && isfinite(u) && isfinite(d) &&
                 isfinite(depth) && depth > 0 && l < r && d < u;
    pointer_step(out, trigger, active && valid, hand, value, centre, eye_quat,
                 depth*(r-l), depth*(u-d));
}
