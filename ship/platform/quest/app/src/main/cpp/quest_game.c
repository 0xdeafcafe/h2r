// OpenXR owns the consumer end of the Android surface. Vulkan presents to
// its ANativeWindow directly, without a CPU readback or a video encoder.
#include "quest_game.h"
#include "game_card.h"

#define XR_USE_PLATFORM_ANDROID 1
#define XR_USE_GRAPHICS_API_OPENGL_ES 1
#include <EGL/egl.h>
#include <android/asset_manager_jni.h>
#include <android/native_activity.h>
#include <android/native_window_jni.h>
#include <limits.h>
#include <openxr/openxr_platform.h>
#include <stdio.h>
#include <stdlib.h>
#include "ui_surface.h"

enum { WIDTH = 1920, HEIGHT = 1080 };
static char files[PATH_MAX], libs[PATH_MAX];
static bool linked;
static struct {
    struct game *host;
    ANativeWindow *window;
    XrSwapchain screen;
    struct surface card;
    XrCompositionLayerQuad layer;
    struct quest_screen *controls;
    enum quest_stage stage;
    bool focused, ready, dirty;
    char held[256];
    char error[256];
    JNIEnv *env;
} game;

void game_paths(JNIEnv *env, ANativeActivity *a) {
    files[0] = libs[0] = 0;
    if (a->externalDataPath && strlen(a->externalDataPath) < sizeof files)
        strcpy(files, a->externalDataPath);
    jclass cls = (*env)->GetObjectClass(env, a->clazz);
    jmethodID method = (*env)->GetMethodID(env, cls, "getApplicationInfo",
                                           "()Landroid/content/pm/ApplicationInfo;");
    jobject info = method ? (*env)->CallObjectMethod(env, a->clazz, method) : NULL;
    if (info && !(*env)->ExceptionCheck(env)) {
        jclass ic = (*env)->GetObjectClass(env, info);
        jfieldID field = (*env)->GetFieldID(env, ic, "nativeLibraryDir", "Ljava/lang/String;");
        jstring dir = field ? (*env)->GetObjectField(env, info, field) : NULL;
        const char *s = dir ? (*env)->GetStringUTFChars(env, dir, NULL) : NULL;
        if (s) {
            if (strlen(s) < sizeof libs) strcpy(libs, s);
            (*env)->ReleaseStringUTFChars(env, dir, s);
        }
    }
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    // Here, and not with the first frame: a headset nobody wears draws none,
    // and the computer sends the game's files to it all the same.
    if (files[0] && a->internalDataPath)
        linked = quest_link_begin(files, a->internalDataPath);
}

static void failed(const char *reason, bool retry) {
    if (reason != game.error)
        snprintf(game.error, sizeof game.error, "%s", reason);
    LOGE("standalone: %s", game.error);
    game.ready = false;
    game.dirty = true;
    game.stage = retry ? QUEST_RETRYABLE : QUEST_FAILED;
}

int game_open(XrInstance instance, XrSession session, JNIEnv *env) {
    game.env = env;
    game.dirty = true;
    if (surface_make(&game.card, session, CARD_W, CARD_H) != 0)
        return -1;
    game.controls = quest_screen_new();
    PFN_xrCreateSwapchainAndroidSurfaceKHR create = NULL;
    xrGetInstanceProcAddr(instance, "xrCreateSwapchainAndroidSurfaceKHR",
                          (PFN_xrVoidFunction *)&create);
    // XR_KHR_android_surface_swapchain requires zero format, sampleCount,
    // faceCount, arraySize and mipCount. Never acquire this swapchain.
    XrSwapchainCreateInfo ci = {.type = XR_TYPE_SWAPCHAIN_CREATE_INFO,
        .usageFlags = XR_SWAPCHAIN_USAGE_SAMPLED_BIT, .width = WIDTH, .height = HEIGHT};
    jobject surface = NULL;
    XrResult r = create ? create(session, &ci, &game.screen, &surface)
                        : XR_ERROR_FUNCTION_UNSUPPORTED;
    if (XR_SUCCEEDED(r) && surface)
        game.window = ANativeWindow_fromSurface(env, surface);
    if (!game.window) {
        LOGE("OpenXR Android surface: %d", r);
        failed("OpenXR game surface unavailable. Check headset software.", false);
    }
    return 0;
}

static void start(void) {
    if (!files[0] || !libs[0]) {
        failed("App storage unavailable. Restart the headset app.", false);
        return;
    }
    JNIEnv *env = game.env;
    jclass cls = (*env)->GetObjectClass(env, g.context);
    jmethodID assets = (*env)->GetMethodID(env, cls, "getAssets",
                                           "()Landroid/content/res/AssetManager;");
    jobject obj = assets ? (*env)->CallObjectMethod(env, g.context, assets) : NULL;
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        obj = NULL;
    }
    AAssetManager *mgr = obj ? AAssetManager_fromJava(env, obj) : NULL;
    AAsset *a = mgr ? AAssetManager_open(mgr, "libh2game.so.stamp", AASSET_MODE_BUFFER) : NULL;
    const void *stamp = a ? AAsset_getBuffer(a) : NULL;
    // A paired computer sends the module apart from the app, with its stamp.
    if (stamp || linked) {
        game.host = quest_start(game.window, WIDTH, HEIGHT, files, libs,
                                stamp, stamp ? AAsset_getLength(a) : 0, game.error);
        if (!game.host) failed(game.error, true);
    } else {
        failed("Missing game stamp. Reinstall the game APK.", false);
    }
    if (a) AAsset_close(a);
    if (obj) (*env)->DeleteLocalRef(env, obj);
    (*env)->DeleteLocalRef(env, cls);
}

void game_focus(bool focused) {
    if (game.host && game.focused != focused)
        quest_pause(game.host, !focused);
    game.focused = focused;
}

void game_close(void) {
    if (game.host) quest_stop(game.host);
    quest_screen_free(game.controls);
    if (game.window) ANativeWindow_release(game.window);
    if (game.screen) xrDestroySwapchain(game.screen);
    surface_free(&game.card);
    memset(&game, 0, sizeof game);
}

const XrCompositionLayerBaseHeader *game_layer(
    XrSpace local, const XrPosef *head, bool recenter, bool menu_held,
    const struct h2_pad *pad, uint16_t motors[2]) {
    struct quest_placement placement = {0};
    struct h2_pad input = *pad;
    switch (quest_screen_step(game.controls, head, menu_held, recenter, game.focused,
                              game.stage, &input, &placement)) {
    case QUEST_HIDDEN: return NULL;
    case QUEST_WAIT: break;
    case QUEST_QUIT: g.quit = 1; break;
    case QUEST_RETRY:
        game.error[0] = 0;
        game.stage = QUEST_LOADING;
        game.dirty = true;
        break;
    case QUEST_RUN:
        if (!game.host && linked) {
            char words[sizeof game.held] = "";
            bool held = quest_link_held(words);
            if (strcmp(words, game.held)) {
                strcpy(game.held, words);
                game.dirty = true;
            }
            if (held) break;
        }
        if (!game.host) start();
        if (game.host) {
            int status = quest_frame(game.host, &input, motors, game.error);
            if (status == -1) g.quit = 1;
            else if (status < 0) failed(game.error, false);
            else game.ready = status > 0;
        }
        break;
    }
    if (!game.ready && game.dirty) {
        game_card(&(struct ui_canvas){game.card.px, CARD_W, CARD_H}, game.held, game.error,
                  game.stage == QUEST_RETRYABLE);
        ++game.card.gen;
        if (!surface_submit(&game.card)) return NULL;
        if (game.stage == QUEST_LOADING) game.stage = QUEST_ACTIVE;
        game.dirty = false;
    }
    float width = game.ready ? placement.game_width : placement.card_width;
    float height = width * (game.ready ? (float)HEIGHT / WIDTH : (float)CARD_H / CARD_W);
    game.layer = (XrCompositionLayerQuad){
        .type = XR_TYPE_COMPOSITION_LAYER_QUAD, .space = local,
        .eyeVisibility = XR_EYE_VISIBILITY_BOTH, .pose = placement.pose,
        .size = {width, height},
        .subImage = {
            .swapchain = game.ready ? game.screen : game.card.sc,
            .imageRect.extent = game.ready ? (XrExtent2Di){WIDTH, HEIGHT} : (XrExtent2Di){CARD_W, CARD_H},
        },
    };
    return (const XrCompositionLayerBaseHeader *)&game.layer;
}
