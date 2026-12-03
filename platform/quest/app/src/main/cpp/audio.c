// The game's sound: GET /audio in, AAudio out.
//
// One thread owns a /audio connection for its life, as stream.c's reader
// owns /eyes: the response head names the format (x-h2-rate), then frames
// follow - u32 LE sequence, u32 LE frame count, that many s16le stereo
// frames (head_audio.rs). The reader reassembles them from whatever the
// socket returns (audio_buf.c) into a jitter buffer that holds about
// AUDIO_TARGET_MS; the AAudio data callback pulls from it. The stream is
// opened at the rate the head names (resampled in the buffer if the
// device gives another). Past AUDIO_MAX_MS queued whole blocks are
// dropped with a crossfade; a dry buffer fades out and fills again. Under-
// and overruns are logged once a second.
#include "h2quest.h"
#include "audio_buf.h"

#include <aaudio/AAudio.h>
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#ifndef H2QUEST_PORT
#define H2QUEST_PORT 8771
#endif

#define AUDIO_TARGET_MS 50
#define AUDIO_MAX_MS 90

static pthread_t g_thread;
static bool g_thread_created;
static volatile bool g_running;

static int connect_server(void) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0)
        return -1;
    // Reads come back within two seconds so the thread keeps reaching
    // its g_running check and the join never hangs.
    struct timeval tv = {.tv_sec = 2, .tv_usec = 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    int one = 1;
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof(one));
    struct sockaddr_in addr = {0};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(H2QUEST_PORT);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
        close(fd);
        return -1;
    }
    return fd;
}

static bool send_all(int fd, const void *buf, size_t len) {
    const char *p = buf;
    while (len > 0) {
        ssize_t w = send(fd, p, len, 0);
        if (w <= 0)
            return false;
        p += w;
        len -= (size_t)w;
    }
    return true;
}

/// Reads a line (through CRLF) off the socket. -1 at EOF or a timeout.
static ssize_t read_line(int fd, char *out, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap) {
        char c;
        ssize_t r = recv(fd, &c, 1, 0);
        if (r <= 0)
            return -1;
        if (c == '\n') {
            out[n] = 0;
            return (ssize_t)n;
        }
        if (c != '\r')
            out[n++] = c;
    }
    out[cap - 1] = 0;
    return (ssize_t)cap - 1;
}

static int data_callback(AAudioStream *stream, void *user, void *data, int32_t frames) {
    (void)stream;
    audio_jitter_pull(user, data, (uint32_t)frames);
    return AAUDIO_CALLBACK_RESULT_CONTINUE;
}

/// Opens the output at `rate`: low-latency, shared, stereo s16, pulling
/// from `jitter`. NULL on failure.
static AAudioStream *open_output(int rate, struct audio_jitter *jitter) {
    AAudioStreamBuilder *b = NULL;
    if (AAudio_createStreamBuilder(&b) != AAUDIO_OK)
        return NULL;
    AAudioStreamBuilder_setDirection(b, AAUDIO_DIRECTION_OUTPUT);
    AAudioStreamBuilder_setPerformanceMode(b, AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
    AAudioStreamBuilder_setSharingMode(b, AAUDIO_SHARING_MODE_SHARED);
    AAudioStreamBuilder_setFormat(b, AAUDIO_FORMAT_PCM_I16);
    AAudioStreamBuilder_setChannelCount(b, AUDIO_CHANNELS);
    AAudioStreamBuilder_setSampleRate(b, rate);
    AAudioStreamBuilder_setUsage(b, AAUDIO_USAGE_GAME);
    AAudioStreamBuilder_setContentType(b, AAUDIO_CONTENT_TYPE_MOVIE);
    AAudioStreamBuilder_setDataCallback(b, data_callback, jitter);
    AAudioStream *s = NULL;
    aaudio_result_t r = AAudioStreamBuilder_openStream(b, &s);
    AAudioStreamBuilder_delete(b);
    if (r != AAUDIO_OK) {
        LOGW("audio: open failed: %s", AAudio_convertResultToText(r));
        return NULL;
    }
    int burst = AAudioStream_getFramesPerBurst(s);
    AAudioStream_setBufferSizeInFrames(s, burst * 2);
    LOGI("audio: %d Hz, burst %d, buffer %d, mode %d", AAudioStream_getSampleRate(s),
         burst, AAudioStream_getBufferSizeInFrames(s),
         (int)AAudioStream_getPerformanceMode(s));
    return s;
}

static void emit(void *ctx, uint32_t seq, const int16_t *pcm, uint32_t frames) {
    (void)seq;
    audio_jitter_push(ctx, pcm, frames);
}

static int64_t now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

/// Plays one connection's frames until it ends.
static void play(int fd, int rate) {
    struct audio_jitter jitter;
    if (!audio_jitter_init(&jitter, (uint32_t)rate, (uint32_t)rate, AUDIO_TARGET_MS, AUDIO_MAX_MS))
        return;
    AAudioStream *out = open_output(rate, &jitter);
    if (!out) {
        audio_jitter_free(&jitter);
        return;
    }
    int device = AAudioStream_getSampleRate(out);
    if (device != rate && device > 0) {
        // The device kept its own rate: the buffer resamples to it.
        LOGW("audio: asked for %d Hz, device runs %d Hz: resampling", rate, device);
        AAudioStream_close(out);
        audio_jitter_free(&jitter);
        if (!audio_jitter_init(&jitter, (uint32_t)rate, (uint32_t)device, AUDIO_TARGET_MS,
                               AUDIO_MAX_MS))
            return;
        out = open_output(device, &jitter);
        if (!out) {
            audio_jitter_free(&jitter);
            return;
        }
    }
    AAudioStream_requestStart(out);

    static struct audio_parser parser;
    audio_parser_init(&parser);
    uint8_t buf[4096];
    int64_t log_at = now_ms() + 1000;
    uint64_t last_under = 0, last_over = 0, last_gaps = 0;
    while (g_running) {
        ssize_t r = recv(fd, buf, sizeof(buf), 0);
        if (r == 0)
            break;
        if (r < 0) {
            // A receive timeout is a quiet game (nothing mixed yet), not
            // an error.
            if (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)
                continue;
            break;
        }
        if (!audio_parser_feed(&parser, buf, (size_t)r, emit, &jitter)) {
            LOGW("audio: a frame of %u frames", parser.frames);
            break;
        }
        int64_t t = now_ms();
        if (t >= log_at) {
            log_at = t + 1000;
            struct audio_stats st = audio_jitter_stats(&jitter);
            LOGI("audio: fill %u ms, underruns %llu (+%llu), overruns %llu (+%llu), "
                 "lost frames %llu (+%llu)",
                 st.fill_ms, (unsigned long long)st.underruns,
                 (unsigned long long)(st.underruns - last_under),
                 (unsigned long long)st.overruns,
                 (unsigned long long)(st.overruns - last_over),
                 (unsigned long long)parser.gaps,
                 (unsigned long long)(parser.gaps - last_gaps));
            last_under = st.underruns;
            last_over = st.overruns;
            last_gaps = parser.gaps;
        }
    }
    AAudioStream_requestStop(out);
    AAudioStream_close(out);
    audio_jitter_free(&jitter);
}

static void *audio_loop(void *unused) {
    (void)unused;
    while (g_running) {
        int fd = connect_server();
        if (fd < 0) {
            sleep(2);
            continue;
        }
        static const char req[] = "GET /audio HTTP/1.1\r\nhost: localhost\r\n\r\n";
        if (!send_all(fd, req, sizeof(req) - 1)) {
            close(fd);
            sleep(2);
            continue;
        }
        char line[256];
        int rate = 0, channels = 0;
        bool ok = false, s16 = false;
        ssize_t n = read_line(fd, line, sizeof(line));
        if (n >= 0 && strstr(line, " 200"))
            ok = true;
        while (ok && (n = read_line(fd, line, sizeof(line))) > 0) {
            if (!strncasecmp(line, "x-h2-rate:", 10))
                rate = atoi(line + 10);
            else if (!strncasecmp(line, "x-h2-channels:", 14))
                channels = atoi(line + 14);
            else if (!strncasecmp(line, "x-h2-format:", 12))
                s16 = strstr(line, "s16le") != NULL;
        }
        if (ok && n == 0 && rate >= 8000 && rate <= 192000 && channels == AUDIO_CHANNELS && s16) {
            LOGI("audio: streaming at %d Hz", rate);
            play(fd, rate);
            LOGI("audio: connection closed");
        } else {
            LOGW("audio: no stream (%s)", ok ? "bad head" : "refused");
        }
        close(fd);
        if (g_running)
            sleep(1); // and around again: the game may not be mixing yet
    }
    return NULL;
}

int audio_start(void) {
    g_running = true;
    if (pthread_create(&g_thread, NULL, audio_loop, NULL) != 0) {
        g_running = false;
        return -1;
    }
    g_thread_created = true;
    return 0;
}

void audio_stop(void) {
    // Only what was created this run is joined (see stream_stop).
    g_running = false;
    if (g_thread_created) {
        pthread_join(g_thread, NULL);
        g_thread_created = false;
    }
}
