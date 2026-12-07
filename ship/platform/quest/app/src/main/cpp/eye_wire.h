// h2-eye-wire/1, the app's side: the framing of the eye stream between the
// game and this app (crates/extensions/game-vr/src/eye_wire.rs writes the
// server's half and documents every layout; docs/extensions/game/
// vr-head-look.md, "The eye wire"). Plain C with no Android dependency, so
// ship/platform/quest/test/eye_wire_test.c builds it on the host.
//
// Every message: an 8-byte header (kind u8, flags u8, reserved u16,
// payload length u32), then the payload; little-endian throughout.
#ifndef H2QUEST_EYE_WIRE_H
#define H2QUEST_EYE_WIRE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define WIRE_VERSION 1
#define WIRE_UPGRADE "h2-eye-wire/1"
#define WIRE_PATH "/eyes/wire"
#define WIRE_HEADER_LEN 8
#define WIRE_MAX_PAYLOAD (16u << 20)

enum wire_kind {
    // the game to the app
    WIRE_HELLO = 0x01,
    WIRE_FRAME = 0x02,
    WIRE_SLICE = 0x03,
    WIRE_HUD = 0x04,
    WIRE_PING = 0x05,
    // the app to the game
    WIRE_APP_HELLO = 0x81,
    WIRE_RECEIVED = 0x82,
    WIRE_DONE = 0x83,
    WIRE_RECOVER = 0x84,
    WIRE_PONG = 0x85,
    WIRE_STATS = 0x86,
};

#define WIRE_CAP_LTR 1u
#define WIRE_APP_CAP_MAIN10 1u
#define WIRE_APP_CAP_PARTIAL_FRAME 2u

#define WIRE_FRAME_KEY 1u
#define WIRE_FRAME_REFRESH 2u
#define WIRE_FRAME_LTR 4u
#define WIRE_FRAME_HUD 8u

#define WIRE_FRAME_FIXED 72
#define WIRE_SLICE_FIXED 16

/// What became of a frame (DONE).
enum wire_outcome {
    WIRE_SHOWN = 0,   // decoded and latched for display
    WIRE_STALE = 1,   // decoded, superseded before display
    WIRE_BUSY = 2,    // no decoder input buffer: never decoded
    WIRE_ERROR = 3,   // the decoder refused it
    WIRE_SKIPPED = 4, // dropped waiting for a key or refresh after a loss
};

struct wire_header {
    uint8_t kind, flags;
    uint32_t len;
};

struct wire_hello {
    uint16_t version;
    uint8_t codec; // 1 HEVC
    uint8_t bit_depth; // 8; 10 from the 10-bit lane
    uint32_t caps;
    uint64_t session, server_ns;
    uint32_t frame_rate;
};

struct wire_frame {
    uint64_t seq, frame_id, pose_id;
    uint32_t epoch;
    uint16_t flags, slices;
    uint32_t bytes;
    uint16_t record_len;
    uint64_t t_pose_ns, t_encoded_ns, t_sent_ns; // the game's clock
    uint64_t ltr_token;
    const uint8_t *record; // into the payload; record_len bytes
};

struct wire_slice {
    uint64_t seq;
    uint16_t index;
    uint32_t offset;
    const uint8_t *data; // into the payload
    size_t len;
};

struct wire_ping {
    uint32_t id;
    uint64_t server_ns;
};

void wire_header_parse(const uint8_t b[WIRE_HEADER_LEN], struct wire_header *out);
bool wire_hello_parse(const uint8_t *p, size_t n, struct wire_hello *out);
bool wire_frame_parse(const uint8_t *p, size_t n, struct wire_frame *out);
/// Only the slice's fixed part: its bytes follow it in the stream.
bool wire_slice_head_parse(const uint8_t p[WIRE_SLICE_FIXED], struct wire_slice *out);
bool wire_ping_parse(const uint8_t *p, size_t n, struct wire_ping *out);

// The app's messages, whole (header and payload) into `out`; each returns
// its length. `out` holds at least WIRE_APP_MAX bytes.
#define WIRE_APP_MAX 64
size_t wire_app_hello(uint8_t *out, uint16_t caps, float display_hz, uint64_t client_ns);
size_t wire_received(uint8_t *out, uint64_t seq, uint64_t t_first_ns, uint64_t t_done_ns);
size_t wire_done(uint8_t *out, uint64_t seq, enum wire_outcome outcome, uint64_t t_queued_ns,
                 uint64_t t_decoded_ns, uint64_t t_latched_ns, uint64_t t_display_ns);
size_t wire_recover(uint8_t *out, uint64_t last_good, bool key);
size_t wire_pong(uint8_t *out, uint32_t id, uint64_t server_ns, uint64_t client_recv_ns,
                 uint64_t client_send_ns);
size_t wire_stats(uint8_t *out, float fps, float display_hz, uint64_t displayed, uint64_t dropped);

/// The receiver's rule after a loss: once a frame is lost, only a key or
/// a refresh may go to the decoder, since the deltas after the loss refer
/// to the lost picture. `lost` is the state; true when `flags` may be fed.
bool wire_decodable(bool *lost, uint16_t flags);

#endif
