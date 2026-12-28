// The game's stream client: the eye wire in, /pose out, over the
// headset's own loopback (adb reverse carries it to the game on the
// machine).
//
// One reader thread owns an eye wire connection (GET /eyes/wire upgraded
// to h2-eye-wire/1, eye_wire.h) for its life: each FRAME header takes a
// decoder input buffer and its SLICEs are read straight into it (codec.c);
// PINGs are answered for the game's clock. A writer thread per connection
// sends the app's messages in order: RECEIVED as a frame is off the
// socket, DONE as the decoder and the GL thread settle it, RECOVER after
// a loss, PONG, STATS once a second. The render thread's motions and
// recentres queue out through a small lock: one /pose connection, reused
// until it breaks.
#include "h2quest.h"
#include "pose_http.h"
#include "view.h"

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
static _Atomic bool g_running;
static _Atomic uint64_t g_bytes_total;
static struct ui_link g_link; // under g_fb_lock with the eye socket

// the newest immersive sample, overwritten in place (never queued)
static struct pose_slot g_slot;
static struct cursor_settings g_cursor_settings; // under g_queue_lock with the panel
static struct cursor_art g_art; // pending transfer to GL under the same lock
static struct answer_state g_answer; // the newest answers' panel and rumble, under g_queue_lock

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
#define SILENCE_MAX_MS 45000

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

static bool send_all(int fd, const void *buf, size_t len) {
    const char *p = buf;
    while (len > 0) {
        ssize_t w = send(fd, p, len, MSG_NOSIGNAL);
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
    bool wait_out_timeout;
    uint8_t buf[64 * 1024];
    size_t len, pos;
};

static ssize_t reader_fill(struct reader *r) {
    if (r->pos < r->len)
        return (ssize_t)(r->len - r->pos);
    ssize_t got = recv_stream(r->fd, r->buf, sizeof(r->buf), r->wait_out_timeout);
    if (got <= 0)
        return 0;
    r->len = (size_t)got;
    r->pos = 0;
    return got;
}

static ssize_t reader_take(struct reader *r, uint8_t *out, size_t n) {
    size_t done = 0;
    while (done < n) {
        // Drain bytes read ahead with the header first. For bulk slices
        // let recv write directly to MediaCodec, keeping small tail reads
        // buffered so they can take the next header with them.
        if (r->pos == r->len && n - done >= 4096) {
            ssize_t got = recv_stream(r->fd, out + done, n - done, r->wait_out_timeout);
            if (got <= 0)
                break;
            done += (size_t)got;
            continue;
        }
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

/// Read a CRLF-delimited line from the same buffer as following data. A
/// socket read for headers can already contain the next chunk's header.
static ssize_t reader_line(struct reader *r, char *out, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap) {
        uint8_t c;
        if (reader_take(r, &c, 1) != 1)
            return -1;
        if (c == '\n') {
            out[n] = 0;
            return (ssize_t)n;
        }
        if (c != '\r')
            out[n++] = (char)c;
    }
    g_why = "HTTP line too long";
    return -1;
}

// ---- the eye wire's writer: the app's messages, in order ----

#define FEEDBACK_QUEUE 256

static struct {
    uint8_t b[WIRE_APP_MAX];
    uint8_t n;
    bool pong; // its send time is stamped as it goes out
} g_fb[FEEDBACK_QUEUE];
static unsigned g_fb_head, g_fb_tail;
static pthread_mutex_t g_fb_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_fb_cond = PTHREAD_COND_INITIALIZER;
static int g_fb_fd = -1;     // the connection's socket, under g_fb_lock
static bool g_fb_run;        // the writer runs, under g_fb_lock
static pthread_t g_fb_thread;
// What DONE reported, for STATS.
static _Atomic uint64_t g_shown_total, g_dropped_total;
static _Atomic float g_display_hz;

void stream_display_period(int64_t period_ns) {
    g_display_hz = period_ns > 0 ? (float)(1e9 / (double)period_ns) : 0.0f;
}

static uint64_t wire_now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

/// Queues one message for the writer; a full queue drops it (a report is
/// worth less than the frames the queue would hold up).
static void fb_push(const uint8_t *b, size_t n, bool pong) {
    pthread_mutex_lock(&g_fb_lock);
    unsigned next = (g_fb_tail + 1) % FEEDBACK_QUEUE;
    if (g_fb_run && next != g_fb_head && n <= WIRE_APP_MAX) {
        memcpy(g_fb[g_fb_tail].b, b, n);
        g_fb[g_fb_tail].n = (uint8_t)n;
        g_fb[g_fb_tail].pong = pong;
        g_fb_tail = next;
        pthread_cond_signal(&g_fb_cond);
    }
    pthread_mutex_unlock(&g_fb_lock);
}

static void *fb_loop(void *unused) {
    (void)unused;
    uint64_t last_stats = wire_now(), shown_at_stats = g_shown_total;
    pthread_mutex_lock(&g_fb_lock);
    while (g_fb_run) {
        if (g_fb_head == g_fb_tail) {
            struct timespec until;
            clock_gettime(CLOCK_REALTIME, &until);
            until.tv_nsec += 250000000;
            if (until.tv_nsec >= 1000000000) {
                until.tv_sec++;
                until.tv_nsec -= 1000000000;
            }
            pthread_cond_timedwait(&g_fb_cond, &g_fb_lock, &until);
        }
        uint8_t msg[WIRE_APP_MAX];
        size_t n = 0;
        if (g_fb_head != g_fb_tail) {
            memcpy(msg, g_fb[g_fb_head].b, g_fb[g_fb_head].n);
            n = g_fb[g_fb_head].n;
            if (g_fb[g_fb_head].pong) {
                // the answer's own send time, as late as it can be taken
                uint64_t t = wire_now();
                for (int k = 0; k < 8; k++)
                    msg[WIRE_HEADER_LEN + 24 + k] = (uint8_t)(t >> (8 * k));
            }
            g_fb_head = (g_fb_head + 1) % FEEDBACK_QUEUE;
        }
        int fd = g_fb_fd;
        pthread_mutex_unlock(&g_fb_lock);
        uint64_t now = wire_now();
        bool sent = !n || send_all(fd, msg, n);
        // A steady stream always has an acknowledgement ready. Report
        // after it instead of waiting for a quarter-second idle gap.
        if (sent && now - last_stats >= 1000000000ull) {
            double secs = (double)(now - last_stats) / 1e9;
            uint64_t shown = g_shown_total;
            float fps = (float)((double)(shown - shown_at_stats) / secs);
            n = wire_stats(msg, fps, g_display_hz, shown, g_dropped_total);
            last_stats = now;
            shown_at_stats = shown;
            sent = send_all(fd, msg, n);
        }
        if (!sent) {
            // The reader sees the socket end and reconnects.
            shutdown(fd, SHUT_RDWR);
            pthread_mutex_lock(&g_fb_lock);
            g_fb_run = false;
            break;
        }
        pthread_mutex_lock(&g_fb_lock);
    }
    pthread_mutex_unlock(&g_fb_lock);
    return NULL;
}

static bool fb_start(int fd) {
    pthread_mutex_lock(&g_fb_lock);
    g_fb_fd = fd;
    g_fb_run = true;
    g_fb_head = g_fb_tail = 0;
    pthread_mutex_unlock(&g_fb_lock);
    if (pthread_create(&g_fb_thread, NULL, fb_loop, NULL) != 0) {
        pthread_mutex_lock(&g_fb_lock);
        g_fb_run = false;
        pthread_mutex_unlock(&g_fb_lock);
        return false;
    }
    return true;
}

static void fb_stop(void) {
    pthread_mutex_lock(&g_fb_lock);
    g_fb_run = false;
    pthread_cond_signal(&g_fb_cond);
    pthread_mutex_unlock(&g_fb_lock);
    pthread_join(g_fb_thread, NULL);
    pthread_mutex_lock(&g_fb_lock);
    g_fb_fd = -1;
    pthread_mutex_unlock(&g_fb_lock);
}

void stream_frame_done(uint64_t seq, enum wire_outcome outcome, uint64_t t_queued_ns,
                       uint64_t t_decoded_ns, uint64_t t_latched_ns, uint64_t t_display_ns) {
    if (outcome == WIRE_SHOWN) {
        g_shown_total++;
        pthread_mutex_lock(&g_fb_lock);
        ui_link_shown(&g_link, t_queued_ns, t_latched_ns);
        pthread_mutex_unlock(&g_fb_lock);
    } else if (outcome != WIRE_STALE)
        g_dropped_total++;
    uint8_t b[WIRE_APP_MAX];
    size_t n = wire_done(b, seq, outcome, t_queued_ns, t_decoded_ns, t_latched_ns, t_display_ns);
    fb_push(b, n, false);
}

void stream_recover(uint64_t last_good, bool key) {
    uint8_t b[WIRE_APP_MAX];
    LOGW("wire: a frame after %llu was lost; asking for a %s", (unsigned long long)last_good,
         key ? "key" : "refresh");
    fb_push(b, wire_recover(b, last_good, key), false);
}

// ---- the eye wire's reader ----

/// The largest non-slice payload read whole (a FRAME with its record, a
/// HUD's tiles); a slice is read straight to its destination.
#define PAYLOAD_MAX (WIRE_FRAME_FIXED + 65536 + (4u << 20))

/// Reads `n` bytes away: a dropped frame's slice, a message of a kind this
/// app does not know.
static bool discard(struct reader *r, uint8_t *scratch, size_t cap, size_t n) {
    while (n > 0) {
        size_t take = n < cap ? n : cap;
        if (reader_take(r, scratch, take) != (ssize_t)take)
            return false;
        n -= take;
    }
    return true;
}

/// Opens the connection: the upgrade request and its 101.
static bool wire_open(struct reader *r) {
    static const char req[] = "GET " WIRE_PATH " HTTP/1.1\r\nhost: localhost\r\n"
                              "upgrade: " WIRE_UPGRADE "\r\nconnection: upgrade\r\n\r\n";
    if (!send_all(r->fd, req, sizeof(req) - 1))
        return false;
    char line[256] = {0};
    if (reader_line(r, line, sizeof line) <= 0 || strncmp(line, "HTTP/1.1 101 ", 13) != 0) {
        LOGW("wire: not an upgrade: %.48s", line);
        return false;
    }
    ssize_t got;
    while ((got = reader_line(r, line, sizeof line)) > 0) {
    }
    return got == 0;
}

static void set_last_close(const char *why) {
    pthread_mutex_lock(&g_fb_lock);
    g_link.opened_ns = g_link.shown_ns = 0;
    snprintf(g_link.last_close, sizeof g_link.last_close, "%s", why);
    pthread_mutex_unlock(&g_fb_lock);
}

struct ui_link stream_link_now(void) {
    pthread_mutex_lock(&g_fb_lock);
    struct ui_link link = g_link;
    pthread_mutex_unlock(&g_fb_lock);
    return link;
}

uint64_t stream_bytes_total(void) { return g_bytes_total; }

void stream_request_reconnect(uint64_t opened_ns) {
    // fb_stop retires the descriptor under this same lock before close.
    // Never leave a request behind for the next healthy connection.
    pthread_mutex_lock(&g_fb_lock);
    if (opened_ns && opened_ns == g_link.opened_ns && g_fb_run && g_fb_fd >= 0)
        shutdown(g_fb_fd, SHUT_RDWR);
    pthread_mutex_unlock(&g_fb_lock);
}

static void *eyes_loop(void *unused) {
    (void)unused;
    // On the heap: a HUD payload can run to megabytes.
    uint8_t *payload = malloc(PAYLOAD_MAX);
    // On the heap too: a buffered reader's 64 KiB is past a thread
    // stack's comfort.
    struct reader *r = malloc(sizeof *r);

    while (g_running) {
        int fd = connect_server(false);
        if (fd < 0) {
            set_last_close("cannot reach the video port");
            sleep(2);
            continue;
        }
        *r = (struct reader){.fd = fd, .wait_out_timeout = true};
        bool upgraded = wire_open(r);
        if (!upgraded || !fb_start(fd)) {
            close(fd);
            set_last_close(upgraded ? "cannot start video feedback" : "no video handshake");
            sleep(2);
            continue;
        }
        // Main10 unless this headset cannot decode it (no hevc decoder
        // lists it, or the decoder failed on it: `codec_wants_eight_bit`);
        // the game streams 8-bit Main to a HELLO without the bit.
        uint8_t hello[WIRE_APP_MAX];
        uint16_t caps = codec_hevc_main10() != 0 && !codec_wants_eight_bit() ? WIRE_APP_CAP_MAIN10 : 0;
        fb_push(hello, wire_app_hello(hello, caps, g_display_hz, wire_now()), false);
        pthread_mutex_lock(&g_fb_lock);
        g_link = (struct ui_link){.opened_ns = wire_now()};
        pthread_mutex_unlock(&g_fb_lock);
        LOGI("wire: streaming");
        g_why = "the stream ended";
        struct timespec began;
        clock_gettime(CLOCK_MONOTONIC, &began);
        unsigned long long frames = 0, bytes = 0;
        // The frame being read: its seq, the slices still to come, its
        // first byte's time.
        uint64_t cur_seq = 0, t_first = 0;
        unsigned slices_left = 0;

        while (g_running) {
            uint8_t hb[WIRE_HEADER_LEN];
            if (reader_take(r, hb, sizeof hb) != (ssize_t)sizeof hb)
                break;
            uint64_t t_arrive = wire_now();
            struct wire_header h;
            wire_header_parse(hb, &h);
            if (h.len > WIRE_MAX_PAYLOAD) {
                g_why = "a message over the limit";
                break;
            }
            if (h.kind == WIRE_SLICE) {
                uint8_t sh[WIRE_SLICE_FIXED];
                if (h.len < WIRE_SLICE_FIXED || reader_take(r, sh, sizeof sh) != (ssize_t)sizeof sh) {
                    g_why = "a broken slice";
                    break;
                }
                struct wire_slice sl;
                wire_slice_head_parse(sh, &sl);
                size_t n = h.len - WIRE_SLICE_FIXED;
                uint8_t *dst = sl.seq == cur_seq && slices_left ? codec_frame_at(sl.offset, n) : NULL;
                if (dst ? reader_take(r, dst, n) != (ssize_t)n
                        : !discard(r, payload, PAYLOAD_MAX, n))
                    break;
                bytes += n;
                g_bytes_total += n;
                if (sl.seq == cur_seq && slices_left && --slices_left == 0) {
                    uint64_t t_done = wire_now();
                    uint8_t m[WIRE_APP_MAX];
                    fb_push(m, wire_received(m, cur_seq, t_first, t_done), false);
                    codec_frame_end(t_done);
                    frames++;
                    if (codec_take_reconnect()) {
                        g_why = "the decoder asked for an 8-bit stream";
                        goto closed; // around again, its HELLO without Main10
                    }
                }
                continue;
            }
            if (h.len > PAYLOAD_MAX) {
                if (!discard(r, payload, PAYLOAD_MAX, h.len))
                    break;
                continue;
            }
            if (reader_take(r, payload, h.len) != (ssize_t)h.len)
                break;
            switch (h.kind) {
            case WIRE_FRAME: {
                struct wire_frame f;
                if (!wire_frame_parse(payload, h.len, &f)) {
                    g_why = "a broken frame header";
                    goto closed;
                }
                struct render_record rec;
                bool stamped = f.record_len && record_decode(f.record, f.record_len, &rec);
                if (f.record_len && !stamped) {
                    static int said;
                    if (!said++)
                        LOGW("wire: a render record of another version (%u bytes)", f.record_len);
                }
                if (slices_left)
                    codec_frame_abort(); // the last frame's slices never all came
                cur_seq = f.seq;
                slices_left = f.slices;
                t_first = t_arrive;
                codec_frame_begin(&f, stamped ? &rec : NULL, t_first);
                break;
            }
            case WIRE_HUD:
                if (h.len >= 8 && slices_left) {
                    uint64_t seq = 0;
                    for (int k = 0; k < 8; k++)
                        seq |= (uint64_t)payload[k] << (8 * k);
                    if (seq == cur_seq)
                        codec_frame_hud(payload + 8, h.len - 8);
                }
                break;
            case WIRE_PING: {
                struct wire_ping ping;
                if (wire_ping_parse(payload, h.len, &ping)) {
                    uint8_t m[WIRE_APP_MAX];
                    fb_push(m, wire_pong(m, ping.id, ping.server_ns, t_arrive, 0), true);
                }
                break;
            }
            case WIRE_HELLO: {
                struct wire_hello hello_in;
                if (wire_hello_parse(payload, h.len, &hello_in))
                    LOGI("wire: game v%u, codec %u, %u-bit, caps %#x, %u Hz", hello_in.version,
                         hello_in.codec, hello_in.bit_depth, hello_in.caps, hello_in.frame_rate);
                break;
            }
            default:
                break; // a kind this app does not know: skipped whole
            }
            if (codec_take_reconnect()) {
                g_why = "the decoder asked for an 8-bit stream";
                break; // around again, its HELLO without Main10
            }
        }
    closed:
        codec_frame_abort();
        fb_stop();
        set_last_close(g_why);
        struct timespec ended;
        clock_gettime(CLOCK_MONOTONIC, &ended);
        LOGI("wire: connection closed: %s (after %.1f s, %llu frames, %llu bytes)", g_why,
             (double)(ended.tv_sec - began.tv_sec) + (double)(ended.tv_nsec - began.tv_nsec) / 1e9,
             frames, bytes);
        close(fd);
        if (g_running)
            sleep(1); // and around again: the server serves a new one
    }
    free(payload);
    free(r);
    return NULL;
}

static ssize_t pose_reader_line(void *ctx, char *out, size_t cap) {
    return reader_line(ctx, out, cap);
}

static ssize_t pose_reader_bytes(void *ctx, uint8_t *out, size_t n) {
    return reader_take(ctx, out, n);
}

static int connect_pose(struct reader *r) {
    r->pos = r->len = 0;
    r->fd = connect_server(true);
    if (r->fd >= 0) {
        // A server without artwork support always uses the built-in pair.
        pthread_mutex_lock(&g_queue_lock);
        free(g_art.png);
        g_art = (struct cursor_art){.changed = true, .mode = CURSOR_STOCK};
        pthread_mutex_unlock(&g_queue_lock);
    }
    return r->fd;
}

/// The /pose poster: one connection, one request per queued motion.
/// Motion deltas are cumulative between posts, so nothing is lost when
/// the connection is down.
static void *pose_loop(void *unused) {
    (void)unused;
    int fd = -1;
    float dyaw = 0, dpitch = 0;
    bool have = false, recenter = false;
    struct reader response_reader = {.fd = -1};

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
        bool imm_got;
        pthread_mutex_lock(&g_queue_lock);
        imm_got = pose_slot_take(&g_slot, &imm);
        pthread_mutex_unlock(&g_queue_lock);
        if (imm_got) {
            // A new connection never replays motion collected while offline.
            if (fd < 0) imm.motion_count = 0;
            bool sent = false;
            if (fd < 0)
                fd = connect_pose(&response_reader);
            if (fd >= 0) {
                char body[12288];
                int n = pose_json(&imm, body, sizeof(body));
                // Head and body in one send: two small ones leave the
                // second waiting on the first's ACK where Nagle is on.
                char request[12544];
                int rn = n > 0 ? snprintf(request, sizeof(request),
                                  "POST /pose HTTP/1.1\r\nhost: localhost\r\n"
                                  "x-h2-cursor-art: 1\r\n"
                                  "content-type: application/json\r\n"
                                  "content-length: %d\r\n\r\n%.*s", n, n, body) : 0;
                if (n > 0 && rn > 0 && rn < (int)sizeof(request) &&
                    send_all(fd, request, (size_t)rn)) {
                    // Consume the complete response so the persistent pose
                    // connection begins at the next HTTP status line.
                    struct pose_http_response response = {0};
                    bool complete = pose_http_read_response(pose_reader_line,
                                                            pose_reader_bytes,
                                                            &response_reader, &response);
                    bool accepted = complete && pose_http_accepted(&response);
                    static int refused;
                    if (complete && !accepted && refused++ % 300 == 0)
                        LOGW("pose: the game answered %d (%d so far): %s",
                             response.status, refused, response.error);
                    if (!complete) { // timeout, EOF, or malformed response
                        LOGW("pose: no answer from the game (%s); reconnecting", g_why);
                        close(fd);
                        fd = -1;
                    }
                    pthread_mutex_lock(&g_queue_lock);
                    answer_apply(&g_answer, accepted, imm_got, response.panel_valid,
                                 response.panel, response.rumble, view_now_ms());
                    // The answer can precede the new menu's first picture.
                    response.cursor.first_pose = response.cursor.generation == g_cursor_settings.generation
                        ? g_cursor_settings.first_pose : imm.id;
                    g_cursor_settings = response.cursor;
                    if (accepted && response.art.changed) {
                        free(g_art.png);
                        g_art = response.art;
                        response.art.png = NULL;
                    }
                    pthread_mutex_unlock(&g_queue_lock);
                    free(response.art.png);
                    sent = accepted; // rejected requests keep their edges for retry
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
                fd = connect_pose(&response_reader);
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
                    // Share the status/header/body drain with immersive
                    // posts; only a successful HTTP response consumes deltas.
                    struct pose_http_response response = {0};
                    bool complete = pose_http_read_response(pose_reader_line,
                                                            pose_reader_bytes,
                                                            &response_reader, &response);
                    posted = complete && pose_http_accepted(&response);
                    free(response.art.png);
                    if (!complete) {
                        close(fd);
                        fd = -1;
                    }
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
    pthread_mutex_lock(&g_fb_lock);
    g_link = (struct ui_link){0};
    pthread_mutex_unlock(&g_fb_lock);
    pthread_mutex_lock(&g_queue_lock);
    memset(&g_slot, 0, sizeof g_slot);
    // What the last run's answers said is not this run's: a panel, a
    // rumble or an "answered" left over would show the old menu (the 2D
    // screen) on a return to the app.
    memset(&g_answer, 0, sizeof g_answer);
    g_cursor_settings = (struct cursor_settings){0};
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
    pthread_mutex_lock(&g_queue_lock);
    memset(&g_answer, 0, sizeof g_answer);
    g_cursor_settings = (struct cursor_settings){0};
    pthread_mutex_unlock(&g_queue_lock);
    if (g_thread_created) {
        pthread_join(g_thread, NULL);
        g_thread_created = false;
    }
    if (g_pose_created) {
        pthread_join(g_pose_thread, NULL);
        g_pose_created = false;
    }
    pthread_mutex_lock(&g_queue_lock);
    free(g_art.png);
    g_art = (struct cursor_art){0};
    pthread_mutex_unlock(&g_queue_lock);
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
    out[0] = g_answer.rumble[0];
    out[1] = g_answer.rumble[1];
    pthread_mutex_unlock(&g_queue_lock);
}

bool stream_answered(void) {
    pthread_mutex_lock(&g_queue_lock);
    bool answered = g_answer.answered;
    pthread_mutex_unlock(&g_queue_lock);
    return answered;
}

bool stream_panel(float out[12], struct cursor_settings *cursor, struct cursor_art *art) {
    pthread_mutex_lock(&g_queue_lock);
    bool valid = g_answer.panel_valid && view_panel_fresh(view_now_ms(), g_answer.panel_at_ms);
    if (valid) {
        memcpy(out, g_answer.panel, sizeof g_answer.panel);
        *cursor = g_cursor_settings;
        *art = g_art;
        g_art = (struct cursor_art){0};
    }
    pthread_mutex_unlock(&g_queue_lock);
    return valid;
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

bool stream_connected(void) { return stream_link_now().opened_ns != 0; }

// The knock: while no /eyes connection is live, a controller press tells
// the game on the machine the app is open, as one short
// `POST /knock` to its knock port (adb reverse routes it, as 8771). The
// game decides what to do (it may ask the player to switch to VR). One
// attempt per UI_KNOCK_GAP_MS, on its own detached thread so the render loop
// never waits on a connect.
#ifndef H2QUEST_KNOCK_PORT
#define H2QUEST_KNOCK_PORT 8772
#endif

static enum ui_knock knock_exchange(int fd) {
    static const char req[] =
        "POST /knock HTTP/1.1\r\nhost: localhost\r\ncontent-length: 0\r\n\r\n";
    if (!send_all(fd, req, sizeof req - 1))
        return UI_KNOCK_UNCONFIRMED;
    char reply[sizeof "HTTP/1.1 204 " - 1];
    ssize_t n = recv(fd, reply, sizeof reply, MSG_WAITALL);
    return n > 0 && ui_knock_ack(reply, (size_t)n) ? UI_KNOCK_ACK : UI_KNOCK_UNCONFIRMED;
}

static enum ui_knock knock_once(void) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0)
        return UI_KNOCK_UNREACHABLE;
    struct timeval tv = {.tv_sec = 1, .tv_usec = 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
    struct sockaddr_in addr = {0};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(H2QUEST_KNOCK_PORT);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    enum ui_knock result = connect(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0
                               ? knock_exchange(fd) : UI_KNOCK_UNREACHABLE;
    close(fd);
    return result;
}

static void *knock_thread(void *arg) {
    uint64_t attempt = (uintptr_t)arg;
    enum ui_knock result = knock_once();
    pthread_mutex_lock(&g_fb_lock);
    // A stream, a fresh run or a newer request supersedes this one.
    if (g_link.knock_ms == attempt)
        g_link.knock = result;
    pthread_mutex_unlock(&g_fb_lock);
    return NULL;
}

void stream_knock(void) {
    static uint64_t last_ms; // the throttle survives a brief connection
    uint64_t now = view_now_ms();
    pthread_mutex_lock(&g_fb_lock);
    if (g_link.opened_ns || (last_ms && now - last_ms < UI_KNOCK_GAP_MS)) {
        pthread_mutex_unlock(&g_fb_lock);
        return;
    }
    last_ms = g_link.knock_ms = now;
    g_link.knock = UI_KNOCK_SENDING;
    pthread_t t;
    if (pthread_create(&t, NULL, knock_thread, (void *)(uintptr_t)now) == 0)
        pthread_detach(t);
    else
        g_link.knock = UI_KNOCK_UNCONFIRMED;
    pthread_mutex_unlock(&g_fb_lock);
}
