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

/// Takes one answer in. The game puts the panel and the rumble on the answer
/// to an immersive sample only; the answer to a bare eyes-ack POST carries
/// neither, so it must not clear them: it would drop the panel for a frame
/// (the screen falls back to the head-ahead position, the laser vanishes and
/// the pointer's place changes) at every ack that lands between two samples.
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
    st->panel_valid = panel_valid;
    if (panel_valid) memcpy(st->panel, panel, sizeof st->panel);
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

#endif
