// The app's own UI on the headset: see ui.h. The menu and the card are one
// 640x640 quad layer standing in the room (LOCAL space, where the head
// looked when it opened), the stats a small quad fixed in the head's space;
// both are RGBA bitmaps ui_draw.c fills, uploaded into OpenXR swapchains the
// way xr.c uploads the HUD canvas. The laser is drawn into the eye passes
// (xr.c's draw_laser); the dot is part of the panel's bitmap, since a quad
// layer composites over the projection layer the laser is drawn in.
#include "ui.h"

#include "app_link.h"
#include "h2quest.h"
#include "ui_draw.h"
#include "view.h"
#include "xrmath.h"

#define XR_USE_PLATFORM_ANDROID 1
#define XR_USE_GRAPHICS_API_OPENGL_ES 1
#define GL_GLEXT_PROTOTYPES 1

#include <EGL/egl.h>
#include <GLES2/gl2ext.h>
#include <android/native_activity.h>
#include <math.h>
#include <openxr/openxr_platform.h>
#include <stdlib.h>
#include <string.h>

// xr.c's laser, drawn into the eye pass in progress.
void draw_laser(const int32_t viewport[4], const float eye_pos[3], const float eye_quat[4],
                const float fov[4], const float a[3], const float b[3], bool on_panel,
                const float hit[3], const float squat[4], float ray_w, float dot_m);

/// The swapchain format: sRGB bytes, straight alpha (the layer says so).
#define UI_FORMAT 0x8C43 // GL_SRGB8_ALPHA8
#define UI_LAYER_FLAGS (XR_COMPOSITION_LAYER_BLEND_TEXTURE_SOURCE_ALPHA_BIT | \
                        XR_COMPOSITION_LAYER_UNPREMULTIPLIED_ALPHA_BIT)
#define UI_IMAGES 4

struct surface {
    XrSwapchain sc;
    GLuint tex[UI_IMAGES];
    unsigned image_gen[UI_IMAGES]; // the content generation each image holds
    uint32_t n;
    int w, h;
    uint8_t *px;      // the bitmap, rows from the top
    uint8_t *flipped; // as GL wants it
    unsigned gen;     // bumped when the bitmap changes
};

static struct surface g_panel, g_stats_surf;

static int surface_make(struct surface *s, XrSession session, int w, int h) {
    XrSwapchainCreateInfo sci = {
        .type = XR_TYPE_SWAPCHAIN_CREATE_INFO,
        .usageFlags = XR_SWAPCHAIN_USAGE_SAMPLED_BIT,
        .format = UI_FORMAT,
        .sampleCount = 1,
        .width = (uint32_t)w,
        .height = (uint32_t)h,
        .faceCount = 1,
        .arraySize = 1,
        .mipCount = 1,
    };
    if (XR_FAILED(xrCreateSwapchain(session, &sci, &s->sc)))
        return -1;
    XrSwapchainImageOpenGLESKHR images[UI_IMAGES];
    for (int i = 0; i < UI_IMAGES; i++)
        images[i] = (XrSwapchainImageOpenGLESKHR){.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR};
    if (XR_FAILED(xrEnumerateSwapchainImages(s->sc, UI_IMAGES, &s->n,
                                             (XrSwapchainImageBaseHeader *)images)))
        return -1;
    for (uint32_t i = 0; i < s->n; i++)
        s->tex[i] = images[i].image;
    s->w = w;
    s->h = h;
    s->px = calloc((size_t)w * h, 4);
    s->flipped = malloc((size_t)w * h * 4);
    s->gen = 1;
    memset(s->image_gen, 0, sizeof s->image_gen);
    return s->px && s->flipped ? 0 : -1;
}

static void surface_free(struct surface *s) {
    free(s->px);
    free(s->flipped);
    *s = (struct surface){0};
}

/// Brings the swapchain's next image up to the bitmap and releases it.
static bool surface_submit(struct surface *s) {
    uint32_t index;
    if (!s->sc || XR_FAILED(xrAcquireSwapchainImage(s->sc, NULL, &index)))
        return false;
    if (XR_FAILED(xrWaitSwapchainImage(s->sc,
            &(XrSwapchainImageWaitInfo){.type = XR_TYPE_SWAPCHAIN_IMAGE_WAIT_INFO,
                                        .timeout = XR_INFINITE_DURATION}))) {
        xrReleaseSwapchainImage(s->sc, NULL);
        return false;
    }
    if (index < UI_IMAGES && s->image_gen[index] != s->gen) {
        size_t row = (size_t)s->w * 4;
        for (int y = 0; y < s->h; y++)
            memcpy(s->flipped + (size_t)y * row, s->px + (size_t)(s->h - 1 - y) * row, row);
        glBindTexture(GL_TEXTURE_2D, s->tex[index]);
        glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, s->w, s->h, GL_RGBA, GL_UNSIGNED_BYTE, s->flipped);
        glBindTexture(GL_TEXTURE_2D, 0);
        s->image_gen[index] = s->gen;
    }
    xrReleaseSwapchainImage(s->sc, NULL);
    return true;
}

// ---- state ----

static struct ui_menu g_menu = {.hover = -1};
static struct ui_stats g_stats;
static struct ui_auto g_auto;
static XrSessionState g_state;
static bool g_focused;

// the menu's panel, in LOCAL
static float g_pos[3], g_quat[4] = {0, 0, 0, 1};
static bool g_placed, g_need_place;
// the card's, in LOCAL
static float g_card_pos[3], g_card_quat[4] = {0, 0, 0, 1};
static bool g_card_placed;
static enum ui_card_kind g_card = UI_CARD_NONE;
static struct ui_link g_link;

static bool g_recenter, g_start;
static unsigned g_link_seq;
static char g_app_error[96];

// the laser of the pointing hand
static bool g_laser;
static float g_laser_a[3], g_laser_b[3], g_laser_hit[3];
static bool g_cursor;
static float g_cursor_u, g_cursor_v;

// what the panel's bitmap was last drawn from, so it is drawn when this changes
static struct {
    struct ui_menu menu;
    enum ui_card_kind card;
    bool cursor;
    enum ui_knock knock;
    int cu, cv;
    unsigned age_s;
    char close[96], error[96];
    bool visible_menu;
} g_drawn;

static void place_ahead(const XrPosef *head, float pos[3], float quat[4], float drop) {
    const float hp[3] = {head->position.x, head->position.y, head->position.z};
    const float hq[4] = {head->orientation.x, head->orientation.y, head->orientation.z,
                         head->orientation.w};
    xm_screen_ahead(hp, hq, UI_PANEL_DISTANCE_M, pos, quat);
    pos[1] -= drop;
}

int ui_init(XrSession session) {
    if (surface_make(&g_panel, session, UI_PANEL_PX, UI_PANEL_PX) ||
        surface_make(&g_stats_surf, session, UI_STATS_W, UI_STATS_H)) {
        LOGE("ui: swapchains failed");
        return -1;
    }
    LOGI("ui: panel %dx%d, stats %dx%d", UI_PANEL_PX, UI_PANEL_PX, UI_STATS_W, UI_STATS_H);
    return 0;
}

void ui_teardown(void) {
    // the swapchains go with the instance
    surface_free(&g_panel);
    surface_free(&g_stats_surf);
    g_state = XR_SESSION_STATE_UNKNOWN;
    memset(&g_drawn, 0, sizeof g_drawn);
    g_link = (struct ui_link){0};
    g_card = UI_CARD_NONE;
}

static void pause_for_user(const char *why) {
    LOGI("ui: pausing the game (%s)", why);
    app_link_send(APP_PAUSE, UI_Q_AUTO, why);
}

void ui_session_state(XrSessionState state) {
    g_state = state;
    g_focused = state == XR_SESSION_STATE_FOCUSED;
    if (state == XR_SESSION_STATE_READY) {
        // a new run: the card and the menu are placed afresh
        g_card_placed = false;
        g_placed = false;
    }
    struct app_link_state st = app_link_state_now();
    struct ui_auto_out out = ui_auto_step(&g_auto, g_focused, stream_connected(),
                                          st.known && st.paused);
    if (out.send_pause)
        pause_for_user(state == XR_SESSION_STATE_VISIBLE ? "focus" : "unmount");
}

bool ui_take_recenter(void) {
    bool r = g_recenter;
    g_recenter = false;
    return r;
}

bool ui_open(void) { return g_menu.open; }

static void act(enum ui_action a) {
    switch (a) {
    case UI_DO_PAUSE: app_link_send(APP_PAUSE, UI_Q_AUTO, "menu"); break;
    case UI_DO_RESUME: app_link_send(APP_RESUME, UI_Q_AUTO, "menu"); break;
    case UI_DO_RECENTER: g_recenter = true; break;
    case UI_DO_RECONNECT: stream_request_reconnect(g_link.opened_ns); break;
    case UI_DO_KNOCK: stream_knock(); break;
    case UI_DO_QUALITY: app_link_send(APP_QUALITY, g_menu.quality, "menu"); break;
    case UI_DO_GAME_MENU:
        // A game Studio holds hides Start from its guest; this request is the
        // one press its pad gate lets through (`POST /app {op: menu}`). A
        // plain game takes the Start edge below, as before.
        g_start = true;
        app_link_send(APP_MENU, UI_Q_AUTO, "menu");
        break;
    case UI_DO_FLAT: app_link_send(APP_FLAT, UI_Q_AUTO, "menu"); break;
    case UI_DO_QUIT:
        LOGI("ui: quit from the menu");
        g.quit = 1;
        if (g.activity)
            ANativeActivity_finish(g.activity);
        break;
    case UI_DO_STATS:
    case UI_NONE:
        break;
    }
}

void ui_frame(const struct ui_frame_in *in) {
    struct h2_pad *pad = in->pad;
    // the game's answers first: what the menu shows follows what it says
    struct app_link_state st = app_link_state_now();
    if (st.seq != g_link_seq) {
        g_link_seq = st.seq;
        snprintf(g_app_error, sizeof g_app_error, "%s", st.error);
        if (st.known) {
            g_menu.game_paused = st.paused;
            g_menu.quality = st.quality;
        }
    }
    uint64_t previous = g_link.opened_ns;
    g_link = stream_link_now();
    bool streaming = g_link.opened_ns != 0;
    g_menu.offline = !streaming;
    if (previous != g_link.opened_ns) {
        g_stats = (struct ui_stats){0};
        g_app_error[0] = 0;
        if (streaming && g_menu.open)
            app_link_send(APP_STATUS, UI_Q_AUTO, "menu");
    }
    g_focused = in->state == XR_SESSION_STATE_FOCUSED;
    struct ui_auto_out au = ui_auto_step(&g_auto, g_focused, streaming, st.known && st.paused);
    if (au.send_pause)
        pause_for_user("focus");
    if (au.open_menu && !g_menu.open) {
        // The user is back and the game is paused: the menu is up, on Resume.
        g_menu.open = true;
        g_need_place = true;
    }

    // The menu: Menu's tap opens and closes it. The tap is the app's, never the game's.
    bool tap = (pad->edge & PAD_START) != 0;
    bool trig[2] = {pad->lt > 0.6f, pad->rt > 0.6f};
    bool was_open = g_menu.open;
    bool on[2] = {false, false};
    float uv[2][2] = {{0, 0}, {0, 0}};
    float ray[2][3][3]; // per hand: a, b, hit
    bool tracked[2] = {false, false};
    g_laser = false;
    if (g_menu.open && g_placed && in->hands) {
        for (int h = 0; h < 2; h++) {
            const struct h2_hand *hand = &in->hands[h];
            if (hand->ok != 3)
                continue;
            tracked[h] = true;
            xm_panel_ray(hand->aim_p, hand->aim_q, g_pos, g_quat, UI_PANEL_M, UI_PANEL_M,
                         ray[h][0], ray[h][1], ray[h][2], &on[h], uv[h]);
        }
    }
    int hand = ui_pick_hand(on, trig);
    // the laser: the hand that points, else the right one, else the left
    int lh = hand >= 0 ? hand : tracked[1] ? 1 : tracked[0] ? 0 : -1;
    if (lh >= 0) {
        memcpy(g_laser_a, ray[lh][0], sizeof g_laser_a);
        memcpy(g_laser_b, ray[lh][1], sizeof g_laser_b);
        memcpy(g_laser_hit, ray[lh][2], sizeof g_laser_hit);
        g_laser = true;
    }
    struct ui_in mi = {.menu_tap = tap, .trigger = trig[0] || trig[1]};
    if (hand >= 0) {
        mi.on_panel = true;
        mi.u = uv[hand][0];
        mi.v = uv[hand][1];
        mi.trigger = trig[hand];
    }
    g_cursor = hand >= 0 && g_menu.open;
    g_cursor_u = mi.u;
    g_cursor_v = mi.v;
    enum ui_action action = ui_step(&g_menu, &mi);
    if (g_menu.open && !was_open) {
        g_need_place = true;
        if (streaming)
            app_link_send(APP_STATUS, UI_Q_AUTO, "menu");
    }
    if (g_need_place && in->head) {
        place_ahead(in->head, g_pos, g_quat, 0.08f);
        g_placed = true;
        g_need_place = false;
    }
    act(action);

    // The game gets nothing while the menu is up, and never the Menu tap.
    if (was_open || g_menu.open || tap)
        memset(pad, 0, sizeof *pad);
    else
        pad->edge &= ~(uint32_t)PAD_START;
    if (g_start) {
        pad->edge |= PAD_START;
        g_start = false;
    }

    // the card: where the head looked when it first showed
    if (action == UI_DO_RECENTER || action == UI_DO_KNOCK || action == UI_DO_RECONNECT)
        g_card_placed = false;
    g_card = ui_card_pick(&g_link, view_now_ms());
    if (g_card == UI_CARD_NONE)
        g_card_placed = false;
    else if (!g_card_placed && in->head) {
        place_ahead(in->head, g_card_pos, g_card_quat, 0.08f);
        g_card_placed = true;
    }
}

void ui_note_picture(const struct render_record *rec, XrTime display_time) {
    if (!rec || !g_menu.stats_on || !g_link.shown_ns)
        return;
    float latency = (float)((double)(display_time - rec->time_ns) / 1e6);
    ui_stats_note(&g_stats, view_now_ms(), rec->frame_id, latency, codec_last_decode_ms(),
                  stream_bytes_total());
}

void ui_draw_lasers(const int32_t viewport[4], const float eye_pos[3], const float eye_quat[4],
                    const float fov[4]) {
    if (!g_menu.open || !g_laser || !g_placed)
        return;
    // no dot here: the panel's bitmap carries it
    draw_laser(viewport, eye_pos, eye_quat, fov, g_laser_a, g_laser_b, false, g_laser_hit, g_quat,
               0.004f, 0.0f);
}

static struct ui_status status_now(void) {
    return (struct ui_status){
        .card = g_card,
        .knock = g_link.knock,
        .age_s = (unsigned)(ui_link_age_ms(&g_link, view_now_ms()) / 1000),
        .last_close = g_link.last_close,
        .app_error = g_app_error,
    };
}

/// Redraws the panel's bitmap when what it shows has changed.
static void panel_refresh(bool menu) {
    struct ui_status s = status_now();
    int cu = (int)(g_cursor_u * UI_PANEL_PX), cv = (int)(g_cursor_v * UI_PANEL_PX);
    bool cursor = menu && g_cursor;
    unsigned age_s = menu ? 0 : s.age_s;
    if (g_drawn.visible_menu == menu && !memcmp(&g_drawn.menu, &g_menu, sizeof g_menu) &&
        g_drawn.card == g_card && g_drawn.cursor == cursor && g_drawn.knock == s.knock &&
        g_drawn.cu == cu && g_drawn.cv == cv && g_drawn.age_s == age_s &&
        !strncmp(g_drawn.close, s.last_close, sizeof g_drawn.close) &&
        !strncmp(g_drawn.error, s.app_error, sizeof g_drawn.error))
        return;
    memset(&g_drawn, 0, sizeof g_drawn);
    g_drawn.visible_menu = menu;
    g_drawn.menu = g_menu;
    g_drawn.card = g_card;
    g_drawn.cursor = cursor;
    g_drawn.knock = s.knock;
    g_drawn.cu = cu;
    g_drawn.cv = cv;
    g_drawn.age_s = age_s;
    snprintf(g_drawn.close, sizeof g_drawn.close, "%s", s.last_close);
    snprintf(g_drawn.error, sizeof g_drawn.error, "%s", s.app_error);
    struct ui_canvas c = {g_panel.px, g_panel.w, g_panel.h};
    if (menu)
        ui_draw_menu(&c, &g_menu, &s, cursor, g_cursor_u, g_cursor_v);
    else
        ui_draw_card(&c, &s);
    g_panel.gen++;
}

static XrCompositionLayerQuad g_panel_layer, g_stats_layer;

uint32_t ui_layers(const XrCompositionLayerBaseHeader **out, uint32_t cap, XrSpace local,
                   XrSpace view) {
    uint32_t n = 0;
    bool menu = g_menu.open && g_placed;
    bool card = !menu && g_card != UI_CARD_NONE && g_card_placed;
    if ((menu || card) && g_panel.sc && n < cap) {
        panel_refresh(menu);
        if (surface_submit(&g_panel)) {
            const float *p = menu ? g_pos : g_card_pos;
            const float *q = menu ? g_quat : g_card_quat;
            g_panel_layer = (XrCompositionLayerQuad){
                .type = XR_TYPE_COMPOSITION_LAYER_QUAD,
                .layerFlags = UI_LAYER_FLAGS,
                .space = local,
                .eyeVisibility = XR_EYE_VISIBILITY_BOTH,
                .subImage = {.swapchain = g_panel.sc,
                             .imageRect = {{0, 0}, {UI_PANEL_PX, UI_PANEL_PX}},
                             .imageArrayIndex = 0},
                .pose = {{q[0], q[1], q[2], q[3]}, {p[0], p[1], p[2]}},
                .size = {UI_PANEL_M, UI_PANEL_M},
            };
            out[n++] = (XrCompositionLayerBaseHeader *)&g_panel_layer;
        }
    }
    if (g_menu.stats_on && g_card == UI_CARD_NONE && g_stats_surf.sc && n < cap) {
        struct ui_canvas c = {g_stats_surf.px, g_stats_surf.w, g_stats_surf.h};
        static struct ui_stats drawn;
        if (memcmp(&drawn, &g_stats, sizeof drawn) || g_stats_surf.gen == 1) {
            ui_draw_stats(&c, &g_stats);
            drawn = g_stats;
            g_stats_surf.gen++;
        }
        if (surface_submit(&g_stats_surf)) {
            g_stats_layer = (XrCompositionLayerQuad){
                .type = XR_TYPE_COMPOSITION_LAYER_QUAD,
                .layerFlags = UI_LAYER_FLAGS,
                .space = view,
                .eyeVisibility = XR_EYE_VISIBILITY_BOTH,
                .subImage = {.swapchain = g_stats_surf.sc,
                             .imageRect = {{0, 0}, {UI_STATS_W, UI_STATS_H}},
                             .imageArrayIndex = 0},
                .pose = {{0, 0, 0, 1}, {0.0f, -0.30f, -0.9f}},
                .size = {UI_STATS_M_W, UI_STATS_M_W * UI_STATS_H / UI_STATS_W},
            };
            out[n++] = (XrCompositionLayerBaseHeader *)&g_stats_layer;
        }
    }
    return n;
}

void ui_on_exit(void) {
    struct app_link_state st = app_link_state_now();
    if (!stream_connected() || (st.known && st.paused))
        return;
    LOGI("ui: the app is leaving: pausing the game");
    app_link_send_now(APP_PAUSE, "quit", 400);
}
