// The stream's decoder: MediaCodec straight into a GL texture.
//
// The eye wire's frames go in as they arrive (stream.c): a FRAME header
// takes a decoder input buffer and each SLICE is read straight into it,
// so a unit is normally copied once, off the socket. A decoder with no
// input buffer free at the FRAME header is asked again as the slices
// arrive, the bytes waiting on the heap meanwhile. The first frame is a key one;
// its VPS/SPS/PPS (everything ahead of the IDR slice) become csd-0 -
// Annex-B is what Android expects for video/hevc. The decoder is configured into a Surface wrapped around a
// SurfaceTexture the GL thread owns. The reader creates, feeds and deletes
// the decoder. Its output thread releases decoded pictures to the surface
// as soon as they are ready. Only the GL thread calls updateTexImage.
// ship/platform/quest/test/codec_test.c runs this file on the host.
#include "h2quest.h"
#include "eye_wire.h"
#include "texture_stats.h"

#include <android/native_window.h>
#include <android/native_window_jni.h>
#include <media/NdkMediaCodec.h>
#include <media/NdkMediaFormat.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static AMediaCodec *g_codec;
static AMediaFormat *g_format;
static ANativeWindow *g_window;
static jobject g_st;     // android.graphics.SurfaceTexture (global ref)
static jobject g_surface; // android.view.Surface around it (global ref)
static JNIEnv *g_jni;   // the thread that ran codec_start (GL thread)
static jmethodID g_update, g_matrix, g_timestamp;

/// Shared frame records, stage counters and surface queue. Never wait for
/// a MediaCodec buffer while holding this lock.
static pthread_mutex_t g_codec_lock = PTHREAD_MUTEX_INITIALIZER;

/// The wire frames in flight, keyed by the PTS each went in with (a frame
/// interval apart, never reused: the wire's seq restarts with each
/// connection). The picture a SurfaceTexture latches
/// carries that PTS (as nanoseconds), so the record of what was drawn is
/// found by timestamp, not by counting frames.
#define RECORDS 64
static struct {
    uint64_t pts_us;
    bool used;
    uint64_t seq;
    bool stamped; // the frame carried a render record
    bool reported; // its DONE went out
    struct render_record rec;
    // CLOCK_MONOTONIC ns at each stage: the unit complete off the socket,
    // queued into the decoder, its picture out of the decoder.
    uint64_t t_recv, t_queued, t_out;
} g_records[RECORDS];
static struct render_record g_latched; // the last updateTexImage's record
static _Atomic uint64_t g_decode_ns;  // the newest picture's time in the decoder
float codec_last_decode_ms(void) { return (float)((double)g_decode_ns / 1e6); }

/// The HUD layer. Units' HUD payloads wait by frame id (the stream thread
/// stores, the GL thread applies); the canvas is the GL thread's. A
/// picture latched at frame id N shows the canvas with every payload up
/// to N applied in order, also those of units the decoder dropped, since
/// the tiles are differences against the one before.
static pthread_mutex_t g_hud_lock = PTHREAD_MUTEX_INITIALIZER;
static struct {
    uint8_t *data;
    size_t len;
    uint64_t frame_id;
} g_hud_pending[RECORDS];
static struct hud_canvas g_hud;
static uint64_t g_hud_applied; // the last frame id applied
static bool g_hud_have_applied;
static bool g_hud_shown; // the latched picture has a HUD
static bool g_have_latched;
/// The decoder's input clock: one frame at 72 fps per queued unit, from
/// one (a zero PTS names no picture).
#define FRAME_US 13889
static uint64_t g_pts_us;
/// At most two pictures handed to SurfaceTexture since the last latch.
/// Keep one spare slot for the picture replacing a late one. If XR pauses,
/// stop releasing buffers rather than building up a queue on the surface.
static uint64_t g_surface_pts[2];
static unsigned g_pending;
static pthread_cond_t g_surface_room = PTHREAD_COND_INITIALIZER;
static pthread_t g_output;
static void *output_loop(void *arg);
static uint64_t g_texture_pts; // GL thread only
#define IDENTITY {1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1}
static float g_texture_matrix[16] = IDENTITY;
static const float k_identity[16] = IDENTITY;

/// How long the last slice's frame waits for an input buffer.
#define INPUT_WAIT_US 6000
/// Retry a recovery if the feedback or its reply got lost.
#define REASK_NS 250000000ull

static unsigned slot_of(uint64_t pts) {
    return (unsigned)((pts / FRAME_US) % RECORDS);
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

/// What the stage log sums up once a second ([`stage_report`]): counts,
/// and per stage the sum and the worst, in ns. The GL thread owns these
/// fields except for reader and output counts under g_codec_lock.
static struct stage_stats {
    unsigned rx, fed, dropped, aged, decoded, skipped, shown, fresh_textures;
    uint64_t n;
    double recv_queued, queued_out, out_shown, total, age;
    double max_queued_out, max_total, max_age;
    uint64_t since;
} g_stage;

/// Distinct access-unit timestamps observed on the SurfaceTexture. These
/// describe texture updates, not successful xrEndFrame submissions: the
/// XR loop may sample the same texture many times between decoder outputs.
/// Gaps are measured between fresh texture observations. `current` in the
/// report is the ongoing gap since the last fresh texture; it may exceed
/// `longest` until another fresh texture arrives and completes that gap.
static struct texture_stats g_texture_stats;

static void reset_texture_stats(void) {
    texture_stats_reset(&g_texture_stats);
    memset(&g_stage, 0, sizeof g_stage);
    g_stage.since = 0;
}

static void stage_report(uint64_t now) {
    if (!g_stage.since) {
        g_stage.since = now;
        return;
    }
    if (now - g_stage.since < 1000000000ull)
        return;
    pthread_mutex_lock(&g_codec_lock);
    struct stage_stats sample = g_stage;
    memset(&g_stage, 0, sizeof g_stage);
    g_stage.since = now;
    pthread_mutex_unlock(&g_codec_lock);
    double aged = sample.aged ? (double)sample.aged : 1.0;
    double n = sample.n ? (double)sample.n : 1.0;
    double elapsed_s = (double)(now - sample.since) / 1e9;
    double fresh_rate = elapsed_s > 0.0 ? sample.fresh_textures / elapsed_s : 0.0;
    uint64_t current_texture_gap_ns = texture_stats_current_gap(&g_texture_stats, now);
    char fresh_textures[160];
    if (g_texture_stats.last_ns) {
        if (g_texture_stats.gap_count) {
            snprintf(fresh_textures, sizeof fresh_textures,
                     "fresh texture PTS %.1f/s, gap ms last/max complete/current %.0f/%.0f/%.0f",
                     fresh_rate, g_texture_stats.last_gap_ns / 1e6,
                     g_texture_stats.longest_gap_ns / 1e6, current_texture_gap_ns / 1e6);
        } else {
            snprintf(fresh_textures, sizeof fresh_textures,
                     "fresh texture PTS %.1f/s, gap ms last/max complete n/a, current %.0f",
                     fresh_rate, current_texture_gap_ns / 1e6);
        }
    } else {
        snprintf(fresh_textures, sizeof fresh_textures,
                 "fresh texture PTS %.1f/s, gap ms last/max complete/current n/a (no fresh PTS)",
                 fresh_rate);
    }
    LOGI("codec: 1 s rx %u fed %u dropped %u | out %u skipped %u shown %u | "
         "recv->queued %.1f, queued->out %.1f (max %.0f), out->shown %.1f, "
         "recv->shown %.1f (max %.0f) ms | unit age at recv %.0f (max %.0f) ms | %s",
         sample.rx, sample.fed, sample.dropped, sample.decoded,
         sample.skipped, sample.shown, sample.recv_queued / n / 1e6,
         sample.queued_out / n / 1e6, sample.max_queued_out / 1e6,
         sample.out_shown / n / 1e6, sample.total / n / 1e6,
         sample.max_total / 1e6, sample.age / aged / 1e6, sample.max_age / 1e6,
         fresh_textures);
}

static bool g_started;      // configured and running
static _Atomic unsigned g_width, g_height;

// The two eyes side by side at the tuning's largest `stream.eye_cap`
// (3276x3600 an eye at VR Resolution 100, 125 percent at most; the
// c2.qti.hevc.decoder takes up to 8192x8192).
#define MAX_W 8192
#define MAX_H 4608

#define START_CODE_AT(b, i) \
    ((b)[(i)] == 0 && (b)[(i) + 1] == 0 && (b)[(i) + 2] == 0 && (b)[(i) + 3] == 1)

/// Where the IDR slice starts in a key access unit, or 0 (treat the
/// whole unit as the first buffer when no IDR is found). HEVC's two-byte
/// NAL header keeps the type in bits 1 to 6 of the first: 16 to 21 are
/// the IRAP pictures.
static size_t idr_offset(const uint8_t *p, size_t n) {
    // VideoToolbox writes slices behind the short start code (00 00 01):
    // only the delimiter and the parameter sets carry the long one.
    for (size_t i = 0; i + 4 < n; i++) {
        int t = (p[i + 3] >> 1) & 0x3f;
        if (p[i] == 0 && p[i + 1] == 0 && p[i + 2] == 1 && t >= 16 && t <= 21)
            return i > 0 && p[i - 1] == 0 ? i - 1 : i;
    }
    return 0;
}

/// HEVC general_profile_idc (1 Main, 2 Main10) of the first SPS (NAL type
/// 33) in the first 512 bytes of `p`, or 0 when there is none. The SPS
/// NAL header is two bytes, then the VPS id / sub-layer byte, then the
/// profile_tier_level's first byte whose low five bits are the profile.
static int sps_profile(const uint8_t *p, size_t n) {
    if (n > 512)
        n = 512;
    for (size_t i = 0; i + 7 < n; i++) {
        if (p[i] == 0 && p[i + 1] == 0 && p[i + 2] == 1 && ((p[i + 3] >> 1) & 0x3f) == 33)
            return p[i + 6] & 0x1f;
    }
    return 0;
}

/// The profile the running decoder was configured for (0: none yet), and
/// whether Main10 could not be decoded here, so the stream asks for 8-bit.
static int g_profile;
static bool g_eight_bit;
static bool g_reconnect;

bool codec_wants_eight_bit(void) { return g_eight_bit; }

bool codec_take_reconnect(void) {
    bool r = g_reconnect;
    g_reconnect = false;
    return r;
}

/// A Main10 stream this decoder cannot run: say so once and have the
/// game stream 8-bit Main (the next eye wire HELLO leaves out
/// `WIRE_APP_CAP_MAIN10`, which the game honours until the next client).
static void main10_unusable(const char *why) {
    if (!g_eight_bit)
        LOGE("codec: HEVC Main10 cannot be decoded here (%s); asking the game for 8-bit", why);
    g_eight_bit = true;
    g_reconnect = true;
}

/// Set by the output thread when the decoder reports an error; the reader
/// deletes it at the next frame.
static bool g_dead;
/// Main10 decoder failures with no picture out between them.
static _Atomic int g_ten_fails;

/// Deletes the decoder; the next key configures another. Reader thread.
static void decoder_destroy(void) {
    pthread_mutex_lock(&g_codec_lock);
    bool join = g_started;
    g_started = false;
    pthread_cond_broadcast(&g_surface_room);
    pthread_mutex_unlock(&g_codec_lock);
    // The output thread may be in a bounded dequeue or releasing a buffer.
    // Its codec stays valid through both, including on a profile change.
    if (join)
        pthread_join(g_output, NULL);
    pthread_mutex_lock(&g_codec_lock);
    AMediaCodec *c = g_codec;
    g_codec = NULL;
    g_dead = false;
    g_pending = 0;
    pthread_mutex_unlock(&g_codec_lock);
    if (c) {
        AMediaCodec_stop(c);
        AMediaCodec_delete(c);
    }
}

/// The running decoder broke. Three times running on Main10 means this
/// decoder cannot take it: the game is asked for 8-bit.
static void decoder_failed(const char *what, int code) {
    LOGE("codec: %s: %d - the decoder rebuilds at the next key", what, code);
    if (g_profile == 2 && ++g_ten_fails >= 3)
        main10_unusable("the decoder keeps failing");
    decoder_destroy();
}

int codec_start(JNIEnv *env, GLuint tex) {
    reset_texture_stats();
    g_jni = env;
    codec_log_limits(env);

    // The SurfaceTexture bound to our external texture, and a Surface
    // around it for the decoder. 2048x1024 covers any halved frame the
    // server sends today.
    jclass stc = (*env)->FindClass(env, "android/graphics/SurfaceTexture");
    if (!stc) {
        LOGE("no SurfaceTexture class");
        return -1;
    }
    jmethodID ctor = (*env)->GetMethodID(env, stc, "<init>", "(I)V");
    jmethodID sizing = (*env)->GetMethodID(env, stc, "setDefaultBufferSize", "(II)V");
    g_update = (*env)->GetMethodID(env, stc, "updateTexImage", "()V");
    g_matrix = (*env)->GetMethodID(env, stc, "getTransformMatrix", "([F)V");
    g_timestamp = (*env)->GetMethodID(env, stc, "getTimestamp", "()J");
    jobject st = (*env)->NewObject(env, stc, ctor, (jint)tex);
    (*env)->CallVoidMethod(env, st, sizing, (jint)2048, (jint)1024);
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        LOGW("SurfaceTexture sizing threw; using the default");
    }

    jclass sc = (*env)->FindClass(env, "android/view/Surface");
    jmethodID sctor = (*env)->GetMethodID(env, sc, "<init>",
                                          "(Landroid/graphics/SurfaceTexture;)V");
    jobject surface = (*env)->NewObject(env, sc, sctor, st);

    g_st = (*env)->NewGlobalRef(env, st);
    g_surface = (*env)->NewGlobalRef(env, surface);
    (*env)->DeleteLocalRef(env, st);
    (*env)->DeleteLocalRef(env, surface);

    g_window = ANativeWindow_fromSurface(env, g_surface);
    if (!g_window) {
        LOGE("no ANativeWindow from the surface");
        return -1;
    }
    LOGI("codec: SurfaceTexture ready");
    return 0;
}

/// Configures and starts the decoder once the first key AU is at hand.
/// Each key AU retries while the decoder has not come up, so a failed
/// attempt must leave nothing behind.
static int configure(const uint8_t *csd, size_t csd_len, int profile) {
    bool ten = profile == 2;
    if (ten && codec_hevc_main10() == 0) {
        main10_unusable("no hevc decoder lists Main10");
        return -1;
    }
    if (g_codec) {
        AMediaCodec_delete(g_codec);
        g_codec = NULL;
    }
    if (g_format) {
        AMediaFormat_delete(g_format);
        g_format = NULL;
    }
    // The normal HEVC decoder by name: its bitrate ceiling is 160 Mbit/s;
    // the low-latency variant the type lookup may return stops at 70.
    // Low latency is asked for by KEY_LOW_LATENCY below instead.
    g_codec = AMediaCodec_createCodecByName("c2.qti.hevc.decoder");
    if (!g_codec)
        g_codec = AMediaCodec_createDecoderByType("video/hevc");
    if (!g_codec) {
        LOGE("no video/hevc decoder on this device");
        return -1;
    }
    g_format = AMediaFormat_new();
    AMediaFormat_setString(g_format, AMEDIAFORMAT_KEY_MIME, "video/hevc");
    // configure refuses a video format without a size (-10000); the
    // stream's SPS carries the real one, this only has to cover it.
    AMediaFormat_setInt32(g_format, AMEDIAFORMAT_KEY_WIDTH, 4096);
    AMediaFormat_setInt32(g_format, AMEDIAFORMAT_KEY_HEIGHT, 2304);
    // The largest frame the server sends (`eye_cap`, two eyes: MAX_W x
    // MAX_H); a smaller one changes the size in place.
    AMediaFormat_setInt32(g_format, "max-width", MAX_W);
    AMediaFormat_setInt32(g_format, "max-height", MAX_H);
    // A key unit at 150 Mbit/s runs 1 to 2 MB; the decoder's input buffers take it.
    AMediaFormat_setInt32(g_format, AMEDIAFORMAT_KEY_MAX_INPUT_SIZE, 8 << 20);
    // The colour the stream means (its VUI says the same): BT.709 matrix
    // (color-standard 1), limited range (color-range 2). The decoder
    // converts YUV to RGB by these when it does not read the VUI; a
    // guess of BT.601 shifts every hue.
    AMediaFormat_setInt32(g_format, "color-standard", 1);
    AMediaFormat_setInt32(g_format, "color-range", 2);
    // Main10 (profile 2): the decoder is told, so it picks its 10-bit
    // output and the SurfaceTexture takes a 10-bit buffer (sampled through
    // the external OES sampler as it is, no banding re-introduced).
    if (ten)
        AMediaFormat_setInt32(g_format, "profile", 2);
    AMediaFormat_setBuffer(g_format, "csd-0", csd, csd_len);
    // Low latency: output a frame as soon as it is decoded instead of
    // after the reorder window the SPS allows (KEY_LOW_LATENCY, API 30),
    // realtime priority, an operating rate above the stream's, and the
    // Qualcomm decoder's own switches (the Quest's c2.qti.hevc.decoder
    // reads them; a decoder that does not know a key ignores it).
    AMediaFormat_setInt32(g_format, "low-latency", 1);
    AMediaFormat_setInt32(g_format, "priority", 0);
    AMediaFormat_setInt32(g_format, "operating-rate", 72);
    AMediaFormat_setInt32(g_format, "vendor.qti-ext-dec-low-latency.enable", 1);
    AMediaFormat_setInt32(g_format, "vendor.rtc-ext-dec-low-latency.enable", 1);
    // Output in decode order: no reorder buffer to fill before a picture
    // leaves (the stream has no B-frames).
    AMediaFormat_setInt32(g_format, "vendor.qti-ext-dec-picture-order.enable", 1);
    media_status_t st = AMediaCodec_configure(g_codec, g_format, g_window, NULL, 0);
    if (st != AMEDIA_OK) {
        LOGE("configure: %d", (int)st);
        if (ten)
            main10_unusable("configure refused");
        return -1;
    }
    st = AMediaCodec_start(g_codec);
    if (st != AMEDIA_OK) {
        LOGE("start: %d", (int)st);
        if (ten)
            main10_unusable("start refused");
        return -1;
    }
    pthread_mutex_lock(&g_codec_lock);
    g_profile = profile;
    g_dead = false;
    int err = pthread_create(&g_output, NULL, output_loop, NULL);
    g_started = err == 0;
    pthread_mutex_unlock(&g_codec_lock);
    if (err) {
        LOGE("codec: starting output thread: %d", err);
        decoder_destroy();
        return -1;
    }
    LOGI("codec: running HEVC %s (csd %zu bytes)", ten ? "Main10 (10-bit, P010 decode)" : "Main (8-bit)", csd_len);
    return 0;
}

/// The frame being read off the socket (the reader thread's alone): where
/// its slices go and what becomes of it.
static struct {
    bool active;
    uint64_t seq;
    uint16_t flags;
    uint32_t bytes;
    bool stamped;
    struct render_record rec;
    uint64_t t_first;
    // where the bytes go: a decoder input buffer, or the heap (a key unit,
    // or a delta still waiting for a buffer)
    uint32_t received; // slice bytes so far
    ssize_t idx;
    uint8_t *buf;
    uint8_t *heap;
    // set when the frame is dropped, and why
    bool drop;
    enum wire_outcome why;
} g_cur;

/// After a frame was lost, only a key or a refresh may follow it in
/// (eye_wire.h, wire_decodable); the reader thread's.
static bool g_lost;
static uint64_t g_last_good;
/// The recovery asked for and not yet seen (0 none, 1 refresh, 2 key).
static int g_asked;
static uint64_t g_asked_ns;
/// The connection's newest frame; one not above it starts another.
static uint64_t g_seen_seq;
static bool g_seen;

static void ask_recovery(bool want_key) {
    int level = want_key || g_asked == 2 ? 2 : 1;
    uint64_t now = now_ns();
    g_lost = true;
    if (level <= g_asked && now - g_asked_ns < REASK_NS)
        return;
    stream_recover(g_last_good, level == 2);
    g_asked = level;
    g_asked_ns = now;
}

/// A new connection: its DONEs and RECOVERs know nothing of the last one.
static void connection_began(void) {
    pthread_mutex_lock(&g_codec_lock);
    for (int i = 0; i < RECORDS; i++)
        g_records[i].reported = true;
    pthread_mutex_unlock(&g_codec_lock);
    g_last_good = 0;
    g_asked = 0;
}

/// A frame the decoder never takes: its DONE, and (for a loss the game
/// does not know of) a RECOVER so the encoder repairs the picture.
static void drop_frame(enum wire_outcome why, bool recover, bool want_key) {
    if (!g_cur.drop) {
        pthread_mutex_lock(&g_codec_lock);
        g_stage.dropped++;
        pthread_mutex_unlock(&g_codec_lock);
    }
    g_cur.drop = true;
    g_cur.why = why;
    if (recover)
        ask_recovery(want_key);
}

/// Gives back the frame's input buffer, unused.
static void return_input(void) {
    if (g_cur.idx >= 0 && g_codec)
        AMediaCodec_queueInputBuffer(g_codec, (size_t)g_cur.idx, 0, 0, 0, 0);
    g_cur.idx = -1;
    g_cur.buf = NULL;
}

/// Tries for the frame's input buffer, waiting at most `wait_us`; bytes
/// already on the heap move into it. False when the frame is to be
/// dropped; true with `g_cur.buf` still NULL when none is free yet.
static bool take_input(int64_t wait_us) {
    ssize_t idx = AMediaCodec_dequeueInputBuffer(g_codec, wait_us);
    if (idx == AMEDIACODEC_INFO_TRY_AGAIN_LATER)
        return true;
    if (idx < 0) {
        decoder_failed("dequeueInputBuffer", (int)idx);
        drop_frame(WIRE_ERROR, true, true);
        return false;
    }
    size_t cap = 0;
    uint8_t *buf = AMediaCodec_getInputBuffer(g_codec, (size_t)idx, &cap);
    g_cur.idx = idx;
    if (!buf || cap < g_cur.bytes) {
        LOGW("input buffer %zu < frame %u", cap, g_cur.bytes);
        return_input();
        drop_frame(WIRE_ERROR, true, false);
        return false;
    }
    g_cur.buf = buf;
    if (g_cur.heap) {
        memcpy(buf, g_cur.heap, g_cur.received);
        free(g_cur.heap);
        g_cur.heap = NULL;
    }
    return true;
}

/// Keeps a HUD payload for the frame id it belongs to; the GL thread
/// applies it when that picture (or a later one) is latched.
static void hud_keep(uint64_t frame_id, uint8_t *payload, size_t n) {
    unsigned s = (unsigned)(frame_id % RECORDS);
    pthread_mutex_lock(&g_hud_lock);
    free(g_hud_pending[s].data);
    g_hud_pending[s].data = payload;
    g_hud_pending[s].len = n;
    g_hud_pending[s].frame_id = frame_id;
    pthread_mutex_unlock(&g_hud_lock);
}

void codec_frame_begin(const struct wire_frame *f, const struct render_record *rec,
                       uint64_t t_first_ns) {
    if (g_cur.active)
        codec_frame_abort();
    memset(&g_cur, 0, sizeof g_cur);
    g_cur.active = true;
    g_cur.seq = f->seq;
    g_cur.flags = f->flags;
    g_cur.bytes = f->bytes;
    g_cur.t_first = t_first_ns;
    g_cur.idx = -1;
    if (rec) {
        g_cur.rec = *rec;
        g_cur.stamped = true;
    }
    if (g_seen && f->seq <= g_seen_seq)
        connection_began();
    g_seen = true;
    g_seen_seq = f->seq;
    pthread_mutex_lock(&g_codec_lock);
    bool dead = g_dead;
    g_stage.rx++;
    pthread_mutex_unlock(&g_codec_lock);
    if (dead)
        decoder_failed("dequeueOutputBuffer", 0);
    if (f->bytes == 0 || f->bytes > (8u << 20)) {
        drop_frame(WIRE_ERROR, true, false);
        return;
    }
    if (f->flags & (WIRE_FRAME_KEY | WIRE_FRAME_REFRESH))
        g_asked = 0; // answered; losing this one asks again
    if (!wire_decodable(&g_lost, f->flags)) {
        drop_frame(WIRE_SKIPPED, true, false);
        return;
    }
    if (!g_started || (f->flags & WIRE_FRAME_KEY)) {
        // A key unit is kept whole: with no decoder yet its parameter sets
        // configure one, and with one running its SPS's profile is checked
        // first (a change of bit depth rebuilds the decoder). Keys are rare:
        // the first frame and recoveries.
        if (!(f->flags & WIRE_FRAME_KEY)) {
            // no decoder, and only a key can configure one
            drop_frame(WIRE_SKIPPED, true, true);
            return;
        }
        g_cur.heap = malloc(f->bytes);
        if (!g_cur.heap)
            drop_frame(WIRE_ERROR, true, true);
        return;
    }
    // The input buffer now, so the slices land in it as they arrive. With
    // none free the bytes wait on the heap and each slice asks again.
    if (take_input(0) && !g_cur.buf) {
        g_cur.heap = malloc(f->bytes);
        if (!g_cur.heap) {
            drop_frame(WIRE_BUSY, true, false);
        }
    }
}

uint8_t *codec_frame_at(uint32_t offset, size_t len) {
    if (!g_cur.active || g_cur.drop)
        return NULL;
    if (offset != g_cur.received || (uint64_t)offset + len > g_cur.bytes) {
        LOGW("frame %llu: a misplaced slice in %u bytes", (unsigned long long)g_cur.seq, g_cur.bytes);
        return_input();
        drop_frame(WIRE_ERROR, true, false);
        return NULL;
    }
    // A delta still on the heap: the slices before this one are all in.
    if (g_cur.heap && g_started && !(g_cur.flags & WIRE_FRAME_KEY) && !take_input(0))
        return NULL;
    g_cur.received += (uint32_t)len;
    return (g_cur.heap ? g_cur.heap : g_cur.buf) + offset;
}

void codec_frame_hud(const uint8_t *payload, size_t n) {
    // Kept for dropped frames too: the tiles are differences against the
    // ones before, and a later picture shows every payload up to its own.
    if (!g_cur.active || !g_cur.stamped || !(g_cur.rec.flags & RECORD_FLAG_HUD))
        return;
    uint8_t *copy = malloc(n ? n : 1);
    if (!copy)
        return;
    memcpy(copy, payload, n);
    hud_keep(g_cur.rec.frame_id, copy, n);
}

/// Queues the frame's bytes under its PTS and keeps its record.
static bool queue_frame(ssize_t idx, size_t len, uint64_t t_done) {
    g_pts_us += FRAME_US;
    uint64_t pts_us = g_pts_us;
    unsigned slot = slot_of(pts_us);
    // The record first, under the lock: the picture can be out before
    // queueInputBuffer returns.
    pthread_mutex_lock(&g_codec_lock);
    g_records[slot].pts_us = pts_us;
    g_records[slot].used = true;
    g_records[slot].seq = g_cur.seq;
    g_records[slot].stamped = g_cur.stamped;
    g_records[slot].reported = false;
    g_records[slot].rec = g_cur.rec;
    g_records[slot].t_recv = t_done;
    g_records[slot].t_queued = now_ns();
    g_records[slot].t_out = 0;
    pthread_mutex_unlock(&g_codec_lock);
    media_status_t st = AMediaCodec_queueInputBuffer(g_codec, (size_t)idx, 0, len, pts_us, 0);
    pthread_mutex_lock(&g_codec_lock);
    if (st != AMEDIA_OK) {
        g_records[slot].used = false;
        pthread_mutex_unlock(&g_codec_lock);
        decoder_failed("queueInputBuffer", (int)st);
        return false;
    }
    g_stage.fed++;
    if (g_cur.stamped) {
        // Against the pose's XrTime, which Android runtimes count on
        // CLOCK_MONOTONIC: the pose's age when its picture's unit arrived
        // (the display time it was predicted for, so a frame or two of
        // the prediction horizon is in it).
        double age = (double)((int64_t)t_done - g_cur.rec.time_ns);
        g_stage.aged++;
        g_stage.age += age;
        if (age > g_stage.max_age)
            g_stage.max_age = age;
    }
    pthread_mutex_unlock(&g_codec_lock);
    g_last_good = g_cur.seq;
    return true;
}

/// A whole key unit: the decoder it needs, then its first input buffer.
static void end_key(uint64_t t_done_ns) {
    // A key unit whose SPS names another profile (the game switched
    // `stream.ten_bit`, or fell back to 8-bit): the decoder is rebuilt
    // for it, as a change of bit depth is not one it follows in place.
    int profile = sps_profile(g_cur.heap, g_cur.bytes);
    if (g_started && profile && g_profile && profile != g_profile) {
        LOGI("codec: the stream's HEVC profile went from %d to %d; rebuilding the decoder", g_profile, profile);
        decoder_destroy();
    }
    // With no decoder, the key's parameter sets configure one and the
    // rest of it is the first input buffer.
    size_t idr = g_started ? 1 : idr_offset(g_cur.heap, g_cur.bytes);
    if (idr == 0 || idr > 512) {
        LOGW("first unit has no parameter sets ahead of its slice (%u)", g_cur.bytes);
        drop_frame(WIRE_ERROR, true, true);
        return;
    }
    if (!g_started && configure(g_cur.heap, idr, profile) != 0) {
        drop_frame(WIRE_ERROR, true, true);
        return;
    }
    ssize_t idx = AMediaCodec_dequeueInputBuffer(g_codec, 50000);
    if (idx < 0) {
        if (idx != AMEDIACODEC_INFO_TRY_AGAIN_LATER)
            decoder_failed("dequeueInputBuffer", (int)idx);
        drop_frame(WIRE_BUSY, true, true);
        return;
    }
    size_t cap = 0;
    uint8_t *buf = AMediaCodec_getInputBuffer(g_codec, (size_t)idx, &cap);
    if (!buf || cap < g_cur.bytes) {
        g_cur.idx = idx;
        return_input();
        drop_frame(WIRE_ERROR, true, true);
        return;
    }
    memcpy(buf, g_cur.heap, g_cur.bytes);
    if (!queue_frame(idx, g_cur.bytes, t_done_ns))
        drop_frame(WIRE_ERROR, true, true);
}

void codec_frame_end(uint64_t t_done_ns) {
    if (!g_cur.active)
        return;
    g_cur.active = false;
    bool key = g_cur.flags & WIRE_FRAME_KEY;
    if (!g_cur.drop && g_cur.received != g_cur.bytes) {
        LOGW("frame %llu: %u of %u bytes", (unsigned long long)g_cur.seq, g_cur.received, g_cur.bytes);
        return_input();
        drop_frame(WIRE_ERROR, true, key);
    }
    if (!g_cur.drop && key) {
        end_key(t_done_ns);
    } else if (!g_cur.drop) {
        // A delta that never got its buffer while it arrived: one last wait.
        if (!g_cur.buf && take_input(INPUT_WAIT_US) && !g_cur.buf) {
            drop_frame(WIRE_BUSY, true, false);
        }
        if (!g_cur.drop) {
            if (!queue_frame(g_cur.idx, g_cur.bytes, t_done_ns))
                drop_frame(WIRE_ERROR, true, true);
            g_cur.idx = -1;
        }
    }
    free(g_cur.heap);
    g_cur.heap = NULL;
    if (g_cur.drop)
        stream_frame_done(g_cur.seq, g_cur.why, 0, 0, 0, 0);
}

void codec_frame_abort(void) {
    if (!g_cur.active)
        return;
    // A frame cut off by the connection: its buffer goes back empty.
    return_input();
    free(g_cur.heap);
    memset(&g_cur, 0, sizeof g_cur);
    // Deltas wait for a key or a refresh; the next one in asks for it.
    g_lost = true;
    g_asked = 0;
}

/// On the GL thread: the canvas up to the latched picture's frame id.
static void hud_latch(const struct render_record *r) {
    g_hud_shown = (r->flags & RECORD_FLAG_HUD) != 0;
    if (!g_hud_shown)
        return;
    uint64_t id = r->frame_id;
    pthread_mutex_lock(&g_hud_lock);
    if (g_hud_have_applied && id + RECORDS < g_hud_applied) {
        // the ids went back: a new stream; start the canvas over
        hud_clear(&g_hud);
        g_hud_have_applied = false;
    }
    uint64_t from = g_hud_have_applied ? g_hud_applied + 1 : id;
    if (id >= from) {
        if (id - from >= RECORDS)
            from = id - (RECORDS - 1); // older payloads are gone; a key repairs
        for (uint64_t f = from; f <= id; f++) {
            unsigned s = (unsigned)(f % RECORDS);
            if (!g_hud_pending[s].data || g_hud_pending[s].frame_id != f)
                continue;
            if (!hud_apply(&g_hud, g_hud_pending[s].data, g_hud_pending[s].len))
                LOGW("hud: bad payload in frame %llu", (unsigned long long)f);
            free(g_hud_pending[s].data);
            g_hud_pending[s].data = NULL;
        }
        g_hud_applied = id;
        g_hud_have_applied = true;
    }
    pthread_mutex_unlock(&g_hud_lock);
}

const struct hud_canvas *codec_latched_hud(void) {
    return g_have_latched && g_hud_shown ? &g_hud : NULL;
}

void codec_hud_clean(void) { g_hud.dirty = false; }

/// Releases every decoded picture, only the newest to the surface: a
/// SurfaceTexture latches the oldest queued buffer per updateTexImage, so
/// rendering all of them shows a backlog frame by frame, each a frame of
/// delay. Only the output thread dequeues. Block for the first picture,
/// then take any backlog without waiting for the next one.
static bool drain_outputs(void) {
    ssize_t newest = -1;
    uint64_t newest_pts = 0;
    for (int i = 0; i < 16; i++) {
        AMediaCodecBufferInfo info;
        ssize_t idx = AMediaCodec_dequeueOutputBuffer(g_codec, &info, i == 0 ? 10000 : 0);
        if (idx >= 0) {
            if (info.presentationTimeUs <= 0) {
                AMediaCodec_releaseOutputBuffer(g_codec, (size_t)idx, false);
                continue;
            }
            uint64_t ready = now_ns();
            pthread_mutex_lock(&g_codec_lock);
            g_stage.decoded++;
            g_ten_fails = 0;
            uint64_t pts = (uint64_t)info.presentationTimeUs;
            unsigned slot = slot_of(pts);
            if (g_records[slot].used && g_records[slot].pts_us == pts)
                g_records[slot].t_out = ready;
            if (newest >= 0) {
                g_stage.skipped++;
                // Decoded, then superseded: a good reference, never shown.
                unsigned old = slot_of(newest_pts);
                if (g_records[old].used && g_records[old].pts_us == newest_pts &&
                    !g_records[old].reported) {
                    g_records[old].reported = true;
                    stream_frame_done(g_records[old].seq, WIRE_STALE, g_records[old].t_queued,
                                      g_records[old].t_out, 0, 0);
                }
            }
            pthread_mutex_unlock(&g_codec_lock);
            if (newest >= 0)
                AMediaCodec_releaseOutputBuffer(g_codec, (size_t)newest, false);
            newest = idx;
            newest_pts = pts;
        } else if (idx == AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED) {
            AMediaFormat *out = AMediaCodec_getOutputFormat(g_codec);
            int32_t w = 0, h = 0;
            AMediaFormat_getInt32(out, "width", &w);
            AMediaFormat_getInt32(out, "height", &h);
            g_width = w > 0 ? (unsigned)w : g_width;
            g_height = h > 0 ? (unsigned)h : g_height;
            // What the decoder reports for the surface (the format a Main10
            // stream decodes to may read 54, P010, or the opaque surface one;
            // the tags are the stream's BT.709 limited range).
            int32_t cf = 0, cs = 0, cr = 0, ct = 0, pf = 0;
            AMediaFormat_getInt32(out, "color-format", &cf);
            AMediaFormat_getInt32(out, "color-standard", &cs);
            AMediaFormat_getInt32(out, "color-range", &cr);
            AMediaFormat_getInt32(out, "color-transfer", &ct);
            AMediaFormat_getInt32(out, "profile", &pf);
            AMediaFormat_delete(out);
            LOGI("codec: output colour-format %d standard %d range %d transfer %d profile %d (HEVC %s)", cf, cs, cr, ct, pf, g_profile == 2 ? "Main10" : "Main");
            LOGI("codec: decoded %ux%u", g_width, g_height);
        } else if (idx != AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED) {
            if (idx != AMEDIACODEC_INFO_TRY_AGAIN_LATER) {
                LOGE("dequeueOutputBuffer: %d", (int)idx);
                if (newest >= 0)
                    AMediaCodec_releaseOutputBuffer(g_codec, (size_t)newest, false);
                return false;
            }
            break; // nothing more right now
        }
    }
    if (newest >= 0) {
        // Publish before release so even an immediate latch consumes the
        // slot. The GL thread retries on the next XR frame if it beats us.
        pthread_mutex_lock(&g_codec_lock);
        g_surface_pts[g_pending++] = newest_pts;
        pthread_mutex_unlock(&g_codec_lock);
        media_status_t st = AMediaCodec_releaseOutputBuffer(g_codec, (size_t)newest, true);
        if (st != AMEDIA_OK) {
            LOGE("releaseOutputBuffer: %d", (int)st);
            return false;
        }
    }
    return true;
}

static void *output_loop(void *arg) {
    (void)arg;
    pthread_mutex_lock(&g_codec_lock);
    while (g_started) {
        while (g_started && g_pending == 2)
            pthread_cond_wait(&g_surface_room, &g_codec_lock);
        if (!g_started)
            break;
        pthread_mutex_unlock(&g_codec_lock);
        bool ok = drain_outputs();
        pthread_mutex_lock(&g_codec_lock);
        if (!ok) {
            g_dead = true;
            pthread_cond_broadcast(&g_surface_room);
            break;
        }
    }
    pthread_mutex_unlock(&g_codec_lock);
    return NULL;
}

/// updateTexImage, and the PTS now in the texture (0: unknown). False when
/// it threw.
static bool update_tex_image(uint64_t *pts_us) {
    (*g_jni)->CallVoidMethod(g_jni, g_st, g_update);
    if ((*g_jni)->ExceptionCheck(g_jni)) {
        (*g_jni)->ExceptionClear(g_jni);
        return false;
    }
    // Its SurfaceTexture timestamp is the PTS it went in with, nanoseconds.
    jlong ts_ns = (*g_jni)->CallLongMethod(g_jni, g_st, g_timestamp);
    if ((*g_jni)->ExceptionCheck(g_jni)) {
        (*g_jni)->ExceptionClear(g_jni);
        ts_ns = 0;
    }
    *pts_us = ts_ns > 0 ? (uint64_t)ts_ns / 1000 : 0;
    return true;
}

/// A picture new to the texture: its record, its DONE and its stage times.
/// The XR loop latches far more often than pictures arrive, and a repeat
/// counts for none of these.
static void latched_new(uint64_t pts_us, int64_t display_ns) {
    uint64_t t = now_ns();
    if (texture_stats_observe(&g_texture_stats, pts_us, t))
        g_stage.fresh_textures++;
    unsigned slot = slot_of(pts_us);
    pthread_mutex_lock(&g_codec_lock);
    if (g_pending && pts_us >= g_surface_pts[0]) {
        if (g_pending == 2 && pts_us < g_surface_pts[1]) {
            g_surface_pts[0] = g_surface_pts[1];
            g_pending = 1;
        } else {
            g_pending = 0;
        }
        pthread_cond_signal(&g_surface_room);
    }
    // Rendered but replaced in the surface before any latch took them.
    for (int i = 0; i < RECORDS; i++) {
        if (g_records[i].used && !g_records[i].reported && g_records[i].t_out &&
            g_records[i].pts_us < pts_us) {
            g_records[i].reported = true;
            stream_frame_done(g_records[i].seq, WIRE_STALE, g_records[i].t_queued,
                              g_records[i].t_out, 0, 0);
        }
    }
    g_have_latched = g_records[slot].used && g_records[slot].pts_us == pts_us &&
                     g_records[slot].stamped;
    if (g_have_latched)
        g_latched = g_records[slot].rec;
    if (g_records[slot].used && g_records[slot].pts_us == pts_us) {
        if (!g_records[slot].reported) {
            // Shown: when it was latched and the display time of the
            // XR frame it is in.
            g_records[slot].reported = true;
            stream_frame_done(g_records[slot].seq, WIRE_SHOWN, g_records[slot].t_queued,
                              g_records[slot].t_out, t,
                              display_ns > 0 ? (uint64_t)display_ns : 0);
        }
        uint64_t recv = g_records[slot].t_recv, queued = g_records[slot].t_queued,
                 out = g_records[slot].t_out;
        if (out >= queued && queued >= recv && t >= out) {
            g_stage.n++;
            g_stage.shown++;
            g_stage.recv_queued += (double)(queued - recv);
            g_stage.queued_out += (double)(out - queued);
            g_decode_ns = out - queued;
            g_stage.out_shown += (double)(t - out);
            g_stage.total += (double)(t - recv);
            if ((double)(out - queued) > g_stage.max_queued_out)
                g_stage.max_queued_out = (double)(out - queued);
            if ((double)(t - recv) > g_stage.max_total)
                g_stage.max_total = (double)(t - recv);
        }
    }
    pthread_mutex_unlock(&g_codec_lock);
    if (g_have_latched)
        hud_latch(&g_latched);
}

void codec_update_texture(float *matrix16, int64_t display_ns) {
    // Whatever happens below, the texture keeps its last picture, and that
    // picture its matrix.
    memcpy(matrix16, g_texture_matrix, sizeof g_texture_matrix);
    pthread_mutex_lock(&g_codec_lock);
    uint64_t latest = g_started && !g_dead && g_pending ? g_surface_pts[g_pending - 1] : 0;
    pthread_mutex_unlock(&g_codec_lock);
    if (!latest) {
        stage_report(now_ns());
        return;
    }

    uint64_t pts_us = 0;
    if (!update_tex_image(&pts_us)) {
        stage_report(now_ns());
        return; // no frame yet: keep the last texture
    }
    // Older than the last one rendered: one more waits in the surface's
    // queue. Taken now, or the texture stays a picture behind.
    if (pts_us && pts_us < latest)
        update_tex_image(&pts_us);
    if (!pts_us || pts_us == g_texture_pts) {
        stage_report(now_ns());
        return;
    }
    g_texture_pts = pts_us;
    latched_new(pts_us, display_ns);
    stage_report(now_ns());
    jfloatArray m = (*g_jni)->NewFloatArray(g_jni, 16);
    if (!m) {
        (*g_jni)->ExceptionClear(g_jni);
        return;
    }
    (*g_jni)->CallVoidMethod(g_jni, g_st, g_matrix, m);
    if ((*g_jni)->ExceptionCheck(g_jni))
        (*g_jni)->ExceptionClear(g_jni);
    else
        (*g_jni)->GetFloatArrayRegion(g_jni, m, 0, 16, g_texture_matrix);
    (*g_jni)->DeleteLocalRef(g_jni, m);
    memcpy(matrix16, g_texture_matrix, sizeof g_texture_matrix);
}

bool codec_latched_record(struct render_record *out) {
    if (!g_have_latched)
        return false;
    *out = g_latched;
    return true;
}

unsigned codec_width(void) { return g_width; }
unsigned codec_height(void) { return g_height; }

void codec_stop(void) {
    codec_frame_abort();
    decoder_destroy();
    g_profile = 0;
    g_ten_fails = 0;
    if (g_format) {
        AMediaFormat_delete(g_format);
        g_format = NULL;
    }
    if (g_window) {
        ANativeWindow_release(g_window);
        g_window = NULL;
    }
    if (g_jni && g_surface) {
        (*g_jni)->DeleteGlobalRef(g_jni, g_surface);
        g_surface = NULL;
    }
    if (g_jni && g_st) {
        (*g_jni)->DeleteGlobalRef(g_jni, g_st);
        g_st = NULL;
    }
    g_lost = false;
    g_asked = 0;
    g_seen = false;
    pthread_mutex_lock(&g_codec_lock);
    memset(g_records, 0, sizeof g_records);
    pthread_mutex_unlock(&g_codec_lock);
    g_have_latched = false;
    g_texture_pts = 0;
    memcpy(g_texture_matrix, k_identity, sizeof g_texture_matrix);
    reset_texture_stats();
    pthread_mutex_lock(&g_hud_lock);
    for (int i = 0; i < RECORDS; i++) {
        free(g_hud_pending[i].data);
        g_hud_pending[i].data = NULL;
    }
    pthread_mutex_unlock(&g_hud_lock);
    hud_clear(&g_hud);
    g_hud_have_applied = false;
    g_hud_shown = false;
}
