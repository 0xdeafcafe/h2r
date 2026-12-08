// The app's requests to the game (`POST /app`; app_link.c).
#ifndef H2QUEST_APP_LINK_H
#define H2QUEST_APP_LINK_H

#include "app_link_proto.h"

/// What the game last said about itself, and the last failure.
struct app_link_state {
    bool known;     // an answer has come
    bool paused;    // the campaign is paused now
    bool held;      // by the app's request
    bool available; // a campaign runs to pause
    enum ui_quality quality;
    char error[96]; // the game's refusal or why none was heard, "" none
    uint64_t at_ms; // when it was said
    unsigned seq;   // bumped on every answer or failure
};

/// Queues a request for the worker thread; never blocks. `why` is a few
/// words for the game's log (`menu`, `unmount`, `focus`, `quit`).
void app_link_send(enum app_op op, enum ui_quality quality, const char *why);
/// Sends on the calling thread and waits up to `timeout_ms`: for the
/// moments the app is going away.
bool app_link_send_now(enum app_op op, const char *why, int timeout_ms);
struct app_link_state app_link_state_now(void);

#endif
