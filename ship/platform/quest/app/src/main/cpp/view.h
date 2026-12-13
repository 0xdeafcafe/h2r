#ifndef H2QUEST_VIEW_H
#define H2QUEST_VIEW_H

// What the headset shows this frame: the immersive picture, the flat screen
// (a menu panel or a cutscene screen) or nothing yet. A pure function of what
// the render loop knows, so the choice is the same on every return to the
// app and can be tested on the host (ship/platform/quest/test/view_test.c).
//
// The rules (docs/extensions/game/vr-menu-panel.md, "Coming back"):
//  - A latched picture whose record says immersive is shown immersive.
//  - A latched flat picture is shown flat only once the game has answered a
//    pose of this run, or has placed a panel, or VIEW_SETTLE_MS have gone by.
//    Until then the flat picture is the game's own frame from before it had
//    the head again, and showing it is the 2D screen on a return.
//  - With no picture at all nothing is drawn (black), never the screen.
//  - A panel counts only while the newest answer is recent: the answer that
//    says a menu is open or a cutscene plays.

#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <time.h>

/// Milliseconds on the monotonic clock, never 0.
static inline uint64_t view_now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000u + (uint64_t)ts.tv_nsec / 1000000u + 1u;
}

/// How long a flat picture waits for the game's first answer of a run before
/// it is shown anyway (a game that is not answering poses at all).
#define VIEW_SETTLE_MS 2000
/// How old the newest answer's panel may be and still count.
#define VIEW_PANEL_FRESH_MS 500

enum view_kind {
    VIEW_WAIT,      // nothing yet: an empty frame
    VIEW_FLOATING,  // the flat screen: the menu panel, a cutscene, the screen
    VIEW_IMMERSIVE, // the immersive picture
};

struct view_in {
    bool have_record;   // a picture is latched with its record
    bool record_immersive; // that record's mode is immersive
    bool answered;      // the newest pose answer was accepted
    bool panel_fresh;   // the newest answer named a panel, recently
    uint64_t waited_ms; // since this run's session began
};

static inline enum view_kind view_choose(const struct view_in *in) {
    if (!in->have_record)
        return VIEW_WAIT;
    if (in->record_immersive)
        return VIEW_IMMERSIVE;
    if (!in->answered && !in->panel_fresh && in->waited_ms < VIEW_SETTLE_MS)
        return VIEW_WAIT;
    return VIEW_FLOATING;
}

/// An XR session can restart without restarting the decoder. Posed
/// records from the previous session must never restore its world space.
/// Unposed loading pictures can return after the usual settle window.
static inline bool view_record_current(uint64_t pose_id, uint64_t previous_pose_id,
                                       uint64_t waited_ms) {
    if (!previous_pose_id) return true;
    return pose_id ? pose_id > previous_pose_id : waited_ms >= VIEW_SETTLE_MS;
}

/// Whether an answer taken at `at_ms` still counts at `now_ms`; never one
/// from the future or from before any answer (`at_ms` 0).
static inline bool view_panel_fresh(uint64_t now_ms, uint64_t at_ms) {
    return at_ms != 0 && now_ms >= at_ms && now_ms - at_ms <= VIEW_PANEL_FRESH_MS;
}

/// What the newest pose answers said, kept by the pose poster (stream.c).
struct answer_state {
    bool answered;       // the newest answer was accepted
    bool panel_valid;    // the newest sample's answer named a panel
    float panel[12];     // that panel (`x-h2-panel`)
    uint64_t panel_at_ms; // when that answer came, 0 for none
    uint16_t rumble[2];  // the newest sample's `x-h2-rumble`
};

/// All twelve header fields must form one usable, rigid panel. sscanf
/// accepts infinities and NaNs, which must never reach the eye matrices.
static inline bool view_panel_valid(const float p[12]) {
    for (int i = 0; i < 12; ++i)
        if (!isfinite(p[i])) return false;
    float norm = p[3] * p[3] + p[4] * p[4] + p[5] * p[5] + p[6] * p[6];
    return fabsf(norm - 1.0f) < 0.001f && p[7] > 0 && p[8] > 0 &&
           p[9] >= 0 && p[10] >= 0 && (p[11] == 0 || p[11] == 1);
}

/// Takes one answer in. The game puts the panel and the rumble on the answer
/// to an immersive sample only; the answer to a POST with no sample carries
/// neither, so it must not clear them: it would drop the panel for a frame
/// (the screen falls back to the head-ahead position, the laser vanishes and
/// the pointer's place changes) at every such POST between two samples.
/// A rejected answer clears all.
static inline void answer_apply(struct answer_state *st, bool accepted,
                                bool carried_sample, bool panel_valid,
                                const float panel[12], const uint16_t rumble[2],
                                uint64_t now_ms) {
    st->answered = accepted;
    if (!accepted) {
        st->panel_valid = false;
        st->panel_at_ms = 0;
        st->rumble[0] = st->rumble[1] = 0;
        return;
    }
    if (!carried_sample)
        return;
    st->panel_valid = panel_valid && view_panel_valid(panel);
    if (st->panel_valid) memcpy(st->panel, panel, sizeof st->panel);
    st->panel_at_ms = now_ms;
    st->rumble[0] = rumble[0];
    st->rumble[1] = rumble[1];
}

/// How long a flat frame keeps the panel the game last named once the answers
/// stop naming one. The frames drawn flat just before a cutscene or menu ends
/// are still in flight when the answer drops its panel; they stay where they
/// were instead of jumping to the screen's own place for a few frames.
#define VIEW_PANEL_LINGER_MS 400

/// Whether a flat frame stands on a panel: a fresh one, or the last one the
/// game named within VIEW_PANEL_LINGER_MS (`last_ms` 0: none yet).
static inline bool view_panel_stands(bool fresh, uint64_t now_ms, uint64_t last_ms) {
    if (fresh)
        return true;
    return last_ms != 0 && now_ms >= last_ms && now_ms - last_ms <= VIEW_PANEL_LINGER_MS;
}

/// Presentation state belongs to a single XR session. Only a panel that
/// actually carried a flat picture can linger. Its geometry can outlive
/// the host's answer, but its pointer and laser cannot.
struct view_panel {
    float data[12];
    uint64_t last_ms, frame_id;
    bool interactive;
};

static inline bool view_panel_step(struct view_panel *p, enum view_kind view,
                                   uint64_t frame_id, uint64_t now_ms,
                                   const float *fresh) {
    p->interactive = false;
    if (view == VIEW_IMMERSIVE) p->last_ms = 0;
    if (view != VIEW_FLOATING) return false;
    bool linger = view_panel_stands(false, now_ms, p->last_ms);
    // The answer can switch from menu to cinema (or back) ahead of the
    // decoder. Don't enlarge a frozen menu or put a ray on the last shot.
    if (fresh && linger && frame_id == p->frame_id &&
        (fresh[9] > 0) != (p->data[9] > 0))
        return true;
    if (!fresh) {
        if (linger) p->frame_id = frame_id;
        return linger;
    }
    memcpy(p->data, fresh, sizeof p->data);
    p->last_ms = now_ms;
    p->frame_id = frame_id;
    p->interactive = p->data[9] > 0;
    return true;
}

/// On a recenter, preserve the panel's apparent size until the host
/// answers in the new space. The upright orientation is a yaw quaternion.
static inline void view_panel_recenter(struct view_panel *p, const float old_head[3],
                                       const float new_head[3], const float yaw[4]) {
    if (!p->last_ms) return;
    float d = hypotf(p->data[0] - old_head[0], p->data[2] - old_head[2]);
    p->interactive = false;
    if (!isfinite(d) || d <= 0.05f || !isfinite(old_head[1])) {
        p->last_ms = 0;
        return;
    }
    p->data[0] = new_head[0] - 2.0f * yaw[1] * yaw[3] * d;
    p->data[1] += new_head[1] - old_head[1];
    p->data[2] = new_head[2] - (1.0f - 2.0f * yaw[1] * yaw[1]) * d;
    memcpy(p->data + 3, yaw, sizeof(float) * 4);
}

/// Both lenses must see the same physical rectangle. A foveated atlas
/// can pack extra insets beside the eyes, and compress each axis by a
/// different factor. Only the base eye's drawn extent sizes the screen.
static inline bool view_eye_rect(const uint16_t r[4], unsigned pw, unsigned ph) {
    return r[2] && r[3] && (unsigned)r[0] + r[2] <= pw && (unsigned)r[1] + r[3] <= ph;
}

static inline float view_screen_aspect(const uint16_t rect[4], unsigned pw, unsigned ph,
                                       float scale_x, float scale_y) {
    if (view_eye_rect(rect, pw, ph))
        return ((float)rect[2] * scale_x) / ((float)rect[3] * scale_y);
    return pw && ph ? (float)pw / (2.0f * (float)ph) : 1.0f;
}

#endif
