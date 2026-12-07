// The render record: the SEI NAL the game puts in every access unit of
// the immersive eye stream (crates/extensions/game-vr/src/render_record.rs
// writes it; the layout is documented there), and the HUD layer's SEI
// beside it (record.h, "the HUD layer"). Plain C with no Android
// dependency, so ship/platform/quest/test/record_test.c builds it on the host.
#include "record.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

// The record's UUID ends in its version byte, 5; the body's own first byte
// says the same. Another version is not read.
static const uint8_t UUID[16] = {'h', '2', 'r', 'e', 'c', 'o', 'm', 'p',
                                 '-', 'r', 'e', 'n', 'd', 'e', 'r', 5};
static const uint8_t HUD_UUID[16] = {'h', '2', 'r', 'e', 'c', 'o', 'm', 'p',
                                     '-', 'h', 'u', 'd', 0, 0, 0, 1};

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
    if (n != RECORD_BODY_LEN || b[0] != 5 || b[1] > 1)
        return false;
    out->mode = b[1];
    out->flags = (uint16_t)(b[2] | b[3] << 8);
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
    out->fov_scale[0] = rd_f32(p);
    out->fov_scale[1] = rd_f32(p + 4);
    out->fov_centre = rd_f32(p + 8);
    out->fov_edge_ratio = rd_f32(p + 12);
    out->hud_fov_deg = rd_f32(p + 16);
    out->hud_distance_m = rd_f32(p + 20);
    p += 24;
    for (int e = 0; e < 2; e++) {
        for (int i = 0; i < 4; i++)
            out->inset_rect[e][i] = (uint16_t)(p[2 * i] | p[2 * i + 1] << 8);
        p += 8;
    }
    for (int e = 0; e < 2; e++) {
        for (int i = 0; i < 4; i++)
            out->inset_fov[e][i] = rd_f32(p + 4 * i);
        p += 16;
    }
    out->inset_feather = rd_f32(p);
    return true;
}

// ---- inset foveation (crates/platform/gfx/src/foveation.rs, Warp) ----

void record_eye_inset(const struct render_record *r, int e, unsigned pic_w, unsigned pic_h,
                      struct eye_inset *out) {
    memset(out, 0, sizeof *out);
    const uint16_t *q = r->inset_rect[e];
    if (q[2] == 0 || q[3] == 0 || pic_w == 0 || pic_h == 0)
        return;
    // Both views are planar through one pose: the inset's window is a
    // sub-rectangle of the eye's, linear in the tangents.
    float l = tanf(r->eye[e].fov[0]), rt = tanf(r->eye[e].fov[1]);
    float u = tanf(r->eye[e].fov[2]), d = tanf(r->eye[e].fov[3]);
    if (!(rt > l && u > d))
        return;
    const float *w = r->inset_fov[e];
    out->win[0] = (tanf(w[0]) - l) / (rt - l);
    out->win[1] = (tanf(w[1]) - l) / (rt - l);
    out->win[2] = (u - tanf(w[2])) / (u - d);
    out->win[3] = (u - tanf(w[3])) / (u - d);
    if (!(out->win[1] > out->win[0] && out->win[3] > out->win[2]) || !isfinite(out->win[0]) ||
        !isfinite(out->win[3]))
        return;
    out->rect[0] = (float)q[0] / (float)pic_w;
    out->rect[1] = (float)(q[0] + q[2]) / (float)pic_w;
    out->rect[2] = (float)q[1] / (float)pic_h;
    out->rect[3] = (float)(q[1] + q[3]) / (float)pic_h;
    out->feather = isfinite(r->inset_feather) && r->inset_feather > 0.0f ? r->inset_feather : 0.0f;
    out->on = true;
}

float record_inset_weight(const struct eye_inset *in, float u, float v) {
    if (!in->on)
        return 0.0f;
    float s = (u - in->win[0]) / (in->win[1] - in->win[0]);
    float t = (v - in->win[2]) / (in->win[3] - in->win[2]);
    // the distance in from the nearest edge, in half-widths (1 at the centre)
    float d = 2.0f * fminf(fminf(s, 1.0f - s), fminf(t, 1.0f - t));
    if (d < 0.0f)
        return 0.0f;
    if (in->feather <= 0.0f)
        return 1.0f;
    float k = fminf(d / in->feather, 1.0f);
    return k * k * (3.0f - 2.0f * k);
}

/// One SEI NAL of `uuid` in the unit: its payload after the UUID,
/// un-emulated into `buf` (`cap` bytes), and the NAL's span in `au`
/// (from the long start code's leading zero to the next start code).
struct sei_hit {
    size_t payload, payload_len; // in buf
    size_t nal_start, nal_end;   // in au
};

static bool sei_find(const uint8_t *au, size_t len, const uint8_t *uuid, size_t body_len,
                     uint8_t *buf, size_t cap, struct sei_hit *hit) {
    for (size_t i = 0; i + 4 < len; i++) {
        // a NAL header follows a 00 00 01 start code (the long form's
        // leading zero is part of the one before)
        if (au[i] != 0 || au[i + 1] != 0 || au[i + 2] != 1)
            continue;
        size_t h = i + 3;
        // an HEVC prefix SEI (type 39): a two-byte NAL header
        if (((au[h] >> 1) & 0x3f) != 39)
            continue;
        // the NAL ends at the next start code
        size_t end = len;
        for (size_t j = h + 2; j + 2 < len; j++) {
            if (au[j] == 0 && au[j + 1] == 0 && au[j + 2] == 1) {
                end = j > 0 && au[j - 1] == 0 ? j - 1 : j;
                break;
            }
        }
        // remove emulation prevention
        size_t n = 0;
        int zeros = 0;
        for (size_t j = h + 2; j < end; j++) {
            if (zeros >= 2 && au[j] == 3) {
                zeros = 0;
                continue;
            }
            zeros = au[j] == 0 ? zeros + 1 : 0;
            if (n == cap)
                break; // longer than any of ours: not ours
            buf[n++] = au[j];
        }
        size_t at = 0;
        while (at + 2 <= n) {
            unsigned kind = buf[at++];
            size_t size = 0;
            while (at < n && buf[at] == 255) {
                size += 255;
                at++;
            }
            if (at >= n)
                break;
            size += buf[at++];
            if (at + size > n)
                break;
            if (kind == 5 && size >= 16 && (body_len == 0 || size == 16 + body_len) &&
                memcmp(buf + at, uuid, 16) == 0) {
                hit->payload = at + 16;
                hit->payload_len = size - 16;
                hit->nal_start = i > 0 && au[i - 1] == 0 ? i - 1 : i;
                hit->nal_end = end;
                return true;
            }
            at += size;
        }
    }
    return false;
}

bool record_decode(const uint8_t *body, size_t len, struct render_record *out) {
    return decode_body(body, len, out);
}

bool record_parse(const uint8_t *au, size_t len, struct render_record *out) {
    uint8_t rbsp[RECORD_BODY_LEN + 64];
    struct sei_hit hit;
    if (sei_find(au, len, UUID, RECORD_BODY_LEN, rbsp, sizeof rbsp, &hit))
        return decode_body(rbsp + hit.payload, RECORD_BODY_LEN, out);
    return false;
}

// ---- foveation (crates/platform/gfx/src/foveation.rs, Axis) ----

void record_fov_axis(float scale, float centre, float edge_ratio, struct fov_axis *out) {
    static const struct fov_axis identity = {1.0f, 1.0f, 1.0f, 0.0f};
    *out = identity;
    if (!isfinite(scale) || !isfinite(centre) || !isfinite(edge_ratio) || scale <= 1.0f)
        return;
    if (centre <= 0.0f || centre >= 1.0f || scale * centre >= 1.0f || edge_ratio <= 1.0f)
        return;
    float edge = scale / edge_ratio;
    // F(1) = 1 fixes the ramp's width
    float ramp = 2.0f * (1.0f - scale * centre - (1.0f - centre) * edge) / (scale - edge);
    if (!(ramp >= 0.0f && ramp <= 1.0f - centre))
        return;
    out->scale = scale;
    out->centre = centre;
    out->edge = edge;
    out->ramp = ramp;
}

float record_fov_forward(const struct fov_axis *a, float x) {
    float ax = fabsf(x), y;
    if (ax <= a->centre) {
        y = a->scale * ax;
    } else if (ax <= a->centre + a->ramp) {
        float d = ax - a->centre;
        float k = (a->scale - a->edge) / a->ramp;
        y = a->scale * a->centre + a->scale * d - 0.5f * k * d * d;
    } else {
        y = a->scale * a->centre + a->ramp * (a->scale + a->edge) * 0.5f +
            a->edge * (ax - a->centre - a->ramp);
    }
    return copysignf(y, x);
}

uint8_t *record_hud_payload(const uint8_t *au, size_t len, size_t *out_len) {
    uint8_t *buf = malloc(len + 1);
    struct sei_hit hit;
    if (!buf)
        return NULL;
    if (!sei_find(au, len, HUD_UUID, 0, buf, len, &hit)) {
        free(buf);
        return NULL;
    }
    memmove(buf, buf + hit.payload, hit.payload_len);
    *out_len = hit.payload_len;
    return buf;
}

size_t record_strip_hud(uint8_t *au, size_t len) {
    uint8_t *buf = malloc(len + 1);
    struct sei_hit hit;
    if (!buf)
        return len;
    if (sei_find(au, len, HUD_UUID, 0, buf, len, &hit)) {
        memmove(au + hit.nal_start, au + hit.nal_end, len - hit.nal_end);
        len -= hit.nal_end - hit.nal_start;
    }
    free(buf);
    return len;
}

// ---- QOI (https://qoiformat.org/qoi-specification.pdf) ----

static uint32_t rd_be32(const uint8_t *p) {
    return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}

bool qoi_decode(const uint8_t *q, size_t n, uint8_t *rgba, unsigned max_w, unsigned max_h,
                unsigned *w, unsigned *h) {
    if (n < 14 + 8 || memcmp(q, "qoif", 4) != 0)
        return false;
    unsigned qw = rd_be32(q + 4), qh = rd_be32(q + 8);
    if (qw == 0 || qh == 0 || qw > max_w || qh > max_h || q[12] < 3 || q[12] > 4)
        return false;
    uint8_t index[64][4] = {{0}};
    uint8_t px[4] = {0, 0, 0, 255};
    size_t p = 14, total = (size_t)qw * qh, end = n - 8;
    unsigned run = 0;
    for (size_t i = 0; i < total; i++) {
        if (run > 0) {
            run--;
        } else if (p < end) {
            uint8_t b = q[p++];
            if (b == 0xfe) { // RGB
                if (p + 3 > end)
                    return false;
                px[0] = q[p], px[1] = q[p + 1], px[2] = q[p + 2];
                p += 3;
            } else if (b == 0xff) { // RGBA
                if (p + 4 > end)
                    return false;
                memcpy(px, q + p, 4);
                p += 4;
            } else if ((b & 0xc0) == 0x00) { // INDEX
                memcpy(px, index[b], 4);
            } else if ((b & 0xc0) == 0x40) { // DIFF
                px[0] += ((b >> 4) & 3) - 2;
                px[1] += ((b >> 2) & 3) - 2;
                px[2] += (b & 3) - 2;
            } else if ((b & 0xc0) == 0x80) { // LUMA
                if (p >= end)
                    return false;
                uint8_t b2 = q[p++];
                int dg = (b & 0x3f) - 32;
                px[0] += dg - 8 + ((b2 >> 4) & 0xf);
                px[1] += dg;
                px[2] += dg - 8 + (b2 & 0xf);
            } else { // RUN
                run = b & 0x3f;
            }
            int hsh = (px[0] * 3 + px[1] * 5 + px[2] * 7 + px[3] * 11) % 64;
            memcpy(index[hsh], px, 4);
        } else {
            return false;
        }
        memcpy(rgba + 4 * i, px, 4);
    }
    *w = qw;
    *h = qh;
    return true;
}

// ---- the HUD canvas ----

// sRGB <-> linear, as tables: tiles arrive as the Mac's HUD target holds
// them, colour premultiplied by alpha in sRGB-encoded bytes (blended as the
// flat HUD blends). The swapchain is SRGB8_ALPHA8, which decodes RGB to
// linear and blends premultiplied, so a partly covered pixel is
// premultiplied again in linear (hud_layer_pixel).
static float g_lin[256];
static uint8_t g_enc[4096];
static bool g_tables;

static void make_tables(void) {
    for (int i = 0; i < 256; i++) {
        float c = (float)i / 255.0f;
        g_lin[i] = c <= 0.04045f ? c / 12.92f : powf((c + 0.055f) / 1.055f, 2.4f);
    }
    for (int i = 0; i < 4096; i++) {
        float l = (float)i / 4095.0f;
        float c = l <= 0.0031308f ? l * 12.92f : 1.055f * powf(l, 1.0f / 2.4f) - 0.055f;
        g_enc[i] = (uint8_t)(c * 255.0f + 0.5f);
    }
    g_tables = true;
}

void hud_layer_pixel(uint8_t *px) {
    if (!g_tables)
        make_tables();
    unsigned a = px[3];
    if (a == 255 || a == 0)
        return; // opaque is exact; alpha 0 keeps its colour (light added)
    for (int c = 0; c < 3; c++) {
        unsigned p = px[c];
        if (p > a)
            continue; // more colour than alpha: added light, kept as drawn
        // p = straight * a / 255 in sRGB bytes; premultiply in linear
        unsigned straight = (p * 255 + a / 2) / a;
        float l = g_lin[straight > 255 ? 255 : straight] * (float)a / 255.0f;
        px[c] = g_enc[(int)(l * 4095.0f + 0.5f)];
    }
}

void hud_clear(struct hud_canvas *c) {
    memset(c->px, 0, sizeof c->px);
    c->dirty = false;
}

static void mark(struct hud_canvas *c, unsigned x0, unsigned y0, unsigned x1, unsigned y1) {
    if (!c->dirty) {
        c->x0 = x0, c->y0 = y0, c->x1 = x1, c->y1 = y1;
        c->dirty = true;
        return;
    }
    if (x0 < c->x0) c->x0 = x0;
    if (y0 < c->y0) c->y0 = y0;
    if (x1 > c->x1) c->x1 = x1;
    if (y1 > c->y1) c->y1 = y1;
}

bool hud_apply(struct hud_canvas *c, const uint8_t *p, size_t n) {
    if (!g_tables)
        make_tables();
    if (n < 4)
        return false;
    unsigned flags = p[0], count = (unsigned)(p[2] | p[3] << 8);
    size_t at = 4;
    if (flags & 1) { // a full HUD: what is not in it is empty
        memset(c->px, 0, sizeof c->px);
        mark(c, 0, 0, HUD_W, HUD_H);
    }
    static uint8_t tile[HUD_TILE_MAX * HUD_TILE_MAX * 4];
    for (unsigned t = 0; t < count; t++) {
        if (at + 8 > n)
            return false;
        unsigned x = (unsigned)(p[at] | p[at + 1] << 8), y = (unsigned)(p[at + 2] | p[at + 3] << 8);
        size_t len = (size_t)rd_u32(p + at + 4);
        at += 8;
        if (len > n - at)
            return false;
        unsigned w, h;
        if (!qoi_decode(p + at, len, tile, HUD_TILE_MAX, HUD_TILE_MAX, &w, &h) || x + w > HUD_W ||
            y + h > HUD_H)
            return false;
        at += len;
        for (unsigned r = 0; r < h; r++) {
            uint8_t *dst = c->px + ((size_t)(y + r) * HUD_W + x) * 4;
            memcpy(dst, tile + (size_t)r * w * 4, (size_t)w * 4);
            for (unsigned k = 0; k < w; k++)
                hud_layer_pixel(dst + 4 * k);
        }
        mark(c, x, y, x + w, y + h);
    }
    return true;
}
