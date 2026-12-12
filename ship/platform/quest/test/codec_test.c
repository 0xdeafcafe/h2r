// Host test for codec.c: the real file against a fake MediaCodec and
// SurfaceTexture (codec_stubs/): waiting for an input buffer, asking for
// recovery, a decoder that breaks, and what a repeated latch counts.
//
//   cc -Wall -Wextra -I ship/platform/quest/test/codec_stubs -I ship/platform/quest/app/src/main/cpp ship/platform/quest/test/codec_test.c ship/platform/quest/app/src/main/cpp/eye_wire.c ship/platform/quest/app/src/main/cpp/record.c -lm -o "$TMPDIR/codec_test" && "$TMPDIR/codec_test"
#include "../app/src/main/cpp/codec.c"

#include <unistd.h>

static int failures;
#define CHECK(c)                                                         \
    do {                                                                 \
        if (!(c)) {                                                      \
            fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c);      \
            failures++;                                                  \
        }                                                                \
    } while (0)

// ---- the fake decoder: one input buffer, a queue of outputs ----

static uint8_t input[4096];
static int busy;          // dequeueInputBuffer calls left that find none
static ssize_t input_error;
static int dequeues, deletes;
static size_t queued_len;
static uint64_t queued_pts;
static uint64_t out_pts[8];
static int outs;
static ssize_t output_error;
static pthread_mutex_t fake_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t fake_changed = PTHREAD_COND_INITIALIZER;
static uint64_t releasing;
static struct timespec deadline(int64_t us) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    t.tv_nsec += us * 1000;
    t.tv_sec += t.tv_nsec / 1000000000;
    t.tv_nsec %= 1000000000;
    return t;
}

AMediaCodec *AMediaCodec_createCodecByName(const char *n) { (void)n; return (AMediaCodec *)input; }
AMediaCodec *AMediaCodec_createDecoderByType(const char *m) { (void)m; return NULL; }
media_status_t AMediaCodec_configure(AMediaCodec *c, const AMediaFormat *f, ANativeWindow *w,
                                     void *cr, uint32_t fl) {
    (void)c, (void)f, (void)w, (void)cr, (void)fl;
    return AMEDIA_OK;
}
media_status_t AMediaCodec_start(AMediaCodec *c) { (void)c; return AMEDIA_OK; }
media_status_t AMediaCodec_stop(AMediaCodec *c) { (void)c; return AMEDIA_OK; }
media_status_t AMediaCodec_delete(AMediaCodec *c) { (void)c; deletes++; return AMEDIA_OK; }
ssize_t AMediaCodec_dequeueInputBuffer(AMediaCodec *c, int64_t t) {
    (void)c, (void)t;
    dequeues++;
    if (input_error)
        return input_error;
    if (busy > 0) {
        busy--;
        return AMEDIACODEC_INFO_TRY_AGAIN_LATER;
    }
    return 0;
}
uint8_t *AMediaCodec_getInputBuffer(AMediaCodec *c, size_t i, size_t *cap) {
    (void)c, (void)i;
    *cap = sizeof input;
    return input;
}
media_status_t AMediaCodec_queueInputBuffer(AMediaCodec *c, size_t i, off_t o, size_t len,
                                            uint64_t pts, uint32_t f) {
    (void)c, (void)i, (void)o, (void)f;
    queued_len = len;
    if (len)
        queued_pts = pts;
    return AMEDIA_OK;
}
ssize_t AMediaCodec_dequeueOutputBuffer(AMediaCodec *c, AMediaCodecBufferInfo *info, int64_t t) {
    (void)c;
    pthread_mutex_lock(&fake_lock);
    struct timespec until = deadline(t);
    while (t && !output_error && !outs)
        if (pthread_cond_timedwait(&fake_changed, &fake_lock, &until))
            break;
    ssize_t result = output_error ? output_error : AMEDIACODEC_INFO_TRY_AGAIN_LATER;
    if (outs && !output_error) {
        releasing = out_pts[0];
        info->presentationTimeUs = (int64_t)releasing;
        memmove(out_pts, out_pts + 1, sizeof out_pts - sizeof out_pts[0]);
        outs--;
        result = 0;
    }
    pthread_mutex_unlock(&fake_lock);
    return result;
}

// ---- the fake surface: rendered pictures queue until updateTexImage ----

static uint64_t surface[8], texture_pts;
static int surface_n, late; // `late`: updates that find the newest not there yet

media_status_t AMediaCodec_releaseOutputBuffer(AMediaCodec *c, size_t i, bool render) {
    (void)c, (void)i;
    if (render) {
        pthread_mutex_lock(&fake_lock);
        surface[surface_n++] = releasing;
        pthread_cond_broadcast(&fake_changed);
        pthread_mutex_unlock(&fake_lock);
    }
    return AMEDIA_OK;
}
AMediaFormat *AMediaCodec_getOutputFormat(AMediaCodec *c) { (void)c; return NULL; }
AMediaFormat *AMediaFormat_new(void) { return (AMediaFormat *)input; }
void AMediaFormat_delete(AMediaFormat *f) { (void)f; }
void AMediaFormat_setString(AMediaFormat *f, const char *k, const char *v) { (void)f, (void)k, (void)v; }
void AMediaFormat_setInt32(AMediaFormat *f, const char *k, int32_t v) { (void)f, (void)k, (void)v; }
void AMediaFormat_setBuffer(AMediaFormat *f, const char *k, const void *d, size_t n) {
    (void)f, (void)k, (void)d, (void)n;
}
int AMediaFormat_getInt32(AMediaFormat *f, const char *k, int32_t *o) { (void)f, (void)k, (void)o; return 0; }
void ANativeWindow_release(ANativeWindow *w) { (void)w; }
ANativeWindow *ANativeWindow_fromSurface(JNIEnv *e, jobject s) { (void)e, (void)s; return (ANativeWindow *)input; }

static void call_void(JNIEnv *e, jobject o, jmethodID m, ...) {
    (void)e, (void)o;
    if (m != g_update)
        return;
    pthread_mutex_lock(&fake_lock);
    if (late > 0) {
        late--;
    } else if (surface_n) {
        texture_pts = surface[0];
        memmove(surface, surface + 1, sizeof surface - sizeof surface[0]);
        surface_n--;
    }
    pthread_mutex_unlock(&fake_lock);
}
static jlong call_long(JNIEnv *e, jobject o, jmethodID m, ...) {
    (void)e, (void)o, (void)m;
    return (jlong)(texture_pts * 1000);
}
static int no_exception(JNIEnv *e) { (void)e; return 0; }
static void delete_ref(JNIEnv *e, jobject o) { (void)e, (void)o; }
static jfloatArray new_floats(JNIEnv *e, jint n) { (void)e, (void)n; return input; }
static void get_floats(JNIEnv *e, jfloatArray a, jint s, jint n, jfloat *out) {
    (void)e, (void)a, (void)s;
    for (int i = 0; i < n; i++)
        out[i] = 7.0f;
}
static const struct JNINativeInterface jni = {
    .CallVoidMethod = call_void, .CallLongMethod = call_long, .ExceptionCheck = no_exception,
    .DeleteLocalRef = delete_ref, .DeleteGlobalRef = delete_ref,
    .NewFloatArray = new_floats, .GetFloatArrayRegion = get_floats,
};
static JNIEnv env = &jni;

// ---- the wire's side ----

static struct { uint64_t seq; enum wire_outcome why; } done[64];
static int dones, recovers, key_recovers;

void stream_frame_done(uint64_t seq, enum wire_outcome why, uint64_t q, uint64_t d, uint64_t l,
                       uint64_t x) {
    (void)q, (void)d, (void)l, (void)x;
    done[dones].seq = seq;
    done[dones++].why = why;
}
void stream_recover(uint64_t last_good, bool key) {
    (void)last_good;
    recovers++;
    key_recovers += key;
}
void codec_log_limits(JNIEnv *e) { (void)e; }
int codec_hevc_main10(void) { return 1; }

static uint64_t seq;
/// A frame of `n` bytes in two slices, the whole of it `fill`.
static void frame(uint16_t flags, uint32_t n, uint8_t fill) {
    static const uint8_t idr[] = {0, 0, 0, 1, 0x40, 0x01, 0x0c, 0x01, 0, 0, 1, 0x26};
    struct wire_frame f = {.seq = seq++, .flags = flags, .bytes = n};
    struct render_record rec = {.frame_id = f.seq};
    codec_frame_begin(&f, &rec, 1);
    for (uint32_t at = 0; at < n; at += n / 2) {
        uint8_t *p = codec_frame_at(at, n / 2);
        if (!p)
            continue;
        memset(p, fill, n / 2);
        if (!at && (flags & WIRE_FRAME_KEY))
            memcpy(p, idr, sizeof idr);
    }
    codec_frame_end(now_ns());
}

static void reset(void) {
    codec_stop();
    g_jni = &env;
    g_st = input;
    seq = 0;
    busy = dequeues = deletes = outs = surface_n = late = 0;
    dones = recovers = key_recovers = 0;
    input_error = output_error = 0;
    texture_pts = 0;
    frame(WIRE_FRAME_KEY, 64, 1);
}

static bool input_is(uint8_t fill, uint32_t n) {
    for (uint32_t i = 0; i < n; i++)
        if (input[i] != fill)
            return false;
    return true;
}

/// Wait for the output thread to release a picture without an XR call.
static void emit(uint64_t pts) {
    pthread_mutex_lock(&fake_lock);
    out_pts[outs++] = pts;
    pthread_cond_broadcast(&fake_changed);
    struct timespec until = deadline(2000000);
    while (!surface_n || surface[surface_n - 1] != pts)
        if (pthread_cond_timedwait(&fake_changed, &fake_lock, &until))
            abort();
    pthread_mutex_unlock(&fake_lock);
}

static void xr(uint64_t pts, float *m) {
    float scratch[16];
    if (pts)
        emit(pts);
    codec_update_texture(m ? m : scratch, 5);
}

static void waits_for_a_buffer(void) {
    // none at the header, one by the second slice: the first moves over
    reset();
    memset(input, 0, sizeof input);
    busy = 2;
    frame(0, 64, 2);
    CHECK(queued_len == 64 && input_is(2, 64));
    CHECK(!dones && !recovers);
    // none until the last wait after the last slice
    memset(input, 0, sizeof input);
    queued_len = 0;
    busy = 3;
    frame(0, 64, 3);
    CHECK(queued_len == 64 && input_is(3, 64));
    CHECK(!dones && !recovers);
    // none at all: busy, one refresh asked
    queued_len = 0;
    busy = 100;
    frame(0, 64, 4);
    CHECK(!queued_len && dones == 1 && done[0].why == WIRE_BUSY);
    CHECK(recovers == 1 && !key_recovers);
}

static void asks_again(void) {
    reset();
    busy = 100;
    frame(0, 64, 2);
    busy = 0;
    frame(0, 64, 3);
    CHECK(recovers == 1 && done[1].why == WIRE_SKIPPED);
    usleep((useconds_t)(REASK_NS / 1000 + 20000));
    frame(0, 64, 4);
    CHECK(recovers == 2);
    // the refresh comes and is lost too: asked at once
    busy = 100;
    frame(WIRE_FRAME_REFRESH, 64, 5);
    CHECK(recovers == 3);
}

static void rebuilds_a_broken_decoder(void) {
    reset();
    input_error = -10000;
    frame(0, 64, 2);
    CHECK(deletes == 1 && !g_started && key_recovers == 1);
    input_error = 0;
    // a refresh cannot start a decoder; the key can
    frame(WIRE_FRAME_REFRESH, 64, 3);
    CHECK(!g_started && done[dones - 1].why == WIRE_SKIPPED);
    frame(WIRE_FRAME_KEY, 64, 4);
    CHECK(g_started);
    // The output thread detects failure even while the GL thread is idle.
    pthread_mutex_lock(&fake_lock);
    output_error = -10000;
    pthread_cond_broadcast(&fake_changed);
    pthread_mutex_unlock(&fake_lock);
    pthread_mutex_lock(&g_codec_lock);
    struct timespec until = deadline(2000000);
    while (!g_dead)
        if (pthread_cond_timedwait(&g_surface_room, &g_codec_lock, &until))
            abort();
    pthread_mutex_unlock(&g_codec_lock);
    CHECK(g_started && deletes == 1);
    output_error = 0;
    int asked = key_recovers;
    frame(0, 64, 5);
    CHECK(deletes == 2 && !g_started && key_recovers == asked + 1);
}

static void a_short_frame_is_not_fed(void) {
    reset();
    queued_len = 0;
    struct wire_frame f = {.seq = seq++, .bytes = 64};
    codec_frame_begin(&f, NULL, 1);
    CHECK(codec_frame_at(0, 32) != NULL);
    codec_frame_end(now_ns());
    CHECK(!queued_len && done[0].why == WIRE_ERROR && recovers == 1);

    reset();
    queued_len = 0;
    f.seq = seq++;
    codec_frame_begin(&f, NULL, 1);
    CHECK(codec_frame_at(0, 32) != NULL);
    CHECK(codec_frame_at(0, 32) == NULL); // overlapping slices leave a hole
    codec_frame_end(now_ns());
    CHECK(!queued_len && done[0].why == WIRE_ERROR);
}

static void a_repeat_latch_counts_once(void) {
    reset();
    float m[16] = {0};
    CHECK(queued_pts > 0);
    xr(queued_pts, m);
    CHECK(dones == 1 && done[0].why == WIRE_SHOWN && m[0] == 7.0f);
    unsigned shown = g_stage.shown;
    xr(0, m);
    xr(0, m);
    CHECK(dones == 1 && g_stage.shown == shown);
    struct render_record rec;
    CHECK(codec_latched_record(&rec) && rec.frame_id == 0);
    // with no decoder the last picture keeps its matrix
    input_error = -10000;
    frame(0, 64, 2);
    float kept[16] = {0};
    codec_update_texture(kept, 5);
    CHECK(kept[0] == 7.0f);
}

static void a_queued_surface_picture_is_skipped(void) {
    reset();
    xr(queued_pts, NULL);
    frame(0, 64, 2);
    uint64_t a = queued_pts;
    frame(0, 64, 3);
    uint64_t b = queued_pts;
    frame(0, 64, 4);
    uint64_t c = queued_pts;
    late = 2; // `a` does not arrive in time for its XR frame
    xr(a, NULL);
    xr(b, NULL); // both queued: the newer one is latched
    CHECK(texture_pts == b);
    CHECK(done[dones - 2].seq == 1 && done[dones - 2].why == WIRE_STALE);
    CHECK(done[dones - 1].seq == 2 && done[dones - 1].why == WIRE_SHOWN);
    xr(c, NULL);
    CHECK(texture_pts == c);
}

static void a_new_connection_forgets_the_old(void) {
    reset();
    frame(0, 64, 2);
    uint64_t old = queued_pts;
    seq = 0;
    frame(WIRE_FRAME_KEY, 64, 3);
    CHECK(queued_pts > old); // timestamps never repeat
    xr(old, NULL);
    CHECK(!dones); // no DONE for the last connection's frame
}

static void suspended_xr_bounds_output_and_still_stops(void) {
    reset();
    emit(queued_pts);
    frame(0, 64, 2);
    emit(queued_pts);
    frame(0, 64, 3);
    pthread_mutex_lock(&fake_lock);
    out_pts[outs++] = queued_pts;
    pthread_cond_broadcast(&fake_changed);
    pthread_mutex_unlock(&fake_lock);
    codec_stop();
    CHECK(surface_n == 2 && outs == 1 && deletes == 1);
}

static void resuming_xr_releases_only_the_newest_waiting_output(void) {
    reset();
    emit(queued_pts);
    frame(0, 64, 2);
    emit(queued_pts);
    uint64_t second = queued_pts;
    frame(0, 64, 3);
    uint64_t third = queued_pts;
    frame(0, 64, 4);
    pthread_mutex_lock(&fake_lock);
    out_pts[outs++] = third;
    out_pts[outs++] = queued_pts;
    pthread_cond_broadcast(&fake_changed);
    pthread_mutex_unlock(&fake_lock);
    xr(0, NULL);
    CHECK(texture_pts == second);
    pthread_mutex_lock(&fake_lock);
    struct timespec until = deadline(2000000);
    while (!surface_n)
        if (pthread_cond_timedwait(&fake_changed, &fake_lock, &until))
            abort();
    CHECK(surface_n == 1 && surface[0] == queued_pts);
    pthread_mutex_unlock(&fake_lock);
    xr(0, NULL);
    CHECK(texture_pts == queued_pts);
    CHECK(dones == 4);
    CHECK(done[2].seq == 2 && done[2].why == WIRE_STALE);
    CHECK(done[3].seq == 3 && done[3].why == WIRE_SHOWN);
}

int main(void) {
    waits_for_a_buffer();
    asks_again();
    rebuilds_a_broken_decoder();
    a_short_frame_is_not_fed();
    a_repeat_latch_counts_once();
    a_queued_surface_picture_is_skipped();
    a_new_connection_forgets_the_old();
    resuming_xr_releases_only_the_newest_waiting_output();
    suspended_xr_bounds_output_and_still_stops();
    if (failures)
        return 1;
    puts("codec_test: ok");
    return 0;
}
