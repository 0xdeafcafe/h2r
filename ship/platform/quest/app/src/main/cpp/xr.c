// The OpenXR session: a passthrough room with the game on a floating
// screen, one eye per lens sampling its half of the side-by-side frame,
// and the head's motion posted to the game every frame.
//
// The loader is the vendored Khronos one; on the Quest it finds the
// runtime's service. The GL binding is the ES extension; the swapchain
// images come back as EGLImages wrapped into textures.
#include "h2quest.h"
#include "xrmath.h"
#include "view.h"
#include "ui.h"
#ifdef H2QUEST_GAME
#include "quest_game.h"
#endif

// The platform header declares the Android loader binding and the ES
// graphics types only under these; the OES image-target entry point
// comes with GL_GLEXT_PROTOTYPES. The passthrough calls are extension
// functions: they resolve off the instance, not at link time.
#define XR_USE_PLATFORM_ANDROID 1
#define XR_USE_GRAPHICS_API_OPENGL_ES 1
#define GL_GLEXT_PROTOTYPES 1

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES2/gl2ext.h>
#include <math.h>
#include <openxr/openxr.h>
#include "hud_layer.h"
#include <openxr/openxr_platform.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static PFN_xrCreatePassthroughFB xrCreatePassthroughFB_fn;
static PFN_xrCreatePassthroughLayerFB xrCreatePassthroughLayerFB_fn;
// XR_FB_display_refresh_rate, when the runtime has it: the stream is made
// at 30 Hz ticks, which 90 Hz shows three times each and 72 Hz does not
// divide, so ask for 90 by name (72 when 90 is not listed).
static PFN_xrEnumerateDisplayRefreshRatesFB xrEnumerateDisplayRefreshRatesFB_fn;
static PFN_xrGetDisplayRefreshRateFB xrGetDisplayRefreshRateFB_fn;
static PFN_xrRequestDisplayRefreshRateFB xrRequestDisplayRefreshRateFB_fn;

// The loader exports this; its header prototype hides behind the
// extension-prototypes gate, so it is spelled here.
XRAPI_ATTR XrResult XRAPI_CALL
xrInitializeLoaderKHR(const XrLoaderInitInfoBaseHeaderKHR *loader_init);

// the pieces gl.c owns
int gl_init(void);
void gl_teardown(void);
EGLDisplay gl_display(void);
EGLContext gl_context(void);
GLuint gl_texture(void);
void gl_use_program(void);
void gl_blit_eye(const int32_t viewport[4], const uint16_t rect[4],
                 unsigned pic_w, unsigned pic_h, const float tex_matrix[16],
                 const struct fov_axis fov[2], const struct eye_inset *inset);
void gl_draw_eye(const int32_t viewport[4], const float pos[3],
                 const float quat[4], const float fov[4], float near_z,
                 float far_z, const float screen_pos[3],
                 const float screen_quat[4], float width, float height,
                 const float rect[4], unsigned pic_w, unsigned pic_h,
                 const float tex_matrix[16], const struct fov_axis warp[2],
                 const struct eye_inset *inset);
void gl_draw_solid(const int32_t viewport[4], const float pos[3],
                   const float quat[4], const float fov[4], float near_z,
                   float far_z, const mat4 model, const float rgba[4], bool disc);

static XrInstance g_instance;
static XrSession g_session;
static XrSpace g_local;
static XrSpace g_view; // the head, located in g_local every frame

#ifndef H2QUEST_GAME
// Immersive pose: the sample id, the recentre epoch and its origin.
// The game applies the inverse of the origin; the app only reports it.
static uint64_t g_pose_id;
static uint32_t g_epoch;
static float g_origin_yaw;
static float g_origin_p[3];
static XrSwapchain g_swapchain;
static uint32_t g_swap_w, g_swap_h;
static GLuint g_framebuffer;
#endif
static XrActionSet g_actions;
// Controllers: [0] left, [1] right wherever an action has a subaction path.
static XrPath g_hand_path[2];
static XrAction g_trigger_touch, g_thumb_touch;
static XrAction g_grip_pose, g_aim_pose, g_trigger_v, g_squeeze_v, g_stick_v,
    g_stick_click, g_btn_a, g_btn_b, g_btn_x, g_btn_y, g_btn_menu, g_haptic;
static XrSpace g_grip_space[2], g_aim_space[2];
static struct pad_state g_pad_state;
static bool g_buzzing[2];
static XrSessionState g_state;

#ifndef H2QUEST_GAME
// the swapchain's images, each an EGLImage wrapped into a texture the
// frame renders into
static GLuint g_image_textures[3];
static uint32_t g_image_count;

// The HUD layer's swapchain: the 1280x960 canvas of the latched picture
// (codec_latched_hud), shown as a quad in VIEW space. The swapchain
// rotates through its images, so each remembers which canvas generation
// it holds and takes the whole canvas again when it is behind.
#define HUD_IMAGES 4
static XrSwapchain g_hud_swapchain;
static GLuint g_hud_textures[HUD_IMAGES];
static uint32_t g_hud_image_count;
static unsigned g_hud_image_gen[HUD_IMAGES]; // 0: never filled
static unsigned g_hud_gen = 1;               // bumped when the canvas changes
static uint8_t *g_hud_flipped;               // the canvas bottom-up, for GL

_Static_assert(HUD_LAYER_BLEND_SOURCE_ALPHA == XR_COMPOSITION_LAYER_BLEND_TEXTURE_SOURCE_ALPHA_BIT,
               "hud_layer.h flag");
_Static_assert(HUD_LAYER_UNPREMULTIPLIED == XR_COMPOSITION_LAYER_UNPREMULTIPLIED_ALPHA_BIT,
               "hud_layer.h flag");
_Static_assert(HUD_SWAPCHAIN_GL_FORMAT == GL_SRGB8_ALPHA8, "hud_layer.h format");

// passthrough, when the runtime has it
static bool g_passthrough_on;
static XrPassthroughFB g_passthrough;
static XrPassthroughLayerFB g_passthrough_layer;

static float g_screen_pos[3] = {0.0f, 1.55f, -2.4f};
static float g_screen_quat[4] = {0, 0, 0, 1};
// 3.36 m wide at 2.4 m spans 70 degrees, the game camera's horizontal
// field of view: the picture keeps the angles it was drawn with, so the
// stereo pair's depth reads true (at 2.4 m wide it was small and flat).
static float g_screen_width = 3.36f;
#endif
static XrEnvironmentBlendMode g_blend = XR_ENVIRONMENT_BLEND_MODE_OPAQUE;

static const char *xrstr(XrResult r) {
    static char buf[64]; // one caller thread; outlives the log line
    xrResultToString(g_instance, r, buf);
    return buf;
}

#define CHK(call)                                                             \
    do {                                                                      \
        XrResult r_ = (call);                                                 \
        if (r_ != XR_SUCCESS) {                                               \
            LOGE("%s: %d %s", #call, (int)r_, xrstr(r_));                     \
            return -1;                                                        \
        }                                                                     \
    } while (0)

static const struct {
    const char *path;
    const char *extension;
} touch_profiles[] = {
    {"/interaction_profiles/oculus/touch_controller", NULL},
    {"/interaction_profiles/meta/touch_controller_plus", XR_META_TOUCH_CONTROLLER_PLUS_EXTENSION_NAME},
    {"/interaction_profiles/facebook/touch_controller_pro", XR_FB_TOUCH_CONTROLLER_PRO_EXTENSION_NAME},
};
static bool touch_profile_enabled[sizeof touch_profiles / sizeof touch_profiles[0]];

static int make_instance(void) {
    // Android needs the loader told about the JVM before anything else:
    // its runtime discovery queries the broker through this context.
    XrLoaderInitInfoAndroidKHR loader_init = {
        .type = XR_TYPE_LOADER_INIT_INFO_ANDROID_KHR,
        .applicationVM = g.vm,
        .applicationContext = g.context,
    };
    XrResult r = xrInitializeLoaderKHR(
        (const XrLoaderInitInfoBaseHeaderKHR *)&loader_init);
    if (r != XR_SUCCESS) {
        LOGE("xrInitializeLoader: %d %s", (int)r, xrstr(r));
        return -1;
    }

    XrInstanceCreateInfoAndroidKHR android = {
        .type = XR_TYPE_INSTANCE_CREATE_INFO_ANDROID_KHR,
        .applicationVM = g.vm,
        .applicationActivity = g.context,
    };
    XrInstanceCreateInfo info = {
        .type = XR_TYPE_INSTANCE_CREATE_INFO,
        .next = &android,
    };
    strcpy(info.applicationInfo.applicationName, "h2quest");
    info.applicationInfo.applicationVersion = 1;
    strcpy(info.applicationInfo.engineName, "none");
    info.applicationInfo.apiVersion = XR_CURRENT_API_VERSION;

    // Enumerate the runtime's optional extensions before creating the instance.
    const char *exts[4 + sizeof touch_profiles / sizeof touch_profiles[0]];
    uint32_t ext_count = 0;
    exts[ext_count++] = XR_KHR_OPENGL_ES_ENABLE_EXTENSION_NAME;
    bool passthrough = false;
    bool refresh_rate = false;
    memset(touch_profile_enabled, 0, sizeof touch_profile_enabled);
    touch_profile_enabled[0] = true;
    uint32_t next = 0;
    XrResult er = xrEnumerateInstanceExtensionProperties(NULL, 0, &next, NULL);
    LOGI("xr: %u instance extensions (%d)", next, (int)er);
    if (er == XR_SUCCESS && next > 0) {
        XrExtensionProperties *props = calloc(next, sizeof(*props));
        if (props) {
            for (unsigned i = 0; i < next; i++)
                props[i].type = XR_TYPE_EXTENSION_PROPERTIES;
            uint32_t got = 0;
            if (xrEnumerateInstanceExtensionProperties(NULL, next, &got,
                                                       props) == XR_SUCCESS)
                for (unsigned i = 0; i < got; i++) {
                    LOGI("xr: ext %s", props[i].extensionName);
#ifdef H2QUEST_GAME
                    if (!strcmp(props[i].extensionName, XR_KHR_ANDROID_SURFACE_SWAPCHAIN_EXTENSION_NAME))
                        exts[ext_count++] = XR_KHR_ANDROID_SURFACE_SWAPCHAIN_EXTENSION_NAME;
#else
                    if (!passthrough && !strcmp(props[i].extensionName,
                                                XR_FB_PASSTHROUGH_EXTENSION_NAME)) {
                        passthrough = true;
                        exts[ext_count++] = XR_FB_PASSTHROUGH_EXTENSION_NAME;
                    }
#endif
                    if (!refresh_rate && !strcmp(props[i].extensionName,
                                                 XR_FB_DISPLAY_REFRESH_RATE_EXTENSION_NAME)) {
                        refresh_rate = true;
                        exts[ext_count++] = XR_FB_DISPLAY_REFRESH_RATE_EXTENSION_NAME;
                    }
                    for (size_t p = 1; p < sizeof touch_profiles / sizeof touch_profiles[0]; p++) {
                        const char *extension = touch_profiles[p].extension;
                        if (!touch_profile_enabled[p] && !strcmp(props[i].extensionName, extension)) {
                            touch_profile_enabled[p] = true;
                            exts[ext_count++] = extension;
                        }
                    }
                }
            free(props);
        }
    }

    info.enabledExtensionCount = ext_count;
    info.enabledExtensionNames = exts;

    CHK(xrCreateInstance(&info, &g_instance));
    if (passthrough) {
        xrGetInstanceProcAddr(g_instance, "xrCreatePassthroughFB",
            (PFN_xrVoidFunction *)&xrCreatePassthroughFB_fn);
        xrGetInstanceProcAddr(g_instance, "xrCreatePassthroughLayerFB",
            (PFN_xrVoidFunction *)&xrCreatePassthroughLayerFB_fn);
    }
    if (refresh_rate) {
        xrGetInstanceProcAddr(g_instance, "xrEnumerateDisplayRefreshRatesFB",
            (PFN_xrVoidFunction *)&xrEnumerateDisplayRefreshRatesFB_fn);
        xrGetInstanceProcAddr(g_instance, "xrGetDisplayRefreshRateFB",
            (PFN_xrVoidFunction *)&xrGetDisplayRefreshRateFB_fn);
        xrGetInstanceProcAddr(g_instance, "xrRequestDisplayRefreshRateFB",
            (PFN_xrVoidFunction *)&xrRequestDisplayRefreshRateFB_fn);
    }
    LOGI("xr: instance up (passthrough %d, display refresh rate %d)", passthrough, refresh_rate);
    return passthrough ? 0 : 1; // 1: up, but no passthrough
}

/// The display rates asked for, best first. The game draws once per 30 Hz
/// tick: 90 Hz shows each picture three times, 72 Hz does not divide.
static const float WANTED_DISPLAY_HZ[] = {90.0f, 72.0f};

/// Asks the runtime for the first of [`WANTED_DISPLAY_HZ`] it lists and
/// logs the rate before and after. A runtime without the extension keeps
/// its own default.
static void request_display_rate(void) {
    if (!xrRequestDisplayRefreshRateFB_fn || !xrGetDisplayRefreshRateFB_fn ||
        !xrEnumerateDisplayRefreshRatesFB_fn) {
        LOGI("xr: no display refresh rate extension; the runtime's rate stands");
        return;
    }
    float rates[16];
    uint32_t count = 0;
    if (xrEnumerateDisplayRefreshRatesFB_fn(g_session, 16, &count, rates) != XR_SUCCESS)
        count = 0;
    if (count > 16) count = 16;
    float before = 0.0f;
    xrGetDisplayRefreshRateFB_fn(g_session, &before);
    float want = 0.0f;
    for (size_t w = 0; w < sizeof WANTED_DISPLAY_HZ / sizeof WANTED_DISPLAY_HZ[0] && want == 0.0f; w++)
        for (uint32_t i = 0; i < count; i++)
            if (rates[i] == WANTED_DISPLAY_HZ[w]) {
                want = rates[i];
                break;
            }
    if (want == 0.0f) {
        LOGI("xr: display refresh rate %.0f Hz; neither 90 nor 72 Hz is listed (%u rates)",
             before, count);
        return;
    }
    XrResult r = xrRequestDisplayRefreshRateFB_fn(g_session, want);
    float after = 0.0f;
    xrGetDisplayRefreshRateFB_fn(g_session, &after);
    LOGI("xr: display refresh rate %.0f Hz, asked for %.0f Hz (%s), now %.0f Hz",
         before, want, xrstr(r), after);
}

static int make_session(XrSystemId system, bool passthrough) {
    (void)passthrough; // the passthrough object is made after the session
    XrGraphicsBindingOpenGLESAndroidKHR binding = {
        .type = XR_TYPE_GRAPHICS_BINDING_OPENGL_ES_ANDROID_KHR,
        .display = gl_display(),
        .context = gl_context(),
    };
    XrSessionCreateInfo si = {
        .type = XR_TYPE_SESSION_CREATE_INFO,
        .next = &binding,
        .systemId = system,
    };
    CHK(xrCreateSession(g_instance, &si, &g_session));

    XrReferenceSpaceCreateInfo rs = {
        .type = XR_TYPE_REFERENCE_SPACE_CREATE_INFO,
        .referenceSpaceType = XR_REFERENCE_SPACE_TYPE_LOCAL,
        .poseInReferenceSpace = {{0, 0, 0, 1}, {0, 0, 0}},
    };
    CHK(xrCreateReferenceSpace(g_session, &rs, &g_local));
    XrReferenceSpaceCreateInfo vs = {
        .type = XR_TYPE_REFERENCE_SPACE_CREATE_INFO,
        .referenceSpaceType = XR_REFERENCE_SPACE_TYPE_VIEW,
        .poseInReferenceSpace = {{0, 0, 0, 1}, {0, 0, 0}},
    };
    CHK(xrCreateReferenceSpace(g_session, &vs, &g_view));
    return 0;
}

#ifndef H2QUEST_GAME
static int make_swapchain(XrSystemId system) {
    uint32_t count = 0;
    CHK(xrEnumerateViewConfigurationViews(g_instance, system,
                                          XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO,
                                          0, &count, NULL));
    XrViewConfigurationView views[2] = {
        {.type = XR_TYPE_VIEW_CONFIGURATION_VIEW},
        {.type = XR_TYPE_VIEW_CONFIGURATION_VIEW},
    };
    CHK(xrEnumerateViewConfigurationViews(g_instance, system,
                                          XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO,
                                          count, &count, views));
    // One image, both eyes side by side: the recommended size is per
    // eye, so the image is two eye-widths wide and each view's rect is
    // its own half.
    g_swap_w = views[0].recommendedImageRectWidth * 2;
    g_swap_h = views[0].recommendedImageRectHeight;

    XrSwapchainCreateInfo sci = {
        .type = XR_TYPE_SWAPCHAIN_CREATE_INFO,
        .usageFlags = XR_SWAPCHAIN_USAGE_SAMPLED_BIT |
                      XR_SWAPCHAIN_USAGE_COLOR_ATTACHMENT_BIT,
        // sRGB, as the compositor expects: the shader writes linear and
        // the store encodes.
        .format = GL_SRGB8_ALPHA8,
        .sampleCount = 1,
        .width = g_swap_w,
        .height = g_swap_h,
        .faceCount = 1,
        .arraySize = 1,
        .mipCount = 1,
    };
    CHK(xrCreateSwapchain(g_session, &sci, &g_swapchain));

    // Blend modes are the runtime's to offer; OPAQUE is what a Quest
    // gives and what we take.
    uint32_t blends = 0;
    CHK(xrEnumerateEnvironmentBlendModes(g_instance, system,
                                         XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO,
                                         0, &blends, NULL));
    if (blends > 0) {
        XrEnvironmentBlendMode modes[4];
        if (blends > 4)
            blends = 4;
        CHK(xrEnumerateEnvironmentBlendModes(g_instance, system,
                                             XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO,
                                             blends, &blends, modes));
        // OPAQUE explicitly: the list's first entry is not always it, and
        // an additive or alpha-blend mode shows the room wherever the
        // picture is black or absent. Black outside the picture needs it.
        g_blend = modes[0];
        for (uint32_t i = 0; i < blends; i++)
            if (modes[i] == XR_ENVIRONMENT_BLEND_MODE_OPAQUE)
                g_blend = XR_ENVIRONMENT_BLEND_MODE_OPAQUE;
    }
    LOGI("xr: blend mode %u", (unsigned)g_blend);

    // The ES binding's swapchain images are GL texture names already;
    // the frame renders into the acquired one through the framebuffer.
    XrSwapchainImageOpenGLESKHR images[3] = {
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
    };
    CHK(xrEnumerateSwapchainImages(g_swapchain, 3, &g_image_count,
                                   (XrSwapchainImageBaseHeader *)images));
    for (uint32_t i = 0; i < g_image_count; i++)
        g_image_textures[i] = images[i].image;
    glGenFramebuffers(1, &g_framebuffer);
    LOGI("xr: swapchain %ux%u, %u images", g_swap_w, g_swap_h, g_image_count);
    return 0;
}

static int make_hud_swapchain(void) {
    XrSwapchainCreateInfo sci = {
        .type = XR_TYPE_SWAPCHAIN_CREATE_INFO,
        .usageFlags = XR_SWAPCHAIN_USAGE_SAMPLED_BIT,
        // the canvas bytes are sRGB, premultiplied in linear (record.c)
        .format = HUD_SWAPCHAIN_GL_FORMAT,
        .sampleCount = 1,
        .width = HUD_W,
        .height = HUD_H,
        .faceCount = 1,
        .arraySize = 1,
        .mipCount = 1,
    };
    CHK(xrCreateSwapchain(g_session, &sci, &g_hud_swapchain));
    XrSwapchainImageOpenGLESKHR images[HUD_IMAGES];
    for (int i = 0; i < HUD_IMAGES; i++)
        images[i] = (XrSwapchainImageOpenGLESKHR){.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR};
    CHK(xrEnumerateSwapchainImages(g_hud_swapchain, HUD_IMAGES, &g_hud_image_count,
                                   (XrSwapchainImageBaseHeader *)images));
    for (uint32_t i = 0; i < g_hud_image_count; i++)
        g_hud_textures[i] = images[i].image;
    g_hud_flipped = malloc((size_t)HUD_W * HUD_H * 4);
    if (!g_hud_flipped)
        return -1;
    LOGI("xr: hud swapchain %dx%d, %u images", HUD_W, HUD_H, g_hud_image_count);
    return 0;
}

/// Brings the HUD swapchain's next image up to the canvas and releases
/// it; false when there is nothing to show. A GL texture's first row is
/// its bottom, the canvas's is its top: rows go in flipped.
static bool hud_upload(const struct hud_canvas *c) {
    uint32_t index;
    if (XR_FAILED(xrAcquireSwapchainImage(g_hud_swapchain, NULL, &index)))
        return false;
    if (XR_FAILED(xrWaitSwapchainImage(g_hud_swapchain,
            &(XrSwapchainImageWaitInfo){.type = XR_TYPE_SWAPCHAIN_IMAGE_WAIT_INFO,
                                        .timeout = XR_INFINITE_DURATION}))) {
        xrReleaseSwapchainImage(g_hud_swapchain, NULL);
        return false;
    }
    if (index < HUD_IMAGES && g_hud_image_gen[index] != g_hud_gen) {
        for (int y = 0; y < HUD_H; y++)
            memcpy(g_hud_flipped + (size_t)y * HUD_W * 4,
                   c->px + (size_t)(HUD_H - 1 - y) * HUD_W * 4, (size_t)HUD_W * 4);
        glBindTexture(GL_TEXTURE_2D, g_hud_textures[index]);
        glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, HUD_W, HUD_H, GL_RGBA, GL_UNSIGNED_BYTE,
                        g_hud_flipped);
        glBindTexture(GL_TEXTURE_2D, 0);
        g_hud_image_gen[index] = g_hud_gen;
    }
    xrReleaseSwapchainImage(g_hud_swapchain, NULL);
    return true;
}

#endif
static int make_action(XrAction *out, const char *name, XrActionType type,
                       bool per_hand) {
    XrActionCreateInfo ai = {
        .type = XR_TYPE_ACTION_CREATE_INFO,
        .actionType = type,
        .countSubactionPaths = per_hand ? 2 : 0,
        .subactionPaths = per_hand ? g_hand_path : NULL,
    };
    strcpy(ai.actionName, name);
    strcpy(ai.localizedActionName, name);
    CHK(xrCreateAction(g_actions, &ai, out));
    return 0;
}

static XrPath path_of(const char *s) {
    XrPath p = XR_NULL_PATH;
    xrStringToPath(g_instance, s, &p);
    return p;
}

static int make_actions(void) {
    XrActionSetCreateInfo asi = {
        .type = XR_TYPE_ACTION_SET_CREATE_INFO,
    };
    strcpy(asi.actionSetName, "play");
    strcpy(asi.localizedActionSetName, "play");
    CHK(xrCreateActionSet(g_instance, &asi, &g_actions));
    g_hand_path[0] = path_of("/user/hand/left");
    g_hand_path[1] = path_of("/user/hand/right");

    if (make_action(&g_grip_pose, "grip_pose", XR_ACTION_TYPE_POSE_INPUT, true) ||
        make_action(&g_aim_pose, "aim_pose", XR_ACTION_TYPE_POSE_INPUT, true) ||
        make_action(&g_trigger_v, "trigger", XR_ACTION_TYPE_FLOAT_INPUT, true) ||
        make_action(&g_squeeze_v, "squeeze", XR_ACTION_TYPE_FLOAT_INPUT, true) ||
        make_action(&g_stick_v, "thumbstick", XR_ACTION_TYPE_VECTOR2F_INPUT, true) ||
        make_action(&g_stick_click, "thumbstick_click", XR_ACTION_TYPE_BOOLEAN_INPUT, true) ||
        make_action(&g_trigger_touch, "trigger_touch", XR_ACTION_TYPE_BOOLEAN_INPUT, true) ||
        make_action(&g_thumb_touch, "thumb_touch", XR_ACTION_TYPE_BOOLEAN_INPUT, true) ||
        make_action(&g_btn_a, "a", XR_ACTION_TYPE_BOOLEAN_INPUT, false) ||
        make_action(&g_btn_b, "b", XR_ACTION_TYPE_BOOLEAN_INPUT, false) ||
        make_action(&g_btn_x, "x", XR_ACTION_TYPE_BOOLEAN_INPUT, false) ||
        make_action(&g_btn_y, "y", XR_ACTION_TYPE_BOOLEAN_INPUT, false) ||
        make_action(&g_btn_menu, "menu", XR_ACTION_TYPE_BOOLEAN_INPUT, false) ||
        make_action(&g_haptic, "rumble", XR_ACTION_TYPE_VIBRATION_OUTPUT, true))
        return -1;

    // Suggest the base profile and any OpenXR 1.0 Touch extensions enabled
    // by make_instance, before attaching the action set.
    static const char *const side[2] = {"left", "right"};
    bool bound = false;
    for (size_t p = 0; p < sizeof touch_profiles / sizeof touch_profiles[0]; p++) {
        if (!touch_profile_enabled[p])
            continue;
        const char *profile_path = touch_profiles[p].path;
        XrPath profile = path_of(profile_path);
        if (profile == XR_NULL_PATH)
            continue;
        XrActionSuggestedBinding bindings[32];
        uint32_t n = 0;
        char buf[64];
#define BIND(act, fmt, ...)                                                \
        do {                                                                  \
            snprintf(buf, sizeof buf, fmt, ##__VA_ARGS__);                    \
            bindings[n++] = (XrActionSuggestedBinding){                       \
                .action = (act), .binding = path_of(buf)};                    \
        } while (0)
        for (int h = 0; h < 2; h++) {
            BIND(g_grip_pose, "/user/hand/%s/input/grip/pose", side[h]);
            BIND(g_aim_pose, "/user/hand/%s/input/aim/pose", side[h]);
            BIND(g_trigger_v, "/user/hand/%s/input/trigger/value", side[h]);
            BIND(g_squeeze_v, "/user/hand/%s/input/squeeze/value", side[h]);
            BIND(g_stick_v, "/user/hand/%s/input/thumbstick", side[h]);
            BIND(g_stick_click, "/user/hand/%s/input/thumbstick/click", side[h]);
            BIND(g_haptic, "/user/hand/%s/output/haptic", side[h]);
            // Capacitive touch: the middle-finger gesture reads a finger on
            // the trigger and the thumb on the stick or thumb rest.
            BIND(g_trigger_touch, "/user/hand/%s/input/trigger/touch", side[h]);
            BIND(g_thumb_touch, "/user/hand/%s/input/thumbstick/touch", side[h]);
            BIND(g_thumb_touch, "/user/hand/%s/input/thumbrest/touch", side[h]);
        }
        BIND(g_thumb_touch, "/user/hand/left/input/x/touch");
        BIND(g_thumb_touch, "/user/hand/left/input/y/touch");
        BIND(g_thumb_touch, "/user/hand/right/input/a/touch");
        BIND(g_thumb_touch, "/user/hand/right/input/b/touch");
        BIND(g_btn_a, "/user/hand/right/input/a/click");
        BIND(g_btn_b, "/user/hand/right/input/b/click");
        BIND(g_btn_x, "/user/hand/left/input/x/click");
        BIND(g_btn_y, "/user/hand/left/input/y/click");
        BIND(g_btn_menu, "/user/hand/left/input/menu/click");
#undef BIND
        XrResult r = xrSuggestInteractionProfileBindings(g_instance,
            &(XrInteractionProfileSuggestedBinding){
                .type = XR_TYPE_INTERACTION_PROFILE_SUGGESTED_BINDING,
                .interactionProfile = profile,
                .countSuggestedBindings = n,
                .suggestedBindings = bindings});
        if (r == XR_SUCCESS)
            bound = true;
        else
            LOGW("bindings on %s: %d %s", profile_path, (int)r, xrstr(r));
    }
    if (!bound)
        LOGW("no controller binding; hands and pad stay neutral");

    CHK(xrAttachSessionActionSets(g_session,
        &(XrSessionActionSetsAttachInfo){
            .type = XR_TYPE_SESSION_ACTION_SETS_ATTACH_INFO,
            .countActionSets = 1,
            .actionSets = &g_actions}));

    // The pose actions' spaces, one per hand and kind (after the attach).
    for (int h = 0; h < 2; h++) {
        CHK(xrCreateActionSpace(g_session,
            &(XrActionSpaceCreateInfo){
                .type = XR_TYPE_ACTION_SPACE_CREATE_INFO,
                .action = g_grip_pose,
                .subactionPath = g_hand_path[h],
                .poseInActionSpace = {.orientation = {0, 0, 0, 1}}},
            &g_grip_space[h]));
        CHK(xrCreateActionSpace(g_session,
            &(XrActionSpaceCreateInfo){
                .type = XR_TYPE_ACTION_SPACE_CREATE_INFO,
                .action = g_aim_pose,
                .subactionPath = g_hand_path[h],
                .poseInActionSpace = {.orientation = {0, 0, 0, 1}}},
            &g_aim_space[h]));
    }
    return 0;
}

static float float_of(XrAction a, XrPath hand) {
    XrActionStateFloat st = {.type = XR_TYPE_ACTION_STATE_FLOAT};
    if (xrGetActionStateFloat(g_session,
            &(XrActionStateGetInfo){.type = XR_TYPE_ACTION_STATE_GET_INFO,
                                    .action = a, .subactionPath = hand},
            &st) != XR_SUCCESS || !st.isActive)
        return 0;
    return st.currentState;
}

static bool bool_of(XrAction a, XrPath hand) {
    XrActionStateBoolean st = {.type = XR_TYPE_ACTION_STATE_BOOLEAN};
    return xrGetActionStateBoolean(g_session,
               &(XrActionStateGetInfo){.type = XR_TYPE_ACTION_STATE_GET_INFO,
                                       .action = a, .subactionPath = hand},
               &st) == XR_SUCCESS && st.isActive && st.currentState;
}

/// A tracked space in LOCAL at `t`, with its velocity when `vel` is given.
/// Returns the `ok` bits (1 position, 2 orientation valid).
#ifndef H2QUEST_GAME
static int locate(XrSpace space, XrTime t, float q[4], float p[3], float *vel,
                  float *ang) {
    XrSpaceVelocity v = {.type = XR_TYPE_SPACE_VELOCITY};
    XrSpaceLocation loc = {.type = XR_TYPE_SPACE_LOCATION,
                           .next = vel ? &v : NULL};
    if (xrLocateSpace(space, g_local, t, &loc) != XR_SUCCESS)
        return 0;
    int ok = 0;
    if (loc.locationFlags & XR_SPACE_LOCATION_POSITION_VALID_BIT) {
        ok |= 1;
        p[0] = loc.pose.position.x; p[1] = loc.pose.position.y;
        p[2] = loc.pose.position.z;
    }
    if (loc.locationFlags & XR_SPACE_LOCATION_ORIENTATION_VALID_BIT) {
        ok |= 2;
        q[0] = loc.pose.orientation.x; q[1] = loc.pose.orientation.y;
        q[2] = loc.pose.orientation.z; q[3] = loc.pose.orientation.w;
    }
    if (vel) {
        if (v.velocityFlags & XR_SPACE_VELOCITY_LINEAR_VALID_BIT) {
            vel[0] = v.linearVelocity.x; vel[1] = v.linearVelocity.y;
            vel[2] = v.linearVelocity.z;
        }
        if (v.velocityFlags & XR_SPACE_VELOCITY_ANGULAR_VALID_BIT) {
            ang[0] = v.angularVelocity.x; ang[1] = v.angularVelocity.y;
            ang[2] = v.angularVelocity.z;
        }
    }
    return ok;
}

/// Both hands' poses at `t`: an untracked hand is all zero with `ok` 0
/// (never a half-filled pose). The pose is valid only with both its
/// position and orientation, so a hand the runtime has lost reads gone.
static void locate_hands(XrTime t, struct h2_hand hands[2]) {
    for (int h = 0; h < 2; h++) {
        struct h2_hand *o = &hands[h];
        memset(o, 0, sizeof *o);
        o->grip_q[3] = 1;
        o->aim_q[3] = 1;
        int gok = locate(g_grip_space[h], t, o->grip_q, o->grip_p, NULL, NULL);
        int aok = locate(g_aim_space[h], t, o->aim_q, o->aim_p, o->v, o->w);
        // `ok` is the aim's (the ray the game fires along); a hand whose
        // grip is lost is treated as lost too.
        o->ok = (gok == 3) ? aok : 0;
        if (o->ok != 3) {
            memset(o, 0, sizeof *o);
            o->grip_q[3] = 1;
            o->aim_q[3] = 1;
        }
    }
}

/// The controllers into the pad (nothing active reads neutral).
#endif
static bool read_pad(int64_t now, struct h2_pad *out) {
    struct pad_in in = {0};
    XrPath L = g_hand_path[0], R = g_hand_path[1];
    in.a = bool_of(g_btn_a, XR_NULL_PATH);
    in.b = bool_of(g_btn_b, XR_NULL_PATH);
    in.x = bool_of(g_btn_x, XR_NULL_PATH);
    in.y = bool_of(g_btn_y, XR_NULL_PATH);
    in.menu = bool_of(g_btn_menu, XR_NULL_PATH);
    in.lclick = bool_of(g_stick_click, L);
    in.rclick = bool_of(g_stick_click, R);
    in.lt = float_of(g_trigger_v, L);
    in.rt = float_of(g_trigger_v, R);
    in.lg = float_of(g_squeeze_v, L);
    in.rg = float_of(g_squeeze_v, R);
    in.ltt = bool_of(g_trigger_touch, L);
    in.rtt = bool_of(g_trigger_touch, R);
    in.lth = bool_of(g_thumb_touch, L);
    in.rth = bool_of(g_thumb_touch, R);
    for (int h = 0; h < 2; h++) {
        XrActionStateVector2f st = {.type = XR_TYPE_ACTION_STATE_VECTOR2F};
        float x = 0, y = 0;
        if (xrGetActionStateVector2f(g_session,
                &(XrActionStateGetInfo){.type = XR_TYPE_ACTION_STATE_GET_INFO,
                                        .action = g_stick_v,
                                        .subactionPath = g_hand_path[h]},
                &st) == XR_SUCCESS && st.isActive) {
            x = st.currentState.x;
            y = st.currentState.y;
        }
        if (h == 0) { in.lx = x; in.ly = y; } else { in.rx = x; in.ry = y; }
    }
    // Every 3 s: the bound interaction profile and what the pad reads, so a
    // headset log says whether the controllers reach us at all.
    static int64_t said;
    if (now - said > 3000000000ll) {
        said = now;
        XrInteractionProfileState ps = {.type = XR_TYPE_INTERACTION_PROFILE_STATE};
        char name[XR_MAX_PATH_LENGTH] = "none";
        uint32_t n = 0;
        if (xrGetCurrentInteractionProfile(g_session, R, &ps) == XR_SUCCESS &&
            ps.interactionProfile != XR_NULL_PATH)
            xrPathToString(g_instance, ps.interactionProfile, sizeof name, &n, name);
        LOGI("pad: profile %s; a%d b%d x%d y%d menu%d l(%.2f,%.2f) r(%.2f,%.2f) lt%.2f rt%.2f",
             name, in.a, in.b, in.x, in.y, in.menu, in.lx, in.ly, in.rx, in.ry, in.lt, in.rt);
    }
    return pad_step(&g_pad_state, &in, now, out);
}

/// Applies what the game's last answer asked of the motors, per frame
/// while it lasts (a vibration is a pulse; each call refreshes it).
static void apply_rumble(const uint16_t want[2]) {
    for (int h = 0; h < 2; h++) {
        XrHapticActionInfo info = {.type = XR_TYPE_HAPTIC_ACTION_INFO,
                                   .action = g_haptic,
                                   .subactionPath = g_hand_path[h]};
        if (want[h]) {
            XrHapticVibration v = {.type = XR_TYPE_HAPTIC_VIBRATION,
                                   .duration = 100000000, // 100 ms, refreshed
                                   .frequency = XR_FREQUENCY_UNSPECIFIED,
                                   .amplitude = want[h] / 65535.0f};
            xrApplyHapticFeedback(g_session, &info,
                                  (const XrHapticBaseHeader *)&v);
            g_buzzing[h] = true;
        } else if (g_buzzing[h]) {
            xrStopHapticFeedback(g_session, &info);
            g_buzzing[h] = false;
        }
    }
}

#ifndef H2QUEST_GAME
static int start_passthrough(bool passthrough) {
    if (!passthrough)
        return 1;
    XrResult r = xrCreatePassthroughFB_fn(g_session,
        &(XrPassthroughCreateInfoFB){
            .type = XR_TYPE_PASSTHROUGH_CREATE_INFO_FB,
            .flags = XR_PASSTHROUGH_IS_RUNNING_AT_CREATION_BIT_FB},
        &g_passthrough);
    if (r != XR_SUCCESS) {
        LOGW("passthrough create: %s", xrstr(r));
        return 1;
    }
    r = xrCreatePassthroughLayerFB_fn(g_session,
        &(XrPassthroughLayerCreateInfoFB){
            .type = XR_TYPE_PASSTHROUGH_LAYER_CREATE_INFO_FB,
            .passthrough = g_passthrough,
            .purpose = XR_PASSTHROUGH_LAYER_PURPOSE_RECONSTRUCTION_FB,
            .flags = 0},
        &g_passthrough_layer);
    if (r != XR_SUCCESS) {
        LOGW("passthrough layer: %s", xrstr(r));
        return 1;
    }
    g_passthrough_on = true;
    LOGI("xr: passthrough on");
    return 0;
}

/// Puts the screen `distance` ahead of the view's yaw, level.
static void screen_ahead(const XrPosef *view, float distance) {
    const float pos[3] = {view->position.x, view->position.y, view->position.z};
    const float quat[4] = {view->orientation.x, view->orientation.y,
                           view->orientation.z, view->orientation.w};
    xm_screen_ahead(pos, quat, distance, g_screen_pos, g_screen_quat);
}

/// The menu laser of one controller against the panel at (`spos`, `squat`) of
/// `w` x `h` metres: from the hand along its aim to the panel's plane (or a
/// short way out when it points away). `on_panel` says the ray lands inside the
/// panel, where `hit` is the dot's place. False for an untracked hand.
static bool panel_laser(const struct h2_hand *hand, const float spos[3],
                        const float squat[4], float w, float h, float a[3],
                        float b[3], float hit[3], bool *on_panel) {
    *on_panel = false;
    if (hand->ok != 3) return false;
    float uv[2];
    xm_panel_ray(hand->aim_p, hand->aim_q, spos, squat, w, h, a, b, hit, on_panel, uv);
    return true;
}

/// One eye's laser: a thin quad from `a` to `b` turned to the eye, and a disc
/// of `dot_m` on the panel where it lands.
void draw_laser(const int32_t viewport[4], const float eye_pos[3],
                       const float eye_quat[4], const float fov[4],
                       const float a[3], const float b[3], bool on_panel,
                       const float hit[3], const float squat[4], float ray_w,
                       float dot_m) {
    float d[3] = {b[0] - a[0], b[1] - a[1], b[2] - a[2]};
    float len = sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    if (len < 1e-4f) return;
    for (int i = 0; i < 3; i++) d[i] /= len;
    float mid[3], to_eye[3];
    for (int i = 0; i < 3; i++) {
        mid[i] = (a[i] + b[i]) * 0.5f;
        to_eye[i] = eye_pos[i] - mid[i];
    }
    float side[3] = {d[1] * to_eye[2] - d[2] * to_eye[1],
                     d[2] * to_eye[0] - d[0] * to_eye[2],
                     d[0] * to_eye[1] - d[1] * to_eye[0]};
    float sl = sqrtf(side[0] * side[0] + side[1] * side[1] + side[2] * side[2]);
    if (sl < 1e-6f) return;
    for (int i = 0; i < 3; i++) side[i] /= sl;
    float face[3] = {side[1] * d[2] - side[2] * d[1], side[2] * d[0] - side[0] * d[2],
                     side[0] * d[1] - side[1] * d[0]};
    mat4 m = {0};
    for (int i = 0; i < 3; i++) {
        m[i] = side[i] * ray_w;
        m[4 + i] = d[i] * len;
        m[8 + i] = face[i];
        m[12 + i] = mid[i];
    }
    m[15] = 1.0f;
    static const float laser[4] = {0.45f, 0.85f, 1.0f, 0.9f};
    gl_draw_solid(viewport, eye_pos, eye_quat, fov, 0.05f, 100.0f, m, laser, false);
    if (!on_panel) return;
    mat4 dm;
    float n[3];
    xm_pose_model(hit, squat, dm);
    for (int i = 0; i < 3; i++) n[i] = dm[8 + i];
    for (int i = 0; i < 3; i++) {
        dm[i] *= dot_m;
        dm[4 + i] *= dot_m;
        dm[12 + i] += n[i] * 0.004f; // just off the panel
    }
    static const float white[4] = {1, 1, 1, 1};
    gl_draw_solid(viewport, eye_pos, eye_quat, fov, 0.05f, 100.0f, dm, white, true);
}

/// Destroys the instance (its session, spaces, swapchain, actions and
/// passthrough go with it) so a resume starts clean: a pause that ended
/// the render thread without this left the instance alive, and the next
/// resume's xrCreateInstance answered XR_ERROR_LIMIT_REACHED.
#endif
void xr_teardown(void) {
    if (g_instance != XR_NULL_HANDLE)
        xrDestroyInstance(g_instance);
    g_instance = XR_NULL_HANDLE;
    g_session = XR_NULL_HANDLE;
    g_local = XR_NULL_HANDLE;
    g_view = XR_NULL_HANDLE;
#ifndef H2QUEST_GAME
    g_swapchain = XR_NULL_HANDLE;
    ui_teardown();
    g_hud_swapchain = XR_NULL_HANDLE;
    memset(g_hud_image_gen, 0, sizeof g_hud_image_gen);
    g_hud_gen = 1;
#endif
    g_actions = XR_NULL_HANDLE;
    g_trigger_touch = g_thumb_touch = XR_NULL_HANDLE;
    g_grip_pose = g_aim_pose = g_trigger_v = g_squeeze_v = g_stick_v =
        g_stick_click = g_btn_a = g_btn_b = g_btn_x = g_btn_y = g_btn_menu =
        g_haptic = XR_NULL_HANDLE;
    memset(g_grip_space, 0, sizeof g_grip_space);
    memset(g_aim_space, 0, sizeof g_aim_space);
    memset(&g_pad_state, 0, sizeof g_pad_state);
    memset(g_buzzing, 0, sizeof g_buzzing);
#ifndef H2QUEST_GAME
    g_passthrough = XR_NULL_HANDLE;
    g_passthrough_layer = XR_NULL_HANDLE;
    g_passthrough_on = false;
#endif
    g_state = XR_SESSION_STATE_UNKNOWN;
    gl_teardown();
}

int xr_run(void) {
    int has_passthrough = make_instance();
    if (has_passthrough < 0) return -1;
    XrSystemId system;
    CHK(xrGetSystem(g_instance,
        &(XrSystemGetInfo){
            .type = XR_TYPE_SYSTEM_GET_INFO,
            .formFactor = XR_FORM_FACTOR_HEAD_MOUNTED_DISPLAY},
        &system));
    if (gl_init() != 0)
        return -1;

    // The ES binding asks its graphics requirements before the session.
    {
        PFN_xrGetOpenGLESGraphicsRequirementsKHR requirements;
        xrGetInstanceProcAddr(g_instance, "xrGetOpenGLESGraphicsRequirementsKHR",
                              (PFN_xrVoidFunction *)&requirements);
        if (!requirements) {
            LOGE("no xrGetOpenGLESGraphicsRequirementsKHR");
            return -1;
        }
        XrGraphicsRequirementsOpenGLESKHR req = {
            .type = XR_TYPE_GRAPHICS_REQUIREMENTS_OPENGL_ES_KHR};
        XrResult r = requirements(g_instance, system, &req);
        if (r != XR_SUCCESS) {
            LOGE("graphics requirements: %d %s", (int)r, xrstr(r));
            return -1;
        }
    }

    if (make_session(system, has_passthrough == 0) != 0)
        return -1;
#ifndef H2QUEST_GAME
    if (make_swapchain(system) != 0)
        return -1;
    if (make_hud_swapchain() != 0)
        return -1;
    ui_init(g_session); // the app's own UI is not worth the session: logs and goes on
#endif
    if (make_actions() != 0)
        return -1;
#ifndef H2QUEST_GAME
    start_passthrough(has_passthrough == 0);

    // the decoder, around the GL texture, on this (GL) thread
#endif
    JNIEnv *env = NULL;
    if ((*g.vm)->AttachCurrentThread(g.vm, &env, NULL) != 0) {
        LOGE("no jni on the render thread");
        return -1;
    }
    bool running = false;
#ifdef H2QUEST_GAME
    if (game_open(g_instance, g_session, env) != 0) return -1;
#else
    if (codec_start(env, gl_texture()) != 0)
        return -1;
    if (stream_start() != 0)
        return -1;

    bool screen_placed = false;
    bool recenter_pending = false;
    XrTime local_change = 0;
    uint64_t previous_pose_id = 0;
    struct view_panel panel = {0};
    bool pointer_was_main_menu = false;
    bool pointer_trigger[2] = {false, false};
    bool pointer_live = false;
    // When this run's session started, for the settle window (view.h), and
    // whether the last frame showed an immersive picture.
    uint64_t began_ms = view_now_ms();
    bool was_immersive = true;
#endif

    while (!g.quit) {
        // The session's events come first: READY is answered with the
        // start, STOPPING ends the session (a headset taken off), and the
        // next READY starts it again with nothing left from before.
        // Only EXITING or a lost session ends the thread.
        XrEventDataBuffer ev = {.type = XR_TYPE_EVENT_DATA_BUFFER};
        while (xrPollEvent(g_instance, &ev) == XR_SUCCESS) {
            if (ev.type == XR_TYPE_EVENT_DATA_SESSION_STATE_CHANGED) {
                XrEventDataSessionStateChanged *s =
                    (XrEventDataSessionStateChanged *)&ev;
                g_state = s->state;
#ifdef H2QUEST_GAME
                game_focus(g.resumed && g_state == XR_SESSION_STATE_FOCUSED);
#else
                ui_session_state(g_state);
                if (g_state != XR_SESSION_STATE_FOCUSED && pointer_live) {
                    stream_clear_pointers();
                    pointer_live = false;
                }
#endif
                LOGI("xr: session state %u", g_state);
                if (g_state == XR_SESSION_STATE_READY && !running) {
                    XrResult r = xrBeginSession(g_session,
                        &(XrSessionBeginInfo){
                            .type = XR_TYPE_SESSION_BEGIN_INFO,
                            .primaryViewConfigurationType =
                                XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO});
                    if (r == XR_SUCCESS) {
                        running = true;
                        request_display_rate();
#ifndef H2QUEST_GAME
                        // A new run of the session starts from nothing: no
                        // picture's mode, no screen position, no answer.
                        began_ms = view_now_ms();
                        was_immersive = true;
                        screen_placed = false;
                        panel = (struct view_panel){0};
                        previous_pose_id = g_pose_id;
                        if (previous_pose_id) g_epoch++;
                        recenter_pending = false;
                        local_change = 0;
                        stream_clear_pointers();
                        pointer_live = false;
#endif
                    } else {
                        LOGE("xrBeginSession: %d %s", (int)r, xrstr(r));
                    }
                }
                if (g_state == XR_SESSION_STATE_STOPPING) {
                    xrEndSession(g_session);
                    running = false;
                }
                if (g_state == XR_SESSION_STATE_EXITING ||
                    g_state == XR_SESSION_STATE_LOSS_PENDING) {
                    if (running) xrEndSession(g_session);
                    return 0;
                }
            }
#ifndef H2QUEST_GAME
            // A system recenter changes LOCAL at changeTime, which can
            // still be several display frames in the future.
            if (ev.type == XR_TYPE_EVENT_DATA_REFERENCE_SPACE_CHANGE_PENDING) {
                const XrEventDataReferenceSpaceChangePending *change =
                    (const XrEventDataReferenceSpaceChangePending *)&ev;
                if (change->referenceSpaceType == XR_REFERENCE_SPACE_TYPE_LOCAL)
                    local_change = change->changeTime;
            }
#endif
            ev = (XrEventDataBuffer){.type = XR_TYPE_EVENT_DATA_BUFFER};
        }
#ifdef H2QUEST_GAME
        game_focus(g.resumed && g_state == XR_SESSION_STATE_FOCUSED);
#endif
        if (!running) {
            usleep(100000);
            continue;
        }

        XrFrameWaitInfo wait = {.type = XR_TYPE_FRAME_WAIT_INFO};
        XrFrameState frame = {.type = XR_TYPE_FRAME_STATE};
        XrResult wr = xrWaitFrame(g_session, &wait, &frame);
        if (wr != XR_SUCCESS) {
            LOGW("xrWaitFrame: %d %s", (int)wr, xrstr(wr));
            running = false;
            continue;
        }
#ifndef H2QUEST_GAME
        stream_display_period(frame.predictedDisplayPeriod);
#endif
        CHK(xrBeginFrame(g_session,
            &(XrFrameBeginInfo){.type = XR_TYPE_FRAME_BEGIN_INFO}));

#ifdef H2QUEST_GAME
        const XrCompositionLayerBaseHeader *layer = NULL;
        if (frame.shouldRender && g.resumed &&
            (g_state == XR_SESSION_STATE_VISIBLE || g_state == XR_SESSION_STATE_FOCUSED)) {
            XrSpaceLocation head = {.type = XR_TYPE_SPACE_LOCATION};
            XrSpaceLocationFlags valid = XR_SPACE_LOCATION_POSITION_VALID_BIT |
                                         XR_SPACE_LOCATION_ORIENTATION_VALID_BIT;
            bool tracked = XR_SUCCEEDED(xrLocateSpace(g_view, g_local, frame.predictedDisplayTime, &head))
                           && (head.locationFlags & valid) == valid;
            bool recenter = false;
            struct h2_pad pad = {0};
            if (g_state == XR_SESSION_STATE_FOCUSED &&
                xrSyncActions(g_session, &(XrActionsSyncInfo){
                    .type = XR_TYPE_ACTIONS_SYNC_INFO, .countActiveActionSets = 1,
                    .activeActionSets = &(XrActiveActionSet){.actionSet = g_actions}}) == XR_SUCCESS) {
                struct timespec ts;
                clock_gettime(CLOCK_MONOTONIC, &ts);
                recenter = read_pad((int64_t)ts.tv_sec * 1000000000ll + ts.tv_nsec, &pad);
            }
            uint16_t motors[2] = {0};
            layer = game_layer(g_local, tracked ? &head.pose : NULL, recenter,
                               g_pad_state.menu && !g_pad_state.chord, &pad, motors);
            if (g_state == XR_SESSION_STATE_FOCUSED) apply_rumble(motors);
        }
        CHK(xrEndFrame(g_session, &(XrFrameEndInfo){
            .type = XR_TYPE_FRAME_END_INFO, .displayTime = frame.predictedDisplayTime,
            .environmentBlendMode = g_blend, .layerCount = layer ? 1 : 0,
            .layers = layer ? &layer : NULL}));
#else
        if (frame.shouldRender && g_state != XR_SESSION_STATE_STOPPING) {
            XrViewState vstate = {.type = XR_TYPE_VIEW_STATE};
            XrView views[2] = {
                {.type = XR_TYPE_VIEW},
                {.type = XR_TYPE_VIEW},
            };
            uint32_t nviews = 0;
            CHK(xrLocateViews(g_session,
                &(XrViewLocateInfo){
                    .type = XR_TYPE_VIEW_LOCATE_INFO,
                    .viewConfigurationType = XR_VIEW_CONFIGURATION_TYPE_PRIMARY_STEREO,
                    .displayTime = frame.predictedDisplayTime,
                    .space = g_local},
                &vstate, 2, &nviews, views));
            if (nviews != 2 ||
                !(vstate.viewStateFlags & XR_VIEW_STATE_POSITION_VALID_BIT) ||
                !(vstate.viewStateFlags & XR_VIEW_STATE_ORIENTATION_VALID_BIT)) {
                if (pointer_live) {
                    stream_clear_pointers();
                    pointer_live = false;
                }
                // the frame stays open until xrEndFrame: end it empty
                CHK(xrEndFrame(g_session,
                    &(XrFrameEndInfo){
                        .type = XR_TYPE_FRAME_END_INFO,
                        .displayTime = frame.predictedDisplayTime,
                        .environmentBlendMode =
                            g_blend,
                        .layerCount = 0,
                        .layers = NULL}));
                continue;
            }

            // The head, located in LOCAL at the same predicted time as
            // the eyes.
            XrSpaceLocation head_loc = {.type = XR_TYPE_SPACE_LOCATION};
            XrResult hr = xrLocateSpace(g_view, g_local,
                                        frame.predictedDisplayTime, &head_loc);
            bool head_ok = hr == XR_SUCCESS &&
                (head_loc.locationFlags & XR_SPACE_LOCATION_POSITION_VALID_BIT) &&
                (head_loc.locationFlags & XR_SPACE_LOCATION_ORIENTATION_VALID_BIT);

            // Menu held 0.7 s recentres both the screen and the game's
            // head: it captures the head's position and heading as the
            // new origin and bumps the epoch. The controllers read here
            // too; syncing is refused until the session has focus -
            // nobody wearing the headset is not fatal, just quiet.
            struct h2_pad pad;
            memset(&pad, 0, sizeof pad);
            bool recentre = false;
            XrResult sr = xrSyncActions(g_session,
                &(XrActionsSyncInfo){
                    .type = XR_TYPE_ACTIONS_SYNC_INFO,
                    .countActiveActionSets = 1,
                    .activeActionSets = &(XrActiveActionSet){
                        .actionSet = g_actions, .subactionPath = XR_NULL_PATH}});
            // One aim sample for the app UI, the pose post and both eyes'
            // laser passes. Different samples can disagree during a turn.
            struct h2_hand hands[2] = {0};
            if (sr == XR_SUCCESS) {
                locate_hands(frame.predictedDisplayTime, hands);
                struct timespec ts;
                clock_gettime(CLOCK_MONOTONIC, &ts);
                recentre = read_pad((int64_t)ts.tv_sec * 1000000000ll + ts.tv_nsec,
                                    &pad);
                uint16_t want[2];
                stream_rumble(want);
                apply_rumble(want);
                // The app's own menu: Menu's tap, its rows, and no pad for the
                // game while it is up (ui.c).
                {
                    ui_frame(&(struct ui_frame_in){.pad = &pad, .hands = hands,
                                                   .head = head_ok ? &head_loc.pose : NULL,
                                                   .state = g_state});
                    recentre = ui_take_recenter() || recentre;
                }
                // Not connected: any button or trigger press knocks.
                if (pad.b || pad.lt > 0.6f || pad.rt > 0.6f || pad.lg > 0.6f ||
                    pad.rg > 0.6f)
                    stream_knock();
                recenter_pending |= recentre;
            } else if (sr != XR_SESSION_NOT_FOCUSED) {
                LOGW("xrSyncActions: %d %s", (int)sr, xrstr(sr));
            }
            if (local_change && frame.predictedDisplayTime >= local_change) {
                local_change = 0;
                recenter_pending = true;
            }
            // Wait for a valid centre-eye pose. A left-eye anchor biases
            // every fallback panel by half the IPD, especially up close.
            bool recentered = recenter_pending && head_ok;
            if (recentered) {
                recenter_pending = false;
                stream_send_recenter();
                screen_ahead(&head_loc.pose, 2.4f);
                screen_placed = true;
                g_origin_yaw = 2.0f * atan2f(g_screen_quat[1], g_screen_quat[3]);
                g_origin_p[0] = head_loc.pose.position.x;
                g_origin_p[1] = head_loc.pose.position.y;
                g_origin_p[2] = head_loc.pose.position.z;
                g_epoch++;
                stream_clear_pointers();
            }

            // the newest decoded frame into the texture
            float tex_matrix[16] = {
                1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1};
            codec_update_texture(tex_matrix, (int64_t)frame.predictedDisplayTime);

            unsigned cw = codec_width(), ch = codec_height();
            unsigned pw = cw ? cw : 3840, ph = ch ? ch : 1920;

            // The latched picture's record decides the submission. An
            // immersive picture of this epoch is blitted per eye and
            // submitted with the poses and fovs it was drawn from, so
            // the compositor timewarps from them to the display pose;
            // one of another epoch (drawn before a recentre) is dropped.
            // Floating (mode 0) is the world-locked screen.
            struct render_record rec;
            bool have_rec = codec_latched_record(&rec);
            uint64_t now_ms = view_now_ms();
            if (have_rec && !view_record_current(rec.pose_id, previous_pose_id, now_ms - began_ms))
                have_rec = false;
            ui_note_picture(have_rec ? &rec : NULL, frame.predictedDisplayTime);
            bool immersive = have_rec && rec.mode == 1;
            // What is shown (view.h): the immersive picture, the flat screen
            // or, until the game has answered a pose of this run, nothing.
            // The panel counts only while the newest answer names one.
            float answer[12];
            // An answer has no epoch on the wire. Do not let the last
            // panel override a recenter before a new posed frame arrives.
            bool old_pose = have_rec && rec.pose_id && rec.epoch != g_epoch;
            bool panel_fresh = !old_pose && !recentered && stream_panel(answer);
            enum view_kind view = view_choose(&(struct view_in){
                .have_record = have_rec,
                .record_immersive = immersive,
                .answered = stream_answered(),
                .panel_fresh = panel_fresh,
                .waited_ms = now_ms - began_ms});
            immersive = view == VIEW_IMMERSIVE;
            // The flat screen appears where the head looks whenever it
            // comes back (the first picture, a menu, a cutscene), never
            // where LOCAL happened to face when the app started.
            if (view == VIEW_FLOATING && (was_immersive || !screen_placed)) {
                if (head_ok) {
                    screen_ahead(&head_loc.pose, 2.4f);
                    screen_placed = true;
                } else {
                    view = VIEW_WAIT;
                }
            }
            if (view != VIEW_WAIT) was_immersive = immersive;
            if (recentered) {
                if (have_rec && rec.pose_id)
                    view_panel_recenter(&panel, rec.head.pos, g_origin_p, g_screen_quat);
                else
                    panel.last_ms = 0;
            }
            bool panel_on = view_panel_step(&panel, view, have_rec ? rec.frame_id : 0,
                                            now_ms, panel_fresh ? answer : NULL);
            const float *scr_pos = panel_on ? panel.data : g_screen_pos;
            const float *scr_quat = panel_on ? panel.data + 3 : g_screen_quat;
            struct fov_axis warp[2];
            if (have_rec)
                for (int a = 0; a < 2; a++)
                    record_fov_axis(rec.fov_scale[a], rec.fov_centre, rec.fov_edge_ratio, &warp[a]);
            float scr_w = panel_on ? panel.data[7] : g_screen_width;
            float scr_h = panel_on ? panel.data[8] : 0;
            if (view == VIEW_FLOATING && !panel_on)
                scr_h = scr_w / view_screen_aspect(rec.rect[0], pw, ph, warp[0].scale, warp[1].scale);
            bool main_menu = immersive && (rec.flags & RECORD_FLAG_MAIN_MENU) && rec.epoch == g_epoch;
            bool pointer_active = (panel.interactive || main_menu) && head_ok && !ui_open() &&
                g_state == XR_SESSION_STATE_FOCUSED && sr == XR_SUCCESS;
            if (pointer_live && (!pointer_active || pointer_was_main_menu != main_menu))
                stream_clear_pointers();
            pointer_was_main_menu = main_menu;
            pointer_live = pointer_active;
            // The immersive sample, newest only. The head-look deltas
            // are not sent: an immersive pose is view-only, and the
            // game never turns the player's facing from it.
            if (head_ok && g_state == XR_SESSION_STATE_FOCUSED) {
                struct h2_immersive s = {0};
                const XrPosef *hp = &head_loc.pose;
                s.head_q[0] = hp->orientation.x; s.head_q[1] = hp->orientation.y;
                s.head_q[2] = hp->orientation.z; s.head_q[3] = hp->orientation.w;
                s.head_p[0] = hp->position.x; s.head_p[1] = hp->position.y;
                s.head_p[2] = hp->position.z;
                for (int e = 0; e < 2; e++) {
                    const XrPosef *ep = &views[e].pose;
                    s.eye_q[e][0] = ep->orientation.x; s.eye_q[e][1] = ep->orientation.y;
                    s.eye_q[e][2] = ep->orientation.z; s.eye_q[e][3] = ep->orientation.w;
                    s.eye_p[e][0] = ep->position.x; s.eye_p[e][1] = ep->position.y;
                    s.eye_p[e][2] = ep->position.z;
                    s.eye_fov[e][0] = views[e].fov.angleLeft;
                    s.eye_fov[e][1] = views[e].fov.angleRight;
                    s.eye_fov[e][2] = views[e].fov.angleUp;
                    s.eye_fov[e][3] = views[e].fov.angleDown;
                }
                s.extent[0] = g_swap_w / 2;
                s.extent[1] = g_swap_h;
                s.time = (int64_t)frame.predictedDisplayTime;
                s.id = ++g_pose_id;
                s.epoch = g_epoch;
                s.origin_yaw = g_origin_yaw;
                memcpy(s.origin_p, g_origin_p, sizeof(s.origin_p));
                if (sr == XR_SUCCESS)
                    memcpy(s.hands, hands, sizeof hands);
                else
                    locate_hands(frame.predictedDisplayTime, s.hands);
                s.pad = pad;
                for (int h = 0; h < 2; h++) {
                    // The decoded record is also the compositor submission:
                    // intersect each hand against that eye camera, not today's head pose. The host maps full unwarped eye UV to its UI fit.
                    if (main_menu)
                        pointer_eye_step(&s.pointers[h], &pointer_trigger[h], pointer_active,
                                         &s.hands[h], h == 0 ? pad.lt : pad.rt,
                                         rec.eye[h].pose.pos, rec.eye[h].pose.quat,
                                         rec.eye[h].fov, 2.4f);
                    else
                        pointer_step(&s.pointers[h], &pointer_trigger[h], pointer_active,
                                     &s.hands[h], h == 0 ? pad.lt : pad.rt,
                                     scr_pos, scr_quat, scr_w, scr_h);
                }
                stream_send_immersive(&s);
            }
            if (view == VIEW_WAIT)
                goto empty_frame;
            // The host needs the new pose epoch even while the decoder is
            // still displaying a picture from before a recentre.
            if (immersive && rec.epoch != g_epoch) {
                static uint32_t last_dropped = UINT32_MAX;
                if (last_dropped != rec.epoch) {
                    LOGW("xr: dropping a picture of epoch %u (now %u)",
                         rec.epoch, g_epoch);
                    last_dropped = rec.epoch;
                }
                goto empty_frame;
            }
            // Once a second: how old the shown picture's pose is at
            // display, and how far the head has turned from it - the
            // numbers behind lag and a part-filled view.
            if (immersive) {
                static int tick;
                if (++tick % 72 == 0) {
                    const float *a = rec.eye[0].pose.quat;
                    XrQuaternionf b = views[0].pose.orientation;
                    float dot = fabsf(a[0] * b.x + a[1] * b.y + a[2] * b.z + a[3] * b.w);
                    if (dot > 1.0f)
                        dot = 1.0f;
                    LOGI("xr: picture %llu pose age %.0f ms, head turned %.1f deg since",
                         (unsigned long long)rec.frame_id,
                         (double)(frame.predictedDisplayTime - rec.time_ns) / 1e6,
                         (double)(2.0f * acosf(dot) * 57.29578f));
                }
            }

            uint32_t index;
            CHK(xrAcquireSwapchainImage(g_swapchain, NULL, &index));
            CHK(xrWaitSwapchainImage(g_swapchain,
                &(XrSwapchainImageWaitInfo){
                    .type = XR_TYPE_SWAPCHAIN_IMAGE_WAIT_INFO,
                    .timeout = XR_INFINITE_DURATION}));

            glBindFramebuffer(GL_FRAMEBUFFER, g_framebuffer);
            glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0,
                                   GL_TEXTURE_2D, g_image_textures[index], 0);
            // The menu floats in passthrough. Cinema keeps a dark surround
            // even through its closing frames, with no room leaking in.
            bool passthrough = g_passthrough_on && !immersive && (!panel_on || panel.data[9] > 0);
            glClearColor(0, 0, 0, passthrough ? 0 : 1);
            glClear(GL_COLOR_BUFFER_BIT);
            gl_use_program();

            // the menu laser, from the controller the game names
            float laser_a[3], laser_b[3], laser_hit[3];
            bool laser_on_panel = false, laser = false;
            // A cutscene's screen names a laser 0 thick: none.
            if (pointer_active && panel.interactive) {
                laser = panel_laser(&hands[panel.data[11] > 0.5f ? 1 : 0], scr_pos,
                                    scr_quat, scr_w, scr_h, laser_a, laser_b,
                                    laser_hit, &laser_on_panel);
            }
            // the eye passes: each view into its half of the image
            XrCompositionLayerProjectionView layer_views[2];
            for (uint32_t e = 0; e < 2; e++) {
                layer_views[e].type =
                    XR_TYPE_COMPOSITION_LAYER_PROJECTION_VIEW;
                layer_views[e].next = NULL;
                if (immersive) {
                    const struct record_eye *re = &rec.eye[e];
                    layer_views[e].pose.orientation = (XrQuaternionf){
                        re->pose.quat[0], re->pose.quat[1],
                        re->pose.quat[2], re->pose.quat[3]};
                    layer_views[e].pose.position = (XrVector3f){
                        re->pose.pos[0], re->pose.pos[1], re->pose.pos[2]};
                    layer_views[e].fov = (XrFovf){re->fov[0], re->fov[1],
                                                  re->fov[2], re->fov[3]};
                } else {
                    layer_views[e].pose = views[e].pose;
                    layer_views[e].fov = views[e].fov;
                }
                layer_views[e].subImage.swapchain = g_swapchain;
                layer_views[e].subImage.imageRect.offset =
                    (XrOffset2Di){e == 0 ? 0 : (int32_t)g_swap_w / 2, 0};
                layer_views[e].subImage.imageRect.extent =
                    (XrExtent2Di){(int32_t)g_swap_w / 2, (int32_t)g_swap_h};
                layer_views[e].subImage.imageArrayIndex = 0;

                int32_t viewport[4] = {e == 0 ? 0 : (int32_t)g_swap_w / 2,
                                       0, (int32_t)g_swap_w / 2,
                                       (int32_t)g_swap_h};
                // Inset foveation: the record's inset for this eye, laid
                // over its centre (none in a record without one).
                struct eye_inset inset = {0};
                if (have_rec)
                    record_eye_inset(&rec, (int)e, pw, ph, &inset);
                if (immersive) {
                    // the picture is squeezed (foveated encoding): un-warp
                    // it with the record's own parameters
                    gl_blit_eye(viewport, rec.rect[e], pw, ph, tex_matrix, warp, &inset);
                    ui_draw_lasers(viewport, rec.eye[e].pose.pos, rec.eye[e].pose.quat,
                                   rec.eye[e].fov);
                    continue;
                }
                float fov[4] = {views[e].fov.angleLeft, views[e].fov.angleRight,
                                views[e].fov.angleUp, views[e].fov.angleDown};
                float pos[3] = {views[e].pose.position.x, views[e].pose.position.y,
                                views[e].pose.position.z};
                float quat[4] = {views[e].pose.orientation.x,
                                 views[e].pose.orientation.y,
                                 views[e].pose.orientation.z,
                                 views[e].pose.orientation.w};
                // the eye's part of the picture: the record's rect (an
                // inset frame is an atlas, not two halves), else its half
                float half = e == 0 ? 0.0f : 0.5f;
                float uv[4] = {half, half + 0.5f, 0.0f, 1.0f};
                if (view_eye_rect(rec.rect[e], pw, ph)) {
                    uv[0] = (float)rec.rect[e][0] / (float)pw;
                    uv[1] = (float)(rec.rect[e][0] + rec.rect[e][2]) / (float)pw;
                    uv[2] = (float)rec.rect[e][1] / (float)ph;
                    uv[3] = (float)(rec.rect[e][1] + rec.rect[e][3]) / (float)ph;
                }
                gl_draw_eye(viewport, pos, quat, fov, 0.05f, 100.0f,
                            scr_pos, scr_quat, scr_w,
                            scr_h, uv, pw, ph, tex_matrix, warp, &inset);
                if (laser)
                    draw_laser(viewport, pos, quat, fov, laser_a, laser_b,
                               laser_on_panel, laser_hit, scr_quat, panel.data[9],
                               panel.data[10]);
                ui_draw_lasers(viewport, pos, quat, fov);
            }

            CHK(xrReleaseSwapchainImage(g_swapchain, NULL));

            // layers: passthrough under the projection
            const XrCompositionLayerBaseHeader *layers[5];
            uint32_t nlayers = 0;
            // An immersive picture is the whole view: no passthrough under
            // it (the room would show around the picture's edge) and no
            // source-alpha blend (the picture's alpha is not coverage).
            // Outside the layer the OPAQUE blend mode is black.
            if (passthrough) {
                layers[nlayers++] = (XrCompositionLayerBaseHeader *)&(
                    XrCompositionLayerPassthroughFB){
                    .type = XR_TYPE_COMPOSITION_LAYER_PASSTHROUGH_FB,
                    .layerHandle = g_passthrough_layer,
                    .space = g_local};
            }
            XrCompositionLayerProjection projection = {
                .type = XR_TYPE_COMPOSITION_LAYER_PROJECTION,
                .layerFlags = passthrough ? XR_COMPOSITION_LAYER_BLEND_TEXTURE_SOURCE_ALPHA_BIT : 0,
                .space = g_local,
                .viewCount = 2,
                .views = layer_views,
            };
            layers[nlayers++] =
                (XrCompositionLayerBaseHeader *)&projection;
            // The HUD layer, after the projection and only when the
            // record's hud flag is set: a quad fixed in the head's space,
            // ahead by the record's distance, so a head turn never moves it against the face.
            // The canvas is the one of the picture shown (codec.c).
            XrCompositionLayerQuad hud_quad;
            const struct hud_canvas *hud = immersive ? codec_latched_hud() : NULL;
            // The quad's size and distance are the record's (the game's VR
            // tuning); a record whose pair cannot size a quad shows no HUD.
            if (hud && !hud_quad_valid(rec.hud_fov_deg, rec.hud_distance_m))
                hud = NULL;
            if (hud) {
                if (hud->dirty)
                    g_hud_gen++;
                codec_hud_clean();
                if (hud_upload(hud)) {
                    hud_quad = (XrCompositionLayerQuad){
                        .type = XR_TYPE_COMPOSITION_LAYER_QUAD,
                        // source alpha, premultiplied (OpenXR's default)
                        .layerFlags = HUD_LAYER_FLAGS,
                        .space = g_view,
                        .eyeVisibility = XR_EYE_VISIBILITY_BOTH,
                        .subImage = {.swapchain = g_hud_swapchain,
                                     .imageRect = {{0, 0}, {HUD_W, HUD_H}},
                                     .imageArrayIndex = 0},
                        .pose = {{0, 0, 0, 1}, {0, 0, -rec.hud_distance_m}},
                        .size = {hud_width_m(rec.hud_fov_deg, rec.hud_distance_m),
                                 hud_height_m(rec.hud_fov_deg, rec.hud_distance_m)},
                    };
                    layers[nlayers++] = (XrCompositionLayerBaseHeader *)&hud_quad;
                }
            }
            // The app's own quads, last: the menu or card, the stats.
            nlayers += ui_layers(layers + nlayers, 5 - nlayers, g_local, g_view);
            CHK(xrEndFrame(g_session,
                &(XrFrameEndInfo){
                    .type = XR_TYPE_FRAME_END_INFO,
                    .displayTime = frame.predictedDisplayTime,
                    .environmentBlendMode = g_blend,
                    .layerCount = nlayers,
                    .layers = layers}));
            continue;
        empty_frame:
            // a discarded picture: the frame ends with nothing (black)
            // rather than a stale-epoch view or the room
            {
                const XrCompositionLayerBaseHeader *pt[4];
                uint32_t npt = 0;
                if (g_passthrough_on && !immersive)
                    pt[npt++] = (XrCompositionLayerBaseHeader *)&(
                        XrCompositionLayerPassthroughFB){
                        .type = XR_TYPE_COMPOSITION_LAYER_PASSTHROUGH_FB,
                        .layerHandle = g_passthrough_layer,
                        .space = g_local};
                // no picture (or a dropped one): the card or the menu, still
                npt += ui_layers(pt + npt, 4 - npt, g_local, g_view);
                CHK(xrEndFrame(g_session,
                    &(XrFrameEndInfo){
                        .type = XR_TYPE_FRAME_END_INFO,
                        .displayTime = frame.predictedDisplayTime,
                        .environmentBlendMode = g_blend,
                        .layerCount = npt,
                        .layers = pt}));
            }
        } else {
            // nothing to render: an empty frame keeps the session alive
            CHK(xrEndFrame(g_session,
                &(XrFrameEndInfo){
                    .type = XR_TYPE_FRAME_END_INFO,
                    .displayTime = frame.predictedDisplayTime,
                    .environmentBlendMode =
                        g_blend,
                    .layerCount = 0,
                    .layers = NULL}));
        }
#endif
    }
    return 0;
}
