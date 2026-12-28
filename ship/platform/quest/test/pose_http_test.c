// From ship/platform/quest:
// cc -std=c11 -Iapp/src/main/cpp test/pose_http_test.c -o "$TMPDIR/pose_http_test" && "$TMPDIR/pose_http_test"
#include "pose_http.h"

#include <assert.h>
#include <string.h>

typedef struct {
    const char *data;
    size_t len, pos;
    size_t fragment;
} fixture_reader;

// Model a buffered socket read whose recv calls return only small fragments.
static ssize_t bytes(void *ctx, uint8_t *out, size_t n) {
    fixture_reader *r = ctx;
    size_t done = 0;
    while (done < n && r->pos < r->len) {
        size_t take = n - done;
        if (take > r->fragment)
            take = r->fragment;
        if (take > r->len - r->pos)
            take = r->len - r->pos;
        memcpy(out + done, r->data + r->pos, take);
        r->pos += take;
        done += take;
    }
    return (ssize_t)done;
}

static ssize_t line(void *ctx, char *out, size_t cap) {
    size_t n = 0;
    while (n + 1 < cap) {
        uint8_t c;
        if (bytes(ctx, &c, 1) != 1)
            return -1;
        if (c == '\n') {
            out[n] = 0;
            return (ssize_t)n;
        }
        if (c != '\r')
            out[n++] = (char)c;
    }
    return -1;
}

static void cursor_art(void) {
    // Both PNGs are binary. A following answer starts at the next byte.
    const char wire[] =
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n"
        "X-H2-Cursor-Art: 2,12,34,255,3\r\n\r\n"
        "\x01\x00\x01\x03\x04"
        "HTTP/1.1 204 No Content\r\nx-h2-cursor-art: 1,12,34,255,0\r\n\r\n"
        "HTTP/1.1 204 No Content\r\nx-h2-cursor-art: 0,0,0,0,0\r\n\r\n";
    fixture_reader input = {wire, sizeof(wire) - 1, 0, 1};
    struct pose_http_response response = {0};
    assert(pose_http_read_response(line, bytes, &input, &response));
    assert(response.art.changed && response.art.mode == CURSOR_PICTURE);
    assert(response.art.rest == 3 && response.art.pressed == 2);
    assert(!memcmp(response.art.png, "\x01\x00\x01\x03\x04", 5));
    assert(response.art.rgb[0] == 12 && response.art.rgb[1] == 34 && response.art.rgb[2] == 255);
    free(response.art.png);
    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &input, &response));
    assert(response.art.changed && response.art.mode == CURSOR_DOT && !response.art.png);
    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &input, &response));
    assert(response.art.changed && response.art.mode == CURSOR_STOCK && !response.art.png);
    assert(input.pos == input.len);

    const char *invalid[] = {
        "HTTP/1.1 200 OK\r\ncontent-length: 4\r\nx-h2-cursor-art: 2,0,0,0,4\r\n\r\n1234",
        "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nx-h2-cursor-art: 2,0,0,0,3\r\n\r\n1234",
        "HTTP/1.1 200 OK\r\ncontent-length: 999999\r\nx-h2-cursor-art: 2,0,0,0,3\r\n\r\n",
        "HTTP/1.1 204 No Content\r\nx-h2-cursor-art: 1,256,0,0,0\r\n\r\n",
    };
    for (size_t i = 0; i < sizeof invalid / sizeof *invalid; i++) {
        input = (fixture_reader){invalid[i], strlen(invalid[i]), 0, 2};
        memset(&response, 0, sizeof(response));
        assert(!pose_http_read_response(line, bytes, &input, &response));
        assert(!response.art.png);
    }
}

int main(void) {
    cursor_art();
    const char wire[] =
        "HTTP/1.1 400 Bad Request\r\n"
        "Content-Length: 9\r\n"
        "X-H2-Rumble: 99, 123\r\n\r\n"
        "rejected!"
        "HTTP/1.1 204 No Content\r\n"
        "Content-Length: 0\r\n\r\n";
    fixture_reader input = {wire, sizeof(wire) - 1, 0, 2};
    struct pose_http_response response = {0};

    assert(pose_http_read_response(line, bytes, &input, &response));
    assert(response.status == 400);
    assert(!pose_http_accepted(&response)); // rejected request must retain its edges
    assert(strcmp(response.error, "rejected!") == 0);
    assert(response.rumble[0] == 99 && response.rumble[1] == 123);

    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &input, &response));
    assert(response.status == 204 && pose_http_accepted(&response));
    assert(input.pos == input.len); // first body was drained before next status

    const char eof[] = "HTTP/1.1 204 No Content\r\n";
    fixture_reader truncated = {eof, sizeof(eof) - 1, 0, 1};
    memset(&response, 0, sizeof(response));
    assert(!pose_http_read_response(line, bytes, &truncated, &response));

    const char blank[] = "HTTP/1.1 204 No Content\r\n\r\n";
    fixture_reader no_body = {blank, sizeof(blank) - 1, 0, 1};
    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &no_body, &response));
    assert(pose_http_accepted(&response) && response.error[0] == 0);
    assert(!response.panel_valid); // no header, no panel

    const char panel[] =
        "HTTP/1.1 204 No Content\r\n"
        "x-h2-panel: 0.00000,1.60000,-2.00000,0.00000,0.00000,0.00000,1.00000,"
        "1.60000,0.90000,0.00400,0.02500,1.00000\r\n"
        "x-h2-cursor: 17,1,0.8,40,60,90,0.6,0.4,0.65,0.35\r\n\r\n";
    fixture_reader with_panel = {panel, sizeof(panel) - 1, 0, 1};
    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &with_panel, &response));
    assert(response.panel_valid);
    assert(response.cursor.generation == 17 && response.cursor.covenant);
    assert(response.cursor.press == 0.6f && response.cursor.smooth_ms == 40);
    assert(response.panel[1] == 1.6f && response.panel[2] == -2.0f && response.panel[6] == 1.0f);
    assert(response.panel[7] == 1.6f && response.panel[8] == 0.9f && response.panel[11] == 1.0f);

    const char short_panel[] = "HTTP/1.1 204 No Content\r\nx-h2-panel: 1,2,3\r\n\r\n";
    fixture_reader bad_panel = {short_panel, sizeof(short_panel) - 1, 0, 1};
    memset(&response, 0, sizeof(response));
    assert(pose_http_read_response(line, bytes, &bad_panel, &response));
    assert(!response.panel_valid); // a header that names fewer than twelve is none
    return 0;
}
