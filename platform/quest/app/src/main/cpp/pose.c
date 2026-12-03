// pose.h's host-testable half: the JSON, the newest-sample slot and the
// pad's button logic.
#include "pose.h"

#include <stdio.h>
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
    int n = snprintf(out, cap,
        "{\"mode\":\"immersive\","
        "\"head\":{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f]},"
        "\"eyes\":["
        "{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f],\"fov\":[%.5f,%.5f,%.5f,%.5f]},"
        "{\"q\":[%.6f,%.6f,%.6f,%.6f],\"p\":[%.5f,%.5f,%.5f],\"fov\":[%.5f,%.5f,%.5f,%.5f]}],"
        "\"extent\":[%u,%u],"
        "\"time\":%lld,\"id\":%llu,\"epoch\":%u,"
        "\"origin\":{\"yaw\":%.6f,\"p\":[%.5f,%.5f,%.5f]},"
        "\"hands\":[%s,%s],"
        "\"pad\":{\"b\":%u,\"edge\":%u,\"lx\":%.4f,\"ly\":%.4f,\"rx\":%.4f,\"ry\":%.4f,"
        "\"lt\":%.4f,\"rt\":%.4f,\"lg\":%.4f,\"rg\":%.4f}}",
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
        l, r,
        p->b, p->edge, p->lx, p->ly, p->rx, p->ry, p->lt, p->rt, p->lg, p->rg);
    return n > 0 && (size_t)n < cap ? n : -1;
}

int pose_json_ack(const struct h2_immersive *s, const struct eyes_ack *ack,
                  char *out, size_t cap) {
    if (!s) {
        if (!ack || !ack->valid)
            return -1;
        int n = snprintf(out, cap, "{\"eyes_ack\":{\"ticket\":%llu,\"seq\":%llu}}",
                         (unsigned long long)ack->ticket, (unsigned long long)ack->seq);
        return n > 0 && (size_t)n < cap ? n : -1;
    }
    int n = pose_json(s, out, cap);
    if (n < 0 || !ack || !ack->valid)
        return n;
    // Replace the root object's final brace; pose_json always writes it.
    int extra = snprintf(out + n - 1, cap - (size_t)n + 1,
                         ",\"eyes_ack\":{\"ticket\":%llu,\"seq\":%llu}}",
                         (unsigned long long)ack->ticket, (unsigned long long)ack->seq);
    return extra < 0 || (size_t)extra >= cap - (size_t)n + 1 ? -1 : n - 1 + extra;
}

void pose_slot_put(struct pose_slot *slot, const struct h2_immersive *s) {
    uint32_t edge = slot->carry;
    if (slot->pending)
        edge |= slot->s.pad.edge;
    slot->s = *s;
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

    uint32_t b = 0, pulse = 0;
    if (in->a) b |= PAD_A;
    if (in->b) b |= PAD_B;
    if (in->x) b |= PAD_X;
    if (in->y) b |= PAD_Y;
    if (in->lclick) b |= PAD_LCLICK;
    if (in->rclick) b |= PAD_RCLICK;
    if (st->rgrip) b |= PAD_BLACK;
    if (!st->lgrip)
        st->white_spent = false;
    if (st->lgrip) b |= PAD_WHITE;

    bool recentre = false;
    if (in->menu && !st->menu) { // pressed
        st->menu = true;
        st->menu_since = now;
        st->recentred = false;
        st->chord = st->lgrip; // left grip held first: Back, not Start
        if (st->chord)
            st->white_spent = true;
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

    if (st->white_spent)
        b &= ~PAD_WHITE;
    out->b = b;
    out->edge = ((b & ~st->prev) | pulse);
    st->prev = b & ~PAD_START;
    out->lx = in->lx; out->ly = in->ly; out->rx = in->rx; out->ry = in->ry;
    out->lt = in->lt; out->rt = in->rt; out->lg = in->lg; out->rg = in->rg;
    return recentre;
}
