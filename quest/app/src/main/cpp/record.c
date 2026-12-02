// The render record: the SEI NAL the game puts in every access unit of
// the immersive eye stream (crates/extensions/game/src/render_record.rs
// writes it; the layout is documented there). Plain C with no Android
// dependency, so quest/test/record_test.c builds it on the host.
#include "record.h"

#include <string.h>

static const uint8_t UUID[16] = {'h', '2', 'r', 'e', 'c', 'o', 'm', 'p',
                                 '-', 'r', 'e', 'n', 'd', 'e', 'r', 1};

static uint32_t rd_u32(const uint8_t *p) {
    return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 |
           (uint32_t)p[3] << 24;
}

static uint64_t rd_u64(const uint8_t *p) {
    return (uint64_t)rd_u32(p) | (uint64_t)rd_u32(p + 4) << 32;
}

static float rd_f32(const uint8_t *p) {
    uint32_t u = rd_u32(p);
    float f;
    memcpy(&f, &u, 4);
    return f;
}

static const uint8_t *rd_pose(const uint8_t *p, struct record_pose *out) {
    for (int i = 0; i < 3; i++)
        out->pos[i] = rd_f32(p + 4 * i);
    for (int i = 0; i < 4; i++)
        out->quat[i] = rd_f32(p + 12 + 4 * i);
    return p + 28;
}

static bool decode_body(const uint8_t *b, size_t n, struct render_record *out) {
    if (n != RECORD_BODY_LEN || b[0] != 1 || b[1] > 1)
        return false;
    out->mode = b[1];
    out->epoch = rd_u32(b + 4);
    out->frame_id = rd_u64(b + 8);
    out->pose_id = rd_u64(b + 16);
    out->time_ns = (int64_t)rd_u64(b + 24);
    const uint8_t *p = rd_pose(b + 32, &out->head);
    for (int e = 0; e < 2; e++) {
        p = rd_pose(p, &out->eye[e].pose);
        out->eye[e].fov[0] = rd_f32(p); // left
        out->eye[e].fov[1] = rd_f32(p + 4); // right
        out->eye[e].fov[2] = rd_f32(p + 8); // up
        out->eye[e].fov[3] = rd_f32(p + 12); // down
        p += 16;
    }
    for (int e = 0; e < 2; e++) {
        for (int i = 0; i < 4; i++)
            out->rect[e][i] = (uint16_t)(p[2 * i] | p[2 * i + 1] << 8);
        p += 8;
    }
    return true;
}

bool record_parse(const uint8_t *au, size_t len, struct render_record *out) {
    for (size_t i = 0; i + 4 < len; i++) {
        // a NAL header follows a 00 00 01 start code (the long form's
        // leading zero is part of the one before)
        if (au[i] != 0 || au[i + 1] != 0 || au[i + 2] != 1)
            continue;
        size_t h = i + 3;
        if ((au[h] & 0x1f) != 6)
            continue;
        // the NAL ends at the next start code
        size_t end = len;
        for (size_t j = h + 1; j + 2 < len; j++) {
            if (au[j] == 0 && au[j + 1] == 0 && au[j + 2] == 1) {
                end = j > 0 && au[j - 1] == 0 ? j - 1 : j;
                break;
            }
        }
        // remove emulation prevention
        uint8_t rbsp[RECORD_BODY_LEN + 64];
        size_t n = 0;
        int zeros = 0;
        for (size_t j = h + 1; j < end; j++) {
            if (zeros >= 2 && au[j] == 3) {
                zeros = 0;
                continue;
            }
            zeros = au[j] == 0 ? zeros + 1 : 0;
            if (n == sizeof rbsp)
                break; // longer than any record: not ours
            rbsp[n++] = au[j];
        }
        size_t at = 0;
        while (at + 2 <= n) {
            unsigned kind = rbsp[at++];
            size_t size = 0;
            while (at < n && rbsp[at] == 255) {
                size += 255;
                at++;
            }
            if (at >= n)
                break;
            size += rbsp[at++];
            if (at + size > n)
                break;
            if (kind == 5 && size == 16 + RECORD_BODY_LEN &&
                memcmp(rbsp + at, UUID, 16) == 0)
                return decode_body(rbsp + at + 16, RECORD_BODY_LEN, out);
            at += size;
        }
    }
    return false;
}
