// The OpenXR session: a passthrough room with the game on a floating
// screen, one eye per lens sampling its half of the side-by-side frame,
// and the head's motion posted to the game every frame.
//
// The loader is the vendored Khronos one; on the Quest it finds the
// runtime's service. The GL binding is the ES extension; the swapchain
// images come back as EGLImages wrapped into textures.
#include "h2quest.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES2/gl2ext.h>
#include <math.h>
#include <openxr/openxr.h>
#include <openxr/openxr_platform.h>
#include <string.h>

// the pieces gl.c owns
int gl_init(void);
EGLDisplay gl_display(void);
EGLContext gl_context(void);
GLuint gl_texture(void);
void gl_use_program(void);
void gl_draw_eye(const int32_t viewport[4], const float pos[3],
                 const float quat[4], const float fov[4], float near_z,
                 float far_z, const float screen_pos[3],
                 const float screen_quat[4], float width, float height,
                 float half, const float tex_matrix[16]);

static XrInstance g_instance;
static XrSession g_session;
static XrSpace g_local;
static XrSwapchain g_swapchain;
static uint32_t g_swap_w, g_swap_h;
static GLuint g_framebuffer;
static XrActionSet g_actions;
static XrAction g_trigger;
static XrSessionState g_state;

// the swapchain's images, each an EGLImage wrapped into a texture the
// frame renders into
static GLuint g_image_textures[3];
static uint32_t g_image_count;

// passthrough, when the runtime has it
static bool g_passthrough_on;
static XrPassthroughFB g_passthrough;
static XrPassthroughLayerFB g_passthrough_layer;

static float g_screen_pos[3] = {0.0f, 1.55f, -2.4f};
static float g_screen_quat[4] = {0, 0, 0, 1};
static float g_screen_width = 2.4f;

static const char *xrstr(XrResult r) {
    static char buf[64]; // one caller thread; outlives the log line
    xrResultToString(g_instance, r, buf);
    return buf;
}

#define CHK(call)                                                             \
    do {                                                                      \
        XrResult r_ = (call);                                                 \
        if (r_ != XR_SUCCESS) {                                               \
            LOGE("%s: %s", #call, xrstr(r_));                                 \
            return -1;                                                        \
        }                                                                     \
    } while (0)

static int make_instance(void) {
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
    strcpy(info.engineInfo.engineName, "none");
    info.applicationInfo.apiVersion = XR_CURRENT_API_VERSION;

    // The passthrough extension is asked of the runtime, not of the
    // loader: instance extensions are enumerated before the instance.
    bool passthrough = false;
    uint32_t next = 0;
    if (xrEnumerateInstanceExtensionProperties(NULL, 0, &next, NULL) ==
        XR_SUCCESS) {
        XrExtensionProperties props[16] = {0};
        for (unsigned i = 0; i < 16; i++)
            props[i].type = XR_TYPE_EXTENSION_PROPERTIES;
        if (next < 16) {
            xrEnumerateInstanceExtensionProperties(NULL, next, &next, props);
            for (unsigned i = 0; i < next; i++) {
                if (!strcmp(props[i].extensionName,
                            XR_FB_PASSTHROUGH_EXTENSION_NAME)) {
                    passthrough = true;
                    break;
                }
            }
        }
    }

    const char *exts[] = {XR_KHR_OPENGL_ES_ENABLE_EXTENSION_NAME,
                          XR_FB_PASSTHROUGH_EXTENSION_NAME};
    info.enabledExtensionCount = 1 + (passthrough ? 1 : 0);
    info.enabledExtensionNames = exts;

    CHK(xrCreateInstance(&info, &g_instance));
    LOGI("xr: instance up (passthrough %d)", passthrough);
    return passthrough ? 0 : 1; // 1: up, but no passthrough
}

static int make_session(XrSystemId system, bool passthrough) {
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
    if (passthrough) {
        si.next = &(XrSessionCreateInfoPassthroughFB){
            .type = XR_TYPE_SESSION_CREATE_INFO_PASSTHROUGH_FB,
            .next = &binding,
            .flags = XR_SESSION_CREATE_PASSTHROUGH_BIT_FB,
        };
    }
    CHK(xrCreateSession(g_instance, &si, &g_session));

    XrReferenceSpaceCreateInfo rs = {
        .type = XR_TYPE_REFERENCE_SPACE_CREATE_INFO,
        .referenceSpaceType = XR_REFERENCE_SPACE_TYPE_LOCAL,
        .poseInReferenceSpace = {{0, 0, 0, 1}, {0, 0, 0}},
    };
    CHK(xrCreateReferenceSpace(g_session, &rs, &g_local));
    return 0;
}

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
        .format = GL_RGBA8,
        .sampleCount = 1,
        .width = g_swap_w,
        .height = g_swap_h,
        .faceCount = 1,
        .arraySize = 1,
        .mipCount = 1,
    };
    CHK(xrCreateSwapchain(g_session, &sci, &g_swapchain));

    // Each image is an EGLImage: wrap it into a texture once, the frame
    // renders into that texture through the framebuffer.
    XrSwapchainImageOpenGLESKHR images[3] = {
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
        {.type = XR_TYPE_SWAPCHAIN_IMAGE_OPENGL_ES_KHR},
    };
    CHK(xrEnumerateSwapchainImages(g_swapchain, 3, &g_image_count,
                                   (XrSwapchainImageBaseHeader *)images));
    for (uint32_t i = 0; i < g_image_count; i++) {
        glGenTextures(1, &g_image_textures[i]);
        glBindTexture(GL_TEXTURE_2D, g_image_textures[i]);
        glEGLImageTargetTexture2DOES(GL_TEXTURE_2D, images[i].image);
    }
    glGenFramebuffers(1, &g_framebuffer);
    LOGI("xr: swapchain %ux%u, %u images", g_swap_w, g_swap_h, g_image_count);
    return 0;
}

static int make_actions(void) {
    XrActionSetCreateInfo asi = {
        .type = XR_TYPE_ACTION_SET_CREATE_INFO,
    };
    strcpy(asi.actionSetName, "play");
    strcpy(asi.localizedActionSetName, "play");
    CHK(xrCreateActionSet(g_instance, &asi, &g_actions));
    XrActionCreateInfo ai = {
        .type = XR_TYPE_ACTION_CREATE_INFO,
        .actionType = XR_ACTION_TYPE_BOOLEAN_INPUT,
    };
    strcpy(ai.actionName, "recenter");
    strcpy(ai.localizedActionName, "recenter");
    CHK(xrCreateAction(g_actions, &ai, &g_trigger));
    CHK(xrAttachSessionActionSets(g_session,
        &(XrSessionActionSetsAttachInfo){
            .type = XR_TYPE_SESSION_ACTION_SETS_ATTACH_INFO,
            .countActionSets = 1,
            .actionSets = &g_actions}));

    XrPath profile;
    XrPath trigger_path;
    xrStringToPath(g_instance, "/interaction_profiles/oculus/touch_controller", &profile);
    XrActionSuggestedBinding bindings[2];
    xrStringToPath(g_instance, "/user/hand/left/input/trigger/click", &trigger_path);
    bindings[0] = (XrActionSuggestedBinding){.action = g_trigger, .binding = trigger_path};
    xrStringToPath(g_instance, "/user/hand/right/input/trigger/click", &trigger_path);
    bindings[1] = (XrActionSuggestedBinding){g_trigger, trigger_path};
    CHK(xrSuggestInteractionProfileBindings(g_instance,
        &(XrInteractionProfileSuggestedBinding){
            .type = XR_TYPE_INTERACTION_PROFILE_SUGGESTED_BINDING,
            .interactionProfile = profile,
            .countSuggestedBindings = 2,
            .suggestedBindings = bindings}));
    return 0;
}

static int start_passthrough(bool passthrough) {
    if (!passthrough)
        return 1;
    XrResult r = xrCreatePassthroughFB(g_session,
        &(XrPassthroughCreateInfoFB){
            .type = XR_TYPE_PASSTHROUGH_CREATE_INFO_FB,
            .flags = XR_PASSTHROUGH_IS_RUNNING_AT_CREATION_BIT_FB},
        &g_passthrough);
    if (r != XR_SUCCESS) {
        LOGW("passthrough create: %s", xrstr(r));
        return 1;
    }
    r = xrCreatePassthroughLayerFB(g_session,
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

/// The head's yaw and pitch out of a view pose, in the game's axes
/// (world z-up, yaw from +x towards +y, pitch up positive): the same
/// mapping the page applies.
static void head_angles(const XrPosef *pose, float *yaw, float *pitch) {
    float x = pose->orientation.x, y = pose->orientation.y,
          z = pose->orientation.z, w = pose->orientation.w;
    float eyaw = atan2f(2 * (w * y + x * z), 1 - 2 * (x * x + y * y));
    float epitch = asinf(fmaxf(-1, fminf(1, 2 * (w * x - y * z))));
    *yaw = -eyaw;
    *pitch = epitch;
}

static float wrap_pi(float a) {
    while (a > (float)M_PI) a -= 2 * (float)M_PI;
    while (a < -(float)M_PI) a += 2 * (float)M_PI;
    return a;
}

/// Puts the screen `distance` ahead of the view's yaw, level.
static void screen_ahead(const XrPosef *view, float distance) {
    float yaw, pitch;
    head_angles(view, &yaw, &pitch);
    (void)pitch;
    float eyaw = -yaw; // back to the space's frame
    float fz = cosf(eyaw), fx = -sinf(eyaw); // forward in LOCAL
    g_screen_pos[0] = view->position.x + fx * distance;
    g_screen_pos[1] = view->position.y;
    g_screen_pos[2] = view->position.z + fz * distance;
    g_screen_quat[0] = 0;
    g_screen_quat[1] = sinf(eyaw / 2);
    g_screen_quat[2] = 0;
    g_screen_quat[3] = cosf(eyaw / 2);
}

int xr_run(void) {
    int has_passthrough = make_instance();
    XrSystemId system;
    CHK(xrGetSystem(g_instance,
        &(XrSystemGetInfo){
            .type = XR_TYPE_SYSTEM_GET_INFO,
            .formFactor = XR_FORM_FACTOR_HEAD_MOUNTED_DISPLAY},
        &system));
    if (gl_init() != 0)
        return -1;
    if (make_session(system, has_passthrough == 0) != 0)
        return -1;
    if (make_swapchain(system) != 0)
        return -1;
    if (make_actions() != 0)
        return -1;
    start_passthrough(has_passthrough == 0);

    // the decoder, around the GL texture, on this (GL) thread
    JNIEnv *env = NULL;
    if ((*g.vm)->AttachCurrentThread(g.vm, &env, NULL) != 0) {
        LOGE("no jni on the render thread");
        return -1;
    }
    if (codec_start(env, gl_texture()) != 0)
        return -1;
    if (stream_start() != 0)
        return -1;

    float last_yaw = 0, last_pitch = 0;
    bool have_pose = false, screen_placed = false;

    while (!g.quit) {
        XrFrameWaitInfo wait = {.type = XR_TYPE_FRAME_WAIT_INFO};
        XrFrameState frame = {.type = XR_TYPE_FRAME_STATE};
        CHK(xrWaitFrame(g_session, &wait, &frame));
        CHK(xrBeginFrame(g_session,
            &(XrFrameBeginInfo){.type = XR_TYPE_FRAME_BEGIN_INFO}));

        if (frame.shouldRender && g_state != XR_SESSION_STATE_FOCUSED_HIDDEN &&
            g_state != XR_SESSION_STATE_STOPPING) {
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
                !(vstate.viewStateFlags & XR_VIEW_STATE_POSITION_VALID_BIT)) {
                // the frame stays open until xrEndFrame: end it empty
                CHK(xrEndFrame(g_session,
                    &(XrFrameEndInfo){
                        .type = XR_TYPE_FRAME_END_INFO,
                        .displayTime = frame.predictedDisplayTime,
                        .environmentBlendMode =
                            XR_ENVIRONMENT_BLEND_MODE_ALPHA_BLEND,
                        .layerCount = 0,
                        .layers = NULL}));
                continue;
            }

            // the trigger recenters both the screen and the game's head
            CHK(xrSyncActions(g_session,
                &(XrActionsSyncInfo){
                    .type = XR_TYPE_ACTIONS_SYNC_INFO,
                    .countActiveActionSets = 1,
                    .activeActionSets = &(XrActiveActionSet){
                        .actionSet = g_actions, .subactionPath = XR_NULL_PATH}}));
            XrActionStateBoolean trig = {
                .type = XR_TYPE_ACTION_STATE_BOOLEAN};
            CHK(xrGetActionStateBoolean(g_session,
                &(XrActionStateGetInfo){
                    .type = XR_TYPE_ACTION_STATE_GET_INFO,
                    .action = g_trigger},
                &trig));
            if (trig.isActive && trig.currentState && !trig.wasActive) {
                stream_send_recenter();
                screen_ahead(&views[0].pose, 2.4f);
            }

            // the head's motion, posted as deltas like the page posts it
            float yaw, pitch;
            head_angles(&views[0].pose, &yaw, &pitch);
            if (have_pose && g_state == XR_SESSION_STATE_FOCUSED) {
                stream_send_pose(wrap_pi(yaw - last_yaw), pitch - last_pitch);
            }
            last_yaw = yaw;
            last_pitch = pitch;
            have_pose = true;
            if (!screen_placed) {
                screen_ahead(&views[0].pose, 2.4f);
                screen_placed = true;
            }

            // the newest decoded frame into the texture
            float tex_matrix[16] = {
                1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1};
            codec_update_texture(tex_matrix);

            // the screen's size follows the frame's aspect
            unsigned cw = codec_width(), ch = codec_height();
            float height = ch > 0 ? g_screen_width * (float)ch / (float)cw
                                  : g_screen_width / 2.0f;

            uint32_t index;
            CHK(xrAcquireSwapchainImage(g_swapchain, NULL, &index));
            CHK(xrWaitSwapchainImage(g_swapchain,
                &(XrSwapchainImageWaitInfo){
                    .type = XR_TYPE_SWAPCHAIN_IMAGE_WAIT_INFO,
                    .timeout = XR_INFINITE_DURATION}));

            glBindFramebuffer(GL_FRAMEBUFFER, g_framebuffer);
            glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0,
                                   GL_TEXTURE_2D, g_image_textures[index], 0);
            glClearColor(0, 0, 0, 1);
            glClear(GL_COLOR_BUFFER_BIT);
            gl_use_program();

            // the eye passes: each view into its half of the image
            XrCompositionLayerProjectionView layer_views[2];
            for (uint32_t e = 0; e < 2; e++) {
                layer_views[e].type =
                    XR_TYPE_COMPOSITION_LAYER_PROJECTION_VIEW;
                layer_views[e].pose = views[e].pose;
                layer_views[e].fov = views[e].fov;
                layer_views[e].subImage.swapchain = g_swapchain;
                layer_views[e].subImage.imageRect.offset =
                    (XrOffset2Di){e == 0 ? 0 : (int32_t)g_swap_w / 2, 0};
                layer_views[e].subImage.imageRect.extent =
                    (XrExtent2Di){(int32_t)g_swap_w / 2, (int32_t)g_swap_h};
                layer_views[e].subImage.imageArrayIndex = 0;

                float fov[4] = {views[e].fov.angleLeft, views[e].fov.angleRight,
                                views[e].fov.angleUp, views[e].fov.angleDown};
                float pos[3] = {views[e].pose.position.x, views[e].pose.position.y,
                                views[e].pose.position.z};
                float quat[4] = {views[e].pose.orientation.x,
                                 views[e].pose.orientation.y,
                                 views[e].pose.orientation.z,
                                 views[e].pose.orientation.w};
                int32_t viewport[4] = {e == 0 ? 0 : (int32_t)g_swap_w / 2,
                                       0, (int32_t)g_swap_w / 2,
                                       (int32_t)g_swap_h};
                gl_draw_eye(viewport, pos, quat, fov, 0.05f, 100.0f,
                            g_screen_pos, g_screen_quat, g_screen_width,
                            height, e == 0 ? 0.0f : 0.5f, tex_matrix);
            }

            CHK(xrReleaseSwapchainImage(g_swapchain, NULL));

            // layers: passthrough under the projection
            const XrCompositionLayerBaseHeader *layers[2];
            uint32_t nlayers = 0;
            if (g_passthrough_on) {
                layers[nlayers++] = (XrCompositionLayerBaseHeader *)&(
                    XrCompositionLayerPassthroughFB){
                    .type = XR_TYPE_COMPOSITION_LAYER_PASSTHROUGH_FB,
                    .layerHandle = g_passthrough_layer,
                    .space = g_local};
            }
            XrCompositionLayerProjection projection = {
                .type = XR_TYPE_COMPOSITION_LAYER_PROJECTION,
                .layerFlags = XR_COMPOSITION_LAYER_BLEND_TEXTURE_SOURCE_ALPHA_BIT,
                .space = g_local,
                .viewCount = 2,
                .views = layer_views,
            };
            layers[nlayers++] =
                (XrCompositionLayerBaseHeader *)&projection;
            CHK(xrEndFrame(g_session,
                &(XrFrameEndInfo){
                    .type = XR_TYPE_FRAME_END_INFO,
                    .displayTime = frame.predictedDisplayTime,
                    .environmentBlendMode = XR_ENVIRONMENT_BLEND_MODE_ALPHA_BLEND,
                    .layerCount = nlayers,
                    .layers = layers}));
        } else {
            // nothing to render: an empty frame keeps the session alive
            CHK(xrEndFrame(g_session,
                &(XrFrameEndInfo){
                    .type = XR_TYPE_FRAME_END_INFO,
                    .displayTime = frame.predictedDisplayTime,
                    .environmentBlendMode =
                        XR_ENVIRONMENT_BLEND_MODE_ALPHA_BLEND,
                    .layerCount = 0,
                    .layers = NULL}));
        }

        XrEventDataBuffer ev = {.type = XR_TYPE_EVENT_DATA_BUFFER,
                                .next = NULL};
        while (xrPollEvent(g_instance, &ev) == XR_SUCCESS) {
            if (ev.type == XR_TYPE_EVENT_DATA_SESSION_STATE_CHANGED) {
                XrEventDataSessionStateChanged *s =
                    (XrEventDataSessionStateChanged *)&ev;
                g_state = s->state;
                LOGI("xr: session state %u", g_state);
                if (g_state == XR_SESSION_STATE_STOPPING) {
                    xrEndSession(g_session);
                    return 0;
                }
            }
            ev = (XrEventDataBuffer){.type = XR_TYPE_EVENT_DATA_BUFFER};
        }
    }
    return 0;
}
