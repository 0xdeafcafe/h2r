#pragma once
#define ANDROID_LOG_INFO 4
#define ANDROID_LOG_WARN 5
#define ANDROID_LOG_ERROR 6
static inline int __android_log_print(int p, const char *t, const char *f, ...) {
    (void)p, (void)t, (void)f;
    return 0;
}
