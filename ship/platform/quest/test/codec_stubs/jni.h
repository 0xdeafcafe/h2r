// Just enough of JNI for codec.c on the host (codec_test.c).
#pragma once
#include <stdint.h>
typedef void *jobject, *jclass, *jmethodID, *jfloatArray;
typedef int32_t jint;
typedef int64_t jlong;
typedef float jfloat;
typedef const struct JNINativeInterface *JNIEnv;
typedef struct JavaVM_ JavaVM;
struct JNINativeInterface {
    jclass (*FindClass)(JNIEnv *, const char *);
    jmethodID (*GetMethodID)(JNIEnv *, jclass, const char *, const char *);
    jobject (*NewObject)(JNIEnv *, jclass, jmethodID, ...);
    void (*CallVoidMethod)(JNIEnv *, jobject, jmethodID, ...);
    jlong (*CallLongMethod)(JNIEnv *, jobject, jmethodID, ...);
    int (*ExceptionCheck)(JNIEnv *);
    void (*ExceptionClear)(JNIEnv *);
    jobject (*NewGlobalRef)(JNIEnv *, jobject);
    void (*DeleteGlobalRef)(JNIEnv *, jobject);
    void (*DeleteLocalRef)(JNIEnv *, jobject);
    jfloatArray (*NewFloatArray)(JNIEnv *, jint);
    void (*GetFloatArrayRegion)(JNIEnv *, jfloatArray, jint, jint, jfloat *);
};
