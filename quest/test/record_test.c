// Host test for record.c: parses the SEI NAL that
// crates/extensions/game/src/render_record.rs writes (its fixture,
// render_record_fixture.hex, is pasted below and pinned by a Rust
// test) and checks every field.
//
//   cc -Wall -Wextra -I quest/app/src/main/cpp quest/app/src/main/cpp/record.c quest/test/record_test.c -o /tmp/record_test && /tmp/record_test
#include "record.h"

#include <stdio.h>
#include <string.h>

static const char *FIXTURE =
    "000000010605b468327265636f6d702d72656e646572010101000003030000030006050403020100004d00000300000300000300cb04fb711f010000030000803f0000c03f000080bf0000030000030000030000030000030000030000803f00000300400000204000000300c00000030000030000030000030000030000030000803f666666bfcdcc4c3f9a99593f333373bf0000404000006040000040c00000030000030000030000030000030000030000803fcdcc4cbf6666663f9a99593f333373bf000003000080078007800700008007800780";

static int fail(const char *what) {
    printf("FAIL: %s\n", what);
    return 1;
}

static size_t unhex(const char *s, uint8_t *out) {
    size_t n = 0;
    for (; s[0] && s[1]; s += 2) {
        unsigned v;
        sscanf(s, "%2x", &v);
        out[n++] = (uint8_t)v;
    }
    return n;
}

int main(void) {
    uint8_t sei[512], au[1024];
    size_t sn = unhex(FIXTURE, sei);
    struct render_record r;

    // a key unit: AUD, SPS, PPS, the record, the IDR slice
    static const uint8_t head[] = {0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 7, 0x64, 0, 0, 0, 1, 8, 0xee};
    static const uint8_t slice[] = {0, 0, 1, 0x65, 0x88, 1, 2, 3};
    size_t n = 0;
    memcpy(au, head, sizeof head), n += sizeof head;
    memcpy(au + n, sei, sn), n += sn;
    memcpy(au + n, slice, sizeof slice), n += sizeof slice;

    if (!record_parse(au, n, &r)) return fail("parse");
    if (r.mode != 1 || r.epoch != 3 || r.frame_id != 0x010203040506ull ||
        r.pose_id != 77 || r.time_ns != 1234567890123ll)
        return fail("header fields");
    if (r.head.pos[0] != 1.0f || r.head.pos[1] != 1.5f || r.head.pos[2] != -1.0f ||
        r.head.quat[3] != 1.0f)
        return fail("head pose");
    if (r.eye[0].pose.pos[0] != 2.0f || r.eye[1].pose.pos[0] != 3.0f)
        return fail("eye poses");
    if (r.eye[0].fov[0] != -0.9f || r.eye[0].fov[1] != 0.8f ||
        r.eye[1].fov[0] != -0.8f || r.eye[1].fov[3] != -0.95f)
        return fail("fovs");
    if (r.rect[0][2] != 1920 || r.rect[1][0] != 1920 || r.rect[1][3] != 1920)
        return fail("rects");

    // no record: the unit without its SEI
    if (record_parse(slice, sizeof slice, &r)) return fail("slice only");
    if (record_parse(head, sizeof head, &r)) return fail("sets only");
    // another UUID
    sei[8] ^= 0xff;
    n = 0;
    memcpy(au, head, sizeof head), n += sizeof head;
    memcpy(au + n, sei, sn), n += sn;
    if (record_parse(au, n, &r)) return fail("wrong uuid");
    // truncated
    if (record_parse(au, sizeof head + 40, &r)) return fail("truncated");

    printf("record_test: ok\n");
    return 0;
}
