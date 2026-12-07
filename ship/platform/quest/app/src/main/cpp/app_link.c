// The app's requests to the game: pause, resume, quality, back to flat, and
// the status that opens the menu. One worker thread owns the loopback
// connection to the pose server (`POST /app`), so the render thread never
// waits on a socket; each request is its own short connection (`connection:
// close` is the client's to close), the answer is the game's state after it.
#include "app_link.h"
#include "app_link_proto.h"
#include "h2quest.h"
#include "view.h"

#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#ifndef H2QUEST_PORT
#define H2QUEST_PORT 8771
#endif

#define QUEUE 8

struct request {
    enum app_op op;
    enum ui_quality quality;
    char why[16];
};

static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_wake = PTHREAD_COND_INITIALIZER;
static struct request g_queue[QUEUE];
static unsigned g_head, g_tail;
static bool g_started;
static struct app_link_state g_state;

static void publish(const struct app_reply *r, const char *error) {
    pthread_mutex_lock(&g_lock);
    if (r && r->ok) {
        g_state.known = true;
        g_state.paused = r->paused;
        g_state.held = r->held;
        g_state.available = r->available;
        g_state.quality = r->quality;
        snprintf(g_state.error, sizeof g_state.error, "%s", r->error);
    } else {
        snprintf(g_state.error, sizeof g_state.error, "%s", error ? error : "");
    }
    g_state.at_ms = view_now_ms();
    g_state.seq++;
    pthread_mutex_unlock(&g_lock);
}

/// One request to the game: true with `out` filled when the game answered.
static bool exchange(const struct request *rq, struct app_reply *out, const char **why_not,
                     int timeout_ms) {
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0) {
        *why_not = "no socket";
        return false;
    }
    struct timeval tv = {.tv_sec = timeout_ms / 1000, .tv_usec = (timeout_ms % 1000) * 1000};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
    struct sockaddr_in addr = {0};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(H2QUEST_PORT);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(fd, (struct sockaddr *)&addr, sizeof addr) < 0) {
        close(fd);
        *why_not = "the game is not reachable";
        return false;
    }
    char body[160], req[400];
    int bl = app_request_json(rq->op, rq->quality, rq->why, body, sizeof body);
    if (bl < 0) {
        close(fd);
        *why_not = "request too long";
        return false;
    }
    int n = snprintf(req, sizeof req,
                     "POST /app HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\n"
                     "content-length: %d\r\nconnection: close\r\n\r\n%s", bl, body);
    if (send(fd, req, (size_t)n, MSG_NOSIGNAL) != n) {
        close(fd);
        *why_not = "send failed";
        return false;
    }
    char buf[1024];
    size_t got = 0;
    const char *rbody = NULL;
    int status = -1;
    // The answer carries its length; read until the body is all here or the
    // game closes.
    while (got < sizeof buf - 1) {
        ssize_t r = recv(fd, buf + got, sizeof buf - 1 - got, 0);
        if (r <= 0)
            break;
        got += (size_t)r;
        buf[got] = 0;
        status = app_http_split(buf, got, &rbody);
        if (status >= 0) {
            size_t want = 0;
            for (const char *h = buf; h < rbody; h++)
                if (!strncasecmp(h, "content-length:", 15)) {
                    want = (size_t)atoi(h + 15);
                    break;
                }
            if (got >= (size_t)(rbody - buf) + want)
                break;
        }
    }
    close(fd);
    buf[got] = 0;
    status = app_http_split(buf, got, &rbody);
    if (status != 200 || !rbody) {
        *why_not = status < 0 ? "no answer from the game" : "the game refused the request";
        return false;
    }
    *out = app_parse_reply(rbody);
    if (!out->ok) {
        *why_not = "unreadable answer";
        return false;
    }
    return true;
}

static void *worker(void *unused) {
    (void)unused;
    for (;;) {
        pthread_mutex_lock(&g_lock);
        while (g_head == g_tail)
            pthread_cond_wait(&g_wake, &g_lock);
        struct request rq = g_queue[g_head % QUEUE];
        g_head++;
        pthread_mutex_unlock(&g_lock);
        struct app_reply r = {0};
        const char *why_not = "";
        bool ok = exchange(&rq, &r, &why_not, 2000);
        if (!ok)
            LOGW("app link: %s (%s)", why_not, rq.why);
        publish(ok ? &r : NULL, why_not);
    }
    return NULL;
}

void app_link_send(enum app_op op, enum ui_quality quality, const char *why) {
    pthread_mutex_lock(&g_lock);
    if (!g_started) {
        pthread_t t;
        if (pthread_create(&t, NULL, worker, NULL) == 0) {
            pthread_detach(t);
            g_started = true;
        }
    }
    if (g_tail - g_head < QUEUE) {
        struct request *rq = &g_queue[g_tail % QUEUE];
        rq->op = op;
        rq->quality = quality;
        snprintf(rq->why, sizeof rq->why, "%s", why ? why : "");
        g_tail++;
        pthread_cond_signal(&g_wake);
    }
    pthread_mutex_unlock(&g_lock);
}

bool app_link_send_now(enum app_op op, const char *why, int timeout_ms) {
    struct request rq = {.op = op};
    snprintf(rq.why, sizeof rq.why, "%s", why ? why : "");
    struct app_reply r = {0};
    const char *why_not = "";
    bool ok = exchange(&rq, &r, &why_not, timeout_ms);
    publish(ok ? &r : NULL, why_not);
    return ok;
}

struct app_link_state app_link_state_now(void) {
    pthread_mutex_lock(&g_lock);
    struct app_link_state s = g_state;
    pthread_mutex_unlock(&g_lock);
    return s;
}
