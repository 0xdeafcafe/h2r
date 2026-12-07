// h2-eye-wire/1's framing, the app's side (eye_wire.h).
#include "eye_wire.h"

#include <string.h>

static uint16_t rd16(const uint8_t *p) { return (uint16_t)(p[0] | p[1] << 8); }
static uint32_t rd32(const uint8_t *p) {
    return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}
static uint64_t rd64(const uint8_t *p) { return (uint64_t)rd32(p) | (uint64_t)rd32(p + 4) << 32; }

static uint8_t *wr16(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)v;
    p[1] = (uint8_t)(v >> 8);
    return p + 2;
}
static uint8_t *wr32(uint8_t *p, uint32_t v) {
    for (int i = 0; i < 4; i++)
        p[i] = (uint8_t)(v >> (8 * i));
    return p + 4;
}
static uint8_t *wr64(uint8_t *p, uint64_t v) {
    wr32(p, (uint32_t)v);
    return wr32(p + 4, (uint32_t)(v >> 32));
}
static uint8_t *wr_f32(uint8_t *p, float v) {
    uint32_t u;
    memcpy(&u, &v, 4);
    return wr32(p, u);
}

void wire_header_parse(const uint8_t b[WIRE_HEADER_LEN], struct wire_header *out) {
    out->kind = b[0];
    out->flags = b[1];
    out->len = rd32(b + 4);
}

bool wire_hello_parse(const uint8_t *p, size_t n, struct wire_hello *out) {
    if (n < 32)
        return false;
    out->version = rd16(p);
    out->codec = p[2];
    out->bit_depth = p[3];
    out->caps = rd32(p + 4);
    out->session = rd64(p + 8);
    out->server_ns = rd64(p + 16);
    out->frame_rate = rd32(p + 24);
    return true;
}

bool wire_frame_parse(const uint8_t *p, size_t n, struct wire_frame *out) {
    if (n < WIRE_FRAME_FIXED)
        return false;
    uint16_t record_len = rd16(p + 36);
    if (n != (size_t)WIRE_FRAME_FIXED + record_len)
        return false;
    out->seq = rd64(p);
    out->frame_id = rd64(p + 8);
    out->pose_id = rd64(p + 16);
    out->epoch = rd32(p + 24);
    out->flags = rd16(p + 28);
    out->slices = rd16(p + 30);
    out->bytes = rd32(p + 32);
    out->record_len = record_len;
    out->t_pose_ns = rd64(p + 40);
    out->t_encoded_ns = rd64(p + 48);
    out->t_sent_ns = rd64(p + 56);
    out->ltr_token = rd64(p + 64);
    out->record = p + WIRE_FRAME_FIXED;
    return out->slices > 0;
}

bool wire_slice_head_parse(const uint8_t p[WIRE_SLICE_FIXED], struct wire_slice *out) {
    out->seq = rd64(p);
    out->index = rd16(p + 8);
    out->offset = rd32(p + 12);
    out->data = NULL;
    out->len = 0;
    return true;
}

bool wire_ping_parse(const uint8_t *p, size_t n, struct wire_ping *out) {
    if (n < 16)
        return false;
    out->id = rd32(p);
    out->server_ns = rd64(p + 8);
    return true;
}

static uint8_t *head(uint8_t *out, enum wire_kind kind, uint32_t len) {
    out[0] = (uint8_t)kind;
    out[1] = 0;
    out[2] = out[3] = 0;
    return wr32(out + 4, len);
}

size_t wire_app_hello(uint8_t *out, uint16_t caps, float display_hz, uint64_t client_ns) {
    uint8_t *p = head(out, WIRE_APP_HELLO, 16);
    p = wr16(p, WIRE_VERSION);
    p = wr16(p, caps);
    p = wr_f32(p, display_hz);
    p = wr64(p, client_ns);
    return (size_t)(p - out);
}

size_t wire_received(uint8_t *out, uint64_t seq, uint64_t t_first_ns, uint64_t t_done_ns) {
    uint8_t *p = head(out, WIRE_RECEIVED, 24);
    p = wr64(p, seq);
    p = wr64(p, t_first_ns);
    p = wr64(p, t_done_ns);
    return (size_t)(p - out);
}

size_t wire_done(uint8_t *out, uint64_t seq, enum wire_outcome outcome, uint64_t t_queued_ns,
                 uint64_t t_decoded_ns, uint64_t t_latched_ns, uint64_t t_display_ns) {
    uint8_t *p = head(out, WIRE_DONE, 48);
    p = wr64(p, seq);
    *p++ = (uint8_t)outcome;
    memset(p, 0, 7);
    p += 7;
    p = wr64(p, t_queued_ns);
    p = wr64(p, t_decoded_ns);
    p = wr64(p, t_latched_ns);
    p = wr64(p, t_display_ns);
    return (size_t)(p - out);
}

size_t wire_recover(uint8_t *out, uint64_t last_good, bool key) {
    uint8_t *p = head(out, WIRE_RECOVER, 16);
    p = wr64(p, last_good);
    *p++ = key ? 1 : 0;
    memset(p, 0, 7);
    p += 7;
    return (size_t)(p - out);
}

size_t wire_pong(uint8_t *out, uint32_t id, uint64_t server_ns, uint64_t client_recv_ns,
                 uint64_t client_send_ns) {
    uint8_t *p = head(out, WIRE_PONG, 32);
    p = wr32(p, id);
    p = wr32(p, 0);
    p = wr64(p, server_ns);
    p = wr64(p, client_recv_ns);
    p = wr64(p, client_send_ns);
    return (size_t)(p - out);
}

size_t wire_stats(uint8_t *out, float fps, float display_hz, uint64_t displayed, uint64_t dropped) {
    uint8_t *p = head(out, WIRE_STATS, 24);
    p = wr_f32(p, fps);
    p = wr_f32(p, display_hz);
    p = wr64(p, displayed);
    p = wr64(p, dropped);
    return (size_t)(p - out);
}

bool wire_decodable(bool *lost, uint16_t flags) {
    if (flags & (WIRE_FRAME_KEY | WIRE_FRAME_REFRESH))
        *lost = false;
    return !*lost;
}
