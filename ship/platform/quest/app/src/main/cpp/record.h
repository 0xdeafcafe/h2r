// The render record of one decoded picture (see record.c).
#ifndef H2QUEST_RECORD_H
#define H2QUEST_RECORD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define RECORD_BODY_LEN 240
/// `render_record.flags` bit 0: the unit also carries the HUD layer's SEI.
#define RECORD_FLAG_HUD 1
/// Immersive frame presents the interactive main-menu scene.
#define RECORD_FLAG_MAIN_MENU 2

/// A rigid pose in the stream's LOCAL space: metres, unit quaternion x y z w.
struct record_pose {
    float pos[3];
    float quat[4];
};

struct record_eye {
    struct record_pose pose;
    float fov[4]; // tangents' angles, radians: left, right, up, down
};

/// What a picture was drawn from. The app submits the picture with
/// `eye[i].pose` and `eye[i].fov`, and discards one of another epoch.
struct render_record {
    uint8_t mode; // 0 floating screen, 1 immersive
    uint16_t flags; // RECORD_FLAG_*
    uint32_t epoch;
    uint64_t frame_id;
    uint64_t pose_id;
    int64_t time_ns; // the pose's XrTime
    struct record_pose head;
    struct record_eye eye[2];
    uint16_t rect[2][4]; // each eye's x, y, w, h in the picture
    // The foveation the picture was squeezed with (foveated encoding,
    // crates/platform/gfx/src/foveation.rs): drawn over encoded pixels
    // per axis, the linear centre's half-width and the edge ratio. A
    // scale of 1 or less is a plain picture.
    float fov_scale[2];
    float fov_centre;
    float fov_edge_ratio;
    // The HUD layer's quad: its field of view across (degrees) and its distance
    // ahead of the head (metres), the game's VR tuning.
    float hud_fov_deg;
    float hud_distance_m;
    // Inset foveation: each eye's centre inset, drawn from the same pose
    // through a window of its field and sent one to one. Its rect in the
    // picture (x, y, w, h; w 0: none), the window (radians: left, right,
    // up, down) and the band it blends over, a fraction of its half-width
    // in from its edge.
    uint16_t inset_rect[2][4];
    float inset_fov[2][4];
    float inset_feather;
};

/// An eye's inset as gl.c lays it over the eye: its rect in the picture
/// (u0 u1 v0 v1, 0..1, v from the top), where it stands in the eye as drawn
/// (`win`, the same form in the eye's 0..1 coordinates), and the feather.
struct eye_inset {
    bool on;
    float rect[4];
    float win[4];
    float feather;
};

/// Eye `e`'s inset in a `pic_w` x `pic_h` picture: `out->on` false when the
/// record carries none for it (or a window outside the eye's field).
void record_eye_inset(const struct render_record *r, int e, unsigned pic_w, unsigned pic_h,
                      struct eye_inset *out);
/// The inset's weight at (u, v) of the eye (0..1, v from the top): 0
/// outside it, rising over the feather band to 1 (smoothstep), as gl.c's
/// shader blends it over the periphery.
float record_inset_weight(const struct eye_inset *in, float u, float v);

/// One axis of the foveation curve, in -1..1 coordinates across the eye
/// (gfx::foveation::Axis): slope `scale` over the centre (abs x up to
/// `centre`), falling linearly to `edge` over `ramp`, then `edge` to the
/// border. The identity is {1, 1, 1, 0}.
struct fov_axis {
    float scale, centre, edge, ramp;
};

/// The axis for the record's parameters (Axis::new): the identity for a
/// scale of 1 or less, or parameters that cannot close the curve at 1.
void record_fov_axis(float scale, float centre, float edge_ratio, struct fov_axis *out);
/// Drawn to encoded, y = F(x) (Axis::forward): where the headset samples
/// the picture for a point of the eye as drawn.
float record_fov_forward(const struct fov_axis *a, float x);

/// The record from its body alone (the eye wire's FRAME carries it):
/// false for another length or version.
bool record_decode(const uint8_t *body, size_t len, struct render_record *out);
/// Finds the record's SEI NAL in one Annex-B access unit and fills
/// `out`. False when the unit carries none, or one of another version.
bool record_parse(const uint8_t *au, size_t len, struct render_record *out);

// ---- the HUD layer ----
//
// The HUD rides in a second SEI NAL of the same access unit (HEVC prefix
// SEI, type 39, payload type 5), UUID "h2recomp-hud" 00 00 00 01. The payload after
// the UUID, little-endian:
//
//   u8  flags       bit 0: a full HUD (the canvas is cleared first); set
//                   on every key unit
//   u8  reserved    0
//   u16 count       tiles that follow
//   count x { u16 x, u16 y   pixel origin in the 1280x960 canvas
//             u32 len        bytes of the QOI file
//             len bytes      a complete QOI file (header, chunks, end
//                            marker), RGBA, colour premultiplied by alpha, sRGB bytes,
//                            up to 64x64 }
//
// The NAL is escaped with emulation prevention like any other.
#define HUD_W 1280
#define HUD_H 960
#define HUD_TILE_MAX 64

/// The HUD as the headset shows it: RGBA8 rows from the top, colour
/// premultiplied in linear light (stored as sRGB bytes, for a
/// GL_SRGB8_ALPHA8 texture). `dirty` bounds what changed since the
/// caller last cleared it.
struct hud_canvas {
    uint8_t px[HUD_W * HUD_H * 4];
    bool dirty;
    unsigned x0, y0, x1, y1; // the dirty rectangle, x1/y1 exclusive
};

/// The HUD SEI's payload in a unit (un-emulated, after the UUID), in a
/// malloc'd buffer the caller frees; NULL when the unit has none.
uint8_t *record_hud_payload(const uint8_t *au, size_t len, size_t *out_len);
/// Removes the HUD SEI NAL from the unit in place; the new length.
size_t record_strip_hud(uint8_t *au, size_t len);
/// Applies one payload to the canvas. False on a malformed payload
/// (tiles before the fault stay applied).
bool hud_apply(struct hud_canvas *c, const uint8_t *payload, size_t n);
void hud_clear(struct hud_canvas *c);
/// One tile pixel (premultiplied, sRGB bytes) as the canvas holds it:
/// colour premultiplied in linear light. Alpha 0 and colour above alpha
/// (light the flat HUD adds) are kept as drawn.
void hud_layer_pixel(uint8_t *px);
/// A QOI file to RGBA, at most max_w x max_h.
bool qoi_decode(const uint8_t *q, size_t n, uint8_t *rgba, unsigned max_w, unsigned max_h,
                unsigned *w, unsigned *h);

#endif
