// The game's stream client: /eyes in, /pose out, over the headset's
// own loopback (adb reverse carries it to the game on the machine).
//
// One reader thread owns a /eyes connection for its life: the chunked
// framing comes off the socket, the access units split out of the byte
// stream at their delimiters (the same cut the server's ring makes:
// an AUD or an SPS starts a unit), and each unit goes to the codec. The
// render thread's motions and recovers queue out through a small lock:
// one /pose connection, reused until it breaks.
#include "h2quest.h"

#include <arpa/inet.h>
#include <errno.h>
#include <math.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#ifndef H2QUEST_PORT
#define H2QUEST_PORT 8771
#endif

#define POSE_QUEUE 64

struct motion {
    float dyaw, dpitch;
    bool recenter;
};

static pthread_t g_thread;
static pthread_t g_pose_thread;
static bool g_thread_created, g_pose_created;
static volatile bool g_running;
static volatile bool g_connected;

// the newest immersive sample, overwritten in place (never queued)
static struct pose_slot g_slot;
static uint16_t g_rumble[2]; // the newest 204's x-h2-rumble, under g_queue_lock
// The eyes reader publishes both fields together; the pose poster snapshots them.
static struct eyes_ack g_eyes_ack;

// the pose queue: many producers (the render thread), one consumer
static struct motion g_queue[POSE_QUEUE];
static unsigned g_queue_head, g_queue_tail;
static pthread_mutex_t g_queue_lock = PTHREAD_MUTEX_INITIALIZER;

static int connect_server(bool pose_socket) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0)
        return -1;
    // Every read comes back within two seconds so the threads keep
    // reaching their g_running checks and joins never hang.
    // A stalled pose request also holds up video receipts. Drop it before
    // the Mac's two-second receipt deadline and post again on a new socket.
    struct timeval tv = {.tv_sec = pose_socket ? 0 : 2,
                         .tv_usec = pose_socket ? 350000 : 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    if (pose_socket)
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
    // No Nagle: the pose goes out as one small write per sample, and
    // held back for the ACK of the last (the peer's delayed ACK is
    // 40 ms) each would be a frame of delay.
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

/// Why the last recv_live on this thread gave up, for the close log.
static __thread const char *g_why = "";

/// The longest a socket may stay silent before it counts as dead. The
/// two-second receive timeout only paces the loop: a stream with nothing
/// to say for that long (the game not drawing, a load, an encoder
/// restart) is quiet, not closed, and giving up on it reconnected the
/// app every few seconds.
#define SILENCE_MAX_MS 15000

/// recv that waits out the receive timeout while the app runs and the
/// peer is merely quiet. 0 at EOF, a dead peer, a long silence or the
/// app stopping; `g_why` says which.
static ssize_t recv_stream(int fd, void *buf, size_t n, bool wait_out_timeout) {
    int quiet_ms = 0;
    for (;;) {
        ssize_t got = recv(fd, buf, n, 0);
        if (got > 0)
            return got;
        if (got == 0) {
            g_why = "the server closed it";
            return 0;
        }
        if (errno == EINTR)
            continue;
        if (errno != EAGAIN && errno != EWOULDBLOCK) {
            g_why = strerror(errno);
            return 0;
        }
        if (!wait_out_timeout) {
            g_why = "pose response timed out";
            return 0;
        }
        quiet_ms += 2000;
        if (!g_running) {
            g_why = "the app is stopping";
            return 0;
        }
        if (quiet_ms >= SILENCE_MAX_MS) {
            g_why = "silent too long";
            return 0;
        }
    }
}

/// Reads a line (through CRLF) off the socket. A blank line is 0, EOF is -1.
static ssize_t read_line(int fd, char *out, size_t cap, bool wait_out_timeout) {
    size_t n = 0;
    while (n + 1 < cap) {
        char c;
        ssize_t r = recv_stream(fd, &c, 1, wait_out_timeout);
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

/// One buffered socket reader, so the chunked stream is consumed in
/// large reads.
struct reader {
    int fd;
    uint8_t buf[64 * 1024];
    size_t len, pos;
};

static ssize_t reader_fill(struct reader *r) {
    if (r->pos < r->len)
        return (ssize_t)(r->len - r->pos);
    ssize_t got = recv_stream(r->fd, r->buf, sizeof(r->buf), true);
    if (got <= 0)
        return 0;
    r->len = (size_t)got;
    r->pos = 0;
    return got;
}

static ssize_t reader_take(struct reader *r, uint8_t *out, size_t n) {
    size_t done = 0;
    while (done < n) {
        ssize_t have = reader_fill(r);
        if (have <= 0)
            return done ? (ssize_t)done : 0;
        size_t take = n - done < r->len - r->pos ? n - done : r->len - r->pos;
        memcpy(out + done, r->buf + r->pos, take);
        r->pos += take;
        done += take;
    }
    return (ssize_t)done;
}

/// Read chunk framing from the same buffer as chunk bodies. A socket read
/// for a body can already contain the next chunk's header.
static ssize_t reader_line(struct reader *r, char *out, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap) {
        uint8_t c;
        if (reader_take(r, &c, 1) != 1)
            return 0;
        if (c == '\n') {
            out[n] = 0;
            return (ssize_t)n;
        }
        if (c != '\r')
            out[n++] = (char)c;
    }
    g_why = "chunk header too long";
    return 0;
}

/// The most a unit still arriving may hold: a 3840x1920 key unit at the
/// immersive profile's 40 Mbit/s is ~350 KB, so a few MB leaves room for
/// a burst; a tail past it is a broken stream and is dropped.
#define HELD_MAX (4u << 20)

/// Whether a HEVC NAL type is a slice of a picture: 0 to 9 (trail, TSA,
/// STSA, RADL, RASL) and 16 to 21 (the IRAP pictures).
static bool nal_is_slice(int t) {
    return t <= 9 || (t >= 16 && t <= 21);
}

/// Whether the bytes carry a slice NAL behind a start code of either
/// length (HEVC: a two-byte header, the type in bits 1 to 6 of the first): the picture itself, not only a delimiter and
/// parameter sets.
static bool bytes_have_slice(const uint8_t *p, size_t n) {
    for (size_t i = 0; i + 3 < n; i++) {
        if (p[i] == 0 && p[i + 1] == 0 && p[i + 2] == 1) {
            if (nal_is_slice((p[i + 3] >> 1) & 0x3f))
                return true;
        }
    }
    return false;
}

/// The access-unit splitter: a unit starts at a long start code ahead of
/// an AUD (35), or of a parameter set (VPS, SPS, PPS: 32 to 34) after a
/// slice; the tail is the start of a unit still arriving. `held` carries the bytes between reads.
static void feed_units(uint8_t *held, size_t *held_len, uint8_t *chunk, size_t n) {
    size_t total = *held_len + n;
    uint8_t *buf = malloc(total);
    memcpy(buf, held, *held_len);
    memcpy(buf + *held_len, chunk, n);

    size_t marks[512];
    unsigned nmarks = 0;
    // An AUD always starts a unit; a parameter set only after a slice, so
    // a key frame's AUD, VPS, SPS, PPS, IDR stay one unit (the server's
    // split_units rule).
    bool has_slice = false;
    for (size_t i = 0; i + 5 < total && nmarks < 512; i++) {
        if (buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 0 &&
            buf[i + 3] == 1) {
            int t = (int)((buf[i + 4] >> 1) & 0x3f);
            bool ends = t == 35 || (t >= 32 && t <= 34 && has_slice);
            if (ends && i > 0) {
                marks[nmarks++] = i;
                has_slice = false;
            }
            if (nal_is_slice(t))
                has_slice = true;
        }
    }

    size_t start = 0;
    for (unsigned m = 0; m < nmarks; m++) {
        if (marks[m] > start) {
            codec_feed(buf + start, marks[m] - start);
            start = marks[m];
        }
    }
    // the last mark's unit (and any unmarked tail) waits for its end
    size_t tail = total - start;
    if (tail > HELD_MAX) {
        LOGW("eyes: a %zu-byte unit with no end; dropped", tail);
        tail = 0;
    }
    *held_len = tail;
    memcpy(held, buf + start, tail);
    free(buf);

    // The server sends one whole unit a chunk and does not wait for the
    // next frame's delimiter to end it (head_eyes.rs, read_units): what
    // is held at the end of a chunk is a complete frame once it has its
    // slice, and goes to the decoder now rather than a frame interval
    // later, when the next unit's delimiter would have cut it.
    if (*held_len > 4 && held[0] == 0 && held[1] == 0 && held[2] == 0 && held[3] == 1 &&
        bytes_have_slice(held, *held_len)) {
        codec_feed(held, *held_len);
        *held_len = 0;
    }
}

static void *eyes_loop(void *unused) {
    (void)unused;
    // On the heap: a key unit is far past a thread stack's comfort.
    uint8_t *held = malloc(HELD_MAX);
    size_t held_len = 0;

    while (g_running) {
        pthread_mutex_lock(&g_queue_lock);
        g_eyes_ack = (struct eyes_ack){0};
        pthread_mutex_unlock(&g_queue_lock);
        int fd = connect_server(false);
        if (fd < 0) {
            g_connected = false;
            sleep(2);
            continue;
        }
        static const char req[] = "GET /eyes?profile=immersive&feedback=1 HTTP/1.1\r\nhost: localhost\r\n\r\n";
        if (!send_all(fd, req, sizeof(req) - 1)) {
            close(fd);
            g_connected = false;
            sleep(2);
            continue;
        }

        // the status line and the headers, then chunks
        char line[256];
        bool chunked = false;
        uint64_t ticket = 0;
        bool have_ticket = false;
        while (read_line(fd, line, sizeof(line), true) > 0) {
            if (line[0] == 0)
                break;
            if (!strncasecmp(line, "transfer-encoding:", 18) &&
                strstr(line, "chunked"))
                chunked = true;
            if (eyes_ticket_header(line, &ticket))
                have_ticket = true;
        }
        if (!chunked) {
            LOGW("eyes: not a chunked answer: %.32s", line);
            close(fd);
            g_connected = false;
            sleep(2);
            continue;
        }
        pthread_mutex_lock(&g_queue_lock);
        g_eyes_ack = (struct eyes_ack){.ticket = ticket, .seq = 0, .valid = have_ticket};
        pthread_mutex_unlock(&g_queue_lock);
        g_connected = true;
        LOGI("eyes: streaming");
        held_len = 0;
        g_why = "the stream ended";
        struct timespec began;
        clock_gettime(CLOCK_MONOTONIC, &began);
        unsigned long long got_bytes = 0, got_chunks = 0;

        struct reader r = {.fd = fd};
        bool open = true;
        while (open && g_running) {
            char size_line[128];
            if (reader_line(&r, size_line, sizeof(size_line)) <= 0)
                break;
            uint64_t sz, seq;
            bool has_seq;
            if (!eyes_chunk_header(size_line, &sz, &seq, &has_seq)) {
                g_why = "invalid chunk header";
                break;
            }
            if (sz == 0) {
                g_why = "the server ended the stream";
                break; // the end chunk
            }
            static uint8_t chunk[HELD_MAX];
            if (sz > sizeof(chunk)) {
                LOGW("eyes: chunk %llu over the buffer", (unsigned long long)sz);
                g_why = "a chunk over the buffer";
                break;
            }
            if (reader_take(&r, chunk, sz) != (ssize_t)sz)
                break;
            char crlf[2];
            if (reader_take(&r, (uint8_t *)crlf, 2) != 2 ||
                crlf[0] != '\r' || crlf[1] != '\n') {
                g_why = "invalid chunk terminator";
                break;
            }
            // The acknowledgement means the whole wire unit arrived, including
            // its framing, even if the decoder subsequently drops it.
            if (have_ticket && has_seq) {
                pthread_mutex_lock(&g_queue_lock);
                g_eyes_ack = (struct eyes_ack){.ticket = ticket, .seq = seq, .valid = true};
                pthread_mutex_unlock(&g_queue_lock);
            }
            feed_units(held, &held_len, chunk, (size_t)sz);
            got_bytes += sz;
            got_chunks++;
        }
        pthread_mutex_lock(&g_queue_lock);
        g_eyes_ack = (struct eyes_ack){0};
        pthread_mutex_unlock(&g_queue_lock);
        g_connected = false;
        struct timespec ended;
        clock_gettime(CLOCK_MONOTONIC, &ended);
        LOGI("eyes: connection closed: %s (after %.1f s, %llu chunks, %llu bytes)",
             g_why,
             (double)(ended.tv_sec - began.tv_sec) + (double)(ended.tv_nsec - began.tv_nsec) / 1e9,
             got_chunks, got_bytes);
        close(fd);
        if (g_running)
            sleep(1); // and around again: the server serves a new one
    }
    free(held);
    return NULL;
}

/// The /pose poster: one connection, one request per queued motion.
/// Motion deltas are cumulative between posts, so nothing is lost when
/// the connection is down.
static void *pose_loop(void *unused) {
    (void)unused;
    int fd = -1;
    float dyaw = 0, dpitch = 0;
    bool have = false, recenter = false;
    struct eyes_ack sent_ack = {0};

    while (g_running) {
        struct motion m;
        bool got = false;
        pthread_mutex_lock(&g_queue_lock);
        if (g_queue_head != g_queue_tail) {
            m = g_queue[g_queue_head % POSE_QUEUE];
            g_queue_head = (g_queue_head + 1) % POSE_QUEUE;
            got = true;
        }
        pthread_mutex_unlock(&g_queue_lock);
        if (got) {
            if (m.recenter) {
                recenter = true;
            } else {
                dyaw += m.dyaw;
                dpitch += m.dpitch;
                have = true;
            }
        }

        // The immersive sample first: only the newest is ever sent.
        struct h2_immersive imm;
        struct eyes_ack ack;
        bool imm_got;
        pthread_mutex_lock(&g_queue_lock);
        imm_got = pose_slot_take(&g_slot, &imm);
        ack = g_eyes_ack;
        pthread_mutex_unlock(&g_queue_lock);
        bool new_ack = ack.valid && ack.seq &&
                       (ack.ticket != sent_ack.ticket || ack.seq != sent_ack.seq);
        if (imm_got || new_ack) {
            // A new connection never replays motion collected while offline.
            if (fd < 0 && imm_got) imm.motion_count = 0;
            bool sent = false;
            if (fd < 0)
                fd = connect_server(true);
            if (fd >= 0) {
                char body[12288];
                int n = pose_json_ack(imm_got ? &imm : NULL, &ack, body, sizeof(body));
                // Head and body in one send: two small ones leave the
                // second waiting on the first's ACK where Nagle is on.
                char request[12544];
                int rn = n > 0 ? snprintf(request, sizeof(request),
                                  "POST /pose HTTP/1.1\r\nhost: localhost\r\n"
                                  "content-type: application/json\r\n"
                                  "content-length: %d\r\n\r\n%.*s", n, n, body) : 0;
                if (n > 0 && rn > 0 && rn < (int)sizeof(request) &&
                    send_all(fd, request, (size_t)rn)) {
                    // The answer's head: x-h2-rumble is the game's rumble
                    // now (an answer without it is none).
                    char line[256];
                    uint16_t rumble[2] = {0, 0};
                    int status = 0;
                    long body_len = 0;
                    if (read_line(fd, line, sizeof(line), false) > 0)
                        sscanf(line, "HTTP/%*s %d", &status);
                    ssize_t header = -1;
                    while (status && (header = read_line(fd, line, sizeof(line), false)) > 0) {
                        if (strncasecmp(line, "content-length:", 15) == 0)
                            body_len = strtol(line + 15, NULL, 10);
                        if (strncasecmp(line, "x-h2-rumble:", 12) == 0) {
                            unsigned l = 0, r = 0;
                            if (sscanf(line + 12, " %u , %u", &l, &r) == 2) {
                                rumble[0] = l > 65535 ? 65535 : (uint16_t)l;
                                rumble[1] = r > 65535 ? 65535 : (uint16_t)r;
                            }
                        }
                    }
                    // The body too, or it is read as the next answer's head.
                    char why[256] = {0};
                    long left = body_len;
                    while (header == 0 && left > 0) {
                        char c;
                        if (recv_stream(fd, &c, 1, false) <= 0)
                            break;
                        if (body_len - left < (long)sizeof(why) - 1)
                            why[body_len - left] = c;
                        left--;
                    }
                    static int refused;
                    if (status != 204 && status != 200 && refused++ % 300 == 0)
                        LOGW("pose: the game answered %d (%d so far): %s", status, refused, why);
                    if (header != 0 || left > 0) { // the connection is gone
                        LOGW("pose: no answer from the game (%s); reconnecting", g_why);
                        close(fd);
                        fd = -1;
                    }
                    pthread_mutex_lock(&g_queue_lock);
                    g_rumble[0] = rumble[0];
                    g_rumble[1] = rumble[1];
                    pthread_mutex_unlock(&g_queue_lock);
                    if (header == 0 && left == 0 && (status == 204 || status == 200))
                        sent_ack = ack;
                    sent = header == 0 && left == 0; // unanswered presses ride the next
                } else {
                    close(fd);
                    fd = -1;
                }
            }
            if (imm_got && !sent) { // its presses ride the next sample
                pthread_mutex_lock(&g_queue_lock);
                pose_slot_failed(&g_slot, &imm);
                pthread_mutex_unlock(&g_queue_lock);
            }
        }

        bool posted = false;
        if (have || recenter) {
            if (fd < 0)
                fd = connect_server(true);
            if (fd >= 0) {
                char body[96];
                int n;
                if (recenter)
                    n = snprintf(body, sizeof(body), "{\"recenter\":true}");
                else
                    n = snprintf(body, sizeof(body),
                                 "{\"dyaw\":%.4f,\"dpitch\":%.4f}", dyaw, dpitch);
                char head[160];
                int hn = snprintf(head, sizeof(head),
                                  "POST /pose HTTP/1.1\r\nhost: localhost\r\n"
                                  "content-type: application/json\r\n"
                                  "content-length: %d\r\n\r\n", n);
                if (send_all(fd, head, (size_t)hn) && send_all(fd, body, (size_t)n)) {
                    // drain the answer's head so the connection stays reusable
                    char sink[256];
                    ssize_t header;
                    do {
                        header = read_line(fd, sink, sizeof(sink), false);
                    } while (header > 0);
                    if (header < 0) {
                        close(fd);
                        fd = -1;
                    }
                    posted = header == 0;
                }
            }
        }
        if (posted) {
            if (recenter)
                recenter = false;
            if (have) {
                dyaw = 0;
                dpitch = 0;
                have = false;
            }
        } else if ((have || recenter) && fd >= 0) {
            // Only a failed flat request ends the connection here. The
            // idle loop between immersive poses keeps its socket open.
            close(fd);
            fd = -1;
        }
        usleep(2000); // fast enough for the 72 Hz immersive sample
    }
    if (fd >= 0)
        close(fd);
    return NULL;
}

int stream_start(void) {
    pthread_mutex_lock(&g_queue_lock);
    memset(&g_slot, 0, sizeof g_slot);
    pthread_mutex_unlock(&g_queue_lock);
    g_running = true;
    if (pthread_create(&g_thread, NULL, eyes_loop, NULL) == 0)
        g_thread_created = true;
    else
        return -1;
    if (pthread_create(&g_pose_thread, NULL, pose_loop, NULL) == 0)
        g_pose_created = true;
    else
        return -1;
    return 0;
}

void stream_stop(void) {
    // Only what was created this run is joined: a resume after the
    // process sat idle can fail before stream_start, and joining a
    // zero handle aborts the process.
    g_running = false;
    if (g_thread_created) {
        pthread_join(g_thread, NULL);
        g_thread_created = false;
    }
    if (g_pose_created) {
        pthread_join(g_pose_thread, NULL);
        g_pose_created = false;
    }
}

void stream_send_pose(float dyaw, float dpitch) {
    pthread_mutex_lock(&g_queue_lock);
    unsigned next = (g_queue_tail + 1) % POSE_QUEUE;
    if (next != g_queue_head) { // a full queue drops the oldest motion
        g_queue[g_queue_tail % POSE_QUEUE] = (struct motion){
            .dyaw = dyaw, .dpitch = dpitch};
        g_queue_tail = next;
    }
    pthread_mutex_unlock(&g_queue_lock);
}

void stream_clear_pointers(void) {
    pthread_mutex_lock(&g_queue_lock);
    pose_slot_clear_pointers(&g_slot);
    pthread_mutex_unlock(&g_queue_lock);
}

void stream_send_immersive(const struct h2_immersive *s) {
    pthread_mutex_lock(&g_queue_lock);
    pose_slot_put(&g_slot, s);
    pthread_mutex_unlock(&g_queue_lock);
}

void stream_rumble(uint16_t out[2]) {
    pthread_mutex_lock(&g_queue_lock);
    out[0] = g_rumble[0];
    out[1] = g_rumble[1];
    pthread_mutex_unlock(&g_queue_lock);
}

void stream_send_recenter(void) {
    pthread_mutex_lock(&g_queue_lock);
    unsigned next = (g_queue_tail + 1) % POSE_QUEUE;
    if (next != g_queue_head) {
        g_queue[g_queue_tail % POSE_QUEUE] =
            (struct motion){.recenter = true};
        g_queue_tail = next;
    }
    pthread_mutex_unlock(&g_queue_lock);
}

bool stream_connected(void) { return g_connected; }
