// The activity: a NativeActivity whose whole life is the render thread.
// Resume starts it, pause asks it to stop; everything interesting is in
// xr.c's session loop.
#include "h2quest.h"
#include "ui.h"

#include <android/input.h>
#include <android/looper.h>
#include <android/native_activity.h>
#include <string.h>
#include <unistd.h>

struct app g;

int xr_run(void);
void xr_teardown(void);
void codec_stop(void);
void stream_stop(void);

static void *render_thread(void *unused) {
    (void)unused;
    audio_start();
    int r = xr_run();
    LOGI("render thread done: %d", r);
    ui_on_exit();
    // Join the reader before deleting a decoder it may still be feeding.
    stream_stop();
    codec_stop();
    audio_stop();
    xr_teardown();
    __atomic_store_n(&g.thread_started, 0, __ATOMIC_SEQ_CST);
    return NULL;
}

static void start_thread(struct ANativeActivity *activity) {
    // A previous thread may still be winding down (it clears the flag
    // on its way out); wait for it rather than stack two sessions.
    for (int i = 0; i < 20 && g.thread_started; i++)
        usleep(100000);
    if (g.thread_started)
        return;
    g.thread_started = 1;
    g.quit = 0;
    pthread_create(&g.thread, NULL, render_thread, NULL);
    pthread_detach(g.thread);
}

static void stop_thread(void) {
    // Never join from the activity thread: the render thread may be
    // blocked in xrWaitFrame, and a blocked main thread is an ANR - the
    // system killed us for exactly that. Set the flag and let go.
    g.quit = 1;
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
// The activity's input queue must be drained: NativeActivity hands every
// key and motion event to it, and an event nobody finishes within 5 s is
// an input-dispatch ANR (the system killed us for exactly that when the
// headset's buttons were pressed). The controllers reach us through
// OpenXR actions, so each event is finished unhandled.
static int drain_input(int fd, int events, void *data) {
    (void)fd;
    (void)events;
    AInputQueue *q = data;
    AInputEvent *e = NULL;
    while (AInputQueue_getEvent(q, &e) >= 0) {
        if (AInputQueue_preDispatchEvent(q, e))
            continue;
        AInputQueue_finishEvent(q, e, 0);
    }
    return 1;
}
static void on_input_queue_created(ANativeActivity *a, AInputQueue *q) {
    (void)a;
    AInputQueue_attachLooper(q, ALooper_forThread(), 0, drain_input, q);
}
static void on_input_queue_destroyed(ANativeActivity *a, AInputQueue *q) {
    (void)a;
    AInputQueue_detachLooper(q);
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
    g.activity = activity;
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
    activity->callbacks->onInputQueueCreated = on_input_queue_created;
    activity->callbacks->onInputQueueDestroyed = on_input_queue_destroyed;
    LOGI("activity up");
}
