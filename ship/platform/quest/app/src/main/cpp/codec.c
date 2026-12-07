// The stream's decoder: MediaCodec straight into a GL texture.
//
// The eye wire's frames go in as they arrive (stream.c): a FRAME header
// takes a decoder input buffer and each SLICE is read straight into it,
// so a unit is copied once, off the socket. The first frame is a key one;
// its VPS/SPS/PPS (everything ahead of the IDR slice) become csd-0 -
// Annex-B is what Android expects for video/hevc. The decoder is configured into a Surface wrapped around a
// SurfaceTexture the GL thread owns; each rendered frame the GL thread
// drains the codec's output (surface mode still needs the dequeue /
// release-with-render dance) and pulls the newest image with
// updateTexImage. Every MediaCodec complaint lands in logcat.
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

/// The wire frames in flight, keyed by the PTS each went in with (its
/// wire seq a frame interval apart). The picture a SurfaceTexture latches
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
    // queued into the decoder, its picture out of the decoder (seen by
    // the GL thread's drain).
    uint64_t t_recv, t_queued, t_out;
} g_records[RECORDS];
static struct render_record g_latched; // the last updateTexImage's record
static volatile uint64_t g_decode_ns;  // the newest picture's time in the decoder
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
/// The decoder's input clock: one frame at 72 fps per wire seq.
#define FRAME_US 13889

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

/// What the stage log sums up once a second ([`stage_report`]): counts,
/// and per stage the sum and the worst, in ns. Written by the reader
/// thread (rx, fed, dropped, age) and the GL thread (the rest) under no
/// lock: a line off by a unit now and then is still the right size.
static struct {
    unsigned rx, fed, dropped, decoded, skipped, shown, fresh_textures;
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
    double n = g_stage.n ? (double)g_stage.n : 1.0;
    double elapsed_s = (double)(now - g_stage.since) / 1e9;
    double fresh_rate = elapsed_s > 0.0 ? g_stage.fresh_textures / elapsed_s : 0.0;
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
         g_stage.rx, g_stage.fed, g_stage.dropped, g_stage.decoded,
         g_stage.skipped, g_stage.shown, g_stage.recv_queued / n / 1e6,
         g_stage.queued_out / n / 1e6, g_stage.max_queued_out / 1e6,
         g_stage.out_shown / n / 1e6, g_stage.total / n / 1e6,
         g_stage.max_total / 1e6, g_stage.age / n / 1e6, g_stage.max_age / 1e6,
         fresh_textures);
    memset(&g_stage, 0, sizeof g_stage);
    g_stage.since = now;
}

static bool g_started;      // configured and running
static unsigned g_width, g_height;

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
    g_started = true;
    g_profile = profile;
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
    // where the bytes go: a decoder input buffer, or (no decoder yet) a
    // heap copy of the key unit that configures it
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

/// A frame the decoder never takes: its DONE, and (for a loss the game
/// does not know of) a RECOVER so the encoder repairs the picture.
static void drop_frame(enum wire_outcome why, bool recover, bool want_key) {
    g_cur.drop = true;
    g_cur.why = why;
    if (recover) {
        if (!g_lost)
            stream_recover(g_last_good, want_key);
        g_lost = true;
    }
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
    g_stage.rx++;
    if (f->bytes == 0 || f->bytes > (8u << 20)) {
        drop_frame(WIRE_ERROR, true, false);
        return;
    }
    if (!wire_decodable(&g_lost, f->flags)) {
        drop_frame(WIRE_SKIPPED, false, false);
        return;
    }
    if (!g_started || (f->flags & WIRE_FRAME_KEY)) {
        // A key unit is kept whole: with no decoder yet its parameter sets
        // configure one, and with one running its SPS's profile is checked
        // first (a change of bit depth rebuilds the decoder). Keys are rare:
        // the first frame and recoveries.
        if (!(f->flags & WIRE_FRAME_KEY)) {
            drop_frame(WIRE_SKIPPED, false, false);
            return;
        }
        g_cur.heap = malloc(f->bytes);
        if (!g_cur.heap)
            drop_frame(WIRE_ERROR, false, false);
        return;
    }
    // The input buffer now, so the slices land in it as they arrive. A
    // decoder with none free is behind: the live edge wins over this
    // frame, and the encoder repairs the picture the deltas after it lack.
    ssize_t idx = AMediaCodec_dequeueInputBuffer(g_codec, 2000);
    if (idx < 0) {
        g_stage.dropped++;
        drop_frame(WIRE_BUSY, true, false);
        return;
    }
    size_t cap = 0;
    uint8_t *buf = AMediaCodec_getInputBuffer(g_codec, (size_t)idx, &cap);
    if (!buf || cap < f->bytes) {
        AMediaCodec_queueInputBuffer(g_codec, (size_t)idx, 0, 0, 0, 0);
        LOGW("input buffer %zu < frame %u", cap, f->bytes);
        drop_frame(WIRE_ERROR, true, false);
        return;
    }
    g_cur.idx = idx;
    g_cur.buf = buf;
}

uint8_t *codec_frame_at(uint32_t offset, size_t len) {
    if (!g_cur.active || g_cur.drop)
        return NULL;
    if ((uint64_t)offset + len > g_cur.bytes) {
        LOGW("frame %llu: a slice past its %u bytes", (unsigned long long)g_cur.seq, g_cur.bytes);
        if (g_cur.idx >= 0) {
            AMediaCodec_queueInputBuffer(g_codec, (size_t)g_cur.idx, 0, 0, 0, 0);
            g_cur.idx = -1;
        }
        drop_frame(WIRE_ERROR, true, false);
        return NULL;
    }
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
    uint64_t pts_us = g_cur.seq * FRAME_US;
    media_status_t st = AMediaCodec_queueInputBuffer(g_codec, (size_t)idx, 0, len, pts_us, 0);
    if (st != AMEDIA_OK) {
        // a dead decoder rebuilds itself at the next key
        LOGE("queueInputBuffer: %d - the decoder rebuilds at the next key", (int)st);
        // Main10 failing three queues running means this decoder cannot
        // take it: the game is asked for 8-bit.
        static int ten_fails;
        if (g_profile == 2 && ++ten_fails >= 3)
            main10_unusable("queueInputBuffer keeps failing");
        g_started = false;
        AMediaCodec_delete(g_codec);
        g_codec = NULL;
        return false;
    }
    g_stage.fed++;
    unsigned slot = (unsigned)(g_cur.seq % RECORDS);
    g_records[slot].pts_us = pts_us;
    g_records[slot].used = true;
    g_records[slot].seq = g_cur.seq;
    g_records[slot].stamped = g_cur.stamped;
    g_records[slot].reported = false;
    g_records[slot].rec = g_cur.rec;
    g_records[slot].t_recv = t_done;
    g_records[slot].t_queued = now_ns();
    g_records[slot].t_out = 0;
    if (g_cur.stamped) {
        // Against the pose's XrTime, which Android runtimes count on
        // CLOCK_MONOTONIC: the pose's age when its picture's unit arrived
        // (the display time it was predicted for, so a frame or two of
        // the prediction horizon is in it).
        double age = (double)((int64_t)t_done - g_cur.rec.time_ns);
        g_stage.age += age;
        if (age > g_stage.max_age)
            g_stage.max_age = age;
    }
    g_last_good = g_cur.seq;
    return true;
}

void codec_frame_end(uint64_t t_done_ns) {
    if (!g_cur.active)
        return;
    g_cur.active = false;
    if (!g_cur.drop && g_cur.heap) {
        // A key unit whose SPS names another profile (the game switched
        // `stream.ten_bit`, or fell back to 8-bit): the decoder is rebuilt
        // for it, as a change of bit depth is not one it follows in place.
        int profile = sps_profile(g_cur.heap, g_cur.bytes);
        if (g_started && profile && g_profile && profile != g_profile) {
            LOGI("codec: the stream's HEVC profile went from %d to %d; rebuilding the decoder", g_profile, profile);
            AMediaCodec_stop(g_codec);
            AMediaCodec_delete(g_codec);
            g_codec = NULL;
            g_started = false;
        }
        // With no decoder, the key's parameter sets configure one and the
        // rest of it is the first input buffer.
        size_t idr = g_started ? 1 : idr_offset(g_cur.heap, g_cur.bytes);
        if (idr == 0 || idr > 512) {
            LOGW("first unit has no parameter sets ahead of its slice (%u)", g_cur.bytes);
            drop_frame(WIRE_ERROR, false, false);
        } else if (!g_started && configure(g_cur.heap, idr, profile) != 0) {
            drop_frame(WIRE_ERROR, false, false);
        } else {
            ssize_t idx = AMediaCodec_dequeueInputBuffer(g_codec, 50000);
            size_t cap = 0;
            uint8_t *buf = idx >= 0 ? AMediaCodec_getInputBuffer(g_codec, (size_t)idx, &cap) : NULL;
            if (!buf || cap < g_cur.bytes) {
                if (idx >= 0)
                    AMediaCodec_queueInputBuffer(g_codec, (size_t)idx, 0, 0, 0, 0);
                drop_frame(WIRE_BUSY, true, true);
            } else {
                memcpy(buf, g_cur.heap, g_cur.bytes);
                if (!queue_frame(idx, g_cur.bytes, t_done_ns))
                    drop_frame(WIRE_ERROR, true, true);
            }
        }
    } else if (!g_cur.drop) {
        if (!queue_frame(g_cur.idx, g_cur.bytes, t_done_ns))
            drop_frame(WIRE_ERROR, true, true);
        g_cur.idx = -1;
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
    if (g_cur.idx >= 0 && g_codec)
        AMediaCodec_queueInputBuffer(g_codec, (size_t)g_cur.idx, 0, 0, 0, 0);
    free(g_cur.heap);
    memset(&g_cur, 0, sizeof g_cur);
    // The next connection starts at a key.
    g_lost = true;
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

/// The record of the picture with `pts`, or NULL.
static unsigned slot_of(uint64_t pts) {
    return (unsigned)((pts / FRAME_US) % RECORDS);
}

void codec_update_texture(float *matrix16, int64_t display_ns) {
    if (!g_started)
        return;

    // Surface mode still dequeues output: each buffer returns with no
    // bytes and renders to the surface when released. Only the newest
    // decoded picture is rendered: the ones before it are released
    // without (a SurfaceTexture latches the oldest queued buffer per
    // updateTexImage, so rendering all of them shows a backlog frame by
    // frame, each a frame of delay).
    ssize_t newest = -1;
    uint64_t newest_pts = 0;
    for (int i = 0; i < 16; i++) {
        AMediaCodecBufferInfo info;
        ssize_t idx = AMediaCodec_dequeueOutputBuffer(g_codec, &info, 0);
        if (idx >= 0) {
            g_stage.decoded++;
            if (info.presentationTimeUs > 0) {
                uint64_t pts = (uint64_t)info.presentationTimeUs;
                unsigned slot = slot_of(pts);
                if (g_records[slot].used && g_records[slot].pts_us == pts)
                    g_records[slot].t_out = now_ns();
            }
            if (newest >= 0) {
                g_stage.skipped++;
                AMediaCodec_releaseOutputBuffer(g_codec, (size_t)newest, false);
                // Decoded, then superseded: a good reference, never shown.
                unsigned old = slot_of(newest_pts);
                if (g_records[old].used && g_records[old].pts_us == newest_pts &&
                    !g_records[old].reported) {
                    g_records[old].reported = true;
                    stream_frame_done(g_records[old].seq, WIRE_STALE, g_records[old].t_queued,
                                      g_records[old].t_out, 0, 0);
                }
            }
            newest = idx;
            newest_pts = (uint64_t)info.presentationTimeUs;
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
        } else {
            break; // nothing more right now
        }
    }
    if (newest >= 0)
        AMediaCodec_releaseOutputBuffer(g_codec, (size_t)newest, true);

    (*g_jni)->CallVoidMethod(g_jni, g_st, g_update);
    if ((*g_jni)->ExceptionCheck(g_jni)) {
        (*g_jni)->ExceptionClear(g_jni);
        stage_report(now_ns());
        return; // no frame yet: keep the last texture
    }
    // The picture now in the texture: its SurfaceTexture timestamp is
    // the PTS it went in with, nanoseconds, which names its record.
    jlong ts_ns = (*g_jni)->CallLongMethod(g_jni, g_st, g_timestamp);
    if ((*g_jni)->ExceptionCheck(g_jni)) {
        (*g_jni)->ExceptionClear(g_jni);
        ts_ns = 0;
    }
    g_have_latched = false;
    if (ts_ns > 0) {
        uint64_t pts_us = (uint64_t)ts_ns / 1000;
        uint64_t observed_at = now_ns();
        if (texture_stats_observe(&g_texture_stats, pts_us, observed_at))
            g_stage.fresh_textures++;
        unsigned slot = slot_of(pts_us);
        if (g_records[slot].used && g_records[slot].pts_us == pts_us) {
            g_have_latched = g_records[slot].stamped;
            if (g_have_latched) {
                g_latched = g_records[slot].rec;
                hud_latch(&g_latched);
            }
            if (!g_records[slot].reported) {
                // Shown: when it was latched and the display time of the
                // XR frame it is in.
                g_records[slot].reported = true;
                stream_frame_done(g_records[slot].seq, WIRE_SHOWN, g_records[slot].t_queued,
                                  g_records[slot].t_out, now_ns(),
                                  display_ns > 0 ? (uint64_t)display_ns : 0);
            }
            uint64_t t = now_ns();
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
    }
    stage_report(now_ns());
    jfloatArray m = (*g_jni)->NewFloatArray(g_jni, 16);
    (*g_jni)->CallVoidMethod(g_jni, g_st, g_matrix, m);
    (*g_jni)->GetFloatArrayRegion(g_jni, m, 0, 16, matrix16);
    (*g_jni)->DeleteLocalRef(g_jni, m);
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
    g_profile = 0;
    if (g_codec) {
        AMediaCodec_stop(g_codec);
        AMediaCodec_delete(g_codec);
        g_codec = NULL;
    }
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
    g_started = false;
    codec_frame_abort();
    g_lost = false;
    memset(g_records, 0, sizeof g_records);
    g_have_latched = false;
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
