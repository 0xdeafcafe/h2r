// The immersive sample and what it carries to the game: head, eyes, both
// hands' poses and the pad. Free of GL, OpenXR and JNI so the laptop test
// (ship/platform/quest/test/pad_test.c) builds it on the host. The JSON it
// writes is hand-aim-design.md section 5; the Mac reads it in
// head_pose_server.rs.
#ifndef H2QUEST_POSE_H
#define H2QUEST_POSE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>


/// Pad button bits, `pad.b` and `pad.edge`. Each names a physical Touch
/// control, not a game action: what each one does in Halo 2 is the one
/// table `BINDINGS` in crates/platform/input-hands/src/headset.rs (the
/// grips ride `lg`/`rg` there as the game's analog triggers, and also set
/// their bits here for the Back chord and the hands).
enum {
    PAD_A = 1u << 0,         // right A
    PAD_B = 1u << 1,         // right B
    PAD_X = 1u << 2,         // left X
    PAD_Y = 1u << 3,         // left Y
    PAD_LEFT_GRIP = 1u << 4,     // left grip (side), at 0.6 / 0.4
    PAD_RIGHT_GRIP = 1u << 5,    // right grip (side), at 0.6 / 0.4
    PAD_START = 1u << 6,     // Menu tap (on release)
    PAD_BACK = 1u << 7,      // left grip + Menu
    PAD_LCLICK = 1u << 8,    // left stick click
    PAD_RCLICK = 1u << 9,    // right stick click
    PAD_LTRIGGER = 1u << 10, // left index trigger as a button, at 0.6 / 0.4
    PAD_RTRIGGER = 1u << 11, // right index trigger as a button, at 0.6 / 0.4
};

/// One hand: grip and aim poses in LOCAL (metres, x y z w), the aim
/// space's velocity, and `ok` (bit 0 position valid, bit 1 orientation
/// valid; 0 when the hand is not tracked, then the rest is zero).
struct h2_hand {
    float grip_q[4], grip_p[3];
    float aim_q[4], aim_p[3];
    float v[3], w[3]; // aim space linear (m/s) and angular (rad/s) velocity
    int ok;
};

struct h2_pad {
    uint32_t b;    // PAD_* bits held now
    uint32_t edge; // PAD_* bits pressed since the last sample the game got
    float lx, ly, rx, ry; // sticks, -1..1, up positive
    float lt, rt, lg, rg; // index triggers and grips, 0..1 (the game reads the grips as its triggers)
    uint32_t touch; // PAD_TOUCH_* bits: fingers resting on a control, pressed or not
};

/// One immersive pose sample, all in LOCAL space, metres, quaternions
/// x y z w, fov = left right up down in radians (left and down negative).
struct h2_pointer { float pos[2]; bool valid, down, pressed; };

#define H2_MOTION_MAX 8
#define H2_MOTION_WINDOW_NS 100000000ll
struct h2_motion {
    uint64_t id;
    int64_t time;
    struct h2_hand hands[2];
    bool left_grip;
};

struct h2_immersive {
    float head_q[4], head_p[3];
    float eye_q[2][4], eye_p[2][3], eye_fov[2][4];
    int64_t time; // XrTime, predicted display time
    uint32_t extent[2]; // the swapchain's per-eye width, height
    uint64_t id;  // rising sample id
    uint32_t epoch; // bumped on every recentre
    float origin_yaw, origin_p[3]; // the recentre origin of this epoch
    struct h2_hand hands[2]; // [0] left, [1] right
    struct h2_pad pad;
    struct h2_pointer pointers[2];
    uint32_t cursor; // menu generation shown, zero without a live panel
    uint64_t press_id; // original pose id, retained across retries
    uint64_t pointer_generation[2]; // local queue invalidation, not sent
    struct h2_motion motion[H2_MOTION_MAX];
    unsigned motion_count;
};

/// The POST /pose body for a sample. Returns its length, or -1 when it
/// does not fit `cap`.
int pose_json(const struct h2_immersive *s, char *out, size_t cap);

/// The newest-sample-only slot between the render thread and the poster.
/// A sample replaced before it was sent, and a sample whose send failed,
/// hand their `edge` presses on, so a tap never vanishes.
struct pose_slot {
    struct h2_immersive s;
    bool pending;
    uint64_t pointer_generation[2];
    struct h2_pointer pointer_carry[2];
    uint64_t carry_id;
    uint32_t carry; // edge bits of samples that never reached the game
};
void pose_slot_clear_pointers(struct pose_slot *slot);
void pose_slot_put(struct pose_slot *slot, const struct h2_immersive *s);
bool pose_slot_take(struct pose_slot *slot, struct h2_immersive *out);
/// The sample just taken did not get through: its edge presses go on.
void pose_slot_failed(struct pose_slot *slot, const struct h2_immersive *lost);

/// A change travels once with its panel. The receiver owns the pair of
/// concatenated PNGs until it hands them to the render thread.
enum cursor_mode { CURSOR_STOCK = 0, CURSOR_DOT = 1, CURSOR_PICTURE = 2 };
struct cursor_art {
    bool changed;
    enum cursor_mode mode;
    uint8_t rgb[3];
    size_t rest, pressed;
    uint8_t *png;
};

/// Settings from the same answer as the displayed panel.
struct cursor_settings {
    uint32_t generation;
    uint64_t first_pose; // first pose whose answer names this generation
    bool covenant;
    float size_deg, smooth_ms, fast_dps, hold_ms, press, release, resume_deg, stick;
};

struct cursor_state {
    uint32_t generation;
    int64_t time, hold_until;
    float uv[2], rest[2];
    bool armed, down, scrolling;
};

struct cursor_frame {
    bool laser;
    float a[3], b[3], size_m;
    struct h2_pointer point;
};

/// One prediction, shared by both eyes and the pose post. Panel fields
/// follow x-h2-panel. The caller passes a zero generation to cancel.
struct cursor_frame cursor_step(struct cursor_state *state, const struct cursor_settings *settings,
                                const float panel[12], const float head[3],
                                const struct h2_hand *hand, const struct h2_pad *pad, int64_t time);

void pointer_step(struct h2_pointer *out, bool *trigger, bool active,
                  const struct h2_hand *hand, float value,
                  const float screen_pos[3], const float screen_quat[4],
                  float width, float height);

/// Hit the displayed eye's full projected image at a fixed depth in LOCAL.
void pointer_eye_step(struct h2_pointer *out, bool *trigger, bool active,
                      const struct h2_hand *hand, float value,
                      const float eye_pos[3], const float eye_quat[4],
                      const float fov[4], float depth);

// ---- the pad's inputs to bits ----

/// A grip or trigger as a button: presses at 0.6, releases at 0.4.
#define PAD_GRIP_PRESS 0.6f
#define PAD_GRIP_RELEASE 0.4f
/// Menu held this long recentres (and sends no Start).
#define PAD_RECENTRE_HOLD_NS 700000000ll

bool pad_hysteresis(bool down, float v);

/// `h2_pad.touch` bits (the host's `input::backend::headset::touch`).
enum {
    PAD_TOUCH_LTRIGGER = 1u << 0, // left index finger on the trigger
    PAD_TOUCH_LTHUMB = 1u << 1,   // left thumb on the stick, thumb rest, X or Y
    PAD_TOUCH_RTRIGGER = 1u << 2,
    PAD_TOUCH_RTHUMB = 1u << 3,   // right thumb on the stick, thumb rest, A or B
};

/// What the controllers say this frame (inactive inputs read 0 / false).
struct pad_in {
    bool a, b, x, y, menu, lclick, rclick;
    float lx, ly, rx, ry, lt, rt, lg, rg;
    bool ltt, lth, rtt, rth; // capacitive touch: left/right trigger, left/right thumb
};

/// Persistent button state across frames.
struct pad_state {
    bool lgrip, rgrip, ltrig, rtrig;
    bool menu, chord, recentred;
    bool left_grip_spent; // the left grip joined a chord: suppressed until released
    int64_t menu_since;
    uint32_t prev; // last frame's held bits, for the edge
};

/// One frame: fills `out` (its `b`, `edge` for this frame alone and the
/// analog values) and returns true on the frame the Menu hold reaches
/// 0.7 s: the app's recentre. `now` is in ns, any steady clock.
bool pad_step(struct pad_state *st, const struct pad_in *in, int64_t now,
              struct h2_pad *out);

#endif
