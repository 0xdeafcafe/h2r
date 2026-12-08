// Host test for record.c: parses the SEI NAL that
// crates/extensions/game-vr/src/render_record.rs writes (its fixture,
// render_record_fixture.hex, is pasted below and pinned by a Rust
// test) and checks every field.
//
// The record (version 5) and the HUD layer's SEI (record.h, "the HUD layer") are
// built by the helpers below; `record_test dump` prints the HUD key
// unit's SEI as hex, the fixture the Mac side's tests can pin.
//
//   cc -Wall -Wextra -I ship/platform/quest/app/src/main/cpp ship/platform/quest/app/src/main/cpp/record.c ship/platform/quest/test/record_test.c -lm -o /tmp/record_test && /tmp/record_test
#include "hud_layer.h"
#include "record.h"

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *FIXTURE =
    "000000014e0105ff0168327265636f6d702d72656e6465720505010100030000030006050403020100004d00000300000300000300cb04fb711f010000030000803f0000c03f000080bf0000030000030000030000030000030000030000803f00000300400000204000000300c00000030000030000030000030000030000030000803f666666bfcdcc4c3f9a99593f333373bf0000404000006040000040c00000030000030000030000030000030000030000803fcdcc4cbf6666663f9a99593f333373bf00000300008007800780070000800780073333b33f85ebb13fcdcccc3e0000804000008c429a99193f000f0000f002f002000ff002f002f0023333b3be3333b33e7b14ae3eec51b8bec3f5a8be3333b33e7b14ae3eec51b8be9a99193e80";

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

// ---- record and HUD SEI builders ----

/// One SEI NAL: long start code, header, payload type 5, size, the
/// payload with emulation prevention, the stop bit.
static size_t put_nal(uint8_t *out, const uint8_t *payload, size_t n) {
    static const uint8_t sc[] = {0, 0, 0, 1, 0x4e, 0x01, 5};
    size_t o = sizeof sc;
    memcpy(out, sc, sizeof sc);
    size_t sz = n;
    while (sz >= 255) out[o++] = 255, sz -= 255;
    out[o++] = (uint8_t)sz;
    int zeros = 0;
    for (size_t i = 0; i < n; i++) {
        if (zeros >= 2 && payload[i] <= 3) out[o++] = 3, zeros = 0;
        out[o++] = payload[i];
        zeros = payload[i] == 0 ? zeros + 1 : 0;
    }
    out[o++] = 0x80;
    return o;
}

static void u32le(uint8_t *p, uint32_t v) {
    for (int i = 0; i < 4; i++) p[i] = (uint8_t)(v >> (8 * i));
}

/// A record SEI (UUID version 5, body version 5) with these flags.
static size_t v3_record_nal(uint8_t *out, uint16_t flags, uint32_t frame_id) {
    uint8_t pl[16 + RECORD_BODY_LEN] = {'h', '2', 'r', 'e', 'c', 'o', 'm', 'p',
                                        '-', 'r', 'e', 'n', 'd', 'e', 'r', 5};
    uint8_t *b = pl + 16;
    b[0] = 5, b[1] = 1, b[2] = (uint8_t)flags, b[3] = (uint8_t)(flags >> 8);
    u32le(b + 4, 3);
    u32le(b + 8, frame_id);
    return put_nal(out, pl, sizeof pl);
}

/// A QOI file of w x h pixels, every one an RGBA op.
static size_t qoi_file(uint8_t *out, unsigned w, unsigned h, const uint8_t *rgba) {
    static const uint8_t end[] = {0, 0, 0, 0, 0, 0, 0, 1};
    size_t o = 4;
    memcpy(out, "qoif", 4);
    for (int i = 3; i >= 0; i--) out[o++] = (uint8_t)(w >> (8 * i));
    for (int i = 3; i >= 0; i--) out[o++] = (uint8_t)(h >> (8 * i));
    out[o++] = 4, out[o++] = 0;
    for (unsigned i = 0; i < w * h; i++) {
        out[o++] = 0xff;
        memcpy(out + o, rgba + 4 * i, 4), o += 4;
    }
    memcpy(out + o, end, 8);
    return o + 8;
}

#define TILE_BYTES (4 * 2 * 4) // a 4x2 RGBA tile

static size_t hud_nal(uint8_t *out, uint8_t flags, unsigned ntiles, const unsigned (*at)[2],
                      const uint8_t (*tiles)[TILE_BYTES]) {
    uint8_t pl[2048] = {'h', '2', 'r', 'e', 'c', 'o', 'm', 'p', '-', 'h', 'u', 'd', 0, 0, 0, 1};
    size_t o = 16;
    pl[o++] = flags, pl[o++] = 0, pl[o++] = (uint8_t)ntiles, pl[o++] = 0;
    for (unsigned t = 0; t < ntiles; t++) {
        uint8_t q[512];
        size_t n = qoi_file(q, 4, 2, tiles[t]);
        pl[o++] = (uint8_t)at[t][0], pl[o++] = (uint8_t)(at[t][0] >> 8);
        pl[o++] = (uint8_t)at[t][1], pl[o++] = (uint8_t)(at[t][1] >> 8);
        u32le(pl + o, (uint32_t)n), o += 4;
        memcpy(pl + o, q, n), o += n;
    }
    return put_nal(out, pl, o);
}

// The quad's size, the layer's flags and the swapchain format, and the
// pixel rule against the compositor's own blend (premultiplied source over
// in linear light, SRGB8_ALPHA8 decoding).
static float lin(uint8_t c) {
    float f = (float)c / 255.0f;
    return f <= 0.04045f ? f / 12.92f : powf((f + 0.055f) / 1.055f, 2.4f);
}

static int layer_tests(void) {
    // the canvas spans the game's 70 degrees at the quad's distance, 4:3
    const float fov = 70.0f, dist = 0.6f; // the record's shipped values
    float half = atanf(0.5f * hud_width_m(fov, dist) / dist) * 180.0f / 3.14159265f;
    if (fabsf(2 * half - fov) > 0.01f) return fail("quad spans the game's field of view");
    if (fabsf(hud_height_m(fov, dist) * 4.0f - hud_width_m(fov, dist) * 3.0f) > 1e-4f) return fail("quad keeps 4:3");
    // a record that the game tuned: the quad follows its numbers
    if (fabsf(hud_width_m(90.0f, 2.0f) - 4.0f) > 1e-3f) return fail("a 90 degree quad at 2 m is 4 m wide");
    if (!hud_quad_valid(fov, dist) || hud_quad_valid(0.0f, dist) || hud_quad_valid(fov, 0.0f) ||
        hud_quad_valid(180.0f, dist) || hud_quad_valid(NAN, dist))
        return fail("only a finite fov under 180 and a distance above 0 size a quad");
    // premultiplied source alpha: the blend bit set, the unpremultiplied bit not
    if (!(HUD_LAYER_FLAGS & HUD_LAYER_BLEND_SOURCE_ALPHA) || (HUD_LAYER_FLAGS & HUD_LAYER_UNPREMULTIPLIED))
        return fail("layer flags are premultiplied source alpha");
    if (HUD_SWAPCHAIN_GL_FORMAT != 0x8C43) return fail("swapchain is SRGB8_ALPHA8");

    // for every alpha, the layer's premultiplied colour in linear equals
    // the straight colour times alpha in linear, for a straight colour the
    // Mac premultiplied in sRGB bytes (colour * a / 255)
    for (unsigned a = 1; a < 255; a += 7) {
        for (unsigned c = 0; c < 256; c += 15) {
            uint8_t px[4] = {(uint8_t)((c * a + 127) / 255), 0, 0, (uint8_t)a};
            hud_layer_pixel(px);
            float want = lin((uint8_t)c) * (float)a / 255.0f;
            if (fabsf(lin(px[0]) - want) > 0.012f) return fail("premultiplied in linear");
            if (px[3] != a) return fail("alpha untouched");
        }
    }
    // opaque and clear are exact; added light is kept
    uint8_t o[4] = {12, 200, 77, 255}, z[4] = {0, 0, 0, 0}, l[4] = {10, 60, 90, 0}, m[4] = {200, 10, 0, 100};
    hud_layer_pixel(o), hud_layer_pixel(z), hud_layer_pixel(l), hud_layer_pixel(m);
    if (o[0] != 12 || o[1] != 200 || o[2] != 77) return fail("opaque exact");
    if (z[0] | z[1] | z[2] | z[3]) return fail("clear exact");
    if (l[0] != 10 || l[1] != 60 || l[2] != 90 || l[3] != 0) return fail("alpha-0 colour kept");
    if (m[0] != 200 || m[3] != 100) return fail("colour above alpha kept");
    return 0;
}

static int hud_tests(int dump) {
    // tile 0: an opaque red pixel, a half-alpha white one, a clear one, the rest opaque black
    uint8_t tiles[2][TILE_BYTES] = {{0}};
    for (int i = 0; i < 8; i++) tiles[0][4 * i + 3] = 255;
    tiles[0][0] = 255, tiles[0][1] = 0, tiles[0][2] = 0;
    // half-alpha white, premultiplied: colour 128 at alpha 128
    tiles[0][4] = tiles[0][5] = tiles[0][6] = 128, tiles[0][7] = 128;
    tiles[0][8] = tiles[0][9] = tiles[0][10] = tiles[0][11] = 0;
    // added light: colour with no alpha (the sensor's composite)
    tiles[0][12] = 0, tiles[0][13] = 90, tiles[0][14] = 200, tiles[0][15] = 0;
    // tile 1: opaque green
    for (int i = 0; i < 8; i++)
        tiles[1][4 * i] = 0, tiles[1][4 * i + 1] = 255, tiles[1][4 * i + 2] = 0, tiles[1][4 * i + 3] = 255;
    // the second touches the bottom right corner
    static const unsigned at[2][2] = {{64, 128}, {1276, 958}};

    uint8_t key[4096], delta[4096], au[8192];
    static const uint8_t head[] = {0, 0, 0, 1, 0x46, 0x01, 0, 0, 0, 1, 0x42, 0x01};
    static const uint8_t slice[] = {0, 0, 1, 0x26, 0x01, 0x88, 1, 2, 3};
    size_t kn = hud_nal(key, 1, 2, at, tiles), pn = 0, n = 0;
    if (dump) {
        for (size_t i = 0; i < kn; i++) printf("%02x", key[i]);
        printf("\n");
        return 0;
    }

    // a unit: AUD, SPS, the record with the hud flag, the HUD SEI, the slice
    memcpy(au, head, sizeof head), n += sizeof head;
    n += v3_record_nal(au + n, RECORD_FLAG_HUD, 7);
    memcpy(au + n, key, kn), n += kn;
    memcpy(au + n, slice, sizeof slice), n += sizeof slice;

    struct render_record r;
    if (!record_parse(au, n, &r)) return fail("record parse");
    if (r.flags != RECORD_FLAG_HUD || r.frame_id != 7 || r.mode != 1 || r.epoch != 3)
        return fail("record fields");
    uint8_t *payload = record_hud_payload(au, n, &pn);
    if (!payload) return fail("hud payload found");
    if (payload[0] != 1 || payload[2] != 2) return fail("hud payload header");

    struct hud_canvas *c = calloc(1, sizeof *c);
    if (!hud_apply(c, payload, pn)) return fail("key payload applies");
    free(payload);
    if (!c->dirty || c->x0 != 0 || c->x1 != HUD_W || c->y1 != HUD_H) return fail("key dirties everything");
    const uint8_t *px = c->px + ((size_t)128 * HUD_W + 64) * 4;
    if (px[0] != 255 || px[1] != 0 || px[3] != 255) return fail("opaque red pixel exact");
    // half alpha white: linear 0.5 encodes to sRGB 188
    if (px[4] < 186 || px[4] > 190 || px[7] != 128) return fail("half-alpha white premultiplied in linear");
    if (px[8] != 0 || px[11] != 0) return fail("clear pixel");
    if (px[12] != 0 || px[13] != 90 || px[14] != 200 || px[15] != 0) return fail("added light kept, alpha 0");
    const uint8_t *corner = c->px + ((size_t)959 * HUD_W + 1279) * 4;
    if (corner[1] != 255 || corner[3] != 255) return fail("bottom right corner tile");
    if (c->px[3] != 0) return fail("outside the tiles is empty");

    // a delta unit changes only its tile; a clear tile in it erases
    memset(tiles[1], 0, TILE_BYTES);
    size_t dn = hud_nal(delta, 0, 1, &at[1], &tiles[1]);
    n = 0;
    memcpy(au, head, sizeof head), n += sizeof head;
    n += v3_record_nal(au + n, RECORD_FLAG_HUD, 8);
    memcpy(au + n, delta, dn), n += dn;
    memcpy(au + n, slice, sizeof slice), n += sizeof slice;
    payload = record_hud_payload(au, n, &pn);
    c->dirty = false;
    if (!payload || !hud_apply(c, payload, pn)) return fail("delta applies");
    free(payload);
    if (c->x0 != 1276 || c->y0 != 958 || c->x1 != 1280 || c->y1 != 960) return fail("delta dirty rect");
    if (c->px[((size_t)959 * HUD_W + 1279) * 4 + 3] != 0) return fail("delta cleared the tile");
    if (c->px[((size_t)128 * HUD_W + 64) * 4] != 255) return fail("delta left the rest");

    // a truncated payload is refused, not read past its end
    uint8_t cut[64];
    memset(cut, 0, sizeof cut);
    cut[2] = 1; // one tile promised, none there
    if (hud_apply(c, cut, 4)) return fail("truncated payload refused");
    free(c);

    // strip: the HUD NAL goes, the record and the slice stay; idempotent
    n = 0;
    memcpy(au, head, sizeof head), n += sizeof head;
    n += v3_record_nal(au + n, RECORD_FLAG_HUD, 9);
    size_t hud_at = n;
    memcpy(au + n, key, kn), n += kn;
    memcpy(au + n, slice, sizeof slice), n += sizeof slice;
    size_t stripped = record_strip_hud(au, n);
    if (stripped != n - kn) return fail("strip length");
    if (memcmp(au + hud_at, slice, sizeof slice) != 0) return fail("strip keeps the slice");
    if (!record_parse(au, stripped, &r) || r.frame_id != 9) return fail("strip keeps the record");
    if (record_hud_payload(au, stripped, &pn)) return fail("stripped unit has no hud");
    if (record_strip_hud(au, stripped) != stripped) return fail("strip is idempotent");

    // a unit without the HUD SEI has no payload
    uint8_t sei[512];
    size_t sn = unhex(FIXTURE, sei);
    if (!record_parse(sei, sn, &r) || r.flags != RECORD_FLAG_HUD) return fail("fixture record has the hud flag");
    if (record_hud_payload(sei, sn, &pn)) return fail("fixture unit has no hud");
    // another version is not read
    uint8_t old[1024];
    n = 0;
    memcpy(old, head, sizeof head), n += sizeof head;
    size_t on = v3_record_nal(old + n, 0, 5);
    old[n + 9 + 15] = 2; // the UUID's version byte (after a two-byte size)
    if (record_parse(old, n + on, &r)) return fail("a version 2 record is not read");

    // QOI ops: RGB, run, diff, luma
    static const uint8_t q[] = {'q', 'o', 'i', 'f', 0, 0, 0, 4, 0, 0, 0, 1, 3, 0,
                                0xfe, 10, 20, 30, // RGB
                                0xc0,             // a run of one
                                0x7f,             // diff +1 +1 +1
                                0x9f, 0x88,       // luma: dg -1, dr -1, db -1
                                0, 0, 0, 0, 0, 0, 0, 1};
    uint8_t px4[4 * 4];
    unsigned w, h;
    if (!qoi_decode(q, sizeof q, px4, 64, 64, &w, &h) || w != 4 || h != 1) return fail("qoi ops decode");
    if (px4[0] != 10 || px4[1] != 20 || px4[2] != 30 || px4[3] != 255) return fail("qoi rgb");
    if (px4[4] != 10 || px4[5] != 20) return fail("qoi run");
    if (px4[8] != 11 || px4[9] != 21 || px4[10] != 31) return fail("qoi diff");
    if (px4[12] != 10 || px4[13] != 20 || px4[14] != 30) return fail("qoi luma");
    if (qoi_decode(q, sizeof q, px4, 3, 64, &w, &h)) return fail("qoi wider than the tile max");
    if (qoi_decode(q, 20, px4, 64, 64, &w, &h)) return fail("qoi truncated");
    return 0;
}

/// The foveation curve the headset un-warps with matches the Mac's
/// (crates/platform/gfx/src/foveation.rs): the stock axis's knots, F(1) = 1,
/// a value inside the ramp worked by hand, monotonic and continuous, and the
/// identity for no warp or parameters that cannot close.
/// The eye wire's FRAME carries the body alone (record_decode).
static int decode_tests(void) {
    uint8_t b[RECORD_BODY_LEN + 1] = {0};
    struct render_record r;
    b[0] = 5, b[1] = 1, b[2] = RECORD_FLAG_HUD;
    u32le(b + 8, 41);
    if (!record_decode(b, RECORD_BODY_LEN, &r) || r.frame_id != 41 || r.mode != 1 ||
        r.flags != RECORD_FLAG_HUD)
        return fail("a body decodes");
    if (record_decode(b, RECORD_BODY_LEN + 1, &r)) return fail("a body of another length");
    b[0] = 4;
    if (record_decode(b, RECORD_BODY_LEN, &r)) return fail("a body of another version");
    return 0;
}

static int fov_tests(void) {
    struct fov_axis a;
    record_fov_axis(1.4f, 0.4f, 4.0f, &a);
    if (fabsf(a.edge - 0.35f) > 1e-6f || fabsf(a.ramp - 0.4380952f) > 1e-5f) return fail("stock axis knots");
    if (fabsf(record_fov_forward(&a, 1.0f) - 1.0f) > 1e-5f) return fail("F(1) = 1");
    if (fabsf(record_fov_forward(&a, -1.0f) + 1.0f) > 1e-5f) return fail("F(-1) = -1");
    if (fabsf(record_fov_forward(&a, 0.2f) - 0.28f) > 1e-6f) return fail("the centre is linear at the scale");
    if (fabsf(record_fov_forward(&a, 0.7f) - 0.872147f) > 1e-4f) return fail("inside the ramp");
    float last = record_fov_forward(&a, -1.0f);
    for (int i = 1; i <= 20000; i++) {
        float x = -1.0f + (float)i * 1e-4f;
        float y = record_fov_forward(&a, x);
        if (!(y > last)) return fail("monotonic");
        if (y - last > 1.4f * 1e-4f * 1.01f + 1e-6f) return fail("continuous");
        last = y;
    }
    struct fov_axis id;
    record_fov_axis(1.0f, 0.4f, 4.0f, &id);
    if (id.scale != 1.0f || id.centre != 1.0f || id.ramp != 0.0f) return fail("scale 1 is the identity");
    if (record_fov_forward(&id, 0.3f) != 0.3f || record_fov_forward(&id, -0.9f) != -0.9f) return fail("identity maps");
    record_fov_axis(1.4f, 0.8f, 4.0f, &id);
    if (id.scale != 1.0f) return fail("a centre too wide is the identity");
    record_fov_axis(0.0f, 0.0f, 0.0f, &id);
    if (id.scale != 1.0f) return fail("a zeroed record is the identity");
    return 0;
}

/// Inset foveation: the record's inset stands where its window falls in
/// the eye's field (both planar, one pose), and its weight is 1 inside,
/// 0 outside and eases over the feather band (the shader's insetWeight).
static int inset_tests(const struct render_record *r) {
    if (r->inset_rect[0][0] != 3840 || r->inset_rect[0][2] != 752 || r->inset_rect[1][1] != 752 ||
        r->inset_rect[1][3] != 752)
        return fail("inset rects");
    if (r->inset_fov[0][0] != -0.35f || r->inset_fov[1][0] != -0.33f || r->inset_fov[0][3] != -0.36f)
        return fail("inset fovs");
    if (r->inset_feather != 0.15f) return fail("inset feather");
    struct eye_inset in;
    record_eye_inset(r, 0, 4592, 1922, &in);
    if (!in.on) return fail("the fixture's left eye has an inset");
    float l = tanf(-0.9f), rt = tanf(0.8f), u = tanf(0.85f), d = tanf(-0.95f);
    if (fabsf(in.win[0] - (tanf(-0.35f) - l) / (rt - l)) > 1e-6f ||
        fabsf(in.win[1] - (tanf(0.35f) - l) / (rt - l)) > 1e-6f ||
        fabsf(in.win[2] - (u - tanf(0.34f)) / (u - d)) > 1e-6f ||
        fabsf(in.win[3] - (u - tanf(-0.36f)) / (u - d)) > 1e-6f)
        return fail("inset window in the eye");
    if (fabsf(in.rect[0] - 3840.0f / 4592.0f) > 1e-6f || fabsf(in.rect[3] - 752.0f / 1922.0f) > 1e-6f)
        return fail("inset rect in the picture");
    float cu = 0.5f * (in.win[0] + in.win[1]), cv = 0.5f * (in.win[2] + in.win[3]);
    if (record_inset_weight(&in, cu, cv) != 1.0f) return fail("the inset's centre is the inset");
    if (record_inset_weight(&in, in.win[0] - 0.01f, cv) != 0.0f) return fail("outside it is the periphery");
    if (record_inset_weight(&in, in.win[0], cv) != 0.0f) return fail("its edge fades to nothing");
    // inside the feather band (0.15 of the half-width) the weight rises
    float hw = 0.5f * (in.win[1] - in.win[0]), last = 0.0f;
    for (int i = 1; i <= 20; i++) {
        float w = record_inset_weight(&in, in.win[0] + hw * 0.15f * (float)i / 20.0f, cv);
        if (w < last) return fail("the feather rises inward");
        last = w;
    }
    if (fabsf(last - 1.0f) > 1e-5f) return fail("full weight past the feather");
    // the right eye's own window; a record without insets has none
    record_eye_inset(r, 1, 4592, 1922, &in);
    if (!in.on || fabsf(in.rect[2] - 752.0f / 1922.0f) > 1e-6f) return fail("the right eye's inset");
    struct render_record plain = *r;
    memset(plain.inset_rect, 0, sizeof plain.inset_rect);
    record_eye_inset(&plain, 0, 4592, 1922, &in);
    if (in.on || record_inset_weight(&in, cu, cv) != 0.0f) return fail("no inset: periphery only");
    // no feather: a hard edge
    plain = *r;
    plain.inset_feather = 0.0f;
    record_eye_inset(&plain, 0, 4592, 1922, &in);
    if (record_inset_weight(&in, in.win[0] + 1e-4f, cv) != 1.0f) return fail("no feather: a hard edge");
    return 0;
}

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1) return hud_tests(1);
    uint8_t sei[512], au[1024];
    size_t sn = unhex(FIXTURE, sei);
    struct render_record r;

    // a key unit: AUD, SPS, PPS, the record, the IDR slice
    static const uint8_t head[] = {0, 0, 0, 1, 0x46, 0x01, 0, 0, 0, 1, 0x40, 0x01, 0, 0, 0, 1, 0x42, 0x01, 0, 0, 0, 1, 0x44, 0x01};
    static const uint8_t slice[] = {0, 0, 1, 0x26, 0x01, 0x88, 1, 2, 3};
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
    if (r.flags != RECORD_FLAG_HUD) return fail("flags");
    if (r.hud_fov_deg != 70.0f || r.hud_distance_m != 0.6f) return fail("hud layer quad");
    if (r.fov_scale[0] != 1.4f || r.fov_scale[1] != 1.39f || r.fov_centre != 0.4f ||
        r.fov_edge_ratio != 4.0f)
        return fail("foveation");
    if (fov_tests()) return 1;
    if (inset_tests(&r)) return 1;

    // no record: the unit without its SEI
    if (record_parse(slice, sizeof slice, &r)) return fail("slice only");
    if (record_parse(head, sizeof head, &r)) return fail("sets only");
    // another UUID
    sei[9] ^= 0xff;
    n = 0;
    memcpy(au, head, sizeof head), n += sizeof head;
    memcpy(au + n, sei, sn), n += sn;
    if (record_parse(au, n, &r)) return fail("wrong uuid");
    // truncated
    if (record_parse(au, sizeof head + 40, &r)) return fail("truncated");

    if (decode_tests()) return 1;
    if (hud_tests(0)) return 1;
    if (layer_tests()) return 1;

    printf("record_test: ok\n");
    return 0;
}
