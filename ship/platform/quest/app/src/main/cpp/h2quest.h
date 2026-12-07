// h2 quest player: a native OpenXR app that plays the game's eye stream
// (GET /eyes on the pose server, Annex-B HEVC) on a floating screen in
// passthrough, and posts the head's motion to the game (POST /pose,
// {dyaw, dpitch}) - the same protocol the WebXR page speaks.
//
// The stream reaches the headset over adb reverse (the game's
// H2_HEAD_POSE_ADB sets it up), so the app is a plain loopback client.
#ifndef H2QUEST_H
#define H2QUEST_H

#include <jni.h>
#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <GLES3/gl3.h>
#include <android/log.h>

#include "pose.h"
#include "record.h"

#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, "h2quest", __VA_ARGS__)
#define LOGW(...) __android_log_print(ANDROID_LOG_WARN, "h2quest", __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, "h2quest", __VA_ARGS__)

/// The app's shared state: lifecycle flags from the activity thread,
/// everything else owned by the thread that made it.
struct app {
    // activity thread writes, render thread reads
    volatile int resumed;
    volatile int quit;
    JavaVM *vm;
    jobject context; // a global ref, for the codec's JNI

    struct ANativeActivity *activity; // for the menu's Quit
    pthread_t thread; // the render thread (XR + GL)
    int thread_started;
};

extern struct app g;

// codec.c - the stream's decoder, MediaCodec into a GL texture.
/// Prepares the decoder around `tex` (GL_TEXTURE_EXTERNAL_OES, bound and
/// allocated by the caller on the GL thread) and the JVM for the
/// SurfaceTexture JNI. 0 on success.
int codec_start(JNIEnv *env, GLuint tex);
/// Logs the device's avc and hevc decoder limits (limits.c), once at start.
void codec_log_limits(JNIEnv *env);
/// 1 when a hevc decoder lists Main10, 0 when none does, -1 before the probe ran.
int codec_hevc_main10(void);
/// The decoder could not run the stream's HEVC Main10 profile: the next
/// /eyes request asks for 8-bit (`ten=0`), and the stream reader drops
/// the connection once ([`codec_take_reconnect`]) to make that request.
bool codec_wants_eight_bit(void);
bool codec_take_reconnect(void);
void codec_stop(void);
/// One Annex-B access unit in. Owned by the caller only for the call;
/// the HUD SEI is cut out of it in place before the decoder sees it.
void codec_feed(uint8_t *au, size_t len);
/// The render record of the picture the last codec_update_texture
/// latched (matched by its SurfaceTexture timestamp to the PTS the unit
/// went in with), filled into `out`. False for a picture with no record
/// (the preview stream, or a unit the codec dropped): show it floating.
bool codec_latched_record(struct render_record *out);
/// The HUD layer of the picture the last codec_update_texture latched:
/// the canvas with every tile up to that picture's frame id applied, or
/// NULL when the picture's record has no hud flag. GL thread only; valid
/// until the next codec_update_texture. `dirty` says it changed since
/// codec_hud_clean.
const struct hud_canvas *codec_latched_hud(void);
void codec_hud_clean(void);
/// How long the decoder held the newest picture (queued to out), in ms.
float codec_last_decode_ms(void);
/// The decoded size so far, for the screen's aspect.
unsigned codec_width(void);
unsigned codec_height(void);
/// On the GL thread: brings the newest decoded frame into the texture
/// and fills `matrix` with the SurfaceTexture's 4x4 sampler matrix.
void codec_update_texture(float *matrix16);

// stream.c - the /eyes reader and the /pose poster.
int stream_start(void);
void stream_stop(void);
/// Non-blocking: queues one motion to post (the render thread's call).
void stream_send_pose(float dyaw, float dpitch);
/// Non-blocking: queues a recenter to post.
void stream_send_recenter(void);
/// Non-blocking: keeps only the newest sample; the poster sends it as
/// POST /pose {"mode":"immersive", ...} on its persistent connection.
void stream_clear_pointers(void);
void stream_send_immersive(const struct h2_immersive *s);
/// The rumble the game last asked for (the 204 answer'"'"'s `x-h2-rumble`
/// header: left u16, right u16; an answer without it is 0, 0).
void stream_rumble(uint16_t out[2]);
/// The menu panel the game's newest answer placed (`x-h2-panel`: centre 3,
/// orientation x y z w, width, height, laser thickness, dot diameter, laser
/// hand 0 left 1 right); false when the answer named none.
bool stream_panel(float out[12]);
/// Whether the newest pose answer was accepted (the game has the head).
bool stream_answered(void);
/// Whether a /eyes connection is live right now.
bool stream_connected(void);
/// The /eyes bytes received so far, for the bitrate.
uint64_t stream_bytes_total(void);
/// Drops the /eyes connection once; the reader connects again.
void stream_request_reconnect(void);
/// Why the last connection ended or could not be made ("" none), copied into `out`.
void stream_last_close(char *out, size_t cap);
/// When the game was last knocked (view_now_ms clock), 0 never.
uint64_t stream_last_knock_ms(void);
/// Without a /eyes connection, tells the game a controller was pressed
/// (one short POST /knock to 127.0.0.1:8772; at most one per 3 s, off the
/// calling thread). With /eyes live it does nothing.
void stream_knock(void);

// audio.c - the /audio reader, played through AAudio (low latency).
int audio_start(void);
void audio_stop(void);

#endif
