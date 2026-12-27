// The Rust shell lives on the XR thread. Only the guest thread runs the game.
#ifndef QUEST_GAME_H
#define QUEST_GAME_H

#include "h2quest.h"
#include "game_screen.h"

struct game;
void quest_init(JavaVM *vm, jobject context);
void quest_release(void);
// The person's own computer (crates/apps/h2host/src/link.rs), before anything
// else: `inside` is the app's private folder. True when it is paired.
bool quest_link_begin(const char *files, const char *inside);
// The first words are written to `words` while the game waits for its files.
bool quest_link_held(char words[256]);
struct game *quest_start(void *window, uint32_t width, uint32_t height,
                         const char *files, const char *libs,
                         const uint8_t *stamp, size_t bytes, char error[256]);
// -1 clean exit, -2 failure, 0 loading, 1 picture
int quest_frame(struct game *game, const struct h2_pad *pad,
                uint16_t motors[2], char error[256]);
void quest_pause(struct game *game, bool paused);
void quest_stop(struct game *game);

// NativeActivity snapshots the paths before the render thread starts.
void game_paths(JNIEnv *env, struct ANativeActivity *activity);
int game_open(XrInstance instance, XrSession session, JNIEnv *env);
void game_focus(bool focused);
void game_close(void);
const XrCompositionLayerBaseHeader *game_layer(
    XrSpace local, const XrPosef *head, bool recenter, bool menu_held,
    const struct h2_pad *pad, uint16_t motors[2]);

#endif
