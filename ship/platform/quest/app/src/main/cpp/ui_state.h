// The app's own menu, as numbers and state machines free of OpenXR and GL,
// so the host builds and tests them (ship/platform/quest/test/ui_test.c):
// the rows and where they are on the panel, the hit test, what a press does,
// when the game is paused for the user, which card shows without a stream and
// the stats window. The drawing is ui_draw.c; the headset glue is ui.c.
// docs/extensions/game/vr-head-look.md, "The app's own menu".
#ifndef H2QUEST_UI_STATE_H
#define H2QUEST_UI_STATE_H

#include "ui_link.h"

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

// ---- the panel ----

/// The panel's texture and its size standing in the room. The texture is
/// Halo 2's Quick Options screen cropped to its panel, 604 by 410 of the
/// game's 640 by 480 units, two pixels a unit; the dialog cards are the
/// 604 by 314 large dialog drawn in the middle of it. ui_draw.c, "Where the
/// numbers come from".
#ifndef UI_U
#define UI_U 2
#endif
#define UI_PANEL_W (604 * UI_U)
#define UI_PANEL_H (410 * UI_U)
#define UI_PANEL_M_W 1.20f
#define UI_PANEL_M_H (UI_PANEL_M_W * UI_PANEL_H / UI_PANEL_W)
#define UI_PANEL_DISTANCE_M 1.4f

enum ui_row {
    UI_ROW_PAUSE,
    UI_ROW_RECENTER,
    UI_ROW_RECONNECT,
    UI_ROW_STATS,
    UI_ROW_QUALITY,
    UI_ROW_GAME_MENU,
    UI_ROW_FLAT,
    UI_ROW_QUIT,
    UI_ROW_COUNT
};

/// Rows in texture pixels: Quick Options' list, skin 2 (setting_lists): rows
/// from (-254, 87), 26 units each, the lit bar `hilite` 12 left of the item
/// and 4 above it; the screen's panel is 604 wide from x -273, 205 down from
/// y 205 (so a unit's x is 273 more, its y 205 less).
#define UI_ROW_X ((273 - 254 - 12) * UI_U)
#define UI_ROW_W ((604 - 2 * (273 - 254 - 12)) * UI_U)
// The anchor is the row's bottom left (y up), so the bar spans y 83 to 109 and
// its top is 205 - 109 = 96 units down; the item top is 4 units under that.
#define UI_ROW_TOP ((205 - (87 + 22) + 4) * UI_U)
#define UI_ROW_H (26 * UI_U - 2)
#define UI_ROW_STEP (26 * UI_U)

/// The row under a point of the panel, `u` and `v` 0..1 from its top left;
/// -1 between rows or off the panel.
static inline int ui_hit(float u, float v) {
    if (!(u >= 0.0f && u < 1.0f && v >= 0.0f && v < 1.0f))
        return -1;
    float x = u * UI_PANEL_W, y = v * UI_PANEL_H;
    if (x < UI_ROW_X || x >= UI_ROW_X + UI_ROW_W)
        return -1;
    for (int i = 0; i < UI_ROW_COUNT; i++) {
        float top = (float)(UI_ROW_TOP - 4 * UI_U + i * UI_ROW_STEP); // the bar starts 4 units above the item
        if (y >= top && y < top + UI_ROW_H)
            return i;
    }
    return -1;
}

/// The pointing hand: the one whose ray is on the panel, the one holding its
/// trigger when both are, else the right. -1 when neither is on the panel.
static inline int ui_pick_hand(const bool on_panel[2], const bool trigger[2]) {
    if (on_panel[0] && on_panel[1])
        return trigger[0] && !trigger[1] ? 0 : 1;
    if (on_panel[1]) return 1;
    if (on_panel[0]) return 0;
    return -1;
}

// ---- the menu ----

enum ui_quality { UI_Q_AUTO, UI_Q_SHARP, UI_Q_FAST, UI_Q_COUNT };

static inline const char *ui_quality_name(enum ui_quality q) {
    static const char *const names[UI_Q_COUNT] = {"auto", "sharp", "fast"};
    return q >= 0 && q < UI_Q_COUNT ? names[q] : "auto";
}

/// Parses the game's answer's quality word; auto for any other.
static inline enum ui_quality ui_quality_parse(const char *s) {
    for (int q = 0; q < UI_Q_COUNT; q++)
        if (s && !strcmp(s, ui_quality_name((enum ui_quality)q)))
            return (enum ui_quality)q;
    return UI_Q_AUTO;
}

enum ui_action {
    UI_NONE,
    UI_DO_PAUSE,
    UI_DO_RESUME,
    UI_DO_RECENTER,
    UI_DO_RECONNECT,
    UI_DO_KNOCK,
    UI_DO_STATS, // toggled in the menu already; for the log
    UI_DO_QUALITY,
    UI_DO_GAME_MENU,
    UI_DO_FLAT,
    UI_DO_QUIT
};

struct ui_menu {
    bool open;
    int hover; // the row under the pointing hand, -1 none
    bool stats_on;
    enum ui_quality quality;
    bool offline;     // only local controls and an explicit knock are available
    bool game_paused; // the game's own answer, or the press' guess until it comes
    bool pressed;     // the pointing hand's trigger last frame
};

/// What one frame brings to the menu.
struct ui_in {
    bool menu_tap;    // the Menu button released before the recentre hold
    bool on_panel;    // the pointing hand's ray lands on the panel
    float u, v;       // where, 0..1 from the top left
    bool trigger;     // the pointing hand's trigger held
};

static inline bool ui_row_enabled(const struct ui_menu *m, int row) {
    return !m->offline || row == UI_ROW_RECENTER || row == UI_ROW_RECONNECT ||
           row == UI_ROW_STATS || row == UI_ROW_QUIT;
}

/// One frame: Menu opens and closes; a trigger press over a row does the
/// row. Returns what to do, or UI_NONE. The menu's own state (hover, stats,
/// quality, the guessed pause) is already changed.
static inline enum ui_action ui_step(struct ui_menu *m, const struct ui_in *in) {
    if (in->menu_tap) {
        m->open = !m->open;
        m->hover = -1;
        m->pressed = in->trigger; // a trigger held through the open is not a press
        return UI_NONE;
    }
    if (!m->open) {
        m->hover = -1;
        m->pressed = false;
        return UI_NONE;
    }
    m->hover = in->on_panel ? ui_hit(in->u, in->v) : -1;
    if (!ui_row_enabled(m, m->hover))
        m->hover = -1;
    bool press = in->trigger && !m->pressed;
    m->pressed = in->trigger;
    if (!press || m->hover < 0)
        return UI_NONE;
    switch ((enum ui_row)m->hover) {
    case UI_ROW_PAUSE:
        m->game_paused = !m->game_paused;
        return m->game_paused ? UI_DO_PAUSE : UI_DO_RESUME;
    case UI_ROW_RECENTER:
        m->open = false;
        return UI_DO_RECENTER;
    case UI_ROW_RECONNECT:
        if (m->offline) {
            m->open = false; // show the result on the card
            return UI_DO_KNOCK;
        }
        return UI_DO_RECONNECT;
    case UI_ROW_STATS:
        m->stats_on = !m->stats_on;
        return UI_DO_STATS;
    case UI_ROW_QUALITY:
        m->quality = (enum ui_quality)((m->quality + 1) % UI_Q_COUNT);
        return UI_DO_QUALITY;
    case UI_ROW_GAME_MENU:
        m->open = false;
        return UI_DO_GAME_MENU;
    case UI_ROW_FLAT:
        m->open = false;
        return UI_DO_FLAT;
    case UI_ROW_QUIT:
        return UI_DO_QUIT;
    default:
        return UI_NONE;
    }
}

/// A row's text, upper case (the font has no lower case).
static inline void ui_row_label(const struct ui_menu *m, int row, char *out, size_t cap) {
    switch ((enum ui_row)row) {
    case UI_ROW_PAUSE: snprintf(out, cap, "%s", m->game_paused ? "Resume game" : "Pause game"); break;
    case UI_ROW_RECENTER: snprintf(out, cap, "Recenter"); break;
    case UI_ROW_RECONNECT:
        snprintf(out, cap, "%s", m->offline ? "Ask to switch to VR" : "Reconnect");
        break;
    case UI_ROW_STATS: snprintf(out, cap, "Stats: %s", m->stats_on ? "On" : "Off"); break;
    case UI_ROW_QUALITY: {
        static const char *const names[UI_Q_COUNT] = {"Auto", "Sharp", "Fast"};
        snprintf(out, cap, "Quality: %s", names[m->quality % UI_Q_COUNT]);
        break;
    }
    case UI_ROW_GAME_MENU: snprintf(out, cap, "Game menu"); break;
    case UI_ROW_FLAT: snprintf(out, cap, "Back to flat screen"); break;
    case UI_ROW_QUIT: snprintf(out, cap, "Quit app"); break;
    default: if (cap) out[0] = 0; break;
    }
}

// ---- pausing for the user ----

/// What the pause decision looks at each frame.
struct ui_auto {
    bool sent;      // a pause went out since the headset last had focus
    bool unfocused; // the session was not focused at the last look
};

struct ui_auto_out {
    bool send_pause;
    bool open_menu; // the user is back: the menu is up, on Resume
};

/// The headset taken off or the app out of focus pauses the game once; the
/// game is never resumed here: coming back opens the menu on Resume, and the
/// user's own press does the rest. `game_paused` is the game's answer;
/// `streaming` is a live /eyes connection (without one there is nothing to pause).
static inline struct ui_auto_out ui_auto_step(struct ui_auto *a, bool focused,
                                              bool streaming, bool game_paused) {
    struct ui_auto_out out = {0};
    if (!focused) {
        if (streaming && !game_paused && !a->sent) {
            a->sent = true;
            out.send_pause = true;
        }
        a->unfocused = true;
        return out;
    }
    if (a->unfocused && a->sent && game_paused)
        out.open_menu = true;
    a->unfocused = false;
    a->sent = false;
    return out;
}

// ---- stats ----

/// Once a second: pictures per second, the pose's age when the picture is
/// shown (one way: head to eye), the decoder's time and the stream's rate.
struct ui_stats {
    uint64_t win_ms;        // when the window began
    uint64_t last_frame_id; // newest picture counted
    unsigned frames;
    uint64_t bytes_at_win;
    // the last closed window
    float fps, mbps;
    // the newest picture
    float latency_ms, decode_ms;
    bool valid;
};

#define UI_STATS_WINDOW_MS 1000

/// One XR frame's picture. `frame_id` repeats while the same picture is
/// retained; only new ones count toward fps.
static inline void ui_stats_note(struct ui_stats *s, uint64_t now_ms, uint64_t frame_id,
                                 float latency_ms, float decode_ms, uint64_t bytes_total) {
    if (s->win_ms == 0) {
        s->win_ms = now_ms;
        s->bytes_at_win = bytes_total;
    }
    if (frame_id != s->last_frame_id) {
        s->last_frame_id = frame_id;
        s->frames++;
        s->latency_ms = latency_ms;
        s->decode_ms = decode_ms;
    }
    uint64_t span = now_ms - s->win_ms;
    if (span >= UI_STATS_WINDOW_MS) {
        s->fps = (float)s->frames * 1000.0f / (float)span;
        s->mbps = (float)(bytes_total - s->bytes_at_win) * 8.0f / 1000.0f / (float)span;
        s->valid = true;
        s->frames = 0;
        s->win_ms = now_ms;
        s->bytes_at_win = bytes_total;
    }
}

#endif
