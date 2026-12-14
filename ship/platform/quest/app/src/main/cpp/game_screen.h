// Rust owns placement and controller policy in quest-host/src/screen.rs.
// This handle belongs to the OpenXR session, including launch and retries.
#ifndef H2QUEST_GAME_SCREEN_H
#define H2QUEST_GAME_SCREEN_H

#include "pose.h"
#include <openxr/openxr.h>

struct quest_screen;
struct quest_placement {
    XrPosef pose;
    float game_width, card_width;
};

enum quest_stage { QUEST_LOADING, QUEST_ACTIVE, QUEST_FAILED, QUEST_RETRYABLE };
enum quest_action { QUEST_HIDDEN, QUEST_WAIT, QUEST_RUN, QUEST_RETRY, QUEST_QUIT };

_Static_assert(sizeof(struct h2_pad) == 44 && offsetof(struct h2_pad, touch) == 40,
               "quest-host Pad layout");
_Static_assert(sizeof(XrPosef) == 28 && offsetof(XrPosef, position) == 16 &&
               sizeof(struct quest_placement) == 36, "quest-host Placement layout");
_Static_assert(sizeof(enum quest_stage) == 4 && sizeof(enum quest_action) == 4,
               "quest-host action and stage are 32-bit");

struct quest_screen *quest_screen_new(void);
// head may be NULL. pad is filtered in place. QUEST_HIDDEN means no anchor yet.
enum quest_action quest_screen_step(struct quest_screen *screen, const XrPosef *head,
                                    bool menu, bool recenter, bool focused,
                                    enum quest_stage stage, struct h2_pad *pad,
                                    struct quest_placement *placement);
void quest_screen_free(struct quest_screen *screen);

#endif
