// h2 quest player: a native OpenXR app that plays the game's eye stream
// (the eye wire, h2-eye-wire/1 on the pose server's port, HEVC) on a floating screen in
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

#include "eye_wire.h"
#include "pose.h"
#include "record.h"
#include "ui_link.h"

#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, "h2quest", __VA_ARGS__)
#define LOGW(...) __android_log_print(ANDROID_LOG_WARN, "h2quest", __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, "h2quest", __VA_ARGS__)

/// The app's shared state: lifecycle flags from the activity thread,
/// everything else owned by the thread that made it.
struct app {
    // activity thread writes, render thread reads
    _Atomic int resumed;
    _Atomic int quit;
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
/// eye wire HELLO leaves out `WIRE_APP_CAP_MAIN10`, and the stream reader
/// drops the connection once ([`codec_take_reconnect`]) to send it.
bool codec_wants_eight_bit(void);
bool codec_take_reconnect(void);
void codec_stop(void);
/// The eye wire's frames in, on the stream's reader thread: a FRAME header
/// (`rec` its render record, NULL for none) takes a decoder input buffer;
/// each slice's bytes are read straight to codec_frame_at (NULL: the frame
/// is dropped, read the bytes away; a pointer is good until the next call,
/// as the frame may move from the heap into a decoder buffer); its
/// HUD payload, if any, goes to codec_frame_hud; codec_frame_end queues it (or reports its drop).
/// codec_frame_abort ends a frame the connection cut off.
void codec_frame_begin(const struct wire_frame *f, const struct render_record *rec,
                       uint64_t t_first_ns);
uint8_t *codec_frame_at(uint32_t offset, size_t len);
void codec_frame_hud(const uint8_t *payload, size_t n);
void codec_frame_end(uint64_t t_done_ns);
void codec_frame_abort(void);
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
/// `display_ns` is the XR frame's predicted display time (XrTime,
/// CLOCK_MONOTONIC): a newly latched picture's DONE carries it.
void codec_update_texture(float *matrix16, int64_t display_ns);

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
/// The rumble the game last asked for (the pose answer's `x-h2-rumble`
/// header: left u16, right u16; an answer without it is 0, 0).
void stream_rumble(uint16_t out[2]);
/// The menu panel the game's newest answer placed (`x-h2-panel`: centre 3,
/// orientation x y z w, width, height, laser thickness, dot diameter, laser
/// hand 0 left 1 right). A fresh panel also gives the caller any new
/// cursor art to upload and free. False when the answer named none.
bool stream_panel(float out[12], struct cursor_settings *cursor, struct cursor_art *art);
void gl_update_cursor(const struct cursor_art *art);
/// Whether the newest pose answer was accepted (the game has the head).
bool stream_answered(void);
/// Whether the eye wire connection is live right now.
bool stream_connected(void);
/// The /eyes bytes received so far, for the bitrate.
uint64_t stream_bytes_total(void);
/// Interrupt just the connection the menu showed, including a blocked read.
void stream_request_reconnect(uint64_t opened_ns);
/// One consistent snapshot of the connection, picture and knock.
struct ui_link stream_link_now(void);
/// Runtime display period for HELLO and STATS, independent of video cadence.
void stream_display_period(int64_t period_ns);
/// The decoder's reports to the game on the eye wire (queued; the
/// connection's writer thread sends them). Times are CLOCK_MONOTONIC ns, 0
/// where the frame never got there.
void stream_frame_done(uint64_t seq, enum wire_outcome outcome, uint64_t t_queued_ns,
                       uint64_t t_decoded_ns, uint64_t t_latched_ns, uint64_t t_display_ns);
/// A frame after `last_good` was lost: the encoder is to repair the picture
/// (a refresh, or with `key` a key picture).
void stream_recover(uint64_t last_good, bool key);
/// Without a /eyes connection, tells the game a controller was pressed
/// (one short POST /knock to 127.0.0.1:8772; at most one per 3 s, off the
/// calling thread). With /eyes live it does nothing.
void stream_knock(void);

// audio.c - the /audio reader, played through AAudio (low latency).
int audio_start(void);
void audio_stop(void);

#endif
