// Standalone screen placement, shared by loading cards and the local game.
// Keep the same LOCAL anchor across guest frame and focus changes.
#ifndef H2QUEST_GAME_SCREEN_H
#define H2QUEST_GAME_SCREEN_H

#include "pose.h"
#include "xrmath.h"

#include <math.h>

struct game_screen {
    float position[3], orientation[4];
    bool placed, pending;
    bool adjusting, stick_used;
    int size_step;
    uint32_t retry_buttons;
};

// The Menu hold is a single pulse. Remember it if the headset temporarily
// has no pose. Keep displaying the old anchor until a valid pose arrives.
static inline bool game_screen_place(struct game_screen *screen, bool recenter,
                                     const float *position, const float *orientation) {
    screen->pending |= recenter;
    if (screen->placed && !screen->pending) return true;
    if (!position || !orientation) return screen->placed;
    for (int i = 0; i < 3; ++i)
        if (!isfinite(position[i])) return screen->placed;
    float norm = 0;
    for (int i = 0; i < 4; ++i) norm += orientation[i] * orientation[i];
    if (!(norm > 0.99f && norm < 1.01f)) return screen->placed;
    xm_screen_ahead(position, orientation, 2.4f, screen->position, screen->orientation);
    screen->placed = true;
    screen->pending = false;
    return true;
}

// A Menu hold recentres once, then the right stick changes the angular
// size in steps. Wait for the stick to spring back after release so the
// same movement cannot also move the guest camera. Holding Menu with the
// left grip still goes through as Back.
static inline void game_screen_input(struct game_screen *screen, bool menu,
                                     bool recenter, struct h2_pad *pad) {
    // A held Retry must not also confirm the first menu item.
    screen->retry_buttons &= pad->b;
    pad->edge &= ~screen->retry_buttons;
    pad->b &= ~screen->retry_buttons;
    if (!menu) screen->adjusting = false;
    if (recenter) screen->adjusting = true;
    if (fabsf(pad->ry) < 0.35f && fabsf(pad->rx) < 0.35f)
        screen->stick_used = false;
    if (screen->adjusting && !screen->stick_used &&
        fabsf(pad->ry) >= 0.7f && fabsf(pad->ry) > fabsf(pad->rx)) {
        if (pad->ry > 0 && screen->size_step < 2) ++screen->size_step;
        if (pad->ry < 0 && screen->size_step > -2) --screen->size_step;
        screen->stick_used = true;
    }
    if (menu || screen->stick_used) pad->rx = pad->ry = 0;
}

// At 2.4 m, five sizes span roughly 56 to 82 degrees horizontally.
// The same scale applies to the whole layer, keeping the content uncropped.
static inline float game_screen_width(const struct game_screen *screen) {
    return 3.36f + 0.40f * screen->size_step;
}

// A player holding just one controller can retry a transfer, or leave
// the failure screen. Closing takes precedence if both buttons are down.
enum game_card_action { GAME_WAIT, GAME_RETRY, GAME_QUIT };
static inline enum game_card_action game_card_input(bool focused, bool retry, uint32_t edge) {
    if (!focused) return GAME_WAIT;
    if (edge & (PAD_B | PAD_Y)) return GAME_QUIT;
    if (retry && (edge & (PAD_A | PAD_X))) return GAME_RETRY;
    return GAME_WAIT;
}

#endif
