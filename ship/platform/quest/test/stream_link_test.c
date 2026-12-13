// macOS, from ship/platform/quest: cc -std=c11 -Wall -Wextra -Werror -I test/codec_stubs -I app/src/main/cpp -Wl,-dead_strip test/stream_link_test.c -o "$TMPDIR/stream_link_test" && "$TMPDIR/stream_link_test"
// Exercise the viewer's socket handling without a headset or a real game.
#include "stream.c"
#include <assert.h>

static void pair(int fd[2]) {
    assert(socketpair(AF_UNIX, SOCK_STREAM, 0, fd) == 0);
    struct timeval deadline = {.tv_sec = 1};
    for (int i = 0; i < 2; i++)
        assert(!setsockopt(fd[i], SOL_SOCKET, SO_RCVTIMEO, &deadline, sizeof deadline));
}

static void knock_with_reply(const char *tail, enum ui_knock expected) {
    int fd[2];
    pair(fd);
    assert(send_all(fd[1], "HTTP/1.1 ", 9));
    assert(send_all(fd[1], tail, strlen(tail)));
    assert(!shutdown(fd[1], SHUT_WR));
    assert(knock_exchange(fd[0]) == expected);
    char buf[128] = {0};
    assert(recv(fd[1], buf, sizeof buf - 1, 0) > 0);
    assert(strstr(buf, "POST /knock HTTP/1.1\r\n") == buf);
    close(fd[0]);
    close(fd[1]);
}

static void reconnect_only_current_stream(void) {
    int fd[2];
    pair(fd);
    g_fb_fd = fd[0];
    g_fb_run = true;
    g_link.opened_ns = 200;
    stream_request_reconnect(0); // offline at the press
    stream_request_reconnect(100); // switched connections since the press
    char byte;
    assert(send_all(fd[1], "a", 1));
    assert(recv(fd[0], &byte, 1, 0) == 1 && byte == 'a');
    // No more messages from the game. The reader must see EOF without
    // the next FRAME, PING or timeout.
    stream_request_reconnect(200);
    assert(recv(fd[0], &byte, 1, 0) == 0);
    assert(recv(fd[1], &byte, 1, 0) == 0);
    close(fd[0]);
    close(fd[1]);
}

int main(void) {
    knock_with_reply("204 No Content\r\n", UI_KNOCK_ACK);
    knock_with_reply("400 Bad Request\r\n", UI_KNOCK_UNCONFIRMED);
    knock_with_reply("20", UI_KNOCK_UNCONFIRMED);
    reconnect_only_current_stream();
    puts("stream_link_test: ok");
}
