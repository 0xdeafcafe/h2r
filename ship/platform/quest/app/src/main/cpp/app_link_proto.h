// The app's requests to the game (`POST /app` on the pose server,
// crates/extensions/game-vr/src/app_control.rs) and its answers, as text:
// the host test builds and parses them (ship/platform/quest/test/ui_test.c).
#ifndef H2QUEST_APP_LINK_PROTO_H
#define H2QUEST_APP_LINK_PROTO_H

#include "ui_state.h"

#include <stdlib.h>

enum app_op { APP_PAUSE, APP_RESUME, APP_QUALITY, APP_FLAT, APP_STATUS, APP_MENU };

/// The request body for `op`; `why` goes to the game's log. Returns its
/// length, -1 when it does not fit.
static inline int app_request_json(enum app_op op, enum ui_quality q, const char *why,
                                   char *out, size_t cap) {
    const char *name = op == APP_PAUSE ? "pause" : op == APP_RESUME ? "resume"
                     : op == APP_QUALITY ? "quality" : op == APP_FLAT ? "flat"
                     : op == APP_MENU ? "menu" : "status";
    int n;
    if (op == APP_QUALITY)
        n = snprintf(out, cap, "{\"op\":\"quality\",\"quality\":\"%s\",\"why\":\"%s\"}",
                     ui_quality_name(q), why ? why : "");
    else
        n = snprintf(out, cap, "{\"op\":\"%s\",\"why\":\"%s\"}", name, why ? why : "");
    return n < 0 || (size_t)n >= cap ? -1 : n;
}

/// The game's answer: its state after the request.
struct app_reply {
    bool ok;        // parsed
    bool paused;    // the campaign is paused now, by anyone
    bool held;      // the app's pause is the one holding it
    bool available; // a campaign is running to pause
    enum ui_quality quality;
    char error[96]; // why the request did nothing, "" none
};

static inline bool app_json_bool(const char *body, const char *key, bool *out) {
    char pat[40];
    snprintf(pat, sizeof pat, "\"%s\":", key);
    const char *p = strstr(body, pat);
    if (!p)
        return false;
    p += strlen(pat);
    *out = !strncmp(p, "true", 4);
    return *out || !strncmp(p, "false", 5);
}

static inline bool app_json_str(const char *body, const char *key, char *out, size_t cap) {
    char pat[40];
    snprintf(pat, sizeof pat, "\"%s\":\"", key);
    const char *p = strstr(body, pat);
    if (!p)
        return false;
    p += strlen(pat);
    size_t n = 0;
    while (*p && *p != '"' && n + 1 < cap) {
        if (*p == '\\' && p[1])
            p++;
        out[n++] = *p++;
    }
    out[n] = 0;
    return true;
}

/// Reads one answer body (NUL-terminated JSON).
static inline struct app_reply app_parse_reply(const char *body) {
    struct app_reply r = {0};
    char q[16] = "";
    r.ok = app_json_bool(body, "paused", &r.paused) && app_json_bool(body, "held", &r.held) &&
           app_json_bool(body, "available", &r.available);
    if (app_json_str(body, "quality", q, sizeof q))
        r.quality = ui_quality_parse(q);
    app_json_str(body, "error", r.error, sizeof r.error);
    return r;
}

/// The body of an HTTP answer in `buf` (`len` bytes): the status code, and
/// where the body starts, -1 and NULL for something that is not HTTP.
static inline int app_http_split(const char *buf, size_t len, const char **body) {
    *body = NULL;
    if (len < 12 || strncmp(buf, "HTTP/1.", 7))
        return -1;
    int code = atoi(buf + 9);
    for (size_t i = 0; i + 3 < len; i++)
        if (!memcmp(buf + i, "\r\n\r\n", 4)) {
            *body = buf + i + 4;
            return code;
        }
    return -1;
}

#endif
