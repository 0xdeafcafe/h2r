// The game's sound: GET /audio in, AAudio out.
//
// One thread owns a /audio connection for its life, as stream.c's reader
// owns /eyes: the response head names the format (x-h2-rate), then frames
// follow - u32 LE sequence, u32 LE frame count, that many s16le stereo
// frames (head_audio.rs). Each frame goes to a low-latency shared AAudio
// stream with a non-blocking write. The stream holds about
// AUDIO_TARGET_MS of audio: past AUDIO_MAX_MS queued, arriving frames are
// dropped until it is back at the target, so a stall (the headset busy,
// the network late) costs a gap and never a growing delay.
#include "h2quest.h"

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
#include <unistd.h>

#ifndef H2QUEST_PORT
#define H2QUEST_PORT 8771
#endif

#define AUDIO_CHANNELS 2
#define AUDIO_TARGET_MS 40
#define AUDIO_MAX_MS 80
// A frame carries at most 20 ms (head_audio.rs MAX_FRAME_MS); the
// ceiling leaves room for a high rate.
#define AUDIO_FRAME_MAX 4096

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

/// Reads exactly n bytes; false at EOF, an error, or shutdown. A receive
/// timeout is a quiet game (nothing mixed yet), not an error: it waits on.
static bool read_full(int fd, void *buf, size_t n) {
    uint8_t *p = buf;
    while (n > 0 && g_running) {
        ssize_t r = recv(fd, p, n, 0);
        if (r > 0) {
            p += r;
            n -= (size_t)r;
        } else if (r == 0) {
            return false;
        } else if (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR) {
            return false;
        }
    }
    return n == 0;
}

/// Opens the output at `rate`: low-latency, shared, stereo s16. NULL on failure.
static AAudioStream *open_output(int rate) {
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
    AAudioStream *s = NULL;
    aaudio_result_t r = AAudioStreamBuilder_openStream(b, &s);
    AAudioStreamBuilder_delete(b);
    if (r != AAUDIO_OK) {
        LOGW("audio: open failed: %s", AAudio_convertResultToText(r));
        return NULL;
    }
    // Two bursts of buffer: small enough for latency, one spare against
    // a late callback. Our own queue limit (AUDIO_TARGET_MS) sits above it.
    int burst = AAudioStream_getFramesPerBurst(s);
    AAudioStream_setBufferSizeInFrames(s, burst * 2);
    LOGI("audio: %d Hz, burst %d, buffer %d, mode %d", AAudioStream_getSampleRate(s),
         burst, AAudioStream_getBufferSizeInFrames(s),
         (int)AAudioStream_getPerformanceMode(s));
    return s;
}

/// Plays one connection's frames until it ends.
static void play(int fd, int rate) {
    AAudioStream *out = open_output(rate);
    if (!out)
        return;
    static int16_t pcm[AUDIO_FRAME_MAX * AUDIO_CHANNELS];
    int64_t written = 0; // frames handed to the stream
    int64_t target = (int64_t)rate * AUDIO_TARGET_MS / 1000;
    int64_t max_queued = (int64_t)rate * AUDIO_MAX_MS / 1000;
    bool started = false, dropping = false;
    uint32_t want_seq = 0;
    uint64_t dropped = 0;

    while (g_running) {
        uint32_t head[2];
        if (!read_full(fd, head, sizeof(head)))
            break;
        uint32_t seq = head[0], frames = head[1];
        if (frames == 0 || frames > AUDIO_FRAME_MAX) {
            LOGW("audio: a frame of %u frames", frames);
            break;
        }
        if (!read_full(fd, pcm, (size_t)frames * AUDIO_CHANNELS * sizeof(int16_t)))
            break;
        if (seq != want_seq)
            LOGW("audio: sequence %u, wanted %u", seq, want_seq);
        want_seq = seq + 1;

        // What the device has yet to play. After an underrun the device
        // counts silence, so read can pass written: queued is then 0.
        int64_t read = AAudioStream_getFramesRead(out);
        int64_t queued = written - read;
        if (queued < 0) {
            written = read;
            queued = 0;
        }
        // Behind: drop frames until the queue is back at the target.
        if (queued > max_queued)
            dropping = true;
        if (dropping && queued <= target)
            dropping = false;
        if (dropping) {
            if (++dropped % 100 == 1)
                LOGW("audio: behind by %lld ms, dropping", (long long)(queued * 1000 / rate));
            continue;
        }
        // Non-blocking: what the stream cannot take now is dropped as well.
        aaudio_result_t w = AAudioStream_write(out, pcm, (int32_t)frames, 0);
        if (w < 0) {
            LOGW("audio: write failed: %s", AAudio_convertResultToText(w));
            break;
        }
        written += w;
        // Start with a little queued, so the first callback has audio.
        if (!started && written - read >= target / 2) {
            AAudioStream_requestStart(out);
            started = true;
        }
    }
    AAudioStream_requestStop(out);
    AAudioStream_close(out);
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
