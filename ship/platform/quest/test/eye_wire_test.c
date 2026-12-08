// Host test for eye_wire.c: the app reads the game's messages and writes
// its own byte for byte as crates/extensions/game-vr/src/eye_wire.rs does
// (`golden_bytes_match_the_apps_test` holds the same hex).
//
//   cc -Wall -Wextra -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/eye_wire.c ship/platform/quest/test/eye_wire_test.c -o "$TMPDIR/eye_wire_test" && "$TMPDIR/eye_wire_test"
#include "eye_wire.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures;
#define CHECK(c)                                                         \
    do {                                                                 \
        if (!(c)) {                                                      \
            fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c);      \
            failures++;                                                  \
        }                                                                \
    } while (0)

static size_t unhex(const char *h, uint8_t *out) {
    size_t n = 0;
    for (; h[0] && h[1]; h += 2) {
        unsigned v;
        sscanf(h, "%2x", &v);
        out[n++] = (uint8_t)v;
    }
    return n;
}

static void hex(const uint8_t *b, size_t n, char *out) {
    for (size_t i = 0; i < n; i++)
        sprintf(out + 2 * i, "%02x", b[i]);
}

// eye_wire.rs's golden FRAME: seq 7, frame 0x0102, pose 0x0304, epoch 2,
// key | hud, one slice, 5 bytes, times 10 20 30, LTR token 9, record aa bb.
static const char FRAME_HEX[] =
    "020000004a000000"
    "0700000000000000"
    "0201000000000000"
    "0403000000000000"
    "02000000"
    "0900"
    "0100"
    "05000000"
    "0200"
    "0000"
    "0a00000000000000"
    "1400000000000000"
    "1e00000000000000"
    "0900000000000000"
    "aabb";

static void golden(void) {
    uint8_t b[256];
    size_t n = unhex(FRAME_HEX, b);
    struct wire_header h;
    wire_header_parse(b, &h);
    CHECK(h.kind == WIRE_FRAME && h.len == n - WIRE_HEADER_LEN);
    struct wire_frame f;
    CHECK(wire_frame_parse(b + WIRE_HEADER_LEN, h.len, &f));
    CHECK(f.seq == 7 && f.frame_id == 0x0102 && f.pose_id == 0x0304 && f.epoch == 2);
    CHECK(f.flags == (WIRE_FRAME_KEY | WIRE_FRAME_HUD) && f.slices == 1 && f.bytes == 5);
    CHECK(f.t_pose_ns == 10 && f.t_encoded_ns == 20 && f.t_sent_ns == 30 && f.ltr_token == 9);
    CHECK(f.record_len == 2 && f.record[0] == 0xaa && f.record[1] == 0xbb);
    // a record length that disagrees with the payload is refused
    CHECK(!wire_frame_parse(b + WIRE_HEADER_LEN, h.len - 1, &f));

    n = unhex("0300000015000000070000000000000000000000000000000000000126", b);
    wire_header_parse(b, &h);
    CHECK(h.kind == WIRE_SLICE && h.len == WIRE_SLICE_FIXED + 5 && n == WIRE_HEADER_LEN + h.len);
    struct wire_slice s;
    CHECK(wire_slice_head_parse(b + WIRE_HEADER_LEN, &s));
    CHECK(s.seq == 7 && s.index == 0 && s.offset == 0);

    n = unhex("050000001000000003000000000000001000000000000000", b);
    wire_header_parse(b, &h);
    struct wire_ping ping;
    CHECK(h.kind == WIRE_PING && wire_ping_parse(b + WIRE_HEADER_LEN, h.len, &ping));
    CHECK(ping.id == 3 && ping.server_ns == 0x10);

    char out[256];
    n = wire_received(b, 7, 1, 2);
    hex(b, n, out);
    CHECK(strcmp(out, "8200000018000000070000000000000001000000000000000200000000000000") == 0);
}

static void app_messages(void) {
    uint8_t b[WIRE_APP_MAX];
    struct wire_header h;
    size_t n = wire_done(b, 3, WIRE_STALE, 1, 2, 3, 4);
    wire_header_parse(b, &h);
    CHECK(h.kind == WIRE_DONE && h.len == 48 && n == 56);
    CHECK(b[WIRE_HEADER_LEN + 8] == WIRE_STALE);
    n = wire_pong(b, 2, 100, 150, 151);
    wire_header_parse(b, &h);
    CHECK(h.kind == WIRE_PONG && h.len == 32 && n == 40);
    n = wire_recover(b, 9, true);
    CHECK(n == 24 && b[WIRE_HEADER_LEN + 8] == 1);
    n = wire_stats(b, 71.5f, 72.0f, 10, 1);
    CHECK(n == 32);
    n = wire_app_hello(b, WIRE_APP_CAP_MAIN10, 72.0f, 5);
    CHECK(n == 24 && b[0] == WIRE_APP_HELLO && b[WIRE_HEADER_LEN] == WIRE_VERSION);
    CHECK(n <= WIRE_APP_MAX);
}

static void loss(void) {
    bool lost = false;
    CHECK(wire_decodable(&lost, 0)); // a delta in a whole stream
    lost = true;                     // a frame was dropped
    CHECK(!wire_decodable(&lost, 0)); // the deltas after it wait
    CHECK(!wire_decodable(&lost, WIRE_FRAME_LTR));
    CHECK(wire_decodable(&lost, WIRE_FRAME_REFRESH)); // a refresh restarts it
    CHECK(wire_decodable(&lost, 0));
    lost = true;
    CHECK(wire_decodable(&lost, WIRE_FRAME_KEY));
}

int main(void) {
    golden();
    app_messages();
    loss();
    if (failures) {
        fprintf(stderr, "%d failed\n", failures);
        return 1;
    }
    puts("eye_wire_test: ok");
    return 0;
}
