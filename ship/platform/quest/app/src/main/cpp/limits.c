// What this device's video decoders take, logged once at start.
//
// For each decoder of video/avc and video/hevc (android.media.MediaCodecList,
// regular codecs): the widest and tallest size it lists, whether the
// stream's largest frame and rate are supported, the frame rate it holds at
// that size, the bitrate ceiling and the highest profile level constant.
// The stream's size cap and the encoder's level are chosen against these
// lines (docs/extensions/game/vr-head-look.md, "Resolution"). Nothing here
// is fatal: a JNI failure ends the probe quietly.
#include "h2quest.h"

#include <string.h>

// The largest frame and rate the game's stream asks of the decoder
// (`eye_cap` in crates/extensions/game-vr/src/head_pose_server.rs, two eyes;
// the default, inset-foveated stream is about 4108x1916; warp at its cap is 5160x2880).
#define PROBE_W 4096
#define PROBE_H 2304
#define PROBE_FPS 72

static int clear_exc(JNIEnv *env) {
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return 1;
    }
    return 0;
}

// `range.getUpper()` of an android.util.Range<Integer>, or -1.
static int range_upper(JNIEnv *env, jobject range) {
    if (!range) return -1;
    jclass rc = (*env)->FindClass(env, "android/util/Range");
    jclass ic = (*env)->FindClass(env, "java/lang/Integer");
    if (!rc || !ic) {
        clear_exc(env);
        return -1;
    }
    jmethodID upper = (*env)->GetMethodID(env, rc, "getUpper", "()Ljava/lang/Comparable;");
    jmethodID iv = (*env)->GetMethodID(env, ic, "intValue", "()I");
    jobject up = upper ? (*env)->CallObjectMethod(env, range, upper) : NULL;
    if (clear_exc(env) || !up || !iv) return -1;
    int v = (*env)->CallIntMethod(env, up, iv);
    clear_exc(env);
    (*env)->DeleteLocalRef(env, up);
    return v;
}

static jobject call_range(JNIEnv *env, jobject obj, jclass cls, const char *name) {
    jmethodID m = (*env)->GetMethodID(env, cls, name, "()Landroid/util/Range;");
    jobject r = m ? (*env)->CallObjectMethod(env, obj, m) : NULL;
    clear_exc(env);
    return r;
}

/// 1 once a video/hevc decoder lists HEVC Main10 (profile 2, or 0x1000 for
/// Main10 HDR10), 0 when the probe ran and none did, -1 before it ran.
static int g_hevc_main10 = -1;

int codec_hevc_main10(void) { return g_hevc_main10; }

static void probe_decoder(JNIEnv *env, jobject info, jstring mime_j, const char *mime) {
    jclass ic = (*env)->GetObjectClass(env, info);
    jmethodID get_name = (*env)->GetMethodID(env, ic, "getName", "()Ljava/lang/String;");
    jmethodID caps_m = (*env)->GetMethodID(env, ic, "getCapabilitiesForType",
        "(Ljava/lang/String;)Landroid/media/MediaCodecInfo$CodecCapabilities;");
    jstring name_j = (jstring)(*env)->CallObjectMethod(env, info, get_name);
    const char *name = name_j ? (*env)->GetStringUTFChars(env, name_j, NULL) : "?";
    jobject caps = (*env)->CallObjectMethod(env, info, caps_m, mime_j);
    if (clear_exc(env) || !caps) {
        LOGW("decoder %s: no %s capabilities", name, mime);
        goto done;
    }

    jclass cc = (*env)->GetObjectClass(env, caps);
    jmethodID vcm = (*env)->GetMethodID(env, cc, "getVideoCapabilities",
        "()Landroid/media/MediaCodecInfo$VideoCapabilities;");
    jobject vc = (*env)->CallObjectMethod(env, caps, vcm);
    if (clear_exc(env) || !vc) goto done;
    jclass vcc = (*env)->GetObjectClass(env, vc);
    int wmax = range_upper(env, call_range(env, vc, vcc, "getSupportedWidths"));
    int hmax = range_upper(env, call_range(env, vc, vcc, "getSupportedHeights"));
    int bmax = range_upper(env, call_range(env, vc, vcc, "getBitrateRange"));
    jboolean size_ok = (*env)->CallBooleanMethod(env, vc,
        (*env)->GetMethodID(env, vcc, "isSizeSupported", "(II)Z"), PROBE_W, PROBE_H);
    clear_exc(env);
    jboolean rate_ok = (*env)->CallBooleanMethod(env, vc,
        (*env)->GetMethodID(env, vcc, "areSizeAndRateSupported", "(IID)Z"),
        PROBE_W, PROBE_H, (jdouble)PROBE_FPS);
    clear_exc(env);
    jobject rates = (*env)->CallObjectMethod(env, vc,
        (*env)->GetMethodID(env, vcc, "getSupportedFrameRatesFor",
                            "(II)Landroid/util/Range;"), PROBE_W, PROBE_H);
    clear_exc(env);
    int fps = range_upper(env, rates);
    LOGI("decoder %s (%s): up to %dx%d; %dx%d %s, %d fps there (%d fps %s); bitrate up to %d",
         name, mime, wmax, hmax, PROBE_W, PROBE_H, size_ok ? "ok" : "REFUSED", fps,
         PROBE_FPS, rate_ok ? "ok" : "REFUSED", bmax);

    // The highest profile level the decoder lists (profileLevels is a
    // public field array of CodecProfileLevel).
    jfieldID plf = (*env)->GetFieldID(env, cc, "profileLevels",
        "[Landroid/media/MediaCodecInfo$CodecProfileLevel;");
    jobjectArray pls = plf ? (jobjectArray)(*env)->GetObjectField(env, caps, plf) : NULL;
    if (pls) {
        jsize n = (*env)->GetArrayLength(env, pls);
        jclass plc = (*env)->FindClass(env, "android/media/MediaCodecInfo$CodecProfileLevel");
        jfieldID lf = plc ? (*env)->GetFieldID(env, plc, "level", "I") : NULL;
        jfieldID pf = plc ? (*env)->GetFieldID(env, plc, "profile", "I") : NULL;
        int best_level = 0, best_profile = 0;
        bool main10 = false;
        for (jsize i = 0; lf && pf && i < n; i++) {
            jobject pl = (*env)->GetObjectArrayElement(env, pls, i);
            int l = (*env)->GetIntField(env, pl, lf);
            int pr = (*env)->GetIntField(env, pl, pf);
            if (pr == 2 || pr == 0x1000)
                main10 = true;
            if (l > best_level) {
                best_level = l;
                best_profile = (*env)->GetIntField(env, pl, pf);
            }
            (*env)->DeleteLocalRef(env, pl);
        }
        if (!strcmp(mime, "video/hevc")) {
            if (main10)
                g_hevc_main10 = 1;
            else if (g_hevc_main10 < 0)
                g_hevc_main10 = 0;
            LOGI("decoder %s: HEVC Main10 %s", name, main10 ? "listed" : "NOT listed");
        }
        // avc: 0x4000 is level 5.1, 0x8000 is 5.2; hevc main tier:
        // 0x40000 is 5.1, 0x100000 is 5.2, 0x400000 is 6.0.
        LOGI("decoder %s (%s): highest level constant 0x%x (profile %d)",
             name, mime, best_level, best_profile);
    }
done:
    clear_exc(env);
    if (name_j) (*env)->ReleaseStringUTFChars(env, name_j, name);
}

void codec_log_limits(JNIEnv *env) {
    jclass listc = (*env)->FindClass(env, "android/media/MediaCodecList");
    if (!listc) {
        clear_exc(env);
        return;
    }
    jmethodID ctor = (*env)->GetMethodID(env, listc, "<init>", "(I)V");
    jmethodID infos_m = (*env)->GetMethodID(env, listc, "getCodecInfos",
        "()[Landroid/media/MediaCodecInfo;");
    if (!ctor || !infos_m) {
        clear_exc(env);
        return;
    }
    jobject list = (*env)->NewObject(env, listc, ctor, (jint)0); // REGULAR_CODECS
    if (clear_exc(env) || !list) return;
    jobjectArray infos = (jobjectArray)(*env)->CallObjectMethod(env, list, infos_m);
    if (clear_exc(env) || !infos) return;
    jclass ic = (*env)->FindClass(env, "android/media/MediaCodecInfo");
    jmethodID is_enc = (*env)->GetMethodID(env, ic, "isEncoder", "()Z");
    jmethodID types_m = (*env)->GetMethodID(env, ic, "getSupportedTypes",
                                            "()[Ljava/lang/String;");
    jsize n = (*env)->GetArrayLength(env, infos);
    for (jsize i = 0; i < n; i++) {
        jobject info = (*env)->GetObjectArrayElement(env, infos, i);
        if (!(*env)->CallBooleanMethod(env, info, is_enc)) {
            jobjectArray types = (jobjectArray)(*env)->CallObjectMethod(env, info, types_m);
            jsize tn = types ? (*env)->GetArrayLength(env, types) : 0;
            for (jsize t = 0; t < tn; t++) {
                jstring mj = (jstring)(*env)->GetObjectArrayElement(env, types, t);
                const char *m = (*env)->GetStringUTFChars(env, mj, NULL);
                if (!strcmp(m, "video/avc") || !strcmp(m, "video/hevc"))
                    probe_decoder(env, info, mj, m);
                (*env)->ReleaseStringUTFChars(env, mj, m);
                (*env)->DeleteLocalRef(env, mj);
            }
        }
        (*env)->DeleteLocalRef(env, info);
    }
}
