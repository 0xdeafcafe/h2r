// The activity: a NativeActivity whose whole life is the render thread.
// Resume starts it, pause asks it to stop; everything interesting is in
// xr.c's session loop.
#include "h2quest.h"

#include <android/native_activity.h>
#include <string.h>

struct app g;

int xr_run(void);
void codec_stop(void);
void stream_stop(void);

static void *render_thread(void *unused) {
    (void)unused;
    int r = xr_run();
    LOGI("render thread done: %d", r);
    codec_stop();
    stream_stop();
    g.thread_started = 0;
    return NULL;
}

static void start_thread(struct ANativeActivity *activity) {
    if (g.thread_started)
        return;
    g.thread_started = 1;
    g.quit = 0;
    pthread_create(&g.thread, NULL, render_thread, NULL);
}

static void stop_thread(void) {
    if (!g.thread_started)
        return;
    g.quit = 1;
    pthread_join(g.thread, NULL);
}

static void on_start(ANativeActivity *activity) { (void)activity; }
static void on_resume(ANativeActivity *activity) {
    g.resumed = 1;
    start_thread(activity);
}
static void on_pause(ANativeActivity *activity) {
    (void)activity;
    g.resumed = 0;
    stop_thread();
}
static void on_stop(ANativeActivity *activity) { (void)activity; }
static void on_destroy(ANativeActivity *activity) {
    stop_thread();
    if (g.context) {
        JNIEnv *env = NULL;
        if ((*g.vm)->AttachCurrentThread(g.vm, &env, NULL) == 0)
            (*env)->DeleteGlobalRef(env, g.context);
        g.context = NULL;
    }
}
static void on_window_focus_changed(ANativeActivity *activity, int focused) {
    (void)activity;
    (void)focused;
}
static void on_native_window_created(ANativeActivity *a, ANativeWindow *w) {
    (void)a;
    (void)w; // OpenXR composites; the activity window is unused
}

JNIEXPORT void ANativeActivity_onCreate(ANativeActivity *activity,
                                        void *saved_state, size_t saved_len) {
    (void)saved_state;
    (void)saved_len;
    memset(&g, 0, sizeof(g));
    g.vm = activity->vm;
    JNIEnv *env = NULL;
    (*activity->vm)->AttachCurrentThread(activity->vm, &env, NULL);
    g.context = (*env)->NewGlobalRef(env, activity->clazz);

    activity->callbacks->onStart = on_start;
    activity->callbacks->onResume = on_resume;
    activity->callbacks->onPause = on_pause;
    activity->callbacks->onStop = on_stop;
    activity->callbacks->onDestroy = on_destroy;
    activity->callbacks->onWindowFocusChanged = on_window_focus_changed;
    activity->callbacks->onNativeWindowCreated = on_native_window_created;
    LOGI("activity up");
}
