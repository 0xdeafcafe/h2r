// OpenXR owns the consumer end of the Android surface. Vulkan presents to
// its ANativeWindow directly, without a CPU readback or a video encoder.
#include "quest_game.h"
#include "game_card.h"
#include "quest_ui.h"
#include "xrmath.h"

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
static struct {
    struct game *host;
    ANativeWindow *window;
    XrSwapchain screen;
    struct surface card;
    XrCompositionLayerQuad layer;
    XrPosef pose;
    bool placed, focused, ready, dirty, retry, loading_shown;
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
}

static void failed(const char *reason, bool retry) {
    if (reason != game.error)
        snprintf(game.error, sizeof game.error, "%s", reason);
    LOGE("standalone: %s", game.error);
    game.ready = false;
    game.dirty = true;
    game.retry = retry;
}

int game_open(XrInstance instance, XrSession session, JNIEnv *env) {
    game.env = env;
    game.dirty = true;
    if (surface_make(&game.card, session, CARD_W, CARD_H) != 0)
        return -1;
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
    if (stamp) {
        game.host = quest_start(game.window, WIDTH, HEIGHT, files, libs,
                                stamp, AAsset_getLength(a), game.error);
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
    if (game.window) ANativeWindow_release(game.window);
    if (game.screen) xrDestroySwapchain(game.screen);
    surface_free(&game.card);
    memset(&game, 0, sizeof game);
}

const XrCompositionLayerBaseHeader *game_layer(
    XrSpace local, const XrPosef *head, bool recenter, const struct h2_pad *pad,
    uint16_t motors[2]) {
    if (head && (!game.placed || recenter)) {
        float p[] = {head->position.x, head->position.y, head->position.z};
        float q[] = {head->orientation.x, head->orientation.y, head->orientation.z, head->orientation.w};
        float pos[3], quat[4];
        xm_screen_ahead(p, q, 2.4f, pos, quat);
        game.pose = (XrPosef){{quat[0], quat[1], quat[2], quat[3]}, {pos[0], pos[1], pos[2]}};
        game.placed = true;
    }
    if (!game.placed) return NULL;
    if (game.error[0]) {
        if (pad->edge & PAD_B) g.quit = 1;
        if (game.retry && (pad->edge & PAD_A)) {
            game.error[0] = 0;
            game.loading_shown = false;
            game.dirty = true;
        }
    } else if (game.focused && game.loading_shown) {
        if (!game.host) start();
        if (game.host) {
            int status = quest_frame(game.host, pad, motors, game.error);
            if (status == -1) g.quit = 1;
            else if (status < 0) failed(game.error, false);
            else game.ready = status > 0;
        }
    }
    if (!game.ready && game.dirty) {
        // The disc's own dialog when the pack is there; the plain card before it is.
        struct h2q_screen sc = {.kind = 1, .title = game.error[0] ? "CANNOT START GAME" : "LOADING GAME",
            .body = game.error[0] ? game.error : "PLAYING FROM LOCAL STORAGE. NO COMPUTER OR STREAM NEEDED.",
            .prompt_count = game.error[0] ? (game.retry ? 2 : 1) : 2};
        if (game.error[0]) {
            sc.prompt_glyphs[0] = game.retry ? 'A' : 'B';
            sc.prompt_words[0] = game.retry ? "RETRY" : "QUIT";
            sc.prompt_glyphs[1] = 'B';
            sc.prompt_words[1] = "QUIT";
        } else {
            sc.prompt_glyphs[0] = sc.prompt_glyphs[1] = 'S';
            sc.prompt_words[0] = "START";
            sc.prompt_words[1] = "HOLD TO RECENTER";
        }
        if (h2quest_ui_draw(files, &sc, game.card.px, CARD_W, CARD_H) != 0)
            game_card(&(struct ui_canvas){game.card.px, CARD_W, CARD_H}, game.error, game.retry);
        ++game.card.gen;
        if (!surface_submit(&game.card)) return NULL;
        game.loading_shown = !game.error[0];
        game.dirty = false;
    }
    game.layer = (XrCompositionLayerQuad){
        .type = XR_TYPE_COMPOSITION_LAYER_QUAD, .space = local,
        .eyeVisibility = XR_EYE_VISIBILITY_BOTH, .pose = game.pose,
        .size = game.ready ? (XrExtent2Df){3.36f, 1.89f} : (XrExtent2Df){2.4f, 2.4f * CARD_H / CARD_W},
        .subImage = {
            .swapchain = game.ready ? game.screen : game.card.sc,
            .imageRect.extent = game.ready ? (XrExtent2Di){WIDTH, HEIGHT} : (XrExtent2Di){CARD_W, CARD_H},
        },
    };
    return (const XrCompositionLayerBaseHeader *)&game.layer;
}
