// What the viewer can establish locally. A knock acknowledges only the
// request. The video socket and the first displayed frame are separate.
#ifndef H2QUEST_UI_LINK_H
#define H2QUEST_UI_LINK_H

#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#define UI_KNOCK_GAP_MS 3000u

enum ui_knock {
    UI_KNOCK_NONE,
    UI_KNOCK_SENDING,
    UI_KNOCK_ACK,
    UI_KNOCK_UNREACHABLE,
    UI_KNOCK_UNCONFIRMED
};

struct ui_link {
    uint64_t opened_ns; // monotonic, zero without a live eye wire
    uint64_t shown_ns;  // a new picture on this connection, even without a pose
    uint64_t knock_ms;  // view_now_ms clock, zero before the first request
    enum ui_knock knock;
    char last_close[96];
};

static inline bool ui_knock_ack(const char *data, size_t len) {
    const char ack[] = "HTTP/1.1 204 ";
    return len >= sizeof ack - 1 && !memcmp(data, ack, sizeof ack - 1);
}

// The GL thread can still latch a picture queued on the previous connection.
static inline void ui_link_shown(struct ui_link *link, uint64_t queued_ns, uint64_t latched_ns) {
    if (link->opened_ns && queued_ns >= link->opened_ns)
        link->shown_ns = latched_ns;
}

enum ui_card_kind {
    UI_CARD_NONE,
    UI_CARD_WAITING,
    UI_CARD_STARTING,
    UI_CARD_STALLED
};

// Loads and encoder restarts can legitimately pause the picture. Offer
// recovery after a delay, leaving the stream alone unless the user asks.
#define UI_STALL_MS 5000

static inline uint64_t ui_link_age_ms(const struct ui_link *link, uint64_t now_ms) {
    uint64_t since = link->knock_ms;
    if (link->opened_ns)
        since = (link->shown_ns ? link->shown_ns : link->opened_ns) / 1000000 + 1;
    return since && now_ms >= since ? now_ms - since : 0;
}

static inline enum ui_card_kind ui_card_pick(const struct ui_link *link, uint64_t now_ms) {
    if (!link->opened_ns)
        return UI_CARD_WAITING;
    if (ui_link_age_ms(link, now_ms) >= UI_STALL_MS)
        return UI_CARD_STALLED;
    return link->shown_ns ? UI_CARD_NONE : UI_CARD_STARTING;
}

#endif
