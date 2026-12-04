#ifndef H2QUEST_POSE_HTTP_H
#define H2QUEST_POSE_HTTP_H

#include <stdbool.h>
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <strings.h>
#include <sys/types.h>

/// The pose socket's buffered reader uses 0 for a blank line and -1 for EOF.
typedef ssize_t (*pose_http_line_fn)(void *ctx, char *out, size_t cap);
typedef ssize_t (*pose_http_read_fn)(void *ctx, uint8_t *out, size_t n);

struct pose_http_response {
    int status;
    uint16_t rumble[2];
    /// `x-h2-panel`: the menu panel the game placed (centre 3, orientation
    /// x y z w, width, height, laser thickness, dot diameter, laser hand),
    /// valid when the header named all twelve numbers.
    bool panel_valid;
    float panel[12];
    char error[256];
};

static inline bool pose_http_accepted(const struct pose_http_response *response) {
    return response->status == 200 || response->status == 204;
}

/// Parse one response and consume its declared body, even for an HTTP error.
/// A complete but rejected response is successful parsing; callers decide
/// whether status 200/204 acknowledges the request's edges.
static inline bool pose_http_read_response(pose_http_line_fn read_line,
                                           pose_http_read_fn read_bytes,
                                           void *ctx,
                                           struct pose_http_response *out) {
    char line[256];
    ssize_t n = read_line(ctx, line, sizeof(line));
    if (n <= 0 || sscanf(line, "HTTP/%*s %d", &out->status) != 1)
        return false;

    long body_len = 0;
    for (;;) {
        n = read_line(ctx, line, sizeof(line));
        if (n < 0)
            return false;
        if (n == 0)
            break;
        if (strncasecmp(line, "content-length:", 15) == 0) {
            char *end = NULL;
            errno = 0;
            long parsed = strtol(line + 15, &end, 10);
            while (end && (*end == ' ' || *end == '\t'))
                end++;
            if (end == line + 15 || errno == ERANGE || (end && *end != 0) || parsed < 0)
                return false;
            body_len = parsed;
        } else if (strncasecmp(line, "x-h2-rumble:", 12) == 0) {
            unsigned left = 0, right = 0;
            if (sscanf(line + 12, " %u , %u", &left, &right) == 2) {
                out->rumble[0] = left > 65535 ? 65535 : (uint16_t)left;
                out->rumble[1] = right > 65535 ? 65535 : (uint16_t)right;
            }
        } else if (strncasecmp(line, "x-h2-panel:", 11) == 0) {
            float v[12];
            if (sscanf(line + 11, " %f , %f , %f , %f , %f , %f , %f , %f , %f , %f , %f , %f",
                       &v[0], &v[1], &v[2], &v[3], &v[4], &v[5], &v[6], &v[7], &v[8],
                       &v[9], &v[10], &v[11]) == 12) {
                for (int i = 0; i < 12; i++) out->panel[i] = v[i];
                out->panel_valid = true;
            }
        }
    }

    long remaining = body_len;
    size_t kept = 0;
    uint8_t scratch[256];
    while (remaining > 0) {
        size_t take = remaining < (long)sizeof(scratch) ? (size_t)remaining : sizeof(scratch);
        if (read_bytes(ctx, scratch, take) != (ssize_t)take)
            return false;
        size_t copy = take < sizeof(out->error) - 1 - kept
                          ? take
                          : sizeof(out->error) - 1 - kept;
        for (size_t i = 0; i < copy; i++)
            out->error[kept + i] = (char)scratch[i];
        kept += copy;
        remaining -= (long)take;
    }
    out->error[kept] = 0;
    return true;
}

#endif
